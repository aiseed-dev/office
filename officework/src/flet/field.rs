//! **TextField** (`textfield.dart`, `form_field.dart` and Flutter's
//! `InputDecorator` in Material 3; docs/design/flet-client.ja.adoc, "TextField
//! の残りと ListView").
//!
//! The text is laid out and painted by [`FieldText`], an element of its own:
//! it wraps the lines (`multiline`), scrolls inside the field, draws the
//! selection and the caret, and keeps the shaped lines so that the mouse and
//! the up and down keys can map points to text positions. The editing model
//! (cursor, selection, undo, the IME's marked text) is the engine's `Editor`.
//! Around the text, the field draws what the `InputDecorator` draws: the
//! border with the gap for the floating label, the fill, the icons, the
//! prefix and the suffix, the helper, error and counter texts.

use super::*;
use super::dropdown::text_width;
use fletview::Prop;
use gpui::{point, AvailableSpace, ContentMask, Hsla, Pixels, Point, TextAlign, TextRun, WrappedLine};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// A TextField being edited here: the editor (cursor, selection, undo, IME),
/// the value and the selection Python last saw, and the geometry of the text
/// as it was painted
pub(super) struct Field {
    pub ed: Editor,
    pub focus: FocusHandle,
    pub sent: String,
    /// The selection last reported to Python, as UTF-16 offsets (base, extent).
    /// `None` until the first selection has been reported: Flutter's field
    /// reports the first selection even when it is at the start of an empty text.
    pub sel_sent: Option<(usize, usize)>,
    /// The `selection` property of Python's control that was last applied
    pub sel_prop: Option<(i64, i64)>,
    /// Scroll position inside the field: down (multiline) or to the right (one line)
    pub scroll: Rc<Cell<f32>>,
    /// Set by an edit or a move: the caret is brought into view when next painted
    pub visible: Rc<Cell<bool>>,
    pub geom: Rc<RefCell<Geom>>,
    /// The byte position where the mouse selection started
    pub anchor: usize,
    pub dragging: bool,
    /// Where the button went down and the click count, until it is released
    pub press: Option<(Point<Pixels>, usize)>,
    /// The x the caret keeps while the up and down keys move it over lines of different length
    pub goal_x: Option<f32>,
    /// Whether the password is shown (the eye button)
    pub reveal: bool,
}

impl Field {
    pub(super) fn new(value: &str, focus: FocusHandle) -> Field {
        Field {
            ed: Editor::new(value),
            focus,
            sent: value.to_string(),
            sel_sent: None,
            sel_prop: None,
            scroll: Rc::new(Cell::new(0.0)),
            visible: Rc::new(Cell::new(true)),
            geom: Rc::new(RefCell::new(Geom::default())),
            anchor: value.len(),
            dragging: false,
            press: None,
            goal_x: None,
            reveal: false,
        }
    }
}

/// One row of a field's text: a line, or a part of one that was wrapped
#[derive(Clone, Copy, Debug)]
pub(super) struct Row {
    /// The byte range of the row in the whole text
    start: usize,
    end: usize,
    y: f32,
    /// The hard line (up to a line break) the row belongs to, and where the row starts in it
    line: usize,
    local: usize,
    /// Whether the row ends its hard line (the caret can be at `end`); a wrapped row does not
    last: bool,
}

/// The shaped lines of a field's text, from the last layout
#[derive(Default)]
pub(super) struct Geom {
    lines: Vec<WrappedLine>,
    rows: Vec<Row>,
    line_height: Pixels,
    /// The text box in the window, from the last paint
    bounds: Bounds<Pixels>,
    /// Whether the text wraps (a multiline field) and scrolls down
    multi: bool,
    /// The text as shaped; for a password the obscured text
    shown: String,
    /// The scroll position that was applied when the field was painted
    scrolled: f32,
}

impl Geom {
    fn set(&mut self, lines: Vec<WrappedLine>, lh: Pixels) {
        self.line_height = lh;
        self.rows.clear();
        let (mut start, mut y) = (0, 0.0);
        for (i, l) in lines.iter().enumerate() {
            let mut s = 0;
            for b in l.wrap_boundaries() {
                let e = l.unwrapped_layout.runs[b.run_ix].glyphs[b.glyph_ix].index;
                self.rows.push(Row { start: start + s, end: start + e, y, line: i, local: s, last: false });
                s = e;
                y += f32::from(lh);
            }
            self.rows.push(Row { start: start + s, end: start + l.len(), y, line: i, local: s, last: true });
            y += f32::from(lh);
            start += l.len() + 1;
        }
        self.lines = lines;
    }

    /// The row the caret at `at` is on (a caret at the start of a wrapped row is on that row)
    fn row_of(&self, at: usize) -> Row {
        self.rows
            .iter()
            .find(|r| at >= r.start && (at < r.end || (at == r.end && r.last)))
            .or(self.rows.last())
            .copied()
            .unwrap_or(Row { start: 0, end: 0, y: 0.0, line: 0, local: 0, last: true })
    }

    /// The x of byte `at` in `row`, from the start of the row
    fn x_in(&self, row: &Row, at: usize) -> f32 {
        let Some(l) = self.lines.get(row.line) else { return 0.0 };
        let start = row.start - row.local;
        let here = at.saturating_sub(start).min(l.len());
        f32::from(l.unwrapped_layout.x_for_index(here)) - f32::from(l.unwrapped_layout.x_for_index(row.local))
    }

    /// Where the caret at byte `at` is, relative to the top left of the text (no alignment)
    fn pos(&self, at: usize) -> (f32, f32) {
        let r = self.row_of(at);
        (self.x_in(&r, at), r.y)
    }

    /// The caret position closest to a point, relative to the top left of the text (no alignment)
    fn index_at(&self, x: f32, y: f32) -> usize {
        let lh = f32::from(self.line_height).max(1.0);
        let i = ((y / lh).floor().max(0.0) as usize).min(self.rows.len().saturating_sub(1));
        let Some(r) = self.rows.get(i) else { return 0 };
        let Some(l) = self.lines.get(r.line) else { return 0 };
        let start = r.start - r.local;
        let base = f32::from(l.unwrapped_layout.x_for_index(r.local));
        let local = l.unwrapped_layout.closest_index_for_x(px(base + x.max(0.0))).clamp(r.local, r.end - start);
        start + local
    }

    fn height(&self) -> f32 {
        f32::from(self.line_height) * self.rows.len() as f32
    }

    fn width(&self) -> f32 {
        self.lines.iter().map(|l| f32::from(l.width())).fold(0.0, f32::max)
    }
}

/// The text of a field as an element: measured to the lines it needs (at least
/// `min_lines`, at most `max_lines`), painted with the selection behind it and
/// the caret over it
struct FieldText {
    view: Entity<FletView>,
    id: ControlId,
    geom: Rc<RefCell<Geom>>,
    scroll: Rc<Cell<f32>>,
    visible: Rc<Cell<bool>>,
    caret_out: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// The text as shown (a password is obscured), and the same positions in it
    text: SharedString,
    marked: Option<Range<usize>>,
    sel: Range<usize>,
    caret: usize,
    show_caret: bool,
    multi: bool,
    min_lines: usize,
    max_lines: Option<usize>,
    size: f32,
    line: f32,
    align: TextAlign,
    sel_color: Hsla,
    caret_color: Hsla,
    caret_w: f32,
    caret_h: f32,
    ink: Hsla,
}

impl IntoElement for FieldText {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl gpui::Element for FieldText {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<gpui::ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _: Option<&gpui::GlobalElementId>, _: Option<&gpui::InspectorElementId>, window: &mut Window, _cx: &mut App) -> (gpui::LayoutId, ()) {
        let style = window.text_style();
        let mut run = style.to_run(self.text.len());
        run.color = self.ink;
        // The marked text of the IME is underlined
        let runs: Vec<TextRun> = match self.marked.clone().filter(|m| m.start < m.end && m.end <= self.text.len()) {
            Some(m) => {
                let mut under = run.clone();
                under.underline = Some(gpui::UnderlineStyle { thickness: px(1.0), color: Some(self.ink), wavy: false });
                let mut v = Vec::new();
                for (r, len) in [(&run, m.start), (&under, m.end - m.start), (&run, self.text.len() - m.end)] {
                    if len > 0 {
                        let mut r = r.clone();
                        r.len = len;
                        v.push(r);
                    }
                }
                v
            }
            None => vec![run],
        };
        let geom = self.geom.clone();
        let text = self.text.clone();
        let (size, line, multi) = (px(self.size), px(self.line), self.multi);
        let (min_lines, max_lines) = (self.min_lines, self.max_lines);
        let mut st = gpui::Style::default();
        st.size.width = gpui::relative(1.0).into();
        st.min_size.width = px(0.0).into();
        let id = window.request_measured_layout(st, move |known, avail, window, _cx| {
            let wrap = if multi {
                known.width.or(match avail.width {
                    AvailableSpace::Definite(w) => Some(w),
                    _ => None,
                })
            } else {
                None
            };
            let lines: Vec<WrappedLine> = window.text_system().shape_text(text.clone(), size, &runs, wrap, None).map(|l| l.into_iter().collect()).unwrap_or_default();
            let mut g = geom.borrow_mut();
            g.set(lines, line);
            g.multi = multi;
            g.shown = text.to_string();
            let n = g.rows.len().max(min_lines).min(max_lines.unwrap_or(usize::MAX)).max(1);
            drop(g);
            gpui::size(known.width.unwrap_or(wrap.unwrap_or(px(0.0))), known.height.unwrap_or(line * n as f32))
        });
        (id, ())
    }

    fn prepaint(&mut self, _: Option<&gpui::GlobalElementId>, _: Option<&gpui::InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), _: &mut Window, _: &mut App) {
        self.geom.borrow_mut().bounds = bounds;
    }

    fn paint(&mut self, _: Option<&gpui::GlobalElementId>, _: Option<&gpui::InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), _: &mut (), window: &mut Window, cx: &mut App) {
        let lh = px(self.line);
        let (content_h, content_w) = {
            let g = self.geom.borrow();
            (g.height(), g.width())
        };
        let (bw, bh) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        // Bring the caret into view when it moved; keep the scroll within the text
        let mut scroll = self.scroll.get();
        let want = self.visible.replace(false) && self.show_caret;
        if self.multi {
            if want {
                let y = self.geom.borrow().pos(self.caret).1;
                if y < scroll {
                    scroll = y;
                } else if y + self.line > scroll + bh {
                    scroll = y + self.line - bh;
                }
            }
            scroll = scroll.clamp(0.0, (content_h - bh).max(0.0));
        } else {
            if want {
                let x = self.geom.borrow().pos(self.caret).0;
                if x < scroll {
                    scroll = x;
                } else if x + self.caret_w > scroll + bw {
                    scroll = x + self.caret_w - bw;
                }
            }
            scroll = scroll.clamp(0.0, (content_w + self.caret_w - bw).max(0.0));
        }
        self.scroll.set(scroll);
        let (dx, dy) = if self.multi { (0.0, scroll) } else { (scroll, 0.0) };
        let origin = bounds.origin - point(px(dx), px(dy));
        self.geom.borrow_mut().scrolled = scroll;
        // A line that fits is aligned in the box; one that does not starts at the left
        let align = if !self.multi && content_w > bw { TextAlign::Left } else { self.align };
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            let g = self.geom.borrow();
            // The selection
            if self.sel.start < self.sel.end {
                for r in &g.rows {
                    let (a, b) = (self.sel.start.max(r.start), self.sel.end.min(r.end));
                    // A selected line break extends the highlight to the right edge
                    let to_edge = r.last && self.sel.end > r.end && self.sel.start <= r.end && g.rows.len() > 1;
                    if a >= b && !to_edge {
                        continue;
                    }
                    let shift = row_shift(&g, r, align, bw);
                    let x0 = g.x_in(r, a.min(r.end)) + shift;
                    let x1 = if to_edge { bw.max(x0) } else { g.x_in(r, b) + shift };
                    let q = Bounds::new(origin + point(px(x0), px(r.y)), gpui::size(px(x1 - x0), lh));
                    window.paint_quad(gpui::fill(q, self.sel_color));
                }
            }
            // The text
            let mut at = origin;
            for l in &g.lines {
                l.paint(at, lh, align, Some(bounds), window, cx).ok();
                at.y += l.size(lh).height;
            }
            // The caret
            if self.show_caret && self.sel.start == self.sel.end {
                let r = g.row_of(self.caret);
                let x = g.x_in(&r, self.caret) + row_shift(&g, &r, align, bw);
                let top = (self.line - self.caret_h) / 2.0;
                let q = Bounds::new(origin + point(px(x), px(r.y + top)), gpui::size(px(self.caret_w), px(self.caret_h)));
                self.caret_out.set(Some(q));
                window.paint_quad(gpui::fill(q, self.caret_color));
            }
        });
        // While the button is down, the mouse moves the selection's end
        let view = self.view.clone();
        let id = self.id;
        window.on_mouse_event({
            let view = view.clone();
            move |e: &gpui::MouseMoveEvent, phase, _window, cx| {
                if phase == gpui::DispatchPhase::Capture && e.pressed_button == Some(gpui::MouseButton::Left) {
                    view.update(cx, |this, cx| this.field_drag(id, e.position, cx));
                }
            }
        });
        window.on_mouse_event(move |e: &gpui::MouseUpEvent, phase, _window, cx| {
            if phase == gpui::DispatchPhase::Capture && e.button == gpui::MouseButton::Left {
                view.update(cx, |this, _cx| {
                    let Some(f) = this.fields.get_mut(&id) else { return };
                    f.dragging = false;
                    if let Some((at, n)) = f.press.take() {
                        let moved = (e.position.x - at.x).abs().max((e.position.y - at.y).abs());
                        if n == 1 && moved < px(18.0) {
                            this.event(id, "click", Value::Nil);
                        }
                    }
                });
            }
        });
    }
}

/// How far a row is moved right by the alignment of its line
fn row_shift(g: &Geom, r: &Row, align: TextAlign, width: f32) -> f32 {
    let room = (width - g.x_in(r, r.end)).max(0.0);
    match align {
        TextAlign::Center => room / 2.0,
        TextAlign::Right => room,
        TextAlign::Left => 0.0,
    }
}

/// The class of a character for moving by words: letters and digits, spaces,
/// and everything else
fn word_class(c: char) -> u8 {
    if c.is_whitespace() {
        0
    } else if c.is_alphanumeric() || c == '_' {
        // Runs of kana, of kanji and of the Latin letters are words of their own
        match c as u32 {
            0x3040..=0x309F => 2,
            0x30A0..=0x30FF | 0xFF66..=0xFF9F => 3,
            0x4E00..=0x9FFF | 0x3400..=0x4DBF => 4,
            _ => 1,
        }
    } else {
        5
    }
}

/// The end of the word after `at` (or the start of the one before it)
fn word_step(text: &str, at: usize, forward: bool) -> usize {
    if forward {
        let mut it = text[at..].char_indices().peekable();
        while let Some(&(_, c)) = it.peek() {
            if word_class(c) == 0 {
                it.next();
            } else {
                break;
            }
        }
        let Some(&(_, first)) = it.peek() else { return text.len() };
        let class = word_class(first);
        let mut end = text.len() - at;
        for (i, c) in it {
            if word_class(c) != class {
                end = i;
                break;
            }
        }
        at + end
    } else {
        let mut it = text[..at].char_indices().rev().peekable();
        while let Some(&(_, c)) = it.peek() {
            if word_class(c) == 0 {
                it.next();
            } else {
                break;
            }
        }
        let Some(&(_, first)) = it.peek() else { return 0 };
        let class = word_class(first);
        let mut start = 0;
        for (i, c) in it {
            if word_class(c) != class {
                start = i + c.len_utf8();
                break;
            }
        }
        start
    }
}

/// The word around a position (what a double click selects)
fn word_around(text: &str, at: usize) -> Range<usize> {
    if text.is_empty() {
        return 0..0;
    }
    let at = at.min(text.len());
    // Prefer the character after the position, as Flutter does; at the end the one before
    let (ci, c) = match text[at..].chars().next() {
        Some(c) if c != '\n' => (at, c),
        _ => match text[..at].chars().next_back() {
            Some(c) if c != '\n' => (at - c.len_utf8(), c),
            _ => return at..at,
        },
    };
    let class = word_class(c);
    let mut start = ci;
    for (i, ch) in text[..ci].char_indices().rev() {
        if word_class(ch) != class || ch == '\n' {
            break;
        }
        start = i;
    }
    let mut end = ci + c.len_utf8();
    for (i, ch) in text[end..].char_indices() {
        if word_class(ch) != class || ch == '\n' {
            break;
        }
        end = end + i + ch.len_utf8();
    }
    start..end
}

/// The text a password field shows: one obscuring character for each of the characters
fn obscured(text: &str, ch: &str) -> String {
    ch.repeat(text.chars().count())
}

/// Position in the obscured text of byte `at` of the real text
fn to_shown(text: &str, at: usize, ch: &str) -> usize {
    text[..at.min(text.len())].chars().count() * ch.len()
}

/// Position in the real text of byte `at` of the obscured text
fn from_shown(text: &str, at: usize, ch: &str) -> usize {
    let n = at / ch.len().max(1);
    text.char_indices().nth(n).map(|(i, _)| i).unwrap_or(text.len())
}

/// How a TextField looks and acts, read from its properties once per draw
struct Setup {
    multiline: bool,
    shift_enter: bool,
    min_lines: usize,
    max_lines: Option<usize>,
    password: bool,
    read_only: bool,
    max_length: Option<usize>,
    size: f32,
}

impl FletView {
    fn field_setup(&self, c: &Control) -> Setup {
        let shift_enter = c.get_bool("shift_enter") == Some(true);
        let multiline = c.get_bool("multiline") == Some(true) || shift_enter;
        let max_lines = match c.get_i64("max_lines") {
            Some(n) => Some(n.max(1) as usize),
            None if multiline => None,
            None => Some(1),
        };
        let min_lines = c.get_i64("min_lines").map_or(1, |n| n.max(1) as usize);
        let style = c.get("text_style");
        let size = c
            .get_f64("text_size")
            .or_else(|| style.and_then(|s| s.get("size")).and_then(Prop::as_value).and_then(Value::as_f64))
            .map_or(16.0, |s| s as f32);
        Setup {
            multiline,
            shift_enter,
            min_lines,
            max_lines,
            password: c.get_bool("password") == Some(true),
            read_only: c.get_bool("read_only") == Some(true),
            max_length: c.get_i64("max_length").filter(|n| *n > 0).map(|n| n as usize),
            size,
        }
    }

    /// The text a field shows, and the obscuring character when it is obscured
    fn field_shown(&self, id: ControlId) -> Option<(String, Option<String>)> {
        let c = self.tree.get(id)?;
        let f = self.fields.get(&id)?;
        let obscure = c.get_bool("password") == Some(true) && !f.reveal;
        if obscure {
            let ch = c.get_str("obscuring_character").filter(|s| !s.is_empty()).unwrap_or("•").to_string();
            Some((obscured(f.ed.text(), &ch), Some(ch)))
        } else {
            Some((f.ed.text().to_string(), None))
        }
    }

    // ---- selection, events ------------------------------------------------

    /// The selection of a field as (base, extent) in UTF-16 units, the way Flutter counts
    fn field_selection(f: &Field) -> (usize, usize) {
        let sel = f.ed.selection();
        let cur = f.ed.cursor();
        let base = if sel.start == sel.end { cur } else if cur == sel.end { sel.start } else { sel.end };
        (f.ed.byte_to_utf16(base), f.ed.byte_to_utf16(cur))
    }

    /// Writes the selection to Python's control and sends `selection_change`
    /// when it changed and the program listens (`_handleControllerChange`)
    pub(super) fn report_selection(&mut self, id: ControlId) {
        let Some(f) = self.fields.get_mut(&id) else { return };
        let now = Self::field_selection(f);
        if f.sel_sent == Some(now) {
            return;
        }
        f.sel_sent = Some(now);
        let sel = f.ed.selection();
        let text = f.ed.text()[sel].to_string();
        let Some(c) = self.tree.get(id) else { return };
        if !c.has_event("selection_change") {
            return;
        }
        let map = || {
            Value::map(vec![
                ("base_offset", Value::Int(now.0 as i64)),
                ("extent_offset", Value::Int(now.1 as i64)),
                ("affinity", Value::str("downstream")),
                ("directional", Value::Bool(false)),
            ])
        };
        let _ = self.tree.update(id, &Value::map(vec![("selection", map())]));
        if let Some(s) = &self.sender {
            let _ = s.update_props(id, Value::map(vec![("selection", map())]));
            let _ = s.send_event(id, "selection_change", Value::map(vec![("selected_text", Value::str(&text)), ("selection", map())]));
        }
        if let Some(f) = self.fields.get_mut(&id) {
            f.sel_prop = Some((now.0 as i64, now.1 as i64));
        }
    }

    /// After typing or a move: the selection goes to Python first, then the
    /// value, which is the order Flutter's controller and `onChanged` give
    pub(super) fn flush(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.focused else { return };
        self.field_flush(id, cx);
    }

    fn field_flush(&mut self, id: ControlId, cx: &mut Context<Self>) {
        if let Some(f) = self.fields.get(&id) {
            f.visible.set(true);
        }
        self.report_selection(id);
        let Some(f) = self.fields.get_mut(&id) else { return };
        let value = f.ed.text().to_string();
        if value != f.sent {
            f.sent = value.clone();
            let _ = self.tree.update(id, &Value::map(vec![("value", Value::str(&value))]));
            if let Some(s) = &self.sender {
                let _ = s.update_props(id, Value::map(vec![("value", Value::str(&value))]));
                if self.tree.get(id).is_some_and(|c| c.has_event("change")) {
                    let _ = s.send_event(id, "change", Value::str(&value));
                }
            }
        }
        cx.notify();
    }

    /// Gives every TextField an editor, and takes a value or a selection Python changed
    pub(super) fn sync_fields(&mut self, cx: &mut Context<Self>) {
        let ids: Vec<(ControlId, String)> = self
            .tree
            .controls()
            .filter(|c| c.ctype == "TextField")
            .map(|c| (c.id, c.get_str("value").unwrap_or("").to_string()))
            .collect();
        if self.focused.is_some_and(|id| !ids.iter().any(|(i, _)| *i == id) && !self.parts.contains_key(&id) && !self.toggles.contains_key(&id)) {
            self.focused = None;
        }
        let mut fresh = Vec::new();
        for (id, value) in ids {
            match self.fields.get_mut(&id) {
                Some(f) => {
                    if f.sent != value {
                        // Python set a new value: the caret goes to its end
                        f.ed = Editor::new(&value);
                        f.sent = value;
                        f.anchor = f.ed.text().len();
                        fresh.push(id);
                    }
                }
                None => {
                    let focus = cx.focus_handle();
                    let mut f = Field::new(&value, focus);
                    // The first build of a field with a value puts the caret at its end
                    if !value.is_empty() {
                        f.sel_sent = None;
                        fresh.push(id);
                    }
                    if self.tree.get(id).is_some_and(|c| c.get_bool("autofocus") == Some(true) && !self.is_disabled(c)) && self.pending_focus.is_none() {
                        self.pending_focus = Some(id);
                    }
                    self.fields.insert(id, f);
                }
            }
        }
        fresh.sort();
        for id in fresh {
            self.report_selection(id);
        }
        // A `selection` Python set
        let wanted: Vec<(ControlId, i64, i64)> = self
            .fields
            .keys()
            .filter_map(|id| {
                let p = self.tree.get(*id)?.get("selection")?;
                Some((*id, p.get("base_offset")?.as_value()?.as_i64()?, p.get("extent_offset")?.as_value()?.as_i64()?))
            })
            .collect();
        for (id, base, ext) in wanted {
            let Some(f) = self.fields.get_mut(&id) else { continue };
            if f.sel_prop == Some((base, ext)) {
                continue;
            }
            f.sel_prop = Some((base, ext));
            let n = f.ed.utf16_len() as i64;
            let (b, e) = (f.ed.utf16_to_byte(base.clamp(0, n) as usize), f.ed.utf16_to_byte(ext.clamp(0, n) as usize));
            f.ed.move_to(b, false);
            f.ed.move_to(e, true);
            f.anchor = b;
            f.visible.set(true);
            self.report_selection(id);
        }
    }

    /// A method Python called on a TextField: only `focus` (`_invokeMethod`)
    pub(super) fn invoke_field(&mut self, req: &fletview::message::InvokeRequest, cx: &mut Context<Self>) -> bool {
        let id = req.control_id;
        if !self.fields.contains_key(&id) || self.tree.get(id).is_none_or(|c| c.ctype != "TextField") {
            return false;
        }
        let error = match req.name.as_str() {
            "focus" => {
                if !self.is_disabled(self.tree.get(id).unwrap()) {
                    self.pending_focus = Some(id);
                    cx.notify();
                }
                None
            }
            other => Some(format!("Exception: Unknown TextField method: {other}")),
        };
        if let Some(s) = &self.sender {
            let _ = s.invoke_result(req, Value::Nil, error);
        }
        true
    }

    // ---- editing ----------------------------------------------------------

    /// Text typed or pasted, replacing `range` (UTF-16, or the selection): cut to what
    /// the field accepts (one line, `max_length`), then checked against `input_filter`
    /// and given `capitalization`
    pub(super) fn field_insert(&mut self, range: Option<Range<usize>>, text: &str, cx: &mut Context<Self>) {
        let Some(id) = self.focused else { return };
        let Some(c) = self.tree.get(id) else { return };
        let setup = self.field_setup(c);
        let filter = input_filter(c);
        let caps = c.get_str("capitalization").map(str::to_string);
        let Some(f) = self.fields.get_mut(&id) else { return };
        let before = f.ed.clone();
        let mut text = text.to_string();
        if setup.max_lines == Some(1) {
            text = text.replace(['\n', '\r'], "");
        }
        if let Some(max) = setup.max_length {
            let selected = match &range {
                Some(r) => f.ed.text().get(f.ed.byte_range(r.clone())).map_or(0, |s| s.chars().count()),
                None => f.ed.text().get(f.ed.selection()).map_or(0, |s| s.chars().count()),
            };
            let room = max.saturating_sub(f.ed.text().chars().count() - selected);
            text = text.chars().take(room).collect();
        }
        if text.is_empty() && f.ed.marked_range().is_none() && !f.ed.has_selection() && range.is_none() {
            return;
        }
        handler::replace(self, range, &text);
        let Some(f) = self.fields.get_mut(&id) else { return };
        if f.ed.marked_range().is_none() {
            if let Some(cp) = caps.as_deref() {
                let t = capitalize(f.ed.text(), cp);
                if t != f.ed.text() {
                    let at = same_place(f.ed.text(), f.ed.cursor(), &t);
                    let mut e = Editor::new(&t);
                    e.move_to(at, false);
                    f.ed = e;
                }
            }
            if let Some(re) = &filter {
                if !re.is_match(f.ed.text()) {
                    f.ed = before;
                }
            }
        }
        f.goal_x = None;
        f.anchor = f.ed.cursor();
        self.field_flush(id, cx);
    }

    /// The keys a field answers besides typed text (which arrives through
    /// the input handler)
    pub(super) fn key(&mut self, id: ControlId, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(c) = self.tree.get(id) else { return };
        let setup = self.field_setup(c);
        let read_only = setup.read_only;
        let ignore_updown = c.get_bool("ignore_up_down_keys") == Some(true);
        let k = &ev.keystroke;
        let ctrl = k.modifiers.control || k.modifiers.platform;
        let shift = k.modifiers.shift;
        let key = k.key.as_str();
        let obscured = c.get_bool("password") == Some(true) && !self.fields.get(&id).is_some_and(|f| f.reveal);
        let Some(f) = self.fields.get_mut(&id) else { return };
        // While the IME composes, it has the keys
        if f.ed.marked_range().is_some() && !matches!(key, "left" | "right" | "up" | "down") {
            return;
        }
        let text = f.ed.text().to_string();
        let cur = f.ed.cursor();
        let sel = f.ed.selection();
        let mut keep_goal = false;
        let mut handled = true;
        match key {
            "left" | "right" => {
                let fwd = key == "right";
                if ctrl {
                    f.ed.move_to(word_step(&text, cur, fwd), shift);
                } else if f.ed.has_selection() && !shift {
                    // A move with a selection collapses it to its near end
                    f.ed.move_to(if fwd { sel.end } else { sel.start }, false);
                } else {
                    f.ed.move_char(fwd, shift);
                }
            }
            "up" | "down" => {
                if ignore_updown {
                    return;
                }
                let down = key == "down";
                let target = {
                    let g = f.geom.borrow();
                    if !g.multi {
                        if down { text.len() } else { 0 }
                    } else {
                        let (px_, py_) = g.pos(to_shown_if(&text, cur, obscured));
                        let gx = f.goal_x.unwrap_or(px_);
                        f.goal_x = Some(gx);
                        keep_goal = true;
                        let y = py_ + if down { 1.5 } else { -0.5 } * f32::from(g.line_height);
                        let t = if y < 0.0 {
                            0
                        } else if y >= g.height() {
                            g.shown.len()
                        } else {
                            g.index_at(gx, y)
                        };
                        from_shown_if(&text, t, obscured)
                    }
                };
                f.ed.move_to(target, shift);
            }
            "pageup" | "pagedown" => {
                let down = key == "pagedown";
                let target = {
                    let g = f.geom.borrow();
                    if !g.multi {
                        if down { text.len() } else { 0 }
                    } else {
                        let (px_, py_) = g.pos(to_shown_if(&text, cur, obscured));
                        let gx = f.goal_x.unwrap_or(px_);
                        f.goal_x = Some(gx);
                        keep_goal = true;
                        let page = f32::from(g.bounds.size.height).max(f32::from(g.line_height));
                        let y = (py_ + if down { page } else { -page }).clamp(0.0, g.height() - 0.5 * f32::from(g.line_height));
                        let t = g.index_at(gx, y + 0.5 * f32::from(g.line_height));
                        f.scroll.set((f.scroll.get() + if down { page } else { -page }).max(0.0));
                        from_shown_if(&text, t, obscured)
                    }
                };
                f.ed.move_to(target, shift);
            }
            "home" | "end" => {
                let end = key == "end";
                let target = if ctrl {
                    if end { text.len() } else { 0 }
                } else {
                    let g = f.geom.borrow();
                    let row = g.row_of(to_shown_if(&text, cur, obscured));
                    from_shown_if(&text, if end { row.end } else { row.start }, obscured)
                };
                f.ed.move_to(target, shift);
            }
            "backspace" if !read_only => {
                if ctrl && !f.ed.has_selection() {
                    f.ed.move_to(word_step(&text, cur, false), true);
                }
                f.ed.backspace();
            }
            "delete" if shift && !ctrl && !read_only => {
                self.cut_selection(id, cx);
                return;
            }
            "delete" if !read_only => {
                if ctrl && !f.ed.has_selection() {
                    f.ed.move_to(word_step(&text, cur, true), true);
                }
                f.ed.delete();
            }
            "a" if ctrl => f.ed.select_all(),
            "c" | "insert" if ctrl => {
                self.copy_selection(id, cx);
                return;
            }
            "x" if ctrl => {
                self.cut_selection(id, cx);
                return;
            }
            "v" if ctrl || key == "insert" && shift => {
                self.paste_into(id, cx);
                return;
            }
            "insert" if shift => {
                self.paste_into(id, cx);
                return;
            }
            "z" if ctrl && !read_only => {
                if shift {
                    f.ed.redo();
                } else {
                    f.ed.undo();
                }
            }
            "enter" => {
                self.field_enter(id, shift, window, cx);
                cx.stop_propagation();
                return;
            }
            _ => handled = false,
        }
        if !handled {
            return;
        }
        let Some(f) = self.fields.get_mut(&id) else { return };
        if !keep_goal {
            f.goal_x = None;
        }
        f.anchor = {
            let (b, _) = Self::field_selection(f);
            f.ed.utf16_to_byte(b)
        };
        cx.stop_propagation();
        self.field_flush(id, cx);
    }

    /// Enter: a new line in a multiline field; in a one line field, or with
    /// `shift_enter`, `submit` (a one line field then gives up the keyboard)
    fn field_enter(&mut self, id: ControlId, shift: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(c) = self.tree.get(id) else { return };
        let setup = self.field_setup(c);
        if setup.shift_enter {
            if shift {
                if !setup.read_only {
                    self.field_insert(None, "\n", cx);
                }
            } else {
                self.event(id, "submit", Value::Nil);
            }
            return;
        }
        if setup.max_lines != Some(1) && setup.multiline {
            if !setup.read_only {
                self.field_insert(None, "\n", cx);
            }
            return;
        }
        // The one line field: `onFieldSubmitted`, then the field loses the keyboard
        let value = self.fields.get(&id).map(|f| f.ed.text().to_string()).unwrap_or_default();
        self.event(id, "submit", Value::str(&value));
        self.set_focus(None, window, cx);
    }

    fn copy_selection(&mut self, id: ControlId, cx: &mut Context<Self>) {
        let Some(c) = self.tree.get(id) else { return };
        if c.get_bool("password") == Some(true) {
            return;
        }
        let Some(f) = self.fields.get(&id) else { return };
        let sel = f.ed.selection();
        if sel.start < sel.end {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(f.ed.text()[sel].to_string()));
        }
    }

    fn cut_selection(&mut self, id: ControlId, cx: &mut Context<Self>) {
        let Some(c) = self.tree.get(id) else { return };
        if c.get_bool("password") == Some(true) || c.get_bool("read_only") == Some(true) {
            return;
        }
        self.copy_selection(id, cx);
        let Some(f) = self.fields.get_mut(&id) else { return };
        if f.ed.has_selection() {
            f.ed.delete();
            f.anchor = f.ed.cursor();
            self.field_flush(id, cx);
        }
    }

    fn paste_into(&mut self, id: ControlId, cx: &mut Context<Self>) {
        if self.tree.get(id).is_none_or(|c| c.get_bool("read_only") == Some(true)) {
            return;
        }
        if let Some(t) = cx.read_from_clipboard().and_then(|i| i.text()) {
            if self.focused == Some(id) {
                self.field_insert(None, &t, cx);
            }
        }
    }

    // ---- the mouse ---------------------------------------------------------

    /// The byte position in the field's text of a point in the window
    fn field_index_at(&self, id: ControlId, p: Point<Pixels>) -> Option<usize> {
        let f = self.fields.get(&id)?;
        let obscured = self.tree.get(id)?.get_bool("password") == Some(true) && !f.reveal;
        let g = f.geom.borrow();
        let rel = p - g.bounds.origin;
        let (x, y) = (f32::from(rel.x), f32::from(rel.y));
        let (x, y) = if g.multi { (x, y + g.scrolled) } else { (x + g.scrolled, y) };
        let shown = g.index_at(x, y);
        Some(from_shown_if(f.ed.text(), shown, obscured))
    }

    /// A press in the field: the caret goes there; a double click selects the
    /// word and a triple click the line
    pub(super) fn field_press(&mut self, id: ControlId, ev: &gpui::MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.field_index_at(id, ev.position) else { return };
        let was = self.focused;
        let enabled = self.tree.get(id).is_some_and(|c| !self.is_disabled(c) && c.get_bool("can_request_focus") != Some(false) && c.get_bool("ignore_pointers") != Some(true));
        if !enabled {
            return;
        }
        let interactive = self.tree.get(id).is_none_or(|c| c.get_bool("enable_interactive_selection") != Some(false));
        // The third press first puts the caret where it is, then takes the line
        if ev.click_count >= 3 && interactive {
            if let Some(f) = self.fields.get_mut(&id) {
                f.ed.move_to(at, false);
            }
            self.report_selection(id);
        }
        let Some(f) = self.fields.get_mut(&id) else { return };
        if ev.modifiers.shift && was == Some(id) {
            let a = f.anchor;
            f.ed.move_to(a, false);
            f.ed.move_to(at, true);
        } else {
            match ev.click_count {
                2 if interactive => {
                    let r = word_around(f.ed.text(), at);
                    f.ed.move_to(r.start, false);
                    f.ed.move_to(r.end, true);
                    f.anchor = r.start;
                }
                n if n >= 3 && interactive => {
                    let t = f.ed.text();
                    let s = t[..at].rfind('\n').map_or(0, |i| i + 1);
                    let e = t[at..].find('\n').map_or(t.len(), |i| at + i);
                    f.ed.move_to(s, false);
                    f.ed.move_to(e, true);
                    f.anchor = s;
                }
                _ => {
                    f.ed.move_to(at, false);
                    f.anchor = at;
                }
            }
        }
        f.dragging = true;
        f.goal_x = None;
        f.visible.set(true);
        // The selection of a field is reported before it gets the keyboard
        self.report_selection(id);
        if was != Some(id) {
            // A press in another field is a press outside the one that had the keyboard
            if let Some(old) = was.filter(|o| self.fields.contains_key(o)) {
                self.event(old, "tap_outside", Value::Nil);
            }
            self.set_focus(Some(id), window, cx);
        }
        // `click` is sent when the button is released without the pointer having moved
        f_press(self, id, ev);
        cx.notify();
    }

    /// The mouse moved with the button down: the end of the selection follows
    pub(super) fn field_drag(&mut self, id: ControlId, p: Point<Pixels>, cx: &mut Context<Self>) {
        if !self.fields.get(&id).is_some_and(|f| f.dragging) {
            return;
        }
        let Some(at) = self.field_index_at(id, p) else { return };
        let Some(f) = self.fields.get_mut(&id) else { return };
        let a = f.anchor;
        f.ed.move_to(a, false);
        f.ed.move_to(at, true);
        f.goal_x = None;
        self.field_flush(id, cx);
    }

    /// The wheel over a multiline field that holds more lines than it shows
    pub(super) fn field_wheel(&mut self, id: ControlId, ev: &gpui::ScrollWheelEvent, cx: &mut Context<Self>) {
        let Some(f) = self.fields.get(&id) else { return };
        let g = f.geom.borrow();
        if !g.multi {
            return;
        }
        let max = (g.height() - f32::from(g.bounds.size.height)).max(0.0);
        if max <= 0.0 {
            return;
        }
        // A notch of the wheel moves 53 pixels, as in a ListView (gpui reports it as 3 lines)
        let dy = match ev.delta {
            gpui::ScrollDelta::Lines(p) => p.y * 53.0 / 3.0,
            gpui::ScrollDelta::Pixels(p) => f32::from(p.y),
        };
        drop(g);
        let now = f.scroll.get();
        let next = (now - dy).clamp(0.0, max);
        if next != now {
            f.scroll.set(next);
            cx.stop_propagation();
            cx.notify();
        }
    }
}

fn to_shown_if(text: &str, at: usize, obscured: bool) -> usize {
    if obscured {
        to_shown(text, at, "•")
    } else {
        at
    }
}

fn from_shown_if(text: &str, at: usize, obscured: bool) -> usize {
    if obscured {
        from_shown(text, at, "•")
    } else {
        at
    }
}

/// `input_filter`: the edit is kept only when the new text matches the pattern
/// (the Dart client's `CustomFilteringTextInputFormatter`)
fn input_filter(c: &Control) -> Option<regex::Regex> {
    let f = c.get("input_filter")?;
    let pat = f.get("regex_string")?.as_value()?.as_str()?;
    let flag = |k: &str| f.get(k).and_then(Prop::as_value).and_then(Value::as_bool).unwrap_or(false);
    regex::RegexBuilder::new(pat)
        .multi_line(flag("multiline"))
        .dot_matches_new_line(flag("dot_all"))
        .case_insensitive(f.get("case_sensitive").and_then(Prop::as_value).and_then(Value::as_bool) == Some(false))
        .build()
        .ok()
}

/// The byte in `new` behind as many characters as stand before the byte `at` of `old`
fn same_place(old: &str, at: usize, new: &str) -> usize {
    let n = old[..at].chars().count();
    new.char_indices().nth(n).map_or(new.len(), |(i, _)| i)
}

/// `capitalization` (`TextCapitalizationFormatter`)
fn capitalize(text: &str, how: &str) -> String {
    let in_caps = |s: &str| {
        let mut out = String::new();
        let mut done = false;
        for ch in s.chars() {
            if !done && ch != ' ' {
                out.extend(ch.to_uppercase());
                done = true;
            } else {
                out.push(ch);
            }
        }
        out
    };
    match how {
        "words" => {
            let mut one = String::new();
            let mut prev_space = false;
            for ch in text.chars() {
                if ch == ' ' && prev_space {
                    continue;
                }
                prev_space = ch == ' ';
                one.push(ch);
            }
            one.split(' ').map(in_caps).collect::<Vec<_>>().join(" ")
        }
        "sentences" => text.split('.').map(in_caps).collect::<Vec<_>>().join("."),
        "characters" => text.to_uppercase(),
        _ => text.to_string(),
    }
}

// ---- the decoration (Flutter's InputDecorator, Material 3) ------------------

/// What an `InputDecoration` text property holds: a string, or a control
enum Deco {
    Text(String),
    Ctl(ControlId),
}

fn deco(c: &Control, name: &str) -> Option<Deco> {
    match c.get(name)? {
        Prop::Control(id) => Some(Deco::Ctl(*id)),
        p => p.as_value().and_then(Value::as_str).filter(|s| !s.is_empty()).map(|s| Deco::Text(s.to_string())),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Bk {
    Outline,
    Underline,
    None,
}

/// How the border is drawn in one state
struct Look {
    kind: Bk,
    radius: [f32; 4],
    gap_padding: f32,
    width: f32,
    color: gpui::Rgba,
}

#[derive(Clone, Copy, PartialEq)]
enum St {
    Enabled,
    Hovered,
    Focused,
    Error,
    ErrorHovered,
    FocusedError,
    Disabled,
}

/// A `BorderSide`: its width and colour
fn side_of_prop(p: &Prop, k: &Scheme) -> Option<(f32, gpui::Rgba)> {
    let w = p.get("width").and_then(Prop::as_value).and_then(Value::as_f64).unwrap_or(1.0) as f32;
    let col = p.get("color").and_then(Prop::as_value).and_then(Value::as_str).and_then(|s| color(s, k)).unwrap_or(gpui::rgb(0x000000));
    Some((w, col))
}

impl FletView {
    /// The border of a field in a state: the `border` property (one border, or one
    /// per state), the loose `border_*` properties, or Material 3's own colours
    fn field_look(&self, c: &Control, st: St) -> Look {
        let k = self.scheme();
        let border = c.get("border");
        let (default_entry, states) = match border {
            Some(b) if b.get("_type").is_none() && matches!(b, Prop::Map(_)) => (b.get("default"), Some(b)),
            Some(b) => (Some(b), None),
            None => (None, None),
        };
        let entry_for = |name: &str| states.and_then(|s| s.get(name));
        let state_entry = match st {
            St::Focused | St::FocusedError => entry_for("focused").or(if matches!(st, St::FocusedError) { entry_for("error") } else { None }),
            St::Error | St::ErrorHovered => entry_for("error"),
            St::Disabled => entry_for("disabled"),
            _ => None,
        };
        let kind_of = |e: Option<&Prop>| match e.and_then(|e| e.get("_type")).and_then(Prop::as_value).and_then(Value::as_str) {
            Some("underline") => Some(Bk::Underline),
            Some("none") => Some(Bk::None),
            Some("outline") => Some(Bk::Outline),
            _ => None,
        };
        let kind = kind_of(default_entry).unwrap_or(Bk::Outline);
        let kind = kind_of(state_entry).unwrap_or(kind);
        let shape = state_entry.filter(|e| e.get("_type").is_some()).or(default_entry);
        let radius = match shape.and_then(|e| e.get("border_radius")) {
            Some(r) => boxes::corner_radii(r),
            None if kind == Bk::Underline => [4.0, 4.0, 0.0, 0.0],
            None => [4.0; 4],
        };
        let radius = match c.get("border_radius") {
            Some(r) if shape.and_then(|e| e.get("border_radius")).is_none() && kind == Bk::Outline => boxes::corner_radii(r),
            _ => radius,
        };
        let gap_padding = shape.and_then(|e| e.get("gap_padding")).and_then(Prop::as_value).and_then(Value::as_f64).unwrap_or(4.0) as f32;
        // The colours Material 3 gives each state
        let on_surface = gpui::rgb(k.on_surface);
        let themed = |st: St| -> (f32, gpui::Rgba) {
            let enabled = if c.get_bool("filled") == Some(true) { gpui::rgb(k.on_surface_variant) } else { gpui::rgb(k.outline) };
            match st {
                St::Enabled => (1.0, enabled),
                St::Hovered => (1.0, on_surface),
                St::Focused => (2.0, gpui::rgb(k.primary)),
                St::Error => (1.0, gpui::rgb(k.error)),
                St::ErrorHovered => (1.0, gpui::rgb(on_error_container(k))),
                St::FocusedError => (2.0, gpui::rgb(k.error)),
                St::Disabled => (1.0, alpha(on_surface, 0.12)),
            }
        };
        let (mut width, mut col) = themed(st);
        // An explicit side of the default border applies to the enabled state, and to
        // states whose entry has no side of its own
        let default_side = default_entry.and_then(|e| e.get("side")).and_then(|s| side_of_prop(s, k));
        let state_side = state_entry.and_then(|e| e.get("side")).and_then(|s| side_of_prop(s, k));
        if let Some((w, cl)) = state_side {
            (width, col) = (w, cl);
        } else if let Some((w, cl)) = default_side {
            if matches!(st, St::Enabled | St::Hovered) || states.is_some() && !matches!(st, St::Focused | St::FocusedError | St::Error | St::ErrorHovered) {
                (width, col) = (w, cl);
            } else if matches!(st, St::Focused) && states.is_none() {
                (width, col) = (themed(st).0.max(w), themed(st).1);
            }
        } else if states.is_none() && default_entry.is_none() || states.is_none() && default_side.is_none() && state_side.is_none() {
            // The loose properties of Flet 1.0
            let w = c.get_f64("border_width").map(|w| w as f32);
            let bc = c.get_str("border_color").and_then(|s| color(s, k));
            let fw = c.get_f64("focused_border_width").map(|w| w as f32);
            let fc = c.get_str("focused_border_color").and_then(|s| color(s, k));
            if w.is_some() || bc.is_some() || fw.is_some() || fc.is_some() {
                match st {
                    St::Enabled | St::Hovered | St::Disabled => {
                        width = w.unwrap_or(1.0);
                        col = bc.unwrap_or(gpui::rgb(0x000000));
                        if st == St::Disabled {
                            col = themed(st).1;
                        }
                    }
                    St::Focused => {
                        width = fw.or(w).unwrap_or(2.0);
                        col = fc.or(bc).unwrap_or(gpui::rgb(k.primary));
                    }
                    _ => {}
                }
            }
        }
        Look { kind, radius, gap_padding, width, color: col }
    }
}

/// Material 3's onErrorContainer in the scheme in use (the border of a hovered field with an error)
fn on_error_container(k: &Scheme) -> u32 {
    if std::ptr::eq(k, &DARK) {
        0xFFDAD6
    } else {
        0x410002
    }
}

/// A glyph of the Material Icons font, `size` square
fn glyph_char(ch: char, size: f32, ink: gpui::Rgba) -> gpui::Div {
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .size(px(size))
        .font_family(fletview::MATERIAL_ICONS_FAMILY)
        .text_size(px(size))
        .line_height(px(size))
        .font_weight(FontWeight::NORMAL)
        .text_color(ink)
        .child(SharedString::from(ch.to_string()))
}

impl FletView {
    /// TextField (`textfield.dart`, `form_field.dart`): Flutter's outlined field in
    /// Material 3 at the desktop's compact density: 48 high, 300 wide unless it has a
    /// width or expands, a 1px outline with 4px corners (2px primary when focused), 16
    /// either side, the text in bodyLarge (16, 24 a line). The label sits inside while the
    /// field is empty and unfocused, and otherwise moves onto the top border (12); the
    /// hint shows only then. A multiline field is as high as its lines (`min_lines`,
    /// `max_lines`) and scrolls inside when there are more.
    pub(super) fn text_field(&self, c: &Control, cx: &mut Context<Self>) -> AnyElement {
        let k = self.scheme();
        let id = c.id;
        let Some(f) = self.fields.get(&id) else { return div().into_any_element() };
        let setup = self.field_setup(c);
        let disabled = self.is_disabled(c);
        let focused = self.focused == Some(id) && !disabled;
        let (shown, _) = self.field_shown(id).unwrap_or_default();
        let empty = shown.is_empty();
        let label = deco(c, "label");
        let hint = c.get_str("hint_text").filter(|h| !h.is_empty()).map(str::to_string);
        let error = deco(c, "error");
        let has_error = error.is_some();
        let helper = deco(c, "helper");
        let on_surface = gpui::rgb(k.on_surface);
        let dim = |a: f32| alpha(on_surface, a);
        let color_prop = |name: &str| c.get_str(name).and_then(|s| color(s, k));
        let ink = if disabled {
            dim(0.38)
        } else if focused {
            color_prop("focused_color").or_else(|| color_prop("color")).unwrap_or(on_surface)
        } else {
            color_prop("color").unwrap_or(on_surface)
        };
        let soft = if disabled { dim(0.38) } else { gpui::rgb(k.on_surface_variant) };
        let label_ink = if disabled {
            dim(0.38)
        } else if has_error {
            gpui::rgb(k.error)
        } else if focused {
            gpui::rgb(k.primary)
        } else {
            soft
        };
        let st = match (disabled, focused, has_error) {
            (true, _, _) => St::Disabled,
            (_, true, true) => St::FocusedError,
            (_, true, false) => St::Focused,
            (_, false, true) => St::Error,
            _ => St::Enabled,
        };
        let look = self.field_look(c, st);
        let hover_look = self.field_look(c, match st {
            St::Enabled => St::Hovered,
            St::Error => St::ErrorHovered,
            other => other,
        });
        let dense = c.get_bool("dense") == Some(true);
        let filled = c.get_bool("filled") == Some(true);
        let outline = look.kind == Bk::Outline;
        let floating = label.is_some() && (focused || !empty);
        // Content padding (top, right, bottom, left): Material's own (12 either side, 16
        // above and below an outline; 8 above and below the other borders, and 12 either
        // side when filled), or `content_padding`. The compact density takes 4 from the
        // top and the bottom, and a field with an outline or a fill gets 4 more at each side.
        let base = match c.get("content_padding") {
            Some(p) => edge_insets(p),
            None if outline => [if dense { 12.0 } else { 16.0 }, 12.0, if dense { 12.0 } else { 16.0 }, 12.0],
            None => {
                let h = if filled { 12.0 } else { 0.0 };
                [if dense { 4.0 } else { 8.0 }, h, if dense { 4.0 } else { 8.0 }, h]
            }
        };
        let plus = if outline || filled { 4.0 } else { 0.0 };
        let collapsed = c.get_bool("collapsed") == Some(true);
        let pad = if collapsed { [0.0; 4] } else { [(base[0] - 4.0).max(0.0), base[1] + plus, (base[2] - 4.0).max(0.0), base[3] + plus] };
        let size = setup.size;
        let line = size * 1.5;
        let label_h = if !outline && label.is_some() { 16.0 } else { 0.0 };
        let prefix_icon = c.get("prefix_icon").is_some_and(|p| !matches!(p, Prop::Value(Value::Nil)));
        let reveal_button = setup.password && c.get_bool("can_reveal_password") == Some(true) && c.get("suffix_icon").is_none_or(|p| matches!(p, Prop::Value(Value::Nil)));
        let suffix_icon = c.get("suffix_icon").is_some_and(|p| !matches!(p, Prop::Value(Value::Nil))) || reveal_button;
        let group = name("tfg", id);

        let mut d = div()
            .id(name("tf", id))
            .group(group.clone())
            .track_focus(&f.focus)
            .relative()
            .flex()
            .flex_row()
            .flex_shrink_0()
            .items_center()
            .w_full()
            .min_h(px(pad[0] + pad[2] + line + label_h))
            .text_size(px(size))
            .text_color(ink)
            .when(!disabled, |d| d.cursor_text())
            .on_key_down(cx.listener(move |this, ev: &KeyDownEvent, window, cx| this.key(id, ev, window, cx)))
            .on_scroll_wheel(cx.listener(move |this, ev: &gpui::ScrollWheelEvent, _window, cx| this.field_wheel(id, ev, cx)));
        if !disabled {
            d = d.on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, ev: &gpui::MouseDownEvent, window, cx| {
                    // The window's own handler would take the focus away again
                    cx.stop_propagation();
                    this.field_press(id, ev, window, cx);
                }),
            );
        }
        if let Some(w) = c.get_str("weight").or_else(|| c.get("text_style").and_then(|s| s.get("weight")).and_then(Prop::as_value).and_then(Value::as_str)) {
            d = weighted(d, weight(w));
        }

        // The fill and the border: layers of their own, so that the text does not move
        // when the border thickens, and the floating label can cut a gap in it
        let fill = if filled {
            let own = color_prop("fill_color").or_else(|| if focused { color_prop("focused_bgcolor").or_else(|| color_prop("bgcolor")) } else { color_prop("bgcolor") });
            Some(own.unwrap_or(if disabled { dim(0.04) } else { gpui::rgb(k.surface_container_highest) }))
        } else {
            None
        };
        let label_w = match &label {
            Some(Deco::Text(t)) => text_width(cx, t, 12.0),
            _ => 0.0,
        };
        let gap = (floating && outline && matches!(label, Some(Deco::Text(_)))).then(|| (pad[3] - look.gap_padding, pad[3] + label_w + look.gap_padding));
        // A filled field is darker under the pointer: `hover_color`, or on-surface at 8%
        let hover_fill = fill.map(|f| {
            let over = color_prop("hover_color").unwrap_or(alpha(on_surface, 0.08));
            let a = over.a;
            gpui::Rgba { r: f.r + (over.r - f.r) * a, g: f.g + (over.g - f.g) * a, b: f.b + (over.b - f.b) * a, a: f.a }
        });
        let layer = |look: &Look, hover_only: bool, group: SharedString| {
            let (kind, radius, width, col) = (look.kind, look.radius, look.width, look.color);
            let fill_c = if hover_only { hover_fill } else { fill };
            let canvas = gpui::canvas(
                |bounds, _, _| bounds,
                move |b, _, window, _| paint_border(window, b, kind, radius, width, col, gap, fill_c),
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full();
            if hover_only {
                div().absolute().top_0().left_0().size_full().invisible().group_hover(group, |s| s.visible()).child(canvas)
            } else {
                div().absolute().top_0().left_0().size_full().child(canvas)
            }
        };
        d = d.child(layer(&look, false, group.clone()));
        if !disabled && (filled || !matches!(st, St::Focused | St::FocusedError)) {
            d = d.child(layer(&hover_look, true, group.clone()));
        }

        // The floating label
        if floating {
            if let Some(l) = &label {
                let (left, top) = if outline { (pad[3], look.width / 2.0 - 8.0) } else { (pad[3], 2.0) };
                let el = match l {
                    Deco::Text(t) => div().child(SharedString::from(t.clone())).into_any_element(),
                    Deco::Ctl(cid) => self.element(*cid, Parent::Bounded, cx),
                };
                d = d.child(div().absolute().top(px(top)).left(px(left)).h(px(16.0)).flex().items_center().whitespace_nowrap().text_size(px(12.0)).line_height(px(16.0)).text_color(label_ink).child(el));
            }
        }

        // An icon in a 40 square, centred; `Icon` controls take its size and colour
        let outer = self.icon_theme.replace(Some((24.0, soft)));
        let icon_el = |this: &Self, name: &str, ink: gpui::Rgba, cx: &mut Context<Self>| -> Option<AnyElement> {
            this.icon_theme.set(Some((24.0, ink)));
            let e = this.icon_of(c, name, cx)?;
            Some(div().flex().flex_shrink_0().items_center().justify_center().size(px(40.0)).child(e).into_any_element())
        };
        let prefix_icon_el = if prefix_icon { icon_el(self, "prefix_icon", soft, cx) } else { None };
        let suffix_ink = if disabled { dim(0.38) } else if has_error { gpui::rgb(k.error) } else { soft };
        let suffix_icon_el = if !suffix_icon {
            None
        } else if reveal_button {
            let shown_now = f.reveal;
            // Flet's numbers of Icons.VISIBILITY and Icons.VISIBILITY_OFF
            let eye = glyph_char(fletview::icon_char(if shown_now { 73987 } else { 73986 }).unwrap_or(' '), 24.0, suffix_ink);
            Some(
                div()
                    .id(name("tfeye", id))
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .justify_center()
                    .size(px(40.0))
                    .cursor_pointer()
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(|_this, _ev, _w, cx| cx.stop_propagation()))
                    .on_click(cx.listener(move |this, _ev, _w, cx| {
                        cx.stop_propagation();
                        if let Some(f) = this.fields.get_mut(&id) {
                            f.reveal = !f.reveal;
                        }
                        cx.notify();
                    }))
                    .child(eye)
                    .into_any_element(),
            )
        } else {
            icon_el(self, "suffix_icon", suffix_ink, cx)
        };
        self.icon_theme.set(outer);

        // The row: prefix icon, the text with its prefix and suffix, suffix icon
        let left_pad = if prefix_icon_el.is_some() { 4.0 } else { pad[3] };
        let right_pad = if suffix_icon_el.is_some() { 4.0 } else { pad[1] };
        if let Some(e) = prefix_icon_el {
            d = d.child(e);
        }
        let mut input = div().relative().flex_1().min_w_0();
        let align = match c.get_str("text_align") {
            Some("center") => TextAlign::Center,
            Some("right") | Some("end") => TextAlign::Right,
            _ => TextAlign::Left,
        };
        let caret_h = c.get_f64("cursor_height").map_or(size * 1.25, |h| h as f32);
        let ft = FieldText {
            view: cx.entity(),
            id,
            geom: f.geom.clone(),
            scroll: f.scroll.clone(),
            visible: f.visible.clone(),
            caret_out: self.caret.clone(),
            text: SharedString::from(shown.clone()),
            marked: f.ed.marked_range().map(|m| {
                let t = f.ed.text();
                match self.field_shown(id) {
                    Some((_, Some(ch))) => to_shown(t, m.start, &ch)..to_shown(t, m.end, &ch),
                    _ => m,
                }
            }),
            sel: {
                let s = f.ed.selection();
                match self.field_shown(id) {
                    Some((_, Some(ch))) => to_shown(f.ed.text(), s.start, &ch)..to_shown(f.ed.text(), s.end, &ch),
                    _ => s,
                }
            },
            caret: match self.field_shown(id) {
                Some((_, Some(ch))) => to_shown(f.ed.text(), f.ed.cursor(), &ch),
                _ => f.ed.cursor(),
            },
            show_caret: focused && !setup.read_only && c.get_bool("show_cursor") != Some(false),
            multi: setup.max_lines != Some(1),
            min_lines: setup.min_lines,
            max_lines: setup.max_lines,
            size,
            line,
            align,
            sel_color: color_prop("selection_color").map(Into::into).unwrap_or_else(|| alpha(gpui::rgb(k.primary), 0.4).into()),
            caret_color: color_prop("cursor_color").unwrap_or(gpui::rgb(k.primary)).into(),
            caret_w: c.get_f64("cursor_width").map_or(2.0, |w| w as f32),
            caret_h,
            ink: ink.into(),
        };
        // Text of the label inline, or the hint, over the empty text
        let inline_label = label.is_some() && !floating;
        let overlay = if empty && inline_label {
            match &label {
                Some(Deco::Text(t)) => Some((t.clone(), label_ink)),
                _ => None,
            }
        } else if empty && !inline_label {
            hint.clone().map(|h| (h, soft))
        } else {
            None
        };
        if let Some((t, col)) = overlay {
            // Without an outline the inline label is centred in the whole field, which has the
            // room for the floating label above the text
            let top = if inline_label && !outline { -label_h / 2.0 } else { 0.0 };
            let mut o = div().absolute().top(px(top)).left_0().w_full().h(px(line)).flex().items_center().whitespace_nowrap().overflow_hidden().text_color(col);
            o = match align {
                TextAlign::Center => o.justify_center(),
                TextAlign::Right => o.justify_end(),
                TextAlign::Left => o,
            };
            input = input.child(o.child(SharedString::from(t)));
        }
        input = input.child(ft);
        // Prefix and suffix text show once the label has moved out of the way
        let affix_visible = label.is_none() || floating;
        let mut affix = |name: &str| -> Option<AnyElement> {
            if !affix_visible {
                return None;
            }
            match c.get(name)? {
                Prop::Control(cid) => Some(self.element(*cid, Parent::Bounded, cx)),
                p => p.as_value().and_then(Value::as_str).filter(|s| !s.is_empty()).map(|t| {
                    div().flex_shrink_0().h(px(line)).flex().items_center().whitespace_nowrap().text_color(soft).child(SharedString::from(t.to_string())).into_any_element()
                }),
            }
        };
        let mut row = div().flex().flex_row().flex_1().min_w_0().items_start().pl(px(left_pad)).pr(px(right_pad)).pt(px(pad[0] + label_h)).pb(px(pad[2]));
        if let Some(p) = affix("prefix") {
            row = row.child(p);
        }
        row = row.child(input);
        if let Some(s) = affix("suffix") {
            row = row.child(s);
        }
        d = d.child(row);
        if let Some(e) = suffix_icon_el {
            d = d.child(e);
        }

        // Helper or error text, and the counter, under the field
        let counter = match deco(c, "counter") {
            Some(Deco::Text(t)) => {
                let len = f.ed.text().chars().count();
                let max = setup.max_length.map_or("None".to_string(), |m| m.to_string());
                let left = setup.max_length.map_or("None".to_string(), |m| (m as i64 - len as i64).to_string());
                Some(Deco::Text(t.replace("{value_length}", &len.to_string()).replace("{max_length}", &max).replace("{symbols_left}", &left)))
            }
            Some(other) => Some(other),
            None => setup.max_length.map(|m| Deco::Text(format!("{}/{}", f.ed.text().chars().count(), m))),
        };
        let below_left = error.as_ref().or(helper.as_ref());
        // 300 wide unless it has a width or expands (`textfield.dart`)
        let own_width = c.get_f64("width").is_some() || expand_of(c).is_some();
        let mut field = div().flex().flex_col().flex_shrink_0().child(d);
        let has_icon = c.get("icon").is_some_and(|p| !matches!(p, Prop::Value(Value::Nil)));
        field = if own_width || has_icon { field.w_full() } else { field.w(px(300.0)).max_w_full() };
        if below_left.is_some() || counter.is_some() {
            let sub_ink = if disabled { dim(0.38) } else { soft };
            let left_ink = if has_error { gpui::rgb(k.error) } else if disabled { dim(0.38) } else { soft };
            let hpad = if outline { 16.0 } else { pad[3] };
            let mut sub = div().flex().flex_row().items_start().mt(px(4.0)).px(px(hpad)).gap(px(8.0)).text_size(px(12.0)).line_height(px(16.0));
            let mut l = div().flex_1().min_w_0().text_color(left_ink);
            if let Some(b) = below_left {
                l = l.child(match b {
                    Deco::Text(t) => div().child(SharedString::from(t.clone())).into_any_element(),
                    Deco::Ctl(cid) => self.element(*cid, Parent::Bounded, cx),
                });
            }
            sub = sub.child(l);
            if let Some(ct) = counter {
                sub = sub.child(div().flex_shrink_0().text_color(sub_ink).child(match ct {
                    Deco::Text(t) => div().child(SharedString::from(t)).into_any_element(),
                    Deco::Ctl(cid) => self.element(cid, Parent::Bounded, cx),
                }));
            }
            field = field.child(sub);
        }
        // `icon`: outside the field, at its left
        if has_icon {
            let outer = self.icon_theme.replace(Some((24.0, soft)));
            let ic = self.icon_of(c, "icon", cx);
            self.icon_theme.set(outer);
            if let Some(ic) = ic {
                // Centred on the field, not on the text under it
                let box_h = pad[0] + pad[2] + line + label_h;
                let holder = div().flex().flex_shrink_0().h(px(box_h.max(48.0))).items_center().pr(px(16.0)).child(ic);
                let row = div().flex().flex_row().flex_shrink_0();
                let row = if own_width { row.w_full() } else { row.w(px(300.0)) };
                return row.child(holder).child(div().flex_1().min_w_0().child(field)).into_any_element();
            }
        }
        field.into_any_element()
    }
}

/// Paints the border of a field, with the gap the floating label cuts out of the
/// top side of an outline, and the fill
fn paint_border(window: &mut Window, b: Bounds<Pixels>, kind: Bk, radius: [f32; 4], width: f32, col: gpui::Rgba, gap: Option<(f32, f32)>, fill: Option<gpui::Rgba>) {
    let corners = gpui::Corners { top_left: px(radius[0]), top_right: px(radius[1]), bottom_right: px(radius[2]), bottom_left: px(radius[3]) };
    if let Some(fc) = fill {
        window.paint_quad(gpui::quad(b, corners, fc, 0.0, gpui::transparent_black(), gpui::BorderStyle::Solid));
    }
    if width <= 0.0 {
        return;
    }
    match kind {
        Bk::None => {}
        Bk::Underline => {
            let r = Bounds::new(point(b.origin.x, b.origin.y + b.size.height - px(width)), gpui::size(b.size.width, px(width)));
            window.paint_quad(gpui::fill(r, col));
        }
        Bk::Outline => {
            let full = gpui::quad(b, corners, gpui::transparent_black(), width, col, gpui::BorderStyle::Solid);
            match gap {
                None => window.paint_quad(full),
                Some((g0, g1)) => {
                    // The whole outline, minus the strip of the top side between g0 and g1:
                    // painted three times, through masks that leave that strip out
                    let (g0, g1) = (g0.max(0.0), g1.min(f32::from(b.size.width)));
                    let pieces = [
                        Bounds::new(b.origin, gpui::size(px(g0), b.size.height)),
                        Bounds::new(b.origin + point(px(g1), px(0.0)), gpui::size(b.size.width - px(g1), b.size.height)),
                        Bounds::new(b.origin + point(px(g0), px(width)), gpui::size(px(g1 - g0), b.size.height - px(width))),
                    ];
                    for p in pieces {
                        window.with_content_mask(Some(ContentMask { bounds: p }), |window| {
                            window.paint_quad(gpui::quad(b, corners, gpui::transparent_black(), width, col, gpui::BorderStyle::Solid))
                        });
                    }
                }
            }
        }
    }
}

/// Remembers a press so that its release can send `click`
fn f_press(this: &mut FletView, id: ControlId, ev: &gpui::MouseDownEvent) {
    if let Some(f) = this.fields.get_mut(&id) {
        f.press = Some((ev.position, ev.click_count));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_caret_stays_where_it_was_when_letters_become_capitals() {
        let old = "日本 tokyo駅";
        let new = capitalize(old, "words");
        assert_eq!(new, "日本 Tokyo駅");
        for (at, _) in old.char_indices().chain([(old.len(), ' ')]) {
            assert_eq!(same_place(old, at, &new), at);
        }
        // A letter whose capital is two letters
        assert_eq!(same_place("aßb", 3, "ASSB"), 2);
        assert_eq!(same_place("aé", 3, "A"), 1);
    }
}

//! Find and Replace as Euro-Office's left search panel (`SearchPanel.js`,
//! `SearchPanel.template`, the spreadsheet controller `Search.js`): a search box, a replace
//! box, the number of results with the arrows to the previous and the next one, the
//! buttons Replace and Replace All, the collapsible search options (within the sheet, the
//! workbook or a range; by rows or by columns; look in formulas or values; match case;
//! entire cell contents) and the table of the results (sheet, cell, value, formula), a press on
//! a row goes to the cell.

use crate::*;
use gpui::{div, prelude::*, px, SharedString};

/// One place found.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Hit {
    pub sheet: usize,
    pub pos: Pos,
}

/// Where to look.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Within {
    Sheet,
    Workbook,
    Range,
}

/// The state of the panel.
pub(crate) struct SearchPanel {
    pub open: bool,
    /// The replace box and the two buttons are shown
    pub replace: bool,
    pub find: Editor,
    pub repl: Editor,
    pub range: Editor,
    /// The field that takes the keys: 0 find, 1 replace, 2 range
    pub field: u8,
    pub within: Within,
    pub by_cols: bool,
    /// Look in values (false = formulas)
    pub values: bool,
    pub case: bool,
    pub entire: bool,
    pub options_open: bool,
    /// The drop-down that is open: 0 within, 1 search, 2 look in
    pub combo: Option<u8>,
    pub hits: Vec<Hit>,
    /// The result that the cursor is on
    pub cur: Option<usize>,
}

impl Default for SearchPanel {
    fn default() -> Self {
        SearchPanel {
            open: false,
            replace: false,
            find: Editor::new(""),
            repl: Editor::new(""),
            range: Editor::new(""),
            field: 0,
            within: Within::Sheet,
            by_cols: false,
            values: false,
            case: false,
            entire: false,
            options_open: true,
            combo: None,
            hits: Vec::new(),
            cur: None,
        }
    }
}

/// How many results the table draws (Euro-Office says that there are too many beyond this).
const SHOWN: usize = 200;

fn parse_range(t: &str) -> Option<(Pos, Pos)> {
    let t = t.trim().replace('$', "");
    // "Sheet1!A1:B2" is read without its sheet name
    let t = t.rsplit('!').next().unwrap_or("").to_string();
    let mut it = t.split(':');
    let a = Pos::parse(it.next()?)?;
    let b = match it.next() {
        Some(x) => Pos::parse(x)?,
        None => a,
    };
    Some((Pos::new(a.row.min(b.row), a.col.min(b.col)), Pos::new(a.row.max(b.row), a.col.max(b.col))))
}

/// Whether `hay` has `term` as the options say.
fn matches(hay: &str, term: &str, case: bool, entire: bool) -> bool {
    if term.is_empty() {
        return false;
    }
    let (h, t) = if case { (hay.to_string(), term.to_string()) } else { (hay.to_lowercase(), term.to_lowercase()) };
    if entire {
        h == t
    } else {
        h.contains(&t)
    }
}

/// `src` with `term` replaced by `with` (all of it for "entire cell contents").
fn replaced(src: &str, term: &str, with: &str, case: bool, entire: bool) -> String {
    replaced_n(src, term, with, case, entire).0
}

/// [`replaced`] and the number of places that were replaced (Euro-Office counts every
/// occurrence inside a cell, not the cells)
fn replaced_n(src: &str, term: &str, with: &str, case: bool, entire: bool) -> (String, usize) {
    if entire {
        return (with.to_string(), usize::from(matches(src, term, case, true)));
    }
    if case {
        return (src.replace(term, with), if term.is_empty() { 0 } else { src.matches(term).count() });
    }
    // Without the case the places are found in the lower-case copy; the lower-casing of a char
    // may change its length, so the copy is walked by chars
    let low: Vec<char> = src.chars().flat_map(|c| c.to_lowercase()).collect();
    let t: Vec<char> = term.chars().flat_map(|c| c.to_lowercase()).collect();
    let chars: Vec<char> = src.chars().collect();
    if low.len() != chars.len() || t.is_empty() {
        return (src.replace(term, with), if term.is_empty() { 0 } else { src.matches(term).count() });
    }
    let mut out = String::new();
    let mut i = 0;
    let mut n = 0;
    while i < chars.len() {
        if i + t.len() <= low.len() && low[i..i + t.len()] == t[..] {
            out.push_str(with);
            n += 1;
            i += t.len();
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    (out, n)
}

impl Calc {
    /// Opens the panel: Ctrl+F and the search icon without the replace part, Ctrl+H and
    /// Home > Replace with it (Euro-Office switches the mode of the open panel the same way).
    pub(crate) fn sp_show(&mut self, replace: bool) {
        self.sp.replace = replace;
        self.sp.open = true;
        self.left_open = true;
        self.sp_focus = true;
        self.sp.field = 0;
        // The selected text of one cell, or the last term, goes into the box
        if self.sp.find.text().is_empty() {
            if let Some(t) = self.find_term.clone() {
                self.sp.find = Editor::new(&t);
            }
        }
        let n = self.sp.find.text().len();
        self.sp.find.move_to(n, false);
        self.sp_search();
    }

    /// Opens the search panel in the left card, or closes it when it is open
    /// (the find button of the left strip and the command `show-left`).
    pub(crate) fn toggle_search_panel(&mut self) {
        if self.sp.open {
            self.sp_close();
        } else {
            self.commit();
            // Euro-Office's side button opens Find and replace
            self.sp_show(true);
        }
    }

    pub(crate) fn sp_close(&mut self) {
        self.sp.open = false;
        self.sp_focus = false;
        self.sp.combo = None;
        self.left_open = false;
    }

    /// The entry a drop-down of the panel shows (0 within, 1 search, 2 look in).
    fn sp_combo_at(&self, k: u8) -> usize {
        match k {
            0 => match self.sp.within {
                Within::Sheet => 0,
                Within::Workbook => 1,
                Within::Range => 2,
            },
            1 => self.sp.by_cols as usize,
            _ => self.sp.values as usize,
        }
    }

    /// Takes entry `n` of drop-down `k` and searches again.
    fn sp_combo_set(&mut self, k: u8, n: usize) {
        match (k, n) {
            (0, 0) => self.sp.within = Within::Sheet,
            (0, 1) => self.sp.within = Within::Workbook,
            (0, _) => {
                self.sp.within = Within::Range;
                self.sp.field = 2;
                self.sp_focus = true;
            }
            (1, _) => self.sp.by_cols = n == 1,
            _ => self.sp.values = n == 1,
        }
        self.sp_search();
    }

    /// Up and Down while a drop-down of the panel is open take the entry above or below.
    /// Returns false when no drop-down is open.
    pub(crate) fn sp_combo_step(&mut self, down: bool) -> bool {
        let Some(k) = self.sp.combo else { return false };
        let last = if k == 0 { 2 } else { 1 };
        let at = self.sp_combo_at(k);
        let to = if down { (at + 1).min(last) } else { at.saturating_sub(1) };
        if to != at {
            self.sp_combo_set(k, to);
        }
        true
    }

    /// The editor that takes the keys of the panel.
    pub(crate) fn sp_editor(&mut self) -> &mut Editor {
        match self.sp.field {
            1 => &mut self.sp.repl,
            2 => &mut self.sp.range,
            _ => &mut self.sp.find,
        }
    }

    pub(crate) fn sp_editor_ref(&self) -> &Editor {
        match self.sp.field {
            1 => &self.sp.repl,
            2 => &self.sp.range,
            _ => &self.sp.find,
        }
    }

    /// A key typed into a field changed it: the results are made again.
    pub(crate) fn sp_edited(&mut self) {
        if self.sp.field != 1 {
            self.sp_search();
        }
    }

    /// The range of the search when it is a specific range: the cells and None for a bad text.
    fn sp_range(&self) -> Option<(Pos, Pos)> {
        parse_range(self.sp.range.text())
    }

    /// With Within = Sheet and a range of cells selected, Euro-Office searches only the range
    /// (`findInSelection`, WorksheetView.findCellText): not when the selection is one cell or one
    /// merged cell, and not for the whole workbook.
    fn sp_selection(&self) -> Option<(Pos, Pos)> {
        if self.sp.within != Within::Sheet || self.is_large() {
            return None;
        }
        let (a, b) = self.sel_rect();
        if a == b {
            return None;
        }
        let one_merge = self.sheet().merges.iter().any(|(x, y)| *x == a && *y == b);
        (!one_merge).then_some((a, b))
    }

    /// Finds everything again with the options. The results are in the order of the search
    /// (rows or columns). The cursor stays where it is.
    pub(crate) fn sp_search(&mut self) {
        self.sp.hits.clear();
        self.sp.cur = None;
        let term = self.sp.find.text().to_string();
        if term.is_empty() {
            return;
        }
        let sheets: Vec<usize> = match self.sp.within {
            Within::Workbook => (0..self.book.sheets.len()).collect(),
            _ => vec![self.active],
        };
        let range = if self.sp.within == Within::Range { self.sp_range() } else { self.sp_selection() };
        if self.sp.within == Within::Range && range.is_none() {
            return;
        }
        for i in sheets {
            let sh = &self.book.sheets[i];
            let in_range = |p: &Pos| {
                range.is_none_or(|(a, b)| p.row >= a.row && p.row <= b.row && p.col >= a.col && p.col <= b.col)
            };
            let mut found: Vec<Pos> = if sh.data.is_some() {
                // A large table has no cell map: walk its places (the header and the rows)
                // and build the cell of each one as the screen shows it
                let (rows, cols) = sh.extent();
                (0..rows)
                    .flat_map(|r| (0..cols).map(move |c| Pos::new(r, c)))
                    .filter(|p| in_range(p))
                    .filter(|p| {
                        sh.cell_view(*p).is_some_and(|c| matches(&self.sp_hay(&c), &term, self.sp.case, self.sp.entire))
                    })
                    .collect()
            } else {
                sh.cells
                    .iter()
                    .filter(|(p, _)| in_range(p))
                    .filter(|(_, c)| matches(&self.sp_hay(c), &term, self.sp.case, self.sp.entire))
                    .map(|(p, _)| *p)
                    .collect()
            };
            if self.sp.by_cols {
                found.sort_by_key(|p| (p.col, p.row));
            }
            self.sp.hits.extend(found.into_iter().map(|pos| Hit { sheet: i, pos }));
        }
        self.sp_sync_cur();
    }

    /// The text a cell is searched in. A value is searched as it is shown (a date as `2025/8/31`,
    /// a number as `16,000`), as Euro-Office and Excel do; "Formulas" searches the formula of a
    /// formula cell, and what is shown for the others.
    fn sp_hay(&self, c: &Cell) -> String {
        self.sp_hay_in(c, self.sp.values)
    }

    fn sp_hay_in(&self, c: &Cell, values: bool) -> String {
        if values || c.formula.is_none() {
            book::format_value(&c.value, c.fmt.number_format.as_deref(), self.book.date1904)
        } else {
            c.editable()
        }
    }

    /// Marks the result that is under the cursor.
    fn sp_sync_cur(&mut self) {
        self.sp.cur = self
            .sp
            .hits
            .iter()
            .position(|h| h.sheet == self.active && h.pos == self.cursor);
    }

    /// Goes to a result.
    pub(crate) fn sp_goto(&mut self, i: usize) {
        let Some(h) = self.sp.hits.get(i).cloned() else { return };
        if h.sheet != self.active {
            self.active = h.sheet;
            self.sheet_ui.clear();
        }
        // A search in a range of cells keeps the range selected and moves the active cell in it
        let kept = (h.sheet == self.active).then(|| self.sp_selection()).flatten().filter(|(a, b)| {
            (a.row..=b.row).contains(&h.pos.row) && (a.col..=b.col).contains(&h.pos.col)
        });
        if let Some((a, b)) = kept {
            self.sel_box = Some((a, b, self.anchor));
        } else {
            self.anchor = None;
        }
        self.cursor = h.pos;
        self.follow();
        self.sync_input();
        self.sp.cur = Some(i);
        self.find_term = Some(self.sp.find.text().to_string());
    }

    /// The next result after the cursor, or the previous; it wraps round.
    pub(crate) fn sp_step(&mut self, forward: bool) {
        if self.sp.hits.is_empty() {
            self.status = ui::t!("sp_no_text_found").into();
            return;
        }
        let n = self.sp.hits.len();
        let i = match self.sp.cur {
            Some(c) => {
                if forward { (c + 1) % n } else { (c + n - 1) % n }
            }
            None => {
                // From the cursor: the first one after it, or the last one before it
                let key = |h: &Hit| (h.sheet, if self.sp.by_cols { (h.pos.col, h.pos.row) } else { (h.pos.row, h.pos.col) });
                let here = (
                    self.active,
                    if self.sp.by_cols { (self.cursor.col, self.cursor.row) } else { (self.cursor.row, self.cursor.col) },
                );
                if forward {
                    self.sp.hits.iter().position(|h| key(h) > here).unwrap_or(0)
                } else {
                    self.sp.hits.iter().rposition(|h| key(h) < here).unwrap_or(n - 1)
                }
            }
        };
        self.sp_goto(i);
    }

    /// The cell that replaces the one of a result, or `None` when the replacement leaves the text as
    /// it is. Nothing is written.
    fn sp_replacement(&self, h: &Hit) -> Option<(Cell, usize)> {
        let term = self.sp.find.text().to_string();
        let with = self.sp.repl.text().to_string();
        let cell = crate::util::shown(&self.book.sheets[h.sheet], h.pos)?;
        // A value is searched in what is shown, a formula in what was typed; either way the
        // replacement goes into what was typed
        // Replace always works on the formulas, as Euro-Office does (asc_replaceText sets
        // lookIn to Formulas): a formula cell keeps being a formula
        let src = self.sp_hay_in(&cell, false);
        let (dst, n) = replaced_n(&src, &term, &with, self.sp.case, self.sp.entire);
        if dst == src {
            return None;
        }
        let mut new = Cell::input(&dst);
        new.fmt = cell.fmt.clone();
        Some((new, n))
    }

    /// Writes the replacement into one cell of an ordinary sheet. Returns whether it changed.
    fn sp_replace_cell(&mut self, h: &Hit) -> usize {
        let Some((new, n)) = self.sp_replacement(h) else { return 0 };
        self.book.sheets[h.sheet].set(h.pos, new);
        n
    }

    /// Replace: the result under the cursor is replaced and the next one is shown.
    pub(crate) fn sp_replace(&mut self) {
        if self.sheet().protected {
            self.status = ui::t!("sheet_protected_protection_tab").into();
            return;
        }
        if self.sp.hits.is_empty() {
            self.status = ui::t!("sp_no_text_found").into();
            return;
        }
        let i = match self.sp.cur {
            Some(i) => i,
            None => {
                self.sp_step(true);
                return;
            }
        };
        let h = self.sp.hits[i].clone();
        if self.book.sheets[h.sheet].data.is_some() {
            // A large table takes the replacement only when it fits the column
            if let Some((new, _)) = self.sp_replacement(&h) {
                if let Err(why) = self.large_replace(vec![(h.sheet, h.pos, new)]) {
                    self.status = why.into();
                    return;
                }
            }
        } else if self.book.sheets[h.sheet].protected {
            self.status = ui::t!("sheet_protected_protection_tab").into();
            return;
        } else {
            if h.sheet == self.active {
                self.checkpoint();
            } else {
                self.checkpoint_book();
            }
            if self.sp_replace_cell(&h) > 0 {
                recalc_all(&mut self.book);
                self.dirty = true;
            }
        }
        let at = h.pos;
        let sheet = h.sheet;
        self.sp_search();
        // The next result after the place that was replaced
        let n = self.sp.hits.len();
        if n > 0 {
            let next = self
                .sp
                .hits
                .iter()
                .position(|x| (x.sheet, x.pos) > (sheet, at))
                .unwrap_or(0);
            self.sp_goto(next);
        }
        self.sync_input();
    }

    /// Replace All.
    pub(crate) fn sp_replace_all(&mut self) {
        if self.sheet().protected {
            self.status = ui::t!("sheet_protected_protection_tab").into();
            return;
        }
        // Replace All looks in the formulas whatever the panel says
        let values = std::mem::replace(&mut self.sp.values, false);
        self.sp_search();
        self.sp.values = values;
        if self.sp.hits.is_empty() {
            self.status = ui::t!("sp_no_text_found").into();
            return;
        }
        let hits = self.sp.hits.clone();
        // The results on a large table go in together or not at all: the first one that does
        // not fit its column stops the whole replacement, before anything is written
        let mut large: Vec<(usize, Pos, Cell)> = Vec::new();
        let mut rest: Vec<&Hit> = Vec::new();
        // A protected sheet other than the one shown keeps its cells (Euro-Office refuses to
        // change a locked cell); the ones left out are said in the status
        let mut skipped = 0usize;
        for h in &hits {
            if self.book.sheets[h.sheet].protected {
                skipped += self.sp_replacement(h).map_or(0, |(_, n)| n);
            } else if self.book.sheets[h.sheet].data.is_some() {
                if let Some((new, _)) = self.sp_replacement(h) {
                    large.push((h.sheet, h.pos, new));
                }
            } else {
                rest.push(h);
            }
        }
        if let Err(why) = self.large_check_all(&mut large) {
            self.status = why.into();
            return;
        }
        if large.is_empty() && rest.iter().all(|h| h.sheet == self.active) {
            self.checkpoint();
        } else {
            self.checkpoint_book();
        }
        let mut n = 0usize;
        for h in rest {
            n += self.sp_replace_cell(h);
        }
        n += self.large_write_all(large);
        if n > 0 {
            crate::recalc_all(&mut self.book);
            self.dirty = true;
        }
        self.sp_search();
        self.sync_input();
        self.status = if skipped > 0 { ui::tf!("sp_replace_skipped", skipped).into() } else { ui::tf!("sp_replaced", n).into() };
    }

    /// The panel as the left card shows it.
    pub(crate) fn sp_body(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let c = ui::theme::chrome(self.dark, ui::theme::App::Sheet);
        let s = self.ui_scale;
        let sp = &self.sp;
        let field = |which: u8, ed: &Editor, hint: SharedString, cx: &mut Context<Self>| {
            let active = self.sp_focus && sp.field == which;
            let mut text = ed.text().to_string();
            let empty = text.is_empty();
            if active {
                let at = ed.cursor().min(text.len());
                text.insert(at, '|');
            }
            let shown: SharedString = if empty && !active { hint } else { text.into() };
            ui::controls::field(shown, active, true, &c, s)
                .id(SharedString::from(format!("sp-field-{which}")))
                .w_full()
                .cursor_text()
                .text_color(if empty && !active { c.text3 } else { c.text })
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.sp_focus = true;
                    this.sp.field = which;
                    this.sp.combo = None;
                    cx.notify();
                }))
        };
        let label = |t: SharedString| div().text_size(px(s * 11.0)).text_color(c.text).child(t);
        let mut b = div().flex().flex_col().w_full().px(px(s * 15.0)).pt(px(s * 10.0)).gap(px(s * 8.0));
        b = b.child(field(0, &sp.find, ui::t!("sp_find").into(), cx));
        if sp.replace {
            b = b.child(div().mb(px(s * 6.0)).child(field(1, &sp.repl, ui::t!("sp_replace_with").into(), cx)));
        }
        // The number of the results and the two arrows
        let total = sp.hits.len();
        let result_text: SharedString = if sp.find.text().is_empty() || total == 0 {
            ui::t!("sp_no_results").into()
        } else {
            ui::tf!("sp_results", sp.cur.map(|i| i + 1).unwrap_or(0), total).into()
        };
        let nav = |id: &'static str, icon: &'static str, tip: &'static str, fwd: bool, cx: &mut Context<Self>| {
            let hover = c.hover;
            div()
                .id(id)
                .w(px(s * 24.0))
                .h(px(s * 24.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(4.0))
                .cursor_pointer()
                .hover(move |x| x.bg(hover))
                .child(ui::icon(icon, s * 16.0, &c))
                .tooltip(move |_, cx| cx.new(|_| crate::view::Tip(tip.into(), s)).into())
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.sp_step(fwd);
                    cx.notify();
                }))
        };
        b = b.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .mb(px(s * 6.0))
                .child(div().text_size(px(s * 11.0)).text_color(c.text2).child(result_text))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(s * 4.0))
                        .child(nav("sp-back", "btn-arrow-up", ui::t!("sp_prev"), false, cx))
                        .child(nav("sp-next", "btn-arrow-down", ui::t!("sp_next"), true, cx)),
                ),
        );
        if sp.replace {
            let btn = |id: &'static str, text: &'static str, w: f32, all: bool, cx: &mut Context<Self>| {
                let hover = c.hover;
                let d = div()
                    .id(id)
                    .h(px(s * 22.0))
                    .min_w(px(s * w))
                    .px(px(s * 10.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(4.0))
                    .border_1()
                    .border_color(c.control_border)
                    .bg(c.toolbar)
                    .text_size(px(s * 11.0))
                    .text_color(c.text)
                    .child(text);
                // Euro-Office keeps both buttons on; with no result they say so in the status bar
                d.cursor_pointer().hover(move |x| x.bg(hover)).on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        if all { this.sp_replace_all() } else { this.sp_replace() }
                        cx.notify();
                    }),
                )
            };
            b = b.child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(s * 4.0))
                    .mb(px(s * 6.0))
                    .child(btn("sp-replace", ui::t!("sp_replace"), 62.0, false, cx))
                    .child(btn("sp-replace-all", ui::t!("sp_replace_all"), 78.0, true, cx)),
            );
        }
        // The options: a caret and the title, then the three lists
        b = b.child(
            div()
                .id("sp-options")
                .flex()
                .flex_row()
                .items_center()
                .gap(px(s * 6.0))
                .cursor_pointer()
                .child(ui::glyph::glyph(if sp.options_open { ui::glyph::Glyph::Down } else { ui::glyph::Glyph::Right }, s * 8.0, c.icon))
                .child(label(ui::t!("sp_options").into()))
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.sp.options_open = !this.sp.options_open;
                    cx.notify();
                })),
        );
        if sp.options_open {
            let combo = |id: &'static str, k: u8, text: SharedString, cx: &mut Context<Self>| {
                ui::controls::combo(id, text, sp.combo == Some(k), true, &c, s, cx, move |this: &mut Calc, _| {
                    this.sp.combo = if this.sp.combo == Some(k) { None } else { Some(k) };
                })
                .w_full()
            };
            let list = |k: u8, items: Vec<(&'static str, SharedString)>, cx: &mut Context<Self>| {
                let items: Vec<(String, String)> =
                    items.into_iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
                ui::picklist::panel(
                    &ui::picklist::Look {
                        bg: c.toolbar,
                        border: c.border,
                        fg: c.text,
                        dim: c.text2,
                        ghost: c.text3,
                        hover: c.hover,
                        accent: c.accent,
                        scale: s,
                    },
                    None,
                    None,
                    None,
                    &items,
                    self.sp_combo_at(k),
                    |_| ui::picklist::Deco::default(),
                    cx,
                    move |this: &mut Calc, key, _| {
                        let n = match key {
                            "sheet" | "rows" | "formulas" => 0,
                            "range" => 2,
                            _ => 1,
                        };
                        this.sp_combo_set(k, n);
                        this.sp.combo = None;
                    },
                )
            };
            let within = match sp.within {
                Within::Sheet => ui::t!("sp_sheet"),
                Within::Workbook => ui::t!("sp_workbook"),
                Within::Range => ui::t!("sp_specific_range"),
            };
            b = b.child(div().flex().flex_col().gap(px(s * 6.0))
                .child(label(ui::t!("sp_within").into()))
                .child(combo("sp-within", 0, within.into(), cx))
                .children((sp.combo == Some(0)).then(|| list(0, vec![
                    ("sheet", ui::t!("sp_sheet").into()),
                    ("workbook", ui::t!("sp_workbook").into()),
                    ("range", ui::t!("sp_specific_range").into()),
                ], cx))));
            if sp.within == Within::Range {
                let bad = !sp.range.text().is_empty() && self.sp_range().is_none();
                b = b.child(field(2, &sp.range, ui::t!("sp_select_range").into(), cx).when(bad, |d| d.border_color(gpui::rgb(0xd25252))));
            }
            let by = if sp.by_cols { ui::t!("sp_by_columns") } else { ui::t!("sp_by_rows") };
            b = b.child(div().flex().flex_col().gap(px(s * 6.0))
                .child(label(ui::t!("sp_search").into()))
                .child(combo("sp-by", 1, by.into(), cx))
                .children((sp.combo == Some(1)).then(|| list(1, vec![
                    ("rows", ui::t!("sp_by_rows").into()),
                    ("columns", ui::t!("sp_by_columns").into()),
                ], cx))));
            let look = if sp.values { ui::t!("sp_values") } else { ui::t!("sp_formulas") };
            b = b.child(div().flex().flex_col().gap(px(s * 6.0)).mb(px(s * 6.0))
                .child(label(ui::t!("sp_look_in").into()))
                .child(combo("sp-look", 2, look.into(), cx))
                .children((sp.combo == Some(2)).then(|| list(2, vec![
                    ("formulas", ui::t!("sp_formulas").into()),
                    ("values", ui::t!("sp_values").into()),
                ], cx))));
        }
        b = b.child(ui::ribbonw::check_box("sp-case", ui::t!("sp_case"), sp.case, false, &c, s, cx, |this: &mut Calc, on, _| {
            this.sp.case = on;
            this.sp_search();
        }));
        b = b.child(ui::ribbonw::check_box("sp-entire", ui::t!("sp_entire"), sp.entire, false, &c, s, cx, |this: &mut Calc, on, _| {
            this.sp.entire = on;
            this.sp_search();
        }).mb(px(s * 6.0)));
        // The table of the results
        let mut rows = div().flex().flex_col().w_full().mt(px(s * 4.0));
        if !sp.hits.is_empty() {
            let cell = |t: String, w: f32, bold: bool| {
                div().w(px(s * w)).flex_none().px(px(s * 3.0)).whitespace_nowrap().overflow_hidden()
                    .text_size(px(s * 11.0)).text_color(c.text)
                    .when(bold, |d| d.font_weight(gpui::FontWeight::BOLD)).child(SharedString::from(t))
            };
            let head = div().flex().flex_row().h(px(s * 22.0)).items_center().border_b_1().border_color(c.border)
                .child(cell(ui::t!("sp_sheet").to_string(), 52.0, true))
                .child(cell(ui::t!("sp_name").to_string(), 44.0, true))
                .child(cell(ui::t!("sp_cell").to_string(), 36.0, true))
                .child(cell(ui::t!("sp_value").to_string(), 52.0, true))
                .child(cell(ui::t!("sp_formula").to_string(), 52.0, true));
            rows = rows.child(head);
            for (i, h) in sp.hits.iter().take(SHOWN).enumerate() {
                let sh = &self.book.sheets[h.sheet];
                let cl = sh.get(h.pos);
                // The text the cell shows (2025/8/31), as the search reads it, not the stored serial
                let value = cl.map(|x| book::format_value(&x.value, x.fmt.number_format.as_deref(), self.book.date1904)).unwrap_or_default();
                let formula = cl.and_then(|x| x.formula.clone()).map(|f| format!("={f}")).unwrap_or_default();
                // Euro-Office's Name column: the defined name of exactly this cell
                let a1 = h.pos.a1();
                let name = sh
                    .names
                    .iter()
                    .find(|n| n.range.replace('$', "") == a1)
                    .map(|n| n.name.clone())
                    .unwrap_or_default();
                let hover = c.hover;
                let on = sp.cur == Some(i);
                rows = rows.child(
                    div()
                        .id(SharedString::from(format!("sp-hit-{i}")))
                        .flex()
                        .flex_row()
                        .h(px(s * 22.0))
                        .items_center()
                        .cursor_pointer()
                        .when(on, |d| d.bg(c.pressed))
                        .hover(move |d| d.bg(hover))
                        .child(cell(sh.name.clone(), 52.0, false))
                        .child(cell(name, 44.0, false))
                        .child(cell(h.pos.a1(), 36.0, false))
                        .child(cell(value, 52.0, false))
                        .child(cell(formula, 52.0, false))
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.sp_goto(i);
                            cx.notify();
                        })),
                );
            }
            if sp.hits.len() > SHOWN {
                rows = rows.child(div().py(px(s * 4.0)).text_size(px(s * 11.0)).text_color(c.text2).child(ui::t!("sp_too_many")));
            }
        }
        b = b.child(rows);
        // Title row and the body that scrolls
        let hover = c.hover;
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(s * 45.0))
                    .flex_none()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .px(px(s * 12.0))
                    .border_b_1()
                    .border_color(c.border)
                    .child(div().text_size(px(s * 12.0)).font_weight(gpui::FontWeight::BOLD).text_color(c.text).child(if sp.replace { ui::t!("sp_title") } else { ui::t!("sp_find") }))
                    .child(
                        div()
                            .id("sp-close")
                            .w(px(s * 24.0))
                            .h(px(s * 24.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(4.0))
                            .cursor_pointer()
                            .hover(move |d| d.bg(hover))
                            .child(ui::icon("btn-close", s * 16.0, &c))
                            .tooltip(move |_, cx| cx.new(|_| crate::view::Tip(ui::t!("sp_close").into(), s)).into())
                            .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.sp_close();
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div()
                    .id("sp-scroll")
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_y_scroll()
                    .child(b),
            )
            .into_any_element()
    }
}

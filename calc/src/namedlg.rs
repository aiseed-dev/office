//! Euro-Office's windows for named ranges: the name manager (NameManagerDlg.js: every name with
//! its range and scope, New, Edit and Delete), the edit window (NamedRangeEditDlg.js: name, scope
//! and range) and Paste name (NamedRangePasteDlg.js). A name is kept by the sheet it refers to;
//! a name of the workbook is found from every sheet, a name of a sheet only from that sheet.

use crate::form::{header, keep_in_view, list_box, with_caret, Form, FormData};
use crate::*;
use book::DefinedName;
use gpui::{div, prelude::*, px, AnyElement, Context, SharedString};
use ui::theme::Chrome;

const ROWS: usize = 8;

/// A name with the sheet that holds it.
#[derive(Clone, Debug)]
pub(crate) struct Row {
    pub(crate) sheet: usize,
    pub(crate) def: DefinedName,
    /// A table of the sheet (listed by Euro-Office as a name; it cannot be edited or deleted here)
    pub(crate) table: bool,
}

/// The reference as the list shows it: 'Sheet'!$A$1:$B$2
fn show_ref(sheet: &str, r: &str) -> String {
    // A reference with a `$` is shown as it is: its other parts move with the cell
    let abs = |p: &str| -> String {
        match book::Pos::parse(p) {
            Some(p) if !r.contains('$') => format!("${}${}", col_name(p.col), p.row + 1),
            _ => p.to_string(),
        }
    };
    let cells: Vec<String> = r.split(':').map(abs).collect();
    format!("='{}'!{}", sheet, cells.join(":"))
}

pub(crate) struct NameMgr {
    pub(crate) rows: Vec<Row>,
    pub(crate) sel: usize,
    pub(crate) top: usize,
    /// The filter: 0 all, 1 defined names, 2 names of a sheet, 3 names of the workbook, 4 tables
    pub(crate) filter: u8,
    /// The filter list is open
    pub(crate) menu: bool,
}

impl NameMgr {
    pub(crate) fn step(&mut self, down: bool) {
        if self.rows.is_empty() {
            return;
        }
        self.sel = if down { (self.sel + 1).min(self.rows.len() - 1) } else { self.sel.saturating_sub(1) };
        keep_in_view(&mut self.top, self.sel, ROWS);
    }
}

pub(crate) struct NameEdit {
    /// The name that is edited (None for a new one)
    pub(crate) was: Option<Row>,
    /// 0 is the workbook; i + 1 is sheet i
    pub(crate) scope: usize,
    pub(crate) menu: u8,
    pub(crate) warn: Option<String>,
    pub(crate) parent: Option<Box<(NameMgr, Vec<Editor>)>>,
}

impl NameEdit {
    pub(crate) fn editor_of(&self, slot: usize) -> usize {
        match slot {
            0 => 0,
            2 => 1,
            _ => 2,
        }
    }

    pub(crate) fn next_slot(&self, now: usize, back: bool) -> usize {
        if back { (now + 2) % 3 } else { (now + 1) % 3 }
    }

    pub(crate) fn step(&mut self, slot: usize, down: bool, sheets: usize) {
        if slot == 1 {
            self.scope = if down { (self.scope + 1).min(sheets) } else { self.scope.saturating_sub(1) };
        }
    }
}

pub(crate) struct NamePaste {
    pub(crate) names: Vec<String>,
    pub(crate) sel: usize,
    pub(crate) top: usize,
}

impl NamePaste {
    pub(crate) fn step(&mut self, down: bool) {
        if self.names.is_empty() {
            return;
        }
        self.sel = if down { (self.sel + 1).min(self.names.len() - 1) } else { self.sel.saturating_sub(1) };
        keep_in_view(&mut self.top, self.sel, 7);
    }
}

impl Calc {
    fn all_names(&self) -> Vec<Row> {
        self.book.sheets.iter().enumerate()
            .flat_map(|(i, s)| s.names.iter().map(move |d| Row { sheet: i, def: d.clone(), table: false }))
            .collect()
    }

    /// The rows of the name manager for a filter (Euro-Office's list also shows the tables).
    fn manager_rows(&self, filter: u8) -> Vec<Row> {
        let names = self.all_names().into_iter().filter(|r| match filter {
            2 => r.def.scoped,
            3 => !r.def.scoped,
            4 => false,
            _ => true,
        });
        let tables = self.book.sheets.iter().enumerate().flat_map(|(i, s)| {
            s.tables.iter().map(move |t| Row {
                sheet: i,
                // Euro-Office lists the data of the table: without the header and the totals row
                def: DefinedName::new(
                    t.name.clone(),
                    format!(
                        "{}:{}",
                        Pos::new(t.a.row + u32::from(t.header), t.a.col).a1(),
                        Pos::new(t.b.row.saturating_sub(u32::from(t.totals)), t.b.col).a1()
                    ),
                ),
                table: true,
            })
        });
        // Euro-Office lists the tables first
        let mut rows: Vec<Row> = Vec::new();
        if filter == 0 || filter == 4 {
            rows.extend(tables);
        }
        rows.extend(names);
        rows
    }

    pub(crate) fn open_name_manager(&mut self) {
        self.commit();
        self.close_menus();
        self.form = Some(Form {
            eds: vec![Editor::new("")],
            focus: 0,
            data: FormData::NameMgr(NameMgr { rows: self.manager_rows(0), sel: 0, top: 0, filter: 0, menu: false }),
        });
    }

    pub(crate) fn open_name_paste(&mut self) {
        let mut names: Vec<String> = self.all_names().into_iter()
            .filter(|r| !r.def.scoped || r.sheet == self.active)
            .map(|r| r.def.name)
            .collect();
        names.extend(self.sheet().tables.iter().map(|t| t.name.clone()));
        if names.is_empty() {
            self.status = ui::t!("no_names_yet_formulas").into();
            return;
        }
        self.close_menus();
        self.form = Some(Form {
            eds: vec![Editor::new("")],
            focus: 0,
            data: FormData::NamePaste(NamePaste { names, sel: 0, top: 0 }),
        });
    }

    pub(crate) fn name_paste_ok(&mut self, d: NamePaste) {
        let Some(name) = d.names.get(d.sel).cloned() else { return };
        if self.input.text().is_empty() {
            self.input = Editor::new("=");
        }
        self.input.insert(&name);
        self.edit_armed = true;
        self.status = ui::tf!("put_formula", name).into();
    }

    /// New or Edit of the manager.
    pub(crate) fn name_manager_act(&mut self, act: u8) {
        let Some(Form { data: FormData::NameMgr(m), .. }) = self.form.as_mut() else { return };
        match act {
            2 => {
                // Delete
                if m.sel < m.rows.len() && !m.rows[m.sel].table {
                    let row = m.rows.remove(m.sel);
                    m.sel = m.sel.min(m.rows.len().saturating_sub(1));
                    self.checkpoint();
                    self.book.sheets[row.sheet].names.retain(|d| *d != row.def);
                    recalc_book(&mut self.book, self.active);
                    self.dirty = true;
                    // The list shows the names of the book as they are now
                    let filter = match self.form.as_ref() {
                        Some(Form { data: FormData::NameMgr(m), .. }) => m.filter,
                        _ => 0,
                    };
                    let rows = self.manager_rows(filter);
                    if let Some(Form { data: FormData::NameMgr(m), .. }) = self.form.as_mut() {
                        m.rows = rows;
                        m.sel = m.sel.min(m.rows.len().saturating_sub(1));
                    }
                }
            }
            a => {
                if a == 1 && m.sel >= m.rows.len() {
                    return;
                }
                let was = (a == 1).then(|| m.rows[m.sel].clone());
                let Some(Form { eds, data: FormData::NameMgr(m), .. }) = self.form.take() else { return };
                self.open_name_edit(was, Some(Box::new((m, eds))));
            }
        }
    }

    pub(crate) fn open_name_edit(&mut self, was: Option<Row>, parent: Option<Box<(NameMgr, Vec<Editor>)>>) {
        let (name, range, scope) = match &was {
            Some(r) => (
                r.def.name.clone(),
                show_ref(&self.book.sheets[r.sheet].name, &r.def.range),
                if r.def.scoped { r.sheet + 1 } else { 0 },
            ),
            None => {
                let (a, b) = self.sel_rect();
                let r = if a == b { a.a1() } else { format!("{}:{}", a.a1(), b.a1()) };
                (String::new(), show_ref(&self.sheet().name, &r), 0)
            }
        };
        self.form = Some(Form {
            eds: vec![Editor::new(&name), Editor::new(&range), Editor::new("")],
            focus: 0,
            data: FormData::NameEdit(NameEdit { was, scope, menu: 0, warn: None, parent }),
        });
    }

    /// Reads "='Sheet 1'!$A$1:$B$2", "Sheet1!A1" or "A1:B2" into (sheet, range).
    fn parse_ref(&self, text: &str, home: usize) -> Option<(usize, String)> {
        let t = text.trim().trim_start_matches('=').trim();
        let (sheet, cells) = match t.rsplit_once('!') {
            Some((s, c)) => {
                let s = s.trim().trim_matches('\'').replace("''", "'");
                (self.book.sheets.iter().position(|x| x.name == s)?, c)
            }
            None => (home, t),
        };
        let cells = cells.replace('$', "");
        let mut it = cells.split(':');
        let a = book::Pos::parse(it.next()?.trim())?;
        let b = match it.next() {
            Some(x) => book::Pos::parse(x.trim())?,
            None => a,
        };
        if it.next().is_some() {
            return None;
        }
        Some((sheet, if a == b { a.a1() } else { format!("{}:{}", a.a1(), b.a1()) }))
    }

    pub(crate) fn name_edit_ok(&mut self, mut d: NameEdit, eds: Vec<Editor>) {
        let name = eds[0].text().trim().to_string();
        let home = d.was.as_ref().map(|r| r.sheet).unwrap_or(self.active);
        let bad = |this: &mut Self, mut d: NameEdit, eds: Vec<Editor>, msg: String, slot: usize| {
            d.warn = Some(msg);
            this.form = Some(Form { eds, focus: slot, data: FormData::NameEdit(d) });
        };
        let ok_name = !name.is_empty()
            && name.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_' || c == '\\')
            && !name.contains([' ', '!', ':', '\'', '"', ',', ';'])
            && book::Pos::parse(&name).is_none();
        if !ok_name {
            return bad(self, d, eds, ui::t!("nm_invalid_name").to_string(), 0);
        }
        let Some((sheet, mut range)) = self.parse_ref(eds[1].text(), home) else {
            return bad(self, d, eds, ui::t!("nm_invalid_range").to_string(), 2);
        };
        // A reference that was not touched keeps the parts that move with the cell
        if let Some(w) = d.was.as_ref().filter(|w| !w.table && eds[1].text() == show_ref(&self.book.sheets[w.sheet].name, &w.def.range)) {
            range = w.def.range.clone();
        }
        // A table row: the name is the table's name and the range is its data
        if let Some(w) = d.was.as_ref().filter(|w| w.table) {
            let sh = w.sheet;
            let (nsheet, nrange) = (sheet, range.clone());
            let clash = self.book.sheets.iter().flat_map(|s| s.tables.iter()).any(|t| t.name.eq_ignore_ascii_case(&name) && t.name != w.def.name);
            if clash || self.all_names().iter().any(|r| r.def.name.eq_ignore_ascii_case(&name)) {
                return bad(self, d, eds, ui::t!("nm_name_exists").to_string(), 0);
            }
            if nsheet != sh {
                return bad(self, d, eds, ui::t!("nm_invalid_range").to_string(), 2);
            }
            let (a, b) = match nrange.split_once(':') {
                Some((a, b)) => (book::Pos::parse(a), book::Pos::parse(b)),
                None => (book::Pos::parse(&nrange), book::Pos::parse(&nrange)),
            };
            let (Some(a), Some(b)) = (a, b) else {
                return bad(self, d, eds, ui::t!("nm_invalid_range").to_string(), 2);
            };
            self.checkpoint();
            if let Some(t) = self.book.sheets[sh].tables.iter_mut().find(|t| t.name == w.def.name) {
                t.name = name;
                t.a = Pos::new(a.row.saturating_sub(u32::from(t.header)), a.col);
                t.b = Pos::new(b.row + u32::from(t.totals), b.col);
            }
            recalc_book(&mut self.book, self.active);
            self.dirty = true;
            match d.parent.take() {
                Some(p) => {
                    let (mut m, meds) = *p;
                    m.rows = self.manager_rows(m.filter);
                    self.form = Some(Form { eds: meds, focus: 0, data: FormData::NameMgr(m) });
                }
                None => self.status = ui::t!("nm_saved").into(),
            }
            return;
        }
        // The same name in the same scope is another name already
        let scoped = d.scope > 0;
        let holder = if scoped { d.scope - 1 } else { sheet };
        let clash = self.all_names().into_iter().any(|r| {
            r.def.name.eq_ignore_ascii_case(&name)
                && Some(&r.def) != d.was.as_ref().map(|w| &w.def)
                && if scoped { r.def.scoped && r.sheet == holder } else { !r.def.scoped }
        });
        if clash {
            return bad(self, d, eds, ui::t!("nm_name_exists").to_string(), 0);
        }
        self.checkpoint();
        if let Some(w) = &d.was {
            self.book.sheets[w.sheet].names.retain(|x| *x != w.def);
        }
        self.book.sheets[holder].names.push(DefinedName { name, range, scoped });
        recalc_book(&mut self.book, self.active);
        self.dirty = true;
        match d.parent.take() {
            Some(p) => {
                let (mut m, meds) = *p;
                m.rows = self.manager_rows(m.filter);
                self.form = Some(Form { eds: meds, focus: 0, data: FormData::NameMgr(m) });
            }
            None => self.status = ui::t!("nm_saved").into(),
        }
    }

    pub(crate) fn name_edit_cancel(&mut self, d: NameEdit) {
        if let Some(p) = d.parent {
            let (mut m, eds) = *p;
            m.rows = self.manager_rows(m.filter);
            self.form = Some(Form { eds, focus: 0, data: FormData::NameMgr(m) });
        }
    }

    pub(crate) fn name_edit_view(&self, d: &NameEdit, f: &Form, ch: &Chrome, us: f32, cx: &mut Context<Self>) -> AnyElement {
        let ch = *ch;
        let focus = f.focus;
        let scope_label: SharedString = if d.scope == 0 { ui::t!("nm_workbook").to_string() } else {
            self.book.sheets.get(d.scope - 1).map(|s| s.name.clone()).unwrap_or_default()
        }.into();
        let field = |id: &'static str, slot: usize, ed: usize, cx: &mut Context<Self>| {
            div().id(id).w_full()
                .child(ui::controls::field(with_caret(&f.eds[ed], focus == slot), focus == slot, true, &ch, us))
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    if let Some(Form { data: FormData::NameEdit(d), focus, .. }) = this.form.as_mut() {
                        *focus = slot;
                        d.menu = 0;
                    }
                    cx.notify();
                }))
        };
        let mut body = div().p(px(us * 16.0)).min_h(px(us * 190.0)).flex().flex_col().gap(px(us * 8.0))
            .child(header(&ch, us, ui::t!("nm_name")))
            .child(field("nme-name", 0, 0, cx))
            .child(header(&ch, us, ui::t!("nm_scope")))
            .child(ui::controls::combo("nme-scope", scope_label, focus == 1, true, &ch, us, cx, |this, _| {
                if let Some(Form { data: FormData::NameEdit(d), focus, .. }) = this.form.as_mut() {
                    *focus = 1;
                    d.menu = if d.menu == 1 { 0 } else { 1 };
                }
            }))
            .child(header(&ch, us, ui::t!("nm_range")))
            .child(field("nme-range", 2, 1, cx));
        if let Some(w) = &d.warn {
            body = body.child(div().text_size(px(us * 11.0)).text_color(ch.primary).child(SharedString::from(w.clone())));
        }
        let look = ui::picklist::Look {
            bg: ch.toolbar, border: ch.border, fg: ch.text, dim: ch.text2, ghost: ch.text3,
            hover: ch.hover, accent: ch.accent, scale: us,
        };
        let overlay: Option<AnyElement> = (d.menu == 1).then(|| {
            let items: Vec<(String, String)> = std::iter::once((0.to_string(), ui::t!("nm_workbook").to_string()))
                .chain(self.book.sheets.iter().enumerate().map(|(i, s)| ((i + 1).to_string(), s.name.clone())))
                .collect();
            ui::picklist::panel(&look,
                Some(&ui::picklist::Place { x: us * 17.0, at: us * (crate::dlg::HEAD + 16.0 + 16.0 + 22.0 + 8.0 + 16.0 + 22.0), up: false,
                    max_h: 160.0 * us, width: ui::picklist::Width::Fixed(us * 346.0), grid: None }),
                None, None, &items, d.scope, |_| ui::picklist::Deco::default(), cx,
                move |this: &mut Calc, key, _| {
                    if let Some(Form { data: FormData::NameEdit(d), .. }) = this.form.as_mut() {
                        d.scope = key.parse().unwrap_or(0);
                        d.menu = 0;
                    }
                }).into_any_element()
        });
        crate::form::dialog(&ch, us, 380.0, if d.was.is_some() { ui::t!("nm_title_edit") } else { ui::t!("nm_title_new") }, cx, body, overlay)
    }

    pub(crate) fn name_manager_view(&self, m: &NameMgr, ch: &Chrome, us: f32, cx: &mut Context<Self>) -> AnyElement {
        let ch = *ch;
        // Euro-Office: Edit works on a table too, Delete does not
        let has_row = m.rows.get(m.sel).is_some();
        let on_row = m.rows.get(m.sel).is_some_and(|r| !r.table);
        // Euro-Office's buttons: 80 px, plain; Edit and Delete are off on a table
        let btn = |id: &'static str, label: &'static str, act: u8, enabled: bool, cx: &mut Context<Self>| {
            let b = crate::dlg::plain(&ch, us, id, label).w(px(us * 80.0)).px(px(us * 6.0))
                .font_weight(gpui::FontWeight::NORMAL);
            if !enabled {
                return b.opacity(ch.disabled_opacity);
            }
            b.on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.name_manager_act(act);
                cx.notify();
            }))
        };
        let filters = [
            ui::t!("nm_filter_all"),
            ui::t!("nm_filter_names"),
            ui::t!("nm_filter_sheet"),
            ui::t!("nm_filter_workbook"),
            ui::t!("nm_filter_tables"),
        ];
        let combo = ui::controls::combo("nmm-filter", filters[m.filter as usize], m.menu, true, &ch, us, cx, |this: &mut Calc, _| {
            if let Some(Form { data: FormData::NameMgr(m), .. }) = this.form.as_mut() {
                m.menu = !m.menu;
            }
        })
        .w(px(us * 180.0));
        // The columns of Euro-Office's list: name 175, scope 120, data range
        let head_cell = |w: Option<f32>, t: SharedString| {
            let d = div().whitespace_nowrap().overflow_hidden().child(t);
            match w { Some(w) => d.w(px(us * w)).flex_none(), None => d.flex_1() }
        };
        let mut list = div().id("nmm-list").w_full().h(px(us * 190.0)).flex().flex_col().overflow_hidden()
            .border_1().border_color(ch.input_focus).rounded(px(4.0)).bg(ch.toolbar)
            .child(div().h(px(us * 25.0)).flex_none().flex().flex_row().items_center().px(px(us * 6.0))
                .border_b_1().border_color(ch.divider).text_size(px(us * 11.0)).text_color(ch.text2)
                .child(head_cell(Some(175.0), ui::t!("nm_names").into()))
                .child(head_cell(Some(120.0), ui::t!("nm_scope").into()))
                .child(head_cell(None, ui::t!("nm_range").into())));
        if m.rows.is_empty() {
            let t = if m.filter == 0 { ui::t!("nm_empty") } else { ui::t!("nm_no_match") };
            list = list.child(div().p(px(us * 12.0)).text_size(px(us * 11.0)).text_color(ch.text2).child(t));
        }
        let rows_shown = 6usize;
        for (i, r) in m.rows.iter().enumerate().skip(m.top).take(rows_shown) {
            let on = i == m.sel;
            let scope = if r.def.scoped { self.book.sheets[r.sheet].name.clone() } else { ui::t!("nm_workbook").to_string() };
            let range = {
                let abs = |p: &str| -> String {
                    match book::Pos::parse(p) {
                        Some(p) if !r.def.range.contains('$') => format!("${}${}", col_name(p.col), p.row + 1),
                        _ => p.to_string(),
                    }
                };
                let cells: Vec<String> = r.def.range.split(':').map(abs).collect();
                format!("{}!{}", self.book.sheets[r.sheet].name, cells.join(":"))
            };
            list = list.child(
                div().id(SharedString::from(format!("nmm-r{i}"))).h(px(us * 31.0)).flex_none().flex().flex_row().items_center().px(px(us * 6.0))
                    .text_size(px(us * 11.0)).cursor_pointer().border_b_1().border_color(ch.divider)
                    .when(on, |d| d.bg(ch.pressed))
                    // Euro-Office indents the names by the room of an icon
                    .child(div().w(px(us * 25.0)).flex_none())
                    .child(head_cell(Some(150.0), r.def.name.clone().into()))
                    .child(head_cell(Some(120.0), scope.into()))
                    .child(head_cell(None, range.into()))
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, e: &gpui::MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        if let Some(Form { data: FormData::NameMgr(m), .. }) = this.form.as_mut() {
                            m.sel = i;
                            m.menu = false;
                        }
                        if e.click_count >= 2 {
                            this.name_manager_act(1);
                        }
                        cx.notify();
                    })),
            );
        }
        let body = div().p(px(us * 16.0)).pb(px(us * 10.0)).flex().flex_col().gap(px(us * 8.0))
            .child(div().flex().flex_row().items_end().justify_between()
                .child(div().flex().flex_col().child(header(&ch, us, ui::t!("nm_filter"))).child(combo))
                .child(div().flex().flex_row().gap(px(us * 8.0))
                    .child(btn("nmm-new", ui::t!("nm_new"), 0, true, cx))
                    .child(btn("nmm-edit", ui::t!("nm_edit"), 1, has_row, cx))
                    .child(btn("nmm-del", ui::t!("nm_delete"), 2, on_row, cx))))
            .child(list);
        let overlay: Option<AnyElement> = m.menu.then(|| {
            let items: Vec<(String, String)> = filters.iter().enumerate().map(|(i, t)| (i.to_string(), t.to_string())).collect();
            ui::picklist::panel(
                &ui::picklist::Look { bg: ch.toolbar, border: ch.border, fg: ch.text, dim: ch.text2, ghost: ch.text3, hover: ch.hover, accent: ch.accent, scale: us },
                Some(&ui::picklist::Place { x: us * 17.0, at: us * (crate::dlg::HEAD + 16.0 + 16.0 + 22.0), up: false, max_h: 160.0 * us, width: ui::picklist::Width::Fixed(us * 180.0), grid: None }),
                None, None, &items, m.filter as usize, |_| ui::picklist::Deco::default(), cx,
                move |this: &mut Calc, key, _| {
                    let f: u8 = key.parse().unwrap_or(0);
                    let rows = this.manager_rows(f);
                    if let Some(Form { data: FormData::NameMgr(m), .. }) = this.form.as_mut() {
                        m.filter = f;
                        m.rows = rows;
                        m.sel = 0;
                        m.top = 0;
                        m.menu = false;
                    }
                },
            ).into_any_element()
        });
        // Close is the one button of the window
        let close = crate::dlg::plain(&ch, us, "nmm-close", ui::t!("nm_close")).on_mouse_down(gpui::MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                this.form_cancel();
                cx.notify();
            }));
        let x = div().id("frm-x").on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
            cx.stop_propagation();
            this.form_cancel();
            cx.notify();
        }));
        crate::dlg::overlay()
            .child(crate::dlg::frame(&ch, us, 542.0, ui::t!("nm_title"), x).relative()
                .child(body)
                .child(div().pb(px(us * 15.0)).flex().justify_center().child(close))
                .children(overlay))
            .into_any_element()
    }

    pub(crate) fn name_paste_view(&self, d: &NamePaste, ch: &Chrome, us: f32, cx: &mut Context<Self>) -> AnyElement {
        let ch = *ch;
        let body = div().p(px(us * 16.0)).min_h(px(us * 200.0)).flex().flex_col().gap(px(us * 8.0))
            .child(header(&ch, us, ui::t!("nm_names")))
            .child(list_box(&ch, us, "nmp-list", &d.names, Some(d.sel), d.top, 7, 22.0, true, cx,
                |this, i| {
                    if let Some(Form { data: FormData::NamePaste(d), .. }) = this.form.as_mut() {
                        d.sel = i;
                    }
                },
                |this, down| {
                    if let Some(Form { data: FormData::NamePaste(d), .. }) = this.form.as_mut() {
                        let n = d.names.len();
                        d.top = if down { (d.top + 1).min(n.saturating_sub(7)) } else { d.top.saturating_sub(1) };
                    }
                }));
        crate::form::dialog(&ch, us, 300.0, ui::t!("nm_paste_title"), cx, body, None)
    }
}

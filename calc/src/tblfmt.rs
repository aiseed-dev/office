//! Home > Format as Table of Euro-Office (`Toolbar.js`: the gallery `mnuTableTemplatePicker`,
//! `_setTableFormat`; `TableOptionsDialog.js`: the Create Table window). The gallery shows the
//! 60 table styles of ECMA-376 (Light 1-21, Medium 1-28, Dark 1-11), each as a picture of a
//! small table, in 7 columns under the group names. A style chosen with the cursor in a table
//! sets the style of that table; otherwise the Create Table window asks for the range and
//! whether its first row is the headings, and the table is made.

use crate::form::{with_caret, Form, FormData};
use crate::*;
use gpui::{div, px, AnyElement, Context, SharedString};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use ui::theme::Chrome;

const COLS: usize = 7;
const THUMB_W: f32 = 60.0;
const THUMB_H: f32 = 44.0;
const GAP: f32 = 8.0;

/// (group name key, style name prefix, number of styles)
const GROUPS: [(&str, u32); 3] = [("TableStyleLight", 21), ("TableStyleMedium", 28), ("TableStyleDark", 11)];

/// The heading of a group
fn group_name(g: usize) -> &'static str {
    match g {
        0 => ui::t!("tbl_group_light"),
        1 => ui::t!("tbl_group_medium"),
        _ => ui::t!("tbl_group_dark"),
    }
}

/// The style Euro-Office gives a new table (`asc_getDefaultTableStyle`)
pub(crate) const DEFAULT_STYLE: &str = "TableStyleMedium2";

/// The window Create Table: what the user decides besides the range (the field)
pub(crate) struct CreateTableDlg {
    pub(crate) style: String,
    /// The first row is the headings (the Title check box)
    pub(crate) title: bool,
    /// The text under the field when the range cannot be read
    pub(crate) bad_range: bool,
}

impl CreateTableDlg {
    pub(crate) fn editor_of(&self, _slot: usize) -> usize {
        0
    }
}

/// One cell of a picture: the fill, the colour of the dash, and the lines
#[derive(Clone, Copy, Default)]
struct Spot {
    fill: Option<u32>,
    ink: u32,
    top: Option<u32>,
    bottom: Option<u32>,
    left: Option<u32>,
    right: Option<u32>,
}

type Thumb = Rc<Vec<Vec<Spot>>>;

thread_local! {
    static THUMBS: RefCell<HashMap<String, Thumb>> = RefCell::new(HashMap::new());
}

fn hex(s: &str) -> Option<u32> {
    u32::from_str_radix(s.trim_start_matches('#').get(s.trim_start_matches('#').len().saturating_sub(6)..)?, 16).ok()
}

/// The picture of a style: a table of 5 rows and 5 columns with a header row and banded rows,
/// worked out from the style as the sheet draws it
fn thumb(name: &str, theme: &[String]) -> Thumb {
    THUMBS.with(|m| {
        m.borrow_mut()
            .entry(format!("{name}|{}", theme.join(",")))
            .or_insert_with(|| {
                let t = book::TableDef {
                    style: Some(name.to_string()),
                    a: Pos::new(0, 0),
                    b: Pos::new(4, 4),
                    header: true,
                    banded_rows: true,
                    ..Default::default()
                };
                let mut rows = Vec::new();
                for r in 0..5 {
                    let mut row = Vec::new();
                    for c in 0..5 {
                        let l = book::table_style::table_look(&t, theme, Pos::new(r, c)).unwrap_or_default();
                        let edge = |e: Option<book::Edge>| e.filter(|e| e.on).map(|e| e.color.unwrap_or(0));
                        row.push(Spot {
                            fill: l.fill.as_deref().and_then(hex),
                            ink: l.color.as_deref().and_then(hex).unwrap_or(0),
                            top: edge(l.top),
                            bottom: edge(l.bottom),
                            left: edge(l.left),
                            right: edge(l.right),
                        });
                    }
                    rows.push(row);
                }
                Rc::new(rows)
            })
            .clone()
    })
}

/// The styles of the gallery in its order: (name, group index, number in the group)
pub(crate) fn styles() -> Vec<(String, usize, u32)> {
    GROUPS.iter().enumerate().flat_map(|(g, (prefix, n))| (1..=*n).map(move |i| (format!("{prefix}{i}"), g, i))).collect()
}

/// The words of a tooltip: "Table style Light 1"
fn tip(group: usize, n: u32) -> String {
    let word: &str = match group {
        0 => ui::t!("tbl_style_light"),
        1 => ui::t!("tbl_style_medium"),
        _ => ui::t!("tbl_style_dark"),
    };
    format!("{word} {n}")
}

impl Calc {
    /// Opens the gallery under the button (the Format as Table list)
    pub(crate) fn open_table_gallery(&mut self) {
        let at = self.pop_anchor();
        self.pick_kind = "table-style";
        self.pick_note = None;
        self.pick = Some((styles().into_iter().map(|(n, g, i)| (n, tip(g, i))).collect(), at));
    }

    /// The table that holds the whole selection, if there is one
    fn table_of_selection(&self) -> Option<usize> {
        let (a, b) = self.sel_rect();
        self.sheet().tables.iter().position(|t| t.contains(a) && t.contains(b))
    }

    /// A style was chosen in the gallery (or the Insert tab's Table button asked for the default
    /// one): inside a table the style of the table changes at once, as one step of Undo; otherwise
    /// the Create Table window opens
    pub(crate) fn table_style_chosen(&mut self, name: &str) {
        self.close_pick();
        self.commit();
        if let Some(i) = self.table_of_selection() {
            self.checkpoint();
            self.sheet_mut().tables[i].style = Some(name.to_string());
            self.dirty = true;
            let t = &self.sheet().tables[i];
            self.status = ui::tf!("turned_into_table_can", t.a.a1(), t.b.a1(), name).into();
            return;
        }
        self.open_create_table(name);
    }

    /// Opens the Create Table window for the selection: one cell is the block of filled cells
    /// around it, and a range inside the filter is the range of the filter
    /// (`getAddFormatTableOptions`)
    pub(crate) fn open_create_table(&mut self, name: &str) {
        self.select_current_region();
        let (a, b) = self.sel_rect();
        let (a, b) = match self.filters().find(|f| f.range.0.row <= a.row && f.range.0.col <= a.col && f.range.1.row >= b.row && f.range.1.col >= b.col) {
            Some(f) => f.range,
            _ => (a, b),
        };
        let title = self.sheet().first_row_is_title(a, b);
        self.close_menus();
        self.form = Some(Form {
            eds: vec![Editor::new(&abs_range(a, b))],
            focus: 0,
            data: FormData::CreateTable(CreateTableDlg { style: name.to_string(), title, bad_range: false }),
        });
    }

    /// OK of the Create Table window
    pub(crate) fn create_table_ok(&mut self, mut d: CreateTableDlg, eds: Vec<Editor>) {
        let reopen = |this: &mut Self, d: CreateTableDlg, eds: Vec<Editor>| {
            this.form = Some(Form { eds, focus: 0, data: FormData::CreateTable(d) });
        };
        let Some((a, b)) = parse_range(eds[0].text()) else {
            d.bad_range = true;
            reopen(self, d, eds);
            return;
        };
        // The AutoFilter of the sheet (a table has its own filter, which is a table)
        let filter = self.book.sheets[self.active].filter.as_ref().map(|f| (f.a, f.b));
        if self.sheet().table_range_conflict(a, b, filter) {
            self.warn(ui::t!("tbl_err_range"));
            reopen(self, d, eds);
            return;
        }
        self.create_table(a, b, &d.style, d.title);
    }

    /// Makes the table (one step of Undo): without the Title check the first row of the table is
    /// a new row of headings, the data moves one row down (the cells below it too when they are
    /// not empty); a heading that is empty or taken is named as Euro-Office names it
    pub(crate) fn create_table(&mut self, a: Pos, b: Pos, style: &str, title: bool) {
        self.checkpoint_book();
        let si = self.active;
        let (mut a, mut b) = (a, b);
        // A merged area in the range is unmerged
        self.book.sheets[si].merges.retain(|(x, y)| !(x.row <= b.row && y.row >= a.row && x.col <= b.col && y.col >= a.col));
        if !title {
            let below_empty = (a.col..=b.col).all(|c| self.sheet().get(Pos::new(b.row + 1, c)).is_none_or(|x| x.value.is_empty() && x.formula.is_none()));
            if !below_empty {
                let _ = self.book.insert_cells_at(si, Pos::new(b.row + 1, a.col), Pos::new(b.row + 1, b.col), false);
            }
            book::retarget_refs(&mut self.book, si, a, b, si, 1, 0);
            self.book.sheets[si].move_range_keep_refs(a, b, 1, 0);
            b.row += 1;
        }
        // The names of the columns are the headings; what is empty or taken is written
        let word = ui::tf!("column", "").trim().to_string();
        let heads: Vec<String> = (a.col..=b.col)
            .map(|c| self.sheet().get(Pos::new(a.row, c)).map(|x| x.value.display()).unwrap_or_default())
            .collect();
        let names = book::tablemake::column_names(&heads, &word);
        for (k, (old, new)) in heads.iter().zip(&names).enumerate() {
            if old != new {
                let p = Pos::new(a.row, a.col + k as u32);
                let mut cell = self.sheet().cell_or_line(p);
                cell.formula = None;
                cell.value = book::Value::Text(new.clone());
                self.book.sheets[si].set(p, cell);
            }
        }
        let used: Vec<String> = self.book.sheets.iter().flat_map(|s| s.tables.iter().map(|t| t.name.to_lowercase())).collect();
        let prefix = ui::t!("table_word");
        let name = (1..).map(|i| format!("{prefix}{i}")).find(|n| !used.contains(&n.to_lowercase())).expect("endless");
        // A filter that the table covers is the table's own now
        let covered = |f: &AutoFilter| f.range.0.row >= a.row && f.range.1.row <= b.row && f.range.0.col >= a.col && f.range.1.col <= b.col;
        if self.auto_filter.as_ref().is_some_and(covered) {
            self.drop_focused_filter();
        }
        self.more_filters.retain(|f| !covered(f));
        a.row = a.row.min(b.row);
        self.book.sheets[si].tables.push(book::TableDef {
            name,
            style: Some(style.to_string()),
            a,
            b,
            ..Default::default()
        });
        let i = self.book.sheets[si].tables.len() - 1;
        self.apply_table_filter(i);
        recalc_book(&mut self.book, si);
        self.anchor = (a != b).then_some(b);
        self.cursor = a;
        self.sync_input();
        self.dirty = true;
        self.status = ui::tf!("turned_into_table_header", a.a1(), b.a1()).into();
    }

    /// The gallery: the groups with their names and the pictures, 7 in a row
    pub(crate) fn table_gallery_panel(&self, vx: f32, vy: f32, chrome: &Chrome, us: f32, cx: &mut Context<Self>) -> AnyElement {
        let chrome = *chrome;
        let items = self.pick.as_ref().map(|(i, _)| i.clone()).unwrap_or_default();
        let width = us * (COLS as f32 * (THUMB_W + GAP) + 24.0);
        let rows: usize = GROUPS.iter().map(|(_, n)| (*n as usize).div_ceil(COLS)).sum();
        let want_h = rows as f32 * (THUMB_H + GAP) * us + GROUPS.len() as f32 * 26.0 * us + 24.0 * us;
        let (pane_x, pane_y, room_w, room_h) = self.root_pane();
        let wx = (vx + pane_x).min(room_w - width - 8.0).max(0.0);
        let (up, at, max_h) = pop_place(self.pop_top.get() + pane_y, vy + pane_y, want_h, room_h);
        let current = self.table_of_selection().and_then(|i| self.sheet().tables[i].style.clone());
        let theme = self.book.theme.clone();
        let mut p = div()
            .id("pick-list")
            .absolute()
            .left(px(wx))
            .w(px(width))
            .max_h(px(max_h))
            .overflow_y_scroll()
            .occlude()
            .p(px(us * 12.0))
            .flex()
            .flex_col()
            .gap(px(us * 4.0))
            .rounded(px(us * ui::menu::size::RADIUS))
            .bg(chrome.toolbar)
            .border_1()
            .border_color(chrome.border)
            .shadow_lg()
            .text_size(px(us * 11.0))
            .text_color(chrome.text)
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation());
        let mut at_item = 0;
        for (g, (_, n)) in GROUPS.iter().enumerate() {
            p = p.child(div().px(px(us * 4.0)).py(px(us * 3.0)).font_weight(gpui::FontWeight::BOLD).child(SharedString::from(group_name(g))));
            let mut grid = div().flex().flex_row().flex_wrap().gap(px(us * GAP));
            for k in 0..*n as usize {
                let (name, label) = items[at_item + k].clone();
                let on = current.as_deref() == Some(name.as_str());
                let (hover, border, primary) = (chrome.hover, chrome.border, chrome.primary);
                let tipc = label.clone();
                let th = thumb(&name, &theme);
                let mut pic = div()
                    .id(SharedString::from(format!("tbg-{g}-{k}")))
                    .w(px(us * THUMB_W))
                    .h(px(us * THUMB_H))
                    .flex()
                    .flex_col()
                    .bg(gpui::white())
                    .rounded(px(us * 3.0))
                    .border_1()
                    .border_color(if on { primary } else { border })
                    .overflow_hidden()
                    .cursor_pointer()
                    .hover(move |s| s.border_color(hover))
                    .tooltip(move |_, cx| {
                        let t = tipc.clone();
                        cx.new(|_| crate::view::Tip(t.into(), us)).into()
                    });
                for row in th.iter() {
                    let mut line = div().flex().flex_row().flex_1();
                    for s in row {
                        let mut cell = div().flex_1().relative().flex().items_center().justify_center();
                        if let Some(f) = s.fill {
                            cell = cell.bg(gpui::rgb(f));
                        }
                        let edge = |c: Option<u32>, top: Option<f32>, left: Option<f32>, wide: bool| -> Option<gpui::Div> {
                            let c = c?;
                            let l = div().absolute().bg(gpui::rgb(c));
                            let l = if wide { l.left(px(0.0)).right(px(0.0)).h(px(1.0)) } else { l.top(px(0.0)).bottom(px(0.0)).w(px(1.0)) };
                            Some(match (top, left) {
                                (Some(_), _) => l.top(px(0.0)),
                                (_, Some(_)) => l.left(px(0.0)),
                                _ => l,
                            })
                        };
                        if let Some(l) = edge(s.top, Some(0.0), None, true) {
                            cell = cell.child(l);
                        }
                        if let Some(l) = edge(s.bottom, None, None, true) {
                            cell = cell.child(l.bottom(px(0.0)));
                        }
                        if let Some(l) = edge(s.left, None, Some(0.0), false) {
                            cell = cell.child(l);
                        }
                        if let Some(l) = edge(s.right, None, None, false) {
                            cell = cell.child(l.right(px(0.0)));
                        }
                        cell = cell.child(div().w(px(us * 6.0)).h(px(us * 1.5)).bg(gpui::rgb(s.ink)));
                        line = line.child(cell);
                    }
                    pic = pic.child(line);
                }
                let nm = name.clone();
                grid = grid.child(pic.on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this: &mut Calc, _, _, cx| {
                        cx.stop_propagation();
                        this.table_style_chosen(&nm);
                        cx.notify();
                    }),
                ));
            }
            at_item += *n as usize;
            p = p.child(grid);
        }
        if up { p.bottom(px(at)) } else { p.top(px(at)) }.into_any_element()
    }

    /// The Create Table window: the range field, the Title check box, OK and Cancel
    pub(crate) fn create_table_view(&self, d: &CreateTableDlg, f: &Form, ch: &Chrome, us: f32, cx: &mut Context<Self>) -> AnyElement {
        let ch = *ch;
        let text = f.eds[0].text().trim().to_string();
        let bad = d.bad_range || (!text.is_empty() && parse_range(&text).is_none());
        let empty = text.is_empty();
        let mut field = div().id("tbl-range").w_full().child(ui::controls::field(with_caret(&f.eds[0], true), true, !bad && !empty, &ch, us));
        if bad || empty {
            field = field.border_1().border_color(gpui::rgb(0xD9534F)).rounded(px(us * 3.0));
        }
        let mut body = div().p(px(us * 15.0)).flex().flex_col().gap(px(us * 6.0))
            .child(field)
            .child(ui::ribbonw::check_box("tbl-title", ui::t!("tbl_title_check"), d.title, false, &ch, us, cx, |this: &mut Calc, v, _| {
                if let Some(Form { data: FormData::CreateTable(d), .. }) = this.form.as_mut() {
                    d.title = v;
                }
            }));
        if bad {
            body = body.child(div().text_size(px(us * 11.0)).text_color(gpui::rgb(0xD9534F)).child(SharedString::from(ui::t!("tbl_range_invalid"))));
        } else if empty {
            body = body.child(div().text_size(px(us * 11.0)).text_color(gpui::rgb(0xD9534F)).child(SharedString::from(ui::t!("tbl_field_required"))));
        }
        crate::form::dialog_ok(&ch, us, 355.0, ui::t!("tbl_create_title"), cx, body, None, !bad && !empty)
    }
}

/// `$A$1:$C$5` (a single cell: `$A$1`), as Euro-Office writes the range in the window
pub(crate) fn abs_range(a: Pos, b: Pos) -> String {
    let one = |p: Pos| format!("${}${}", crate::col_name(p.col), p.row + 1);
    if a == b { one(a) } else { format!("{}:{}", one(a), one(b)) }
}

/// A range typed as `A1:C5`, `$A$1:$C$5` or one cell; None when it cannot be read
pub(crate) fn parse_range(t: &str) -> Option<(Pos, Pos)> {
    let t = t.trim().replace('$', "");
    let t = t.rsplit('!').next().unwrap_or(&t).to_string();
    let (x, y) = match t.split_once(':') {
        Some((x, y)) => (Pos::parse(x.trim())?, Pos::parse(y.trim())?),
        None => {
            let p = Pos::parse(t.trim())?;
            (p, p)
        }
    };
    Some((Pos::new(x.row.min(y.row), x.col.min(y.col)), Pos::new(x.row.max(y.row), x.col.max(y.col))))
}

#[cfg(test)]
mod tests {
    use crate::*;

    fn filled(this: &mut Calc, rows: &[&[&str]]) {
        for (r, row) in rows.iter().enumerate() {
            for (c, v) in row.iter().enumerate() {
                if !v.is_empty() {
                    this.book.sheets[0].set(Pos::new(r as u32, c as u32), book::Cell::input(v));
                }
            }
        }
    }

    fn col_word() -> String {
        ui::tf!("column", "").trim().to_string()
    }

    fn text(this: &Calc, a1: &str) -> String {
        this.book.sheets[0].get(Pos::parse(a1).unwrap()).map(|c| c.value.display()).unwrap_or_default()
    }

    #[test]
    fn the_gallery_has_the_60_styles_of_the_three_groups() {
        let s = super::styles();
        assert_eq!(s.len(), 60);
        assert_eq!(s[0].0, "TableStyleLight1");
        assert_eq!(s[21].0, "TableStyleMedium1");
        assert_eq!(s[59].0, "TableStyleDark11");
        for (n, _, _) in &s {
            assert!(book::table_style::table_look(&book::TableDef { style: Some(n.clone()), b: Pos::new(4, 4), header: true, ..Default::default() }, &[], Pos::new(0, 0)).is_some(), "{n} is not a known style");
        }
    }

    #[gpui::test]
    fn one_cell_takes_the_block_around_it_and_the_title_is_guessed(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            filled(this, &[&["Name", "Qty"], &["pen", "3"], &["ink", "5"]]);
            this.cursor = Pos::parse("B2").unwrap();
            this.anchor = None;
            this.run_cmd("table-tpl", cx);
            this.apply_pick("TableStyleMedium9", cx);
            let f = this.form.as_ref().expect("no window");
            assert_eq!(f.eds[0].text(), "$A$1:$B$3");
            let crate::form::FormData::CreateTable(d) = &f.data else { panic!("not the Create Table window") };
            assert!(d.title, "text in the first row: the Title box is on");
            assert_eq!(d.style, "TableStyleMedium9");
            let before = this.book.sheets[0].tables.len();
            this.form_ok(cx);
            assert_eq!(this.book.sheets[0].tables.len(), before + 1);
            let t = &this.book.sheets[0].tables[before];
            assert_eq!((t.a, t.b), (Pos::parse("A1").unwrap(), Pos::parse("B3").unwrap()));
            assert!(t.header && t.filter);
            assert_eq!(text(this, "A1"), "Name");
            assert!(this.auto_filter.is_some());
        });
    }

    #[gpui::test]
    fn without_the_title_a_row_of_headings_is_added_above_the_data(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            filled(this, &[&["1", "2"], &["3", "4"]]);
            this.cursor = Pos::parse("A1").unwrap();
            this.anchor = Some(Pos::parse("B2").unwrap());
            this.sync_input();
            this.run_cmd("table-tpl", cx);
            this.apply_pick("TableStyleLight1", cx);
            let crate::form::FormData::CreateTable(d) = &this.form.as_ref().unwrap().data else { panic!() };
            assert!(!d.title, "numbers only: no title");
            this.form_ok(cx);
            let t = &this.book.sheets[0].tables[0];
            assert_eq!((t.a, t.b), (Pos::parse("A1").unwrap(), Pos::parse("B3").unwrap()));
            assert_eq!(text(this, "A1"), format!("{}1", col_word()));
            assert_eq!(text(this, "B1"), format!("{}2", col_word()));
            assert_eq!(text(this, "A2"), "1");
            assert_eq!(text(this, "B3"), "4");
            // One Undo takes it all back
            this.undo_now();
            assert!(this.book.sheets[0].tables.is_empty());
            assert_eq!(text(this, "A1"), "1");
            assert_eq!(text(this, "B2"), "4");
            assert_eq!(text(this, "A3"), "");
            assert!(this.auto_filter.is_none());
        });
    }

    #[gpui::test]
    fn empty_and_repeated_headings_are_named_and_a_range_over_a_table_is_refused(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            filled(this, &[&["Name", "Name", ""], &["a", "b", "c"]]);
            this.anchor = Some(Pos::parse("C2").unwrap());
            this.cursor = Pos::parse("A1").unwrap();
            this.sync_input();
            this.run_cmd("instable", cx);
            this.form_ok(cx);
            assert_eq!(text(this, "A1"), "Name");
            assert_eq!(text(this, "B1"), "Name2");
            // The counter is shared: Name2 used the 2, so the empty heading gets 2 as well, as in Euro-Office
            assert_eq!(text(this, "C1"), format!("{}2", col_word()));
            assert_eq!(this.book.sheets[0].tables[0].name, format!("{}1", ui::t!("table_word")));
            // A second table over the first is refused: the window stays, nothing is made
            this.anchor = Some(Pos::parse("C4").unwrap());
            this.cursor = Pos::parse("B2").unwrap();
            this.sync_input();
            this.run_cmd("instable", cx);
            this.form_ok(cx);
            assert_eq!(this.book.sheets[0].tables.len(), 1);
            assert!(this.form.is_some(), "the window closed");
            // A range that cannot be read keeps the window with the message
            if let Some(f) = this.form.as_mut() {
                f.eds[0] = Editor::new("zz");
            }
            this.form_ok(cx);
            let crate::form::FormData::CreateTable(d) = &this.form.as_ref().unwrap().data else { panic!() };
            assert!(d.bad_range);
        });
    }

    #[gpui::test]
    fn a_style_chosen_inside_a_table_changes_it_in_one_step(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            filled(this, &[&["Name", "Qty"], &["pen", "3"]]);
            this.create_table(Pos::parse("A1").unwrap(), Pos::parse("B2").unwrap(), "TableStyleMedium2", true);
            this.anchor = None;
            this.cursor = Pos::parse("B2").unwrap();
            this.sync_input();
            this.run_cmd("table-tpl", cx);
            this.apply_pick("TableStyleDark3", cx);
            assert!(this.form.is_none(), "inside a table the style changes at once");
            assert_eq!(this.book.sheets[0].tables[0].style.as_deref(), Some("TableStyleDark3"));
            this.undo_now();
            assert_eq!(this.book.sheets[0].tables[0].style.as_deref(), Some("TableStyleMedium2"));
        });
    }
}

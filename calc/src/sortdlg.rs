//! Euro-Office's Sort window (SortDialog.js): the levels of a sort, each with a column, what
//! to sort on (values, cell colour or font colour) and the order; New, Copy, Delete and the
//! arrows work on the selected level, and "My data has headers" says whether the first row
//! stays where it is. The levels sort the rows one after the other, the last level first: each
//! sort keeps the order of rows that are equal, so the first level ends up the strongest.

use crate::*;
use gpui::{div, prelude::*, px, AnyElement, Context, SharedString};

/// What a level sorts on
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum On {
    Values,
    CellColor,
    FontColor,
}

#[derive(Clone, Debug)]
pub(crate) struct Level {
    pub(crate) col: u32,
    pub(crate) asc: bool,
    pub(crate) on: On,
    /// The colour that goes to the top, when the level sorts on a colour
    pub(crate) color: Option<String>,
}

impl Level {
    fn new(col: u32) -> Level {
        Level { col, asc: true, on: On::Values, color: None }
    }
}

/// The open Sort window.
pub(crate) struct SortDlg {
    /// Heading of every column of the table (its first row), or the column's letter
    pub(crate) heads: Vec<String>,
    /// The cells that are sorted: the table around the selection (a filter's range inside one)
    pub(crate) range: (Pos, Pos),
    /// The levels. The first is the strongest.
    pub(crate) levels: Vec<Level>,
    /// The selected level
    pub(crate) sel: usize,
    /// The first row is a heading that stays
    pub(crate) header: bool,
    /// The open list: the level and what it picks (0 column, 1 sort on, 2 order)
    pub(crate) menu: Option<(usize, u8)>,
    /// The Sort Options: case counts, and the sort goes left to right
    pub(crate) case_sensitive: bool,
    pub(crate) by_row: bool,
    /// Order texts by their phonetic guide (furigana), as Excel does by default
    pub(crate) phonetic: bool,
    /// The options are shown under the list
    pub(crate) options: bool,
    /// What Tab has reached: 0..6 the buttons above the list (New, Copy, Settings, up, down,
    /// Delete), then three boxes for every level (column, sort on, order), then OK and Cancel.
    /// `NO_FOCUS` before Tab was pressed (Enter is OK then)
    pub(crate) focus: usize,
}

pub(crate) const NO_FOCUS: usize = usize::MAX;
const TOOLS: [&str; 6] = ["sd-new", "sd-copy", "sd-opt", "sd-up", "sd-down", "sd-del"];

/// What the buttons above the list do (the mouse and the keyboard both come here).
fn tool_act(d: &mut SortDlg, k: usize) {
    d.menu = None;
    match k {
        0 => {
            let (a, b) = d.range;
            let next = d.levels.last().map(|l| a.col + (l.col + 1 - a.col) % (b.col - a.col + 1)).unwrap_or(a.col);
            d.levels.push(Level::new(next));
            d.sel = d.levels.len() - 1;
        }
        1 => {
            let l = d.levels[d.sel].clone();
            d.levels.insert(d.sel + 1, l);
            d.sel += 1;
        }
        2 => d.options = !d.options,
        3 => {
            if d.sel > 0 {
                d.levels.swap(d.sel, d.sel - 1);
                d.sel -= 1;
            }
        }
        4 => {
            if d.sel + 1 < d.levels.len() {
                d.levels.swap(d.sel, d.sel + 1);
                d.sel += 1;
            }
        }
        _ => {
            if d.levels.len() > 1 {
                d.levels.remove(d.sel);
                d.sel = d.sel.min(d.levels.len() - 1);
            }
        }
    }
}

impl SortDlg {
    fn stops(&self) -> usize {
        TOOLS.len() + 3 * self.levels.len() + 2
    }
}

impl Calc {
    /// Tab and Shift+Tab: the next (or previous) stop of the window.
    pub(crate) fn sort_dlg_tab(&mut self, back: bool) {
        let Some(d) = self.sort_dlg.as_mut() else { return };
        let n = d.stops();
        d.menu = None;
        d.focus = match (d.focus, back) {
            (NO_FOCUS, false) => 0,
            (NO_FOCUS, true) => n - 1,
            (f, false) => (f + 1) % n,
            (f, true) => (f + n - 1) % n,
        };
        // A level box selects its level
        if d.focus >= TOOLS.len() && d.focus < n - 2 {
            d.sel = (d.focus - TOOLS.len()) / 3;
        }
    }

    /// Enter: what Tab has reached does its work; without Tab it is OK.
    pub(crate) fn sort_dlg_enter(&mut self) {
        let Some(d) = self.sort_dlg.as_mut() else { return };
        let n = d.stops();
        let f = d.focus;
        if f == NO_FOCUS || f == n - 2 {
            return self.sort_dlg_ok();
        }
        if f == n - 1 {
            self.sort_dlg = None;
        } else if f < TOOLS.len() {
            tool_act(d, f);
        } else {
            let (i, which) = ((f - TOOLS.len()) / 3, ((f - TOOLS.len()) % 3) as u8);
            d.sel = i;
            d.menu = if d.menu == Some((i, which)) { None } else { Some((i, which)) };
        }
    }

    /// The selection and the cells around it hold nothing: Euro-Office says that the operation
    /// cannot be applied to the range and does nothing else. Shows that warning and returns true.
    pub(crate) fn sort_range_empty(&mut self) -> bool {
        let (a, b) = self.sel_rect();
        let filled = |p: Pos| self.sheet().get(p).is_some_and(|c| !c.editable().trim().is_empty());
        let (r0, c0) = (a.row.saturating_sub(1), a.col.saturating_sub(1));
        let any = (r0..=b.row + 1).any(|r| (c0..=b.col + 1).any(|c| filled(Pos::new(r, c))));
        if !any {
            self.warn(ui::t!("range_cannot_apply"));
        }
        !any
    }

    /// Opens the Sort window on the table (the sheet's used range, its first row being the
    /// headings, as `sort_by_columns` takes it).
    pub(crate) fn open_sort_dlg(&mut self) {
        // A large table has no cells to look at; its first row is always the headings
        if !self.is_large() && self.sort_range_empty() {
            return;
        }
        let (rows, cols) = self.sheet().extent();
        let (range, header) = if self.is_large() {
            ((Pos::new(0, 0), Pos::new(rows.saturating_sub(1), cols.saturating_sub(1))), true)
        } else {
            self.commit();
            let (a, b, header) = self.sort_target();
            ((a, b), header)
        };
        if range.1.row <= range.0.row {
            self.status = ui::t!("no_table_sort_needs").into();
            return;
        }
        let first = self.cursor.col.clamp(range.0.col, range.1.col);
        let heads = self.sort_heads(header, range);
        self.sort_dlg = Some(SortDlg { heads, range, levels: vec![Level::new(first)], sel: 0, header, menu: None, case_sensitive: false, by_row: false, phonetic: true, options: false, focus: NO_FOCUS });
    }

    fn sort_heads(&self, header: bool, range: (Pos, Pos)) -> Vec<String> {
        if let Some(d) = &self.sheet().data {
            return d.names().map(str::to_string).collect();
        }
        (0..=range.1.col)
            .map(|c| {
                let h = if header { self.sheet().get(Pos::new(range.0.row, c)).map(|x| x.value.display()).unwrap_or_default() } else { String::new() };
                if h.is_empty() { crate::col_name(c) } else { h }
            })
            .collect()
    }

    /// The colours the cells of a column have (without the heading when there is one).
    fn sort_colors(&self, col: u32, on: On, header: bool) -> Vec<String> {
        let range = self.sort_dlg.as_ref().map(|d| d.range).unwrap_or((Pos::new(0, 0), Pos::new(self.sheet().extent().0.saturating_sub(1), 0)));
        let mut out: Vec<String> = Vec::new();
        for r in (range.0.row + header as u32)..=range.1.row {
            let c = self.sheet().get(Pos::new(r, col));
            let v = c.and_then(|c| if on == On::CellColor { c.fmt.fill.clone() } else { c.fmt.color.clone() });
            if let Some(v) = v.map(|v| v.to_uppercase()) {
                if !out.contains(&v) {
                    out.push(v);
                }
            }
        }
        out
    }

    /// OK: sorts by the levels, the heading row staying where it is.
    pub(crate) fn sort_dlg_ok(&mut self) {
        if self.is_large() {
            return self.large_sort_dlg_ok();
        }
        let Some(d) = self.sort_dlg.take() else { return };
        if self.sort_blocked_by_merge(d.range.0, d.range.1) {
            return;
        }
        self.checkpoint();
        for l in d.levels.iter().rev() {
            let sheet = &mut self.book.sheets[self.active];
            match (l.on, &l.color) {
                (On::Values, _) => sheet.sort_region(d.range.0, d.range.1, &[(l.col, l.asc)], d.header, d.case_sensitive, d.by_row, d.phonetic),
                (on, Some(c)) => sheet.sort_color_region(d.range.0, d.range.1, l.col, on == On::CellColor, c, d.header),
                (_, None) => {}
            }
        }
        recalc_book(&mut self.book, self.active);
        self.dirty = true;
        self.sync_input();
        let keys: Vec<book::SortKey> = d
            .levels
            .iter()
            .filter(|l| l.on == On::Values)
            .map(|l| book::SortKey { index: l.col, desc: !l.asc })
            .collect();
        self.note_sort(keys, d.case_sensitive, d.by_row);
        let names: Vec<String> = d
            .levels
            .iter()
            .map(|l| {
                format!("{} {}", d.heads[l.col as usize], if l.asc { ui::t!("ascending") } else { ui::t!("descending") })
            })
            .collect();
        self.status = ui::tf!("sorted_header_row_kept", names.join(" → ")).into();
    }

    /// OK on a large table: the whole table is sorted by the levels (polars), the first level
    /// strongest, the headings staying. Colours and left to right are refused and the window
    /// stays open, since a large table has neither cell colours nor rows to sort across.
    fn large_sort_dlg_ok(&mut self) {
        let Some(d) = self.sort_dlg.take() else { return };
        if d.by_row || d.levels.iter().any(|l| l.on != On::Values) {
            self.sort_dlg = Some(d);
            return self.large_refuse();
        }
        let keys: Vec<(u32, bool)> = d.levels.iter().map(|l| (l.col, l.asc)).collect();
        if !self.large_sort(&keys, d.case_sensitive) {
            return;
        }
        self.note_sort(
            d.levels.iter().map(|l| book::SortKey { index: l.col, desc: !l.asc }).collect(),
            d.case_sensitive,
            false,
        );
        let names: Vec<String> = d
            .levels
            .iter()
            .map(|l| {
                format!("{} {}", d.heads[l.col as usize], if l.asc { ui::t!("ascending") } else { ui::t!("descending") })
            })
            .collect();
        self.status = ui::tf!("sorted_header_row_kept", names.join(" → ")).into();
    }

    /// Esc: closes the open list, else the window.
    pub(crate) fn sort_dlg_esc(&mut self) {
        match self.sort_dlg.as_mut() {
            Some(d) if d.menu.is_some() => d.menu = None,
            _ => self.sort_dlg = None,
        }
    }

    pub(crate) fn sort_dlg_view(
        &self,
        chrome: &ui::theme::Chrome,
        us: f32,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let d = self.sort_dlg.as_ref()?;
        let large = self.is_large();
        let chrome = *chrome;
        let close_x = div().id("sd-x").on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
            cx.stop_propagation();
            this.sort_dlg = None;
            cx.notify();
        }));
        let (focus, stops) = (d.focus, d.stops());
        let ok = crate::dlg::primary(&chrome, us, "sd-ok", ui::t!("ok"))
            .when(focus == stops - 2, |b| b.border_2().border_color(chrome.input_focus)).on_mouse_down(
            gpui::MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                this.sort_dlg_ok();
                cx.notify();
            }),
        );
        let cancel = crate::dlg::plain(&chrome, us, "sd-cancel", ui::t!("cancel"))
            .when(focus == stops - 1, |b| b.border_color(chrome.input_focus)).on_mouse_down(
            gpui::MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                this.sort_dlg = None;
                cx.notify();
            }),
        );
        // One button of the row above the list; `k` is what it does (`tool_act`)
        let tool = |k: usize, label: &'static str, cx: &mut Context<Self>| {
            // Move up and Move down are dimmed when the level cannot move that way
            let off = (k == 3 && d.sel == 0) || (k == 4 && d.sel + 1 >= d.levels.len());
            crate::dlg::plain(&chrome, us, TOOLS[k], label)
                .when(off, |b| b.opacity(chrome.disabled_opacity)).min_w(px(us * if k == 3 || k == 4 { 24.0 } else { 80.0 })).h(px(us * 24.0)).when(k == 3 || k == 4, |b| b.w(px(us * 24.0)).px(px(0.0)))
                .font_weight(gpui::FontWeight::NORMAL).text_size(px(us * 11.0))
                .when(focus == k, |b| b.border_color(chrome.input_focus))
                // Move up and Move down are chevrons, as in Euro-Office
                .when(k == 3 || k == 4, |b| b.child(ui::glyph::glyph(
                    if k == 3 { ui::glyph::Glyph::ChevronUp } else { ui::glyph::Glyph::ChevronDown }, us * 12.0, chrome.icon)))
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    if let Some(d) = this.sort_dlg.as_mut() {
                        if !off {
                            tool_act(d, k);
                        }
                    }
                    cx.notify();
                }))
        };
        let tools = div().flex().flex_row().gap(px(us * 8.0)).items_center().mb(px(us * 7.0))
            .child(tool(0, ui::t!("sd_new"), cx))
            .child(tool(1, ui::t!("sd_copy"), cx))
            .child(tool(2, ui::t!("sd_options"), cx))
            .child(tool(3, "", cx))
            .child(tool(4, "", cx).ml(px(us * -5.0)))
            .child(div().flex_1())
            .child(tool(5, ui::t!("sd_delete"), cx));
        // The captions sit inside the frame of the list, as Euro-Office's: Column at the left
        // edge, Sort on and Order over their boxes
        let head = |t: &'static str, w: f32| {
            div().w(px(us * w)).text_size(px(us * 12.0)).text_color(chrome.text2).child(t)
        };
        let mut list = div().flex().flex_col()
            .border_2().border_color(chrome.input_focus).rounded(px(2.0)).h(px(us * 175.0))
            .child(div().h(px(us * 24.0)).px(px(us * 8.0)).flex().flex_row().gap(px(us * 12.0)).items_center()
                .child(head(ui::t!("sd_column"), 101.0))
                .child(head("", 126.0))
                .child(head(ui::t!("sd_sort_on"), 126.0))
                .child(head(ui::t!("sd_order"), 126.0)));
        for (i, l) in d.levels.iter().enumerate() {
            let on_row = i == d.sel;
            let open = d.menu;
            let cell = |id: String, text: String, swatch: Option<String>, w: f32, which: u8, cx: &mut Context<Self>| {
                let focused = open == Some((i, which)) || focus == TOOLS.len() + 3 * i + which as usize;
                let el = crate::dlg::field(&chrome, us, focused).id(SharedString::from(id)).w(px(us * w)).cursor_pointer()
                    .gap(px(us * 4.0))
                    .children(swatch.map(|h| div().w(px(us * 12.0)).h(px(us * 12.0)).border_1().border_color(chrome.control_border)
                        .bg(gpui::rgb(u32::from_str_radix(&h, 16).unwrap_or(0)))))
                    .child(div().flex_1().whitespace_nowrap().overflow_hidden().child(SharedString::from(text)))
                    .child(ui::glyph::glyph(ui::glyph::Glyph::ChevronDown, us * 10.0, chrome.icon));
                el.on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    if let Some(d) = this.sort_dlg.as_mut() {
                        d.sel = i;
                        d.menu = if d.menu == Some((i, which)) { None } else { Some((i, which)) };
                    }
                    cx.notify();
                }))
            };
            let on_text = match l.on {
                On::Values => ui::t!("sd_values"),
                On::CellColor => ui::t!("sd_cell_color"),
                On::FontColor => ui::t!("sd_font_color"),
            };
            let (order_text, order_swatch) = match (l.on, &l.color) {
                (On::Values, _) => (if l.asc { ui::t!("sd_az") } else { ui::t!("sd_za") }.to_string(), None),
                (_, Some(c)) => (ui::t!("sd_on_top").to_string(), Some(c.clone())),
                (_, None) => (String::new(), None),
            };
            list = list.child(
                div().h(px(us * 33.0)).px(px(us * 8.0)).flex().flex_row().gap(px(us * 12.0)).items_center()
                    // The level that is selected stands on a grey row over the whole width, as Euro-Office's list
                    .when(on_row, |r| r.bg(chrome.hover))
                    .child(div().w(px(us * 101.0)).text_size(px(us * 12.0)).text_color(chrome.text)
                        .child(if i == 0 { ui::t!("sd_sort_by") } else { ui::t!("sd_then_by") }))
                    .child(cell(format!("sd-c{i}"), d.heads[l.col as usize].clone(), None, 126.0, 0, cx))
                    .child(cell(format!("sd-s{i}"), on_text.to_string(), None, 126.0, 1, cx))
                    .child(cell(format!("sd-o{i}"), order_text, order_swatch, 126.0, 2, cx)),
            );
        }
        // The open list, under the cell that was pressed (33 title row, 2 padding, 20 label,
        // 5 gap, 24 tools, 7 gap, 2 border + 24 captions + 6 of the row; each level is 33 tall)
        let look = ui::picklist::Look {
            bg: chrome.toolbar, border: chrome.border, fg: chrome.text, dim: chrome.text2, ghost: chrome.text3,
            hover: chrome.hover, accent: chrome.accent, scale: us,
        };
        let overlay: Option<AnyElement> = d.menu.map(|(i, which)| {
            let l = &d.levels[i];
            let (items, sel, x, w): (Vec<(String, String)>, usize, f32, f32) = match which {
                0 => (
                    d.heads.iter().enumerate()
                        .filter(|(k, _)| (d.range.0.col..=d.range.1.col).contains(&(*k as u32)))
                        .map(|(k, h)| (k.to_string(), h.clone())).collect(),
                    l.col.saturating_sub(d.range.0.col) as usize, 132.0, 126.0),
                // A large table has no cell colours: only the values can be sorted on
                1 if self.is_large() => (vec![("0".into(), ui::t!("sd_values").to_string())], 0, 270.0, 126.0),
                1 => (vec![
                    ("0".into(), ui::t!("sd_values").to_string()),
                    ("1".into(), ui::t!("sd_cell_color").to_string()),
                    ("2".into(), ui::t!("sd_font_color").to_string()),
                ], l.on as usize, 270.0, 126.0),
                _ => match l.on {
                    On::Values => (vec![("0".into(), ui::t!("sd_az").to_string()), ("1".into(), ui::t!("sd_za").to_string())], (!l.asc) as usize, 408.0, 126.0),
                    on => {
                        let cols = self.sort_colors(l.col, on, d.header);
                        (cols.iter().map(|c| (c.clone(), format!("#{c}"))).collect(), usize::MAX, 408.0, 126.0)
                    }
                },
            };
            let at = 145.0 + 33.0 * i as f32;
            ui::picklist::panel(&look,
                Some(&ui::picklist::Place { x: us * x, at: us * at, up: false, max_h: 200.0 * us,
                    width: ui::picklist::Width::Fixed(us * w), grid: None }),
                None, None, &items, sel,
                move |k| if which == 2 && k.len() == 6 && k.chars().all(|c| c.is_ascii_hexdigit()) {
                    ui::picklist::Deco { swatch: Some(Some(k.to_string())), font: None }
                } else {
                    ui::picklist::Deco::default()
                }, cx,
                move |this: &mut Calc, key, _| {
                    let colors = this.sort_dlg.as_ref().map(|d| this.sort_colors(d.levels[i].col, d.levels[i].on, d.header)).unwrap_or_default();
                    let Some(d) = this.sort_dlg.as_mut() else { return };
                    d.menu = None;
                    let l = &mut d.levels[i];
                    match which {
                        0 => {
                            l.col = key.parse().unwrap_or(0);
                            l.color = None;
                        }
                        1 => {
                            l.on = match key { "1" => On::CellColor, "2" => On::FontColor, _ => On::Values };
                            l.color = None;
                            if l.on != On::Values {
                                l.color = colors.first().cloned();
                            }
                        }
                        _ => match l.on {
                            On::Values => l.asc = key == "0",
                            _ => l.color = Some(key.to_string()),
                        },
                    }
                }).into_any_element()
        });
        Some(
            self.dialog_overlay()
                .child(crate::dlg::frame(&chrome, us, 564.0, ui::t!("sd_title"), close_x).relative()
                    .child(crate::dlg::body(us).gap(px(0.0)).pt(px(us * 2.0)).pb(px(us * 14.0)).pl(px(us * 9.0)).pr(px(us * 11.0))
                        .child(div().h(px(us * 20.0)).mb(px(us * 5.0)).text_size(px(us * 12.0)).text_color(chrome.text).child(ui::t!("sd_levels")))
                        .child(tools)
                        .child(list)
                        .children(d.options.then(|| div().flex().flex_row().gap(px(us * 16.0)).mt(px(us * 8.0))
                            // On a large table the first row is always the headings, and rows
                            // cannot be sorted across: those two options are not offered
                            .children((!large).then(|| ui::ribbonw::check_box("sd-head", ui::t!("sd_headers"), d.header, false, &chrome, us, cx, |this, on, _| {
                                if let Some(d) = this.sort_dlg.as_mut() {
                                    d.header = on;
                                }
                                let heads = this.sort_dlg.as_ref().map(|d| this.sort_heads(on, d.range)).unwrap_or_default();
                                if let Some(d) = this.sort_dlg.as_mut() {
                                    d.heads = heads;
                                }
                            })))
                            .child(ui::ribbonw::check_box("sd-case", ui::t!("lp_case"), d.case_sensitive, false, &chrome, us, cx, |this, on, _| {
                                if let Some(d) = this.sort_dlg.as_mut() {
                                    d.case_sensitive = on;
                                }
                            }))
                            .children((!large).then(|| ui::ribbonw::check_box("sd-furigana", ui::t!("sd_use_furigana"), d.phonetic, false, &chrome, us, cx, |this, on, _| {
                                if let Some(d) = this.sort_dlg.as_mut() {
                                    d.phonetic = on;
                                }
                            })))
                            .children((!large).then(|| ui::ribbonw::check_box("sd-ltr", ui::t!("sd_left_to_right"), d.by_row, false, &chrome, us, cx, |this, on, _| {
                                if let Some(d) = this.sort_dlg.as_mut() {
                                    d.by_row = on;
                                }
                            }))))))
                    .child(crate::dlg::footer(us, ok, cancel))
                    .children(overlay))
                .into_any_element(),
        )
    }
}

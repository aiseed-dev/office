//! The context menus of the document, with the items, the order, the separators and the submenus of
//! Euro-Office's DocumentHolderExt.js (`textMenu`, `tableMenu`, `pictureMenu`, `hdrMenu`), for the
//! functions that we have. What Euro-Office has and we lack is left out (see HANDOVER for the list);
//! an item that is there but cannot be used now is drawn faint.
//!
//! Which menu opens depends on what is under the pointer: a picked picture or shape, a header or
//! footer area of the page, a table cell, otherwise text.

use crate::*;
use ui::theme::Chrome;

/// One line of a menu
#[derive(Clone)]
pub(crate) struct Mi {
    pub id: &'static str,
    pub label: &'static str,
    pub icon: Option<&'static str>,
    pub enabled: bool,
    pub checked: bool,
    pub sub: Vec<Mi>,
}

impl Mi {
    fn new(id: &'static str, label: &'static str) -> Self {
        Mi { id, label, icon: None, enabled: true, checked: false, sub: Vec::new() }
    }
    fn icon(mut self, i: &'static str) -> Self {
        self.icon = Some(i);
        self
    }
    fn on(mut self, v: bool) -> Self {
        self.enabled = v;
        self
    }
    fn check(mut self, v: bool) -> Self {
        self.checked = v;
        self
    }
    fn sub(mut self, s: Vec<Mi>) -> Self {
        self.sub = s;
        self
    }
    fn sep() -> Self {
        Mi { id: "", label: "", icon: None, enabled: false, checked: false, sub: Vec::new() }
    }
    pub(crate) fn is_sep(&self) -> bool {
        self.id.is_empty()
    }
}

/// Which menu is open
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum MenuKind {
    Text,
    Table,
    Picture,
    Shape,
    Header(bool),
}

/// A label made at run time as a `&'static str`, kept once per distinct text
fn intern(s: &str) -> &'static str {
    use std::cell::RefCell;
    use std::collections::HashSet;
    thread_local! { static SEEN: RefCell<HashSet<&'static str>> = RefCell::new(HashSet::new()); }
    SEEN.with(|m| {
        let mut m = m.borrow_mut();
        if let Some(x) = m.get(s) {
            return *x;
        }
        let x: &'static str = Box::leak(s.to_string().into_boxed_str());
        m.insert(x);
        x
    })
}

impl Writer {
    /// The header (false) or footer (true) area of a page under the point of the roll, when the
    /// header or the footer is not being edited
    fn hf_zone_at(&self, rel_y: f32) -> Option<bool> {
        if self.hf_edit.is_some() {
            return None;
        }
        let y_mm = self.page_box().mm_y(rel_y);
        let page = self.page_offsets.iter().rposition(|o| *o <= y_mm).unwrap_or(0);
        let top = self.page_offsets.get(page).copied().unwrap_or(0.0);
        let inside = y_mm - top;
        if inside < 0.0 || inside > self.pg.h_mm {
            return None;
        }
        if inside < self.pg.top_mm {
            Some(false)
        } else if inside > self.pg.h_mm - self.pg.bottom_mm {
            Some(true)
        } else {
            None
        }
    }

    pub(crate) fn menu_kind(&self) -> MenuKind {
        if let Some((kind, index)) = self.draw_sel {
            return if self.drawing_is_picture(kind, index) { MenuKind::Picture } else { MenuKind::Shape };
        }
        if self.shape_sel.is_some_and(|i| i < self.doc.shapes.len()) {
            return MenuKind::Shape;
        }
        if let Some((_, y)) = self.menu_at {
            if let Some(footer) = self.hf_zone_at(y) {
                return MenuKind::Header(footer);
            }
        }
        if self.cursor_table().is_some() {
            MenuKind::Table
        } else {
            MenuKind::Text
        }
    }

    /// The first group of every menu: Cut, Copy, Paste, Print
    fn menu_clip(&self) -> Vec<Mi> {
        let has_sel = self.ed.has_selection();
        vec![
            Mi::new("cut", ui::t!("cut")).icon("cut").on(has_sel),
            Mi::new("copy", ui::t!("copy")).icon("copy").on(has_sel),
            Mi::new("paste", ui::t!("paste")).icon("paste"),
            // Euro-Office's menu has "Print selection" here; it is for the selected paragraphs
            Mi::new("f-print-sel", ui::t!("rp_print_selection")).icon("print").on(has_sel && !self.native && self.code.is_none()),
        ]
    }

    fn menu_para_group(&self) -> Vec<Mi> {
        let p = self.rp_para().unwrap_or_default();
        vec![
            Mi::new("page-break-before", ui::t!("rp_break_before")).check(p.page_break_before),
            Mi::new("keep-lines", ui::t!("rp_keep_lines")).check(p.keep_lines == Some(true)),
            Mi::new("para-adv", ui::t!("rp_para_advanced")).icon("rp-paragraph"),
        ]
    }

    /// The items from "Add comment" on: comment, link, list items, style
    fn menu_tail(&self, split: bool) -> Vec<Mi> {
        // The text menu of Euro-Office has a divider between the comment and the link; the table
        // menu has none
        let mut v = vec![Mi::sep(), Mi::new("comment", ui::t!("rp_add_comment")).icon("ctx-comment-add")];
        if split {
            v.push(Mi::sep());
        }
        v.push(Mi::new("link", ui::t!("rp_link")).icon("inshyperlink"));
        let in_list = self.rp_para().is_some_and(|p| p.list != ListKind::None);
        if in_list {
            v.push(Mi::sep());
            v.push(Mi::new("list-new", ui::t!("rp_start_new_list")));
            v.push(Mi::new("list-continue", ui::t!("rp_continue_numbering")));
        }
        if self.native {
            v.push(Mi::sep());
            let name = self.wearing_style();
            v.push(Mi::new("style", ui::t!("rp_format_as_style")).sub(vec![
                Mi::new("style-new", ui::t!("rp_save_as_style")),
                Mi::new("style-update", intern(&ui::t!("rp_update_style").replace("%1", &name))),
            ]));
        }
        v
    }

    /// The items of the menu that is open
    pub(crate) fn menu_items(&self) -> Vec<Mi> {
        let mut v = Vec::new();
        match self.menu_kind() {
            MenuKind::Text => {
                v.extend(self.menu_clip());
                if self.updatable_field_here() {
                    v.push(Mi::sep());
                    v.push(Mi::new("update-field", ui::t!("update_field")));
                }
                v.push(Mi::sep());
                v.extend(self.menu_para_group());
                v.extend(self.menu_tail(true));
            }
            MenuKind::Table => {
                v.extend(self.menu_clip());
                v.push(Mi::sep());
                v.push(Mi::new("t-select", ui::t!("rp_select")).sub(vec![
                    Mi::new("sel-row", ui::t!("rp_select_row")),
                    Mi::new("sel-col", ui::t!("rp_select_col")),
                    Mi::new("sel-cell", ui::t!("rp_select_cell")),
                    Mi::new("sel-table", ui::t!("rp_select_table")),
                ]));
                v.push(Mi::new("t-insert", ui::t!("rp_insert")).icon("ctx-addcell").sub(vec![
                    Mi::new("t-col-left", ui::t!("rp_insert_col_left")),
                    Mi::new("t-col-right", ui::t!("rp_insert_col_right")),
                    Mi::new("t-row-above", ui::t!("rp_insert_row_above")),
                    Mi::new("t-row-below", ui::t!("rp_insert_row_below")),
                ]));
                v.push(Mi::new("t-delete", ui::t!("rp_delete")).icon("ctx-delcell").sub(vec![
                    Mi::new("t-del-row", ui::t!("rp_delete_row")),
                    Mi::new("t-del-col", ui::t!("rp_delete_col")),
                    Mi::new("t-del-table", ui::t!("rp_delete_table")),
                ]));
                v.push(Mi::sep());
                v.push(Mi::new("cell-merge", ui::t!("rp_merge_cells")).icon("ctx-merge").on(self.cell_can_merge()));
                v.push(Mi::new("cell-split", ui::t!("rp_split_cells")).on(self.cell_can_split()));
                v.push(Mi::sep());
                v.push(Mi::new("t-dist-rows", ui::t!("rp_distribute_rows")));
                v.push(Mi::new("t-dist-cols", ui::t!("rp_distribute_cols")));
                v.push(Mi::sep());
                let (valign, halign) = self.cell_alignment();
                v.push(Mi::new("cell-align", ui::t!("rp_cell_alignment")).sub(vec![
                    Mi::new("cell-top", ui::t!("rp_align_top")).check(valign == 0),
                    Mi::new("cell-middle", ui::t!("rp_align_middle")).check(valign == 1),
                    Mi::new("cell-bottom", ui::t!("rp_align_bottom")).check(valign == 2),
                    Mi::sep(),
                    Mi::new("cell-left", ui::t!("left")).check(halign == 0),
                    Mi::new("cell-center", ui::t!("centre")).check(halign == 1),
                    Mi::new("cell-right", ui::t!("right")).check(halign == 2),
                    Mi::new("cell-just", ui::t!("justify")).check(halign == 3),
                ]));
                let dir = self.cell_direction();
                v.push(Mi::new("cell-dir", ui::t!("rp_text_direction")).icon("ctx-textdir").sub(vec![
                    Mi::new("cell-dir-h", ui::t!("rp_dir_horizontal")).check(dir == 0),
                    Mi::new("cell-dir-90", ui::t!("rp_dir_rotate90")).check(dir == 1),
                    Mi::new("cell-dir-270", ui::t!("rp_dir_rotate270")).check(dir == 2),
                ]));
                v.push(Mi::sep());
                v.push(Mi::new("table-caption", ui::t!("rp_insert_caption")));
                v.push(Mi::sep());
                v.push(Mi::new("table-adv", ui::t!("rp_table_advanced")).icon("instable"));
                v.extend(self.menu_tail(false));
                // The paragraph's advanced settings come after the link in the table menu
                let at = v.iter().position(|m| m.id == "link").map(|i| i + 1).unwrap_or(v.len());
                v.splice(at..at, [Mi::sep(), Mi::new("para-adv", ui::t!("rp_para_advanced")).icon("rp-paragraph")]);
            }
            MenuKind::Picture => {
                // A picture in the line can be cut and copied; one anchored on the page is not offered
                let can = self.picked_picture().is_some();
                v.extend(self.menu_clip().into_iter().map(|m| if matches!(m.id, "cut" | "copy") { m.on(can) } else { m }));
                v.push(Mi::sep());
                v.push(Mi::new("img-caption", ui::t!("rp_insert_caption")).on(false));
                v.push(Mi::sep());
                v.push(Mi::new("link", ui::t!("rp_link")).icon("inshyperlink"));
                v.push(Mi::sep());
                v.push(Mi::new("img-fit", ui::t!("rp_fit_margins")));
                v.push(Mi::new("img-adv", ui::t!("rp_image_advanced")).icon("insimage-c"));
            }
            MenuKind::Shape => {
                v.extend(self.menu_clip().into_iter().map(|m| if matches!(m.id, "cut" | "copy") { m.on(false) } else { m }));
                v.push(Mi::sep());
                if self.draw_sel.is_none() {
                    // A page-anchored shape: its order among the shapes
                    v.push(Mi::new("order", ui::t!("rp_order")).sub(vec![
                        Mi::new("img-movefrwd", ui::t!("rp_order_forward")),
                        Mi::new("img-movebkwd", ui::t!("rp_order_backward")),
                    ]));
                } else {
                    v.push(Mi::new("img-adv", ui::t!("rp_shape_advanced")).icon("insshape"));
                }
            }
            MenuKind::Header(footer) => {
                v.push(Mi::new(if footer { "edit-footer" } else { "edit-header" }, if footer { ui::t!("rp_edit_footer") } else { ui::t!("rp_edit_header") }).icon("edit-header"));
            }
        }
        v
    }

    // ---- the state of the cell -----------------------------------------------------------

    /// (vertical 0 top 1 middle 2 bottom, horizontal 0 left 1 centre 2 right 3 justified) of the cell
    fn cell_alignment(&self) -> (u8, u8) {
        let Some((t, row, col)) = self.rp_table_pub() else { return (0, 0) };
        let Some(c) = t.rows.get(row).and_then(|r| r.get(col)) else { return (0, 0) };
        let v = match c.valign {
            book::VAlign::Middle => 1,
            book::VAlign::Bottom => 2,
            _ => 0,
        };
        let h = match c.paragraphs.first().map(|p| p.align) {
            Some(Align::Center) => 1,
            Some(Align::Right) => 2,
            Some(Align::Justify) | Some(Align::Distribute) => 3,
            _ => 0,
        };
        (v, h)
    }

    /// 0 horizontal, 1 rotated 90 degrees (top to bottom), 2 rotated 270 degrees
    fn cell_direction(&self) -> u8 {
        let Some((t, row, col)) = self.rp_table_pub() else { return 0 };
        match t.rows.get(row).and_then(|r| r.get(col)).and_then(|c| c.text_dir) {
            Some(typeset::TextDir::TbRl) | Some(typeset::TextDir::TbRlV) => 1,
            Some(typeset::TextDir::BtLr) => 2,
            _ => 0,
        }
    }

    /// The block of cells that is selected (more than one cell) when it can be merged: no cell in
    /// it is merged down already, and every row of it starts at the same grid column and covers the
    /// same number of grid columns, as Euro-Office merges only a selection of several cells
    fn merge_rect(&self) -> Option<(usize, usize, usize, usize, usize)> {
        let (t, r0, r1, c0, c1) = self.hani()?.cells?;
        if r0 == r1 && c0 == c1 {
            return None;
        }
        let tb = self.doc.tables().nth(t)?;
        let span = |c: &typeset::Cellbox| c.col_span.max(1) as usize;
        let (mut start, mut width) = (None, None);
        for r in r0..=r1 {
            let row = tb.rows.get(r)?;
            if c1 >= row.len() || row[c0..=c1].iter().any(|c| c.v_merge != typeset::VMerge::None || c.row_pad.is_some()) {
                return None;
            }
            let (before, wide) = (row[..c0].iter().map(span).sum::<usize>(), row[c0..=c1].iter().map(span).sum::<usize>());
            if *start.get_or_insert(before) != before || *width.get_or_insert(wide) != wide {
                return None;
            }
        }
        Some((t, r0, r1, c0, c1))
    }

    /// "Merge cells" is offered while several cells are selected
    pub(crate) fn cell_can_merge(&self) -> bool {
        self.merge_rect().is_some()
    }

    /// Merges the selected block of cells into one cell: it spans the columns of the block, is
    /// merged down over its rows, and holds the texts of all of them in reading order
    pub(crate) fn cell_merge(&mut self) {
        let Some((_, r0, r1, c0, c1)) = self.merge_rect() else { return };
        let table = self.merge_rect().map(|m| m.0).unwrap_or(0);
        self.hirosa = None;
        self.table_edit_pub(move |t| {
            let text_of = |c: &typeset::Cellbox| -> Vec<typeset::Paragraph> {
                c.paragraphs.iter().filter(|p| !p.runs.iter().all(|r| r.text.is_empty())).cloned().collect()
            };
            let mut gathered: Vec<typeset::Paragraph> = Vec::new();
            for r in r0..=r1 {
                let row = &mut t.rows[r];
                let sum: u8 = row[c0..=c1].iter().map(|c| c.col_span.max(1)).sum();
                for c in &row[c0..=c1] {
                    if r > r0 || !std::ptr::eq(c, &row[c0]) {
                        gathered.extend(text_of(c));
                    }
                }
                row.drain(c0 + 1..=c1);
                row[c0].col_span = sum;
                if r > r0 {
                    row[c0].v_merge = typeset::VMerge::Continue;
                    row[c0].paragraphs = vec![typeset::Paragraph {
                        runs: vec![typeset::Run { text: String::new(), size_pt: None, font: None, fmt: Default::default() }],
                        ..Default::default()
                    }];
                }
            }
            let first = &mut t.rows[r0][c0];
            if r1 > r0 {
                first.v_merge = typeset::VMerge::Start;
            }
            first.paragraphs.retain(|p| !p.runs.iter().all(|r| r.text.is_empty()));
            first.paragraphs.extend(gathered);
            if first.paragraphs.is_empty() {
                first.paragraphs.push(typeset::Paragraph {
                    runs: vec![typeset::Run { text: String::new(), size_pt: None, font: None, fmt: Default::default() }],
                    ..Default::default()
                });
            }
        });
        self.retarget_fresh(Target::Cell { table, row: r0, col: c0 });
    }

    /// Selects a cell, a row, a column or the whole table around the caret (Euro-Office's "Select"
    /// submenu): the cell as its text, the others as the block of cells
    pub(crate) fn select_in_table(&mut self, id: &str) {
        let Some((ti, row, col, rows, cols)) = self.cursor_table() else { return };
        if id == "sel-cell" {
            self.hirosa = None;
            self.ed.select_all();
            return;
        }
        let (r0, r1, c0, c1) = match id {
            "sel-row" => (row, row, 0, self.doc.tables().nth(ti).and_then(|t| t.rows.get(row)).map_or(0, |r| r.len().saturating_sub(1))),
            "sel-col" => (0, rows.saturating_sub(1), col, col),
            _ => (0, rows.saturating_sub(1), 0, cols.saturating_sub(1)),
        };
        let len = |t: &Self, r: usize, c: usize| t.ten_no_text(Some((ti, r, c))).len();
        let end_c = c1;
        let a = Ten { cell: Some((ti, r0, c0)), byte: 0 };
        let b = Ten { cell: Some((ti, r1, end_c)), byte: len(self, r1, end_c) };
        self.hirosa = Some((a, b));
    }

    /// Whether the table has no merged cell, no vertical merge and no padding cell: a grid in
    /// which a cell can be split without touching what is merged
    fn table_is_plain(t: &typeset::Table) -> bool {
        t.rows.iter().all(|r| r.iter().all(|c| c.col_span <= 1 && c.v_merge == typeset::VMerge::None && c.row_pad.is_none()))
    }

    /// "Split cell..." is offered for any one cell of a table that has no merged cells, and for a
    /// merged cell (which can be split along its columns). A cell in a table that has merges
    /// elsewhere and is not merged itself cannot be split without moving them, so the entry is
    /// dimmed there
    pub(crate) fn cell_can_split(&self) -> bool {
        let Some((t, row, col)) = self.rp_table_pub() else { return false };
        let Some(c) = t.rows.get(row).and_then(|r| r.get(col)) else { return false };
        c.row_pad.is_none() && c.v_merge == typeset::VMerge::None && (c.col_span > 1 || Self::table_is_plain(t))
    }

    /// The most columns and rows the split window offers for the cell: a merged cell splits along
    /// its columns only, a cell of a plain table into up to 63 columns and 100 rows
    pub(crate) fn cell_split_limits(&self) -> (usize, usize) {
        match self.rp_table_pub() {
            Some((t, row, col)) => {
                let span = t.rows.get(row).and_then(|r| r.get(col)).map_or(1, |c| c.col_span.max(1) as usize);
                if span > 1 { (span, 1) } else { (63, 100) }
            }
            None => (1, 1),
        }
    }

    /// Splits the cell into `c` columns and `r` rows. The grid of the table grows (the cells of the
    /// other rows span the new columns, the other cells of the row are merged down), so that what
    /// is saved as gridSpan and vMerge (odt: spans) keeps the table as it was
    pub(crate) fn cell_split_to(&mut self, c: usize, r: usize) {
        if self.refuse_external_table() {
            return;
        }
        let Some((_, row, col)) = self.rp_table_pub().map(|(t, r, c)| (t.rows.len(), r, c)) else { return };
        let (max_c, max_r) = self.cell_split_limits();
        let (c, r) = (c.clamp(1, max_c), r.clamp(1, max_r));
        if (c <= 1 && r <= 1) || !self.cell_can_split() {
            return;
        }
        self.table_edit_pub(move |t| {
            let blank = |from: &typeset::Cellbox| {
                let mut n = from.clone();
                n.paragraphs = vec![typeset::Paragraph {
                    runs: vec![typeset::Run { text: String::new(), size_pt: None, font: None, fmt: Default::default() }],
                    ..Default::default()
                }];
                n
            };
            let Some(orig) = t.rows.get(row).and_then(|x| x.get(col)).cloned() else { return };
            let span = orig.col_span.max(1) as usize;
            if span > 1 {
                // A merged cell: its columns are shared among the new cells
                let c = c.min(span);
                let (base, extra) = (span / c, span % c);
                let at = |i: usize| (base + usize::from(i < extra)) as u8;
                t.rows[row][col].col_span = at(0);
                for i in 1..c {
                    let mut n = blank(&orig);
                    n.col_span = at(i);
                    t.rows[row].insert(col + i, n);
                }
                return;
            }
            if c > 1 {
                for (ri, rw) in t.rows.iter_mut().enumerate() {
                    if ri == row {
                        for i in 1..c {
                            rw.insert(col + i, blank(&orig));
                        }
                    } else if let Some(x) = rw.get_mut(col) {
                        x.col_span = c as u8;
                    }
                }
                for _ in 1..c {
                    t.marks_col_inserted(col + 1);
                }
                for w in [&mut t.col_mm, &mut t.col_ratio] {
                    if let Some(v) = w.get(col).copied() {
                        w[col] = v / c as f32;
                        for _ in 1..c {
                            w.insert(col + 1, v / c as f32);
                        }
                    }
                }
            }
            if r > 1 {
                let base = t.rows[row].clone();
                for cell in t.rows[row].iter_mut().enumerate().filter(|(i, _)| *i < col || *i >= col + c).map(|(_, x)| x) {
                    cell.v_merge = typeset::VMerge::Start;
                }
                for k in 1..r {
                    let fresh: Vec<typeset::Cellbox> = base.iter().enumerate().map(|(i, x)| {
                        let mut n = blank(x);
                        if i < col || i >= col + c {
                            n.v_merge = typeset::VMerge::Continue;
                        }
                        n
                    }).collect();
                    t.rows.insert(row + k, fresh);
                    t.marks_row_inserted(row + k);
                }
                if let Some(h) = t.row_mm.get(row).copied() {
                    t.row_mm[row] = h / r as f32;
                    for _ in 1..r {
                        t.row_mm.insert(row + 1, h / r as f32);
                    }
                }
                for v in [&mut t.row_exact, &mut t.row_keep] {
                    if let Some(x) = v.get(row).copied() {
                        for _ in 1..r {
                            v.insert(row + 1, x);
                        }
                    }
                }
            }
        });
        self.retarget_fresh(Target::Cell { table: self.cursor_table().map(|t| t.0).unwrap_or(0), row, col });
    }

    // ---- lists ---------------------------------------------------------------------------

    /// "Start new list": the paragraph and the ones after it that share its list become a list of
    /// their own, so the numbering starts at 1 again
    pub(crate) fn list_restart(&mut self) {
        let (pi, _) = self.cursor_para();
        self.checkpoint(false);
        self.flush_target();
        let next_id = self.doc.paragraphs().filter_map(|p| p.list_id).max().unwrap_or(0) + 1;
        let mut seen_old: Option<Option<u32>> = None;
        let mut n = 0usize;
        for b in self.doc.blocks.iter_mut() {
            let typeset::Block::Para(p) = b else { continue };
            if n == pi {
                seen_old = Some(p.list_id);
                p.list_id = Some(next_id);
            } else if n > pi {
                match seen_old {
                    Some(old) if p.list != ListKind::None && p.list_id == old => p.list_id = Some(next_id),
                    Some(_) => break,
                    None => {}
                }
            }
            n += 1;
        }
        self.dirty = true;
        self.relayout_keep();
    }

    /// "Continue numbering": the paragraph joins the list of the nearest list paragraph before it
    pub(crate) fn list_continue(&mut self) {
        let (pi, _) = self.cursor_para();
        self.checkpoint(false);
        self.flush_target();
        let before: Option<u32> = self.doc.paragraphs().take(pi).filter(|p| p.list != ListKind::None).filter_map(|p| p.list_id).last();
        let Some(id) = before else { return };
        let mut old: Option<Option<u32>> = None;
        let mut n = 0usize;
        for b in self.doc.blocks.iter_mut() {
            let typeset::Block::Para(p) = b else { continue };
            if n == pi {
                old = Some(p.list_id);
                p.list_id = Some(id);
            } else if n > pi {
                match old {
                    Some(o) if p.list != ListKind::None && p.list_id == o => p.list_id = Some(id),
                    Some(_) => break,
                    None => {}
                }
            }
            n += 1;
        }
        self.dirty = true;
        self.relayout_keep();
    }

    // ---- actions -------------------------------------------------------------------------

    /// Runs the item of a context menu. False when the id is not one of these
    /// An event of the user: one step of undo of its own (the flag that says "this step took its
    /// checkpoint" is down before and after it, as `run_cmd` does)
    pub(crate) fn ctx_action(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.acted = false;
        let r = self.ctx_action_inner(id, window, cx);
        self.acted = false;
        r
    }

    fn ctx_action_inner(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        match id {
            "page-break-before" => self.para(|p| p.page_break_before = !p.page_break_before),
            "keep-lines" => self.para(|p| p.keep_lines = Some(p.keep_lines != Some(true))),
            "para-adv" => self.dlg_open_para(),
            "link" => self.dlg_open_link(),
            "list-new" => self.list_restart(),
            "list-continue" => self.list_continue(),
            "style-new" => self.style_new_start(),
            "style-update" => self.style_update_from_selection(),
            "f-print-sel" => self.print_selection(),
            "t-row-above" | "t-row-below" | "t-col-left" | "t-col-right" | "t-del-row" | "t-del-col" | "t-del-table" | "t-dist-rows" | "t-dist-cols" => {
                // The ids are those of the table panel
                let id: &'static str = match id {
                    "t-row-above" => "t-row-above",
                    "t-row-below" => "t-row-below",
                    "t-col-left" => "t-col-left",
                    "t-col-right" => "t-col-right",
                    "t-del-row" => "t-del-row",
                    "t-del-col" => "t-del-col",
                    "t-del-table" => "t-del-table",
                    "t-dist-rows" => "t-dist-rows",
                    _ => "t-dist-cols",
                };
                self.rp_press_pub(id);
            }
            "cell-merge" => self.cell_merge(),
            "cell-split" => self.dlg_open_split(),
            "sel-row" | "sel-col" | "sel-cell" | "sel-table" => self.select_in_table(id),
            "cell-top" => self.run_cmd("top", cx),
            "cell-middle" => self.run_cmd("middle", cx),
            "cell-bottom" => self.run_cmd("bottom", cx),
            "cell-left" => self.para(|p| {
                p.align = Align::Left;
                p.align_itta = true;
            }),
            "cell-center" => self.para(|p| {
                p.align = Align::Center;
                p.align_itta = true;
            }),
            "cell-right" => self.para(|p| {
                p.align = Align::Right;
                p.align_itta = true;
            }),
            "cell-just" => self.para(|p| {
                p.align = Align::Justify;
                p.align_itta = true;
            }),
            "cell-dir-h" => self.cell(|c| c.text_dir = Some(typeset::TextDir::LrTb)),
            "cell-dir-90" => self.cell(|c| c.text_dir = Some(typeset::TextDir::TbRl)),
            "cell-dir-270" => self.cell(|c| c.text_dir = Some(typeset::TextDir::BtLr)),
            "table-caption" => self.table_caption(),
            "table-adv" => self.dlg_open_table(),
            "img-adv" => self.dlg_open_image(),
            "img-movefrwd" | "img-movebkwd" => self.run_cmd(id, cx),
            "img-fit" => self.rp_press_pub("i-fit"),
            "edit-header" => self.open_hf(false),
            "edit-footer" => self.open_hf(true),
            _ => {
                let _ = window;
                return false;
            }
        }
        true
    }

    // ---- drawing -------------------------------------------------------------------------

    /// The menu of the right click, drawn by the shared menu widget (`ui::menu`): Euro-Office's
    /// drop-down measures, the icon column, the check marks and the submenu arrows
    pub(crate) fn ctx_menu(&self, dk: bool, win_w: f32, win_h: f32, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let (mx, my) = self.menu_at?;
        let c: Chrome = ui::theme::chrome(dk, ui::theme::App::Doc);
        let us = self.ui_scale;
        fn to_item(m: &Mi) -> ui::menu::Item {
            if m.is_sep() {
                return ui::menu::Item::separator();
            }
            let mut it = ui::menu::Item::new(m.id, m.label).checked(m.checked).enabled(m.enabled);
            if let Some(i) = m.icon {
                it = it.icon(i);
            }
            it.sub = m.sub.iter().map(to_item).collect();
            it
        }
        let items: Vec<ui::menu::Item> = self.menu_items().iter().map(to_item).collect();
        let (w, h) = (ui::menu::width(&items, us), ui::menu::height(&items, us));
        let mx = mx.min((win_w - 28.0 - 2.0 * w).max(0.0));
        // The menu stays inside the window; the coordinates are the window's
        let my = my.min((win_h - self.menu_origin_y - h - 36.0).max(0.0));
        let m = ui::menu::menu(
            "wctx",
            &items,
            self.menu_sub.as_deref(),
            &c,
            us,
            cx,
            |this: &mut Writer, id, window, cx| this.menu_action(id, window, cx),
            |this: &mut Writer, sub, cx| {
                this.menu_sub = sub;
                cx.notify();
            },
        );
        Some(div().absolute().left(px(mx)).top(px(my)).child(m))
    }

    /// The drop-down of the page break button, nested as Euro-Office nests it: page break,
    /// the column break, then the section break with its kinds (next page, continuous, even page,
    /// odd page).
    pub(crate) fn pagebreak_menu(&self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let c: Chrome = ui::theme::chrome(self.dark, ui::theme::App::Doc);
        let us = self.ui_scale;
        let (bx, by, _bw, bh) = self.btn_box.borrow().get("pagebreak").copied().unwrap_or((16.0, 8.0, 0.0, 0.0));
        let items = vec![
            ui::menu::Item::new("page", ui::t!("break_ins_page")),
            ui::menu::Item::new("column", ui::t!("break_column")),
            ui::menu::Item::new("section", ui::t!("break_ins_section")).submenu(vec![
                ui::menu::Item::new("section", ui::t!("break_next")),
                ui::menu::Item::new("section-cont", ui::t!("break_cont")),
                ui::menu::Item::new("section-even", ui::t!("break_even")),
                ui::menu::Item::new("section-odd", ui::t!("break_odd")),
            ]),
        ];
        let w = ui::menu::width(&items, us);
        let x = bx.min((self.room().0 - w - 28.0).max(0.0));
        let m = ui::menu::menu(
            "pagebreak-menu",
            &items,
            self.menu_sub.as_deref(),
            &c,
            us,
            cx,
            |this: &mut Writer, id, _window, cx| {
                this.open_list = None;
                this.menu_sub = None;
                this.choose_extra_list("pagebreak", id, cx);
                cx.notify();
            },
            |this: &mut Writer, sub, cx| {
                this.menu_sub = sub;
                cx.notify();
            },
        );
        div().id("pagebreak-panel").absolute().left(px(x)).top(px(by + bh + 2.0))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(m)
    }
}

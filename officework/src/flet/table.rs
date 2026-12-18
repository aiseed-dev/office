//! **DataTable** (docs/design/flet-client.ja.adoc, "段 5 の状態 (その 2)"; step 5 of
//! the Flet client).
//!
//! Flutter's Material `DataTable` (`data_table.dart`), as the Dart client draws it:
//! a heading row of 56 and data rows of 48, a 1px divider in outline-variant above
//! each data row, 24 of margin at the table's ends and 56 between the columns,
//! text in bodyMedium (14), headings in titleSmall (14, medium). A column is as wide
//! as its widest cell; when exactly one column is not numeric it takes the width
//! that is left, so the table then fills the width it is offered. Numeric columns are
//! right-aligned.
//!
//! The table only shows the data. It does not change `selected`, `sort_column_index`
//! or `sort_ascending`: a click on a heading sends `sort` to its DataColumn, a click
//! on a row or its checkbox sends `select_change` to its DataRow (with the new
//! state), and the checkbox in the heading sends `select_all` to the table; the
//! program changes the properties and the table is drawn again.
//!
//! The columns are laid out one after another, each as a stack of cells of the same
//! height as the rows, so that every row has the height `data_row_min_height` (48);
//! a cell taller than that is clipped. The rows' backgrounds, dividers and hover
//! layers are drawn behind the columns.

use super::boxes::{corner_radii, num, text};
use super::form::{mark, rgb_a, state_color};
use super::*;
use fletview::Prop;

/// Flet's numbers for `ft.Icons.ARROW_UPWARD` and `ARROW_DOWNWARD`
const ARROW_UP: i64 = 66025;
const ARROW_DOWN: i64 = 65985;

/// A side of the table's border: its width and colour
fn border_side(c: &Control, side: &str, k: &Scheme) -> (f32, gpui::Rgba) {
    let Some(b) = c.get("border").and_then(|b| b.get(side)) else { return (0.0, gpui::rgb(0)) };
    (num(b, "width").unwrap_or(1.0) as f32, text(b, "color").and_then(|s| color(s, k)).unwrap_or(gpui::rgb(0)))
}

/// A `BorderSide` property: its width (1 by default) and colour
fn side_prop(c: &Control, prop: &str, k: &Scheme) -> Option<(f32, gpui::Rgba)> {
    let b = c.get(prop)?;
    let w = num(b, "width").unwrap_or(1.0) as f32;
    (w > 0.0).then(|| (w, text(b, "color").and_then(|s| color(s, k)).unwrap_or(gpui::rgb(0))))
}

/// A text style map: size, weight, colour
fn style_of(c: &Control, prop: &str, k: &Scheme) -> (Option<f32>, Option<FontWeight>, Option<gpui::Rgba>) {
    let s = c.get(prop);
    (s.and_then(|s| num(s, "size")).map(|v| v as f32), s.and_then(|s| text(s, "weight")).map(weight), s.and_then(|s| text(s, "color")).and_then(|s| color(s, k)))
}

impl FletView {
    /// The index of the only column that is not numeric, when there is exactly one:
    /// the column that takes the room the others leave (`IntrinsicColumnWidth(flex: 1)`)
    pub(super) fn table_flex_column(&self, c: &Control) -> Option<usize> {
        let cols = self.tree.children(c.id, "columns");
        let mut text_cols = cols.iter().enumerate().filter(|(_, id)| self.tree.get(**id).is_some_and(|d| d.get_bool("numeric") != Some(true)));
        let first = text_cols.next()?;
        text_cols.next().is_none().then_some(first.0)
    }

    /// Whether a table is offered a bounded width: not while a Row is above it with
    /// no control with a `width` in between (a Row offers its children any width)
    pub(super) fn table_width_bounded(&self, c: &Control) -> bool {
        let mut at = c.parent.and_then(|p| self.tree.get(p));
        while let Some(a) = at {
            if a.ctype == "Row" {
                return false;
            }
            if a.get_f64("width").is_some() {
                return true;
            }
            at = a.parent.and_then(|p| self.tree.get(p));
        }
        true
    }

    /// The label of a DataColumn or the content of a DataCell: a string is drawn as text
    fn table_part(&self, c: &Control, prop: &str, cx: &mut Context<Self>) -> Option<AnyElement> {
        match c.get(prop)? {
            Prop::Control(cid) => Some(self.element(*cid, Parent::Bounded, cx)),
            Prop::Value(v) => v.as_str().map(|t| div().whitespace_nowrap().child(SharedString::from(t.to_string())).into_any_element()),
            _ => None,
        }
    }

    /// The box of a Checkbox in a table: 18 with 2px corners; unchecked a 2px
    /// on-surface-variant border, checked primary with a tick, indeterminate (`None`) with a dash
    fn table_checkbox(&self, checked: Option<bool>, enabled: bool) -> AnyElement {
        let k = self.scheme();
        let selected = checked != Some(false);
        let mut b = div().relative().size(px(18.0)).flex_shrink_0().rounded(px(2.0));
        if selected {
            let fill = if enabled { gpui::rgb(k.primary) } else { rgb_a(k.on_surface, 0.38) };
            let ink = if enabled { gpui::rgb(k.on_primary) } else { gpui::rgb(k.surface) };
            b = b.bg(fill).child(mark(checked.is_none(), ink).absolute().top_0().left_0().size(px(18.0)));
        } else {
            b = b.border(px(2.0)).border_color(if enabled { gpui::rgb(k.on_surface_variant) } else { rgb_a(k.on_surface, 0.38) });
        }
        b.into_any_element()
    }

    /// DataTable (`data_table.dart`): see the module's description. `columns`,
    /// `rows`, `sort_column_index`, `sort_ascending`, `show_checkbox_column`,
    /// `show_bottom_border`, `border` (with `border_radius`), `vertical_lines`,
    /// `column_spacing`, `horizontal_margin`, `checkbox_horizontal_margin`,
    /// `data_row_min_height`, `heading_row_height`, `divider_thickness`,
    /// `data_text_style`, `heading_text_style`, `bgcolor`, `data_row_color`,
    /// `heading_row_color` and the events `select_all`, `sort`, `select_change` and
    /// `tap` are read. Like the real client, `horizontal_lines` is not drawn (the
    /// divider of the rows is), and the row colour reads a plain colour or a map of
    /// `selected` and `default`. `gradient`, `clip_behavior`, `on_long_press`,
    /// `on_double_tap`, `show_edit_icon` and `heading_row_alignment` are not read.
    pub(super) fn data_table(&self, c: &Control, cx: &mut Context<Self>) -> AnyElement {
        let k = self.scheme();
        let cols = self.tree.children(c.id, "columns");
        let rows = self.tree.children(c.id, "rows");
        let g = |n: &str, d: f32| c.get_f64(n).map_or(d, |v| v as f32);
        let h_margin = g("horizontal_margin", 24.0);
        let spacing = g("column_spacing", 56.0);
        let heading_h = g("heading_row_height", 56.0);
        let row_h = g("data_row_min_height", 48.0);
        let thick = g("divider_thickness", 1.0);
        let show_bottom = c.get_bool("show_bottom_border") == Some(true);
        let sort_col = c.get_i64("sort_column_index");
        let sort_asc = c.get_bool("sort_ascending") == Some(true);
        let selectable = |r: ControlId| self.tree.get(r).is_some_and(|r| r.has_event("select_change"));
        let any_selectable = rows.iter().any(|r| selectable(*r));
        let display_check = c.get_bool("show_checkbox_column") == Some(true) && any_selectable;
        let check_margin = c.get_f64("checkbox_horizontal_margin").map(|v| v as f32);
        let flex_col = self.table_flex_column(c).filter(|_| self.table_width_bounded(c));
        let dark = k.surface == DARK.surface;
        let icon_ink = if dark { gpui::rgb(0xFFFFFF) } else { gpui::rgba(0x000000DD) };
        let on = gpui::rgb(k.on_surface);
        let divider = gpui::rgb(k.outline_variant);
        let (d_size, d_weight, d_color) = style_of(c, "data_text_style", k);
        let (h_size, h_weight, h_color) = style_of(c, "heading_text_style", k);
        let d_size = d_size.unwrap_or(14.0);
        let h_size = h_size.unwrap_or(14.0);
        let d_ink = d_color.unwrap_or(on);
        let h_ink = h_color.unwrap_or(on);

        // The border adds to the size of the table, inside it
        let [(bt, ct), (br, cr), (bb, cb), (bl, cl)] = ["top", "right", "bottom", "left"].map(|s| border_side(c, s, k));
        let radii = c.get("border_radius").map(corner_radii);
        let mut table = div().id(name("dt", c.id)).relative().flex().flex_row().self_start().pt(px(bt)).pr(px(br)).pb(px(bb)).pl(px(bl));
        if flex_col.is_some() {
            table = table.w_full();
        }
        if let Some(bg) = c.get_str("bgcolor").and_then(|s| color(s, k)) {
            table = table.bg(bg);
        }
        if let Some(r) = radii {
            table = table.rounded_tl(px(r[0])).rounded_tr(px(r[1])).rounded_br(px(r[2])).rounded_bl(px(r[3]));
        }

        // The backgrounds, dividers and hover layers of the rows, behind the columns
        let line = |top: bool, w: f32| div().absolute().left_0().right_0().h(px(w)).bg(divider).when(top, |d| d.top_0()).when(!top, |d| d.bottom_0());
        let strip = |at: f32, h: f32| div().absolute().left(px(bl)).right(px(br)).top(px(bt + at)).h(px(h));
        let mut head = strip(0.0, heading_h);
        if let Some(bg) = state_color(c, "heading_row_color", &[], k) {
            head = head.bg(bg);
        }
        if show_bottom {
            head = head.child(line(false, thick));
        }
        table = table.child(head);
        for (i, rid) in rows.iter().enumerate() {
            let Some(r) = self.tree.get(*rid) else { continue };
            let selected = r.get_bool("selected") == Some(true);
            let states: &[&str] = if selected { &["selected"] } else { &[] };
            let bg = state_color(r, "color", states, k).or_else(|| state_color(c, "data_row_color", states, k)).or(selected.then(|| alpha(gpui::rgb(k.primary), 0.08)));
            let mut layer = strip(heading_h + i as f32 * row_h, row_h).id(name("dtr", *rid));
            if let Some(bg) = bg {
                layer = layer.bg(bg);
            }
            layer = layer.child(if show_bottom { line(false, thick) } else { line(true, thick) });
            if selectable(*rid) {
                let id = *rid;
                let hover = alpha(if dark { gpui::rgb(0xFFFFFF) } else { gpui::rgb(0x000000) }, 0.04);
                layer = layer.cursor_pointer().child(div().absolute().top_0().left_0().size_full().hover(move |s| s.bg(hover))).on_click(cx.listener(move |this, _ev, _window, cx| {
                    cx.stop_propagation();
                    this.table_row_toggle(id, cx);
                }));
            }
            table = table.child(layer);
        }

        // The columns
        let ncols = cols.len();
        let mut cells = div().relative().flex().flex_row().items_start();
        if flex_col.is_some() {
            cells = cells.flex_grow(1.0);
        }
        if display_check {
            let start = check_margin.unwrap_or(h_margin);
            let end = check_margin.unwrap_or(h_margin / 2.0);
            let some = rows.iter().filter(|r| selectable(**r)).any(|r| self.tree.get(*r).is_some_and(|r| r.get_bool("selected") == Some(true)));
            let all = rows.iter().filter(|r| selectable(**r)).all(|r| self.tree.get(*r).is_some_and(|r| r.get_bool("selected") == Some(true)));
            let state = if all { Some(true) } else if some { None } else { Some(false) };
            let id = c.id;
            let mut col = div().flex().flex_col().flex_shrink_0().w(px(start + 18.0 + end));
            let head_cell = div().id(name("dtka", id)).h(px(heading_h)).flex().items_center().pl(px(start)).cursor_pointer().child(self.table_checkbox(state, true)).on_click(cx.listener(move |this, _ev, _window, cx| {
                cx.stop_propagation();
                this.table_select_all(id, cx);
            }));
            col = col.child(head_cell);
            for rid in &rows {
                let id = *rid;
                let on_row = selectable(id);
                let selected = self.tree.get(id).is_some_and(|r| r.get_bool("selected") == Some(true));
                let mut cell = div().id(name("dtk", id)).h(px(row_h)).flex().items_center().pl(px(start)).child(self.table_checkbox(Some(selected), on_row));
                if on_row {
                    cell = cell.cursor_pointer().on_click(cx.listener(move |this, _ev, _window, cx| {
                        cx.stop_propagation();
                        this.table_row_toggle(id, cx);
                    }));
                }
                col = col.child(cell);
            }
            cells = cells.child(col);
        }
        let vlines = side_prop(c, "vertical_lines", k);
        for (j, cid) in cols.iter().enumerate() {
            let Some(dc) = self.tree.get(*cid) else { continue };
            let numeric = dc.get_bool("numeric") == Some(true);
            let sortable = dc.has_event("sort");
            let pad_start = if j == 0 { if display_check && check_margin.is_none() { h_margin / 2.0 } else { h_margin } } else { spacing / 2.0 };
            let pad_end = if j + 1 == ncols { h_margin } else { spacing / 2.0 };
            let mut col = div().relative().flex().flex_col();
            col = if flex_col == Some(j) { col.flex_grow(1.0).flex_shrink_0() } else { col.flex_shrink_0() };
            // The heading: the label, then the sort arrow and 2 (the other way round when numeric)
            let label = self.table_part(dc, "label", cx);
            let sorted = sort_col == Some(j as i64);
            let arrow = if sorted { Some(if sort_asc { ARROW_UP } else { ARROW_DOWN }) } else { None };
            let arrow_el = || -> AnyElement {
                let size = 16.0;
                match arrow {
                    Some(code) => {
                        let ch = fletview::icon_char(code).unwrap_or(' ');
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
                            .text_color(icon_ink)
                            .child(SharedString::from(ch.to_string()))
                            .into_any_element()
                    }
                    None => div().w(px(size)).flex_shrink_0().into_any_element(),
                }
            };
            let mut head = div()
                .id(name("dth", *cid))
                .group(name("dthg", *cid))
                .relative()
                .h(px(heading_h))
                .flex()
                .flex_row()
                .items_center()
                .pl(px(pad_start))
                .pr(px(pad_end))
                .whitespace_nowrap()
                .text_size(px(h_size))
                .line_height(gpui::relative(1.43))
                .text_color(h_ink);
            head = weighted(head, h_weight.unwrap_or(FontWeight::MEDIUM));
            if numeric {
                head = head.justify_end();
            }
            if sortable {
                let ci = j as i64;
                head = head.child(div().absolute().top_0().left_0().size_full().hover(move |s| s.bg(alpha(if dark { gpui::rgb(0xFFFFFF) } else { gpui::rgb(0x000000) }, 0.04))));
                let (id, asc) = (*cid, !sorted || !sort_asc);
                head = head.cursor_pointer().on_click(cx.listener(move |this, _ev, _window, cx| {
                    cx.stop_propagation();
                    this.event(id, "sort", Value::map(vec![("ci", Value::Int(ci)), ("asc", Value::Bool(asc))]));
                    cx.notify();
                }));
                if numeric {
                    head = head.child(div().w(px(2.0)).flex_shrink_0()).child(arrow_el()).children(label);
                } else {
                    head = head.children(label).child(arrow_el()).child(div().w(px(2.0)).flex_shrink_0());
                }
            } else {
                head = head.children(label);
            }
            col = col.child(head);
            for rid in &rows {
                let Some(cell) = self.tree.children(*rid, "cells").get(j).and_then(|c| self.tree.get(*c)) else { continue };
                let mut d = div()
                    .id(name("dtc", cell.id))
                    .h(px(row_h))
                    .flex()
                    .flex_row()
                    .items_center()
                    .overflow_hidden()
                    .pl(px(pad_start))
                    .pr(px(pad_end))
                    .text_size(px(d_size))
                    .line_height(gpui::relative(1.43))
                    .text_color(d_ink);
                if let Some(w) = d_weight {
                    d = weighted(d, w);
                }
                if numeric {
                    d = d.justify_end();
                }
                let content = self.table_part(cell, "content", cx);
                d = if cell.get_bool("placeholder") == Some(true) { d.opacity(0.6) } else { d };
                if cell.has_event("tap") {
                    let id = cell.id;
                    let hover = alpha(if dark { gpui::rgb(0xFFFFFF) } else { gpui::rgb(0x000000) }, 0.04);
                    d = d.cursor_pointer().hover(move |s| s.bg(hover)).on_click(cx.listener(move |this, _ev, _window, cx| {
                        cx.stop_propagation();
                        this.event(id, "tap", Value::Nil);
                    }));
                }
                col = col.child(d.children(content));
            }
            if let (Some((w, ink)), true) = (vlines, j > 0 || display_check) {
                col = col.child(div().absolute().top_0().bottom_0().left(px(-w / 2.0)).w(px(w)).bg(ink));
            }
            cells = cells.child(col);
        }
        table = table.child(cells);
        // The border, over everything: one frame when the sides alike, else four lines
        let sides = [(bt, ct), (br, cr), (bb, cb), (bl, cl)];
        if sides.iter().any(|s| s.0 > 0.0) {
            let alike = sides.iter().all(|s| s.0 == bt && s.1 == ct);
            if alike {
                let mut frame = div().absolute().top_0().left_0().size_full().border(px(bt)).border_color(ct);
                if let Some(r) = radii {
                    frame = frame.rounded_tl(px(r[0])).rounded_tr(px(r[1])).rounded_br(px(r[2])).rounded_bl(px(r[3]));
                }
                table = table.child(frame);
            } else {
                let edge = |d: gpui::Div, w: f32, ink: gpui::Rgba| if w > 0.0 { Some(d.absolute().bg(ink)) } else { None };
                table = table
                    .children(edge(div().top_0().left_0().right_0().h(px(bt)), bt, ct))
                    .children(edge(div().bottom_0().left_0().right_0().h(px(bb)), bb, cb))
                    .children(edge(div().top_0().bottom_0().left_0().w(px(bl)), bl, cl))
                    .children(edge(div().top_0().bottom_0().right_0().w(px(br)), br, cr));
            }
        }
        table.into_any_element()
    }

    /// A click on a row or on its checkbox: `select_change` with the new state
    /// (the table does not change `selected` itself)
    pub(super) fn table_row_toggle(&mut self, row: ControlId, cx: &mut Context<Self>) {
        let Some(r) = self.tree.get(row) else { return };
        let to = r.get_bool("selected") != Some(true);
        self.event(row, "select_change", Value::Bool(to));
        cx.notify();
    }

    /// The checkbox in the heading: `select_all` with the state every row gets
    /// (selected unless all are), or, without a handler for it, `select_change` for
    /// each selectable row that is not in that state
    pub(super) fn table_select_all(&mut self, table: ControlId, cx: &mut Context<Self>) {
        let rows: Vec<ControlId> = self.tree.children(table, "rows").into_iter().filter(|r| self.tree.get(*r).is_some_and(|r| r.has_event("select_change"))).collect();
        let selected = |r: &ControlId| self.tree.get(*r).is_some_and(|r| r.get_bool("selected") == Some(true));
        // Everything selected: unselect; some or none: select
        let to = !rows.iter().all(selected);
        if self.tree.get(table).is_some_and(|t| t.has_event("select_all")) {
            self.event(table, "select_all", Value::Bool(to));
        } else {
            for r in rows.iter().filter(|r| selected(r) != to) {
                self.event(*r, "select_change", Value::Bool(to));
            }
        }
        cx.notify();
    }
}

//! A press of the left button on the grid. `mouse_down_at` asks one part after the other, from what
//! is drawn on top to the cells; each part says whether it took the press.

use crate::*;

impl Calc {
    /// The left button is pressed (a place in the grid area). The pressed cell is the start of the
    /// selection. An open menu closes (a press on its rows does not come here).
    pub(crate) fn mouse_down_at(&mut self, x: f32, y: f32, shift: bool, ctrl: bool, clicks: usize) {
        if self.press_shape_text(x, y, shift, clicks) {
            return;
        }
        // A click on the editor box of the cell being edited puts the caret there
        if self.edit_click(x, y, shift, clicks) {
            self.bar_edit = false;
            return;
        }
        // The keyboard goes back from the panels to the sheet
        self.fl_focus = false;
        self.menu_at = None;
        self.menu_direct = false;
        self.close_pick();
        self.border_pal = None;
        self.sp_focus = false;
        // A button release that was missed must not go on in this press
        self.size_drag = None;
        self.drag = None;
        self.head_drag = None;
        self.fill_drag = None;
        self.shape_drag = None;
        self.img_drag = None;
        self.grabbed = false;
        self.rdrag = None;
        self.shape_rot = None;
        self.pt_drag = None;
        if std::env::var_os("JO_MOUSE_LOG").is_some() {
            eprintln!(
                "down x={x:.1} y={y:.1} clicks={clicks} grip={:?}",
                self.size_grip_at(x, y)
            );
        }
        // What is drawn on top comes first
        if self.press_tool(x, y)
            || self.press_handles(x, y, ctrl, clicks)
            || self.press_shape(x, y, ctrl, clicks)
            || self.press_file_object(x, y, clicks)
            || self.press_fill_handle(x, y, ctrl, clicks)
            || self.press_size_grip(x, y)
            || self.press_headers(x, y, shift)
        {
            return;
        }
        let Some(p) = self.cell_at(x, y) else { return };
        // Anywhere in a merged cell is its first cell: the covered cells must not be written to
        let p = self.merge_of(p).map(|(a, _)| a).unwrap_or(p);
        if self.press_reference(p) || (ctrl && !shift && self.open_link_at(p)) {
            return;
        }
        // An entry that data validation refuses stays, and so does the cursor
        if !self.commit() || self.press_brush(p, shift) {
            return;
        }
        self.press_cell(p, shift, clicks);
    }

    /// The text of a shape is edited: a press on that shape stays in it. A press elsewhere leaves it
    /// and goes on as an ordinary press
    fn press_shape_text(&mut self, x: f32, y: f32, shift: bool, clicks: usize) -> bool {
        if self.shape_text_active() {
            let on = self
                .shape_edit
                .as_ref()
                .and_then(|e| self.shape_by(e.target))
                .and_then(|sp| self.shape_rect(sp))
                .is_some_and(|(sx, sy, w, h)| x >= sx && x <= sx + w && y >= sy && y <= sy + h);
            if on {
                // The caret goes where the pointer is; a double click takes the word, a triple click all
                let at = self.shape_hit.borrow().as_ref().map(|h| h.byte_at(x, y));
                if let Some((_, ed)) = &mut self.prompt {
                    if let Some(at) = at {
                        ed.move_to(at.min(ed.text().len()), shift);
                    }
                    match clicks {
                        2 => {
                            ed.select_word();
                        }
                        n if n >= 3 => ed.select_all(),
                        _ => {}
                    }
                }
                // A drag after a double or triple click keeps the word or the text selected
                self.edit_drag = if clicks == 1 { 3 } else { 0 };
                self.caret_on = true;
                return true;
            }
            self.finish_shape_text();
        }
        false
    }

    /// A shape of the gallery that waits for its place, the pen and the eraser: they come before the
    /// shapes and the cells
    fn press_tool(&mut self, x: f32, y: f32) -> bool {
        // A shape from the gallery waits: the press starts its rectangle
        if self.shape_pending.is_some() && x >= self.head_w() && y >= self.head_h() {
            self.shape_rubber = Some(((x, y), (x, y)));
            return true;
        }
        // The pen and the eraser leave the cells alone
        if let Some(t) = self.tool {
            if x >= self.head_w() && y >= self.head_h() {
                if t == 2 {
                    // The eraser takes the stroke under the pointer
                    match self.ink_at(x, y) {
                        Some(i) => {
                            self.checkpoint();
                            self.sheet_mut().shapes_new.remove(i);
                            self.dirty = true;
                            self.status = ui::t!("one_stroke_erased_ctrl").into();
                        }
                        None => self.status = ui::t!("trace_along_stroke").into(),
                    }
                } else {
                    self.ink_cur = Some(vec![(x, y)]);
                }
                return true;
            }
        }
        false
    }

    /// The points of the shape whose points are edited, and the turning handle. They lie on the shape,
    /// so they are looked at before it
    fn press_handles(&mut self, x: f32, y: f32, ctrl: bool, clicks: usize) -> bool {
        if let Some(i) = self.point_edit {
            if ctrl {
                // Ctrl+click adds or removes a point
                if self.point_add_or_remove(x, y) {
                    return true;
                }
            } else if let Some((k, kind)) = self.point_hit(i, x, y) {
                self.commit();
                // A double click on a point changes between a corner and a curve
                if clicks >= 2 && kind == PtHandle::Vertex {
                    self.point_toggle_curve(k);
                    return true;
                }
                self.grabbed = true;
                self.pt_drag = Some((k, kind));
                self.status = ui::t!("holding_point_ctrl_click").into();
                return true;
            }
        }
        // The turning handle of the selected shape (the circle above its frame)
        if let Some(i) = self.shape_sel {
            if let Some((hx, hy)) = self.shape_rot_handle(i) {
                if (x - hx).hypot(y - hy) <= 9.0 {
                    self.commit();
                    self.grabbed = true;
                    self.shape_rot = Some(i);
                    self.status = ui::t!("rotates_shift_15_steps").into();
                    return true;
                }
            }
        }
        false
    }

    /// A shape made in the app is selected and can be dragged. A press elsewhere ends its selection
    fn press_shape(&mut self, x: f32, y: f32, ctrl: bool, clicks: usize) -> bool {
        if let Some((i, (sx, sy), corner)) = self.shape_at(x, y) {
            self.commit();
            // A picture or a shape of the file that was selected is so no longer: Delete would
            // take it after the shape
            self.img_sel = None;
            self.rsel = None;
            // Ctrl+click adds the shape to the selection or takes it out (for aligning)
            if ctrl {
                if self.shape_sel == Some(i) {
                    self.shape_sel = if self.shape_multi.is_empty() {
                        None
                    } else {
                        Some(self.shape_multi.remove(0))
                    };
                } else if let Some(k) = self.shape_multi.iter().position(|&m| m == i) {
                    self.shape_multi.remove(k);
                } else if self.shape_sel.is_none() {
                    self.shape_sel = Some(i);
                } else {
                    self.shape_multi.push(i);
                }
                let n = self.shape_sel.is_some() as usize + self.shape_multi.len();
                self.status = ui::tf!(
                    "shapes_selected_right_click",
                    n
                )
                .into();
                return true;
            }
            self.shape_sel = Some(i);
            // A double click puts the caret in the text of the shape
            if clicks >= 2 && self.begin_shape_text() {
                return true;
            }
            self.grabbed = true;
            self.shape_multi.clear();
            self.shape_drag = Some((i, (x, y), (sx, sy), corner));
            self.status = if corner {
                ui::t!("drag_bottom_right_corner").into()
            } else {
                ui::t!("shape_selected_drag_move").into()
            };
            return true;
        }
        self.shape_sel = None;
        // The editing of the points ends too: handles of a shape that is not selected do nothing
        self.point_edit = None;
        self.pt_drag = None;
        self.shape_multi.clear();
        false
    }

    /// The shapes of the file, and the pictures
    fn press_file_object(&mut self, x: f32, y: f32, clicks: usize) -> bool {
        // A shape or text box that another program put into the file
        if self.rshape_press(x, y, clicks) {
            return true;
        }
        if self.rsel.is_none() && self.rshape_at(x, y).is_some() {
            return true; // part of a group, a diagram or a chart: the status bar says so
        }
        // A picture (also a chart that is a picture)
        if let Some((i, (sx, sy), corner)) = self.image_at(x, y) {
            self.commit();
            self.grabbed = true;
            self.img_sel = Some(i);
            self.img_drag = Some((i, (x, y), (sx, sy), corner));
            self.status = if corner {
                ui::t!("drag_corner_resize_aspect").into()
            } else {
                ui::t!("image_selected_drag_move").into()
            };
            return true;
        }
        self.img_sel = None;
        if self.read_image_at(x, y) {
            // A drawing of the file that is only carried over cannot be moved
            self.status = ui::t!(
                "images_loaded_file_cant"
            )
            .into();
        }
        false
    }

    /// The fill handle (the small square at the lower right corner of the selection). A double click
    /// fills down as far as the neighbour column goes, a drag as far as it is pulled
    fn press_fill_handle(&mut self, x: f32, y: f32, ctrl: bool, clicks: usize) -> bool {
        if self.tool.is_none() && self.fn_args.is_none() && self.ref_pick.is_none() {
            let (fa, fb) = self.fill_corner();
            if let Some((_, _, x1, y1)) = self.range_px(fa, fb) {
                if (x - x1).abs() <= 5.0 && (y - y1).abs() <= 5.0 {
                    self.commit();
                    if clicks >= 2 {
                        self.fill_handle_auto();
                    } else {
                        self.fill_drag = Some((fa, fb, fb, ctrl));
                        self.status =
                            ui::t!("drag_down_right_copy")
                                .into();
                    }
                    return true;
                }
            }
        }
        false
    }

    /// The edge between two headers. The number of clicks is not used: two drags within 400 ms count as
    /// a double click on Wayland, and the second drag must stay a drag
    fn press_size_grip(&mut self, x: f32, y: f32) -> bool {
        if let Some((is_col, idx)) = self.size_grip_at(x, y) {
            self.commit();
            if std::env::var_os("JO_MOUSE_LOG").is_some() {
                eprintln!("grip: col={is_col} idx={idx} x={x:.0} y={y:.0}");
            }
            self.size_drag = Some(SizeDrag {
                col: is_col,
                idx,
                grab: if is_col { x } else { y },
                base: if is_col { self.col_px(idx) } else { self.row_px(idx) },
                moved: false,
            });
            return true;
        }
        false
    }

    /// The outline area, the corner (the whole sheet) and the headers of columns and rows
    fn press_headers(&mut self, x: f32, y: f32, shift: bool) -> bool {
        // The outline area (buttons act through their own handlers; the rest does nothing)
        if self.show_headers && (x < self.og_w() || y < self.og_h()) {
            return true;
        }
        if x < self.head_w() && y < self.head_h() && self.show_headers {
            if !self.commit() {
                return true;
            }
            // To the ends of the sheet, as a header does; Ctrl+A takes the used range
            self.anchor = Some(Pos::new(LAST_ROW, LAST_COL));
            self.cursor = Pos::new(0, 0);
            self.sync_input();
            self.status = ui::t!("selected_whole_sheet").into();
            return true;
        }
        // A header selects its column or row, a drag several
        if y < self.head_h() && x >= self.head_w() {
            if let Some(c) = self.col_at(x) {
                if !self.commit() {
                    return true;
                }
                if shift {
                    // From the column where the selection began
                    let a = if self.whole_line_selected() { self.anchor.map_or(self.cursor.col, |p| p.col) } else { self.cursor.col };
                    self.select_cols(a, c);
                } else {
                    self.select_cols(c, c);
                    self.head_drag = Some((true, c));
                }
            }
            return true;
        }
        if x < self.head_w() && y >= self.head_h() {
            if let Some(r) = self.row_at(y) {
                if !self.commit() {
                    return true;
                }
                if shift {
                    let a = if self.whole_line_selected() { self.anchor.map_or(self.cursor.row, |p| p.row) } else { self.cursor.row };
                    self.select_rows(a, r);
                } else {
                    self.select_rows(r, r);
                    self.head_drag = Some((false, r));
                }
            }
            return true;
        }
        false
    }

    /// A cell pressed while a formula waits for a reference: the reference goes into the field of the
    /// function arguments, or to the caret of the formula that is typed
    fn press_reference(&mut self, p: Pos) -> bool {
        if self.fn_args.is_some() {
            let a1 = p.a1();
            if let Some(a) = &mut self.fn_args {
                if a.eds.is_empty() {
                    return true;
                }
                let i = a.focus.min(a.eds.len() - 1);
                a.eds[i] = Editor::new(&a1);
                a.eds[i].move_to(a1.len(), false);
                a.pick_from = Some(p);
            }
            self.fn_args_recalc();
            return true;
        }
        // Only where the formula waits for a reference (after = ( , or an operator); elsewhere the
        // press finishes the entry and moves
        if (self.editing() || self.edit_armed) && self.input.text().starts_with('=') {
            // A reference put in by the keys or by a click is replaced by the next click
            let live = self.ref_kb_live_range();
            if live.is_some() || self.ref_expected() {
                let a1 = self.ref_disp(p);
                if let Some(r) = live {
                    let mut t = self.input.text().to_string();
                    t.replace_range(r.clone(), &a1);
                    self.input = Editor::new(&t);
                    self.input.move_to(r.start + a1.len(), false);
                } else {
                    self.input.insert(&a1);
                }
                let end = self.input.cursor();
                self.ref_pick = Some((p, end - a1.len()..end));
                self.ref_kb = Some((p, p, end - a1.len()..end));
                return true;
            }
        }
        false
    }

    /// The format painter, if it is held, paints the pressed place
    fn press_brush(&mut self, p: Pos, shift: bool) -> bool {
        if let Some(f) = self.brush.take() {
            // A large table has a format for each column, not for each cell
            if self.is_large() {
                self.cursor = p;
                self.sync_input();
                self.large_refuse();
                return true;
            }
            self.checkpoint();
            // A click paints an area as big as the source range; a selection gets the pattern
            // repeated over it (Euro-Office)
            let (a, b) = if shift && self.anchor.is_some() {
                self.sel_rect()
            } else {
                let (h, w) = (f.len() as u32, f.first().map_or(1, |r| r.len()) as u32);
                (p, Pos::new(p.row + h.max(1) - 1, p.col + w.max(1) - 1))
            };
            self.paint_brush(&f, a, b);
            self.brush_paint = Some((f, (a, b)));
            self.cursor = p;
            // A drag from here selects the range that is painted when the button goes up
            if !shift {
                self.anchor = None;
                self.drag = Some(p);
            }
            self.sync_input();
            self.status = ui::tf!("format_painted_onto_ctrl", p.a1()).into();
            return true;
        }
        false
    }

    /// Ctrl+click on a cell with a link opens it
    fn open_link_at(&mut self, p: Pos) -> bool {
        let Some(url) = self.sheet().links.get(&p).cloned() else { return false };
        if let Some(place) = url.strip_prefix('#') {
            self.go_to_link_place(place);
            return true;
        }
        // Only http, https and mailto links go to the OS; a received
        // workbook can carry file:, program paths or other schemes.
        if !ui::link_goes_outside(&url) {
            self.status = ui::tf!("link_not_opened", url).into();
            return true;
        }
        self.status = match ui::open_outside(&url) {
            ui::Opened::Yes => ui::tf!("opening", url).into(),
            ui::Opened::JustNow => ui::t!("just_opened_give_window").into(),
            ui::Opened::Failed => ui::tf!("no_application_associated_file", url).into(),
        };
        true
    }

    /// Goes to a place in the workbook (`Sheet2!B5`, `B5`, `A1:C9`)
    fn go_to_link_place(&mut self, place: &str) {
        let (name, refs) = match place.split_once('!') {
            Some((n, r)) => (Some(n.trim_matches('\'')), r),
            None => (None, place),
        };
        let sheet = match name {
            Some(n) => match self.book.sheets.iter().position(|s| s.name == n) {
                Some(i) => i,
                None => {
                    self.status = ui::tf!("sheet_not_found", n).into();
                    return;
                }
            },
            None => self.active,
        };
        let mut ends = refs.split(':').map(Pos::parse);
        let Some(first) = ends.next().flatten() else {
            self.status = ui::tf!("link_target_not_valid", place).into();
            return;
        };
        if self.go_to_cell(sheet, first, ends.next().flatten()) {
            self.status = ui::tf!("jumped_link_target", place).into();
        }
    }

    /// An ordinary press on a cell: it is selected, and a double click edits it
    fn press_cell(&mut self, p: Pos, shift: bool, clicks: usize) {
        if shift {
            // Shift+click extends from the active cell: it stays, the far corner goes to the click
            if let Some(origin) = self.whole_line_origin() {
                self.cursor = origin;
            }
            self.sel_box = None;
            self.anchor = Some(p);
        } else {
            self.anchor = None;
            self.drag = Some(p);
            self.cursor = p;
        }
        self.sync_input();
        // A double click edits in the cell: the next keys add to its text
        if clicks >= 2 {
            self.edit_enter = false;
            self.bar_edit = false;
            self.edit_armed = true;
            self.input.move_to(self.input.text().len(), false);
            self.status = ui::t!("editing_typing_appends_cell").into();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A link to a place in the workbook: what is being typed goes into its cell first, and a
    /// place that cannot be read leaves the sheet as it is
    #[gpui::test]
    fn a_link_inside_the_workbook_keeps_what_is_being_typed(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _| {
            this.book.sheets.push(book::Sheet { name: "Other".into(), ..Default::default() });
            let (link, bad) = (Pos::new(2, 1), Pos::new(3, 1));
            this.sheet_mut().links.insert(link, "#Other!B5:C6".into());
            this.sheet_mut().links.insert(bad, "#Other!nowhere".into());
            let (x, y) = this.cell_origin_px(bad).unwrap();
            this.mouse_down_at(x + 5.0, y + 5.0, false, true, 1);
            assert_eq!(this.active, 0, "{}", this.status);
            this.cursor = Pos::new(0, 0);
            this.sync_input();
            this.input.insert("typed");
            let (x, y) = this.cell_origin_px(link).unwrap();
            this.mouse_down_at(x + 5.0, y + 5.0, false, true, 1);
            this.mouse_up();
            assert_eq!((this.active, this.cursor, this.anchor), (1, Pos::new(4, 1), Some(Pos::new(5, 2))));
            this.show_sheet(0);
            this.cursor = Pos::new(0, 0);
            this.sync_input();
            assert_eq!(this.input.text(), "typed", "the entry is lost");
            // A place far away comes into view
            this.sheet_mut().links.insert(link, "#Other!B500".into());
            let (x, y) = this.cell_origin_px(link).unwrap();
            this.mouse_down_at(x + 5.0, y + 5.0, false, true, 1);
            assert_eq!((this.active, this.cursor), (1, Pos::new(499, 1)));
            assert!(this.cell_origin_px(this.cursor).is_some(), "the place is not shown");
        });
    }

    /// A result on another sheet: each sheet keeps its frozen panes, also in the saved workbook,
    /// and what is being typed is kept
    #[gpui::test]
    fn going_to_a_result_on_another_sheet_keeps_the_frozen_panes(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _| {
            this.book.sheets.push(book::Sheet { name: "Other".into(), ..Default::default() });
            this.show_sheet(1);
            this.cursor = Pos::new(6, 2);
            this.sync_input();
            this.input.insert("needle");
            assert!(this.commit());
            this.show_sheet(0);
            this.frozen = Some(Pos::new(1, 0));
            this.cursor = Pos::new(4, 0);
            this.sync_input();
            this.toggle_search_panel();
            this.sp.within = crate::search::Within::Workbook;
            this.sp.find = Editor::new("needle");
            this.sp_search();
            assert_eq!(this.sp.hits.len(), 1);
            this.input.insert("typed");
            this.sp_goto(0);
            assert_eq!((this.active, this.cursor), (1, Pos::new(6, 2)));
            this.freeze_into_book();
            let rows = |i: usize| this.book.sheets[i].freeze.map(|f| f.frozen_rows);
            assert_eq!((rows(0), rows(1)), (Some(1), None));
            this.show_sheet(0);
            this.cursor = Pos::new(4, 0);
            this.sync_input();
            assert_eq!(this.input.text(), "typed", "the entry is lost");
        });
    }

    /// The row that is gone to is seen in full, above the scroll bar, at any size of the screen's
    /// parts and at any zoom
    #[gpui::test]
    fn the_row_that_is_gone_to_is_above_the_scroll_bar(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _| {
            for (us, pane_h, zoom) in [(1.0f32, 525.0f32, 1.0f32), (1.5, 380.0, 1.0), (1.0, 525.0, 2.0), (2.0, 300.0, 0.5)] {
                (this.ui_scale, this.zoom) = (us, zoom);
                (this.view_w_px, this.view_h_px) = (1260.0, 770.0);
                this.pane_box.set((0.0, 245.0, 1200.0, pane_h));
                this.view = Pos::new(0, 0);
                assert!(this.go_to_cell(0, Pos::new(59, 1), None));
                let (_, y) = this.cell_origin_px(this.cursor).unwrap();
                let bottom = y + this.row_px(59);
                let end = pane_h - us * ui::scrollbar::THICKNESS;
                assert!(bottom <= end + 0.5, "{us} {zoom}: the row ends at {bottom}, the pane at {end}");
                // And not more than needed: one more row would not fit
                assert!(bottom + this.row_px(59) > end, "{us} {zoom}: the row ends at {bottom}, the pane at {end}");
            }
        });
    }
}

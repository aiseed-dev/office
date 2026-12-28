//! The window of the sheet: what is brought up to date before a frame is drawn, and how the
//! ribbon, the panels, the grid and the bars stand together.
use crate::view::InputSink;
use crate::*;
use ui::theme::Chrome;

impl Render for Calc {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.settle();
        self.register_sheet_fonts(cx);
        // The places of the buttons are of this frame only. If they were kept, the buttons of the
        // tab before would stay, and a list or a checking tool would go to the wrong place
        self.btn_box.borrow_mut().clear();
        self.take_window_size(window, cx);
        note_frame();
        // A terminal that was just opened gets the keys, once
        if std::mem::take(&mut self.terminal_focus) {
            if let Some(t) = &self.terminal {
                let h = t.read(cx).focus_handle().clone();
                window.focus(&h, cx);
            }
        }

        // The size of the text on the screen (Ctrl+= / Ctrl+-, View tab). The text and buttons of
        // the ribbon, formula bar, menus, headings and status bar follow it. Separate from the
        // grid zoom
        let us = self.ui_scale;
        // The colours are Euro-Office's (ui::theme): theme-white, or theme-night in dark mode. The
        // cells stay white in both
        let dark = self.dark;
        let chrome = ui::theme::chrome(dark, ui::theme::App::Sheet);
        ui::theme::set_dark(dark);

        // The order of the calls below matters where they change the state (the ribbon can leave a
        // tab that is gone; the status bar, the File page and the panels note what they show)
        let part = self.part.is_some();
        let top = self.title_row(&chrome, us, cx);
        let (bar, part_ribbon) = self.view_ribbon(part, top, chrome, us, cx);
        let formula_bar = self.view_formula_bar(chrome, us, window, cx);
        let (grid, filter_overlay) = self.view_grid(chrome, us, dark, window, cx);
        let status_bar = self.view_status_bar(chrome, us, cx);
        let watch_bar = self.view_watch_bar(us, chrome, cx);
        let pane = self.grid_pane(grid, filter_overlay, &chrome, us, window, cx);
        let border_palette = self.view_border_palette(us, chrome, cx);
        // A part without a ribbon has no panels; the File page covers the strips
        let bare = part && !part_ribbon;
        let (left_panel, right_panel) = if bare { (None, None) } else { self.panels(window, cx) };
        let strips = (!bare && self.tab != 0).then(|| self.side_strips(cx));
        let (left_strip, right_strip) = strips.unzip();
        let pick_panel = self.view_pick_panel(us, chrome, cx);
        // The menu a ribbon button opens (the Format button) goes at the root, in the window's
        // coordinates, so that it can come out below the ribbon
        let ribbon_menu = self.view_rib_menu(us, chrome, cx);

        // The panels take room of their own: the grid gets narrower, and its row headings and
        // first column stay in view. `min_w(0)` is needed: by default a flex item is not narrower
        // than its content, and the grid would push the right panel out of the window
        let middle = div()
            .flex_1()
            .min_w(px(0.0))
            .h_full()
            .flex()
            .flex_col()
            .children((!part && self.tab != 0 && self.show_formula_bar).then_some(formula_bar))
            .child(div().flex_1().min_h(px(0.0)).flex().flex_row().child(pane));
        let row = div()
            .flex_1()
            .overflow_hidden()
            .flex()
            .flex_row()
            .children(left_strip)
            .children(left_panel)
            .child(middle)
            .children(right_panel)
            .children(right_strip);
        // The terminal (View > Terminal) stands below the grid, above the sheet tabs
        let terminal = (self.terminal_open && !part).then(|| {
            let line = div().flex_none().h(px(us * 240.0)).border_t_1().border_color(chrome.divider);
            line.children(self.terminal.clone())
        });
        let notes = if part { None } else { self.read_notes(us) };
        self.window_root(&chrome, cx)
            .children((!part || part_ribbon).then_some(bar))
            .child(row)
            .children(terminal)
            .children(watch_bar.filter(|_| !part))
            .children((!part && (self.tab != 0 || self.embedded)).then_some(status_bar))
            .children(notes)
            // The lists and the border palette go at the root of the window, in its coordinates:
            // inside the grid pane they would be clipped, and a list opened from the ribbon could
            // not come out right below its button. They come after the sheet tabs and the status
            // bar: drawn later means in front, so a list opened near the bottom is not hidden
            .children(border_palette)
            .children(pick_panel)
            .children(ribbon_menu)
            .children(self.symbol_menu_view(&chrome, us, cx))
            .child(self.root_place_mark())
            .children(self.macro_dialog(&chrome, us, cx))
            // The edges to resize the window by: drawn last, they get the mouse first
            .children(if part { Vec::new() } else { ui::resize_edges(window) })
    }
}

/// With `JO_SELFTEST` each frame leaves a line, which shows whether the screen is really drawn: when
/// the lines stop and the timer goes on, it is the presenting that has stopped
fn note_frame() {
    static FRAMES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    if std::env::var_os("JO_SELFTEST").is_some() {
        eprintln!("render #{}", FRAMES.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
    }
}

impl Calc {
    /// Brings the state that follows from other state up to date
    fn settle(&mut self) {
        // The runs of the text of a shape follow what was typed
        self.shape_sync();
        // A page of the advanced settings that was left without Apply keeps nothing
        if self.tab != 0 || self.file_view != 2 {
            ui::filemenu::discard_held();
        }
        self.set_dialog_shift();
        // A format command that a large table refused: the reason is what the status bar says
        if let Some(why) = self.fmt_refusal.take() {
            self.status = why;
        }
        // Only one drop-down stays open: the one opened last wins
        self.popups_settle();
        // The macros dialog's code follows a caret that moved
        if let Some(d) = self.macro_dlg.as_mut() {
            d.settle();
        }
    }

    /// Registers the sheet's fonts before drawing with them. GPUI keeps the answer to a family
    /// lookup, a failed one too, and adding fonts later does not clear it; a family asked for
    /// before it is added stays on the fallback font. So the fonts the cells and text boxes name
    /// are gathered and added first, again whenever the sheet changes
    fn register_sheet_fonts(&mut self, cx: &mut Context<Self>) {
        let key = {
            let sh = self.sheet();
            (self.active, self.edits, sh.cells.len(), sh.shapes.len() + sh.shapes_new.len(), self.book.path.clone())
        };
        // The notice for a sheet that has grown long: counted once after an edit
        if self.long_check {
            self.check_long_sheets();
        }
        if self.fonts_key.as_ref() != Some(&key) {
            self.fonts_key = Some(key);
            for name in &self.sheet_fonts() {
                let _ = self.screen_family(name);
            }
        }
        if !self.fonts_want.borrow().is_empty() {
            self.register_fonts(cx);
        }
    }

    /// The names of the fonts on the sheet
    fn sheet_fonts(&self) -> std::collections::BTreeSet<String> {
        let sh = self.sheet();
        let cells = sh.cells.values().filter_map(|c| c.fmt.font.clone());
        let columns = sh.data.iter().flat_map(|d| (0..d.cols()).filter_map(|c| d.format(c).and_then(|f| f.font.clone())));
        let default = self.book.default_font.as_ref().map(|(n, _)| n.clone());
        let runs = sh.rich_runs.values().flatten().filter_map(|r| r.font.clone());
        let shapes = sh.shapes.iter().chain(&sh.shapes_new).filter_map(|sp| sp.text_fmt.font.clone());
        cells.chain(columns).chain(default).chain(runs).chain(shapes).collect()
    }

    /// Notes the size of the window: how many rows and columns are shown follows it. A part
    /// (Flet's OfficeworkSheet) takes the size of its own grid pane
    fn take_window_size(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.part.is_none() {
            self.view_w_px = f32::from(window.viewport_size().width);
            self.view_h_px = f32::from(window.viewport_size().height);
            return;
        }
        let before = (self.view_w_px, self.view_h_px);
        self.part_size(window);
        if before != (self.view_w_px, self.view_h_px) {
            // The room is known only after a frame is laid out: draw once more
            cx.notify();
        }
    }

    /// The title row is the shared one (ui::winbar); the shell draws the window buttons
    fn title_row(&self, chrome: &Chrome, us: f32, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let title = self
            .shown_path()
            .and_then(|q| q.file_name().map(|n| n.to_string_lossy().to_string()))
            .unwrap_or_else(|| ui::t!("untitled_workbook").into());
        let title = if self.damaged_now().is_some() { ui::tf!("damaged_title", title).to_string() } else { title };
        ui::winbar::title_row(
            &[("save", "save"), ("pdf", "print"), ("undo", "undo"), ("redo", "redo")],
            &title,
            self.dirty,
            "",
            chrome,
            us,
            cx,
            |this: &mut Calc, id, cx| {
                // The print icon opens the File > Print page, as in Euro-Office
                if id == "pdf" {
                    this.print_open();
                } else {
                    this.run_cmd(id, cx);
                }
                cx.notify()
            },
            (!ui::winbar::shell_has_controls()).then(|| {
                Box::new(|this: &mut Calc, _w: &mut Window, cx: &mut Context<Calc>| this.request_quit(cx)) as _
            }),
        )
    }

    fn window_root(&self, chrome: &Chrome, cx: &mut Context<Self>) -> gpui::Div {
        // The window's base font is named, so bold text (panel headings, dialog titles) finds its
        // bold face; the default system font has no bold here
        let font = ui::uifont::ui_family().map(SharedString::from).unwrap_or_else(|| self.font_name.clone());
        let root = div()
            .size_full()
            .flex()
            .flex_col()
            .bg(chrome.toolbar)
            .relative()
            .font_family(font)
            .key_context("jo_sheet")
            .track_focus(&self.focus)
            // A press that nothing handled closes the open drop-downs: the capture listener notes
            // what is open, the bubble listener (reached only when no popup or button stopped the
            // press) closes it if nothing changed
            .capture_any_mouse_down(cx.listener(|this: &mut Calc, _, _, _| this.popups_note_press()))
            .on_any_mouse_down(cx.listener(|this: &mut Calc, _, _, cx| this.popups_press_outside(cx)));
        Calc::key_handlers(root, cx)
    }

    /// Notes where the root of the window is drawn and how wide it is
    fn root_place_mark(&self) -> impl IntoElement {
        let (origin, width) = (self.root_origin.clone(), self.root_w.clone());
        gpui::canvas(
            move |b: gpui::Bounds<gpui::Pixels>, _, _| {
                origin.set((f32::from(b.origin.x), f32::from(b.origin.y)));
                width.set(f32::from(b.size.width));
            },
            |_, _: (), _, _| {},
        )
        .absolute()
        .size_full()
    }

    /// The macros dialog goes over the whole window
    fn macro_dialog(&self, chrome: &Chrome, us: f32, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let d = self.macro_dlg.as_ref()?;
        let look = ui::macrodlg::Look::from_chrome(chrome);
        let size = (self.view_w_px, self.view_h_px);
        let view = ui::macrodlg::view(d, &look, us, self.font_name.clone(), size, cx, |v: &mut Calc, a, cx| {
            v.macro_act(a, cx)
        });
        Some(view.into_any_element())
    }

    /// The grid with everything that is drawn over it, the lowest first. What comes after
    /// [`InputSink`] can be pressed: a handler registered later runs first, so an entry of a menu
    /// can stop a press before it selects a cell
    fn grid_pane(&mut self, grid: gpui::Div, filter_overlay: Vec<gpui::AnyElement>, chrome: &Chrome, us: f32, window: &mut Window, cx: &mut Context<Self>) -> gpui::Div {
        let c = *chrome;
        let file_page = self.file_page(chrome, us, cx);
        let bars = if self.part.is_some() { Vec::new() } else { self.grid_scroll_bars(chrome, us, cx) };
        let slicer = self.slicer_sel.min(self.slicers.len().saturating_sub(1));
        // The rectangle of the shape that is being drawn from the gallery
        let rubber = self.shape_rubber.map(|((ax, ay), (bx, by))| {
            let (w, h) = ((ax - bx).abs(), (ay - by).abs());
            div().absolute().left(px(ax.min(bx))).top(px(ay.min(by))).w(px(w)).h(px(h)).border_1().border_color(rgb(0x1B6E3C))
        });
        div()
            .flex_1()
            .min_w(px(0.0))
            .overflow_hidden()
            .relative()
            .on_scroll_wheel(cx.listener(|this, e: &gpui::ScrollWheelEvent, _, cx| this.wheel_turned(e, cx)))
            .child(grid)
            .children(self.view_merge_overlays(c, window))
            .children(self.view_fill_handle_overlay(c))
            .children(self.view_pivot_frames(c, cx))
            .children(self.view_freeze_shadow(us))
            .children(self.view_ink_preview())
            .children(rubber)
            .children(self.drawings(window))
            // Over the merged cells, the pictures and the shapes, which can reach under them
            .children(bars)
            .child(InputSink { view: cx.entity() })
            // What is selected: shapes, points of a line, a picture
            .children(self.view_shape_frame(c))
            .children(self.view_rshape_frame(c))
            .children(self.view_shape_frames_more(c))
            .children(self.view_point_marks(c))
            .children(self.view_img_frame(c))
            .children(self.trace_arrow_layer())
            .children(self.page_break_lines(chrome))
            .children(self.view_ants(c))
            .children(self.link_tip(us))
            .children(self.comment_popup(chrome, us, cx))
            .children(self.view_fmt_panel(us, c, cx))
            .children(filter_overlay)
            .children(self.view_menu(us, c, cx))
            .children(file_page)
            // The dialogs
            .children(self.view_prompt_panel(us, c, cx))
            .children(self.view_dv_panel(us, c, cx))
            .children(self.sort_dlg_view(chrome, us, cx))
            .children(self.form_view(chrome, us, cx))
            .children(self.view_fn_panel(us, c, cx))
            .children(self.view_fn_args_panel(us, c, cx))
            .children(self.view_quit_panel(us, c, cx))
            .children(self.msg_panel(chrome, us, cx))
            .children(self.view_slicer_panels(us, c, slicer, cx))
            .children(self.view_slicer_cfg_panel(us, c, slicer, cx))
            .children(self.stopped_folder_card(chrome, us, cx))
    }
}

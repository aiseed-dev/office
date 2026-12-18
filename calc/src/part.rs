//! **The sheet as a part of another program's window** (the Flet control
//! `OfficeworkSheet`; docs/design/flet-client.ja.adoc, "表計算と文書の部品",
//! 2026-10-18).
//!
//! In this form the view draws only the grid: no title bar, ribbon, formula
//! bar, side panels, sheet tabs or status bar, and it takes its size from
//! the room its parent gives it, not from the window. Everything inside the
//! grid works as in the application (selecting, typing, the IME, copy and
//! paste, the context menu, undo). The program that owns the window reads
//! what happened through [`Calc::part_poll`] and drives the sheet through
//! `ops::Host` (`ops::handle` with `get`, `set`, `save`).
//!
//! The standalone calc and the integrated application never set this up,
//! so they are as they were.

use crate::*;

/// What `OfficeworkSheet` sets on the view
#[derive(Clone, Debug)]
pub struct PartOptions {
    /// Typing and every other change from the keyboard and the mouse is refused
    pub read_only: bool,
    /// Row numbers and column letters
    pub show_headers: bool,
    /// Grid lines
    pub show_grid: bool,
    pub zoom: f32,
    /// The range `on_change` is reported for ("A2:F500"); None is the whole sheet
    pub watch: Option<String>,
    /// True: a save writes the previous version under `.jo-history/<file name>/`
    /// next to the file (`ops::history`, up to 9 versions). False: it does not.
    pub history: bool,
    /// True: the ribbon's tab row and the ribbon stand above the grid (without
    /// the title row and the File tab, which the program owns). False: the
    /// grid only.
    pub ribbon: bool,
}

impl Default for PartOptions {
    fn default() -> Self {
        PartOptions { read_only: false, show_headers: true, show_grid: true, zoom: 1.0, watch: None, history: true, ribbon: false }
    }
}

/// What the program should be told after the view was used
#[derive(Debug, Default, PartialEq)]
pub struct PartEvents {
    /// The cells in `watch` whose content changed, as the range that holds
    /// them all ("C5", "B2:D9")
    pub changed: Option<String>,
    /// The selection, when it differs from the one last reported and the
    /// caller asked for it
    pub selected: Option<String>,
}

/// What a cell holds as far as the program is concerned: the formula, or
/// the value of a cell without one. A recalculated result is not a change
/// the person made.
#[derive(Clone, Debug, PartialEq)]
enum Sig {
    Formula(String),
    Value(Value),
}

fn sig_of(c: &Cell) -> Option<Sig> {
    match (&c.formula, &c.value) {
        (Some(f), _) => Some(Sig::Formula(f.clone())),
        (None, Value::Empty) => None,
        (None, v) => Some(Sig::Value(v.clone())),
    }
}

/// The view's state as a part
pub(crate) struct Part {
    pub(crate) read_only: bool,
    /// Whether a save keeps the previous version (`PartOptions::history`)
    pub(crate) history: bool,
    /// Whether the ribbon is drawn above the grid (`PartOptions::ribbon`)
    pub(crate) ribbon: bool,
    /// What the last save warns about (empty: nothing). Information only:
    /// the save is done either way.
    pub(crate) save_warnings: Vec<String>,
    watch: Option<(Pos, Pos)>,
    /// The watched cells as they were when the program last heard of them
    snap: HashMap<Pos, Sig>,
    snap_sheet: usize,
    /// (edits, undo steps, redo steps, sheet): changes when the cells may have
    stamp: (u64, usize, usize, usize),
    /// The selection last reported
    sel_sent: Option<String>,
}

fn parse_range(t: &str) -> Option<(Pos, Pos)> {
    let t = t.trim();
    let mut it = t.split(':');
    let a = Pos::parse(it.next()?)?;
    let b = match it.next() {
        Some(x) => Pos::parse(x)?,
        None => a,
    };
    Some((Pos::new(a.row.min(b.row), a.col.min(b.col)), Pos::new(a.row.max(b.row), a.col.max(b.col))))
}

/// "C5" for one cell, "B2:D9" for more
fn range_text(a: Pos, b: Pos) -> String {
    if a == b {
        a.a1()
    } else {
        format!("{}:{}", a.a1(), b.a1())
    }
}

impl Calc {
    /// Turns the view into a part. Call once, right after [`Calc::new`].
    pub fn enter_part(&mut self) {
        // The application's own file switching is off in a part: a request to
        // open a file lands in `open_request` and nobody reads it
        self.embedded = true;
        self.show_formula_bar = false;
        self.part = Some(Part {
            read_only: false,
            history: true,
            ribbon: false,
            save_warnings: Vec::new(),
            watch: None,
            snap: HashMap::new(),
            snap_sheet: usize::MAX,
            stamp: (0, 0, 0, 0),
            sel_sent: None,
        });
        self.part_rebase();
    }

    /// What a save (the program's `save`, or a save from the part's own
    /// menus) warns about. Like Euro-Office, only a save to csv of a workbook
    /// with more than one sheet does. Taken once: the next call is empty until
    /// the next such save.
    pub fn part_take_save_warnings(&mut self) -> Vec<String> {
        self.part.as_mut().map(|p| std::mem::take(&mut p.save_warnings)).unwrap_or_default()
    }

    /// Records what a save warns about. Called from `write_csv`.
    pub(crate) fn part_note_not_kept(&mut self, items: Vec<String>) {
        if let Some(p) = self.part.as_mut() {
            p.save_warnings = items;
        }
    }

    /// Applies the control's properties
    pub fn part_options(&mut self, o: &PartOptions) {
        let Some(p) = self.part.as_mut() else { return };
        let watch = o.watch.as_deref().and_then(parse_range);
        let watch_changed = p.watch != watch;
        p.read_only = o.read_only;
        p.history = o.history;
        p.ribbon = o.ribbon;
        p.watch = watch;
        // The same switch as View > Headings in the application
        self.show_headers = o.show_headers;
        self.gridlines = o.show_grid;
        self.zoom = o.zoom.clamp(0.1, 5.0);
        if o.ribbon {
            self.part_leave_file_tab();
        }
        if watch_changed {
            self.part_rebase();
        }
    }

    /// The ribbon is drawn above the grid (the tab row and the ribbon, no title row)
    pub(crate) fn part_ribbon(&self) -> bool {
        self.part.as_ref().is_some_and(|p| p.ribbon)
    }

    /// Where the grid's pane stands for what is drawn at the view's root (drop-downs,
    /// menus): (x, y, width, height) of the room, all in the root's coordinates.
    /// `pane_box` and the buttons' places are the window's; a part's root starts
    /// where the control does, so with a ribbon the root's origin is taken off and
    /// the room is the control's (ribbon and grid). Otherwise the pane's place and
    /// the window's size, as before.
    pub(crate) fn root_pane(&self) -> (f32, f32, f32, f32) {
        let (px, py, pw, ph) = self.pane_box.get();
        if self.part_ribbon() && pw > 0.0 && ph > 0.0 {
            let (ox, oy) = self.root_origin.get();
            (px - ox, py - oy, px - ox + pw, py - oy + ph)
        } else {
            (px, py, self.view_w_px, self.view_h_px)
        }
    }

    /// The width the ribbon's buttons are fitted into: the control's for a part with a
    /// ribbon (`view_w_px` is the grid's pane there, which a side panel narrows),
    /// otherwise the window's
    pub(crate) fn ribbon_room_w(&self) -> f32 {
        let w = self.root_w.get();
        if self.part_ribbon() && w > 0.0 { w } else { self.view_w_px }
    }

    /// A part with a ribbon has no File tab (the program owns opening, saving
    /// and printing): if tab 0 is selected, go back to the tab before it (Home
    /// at the start)
    pub(crate) fn part_leave_file_tab(&mut self) {
        if self.part_ribbon() && self.tab == 0 {
            self.tab = self.prev_tab.max(1);
        }
    }

    /// Opens the file the control names (None: an empty book) and shows the
    /// sheet by that name when there is one. Returns what went wrong, if
    /// anything: the file could not be read, or the sheet is not in it.
    pub fn part_open(&mut self, path: Option<&std::path::Path>, sheet: Option<&str>) -> Result<(), String> {
        if let Some(p) = path {
            if !p.is_file() {
                return Err(format!("{} が開けません", p.display()));
            }
            self.open_path(p.to_path_buf());
            if self.opened_path() != Some(p) {
                return Err(self.status.to_string());
            }
        } else {
            self.new_book();
        }
        self.part_show_sheet(sheet)?;
        self.part_rebase();
        Ok(())
    }

    /// Shows the sheet of this name (the first when None)
    pub fn part_show_sheet(&mut self, sheet: Option<&str>) -> Result<(), String> {
        let at = match sheet {
            None | Some("") => 0,
            Some(n) => self
                .book
                .sheets
                .iter()
                .position(|s| s.name == n)
                .ok_or_else(|| format!("シート「{n}」がありません"))?,
        };
        if at != self.active {
            self.show_sheet(at);
            // The formula bar's text (what the selected cell shows while it is
            // being edited) is the new sheet's, not the old one's
            self.sync_input();
        }
        Ok(())
    }

    /// Whether a save keeps the previous version under `.jo-history`
    pub(crate) fn part_keeps_history(&self) -> bool {
        self.part.as_ref().is_none_or(|p| p.history)
    }

    /// The view is read only
    pub(crate) fn part_ro(&self) -> bool {
        self.part.as_ref().is_some_and(|p| p.read_only)
    }

    fn part_stamp(&self) -> (u64, usize, usize, usize) {
        (self.edits, self.undo_stack.len(), self.redo_stack.len(), self.active)
    }

    /// The watched cells now
    fn part_cells(&self) -> HashMap<Pos, Sig> {
        let w = self.part.as_ref().and_then(|p| p.watch);
        self.sheet()
            .cells
            .iter()
            .filter(|(pos, _)| w.is_none_or(|(a, b)| pos.row >= a.row && pos.row <= b.row && pos.col >= a.col && pos.col <= b.col))
            .filter_map(|(pos, c)| sig_of(c).map(|s| (*pos, s)))
            .collect()
    }

    /// Takes what the cells are now as the state the program knows. Call
    /// after the program itself wrote (`set`, `write_df`), so that its own
    /// writes are not reported back to it.
    pub fn part_rebase(&mut self) {
        let snap = self.part_cells();
        let stamp = self.part_stamp();
        let active = self.active;
        let sel = self.part_selection();
        if let Some(p) = self.part.as_mut() {
            p.snap = snap;
            p.snap_sheet = active;
            p.stamp = stamp;
            p.sel_sent = Some(sel);
        }
    }

    /// The selected range as text
    pub fn part_selection(&self) -> String {
        let (a, b) = self.sel_rect();
        range_text(a, b)
    }

    /// What changed since the last call, for the program to be told.
    /// `want_select`: whether a selection change is wanted (a handler is set).
    pub fn part_poll(&mut self, want_select: bool) -> PartEvents {
        let mut ev = PartEvents::default();
        let Some(p) = self.part.as_ref() else { return ev };
        let stamp = self.part_stamp();
        if stamp != p.stamp {
            if p.snap_sheet != self.active {
                // Another sheet is on view: nothing to compare with
                self.part_rebase();
            } else {
                let now = self.part_cells();
                let p = self.part.as_mut().expect("a part");
                let mut box_: Option<(Pos, Pos)> = None;
                let mut note = |at: Pos| {
                    box_ = Some(match box_ {
                        None => (at, at),
                        Some((a, b)) => (
                            Pos::new(a.row.min(at.row), a.col.min(at.col)),
                            Pos::new(b.row.max(at.row), b.col.max(at.col)),
                        ),
                    });
                };
                for (at, s) in &now {
                    if p.snap.get(at) != Some(s) {
                        note(*at);
                    }
                }
                for at in p.snap.keys() {
                    if !now.contains_key(at) {
                        note(*at);
                    }
                }
                p.snap = now;
                p.stamp = stamp;
                ev.changed = box_.map(|(a, b)| range_text(a, b));
            }
        }
        if want_select {
            let sel = self.part_selection();
            let p = self.part.as_mut().expect("a part");
            if p.sel_sent.as_deref() != Some(sel.as_str()) {
                p.sel_sent = Some(sel.clone());
                ev.selected = Some(sel);
            }
        }
        ev
    }

    /// Records the grid's size, which the view takes in place of the
    /// window's (set while drawing, from where the grid was last laid out)
    pub(crate) fn part_size(&mut self, window: &Window) {
        let (_, _, w, h) = self.pane_box.get();
        if w > 0.0 && h > 0.0 {
            // pane_box is the grid's pane (the headers are inside it when they
            // are shown): the same room the window's size stood for
            self.view_w_px = w;
            self.view_h_px = h;
        } else {
            self.view_w_px = f32::from(window.viewport_size().width);
            self.view_h_px = f32::from(window.viewport_size().height);
        }
    }

    /// Releases the file lock the application would hold
    pub fn part_close(&mut self) {
        self.release_lock();
    }
}

#[cfg(test)]
mod tests {
    use crate::*;

    fn part(cx: &mut gpui::TestAppContext) -> gpui::Entity<Calc> {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _| this.enter_part());
        c
    }

    /// The ribbon is off by default; with it on the File tab is never selected
    #[gpui::test]
    fn a_part_with_a_ribbon_never_shows_the_file_tab(cx: &mut gpui::TestAppContext) {
        let c = part(cx);
        c.update(cx, |this, _| {
            assert!(!this.part_ribbon(), "off by default");
            this.part_options(&PartOptions::default());
            assert!(!this.part_ribbon());
            this.part_options(&PartOptions { ribbon: true, ..Default::default() });
            assert!(this.part_ribbon());
            assert_eq!(this.ribbon_tab(), 1, "the first tab is Home");
            this.set_ribbon_tab(0);
            assert_ne!(this.ribbon_tab(), 0, "no File tab in a part");
            this.print_open();
            assert_ne!(this.ribbon_tab(), 0, "Print does not open the File page");
            this.part_options(&PartOptions::default());
            assert!(!this.part_ribbon());
        });
    }

    /// A typed value is reported as the cell it went into, once
    #[gpui::test]
    fn a_confirmed_edit_is_reported_as_its_cell(cx: &mut gpui::TestAppContext) {
        let c = part(cx);
        c.update(cx, |this, _| {
            assert_eq!(this.part_poll(false), PartEvents::default(), "nothing happened yet");
            this.cursor = Pos::new(4, 2);
            this.input = Editor::new("7");
            assert!(this.commit());
            assert_eq!(this.part_poll(false).changed.as_deref(), Some("C5"));
            assert_eq!(this.part_poll(false).changed, None, "reported twice");
        });
    }

    /// Cells changed together are reported as the range that holds them
    #[gpui::test]
    fn several_cells_are_reported_as_one_range(cx: &mut gpui::TestAppContext) {
        let c = part(cx);
        c.update(cx, |this, _| {
            this.checkpoint();
            for p in [Pos::new(1, 1), Pos::new(2, 3)] {
                this.sheet_mut().set(p, Cell::input("x"));
            }
            assert_eq!(this.part_poll(false).changed.as_deref(), Some("B2:D3"));
            // Undo is a change too
            this.undo_sheet();
            assert_eq!(this.part_poll(false).changed.as_deref(), Some("B2:D3"));
        });
    }

    /// Only the watched range is reported; the whole sheet when there is none
    #[gpui::test]
    fn only_the_watched_range_is_reported(cx: &mut gpui::TestAppContext) {
        let c = part(cx);
        c.update(cx, |this, _| {
            this.part_options(&PartOptions { watch: Some("A1:B2".into()), ..Default::default() });
            this.checkpoint();
            this.sheet_mut().set(Pos::new(4, 2), Cell::input("outside"));
            assert_eq!(this.part_poll(false).changed, None, "a change outside the range");
            this.checkpoint();
            this.sheet_mut().set(Pos::new(1, 1), Cell::input("inside"));
            assert_eq!(this.part_poll(false).changed.as_deref(), Some("B2"));
            // A formula result that moves is not an edit; the formula text is
            this.checkpoint();
            this.sheet_mut().set(Pos::new(0, 0), Cell::input("=B2"));
            assert_eq!(this.part_poll(false).changed.as_deref(), Some("A1"));
        });
    }

    /// What the program writes itself is not reported back to it
    #[gpui::test]
    fn the_programs_own_writes_are_not_reported_back(cx: &mut gpui::TestAppContext) {
        let c = part(cx);
        c.update(cx, |this, _| {
            let a = ops::handle(this, r#"{"cmd":"set","a1":"B2","values":[[1,"=A1+1"],["x",null]]}"#);
            assert!(a.contains("\"ok\":true"), "{a}");
            this.part_rebase();
            assert_eq!(this.part_poll(false).changed, None);
            // and the next edit is reported as itself
            this.cursor = Pos::new(0, 0);
            this.input = Editor::new("3");
            assert!(this.commit());
            assert_eq!(this.part_poll(false).changed.as_deref(), Some("A1"));
        });
    }

    /// The selection is reported only when asked for, and only when it moved
    #[gpui::test]
    fn the_selection_is_reported_when_asked_for(cx: &mut gpui::TestAppContext) {
        let c = part(cx);
        c.update(cx, |this, _| {
            this.cursor = Pos::new(1, 1);
            assert_eq!(this.part_poll(false).selected, None, "not asked for");
            assert_eq!(this.part_poll(true).selected.as_deref(), Some("B2"));
            assert_eq!(this.part_poll(true).selected, None, "reported twice");
            this.anchor = Some(Pos::new(3, 3));
            assert_eq!(this.part_poll(true).selected.as_deref(), Some("B2:D4"));
        });
    }

    /// A read-only part refuses typing and pasting, and every command that
    /// changes cells
    #[gpui::test]
    fn a_read_only_part_refuses_changes(cx: &mut gpui::TestAppContext) {
        let c = part(cx);
        c.update(cx, |this, cx| {
            this.sheet_mut().set(Pos::new(0, 0), Cell::input("keep"));
            this.part_rebase();
            this.part_options(&PartOptions { read_only: true, ..Default::default() });
            this.cursor = Pos::new(0, 0);
            this.input = Editor::new("changed");
            assert!(!this.commit(), "the edit was accepted");
            assert_eq!(this.sheet().value(Pos::new(0, 0)), Value::Text("keep".into()));
            this.run_cmd("clear", cx);
            assert_eq!(this.sheet().value(Pos::new(0, 0)), Value::Text("keep".into()), "a command changed the cell");
            assert_eq!(this.part_poll(false).changed, None);
        });
    }

    /// The program may still write to a read-only part (`read_only` is about
    /// the person typing)
    #[gpui::test]
    fn a_read_only_part_still_takes_the_programs_writes(cx: &mut gpui::TestAppContext) {
        let c = part(cx);
        c.update(cx, |this, _| {
            this.part_options(&PartOptions { read_only: true, ..Default::default() });
            let a = ops::handle(this, r#"{"cmd":"set","a1":"A1","values":[["by program"]]}"#);
            assert!(a.contains("\"ok\":true"), "{a}");
            assert_eq!(this.sheet().value(Pos::new(0, 0)), Value::Text("by program".into()));
        });
    }

    /// A save writes the version before it under `.jo-history`, unless the
    /// program asked for no history
    #[gpui::test]
    fn history_follows_the_option(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("ow-sheet-hist-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for (history, name) in [(true, "with"), (false, "without")] {
            let d = dir.join(name);
            std::fs::create_dir_all(&d).unwrap();
            let src = d.join("h.xlsx");
            let c = part(cx);
            c.update(cx, |this, _| {
                this.part_options(&PartOptions { history, ..Default::default() });
                this.sheet_mut().set(Pos::new(0, 0), Cell::input("1"));
                let a = ops::handle(this, &format!(r#"{{"cmd":"save","path":{:?}}}"#, src.display().to_string()));
                assert!(a.contains("\"ok\":true"), "{a}");
                this.sheet_mut().set(Pos::new(0, 0), Cell::input("2"));
                let a = ops::handle(this, r#"{"cmd":"save"}"#);
                assert!(a.contains("\"ok\":true"), "{a}");
            });
            assert!(src.exists());
            assert_eq!(d.join(".jo-history").exists(), history, "history = {history}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A save to csv writes the current sheet's values. Like Euro-Office, a
    /// workbook with more than one sheet warns once about it; one sheet, xlsx
    /// and opening do not.
    #[gpui::test]
    fn a_csv_save_of_many_sheets_warns_once(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("ow-sheet-csv-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let c = part(cx);
        c.update(cx, |this, _| {
            this.sheet_mut().set(Pos::new(0, 0), Cell::input("first"));
            this.sync_input();
            assert!(this.part_take_save_warnings().is_empty(), "nothing on opening");
            // One sheet: a csv holds all of it, so there is nothing to warn about
            let one = dir.join("one.csv");
            let a = ops::handle(this, &format!(r#"{{"cmd":"save","path":{:?}}}"#, one.display().to_string()));
            assert!(a.contains("\"ok\":true"), "{a}");
            let t = std::fs::read_to_string(&one).unwrap(); assert!(t.contains("first"), "{t:?}");
            assert!(this.part_take_save_warnings().is_empty());
            // Two sheets: only the current sheet is written, and the program is told
            let mut second = book::Sheet::default();
            second.name = "Second".into();
            second.set(Pos::new(0, 0), Cell::input("second"));
            this.book.sheets.push(second);
            let two = dir.join("two.csv");
            let a = ops::handle(this, &format!(r#"{{"cmd":"save","path":{:?}}}"#, two.display().to_string()));
            assert!(a.contains("\"ok\":true"), "{a}");
            let text = std::fs::read_to_string(&two).unwrap();
            assert!(text.contains("first") && !text.contains("second"), "{text:?}");
            assert!(!text.starts_with("PK"), "an xlsx under a csv name");
            assert_eq!(this.part_take_save_warnings(), vec![ui::t!("csv_saved_current_sheet_only").to_string()]);
            assert!(this.part_take_save_warnings().is_empty(), "reported twice");
            // xlsx keeps every sheet: no warning
            let x = dir.join("x.xlsx");
            let a = ops::handle(this, &format!(r#"{{"cmd":"save","path":{:?}}}"#, x.display().to_string()));
            assert!(a.contains("\"ok\":true"), "{a}");
            assert!(this.part_take_save_warnings().is_empty());
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Showing another sheet brings its own text into the edit line, so that
    /// the cell under the cursor never shows (or commits) the other sheet's
    #[gpui::test]
    fn another_sheet_shows_its_own_cell_text(cx: &mut gpui::TestAppContext) {
        let c = part(cx);
        c.update(cx, |this, _| {
            this.sheet_mut().set(Pos::new(0, 0), Cell::input("first"));
            this.sync_input();
            let mut second = book::Sheet::default();
            second.name = "Second".into();
            second.set(Pos::new(0, 0), Cell::input("second"));
            this.book.sheets.push(second);
            assert_eq!(this.input.text(), "first");
            this.part_show_sheet(Some("Second")).unwrap();
            assert_eq!(this.input.text(), "second");
            assert!(this.part_show_sheet(Some("Nope")).is_err());
        });
    }
}

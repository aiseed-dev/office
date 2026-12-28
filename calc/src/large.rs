//! Large tables in the app: the dialog that makes a sheet a large table (or changes the
//! Parquet file of one), the way back to cells, the notice for a long ordinary sheet, and
//! the reading and writing of the Parquet files that go with a `.sheet.adoc`.
//!
//! The owner decided the entry points on 2026-12-17: the Insert tab's "Large table"
//! button, and the same item in the menu of a sheet tab. Nothing makes a sheet a large
//! table by itself; a long ordinary sheet only gets a notice.

use std::path::Path;

use crate::*;

impl Calc {
    /// The most memory that copies of large tables may take on the undo list. Each change
    /// to a large table after an undo step copies the table (the step keeps the old one), so
    /// a table of a million rows would otherwise keep up to 100 copies.
    pub(crate) const LARGE_UNDO_BYTES: usize = 512 * 1024 * 1024;

    /// Drops the oldest undo steps while the large tables they keep take more than
    /// [`Self::LARGE_UNDO_BYTES`]. A table shared by several steps (not changed between
    /// them) is counted once. The newest step always stays.
    pub(crate) fn trim_large_undo(&mut self) {
        self.trim_large_undo_to(Self::LARGE_UNDO_BYTES);
    }

    /// [`Self::trim_large_undo`] with another limit (the tests use a small one)
    pub(crate) fn trim_large_undo_to(&mut self, limit: usize) {
        loop {
            let mut seen = std::collections::HashSet::new();
            let mut bytes = 0usize;
            for h in self.undo_stack.iter().flatten() {
                if let crate::UndoStep::WholeBook(_, sh) = h {
                    // The rows a filter hides are kept with the sheet (about 8 bytes each)
                    bytes += sh.filter_hidden.len() * 8;
                    if let Some(d) = &sh.data {
                        if seen.insert(std::sync::Arc::as_ptr(d) as usize) {
                            bytes += d.heap_bytes();
                        }
                    }
                }
            }
            if bytes <= limit || self.undo_stack.len() <= 1 {
                return;
            }
            self.undo_stack.remove(0);
        }
    }

    /// The name the file names are built from: the workbook file's name without the
    /// extensions, or the name of an untitled workbook that was never saved
    pub(crate) fn large_stem(&self) -> String {
        match &self.path {
            Some(p) => typeset::book_adoc::book_stem(p),
            None => ui::t!("untitled_workbook").to_string(),
        }
    }

    /// Opens the dialog for sheet `i`: one text box with the Parquet file name, which is
    /// `book-sheet.parquet` until the user chooses another
    pub(crate) fn open_large_dialog(&mut self, i: usize) {
        if i >= self.book.sheets.len() {
            return;
        }
        if self.book.sheets[i].protected || self.part_ro() {
            self.refuse_locked();
            return;
        }
        self.commit();
        let sh = &self.book.sheets[i];
        let init = match &sh.data_file {
            Some(f) if sh.data.is_some() => f.path.clone(),
            _ => book::default_data_path(&self.large_stem(), &sh.name),
        };
        self.sheet_menu_at = Some(i);
        let mut ed = Editor::new(&init);
        ed.select_all();
        self.prompt = Some(("large-table", ed));
    }

    /// The OK of the dialog. A file name that is not accepted keeps the dialog open with a
    /// reason in the status line. On an ordinary sheet the sheet becomes a large table
    /// (a sheet that cannot be one is left as it is, with the reason in the status line);
    /// on a large table only the file name changes. Both can be undone.
    pub(crate) fn finish_large_dialog(&mut self, text: &str) {
        let i = self.sheet_menu_at.unwrap_or(self.active);
        let again = |this: &mut Calc, why: String| {
            this.status = why.into();
            let mut ed = Editor::new(text);
            ed.select_all();
            this.prompt = Some(("large-table", ed));
            this.sheet_menu_at = Some(i);
        };
        self.sheet_menu_at = None;
        if i >= self.book.sheets.len() {
            return;
        }
        if let Err(e) = book::check_data_path(text) {
            return again(self, e);
        }
        // Two sheets cannot share a file (a save would refuse it)
        let same = |a: &str, b: &str| a.to_lowercase() == b.to_lowercase();
        if let Some(other) = self.book.sheets.iter().enumerate().find(|(k, s)| {
            *k != i && s.data_file.as_ref().is_some_and(|f| same(&f.path, text))
        }) {
            return again(self, ui::tf!("large_table_file_in_use", other.1.name).to_string());
        }
        if self.book.sheets[i].data.is_some() {
            let name = self.book.sheets[i].name.clone();
            if self.book.sheets[i].data_file.as_ref().is_some_and(|f| f.path == text) {
                return;
            }
            self.checkpoint_sheet(i);
            let sh = &mut self.book.sheets[i];
            let attrs = sh.data_file.take().map(|f| f.attrs).unwrap_or_default();
            sh.data_file = Some(book::DataFile { path: text.to_string(), attrs, missing: false });
            self.dirty = true;
            self.status = ui::tf!("large_table_file_changed", name, text).into();
            return;
        }
        // The sheet is changed on a copy first, so a refusal leaves it and the undo list alone
        let mut made = self.book.sheets[i].clone();
        if let Err(e) = made.to_data() {
            self.status = e.into();
            return;
        }
        made.data_file = Some(book::DataFile { path: text.to_string(), attrs: String::new(), missing: false });
        self.checkpoint_sheet(i);
        let name = made.name.clone();
        self.book.sheets[i] = made;
        recalc_book(&mut self.book, i);
        self.dirty = true;
        self.sync_input();
        self.status = ui::tf!("large_table_made", name, text).into();
    }

    /// "Convert to cells" of the sheet tab menu: the table goes back to cells (undoable)
    pub(crate) fn large_to_cells(&mut self, i: usize) {
        if i >= self.book.sheets.len() || self.book.sheets[i].data.is_none() {
            return;
        }
        if self.book.sheets[i].protected || self.part_ro() {
            self.refuse_locked();
            return;
        }
        self.commit();
        self.checkpoint_sheet(i);
        self.book.sheets[i].data_to_cells();
        recalc_book(&mut self.book, i);
        self.dirty = true;
        self.sync_input();
        self.status = ui::tf!("large_table_to_cells_done", self.book.sheets[i].name).into();
    }

    /// Says once, in the status bar, that an ordinary sheet has grown past
    /// `WARN_ROWS` rows. The same sheet is not said again until the book is opened again.
    /// Called after an edit (the sheets are counted only when something was edited).
    pub(crate) fn check_long_sheets(&mut self) {
        self.long_check = false;
        let mut names: Vec<String> = Vec::new();
        for s in &self.book.sheets {
            if s.data.is_some() || self.long_warned.contains(&s.name) {
                continue;
            }
            if typeset::book_adoc::written_extent(s).0 > typeset::book_adoc::WARN_ROWS {
                names.push(s.name.clone());
            }
        }
        if names.is_empty() {
            return;
        }
        self.long_warned.extend(names.iter().cloned());
        self.status = ui::tf!("long_sheet_notice", names.join(", "), typeset::book_adoc::WARN_ROWS).into();
    }

    /// Reads the Parquet files that the large-table sheets of a just-opened `.sheet.adoc`
    /// name, from the folder of the file, then calculates again (the formulas that read a
    /// table need its rows). What could not be read is returned, one line each.
    pub(crate) fn load_data_files(book: &mut book::Book, dir: &Path) -> Vec<String> {
        let d1904 = book.date1904;
        let mut lines = Vec::new();
        let mut any = false;
        for s in &mut book.sheets {
            if s.data_file.is_some() {
                any = true;
                lines.extend(pivot::parquet::load_sheet_file(s, dir, d1904));
            }
        }
        if any {
            crate::recalc_all(book);
        }
        lines
    }

    /// Writes what a `.sheet.adoc` save needs next to it, before the text itself: the
    /// default file names are given, then each large table goes to its Parquet file and each
    /// picture to its file. An error stops the save before the text is written.
    pub(crate) fn save_data_files(&mut self, p: &Path) -> Result<(), String> {
        let stem = typeset::book_adoc::book_stem(p);
        typeset::book_adoc::assign_data_files(&mut self.book, &stem)?;
        let dir = match p.parent() {
            Some(d) if !d.as_os_str().is_empty() => d,
            _ => Path::new("."),
        };
        let d1904 = self.book.date1904;
        for s in &self.book.sheets {
            pivot::parquet::save_sheet_file(s, dir, d1904)?;
        }
        // The picture files, and the names the text then carries
        typeset::book_meta::save_images(&mut self.book, dir)?;
        Ok(())
    }

    /// The notice that follows a `.sheet.adoc` save: the ordinary sheets over `WARN_ROWS`
    /// rows, as one line for the status bar. It is not put in the notes, whose heading says
    /// what this version skipped: a long sheet is saved in full.
    pub(crate) fn long_sheets_after_save(&mut self) -> Option<String> {
        let long = typeset::book_adoc::long_sheets(&self.book);
        if long.is_empty() {
            return None;
        }
        let names: Vec<String> = long.into_iter().map(|(n, _)| n).collect();
        Some(ui::tf!("long_sheet_save_notice", names.join(", "), typeset::book_adoc::WARN_ROWS).to_string())
    }

    // ---- editing the cells of a large table (the shown sheet is one)

    /// Is the shown sheet a large table?
    pub(crate) fn is_large(&self) -> bool {
        self.sheet().data.is_some()
    }

    /// Says in the status bar that the command is not available on a large table
    pub(crate) fn large_refuse(&mut self) {
        self.status = ui::t!("not_available_large_table").into();
    }

    /// Calculates again after a large table changed. Other sheets read the table by its
    /// name (`売上[金額]`), so every sheet is calculated, not only the shown one.
    pub(crate) fn large_recalc(&mut self) {
        // A filter on the shown table covers the table as it is now (rows may have moved)
        self.large_refresh_filter();
        if self.auto_calc {
            crate::recalc_all(&mut self.book);
        }
    }

    /// The selection as a rectangle inside the shown large table. The rows and columns
    /// that lie outside the table are cut off, so a whole-column selection stays as
    /// big as the table. A selection that is wholly outside is refused with a reason.
    pub(crate) fn large_sel(&self) -> Result<(Pos, Pos), String> {
        let (a, b) = self.sel_rect();
        let (rows, cols) = self.sheet().extent();
        if a.row >= rows || a.col >= cols {
            return Err(ui::t!("large_table_outside").to_string());
        }
        Ok((a, Pos::new(b.row.min(rows - 1), b.col.min(cols - 1))))
    }

    /// Remembers the cells of a range for Undo. A big range on a large table is remembered
    /// as the whole sheet (the table is shared with the copy until it is written), because
    /// a list of a million cells costs more than the table does.
    pub(crate) fn checkpoint_range(&mut self, a: Pos, b: Pos) {
        let n = (b.row - a.row + 1) as u64 * (b.col - a.col + 1) as u64;
        if self.is_large() && n > 2000 {
            self.checkpoint();
        } else {
            self.checkpoint_cells(a, b);
        }
    }

    /// Puts cells on the shown large table, all or nothing. A refusal returns the reason of the
    /// first cell that is not taken, and nothing changes (not the undo list either). The
    /// header row takes a number as the text it shows, since a column name is text.
    /// The new values can be undone.
    pub(crate) fn large_apply(&mut self, mut items: Vec<(Pos, Cell)>) -> Result<usize, String> {
        self.large_check_on(self.active, &mut items)?;
        let Some(a) = items.iter().map(|(p, _)| p.row).min() else { return Ok(0) };
        let b = items.iter().map(|(p, _)| p.row).max().unwrap_or(a);
        let c0 = items.iter().map(|(p, _)| p.col).min().unwrap_or(0);
        let c1 = items.iter().map(|(p, _)| p.col).max().unwrap_or(0);
        self.checkpoint_range(Pos::new(a, c0), Pos::new(b, c1));
        let n = items.len();
        self.book.sheets[self.active].put_all(items)?;
        self.large_recalc();
        self.dirty = true;
        self.clip_range = None;
        self.sync_input();
        Ok(n)
    }

    /// The test of [`Self::large_apply`] for sheet `si`, without writing: the header row takes a
    /// number as the text it shows, then the first refused cell gives the reason
    pub(crate) fn large_check_on(&self, si: usize, items: &mut [(Pos, Cell)]) -> Result<(), String> {
        for (p, c) in items.iter_mut() {
            if p.row == 0 && c.formula.is_none() && !c.value.is_empty() && !matches!(c.value, Value::Text(_)) {
                c.value = Value::Text(c.value.display());
            }
        }
        let refs: Vec<(Pos, &Cell)> = items.iter().map(|(p, c)| (*p, c)).collect();
        self.book.sheets[si].check_put(&refs)
    }

    /// The cells that an ordinary-sheet routine `f` would write into the rectangle of `rows` x
    /// `cols` cells at `at`: it runs on an empty scratch sheet, so what the routine leaves out
    /// is an empty cell (the routines drop empty cells, and an empty value is a value too).
    pub(crate) fn scratch_cells(at: Pos, rows: usize, cols: usize, f: impl FnOnce(&mut book::Sheet)) -> Vec<(Pos, Cell)> {
        let mut tmp = book::Sheet::new("");
        f(&mut tmp);
        let mut out = Vec::with_capacity(rows * cols);
        for r in 0..rows as u32 {
            for c in 0..cols as u32 {
                let p = Pos::new(at.row + r, at.col + c);
                out.push((p, tmp.cells.remove(&p).unwrap_or_default()));
            }
        }
        out
    }

    /// Delete on a selection of the shown large table: the data cells become empty. The
    /// header cells cannot be emptied (a column needs a name), and then nothing is cleared.
    /// Returns the rectangle that is cleared, or the reason.
    pub(crate) fn large_clear_check(&self) -> Result<(Pos, Pos), String> {
        let (a, b) = self.large_sel()?;
        if a.row == 0 {
            return Err(ui::t!("large_table_clear_header").to_string());
        }
        Ok((a, b))
    }

    /// Empties the selected data cells (the check is [`Self::large_clear_check`]).
    /// Returns how many cells were emptied.
    pub(crate) fn large_clear_range(&mut self) -> usize {
        let Ok((a, b)) = self.large_sel() else { return 0 };
        let (r0, r1) = (a.row.max(1) as usize - 1, b.row as usize - 1);
        let mut n = 0usize;
        let _ = self.book.sheets[self.active].edit_data(|d| {
            if b.row == 0 {
                return Ok(());
            }
            for c in a.col..=b.col {
                for r in r0..=r1 {
                    d.set(r, c as usize, &Value::Empty)?;
                    n += 1;
                }
            }
            Ok(())
        });
        self.large_recalc();
        self.dirty = true;
        self.sync_input();
        n
    }

    /// Ctrl+V on a large table: the text of the clipboard (or the cells copied in this app)
    /// goes into the table from the cursor, all or nothing. A value that does not fit its
    /// column, a formula, or a place outside the table refuses the whole paste with the
    /// reason of the first such cell.
    pub(crate) fn large_paste(&mut self, text: &str, shift: Option<(i64, i64)>) {
        let at = self.cursor;
        let items = match (&self.clip_cells, shift) {
            (Some(cells), Some(_)) => {
                let cells = cells.clone();
                let (rows, cols) = (cells.len(), cells.iter().map(|r| r.len()).max().unwrap_or(0));
                Self::scratch_cells(at, rows, cols, |t| {
                    crate::util::paste_all_cells(t, at, &cells, shift);
                })
            }
            _ => {
                let (grid, _) = crate::util::outside_grid(text);
                let (rows, cols) = (grid.len(), grid.iter().map(|r| r.len()).max().unwrap_or(0));
                Self::scratch_cells(at, rows, cols, |t| {
                    crate::util::paste_grid(t, at, &grid, shift);
                })
            }
        };
        match self.large_apply(items) {
            Ok(n) => self.status = ui::tf!("pasted_cells_text_another", n).into(),
            Err(why) => self.status = why.into(),
        }
    }

    /// The four quick Paste Special commands (values, formulas, formats, transpose) on a
    /// large table. Formats cannot be pasted: the table has one format for each column.
    pub(crate) fn large_paste_special(&mut self, mode: &str, text: &str, internal: bool, at: Pos) {
        use crate::util::{paste_grid, paste_values_cells, paste_values_text, transpose, tsv_grid};
        self.commit();
        let cells = if internal { self.clip_cells.clone().unwrap_or_default() } else { Vec::new() };
        let dims = |g: &[Vec<Option<Cell>>]| (g.len(), g.iter().map(|r| r.len()).max().unwrap_or(0));
        let dims_t = |g: &[Vec<String>]| (g.len(), g.iter().map(|r| r.len()).max().unwrap_or(0));
        let items = match mode {
            "values" if internal => {
                let (rows, cols) = dims(&cells);
                Self::scratch_cells(at, rows, cols, |t| {
                    paste_values_cells(t, at, &cells);
                })
            }
            "values" => {
                let grid = tsv_grid(text);
                let (rows, cols) = dims_t(&grid);
                Self::scratch_cells(at, rows, cols, |t| {
                    paste_values_text(t, at, &grid);
                })
            }
            "formulas" => {
                let grid = tsv_grid(text);
                let (rows, cols) = dims_t(&grid);
                Self::scratch_cells(at, rows, cols, |t| {
                    paste_grid(t, at, &grid, None);
                })
            }
            "transpose" if internal => {
                let cells = transpose(&cells);
                let (rows, cols) = dims(&cells);
                Self::scratch_cells(at, rows, cols, |t| {
                    paste_values_cells(t, at, &cells);
                })
            }
            "transpose" => {
                let grid = transpose(&tsv_grid(text));
                let (rows, cols) = dims_t(&grid);
                Self::scratch_cells(at, rows, cols, |t| {
                    paste_values_text(t, at, &grid);
                })
            }
            _ => return self.large_refuse(),
        };
        match self.large_apply(items) {
            Ok(n) => {
                self.status = match mode {
                    "values" => ui::tf!("values_pasted_into_cells", n),
                    "formulas" => ui::tf!("formulas_pasted_into_cells", n),
                    _ => ui::tf!("cells_pasted_transposed_formulas", n),
                }
                .into()
            }
            Err(why) => self.status = why.into(),
        }
    }

    /// The test of a write to cells of several sheets, some of them large tables: the first
    /// cell that is refused gives the reason. Nothing is written.
    pub(crate) fn large_check_all(&self, items: &mut [(usize, Pos, Cell)]) -> Result<(), String> {
        let mut sheets: Vec<usize> = items.iter().map(|(s, _, _)| *s).collect();
        sheets.sort_unstable();
        sheets.dedup();
        for si in sheets {
            let mut mine: Vec<(Pos, Cell)> = items.iter().filter(|(s, _, _)| *s == si).map(|(_, p, c)| (*p, c.clone())).collect();
            self.large_check_on(si, &mut mine)?;
            // The header coercion is kept for the write
            let mut it = mine.into_iter();
            for x in items.iter_mut().filter(|(s, _, _)| *s == si) {
                if let Some((_, c)) = it.next() {
                    x.2 = c;
                }
            }
        }
        Ok(())
    }

    /// Writes what [`Self::large_check_all`] accepted. Returns the number of cells written.
    pub(crate) fn large_write_all(&mut self, items: Vec<(usize, Pos, Cell)>) -> usize {
        let n = items.len();
        let mut sheets: Vec<usize> = items.iter().map(|(s, _, _)| *s).collect();
        sheets.sort_unstable();
        sheets.dedup();
        for si in sheets {
            let mine: Vec<(Pos, Cell)> = items.iter().filter(|(s, _, _)| *s == si).map(|(_, p, c)| (*p, c.clone())).collect();
            let _ = self.book.sheets[si].put_all(mine);
        }
        n
    }

    /// Replace on a large table (one result): the undo step, the write, the calculation
    pub(crate) fn large_replace(&mut self, mut items: Vec<(usize, Pos, Cell)>) -> Result<usize, String> {
        self.large_check_all(&mut items)?;
        match items.first() {
            Some((si, p, _)) if *si == self.active => self.checkpoint_cells(*p, *p),
            Some((si, _, _)) => self.checkpoint_sheet(*si),
            None => return Ok(0),
        }
        let n = self.large_write_all(items);
        self.large_recalc();
        self.dirty = true;
        Ok(n)
    }

    /// The write of a fill: cells computed from the others go onto the shown sheet. On a large
    /// table they go in together or not at all, and the reason of a refusal is shown (false is
    /// returned, and nothing changed). On an ordinary sheet they are set as they are.
    pub(crate) fn fill_write(&mut self, put: Vec<(Pos, Cell)>) -> bool {
        if self.is_large() {
            return match self.large_apply(put) {
                Ok(_) => true,
                Err(why) => {
                    self.status = why.into();
                    false
                }
            };
        }
        // A fill that would cut an array formula in two is refused (Euro-Office:
        // CannotChangeFormulaArray); the step of Undo that the caller took goes with it
        if let (Some(r0), Some(r1), Some(c0), Some(c1)) = (
            put.iter().map(|(p, _)| p.row).min(),
            put.iter().map(|(p, _)| p.row).max(),
            put.iter().map(|(p, _)| p.col).min(),
            put.iter().map(|(p, _)| p.col).max(),
        ) {
            if self.range_cuts_array(Pos::new(r0, c0), Pos::new(r1, c1)) {
                self.undo_stack.pop();
                self.status = ui::t!("cant_change_array").into();
                return false;
            }
        }
        for (p, c) in put {
            self.book.sheets[self.active].set(p, c);
        }
        true
    }

    /// After a fill: each target cell takes the reading of the cell it was copied from, or none
    /// (`None`: the cell got a computed value). Readings go with the contents, as in Excel.
    pub(crate) fn fill_readings(&mut self, pairs: Vec<(Pos, Option<Pos>)>) {
        let sh = &mut self.book.sheets[self.active];
        let new: Vec<(Pos, Option<book::PhData>)> =
            pairs.into_iter().map(|(to, from)| (to, from.and_then(|f| sh.ph_get(f)))).collect();
        for (to, ph) in new {
            sh.ph_set(to, ph);
        }
    }

    // ---- rows and columns of a large table

    /// Inserts or deletes `n` whole rows or columns from line `at` of the shown large table.
    /// The sheet's heights and widths move with them. Nothing changes when it is refused:
    /// the header row (sheet row 1) can neither be deleted nor have rows inserted above it,
    /// a place outside the table is refused, and the last column cannot be deleted. A new
    /// column is a text column named `Column1`, `Column2` and so on, whichever is not taken.
    /// 
    pub(crate) fn large_lines_apply(&mut self, insert: bool, rows: bool, at: u32, n: u32) -> Result<(), String> {
        let sh = &self.book.sheets[self.active];
        let (nrows, ncols) = sh.data.as_ref().map(|d| (d.rows() as u32, d.cols() as u32)).unwrap_or((0, 0));
        match (insert, rows) {
            (true, true) if at == 0 => return Err(ui::t!("large_table_no_insert_above_header").to_string()),
            (false, true) if at == 0 => return Err(ui::t!("large_table_no_delete_header").to_string()),
            // A row goes in before row `at`; at the end of the table is the first place after it
            (true, true) if at > nrows + 1 => return Err(ui::t!("large_table_outside").to_string()),
            (false, true) if at > nrows => return Err(ui::t!("large_table_outside").to_string()),
            (true, false) if at > ncols => return Err(ui::t!("large_table_outside").to_string()),
            (false, false) if at >= ncols => return Err(ui::t!("large_table_outside").to_string()),
            _ => {}
        }
        let sh = &mut self.book.sheets[self.active];
        match (insert, rows) {
            (true, true) => sh.edit_data(|d| d.insert_rows(at as usize - 1, n as usize))?,
            (false, true) => {
                // The rows past the end of the table are left out of the count
                let n = n.min(nrows + 1 - at);
                sh.edit_data(|d| d.delete_rows(at as usize - 1, n as usize))?;
            }
            (true, false) => sh.edit_data(|d| {
                for k in 0..n as usize {
                    let name = (1..)
                        .map(|i| ui::tf!("large_table_new_column", i).to_string())
                        .find(|c| d.col_index(c).is_none())
                        .expect("endless");
                    d.insert_col(at as usize + k, &name, book::ColumnKind::Text)?;
                }
                Ok(())
            })?,
            (false, false) => {
                let n = n.min(ncols - at);
                sh.edit_data(|d| d.delete_cols(at as usize, n as usize))?;
            }
        }
        for _ in 0..n {
            // Insert and delete move the heights and widths one line at a time
            sh.shift_line_meta(at, if insert { 1 } else { -1 }, rows);
        }
        self.large_recalc();
        self.dirty = true;
        self.sync_input();
        Ok(())
    }

    /// The whole rows or columns of the selection are inserted or deleted (whole-line commands).
    /// Returns false when this is not a large table, so the caller goes on as for any sheet.
    pub(crate) fn large_whole_lines(&mut self, insert: bool, rows: bool) -> bool {
        if !self.is_large() {
            return false;
        }
        self.commit();
        let (a, b) = self.sel_rect();
        let (at, n) = if rows { (a.row, b.row - a.row + 1) } else { (a.col, b.col - a.col + 1) };
        self.large_lines(insert, rows, at, n);
        true
    }

    /// One whole row or column at `at` (the commands of the row and column header menus and the
    /// keys, which work on the cursor)
    pub(crate) fn large_lines(&mut self, insert: bool, rows: bool, at: u32, n: u32) {
        // The sheet as it was is kept (the table is shared until it is written) and goes on the
        // undo list only when the change was taken
        let before = self.book.sheets[self.active].clone();
        match self.large_lines_apply(insert, rows, at, n) {
            Ok(()) => {
                self.push_undo_sheet(self.active, before);
                self.anchor = None;
                self.status = match (insert, rows) {
                    (true, true) => ui::tf!("rows_inserted", n),
                    (false, true) => ui::tf!("rows_deleted", n),
                    (true, false) => ui::tf!("columns_inserted", n),
                    (false, false) => ui::tf!("columns_deleted", n),
                }
                .into();
            }
            Err(why) => self.status = why.into(),
        }
    }

    /// The one-line commands (the menus of the row and column headings, the ribbon buttons) on a
    /// large table: the line of the cursor. Returns false on an ordinary sheet.
    pub(crate) fn large_line_cmd(&mut self, insert: bool, rows: bool) -> bool {
        if !self.is_large() {
            return false;
        }
        self.commit();
        let at = if rows { self.cursor.row } else { self.cursor.col };
        self.large_lines(insert, rows, at, 1);
        true
    }

    /// A format command on a large table. The table has one format for each column, so the
    /// command works on the columns of the selection, and only the number format of a column
    /// can change. A command that changes anything else (bold, a fill, a border) is refused
    /// for all the columns, and nothing changes.
    pub(crate) fn large_fmt(&mut self, f: &dyn Fn(&mut CellFormat)) {
        self.commit();
        let (a, b) = match self.large_sel() {
            Ok(r) => r,
            Err(why) => {
                self.status = why.into();
                return;
            }
        };
        let mut set: Vec<(usize, CellFormat)> = Vec::new();
        {
            let Some(d) = &self.book.sheets[self.active].data else { return };
            for c in a.col..=b.col {
                let cur = d.format(c as usize).cloned().unwrap_or_default();
                let mut nf = cur.clone();
                f(&mut nf);
                if nf == cur {
                    continue;
                }
                let mut rest = nf.clone();
                rest.number_format = cur.number_format.clone();
                if rest != cur {
                    self.large_refuse();
                    self.fmt_refusal = Some(self.status.clone());
                    return;
                }
                set.push((c as usize, nf));
            }
        }
        if set.is_empty() {
            return;
        }
        // The undo step is the whole sheet (the cell list cannot give a format back)
        self.checkpoint();
        let _ = self.book.sheets[self.active].edit_data(|d| {
            for (c, nf) in set {
                d.set_format(c, nf)?;
            }
            Ok(())
        });
        self.dirty = true;
        self.sync_input();
    }
}

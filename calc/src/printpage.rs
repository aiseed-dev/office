//! Euro-Office's Print page of the File menu: the settings on the left (what to print, the
//! orientation, the page setup window) and the preview on the right with the page buttons.
//!
//! **The preview is the printing path.** The pages are the leaves `paper::grid` makes for the
//! PDF (page breaks, scaling, margins, header and footer, gridlines, headings, print area and
//! titles), drawn with the same renderer the paper uses; Print writes the PDF from the same
//! sheet. The settings are the sheet's page setup, so a save writes them (xlsx pageSetup,
//! printOptions, pageMargins, headerFooter; ods page styles).

use crate::*;
use gpui::{div, px, Context, SharedString};
use typeset::Editor;

/// What the Print button prints.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Range {
    ActiveSheet,
    AllSheets,
    Selection,
}

/// The preview of the Print page.
pub(crate) struct PrintView {
    pub(crate) range: Range,
    pub(crate) page: usize,
    /// The pages the printing path makes for the range (not the pictures: those are made for
    /// the page that is shown)
    pub(crate) leaves: Vec<(paper::pdfw::Leaf, paper::Paper)>,
    pub(crate) paper: paper::Paper,
    /// The fonts the pages name by number, as the PDF takes them
    pub(crate) fonts: Vec<(String, Vec<u8>)>,
    pub(crate) image: Option<std::sync::Arc<gpui::Image>>,
    /// The list that is open: 1 range, 2 page size, 3 orientation, 4 margins, 5 scaling,
    /// 6 printer
    pub(crate) open: u8,
    /// What is wrong, when there is nothing to show
    pub(crate) note: Option<String>,
    /// "Ignore print area": the pages are made as if the sheet had no print area
    pub(crate) ignore_area: bool,
    /// The text fields: 0 the page box, 1 and 2 the pages from and to, 3 the rows to repeat at
    /// the top, 4 the columns to repeat at the left, 5 takes the keys while no field has the
    /// focus, 6 the number of copies
    pub(crate) eds: Vec<Editor>,
    pub(crate) focus: Option<usize>,
    /// The "Print titles" section is open
    pub(crate) titles_open: bool,
    /// The printers of the operating system and the one chosen; `None` is "Save as PDF"
    pub(crate) printers: paper::spool::Printers,
    pub(crate) printer: Option<String>,
}

/// What the PDF writer is told by the Print page: the pages to keep (first and last, 0 based) and
/// whether the print area is ignored. The writer takes it once.
#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct PdfOpts {
    pub(crate) pages: Option<(usize, usize)>,
    pub(crate) ignore_area: bool,
}

/// "$1:$2" as the rows to repeat (0 based, first and last); `Ok(None)` for an empty text
pub(crate) fn parse_title_rows(t: &str) -> Result<Option<(u32, u32)>, ()> {
    let t: String = t.chars().filter(|c| *c != '$' && !c.is_whitespace()).collect();
    if t.is_empty() {
        return Ok(None);
    }
    let (a, b) = t.split_once(':').unwrap_or((&t, &t));
    let (a, b): (u32, u32) = (a.parse().map_err(|_| ())?, b.parse().map_err(|_| ())?);
    if a == 0 || b == 0 || a > 1_048_576 || b > 1_048_576 {
        return Err(());
    }
    Ok(Some((a.min(b) - 1, a.max(b) - 1)))
}

/// "$A:$B" as the columns to repeat (0 based, first and last)
pub(crate) fn parse_title_cols(t: &str) -> Result<Option<(u32, u32)>, ()> {
    let t: String = t.chars().filter(|c| *c != '$' && !c.is_whitespace()).collect();
    if t.is_empty() {
        return Ok(None);
    }
    let col = |s: &str| -> Result<u32, ()> {
        if s.is_empty() || s.len() > 3 || !s.chars().all(|c| c.is_ascii_alphabetic()) {
            return Err(());
        }
        let n = s.to_ascii_uppercase().bytes().fold(0u32, |n, b| n * 26 + (b - b'A' + 1) as u32);
        if n > 16384 { Err(()) } else { Ok(n - 1) }
    };
    let (a, b) = t.split_once(':').unwrap_or((&t, &t));
    let (a, b) = (col(a)?, col(b)?);
    Ok(Some((a.min(b), a.max(b))))
}

fn title_rows_text(r: Option<(u32, u32)>) -> String {
    r.map(|(a, b)| format!("${}:${}", a + 1, b + 1)).unwrap_or_default()
}

fn title_cols_text(r: Option<(u32, u32)>) -> String {
    r.map(|(a, b)| format!("${}:${}", crate::util::col_name(a), crate::util::col_name(b))).unwrap_or_default()
}

impl Calc {
    /// The sheet as it is printed for a range: the selection is a print area of its own.
    pub(crate) fn print_sheet(&self, range: Range) -> (book::Sheet, paper::Paper, paper::grid::PrintSetup) {
        let mut sh = self.book.sheets[self.active].clone();
        if self.print.as_ref().is_some_and(|p| p.ignore_area) && range != Range::Selection {
            sh.print_areas.clear();
        }
        if range == Range::Selection && self.anchor.is_some() {
            let (a, b) = self.sel_rect();
            sh.print_areas = vec![(a, b)];
        }
        let (paper, _) = self.paper_of_sheet();
        let setup = paper::grid::PrintSetup {
            areas: sh.print_areas.clone(),
            margins_mm: sh.margins_mm,
            date1904: self.book.date1904,
            col_basis: self.book.col_basis,
            default_pt: self.default_pt(),
            theme: self.book.theme.clone(),
            cell_styles: self.book.cell_style_list(),
            sparklines: self.book.sparklines(self.active),
            cond: Some(self.book.cond_ready(self.active, &|_| true)),
            default_font: self.book.default_font.as_ref().map(|(n, _)| n.clone()).unwrap_or_default(),
            as_libreoffice: self.book.print_as_libreoffice,
        };
        (sh, paper, setup)
    }

    pub(crate) fn print_open(&mut self) {
        self.commit();
        // From the sheet (Ctrl+P, the quick-access icon) the File page opens over it;
        // leaving it returns to the tab that was open
        if self.tab != 0 {
            self.prev_tab = self.tab.max(1);
            self.tab = 0;
            // A part with a ribbon has no File page
            self.part_leave_file_tab();
        }
        self.file_view = 6;
        let printers = paper::spool::printers();
        let saved = face::settings::get("printer");
        let printer = paper::spool::initial_choice(&printers, saved.as_deref());
        self.print = Some(PrintView {
            range: Range::ActiveSheet,
            page: 0,
            leaves: Vec::new(),
            paper: paper::Paper::default(),
            fonts: Vec::new(),
            image: None,
            open: 0,
            note: None,
            ignore_area: false,
            eds: vec![
                Editor::new("1"),
                Editor::new(""),
                Editor::new(""),
                Editor::new(&title_rows_text(self.sheet().print_title_rows)),
                Editor::new(&title_cols_text(self.sheet().print_title_cols)),
                Editor::new(""),
                Editor::new("1"),
            ],
            focus: None,
            titles_open: true,
            printers,
            printer,
        });
        self.print_rebuild();
    }

    /// Makes the pages again (after the range or the page setup changed) and draws the page.
    pub(crate) fn print_rebuild(&mut self) {
        let Some(range) = self.print.as_ref().map(|p| p.range) else { return };
        let fonts = match ops::pdf::book_faces(&self.book) {
            Ok(d) => d,
            Err(e) => {
                if let Some(p) = self.print.as_mut() {
                    p.note = Some(e);
                }
                return;
            }
        };
        // All sheets: the preview shows the sheets one after the other, as the PDF has them
        let sheets: Vec<usize> = match range {
            Range::AllSheets => (0..self.book.sheets.len()).filter(|i| !self.book.sheets[*i].hidden).collect(),
            _ => vec![self.active],
        };
        let prev = self.active;
        let mut jobs = Vec::new();
        for i in sheets {
            self.active = i;
            jobs.push(self.print_sheet(range));
        }
        self.active = prev;
        let first_paper = jobs.first().map(|j| j.1).unwrap_or_default();
        let sheets: Vec<_> = jobs.iter().map(|(sh, paper, setup)| (sh, *paper, setup.clone())).collect();
        let leaves = if sheets.is_empty() { Ok(Vec::new()) } else { paper::grid::book_leaves_fonts(&sheets, &fonts, &[]) };
        let Some(p) = self.print.as_mut() else { return };
        let leaves: Vec<_> = match leaves {
            Ok(l) => l,
            Err(e) => {
                p.note = Some(e);
                return;
            }
        }
        .into_iter()
        .map(|leaf| {
            // A page of another size than the first sheet's says so
            let mut pa = first_paper;
            if let Some((w, h)) = leaf.size_mm {
                (pa.width_mm, pa.height_mm) = (w, h);
            }
            (leaf, pa)
        })
        .collect();
        p.fonts = fonts;
        p.note = None;
        p.paper = first_paper;
        p.leaves = leaves;
        p.page = p.page.min(p.leaves.len().saturating_sub(1));
        if p.focus != Some(0) {
            p.eds[0] = Editor::new(&(p.page + 1).to_string());
        }
        if p.leaves.is_empty() {
            p.note = Some(ui::t!("nothing_print_every_sheet").to_string());
        }
        self.print_draw();
    }

    /// The picture of the page that is shown, made by the renderer of the paper.
    pub(crate) fn print_draw(&mut self) {
        let Some(p) = self.print.as_mut() else { return };
        p.image = p.leaves.get(p.page).and_then(|(leaf, paper)| {
            let (w, h) = (paper.width_mm, paper.height_mm);
            // 3 pixels to the millimetre: an A4 page is about 630 by 890
            let fonts: Vec<&[u8]> = p.fonts.iter().map(|(_, d)| d.as_slice()).collect();
            paper::raster::render_fonts(leaf, w, h, 3.0, &fonts).png().ok()
        }).map(|png| std::sync::Arc::new(gpui::Image::from_bytes(gpui::ImageFormat::Png, png)));
    }

    /// The pages typed in the two boxes as (first, last), 0 based; `Ok(None)` when both are empty.
    pub(crate) fn print_pages(&self) -> Result<Option<(usize, usize)>, ()> {
        let Some(p) = self.print.as_ref() else { return Ok(None) };
        let (f, t) = (p.eds[1].text().trim(), p.eds[2].text().trim());
        if f.is_empty() && t.is_empty() {
            return Ok(None);
        }
        let total = p.leaves.len();
        let num = |s: &str, d: usize| if s.is_empty() { Ok(d) } else { s.parse::<usize>().map_err(|_| ()) };
        let (a, b) = (num(f, 1)?, num(t, total)?);
        // Euro-Office swaps the two when the first is behind the last
        let (a, b) = (a.min(b), a.max(b));
        if a == 0 || a > total {
            return Err(());
        }
        Ok(Some((a - 1, (b - 1).min(total - 1))))
    }

    /// The Print button (`spool`) sends the pages to the chosen printer, or saves a PDF when
    /// "Save as PDF" is chosen; the "Print to PDF" button always saves a PDF.
    pub(crate) fn print_go(&mut self, cx: &mut Context<Self>, spool: bool) {
        self.print_commit_field();
        let Some((range, ignore)) = self.print.as_ref().map(|p| (p.range, p.ignore_area)) else { return };
        let Ok(pages) = self.print_pages() else {
            self.status = ui::t!("cp_page_invalid").into();
            return;
        };
        let opts = PdfOpts { pages, ignore_area: ignore && range != Range::Selection };
        if let Some(printer) = self.print.as_ref().and_then(|p| p.printer.clone()).filter(|_| spool) {
            self.print_send(&printer, range, opts);
            return;
        }
        match range {
            Range::AllSheets => {
                let ask = cx.background_executor().spawn(async {
                    rfd::FileDialog::new().add_filter("PDF", &["pdf"]).set_file_name("book.pdf").save_file()
                });
                cx.spawn(async move |this, cx| {
                    let r = ask.await;
                    let _ = this.update(cx, |this, cx| {
                        if let Some(p) = r {
                            this.pdf_opts = Some(opts);
                            this.status = match this.write_book_pdf(&p) {
                                Ok(s) => s.into(),
                                Err(e) => ui::tf!("cant_write_pdf", e).into(),
                            };
                            this.pdf_opts = None;
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            // The selection is printed as the print area, which is put back afterwards
            Range::Selection if self.anchor.is_some() => {
                self.pdf_opts = Some(opts);
                self.save_pdf_range(cx, true)
            }
            _ => {
                self.pdf_opts = Some(opts);
                self.save_pdf(cx)
            }
        }
    }

    /// Writes the pages to a temporary PDF (the one the Save as PDF path writes) and hands it
    /// to the operating system's spooler for `printer`; the status says what happened.
    fn print_send(&mut self, printer: &str, range: Range, opts: PdfOpts) {
        let copies = self.print.as_ref()
            .and_then(|p| p.eds[6].text().trim().parse::<u32>().ok())
            .unwrap_or(1)
            .clamp(1, 32767);
        let sent = paper::spool::print_with(&pyrun::private_tmp(), |tmp| {
            self.pdf_opts = Some(opts);
            let written = match range {
                Range::AllSheets => {
                    self.write_book_pdf(tmp).map(|_| true)?
                }
                Range::Selection if self.anchor.is_some() => {
                    // The selection is printed as the print area, which is put back afterwards
                    let old = self.book.sheets[self.active].print_areas.clone();
                    let (a, b) = self.sel_rect();
                    self.book.sheets[self.active].print_areas = vec![(a, b)];
                    let written = self.write_pdf(tmp);
                    self.book.sheets[self.active].print_areas = old;
                    written
                }
                _ => self.write_pdf(tmp),
            };
            self.pdf_opts = None;
            if written { Ok(()) } else { Err(self.status.to_string()) }
        }, Some(printer), copies, None);
        self.status = match sent {
            Ok(note) => ui::tf!("pp_sent", printer, note).into(),
            Err(e) => ui::tf!("cant_print", e).into(),
        };
    }

    /// Save of the Print page: the settings are in the sheet's page setup already (every list
    /// writes them at once), so this applies a field that is being typed in and leaves the page.
    pub(crate) fn print_save(&mut self) {
        self.print_commit_field();
        self.tab = self.prev_tab;
        self.file_view = 0;
    }

    /// The focus goes to field `i` (or nowhere); a field that was being typed in is applied.
    pub(crate) fn print_focus(&mut self, i: Option<usize>) {
        if self.print.as_ref().is_some_and(|p| p.focus != i) {
            self.print_commit_field();
        }
        if let Some(p) = self.print.as_mut() {
            p.focus = i;
            p.open = 0;
        }
    }

    /// Applies the field that has the focus: the page box goes to that page, the two title fields
    /// set the sheet's print titles. A text that is not valid is put back as it was.
    pub(crate) fn print_commit_field(&mut self) {
        let Some((i, text)) = self.print.as_ref().and_then(|p| p.focus.map(|i| (i, p.eds[i].text().to_string()))) else { return };
        match i {
            0 => {
                let total = self.print.as_ref().map(|p| p.leaves.len()).unwrap_or(0);
                match text.trim().parse::<usize>() {
                    Ok(n) if n >= 1 && n <= total => {
                        if let Some(p) = self.print.as_mut() {
                            p.page = n - 1;
                        }
                        self.print_draw();
                    }
                    _ => self.status = ui::t!("cp_page_invalid").into(),
                }
                let shown = self.print.as_ref().map(|p| p.page + 1).unwrap_or(1);
                if let Some(p) = self.print.as_mut() {
                    p.eds[0] = Editor::new(&shown.to_string());
                }
            }
            3 | 4 => {
                let parsed = if i == 3 { parse_title_rows(&text) } else { parse_title_cols(&text) };
                match parsed {
                    Ok(v) => {
                        let old = if i == 3 { self.sheet().print_title_rows } else { self.sheet().print_title_cols };
                        if old != v {
                            self.checkpoint();
                            if i == 3 {
                                self.sheet_mut().print_title_rows = v;
                            } else {
                                self.sheet_mut().print_title_cols = v;
                            }
                            self.dirty = true;
                            self.print_rebuild();
                        }
                        let t = if i == 3 { title_rows_text(v) } else { title_cols_text(v) };
                        if let Some(p) = self.print.as_mut() {
                            p.eds[i] = Editor::new(&t);
                        }
                    }
                    Err(()) => {
                        self.status = ui::t!("cp_page_invalid").into();
                        let t = if i == 3 { title_rows_text(self.sheet().print_title_rows) } else { title_cols_text(self.sheet().print_title_cols) };
                        if let Some(p) = self.print.as_mut() {
                            p.eds[i] = Editor::new(&t);
                        }
                    }
                }
            }
            6 => {
                // Copies: a whole number from 1 to 32767, as Euro-Office's spinner
                let n = text.trim().parse::<u32>().unwrap_or(1).clamp(1, 32767);
                if let Some(p) = self.print.as_mut() {
                    p.eds[6] = Editor::new(&n.to_string());
                }
            }
            _ => {}
        }
    }

    /// Enter in a field of the Print page
    pub(crate) fn print_enter(&mut self) {
        self.print_commit_field();
    }

    /// The arrows of a page box (pages from, to): one up or down, within the pages there are
    pub(crate) fn print_step_field(&mut self, i: usize, up: bool) {
        let Some(p) = self.print.as_mut() else { return };
        if i == 6 {
            let now = p.eds[6].text().trim().parse::<u32>().unwrap_or(1).clamp(1, 32767);
            let next = if up { (now + 1).min(32767) } else { now.saturating_sub(1).max(1) };
            p.eds[6] = Editor::new(&next.to_string());
            return;
        }
        let total = p.leaves.len().max(1);
        let now = p.eds[i].text().trim().parse::<usize>().unwrap_or(if i == 1 { 1 } else { total });
        let next = if up { (now + 1).min(total) } else { now.saturating_sub(1).max(1) };
        p.eds[i] = Editor::new(&next.to_string());
    }

    /// Settings: what to print.
    pub(crate) fn print_set_range(&mut self, r: Range) {
        if let Some(p) = self.print.as_mut() {
            p.range = r;
            p.page = 0;
        }
        self.print_rebuild();
    }

    pub(crate) fn print_turn(&mut self, delta: i64) {
        if let Some(p) = self.print.as_mut() {
            let n = p.leaves.len() as i64;
            p.page = (p.page as i64 + delta).clamp(0, (n - 1).max(0)) as usize;
            p.eds[0] = Editor::new(&(p.page + 1).to_string());
        }
        self.print_draw();
    }

    /// The margins of Euro-Office's list (FileMenuPanels.js cmbPaperMargins), as
    /// (left, right, top, bottom) in millimetres.
    pub(crate) const MARGIN_SETS: [(f32, f32, f32, f32); 3] = [
        (17.8, 17.8, 19.1, 19.1),
        (6.4, 6.4, 19.1, 19.1),
        (25.4, 25.4, 25.4, 25.4),
    ];

    /// A press on an entry of one of the lists: the sheet's page setup changes and the preview
    /// is made again.
    pub(crate) fn print_pick(&mut self, key: &str) {
        let Some((kind, val)) = key.split_once(':') else { return };
        let Ok(n) = val.parse::<u32>() else { return };
        if let Some(p) = self.print.as_mut() {
            p.open = 0;
        }
        if kind == "p" {
            // 0 is "Save as PDF", n is the n-th printer of the list
            let chosen = n.checked_sub(1).and_then(|i| self.print.as_ref().and_then(|p| p.printers.list.get(i as usize).cloned()));
            if let Some(p) = self.print.as_mut() {
                p.printer = chosen.clone();
            }
            face::settings::set("printer", chosen.as_deref().unwrap_or(""));
            return;
        }
        if kind == "r" {
            self.print_set_range(match n {
                1 => Range::AllSheets,
                2 => Range::Selection,
                _ => Range::ActiveSheet,
            });
            return;
        }
        if kind == "m" && n == 9 {
            // Custom margins: Euro-Office's Margins window
            self.open_margins_dlg();
            return;
        }
        self.checkpoint();
        let sh = self.sheet_mut();
        match kind {
            "s" => sh.paper_size = (n != 9).then_some(n),
            "o" => sh.landscape = n == 1,
            "m" => {
                if let Some(m) = Self::MARGIN_SETS.get(n as usize) {
                    sh.margins_mm = Some(*m);
                }
            }
            "c" => {
                let (w, h) = match n {
                    1 => (Some(1), Some(1)),
                    2 => (Some(1), Some(0)),
                    3 => (Some(0), Some(1)),
                    _ => (None, None),
                };
                sh.print_scale = None;
                sh.fit_to_w = w;
                sh.fit_to_h = h;
            }
            _ => {}
        }
        self.dirty = true;
        self.print_rebuild();
    }

    /// A text field of the Print page: the text with the caret when it has the focus. A press
    /// gives it the focus.
    fn print_field(&self, i: usize, id: &'static str, w: Option<f32>, ch: &ui::theme::Chrome, us: f32, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let Some(p) = self.print.as_ref() else { return div().id(id) };
        let focused = p.focus == Some(i);
        let mut t = p.eds[i].text().to_string();
        if focused {
            let c = p.eds[i].cursor().min(t.len());
            t.insert(c, '|');
        }
        let f = ui::controls::field(t, focused, true, ch, us);
        div().id(id).when_some(w, |d, w| d.w(px(us * w))).when(w.is_none(), |d| d.w_full())
            .child(f)
            .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.print_focus(Some(i));
                cx.notify();
            }))
    }

    pub(crate) fn print_view(&mut self, cx: &mut Context<Self>) -> gpui::Div {
        let us = self.ui_scale;
        let ch = ui::theme::chrome(self.dark, ui::theme::App::Sheet);
        let Some(p) = self.print.as_ref() else { return div() };
        let (range, page, total, open) = (p.range, p.page, p.leaves.len(), p.open);
        let (ignore, titles_open) = (p.ignore_area, p.titles_open);
        let sh = self.sheet();
        let sheet_name = sh.name.clone();
        let (printer_now, printer_names) = self.print.as_ref().map(|p| (p.printer.clone(), p.printers.list.clone())).unwrap_or_default();
        let printer_name = printer_now.clone().unwrap_or_else(|| ui::t!("pp_save_as_pdf").to_string());
        let range_name = match range {
            Range::ActiveSheet => ui::t!("pp_active_sheet"),
            Range::AllSheets => ui::t!("pp_all_sheets"),
            Range::Selection => ui::t!("pp_selection"),
        };
        let paper_code = sh.paper_size.unwrap_or(9);
        let size_name = crate::util::paper_label(paper_code);
        let orient_name = if sh.landscape { ui::t!("cp_landscape") } else { ui::t!("cp_portrait") };
        let now = sh.margins_mm.unwrap_or((20.0, 20.0, 20.0, 20.0));
        let same = |a: (f32, f32, f32, f32)| (a.0 - now.0).abs() < 0.2 && (a.1 - now.1).abs() < 0.2 && (a.2 - now.2).abs() < 0.2 && (a.3 - now.3).abs() < 0.2;
        let margin_names = [ui::t!("cp_margins_normal"), ui::t!("cp_margins_narrow"), ui::t!("cp_margins_wide")];
        let margin_now = Self::MARGIN_SETS.iter().position(|m| same(*m));
        let margin_name = margin_now.map(|i| margin_names[i]).unwrap_or(ui::t!("cp_custom"));
        let scaling_now = match (sh.fit_to_w, sh.fit_to_h) {
            (Some(1), Some(1)) => 1,
            (Some(1), _) => 2,
            (_, Some(1)) => 3,
            _ => 0,
        };
        let scaling_names = [ui::t!("cp_actual_size"), ui::t!("cp_fit_page"), ui::t!("cp_fit_cols"), ui::t!("cp_fit_rows")];
        let scale_name = match (scaling_now, sh.print_scale) {
            (0, Some(sc)) => format!("{sc}%"),
            (i, _) => scaling_names[i].to_string(),
        };
        let (grid, heads) = (sh.print_gridlines, sh.print_headings);
        // The lists, as (key, text)
        let items_of = |which: u8| -> Vec<(String, String)> {
            match which {
                1 => vec![
                    ("r:0".into(), ui::t!("pp_active_sheet").into()),
                    ("r:1".into(), ui::t!("pp_all_sheets").into()),
                    ("r:2".into(), ui::t!("pp_selection").into()),
                ],
                2 => crate::util::paper_rows().into_iter().map(|(c, t)| (format!("s:{c}"), t)).collect(),
                3 => vec![("o:0".into(), ui::t!("cp_portrait").into()), ("o:1".into(), ui::t!("cp_landscape").into())],
                4 => (0..3).map(|i| (format!("m:{i}"), margin_names[i].to_string()))
                    .chain(std::iter::once(("m:9".to_string(), ui::t!("pg_custom_margins").to_string()))).collect(),
                6 => std::iter::once(("p:0".to_string(), ui::t!("pp_save_as_pdf").to_string()))
                    .chain(printer_names.iter().enumerate().map(|(i, n)| (format!("p:{}", i + 1), n.clone()))).collect(),
                _ => (0..4).map(|i| (format!("c:{i}"), scaling_names[i].to_string())).collect(),
            }
        };
        let look = ui::picklist::Look {
            bg: ch.toolbar, border: ch.border, fg: ch.text, dim: ch.text2, ghost: ch.text3,
            hover: ch.hover, accent: ch.accent, scale: us,
        };
        let label = |t: &'static str| {
            div().mt(px(us * 12.0)).mb(px(us * 4.0)).font_weight(gpui::FontWeight::BOLD).text_size(px(us * 12.0)).child(t)
        };
        let mut dropdowns: Vec<(u8, gpui::AnyElement)> = Vec::new();
        for which in 1..=6u8 {
            if open == which {
                let items = items_of(which);
                let sel = if which == 2 {
                    crate::util::paper_rows().iter().position(|(c, _)| *c == paper_code).unwrap_or(usize::MAX)
                } else if which == 6 {
                    printer_now.as_ref().and_then(|n| printer_names.iter().position(|x| x == n)).map(|i| i + 1).unwrap_or(0)
                } else {
                    usize::MAX
                };
                let list = ui::picklist::panel(&look, None, None, None, &items, sel, |_| ui::picklist::Deco::default(), cx,
                    |this: &mut Calc, key, _cx| this.print_pick(key));
                dropdowns.push((which, list.into_any_element()));
            }
        }
        let mut combo = |which: u8, id: &'static str, text: String, cx: &mut Context<Self>| {
            let c = ui::controls::combo(id, text, open == which, true, &ch, us, cx, move |this, _| {
                this.print_focus(None);
                if let Some(p) = this.print.as_mut() {
                    p.open = if p.open == which { 0 } else { which };
                }
            });
            let list = dropdowns.iter().position(|(w, _)| *w == which).map(|i| dropdowns.remove(i).1);
            div().relative().child(c).children(list.map(|l| {
                gpui::deferred(div().absolute().top(px(us * 24.0)).left_0().w_full().max_h(px(us * 320.0)).child(l)).with_priority(3)
            }))
        };
        // The buttons at the foot: Euro-Office's 24 px buttons, the main one in the accent
        let btn = |id: &'static str, text: SharedString, primary: bool| {
            div().id(id).h(px(us * 24.0)).px(px(us * 12.0)).flex().items_center().justify_center().rounded(px(3.0))
                .cursor_pointer().text_size(px(us * 11.0)).font_weight(gpui::FontWeight::BOLD)
                .border_1().border_color(if primary { ch.primary } else { ch.control_border })
                .when(primary, |d| d.bg(ch.primary).text_color(gpui::white()))
                .when(!primary, |d| d.bg(ch.toolbar).text_color(ch.text).hover(move |s| s.bg(ch.hover)))
                .child(text)
        };
        let field_w = 248.0;
        let step = |i: usize| move |this: &mut Calc, up: bool, _cx: &mut Context<Calc>| {
            this.print_focus(None);
            this.print_step_field(i, up);
        };
        let page_row = div().flex().flex_row().items_center().gap(px(us * 8.0)).mt(px(us * 10.0))
            .child(div().text_size(px(us * 12.0)).child(ui::t!("cp_pages")))
            .child(div().w(px(us * 64.0)).on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                this.print_focus(Some(1));
                cx.notify();
            })).child(ui::controls::spinner("pp-from", self.print_field_text(1), self.print_focused(1), &ch, us, cx, step(1))))
            .child(div().text_size(px(us * 12.0)).child(ui::t!("cp_to")))
            .child(div().w(px(us * 64.0)).on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                this.print_focus(Some(2));
                cx.notify();
            })).child(ui::controls::spinner("pp-to", self.print_field_text(2), self.print_focused(2), &ch, us, cx, step(2))));
        let copies_row = div().flex().flex_row().items_center().gap(px(us * 8.0)).mt(px(us * 10.0))
            .child(div().text_size(px(us * 12.0)).child(ui::t!("pp_copies")))
            .child(div().w(px(us * 64.0)).on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                this.print_focus(Some(6));
                cx.notify();
            })).child(ui::controls::spinner("pp-copies", self.print_field_text(6), self.print_focused(6), &ch, us, cx, step(6))));
        let caret = if titles_open { ui::glyph::glyph(ui::glyph::Glyph::ChevronDown, us * 10.0, ch.icon) } else { ui::glyph::glyph(ui::glyph::Glyph::Right, us * 10.0, ch.icon) };
        let mut titles = div().flex().flex_col().mt(px(us * 12.0))
            .child(div().id("pp-titles").flex().flex_row().items_center().gap(px(us * 6.0)).cursor_pointer()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.print_focus(None);
                    if let Some(p) = this.print.as_mut() {
                        p.titles_open = !p.titles_open;
                    }
                    cx.notify();
                }))
                .child(caret)
                .child(div().font_weight(gpui::FontWeight::BOLD).text_size(px(us * 12.0)).child(ui::t!("cp_print_titles"))));
        if titles_open {
            titles = titles
                .child(div().mt(px(us * 6.0)).mb(px(us * 4.0)).text_size(px(us * 12.0)).child(ui::t!("cp_repeat_rows")))
                .child(self.print_field(3, "pp-rows", None, &ch, us, cx))
                .child(div().mt(px(us * 8.0)).mb(px(us * 4.0)).text_size(px(us * 12.0)).child(ui::t!("cp_repeat_cols")))
                .child(self.print_field(4, "pp-cols", None, &ch, us, cx));
        }
        let body = div().id("pp-settings").flex_1().min_h(px(0.0)).overflow_y_scroll().flex().flex_col()
            .px(px(us * 17.0)).pt(px(us * 16.0)).pb(px(us * 12.0)).w_full()
            .child(div().w(px(us * field_w)).flex().flex_col()
                .child(div().text_size(px(us * 18.0)).mb(px(us * 4.0)).child(ui::t!("print")))
                .child(label(ui::t!("pp_printer")))
                .child(combo(6, "pp-printer", printer_name, cx))
                .child(label(ui::t!("pp_print_range")))
                .child(combo(1, "pp-range", range_name.to_string(), cx))
                .child(div().mt(px(us * 8.0)).child(ui::ribbonw::check_box("pp-ignore", ui::t!("cp_ignore_area"), ignore, false, &ch, us, cx, |this, on, _| {
                    this.print_focus(None);
                    if let Some(p) = this.print.as_mut() {
                        p.ignore_area = on;
                        p.page = 0;
                    }
                    this.print_rebuild();
                })))
                .child(page_row)
                .child(copies_row)
                .child(label(ui::t!("cp_page_size")))
                .child(combo(2, "pp-size", size_name, cx))
                .child(label(ui::t!("cp_orientation")))
                .child(combo(3, "pp-orient", orient_name.to_string(), cx))
                .child(label(ui::t!("cp_margins")))
                .child(combo(4, "pp-margins", margin_name.to_string(), cx))
                .child(label(ui::t!("cp_scaling")))
                .child(combo(5, "pp-scaling", scale_name, cx))
                .child(titles)
                .child(div().mt(px(us * 12.0)).font_weight(gpui::FontWeight::BOLD).text_size(px(us * 12.0)).child(ui::t!("cp_grid_and_headings")))
                .child(div().mt(px(us * 8.0)).child(ui::ribbonw::check_box("pp-grid", ui::t!("cp_grid"), grid, false, &ch, us, cx, |this, on, _| {
                    this.print_focus(None);
                    this.checkpoint();
                    this.sheet_mut().print_gridlines = on;
                    this.dirty = true;
                    this.print_rebuild();
                })))
                .child(div().mt(px(us * 6.0)).child(ui::ribbonw::check_box("pp-heads", ui::t!("cp_headings"), heads, false, &ch, us, cx, |this, on, _| {
                    this.print_focus(None);
                    this.checkpoint();
                    this.sheet_mut().print_headings = on;
                    this.dirty = true;
                    this.print_rebuild();
                })))
                .child(div().id("pp-setup").mt(px(us * 12.0)).cursor_pointer().text_size(px(us * 12.0)).text_color(ch.primary)
                    .child(ui::t!("ps_title"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.print_focus(None);
                        this.open_page_setup();
                        cx.notify();
                    }))));
        let foot = div().flex().flex_row().items_center().gap(px(us * 5.0)).h(px(us * 60.0)).flex_none()
            .px(px(us * 17.0)).border_t_1().border_color(ch.border)
            .child(btn("pp-print", ui::t!("print").into(), true).on_click(cx.listener(|this, _, _, cx| {
                this.print_go(cx, true);
                cx.notify();
            })))
            .child(btn("pp-pdf", ui::t!("pp_pdf").into(), false).on_click(cx.listener(|this, _, _, cx| {
                this.print_go(cx, false);
                cx.notify();
            })))
            .child(btn("pp-save", ui::t!("cp_save").into(), false).on_click(cx.listener(|this, _, _, cx| {
                this.print_save();
                cx.notify();
            })));
        let settings = div().w(px(us * 281.0)).flex_none().h_full().flex().flex_col()
            .border_r_1().border_color(ch.border).child(body).child(foot);
        // The page fits the room at the right, whatever its shape
        let (pw, ph) = self.print.as_ref()
            .and_then(|p| p.leaves.get(p.page).map(|(_, pa)| (pa.width_mm, pa.height_mm)))
            .unwrap_or((210.0, 297.0));
        let room_w = (self.view_w_px - us * (260.0 + 281.0 + 20.0)).max(us * 200.0);
        let room_h = (self.view_h_px - us * (56.0 + 64.0 + 20.0)).max(us * 200.0);
        let mut height = room_h;
        if height * pw / ph > room_w {
            height = room_w * ph / pw;
        }
        let width = height * pw / ph;
        let shown = match self.print.as_ref().and_then(|p| p.image.clone()) {
            Some(img) => div().w(px(width)).h(px(height)).bg(gpui::white()).border_1().border_color(ch.border)
                .child(gpui::img(img).w(px(width)).h(px(height))),
            None => div().w(px(width)).h(px(height)).bg(gpui::white()).border_1().border_color(ch.border)
                .p(px(us * 12.0)).text_color(ch.text2)
                .child(SharedString::from(self.print.as_ref().and_then(|p| p.note.clone()).unwrap_or_default())),
        };
        // The page buttons, the page box and the sheet's name, at the left of the foot
        let arrow = |id: &'static str, icon: &'static str, on: bool| {
            div().id(id).w(px(us * 24.0)).h(px(us * 24.0)).flex().items_center().justify_center().rounded(px(3.0))
                .when(!on, |d| d.opacity(ch.disabled_opacity))
                .when(on, |d| d.cursor_pointer().hover(move |s| s.bg(ch.hover)))
                .child(ui::icon(icon, us * 24.0, &ch))
        };
        let nav = div().flex().flex_row().items_center().gap(px(us * 4.0)).h(px(us * 60.0)).flex_none().px(px(us * 22.0)).w_full()
            .child(arrow("pp-prev", "sb-prev", page > 0).when(page > 0, |d| d.on_click(cx.listener(|this, _, _, cx| {
                this.print_focus(None);
                this.print_turn(-1);
                cx.notify();
            }))))
            .child(arrow("pp-next", "sb-next", page + 1 < total).when(page + 1 < total, |d| d.on_click(cx.listener(|this, _, _, cx| {
                this.print_focus(None);
                this.print_turn(1);
                cx.notify();
            }))))
            .child(div().ml(px(us * 10.0)).font_weight(gpui::FontWeight::BOLD).text_size(px(us * 11.0)).child(ui::t!("pp_page")))
            .child(self.print_field(0, "pp-page", Some(50.0), &ch, us, cx))
            .child(div().ml(px(us * 4.0)).font_weight(gpui::FontWeight::BOLD).text_size(px(us * 11.0))
                .child(SharedString::from(ui::tf!("pp_of", total))))
            .child(div().ml(px(us * 12.0)).text_size(px(us * 11.0)).child(SharedString::from(ui::tf!("cp_sheet_of", sheet_name))));
        // The area around the page is the canvas colour, so that the dark theme does not leave
        // a white field and white page buttons around the preview
        let preview = div().flex_1().min_w(px(0.0)).h_full().flex().flex_col().bg(if ch.dark { ch.canvas } else { gpui::white().into() })
            .child(div().flex_1().min_h(px(0.0)).flex().items_center().justify_center().child(shown))
            .child(nav);
        div().flex_1().h_full().flex().flex_row().bg(if ch.dark { ch.toolbar } else { gpui::white().into() }).child(settings).child(preview)
    }

    fn print_field_text(&self, i: usize) -> String {
        let Some(p) = self.print.as_ref() else { return String::new() };
        let mut t = p.eds[i].text().to_string();
        if p.focus == Some(i) {
            let c = p.eds[i].cursor().min(t.len());
            t.insert(c, '|');
        }
        t
    }

    fn print_focused(&self, i: usize) -> bool {
        self.print.as_ref().is_some_and(|p| p.focus == Some(i))
    }
}

#[cfg(test)]
mod face_tests {
    use crate::*;

    /// The preview and the PDF of the app print each cell in the face it names
    #[gpui::test]
    fn the_print_page_and_the_pdf_use_the_faces_of_the_cells(cx: &mut gpui::TestAppContext) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            for (r, f) in [(0u32, "MS Mincho"), (1, "MS Gothic")] {
                let mut cell = Cell::input("書体");
                cell.fmt.font = Some(f.into());
                this.sheet_mut().set(Pos::new(r, 0), cell);
            }
            this.file_menu_click("f-print", cx);
            let p = this.print.as_ref().unwrap();
            let names: Vec<&str> = p.leaves[0].0.pieces.iter().map(|x| p.fonts[x.font as usize].0.as_str()).collect();
            assert_eq!(names, ["MS Mincho", "MS Gothic"]);
            let to = std::env::temp_dir().join(format!("calc_faces_{}.pdf", std::process::id()));
            for book in [false, true] {
                if book {
                    this.write_book_pdf(&to).unwrap();
                } else {
                    this.write_pdf(&to);
                }
                let pdf = String::from_utf8_lossy(&std::fs::read(&to).unwrap()).into_owned();
                let kinds: std::collections::BTreeSet<&str> =
                    pdf.split("/BaseFont").skip(1).filter_map(|s| s.split(['/', '+', ' ', '\n']).filter(|x| !x.is_empty()).nth(1)).collect();
                assert!(kinds.len() >= 2, "{kinds:?}");
            }
            let _ = std::fs::remove_file(&to);
        });
    }
}

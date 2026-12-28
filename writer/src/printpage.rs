//! File > Print as Euro-Office draws it (PrintWithPreview.js): the column of settings, and the
//! preview of the page with the buttons to go to the next and the previous one. Our printing is the
//! PDF: the printer list holds "Save as PDF" and the printers of the operating system (CUPS), and
//! the Print button writes the PDF to a temporary file and hands it to the chosen printer with `lp`
//! (`paper::spool`). With "Save as PDF" chosen, and in "Print using the system dialog", the PDF is
//! opened with the machine's viewer, which has the dialog.
//! The preview shows the page picture that the document view and the PDF are made from.

use crate::rpanel::Look;
use crate::*;

pub(crate) use ui::papers::cm;

/// The margin presets of Euro-Office's list (key, label, top, left, bottom, right in mm).
/// "Normal" is 2.54 cm all round in the US and Canada and 20, 30, 20, 15 mm elsewhere, as there.
pub(crate) fn margin_presets() -> [(&'static str, &'static str, [f32; 4]); 4] {
    let us = std::env::var("LANG").is_ok_and(|l| l.starts_with("en_US") || l.starts_with("en_CA"));
    [
        ("normal", ui::t!("pp_margins_normal"), if us { [25.4; 4] } else { [20.0, 30.0, 20.0, 15.0] }),
        ("narrow", ui::t!("pp_margins_narrow"), [12.7; 4]),
        ("moderate", ui::t!("pp_margins_moderate"), [25.4, 19.1, 25.4, 19.1]),
        ("wide", ui::t!("pp_margins_wide"), [25.4, 50.8, 25.4, 50.8]),
    ]
}

impl Writer {
    /// The marks of the Layout tab's size and margins lists, as Euro-Office draws them: the rows get
    /// their detail lines (the size; top and left, bottom and right), the current value gets a check
    /// mark and the "custom" entry a separator above it. Other lists are left as they are.
    pub(crate) fn layout_list_marks(&self, kind: &str, items: &mut [(String, String)]) -> (Vec<String>, Vec<String>) {
        let near = |a: &[f32; 4], b: &[f32; 4]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 0.1);
        let cm_name = ui::t!("rp_cm");
        match kind {
            "pagesize" => {
                let now = paper_name(self.pg.w_mm, self.pg.h_mm);
                for (k, l) in items.iter_mut() {
                    if let Some((n, w, h)) = ui::papers::size_of(k) {
                        // The unit stands after both numbers, as Euro-Office's list has it
                        *l = format!("{}\n{} {} x {} {}", ui::papers::display(n), cm(w.min(h)), cm_name, cm(w.max(h)), cm_name);
                    }
                }
                let checked = now.map(|n| vec![n.to_string()]).unwrap_or_default();
                (checked, vec!["advanced".to_string()])
            }
            "pagemargins" => {
                let now = [self.pg.top_mm, self.pg.left_mm, self.pg.bottom_mm, self.pg.right_mm];
                let presets = margin_presets();
                let mut checked = Vec::new();
                for (k, l) in items.iter_mut() {
                    let m = if k == "last" { self.last_margins } else { presets.iter().find(|(p, _, _)| p == k).map(|(_, _, m)| *m) };
                    if let Some(m) = m {
                        // Two columns as in Euro-Office's list: top and left, then bottom and right
                        let name = if k == "moderate" { ui::t!("pg_margins_moderate") } else { l.as_str() };
                        *l = format!(
                            "{}\n{}{} {}\t{}{} {}\n{}{} {}\t{}{} {}",
                            name, ui::t!("pg_ml_top"), cm(m[0]), cm_name, ui::t!("pg_ml_bottom"), cm(m[2]), cm_name,
                            ui::t!("pg_ml_left"), cm(m[1]), cm_name, ui::t!("pg_ml_right"), cm(m[3]), cm_name,
                        );
                        if near(&m, &now) && checked.is_empty() {
                            checked.push(k.clone());
                        }
                    }
                }
                (checked, vec!["advanced".to_string()])
            }
            // The way the text goes round the selected drawing is checked (a drawing in the line
            // is "In line with text")
            "img-wrapping" => (self.wrap_now().map(|k| k.to_string()).into_iter().collect(), Vec::new()),
            "pageorient" => (vec![if self.pg.w_mm > self.pg.h_mm { "landscape" } else { "portrait" }.to_string()], Vec::new()),
            "columns" => (self.columns_checked().map(|k| k.to_string()).into_iter().collect(), vec!["advanced".to_string()]),
            "line-numbers" => (self.line_numbers_checked(), vec!["advanced".to_string()]),
            "hyphenation" => (vec![if self.doc.hyphenate { "auto" } else { "off" }.to_string()], Vec::new()),
            "sp-linespace" => {
                let now = self.rp_para().and_then(|p| match self.rp_line_eff(&p) {
                    (None, m) => Some(m),
                    _ => None,
                });
                let checked = items
                    .iter()
                    .find(|(k, _)| k.parse::<f32>().ok().zip(now).is_some_and(|(a, b)| (a - b).abs() < 0.005))
                    .map(|(k, _)| vec![k.clone()])
                    .unwrap_or_default();
                (checked, vec!["opts".to_string()])
            }
            "sp-hidenchars" => {
                let mut checked = Vec::new();
                if self.show_marks {
                    checked.push("chars".to_string());
                }
                if self.show_table_lines {
                    checked.push("table".to_string());
                }
                (checked, Vec::new())
            }
            "sp-borders" => {
                // Euro-Office's list has an icon at each row and no check marks; lines
                // come after the four sides and before the width and the colour
                (Vec::new(), vec!["none".to_string(), "style".to_string()])
            }
            "sp-bdwidth" => (self.border_width_checked(), Vec::new()),
            _ => (Vec::new(), Vec::new()),
        }
    }
}

/// The name of a paper size from its width and height in mm (either way round)
fn paper_name(w: f32, h: f32) -> Option<&'static str> {
    ui::papers::name_of(w, h)
}

/// "A4 (21 x 29.7 cm)": a size as the list shows it
pub(crate) fn size_label(name: &'static str, w: f32, h: f32) -> String {
    ui::papers::label(name, w, h)
}

/// The pages of a print range typed as "1-3, 5" (1 based), as 0 based indexes; `None` when a part
/// is not a number or a range, or reaches outside the `total` pages
pub(crate) fn parse_pages(text: &str, total: usize) -> Option<Vec<usize>> {
    let mut out = Vec::new();
    for part in text.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let (a, b) = match part.split_once('-') {
            Some((a, b)) => (a.trim().parse::<usize>().ok()?, b.trim().parse::<usize>().ok()?),
            None => {
                let n = part.parse::<usize>().ok()?;
                (n, n)
            }
        };
        if a == 0 || a > b || b > total {
            return None;
        }
        out.extend(a - 1..b);
    }
    out.sort_unstable();
    out.dedup();
    (!out.is_empty()).then_some(out)
}

impl Writer {
    /// The page the preview shows (0 based), kept inside the pages there are
    fn preview_page(&self) -> usize {
        self.print_page.min(self.page_offsets.len().saturating_sub(1))
    }

    /// Whether the print range can be chosen: the PDF is written from the pages the screen shows
    /// (`write_pdf_pages`), which is the only path that can write some of the pages
    fn print_range_ok(&self) -> bool {
        !self.native && !self.page.vertical && self.code.is_none() && self.page_src.is_some()
    }

    /// The pages (0 based) the Print buttons write, from the range box; `None` is all of them.
    /// `Err` when the pages typed are not a range of this document (the status says so)
    pub(crate) fn print_pages_chosen(&mut self) -> Result<Option<Vec<usize>>, ()> {
        if self.file_field == Some(10) {
            self.commit_prop();
        }
        if !self.print_range_ok() {
            return Ok(None);
        }
        let total = self.page_offsets.len().max(1);
        match self.print_range {
            1 => Ok(Some(vec![self.preview_page()])),
            2 => match parse_pages(&self.print_pages, total) {
                Some(v) => Ok(Some(v)),
                None => {
                    self.status = ui::t!("pp_range_invalid").into();
                    Err(())
                }
            },
            _ => Ok(None),
        }
    }

    /// Writes the PDF to a temporary file and opens it with the machine's viewer
    pub(crate) fn print_system(&mut self) {
        let Ok(pages) = self.print_pages_chosen() else { return };
        let path = pyrun::private_tmp().join("aiseed-office-print.pdf");
        self.pdf_pages = pages;
        self.write_pdf(&path);
        self.pdf_pages = None;
        self.status = match ui::open_outside(&path.display().to_string()) {
            ui::Opened::Yes => ui::tf!("opening_application_system_chose", "PDF").into(),
            ui::Opened::JustNow => ui::t!("just_opened").into(),
            ui::Opened::Failed => ui::tf!("no_application_associated_file", path.display().to_string()).into(),
        };
    }

    /// Writes the PDF of the chosen pages to a temporary file and hands it to `printer`
    pub(crate) fn print_send(&mut self, printer: &str) {
        let Ok(pages) = self.print_pages_chosen() else { return };
        if self.file_field == Some(11) {
            self.commit_prop();
        }
        let copies = self.print_copies.trim().parse::<u32>().unwrap_or(1).clamp(1, 32767);
        self.pdf_pages = pages;
        let sent = paper::spool::print_with(&pyrun::private_tmp(), |tmp| {
            self.write_pdf(tmp);
            if tmp.exists() { Ok(()) } else { Err(self.status.to_string()) }
        }, Some(printer), copies, None);
        self.pdf_pages = None;
        self.status = match sent {
            Ok(note) => ui::tf!("pp_sent", printer, note).into(),
            Err(e) => ui::tf!("cant_print", e).into(),
        };
    }

    /// A press on a row of one of the lists of the Print page
    pub(crate) fn print_pick(&mut self, id: &str) {
        self.print_open = None;
        let Some((kind, key)) = id.split_once(':') else { return };
        match kind {
            "range" => {
                self.print_range = match key {
                    "current" => 1,
                    "custom" => 2,
                    _ => 0,
                };
                if self.print_range == 2 {
                    // The box for the pages takes the keys at once
                    self.prop_ed = Editor::new(&self.print_pages);
                    self.file_field = Some(10);
                }
            }
            "printer" => {
                // 0 is "Save as PDF", n is the n-th printer of the list
                self.print_printer = key.parse::<usize>().ok().and_then(|n| n.checked_sub(1))
                    .and_then(|i| self.print_printers.list.get(i).cloned());
                ui::settings::set("printer", self.print_printer.as_deref().unwrap_or(""));
            }
            "size" => self.choose_layout("pagesize", key),
            "margins" => self.choose_layout("pagemargins", key),
            "orient" => self.choose_layout("pageorient", key),
            _ => {}
        }
    }

    /// Prints the selected paragraphs ("Print selection"): the PDF of a copy of the document that
    /// holds only the paragraphs the selection touches, opened with the machine's viewer
    pub(crate) fn print_selection(&mut self) {
        self.flush_target();
        let sel = self.ed.selection();
        let text = self.ed.text().to_string();
        let end = sel.end.min(text.len());
        let first = text[..sel.start.min(end)].matches('\n').count();
        let last = text[..end].matches('\n').count();
        let mut copy = self.doc.clone();
        let mut at = 0usize;
        copy.blocks.retain(|b| match b {
            typeset::Block::Para(_) => {
                at += 1;
                at - 1 >= first && at - 1 <= last
            }
            typeset::Block::Table(_) => false,
        });
        let path = pyrun::private_tmp().join("aiseed-office-print-selection.pdf");
        let made = paper::doc_pages(&copy, None).and_then(|mut pages| {
            paper::pdfw::put_ink(&mut pages.leaves, &copy.ink, pages.paper.height_mm);
            let fonts: Vec<&[u8]> = pages.fonts.iter().map(|(_, b)| b.as_slice()).collect();
            typeset::atomic::save(&path, |f| {
                paper::pdfw::write_pages_fonts(&pages.leaves, pages.paper.width_mm, pages.paper.height_mm, &fonts, std::io::BufWriter::new(f))
            })
        });
        self.status = match made {
            Ok(()) => match ui::open_outside(&path.display().to_string()) {
                ui::Opened::Yes => ui::tf!("opening_application_system_chose", "PDF").into(),
                ui::Opened::JustNow => ui::t!("just_opened").into(),
                ui::Opened::Failed => ui::tf!("no_application_associated_file", path.display().to_string()).into(),
            },
            Err(e) => ui::tf!("cant_write_pdf", e).into(),
        };
    }

    /// The preview of one page: the picture of the page that the document view shows and the PDF
    /// prints (`page_picture`, made from the same page leaves), scaled to the box. The box is
    /// `room_w` x `room_h` px at most; the page keeps its shape inside it.
    fn print_preview(&mut self, look: &Look, page: usize, room_w: f32, room_h: f32) -> gpui::Div {
        let c = look.c;
        let (w_mm, h_mm) = self
            .pages_now()
            .and_then(|l| l.get(page).and_then(|leaf| leaf.size_mm))
            .or_else(|| self.page_papers.get(page).map(|q| (q.width_mm, q.height_mm)))
            .unwrap_or((self.pg.w_mm, self.pg.h_mm));
        let (w_mm, h_mm) = (w_mm.max(1.0), h_mm.max(1.0));
        let pxmm = (room_w / w_mm).min(room_h / h_mm);
        let mut paper = div().relative().w(px(w_mm * pxmm)).h(px(h_mm * pxmm)).bg(c.paper).border_1().border_color(c.control_border).overflow_hidden();
        // Twice the pixels the box has, so that a high resolution screen is sharp
        let w_ratio = pxmm * 2.0;
        if let Some((pic, _, _)) = self.page_picture(page, w_ratio, false) {
            paper = paper.child(gpui::img(pic).absolute().left(px(0.0)).top(px(0.0)).w(px(w_mm * pxmm)).h(px(h_mm * pxmm)));
        }
        // Only the page shown stays, as the document view does for its pages
        let now = (w_ratio * 100.0).round() as u32;
        let drop = &mut self.pic_drop;
        let fps = &mut self.pic_fp;
        let items = &mut self.pic_items;
        self.pic_cache.retain(|(k, b), v| {
            let keep = *b == now && *k == page;
            if !keep {
                drop.push(v.clone());
                fps.remove(&(*k, *b));
                items.remove(&(*k, *b));
            }
            keep
        });
        paper
    }

    /// The right side of the File page when the Print view is open
    pub(crate) fn print_pane(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let look = self.rp_look(self.dark);
        let (c, us) = (look.c, look.us);
        let pages = self.page_offsets.len().max(1);
        let page = self.preview_page();
        // The settings column of Euro-Office: 280 px wide, 12 px above and 16 px at the sides, bold
        // labels over 248 px boxes with 16 px under each. The range, the page size, the
        // orientation and the margins are lists; the size, the orientation and the margins change
        // the page setup of the section at the caret, as in Euro-Office, and the preview follows.
        // The printer is the PDF, so it is shown and not offered as a list.
        let label = |t: &str| div().text_size(px(us * 11.0)).font_weight(gpui::FontWeight::BOLD).text_color(c.text).pb(px(us * 4.0)).child(SharedString::from(t.to_string()));
        let size = match paper_name(self.pg.w_mm, self.pg.h_mm) {
            Some(n) => size_label(n, self.pg.w_mm, self.pg.h_mm),
            None => format!("{} ({} x {} {})", ui::t!("pp_custom"), cm(self.pg.w_mm), cm(self.pg.h_mm), ui::t!("rp_cm")),
        };
        let orient = if self.pg.w_mm > self.pg.h_mm { ui::t!("pp_landscape") } else { ui::t!("pp_portrait") };
        let margins_now = [self.pg.top_mm, self.pg.left_mm, self.pg.bottom_mm, self.pg.right_mm];
        let margins = margin_presets()
            .iter()
            .find(|(_, _, m)| m.iter().zip(&margins_now).all(|(a, b)| (a - b).abs() < 0.1))
            .map(|(_, l, _)| l.to_string())
            .unwrap_or_else(|| ui::t!("pp_custom").to_string());
        let range_text = match self.print_range {
            1 => ui::t!("pp_current"),
            2 => ui::t!("pp_custom_pages"),
            _ => ui::t!("pp_all"),
        };
        // The rows of each list
        let landscape = self.pg.w_mm > self.pg.h_mm;
        let items = |id: &str| -> Vec<ui::menu::Item> {
            match id {
                "pp-printer" => std::iter::once(ui::menu::Item::new("printer:0", ui::t!("pp_save_as_pdf")).checked(self.print_printer.is_none()))
                    .chain(self.print_printers.list.iter().enumerate().map(|(i, n)| {
                        ui::menu::Item::new(format!("printer:{}", i + 1), n.clone()).checked(self.print_printer.as_ref() == Some(n))
                    }))
                    .collect(),
                "pp-range" => vec![
                    ui::menu::Item::new("range:all", ui::t!("pp_all")).checked(self.print_range == 0),
                    ui::menu::Item::new("range:current", ui::t!("pp_current")).checked(self.print_range == 1),
                    ui::menu::Item::new("range:custom", ui::t!("pp_custom_pages")).checked(self.print_range == 2),
                ],
                "pp-size" => ui::papers::SIZES
                    .iter()
                    .map(|(n, w, h)| ui::menu::Item::new(format!("size:{n}"), size_label(n, *w, *h)).checked(paper_name(self.pg.w_mm, self.pg.h_mm) == Some(*n)))
                    .chain([ui::menu::Item::separator(), ui::menu::Item::new("size:advanced", ui::t!("pg_custom_size"))])
                    .collect(),
                "pp-orient" => vec![
                    ui::menu::Item::new("orient:portrait", ui::t!("pp_portrait")).checked(!landscape),
                    ui::menu::Item::new("orient:landscape", ui::t!("pp_landscape")).checked(landscape),
                ],
                _ => {
                    let row = |k: &str, l: &str, m: &[f32; 4]| {
                        ui::menu::Item::new(format!("margins:{k}"), l.to_string())
                            .shortcut(format!("{} / {} / {} / {} {}", cm(m[0]), cm(m[1]), cm(m[2]), cm(m[3]), ui::t!("rp_cm")))
                            .checked(m.iter().zip(&margins_now).all(|(a, b)| (a - b).abs() < 0.1))
                    };
                    let mut rows: Vec<ui::menu::Item> = self.last_margins.iter().map(|m| row("last", ui::t!("pg_margins_last"), m)).collect();
                    rows.extend(margin_presets().iter().map(|(k, l, m)| row(k, l, m)));
                    rows.push(ui::menu::Item::separator());
                    rows.push(ui::menu::Item::new("margins:advanced", ui::t!("pg_custom_margins")));
                    rows
                }
            }
        };
        // A box that opens a list under it
        let boxed = |this: &Writer, id: &'static str, t: String, w: f32, cx: &mut Context<Self>| {
            let mut d = div().relative().w(px(us * w)).mb(px(us * 16.0)).child(ui::controls::combo(id, t, this.print_open == Some(id), true, &c, us, cx, move |v: &mut Writer, _| {
                v.print_open = if v.print_open == Some(id) { None } else { Some(id) };
            }));
            if this.print_open == Some(id) {
                let rows = items(id);
                let list = ui::menu::menu(format!("{id}-list"), &rows, None, &c, us, cx, |v: &mut Writer, row, _, _| v.print_pick(row), |_, _, _| {});
                d = d.child(gpui::deferred(div().absolute().left(px(0.0)).top(px(us * 24.0)).child(
                    div().id(SharedString::from(format!("{id}-scroll"))).max_h(px(us * 280.0)).overflow_y_scroll().child(list),
                )).with_priority(2));
            }
            d
        };
        let btn = |id: &'static str, text: &str, primary: bool, w: Option<f32>, cx: &mut Context<Self>| {
            let d = div().id(id).h(px(us * 22.0)).px(px(us * 12.0)).flex().items_center().justify_center().rounded(px(us * 3.0)).cursor_pointer()
                .text_size(px(us * 11.0)).font_weight(gpui::FontWeight::SEMIBOLD).child(SharedString::from(text.to_string()));
            let d = if let Some(w) = w { d.w(px(us * w)) } else { d.min_w(px(us * 96.0)) };
            let d = if primary {
                d.bg(c.primary).text_color(gpui::white()).hover(move |s| s.bg(c.primary_hover))
            } else {
                d.border_1().border_color(c.control_border).text_color(c.text).hover(move |s| s.bg(c.hover))
            };
            d.on_click(cx.listener(move |t, _, _, cx| {
                if id == "pp-pdf" {
                    if let Ok(pages) = t.print_pages_chosen() {
                        t.save_pdf_pages(pages, cx);
                    }
                } else if let Some(p) = t.print_printer.clone() {
                    t.print_send(&p);
                } else {
                    t.print_system();
                }
                cx.notify()
            }))
        };
        let ranged = self.print_range_ok();
        let mut settings = div().id("pp-settings").flex_none().w(px(us * 280.0)).h_full().flex().flex_col().px(px(us * 16.0)).py(px(us * 12.0)).border_r_1().border_color(c.divider)
            .child(div().text_size(px(us * 16.0)).text_color(c.text).mt(px(us * 6.0)).mb(px(us * 20.0)).child(ui::t!("pp_title")))
            .child(label(ui::t!("pp_printer")))
            .child(boxed(self, "pp-printer", self.print_printer.clone().unwrap_or_else(|| ui::t!("pp_save_as_pdf").to_string()), 248.0, cx));
        if ranged {
            settings = settings.child(label(ui::t!("pp_range"))).child(boxed(self, "pp-range", range_text.to_string(), 248.0, cx));
            if self.print_range == 2 {
                let editing = self.file_field == Some(10);
                let mut t = if editing { self.prop_ed.text().to_string() } else { self.print_pages.clone() };
                if editing {
                    let at = self.prop_ed.cursor().min(t.len());
                    t.insert(at, '|');
                }
                settings = settings.child(
                    div().id("pp-pages").w(px(us * 248.0)).mb(px(us * 16.0)).cursor_text().child(ui::controls::field(t, editing, true, &c, us))
                        .on_click(cx.listener(|t, _, _, cx| {
                            t.prop_ed = Editor::new(&t.print_pages);
                            t.file_field = Some(10);
                            cx.notify()
                        })),
                );
            }
        }
        let copies_editing = self.file_field == Some(11);
        let mut copies_text = if copies_editing { self.prop_ed.text().to_string() } else { self.print_copies.clone() };
        if copies_editing {
            let at = self.prop_ed.cursor().min(copies_text.len());
            copies_text.insert(at, '|');
        }
        let settings = settings
            .child(div().flex().flex_row().items_center().gap(px(us * 8.0)).mb(px(us * 16.0))
                .child(div().text_size(px(us * 11.0)).font_weight(gpui::FontWeight::BOLD).text_color(c.text).child(SharedString::from(format!("{}:", ui::t!("pp_copies")))))
                .child(div().id("pp-copies").w(px(us * 64.0)).cursor_text()
                    .child(ui::controls::field(copies_text, copies_editing, true, &c, us))
                    .on_click(cx.listener(|t, _, _, cx| {
                        if t.file_field == Some(10) {
                            t.commit_prop();
                        }
                        t.prop_ed = Editor::new(&t.print_copies);
                        t.file_field = Some(11);
                        cx.notify()
                    }))))
            .child(label(ui::t!("pp_size")))
            .child(boxed(self, "pp-size", size, 248.0, cx))
            .child(label(ui::t!("pp_orient")))
            .child(boxed(self, "pp-orient", orient.to_string(), 150.0, cx))
            .child(label(ui::t!("pp_margins")))
            .child(boxed(self, "pp-margins", margins, 248.0, cx))
            // The format file of paper that the PDF uses
            .child(label(ui::t!("fmt_label")))
            .child(div().w(px(us * 248.0)).mb(px(us * 16.0)).text_size(px(us * 11.0)).text_color(c.text)
                .child(SharedString::from(self.fmt_use_line("印刷"))))
            .child(ui::controls::link("pp-system", ui::t!("pp_system"), &c).mb(px(us * 9.0)).text_size(px(us * 11.0))
                .on_click(cx.listener(|t, _, _, cx| {
                    t.print_system();
                    cx.notify()
                })))
            .child(div().flex().flex_row().gap(px(us * 8.0)).mt(px(us * 24.0))
                .child(btn("pp-print", ui::t!("pp_print"), true, Some(96.0), cx))
                .child(btn("pp-pdf", ui::t!("pp_pdf"), false, None, cx)));
        let nav = |id: &'static str, chev: ui::glyph::Glyph, enabled: bool, cx: &mut Context<Self>| {
            let d = div().id(id).w(px(us * 20.0)).h(px(us * 20.0)).flex().items_center().justify_center().rounded(px(us * 3.0))
                .opacity(if enabled { 1.0 } else { c.disabled_opacity }).child(ui::glyph::glyph(chev, us * 20.0, c.icon));
            if enabled {
                d.cursor_pointer().hover(move |s| s.bg(c.hover)).on_click(cx.listener(move |t, _, _, cx| {
                    t.print_page = if id == "pp-prev" { t.print_page.saturating_sub(1) } else { t.print_page + 1 };
                    cx.notify()
                }))
            } else {
                d
            }
        };
        // The page is as large as the room allows (the box is 29 px from the settings and the
        // top, the navigation row takes 50 px), with a 1 px grey line round it
        let room_w = (self.view_w_px - 262.0 - 280.0 - 62.0).max(100.0);
        let room_h = (self.view_h_px + 136.0 - 76.0 - 50.0 - 40.0).max(100.0);
        let shown = self.print_preview(&look, page, us * room_w, us * room_h);
        let preview = div().flex_1().min_w(px(0.0)).h_full().flex().flex_col().bg(c.toolbar)
            .child(div().flex_1().min_h(px(0.0)).flex().items_start().justify_center().pt(px(us * 20.0)).child(shown))
            .child(div().h(px(us * 50.0)).flex().flex_row().items_start().pl(px(us * 20.0)).pt(px(us * 10.0)).gap(px(us * 4.0))
                .child(nav("pp-prev", ui::glyph::Glyph::ChevronLeft, page > 0, cx))
                .child(nav("pp-next", ui::glyph::Glyph::ChevronRight, page + 1 < pages, cx))
                .child(div().h(px(us * 20.0)).flex().items_center().ml(px(us * 10.0)).text_size(px(us * 11.0)).font_weight(gpui::FontWeight::BOLD).text_color(c.text).child(ui::t!("pp_page")))
                .child(div().w(px(us * 50.0)).ml(px(us * 4.0)).child(ui::controls::field(format!("{}", page + 1), false, true, &c, us)))
                .child(div().h(px(us * 20.0)).flex().items_center().ml(px(us * 4.0)).text_size(px(us * 11.0)).font_weight(gpui::FontWeight::BOLD).text_color(c.text).child(SharedString::from(ui::tf!("pp_of", pages).to_string()))));
        div().flex_1().h_full().flex().flex_row().bg(c.toolbar).child(settings).child(preview).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use crate::*;

    /// The print preview draws the page leaves the document view and the PDF are made from:
    /// `pages_now` gives the leaves, and `page_picture` draws one of them
    #[gpui::test]
    fn the_print_preview_draws_the_pages_the_pdf_is_written_from(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../sample/報告書.docx");
            let bytes = std::fs::read(&path).expect("the sample report");
            let (doc, _) = ooxml::read(std::io::Cursor::new(bytes)).expect("reads");
            this.pg = doc.page.unwrap_or_default();
            this.set_doc(doc);
            this.native = false;
            this.adopt_font();
            this.relayout_keep();
            let leaves = this.pages_now().expect("pages");
            let src = this.page_src.as_ref().expect("page source");
            assert_eq!(leaves.len(), paper::page_leaves(src).expect("leaves").len());
            let (pic, w, h) = this.page_picture(0, 1.0, false).expect("the preview picture of page 1");
            assert!(w > 1.0 && h > 1.0);
            let _ = pic;
        });
    }

    /// JIS B5 (`w:pgSz` 10318 x 14570 twips) opens with the name "B5 (JIS)", not Euro-Office's B5
    #[test]
    fn a_docx_of_jis_b5_paper_is_named_b5_jis() {
        let mut d = Document::plain("text");
        d.sect_raw = Some(
            "<w:sectPr><w:pgSz w:w=\"10318\" w:h=\"14570\"/>\
             <w:pgMar w:top=\"1134\" w:right=\"1134\" w:bottom=\"1134\" w:left=\"1134\"/></w:sectPr>"
                .into(),
        );
        let mut buf = Vec::new();
        ooxml::write(&d, std::io::Cursor::new(&mut buf)).unwrap();
        let (back, _) = ooxml::read(std::io::Cursor::new(&buf)).unwrap();
        let pg = back.page.expect("the page is read");
        assert_eq!(super::paper_name(pg.w_mm, pg.h_mm), Some("B5 (JIS)"), "{}x{}", pg.w_mm, pg.h_mm);
        assert_eq!(super::size_label("B5 (JIS)", pg.w_mm, pg.h_mm), format!("B5 (JIS) (18.2 x 25.7 {})", ui::t!("rp_cm")));
        // Euro-Office's B5 is ISO B5, a different paper
        assert_eq!(super::paper_name(176.0, 250.0), Some("B5"));
        assert_eq!(super::paper_name(257.0, 364.0), Some("B4 (JIS)"));
    }

    /// A new document keeps the paper and margins it had before Euro-Office's lists came in
    #[test]
    fn a_new_document_is_a4_with_its_own_margins() {
        let pg = typeset::PageSetup::default();
        assert_eq!((pg.w_mm, pg.h_mm), (210.0, 297.0));
        assert_eq!((pg.top_mm, pg.left_mm, pg.bottom_mm, pg.right_mm), (20.0, 20.0, 20.0, 20.0));
    }

    /// "Custom page size" and "Custom margins" open Euro-Office's dialogs; OK applies them to the page
    /// and the margins list then offers "Last Custom"
    #[gpui::test]
    fn the_custom_size_and_margin_dialogs_apply_to_the_page(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            assert!(this.list_items("pagesize").last().is_some_and(|(k, _)| k == "advanced"));
            assert!(this.list_items("pagemargins").iter().all(|(k, _)| k != "last"));
            // The size: a preset fills width and height; a typed width makes it "Custom"
            this.choose_list("pagesize", "advanced", cx);
            assert_eq!(this.dlg.as_ref().map(|d| d.kind), Some(crate::dialogs::DlgKind::PageSize));
            assert_eq!(this.dlg_item("d-ppre"), 2, "A4 is the 3rd preset");
            this.dlg_pick("d-ppre", 5);
            assert_eq!((this.dn("d-pw"), this.dn("d-ph")), (18.2, 25.7), "B5 (JIS)");
            this.dlg_set("d-pw", 15.0);
            assert_eq!(this.dlg_item("d-ppre"), 255, "a typed width is Custom");
            this.dlg_ok();
            assert_eq!((this.pg.w_mm, this.pg.h_mm), (150.0, 257.0));
            // The margins: a turned page turns the margins; OK applies and keeps them as "Last Custom"
            this.choose_list("pagemargins", "advanced", cx);
            this.dlg_set("d-gt", 3.0);
            this.dlg_set("d-gl", 2.5);
            this.dlg_ok();
            assert_eq!((this.pg.top_mm, this.pg.left_mm), (30.0, 25.0));
            assert_eq!(this.last_margins, Some([30.0, 25.0, 20.0, 20.0]));
            assert!(this.list_items("pagemargins").first().is_some_and(|(k, _)| k == "last"));
            this.choose_list("pagemargins", "wide", cx);
            this.choose_list("pagemargins", "last", cx);
            assert_eq!((this.pg.top_mm, this.pg.left_mm, this.pg.bottom_mm, this.pg.right_mm), (30.0, 25.0, 20.0, 20.0));
            // Margins that do not fit the page cannot be confirmed
            this.choose_list("pagemargins", "advanced", cx);
            this.dlg_set("d-gl", 10.0);
            this.dlg_set("d-gr", 10.0);
            assert!(this.margins_error().is_some() && !this.dlg_can_ok(), "20 cm of margins on a 15 cm page");
            this.dlg_close();
        });
    }

    /// Handwritten strokes are on the leaves the page pictures (document view, print preview)
    /// and the PDF are made from, and a new stroke makes the pages again
    #[gpui::test]
    fn handwritten_strokes_are_in_the_pages_of_the_preview(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            this.native = false;
            this.relayout_keep();
            this.run_cmd("pen", cx);
            let before: usize = this.pages_now().expect("pages").iter().map(|l| l.rules_top.len()).sum();
            this.ink_begin(10.0, 10.0);
            this.ink_move(20.0, 20.0);
            this.ink_move(30.0, 15.0);
            this.ink_end();
            let after: usize = this.pages_now().expect("pages").iter().map(|l| l.rules_top.len()).sum();
            assert_eq!(after, before + 2, "two segments of the stroke");
        });
    }

    /// A shape chosen in the gallery waits for the page: a drag draws it from corner to corner, a click
    /// puts it in the default size, Esc cancels
    #[gpui::test]
    fn a_shape_is_drawn_by_dragging_on_the_page(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            this.shape_draw_start("rect", "Rectangle");
            assert!(this.doc.shapes.is_empty(), "nothing is put before the drag");
            this.shape_draw_press(30.0, 40.0);
            this.shape_draw_move(70.0, 65.0);
            this.shape_draw_release();
            assert!(this.shape_draw.is_none());
            let s = &this.doc.shapes[0];
            assert_eq!((s.x_mm, s.y_mm, s.w_mm, s.h_mm), (30.0, 40.0, 40.0, 25.0));
            assert_eq!(this.shape_sel, Some(0));
            // Dragging up and to the left draws the same kind of box
            this.shape_draw_start("ellipse", "Oval");
            this.shape_draw_press(100.0, 100.0);
            this.shape_draw_move(80.0, 90.0);
            this.shape_draw_release();
            let s = &this.doc.shapes[1];
            assert_eq!((s.x_mm, s.y_mm, s.w_mm, s.h_mm), (80.0, 90.0, 20.0, 10.0));
            // A click is Euro-Office's default size (25.4 mm square for most shapes)
            this.shape_draw_start("rect", "Rectangle");
            this.shape_draw_press(50.0, 50.0);
            this.shape_draw_release();
            let s = &this.doc.shapes[2];
            assert_eq!((s.w_mm, s.h_mm), (25.4, 25.4));
            // Esc drops the waiting shape
            this.shape_draw_start("rect", "Rectangle");
            this.cancel_now(cx);
            assert!(this.shape_draw.is_none() && this.doc.shapes.len() == 3);
        });
    }

    #[test]
    fn the_typed_pages_are_read_as_a_range() {
        assert_eq!(super::parse_pages("1-3, 5", 6), Some(vec![0, 1, 2, 4]));
        assert_eq!(super::parse_pages("2", 2), Some(vec![1]));
        assert_eq!(super::parse_pages("0-1", 6), None);
        assert_eq!(super::parse_pages("3-2", 6), None);
        assert_eq!(super::parse_pages("7", 6), None);
        assert_eq!(super::parse_pages("a", 6), None);
        assert_eq!(super::parse_pages("", 6), None);
    }

    /// The page range goes through the one PDF writer: only the pages chosen are written
    #[gpui::test]
    fn the_pdf_is_written_with_the_pages_of_the_print_range(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            // Three paragraphs, each on a page of its own
            this.ed = Editor::new("one\ntwo\nthree");
            this.relayout();
            for at in [4usize, 8] {
                this.ed.move_to(at, false);
                this.insert_break("page");
            }
            this.native = false;
            this.relayout_keep();
            assert!(this.page_src.is_some(), "the layout keeps its page source");
            let pages = |t: &mut Writer, keep: Option<Vec<usize>>| -> usize {
                let p = pyrun::private_tmp().join(format!("aiseed-office-range-{}.pdf", keep.as_ref().map_or(99, |k| k.len())));
                t.pdf_pages = keep;
                t.write_pdf_pages(&p).expect("this path applies").expect("written");
                t.pdf_pages = None;
                let b = std::fs::read(&p).unwrap();
                let _ = std::fs::remove_file(&p);
                // "/Type /Page" not followed by "s" (that is the page tree)
                let t = String::from_utf8_lossy(&b).to_string();
                t.match_indices("/Type /Page").filter(|(i, m)| t.as_bytes().get(i + m.len()) != Some(&b's')).count()
            };
            let all = pages(this, None);
            assert!(all >= 3, "the sample has several pages ({all})");
            assert_eq!(pages(this, Some(vec![1])), 1);
            assert_eq!(pages(this, Some(vec![0, 2])), 2);
        });
    }

    /// A tool, not a check: writes the PDF of the document named by `PDF_IN` to `PDF_OUT` through
    /// the same path as File > Print, to look at it beside the preview
    #[gpui::test]
    #[ignore]
    fn write_the_print_pdf_of_a_file(cx: &mut gpui::TestAppContext) {
        let (Ok(i), Ok(o)) = (std::env::var("PDF_IN"), std::env::var("PDF_OUT")) else { return };
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            let (doc, _) = ooxml::read(std::fs::File::open(&i).unwrap()).expect("reads");
            this.pg = doc.page.unwrap_or_default();
            this.set_doc(doc);
            this.native = false;
            this.adopt_font();
            this.relayout_keep();
            this.write_pdf_pages(std::path::Path::new(&o)).expect("this path applies").expect("written");
        });
    }
}

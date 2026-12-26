//! Euro-Office's print windows: the page setup with its preview (PrintSettings.js: orientation,
//! page size, scaling, margins in the Page Margins window's four fields, gridlines and headings,
//! and what the first page shows) and the header and footer window (HeaderFooterDialog.js: the
//! left, centre and right text of each, with the fields the engine writes: page number, number
//! of pages, date, time, file name and sheet name).

use crate::form::{header, with_caret, Form, FormData};
use crate::util::paper_mm;
use crate::*;
use gpui::{div, px, AnyElement, Context, SharedString};
use ui::theme::Chrome;

// ---- page setup ----

const P_ORIENT: usize = 0;
const P_SIZE: usize = 1;
const P_SCALING: usize = 2;
const P_SCALE: usize = 3;
const P_TOP: usize = 4;
const P_LEFT: usize = 5;
const P_BOTTOM: usize = 6;
const P_RIGHT: usize = 7;
// 8 is the check box of the gridlines
const P_HEAD: usize = 9;

pub(crate) struct PageSetup {
    pub(crate) landscape: bool,
    pub(crate) paper: u32,
    /// 0 normal (the scale field), 1 fit the sheet on one page, 2 all columns on one page,
    /// 3 all rows on one page
    pub(crate) scaling: usize,
    pub(crate) gridlines: bool,
    pub(crate) headings: bool,
    /// Which list is open: 0 none, 1 orientation, 2 page size, 3 scaling
    pub(crate) menu: u8,
}

impl PageSetup {
    pub(crate) fn editor_of(&self, slot: usize) -> usize {
        match slot {
            P_SCALE => 0,
            P_TOP => 1,
            P_LEFT => 2,
            P_BOTTOM => 3,
            P_RIGHT => 4,
            _ => 5,
        }
    }

    pub(crate) fn next_slot(&self, now: usize, back: bool) -> usize {
        let s: Vec<usize> = (0..=P_HEAD).filter(|x| *x != P_SCALE || self.scaling == 0).collect();
        let i = s.iter().position(|x| *x == now).unwrap_or(0);
        s[if back { (i + s.len() - 1) % s.len() } else { (i + 1) % s.len() }]
    }

    pub(crate) fn step(&mut self, slot: usize, down: bool) {
        match slot {
            P_ORIENT => self.landscape = down,
            P_SIZE => {
                let rows = crate::util::paper_rows();
                let i = rows.iter().position(|(c, _)| *c == self.paper).unwrap_or(2);
                self.paper = rows[if down { (i + 1).min(rows.len() - 1) } else { i.saturating_sub(1) }].0;
            }
            P_SCALING => self.scaling = if down { (self.scaling + 1).min(3) } else { self.scaling.saturating_sub(1) },
            _ => {}
        }
    }

    fn scaling_label(i: usize) -> &'static str {
        match i {
            0 => ui::t!("ps_normal"),
            1 => ui::t!("ps_fit_sheet"),
            2 => ui::t!("ps_fit_cols"),
            _ => ui::t!("ps_fit_rows"),
        }
    }
}

fn cm(mm: f32) -> String {
    let s = format!("{:.2}", mm / 10.0);
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

impl Calc {
    pub(crate) fn open_page_setup(&mut self) {
        self.commit();
        let sh = self.sheet();
        let (l, r, t, b) = sh.margins_mm.unwrap_or((20.0, 20.0, 20.0, 20.0));
        let (fw, fh) = (sh.fit_to_w, sh.fit_to_h);
        let scaling = match (fw, fh, sh.print_scale) {
            (Some(1), Some(1), _) => 1,
            (Some(1), _, _) => 2,
            (_, Some(1), _) => 3,
            _ => 0,
        };
        let d = PageSetup {
            landscape: sh.landscape,
            paper: sh.paper_size.unwrap_or(9),
            scaling,
            gridlines: sh.print_gridlines,
            headings: sh.print_headings,
            menu: 0,
        };
        let scale = sh.print_scale.unwrap_or(100).to_string();
        self.close_menus();
        self.form = Some(Form {
            eds: vec![Editor::new(&scale), Editor::new(&cm(t)), Editor::new(&cm(l)), Editor::new(&cm(b)), Editor::new(&cm(r)), Editor::new("")],
            focus: P_ORIENT,
            data: FormData::PageSetup(d),
        });
    }

    pub(crate) fn page_setup_ok(&mut self, d: PageSetup, eds: Vec<Editor>) {
        let num = |i: usize| eds[i].text().trim().replace(',', ".").parse::<f32>().ok();
        let mm = |i: usize, old: f32| num(i).map(|v| (v * 10.0).clamp(0.0, 200.0)).unwrap_or(old);
        self.checkpoint();
        let sh = self.sheet_mut();
        let (l0, r0, t0, b0) = sh.margins_mm.unwrap_or((20.0, 20.0, 20.0, 20.0));
        let m = (mm(2, l0), mm(4, r0), mm(1, t0), mm(3, b0));
        sh.margins_mm = (m != (20.0, 20.0, 20.0, 20.0)).then_some(m);
        sh.landscape = d.landscape;
        sh.paper_size = (d.paper != 9).then_some(d.paper);
        sh.print_gridlines = d.gridlines;
        sh.print_headings = d.headings;
        match d.scaling {
            0 => {
                let s = num(0).map(|v| v.round().clamp(10.0, 400.0) as u32);
                sh.print_scale = s.filter(|s| *s != 100);
                sh.fit_to_w = None;
                sh.fit_to_h = None;
            }
            1 => {
                sh.print_scale = None;
                sh.fit_to_w = Some(1);
                sh.fit_to_h = Some(1);
            }
            2 => {
                sh.print_scale = None;
                sh.fit_to_w = Some(1);
                sh.fit_to_h = Some(0);
            }
            _ => {
                sh.print_scale = None;
                sh.fit_to_w = Some(0);
                sh.fit_to_h = Some(1);
            }
        }
        self.dirty = true;
        self.status = ui::t!("ps_saved").into();
    }

    pub(crate) fn page_setup_view(&self, d: &PageSetup, f: &Form, ch: &Chrome, us: f32, cx: &mut Context<Self>) -> AnyElement {
        let ch = *ch;
        let focus = f.focus;
        let combo = |id: &'static str, text: SharedString, slot: usize, which: u8, cx: &mut Context<Self>| {
            ui::controls::combo(id, text, focus == slot, true, &ch, us, cx, move |this, _| {
                if let Some(Form { data: FormData::PageSetup(d), focus, .. }) = this.form.as_mut() {
                    *focus = slot;
                    d.menu = if d.menu == which { 0 } else { which };
                }
            })
        };
        let field = |id: &'static str, slot: usize, ed: usize, cx: &mut Context<Self>| {
            div().id(id).w(px(us * 64.0)).flex_none()
                .child(ui::controls::field(with_caret(&f.eds[ed], focus == slot), focus == slot, true, &ch, us))
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    if let Some(Form { data: FormData::PageSetup(d), focus, .. }) = this.form.as_mut() {
                        *focus = slot;
                        d.menu = 0;
                    }
                    cx.notify();
                }))
        };
        let labelled = |text: &'static str, w: f32, el: gpui::Div| {
            div().flex().flex_col().w(px(us * w)).child(header(&ch, us, text)).child(el)
        };
        let orient: SharedString = if d.landscape { ui::t!("landscape_2") } else { ui::t!("portrait") }.into();
        let size: SharedString = crate::util::paper_label(d.paper).into();
        let scaling: SharedString = PageSetup::scaling_label(d.scaling).into();
        let mut left = div().w(px(us * 250.0)).flex_none().flex().flex_col().gap(px(us * 8.0))
            .child(labelled(ui::t!("ps_orientation"), 250.0, div().child(combo("ps-orient", orient, P_ORIENT, 1, cx))))
            .child(labelled(ui::t!("ps_size"), 250.0, div().child(combo("ps-size", size, P_SIZE, 2, cx))))
            .child(labelled(ui::t!("ps_scaling"), 250.0, div().child(combo("ps-scaling", scaling, P_SCALING, 3, cx))));
        if d.scaling == 0 {
            left = left.child(labelled(ui::t!("ps_scale"), 250.0, div().child(field("ps-scale", P_SCALE, 0, cx))));
        }
        left = left.child(header(&ch, us, ui::t!("ps_margins_cm")))
            .child(div().flex().flex_row().gap(px(us * 8.0))
                .child(labelled(ui::t!("ps_top"), 56.0, div().child(field("ps-top", P_TOP, 1, cx))))
                .child(labelled(ui::t!("ps_left"), 56.0, div().child(field("ps-left", P_LEFT, 2, cx))))
                .child(labelled(ui::t!("ps_bottom"), 56.0, div().child(field("ps-bottom", P_BOTTOM, 3, cx))))
                .child(labelled(ui::t!("ps_right"), 56.0, div().child(field("ps-right", P_RIGHT, 4, cx)))))
            .child(ui::ribbonw::check_box("ps-grid", ui::t!("ps_gridlines"), d.gridlines, false, &ch, us, cx, |this, on, _| {
                if let Some(Form { data: FormData::PageSetup(d), .. }) = this.form.as_mut() {
                    d.gridlines = on;
                }
            }))
            .child(ui::ribbonw::check_box("ps-heads", ui::t!("ps_headings"), d.headings, false, &ch, us, cx, |this, on, _| {
                if let Some(Form { data: FormData::PageSetup(d), .. }) = this.form.as_mut() {
                    d.headings = on;
                }
            }))
            .child(crate::dlg::plain(&ch, us, "ps-hf", ui::t!("ps_header_footer")).on_mouse_down(gpui::MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    // The setup is kept: the header and footer window comes back to it
                    let Some(f) = this.form.take() else { return };
                    this.open_header_footer(Some(Box::new(f)));
                    cx.notify();
                })));
        // The preview: the first page with its margins, the header and footer, and the cells
        let (pw, ph) = paper_mm(d.paper).map(|p| (p.0, p.1)).unwrap_or((210.0, 297.0));
        let (pw, ph) = if d.landscape { (ph, pw) } else { (pw, ph) };
        let box_h = 300.0f32;
        let k = (box_h / ph).min(210.0 / pw);
        let num = |i: usize, old: f32| f.eds[i].text().trim().replace(',', ".").parse::<f32>().map(|v| v * 10.0).unwrap_or(old);
        let (mt, ml, mb, mr) = (num(1, 20.0), num(2, 20.0), num(3, 20.0), num(4, 20.0));
        let scale = match d.scaling {
            0 => f.eds[0].text().trim().parse::<f32>().unwrap_or(100.0).clamp(10.0, 400.0) / 100.0,
            _ => 1.0,
        };
        let mut page = div().relative().w(px(us * pw * k)).h(px(us * ph * k)).bg(gpui::white()).border_1().border_color(ch.control_border)
            .overflow_hidden().shadow_sm();
        // The cells that fit, in the order of the sheet, from A1
        let (rows, cols) = self.sheet().extent();
        let mm = |px_: f32| px_ / PX_PER_MM / self.zoom;
        let (area_w, area_h) = ((pw - ml - mr) / scale, (ph - mt - mb) / scale);
        let mut y = 0.0f32;
        'rows: for r in 0..rows.min(200) {
            let rh = mm(self.row_px(r));
            if y + rh > area_h {
                break;
            }
            let mut x = 0.0f32;
            for c in 0..cols.min(60) {
                let cw = mm(self.col_px(c));
                if x + cw > area_w {
                    break;
                }
                let t = self.shown_cell(Pos::new(r, c)).map(|c| c.value.display()).unwrap_or_default();
                if d.gridlines || !t.is_empty() {
                    let mut cell = div().absolute()
                        .left(px(us * (ml + x * scale) * k)).top(px(us * (mt + y * scale) * k))
                        .w(px(us * cw * scale * k)).h(px(us * rh * scale * k))
                        .overflow_hidden().text_size(px(us * 3.4 * scale * k)).text_color(gpui::rgb(0x222222))
                        .when(d.gridlines, |c| c.border_1().border_color(gpui::rgb(0xBBBBBB)));
                    if !t.is_empty() {
                        cell = cell.child(SharedString::from(t));
                    }
                    page = page.child(cell);
                }
                x += cw;
            }
            y += rh;
            if y > area_h {
                break 'rows;
            }
        }
        // The margins as a thin line
        page = page.child(div().absolute().left(px(us * ml * k)).top(px(us * mt * k))
            .w(px(us * (pw - ml - mr) * k)).h(px(us * (ph - mt - mb) * k)).border_1().border_color(gpui::rgb(0xD8DEE9)));
        for (text, top) in [(self.sheet().header.clone(), 6.0), (self.sheet().footer.clone(), ph - 12.0)] {
            if let Some(raw) = text {
                let (l, c, r) = book::hf_split(&raw);
                page = page.child(div().absolute().left(px(us * ml * k)).top(px(us * top * k)).w(px(us * (pw - ml - mr) * k))
                    .flex().flex_row().justify_between().text_size(px(us * 3.0 * k)).text_color(gpui::rgb(0x666666))
                    .child(SharedString::from(l)).child(SharedString::from(c)).child(SharedString::from(r)));
            }
        }
        let right = div().flex_1().flex().flex_col().items_center().gap(px(us * 6.0))
            .child(header(&ch, us, ui::t!("ps_preview")))
            .child(div().p(px(us * 8.0)).bg(ch.hover).rounded(px(4.0)).child(page));

        let body = div().p(px(us * 16.0)).min_h(px(us * 350.0)).flex().flex_row().gap(px(us * 16.0)).child(left).child(right);
        let look = ui::picklist::Look {
            bg: ch.toolbar, border: ch.border, fg: ch.text, dim: ch.text2, ghost: ch.text3,
            hover: ch.hover, accent: ch.accent, scale: us,
        };
        let overlay: Option<AnyElement> = (d.menu != 0).then(|| {
            let kind = d.menu;
            let (items, sel, at): (Vec<(String, String)>, usize, f32) = match kind {
                1 => (vec![("0".into(), ui::t!("portrait").to_string()), ("1".into(), ui::t!("landscape_2").to_string())], d.landscape as usize, crate::dlg::HEAD + 16.0 + 16.0 + 22.0),
                2 => (crate::util::paper_rows().into_iter().map(|(c, t)| (c.to_string(), t)).collect(),
                    crate::util::paper_rows().iter().position(|(c, _)| *c == d.paper).unwrap_or(2), crate::dlg::HEAD + 16.0 + 38.0 + 8.0 + 16.0 + 22.0),
                _ => ((0..4).map(|i| (i.to_string(), PageSetup::scaling_label(i).to_string())).collect(), d.scaling, crate::dlg::HEAD + 16.0 + 38.0 * 2.0 + 16.0 + 16.0 + 22.0),
            };
            ui::picklist::panel(&look,
                Some(&ui::picklist::Place { x: us * 17.0, at: us * at, up: false, max_h: 200.0 * us,
                    width: ui::picklist::Width::Fixed(us * 250.0), grid: None }),
                None, None, &items, sel, |_| ui::picklist::Deco::default(), cx,
                move |this: &mut Calc, key, _| {
                    if let Some(Form { data: FormData::PageSetup(d), .. }) = this.form.as_mut() {
                        let v: u32 = key.parse().unwrap_or(0);
                        match kind {
                            1 => d.landscape = v == 1,
                            2 => d.paper = v,
                            _ => d.scaling = v as usize,
                        }
                        d.menu = 0;
                    }
                }).into_any_element()
        });
        crate::form::dialog(&ch, us, 540.0, ui::t!("ps_title"), cx, body, overlay)
    }
}

// ---- header and footer ----

pub(crate) struct HeaderFooter {
    /// The page setup this window came from
    pub(crate) parent: Option<Box<Form>>,
}

impl HeaderFooter {
    pub(crate) fn editor_of(&self, slot: usize) -> usize {
        slot.min(5)
    }

    pub(crate) fn next_slot(&self, now: usize, back: bool) -> usize {
        if back { (now + 5) % 6 } else { (now + 1) % 6 }
    }
}

/// The fields a header or footer can hold and the codes they are written as.
const FIELDS: [(&str, &str); 6] = [("&P", "hf_page"), ("&N", "hf_pages"), ("&D", "hf_date"), ("&T", "hf_time"), ("&F", "hf_file"), ("&A", "hf_sheet")];

impl Calc {
    pub(crate) fn open_header_footer(&mut self, parent: Option<Box<Form>>) {
        self.commit();
        let sh = self.sheet();
        let (hl, hc, hr) = book::hf_split(sh.header.as_deref().unwrap_or(""));
        let (fl, fc, fr) = book::hf_split(sh.footer.as_deref().unwrap_or(""));
        self.close_menus();
        self.form = Some(Form {
            eds: vec![Editor::new(&hl), Editor::new(&hc), Editor::new(&hr), Editor::new(&fl), Editor::new(&fc), Editor::new(&fr)],
            focus: 1,
            data: FormData::HeaderFooter(HeaderFooter { parent }),
        });
    }

    pub(crate) fn header_footer_ok(&mut self, mut d: HeaderFooter, eds: Vec<Editor>) {
        let t = |i: usize| eds[i].text().to_string();
        let (h, f) = (book::hf_join(&t(0), &t(1), &t(2)), book::hf_join(&t(3), &t(4), &t(5)));
        self.checkpoint();
        let sh = self.sheet_mut();
        sh.header = (!h.is_empty()).then_some(h);
        sh.footer = (!f.is_empty()).then_some(f);
        self.dirty = true;
        self.status = ui::t!("hf_saved").into();
        self.back_to_setup(d.parent.take());
    }

    /// Back to the page setup that opened the window (its fields are as they were).
    pub(crate) fn back_to_setup(&mut self, parent: Option<Box<Form>>) {
        if let Some(p) = parent {
            self.form = Some(*p);
        }
    }

    pub(crate) fn header_footer_view(&self, f: &Form, ch: &Chrome, us: f32, cx: &mut Context<Self>) -> AnyElement {
        let ch = *ch;
        let focus = f.focus;
        let field = |id: &'static str, slot: usize, cx: &mut Context<Self>| {
            div().id(id).flex_1().min_w(px(0.0))
                .child(ui::controls::field(with_caret(&f.eds[slot], focus == slot), focus == slot, true, &ch, us))
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    if let Some(f) = this.form.as_mut() {
                        f.focus = slot;
                    }
                    cx.notify();
                }))
        };
        let row = |title: &'static str, base: usize, cx: &mut Context<Self>| {
            div().flex().flex_col().gap(px(us * 4.0))
                .child(header(&ch, us, title))
                .child(div().flex().flex_row().gap(px(us * 8.0))
                    .child(field(["hf-hl", "hf-fl"][base / 3], base, cx))
                    .child(field(["hf-hc", "hf-fc"][base / 3], base + 1, cx))
                    .child(field(["hf-hr", "hf-fr"][base / 3], base + 2, cx)))
        };
        let mut insert = div().flex().flex_row().gap(px(us * 6.0)).flex_wrap();
        for (i, (code, key)) in FIELDS.iter().enumerate() {
            let label: &'static str = match *key {
                "hf_page" => ui::t!("hf_page"),
                "hf_pages" => ui::t!("hf_pages"),
                "hf_date" => ui::t!("hf_date"),
                "hf_time" => ui::t!("hf_time"),
                "hf_file" => ui::t!("hf_file"),
                _ => ui::t!("hf_sheet"),
            };
            let code = *code;
            insert = insert.child(crate::dlg::plain(&ch, us, ["hf-i0", "hf-i1", "hf-i2", "hf-i3", "hf-i4", "hf-i5"][i], label).min_w(px(us * 60.0))
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    if let Some(e) = this.form_editor() {
                        e.insert(code);
                    }
                    cx.notify();
                })));
        }
        let body = div().p(px(us * 16.0)).min_h(px(us * 230.0)).flex().flex_col().gap(px(us * 10.0))
            .child(row(ui::t!("hf_header"), 0, cx))
            .child(row(ui::t!("hf_footer"), 3, cx))
            .child(header(&ch, us, ui::t!("hf_insert")))
            .child(insert);
        crate::form::dialog(&ch, us, 560.0, ui::t!("hf_title"), cx, body, None)
    }
}

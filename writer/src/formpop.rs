//! The look and the pop-ups of a form field as Euro-Office has them: the field with the caret has a
//! grey frame and a tab with its title above it; a combo box, a drop-down list and a date have an
//! arrow button at the right end that opens the list of the choices or a calendar; Tab and
//! Shift+Tab go from field to field while the document is protected to filling in forms
//! (ECMA-376 17.5.2 for the controls, 17.15.1.29 `w:documentProtection` for that mode).

use crate::formdate as fd;
use crate::*;
use std::ops::Range;
use ui::theme::Chrome;

/// What a field of choices or a date has open
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum FormPop {
    /// The `w:listItem` entries (display text) of a combo box or a drop-down list
    List { range: Range<usize>, items: Vec<String>, sel: Option<usize> },
    /// The calendar of a date: the month on show, the day the keys stand on, the language of the field
    Date { range: Range<usize>, shown: (i32, u32), cur: (i32, u32, u32), lid: String },
}

/// The keys a pop-up takes
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum FormKey {
    Up,
    Down,
    Left,
    Right,
    Enter,
}

/// One box of the frame of a field: a line, or the part of it that lies in the line (px from the
/// roll's origin)
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FormBox {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// The value of the attribute `name` in the first `tag` of the properties
fn attr(pr: &str, tag: &str, name: &str) -> Option<String> {
    let mut from = 0;
    while let Some(i) = pr[from..].find(tag).map(|i| i + from) {
        let after = pr[i + tag.len()..].chars().next();
        // `<w:date` must not match `<w:dateFormat`
        if after.is_some_and(|c| c == ' ' || c == '>' || c == '/') {
            let end = pr[i..].find('>').map_or(pr.len(), |e| i + e);
            let seg = &pr[i..end];
            let k = seg.find(&format!("{name}=\""))? + name.len() + 2;
            let v = &seg[k..k + seg[k..].find('"')?];
            return Some(
                v.replace("&quot;", "\"").replace("&apos;", "'").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&"),
            );
        }
        from = i + tag.len();
    }
    None
}

/// The properties with `w:fullDate` of `w:date` set
fn with_full_date(pr: &str, value: &str) -> String {
    let mut from = 0;
    while let Some(i) = pr[from..].find("<w:date").map(|i| i + from) {
        let after = pr[i + 7..].chars().next();
        if after.is_some_and(|c| c == ' ' || c == '>' || c == '/') {
            let end = pr[i..].find('>').map_or(pr.len(), |e| i + e);
            let seg = &pr[i..end];
            return if let Some(k) = seg.find("w:fullDate=\"") {
                let v0 = i + k + 12;
                let v1 = v0 + pr[v0..].find('"').unwrap_or(0);
                format!("{}{}{}", &pr[..v0], value, &pr[v1..])
            } else {
                format!("{} w:fullDate=\"{}\"{}", &pr[..i + 7], value, &pr[i + 7..])
            };
        }
        from = i + 7;
    }
    pr.to_string()
}

/// The date format and the language of a date field (what the file says, else the format the
/// "date" button of the program writes)
fn date_format_of(pr: Option<&str>) -> (String, String) {
    let fmt = pr
        .and_then(|p| attr(p, "<w:dateFormat", "w:val"))
        .unwrap_or_else(|| "yyyy\"年\"M\"月\"d\"日\"".to_string());
    let lid = pr.and_then(|p| attr(p, "<w:lid", "w:val")).unwrap_or_else(|| "ja-JP".to_string());
    (fmt, lid)
}

const FRAME: u32 = 0xA6A6A6;
const TAB_BG: u32 = 0xF1F1F1;

impl Writer {
    /// Whether the keys and the pointer may change the field now
    pub(crate) fn form_can_edit(&self) -> bool {
        !self.view_only && !matches!(self.prot_mode(), Some("readOnly") | Some("comments")) && self.keys_go_to_body()
    }

    /// The content control that has the caret (or holds the whole selection) in the body, with its
    /// range in the text
    pub(crate) fn active_form(&self) -> Option<(Range<usize>, typeset::Sdt)> {
        if self.target != Target::Body || self.hf_edit.is_some() || self.wm_edit || self.cmt_edit {
            return None;
        }
        let sel = self.ed.selection();
        let len = self.doc.body_text().len();
        if sel.end > len {
            return None;
        }
        let range = self.doc.sdt_range_at(sel.end)?;
        if sel.start < range.start || sel.end > range.end || range.is_empty() {
            return None;
        }
        let sd = self.doc.char_format_at(range.clone()).sdt.as_deref().cloned()?;
        Some((range, sd))
    }

    /// The boxes the text of a field takes on the screen, one for each line it is on
    pub(crate) fn form_boxes(&self, range: &Range<usize>, pics: bool) -> Vec<FormBox> {
        let mut out = Vec::new();
        if self.page.vertical {
            return out;
        }
        let pxmm = self.page_box().pxmm;
        for line in &self.page.lines {
            if !line.from_body || line.cells.is_empty() {
                continue;
            }
            let body = line.body_cells();
            let base = body.iter().map(|c| c.off).min().unwrap_or(0);
            let mut cur: Option<(f32, f32, f32)> = None;
            for c in body {
                let b = line.byte0 + c.off - base;
                if b >= range.start && b < range.end {
                    let e = cur.get_or_insert((c.x_mm, c.x_mm, c.size_pt));
                    e.1 = c.x_mm + c.w_mm;
                }
            }
            if let Some((x0, x1, pt)) = cur {
                let spt = pt * 96.0 / 72.0 * self.zoom;
                out.push(FormBox {
                    x: (self.left_at(line.y_mm) + x0) * pxmm,
                    // The same box as the selection of the letters (`view.rs`)
                    y: (line.y_mm + line.dip_mm) * pxmm - spt * 0.88
                        + spt * if pics { crate::view::SEL_DROP_PIC } else { crate::view::SEL_DROP },
                    w: (x1 - x0) * pxmm,
                    h: spt * 1.2,
                });
            }
        }
        out
    }

    /// The arrow button (or the Tab of Euro-Office's frame) was pressed: opens the list of the
    /// choices or the calendar of the field with the caret, or closes what is open
    pub(crate) fn form_toggle_pop(&mut self) {
        if self.form_pop.take().is_some() {
            return;
        }
        let Some((range, sd)) = self.active_form() else { return };
        if !self.form_can_edit() {
            return;
        }
        use typeset::SdtKind as K;
        match sd.kind {
            K::Combo | K::Dropdown => {
                if sd.items.is_empty() {
                    return;
                }
                let now = self.ed.text().get(range.clone()).unwrap_or("").to_string();
                let sel = sd.items.iter().position(|i| *i == now);
                self.form_pop = Some(FormPop::List { range, items: sd.items.clone(), sel });
            }
            K::Date => {
                let raw = self.doc.char_format_at(range.clone()).sdt_raw.clone();
                let pr = raw.as_ref().map(|r| r.pr.as_str());
                let (_, lid) = date_format_of(pr);
                let cur = pr
                    .and_then(|p| attr(p, "<w:date", "w:fullDate"))
                    .and_then(|v| fd::parse_date(&v))
                    .unwrap_or_else(fd::today);
                self.form_pop = Some(FormPop::Date { range, shown: (cur.0, cur.1), cur, lid });
            }
            _ => {}
        }
    }

    /// Typing in a drop-down list opens its list (the letter itself is not taken)
    pub(crate) fn form_open_for_typing(&mut self) {
        if self.form_pop.is_none() {
            self.form_toggle_pop();
        }
    }

    /// Puts `text` in the place of the text of a field, keeping how the field looks; what showed the
    /// hint stops showing it. One step of Undo. Returns the new range
    fn form_replace(&mut self, range: Range<usize>, text: &str, full_date: Option<String>) -> Option<Range<usize>> {
        if !self.form_can_edit() {
            return None;
        }
        let first = self.ed.text().get(range.start..)?.chars().next().map_or(0, char::len_utf8);
        let mut fmt = self.doc.char_format_at(range.start..range.start + first);
        if let Some(raw) = &fmt.sdt_raw {
            let mut n = (**raw).clone();
            n.pr = formfield::without_placeholder(&n.pr);
            if let Some(v) = &full_date {
                n.pr = with_full_date(&n.pr, v);
            }
            fmt.sdt_raw = Some(std::sync::Arc::new(n));
        }
        if fmt.style_id.as_deref() == Some("PlaceholderText") {
            fmt.style_id = None;
        }
        if matches!(fmt.color.as_deref(), Some("808080") | Some("A6A6A6") | Some("7F7F7F")) {
            fmt.color = None;
            fmt.explicit.color = false;
        }
        self.checkpoint(false);
        self.ed.move_to(range.start, false);
        self.ed.move_to(range.end, true);
        self.ed.insert(text);
        self.doc.set_body_text_at(self.ed.text(), self.ed.last_splice());
        let end = range.start + text.len();
        self.doc.apply_char_format(range.start..end, move |f| *f = fmt.clone());
        self.ed.move_to(end, false);
        self.edited_by_button();
        Some(range.start..end)
    }

    /// The choice `i` of the open list
    pub(crate) fn form_choose(&mut self, i: usize) {
        let Some(FormPop::List { range, items, .. }) = self.form_pop.take() else { return };
        let Some(text) = items.get(i).cloned() else { return };
        if self.form_replace(range, &text, None).is_some() {
            self.status = ui::tf!("selected", text).into();
        }
    }

    /// The day `(y, m, d)` of the open calendar: the text in the date format of the field, and the
    /// value in `w:fullDate`
    pub(crate) fn form_pick_date(&mut self, y: i32, m: u32, d: u32) {
        let Some(FormPop::Date { range, lid, .. }) = self.form_pop.take() else { return };
        let raw = self.doc.char_format_at(range.clone()).sdt_raw.clone();
        let (fmt, _) = date_format_of(raw.as_ref().map(|r| r.pr.as_str()));
        let text = fd::format_date(&fmt, &lid, y, m, d);
        if self.form_replace(range, &text, Some(fd::full_date(y, m, d))).is_some() {
            self.status = ui::tf!("selected", text).into();
        }
    }

    /// Up, Down, Left, Right and Enter while a pop-up is open. True when it took the key
    pub(crate) fn form_pop_key(&mut self, k: FormKey) -> bool {
        let Some(pop) = self.form_pop.clone() else { return false };
        match pop {
            FormPop::List { items, sel, range } => {
                let n = items.len();
                match k {
                    FormKey::Up => {
                        let i = sel.map_or(n - 1, |i| if i == 0 { n - 1 } else { i - 1 });
                        self.form_pop = Some(FormPop::List { range, items, sel: Some(i) });
                    }
                    FormKey::Down => {
                        let i = sel.map_or(0, |i| (i + 1) % n);
                        self.form_pop = Some(FormPop::List { range, items, sel: Some(i) });
                    }
                    FormKey::Enter => match sel {
                        Some(i) => self.form_choose(i),
                        None => self.form_pop = None,
                    },
                    _ => {}
                }
            }
            FormPop::Date { range, cur, lid, shown } => match k {
                FormKey::Enter => self.form_pick_date(cur.0, cur.1, cur.2),
                _ => {
                    let by = match k {
                        FormKey::Up => -7,
                        FormKey::Down => 7,
                        FormKey::Left => -1,
                        _ => 1,
                    };
                    let nc = fd::add_days(cur.0, cur.1, cur.2, by);
                    let _ = shown;
                    self.form_pop = Some(FormPop::Date { range, shown: (nc.0, nc.1), cur: nc, lid });
                }
            },
        }
        true
    }

    /// The fields of the body in the order of the text
    fn form_ranges(&self) -> Vec<Range<usize>> {
        let mut out: Vec<(Range<usize>, Option<u32>)> = Vec::new();
        let mut base = 0usize;
        for p in self.doc.paragraphs() {
            let mut s = base;
            for r in &p.runs {
                let e = s + r.text.len();
                if r.fmt.sdt.is_some() && e > s {
                    let uid = r.fmt.sdt_raw.as_ref().map(|x| x.uid);
                    match out.last_mut() {
                        Some((last, u)) if last.end == s && *u == uid && uid.is_some() => last.end = e,
                        _ => out.push((s..e, uid)),
                    }
                }
                s = e;
            }
            base += p.runs.iter().map(|r| r.text.len()).sum::<usize>() + 1;
        }
        out.into_iter().map(|(r, _)| r).collect()
    }

    /// Tab (`forward`) and Shift+Tab go from field to field while the document is protected to
    /// filling in forms, as Euro-Office does in its mode of filling in forms (Document.js,
    /// `MoveToFillingForm`): the whole field is selected, and the last goes round to the first.
    /// In any other document Tab stays a tab. True when it moved
    pub(crate) fn form_tab(&mut self, forward: bool) -> bool {
        if self.prot_mode() != Some("forms") || self.target != Target::Body || !self.keys_go_to_body() {
            return false;
        }
        let all = self.form_ranges();
        if all.is_empty() {
            return false;
        }
        let sel = self.ed.selection();
        let here = self.active_form().map(|(r, _)| r);
        let next = if forward {
            let after = here.as_ref().map_or(sel.end, |r| r.end);
            all.iter().find(|r| r.start >= after && Some(*r) != here.as_ref()).or(all.first())
        } else {
            let before = here.as_ref().map_or(sel.start, |r| r.start);
            all.iter().rev().find(|r| r.end <= before && Some(*r) != here.as_ref()).or(all.last())
        };
        let Some(r) = next.cloned() else { return false };
        self.form_pop = None;
        self.ed.move_to(r.start, false);
        self.ed.move_to(r.end, true);
        self.follow_caret();
        true
    }

    /// What the field with the caret shows over the page: the frame, the tab with the title, the
    /// arrow button, and the list or the calendar that the button opened. Positions are those of
    /// the pane the page is drawn in
    pub(crate) fn form_overlay(&self, pics: bool, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let (range, sd) = self.active_form()?;
        let boxes = self.form_boxes(&range, pics);
        let (first, last) = (*boxes.first()?, *boxes.last()?);
        let us = self.ui_scale;
        let c: Chrome = ui::theme::chrome(self.dark, ui::theme::App::Doc);
        let pb = self.page_box();
        let (ox, oy) = (pb.left, pb.top);
        let mut root = div().absolute().left(px(0.0)).top(px(0.0)).size_full();
        // The frame
        for b in &boxes {
            root = root.child(
                div().absolute().left(px(ox + b.x - 1.0)).top(px(oy + b.y - 1.0)).w(px(b.w + 2.0)).h(px(b.h + 2.0))
                    .border_1().border_color(rgb(FRAME)),
            );
        }
        // The tab with the title, standing on the frame
        if !sd.alias.is_empty() {
            let th = 20.0 * us;
            let dot = || div().w(px(2.0 * us)).h(px(2.0 * us)).bg(rgb(0x9A9A9A));
            let grip = div().flex().flex_row().gap(px(2.0 * us)).mr(px(6.0 * us)).children([0, 1].map(|_| {
                div().flex().flex_col().gap(px(2.0 * us)).child(dot()).child(dot()).child(dot())
            }));
            root = root.child(
                div().absolute().left(px(ox + first.x - 1.0)).top(px(oy + first.y - 1.0 - th)).h(px(th))
                    .px(px(6.0 * us)).flex().items_center().bg(rgb(TAB_BG)).border_1().border_color(rgb(FRAME))
                    .text_size(px(12.0 * us)).text_color(rgb(0x444444)).whitespace_nowrap()
                    .child(grip)
                    .child(SharedString::from(sd.alias.clone())),
            );
        }
        // The arrow button
        use typeset::SdtKind as K;
        if matches!(sd.kind, K::Combo | K::Dropdown | K::Date) && self.form_can_edit() {
            let open = self.form_pop.is_some();
            let bw = 20.0 * us;
            let (bx, by, bh) = (ox + last.x + last.w + 1.0, oy + last.y - 1.0, (last.h + 2.0).max(18.0 * us));
            root = root.child(
                div().id("form-arrow").absolute().left(px(bx)).top(px(by)).w(px(bw)).h(px(bh)).occlude()
                    .flex().items_center().justify_center().cursor_pointer()
                    .bg(rgb(if open { 0x7F8790 } else { 0xF1F1F1 })).border_1().border_color(rgb(FRAME))
                    .text_size(px(8.0 * us)).text_color(rgb(if open { 0xFFFFFF } else { 0x000000 }))
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this: &mut Writer, _, _, cx| {
                        cx.stop_propagation();
                        this.form_toggle_pop();
                        cx.notify();
                    }))
                    .child("▼"),
            );
            // The pop-up stands under the button, its right edge on the button's
            let right = bx + bw;
            let top = by + bh + 2.0 * us;
            match &self.form_pop {
                Some(FormPop::List { items, sel, .. }) => {
                    let units: usize = items.iter().map(|s| s.chars().map(|ch| if ch.is_ascii() { 1 } else { 2 }).sum()).max().unwrap_or(0);
                    let w = (units as f32 * 7.5 * us + 48.0 * us).max(158.0 * us);
                    let h = items.len() as f32 * 26.0 * us + 16.0 * us;
                    let left = (right - w).max(4.0);
                    let top = if top + h > self.view_h_px { (oy + first.y - 22.0 * us - h).max(0.0) } else { top };
                    let mut list = div().absolute().left(px(left)).top(px(top)).w(px(w)).py(px(8.0 * us)).occlude()
                        .bg(c.toolbar).rounded(px(8.0 * us)).shadow_md().text_size(px(13.0 * us)).text_color(c.text)
                        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation());
                    for (i, it) in items.iter().enumerate() {
                        let on = *sel == Some(i);
                        let (hv, ps) = (c.hover, c.pressed);
                        list = list.child(
                            div().id(("form-item", i)).h(px(26.0 * us)).px(px(20.0 * us)).flex().items_center().cursor_pointer()
                                .bg(if on { ps } else { gpui::Rgba { r: 0.0, g: 0.0, b: 0.0, a: 0.0 } })
                                .hover(move |s| s.bg(hv))
                                .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this: &mut Writer, _, _, cx| {
                                    cx.stop_propagation();
                                    this.form_choose(i);
                                    cx.notify();
                                }))
                                .child(SharedString::from(it.clone())),
                        );
                    }
                    root = root.child(list);
                }
                Some(FormPop::Date { shown, cur, lid, .. }) => {
                    let w = 212.0 * us;
                    let h = 8.0 * us + 40.0 * us + 28.0 * us + 6.0 * 28.0 * us + 8.0 * us;
                    let left = (right - w).max(4.0);
                    let top = if top + h > self.view_h_px { (oy + first.y - 22.0 * us - h).max(0.0) } else { top };
                    let step = |id: &'static str, glyph: &'static str, by: i32, cx: &mut Context<Self>| {
                        div().id(id).w(px(28.0 * us)).h(px(28.0 * us)).flex().items_center().justify_center().cursor_pointer()
                            .text_size(px(10.0 * us)).hover({ let hv = c.hover; move |s| s.bg(hv) })
                            .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this: &mut Writer, _, _, cx| {
                                cx.stop_propagation();
                                if let Some(FormPop::Date { shown, .. }) = this.form_pop.as_mut() {
                                    let n = shown.0 * 12 + shown.1 as i32 - 1 + by;
                                    *shown = (n.div_euclid(12), n.rem_euclid(12) as u32 + 1);
                                }
                                cx.notify();
                            }))
                            .child(glyph)
                    };
                    let mut cal = div().absolute().left(px(left)).top(px(top)).w(px(w)).h(px(h)).p(px(8.0 * us)).occlude()
                        .bg(c.toolbar).rounded(px(8.0 * us)).shadow_md().text_size(px(13.0 * us)).text_color(c.text)
                        .flex().flex_col()
                        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation());
                    cal = cal.child(
                        div().h(px(40.0 * us)).flex().flex_row().items_center().justify_between()
                            .child(step("form-prev", "◀", -1, cx))
                            .child(SharedString::from(format!("{} {}", fd::month_name(shown.1, lid), shown.0)))
                            .child(step("form-next", "▶", 1, cx)),
                    );
                    let red = rgb(0xD25252);
                    cal = cal.child(div().h(px(28.0 * us)).flex().flex_row().children(fd::week_heads(lid).into_iter().map(|t| {
                        div().w(px(28.0 * us)).h(px(28.0 * us)).flex().items_center().justify_center().child(SharedString::from(t))
                    })));
                    let page = fd::month_page(shown.0, shown.1);
                    for (r, week) in page.chunks(7).enumerate() {
                        cal = cal.child(div().h(px(28.0 * us)).flex().flex_row().children(week.iter().enumerate().map(|(k, (dt, inm))| {
                            let dt = *dt;
                            let mut cell = div().id(("form-day", r * 7 + k)).w(px(28.0 * us)).h(px(28.0 * us)).flex()
                                .items_center().justify_center().rounded(px(3.0 * us)).cursor_pointer()
                                .hover({ let hv = c.hover; move |s| s.bg(hv) })
                                .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this: &mut Writer, _, _, cx| {
                                    cx.stop_propagation();
                                    this.form_pick_date(dt.0, dt.1, dt.2);
                                    cx.notify();
                                }));
                            if dt == *cur {
                                cell = cell.bg(c.pressed);
                            }
                            cell = cell.text_color(if !*inm { c.text3 } else if k >= 5 { red.into() } else { c.text });
                            cell.child(SharedString::from(dt.2.to_string()))
                        })));
                    }
                    root = root.child(cal);
                }
                None => {}
            }
        }
        Some(root)
    }
}

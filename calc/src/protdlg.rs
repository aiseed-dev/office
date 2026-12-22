//! The windows of Euro-Office's protection (`ProtectDialog.js`, `WBProtection.js`): Protect
//! Sheet (optional password, repeat password, what users may do), Protect Workbook (the
//! password of the structure) and the password window that comes when a protection with a
//! password is taken off. The password is kept as the hash of ECMA-376 18.3.1.85
//! (`book::ProtectKey`); a hash that cannot be computed here keeps the protection on.

use crate::form::{with_caret, Form, FormData};
use crate::*;
use gpui::{div, prelude::*, px, AnyElement, Context, SharedString};
use ui::theme::Chrome;

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum ProtKind {
    /// Protect this sheet (index)
    Sheet(usize),
    /// Protect the structure of the workbook
    Book,
    /// Take the protection off a sheet that has a password
    UnSheet(usize),
    /// Take the protection off the workbook structure
    UnBook,
    /// Unlock the range (index in `protect_ranges` of the sheet) that has a password
    UnRange(usize, usize),
}

pub(crate) struct ProtDlg {
    pub(crate) kind: ProtKind,
    pub(crate) allow: book::ProtectAllow,
    /// The password shows as typed (the eye button)
    pub(crate) show: bool,
    /// First row of the list of what users may do
    pub(crate) top: usize,
    pub(crate) error: Option<String>,
}

const ROWS: usize = 5;
const ROW_H: f32 = 23.0;

/// Euro-Office's order of the list (the model lists the objects first).
fn order() -> [&'static str; 14] {
    [
        "select_locked_cells", "select_unlocked_cells", "format_cells", "format_columns", "format_rows",
        "insert_columns", "insert_rows", "insert_hyperlinks", "delete_columns", "delete_rows",
        "sort_2", "use_autofilter", "use_pivottable", "moving_shapes_pictures",
    ]
}

impl ProtDlg {
    pub(crate) fn editor_of(&self, slot: usize) -> usize {
        slot.min(1)
    }

    pub(crate) fn next_slot(&self, now: usize, _back: bool) -> usize {
        if matches!(self.kind, ProtKind::UnSheet(_) | ProtKind::UnBook | ProtKind::UnRange(..)) { 0 } else { (now + 1) % 2 }
    }

    fn asks(&self) -> bool {
        matches!(self.kind, ProtKind::UnSheet(_) | ProtKind::UnBook | ProtKind::UnRange(..))
    }
}

fn toggle_all(a: &mut book::ProtectAllow, name: &str) {
    if name == "moving_shapes_pictures" {
        a.objects = !a.objects;
    } else {
        a.toggle(name);
    }
}

impl Calc {
    /// The Protect Sheet button and the sheet tab menu: a sheet that is not protected gets
    /// the window; one with a password asks for it; one without a password is released.
    pub(crate) fn protect_sheet_button(&mut self, idx: usize) {
        if idx >= self.book.sheets.len() {
            return;
        }
        self.commit();
        self.close_menus();
        if !self.book.sheets[idx].protected {
            let allow = self.book.sheets[idx].protect_allow.clone();
            self.open_prot(ProtKind::Sheet(idx), allow);
        } else if self.book.sheets[idx].protect_key.is_some() {
            self.open_prot(ProtKind::UnSheet(idx), book::ProtectAllow::default());
        } else {
            self.checkpoint();
            self.book.sheets[idx].protected = false;
            self.dirty = true;
            let name = self.book.sheets[idx].name.clone();
            self.status = ui::tf!("unprotected_sheet_can_edit", name).into();
        }
    }

    pub(crate) fn protect_book_button(&mut self) {
        self.commit();
        self.close_menus();
        if !self.book.lock_structure {
            self.open_prot(ProtKind::Book, book::ProtectAllow::default());
        } else if self.book.lock_key.is_some() {
            self.open_prot(ProtKind::UnBook, book::ProtectAllow::default());
        } else {
            self.checkpoint_lock();
            self.book.lock_structure = false;
            self.dirty = true;
            self.status = ui::t!("book_structure_unlocked").into();
        }
    }

    /// The password window of a protected range (Euro-Office's "Unlock range")
    pub(crate) fn open_range_pw(&mut self, i: usize) {
        let sheet = self.active;
        self.open_prot(ProtKind::UnRange(sheet, i), book::ProtectAllow::default());
    }

    fn open_prot(&mut self, kind: ProtKind, allow: book::ProtectAllow) {
        let n = if matches!(kind, ProtKind::UnSheet(_) | ProtKind::UnBook | ProtKind::UnRange(..)) { 1 } else { 2 };
        self.form = Some(Form {
            eds: (0..n).map(|_| Editor::new("")).collect(),
            focus: 0,
            data: FormData::Protect(ProtDlg { kind, allow, show: false, top: 0, error: None }),
        });
    }

    pub(crate) fn protect_ok(&mut self, d: ProtDlg, eds: Vec<Editor>) {
        let pw = eds[0].text().to_string();
        let again = eds.get(1).map(|e| e.text().to_string()).unwrap_or_default();
        let back = |this: &mut Self, mut d: ProtDlg, eds: Vec<Editor>, msg: String| {
            d.error = Some(msg);
            this.form = Some(Form { eds, focus: 0, data: FormData::Protect(d) });
        };
        let set = matches!(d.kind, ProtKind::Sheet(_) | ProtKind::Book);
        if set && pw != again {
            back(self, d, eds, ui::t!("pw_mismatch").to_string());
            return;
        }
        match d.kind {
            ProtKind::Sheet(i) => {
                self.checkpoint();
                let sh = &mut self.book.sheets[i];
                sh.protected = true;
                sh.protect_allow = d.allow.clone();
                sh.protect_key = (!pw.is_empty()).then(|| book::ProtectKey::new(&pw));
                let name = sh.name.clone();
                self.dirty = true;
                self.status = ui::tf!("protected_sheet_only_unlocked_cells", name).into();
            }
            ProtKind::Book => {
                self.checkpoint_lock();
                self.book.lock_structure = true;
                self.book.lock_key = (!pw.is_empty()).then(|| book::ProtectKey::new(&pw));
                self.dirty = true;
                self.status = ui::t!("book_structure_locked").into();
            }
            ProtKind::UnRange(si, ri) => {
                let name = self.book.sheets.get(si).and_then(|s| s.protect_ranges.get(ri)).map(|r| r.0.clone());
                let key = name.as_ref().and_then(|n| if si == self.active { self.range_key(n) } else { None });
                match key.as_ref().map(|k| k.check(&pw)) {
                    None | Some(Some(true)) => {
                        if let Some(n) = name {
                            self.ranges_open.insert((self.book.sheets[si].name.clone(), n));
                        }
                        self.status = ui::t!("range_unlock_title").into();
                    }
                    Some(Some(false)) => back(self, d, vec![Editor::new("")], ui::t!("pw_wrong").to_string()),
                    Some(None) => back(self, d, eds, ui::t!("pw_cannot_check").to_string()),
                }
            }
            ProtKind::UnSheet(_) | ProtKind::UnBook => {
                let key = match d.kind {
                    ProtKind::UnSheet(i) => self.book.sheets[i].protect_key.clone(),
                    _ => self.book.lock_key.clone(),
                };
                match key.as_ref().map(|k| k.check(&pw)) {
                    None | Some(Some(true)) => self.unprotect_now(d.kind),
                    Some(Some(false)) => back(self, d, vec![Editor::new("")], ui::t!("pw_wrong").to_string()),
                    Some(None) => back(self, d, eds, ui::t!("pw_cannot_check").to_string()),
                }
            }
        }
    }

    fn unprotect_now(&mut self, kind: ProtKind) {
        if matches!(kind, ProtKind::UnBook) {
            self.checkpoint_lock();
        } else {
            self.checkpoint();
        }
        match kind {
            ProtKind::UnSheet(i) => {
                self.book.sheets[i].protected = false;
                self.book.sheets[i].protect_key = None;
                let name = self.book.sheets[i].name.clone();
                self.status = ui::tf!("released_protection_sheet", name).into();
            }
            _ => {
                self.book.lock_structure = false;
                self.book.lock_key = None;
                self.status = ui::t!("book_structure_unlocked").into();
            }
        }
        self.dirty = true;
    }

    pub(crate) fn protect_view(&self, d: &ProtDlg, f: &Form, ch: &Chrome, us: f32, cx: &mut Context<Self>) -> AnyElement {
        let ch = *ch;
        let focus = f.focus;
        let (title, desc) = match d.kind {
            ProtKind::Sheet(_) => (ui::t!("pw_sheet_title"), ui::t!("pw_sheet_desc")),
            ProtKind::Book => (ui::t!("pw_wb_title"), ui::t!("pw_wb_desc")),
            ProtKind::UnSheet(_) => (ui::t!("pw_unprot_sheet_title"), ui::t!("pw_unprot_sheet_desc")),
            ProtKind::UnBook => (ui::t!("pw_unprot_wb_title"), ui::t!("pw_unprot_wb_desc")),
            ProtKind::UnRange(..) => (ui::t!("range_unlock_title"), ui::t!("range_unlock_desc")),
        };
        let masked = |ed: &Editor, on: bool, show: bool| -> String {
            if show {
                return with_caret(ed, on);
            }
            let t = ed.text();
            let at = t[..ed.cursor().min(t.len())].chars().count();
            let mut s: String = "•".repeat(t.chars().count());
            if on {
                let b = s.char_indices().nth(at).map(|(i, _)| i).unwrap_or(s.len());
                s.insert(b, '|');
            }
            s
        };
        let field = |id: &'static str, slot: usize, eye: bool, cx: &mut Context<Self>| {
            let mut w = div().id(id).relative().w_full()
                .child(ui::controls::field(masked(&f.eds[slot], focus == slot, d.show), focus == slot, true, &ch, us))
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    if let Some(f) = this.form.as_mut() {
                        f.focus = slot;
                    }
                    cx.notify();
                }));
            if eye {
                w = w.child(div().id("prot-eye").absolute().top(px(1.0)).right(px(2.0)).w(px(us * 20.0)).h(px(us * 20.0))
                    .flex().items_center().justify_center().cursor_pointer()
                    // Euro-Office's eye, crossed out while the password is shown
                    .child(ui::icon(if d.show { "btn-hide-password" } else { "btn-show-password" }, us * 20.0, &ch))
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        if let Some(Form { data: FormData::Protect(d), .. }) = this.form.as_mut() {
                            d.show = !d.show;
                        }
                        cx.notify();
                    })));
            }
            w
        };
        let label = |t: String| div().h(px(us * 16.0)).flex().items_center().text_size(px(us * 11.0)).text_color(ch.text).child(SharedString::from(t));
        let optional = format!("{} ({})", ui::t!("pw_password"), ui::t!("pw_optional"));
        let mut body = div().p(px(us * 15.0)).flex().flex_col().gap(px(us * 8.0))
            .child(div().text_size(px(us * 11.0)).text_color(ch.text).child(desc));
        if let ProtKind::UnRange(..) = d.kind {
            body = body.child(div().text_size(px(us * 11.0)).text_color(ch.text3).child(ui::t!("range_unlock_warning")));
        }
        match d.kind {
            ProtKind::Sheet(_) => {
                body = body.child(div().flex().flex_row().gap(px(us * 10.0))
                    .child(div().flex_1().flex().flex_col().gap(px(us * 4.0)).child(label(optional)).child(field("prot-pw", 0, true, cx)))
                    .child(div().flex_1().flex().flex_col().gap(px(us * 4.0)).child(label(ui::t!("pw_repeat").to_string())).child(field("prot-pw2", 1, false, cx))));
            }
            ProtKind::Book => {
                body = body.child(label(optional)).child(field("prot-pw", 0, true, cx))
                    .child(label(ui::t!("pw_repeat").to_string())).child(field("prot-pw2", 1, false, cx));
            }
            _ => {
                body = body.child(field("prot-pw", 0, true, cx));
            }
        }
        if !d.asks() {
            body = body.child(div().text_size(px(us * 11.0)).text_color(ch.text3).child(ui::t!("pw_warning")));
        }
        if let ProtKind::Sheet(_) = d.kind {
            let names = order();
            let items = d.allow.items();
            let on = |n: &str| items.iter().find(|(k, _)| *k == n).map(|(_, v)| *v).unwrap_or(false);
            let mut list = div().id("prot-list").relative().w_full().h(px(us * (ROW_H * ROWS as f32 + 2.0))).flex().flex_col().overflow_hidden()
                .border_1().border_color(ch.control_border).rounded(px(2.0))
                .on_scroll_wheel(cx.listener(|this, ev: &gpui::ScrollWheelEvent, _, cx| {
                    let (_, dy) = ui::scrollbar::wheel(ev, 1.0);
                    if let Some(Form { data: FormData::Protect(d), .. }) = this.form.as_mut() {
                        if dy > 0.0 {
                            d.top = (d.top + 1).min(14 - ROWS);
                        } else if dy < 0.0 {
                            d.top = d.top.saturating_sub(1);
                        }
                    }
                    cx.notify();
                }));
            for (i, n) in names.iter().enumerate().skip(d.top).take(ROWS) {
                let name = *n;
                list = list.child(div().h(px(us * ROW_H)).flex_none().px(px(us * 6.0)).flex().items_center()
                    .border_b_1().border_color(ch.divider)
                    .child(ui::ribbonw::check_box(format!("prot-a{i}"), &protect_label(name), on(name), false, &ch, us, cx,
                        move |this, _, _| {
                            if let Some(Form { data: FormData::Protect(d), .. }) = this.form.as_mut() {
                                toggle_all(&mut d.allow, name);
                            }
                        })));
            }
            // The position of the visible rows among all of them, as the thin bar of
            // Euro-Office's list shows it
            let total = names.len();
            let track = us * (ROW_H * ROWS as f32);
            let thumb = track * ROWS as f32 / total as f32;
            let at = (track - thumb) * d.top as f32 / (total - ROWS) as f32;
            list = list.child(div().absolute().right(px(us * 2.0)).top(px(us * 1.0 + at)).w(px(us * 4.0)).h(px(thumb))
                .rounded(px(us * 2.0)).bg(ch.control_border));
            body = body.child(label(ui::t!("pw_allow").to_string())).child(list);
        }
        if let Some(e) = &d.error {
            body = body.child(div().text_size(px(us * 11.0)).text_color(gpui::rgb(0xD03030)).child(SharedString::from(e.clone())));
        }
        let ok = match d.kind {
            ProtKind::Sheet(_) | ProtKind::Book => ui::t!("pw_protect"),
            _ => ui::t!("ok"),
        };
        crate::form::dialog_labelled(&ch, us, 378.0, title, ok, cx, body, None, true)
    }
}

fn protect_label(name: &str) -> String {
    crate::util::protect_allow_label(name)
}

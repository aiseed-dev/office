//! Euro-Office's Move or Copy window for a sheet (Statusbar.js CopyDialog): the list of sheets
//! to move before, with "(Move to end)", and the "Create a copy" check box.

use crate::form::{keep_in_view, list_box, Form, FormData};
use crate::*;
use gpui::{div, prelude::*, px, AnyElement, Context, SharedString};
use ui::theme::Chrome;

const ROWS: usize = 7;

pub(crate) struct MoveCopy {
    /// The sheet that moves
    pub(crate) sheet: usize,
    /// The sheet it goes before; the number of sheets means the end
    pub(crate) to: usize,
    pub(crate) top: usize,
    pub(crate) copy: bool,
}

impl MoveCopy {
    pub(crate) fn step(&mut self, down: bool, n: usize) {
        self.to = if down { (self.to + 1).min(n) } else { self.to.saturating_sub(1) };
        keep_in_view(&mut self.top, self.to, ROWS);
    }
}

impl Calc {
    pub(crate) fn open_move_copy(&mut self, sheet: usize) {
        self.close_menus();
        let n = self.book.sheets.len();
        self.form = Some(Form {
            eds: vec![Editor::new("")],
            focus: 0,
            data: FormData::MoveCopy(MoveCopy { sheet, to: 0, top: 0, copy: false }),
        });
    }

    /// Swaps two neighbouring sheets with what goes with them.
    fn swap_sheets(&mut self, a: usize, b: usize) {
        self.book.sheets.swap(a, b);
        self.sheet_ui.swap(a, b);
        for w in self.watch.iter_mut() {
            w.0 = if w.0 == a { b } else if w.0 == b { a } else { w.0 };
        }
        if self.active == a {
            self.active = b;
        } else if self.active == b {
            self.active = a;
        }
    }

    pub(crate) fn move_copy_ok(&mut self, d: MoveCopy) {
        if self.book.lock_structure {
            self.status = ui::t!("book_structure_locked_refused").into();
            return;
        }
        let mut from = d.sheet;
        if d.copy {
            match self.copy_sheet_at(d.sheet, None) {
                // The copy sits right after the sheet; the sheets after it moved on by one
                Ok(_) => from = d.sheet + 1,
                Err(e) => {
                    self.status = e.into();
                    return;
                }
            }
        }
        // The place the sheet goes to once it is taken out: before `to`
        let n = self.book.sheets.len();
        let mut to = if d.copy && d.to > d.sheet { d.to + 1 } else { d.to };
        to = to.min(n);
        let dest = if to > from { to - 1 } else { to };
        let mut at = from;
        while at < dest {
            self.swap_sheets(at, at + 1);
            at += 1;
        }
        while at > dest {
            self.swap_sheets(at, at - 1);
            at -= 1;
        }
        self.sheets_restructured();
        let name = self.book.sheets[at].name.clone();
        self.status = if d.copy { ui::tf!("created_2", name).into() } else { ui::tf!("moved_sheet", name).into() };
    }

    pub(crate) fn move_copy_view(&self, d: &MoveCopy, ch: &Chrome, us: f32, cx: &mut Context<Self>) -> AnyElement {
        let ch = *ch;
        let mut items: Vec<String> = self.book.sheets.iter().map(|s| s.name.clone()).collect();
        items.push(ui::t!("mc_to_end").to_string());
        let label = |t: &'static str| div().h(px(us * 16.0)).flex().items_center().text_size(px(us * 11.0)).text_color(ch.text).child(t);
        let file: SharedString = self.path.as_ref().and_then(|p| p.file_name()).map(|f| f.to_string_lossy().to_string()).unwrap_or_else(|| ui::t!("untitled_workbook").to_string()).into();
        let body = div().p(px(us * 16.0)).flex().flex_col().gap(px(us * 8.0))
            .child(label(ui::t!("mc_spreadsheet")))
            .child(div().mb(px(us * 4.0)).child(ui::controls::combo("mc-book", file, false, true, &ch, us, cx, |_, _| {})))
            .child(label(ui::t!("mc_move_before")))
            .child(list_box(&ch, us, "mc-list", &items, Some(d.to), d.top, ROWS, 22.0, true, cx,
                |this, i| {
                    if let Some(Form { data: FormData::MoveCopy(d), .. }) = this.form.as_mut() {
                        d.to = i;
                    }
                },
                |this, down| {
                    if let Some(Form { data: FormData::MoveCopy(d), .. }) = this.form.as_mut() {
                        let n = this.book.sheets.len() + 1;
                        d.top = if down { (d.top + 1).min(n.saturating_sub(ROWS)) } else { d.top.saturating_sub(1) };
                    }
                }))
            .child(ui::ribbonw::check_box("mc-copy", ui::t!("mc_copy"), d.copy, false, &ch, us, cx, |this, on, _| {
                if let Some(Form { data: FormData::MoveCopy(d), .. }) = this.form.as_mut() {
                    d.copy = on;
                }
            }));
        crate::form::dialog(&ch, us, 270.0, ui::t!("tabm_move_copy"), cx, body, None)
    }
}

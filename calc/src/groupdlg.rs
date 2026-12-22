//! Data > Group and Ungroup. With whole rows selected the rows are grouped, with whole columns
//! the columns; any other selection opens Euro-Office's small window that asks Rows or Columns
//! (`DataTab.onGroup`, `WorksheetView.checkAddGroup`).

use crate::form::{Form, FormData};
use crate::util::{LAST_COL, LAST_ROW};
use crate::*;
use gpui::{div, prelude::*, px, AnyElement, Context};
use ui::theme::Chrome;

pub(crate) struct GroupDlg {
    pub(crate) a: Pos,
    pub(crate) b: Pos,
    pub(crate) ungroup: bool,
    /// Rows (else columns)
    pub(crate) rows: bool,
}

impl Calc {
    /// The Group or Ungroup button
    pub(crate) fn group_cmd(&mut self, ungroup: bool) {
        self.commit();
        let (a, b) = self.sel_rect();
        if ungroup {
            let sh = self.sheet();
            if sh.row_outline.is_empty() && sh.col_outline.is_empty() {
                self.warn(ui::t!("cannot_ungroup"));
                return;
            }
        }
        let whole_rows = a.col == 0 && b.col >= LAST_COL;
        let whole_cols = a.row == 0 && b.row >= LAST_ROW;
        if whole_cols && !whole_rows {
            self.group_do(a, b, false, ungroup);
        } else if whole_rows && !whole_cols {
            self.group_do(a, b, true, ungroup);
        } else {
            self.close_menus();
            self.form = Some(Form {
                eds: vec![Editor::new("")],
                focus: 0,
                data: FormData::Group(GroupDlg { a, b, ungroup, rows: true }),
            });
        }
    }

    /// Adds a level to the rows (columns) of `a..=b`, or takes one away
    pub(crate) fn group_do(&mut self, a: Pos, b: Pos, rows: bool, ungroup: bool) {
        self.checkpoint();
        let sh = self.sheet_mut();
        let (lo, hi) = if rows { (a.row, b.row) } else { (a.col, b.col) };
        for i in lo..=hi {
            let map = if rows { &mut sh.row_outline } else { &mut sh.col_outline };
            let l = map.get(&i).copied().unwrap_or(0);
            let nl = if ungroup { l.saturating_sub(1) } else { (l + 1).min(7) };
            if nl == 0 {
                map.remove(&i);
                if rows { sh.row_hidden.remove(&i); } else { sh.col_hidden.remove(&i); }
            } else {
                map.insert(i, nl);
            }
        }
        self.dirty = true;
    }

    pub(crate) fn group_ok(&mut self, d: GroupDlg) {
        self.group_do(d.a, d.b, d.rows, d.ungroup);
    }

    pub(crate) fn group_view(&self, d: &GroupDlg, ch: &Chrome, us: f32, cx: &mut Context<Self>) -> AnyElement {
        let ch = *ch;
        let radio = |id: &'static str, text: &'static str, on: bool, rows: bool, cx: &mut Context<Self>| {
            div().id(id).flex().flex_row().items_center().gap(px(us * 6.0)).h(px(us * 22.0))
                .text_size(px(us * 11.0)).text_color(ch.text)
                .child(ui::controls::radio(on, true, &ch, us))
                .child(text)
                .cursor_pointer()
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    if let Some(Form { data: FormData::Group(d), .. }) = this.form.as_mut() {
                        d.rows = rows;
                    }
                    cx.notify();
                }))
        };
        let body = div().p(px(us * 15.0)).flex().flex_col().gap(px(us * 4.0))
            .child(radio("gd-rows", ui::t!("series_rows"), d.rows, true, cx))
            .child(radio("gd-cols", ui::t!("series_cols"), !d.rows, false, cx));
        let title = if d.ungroup { ui::t!("cap_ungroup") } else { ui::t!("cap_group") };
        crate::form::dialog(&ch, us, 214.0, title, cx, body, None)
    }
}

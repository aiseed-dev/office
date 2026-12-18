//! The strips of icons at the left and right edge of the window, as Euro-Office's side menus
//! (LeftMenu.js, RightMenu.js): the icons are always drawn; a click opens the panel of the
//! icon or closes it when it is open. The right strip follows the selection like Euro-Office's
//! RightMenu controller: the icon of the cell panel is dimmed while a picture or shape is
//! selected, the icons of shape and image are dimmed while there is none.

use crate::*;
use gpui::{div, AnyElement, Context};

/// The panels of the right strip
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum RightFace {
    Cell = 0,
    Shape = 1,
    Files = 2,
    Table = 3,
}

impl Calc {
    /// Which panel the right side shows now: a selected picture or shape gives its own
    /// settings, a table gives the table settings when chosen, the folder list stays when chosen.
    pub(crate) fn right_face_now(&self) -> u8 {
        let in_table = self.sheet().tables.iter().any(|t| t.contains(self.cursor));
        if self.right_face == 2 {
            2
        } else if self.shape_sel.is_some() || self.img_sel.is_some() {
            1
        } else if self.right_face == 3 && in_table {
            3
        } else {
            0
        }
    }

    /// A click on an icon of the right strip: the panel of the icon opens, or closes when it is
    /// the one that is open
    fn right_icon(&mut self, face: RightFace) {
        let now = self.right_face_now();
        let want = face as u8;
        if self.right_open && now == want {
            self.right_open = false;
        } else {
            self.right_open = true;
            if face != RightFace::Shape {
                self.right_face = want;
            }
        }
    }

    /// The two strips; None when the window shows no editor (file page, embedded part)
    pub(crate) fn side_strips(&mut self, cx: &mut Context<Self>) -> (AnyElement, AnyElement) {
        let c = ui::theme::chrome(self.dark, ui::theme::App::Sheet);
        let s = self.ui_scale;
        let obj = self.shape_sel.is_some() || self.img_sel.is_some();
        let in_table = self.sheet().tables.iter().any(|t| t.contains(self.cursor));
        let now = self.right_face_now();
        let open = self.right_open;
        // Left: find, comments
        let find_on = self.sp.open;
        let left = ui::sidestrip::strip(false, &c, s)
            .child(ui::sidestrip::button("ls-find", "rail-search", &ui::t!("side_find"), find_on, true, &c, s)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.toggle_search_panel();
                    cx.notify()
                })))
            .child(ui::sidestrip::button("ls-comments", "rail-comments", &ui::t!("lp_comments"), self.comment_list.is_some(), true, &c, s)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.comment_list = match this.comment_list {
                        Some(_) => None,
                        None => Some(CommentList::default()),
                    };
                    // The list stands in the left panel (Euro-Office: Comments)
                    this.left_open = this.comment_list.is_some();
                    if this.left_open {
                        this.sp.open = false;
                    }
                    cx.notify()
                })));
        // Right: the panels calc has, in Euro-Office's order (cell, shape, image; the chart, paragraph,
        // text art, slicer, signature and pivot panels are not in calc)
        let right = ui::sidestrip::strip(true, &c, s)
            .child(ui::sidestrip::button("rs-cell", "side-cell", &ui::t!("side_cell"), open && now == 0, !obj, &c, s)
                .on_click(cx.listener(|this, _, _, cx| {
                    if !(this.shape_sel.is_some() || this.img_sel.is_some()) {
                        this.right_icon(RightFace::Cell);
                    }
                    cx.notify()
                })))
            .child(ui::sidestrip::button("rs-shape", "side-shape", &ui::t!("rp_shape_settings"), open && now == 1 && self.shape_sel.is_some(), self.shape_sel.is_some(), &c, s)
                .on_click(cx.listener(|this, _, _, cx| {
                    if this.shape_sel.is_some() {
                        this.right_icon(RightFace::Shape);
                    }
                    cx.notify()
                })))
            .child(ui::sidestrip::button("rs-image", "side-image", &ui::t!("rp_image_settings"), open && now == 1 && self.img_sel.is_some(), self.img_sel.is_some(), &c, s)
                .on_click(cx.listener(|this, _, _, cx| {
                    if this.img_sel.is_some() {
                        this.right_icon(RightFace::Shape);
                    }
                    cx.notify()
                })))
            .child(div().flex_none().w(px(s * 20.0)).h(px(1.0)).bg(c.divider))
            // Ours only, below the others: the table settings (Euro-Office has them on its Table
            // Design tab) and the folder list
            .child(ui::sidestrip::button("rs-table", "instable", &ui::t!("table_settings"), open && now == 3, in_table && !obj, &c, s)
                .on_click(cx.listener(|this, _, _, cx| {
                    let in_table = this.sheet().tables.iter().any(|t| t.contains(this.cursor));
                    if in_table {
                        this.right_icon(RightFace::Table);
                    }
                    cx.notify()
                })))
            // Not in a part: the program that holds the control owns the files
            .children(self.part.is_none().then(|| ui::sidestrip::button("rs-files", "py-folder", &ui::t!("files_what_folder"), open && now == 2, true, &c, s)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.right_icon(RightFace::Files);
                    cx.notify()
                }))));
        (left.into_any_element(), right.into_any_element())
    }
}

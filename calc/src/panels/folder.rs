//! The folder in the right panel: the tree of the files, the same as in the document. Clicking a
//! workbook opens it here; a document goes to aiseed office, which shows it in a tab of its own.

use super::*;

impl Calc {
    pub(super) fn folder_card(&mut self, mut d: Card, p: Paint, cx: &mut Context<Self>) -> Card {
        let us = p.us;
        let (fg, faint, line) = (p.ch.text, p.ch.text2, p.ch.border);
        d = d.child(div().text_size(px(us * 12.5)).font_weight(gpui::FontWeight::BOLD)
            .text_color(fg).child(ui::t!("files_what_folder").to_string()));
        // The list is that of `ui::filelist`, as in the document; only what a click does is here
        let look = ui::filelist::Look {
            fg, dim: faint, hover: line, scale: us,
        };
        let dir = self.folder();
        d = d.child(ui::filelist::header(&look, dir.as_deref()));
        if let Some(dir) = dir.as_deref() {
            // The way back to the folder above
            if let Some(top) = ui::filelist::up_row(&look, dir) {
                let parent = dir.parent().map(|p| p.to_path_buf());
                d = d.child(top.on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(parent) = parent.clone() {
                        this.show_folder(parent);
                    }
                    cx.notify()
                })));
            }
            // New folder, new sheet, and Get from Server
            d = d.child(
                div().flex().flex_row().gap_1().pb_1()
                    .child(ui::filelist::make_button(&look, "folder",
                        ui::t!("folder").into())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.fl_start(crate::FlJob::NewFolder);
                            cx.notify()
                        })))
                    .child(ui::filelist::make_button(&look, "sheet",
                        ui::t!("sheet_2").into())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.fl_start(crate::FlJob::NewSheet);
                            cx.notify()
                        })))
                    .children(self.embedded.then(|| {
                        let to = dir.to_path_buf();
                        ui::filelist::server_button(&look).on_click(cx.listener(move |this, _, _, cx| {
                            this.server_ask = Some(ui::serverdlg::Ask::Get(to.clone()));
                            cx.notify()
                        }))
                    })),
            );
            // The root of the tree is the folder that is shown (as in the document)
            if self.fl_tree.root() != dir {
                self.fl_tree.set_root(dir);
            }
            let (rows, rest) =
                self.fl_tree.rows_capped(ui::filelist::LIST_CAP);
            if rows.is_empty() {
                d = d.child(ui::filelist::empty(&look));
            }
            for (i, r) in rows.into_iter().enumerate() {
                d = d.child(self.folder_row(&look, i, &r, cx));
            }
            // How many rows were left out is told
            if let Some(note_div) = ui::filelist::rest_note(&look, rest) {
                d = d.child(note_div);
            }
        }
        d
    }

    /// One row of the tree: the name, and at its right the buttons Name and Erase. A folder opens
    /// and closes in place.
    fn folder_row(&self, look: &ui::filelist::Look, i: usize, r: &ui::tree::Row, cx: &mut Context<Self>) -> gpui::Div {
        let e = &r.entry;
        let selected = self.fl_tree.selected.as_deref() == Some(e.path.as_path());
        let path = e.path.clone();
        let line = if e.kind == ui::folder::Kind::Folder {
            ui::filelist::tree_row(look, i, r, selected).on_click(cx.listener(move |this, _, _, cx| {
                // The panel has the keys after a click on a row
                this.fl_focus = true;
                this.fl_tree.toggle(&path);
                this.fl_tree.selected = Some(path.clone());
                cx.notify()
            }))
        } else {
            let (can_open, is_a_doc) = (e.kind.can_open(), e.kind.is_doc());
            let current = self.path.as_deref() == Some(e.path.as_path()) || selected;
            ui::filelist::tree_row(look, i, r, current).on_click(cx.listener(move |this, _, _, cx| {
                this.fl_focus = true;
                this.fl_tree.selected = Some(path.clone());
                this.remember_folder();
                if !can_open {
                    // A kind this app cannot open: only known harmless kinds (see
                    // ui::outside_kind_allowed) go to the OS association; anything
                    // else opens the folder that holds the file. Not `open_for_edit`,
                    // which falls through to the writer next to the app.
                    this.status = ui::open_listed_file(&path).into();
                    cx.notify();
                    return;
                }
                // Inside aiseed office every kind is opened by the app, in a tab
                if this.embedded || is_a_doc {
                    this.open_request = Some(path.clone());
                } else {
                    this.open(path.clone());
                }
                cx.notify()
            }))
        };
        let line = if self.embedded {
            ui::filelist::on_right(line, e.path.clone(), cx, |t: &mut Calc, a| t.server_ask = Some(a))
        } else {
            line
        };
        let (to_rename, to_delete) = (e.path.clone(), e.path.clone());
        div().flex().flex_row().items_center().gap_1()
            .child(div().flex_1().min_w(px(0.0)).child(line))
            .child(ui::filelist::row_button(look, i, "ren", ui::t!("name").into())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.fl_start(crate::FlJob::Rename(to_rename.clone()));
                    cx.notify()
                })))
            .child(ui::filelist::row_button(look, i, "del", ui::t!("erase").into())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.fl_start(crate::FlJob::Delete(to_delete.clone()));
                    cx.notify()
                })))
    }
}

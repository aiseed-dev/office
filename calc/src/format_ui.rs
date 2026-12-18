//! The format of a `.sheet.adoc` workbook on screen: which one the workbook uses, choosing
//! another, making a new one from the one in use (DESIGN, "表の書式", 2026-12-19).
//!
//! The lookup and the copying live in the engine (`typeset::booktmpl`: `format_names`,
//! `use_format`, `copy_format`, `find_named`); this file only asks it and draws. The workbook
//! names its format with `:書式: 名前` in its head (`book.format`), and a format is the file
//! `書式/名前.tmpl.adoc` of the workbook's own folder. The shared formats of the machine are not
//! read for a workbook, and a format is neither renamed nor deleted here.

use crate::form::{header, with_caret, Form, FormData};
use crate::*;
use gpui::{div, prelude::*, px, AnyElement, Context, SharedString};
use typeset::booktmpl as bt;
use ui::theme::Chrome;

/// The window "Create new format" (the name is typed in the one text field of the form)
pub(crate) struct NewFormat;

impl NewFormat {
    pub(crate) fn editor_of(&self, _slot: usize) -> usize {
        0
    }
}

impl Calc {
    /// Whether the workbook is a text workbook (`.sheet.adoc`): only it keeps a format
    pub(crate) fn fmt_is_text_book(&self) -> bool {
        self.path.as_ref().and_then(|p| p.extension()).is_some_and(|e| e.eq_ignore_ascii_case("adoc"))
    }

    /// The name of the format the workbook uses, `標準` when it names none
    pub(crate) fn fmt_name(&self) -> String {
        self.book.format.clone().unwrap_or_else(|| typeset::theme::STANDARD.to_string())
    }

    /// The folder whose `書式/` the workbook looks in and writes to
    pub(crate) fn fmt_dir(&self) -> Option<std::path::PathBuf> {
        let p = self.path.as_ref()?;
        let d = p.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(std::path::Path::new("."));
        Some(d.to_path_buf())
    }

    /// The file the format in use is read from, when the folder has one
    pub(crate) fn fmt_file(&self) -> Option<std::path::PathBuf> {
        bt::find_named(&self.fmt_dir()?, self.book.format.as_deref())
    }

    /// A short name of a format file for the screen: `書式/通知.tmpl.adoc`
    pub(crate) fn fmt_file_label(at: &std::path::Path) -> String {
        let file = at.file_name().unwrap_or_default().to_string_lossy().to_string();
        match at.parent().and_then(|d| d.file_name()) {
            Some(d) if d == typeset::theme::FORMAT_DIR => format!("{}/{file}", typeset::theme::FORMAT_DIR),
            _ => file,
        }
    }

    /// The format in use with its file, as the information page and the socket tell it:
    /// `通知 (書式/通知.tmpl.adoc)`, or the name alone when the folder has no file
    pub(crate) fn fmt_line(&self) -> String {
        match self.fmt_file() {
            Some(f) => format!("{} ({})", self.fmt_name(), Self::fmt_file_label(&f)),
            None => self.fmt_name(),
        }
    }

    /// Takes the sheets and the name of the format on the undo list as one step
    fn checkpoint_format(&mut self) {
        self.edits += 1;
        self.long_check = true;
        let mut step = vec![crate::Hikae::Format(self.active, self.book.format.clone())];
        step.extend(self.book.sheets.iter().cloned().enumerate().map(|(i, sh)| crate::Hikae::Marugoto(i, Box::new(sh))));
        self.undo_stack.push(step);
        if self.undo_stack.len() > 100 {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
        self.trim_large_undo();
    }

    /// Makes the workbook use the format `name` (`標準`: no name) and puts the look of its file
    /// on the workbook. One step of Undo. The `:書式:` line follows when the workbook is saved.
    pub(crate) fn fmt_choose(&mut self, name: &str) {
        let Some(dir) = self.fmt_dir().filter(|_| self.fmt_is_text_book()) else {
            self.status = ui::t!("not_file_yet_save_first").into();
            return;
        };
        let want = bt::clean_format_name(Some(name));
        if want == self.book.format {
            return;
        }
        self.commit();
        self.close_menus();
        // The name that has no file is refused before anything changes
        if want.is_some() && bt::find_named(&dir, want.as_deref()).is_none() {
            self.status = ui::tf!("fmt_book_no_file", name).into();
            return;
        }
        self.checkpoint_format();
        match bt::use_format(&mut self.book, &dir, want.as_deref()) {
            Ok(file) => {
                self.dirty = true;
                let shown = self.fmt_name();
                self.status = match file {
                    Some(f) => ui::tf!("fmt_book_applied", shown, Self::fmt_file_label(&f)).into(),
                    None => ui::tf!("fmt_book_kept", shown).into(),
                };
            }
            Err(e) => {
                // Nothing changed: the step that was just taken is taken away again
                self.undo_stack.pop();
                self.status = ui::tf!("cant_open", e).into();
            }
        }
    }

    /// Opens the window "Create new format" (the name of the new format; it is a copy of the
    /// one in use)
    pub(crate) fn fmt_new_start(&mut self) {
        if self.fmt_dir().is_none() || !self.fmt_is_text_book() {
            self.status = ui::t!("not_file_yet_save_first").into();
            return;
        }
        self.commit();
        self.close_menus();
        self.form = Some(Form { eds: vec![Editor::new("")], focus: 0, data: FormData::NewFormat(NewFormat) });
    }

    /// Whether the folder has a format of this name already (`標準` is always there)
    pub(crate) fn fmt_name_taken(&self, name: &str) -> bool {
        let name = name.trim();
        self.fmt_dir().is_some_and(|d| {
            name == typeset::theme::STANDARD || bt::format_names(&d).iter().any(|n| n == name) || bt::find_named(&d, Some(name)).is_some()
        })
    }

    /// OK of the window: copies the format in use under the name and switches to the copy
    pub(crate) fn fmt_new_apply(&mut self, name: &str) {
        let name = name.trim().to_string();
        let Some(dir) = self.fmt_dir() else {
            self.status = ui::t!("not_file_yet_save_first").into();
            return;
        };
        if name.is_empty() {
            return;
        }
        if self.fmt_name_taken(&name) {
            self.status = ui::tf!("fmt_exists", name).into();
            return;
        }
        let from = self.fmt_name();
        match bt::copy_format(&self.book, &dir, &name) {
            Ok(at) => {
                self.fmt_choose(&name);
                self.status = ui::tf!("fmt_book_made", name, from, Self::fmt_file_label(&at)).into();
            }
            Err(e) => self.status = ui::tf!("cant_write_template", e).into(),
        }
    }

    // ---- drawing --------------------------------------------------------------------------

    /// The File page "Format": the format in use with its file, and the formats of this folder.
    /// Pressing a name makes the workbook use it; "New format…" copies the one in use.
    pub(crate) fn fmt_page(&self, cx: &mut Context<Self>, fg: gpui::Rgba, dim: gpui::Rgba, edge: gpui::Rgba, hover: gpui::Rgba) -> gpui::Div {
        let us = self.ui_scale;
        let ch = ui::theme::chrome(self.dark, ui::theme::App::Sheet);
        let accent = ch.accent;
        let mut col = div().flex().flex_col().gap(px(us * 8.0))
            .child(div().text_size(px(us * 16.0)).font_weight(gpui::FontWeight::BOLD).child(ui::t!("fmt_page_title")))
            .child(div().text_color(dim).child(ui::t!("fmt_book_note")));
        let Some(dir) = self.fmt_dir().filter(|_| self.fmt_is_text_book()) else {
            return col.child(div().text_color(dim).child(ui::t!("fmt_page_no_folder")));
        };
        col = col.child(div().text_color(fg).child(SharedString::from(match self.fmt_file() {
            Some(f) => ui::tf!("fmt_line_uses", Self::fmt_file_label(&f)).to_string(),
            None => self.fmt_name(),
        })));
        let now = self.fmt_name();
        let mut names = bt::format_names(&dir);
        // A name the workbook gives that no file has is still shown, so that the check has a place
        if !names.contains(&now) {
            names.push(now.clone());
        }
        let mut list = div().flex().flex_col().gap(px(us * 6.0));
        for name in names {
            let on = name == now;
            let n = name.clone();
            list = list.child(
                div().id(SharedString::from(format!("fmt-use-{name}"))).flex().flex_row().items_center().gap(px(us * 10.0))
                    .px_2().py_1().border_1().border_color(edge).rounded_sm().cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .child(div().w(px(us * 16.0)).flex_none().when(on, |d| d.child(ui::glyph::glyph(ui::glyph::Glyph::Check, us * 16.0, accent))))
                    .child(div().text_color(fg).child(SharedString::from(name)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.fmt_choose(&n);
                        cx.notify()
                    })),
            );
        }
        col.child(list).child(
            div().id("fmt-new").px_2().py_0p5().mt(px(us * 4.0)).w(px(us * 130.0)).flex().justify_center().rounded_sm().cursor_pointer()
                .border_1().border_color(accent).text_color(accent).text_size(px(us * 11.5))
                .hover(move |s| s.bg(hover))
                .child(ui::t!("fmt_new_item"))
                .on_click(cx.listener(|this, _, _, cx| {
                    // The window is drawn over the sheet: the File page is left, as for the
                    // other items that open a window
                    this.tab = this.prev_tab;
                    this.fmt_new_start();
                    cx.notify()
                })),
        )
    }

    /// The window "Create new format": Euro-Office's "Create new style" (350 px, a field with a
    /// label above it, OK and Cancel). OK is dimmed while the name is empty or taken.
    pub(crate) fn new_format_view(&self, f: &Form, ch: &Chrome, us: f32, cx: &mut Context<Self>) -> AnyElement {
        let ch = *ch;
        let typed = f.eds[0].text().to_string();
        let taken = self.fmt_name_taken(&typed);
        let mut body = div().p(px(us * 15.0)).flex().flex_col().gap(px(us * 4.0))
            .child(header(&ch, us, ui::t!("fmt_name_label")))
            .child(div().id("fmt-name").w_full()
                .child(ui::controls::field(with_caret(&f.eds[0], true), true, true, &ch, us)));
        if taken && !typed.trim().is_empty() {
            body = body.child(div().text_size(px(us * 11.0)).text_color(gpui::rgb(0xD9534F))
                .child(SharedString::from(ui::tf!("fmt_exists", typed.trim()).to_string())));
        }
        crate::form::dialog_ok(&ch, us, 350.0, ui::t!("fmt_new_title"), cx, body, None, !typed.trim().is_empty() && !taken)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A look whose only content is the height of row 1 of the sheet 売上
    fn look(height: f32) -> String {
        let mut b = book::Book::new();
        b.sheets[0].name = "売上".into();
        b.sheets[0].set(book::Pos::new(0, 0), book::Cell::input("x"));
        b.sheets[0].row_height.insert(0, height);
        typeset::booktmpl::write(&typeset::booktmpl::from_book(&b))
    }

    /// A folder with the workbook 台帳.sheet.adoc and two formats (rows 30 and 18 high)
    fn fixture(tag: &str) -> (std::path::PathBuf, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("calc-fmtui-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("書式")).unwrap();
        std::fs::write(dir.join("書式/月次.tmpl.adoc"), look(30.0)).unwrap();
        std::fs::write(dir.join("書式/日報.tmpl.adoc"), look(18.0)).unwrap();
        let mut b = book::Book::new();
        b.sheets[0].name = "売上".into();
        b.sheets[0].set(book::Pos::new(0, 0), book::Cell::input("項目"));
        b.sheets[0].set(book::Pos::new(1, 0), book::Cell::input("りんご"));
        let p = dir.join("台帳.sheet.adoc");
        std::fs::write(&p, typeset::book_adoc::write(&b)).unwrap();
        (dir, p)
    }

    fn h1(this: &Calc) -> Option<f32> {
        this.book.sheets[0].row_height.get(&0).copied()
    }

    /// Choosing puts the look of the format on the workbook as one step of Undo, the save
    /// writes the `:書式:` line (and keeps it on the next save), and 標準 takes the line away.
    #[gpui::test]
    fn choosing_changes_the_look_one_undo_takes_it_back_and_standard_removes_the_line(cx: &mut gpui::TestAppContext) {
        let (dir, p) = fixture("choose");
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _| {
            this.open(p.clone());
            assert!(this.fmt_is_text_book());
            assert_eq!((this.fmt_name().as_str(), h1(this)), ("標準", None));
            // The page lists the formats of the folder, 標準 first
            assert_eq!(bt::format_names(&dir), vec!["標準", "日報", "月次"]);
            this.fmt_choose("月次");
            assert_eq!(this.book.format.as_deref(), Some("月次"));
            assert_eq!(h1(this), Some(30.0), "{}", this.status);
            assert!(this.dirty);
            assert!(this.status.to_string().contains("月次"), "{}", this.status);
            this.fmt_choose("日報");
            assert_eq!(h1(this), Some(18.0));
            // Undo takes back the last choice: the name and the look together
            this.undo_sheet();
            assert_eq!((this.book.format.as_deref(), h1(this)), (Some("月次"), Some(30.0)));
            this.redo_sheet();
            assert_eq!((this.book.format.as_deref(), h1(this)), (Some("日報"), Some(18.0)));
            // A name without a file is refused and nothing changes
            this.fmt_choose("ない");
            assert_eq!(this.book.format.as_deref(), Some("日報"));
            assert!(this.status.to_string().contains("ない"), "{}", this.status);
            this.save_to(p.clone());
            assert!(!this.dirty, "{}", this.status);
        });
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(text.contains(":書式: 日報"), "{text}");
        // The save did not write over the format that is there
        assert_eq!(std::fs::read_to_string(dir.join("書式/日報.tmpl.adoc")).unwrap(), look(18.0));
        let d = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        d.update(cx, |this, _| {
            this.open(p.clone());
            assert_eq!((this.book.format.as_deref(), h1(this)), (Some("日報"), Some(18.0)));
            assert!(this.fmt_line().contains("書式/日報.tmpl.adoc"), "{}", this.fmt_line());
            this.fmt_choose("標準");
            assert_eq!(this.book.format, None);
            this.save_to(p.clone());
        });
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(!text.contains("書式:"), "the line is taken away: {text}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// "New format…" copies the format in use under a new name and uses the copy; a name the
    /// folder has is refused (so is 標準), and OK does nothing while the name is empty or taken.
    #[gpui::test]
    fn a_new_format_is_a_copy_of_the_one_in_use(cx: &mut gpui::TestAppContext) {
        let (dir, p) = fixture("new");
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.open(p.clone());
            this.fmt_choose("月次");
            this.fmt_new_start();
            assert!(matches!(this.form, Some(Form { data: FormData::NewFormat(_), .. })));
            // A taken name leaves the window open
            this.form.as_mut().unwrap().eds[0] = Editor::new("日報");
            this.form_ok(cx);
            assert!(this.form.is_some(), "a taken name is not accepted");
            assert!(this.fmt_name_taken("日報") && this.fmt_name_taken("標準") && !this.fmt_name_taken("週報"));
            this.form.as_mut().unwrap().eds[0] = Editor::new("  ");
            this.form_ok(cx);
            assert!(this.form.is_some(), "an empty name is not accepted");
            this.form.as_mut().unwrap().eds[0] = Editor::new("週報");
            this.form_ok(cx);
            assert!(this.form.is_none());
            assert_eq!(this.book.format.as_deref(), Some("週報"), "{}", this.status);
            assert_eq!(h1(this), Some(30.0), "the copy says the look of the one it came from");
            assert!(this.status.to_string().contains("月次"), "{}", this.status);
        });
        assert_eq!(
            std::fs::read_to_string(dir.join("書式/週報.tmpl.adoc")).unwrap(),
            std::fs::read_to_string(dir.join("書式/月次.tmpl.adoc")).unwrap()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The socket reads and switches the format, lists the folder's formats and copies one;
    /// a workbook that is not a `.sheet.adoc` has none.
    #[gpui::test]
    fn the_socket_reads_and_switches_the_format(cx: &mut gpui::TestAppContext) {
        let (dir, p) = fixture("rpc");
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            let r = crate::rpc::handle(this, r#"{"cmd":"formats"}"#, cx);
            assert!(r.contains("err"), "an unsaved workbook has no folder: {r}");
            this.open(p.clone());
            let r = crate::rpc::handle(this, r#"{"cmd":"format"}"#, cx);
            assert!(r.contains(r#""format":null"#) && r.contains(r#""supported":true"#), "{r}");
            let r = crate::rpc::handle(this, r#"{"cmd":"set_format","name":"月次"}"#, cx);
            assert!(r.contains(r#""ok":true"#), "{r}");
            assert_eq!(h1(this), Some(30.0));
            let r = crate::rpc::handle(this, r#"{"cmd":"format"}"#, cx);
            assert!(r.contains(r#""format":"月次""#) && r.contains("月次.tmpl.adoc"), "{r}");
            let r = crate::rpc::handle(this, r#"{"cmd":"formats"}"#, cx);
            assert!(r.contains(r#"["標準","日報","月次"]"#), "{r}");
            let r = crate::rpc::handle(this, r#"{"cmd":"set_format","name":"ない"}"#, cx);
            assert!(r.contains("err"), "{r}");
            let r = crate::rpc::handle(this, r#"{"cmd":"copy_format","name":"月次-2"}"#, cx);
            assert!(r.contains("月次-2.tmpl.adoc"), "{r}");
            assert_eq!(this.book.format.as_deref(), Some("月次"), "the copy is not switched to");
            let r = crate::rpc::handle(this, r#"{"cmd":"copy_format","name":"月次-2"}"#, cx);
            assert!(r.contains("err"), "an existing name is refused: {r}");
            let r = crate::rpc::handle(this, r#"{"cmd":"set_format","name":""}"#, cx);
            assert!(r.contains(r#""ok":true"#) && this.book.format.is_none(), "{r}");
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Only a `.sheet.adoc` shows File > Format: the list of the File page has the item, and
    /// an xlsx does not.
    #[gpui::test]
    fn only_a_text_workbook_has_the_format_page(cx: &mut gpui::TestAppContext) {
        let (dir, p) = fixture("menu");
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _| {
            let ids = |t: &Calc| t.file_menu().iter().map(|i| i.id).collect::<Vec<_>>();
            assert!(!ids(this).contains(&"f-format"));
            this.open(p.clone());
            let at = ids(this);
            assert!(at.contains(&"f-format"));
            assert_eq!(at.iter().position(|i| *i == "f-format"), at.iter().position(|i| *i == "f-info").map(|i| i + 1));
            this.set_path(Some(dir.join("a.xlsx")));
            assert!(!ids(this).contains(&"f-format"));
        });
        let _ = std::fs::remove_dir_all(&dir);
    }
}

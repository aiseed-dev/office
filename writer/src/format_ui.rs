//! The format of a document on screen: which one the document uses, switching it, making a
//! new one, the variants for the Web and for paper, the line that says which file an export
//! uses, and "Save as template" (DESIGN, "書式を画面で選んで作る", 2026-12-18).
//!
//! The lookup itself lives in the engine (`typeset::theme`); this file only asks it and draws.
//! A format is chosen by the name in the head of the text (`:書式:` of an `.adoc`, `書式:` in the
//! front matter of an `.md`), and the formats of the folder are `書式/名前.toml`.

use crate::dialogs::{Dlg, DlgKind};
use crate::rpanel::Look;
use crate::*;
use typeset::theme as th;

/// The id of the drop-down list of formats in `rp_combo`
pub(crate) const MENU: &str = "fmt-menu";
/// The name of the format a document without a name uses
pub(crate) const STANDARD_NAME: &str = th::STANDARD;

impl Writer {
    /// Whether the document is a Markdown file (it keeps the name of its format in the front
    /// matter)
    pub(crate) fn fmt_is_md(&self) -> bool {
        self.is_new_md()
            || self
                .path
                .as_ref()
                .and_then(|p| p.extension())
                .is_some_and(|e| crate::doc::is_md_ext(&e.to_string_lossy()))
    }

    /// Whether the document is an `.adoc` edited as text beside its pages: the format is chosen
    /// by changing the `:書式:` line of the text
    pub(crate) fn fmt_in_text(&self) -> bool {
        self.code.as_ref().is_some_and(|c| !c.pages_only)
            && self.path.as_ref().and_then(|p| p.extension()).is_some_and(|e| {
                let e = e.to_string_lossy().to_ascii_lowercase();
                e == "adoc" || e == "asciidoc" || e == "asc"
            })
    }

    /// The name of the format the document uses, `標準` when it names none
    pub(crate) fn fmt_name(&self) -> String {
        self.format_name_now().unwrap_or_else(|| th::STANDARD.to_string())
    }

    /// The folder whose `書式/` the document looks in and writes to
    pub(crate) fn fmt_dir(&self) -> Option<PathBuf> {
        self.template_dir()
    }

    /// What to tell about the file the format is read from, when it is not the folder's own
    pub(crate) fn fmt_note(&self) -> Option<String> {
        let config = ui::settings::dir();
        match &self.tmpl_path {
            None if th::find_standard(&config).is_some() => Some(ui::t!("fmt_note_machine").to_string()),
            None => Some(ui::t!("fmt_note_builtin").to_string()),
            Some(p) if p.starts_with(&config) => Some(ui::t!("fmt_note_shared").to_string()),
            _ => None,
        }
    }

    /// A short name of a format file for the screen: `書式/通知文.toml`, `共通の書式/通知文.toml`
    pub(crate) fn fmt_file_label(&self, at: &std::path::Path) -> String {
        let file = at.file_name().unwrap_or_default().to_string_lossy().to_string();
        if at.starts_with(ui::settings::dir()) {
            format!("{}/{file}", ui::t!("fmt_shared_dir"))
        } else {
            format!("{}/{file}", th::FORMAT_DIR)
        }
    }

    /// The line that says which format file an export for `purpose` (`web` or `印刷`) uses:
    /// `書式/通知文-web.toml`, or the file of the format with a note that there is no variant
    pub(crate) fn fmt_use_line(&self, purpose: &str) -> String {
        if !self.native {
            return ui::t!("fmt_line_none").to_string();
        }
        let dirs: Vec<PathBuf> = self.fmt_dir().into_iter().collect();
        let refs: Vec<&std::path::Path> = dirs.iter().map(|d| d.as_path()).collect();
        let config = ui::settings::dir();
        let named = self.format_name_now();
        let name = named.as_deref();
        if let Some(at) = th::find_format(&refs, name, Some(purpose), &config) {
            return ui::tf!("fmt_line_uses", self.fmt_file_label(&at)).to_string();
        }
        let kind = if purpose == "web" { ui::t!("fmt_variant_web") } else { ui::t!("fmt_variant_print") };
        match th::find_format(&refs, name, None, &config) {
            Some(at) => ui::tf!("fmt_line_no_variant", self.fmt_file_label(&at), kind).to_string(),
            None => ui::tf!("fmt_line_builtin", kind).to_string(),
        }
    }

    // ---- switching ------------------------------------------------------------------------

    /// The rows of the list of formats: the formats of this folder (`標準` first), a line, the
    /// shared formats the folder does not have, a line, and "New format…". The one in use has
    /// a check.
    pub(crate) fn fmt_menu_rows(&self) -> Vec<ui::menu::Item> {
        use ui::menu::Item;
        let now = self.fmt_name();
        let mut here = match self.fmt_dir() {
            Some(d) => th::folder_format_names(&d),
            None => vec![th::STANDARD.to_string()],
        };
        let shared: Vec<String> = th::shared_format_names().into_iter().filter(|n| !here.contains(n)).collect();
        // A name the document gives that no file has is still shown, so that the check has a place
        if !here.contains(&now) && !shared.contains(&now) {
            here.push(now.clone());
        }
        let mut rows: Vec<Item> = here.iter().map(|n| Item::new(format!("fmt:{n}"), n.clone()).checked(*n == now)).collect();
        if !shared.is_empty() {
            rows.push(Item::separator());
            rows.extend(shared.iter().map(|n| Item::new(format!("fmt:{n}"), n.clone()).checked(*n == now)));
        }
        rows.push(Item::separator());
        rows.push(Item::new("fmt-new", ui::t!("fmt_new_item")));
        rows
    }

    /// A row of the list was pressed
    pub(crate) fn fmt_pick(&mut self, id: &str) {
        self.rp_combo = None;
        if id == "fmt-new" {
            self.fmt_new_start();
        } else if let Some(name) = id.strip_prefix("fmt:") {
            self.fmt_choose(name);
        }
    }

    /// [`Self::fmt_choose`] for the text view: the `:書式:` line of the text is added, replaced or
    /// removed as one step of undo, and the pages are made again
    fn fmt_choose_in_text(&mut self, name: &str) {
        if name == self.fmt_name() {
            return;
        }
        self.flush_target();
        self.checkpoint(false);
        let old = self.ed.text().to_string();
        let new = typeset::adoc::set_format_in_text(&old, (name != th::STANDARD).then_some(name));
        let prefix = old.bytes().zip(new.bytes()).take_while(|(a, b)| a == b).count();
        let cur = self.ed.cursor();
        let mut at = if cur > prefix { (cur + new.len()).saturating_sub(old.len()).max(prefix) } else { cur };
        at = at.min(new.len());
        while !new.is_char_boundary(at) {
            at -= 1;
        }
        self.ed = Editor::new(&new);
        self.ed.move_to(at, false);
        self.flush_target();
        self.relayout_keep();
        self.dirty = true;
        self.status = ui::tf!("fmt_chosen", name).into();
    }

    /// Makes the document use the format `name` (`標準`: no name). The name goes into the head
    /// of the text, the format is read again and the pages are laid out again. One step of
    /// undo takes it back.
    pub(crate) fn fmt_choose(&mut self, name: &str) {
        if self.fmt_in_text() {
            self.fmt_choose_in_text(name);
            return;
        }
        if !self.native {
            self.status = ui::t!("adoc_form_format_given").into();
            return;
        }
        if self.code.is_some() {
            return;
        }
        if name == self.fmt_name() {
            return;
        }
        self.flush_target();
        self.checkpoint(false);
        let md = self.fmt_is_md();
        self.doc.set_format_name((name != th::STANDARD).then_some(name), md);
        self.dirty = true;
        self.reload_template();
        self.status = ui::tf!("fmt_chosen", name).into();
    }

    // ---- making ---------------------------------------------------------------------------

    /// Opens the window "Create new format" (the name of the new format; it is a copy of the
    /// one in use)
    pub(crate) fn fmt_new_start(&mut self) {
        if !self.native && !self.fmt_in_text() {
            self.status = ui::t!("adoc_form_format_given").into();
            return;
        }
        if self.fmt_dir().is_none() {
            self.status = ui::t!("not_file_yet_save_first").into();
            return;
        }
        let mut d = Dlg::new(DlgKind::NewFormat);
        d.s.insert("s-fname", String::new());
        self.rp_combo = None;
        self.dlg_pos = None;
        self.dlg = Some(d);
        self.rp_begin("s-fname");
    }

    /// OK of the window: copies the format in use under the name and switches to the copy
    pub(crate) fn fmt_new_apply(&mut self, name: &str) {
        let name = name.trim();
        let Some(dir) = self.fmt_dir() else {
            self.status = ui::t!("not_file_yet_save_first").into();
            return;
        };
        if name.is_empty() {
            return;
        }
        if th::find_in_folder(&dir, Some(name), None).is_some() {
            self.status = ui::tf!("fmt_exists", name).into();
            return;
        }
        let from = self.fmt_name();
        match th::copy_format(&dir, &from, name) {
            Ok(_) => {
                self.fmt_choose(name);
                self.status = ui::tf!("fmt_made", name, from).into();
            }
            Err(e) => self.status = ui::tf!("cant_write_template", e).into(),
        }
    }

    /// The formats of the folder with the variants each has: `(name, [web, 印刷])` as
    /// `(name, has web, has print)`
    pub(crate) fn fmt_folder_list(&self) -> Vec<(String, bool, bool)> {
        let Some(dir) = self.fmt_dir() else { return Vec::new() };
        th::folder_format_names(&dir)
            .into_iter()
            .map(|n| {
                let v = th::format_variants(&dir, &n);
                let (w, p) = (v.iter().any(|x| x == "web"), v.iter().any(|x| x == "印刷"));
                (n, w, p)
            })
            .collect()
    }

    /// Makes the variant of the format `name` for `purpose` (`web` or `印刷`) in the folder
    pub(crate) fn fmt_make_variant(&mut self, name: &str, purpose: &str) {
        let Some(dir) = self.fmt_dir() else {
            self.status = ui::t!("not_file_yet_save_first").into();
            return;
        };
        match th::make_variant(&dir, name, purpose) {
            Ok(at) => {
                self.status = ui::tf!("fmt_variant_made", self.fmt_file_label(&at)).into();
                // The variant of the format in use may change what an export uses
                self.relayout_keep();
            }
            Err(e) => self.status = ui::tf!("cant_write_template", e).into(),
        }
    }

    // ---- drawing --------------------------------------------------------------------------

    /// The row "Format: <name>" at the top of the styles of the right panel, with the list that
    /// opens under it, and a line that says when the format is not a file of the folder
    pub(crate) fn fmt_row(&self, cx: &mut Context<Self>, look: &Look, with_note: bool) -> gpui::Div {
        let (c, us) = (look.c, look.us);
        let open = self.rp_combo == Some(MENU);
        let mut field = div().relative().flex_1().min_w(px(0.0)).child(ui::controls::combo(
            "fmt-combo",
            self.fmt_name(),
            open,
            true,
            &c,
            us,
            cx,
            |t: &mut Writer, _| {
                t.rp_commit();
                t.rp_combo = if t.rp_combo == Some(MENU) { None } else { Some(MENU) };
            },
        ));
        if open {
            let rows = self.fmt_menu_rows();
            let list = ui::menu::menu("fmt-list", &rows, None, &c, us, cx, |v: &mut Writer, row, _, _| v.fmt_pick(row), |_, _, _| {});
            field = field.child(
                gpui::deferred(
                    div().absolute().left(px(0.0)).top(px(us * (ui::theme::size::CONTROL_H + 2.0))).w_full().occlude().child(
                        div().id("fmt-scroll").max_h(px(us * 280.0)).overflow_y_scroll().child(list),
                    ),
                )
                .with_priority(2),
            );
        }
        let mut col = div().flex().flex_col().gap(px(us * 3.0)).mb(px(us * 4.0)).child(
            div().flex().flex_row().items_center().gap(px(us * 8.0))
                .child(div().flex_none().text_size(px(us * 11.0)).font_weight(gpui::FontWeight::BOLD).text_color(c.text).child(ui::t!("fmt_label")))
                .child(field),
        );
        if let Some(n) = self.fmt_note().filter(|_| with_note) {
            col = col.child(div().text_size(px(us * 10.5)).text_color(c.text3).child(SharedString::from(n)));
        }
        col
    }

    /// The bar above the pages of the text view: the same row "Format: <name>" as the styles of
    /// the right panel, with the same list
    pub(crate) fn fmt_bar(&self, cx: &mut Context<Self>) -> gpui::Div {
        let look = self.rp_look(self.dark);
        let us = look.us;
        div().flex_none().w_full().px(px(us * 10.0)).pt(px(us * 6.0)).bg(look.c.toolbar).child(self.fmt_row(cx, &look, false))
    }

    /// The list of formats on the File page "Format": the name, a check on the one in use, the
    /// variants that exist, and the buttons that make the missing ones
    pub(crate) fn fmt_page_list(&self, cx: &mut Context<Self>, fg: gpui::Rgba, dim: gpui::Rgba, accent: gpui::Rgba, hover: gpui::Rgba, edge: gpui::Rgba) -> gpui::Div {
        let us = self.ui_scale;
        let mut col = div().flex().flex_col().gap(px(us * 6.0));
        let list = self.fmt_folder_list();
        if list.is_empty() {
            return col.child(div().text_color(dim).child(ui::t!("fmt_page_no_folder")));
        }
        let now = self.fmt_name();
        let button = |id: String, label: &str| {
            div().id(SharedString::from(id)).px_2().py_0p5().rounded_sm().cursor_pointer()
                .border_1().border_color(accent).text_color(accent).text_size(px(us * 11.5))
                .hover(move |s| s.bg(hover))
                .child(SharedString::from(label.to_string()))
        };
        for (name, web, print) in list {
            let on = name == now;
            let mut row = div().flex().flex_row().items_center().gap(px(us * 10.0)).px_2().py_1()
                .border_1().border_color(edge).rounded_sm()
                .child({
                    // The check and the name: pressing them makes the document use this format
                    let n = name.clone();
                    div().id(SharedString::from(format!("fmt-use-{name}"))).flex().flex_row().items_center().gap(px(us * 10.0)).cursor_pointer()
                        .child(div().w(px(us * 16.0)).flex_none().when(on, |d| d.child(ui::glyph::glyph(ui::glyph::Glyph::Check, us * 16.0, accent))))
                        .child(div().w(px(us * 150.0)).flex_none().text_color(fg).child(SharedString::from(name.clone())))
                        .on_click(cx.listener(move |t, _, _, cx| {
                            t.fmt_choose(&n);
                            cx.notify()
                        }))
                });
            let kinds: Vec<&str> = [(web, ui::t!("fmt_variant_web")), (print, ui::t!("fmt_variant_print"))]
                .into_iter().filter(|(has, _)| *has).map(|(_, l)| l).collect();
            row = row.child(div().w(px(us * 120.0)).flex_none().text_size(px(us * 11.5)).text_color(dim).child(SharedString::from(kinds.join("・"))));
            if !web {
                let n = name.clone();
                row = row.child(button(format!("fmt-web-{name}"), ui::t!("fmt_make_web")).on_click(cx.listener(move |t, _, _, cx| {
                    t.fmt_make_variant(&n, "web");
                    cx.notify()
                })));
            }
            if !print {
                let n = name.clone();
                row = row.child(button(format!("fmt-print-{name}"), ui::t!("fmt_make_print")).on_click(cx.listener(move |t, _, _, cx| {
                    t.fmt_make_variant(&n, "印刷");
                    cx.notify()
                })));
            }
            col = col.child(row);
        }
        col
    }

    /// What is typed in the text box `key` of the window that is open (the box being typed in,
    /// or the value kept)
    pub(crate) fn dlg_typed(&self, key: &'static str) -> String {
        if self.rp_field == Some(key) {
            self.rp_ed.text().to_string()
        } else {
            self.dlg_text_value(key)
        }
    }

    /// Whether the folder has a format of this name already
    pub(crate) fn fmt_name_taken(&self, name: &str) -> bool {
        let name = name.trim();
        self.fmt_dir().is_some_and(|d| th::find_in_folder(&d, Some(name), None).is_some() || th::format_file(&d, name, None).exists())
    }

    /// The window "Create new format": the width and the shape of Euro-Office's "Create new
    /// style" (350 px, a field with a label above it, OK and Cancel)
    pub(crate) fn dlg_new_format_window(&self, cx: &mut Context<Self>, look: &Look) -> gpui::Div {
        let typed = self.dlg_typed("s-fname");
        let mut b = div().flex().flex_col().gap(px(look.us * 4.0)).pt(px(look.us * 4.0))
            .child(look.dlabel(ui::t!("fmt_name_label")))
            .child(self.rp_text_field(cx, look, "s-fname").h(px(look.us * 22.0)));
        if self.fmt_name_taken(&typed) {
            b = b.child(div().text_size(px(look.us * 11.0)).text_color(gpui::rgb(0xD9534F)).child(SharedString::from(ui::tf!("fmt_exists", typed.trim()).to_string())));
        }
        self.dlg_window_pub(cx, look, ui::t!("fmt_new_title"), 350.0, 160.0, b)
    }

    // ---- Save as template -----------------------------------------------------------------

    /// Opens the window of "Save as template"
    pub(crate) fn tpl_save_start(&mut self) {
        if self.view_only {
            self.status = self.protection_message().into();
            return;
        }
        let mut d = Dlg::new(DlgKind::SaveTemplate);
        d.s.insert("s-tname", String::new());
        d.n.insert("d-tplace", 0.0);
        self.rp_combo = None;
        self.dlg_pos = None;
        self.dlg = Some(d);
        self.rp_begin("s-tname");
    }

    /// The window of "Save as template": the name, and where it is kept (this folder, or the
    /// templates folder of the settings that every folder sees)
    pub(crate) fn dlg_template_window(&self, cx: &mut Context<Self>, look: &Look) -> gpui::Div {
        let (c, us) = (look.c, look.us);
        let place = self.dn("d-tplace");
        let seg = |id: &'static str, label: &str, w: f32, on: bool, left: bool, v: f32, cx: &mut Context<Self>| {
            let d = div().id(id).w(px(us * w)).h(px(us * 22.0)).flex().items_center().justify_center()
                .border_1().border_color(c.control_border).text_size(px(us * 11.0)).text_color(c.text).cursor_pointer()
                .bg(if on { c.pressed } else { c.toolbar }).hover(move |s| s.bg(if on { c.pressed } else { c.hover }))
                .child(SharedString::from(label.to_string()))
                .on_click(cx.listener(move |t, _, _, cx| {
                    if let Some(d) = t.dlg.as_mut() {
                        d.n.insert("d-tplace", v);
                    }
                    cx.notify()
                }));
            if left { d.rounded_l(px(2.0)) } else { d.rounded_r(px(2.0)) }
        };
        let b = div().flex().flex_col().gap(px(us * 6.0)).pt(px(us * 4.0))
            .child(look.dlabel(ui::t!("fmt_name_label")))
            .child(self.rp_text_field(cx, look, "s-tname").h(px(us * 22.0)))
            .child(div().h(px(us * 4.0)))
            .child(look.dlabel(ui::t!("tpl_place")))
            .child(div().flex().flex_row()
                .child(seg("tpl-here", ui::t!("tpl_here"), 130.0, place < 0.5, true, 0.0, cx))
                .child(seg("tpl-shared", ui::t!("tpl_shared"), 130.0, place > 0.5, false, 1.0, cx)));
        self.dlg_window_pub(cx, look, ui::t!("save_as_template"), 350.0, 210.0, b)
    }

    /// OK of "Save as template": writes the text of the document, in its own form (`.adoc`, or
    /// `.md` for a Markdown file), as `テンプレート/<name>.adoc` of the folder or of the
    /// settings. A template of the settings gets a copy of its format in the shared `書式`.
    pub(crate) fn tpl_save_apply(&mut self, name: &str, shared: bool) {
        let name = name.trim().trim_end_matches(".adoc").trim_end_matches(".md");
        if name.is_empty() || name.contains(['/', '\\']) {
            self.status = ui::tf!("tpl_bad_name", name).into();
            return;
        }
        self.flush_target();
        let md = self.fmt_is_md();
        let ext = if md { "md" } else { "adoc" };
        let base = if shared {
            ui::template::user_dir()
        } else {
            match self.fmt_dir() {
                Some(d) => d.join(ui::template::FOLDER),
                None => {
                    self.status = ui::t!("not_file_yet_save_first").into();
                    return;
                }
            }
        };
        let file = base.join(format!("{name}.{ext}"));
        if file.exists() {
            self.status = ui::tf!("tpl_exists", file.display()).into();
            return;
        }
        // The format that goes with it: a shared template needs it in the shared folder
        let config = ui::settings::dir();
        let named = self.format_name_now().filter(|n| n != th::STANDARD);
        let mut copy_from: Option<(String, PathBuf)> = None;
        if shared {
            if let Some(n) = &named {
                let now = self.tmpl_path.clone();
                let shared_has = th::find_shared(&config, n, None);
                match (&shared_has, &now) {
                    // The document already reads the shared format of that name
                    (Some(s), Some(p)) if s == p => {}
                    (Some(_), _) => {
                        self.status = ui::tf!("tpl_format_clash", n).into();
                        return;
                    }
                    (None, Some(p)) => copy_from = Some((n.clone(), p.clone())),
                    (None, None) => {}
                }
            }
        }
        let text = if md { typeset::md::write(&self.doc).0 } else { typeset::adoc::write_with_notes(&self.doc).0 };
        let written = std::fs::create_dir_all(&base).and_then(|_| std::fs::write(&file, text));
        if let Err(e) = written {
            self.status = ui::tf!("cant_save", e.to_string()).into();
            return;
        }
        if let Some((n, src)) = copy_from {
            if let Err(e) = th::put_copy_as(&config, &n, &src, &config) {
                self.status = ui::tf!("cant_write_template", e).into();
                return;
            }
        }
        self.status = ui::tf!("tpl_saved", name, base.display()).into();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fdir(dir: &std::path::Path) -> PathBuf {
        let d = dir.join("書式");
        let _ = std::fs::create_dir_all(&d);
        d
    }

    fn h1(this: &Writer) -> Option<f32> {
        let c = typeset::theme::compose(&this.doc, &this.tmpl);
        let ps: Vec<_> = c.paragraphs().collect();
        ps[0].runs[0].size_pt
    }

    /// A folder with two formats (a heading of 21 pt and of 33 pt) and the two kinds of document
    fn fixture(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("writer-fmtui-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::write(fdir(&dir).join("標準.toml"), "[スタイル.見出し1]\n大きさ = 21\n").unwrap();
        std::fs::write(fdir(&dir).join("報告書.toml"), "[スタイル.見出し1]\n大きさ = 33\n").unwrap();
        std::fs::write(dir.join("通知.adoc"), "== 見出し\n\n本文。\n").unwrap();
        std::fs::write(dir.join("通知.md"), "# 見出し\n\n本文。\n").unwrap();
        dir
    }

    /// In the text view of an `.adoc` the choice edits the `:書式:` line of the text as one step
    /// of undo, keeps the rest of the text, and the pages are made with the format chosen.
    #[gpui::test]
    fn in_the_text_view_the_choice_edits_the_format_line_and_undo_takes_it_back(cx: &mut gpui::TestAppContext) {
        let dir = fixture("text");
        let src = dir.join("報告.adoc");
        let text = "= 月次報告\n\n== お知らせ\n\n次のとおりです。\n";
        std::fs::write(&src, text).unwrap();
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            this.code_open = true;
            this.open(src.clone());
            assert!(this.code.is_some() && this.fmt_in_text(), "{}", this.status);
            assert_eq!(this.fmt_name(), "標準");
            let h = |this: &Writer| {
                let pv = crate::code::make_pages(this.job_now().expect("parses")).expect("pages");
                pv.pages[0].0.pieces.iter().map(|p| p.size_pt).fold(0.0f32, f32::max)
            };
            let before = h(this);
            this.fmt_pick("fmt:報告書");
            assert_eq!(this.ed.text(), "= 月次報告\n:書式: 報告書\n\n== お知らせ\n\n次のとおりです。\n");
            assert_eq!(this.fmt_name(), "報告書");
            assert!(this.dirty);
            assert_eq!(this.file_text(), this.ed.text());
            assert!(h(this) != before, "the pages did not change with the format");
            // One step of undo takes the line away again
            this.acted = false;
            this.undo_step();
            assert_eq!(this.ed.text(), text);
            assert_eq!(this.fmt_name(), "標準");
            // 標準 removes the line
            this.acted = false;
            this.fmt_pick("fmt:報告書");
            this.acted = false;
            this.fmt_pick("fmt:標準");
            assert_eq!(this.ed.text(), text);
            // A new format is a copy of the one in use and is chosen
            this.acted = false;
            this.fmt_new_apply("連絡");
            assert!(dir.join("書式/連絡.toml").exists());
            assert!(this.ed.text().contains(":書式: 連絡\n"));
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A new Markdown document (the Markdown tile of the home page) has no file and saves as
    /// `.md`; its format goes into the front matter.
    #[gpui::test]
    fn a_new_markdown_document_keeps_its_format_in_the_front_matter(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            assert!(!this.is_new_md());
            this.make_md();
            assert!(this.is_new_md() && this.fmt_is_md());
            this.doc.set_format_name(Some("通知文"), true);
            assert_eq!(this.fmt_name(), "通知文");
            this.new_doc();
            assert!(!this.is_new_md());
        });
    }

    /// The list under the row "Format": this folder's formats first (`標準` on top, the one in
    /// use checked), then a line, the shared ones, a line and "New format…"
    #[gpui::test]
    fn the_list_has_the_folder_then_the_shared_formats_then_new(cx: &mut gpui::TestAppContext) {
        let dir = fixture("list");
        let shared = ui::settings::dir().join("書式");
        std::fs::create_dir_all(&shared).unwrap();
        std::fs::write(shared.join("共通の物.toml"), "[スタイル.見出し1]\n大きさ = 40\n").unwrap();
        std::fs::write(shared.join("報告書.toml"), "[スタイル.見出し1]\n大きさ = 41\n").unwrap();
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            this.open(dir.join("通知.adoc"));
            let rows = this.fmt_menu_rows();
            let ids: Vec<String> = rows.iter().map(|r| r.id.to_string()).collect();
            let pos = |s: &str| ids.iter().position(|i| i == s).unwrap_or_else(|| panic!("no {s} in {ids:?}"));
            assert_eq!(pos("fmt:標準"), 0, "{ids:?}");
            assert!(pos("fmt:報告書") < pos("fmt:共通の物"), "{ids:?}");
            // A shared format the folder has too is listed once, among the folder's
            assert_eq!(ids.iter().filter(|i| *i == "fmt:報告書").count(), 1);
            assert_eq!(ids.last().map(String::as_str), Some("fmt-new"));
            assert!(rows[0].checked, "the format in use has the check");
            assert!(!rows[pos("fmt:報告書")].checked);
        });
        let _ = std::fs::remove_file(shared.join("共通の物.toml"));
        let _ = std::fs::remove_file(shared.join("報告書.toml"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Choosing a format writes the name into the head, reads the format again, and one step of
    /// undo takes it back (an `.adoc` and an `.md`); `標準` takes the name away again.
    #[gpui::test]
    fn choosing_a_format_changes_the_look_and_undo_takes_it_back(cx: &mut gpui::TestAppContext) {
        let dir = fixture("choose");
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            for (file, md) in [("通知.adoc", false), ("通知.md", true)] {
                this.open(dir.join(file));
                assert_eq!(h1(this), Some(21.0), "{file}: the standard of the folder");
                assert_eq!(this.fmt_name(), "標準");
                this.fmt_pick("fmt:報告書");
                assert_eq!(this.format_name_now().as_deref(), Some("報告書"), "{file}");
                assert_eq!(h1(this), Some(33.0), "{file}: the format is not read again");
                assert!(this.dirty);
                // Saved, the head names it
                this.save_to(dir.join(file));
                let text = std::fs::read_to_string(dir.join(file)).unwrap();
                if md {
                    assert!(text.starts_with("---\n書式: 報告書\n---\n"), "{text}");
                } else {
                    assert!(text.contains(":書式: 報告書"), "{text}");
                }
                // The name is read back when the file is opened again
                this.open(dir.join(file));
                assert_eq!(this.fmt_name(), "報告書", "{file}");
                assert_eq!(h1(this), Some(33.0));
                // Undo: the name and the look come back together
                // (a press of the mouse starts a new step of undo)
                this.acted = false;
                this.fmt_pick("fmt:標準");
                assert_eq!(this.fmt_name(), "標準");
                this.undo_step();
                assert_eq!(this.fmt_name(), "報告書", "{file}: undo");
                assert_eq!(h1(this), Some(33.0), "{file}: undo reads the format again");
                this.redo_step();
                assert_eq!(this.fmt_name(), "標準", "{file}: redo");
                assert_eq!(h1(this), Some(21.0));
                // 標準 takes the name away (an .md loses its front matter)
                assert_eq!(this.format_name_now(), None);
                this.save_to(dir.join(file));
                let text = std::fs::read_to_string(dir.join(file)).unwrap();
                assert!(!text.contains("書式"), "{file}: {text}");
            }
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// "New format…" copies the format in use under a new name and switches to it; a name that
    /// exists is refused.
    #[gpui::test]
    fn a_new_format_is_a_copy_of_the_one_in_use(cx: &mut gpui::TestAppContext) {
        let dir = fixture("new");
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            this.open(dir.join("通知.adoc"));
            this.fmt_pick("fmt-new");
            assert_eq!(this.dlg.as_ref().map(|d| d.kind), Some(DlgKind::NewFormat));
            // The name of an existing format greys OK
            this.rp_field = None;
            this.dlg_set_text("s-fname", "報告書".into());
            assert!(!this.dlg_can_ok());
            this.dlg_set_text("s-fname", "案内".into());
            assert!(this.dlg_can_ok());
            this.dlg_ok();
            assert!(this.dlg.is_none());
            assert!(fdir(&dir).join("案内.toml").is_file(), "{}", this.status);
            assert_eq!(this.fmt_name(), "案内");
            assert_eq!(h1(this), Some(21.0), "the copy has the look it was made from");
            // The refusal also holds when the function is called directly
            let before = std::fs::read_to_string(fdir(&dir).join("報告書.toml")).unwrap();
            this.fmt_new_apply("報告書");
            assert_eq!(std::fs::read_to_string(fdir(&dir).join("報告書.toml")).unwrap(), before);
            assert_eq!(this.fmt_name(), "案内");
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The page lists the formats with their variants, and the buttons make the missing ones;
    /// the line under the downloads says which file is used.
    #[gpui::test]
    fn the_variants_are_made_and_the_export_line_names_the_file(cx: &mut gpui::TestAppContext) {
        let dir = fixture("variants");
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            this.open(dir.join("通知.adoc"));
            this.fmt_pick("fmt:報告書");
            let list = this.fmt_folder_list();
            assert_eq!(list.iter().find(|(n, _, _)| n == "報告書"), Some(&("報告書".to_string(), false, false)));
            assert!(this.fmt_use_line("web").contains("書式/報告書.toml") && this.fmt_use_line("web").contains(ui::t!("fmt_variant_web")), "{}", this.fmt_use_line("web"));
            this.fmt_make_variant("報告書", "web");
            assert!(fdir(&dir).join("報告書-web.toml").is_file(), "{}", this.status);
            assert!(this.fmt_use_line("web").contains("報告書-web.toml"), "{}", this.fmt_use_line("web"));
            assert!(!this.fmt_use_line("印刷").contains("-web"), "{}", this.fmt_use_line("印刷"));
            assert_eq!(this.fmt_folder_list().iter().find(|(n, _, _)| n == "報告書").map(|(_, w, p)| (*w, *p)), Some((true, false)));
            this.fmt_make_variant("報告書", "印刷");
            assert!(this.fmt_use_line("印刷").contains("報告書-印刷.toml"));
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// "Save as template" writes the document in its own form, with the name of the format; a
    /// shared template gets its format in the shared folder, and a clash is refused.
    #[gpui::test]
    fn save_as_template_writes_the_text_and_the_shared_format(cx: &mut gpui::TestAppContext) {
        let dir = fixture("tpl");
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            this.open(dir.join("通知.adoc"));
            this.fmt_pick("fmt:報告書");
            this.tpl_save_apply("お知らせ", false);
            let t = std::fs::read_to_string(dir.join("テンプレート/お知らせ.adoc")).unwrap();
            assert!(t.contains(":書式: 報告書") && t.contains("本文。"), "{t}");
            // It is listed as a template of the folder
            assert!(this.template_list().iter().any(|p| p.ends_with("テンプレート/お知らせ.adoc")));
            // Not twice
            this.tpl_save_apply("お知らせ", false);
            assert!(this.status.contains("お知らせ.adoc"), "{}", this.status);
            // Shared: the format goes to the shared folder, and a clash is refused
            let name = format!("報告書{}", std::process::id());
            std::fs::copy(fdir(&dir).join("報告書.toml"), fdir(&dir).join(format!("{name}.toml"))).unwrap();
            this.fmt_pick(&format!("fmt:{name}"));
            let shared_name = format!("共通{}", std::process::id());
            this.tpl_save_apply(&shared_name, true);
            let shared = ui::settings::dir().join("書式").join(format!("{name}.toml"));
            assert!(shared.is_file(), "{}", this.status);
            let tmpl_dir = ui::template::user_dir();
            assert!(tmpl_dir.join(format!("{shared_name}.adoc")).is_file());
            // The folder's format of that name is another one now: the shared one clashes
            std::fs::write(fdir(&dir).join(format!("{name}.toml")), "[スタイル.見出し1]\n大きさ = 50\n").unwrap();
            this.reload_template();
            let other = format!("別{}", std::process::id());
            this.tpl_save_apply(&other, true);
            assert!(!tmpl_dir.join(format!("{other}.adoc")).exists(), "a clash was written");
            let _ = std::fs::remove_file(&shared);
            let _ = std::fs::remove_file(tmpl_dir.join(format!("{shared_name}.adoc")));
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Layout > Colors on an `.adoc` writes the colours into the format and leaves the text
    /// unpainted.
    #[gpui::test]
    fn the_colour_scheme_of_an_adoc_goes_into_the_format(cx: &mut gpui::TestAppContext) {
        let dir = fixture("colour");
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            this.open(dir.join("通知.adoc"));
            this.theme = 0;
            this.run_cmd("colorschemas", cx);
            let toml = std::fs::read_to_string(fdir(&dir).join("標準.toml")).unwrap();
            assert!(toml.contains("[スタイル.見出し1]") && toml.contains("色 = \"165E83\""), "{toml}");
            assert!(this.doc.paragraphs().all(|p| p.runs.iter().all(|r| r.fmt.color.is_none())), "the text was painted");
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Saving a Markdown file into another folder goes through the same question as an `.adoc`,
    /// and a Markdown file with a name gets the copy of its format.
    #[gpui::test]
    fn a_markdown_file_asks_about_a_format_of_the_same_name(cx: &mut gpui::TestAppContext) {
        let dir = fixture("mdask");
        let other = dir.join("別");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(fdir(&other).join("報告書.toml"), "[スタイル.見出し1]\n大きさ = 45\n").unwrap();
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            this.open(dir.join("通知.md"));
            this.fmt_pick("fmt:報告書");
            this.save_to(other.join("x.md"));
            assert!(this.fmt_ask.is_some(), "not asked: {}", this.status);
            assert!(!other.join("x.md").exists());
            this.format_answer(Some(true));
            let text = std::fs::read_to_string(other.join("x.md")).unwrap();
            assert!(text.contains("書式: 報告書-2"), "{text}");
            assert!(fdir(&other).join("報告書-2.toml").is_file());
            // A folder with no such format gets a copy
            let empty = dir.join("空");
            std::fs::create_dir_all(&empty).unwrap();
            this.open(dir.join("通知.md"));
            this.fmt_pick("fmt:報告書");
            this.save_to(empty.join("y.md"));
            assert!(fdir(&empty).join("報告書.toml").is_file(), "no copy: {}", this.status);
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The socket reads and switches the format, and writes a Web page
    #[cfg(unix)]
    #[gpui::test]
    fn the_socket_reads_and_switches_the_format(cx: &mut gpui::TestAppContext) {
        let dir = fixture("rpc");
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            this.open(dir.join("通知.adoc"));
            let r = crate::rpc::handle(this, r#"{"cmd":"format"}"#);
            assert!(r.contains("\"format\":null"), "{r}");
            let r = crate::rpc::handle(this, r#"{"cmd":"set_format","name":"報告書"}"#);
            assert!(r.contains("\"ok\":true"), "{r}");
            let r = crate::rpc::handle(this, r#"{"cmd":"format"}"#);
            assert!(r.contains("\"format\":\"報告書\"") && r.contains("報告書.toml"), "{r}");
            assert_eq!(h1(this), Some(33.0));
            let out = dir.join("out.html");
            let r = crate::rpc::handle(this, &format!("{{\"cmd\":\"export\",\"out\":{:?}}}", out.display().to_string()));
            assert!(r.contains("\"ok\":true"), "{r}");
            assert!(std::fs::read_to_string(&out).unwrap().contains("<html"));
            let r = crate::rpc::handle(this, r#"{"cmd":"set_format","name":""}"#);
            assert!(r.contains("\"ok\":true"));
            assert_eq!(this.format_name_now(), None);
        });
        let _ = std::fs::remove_dir_all(&dir);
    }
}

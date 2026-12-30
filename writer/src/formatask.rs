//! Save As into a folder that already has a format of the same name (DESIGN, "別のフォルダーへ
//! 保存したときの書式").
//!
//! A document that names a format (`:書式: 名前`) is saved with a copy of that format in the
//! `書式` folder of the folder it is saved into. When that folder already has a format of the
//! same name:
//!
//! - with the same look: nothing is done;
//! - with another look: the save waits and asks. "Use this folder's format" copies nothing, and the
//!   document takes the look of the folder. "Copy under another name" copies the format as
//!   `<name>-2` (`-3`, ...) and rewrites the `:書式:` line of the document to that name. There is
//!   no choice that overwrites the format of the folder, because that would change every other
//!   document of the folder.

use super::*;
use crate::doc::{is_md_ext, is_native_ext};

/// A save that waits for the answer to the question above
#[derive(Clone, Debug)]
pub(crate) struct FormatAsk {
    /// Where the document is to be saved
    pub(crate) path: PathBuf,
    /// The name of the format
    pub(crate) name: String,
    /// The file of the format the document sees now (what a copy is made from)
    pub(crate) source: PathBuf,
}

/// The byte range of the value of the `:書式:` line (or the old `:template:` and `:テンプレート:`)
/// in the head of an AsciiDoc text. The head ends at the first blank line.
pub(crate) fn format_value_range(text: &str) -> Option<std::ops::Range<usize>> {
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let body = line.trim_end_matches(['\n', '\r']);
        if body.trim().is_empty() {
            return None;
        }
        if let Some(rest) = body.strip_prefix(':') {
            if let Some((key, value)) = rest.split_once(':') {
                if matches!(key.trim(), "書式" | "template" | "テンプレート") {
                    let lead = value.len() - value.trim_start().len();
                    let start = at + 1 + key.len() + 1 + lead;
                    return Some(start..at + body.trim_end().len());
                }
            }
        }
        at += line.len();
    }
    None
}

impl Writer {
    /// The name of the format the document names. In the text view the text is the document, so
    /// the head is read from it.
    pub(crate) fn format_name_now(&self) -> Option<String> {
        if self.code.is_some() {
            let (docs, _) = typeset::adoc::parse_many_full(&self.doc.body_text()).ok()?;
            return docs.first()?.format_name().map(str::to_string);
        }
        self.doc.format_name().map(str::to_string)
    }

    /// The name of the format of the document and the file it is read from now
    pub(crate) fn format_source_now(&self) -> Option<(String, PathBuf)> {
        let name = self.format_name_now()?;
        let file = self.find_format(Some(&name), &self.format_lookup_path())?;
        Some((name, file))
    }

    /// The question to ask before saving to `p`, if one is due
    pub(crate) fn format_conflict(&self, p: &std::path::Path) -> Option<FormatAsk> {
        let native = p.extension().and_then(|e| e.to_str()).is_some_and(|e| is_native_ext(e) || is_md_ext(e));
        if !native || !(self.native || self.code.is_some()) {
            return None;
        }
        let (name, source) = self.format_source_now()?;
        let dir = p.parent()?;
        let at = typeset::theme::find_in_folder(dir, Some(&name), None)?;
        if at == source || typeset::theme::same_look(&source, &at, &ui::settings::dir()) {
            return None;
        }
        Some(FormatAsk { path: p.to_path_buf(), name, source })
    }

    /// Saves to `p`, after asking about the format when it is due
    pub(crate) fn save_to(&mut self, p: PathBuf) {
        if self.view_only || self.fmt_ask.is_some() {
            if self.view_only {
                self.status = self.protection_message().into();
            }
            return;
        }
        if self.changed_outside(&p) {
            let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
            self.status = ui::tf!("changed_outside_not_saved", name).into();
            self.ask(ui::tf!("changed_outside_ask", name), MsgYes::SaveOver(p));
            return;
        }
        if let Some(ask) = self.format_conflict(&p) {
            self.status = ui::t!("format_ask_title").into();
            self.fmt_ask = Some(ask);
            return;
        }
        self.save_to_now(p);
    }

    /// Whether `p` is the file of this document and another program changed it since it was read
    /// or saved here. A save to another name was asked by the dialog that gave the name
    pub(crate) fn changed_outside(&self, p: &std::path::Path) -> bool {
        self.path.as_deref() == Some(p) && self.seen.as_ref().is_some_and(|s| s.is_for(p) && s.changed())
    }

    /// The person allows writing over what is in the file now
    pub(crate) fn allow_overwrite(&mut self, p: &std::path::Path) {
        if let Some(s) = self.seen.as_mut().filter(|s| s.is_for(p)) {
            s.allow();
        }
    }

    /// For a caller that is not in front of the window (the socket, a program that holds the
    /// view): the reason why `p` is not written, when another program changed it
    pub(crate) fn refuses_changed(&self, p: &std::path::Path) -> Option<String> {
        self.changed_outside(p).then(|| {
            let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
            ui::tf!("changed_outside_not_saved", name).to_string()
        })
    }

    /// The answer to the question: copy the format under another name (true) or use the format of
    /// the folder (false). Cancels the save when `answer` is None.
    pub(crate) fn format_answer(&mut self, answer: Option<bool>) {
        let Some(ask) = self.fmt_ask.take() else { return };
        let Some(copy) = answer else {
            self.status = ui::t!("format_ask_cancelled").into();
            return;
        };
        if !copy {
            self.save_to_now(ask.path);
            return;
        }
        let Some(dir) = ask.path.parent() else { return };
        let new_name = typeset::theme::free_name(dir, &ask.name);
        if let Err(e) = typeset::theme::put_copy_as(dir, &new_name, &ask.source, &ui::settings::dir()) {
            self.status = ui::tf!("cant_write_template", e).into();
            return;
        }
        let md = ask.path.extension().and_then(|e| e.to_str()).is_some_and(is_md_ext);
        self.rename_format(&new_name, md);
        self.save_to_now(ask.path.clone());
        // The save says what it did; the copy is told after it
        if self.path.as_deref() == Some(ask.path.as_path()) {
            let name = ask.path.file_name().unwrap_or_default().to_string_lossy().to_string();
            self.status = ui::tf!("saved_format_copied", name, new_name).into();
        }
    }

    /// Makes the document name another format: the `:書式:` line of the text, or the name the
    /// document holds (`markdown`: the line of the front matter of the Markdown file it is saved
    /// as)
    fn rename_format(&mut self, new_name: &str, markdown: bool) {
        if self.code.is_some() {
            self.flush_target();
            let text = self.doc.body_text();
            if let Some(r) = format_value_range(&text) {
                self.ed.move_to(r.start, false);
                self.ed.move_to(r.end, true);
                self.ed.insert(new_name);
                self.flush_target();
                self.dirty = true;
                self.relayout_keep();
            }
        } else {
            self.doc.set_format_name(Some(new_name), markdown);
            self.dirty = true;
        }
    }

    /// After a save of the text view: puts a copy of the format into the folder saved to when it
    /// has none (the other view does the same in `adopt_folder_template`)
    pub(crate) fn copy_format_after_text_save(&mut self, p: &std::path::Path, source: Option<(String, PathBuf)>) {
        let (Some((name, file)), Some(dir)) = (source, p.parent()) else { return };
        let side = file.parent().map(|d| {
            if d.file_name().is_some_and(|f| f == typeset::theme::FORMAT_DIR) { d.parent().unwrap_or(d) } else { d }
        });
        if let Err(e) = typeset::theme::put_copy(dir, &name, &ui::settings::dir(), side) {
            self.notes.push(SharedString::from(ui::tf!("cant_write_template", e).to_string()));
        }
    }

    /// The question, drawn over the window (as the one before quitting is)
    pub(crate) fn format_ask_panel(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let ask = self.fmt_ask.as_ref()?;
        let us = self.ui_scale;
        let btn = |id: &'static str, label: String, primary: bool| {
            div().id(id).px_3().py_1().rounded_sm().text_size(px(us * 12.5))
                .border_1()
                .border_color(if primary { crate::dk::lc(0x165E83) } else { crate::dk::lc(0xC6CDD3) })
                .bg(if primary { crate::dk::lc(0x165E83) } else { crate::dk::lc(0xFFFFFF) })
                .text_color(if primary { rgb(0xFFFFFF) } else { crate::dk::lc(0x1B1B1B) })
                .cursor_pointer()
                .child(SharedString::from(label))
        };
        let answer = |a: Option<bool>| {
            cx.listener(move |this: &mut Writer, _: &gpui::MouseDownEvent, _, cx| {
                cx.stop_propagation();
                this.format_answer(a);
                cx.notify();
            })
        };
        Some(
            div().absolute().inset_0().flex().items_center().justify_center()
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(div().w(px(us * 460.0)).p_3().rounded_md().bg(crate::dk::lc(0xF7F9FA))
                    .border_1().border_color(crate::dk::lc(0x165E83)).shadow_lg()
                    .flex().flex_col().gap_2()
                    .child(div().text_size(px(us * 13.0)).font_weight(gpui::FontWeight::BOLD)
                        .text_color(crate::dk::lc(0x165E83))
                        .child(ui::t!("format_ask_title")))
                    .child(div().text_size(px(us * 12.0)).text_color(crate::dk::lc(0x1B1B1B))
                        .child(SharedString::from(ui::tf!("format_ask_body", ask.name).to_string())))
                    .child(div().flex().flex_row().gap_2().justify_center()
                        .child(btn("fa-use", ui::t!("format_ask_use_folder").to_string(), true)
                            .on_mouse_down(gpui::MouseButton::Left, answer(Some(false))))
                        .child(btn("fa-copy", ui::t!("format_ask_copy_other").to_string(), false)
                            .on_mouse_down(gpui::MouseButton::Left, answer(Some(true))))
                        .child(btn("fa-cancel", ui::t!("cancel").to_string(), false)
                            .on_mouse_down(gpui::MouseButton::Left, answer(None))))),
        )
    }
}

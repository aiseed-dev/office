//! The socket of the document screen (`$XDG_RUNTIME_DIR/officework/writer.sock`), in the form of
//! the one of the sheet: one line of JSON in, one line of JSON out. [`ops::listen`] looks after the
//! socket; here is only what the commands mean. What each does is in `verbs`.
//!
//! The commands are not those of a sheet, which reads and writes cells: a document has a text and
//! fields. `ping`, `status`, `open`, `save` and `end` mean the same in both.
//!
//! ....
//! {"cmd":"ping"}            → {"ok":true,"app":"writer","version":"…"}
//! {"cmd":"status"}          → what is open, and whether it has changes that are not saved
//! {"cmd":"text"}            → the text of the body
//! {"cmd":"set_text","text":"…"} → put another text into the body
//! {"cmd":"fields"}          → the names of the fields
//! {"cmd":"fill_one","name":"氏名","value":"山田"} → fill a merge field (`{{氏名}}`)
//! {"cmd":"fill_field","name":"氏名","value":"山田"} → fill the fields of that name
//! {"cmd":"open","path":"…"} / {"cmd":"save","path":"…"}
//! {"cmd":"to_pdf","path":"…"}
//! {"cmd":"print","printer":"…","copies":1}
//! {"cmd":"set_style","id":"Text_20_body","space_after":20,"align":"center","size":14,"bold":true,"color":"112233","tab":300,"tab_kind":"right","border":true,"kinsoku":true} → change what a named style of the document states (the keys that are not given stay)
//! {"cmd":"drawings"}       → the pictures, text boxes and shapes that stand on paragraphs (index, kind, place and size in mm, text)
//! {"cmd":"edit_drawing","index":0,"x_mm":50,"y_mm":70,"w_mm":60,"h_mm":15,"text":"…"} → move, resize or change the text of one (the keys that are not given stay)
//! {"cmd":"delete_drawing","index":0} → delete one
//! {"cmd":"drawing_boxes"}  → where each of them is drawn (anchored, in the line, and the shapes of groups): the kind, the page, the place and size in mm on the page, and the middle in px of the edit area (what the mouse takes)
//! {"cmd":"drag","from_x":0,"from_y":0,"to_x":0,"to_y":0} → press, move and let go the mouse in the edit area (px), through the code the mouse calls: a drawing under the first point is picked and carried to the second
//! {"cmd":"delete_picked"}  → the Delete key on the picked drawing
//! {"cmd":"select","from":0,"to":4} → select the body text from one character to another (counted in characters) and show it
//! ....
//!
//! There is no command that runs any code, as in the socket of the sheet.

use crate::*;
use verbs::ok;

mod verbs;

/// A macro that began a group and never ended it (it died) lets go after this long
pub(crate) const MACRO_BATCH_LIMIT_SECS: u64 = 120;

/// Opens the socket and hands the requests to the main thread. Windows has no socket
/// (2026-08-20), so only this is `#[cfg(unix)]`; [`handle`] is built on every system (the
/// document part of `officework.flet` calls it)
#[cfg(unix)]
pub(crate) fn start(view: gpui::Entity<Writer>, cx: &mut gpui::App) {
    let queue = ops::queue();
    // A failed listen (another app runs) still leaves the macro sockets to answer
    let _ = ops::listen("writer", queue.clone());
    // Every 30 ms the requests that wait are answered on the main thread, as in the sheet
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(30))
                .await;
            let reqs: Vec<ops::Req> = std::mem::take(&mut *queue.lock().expect("受け口の錠"));
            if reqs.is_empty() {
                continue;
            }
            view.update(cx, |w, cx| {
                for req in reqs {
                    let resp = match req.scope.as_deref() {
                        None => handle(w, &req.line),
                        // A macro socket: only the macro's own document, only the allowed commands
                        Some(sc) => match ops::macro_gate(sc, &req.line) {
                            Err(e) => e,
                            Ok(()) if sc.tab != w.tab_id => {
                                ops::err("the document of this macro is closed")
                            }
                            Ok(()) => handle(w, &req.line),
                        },
                    };
                    // What `press` asked for runs here: `run_cmd` needs the context of the screen
                    if let Some(id) = w.press.take() {
                        w.run_pressed(&id, cx);
                    }
                    let _ = req.reply.send(resp);
                }
                cx.notify();
            });
        }
    })
    .detach();
}

impl Writer {
    /// What the API's `press` does with an id: Esc, a part of the macros dialog
    /// (`md:`), or a ribbon button
    pub fn run_pressed(&mut self, id: &str, cx: &mut Context<Self>) {
        if id == "escape" {
            self.cancel_now(cx)
        } else if id == "msg-yes" || id == "msg-no" {
            self.answer_msg(id == "msg-yes");
            cx.notify();
        } else if id == "msg-ok" {
            self.close_msg();
            cx.notify();
        } else if id == "notice-ok" {
            self.file_notice = None;
            cx.notify();
        } else if id == ui::notice::TRUST_ID {
            self.trust_open_folder(cx)
        } else if id == ui::notice::CLOSE_ID {
            self.close_folder_notice();
            cx.notify();
        } else if id.starts_with("md:") {
            self.macro_drive(id, cx)
        } else {
            self.run_cmd(id, cx)
        }
    }
}

/// The commands that change the document
const EDITS: &[&str] = &[
    "set_text", "set_format", "set_style", "fill_field", "fill_one", "fill_fields", "replace_blocks", "insert_blocks", "format_blocks",
    "delete_blocks", "edit_drawing", "delete_drawing", "drag", "delete_picked",
];

/// Answers one request (on the main thread) with one line of JSON.
pub fn handle(w: &mut Writer, line: &str) -> String {
    // Each request is a step of its own. `acted` tells that this step has its checkpoint; a key
    // or a button clears it, and here nothing else would, so that an edit could not be undone
    // (2026-09-05). Inside a macro run (`macro_begin` … `macro_end`) the first edit takes the
    // checkpoint and the rest of the run joins it, so the flag stays
    if w.macro_batch.is_some_and(|t| t.elapsed() > std::time::Duration::from_secs(MACRO_BATCH_LIMIT_SECS)) {
        w.macro_batch = None;
    }
    if w.macro_batch.is_none() {
        w.acted = false;
    }
    let Some(o) = ops::Jobj::parse(line) else { return ops::err("JSON が読めません") };
    let Some(cmd) = o.str("cmd") else { return ops::err("cmd がありません") };
    match refused(w, &cmd) {
        Some(why) => ops::err(&why),
        None => answer(w, &cmd, &o),
    }
}

/// Why the document does not take this command now
fn refused(w: &Writer, cmd: &str) -> Option<String> {
    // In the split view the document is the file's text, one paragraph a
    // line: block edits would put a table or a heading into it that saving
    // the text drops. The text is changed with set_text
    if w.code.is_some() && matches!(cmd, "replace_blocks" | "insert_blocks" | "delete_blocks") {
        return Some("コードの画面では、ブロックは直せません。set_text で字を直してください".into());
    }
    // A docx shown only is not changed from the socket either, and neither is a document in a
    // display mode that only shows it
    let edits = EDITS.contains(&cmd);
    if (w.view_only && (edits || cmd == "save")) || (w.review_locked() && edits) {
        return Some(w.protection_message().to_string());
    }
    None
}

fn answer(w: &mut Writer, cmd: &str, o: &ops::Jobj) -> String {
    match cmd {
        "choose" => verbs::choose(w, o),
        "ping" => ok(&format!("\"app\":\"writer\",\"version\":{}", verbs::q(env!("CARGO_PKG_VERSION")))),
        "press" => verbs::press(w, o),
        "ui_state" => verbs::ui_state(w),
        "status" => verbs::status(w),
        "cursor_block" => verbs::cursor_block(w),
        // The text of the document that is shown (`status` tells which one of the file it is)
        "text" => ok(&format!("\"text\":{}", verbs::q(&w.doc.body_text()))),
        "select" => verbs::select(w, o),
        "set_text" => verbs::set_text(w, o),
        "fields" => verbs::fields(w),
        "merge_fields" => verbs::merge_fields(w),
        "fill_field" => verbs::fill_field(w, o),
        "fill_one" => verbs::fill_one(w, o),
        "open" => verbs::open(w, o),
        "save" => verbs::save(w, o),
        "set_style" => verbs::set_style(w, o),
        "to_pdf" => {
            let Some(p) = o.str("path") else { return ops::err("path がありません") };
            if w.write_pdf(std::path::Path::new(&p)) { ok("") } else { ops::err(&w.status) }
        }
        "print" => verbs::print(w, o),
        // The whole document as AsciiDoc (what `officework.doc` calls `adoc()`)
        "adoc" => ok(&format!("\"adoc\":{}", verbs::q(&typeset::adoc::write(&w.doc)))),
        // **A group of edits is one step of Ctrl+Z.** `macro_begin` opens it (it takes no checkpoint
        // itself: a macro that changes nothing leaves no step), the first edit takes the checkpoint,
        // and `macro_end` closes it
        "macro_begin" => {
            w.macro_batch = Some(std::time::Instant::now());
            w.acted = false;
            ok("")
        }
        "macro_end" => {
            w.macro_batch = None;
            w.acted = false;
            ok("")
        }
        "export" => verbs::export(w, o),
        "format" => verbs::format(w),
        "set_format" => verbs::set_format(w, o),
        "outline" => verbs::outline(w),
        "read_blocks" => verbs::read_blocks(w, o),
        "replace_blocks" => verbs::replace_blocks(w, o),
        "format_blocks" => verbs::format_blocks(w, o),
        "insert_blocks" => verbs::insert_blocks(w, o),
        "delete_blocks" => verbs::delete_blocks(w, o),
        "drawings" => verbs::drawings(w),
        "edit_drawing" => verbs::edit_drawing(w, o),
        "drawing_boxes" => verbs::drawing_boxes(w),
        "drag" => verbs::drag(w, o),
        "delete_picked" => {
            if w.drawing_delete_selected() {
                ok("")
            } else {
                ops::err("選んだ図形がありません")
            }
        }
        "delete_drawing" => verbs::delete_drawing(w, o),
        "find" => verbs::find(w, o),
        "fill_fields" => verbs::fill_fields(w, o),
        "end" => ok(""),
        other => ops::err(&format!("知らない動詞です: {other}")),
    }
}

impl Writer {
    /// Writes a copy of the document to `p`; the format is the extension (pdf, docx,
    /// odt, md, adoc). It goes through the same code as Save as, and then puts back
    /// what Save as changes (the place and the name of the document, its unsaved
    /// mark, the lock), so the document goes on being the file it was. A document
    /// that is only shown can be exported, but not onto its own file.
    pub(crate) fn export_copy(&mut self, p: PathBuf) -> Result<(), String> {
        if p.as_os_str().is_empty() {
            return Err("the path is empty".into());
        }
        if self.path.as_ref().is_some_and(|me| me == &p) {
            return Err("the path is the document's own file (use save)".into());
        }
        let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        if !["pdf", "html", "docx", "odt", "md", "adoc"].contains(&ext.as_str()) {
            return Err(format!("cannot export to .{ext} (pdf, html, docx, odt, md, adoc)"));
        }
        self.flush_target();
        let stamp = |p: &std::path::Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
        let before = stamp(&p);
        if ext == "pdf" {
            self.write_pdf(&p);
        } else if ext == "html" {
            // The Web page, with the Web variant of the format when there is one
            self.write_html(&p);
        } else {
            let (path, dirty, odt_source, view_only) =
                (self.path.clone(), self.dirty, self.odt_source, self.view_only);
            let seen = self.seen.clone();
            let native = self.native;
            self.view_only = false;
            self.save_to(p.clone());
            self.view_only = view_only;
            self.path = path.clone();
            self.seen = seen;
            self.dirty = dirty;
            self.odt_source = odt_source;
            self.native = native;
            match &path {
                Some(orig) => self.acquire_lock(orig),
                None => self.release_lock(),
            }
        }
        // A file that is new or has a new time was written; otherwise the status
        // line says why not
        match stamp(&p) {
            Some(t) if Some(t) != before => Ok(()),
            _ => Err(self.status.to_string()),
        }
    }

    /// After a change made to the document itself: the text of the editor, the unsaved mark, the layout
    pub(crate) fn after_block_edit(&mut self, held: crate::doc::HeldCaret) {
        self.take_text_again(held);
        self.dirty = true;
        self.lay();
    }
}

#[cfg(test)]
mod tests {
    use crate::*;

    #[cfg(unix)]
    #[gpui::test]
    fn the_rpc_reads_and_rewrites_blocks_by_number(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _| {
            this.native = false;
            let d = typeset::adoc::parse("= 報告\n\n== 概況\n\n受注は3件。\n\n== 予定\n\n8月に着手。\n").unwrap();
            this.set_doc(d);
            let r = crate::rpc::handle(this, r#"{"cmd":"outline"}"#);
            assert!(r.contains("\"count\":5") && r.contains("\"text\":\"予定\""), "地図が出ない: {r}");
            let r = crate::rpc::handle(this, r#"{"cmd":"read_blocks","from":2}"#);
            assert!(r.contains("\"adoc\":\"受注は3件。\\n\""), "ブロックが読めない: {r}");
            let r = crate::rpc::handle(this, r#"{"cmd":"replace_blocks","from":2,"to":2,"adoc":"受注は4件。\n\n* 外壁\n"}"#);
            assert!(r.contains("\"replaced\":2"), "書き替えられない: {r}");
            assert!(this.doc.body_text().contains("受注は4件"), "本文に無い: {}", this.doc.body_text());
            assert!(this.ed.text().contains("受注は4件"), "画面の字に無い");
            assert!(this.dirty);
            let r = crate::rpc::handle(this, r#"{"cmd":"find","text":"外壁"}"#);
            assert!(r.contains("\"index\":3"), "探せない: {r}");
            let r = crate::rpc::handle(this, r#"{"cmd":"delete_blocks","from":3,"stamps":"00000000"}"#);
            assert!(r.contains("変わっています"), "古い照合の字を断らない: {r}");
            let r = crate::rpc::handle(this, r#"{"cmd":"insert_blocks","at":99,"adoc":"x\n"}"#);
            assert!(r.contains("範囲の外"), "範囲の外を断らない: {r}");
            // One Ctrl+Z takes it back
            this.undo_step();
            assert!(!this.doc.body_text().contains("受注は4件"), "1手で戻らない");
            // A request is a step of its own, even when `acted` is left from the step before
            this.acted = true;
            let r = crate::rpc::handle(this, r#"{"cmd":"replace_blocks","from":2,"to":2,"adoc":"受注は9件。\n"}"#);
            assert!(r.contains("\"replaced\":1"), "{r}");
            this.undo_step();
            assert!(!this.doc.body_text().contains("受注は9件"), "印が残っていると1手で戻らない");
        });
    }

    /// `cursor_block` tells the block the caret is in, so that a block can be put in after it
    #[gpui::test]
    fn the_cursor_block_is_the_block_of_the_caret(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _| {
            let d = typeset::adoc::parse("= 報告\n\n== 概況\n\n受注は3件。\n\n== 予定\n\n8月に着手。\n").unwrap();
            this.set_doc(d);
            this.ed.move_to(0, false);
            let r = crate::rpc::handle(this, r#"{"cmd":"cursor_block"}"#);
            assert!(r.contains("\"block\":0"), "{r}");
            let len = this.ed.text().len();
            this.ed.move_to(len, false);
            let r = crate::rpc::handle(this, r#"{"cmd":"cursor_block"}"#);
            assert!(r.contains("\"block\":4"), "{r}");
        });
    }

    /// **A group of edits (`macro_begin` … `macro_end`) is one step of Ctrl+Z**, a
    /// refused edit inside it does not take the group's step away, and a group
    /// that changes nothing leaves no step
    #[gpui::test]
    fn a_macro_group_is_one_undo_step(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _| {
            this.native = false;
            let d = typeset::adoc::parse("= 報告\n\n== 概況\n\n受注は3件。\n\n== 予定\n\n8月に着手。\n").unwrap();
            this.set_doc(d);
            let before = this.undo_stack.len();
            let first = this.doc.body_text();
            // A group that only reads
            crate::rpc::handle(this, r#"{"cmd":"macro_begin"}"#);
            crate::rpc::handle(this, r#"{"cmd":"read_blocks","from":2}"#);
            crate::rpc::handle(this, r#"{"cmd":"macro_end"}"#);
            assert_eq!(this.undo_stack.len(), before, "a macro that changes nothing leaves no step");
            // A group of edits, with a refused one in the middle
            crate::rpc::handle(this, r#"{"cmd":"macro_begin"}"#);
            let r = crate::rpc::handle(this, r#"{"cmd":"replace_blocks","from":2,"to":2,"adoc":"受注は4件。\n"}"#);
            assert!(r.contains("\"replaced\":1"), "{r}");
            let r = crate::rpc::handle(this, r#"{"cmd":"insert_blocks","at":99,"adoc":"x\n"}"#);
            assert!(r.contains("範囲の外"), "{r}");
            let r = crate::rpc::handle(this, "{\"cmd\":\"insert_blocks\",\"at\":5,\"adoc\":\"|===\\n|品目|数\\n|外壁|3\\n|===\\n\"}");
            assert!(r.contains("\"inserted\":1"), "{r}");
            let r = crate::rpc::handle(this, r#"{"cmd":"delete_blocks","from":3}"#);
            assert!(r.contains("\"deleted\":1"), "{r}");
            crate::rpc::handle(this, r#"{"cmd":"macro_end"}"#);
            assert_eq!(this.undo_stack.len(), before + 1, "the whole run is one step");
            assert!(this.doc.tables().count() == 1 && this.doc.body_text().contains("受注は4件"));
            this.undo_step();
            assert_eq!(this.doc.body_text(), first, "one Ctrl+Z takes the whole run back");
            assert_eq!(this.doc.tables().count(), 0);
            // Outside a group every request is a step of its own again
            let n = this.undo_stack.len();
            crate::rpc::handle(this, r#"{"cmd":"replace_blocks","from":2,"to":2,"adoc":"a\n"}"#);
            crate::rpc::handle(this, r#"{"cmd":"replace_blocks","from":2,"to":2,"adoc":"b\n"}"#);
            assert_eq!(this.undo_stack.len(), n + 2);
        });
    }

    /// The read verbs work in a document that is only shown; the edit verbs are
    /// refused with the protection message, and `macro_begin` is only a flag
    #[gpui::test]
    fn a_view_only_document_is_read_but_not_edited_by_the_rpc(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _| {
            this.native = false;
            let d = typeset::adoc::parse("= 報告\n\n== 概況\n\n受注は3件。\n").unwrap();
            this.set_doc(d);
            this.view_only = true;
            for cmd in [r#"{"cmd":"outline"}"#, r#"{"cmd":"read_blocks","from":2}"#, r#"{"cmd":"find","text":"受注"}"#, r#"{"cmd":"adoc"}"#, r#"{"cmd":"fields"}"#, r#"{"cmd":"macro_begin"}"#] {
                let r = crate::rpc::handle(this, cmd);
                assert!(r.starts_with("{\"ok\":true"), "{cmd}: {r}");
            }
            let r = crate::rpc::handle(this, r#"{"cmd":"adoc"}"#);
            assert!(r.contains("受注は3件"), "{r}");
            let msg = ops::jesc(&this.protection_message().to_string());
            for cmd in [
                r#"{"cmd":"replace_blocks","from":2,"to":2,"adoc":"x\n"}"#,
                r#"{"cmd":"insert_blocks","at":0,"adoc":"x\n"}"#,
                r#"{"cmd":"delete_blocks","from":2}"#,
                r#"{"cmd":"fill_fields","values":[["a","b"]]}"#,
            ] {
                let r = crate::rpc::handle(this, cmd);
                assert!(r.contains("\"err\"") && r.contains(&msg), "{cmd}: {r}");
            }
            assert!(this.doc.body_text().contains("受注は3件"));
        });
    }

    /// A macro's edits are recorded as tracked changes while Track changes is on,
    /// as a user's typing is, and the paragraphs it did not address are not marked
    #[gpui::test]
    fn a_macro_edit_is_a_tracked_change_when_recording_is_on(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _| {
            this.native = false;
            this.set_doc(typeset::adoc::parse("一行目。\n\n二行目。\n\n三行目。\n").unwrap());
            this.track = true;
            this.track_base = Some(crate::track::TrackBase::of(&this.doc));
            crate::rpc::handle(this, r#"{"cmd":"macro_begin"}"#);
            let r = crate::rpc::handle(this, r#"{"cmd":"replace_blocks","from":1,"to":1,"adoc":"二行目(改)。\n"}"#);
            assert!(r.contains("\"replaced\":1"), "{r}");
            crate::rpc::handle(this, r#"{"cmd":"macro_end"}"#);
            let out = this.doc_for_save(None);
            let xml = ooxml::write_document_xml(&out);
            assert!(xml.contains("<w:ins "), "the edit is not a tracked change: {xml}");
            assert!(this.track && this.track_base.is_some(), "recording stays on");
            // The paragraphs that were not addressed carry no change
            assert_eq!(xml.matches("<w:ins ").count(), 1, "{xml}");
            assert!(!xml.contains("一行目。</w:t></w:r><w:ins") && !xml.contains("三行目。</w:t></w:r><w:ins"), "{xml}");
        });
    }

    /// `fields` lists the values, `export` writes a copy in another format and
    /// leaves the document as it was
    #[gpui::test]
    fn the_rpc_exports_a_copy_and_the_document_stays_itself(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _| {
            this.native = false;
            this.set_doc(typeset::adoc::parse("= 報告\n\n本文です。\n").unwrap());
            let dir = std::env::temp_dir().join(format!("jo-export-{}", std::process::id()));
            let _ = std::fs::create_dir_all(&dir);
            let (path, dirty) = (this.path.clone(), this.dirty);
            for ext in ["docx", "odt", "md", "adoc", "pdf"] {
                let p = dir.join(format!("copy.{ext}"));
                let r = crate::rpc::handle(this, &format!("{{\"cmd\":\"export\",\"out\":{:?}}}", p.to_string_lossy()));
                assert!(r.starts_with("{\"ok\":true"), "{ext}: {r}");
                assert!(std::fs::metadata(&p).map(|m| m.len() > 0).unwrap_or(false), "{ext} was not written");
                assert_eq!(this.path, path, "{ext}: the document kept its place");
                assert_eq!(this.dirty, dirty, "{ext}: the unsaved mark is as it was");
            }
            let r = crate::rpc::handle(this, r#"{"cmd":"export","out":"/tmp/x.exe"}"#);
            assert!(r.contains("\"err\""), "{r}");
            let _ = std::fs::remove_dir_all(&dir);
        });
    }

    /// **`select` counts characters, not bytes**, and puts the selection in
    /// the body
    #[gpui::test]
    fn the_rpc_selects_by_characters(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _| {
            this.native = false;
            this.set_doc(typeset::Document::plain("（計画様式１）\n研究"));
            let r = crate::rpc::handle(this, r#"{"cmd":"select","from":1,"to":5}"#);
            assert_eq!(r, "{\"ok\":true}");
            let sel = this.ed.selection();
            assert_eq!(&this.ed.text()[sel], "計画様式");
            crate::rpc::handle(this, r#"{"cmd":"select","from":99}"#);
            assert_eq!(this.ed.cursor(), this.ed.text().len(), "past the end goes to the end");
        });
    }

    /// The caret in a cell of a table: an edit that a program makes leaves the cell what it is, now
    /// and at the next key (the text being edited is the cell's, not the body's)
    #[gpui::test]
    fn an_edit_of_a_program_leaves_the_cell_of_the_caret_alone(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _| {
            let src = "前の段落 {{name}}。\n\n|===\n|品目|数\n|外壁|3\n|===\n\n後の段落。\n";
            let mut bad = Vec::new();
            for cmd in [
                r#"{"cmd":"replace_blocks","from":0,"to":0,"adoc":"直した段落。\n"}"#,
                r#"{"cmd":"insert_blocks","at":0,"adoc":"足した段落。\n"}"#,
                r#"{"cmd":"delete_blocks","from":2}"#,
                r#"{"cmd":"format_blocks","from":0,"align":"center"}"#,
                r#"{"cmd":"fill_one","name":"name","value":"山田"}"#,
                r#"{"cmd":"set_text","text":"一行目"}"#,
                r#"{"cmd":"delete_blocks","from":1}"#,
            ] {
                this.set_doc(typeset::adoc::parse(src).unwrap());
                this.switch_target(Target::Cell { table: 0, row: 1, col: 0 });
                let r = crate::rpc::handle(this, cmd);
                assert!(r.starts_with("{\"ok\":true"), "{cmd}: {r}");
                let body = this.doc.body_text();
                this.flush_target();
                let cells: Vec<String> = this.doc.tables().flat_map(|t| t.rows.iter().flatten().map(cell_text)).collect();
                if !(cells.is_empty() || cells == ["品目", "数", "外壁", "3"]) || this.doc.body_text() != body {
                    bad.push(format!("{cmd}: {cells:?} / {:?}", this.doc.body_text()));
                }
            }
            assert!(bad.is_empty(), "{}", bad.join("\n"));
        });
    }

    /// A field that is not there leaves no step of Undo, and `fill_field` fills the fields that
    /// `fields` names, those of an ODF document too
    #[gpui::test]
    fn fill_field_fills_what_fields_names_and_a_refusal_is_no_step(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _| {
            this.set_doc(typeset::adoc::parse("本文。\n").unwrap());
            let steps = this.undo_stack.len();
            let r = crate::rpc::handle(this, r#"{"cmd":"fill_field","name":"無い","value":"x"}"#);
            assert!(r.contains("\"err\""), "{r}");
            assert_eq!(this.undo_stack.len(), steps, "a step of Undo for nothing");
            // An input field of an odt
            let mut d = Document::plain("山");
            d.odf_source = true;
            d.paragraphs_mut().next().unwrap().add_field(" FILLIN \"氏名\" ", 0, "山".len());
            this.set_doc(d);
            let r = crate::rpc::handle(this, r#"{"cmd":"fields"}"#);
            assert!(r.contains("氏名"), "{r}");
            let r = crate::rpc::handle(this, r#"{"cmd":"fill_field","name":"氏名","value":"川"}"#);
            assert!(r.contains("\"filled\":1"), "{r}");
            assert_eq!(this.ed.text(), "川");
        });
    }

    /// The caret stays at its characters, in its cell, when a program changes something else; a
    /// table put in before its table moves it along, and a table taken away sends it to the body
    #[gpui::test]
    fn the_caret_stays_where_it_is_when_a_program_edits(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _| {
            let src = "一番目。\n\n二番目。\n\n|===\n|品目|\n|外壁|3\n|===\n\n三番目。\n";
            let table = r#"{"cmd":"insert_blocks","at":0,"adoc":"|===\n|甲|\n|乙|丙\n|===\n"}"#;
            let run = |this: &mut Writer, cmd: &str| {
                let r = crate::rpc::handle(this, cmd);
                assert!(r.starts_with("{\"ok\":true"), "{cmd}: {r}");
            };
            // An empty cell: a table before it has an empty cell at the same place
            for (row, col, text) in [(0, 1, ""), (1, 0, "外壁")] {
                this.set_doc(typeset::adoc::parse(src).unwrap());
                this.switch_target(Target::Cell { table: 0, row, col });
                run(this, table);
                assert_eq!(this.target, Target::Cell { table: 1, row, col });
                assert_eq!(this.ed.text(), text);
                run(this, r#"{"cmd":"delete_blocks","from":0}"#);
                assert_eq!(this.target, Target::Cell { table: 0, row, col });
            }
            // The table of the caret is written again: the same cell, with its new text
            run(this, r#"{"cmd":"replace_blocks","from":2,"adoc":"|===\n|品目|\n|内壁|3\n|===\n"}"#);
            assert_eq!((this.target, this.ed.text()), (Target::Cell { table: 0, row: 1, col: 0 }, "内壁"));
            // The table goes: the caret is at the end of the paragraph before it
            run(this, r#"{"cmd":"delete_blocks","from":2}"#);
            assert_eq!(this.target, Target::Body);
            assert_eq!(this.ed.cursor(), "一番目。\n二番目。".len());
            // In the body: a change before the selection carries it along, one after it does not
            let at = this.ed.text().find("二").unwrap();
            this.ed.move_to(at, false);
            this.ed.move_to(at + "二番".len(), true);
            run(this, r#"{"cmd":"replace_blocks","from":0,"adoc":"とても長い一番目。\n"}"#);
            assert_eq!(&this.ed.text()[this.ed.selection()], "二番");
            run(this, r#"{"cmd":"insert_blocks","at":3,"adoc":"末尾。\n"}"#);
            assert_eq!(&this.ed.text()[this.ed.selection()], "二番");
        });
    }
}

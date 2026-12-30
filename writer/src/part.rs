//! **The document as a part of another program's window** (the Flet control
//! `OfficeworkDoc`; docs/design/flet-client.ja.adoc, "表計算と文書の部品",
//! 2026-10-18).
//!
//! In this form the view draws only the pages: no title bar, ribbon, tabs,
//! side panels or status bar, and it takes its size from the room its
//! parent gives it. Typing, selecting, the IME, copy and paste and undo work
//! as in the application. The program that owns the window is told that the
//! document changed about a second after typing stops ([`Writer::part_poll`])
//! and reads and writes the text as AsciiDoc ([`Writer::part_get_adoc`],
//! [`Writer::part_set_adoc`]).
//!
//! The standalone writer and the integrated application never set this up,
//! so they are as they were.

use crate::*;

/// How long typing must stay quiet before the program is told
const QUIET: std::time::Duration = std::time::Duration::from_millis(1000);

/// What `OfficeworkDoc` sets on the view
#[derive(Clone, Debug)]
pub struct PartOptions {
    /// Typing and every other change from the keyboard and the mouse is refused
    pub read_only: bool,
    /// True: sheets of paper one above the other. False: one continuous page.
    pub pages: bool,
    /// True: a save writes the previous version under `.jo-history/<file name>/`
    /// next to the file (`ops::history`, up to 9 versions). False: it does not.
    pub history: bool,
    /// True: the ribbon's tab row and the ribbon stand above the pages (without
    /// the title row and the File tab, which the program owns). False: the
    /// pages only.
    pub ribbon: bool,
}

impl Default for PartOptions {
    fn default() -> Self {
        PartOptions { read_only: false, pages: true, history: true, ribbon: false }
    }
}

/// The view's state as a part
pub(crate) struct Part {
    pub(crate) read_only: bool,
    pub(crate) pages: bool,
    /// Whether a save keeps the previous version (`PartOptions::history`)
    pub(crate) history: bool,
    /// Whether the ribbon is drawn above the pages (`PartOptions::ribbon`)
    pub(crate) ribbon: bool,
    /// What the last save reported as not kept (empty: nothing was lost, or
    /// no save yet). Information only: the save is done either way.
    pub(crate) save_warnings: Vec<String>,
    /// `layout_gen` when the document was last reported or rebased
    gen_seen: u64,
    /// When the layout last changed after that, while it waits to be reported
    changed_at: Option<std::time::Instant>,
    /// A hash of the document as the program last heard of it
    hash: u64,
    /// What to tell the user over the pages: the view has no status bar. A
    /// click on it takes it away
    pub(crate) notice: Option<SharedString>,
}

fn hash_of(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

impl Writer {
    /// Turns the view into a part. Call once, right after [`Writer::new`].
    pub fn enter_part(&mut self) {
        // Opening a file is the owner's business, and an .adoc is shown as its
        // pages, not as its text beside them
        self.embedded = true;
        self.code_open = false;
        // The rulers are an application's chrome
        self.ruler = false;
        self.part = Some(Part { read_only: false, pages: true, history: true, ribbon: false, save_warnings: Vec::new(), gen_seen: 0, changed_at: None, hash: 0, notice: None });
        self.part_rebase();
    }

    /// Applies the control's properties
    pub fn part_options(&mut self, o: &PartOptions) {
        let Some(p) = self.part.as_mut() else { return };
        let was = p.pages;
        p.read_only = o.read_only;
        p.pages = o.pages;
        p.history = o.history;
        let ribbon_was = p.ribbon;
        p.ribbon = o.ribbon;
        if o.ribbon {
            self.part_leave_file_tab();
            if !ribbon_was && !self.is_marked_doc() {
                // The right panel starts folded (its icons stay), so the pages keep the room.
                // A Markdown or HTML document keeps it open, as the window does: the panel
                // is where its kinds of paragraph are
                self.rp_folded = true;
            }
        }
        if was != o.pages {
            // The pages are laid out again for the other form
            self.lay();
        }
    }

    /// Opens the file the control names (None: an empty document). Returns
    /// what went wrong, if anything.
    pub fn part_open(&mut self, path: Option<&std::path::Path>) -> Result<(), String> {
        match path {
            Some(p) => {
                if !p.is_file() {
                    return Err(format!("{} が開けません", p.display()));
                }
                let opened = self.opened;
                self.dirty = false;
                // What the reader notes about this file replaces the notes of the last one
                self.notes.clear();
                self.open(p.to_path_buf());
                if self.opened == opened {
                    return Err(self.status.to_string());
                }
            }
            None => {
                self.notes.clear();
                self.set_doc(Document { kinsoku_rules: typeset::KinsokuRules::high(), ..Default::default() });
                self.path = None;
                self.dirty = false;
                self.native = true;
            }
        }
        if self.part_ribbon() && self.is_marked_doc() {
            self.rp_folded = false;
        }
        self.part_rebase();
        Ok(())
    }

    /// The ribbon is drawn above the pages (the tab row and the ribbon, no title row)
    pub(crate) fn part_ribbon(&self) -> bool {
        self.part.as_ref().is_some_and(|p| p.ribbon)
    }

    /// A part with a ribbon has no File tab (the program owns opening, saving
    /// and printing): if tab 0 is selected, go back to the tab before it (Home
    /// at the start)
    pub(crate) fn part_leave_file_tab(&mut self) {
        if self.part_ribbon() && self.tab == 0 {
            self.tab = self.prev_tab.max(1);
        }
    }

    /// The size of the room that drop-downs and dialogs stand in, which are drawn at the
    /// view's root: the control's own room for a part with a ribbon (as last drawn),
    /// otherwise the window's size
    pub(crate) fn room(&self) -> (f32, f32) {
        let (_, _, w, h) = self.root_box.get();
        if self.part_ribbon() && w > 0.0 && h > 0.0 {
            (w, h)
        } else {
            (self.view_w_px, self.view_h_px)
        }
    }

    /// The view is read only
    pub(crate) fn part_ro(&self) -> bool {
        self.part.as_ref().is_some_and(|p| p.read_only)
    }

    /// The document as AsciiDoc
    pub fn part_get_adoc(&mut self) -> String {
        self.flush_target();
        typeset::adoc::write(&self.doc)
    }

    /// Replaces the document with this AsciiDoc text. One undo step.
    pub fn part_set_adoc(&mut self, text: &str) -> Result<(), String> {
        let (mut doc, mut notes) = typeset::adoc::parse_full(&text.replace("\r\n", "\n"))?;
        // The rows of a `table::` table are read from the folder of the file, when it has one
        if let Some(p) = self.path.clone() {
            notes.extend(crate::exttable::fill(std::slice::from_mut(&mut doc), &p));
        }
        self.acted = false;
        self.checkpoint(false);
        self.target = Target::Body;
        self.hf_edit = None;
        self.notes = notes.iter().map(|n| SharedString::from(n.clone())).collect();
        self.set_doc(doc);
        self.render_formulas();
        self.dirty = true;
        self.part_rebase();
        Ok(())
    }

    /// What the reader noted when the file was opened, such as elements that a
    /// save will lose. Information only: opening goes on, and so does saving.
    /// The strings are in the language the engine writes them in.
    pub fn part_warnings(&self) -> Vec<String> {
        self.notes.iter().map(|n| n.to_string()).collect()
    }

    /// What a save (the program's `save`, or Ctrl+S in the part) warns about.
    /// Like Euro-Office, only a save to a plain-text format that the file was
    /// not in before does: everything but the text is lost. Taken once: the
    /// next call is empty until the next save.
    pub fn part_take_save_warnings(&mut self) -> Vec<String> {
        self.part.as_mut().map(|p| std::mem::take(&mut p.save_warnings)).unwrap_or_default()
    }

    /// Whether a save keeps the previous version under `.jo-history`
    pub(crate) fn part_keeps_history(&self) -> bool {
        self.part.as_ref().is_none_or(|p| p.history)
    }

    /// Records what a save warns about. Called from `save_to`.
    pub(crate) fn part_note_not_kept(&mut self, items: Vec<String>) {
        if let Some(p) = self.part.as_mut() {
            p.save_warnings = items;
        }
    }

    /// Saves to `path`, or to the file that was opened. Returns the path.
    pub fn part_save(&mut self, path: Option<&std::path::Path>) -> Result<PathBuf, String> {
        self.part_note_not_kept(Vec::new());
        let p = path
            .map(|p| p.to_path_buf())
            .or_else(|| self.path.clone())
            .ok_or_else(|| "保存先がありません(path を渡してください)".to_string())?;
        if self.refuses_overwrite(&p) {
            return Err(self.status.to_string());
        }
        if let Some(why) = self.refuses_changed(&p) {
            return Err(why);
        }
        self.save_to(p.clone());
        if self.dirty {
            return Err(self.status.to_string());
        }
        Ok(p)
    }

    /// What a change is measured by: the AsciiDoc of the document and the text
    /// in its fill-in fields. The AsciiDoc holds a field (its name and kind)
    /// but not what was typed into it, so the text of every run of a field is
    /// added, in the body and in the table cells
    fn part_hash(&self) -> u64 {
        let mut text = typeset::adoc::write(&self.doc);
        let tables = self.doc.tables().flat_map(|t| t.all_paragraphs());
        for p in self.doc.paragraphs().chain(tables) {
            for r in p.runs.iter().filter(|r| r.fmt.sdt.is_some()) {
                text.push('\u{0}');
                text.push_str(&r.text);
            }
        }
        for (name, value) in self.doc.odf_fields() {
            text.push('\u{0}');
            text.push_str(&name);
            text.push('\u{1}');
            text.push_str(&value);
        }
        hash_of(&text)
    }

    /// One line of the block API (`rpc::handle`), for the program. A command
    /// that changed the document is the program's own change: like `set_adoc`
    /// it is not reported back as a change
    pub fn part_rpc(&mut self, line: &str) -> String {
        let answer = crate::rpc::handle(self, line);
        const WRITES: [&str; 5] = ["replace_blocks", "insert_blocks", "delete_blocks", "format_blocks", "fill_fields"];
        let cmd = ops::Jobj::parse(line).and_then(|o| o.str("cmd")).unwrap_or_default();
        if WRITES.contains(&cmd.as_str()) && answer.starts_with("{\"ok\":true") {
            self.part_rebase();
        }
        answer
    }

    /// Takes the document as it is now as the state the program knows
    pub fn part_rebase(&mut self) {
        let hash = self.part_hash();
        let gen = self.layout_gen;
        if let Some(p) = self.part.as_mut() {
            p.hash = hash;
            p.gen_seen = gen;
            p.changed_at = None;
        }
    }

    /// True once, about a second after the document stopped changing, when
    /// what it holds differs from what the program last heard of. Cheap
    /// while nothing changes: call it often.
    pub fn part_poll(&mut self) -> bool {
        let gen = self.layout_gen;
        let Some(p) = self.part.as_mut() else { return false };
        if gen != p.gen_seen {
            p.gen_seen = gen;
            p.changed_at = Some(std::time::Instant::now());
            return false;
        }
        let Some(at) = p.changed_at else { return false };
        if at.elapsed() < QUIET {
            return false;
        }
        p.changed_at = None;
        // Typing may be inside a table cell: bring it into the document first
        self.flush_target();
        let hash = self.part_hash();
        let p = self.part.as_mut().expect("a part");
        if hash == p.hash {
            return false;
        }
        p.hash = hash;
        true
    }

    /// Whether a report is waiting for the quiet second (the owner keeps
    /// polling while it is)
    pub fn part_pending(&self) -> bool {
        self.part.as_ref().is_some_and(|p| p.changed_at.is_some())
    }

    /// Sets the size the view takes in place of the window's: the pane the
    /// pages are drawn in, as it was last laid out
    pub(crate) fn part_size(&mut self, window: &Window) {
        let (_, _, w, h) = self.pane_box.get();
        let (w, h) = if w > 0.0 && h > 0.0 {
            (w, h)
        } else {
            (f32::from(window.viewport_size().width), f32::from(window.viewport_size().height))
        };
        self.view_h_px = h.max(100.0);
        // The page is shrunk to fit the width, never enlarged
        let paper = self.pg.w_mm * PX_PER_MM;
        if paper > 0.0 {
            self.zoom = ((w - 56.0) / paper).clamp(0.2, 1.0);
        }
        self.view_w_px = w.max(200.0);
    }

    /// Release the file lock the application would hold
    pub fn part_close(&mut self) {
        self.release_lock();
    }
}

#[cfg(test)]
mod tests {
    use crate::*;

    fn part(cx: &mut gpui::TestAppContext) -> gpui::Entity<Writer> {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _| this.enter_part());
        w
    }

    /// The ribbon is off by default; with it on the File tab is never selected
    #[gpui::test]
    fn a_part_with_a_ribbon_never_shows_the_file_tab(cx: &mut gpui::TestAppContext) {
        let w = part(cx);
        w.update(cx, |this, cx| {
            assert!(!this.part_ribbon(), "off by default");
            this.part_options(&PartOptions::default());
            assert!(!this.part_ribbon());
            this.part_options(&PartOptions { ribbon: true, ..PartOptions::default() });
            assert!(this.part_ribbon());
            assert_eq!(this.tab, 1, "the first tab is Home");
            assert!(this.rp_folded, "the right panel starts folded");
            this.set_ribbon_tab(0);
            assert_ne!(this.tab, 0, "no File tab in a part");
            this.print_page_open(cx);
            assert_ne!(this.tab, 0, "Print does not open the File page");
            this.part_options(&PartOptions::default());
            assert!(!this.part_ribbon());
        });
    }

    /// AsciiDoc goes in as one undo step and comes out as it was written
    #[gpui::test]
    fn the_text_goes_in_and_out_as_asciidoc(cx: &mut gpui::TestAppContext) {
        let w = part(cx);
        w.update(cx, |this, _| {
            let before = this.part_get_adoc();
            let src = "= 題\n\n== 見出し\n\n本文です。\n\n* 一\n* 二\n";
            this.part_set_adoc(src).unwrap();
            assert_eq!(this.part_get_adoc(), src);
            assert_eq!(this.undo_stack.len(), 1, "one undo step");
            this.undo_step();
            assert_eq!(this.part_get_adoc(), before, "undo does not bring back the document before");
        });
    }

    /// A change is reported once, about a second after the last one, and the
    /// program's own set_adoc is not reported
    #[gpui::test]
    fn a_change_is_reported_after_a_quiet_second(cx: &mut gpui::TestAppContext) {
        let w = part(cx);
        w.update(cx, |this, _| {
            this.part_set_adoc("= 題\n\n本文\n").unwrap();
            assert!(!this.part_poll(), "the program's own write was reported");
            // The person types
            this.doc = Document::plain("本文に足した");
            this.ed = Editor::new(&this.doc.body_text());
            this.relayout();
            assert!(!this.part_poll(), "reported at once");
            assert!(this.part_pending(), "not waiting for the quiet second");
            std::thread::sleep(std::time::Duration::from_millis(1100));
            assert!(this.part_poll(), "not reported after the quiet second");
            assert!(!this.part_poll(), "reported twice");
            // A layout that changes nothing in the text is not a change
            this.relayout();
            std::thread::sleep(std::time::Duration::from_millis(1100));
            assert!(!this.part_poll(), "an unchanged document was reported");
        });
    }

    /// A document with a fill-in field named 氏名 that holds 未記入
    fn form() -> Document {
        let mut doc = Document::plain("氏名: 未記入\n末尾の段落。");
        doc.apply_char_format(8..17, |f| {
            f.sdt = Some(Box::new(typeset::Sdt {
                kind: typeset::SdtKind::Text,
                alias: "氏名".into(),
                tag: "氏名".into(),
                items: Vec::new(),
            }))
        });
        doc
    }

    /// Typing into a fill-in field is a change, and the AsciiDoc of the document
    /// holds what was typed
    #[gpui::test]
    fn typing_into_a_field_is_reported(cx: &mut gpui::TestAppContext) {
        let w = part(cx);
        w.update(cx, |this, _| {
            this.set_doc(form());
            this.part_rebase();
            // The person types into the field
            assert_eq!(this.doc.set_sdt_text("氏名", "山田"), 1);
            this.ed = Editor::new(&this.doc.body_text());
            this.relayout();
            assert!(this.part_get_adoc().starts_with("氏名: 山田\n"), "{}", this.part_get_adoc());
            assert!(!this.part_poll(), "reported at once");
            std::thread::sleep(std::time::Duration::from_millis(1100));
            assert!(this.part_poll(), "typing into a field was not reported");
            assert!(!this.part_poll(), "reported twice");
        });
    }

    /// What the program writes through the block API is its own change: it is
    /// not reported back, as `set_adoc` is not. What it only reads changes nothing
    #[gpui::test]
    fn the_programs_own_block_edits_are_not_reported(cx: &mut gpui::TestAppContext) {
        let w = part(cx);
        w.update(cx, |this, _| {
            this.set_doc(form());
            this.part_rebase();
            for line in [
                r#"{"cmd":"fill_fields","values":[["氏名","山田"]]}"#,
                r#"{"cmd":"insert_blocks","at":0,"adoc":"足した段落。\n"}"#,
                r#"{"cmd":"replace_blocks","from":0,"to":0,"adoc":"替えた段落。\n"}"#,
                r#"{"cmd":"delete_blocks","from":0,"to":0}"#,
            ] {
                let answer = this.part_rpc(line);
                assert!(answer.starts_with("{\"ok\":true"), "{line}: {answer}");
                assert!(!this.part_pending(), "{line}: waits to be reported");
                std::thread::sleep(std::time::Duration::from_millis(1100));
                assert!(!this.part_poll(), "{line}: the program's own change was reported");
            }
            assert!(this.part_rpc(r#"{"cmd":"fields"}"#).contains("山田"));
            // A command that failed changed nothing and hides nothing: what the
            // person typed before it is still reported
            assert_eq!(this.doc.set_sdt_text("氏名", "佐藤"), 1);
            this.ed = Editor::new(&this.doc.body_text());
            this.relayout();
            assert!(!this.part_poll());
            let answer = this.part_rpc(r#"{"cmd":"delete_blocks","from":99,"to":99}"#);
            assert!(answer.contains("\"err\""), "{answer}");
            std::thread::sleep(std::time::Duration::from_millis(1100));
            assert!(this.part_poll(), "a failed command hid the person's change");
        });
    }

    /// A read-only part refuses typing; the program may still set the text
    #[gpui::test]
    fn a_read_only_part_refuses_typing(cx: &mut gpui::TestAppContext) {
        let w = part(cx);
        w.update(cx, |this, _| {
            this.part_options(&PartOptions { read_only: true, pages: true, history: true, ribbon: false });
            assert!(this.typing_blocked(false), "typing is not blocked");
            this.part_set_adoc("= 題\n\n本文\n").unwrap();
            assert!(this.part_get_adoc().contains("本文"));
        });
    }

    /// In a part only the control's `read_only` decides whether a docx can be
    /// typed into and saved; in the application settings.toml decides
    /// (`docx_view_only`), and by default a docx is edited
    #[gpui::test]
    fn a_docx_in_a_part_follows_read_only(cx: &mut gpui::TestAppContext) {
        assert!(!Writer::docx_view_only_for(false, true, None, None), "the app opens a docx for editing by default");
        assert!(Writer::docx_view_only_for(false, true, Some("1"), None), "docx_view_only = 1 shows only");
        assert!(!Writer::docx_view_only_for(false, true, Some("0"), None));
        assert!(Writer::docx_view_only_for(false, true, None, Some("0")), "the old key docx_edit = 0 still shows only");
        assert!(!Writer::docx_view_only_for(false, true, None, Some("1")), "the old key docx_edit = 1 edits");
        assert!(!Writer::docx_view_only_for(true, true, Some("1"), None), "a part follows read_only, not settings.toml");
        assert!(!Writer::docx_view_only_for(false, false, Some("1"), None), "the tests edit docx files");

        let dir = std::env::temp_dir().join(format!("ow-part-docx-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("r.docx");
        std::fs::copy(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../sample/報告書.docx"), &src).unwrap();
        let w = part(cx);
        w.update(cx, |this, cx| {
            this.part_options(&PartOptions { read_only: false, pages: true, history: true, ribbon: false });
            this.part_open(Some(&src)).unwrap();
            assert!(!this.view_only, "a docx in a part with read_only=False is view only");
            assert!(!this.typing_blocked(false));
            let text = this.doc.body_text();
            ui::handler::replace(this, None, "字");
            assert_ne!(this.doc.body_text(), text, "typing did not reach the docx");
            assert!(this.dirty);
            // The change is reported once, after the quiet second
            assert!(!this.part_poll());
            std::thread::sleep(std::time::Duration::from_millis(1100));
            assert!(this.part_poll(), "the edit of a docx was not reported");
            // Saving writes a docx that opens again with the typed character
            this.part_save(None).unwrap();
            assert!(!this.dirty);
            let (back, _) = ooxml::read(std::io::Cursor::new(std::fs::read(&src).unwrap())).unwrap();
            assert_eq!(back.body_text(), this.doc.body_text());
            // A command that edits goes through too
            this.run_cmd("selectall", cx);
            this.run_cmd("bold", cx);
            assert_ne!(this.status.to_string(), ui::t!("docx_view_only"), "a command was refused");
            assert!(this.dirty, "the command changed nothing");
            // The same docx with read_only=True is refused as before
            this.part_options(&PartOptions { read_only: true, pages: true, history: true, ribbon: false });
            let now = this.doc.body_text();
            ui::handler::replace(this, None, "漢");
            assert_eq!(this.doc.body_text(), now, "typing changed a read-only part");
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// **Not a test: the save check of docx files.** For each path listed in
    /// the file named by `OW_SAVE_CHECK_LIST` (one per line) this opens a copy
    /// the way the `Doc` control does (editable part), types "字" at the
    /// start of the body, saves in place, and leaves `orig.docx`,
    /// `saved.docx`, `before.txt`, `after.txt` and `status.txt` (and, with
    /// `OW_SAVE_CHECK_PDF` set, `orig.pdf` and `saved.pdf`, the engine's print
    /// of the file before and of the saved file opened again) in
    /// `$OW_SAVE_CHECK_OUT/<n>/`. `tools/docx_save_check.py` runs it and
    /// compares the files. Run with `--ignored`.
    #[gpui::test]
    #[ignore]
    fn docx_save_check(cx: &mut gpui::TestAppContext) {
        let (Ok(list), Ok(out)) = (std::env::var("OW_SAVE_CHECK_LIST"), std::env::var("OW_SAVE_CHECK_OUT")) else {
            return;
        };
        let list = std::fs::read_to_string(list).unwrap();
        for (n, line) in list.lines().filter(|l| !l.trim().is_empty()).enumerate() {
            let dir = std::path::Path::new(&out).join(format!("{n:03}"));
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::copy(line, dir.join("orig.docx")).unwrap();
            let saved = dir.join("saved.docx");
            std::fs::copy(line, &saved).unwrap();
            std::fs::write(dir.join("src.txt"), line).unwrap();
            let w = part(cx);
            // A panic in one file (a debug build's overflow check, say) is
            // recorded and the next file is tried
            let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            w.update(cx, |this, _| {
                this.part_options(&PartOptions { read_only: false, pages: true, history: true, ribbon: false });
                let t0 = std::time::Instant::now();
                let r = this.part_open(Some(&saved));
                let mut status = format!("open: {r:?}");
                let t_open = t0.elapsed();
                if r.is_ok() {
                    std::fs::write(dir.join("before.txt"), this.doc.body_text()).unwrap();
                    let pdf = std::env::var("OW_SAVE_CHECK_PDF").is_ok();
                    if pdf {
                        this.write_pdf(&dir.join("orig.pdf"));
                    }
                    this.ed.move_to(0, false);
                    let t1 = std::time::Instant::now();
                    ui::handler::replace(this, None, "字");
                    let t_edit = t1.elapsed();
                    status += &format!("\nview_only: {} dirty: {}", this.view_only, this.dirty);
                    let t2 = std::time::Instant::now();
                    status += &format!("\nsave: {:?}", this.part_save(None));
                    // Where a slow file spends its time (a document that freezes the app)
                    status += &format!("\ntimes: open {:.1?} edit {:.1?} save {:.1?}", t_open, t_edit, t2.elapsed());
                    status += &format!("\nnotes: {:?}", this.notes);
                    std::fs::write(dir.join("after.txt"), this.doc.body_text()).unwrap();
                    if pdf {
                        // The saved file as the control would show it when opened again
                        let _ = this.part_open(Some(&saved));
                        this.write_pdf(&dir.join("saved.pdf"));
                    }
                }
                std::fs::write(dir.join("status.txt"), status).unwrap();
                this.part_close();
            });
            }));
            if caught.is_err() {
                std::fs::write(dir.join("status.txt"), "panic").unwrap();
            }
        }
    }

    /// An empty `src` is an empty document; a missing file is an error
    #[gpui::test]
    fn opening_a_missing_file_is_an_error(cx: &mut gpui::TestAppContext) {
        let w = part(cx);
        w.update(cx, |this, _| {
            assert!(this.part_open(Some(std::path::Path::new("/nonexistent/x.adoc"))).is_err());
            assert!(this.part_open(None).is_ok());
            assert_eq!(this.part_get_adoc().trim(), "");
        });
    }

    /// A copy of sample/報告書.docx with a tracked insertion (`w:ins`,
    /// ECMA-376 17.13.5.18) in its first paragraph
    fn docx_with_a_tracked_change(dst: &std::path::Path) {
        use std::io::{Read, Write};
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../sample/報告書.docx");
        let mut zip_in = zip::ZipArchive::new(std::fs::File::open(src).unwrap()).unwrap();
        let mut zout = zip::ZipWriter::new(std::fs::File::create(dst).unwrap());
        let o: zip::write::FileOptions<'_, ()> = Default::default();
        for i in 0..zip_in.len() {
            let mut f = zip_in.by_index(i).unwrap();
            let name = f.name().to_string();
            let mut b = Vec::new();
            f.read_to_end(&mut b).unwrap();
            if name == "word/document.xml" {
                let x = String::from_utf8(b).unwrap();
                let at = x.find("</w:p>").unwrap();
                let x = format!(
                    "{}<w:ins w:id=\"9001\" w:author=\"t\" w:date=\"2026-10-21T00:00:00Z\"><w:r><w:t>追加</w:t></w:r></w:ins>{}",
                    &x[..at], &x[at..]
                );
                b = x.into_bytes();
            }
            zout.start_file(name, o).unwrap();
            zout.write_all(&b).unwrap();
        }
        zout.finish().unwrap();
    }

    /// The text of `word/document.xml` of a saved docx
    fn document_xml(path: &std::path::Path) -> String {
        use std::io::Read;
        let mut z = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
        let mut s = String::new();
        z.by_name("word/document.xml").unwrap().read_to_string(&mut s).unwrap();
        s
    }

    /// A docx with tracked changes is shown with them and saved with them
    /// (2026-10-31): `save()` of the control writes the file, the insertion is
    /// still an insertion by its author, and a character typed next to it is
    /// not marked as a change.
    #[gpui::test]
    fn a_part_saves_a_docx_with_tracked_changes(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("ow-part-track-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("t.docx");
        docx_with_a_tracked_change(&src);
        let w = part(cx);
        w.update(cx, |this, _| {
            this.part_options(&PartOptions { read_only: false, pages: true, history: true, ribbon: false });
            this.part_open(Some(&src)).unwrap();
            assert!(this.doc.tracked_changes, "the changes were not noticed");
            // The text is the accepted view: the inserted text is in the body
            assert!(this.doc.body_text().contains("追加"));
            // Not edited yet: saved all the same
            assert_eq!(this.part_save(None), Ok(src.clone()));
            let xml = document_xml(&src);
            assert!(xml.contains(r#"w:author="t" w:date="2026-10-21T00:00:00Z""#) && xml.contains("追加"), "{xml}");
            // Edited: saved, and the insertion is not lost
            ui::handler::replace(this, None, "字");
            assert!(this.dirty);
            assert_eq!(this.part_save(None), Ok(src.clone()));
            assert!(!this.dirty);
            let xml = document_xml(&src);
            assert_eq!(xml.matches("<w:ins ").count(), 1, "{xml}");
            assert!(xml.contains("追加"), "{xml}");
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A copy of sample/報告書.docx with a footnote mark that has no `w:id`
    /// inside its first paragraph: the reader notes that a save loses it
    fn docx_with_a_lossy_note(dst: &std::path::Path) {
        use std::io::{Read, Write};
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../sample/報告書.docx");
        let mut zip_in = zip::ZipArchive::new(std::fs::File::open(src).unwrap()).unwrap();
        let mut zout = zip::ZipWriter::new(std::fs::File::create(dst).unwrap());
        let o: zip::write::FileOptions<'_, ()> = Default::default();
        for i in 0..zip_in.len() {
            let mut f = zip_in.by_index(i).unwrap();
            let name = f.name().to_string();
            let mut b = Vec::new();
            f.read_to_end(&mut b).unwrap();
            if name == "word/document.xml" {
                let x = String::from_utf8(b).unwrap();
                let at = x.find("</w:p>").unwrap();
                let x = format!("{}<w:r><w:footnoteReference/></w:r>{}", &x[..at], &x[at..]);
                b = x.into_bytes();
            }
            zout.start_file(name, o).unwrap();
            zout.write_all(&b).unwrap();
        }
        zout.finish().unwrap();
    }

    /// What the reader notes stays available to the program (`part_warnings`),
    /// and a save warns only when the format itself loses everything but the
    /// text (like Euro-Office). Nothing stops: opening and saving go on.
    #[gpui::test]
    fn a_part_gives_the_warnings_and_goes_on(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("ow-part-warn-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("w.docx");
        docx_with_a_lossy_note(&src);
        let w = part(cx);
        w.update(cx, |this, _| {
            this.part_options(&PartOptions::default());
            assert!(this.part_warnings().is_empty());
            // Opening succeeds and the notes are there
            this.part_open(Some(&src)).unwrap();
            let warnings = this.part_warnings();
            assert!(warnings.iter().any(|n| n.contains("保存で失われる")), "{warnings:?}");
            // Nothing was saved yet: nothing to report from a save
            assert!(this.part_take_save_warnings().is_empty());
            // A save to the same docx is only a save: the notes stay in
            // `part_warnings`, a save does not repeat them
            assert_eq!(this.part_save(None), Ok(src.clone()));
            assert!(!this.dirty);
            assert!(this.part_take_save_warnings().is_empty());
            // A font that is replaced is a note of opening and does not warn
            let plain = dir.join("p.docx");
            std::fs::copy(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../sample/報告書.docx"), &plain).unwrap();
            this.part_open(Some(&plain)).unwrap();
            assert_eq!(this.part_save(None), Ok(plain.clone()));
            assert!(this.part_take_save_warnings().is_empty());
            // A save to a text format loses everything but the text: one warning
            let txt = dir.join("p.txt");
            assert_eq!(this.part_save(Some(&txt)), Ok(txt.clone()));
            let lost = this.part_take_save_warnings();
            assert_eq!(lost, vec![ui::t!("save_keeps_only_text").to_string()], "{lost:?}");
            assert!(this.part_take_save_warnings().is_empty(), "reported twice");
            // The file is a .txt now: saving it again to .txt is not a change of format
            assert_eq!(this.part_save(None), Ok(txt.clone()));
            assert!(this.part_take_save_warnings().is_empty());
            // A text file saved as text does not warn; saved as another text format it does
            this.part_open(Some(&txt)).unwrap();
            assert_eq!(this.part_save(None), Ok(txt.clone()));
            assert!(this.part_take_save_warnings().is_empty());
            let toml = dir.join("p.toml");
            assert_eq!(this.part_save(Some(&toml)), Ok(toml.clone()));
            assert_eq!(this.part_take_save_warnings().len(), 1);
            // Markdown keeps headings, lists and tables: a save to it is not the loss of the format
            // itself, so there is no warning (what it could not hold is in the notes)
            this.part_open(Some(&txt)).unwrap();
            let md = dir.join("p.md");
            assert_eq!(this.part_save(Some(&md)), Ok(md.clone()));
            assert!(this.part_take_save_warnings().is_empty());
            // A save that keeps the structure is only a save: no warning
            this.part_open(None).unwrap();
            assert!(this.part_warnings().is_empty());
            this.part_set_adoc("= 題\n\n本文\n").unwrap();
            let adoc = dir.join("p.adoc");
            assert_eq!(this.part_save(Some(&adoc)), Ok(adoc.clone()));
            let left = this.part_take_save_warnings();
            assert!(left.is_empty(), "{left:?}");
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A save writes the version before it under `.jo-history`, unless the
    /// program asked for no history
    #[gpui::test]
    fn history_follows_the_option(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("ow-part-hist-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for (history, name) in [(true, "with"), (false, "without")] {
            let d = dir.join(name);
            std::fs::create_dir_all(&d).unwrap();
            let src = d.join("h.docx");
            std::fs::copy(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../sample/報告書.docx"), &src).unwrap();
            let w = part(cx);
            w.update(cx, |this, _| {
                this.part_options(&PartOptions { history, ..PartOptions::default() });
                this.part_open(Some(&src)).unwrap();
                ui::handler::replace(this, None, "字");
                assert_eq!(this.part_save(None), Ok(src.clone()));
            });
            assert_eq!(d.join(".jo-history").exists(), history, "history = {history}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The application's save (Ctrl+S, Save As) writes the changes too
    #[gpui::test]
    fn the_application_saves_a_docx_with_tracked_changes(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("ow-app-track-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("t.docx");
        docx_with_a_tracked_change(&src);
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _| {
            this.open(src.clone());
            assert!(this.doc.tracked_changes);
            // A docx is shown and not edited unless the setting says so
            this.view_only = false;
            ui::handler::replace(this, None, "字");
            this.save_to(dir.join("copy.docx"));
            let xml = document_xml(&dir.join("copy.docx"));
            assert_eq!(xml.matches("<w:ins ").count(), 1, "{xml}");
            assert!(xml.contains("追加"), "{xml}");
        });
        let _ = std::fs::remove_dir_all(&dir);
    }
}

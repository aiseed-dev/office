//! Tests that really run Python for the macros of a document (stage 3 of
//! docs/design/python-macro.ja.adoc): the macro is a process in the sandbox of
//! the app that attaches to the open document through the socket. Where there is
//! no Python they say `NOT RUN` on stderr (they do not pass silently).

use crate::*;
use std::path::{Path, PathBuf};

/// The work folder and the queue of the sockets are process-wide: one test at a time
pub(crate) static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn python(test: &str) -> Option<PathBuf> {
    use std::io::Write as _;
    let found = ["../.venv/bin/python", ".venv/bin/python"].iter().map(PathBuf::from).find(|p| p.exists());
    if found.is_none() {
        let _ = writeln!(std::io::stderr(), "NOT RUN: {test} needs the .venv of the repository (a Python with officework)");
    }
    found.and_then(|p| std::fs::canonicalize(p).ok())
}

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("ow-wm-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A binder with the given macro files (module `macros.<name>`) and the entries of
/// its pyproject.toml (`"name" = "module:attr"`)
fn binder(tag: &str, macros: &[(&str, &str)]) -> PathBuf {
    let b = scratch(tag);
    std::fs::create_dir_all(b.join("macros")).unwrap();
    std::fs::write(b.join("macros/__init__.py"), "").unwrap();
    let mut toml = String::from("[project]\nname = \"t\"\nversion = \"0.1.0\"\n\n[project.entry-points.\"officework.plugins\"]\n");
    for (n, code) in macros {
        std::fs::write(b.join(format!("macros/{n}.py")), code).unwrap();
        toml.push_str(&format!("\"{n}\" = \"macros.{n}:main\"\n"));
    }
    std::fs::write(b.join("pyproject.toml"), toml).unwrap();
    // The folder is the user's own in these tests: its code may run
    pyrun::trust::trust_in_memory(&b);
    b
}

/// What the app does with one request: the gate of a macro socket, then the document
fn serve(this: &mut Writer, req: &ops::Req) -> String {
    match req.scope.as_deref() {
        Some(sc) => match ops::macro_gate(sc, &req.line) {
            Err(e) => e,
            Ok(()) if sc.tab != this.tab_id() => ops::err("the document of this macro is closed"),
            Ok(()) => crate::rpc::handle(this, &req.line),
        },
        None => crate::rpc::handle(this, &req.line),
    }
}

/// Runs the entry the way the app does (the command of `macro_command`, one group
/// of undo) and serves the socket on this thread while it runs.
/// Returns (finished, stdout, stderr).
fn run_entry(this: &mut Writer, b: &Path, name: &str, secs: u64) -> (bool, String, String) {
    let queue = ops::queue();
    let found = pyrun::entry::discover_here_in(Some(b));
    let e = found.get(pyrun::entry::PLUGINS, name).unwrap_or_else(|| panic!("{name} is not found: {:?}", found.entries)).clone();
    let (mut cmd, dir, sock) =
        crate::doc::macro_command(Some(b), Some(b), &e.module, &e.attr, this.path.as_deref(), this.tab_id()).unwrap();
    assert!(sock.is_some(), "the macro socket did not open");
    cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
    for (k, v) in pyrun::py_env() {
        cmd.env(k, v);
    }
    this.macro_batch = Some(std::time::Instant::now());
    this.acted = false;
    let mut child = cmd.spawn().expect("python did not start");
    let start = std::time::Instant::now();
    let mut finished = true;
    loop {
        let reqs: Vec<ops::Req> = std::mem::take(&mut *queue.lock().unwrap());
        for req in reqs {
            let resp = serve(this, &req);
            let _ = req.reply.send(resp);
        }
        if child.try_wait().unwrap().is_some() {
            break;
        }
        if start.elapsed().as_secs() >= secs {
            let _ = child.kill();
            finished = false;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    this.macro_batch = None;
    this.acted = false;
    let o = child.wait_with_output().unwrap();
    drop(sock);
    let _ = std::fs::remove_dir_all(&dir);
    (
        finished && o.status.success(),
        String::from_utf8_lossy(&o.stdout).to_string(),
        String::from_utf8_lossy(&o.stderr).to_string(),
    )
}

/// A document of three paragraphs, the first of which has a field named 氏名
fn form() -> typeset::Document {
    let mut doc = typeset::Document::plain("氏名: 未記入\n受注は3件。\n末尾の段落。");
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

fn write_file(doc: &typeset::Document, p: &Path) {
    if p.extension().is_some_and(|e| e == "odt") {
        let f = std::fs::File::create(p).unwrap();
        odt::write_with(doc, std::io::BufWriter::new(f), &odt::WriteOptions::default()).unwrap();
    } else {
        let f = std::fs::File::create(p).unwrap();
        ooxml::write_with(doc, None::<std::io::Cursor<Vec<u8>>>, std::io::BufWriter::new(f)).unwrap();
    }
}

const REPLACE: &str = r#"from officework.app import doc

def main():
    d = doc.Doc.attach()
    i = d.find_blocks("受注は3件")[0][0]
    d.replace_blocks(i, i, "受注は4件。")
    d.insert_blocks(d.block_count, "|===\n|品目|数\n|外壁|3\n|===\n")
    try:
        print("fields", d.fill("氏名", "山田太郎"), d.extract("氏名"))
    except KeyError:
        print("no such field")
    print("blocks", d.block_count, [h for h in d.outline()])
"#;

/// A macro replaces a block, inserts a table and fills a field of the open
/// document; the run is one step of Ctrl+Z, the paragraph it did not address
/// is as it was, and the saved file holds the change
fn replace_insert_fill(ext: &str, cx: &mut gpui::TestAppContext) {
    let name = format!("replace_insert_fill_{ext}");
    let Some(_) = python(&name) else { return };
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let b = binder(&name, &[("編集", REPLACE)]);
    let file = b.join(format!("報告.{ext}"));
    write_file(&form(), &file);
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, _| {
        this.open(file.clone());
        assert_eq!(this.path.as_deref(), Some(file.as_path()));
        let before = this.undo_stack.len();
        let first = this.doc.body_text();
        let (ok, out, err) = run_entry(this, &b, "編集", 60);
        assert!(ok, "the macro failed:\n{out}\n{err}");
        assert!(this.doc.body_text().contains("受注は4件。"), "{}", this.doc.body_text());
        assert!(this.doc.body_text().contains("末尾の段落。"), "the paragraph it did not address is gone");
        assert_eq!(this.doc.tables().count(), 1, "the table was not inserted");
        if ext == "odt" {
            assert!(out.contains("no such field"), "{out}");
        }
        if ext == "docx" {
            assert!(out.contains("fields 1 山田太郎"), "{out}");
            assert!(this.doc.body_text().contains("山田太郎"), "{}", this.doc.body_text());
        }
        assert_eq!(this.undo_stack.len(), before + 1, "the run is one step of Ctrl+Z");
        // It is saved as the file it was, with the change in it
        this.save_to(file.clone());
        let back: typeset::Document = if ext == "odt" {
            odt::read(std::fs::File::open(&file).unwrap()).unwrap().0
        } else {
            ooxml::read(std::fs::File::open(&file).unwrap()).unwrap().0
        };
        assert!(back.body_text().contains("受注は4件。") && back.tables().count() == 1, "{}", back.body_text());
        // One Ctrl+Z takes the whole run back
        this.undo_step();
        assert_eq!(this.doc.body_text(), first);
        assert_eq!(this.doc.tables().count(), 0);
    });
    let _ = std::fs::remove_dir_all(&b);
}

#[gpui::test]
fn a_macro_edits_the_open_docx_in_one_undo_step(cx: &mut gpui::TestAppContext) {
    replace_insert_fill("docx", cx);
}

#[gpui::test]
fn a_macro_edits_the_open_odt_in_one_undo_step(cx: &mut gpui::TestAppContext) {
    replace_insert_fill("odt", cx);
}

/// The same macro, with only the open call swapped, does the same on a file
/// (`officework.doc`) and on the open document (`officework.app.doc`)
#[gpui::test]
fn a_macro_of_the_blocks_runs_unchanged_on_a_file_and_on_the_open_document(cx: &mut gpui::TestAppContext) {
    let Some(py) = python("a_macro_of_the_blocks_runs_unchanged") else { return };
    // The file is edited by the engine; the screens job on GitHub has only the Python part of officework
    let engine = std::process::Command::new(&py).args(["-c", "import officework._sheet"]).output().unwrap();
    if !engine.status.success() {
        use std::io::Write as _;
        let _ = writeln!(std::io::stderr(), "NOT RUN: a_macro_of_the_blocks_runs_unchanged needs the engine of officework (officework._sheet)");
        return;
    }
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    const BODY: &str = "    i = d.find_blocks(\"受注は3件\")[0][0]\n    d.replace_blocks(i, i, \"受注は4件。\\n\\n* 外壁\\n* 屋根\")\n    d.insert_blocks(d.block_count, \"|===\\n|品目|数\\n|外壁|3\\n|===\\n\")\n    d.delete_blocks(0)\n";
    let live = format!("from officework.app import doc\n\ndef main():\n    d = doc.Doc.attach()\n{BODY}");
    let b = binder("swap", &[("編集", &live)]);
    let file = b.join("報告.docx");
    write_file(&form(), &file);
    let on_file = b.join("file.py");
    std::fs::write(
        &on_file,
        format!("import sys\nfrom officework import doc\n\ndef main():\n    d = doc.Document(sys.argv[1])\n{BODY}    print(d.adoc())\n\nmain()\n"),
    )
    .unwrap();
    let o = std::process::Command::new(&py).arg(&on_file).arg(&file).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let from_file = String::from_utf8_lossy(&o.stdout).trim().to_string();
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, _| {
        this.open(file.clone());
        let (ok, out, err) = run_entry(this, &b, "編集", 60);
        assert!(ok, "{out}\n{err}");
        let live = typeset::adoc::write(&this.doc);
        assert_eq!(live.trim(), from_file, "the file and the open document differ");
    });
    let _ = std::fs::remove_dir_all(&b);
}

/// In a document that is only shown a macro reads, and what it writes is refused
/// with the protection message
#[gpui::test]
fn a_macro_reads_a_view_only_document_and_is_refused_when_it_writes(cx: &mut gpui::TestAppContext) {
    let Some(_) = python("a_macro_reads_a_view_only_document") else { return };
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let b = binder(
        "viewonly",
        &[
            ("読む", "from officework.app import doc\n\ndef main():\n    d = doc.Doc.attach()\n    print(\"read_only\", d.read_only, d.block_count, d.find_blocks(\"受注\"))\n    d.export(__import__('os').path.join(__import__('os').environ['OFFICEWORK_BINDER'], 'copy.pdf'))\n"),
            ("書く", "from officework.app import doc\n\ndef main():\n    doc.Doc.attach().replace_blocks(1, 1, \"x\")\n"),
        ],
    );
    let file = b.join("報告.docx");
    write_file(&form(), &file);
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, _| {
        this.open(file.clone());
        this.view_only = true;
        let (ok, out, err) = run_entry(this, &b, "読む", 60);
        assert!(ok, "{out}\n{err}");
        assert!(out.contains("read_only True 3"), "{out}");
        assert!(b.join("copy.pdf").exists(), "a document that is only shown can be exported");
        let first = this.doc.body_text();
        let (ok, _, err) = run_entry(this, &b, "書く", 60);
        assert!(!ok, "the edit was not refused");
        assert!(err.contains(&this.protection_message().to_string()), "{err}");
        assert_eq!(this.doc.body_text(), first);
        assert_eq!(this.undo_stack.len(), 0);
    });
    let _ = std::fs::remove_dir_all(&b);
}

/// A macro that does not finish is stopped; what it had done is still one step
#[gpui::test]
fn a_macro_that_does_not_finish_is_stopped(cx: &mut gpui::TestAppContext) {
    let Some(_) = python("a_macro_that_does_not_finish_is_stopped") else { return };
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let b = binder(
        "timeout",
        &[("止まらない", "import time\nfrom officework.app import doc\n\ndef main():\n    d = doc.Doc.attach()\n    d.replace_blocks(1, 1, \"変えた。\")\n    time.sleep(60)\n")],
    );
    let file = b.join("報告.docx");
    write_file(&form(), &file);
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, _| {
        this.open(file.clone());
        let start = std::time::Instant::now();
        let (ok, _, _) = run_entry(this, &b, "止まらない", 3);
        assert!(!ok);
        assert!(start.elapsed().as_secs() < 20, "it was not stopped");
        assert_eq!(this.undo_stack.len(), 1, "what it did before is one step");
        assert!(this.macro_batch.is_none());
    });
    // The limit the app uses is the one of calc
    assert_eq!(crate::doc::MACRO_LIMIT_SECS, 60);
    let _ = std::fs::remove_dir_all(&b);
}

/// An error of the macro: the traceback names the macro's own file and line, which
/// the dialog marks
#[gpui::test]
fn the_traceback_of_a_macro_names_its_own_line(cx: &mut gpui::TestAppContext) {
    let Some(_) = python("the_traceback_of_a_macro_names_its_own_line") else { return };
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let b = binder("trace", &[("こわれる", "from officework.app import doc\n\ndef main():\n    d = doc.Doc.attach()\n    d.replace_blocks(99, 99, \"x\")\n")]);
    let file = b.join("報告.docx");
    write_file(&form(), &file);
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, _| {
        this.open(file.clone());
        let (ok, _, err) = run_entry(this, &b, "こわれる", 60);
        assert!(!ok);
        assert!(err.contains("こわれる.py\", line 5"), "{err}");
        assert!(err.contains("範囲の外"), "the reason of the app is in the error: {err}");
        assert_eq!(this.undo_stack.len(), 0, "a refused edit leaves no step");
    });
    let _ = std::fs::remove_dir_all(&b);
}

/// A pressed macro may export into its binder and is refused outside it.
#[gpui::test]
fn a_pressed_macro_exports_only_into_its_binder(cx: &mut gpui::TestAppContext) {
    let Some(_) = python("a_pressed_macro_exports_only_into_its_binder") else { return };
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let outside = scratch("export-outside");
    let code = format!(
        "import os\nfrom officework.app import doc\n\ndef main():\n    d = doc.Doc.attach()\n    \
         d.export(os.path.join(os.environ['OFFICEWORK_BINDER'], 'in.pdf'))\n    print('inside ok')\n    \
         try:\n        d.export({:?})\n        print('outside ALLOWED')\n    \
         except Exception as e:\n        print('outside refused', e)\n",
        outside.join("out.pdf").to_string_lossy()
    );
    let b = binder("export-gate", &[("書き出す", &code)]);
    let file = b.join("報告.docx");
    write_file(&form(), &file);
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, _| {
        this.open(file.clone());
        let (ok, out, err) = run_entry(this, &b, "書き出す", 60);
        assert!(ok, "{out}\n{err}");
        assert!(out.contains("inside ok") && b.join("in.pdf").exists(), "{out}");
        assert!(out.contains("outside refused") && out.contains("only inside the open folder"), "{out}");
        assert!(!outside.join("out.pdf").exists(), "a file was written outside the binder");
    });
    let _ = std::fs::remove_dir_all(&b);
    let _ = std::fs::remove_dir_all(&outside);
}

/// A button of the Plugins tab (`py:<name>`) starts the `officework.ribbon` entry on
/// this document; a name the binder does not have is told, not ignored
#[gpui::test]
fn a_ribbon_button_of_the_user_starts_its_entry(cx: &mut gpui::TestAppContext) {
    let Some(_) = python("a_ribbon_button_of_the_user_starts_its_entry") else { return };
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let b = scratch("ribbon");
    std::fs::create_dir_all(b.join("macros")).unwrap();
    std::fs::write(b.join("macros/__init__.py"), "").unwrap();
    std::fs::write(b.join("macros/帳票.py"), "def 請求書():\n    pass\n").unwrap();
    std::fs::write(
        b.join("pyproject.toml"),
        "[project]\nname = \"t\"\nversion = \"0.1.0\"\n\n[project.entry-points.\"officework.ribbon\"]\n\"請求書を作る\" = \"macros.帳票:請求書\"\n",
    )
    .unwrap();
    let file = b.join("報告.docx");
    write_file(&form(), &file);
    pyrun::set_work_dir(Some(b.clone()));
    pyrun::trust::trust_in_memory(&b);
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, cx| {
        this.open(file.clone());
        this.run_cmd("py:請求書を作る", cx);
        assert!(this.macro_batch.is_some(), "the entry did not start: {}", this.status);
        assert!(this.status.contains("請求書を作る"), "{}", this.status);
        this.macro_batch = None;
        this.run_cmd("py:ない名前", cx);
        assert!(this.macro_batch.is_none(), "an entry that is not there started");
        assert!(this.status.contains("ない名前"), "{}", this.status);
    });
    pyrun::set_work_dir(None);
    let _ = std::fs::remove_dir_all(&b);
}

/// A user's typing, as the editor takes it
fn type_in(this: &mut Writer, s: &str) {
    this.before_edit(true);
    this.ed.insert(s);
    this.on_edited();
}

/// **A recording replayed on a copy of the starting document gives the same
/// document.** The user types, adds a paragraph, fills a field, inserts a table and
/// makes a heading; the recording is a macro that runs as it stands
#[gpui::test]
fn a_recording_replayed_on_a_copy_gives_the_same_document(cx: &mut gpui::TestAppContext) {
    let Some(_) = python("a_recording_replayed_on_a_copy") else { return };
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let b = scratch("rec");
    let start = b.join("開始.docx");
    let copy = b.join("写し.docx");
    write_file(&form(), &start);
    std::fs::copy(&start, &copy).unwrap();
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    let w2 = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    let (script, want) = w.update(cx, |this, cx| {
        this.open(start.clone());
        this.rec_start();
        assert!(this.rec.is_some());
        // 1. typing at the end of the second paragraph
        this.ed.move_to(this.ed.text().lines().take(2).map(|l| l.len() + 1).sum::<usize>() - 1, false);
        type_in(this, "(追記)");
        // 2. a new paragraph at the end
        this.ed.move_to(this.ed.text().len(), false);
        type_in(this, "\n新しい段落です。");
        // 3. a field
        let r = crate::rpc::handle(this, r#"{"cmd":"fill_field","name":"氏名","value":"山田太郎"}"#);
        assert!(r.contains("\"filled\":1"), "{r}");
        // 4. a table
        this.ed.move_to(this.ed.text().len(), false);
        this.run_cmd("instable-go", cx);
        // 5. a heading (a block replaced by the socket)
        let r = crate::rpc::handle(this, r#"{"cmd":"replace_blocks","from":2,"to":2,"adoc":"== 末尾の見出し\n"}"#);
        assert!(r.contains("\"replaced\":1"), "{r}");
        let script = this.rec_stop().expect("it was recording");
        (script, typeset::adoc::write(&this.doc))
    });
    assert!(script.contains("def main():") && script.contains("doc.Doc.attach()"), "{script}");
    assert!(script.contains("d.fill(\"氏名\", \"山田太郎\")"), "the field is written as a fill: {script}");
    assert!(script.contains("d.insert_blocks(") && script.contains("d.replace_blocks("), "{script}");
    // It is a macro of the binder now: the entry is in pyproject.toml and the file is a module
    std::fs::create_dir_all(b.join("macros")).unwrap();
    std::fs::write(b.join("macros/__init__.py"), "").unwrap();
    std::fs::write(b.join("macros/記録.py"), &script).unwrap();
    std::fs::write(
        b.join("pyproject.toml"),
        "[project]\nname = \"t\"\nversion = \"0.1.0\"\n\n[project.entry-points.\"officework.plugins\"]\n\"記録\" = \"macros.記録:main\"\n",
    )
    .unwrap();
    w2.update(cx, |this, _| {
        this.open(copy.clone());
        let (ok, out, err) = run_entry(this, &b, "記録", 60);
        assert!(ok, "the recording did not run:\n{script}\n{out}\n{err}");
        assert_eq!(typeset::adoc::write(&this.doc), want, "the copy is not the same document\n{script}");
        assert_eq!(this.doc.tables().count(), 1);
        assert!(this.doc.body_text().contains("山田太郎"));
        assert_eq!(this.undo_stack.len(), 1, "the replay is one step");
    });
    let _ = std::fs::remove_dir_all(&b);
}

/// **Red and centred, recorded and replayed.** A paragraph is selected and made red (the Home
/// tab's font colour) and centred; the recording has a `format_blocks` line, and the macro on a
/// copy of the starting document gives the same look.
#[gpui::test]
fn a_look_that_asciidoc_cannot_say_is_recorded_and_replays(cx: &mut gpui::TestAppContext) {
    let Some(_) = python("a_look_is_recorded_and_replays") else { return };
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let b = scratch("rec-look");
    let start = b.join("開始.docx");
    let copy = b.join("写し.docx");
    write_file(&form(), &start);
    std::fs::copy(&start, &copy).unwrap();
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    let w2 = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    let (script, want) = w.update(cx, |this, cx| {
        this.open(start.clone());
        this.rec_start();
        // Select the whole second paragraph
        let text = this.ed.text().to_string();
        let first = text.lines().next().map_or(0, |l| l.len() + 1);
        let second = text[first..].lines().next().map_or(0, |l| l.len());
        this.ed.move_to(first, false);
        this.ed.move_to(first + second, true);
        this.choose_list("sp-fontcolor", "C00000", cx);
        this.run_cmd("align-center", cx);
        let script = this.rec_stop().expect("it was recording");
        let want: Vec<_> = (0..this.doc.blocks.len()).filter_map(|i| typeset::blocks::look_of(&this.doc, i)).collect();
        (script, want)
    });
    assert!(script.contains("d.format_blocks(") && script.contains("color=\"C00000\"") && script.contains("align=\"center\""), "{script}");
    std::fs::create_dir_all(b.join("macros")).unwrap();
    std::fs::write(b.join("macros/__init__.py"), "").unwrap();
    std::fs::write(b.join("macros/記録.py"), &script).unwrap();
    std::fs::write(
        b.join("pyproject.toml"),
        "[project]\nname = \"t\"\nversion = \"0.1.0\"\n\n[project.entry-points.\"officework.plugins\"]\n\"記録\" = \"macros.記録:main\"\n",
    )
    .unwrap();
    w2.update(cx, |this, _| {
        this.open(copy.clone());
        let (ok, out, err) = run_entry(this, &b, "記録", 60);
        assert!(ok, "the recording did not run:\n{script}\n{out}\n{err}");
        let got: Vec<_> = (0..this.doc.blocks.len()).filter_map(|i| typeset::blocks::look_of(&this.doc, i)).collect();
        assert_eq!(got, want, "the copy does not have the same look\n{script}");
    });
    let _ = std::fs::remove_dir_all(&b);
}

/// What is done while paused is not recorded; what blocks cannot say becomes a
/// comment line; a recording that saw nothing is a macro that does nothing
#[gpui::test]
fn the_recorder_pauses_and_says_what_it_cannot_write(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, cx| {
        this.native = false;
        this.set_doc(form());
        this.run_cmd("macros-pause", cx);
        assert!(this.rec.is_none(), "pause without a recording does nothing");
        this.rec_start();
        this.ed.move_to(this.ed.text().len(), false);
        type_in(this, "A");
        this.rec_pause_toggle();
        type_in(this, "B");
        this.checkpoint(false);
        this.acted = false;
        this.rec_pause_toggle();
        this.acted = false;
        this.checkpoint(false);
        this.acted = false;
        type_in(this, "C");
        // A change of the page is not a block
        this.set_page(|pg| pg.w_mm += 10.0);
        let script = this.rec_stop().unwrap();
        // A is a step of its own; B (typed while paused) is not a step; C is one, and
        // the block it rewrites is the block as it is
        let steps: Vec<&str> = script.lines().filter(|l| l.trim_start().starts_with("d.")).collect();
        assert_eq!(steps.len(), 2, "{script}");
        assert!(steps[0].contains("A\\n") && !steps[0].contains('B'), "{script}");
        assert!(steps[1].contains("ABC"), "{script}");
        assert!(script.contains("# Not recorded: a change of the page"), "{script}");
        // Nothing seen
        this.rec_start();
        let empty = this.rec_stop().unwrap();
        assert!(empty.contains("No operation was recorded") && empty.contains("pass"), "{empty}");
        assert!(this.rec.is_none());
    });
}

/// The button of the notice trusts the stopped folder, and its macros are listed
/// at once.
#[gpui::test]
fn the_notice_button_trusts_the_folder_and_its_macros_appear(cx: &mut gpui::TestAppContext) {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let b = scratch("notice");
    std::fs::create_dir_all(b.join("macros")).unwrap();
    std::fs::write(b.join("macros/__init__.py"), "").unwrap();
    std::fs::write(b.join("macros/n.py"), "def main():\n    pass\n").unwrap();
    std::fs::write(
        b.join("pyproject.toml"),
        "[project]\nname = \"t\"\nversion = \"0.1.0\"\n\n[project.entry-points.\"officework.plugins\"]\n\"Notice macro\" = \"macros.n:main\"\n",
    )
    .unwrap();
    pyrun::set_work_dir(Some(b.clone()));
    // `trust` writes the list: it must go to the HOME of the test, never to the real one
    assert!(
        pyrun::config_dir().starts_with(std::env::temp_dir()),
        "the trust list would be written outside the temp folder: {}",
        pyrun::config_dir().display()
    );
    assert!(pyrun::entry::discover_here().get(pyrun::entry::PLUGINS, "Notice macro").is_none());
    assert_eq!(pyrun::stopped_work_dir(), Some(b.clone()));
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, cx| {
        assert_eq!(this.folder_notice(), Some(b.clone()), "the notice is not shown");
        this.trust_open_folder(cx);
        assert!(this.status.contains(&b.display().to_string()), "{}", this.status);
        assert!(this.folder_notice().is_none());
    });
    assert!(pyrun::entry::discover_here().get(pyrun::entry::PLUGINS, "Notice macro").is_some());
    let _ = pyrun::trust::untrust(&b);
    pyrun::set_work_dir(None);
    let _ = std::fs::remove_dir_all(&b);
}


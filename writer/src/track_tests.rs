//! Recording of changes: switching it off keeps what was recorded, a file asks for it, it
//! covers the cells of tables, undo puts the base back, and text of other people is handled as a
//! deletion inside their insertion (2026-12-22, comparison with Euro-Office 9.3.8).

use crate::*;

struct Blank;
impl gpui::Render for Blank {
    fn render(&mut self, _: &mut gpui::Window, _: &mut gpui::Context<Self>) -> impl gpui::IntoElement {
        gpui::div()
    }
}

fn setup(cx: &mut gpui::TestAppContext) -> (gpui::WindowHandle<Blank>, gpui::Entity<Writer>) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    let win = cx.add_window(|_, _| Blank);
    (win, w)
}

fn with<R>(
    win: &gpui::WindowHandle<Blank>,
    w: &gpui::Entity<Writer>,
    cx: &mut gpui::TestAppContext,
    f: impl FnOnce(&mut Writer, &mut gpui::Window, &mut gpui::Context<Writer>) -> R,
) -> R {
    win.update(cx, |_, window, app| w.update(app, |this, cx| f(this, window, cx))).unwrap()
}

fn fresh(this: &mut Writer, d: Document) {
    this.native = false;
    this.view_only = false;
    this.track = false;
    this.track_base = None;
    this.set_doc(d);
    this.lay();
}

/// Replaces the bytes `a..b` of the text being edited by `s`, as typing does
fn edit(this: &mut Writer, a: usize, b: usize, s: &str) {
    this.before_edit(true);
    this.ed.move_to(a, false);
    this.ed.move_to(b, true);
    this.ed.insert(s);
    this.on_edited();
}

fn rev(k: typeset::RevKind, who: &str, n: usize) -> typeset::Revision {
    typeset::Revision::new(k, who, Some("2026-10-30T09:00:00Z".into()), n)
}

/// "abCDef" where "CD" was inserted by Aki
fn aki_doc() -> Document {
    let mut d = Document::plain("abCDef");
    if let typeset::Block::Para(p) = &mut d.blocks[0] {
        p.mark_inserted(2, 4, &rev(typeset::RevKind::Ins, "Aki", 0));
    }
    d
}

fn xml_of(this: &Writer) -> String {
    ooxml::write_document_xml(&this.doc_for_save(None))
}

fn table_doc() -> Document {
    let mut d = Document::plain("before");
    let cell = |t: &str| typeset::Cellbox {
        paragraphs: vec![typeset::Paragraph { runs: vec![typeset::Run { text: t.into(), size_pt: None, font: None, fmt: Default::default() }], ..Default::default() }],
        ..Default::default()
    };
    d.blocks.push(typeset::Block::Table(typeset::Table {
        col_mm: vec![30.0; 2],
        rows: vec![vec![cell("alpha"), cell("beta")], vec![cell("gamma"), cell("delta")]],
        ..Default::default()
    }));
    d.blocks.push(typeset::Block::Para(typeset::Paragraph { runs: vec![typeset::Run { text: "after".into(), size_pt: None, font: None, fmt: Default::default() }], ..Default::default() }));
    d
}

fn cell_texts(this: &Writer) -> Vec<String> {
    this.doc.tables().next().unwrap().rows.iter().flatten().map(cell_text).collect()
}

/// 17.13.5: switching recording off keeps what was recorded as changes of the document
#[gpui::test]
fn switching_tracking_off_keeps_what_was_recorded(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, _window, cx| {
        fresh(this, Document::plain("one two three"));
        this.run_cmd("track-changes", cx);
        assert!(this.track);
        edit(this, 4, 7, "2");
        this.run_cmd("track-changes", cx);
        assert!(!this.track);
        assert!(!this.doc.tracked_changes().is_empty(), "what was recorded is thrown away");
        let xml = xml_of(this);
        assert!(xml.contains("<w:ins ") && xml.contains("<w:del "), "{xml}");
        // typing after recording stopped is plain
        edit(this, 0, 0, "X");
        assert_eq!(xml_of(this).matches("<w:ins ").count(), 1);
    });
}

/// Reject all gives the text before, accept all the text after, also in the cells of a table
#[gpui::test]
fn reject_all_and_accept_all_cover_the_body_and_the_cells(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    for accept in [false, true] {
        with(&win, &w, cx, |this, _window, cx| {
            fresh(this, table_doc());
            this.run_cmd("track-changes", cx);
            // body
            this.switch_target(Target::Body);
            edit(this, 0, 6, "after-all");
            // a cell: replace "beta" by "BETA!", and delete "gamma" completely
            this.switch_target(Target::Cell { table: 0, row: 0, col: 1 });
            let n = this.ed.text().len();
            edit(this, 0, n, "BETA!");
            this.switch_target(Target::Cell { table: 0, row: 1, col: 0 });
            let n = this.ed.text().len();
            edit(this, 2, n, "");
            let xml = xml_of(this);
            assert!(xml.matches("<w:ins ").count() >= 2 && xml.matches("<w:del ").count() >= 3, "{xml}");
            let action = if accept { typeset::RevAction::Accept } else { typeset::RevAction::Reject };
            this.review_resolve(action, true);
            if accept {
                assert_eq!(this.doc.body_text(), "after-all\nafter");
                assert_eq!(cell_texts(this), ["alpha", "BETA!", "ga", "delta"]);
            } else {
                assert_eq!(this.doc.body_text(), "before\nafter");
                assert_eq!(cell_texts(this), ["alpha", "beta", "gamma", "delta"]);
            }
            assert!(this.doc.tracked_changes().is_empty());
        });
    }
}

/// Delete a word, Next, Reject all, Undo: the deletion stands once
#[gpui::test]
fn undo_of_reject_all_does_not_record_the_deletion_twice(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, window, cx| {
        fresh(this, Document::plain("First plain"));
        this.run_cmd("track-changes", cx);
        edit(this, 0, 6, "");
        this.review_goto(true);
        this.review_resolve(typeset::RevAction::Reject, true);
        assert_eq!(this.doc.body_text(), "First plain");
        this.undo(&ui::Undo, window, cx);
        assert_eq!(this.doc.body_text(), "plain");
        let xml = xml_of(this);
        assert_eq!(xml.matches("<w:del ").count(), 1, "{xml}");
        this.review_resolve(typeset::RevAction::Reject, true);
        assert_eq!(this.doc.body_text(), "First plain");
    });
}

/// 17.13.5.14: text another person inserted and I delete is a deletion inside their insertion;
/// text typed inside it is mine
#[gpui::test]
fn deleting_and_typing_in_the_insertion_of_another_person(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    for accept in [false, true] {
        with(&win, &w, cx, |this, _window, cx| {
            fresh(this, aki_doc());
            this.run_cmd("track-changes", cx);
            // delete "D" (theirs) and type "X" between "C" and where "D" was
            edit(this, 3, 4, "");
            edit(this, 3, 3, "X");
            this.flush_target();
            let xml = xml_of(this);
            assert!(xml.contains(r#"w:author="Aki""#), "their insertion is kept: {xml}");
            let aki_ins = xml.find(r#"w:author="Aki""#).expect("their insertion");
            assert!(xml[aki_ins - 20..aki_ins].contains("<w:ins "), "{xml}");
            let del = xml.find("<w:del ").expect("a deletion");
            assert!(del > aki_ins && !xml[aki_ins..del].contains("</w:ins>"), "w:del goes inside their w:ins: {xml}");
            let mine = xml.matches("<w:ins ").count();
            assert_eq!(mine, 2, "X is a second insertion, under my own name: {xml}");
            let action = if accept { typeset::RevAction::Accept } else { typeset::RevAction::Reject };
            this.review_resolve(action, true);
            assert_eq!(this.doc.body_text(), if accept { "abCXef" } else { "abef" });
        });
    }
}

/// A file that asks for recording is opened with it on, and saves the setting while it is on
#[gpui::test]
fn a_file_with_track_revisions_opens_with_tracking_on(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    let dir = std::env::temp_dir().join(format!("wr-trk-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for (name, kind) in [("a.docx", "track"), ("b.docx", "prot")] {
        let mut d = Document::plain("text");
        match kind {
            "track" => d.docx_settings.track_revisions = true,
            _ => d.protection = Some("trackedChanges".into()),
        }
        let mut buf = Vec::new();
        ooxml::write(&d, std::io::Cursor::new(&mut buf)).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, buf).unwrap();
        with(&win, &w, cx, |this, _window, cx| {
            this.open(path.clone());
            assert!(this.track, "{name}: tracking is off");
            edit(this, 0, 0, "N");
            let xml = xml_of(this);
            assert!(xml.contains("<w:ins "), "{name}: {xml}");
            if kind == "prot" {
                this.review_resolve(typeset::RevAction::Accept, true);
                assert_eq!(this.status.to_string(), ui::t!("review_protected"));
                assert!(!this.doc.tracked_changes().is_empty() || this.track_base.is_some());
            }
            // saved with the setting on
            this.save_to_now(path.clone());
            let st = {
                let mut z = zip::ZipArchive::new(std::fs::File::open(&path).unwrap()).unwrap();
                let mut s = String::new();
                std::io::Read::read_to_string(&mut z.by_name("word/settings.xml").unwrap(), &mut s).unwrap();
                s
            };
            assert!(st.contains("<w:trackRevisions"), "{name}: {st}");
            // switched off, saved again: the setting is gone (not possible under protection)
            if kind == "track" {
                this.run_cmd("track-changes", cx);
                this.save_to_now(path.clone());
                let mut z = zip::ZipArchive::new(std::fs::File::open(&path).unwrap()).unwrap();
                let mut s = String::new();
                std::io::Read::read_to_string(&mut z.by_name("word/settings.xml").unwrap(), &mut s).unwrap();
                assert!(!s.contains("trackRevisions"), "{s}");
            }
        });
    }
    let _ = std::fs::remove_dir_all(&dir);
}

fn comment(who: &str, text: &str, range: Option<(usize, usize)>) -> typeset::Comment {
    typeset::Comment { author: who.into(), text: text.into(), range, para_ids: vec!["0A0B0C0D".into()], ..Default::default() }
}

/// "Delete" in the Comments group removes the comment at the caret, not all of the paragraph's;
/// the range of a comment follows the text typed before it
#[gpui::test]
fn deleting_a_comment_removes_the_one_at_the_caret_and_ranges_follow_the_text(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, _window, cx| {
        let mut d = Document::plain("one two three four");
        if let typeset::Block::Para(p) = &mut d.blocks[0] {
            p.comments = vec![comment("A", "on two", Some((4, 7))), comment("B", "on four", Some((14, 18))), comment("C", "whole", None)];
        }
        fresh(this, d);
        // typing at the start moves both ranges
        edit(this, 0, 0, "ZZ");
        let cs = this.doc.paragraphs().next().unwrap().comments.clone();
        assert_eq!(cs[0].range, Some((6, 9)), "{cs:?}");
        assert_eq!(cs[1].range, Some((16, 20)), "{cs:?}");
        // the caret in "four": the comment on four goes, the others stay
        this.ed.move_to(18, false);
        this.run_cmd("co-delcomment", cx);
        let cs = this.doc.paragraphs().next().unwrap().comments.clone();
        assert_eq!(cs.iter().map(|c| c.author.as_str()).collect::<Vec<_>>(), ["A", "C"]);
        // the caret in "one": only the whole-paragraph comment is there
        this.ed.move_to(3, false);
        this.run_cmd("co-delcomment", cx);
        let cs = this.doc.paragraphs().next().unwrap().comments.clone();
        assert_eq!(cs.iter().map(|c| c.author.as_str()).collect::<Vec<_>>(), ["A"]);
        // the saved file keeps the range and the paragraph id
        let xml = xml_of(this);
        assert!(xml.contains("<w:commentRangeStart") && xml.find("<w:commentRangeStart").unwrap() > xml.find("ZZone").unwrap(), "{xml}");
    });
}

fn docx_pw_attrs(password: &str) -> Vec<(String, String)> {
    let key = book::protect::ProtectKey::new(password);
    let get = |n: &str| key.xlsx.iter().find(|(k, _)| k == n).unwrap().1.clone();
    vec![
        ("w:cryptProviderType".into(), "rsaAES".into()),
        ("w:cryptAlgorithmClass".into(), "hash".into()),
        ("w:cryptAlgorithmType".into(), "typeAny".into()),
        ("w:cryptAlgorithmSid".into(), "14".into()),
        ("w:cryptSpinCount".into(), get("spinCount")),
        ("w:hash".into(), get("hashValue")),
        ("w:salt".into(), get("saltValue")),
    ]
}

/// A protection with a password is taken off only with that password (17.15.1.29); a plain save
/// keeps the password; in a protected document the View buttons work and the refused ones are grey
#[gpui::test]
fn unprotect_asks_for_the_password_and_the_view_buttons_work_when_protected(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, window, cx| {
        let mut d = Document::plain("secret text");
        d.protection = Some("readOnly".into());
        d.docx_settings.protection_pw = docx_pw_attrs("hunter2");
        fresh(this, d);
        // a plain save keeps hash and salt
        let xml_settings = {
            let mut buf = Vec::new();
            ooxml::write(&this.doc_for_save(None), std::io::Cursor::new(&mut buf)).unwrap();
            let mut z = zip::ZipArchive::new(std::io::Cursor::new(buf)).unwrap();
            let mut s = String::new();
            std::io::Read::read_to_string(&mut z.by_name("word/settings.xml").unwrap(), &mut s).unwrap();
            s
        };
        assert!(xml_settings.contains("w:hash=") && xml_settings.contains("w:salt="), "{xml_settings}");
        // the View buttons work, the editing ones are refused and grey
        for id in ["fit-width", "multipage", "show-right", "zoom100", "fit-page", "ui-bigger", "show-toolbar", "nav"] {
            assert!(!this.protection_refuses(id), "{id} is refused");
        }
        for id in ["bold", "instable", "insimage"] {
            assert!(this.protection_refuses(id), "{id} is not refused");
        }
        // Unprotect asks
        this.choose_list("prot-doc", "off", cx);
        assert!(this.pw_open && this.pw_unprotect, "no question");
        assert_eq!(this.doc.protection.as_deref(), Some("readOnly"));
        this.pw_ed = Editor::new("wrong");
        this.enter(&ui::Enter, window, cx);
        assert_eq!(this.doc.protection.as_deref(), Some("readOnly"), "a wrong password took it off");
        assert!(this.pw_open, "the question stays for another try");
        assert_eq!(this.status.to_string(), ui::t!("password_incorrect"));
        this.pw_ed = Editor::new("hunter2");
        this.enter(&ui::Enter, window, cx);
        assert!(!this.pw_open);
        assert_eq!(this.doc.protection, None);
        assert!(this.doc.docx_settings.protection_pw.is_empty());
    });
}

/// Choosing an old version with unsaved typing asks first; No keeps the typing, Yes opens the copy
#[gpui::test]
fn choosing_an_old_version_with_unsaved_typing_asks_first(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    let dir = std::env::temp_dir().join(format!("wr-hist-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let old = dir.join("old.docx");
    let mut buf = Vec::new();
    ooxml::write(&Document::plain("the old version"), std::io::Cursor::new(&mut buf)).unwrap();
    std::fs::write(&old, buf).unwrap();
    with(&win, &w, cx, |this, _window, _cx| {
        fresh(this, Document::plain("current"));
        edit(this, 7, 7, " typed");
        this.dirty = true;
        this.open_version(&old);
        assert!(this.msg_box.is_some(), "no question");
        assert_eq!(this.doc.body_text(), "current typed");
        this.answer_msg(false);
        assert_eq!(this.doc.body_text(), "current typed", "No lost the typing");
        this.open_version(&old);
        this.answer_msg(true);
        assert_eq!(this.doc.body_text(), "the old version");
        // nothing unsaved: no question
        this.dirty = false;
        fresh(this, Document::plain("saved"));
        this.dirty = false;
        this.open_version(&old);
        assert!(this.msg_box.is_none());
        assert_eq!(this.doc.body_text(), "the old version");
    });
    let _ = std::fs::remove_dir_all(&dir);
}

/// Choosing again in a combo or drop-down changes its own field (not the first place that holds
/// the same word), in one step of undo, also after free typing in a combo
#[gpui::test]
fn choosing_again_in_a_field_changes_that_field_only(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, window, cx| {
        fresh(this, Document::plain("The red cat rests\nPick: "));
        let end = this.ed.text().len();
        this.ed.move_to(end, false);
        this.insert_sdt(typeset::SdtKind::Combo, vec!["red".into(), "blue".into(), "green".into()]);
        let text = this.ed.text().to_string();
        assert!(text.starts_with("The red cat rests\nPick: red"), "{text:?}");
        let before = this.doc.clone();
        // the caret is in the field: press the button
        let at = this.ed.text().len() - 1;
        this.ed.move_to(at, false);
        this.run_cmd("form-combo", cx);
        assert_eq!(this.ed.text(), "The red cat rests\nPick: blue", "line 1 must not change");
        assert_eq!(this.doc.body_text(), this.ed.text());
        // one undo brings the field back
        this.undo(&ui::Undo, window, cx);
        assert_eq!(this.ed.text(), "The red cat rests\nPick: red");
        assert!(this.doc.paragraphs().nth(1).unwrap().runs.iter().any(|r| r.fmt.sdt.is_some()));
        let _ = before;
        // free typing in the field, then the button: the first choice
        let at = this.ed.text().len();
        this.ed.move_to(at, false);
        type_text(this, "Z");
        assert!(this.ed.text().ends_with("redZ"), "{:?}", this.ed.text());
        this.run_cmd("form-combo", cx);
        assert_eq!(this.ed.text(), "The red cat rests\nPick: red");
        this.run_cmd("form-combo", cx);
        assert_eq!(this.ed.text(), "The red cat rests\nPick: blue");
        assert!(this.doc.paragraphs().nth(1).unwrap().runs.iter().any(|r| r.fmt.sdt.is_some()), "the field mark is kept");
    });
}

fn type_text(this: &mut Writer, s: &str) {
    this.before_edit(true);
    this.ed.insert(s);
    this.on_edited();
}

/// With "Always show toolbar" off a click on a tab shows the ribbon for the moment; a command,
/// a click in the text and Esc put it away; the box in it can switch the setting on again
#[gpui::test]
fn a_click_on_a_tab_shows_a_collapsed_ribbon_for_the_moment(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, window, cx| {
        fresh(this, Document::plain("text"));
        this.run_cmd("show-toolbar", cx);
        assert!(!this.show_toolbar && !this.tb_peek);
        // the tab row is built with a closure; the state it sets is what matters
        this.tb_peek = true;
        this.run_cmd("fit-width", cx);
        assert!(!this.tb_peek, "a command puts the ribbon away");
        this.tb_peek = true;
        this.click_at(10.0, 10.0, false);
        assert!(!this.tb_peek, "a click in the text puts it away");
        this.tb_peek = true;
        this.cancel_now(cx);
        assert!(!this.tb_peek, "Esc puts it away");
        // switching it on again from the shown ribbon
        this.tb_peek = true;
        this.run_cmd("show-toolbar", cx);
        assert!(this.show_toolbar && !this.tb_peek);
    });
}

/// Captions are numbered in the order of the document and written as Euro-Office does:
/// style Caption and a SEQ field (17.16.5.56). Text typed after the number does not matter
#[gpui::test]
fn captions_follow_the_order_of_the_document_and_use_a_seq_field(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, _window, cx| {
        fresh(this, Document::plain("one\ntwo\nthree"));
        this.ed.move_to(3, false);
        this.run_cmd("caption", cx);
        let t = this.ed.text().to_string();
        assert!(t.contains("図 1") || t.contains("Figure 1"), "{t:?}");
        // text typed after the number
        let at = t.find('1').unwrap() + 1;
        this.ed.move_to(at, false);
        type_text(this, " the first");
        // a caption after it, then one above it
        let end = this.ed.text().len();
        this.ed.move_to(end, false);
        this.run_cmd("caption", cx);
        this.ed.move_to(0, false);
        this.run_cmd("caption", cx);
        let caps: Vec<String> = this
            .doc
            .paragraphs()
            .filter(|p| p.style_id.as_deref() == Some("Caption"))
            .map(|p| p.runs.iter().map(|r| r.text.as_str()).collect())
            .collect();
        assert_eq!(caps.len(), 3, "{caps:?}");
        let nums: Vec<char> = caps.iter().map(|c| c.chars().find(|c| c.is_ascii_digit()).unwrap()).collect();
        assert_eq!(nums, vec!['1', '2', '3'], "{caps:?}");
        assert!(caps[1].contains("the first"), "{caps:?}");
        assert!(this.doc.paragraphs().filter(|p| p.style_id.as_deref() == Some("Caption")).all(|p| p.field_spans().iter().any(|f| f.instr.contains("SEQ"))));
        let mut buf = Vec::new();
        ooxml::write(&this.doc, std::io::Cursor::new(&mut buf)).unwrap();
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(buf)).unwrap();
        let mut xml = String::new();
        std::io::Read::read_to_string(&mut z.by_name("word/document.xml").unwrap(), &mut xml).unwrap();
        assert_eq!(xml.matches("SEQ").count(), 3, "{xml}");
        assert!(xml.contains("w:pStyle w:val=\"Caption\""));
    });
}

fn headed_doc(fillers: usize) -> Document {
    let mut d = Document::plain("");
    d.blocks.clear();
    let mk = |t: &str, style: typeset::ParaStyle| {
        typeset::Block::Para(typeset::Paragraph {
            style,
            runs: vec![typeset::Run { text: t.into(), size_pt: None, font: None, fmt: Default::default() }],
            ..Default::default()
        })
    };
    d.blocks.push(mk("Intro", typeset::ParaStyle::Heading(1)));
    for i in 0..fillers {
        d.blocks.push(mk(&format!("line {i}"), typeset::ParaStyle::Body));
    }
    d.blocks.push(mk("Second", typeset::ParaStyle::Heading(1)));
    d.blocks.push(mk("Third", typeset::ParaStyle::Heading(2)));
    d.blocks.push(mk("end", typeset::ParaStyle::Body));
    d
}

fn toc_lines(this: &Writer) -> Vec<String> {
    this.doc
        .paragraphs()
        .filter(|p| p.toc)
        .map(|p| p.runs.iter().map(|r| r.text.as_str()).collect())
        .collect()
}

/// A table of contents is a TOC field with links, its page numbers are right at once (the table
/// itself moves the headings down), and a table that was read from a file can be updated
#[gpui::test]
fn a_table_of_contents_is_a_toc_field_with_links_and_right_page_numbers(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, _window, _cx| {
        let mut saw_move = false;
        for n in 30..60 {
            fresh(this, headed_doc(n));
            this.ed.move_to(0, false);
            this.make_toc_style(false);
            let first = toc_lines(this);
            this.make_toc();
            let second = toc_lines(this);
            assert_eq!(first, second, "{n} fillers: the numbers right after inserting are not the final ones");
            saw_move |= first.last().is_some_and(|l| l.ends_with('2'));
        }
        assert!(saw_move, "the sweep never reached a second page");
        fresh(this, headed_doc(5));
        this.make_toc_style(false);
        let tocs: Vec<&typeset::Paragraph> = this.doc.paragraphs().filter(|p| p.toc).collect();
        assert_eq!(tocs.len(), 3);
        assert!(tocs[0].fields.iter().any(|m| m.instr.contains("TOC")), "begin mark with the TOC instruction");
        assert!(tocs[2].fields.iter().any(|m| m.part == typeset::FieldPart::End));
        assert!(tocs.iter().all(|p| p.runs[0].fmt.link_attrs.as_ref().is_some_and(|a| a.anchor.is_some())));
        // save, read again, update: the lines are the result of a field made by the writer
        let mut buf = Vec::new();
        ooxml::write(&this.doc, std::io::Cursor::new(&mut buf)).unwrap();
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(buf.clone())).unwrap();
        let mut xml = String::new();
        std::io::Read::read_to_string(&mut z.by_name("word/document.xml").unwrap(), &mut xml).unwrap();
        assert!(xml.contains("TOC \\o"), "{xml}");
        assert!(xml.contains("w:anchor=\"_Toc"), "{xml}");
        let (back, _) = ooxml::read(std::io::Cursor::new(buf)).unwrap();
        fresh(this, back);
        assert_eq!(toc_lines(this).len(), 3, "the lines read back are the result of the field");
        this.make_toc();
        assert_eq!(toc_lines(this).len(), 3, "an update replaces the table, it does not add a second one");
        // Ctrl+click on a link jumps to the heading
        let at = this.ed.text().find("Third").unwrap();
        this.ed.move_to(0, false);
        let toc_third = this.ed.text().rfind("Third").map(|_| ()).is_some();
        assert!(toc_third);
        let probe = this.ed.text().find("Third").unwrap();
        assert!(this.follow_anchor_at(probe + 1), "a link of the table");
        assert_eq!(this.ed.cursor(), this.ed.text().rfind("Third").unwrap(), "the caret is at the heading");
        let _ = at;
    });
}

/// The table of figures takes the captions of tables too
#[gpui::test]
fn the_table_of_figures_takes_figure_and_table_captions(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, _window, cx| {
        fresh(this, Document::plain("one\ntwo"));
        this.ed.move_to(1, false);
        this.run_cmd("caption", cx);
        let end = this.ed.text().len();
        this.ed.move_to(end, false);
        let mut cap = Writer::caption_paragraph(ui::t!("table_caption"));
        cap.style_id = Some("Caption".into());
        this.doc.blocks.push(typeset::Block::Para(cap));
        this.doc.renumber_sequences();
        this.ed = typeset::Editor::new(&this.doc.body_text());
        this.make_tof();
        let n = this.doc.paragraphs().filter(|p| p.style == typeset::ParaStyle::Tof).count();
        assert_eq!(n, 2, "{:?}", this.doc.body_text());
    });
}

/// Fit to width counts the pane the pages are drawn in (the right panel and the left strip are
/// not part of it), not the whole window
#[gpui::test]
fn fit_to_width_takes_the_pane_and_not_the_window(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, _window, cx| {
        fresh(this, Document::plain("text"));
        this.view_w_px = 1400.0;
        this.pane_box.set((100.0, 100.0, 700.0, 900.0));
        this.run_cmd("fit-width", cx);
        let want = (700.0 - 56.0) / (this.pg.w_mm * crate::PX_PER_MM);
        assert!((this.zoom - want).abs() < 0.01, "{} against {want}", this.zoom);
    });
}

/// 17.13.5: what is typed or deleted while recording is on stands in the document as a change at
/// once, in the body and in a cell, without any review command
#[gpui::test]
fn an_edit_is_a_change_of_the_document_at_once(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, _window, cx| {
        fresh(this, table_doc());
        this.run_cmd("track-changes", cx);
        // body: delete "fore", type "XY" at the end
        edit(this, 2, 6, "");
        edit(this, 2, 2, "XY");
        this.lay();
        let p = this.doc.paragraphs().next().unwrap();
        assert_eq!(p.rev.deleted.len(), 1, "the deletion stays in the text");
        assert_eq!(para_text(p), "beXY");
        let ins: String = p.runs.iter().filter(|r| r.fmt.rev.is_some()).map(|r| r.text.as_str()).collect();
        assert_eq!(ins, "XY");
        // typing on goes into the same insertion, it is not cut into one piece per key
        edit(this, 4, 4, "Z");
        this.lay();
        let p = this.doc.paragraphs().next().unwrap();
        assert_eq!(p.runs.iter().filter(|r| r.fmt.rev.is_some()).count(), 1, "{:?}", p.runs);
        // a cell
        this.switch_target(Target::Cell { table: 0, row: 0, col: 1 });
        edit(this, 0, 2, "");
        this.lay();
        let cell = &this.doc.tables().next().unwrap().rows[0][1];
        assert_eq!(cell.paragraphs[0].rev.deleted.len(), 1, "a deletion in a cell is shown too");
        assert_eq!(cell_texts(this)[1], "ta");
    });
}

/// 17.13.5: a header or a footer typed in while recording is on carries its changes at once,
/// and the part keeps its place when a section has parts of its own
#[gpui::test]
fn a_header_edit_is_a_change_at_once(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, window, cx| {
        let mut d = Document::plain("body");
        d.header.paragraphs = vec![typeset::Paragraph { runs: vec![typeset::Run { text: "Head".into(), size_pt: None, font: None, fmt: Default::default() }], ..Default::default() }];
        fresh(this, d);
        this.run_cmd("track-changes", cx);
        this.open_hf(false);
        this.hf_ed.move_to(1, false);
        this.hf_ed.move_to(3, true);
        this.replace_text_in_range(None, "XY", window, cx);
        let p = &this.doc.header.paragraphs[0];
        assert_eq!(p.rev.deleted.len(), 1, "the deleted letters stand in the header: {:?}", p.rev);
        assert!(p.runs.iter().any(|r| r.fmt.rev.is_some() && r.text == "XY"), "{:?}", p.runs);
        let drawn: String = this.header_lines.iter().flatten().flat_map(|l| l.cells.iter().map(|c| c.ch)).collect();
        assert!(drawn.contains("XY") && drawn.contains("ea"), "{drawn}");
    });
}

fn shown(this: &Writer) -> String {
    // The paragraph as it is drawn: inserted and live text as it is, deleted text in [ ]
    let p = this.doc.paragraphs().next().unwrap();
    match p.display_runs() {
        Some(v) => v.iter().map(|(r, gone)| if *gone { format!("[{}]", r.text) } else { r.text.clone() }).collect(),
        None => para_text(p),
    }
}

/// Deleting on, typing beside struck text and typing inside it keep the order of the text
#[gpui::test]
fn deleting_and_typing_beside_struck_text_keeps_the_order(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, _window, cx| {
        fresh(this, Document::plain("before"));
        this.run_cmd("track-changes", cx);
        edit(this, 2, 6, ""); // "fore" struck
        this.lay();
        assert_eq!(shown(this), "be[fore]");
        // backspace the "e": it stands before the struck "fore"
        edit(this, 1, 2, "");
        this.lay();
        assert_eq!(shown(this), "b[e][fore]");
        // type at the caret between the struck pieces' place: the text goes in, struck text stays
        edit(this, 1, 1, "Q");
        this.lay();
        let s = shown(this);
        assert!(s.starts_with('b') && s.contains('Q') && s.contains("[e]") && s.contains("[fore]"), "{s}");
        assert_eq!(this.doc.body_text(), "bQ");
        // undo takes the edits back (typing in a row is one step) and the change with them
        this.undo_step();
        assert_eq!(shown(this), "before");
        assert!(this.doc.tracked_changes().is_empty());
        edit(this, 0, 0, "Z");
        this.lay();
        assert_eq!(shown(this), "Zbefore");
        assert_eq!(this.doc.tracked_changes().len(), 1);
    });
}

/// A key in a long document costs the edit, not the length of the document
#[gpui::test]
fn recording_a_key_in_a_long_document_stays_fast(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, _window, cx| {
        let text = (0..6000).map(|i| format!("paragraph number {i} with some words in it")).collect::<Vec<_>>().join("\n");
        fresh(this, Document::plain(&text));
        this.run_cmd("track-changes", cx);
        let at = this.ed.text().find("number 3000").unwrap();
        let mut worst = std::time::Duration::ZERO;
        for k in 0..5 {
            this.before_edit(true);
            this.ed.move_to(at + k, false);
            this.ed.insert("x");
            this.flush_target();
            let t = std::time::Instant::now();
            this.record_now();
            worst = worst.max(t.elapsed());
        }
        assert_eq!(this.doc.tracked_changes().len(), 1);
        eprintln!("record_now worst {worst:?}");
        assert!(worst < std::time::Duration::from_millis(60), "{worst:?}");
    });
}

/// w:author is required on a tracked change (17.13.5.3 / CT_TrackChange): with no name set it is
/// the word Euro-Office uses for an unnamed user, not the words of the menu entry
#[gpui::test]
fn an_unnamed_author_is_anonymous_without_brackets(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, _window, cx| {
        fresh(this, Document::plain("one two"));
        this.run_cmd("track-changes", cx);
        edit(this, 0, 3, "1");
        let xml = xml_of(this);
        let want = format!(r#"w:author="{}""#, ui::t!("author_anonymous"));
        assert!(xml.contains(&want) && !xml.contains("名前を付けない") && !xml.contains("(anonymous)"), "{xml}");
        assert!(!ui::t!("author_anonymous").contains('('));
    });
}

/// A comment written with no name is by the same word as a tracked change
#[gpui::test]
fn an_unnamed_comment_is_by_anonymous(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, window, cx| {
        fresh(this, Document::plain("one two"));
        this.run_cmd("comment", cx);
        this.replace_text_in_range(None, "note", window, cx);
        let c = this.doc.paragraphs().next().unwrap().comments.first().cloned().expect("a comment");
        assert_eq!(c.author, ui::t!("author_anonymous"));
    });
}

/// A key that protection refuses changes nothing: no step in Undo and Redo, the file is not marked
/// as changed (17.15.1.29)
#[gpui::test]
fn a_refused_key_leaves_no_step_and_no_change(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    for mode in ["readOnly", "comments", "forms"] {
        with(&win, &w, cx, |this, window, cx| {
            let mut d = Document::plain("one two");
            d.protection = Some(mode.into());
            fresh(this, d);
            this.dirty = false;
            this.ed.move_to(3, false);
            let steps = this.undo_stack.len();
            this.replace_text_in_range(None, "X", window, cx);
            assert_eq!(this.doc.body_text(), "one two", "{mode}");
            assert_eq!(this.undo_stack.len(), steps, "{mode}: an empty step in Undo");
            assert!(!this.dirty, "{mode}: the file is marked as changed");
            assert!(this.redo_stack.is_empty());
            // Backspace and Delete
            this.ed.move_to(3, false);
            this.backspace(&ui::Backspace, window, cx);
            this.delete(&ui::Delete, window, cx);
            assert_eq!(this.doc.body_text(), "one two", "{mode}");
            assert_eq!(this.undo_stack.len(), steps, "{mode}: an empty step in Undo after a key");
            assert!(!this.dirty, "{mode}: marked as changed after a key");
        });
    }
}

/// Euro-Office's Page Color button opens a colour palette (No fill on top), and each choice is one
/// step of Undo; the old button went round four fixed colours on every press
#[gpui::test]
fn page_colour_is_chosen_from_a_palette_in_one_undo_step(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, _window, cx| {
        fresh(this, Document::plain("page"));
        this.run_cmd("pagecolor", cx);
        assert_eq!(this.open_list, Some("sp-pagecolor"));
        assert_eq!(this.doc.page_color, None, "a press alone changes nothing");
        this.palette_pick("sp-pagecolor", ui::palette::Pick::Color("336699".into()));
        assert_eq!(this.doc.page_color.as_deref(), Some("336699"));
        assert!(this.open_list.is_none());
        this.undo_step();
        assert_eq!(this.doc.page_color, None);
        this.palette_pick("sp-pagecolor", ui::palette::Pick::Color("336699".into()));
        this.palette_pick("sp-pagecolor", ui::palette::Pick::Top);
        assert_eq!(this.doc.page_color, None, "No fill takes it off");
        let xml = ooxml::write_document_xml(&this.doc_for_save(None));
        assert!(!xml.contains("w:background"), "{xml}");
    });
}

/// Euro-Office's chat is a panel beside the page: the ribbon stays usable while it is open
#[gpui::test]
fn the_ribbon_stays_usable_while_the_chat_is_open(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, _window, cx| {
        fresh(this, Document::plain("text"));
        this.run_cmd("co-chat", cx);
        assert!(this.chat_open);
        assert!(!this.dialog_open(), "the whole ribbon is grey while the chat is open");
        this.run_cmd("co-chat", cx);
        assert!(!this.chat_open);
    });
}

/// Letters typed into the header or the footer of a docx stand on the page pictures, which are
/// drawn from the copy the layout keeps (they are what the screen shows, and the PDF)
#[gpui::test]
fn typing_in_the_header_reaches_the_pages_that_are_drawn(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    let dir = std::env::temp_dir().join(format!("wr-nohead-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("a.docx");
    let mut buf = Vec::new();
    ooxml::write(&Document::plain("one line\nanother line"), std::io::Cursor::new(&mut buf)).unwrap();
    std::fs::write(&path, &buf).unwrap();
    with(&win, &w, cx, |this, window, cx| {
        this.open(path.clone());
        for (footer, text) in [(false, "HEAD"), (true, "足")] {
            this.open_hf(footer);
            let gen = this.layout_gen;
            for c in text.chars() {
                this.replace_text_in_range(None, &c.to_string(), window, cx);
            }
            assert_ne!(this.layout_gen, gen, "the page pictures are made again");
            let src = this.page_src.as_ref().expect("a docx is drawn as pages");
            let part = if footer { &src.doc.footer } else { &src.doc.header };
            assert_eq!(typeset::paras_text(&part.paragraphs), text);
            let lines = if footer { &this.footer_lines } else { &this.header_lines };
            let drawn: String = lines.iter().flatten().flat_map(|l| l.cells.iter().map(|c| c.ch)).collect();
            assert_eq!(drawn, text);
        }
        assert_eq!(this.doc.body_text(), "one line\nanother line");
    });
    let _ = std::fs::remove_dir_all(&dir);
}

/// The save of a docx says "elements that could not be read are not written back" only when
/// the reader really dropped something, not for a note about a missing font
#[gpui::test]
fn saving_a_docx_names_lost_elements_only_when_there_were_some(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    let dir = std::env::temp_dir().join(format!("wr-caveat-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("a.docx");
    with(&win, &w, cx, |this, _window, _cx| {
        fresh(this, Document::plain("text"));
        this.notes = vec!["The font X is not installed".into()];
        this.save_to_now(path.clone());
        let st = this.status.to_string();
        assert!(!st.contains(ui::t!("elements_not_read_not")), "{st}");
        this.notes.push("w:drawing × 2".into());
        this.save_to_now(path.clone());
        let st = this.status.to_string();
        assert!(st.contains(ui::t!("elements_not_read_not")), "{st}");
    });
    let _ = std::fs::remove_dir_all(&dir);
}

/// Joining two paragraphs while recording deletes the paragraph mark between them and nothing
/// else (17.13.5.15: w:del inside w:pPr/w:rPr); before, the second paragraph was recorded as
/// deleted and its text as inserted into the first
#[gpui::test]
fn joining_two_paragraphs_records_only_the_paragraph_mark(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    for accept in [false, true] {
        with(&win, &w, cx, |this, _window, cx| {
            fresh(this, Document::plain("abc\ndef"));
            this.run_cmd("track-changes", cx);
            edit(this, 3, 4, "");
            this.flush_target();
            let xml = xml_of(this);
            assert_eq!(xml.matches("<w:del ").count(), 1, "{xml}");
            assert!(!xml.contains("<w:ins "), "{xml}");
            assert!(!xml.contains("w:delText"), "{xml}");
            let ppr = xml.find("<w:pPr>").expect("pPr");
            let del = xml.find("<w:del ").unwrap();
            assert!(xml[ppr..del].contains("<w:rPr>") && !xml[ppr..del].contains("</w:pPr>"), "{xml}");
            let action = if accept { typeset::RevAction::Accept } else { typeset::RevAction::Reject };
            this.review_resolve(action, true);
            assert_eq!(this.doc.body_text(), if accept { "abcdef" } else { "abc\ndef" });
        });
    }
}

/// A first-page or even-page header made while recording is recorded as an insertion, like the
/// text of the ordinary header (17.13.5.18)
#[gpui::test]
fn a_first_page_header_made_while_recording_is_recorded(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, _window, cx| {
        fresh(this, Document::plain("body"));
        this.run_cmd("track-changes", cx);
        let mut p = typeset::Paragraph::default();
        p.runs.push(typeset::Run { text: "first".into(), size_pt: None, font: None, fmt: Default::default() });
        this.doc.title_pg = true;
        this.doc.first_header = Some(typeset::HeadFoot { paragraphs: vec![p], ..Default::default() });
        let doc = this.doc_for_save(None);
        let n = doc.first_header.as_ref().unwrap().paragraphs[0].runs.iter().filter(|r| r.fmt.rev.is_some()).count();
        assert_eq!(n, 1, "the text of the new first header is not recorded");
    });
}

/// The Line Numbers button writes `w:lnNumType` into the section (17.6.8) and shows it as pressed,
/// a file that has it shows the numbers, and Undo takes it back
#[gpui::test]
fn line_numbers_are_a_setting_of_the_section(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, window, cx| {
        fresh(this, Document::plain("one\ntwo"));
        assert!(!this.toggled("line-numbers"));
        this.run_cmd("line-numbers", cx);
        assert!(this.toggled("line-numbers"));
        let xml = xml_of(this);
        assert!(xml.contains("<w:lnNumType "), "{xml}");
        this.undo(&ui::Undo, window, cx);
        assert!(!this.toggled("line-numbers"));
        assert!(!xml_of(this).contains("lnNumType"));
        this.run_cmd("line-numbers", cx);
        this.run_cmd("line-numbers", cx);
        assert!(!xml_of(this).contains("lnNumType"));
    });
}

/// Edits typed a moment ago with recording on are in Final and Original at once (no layout in
/// between), Simple and Markup go back to editing with the edit still recorded, and the file is
/// the same in every mode
#[gpui::test]
fn the_display_modes_show_what_was_just_typed(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, _window, cx| {
        fresh(this, Document::plain("Before old after."));
        this.run_cmd("track-changes", cx);
        edit(this, 7, 10, "new");
        this.review_set_mode(crate::review::ReviewMode::Original);
        assert_eq!(this.doc.body_text(), "Before old after.");
        this.review_set_mode(crate::review::ReviewMode::Final);
        assert_eq!(this.doc.body_text(), "Before new after.");
        this.review_set_mode(crate::review::ReviewMode::Simple);
        assert!(!this.review_locked());
        assert_eq!(this.doc.body_text(), "Before new after.");
        edit(this, 0, 0, ">");
        this.review_set_mode(crate::review::ReviewMode::Final);
        assert_eq!(this.doc.body_text(), ">Before new after.");
        this.review_set_mode(crate::review::ReviewMode::Original);
        assert_eq!(this.doc.body_text(), "Before old after.");
        this.review_set_mode(crate::review::ReviewMode::Markup);
        let again = ooxml::write_document_xml(&this.doc_for_save(None));
        assert!(again.contains("<w:ins ") && again.contains("<w:del "), "{again}");
    });
}

/// After a check box is inserted the caret stands behind it: typing goes after the box, which
/// stays a check box (Euro-Office)
#[gpui::test]
fn typing_after_a_new_check_box_does_not_replace_it(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, _window, cx| {
        fresh(this, Document::plain("agree: "));
        this.ed.move_to(this.ed.text().len(), false);
        this.run_cmd("form-checkbox", cx);
        type_text(this, "x");
        assert_eq!(this.doc.body_text(), "agree: ☐x");
        assert!(this.ed.selection().is_empty());
    });
}

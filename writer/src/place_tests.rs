//! What a command works on: the header while one is edited, the whole link the caret is in, the
//! selection under a press of the right button, and only the values changed in a dialog.

use crate::input_tests::{load, open, press, state};
use crate::*;

/// The header in the notation of [`crate::input_tests`]
fn header(this: &Writer) -> String {
    crate::input_tests::paras_to(&this.doc.header.paragraphs)
}

fn saved(d: &Document) -> Document {
    let mut buf = std::io::Cursor::new(Vec::new());
    ooxml::write(d, &mut buf).unwrap();
    buf.set_position(0);
    ooxml::read(buf).unwrap().0
}

#[gpui::test]
fn formats_go_to_the_header_that_is_edited(cx: &mut gpui::TestAppContext) {
    let (w, cx) = open(cx);
    load(&w, cx, "body [text] here");
    w.update(cx, |this, _| this.open_hf(false));
    press(&w, cx, "'left ' ctrl-b 'bold' ctrl-b ' end' ctrl-e");
    w.update(cx, |this, _| {
        assert_eq!(header(this), ">c left *bold* end");
        assert_eq!(state(this, true), "body [text] here", "the body is as it was");
        assert!(this.look_pressed("align-center"));
        assert_eq!(crate::input_tests::paras_to(&saved(&this.doc).header.paragraphs), ">c left *bold* end");
    });
    // Bold on selected letters, and off again
    press(&w, cx, "home shift-right shift-right ctrl-b");
    w.update(cx, |this, _| {
        assert_eq!(header(this), ">c *le*ft *bold* end");
        assert!(this.look_pressed("bold"));
    });
    // Undo goes back through the header, and the header stays open
    press(&w, cx, "ctrl-z");
    w.update(cx, |this, _| {
        assert_eq!(header(this), ">c left *bold* end");
        assert_eq!(this.hf_edit, Some(false));
        assert_eq!(this.hf_ed.selection(), 0..2);
    });
    press(&w, cx, "ctrl-z");
    w.update(cx, |this, _| assert_eq!(header(this), "left *bold* end"));
    press(&w, cx, "ctrl-y");
    w.update(cx, |this, _| assert_eq!(header(this), ">c left *bold* end"));
    // Enter, and typing in the new paragraph
    press(&w, cx, "ctrl-end enter 'two' ctrl-l");
    w.update(cx, |this, _| assert_eq!(header(this), ">c left *bold* end\ntwo"));
    for _ in 0..12 {
        press(&w, cx, "ctrl-z");
    }
    w.update(cx, |this, _| {
        assert_eq!(header(this), "");
        assert_eq!(state(this, true), "body [text] here");
    });
    press(&w, cx, "'x'");
    w.update(cx, |this, _| assert_eq!(header(this), "x"));
}

#[gpui::test]
fn undo_of_the_body_closes_the_header(cx: &mut gpui::TestAppContext) {
    let (w, cx) = open(cx);
    load(&w, cx, "ab^");
    press(&w, cx, "'c'");
    w.update(cx, |this, _| this.open_hf(true));
    press(&w, cx, "'f' ctrl-z");
    w.update(cx, |this, _| {
        assert_eq!(this.hf_edit, Some(true));
        assert_eq!(typeset::paras_text(&this.doc.footer.paragraphs), "");
    });
    press(&w, cx, "ctrl-z");
    w.update(cx, |this, _| {
        assert_eq!(this.hf_edit, None);
        assert_eq!(state(this, true), "ab^");
    });
}

fn link(w: &gpui::Entity<Writer>, cx: crate::input_tests::Cx, url: &str, shown: Option<&str>) {
    w.update(cx, |this, _| {
        this.dlg_open_link();
        this.rp_commit();
        this.dlg_set_text("s-url", url.into());
        if let Some(t) = shown {
            this.dlg_set_text("s-disp", t.into());
        }
        this.dlg_ok();
    });
}

/// The linked pieces of the text the caret is in
fn links(this: &Writer) -> Vec<(String, String)> {
    let of = |ps: &mut dyn Iterator<Item = &typeset::Paragraph>| {
        ps.flat_map(|p| p.runs.iter()).filter_map(|r| Some((r.text.clone(), r.fmt.link.clone()?))).collect()
    };
    match this.target {
        Target::Body => of(&mut this.doc.paragraphs()),
        Target::Cell { table, row, col } => of(&mut this.cell_ref(table, row, col).unwrap().paragraphs.iter()),
    }
}

#[gpui::test]
fn the_address_of_a_link_is_changed_at_the_caret(cx: &mut gpui::TestAppContext) {
    let (w, cx) = open(cx);
    for before in ["see [here] now", "|a|see [here] now|\nend"] {
        load(&w, cx, before);
        link(&w, cx, "https://a.example/", None);
        w.update(cx, |this, _| {
            assert_eq!(links(this), [("here".into(), "https://a.example/".into())]);
            this.ed.move_to(6, false);
        });
        link(&w, cx, "https://b.example/", None);
        w.update(cx, |this, _| {
            assert_eq!(this.ed.text(), "see here now", "no letters are added");
            assert_eq!(links(this), [("here".into(), "https://b.example/".into())]);
        });
        link(&w, cx, "https://b.example/", Some("there"));
        w.update(cx, |this, _| {
            assert_eq!(this.ed.text(), "see there now");
            assert_eq!(links(this), [("there".into(), "https://b.example/".into())]);
            this.undo_step();
            assert_eq!(this.ed.text(), "see here now");
        });
    }
    // With no link at the caret the address is put in, as before
    load(&w, cx, "ab^cd");
    link(&w, cx, "https://a.example/", None);
    w.update(cx, |this, _| assert_eq!(this.ed.text(), "abhttps://a.example/cd"));
}

/// The place on the screen of the letter boundary at `byte` of the first line with `text`
fn place(this: &Writer, text: &str, byte: usize) -> (f32, f32) {
    let l = this.page.lines.iter().find(|l| l.cells.iter().map(|c| c.ch).collect::<String>().contains(text)).expect("the line");
    let pb = this.page_box();
    (pb.px_x(this.left_at(l.y_mm) + l.x_at(byte) + 0.3), pb.px_y(l.y_mm - 1.0))
}

#[gpui::test]
fn the_right_button_keeps_the_selection_only_on_it(cx: &mut gpui::TestAppContext) {
    let (w, cx) = open(cx);
    load(&w, cx, "one [two] three\nfour\n|ab|cd||ef|gh|\nend");
    w.update(cx, |this, _| {
        let at = |this: &Writer, t: &str, b: usize| {
            let (x, y) = place(this, t, b);
            (this.text_point(x, y, false), this.point_in_selection(x, y))
        };
        assert_eq!(at(this, "three", 5), (Some((Target::Body, 5)), true));
        assert_eq!(at(this, "three", 10), (Some((Target::Body, 10)), false));
        assert_eq!(at(this, "four", 1), (Some((Target::Body, 15)), false));
        assert_eq!(at(this, "gh", 1), (Some((Target::Cell { table: 0, row: 1, col: 1 }, 1)), false));
        // Two cells selected: on them and beside them
        this.hirosa = Some((Ten { cell: Some((0, 0, 0)), byte: 0 }, Ten { cell: Some((0, 0, 1)), byte: 2 }));
        assert!(at(this, "cd", 1).1);
        assert!(!at(this, "gh", 1).1);
        assert!(!at(this, "four", 1).1);
        // The press itself
        let (x, y) = place(this, "cd", 1);
        this.right_press(x, y);
        assert!(this.hirosa_mazaru());
        let (x, y) = place(this, "four", 1);
        this.right_press(x, y);
        assert!(!this.hirosa_mazaru());
        assert_eq!(state(this, true), "one two three\nf^our\n|ab|cd||ef|gh|\nend");
    });
    // In the header too
    w.update(cx, |this, _| this.open_hf(false));
    press(&w, cx, "'one two' shift-left shift-left shift-left");
    w.update(cx, |this, _| {
        this.lay();
        let at = |this: &Writer, byte: usize| {
            let l = &this.header_lines[0][0];
            let pb = this.page_box();
            (pb.px_x(this.left_at(l.y_mm) + l.x_at(byte) + 0.3), pb.px_y(l.y_mm - 1.0))
        };
        let (x, y) = at(this, 5);
        this.right_press(x, y);
        assert_eq!(this.hf_ed.selection(), 4..7);
        let (x, y) = at(this, 1);
        this.right_press(x, y);
        assert_eq!(this.hf_ed.selection(), 1..1);
    });
}

#[gpui::test]
fn ok_writes_only_what_was_changed(cx: &mut gpui::TestAppContext) {
    let (w, cx) = open(cx);
    load(&w, cx, "[one\n>c two]\n|a^|b|");
    w.update(cx, |this, _| {
        this.doc.paragraphs_mut().nth(1).unwrap().runs[0].fmt.strike = true;
        this.retarget_fresh(Target::Body);
        this.ed.move_to(0, false);
        this.ed.move_to(7, true);
        let before = this.doc.clone();
        this.dlg_open_para();
        this.dlg_ok();
        assert!(this.doc == before, "OK with nothing changed");
        assert!(this.undo_stack.is_empty());
        this.dlg_open_para();
        this.dset("d-sb", 1.0);
        this.dlg_ok();
        let ps: Vec<_> = this.doc.paragraphs().cloned().collect();
        assert!((ps[0].space_before_pt - 28.35).abs() < 0.1 && ps[0].before_itta && !ps[0].after_itta);
        assert_eq!((ps[1].align, ps[1].runs[0].fmt.strike), (Align::Center, true), "the other values stay");
        assert_eq!(ps[0].widow_control, None);
        this.switch_target(Target::Cell { table: 0, row: 0, col: 0 });
        let before = this.doc.clone();
        this.dlg_open_table();
        this.dlg_ok();
        assert!(this.doc == before, "the table, with nothing changed");
        this.dlg_open_table();
        this.dset("d-tbalign", 1.0);
        this.dlg_ok();
        let t = this.doc.tables().next().unwrap();
        assert_eq!((t.align, t.cell_mar_mm, t.width_mm), (Some(Align::Center), None, None));
    });
}

#[gpui::test]
fn a_comment_is_a_new_one(cx: &mut gpui::TestAppContext) {
    let (w, cx) = open(cx);
    load(&w, cx, "one^\n|a|b|\nend");
    let of = |this: &Writer| this.note_paragraphs(this.target).flat_map(|p| p.comments.iter().map(|c| c.text.clone())).collect::<Vec<_>>();
    w.update(cx, |this, cx| {
        let c = |t: &str| typeset::Comment { author: "Other".into(), text: t.into(), ..Default::default() };
        this.doc.paragraphs_mut().next().unwrap().comments = vec![c("theirs")];
        this.run_cmd("co-addcomment", cx);
    });
    press(&w, cx, "'mine'");
    w.update(cx, |this, _| {
        this.cmt_add();
        assert_eq!(of(this), ["theirs", "mine"]);
        this.undo_step();
        assert_eq!(of(this), ["theirs"]);
        this.redo_step();
        assert_eq!(of(this), ["theirs", "mine"]);
        // One of the list is edited, and Cancel puts it back
        this.cmt_open(0, Some(0));
        assert_eq!(this.cmt_ed.text(), "theirs");
    });
    press(&w, cx, "'!'");
    w.update(cx, |this, cx| {
        assert_eq!(of(this), ["theirs!", "mine"]);
        this.cmt_cancel();
        assert_eq!(of(this), ["theirs", "mine"]);
        // In a cell the comment is on the text of the cell
        this.switch_target(Target::Cell { table: 0, row: 0, col: 1 });
        this.run_cmd("co-addcomment", cx);
    });
    press(&w, cx, "'cell'");
    w.update(cx, |this, _| {
        this.cmt_add();
        assert_eq!(this.target, Target::Cell { table: 0, row: 0, col: 1 });
        assert_eq!(of(this), ["cell"]);
        assert!(saved(&this.doc).tables().next().unwrap().rows[0][1].paragraphs[0].comments.iter().any(|c| c.text == "cell"));
    });
}

#[gpui::test]
fn the_first_page_gets_its_own_header(cx: &mut gpui::TestAppContext) {
    let (w, cx) = open(cx);
    load(&w, cx, "body^");
    w.update(cx, |this, _| this.open_hf(false));
    press(&w, cx, "'all'");
    w.update(cx, |this, _| {
        this.hf_flag("first");
        assert_eq!(this.hf_slot.1, typeset::HfPart::First);
        assert!(saved(&this.doc).title_pg, "kept while the first page has no text");
    });
    press(&w, cx, "'first'");
    w.update(cx, |this, _| {
        let text = |h: &typeset::HeadFoot| typeset::paras_text(&h.paragraphs);
        assert_eq!((text(&this.doc.header), text(this.doc.first_header.as_ref().unwrap())), ("all".into(), "first".into()));
        // A file that was read, and the switch turned off and on
        let mut d = saved(&this.doc);
        assert!(d.title_pg && d.sect_raw.is_some());
        d.title_pg = false;
        let mut d = saved(&d);
        assert!(!d.title_pg);
        d.title_pg = true;
        d.first_header = None;
        assert!(saved(&d).title_pg);
    });
}

#[gpui::test]
fn ruby_is_a_step_of_undo(cx: &mut gpui::TestAppContext) {
    let (w, cx) = open(cx);
    load(&w, cx, "[漢字]です");
    w.update(cx, |this, _| {
        this.rb_range = 0..6;
        this.rb_ed = Editor::new("かんじ");
        this.rb_open = true;
        this.rb_commit();
        assert_eq!(this.doc.paragraphs().next().unwrap().runs[0].fmt.ruby.as_deref(), Some("かんじ"));
        this.undo_step();
        assert_eq!(this.doc.paragraphs().next().unwrap().runs[0].fmt.ruby, None);
    });
}

#[gpui::test]
fn typing_goes_on_after_the_table_that_ends_the_document(cx: &mut gpui::TestAppContext) {
    let (w, cx) = open(cx);
    load(&w, cx, "a\n|b|c^|");
    press(&w, cx, "down");
    w.update(cx, |this, _| assert!(!this.dirty, "the caret alone changes nothing"));
    press(&w, cx, "'x'");
    w.update(cx, |this, _| assert_eq!(state(this, true), "a\n|b|c|\nx^"));
    // A press under the table
    load(&w, cx, "a^\n|b|c|");
    w.update(cx, |this, _| {
        let b = *this.page.cell_boxes.last().unwrap();
        let pb = this.page_box();
        this.click_at(pb.px_x(60.0), pb.px_y(b.top_mm + b.h_mm + 20.0), false);
    });
    press(&w, cx, "'x'");
    w.update(cx, |this, _| assert_eq!(state(this, true), "a\n|b|c|\nx^"));
}

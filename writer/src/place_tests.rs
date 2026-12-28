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
        this.extent = Some((TextPoint { cell: Some((0, 0, 0)), byte: 0 }, TextPoint { cell: Some((0, 0, 1)), byte: 2 }));
        assert!(at(this, "cd", 1).1);
        assert!(!at(this, "gh", 1).1);
        assert!(!at(this, "four", 1).1);
        // The press itself
        let (x, y) = place(this, "cd", 1);
        this.right_press(x, y);
        assert!(this.extent_is_mixed());
        let (x, y) = place(this, "four", 1);
        this.right_press(x, y);
        assert!(!this.extent_is_mixed());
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
        assert!((ps[0].space_before_pt - 28.35).abs() < 0.1 && ps[0].before_explicit && !ps[0].after_explicit);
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

/// The place on the screen of a point of a cell: parts of its width and its height, and mm more
fn in_cell(this: &Writer, (table, row, col): (usize, usize, usize), part: (f32, f32), more: (f32, f32)) -> (f32, f32) {
    let b = this.page.cell_boxes.iter().find(|b| (b.table, b.row, b.col) == (table, row, col)).expect("no such cell");
    let pb = this.page_box();
    let y = b.top_mm + b.h_mm * part.1 + more.1;
    (pb.px_x(b.x_mm + this.left_at(y) + b.w_mm * part.0 + more.0), pb.px_y(y))
}

/// Presses, moves by some mm and lets go
fn drag(this: &mut Writer, at: (f32, f32), by: (f32, f32)) {
    let mm = crate::PX_PER_MM * this.zoom;
    assert!(this.table_press(at.0, at.1), "nothing of a table is there");
    this.table_drag_to(at.0 + by.0 * mm, at.1 + by.1 * mm);
    this.table_drop();
}

fn widths(this: &Writer, table: usize, row: usize) -> Vec<f32> {
    this.page.cell_boxes.iter().filter(|b| b.table == table && b.row == row).map(|b| b.w_mm).collect()
}

fn near(a: &[f32], b: &[f32]) {
    assert!(a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() < 0.3), "{a:?} vs {b:?}");
}

#[gpui::test]
fn the_lines_of_a_table_are_dragged(cx: &mut gpui::TestAppContext) {
    let (w, cx) = open(cx);
    load(&w, cx, "x^\n|a|b|c||d|e|f|\nend");
    w.update(cx, |this, _| {
        let was = widths(this, 0, 0);
        // The line between two columns: the two share the change
        let at = in_cell(this, (0, 1, 0), (1.0, 0.6), (0.0, 0.0));
        drag(this, at, (10.0, 0.0));
        near(&widths(this, 0, 0), &[was[0] + 10.0, was[1] - 10.0, was[2]]);
        near(&widths(this, 0, 1), &[was[0] + 10.0, was[1] - 10.0, was[2]]);
        let back = saved(&this.doc);
        near(&back.tables().next().unwrap().col_mm, &[was[0] + 10.0, was[1] - 10.0, was[2]]);
        // It stops before the next column is gone
        let at = in_cell(this, (0, 0, 1), (1.0, 0.6), (0.0, 0.0));
        drag(this, at, (-500.0, 0.0));
        let now = widths(this, 0, 0);
        assert!(now[1] > 3.0 && now[1] < 7.0, "{now:?}");
        near(&[now.iter().sum()], &[was.iter().sum()]);
        // The right side of the table makes the table narrower
        let at = in_cell(this, (0, 0, 2), (1.0, 0.6), (0.0, 0.0));
        drag(this, at, (-20.0, 0.0));
        near(&[widths(this, 0, 0).iter().sum()], &[was.iter().sum::<f32>() - 20.0]);
        // Three steps of Undo
        for _ in 0..3 {
            this.undo_step();
        }
        near(&widths(this, 0, 0), &was);
        // The line under a row
        let h = |this: &Writer, r: usize| this.page.cell_boxes.iter().find(|b| b.row == r).unwrap().h_mm;
        let (h0, h1) = (h(this, 0), h(this, 1));
        let at = in_cell(this, (0, 0, 1), (0.6, 1.0), (0.0, 0.0));
        drag(this, at, (0.0, 12.0));
        near(&[h(this, 0), h(this, 1)], &[h0 + 12.0, h1]);
        assert!((saved(&this.doc).tables().next().unwrap().row_mm[0] - h0 - 12.0).abs() < 0.3);
        // A press that does not move changes nothing
        let steps = this.undo_stack.len();
        let at = in_cell(this, (0, 0, 1), (0.6, 1.0), (0.0, 0.0));
        drag(this, at, (0.0, 0.0));
        assert_eq!(this.undo_stack.len(), steps);
        // The caret did not move
        assert_eq!(state(this, true), "x^\n|a|b|c||d|e|f|\nend");
    });
}

#[gpui::test]
fn a_table_of_an_adoc_keeps_the_proportions(cx: &mut gpui::TestAppContext) {
    let (w, cx) = open(cx);
    w.update(cx, |this, _| {
        this.doc = typeset::adoc::parse("x\n\n|===\n|a |b\n\n|c |d\n|===\n\nend\n").unwrap();
        this.native = true;
        this.target = Target::Body;
        this.retarget_fresh(Target::Body);
        this.relayout();
        let was = widths(this, 0, 0);
        let at = in_cell(this, (0, 1, 0), (1.0, 0.6), (0.0, 0.0));
        drag(this, at, (-was[0] / 2.0, 0.0));
        near(&widths(this, 0, 0), &[was[0] / 2.0, was[1] + was[0] / 2.0]);
        let text = typeset::adoc::write(&this.doc);
        assert_eq!(text, "x\n\n[cols=\"25,75\"]\n|===\n|a |b\n\n|c |d\n|===\n\nend\n");
        // The rows and the right side have nothing in the file to change
        let at = in_cell(this, (0, 0, 1), (0.6, 1.0), (0.0, 0.0));
        assert!(!matches!(this.table_spot(at.0, at.1), Some(tablemouse::Spot::Row { .. })));
        let at = in_cell(this, (0, 0, 1), (1.0, 0.6), (0.0, 0.0));
        assert_eq!(this.table_spot(at.0, at.1), None);
    });
}

#[gpui::test]
fn rows_columns_and_cells_are_selected_at_the_sides(cx: &mut gpui::TestAppContext) {
    let (w, cx) = open(cx);
    for (at, part, more, by, want) in [
        // left of a row, and a drag down from there
        ((0, 1, 0), (0.0, 0.5), (-3.0, 0.0), (0.0, 0.0), "a|b|c / [d|e|f] / g|h|i"),
        ((0, 0, 0), (0.0, 0.5), (-3.0, 0.0), (0.0, 9.0), "[a|b|c / d|e|f] / g|h|i"),
        // on the top of a column, and a drag to the next one
        ((0, 0, 1), (0.5, 0.0), (0.0, 0.0), (0.0, 0.0), "a|[b]|c / d|[e]|f / g|[h]|i"),
        // at the left inside a cell, and a drag to a cell below
        ((0, 1, 1), (0.0, 0.5), (1.2, 0.0), (0.0, 0.0), "a|b|c / d|[e]|f / g|h|i"),
    ] {
        load(&w, cx, "x^\n|a|b|c||d|e|f||g|h|i|\nend");
        w.update(cx, |this, _| {
            let p = in_cell(this, at, part, more);
            drag(this, p, by);
            let b = this.table_block().expect("no cells are selected");
            let mut got = String::new();
            for r in 0..3 {
                for c in 0..3 {
                    let on = b.cells.contains(&(r, c));
                    got.push(if on { '1' } else { '0' });
                }
            }
            let want: String = {
                // the letters between brackets
                let mut on = false;
                want.chars().filter_map(|ch| match ch {
                    '[' => { on = true; None }
                    ']' => { on = false; None }
                    'a'..='i' => Some(if on { '1' } else { '0' }),
                    _ => None,
                }).collect()
            };
            assert_eq!(got, want, "{at:?} {more:?}");
        });
    }
    // The Delete key clears what was selected
    load(&w, cx, "x^\n|a|b||d|e|\nend");
    w.update(cx, |this, _| {
        let p = in_cell(this, (0, 0, 1), (0.5, 0.0), (0.0, 0.0));
        drag(this, p, (0.0, 0.0));
    });
    press(&w, cx, "delete");
    w.update(cx, |this, _| assert!(state(this, false).replace(['^', '[', ']'], "").contains("|a|||d||"), "{}", state(this, false)));
}

/// The marks and the text of a list stand on the page where they stand after saving and opening
#[gpui::test]
fn a_new_list_looks_the_same_after_saving(cx: &mut gpui::TestAppContext) {
    let (w, cx) = open(cx);
    for button in ["markers", "numbering"] {
        load(&w, cx, "a^a");
        w.update(cx, |this, cx| {
            // The standard format of Word: the items of a list have a style with an indent
            this.doc.styles.push(typeset::StyleInfo { id: "ListParagraph".into(), name: "List Paragraph".into(), kind: "paragraph".into(), ..Default::default() });
            this.doc.styles.last_mut().unwrap().para.left_twips = Some(720);
            let p = this.doc.paragraphs_mut().next().unwrap();
            (p.first_line_twips, p.indent_explicit) = (210, true);
            this.retarget_fresh(Target::Body);
            this.run_cmd(button, cx);
            let at = |this: &Writer| this.page.lines.iter().flat_map(|l| l.cells.iter().map(|c| (c.ch, l.x0_mm + c.x_mm))).collect::<Vec<_>>();
            let p = this.doc.paragraphs().next().unwrap().clone();
            assert_eq!(p.style_id.as_deref(), Some("ListParagraph"));
            assert_eq!((p.left_twips, p.first_line_twips, p.indent_explicit), (0, 0, false));
            let was = at(this);
            let text = was.iter().find(|c| c.0 == 'a').unwrap().1 - was[0].1;
            assert!((6.5..8.5).contains(&text), "{button}: the text is {text} mm after the mark");
            this.doc = saved(&this.doc);
            this.retarget_fresh(Target::Body);
            this.relayout();
            let now = at(this);
            let (a, b) = (was.iter().find(|c| c.0 == 'a').unwrap().1, now.iter().find(|c| c.0 == 'a').unwrap().1);
            assert!((a - b).abs() < 0.5 && (was[0].1 - now[0].1).abs() < 0.5, "{button}: {was:?} {now:?}");
        });
    }
}

/// The text of a cell of the first table of the header
fn head_cell(this: &Writer, r: usize, c: usize) -> String {
    typeset::paras_text(this.doc.header.paras_at(Some((0, r, c))))
}

#[gpui::test]
fn the_cells_of_a_table_in_the_header_are_edited(cx: &mut gpui::TestAppContext) {
    let (w, cx) = open(cx);
    load(&w, cx, "body here");
    w.update(cx, |this, _| {
        let para = |t: &str| typeset::Document::plain(t).blocks.remove(0);
        let cell = |t: String| typeset::Cellbox { paragraphs: vec![typeset::Document::plain(&t).paragraphs().next().unwrap().clone()], ..Default::default() };
        let rows = (0..2).map(|r| (0..2).map(|c| cell(format!("c{r}{c}"))).collect()).collect();
        let t = typeset::Table { col_mm: vec![40.0; 2], rows, ..Default::default() };
        let h = &mut this.doc.header;
        h.blocks = vec![para("above"), typeset::Block::Table(t), para("below")];
        h.paragraphs = h.blocks.iter().filter_map(|b| match b { typeset::Block::Para(p) => Some(p.clone()), _ => None }).collect();
        this.lay();
        this.open_hf(false);
        assert_eq!(this.hf_ed.text(), "above\nbelow");
        // A press in a cell
        let b = *this.hf_cell_boxes[0][0].iter().find(|b| (b.row, b.col) == (0, 1)).unwrap();
        assert!(this.hf_press(b.x_mm + b.w_mm - 1.0, this.page_tops[0] + b.top_mm + b.h_mm / 2.0));
        assert_eq!((this.hf_cell, this.hf_ed.text()), (Some((0, 0, 1)), "c01"));
        assert_eq!(this.hf_ed.cursor(), 3);
    });
    press(&w, cx, "'!' tab 'new' down");
    w.update(cx, |this, _| {
        assert_eq!((head_cell(this, 0, 1), head_cell(this, 1, 0)), ("c01!".into(), "new".into()));
        assert_eq!(typeset::paras_text(&this.doc.header.paragraphs), "above\nbelow");
        // Down from the last row goes to the text under the table
        assert_eq!((this.hf_cell, this.hf_ed.text()), (None, "above\nbelow"));
        assert!(this.hf_ed.cursor() >= 6, "{}", this.hf_ed.cursor());
    });
    press(&w, cx, "up");
    w.update(cx, |this, _| assert_eq!(this.hf_cell.map(|c| c.1), Some(1)));
    press(&w, cx, "shift-tab ctrl-b");
    w.update(cx, |this, _| {
        // (with its text selected)
        let c = this.hf_cell.unwrap();
        assert!(this.doc.header.paras_at(Some(c))[0].runs.iter().all(|r| r.fmt.bold));
        assert_eq!(state(this, true), "^body here", "the body is as it was");
        let kinds: Vec<bool> = this.doc.header.blocks.iter().map(|b| matches!(b, typeset::Block::Table(_))).collect();
        assert_eq!(kinds, [false, true, false]);
    });
    // Tab outside a table types a tab character
    press(&w, cx, "up up up up end tab 'x'");
    w.update(cx, |this, _| assert_eq!(typeset::paras_text(&this.doc.header.paragraphs), "above\tx\nbelow"));
    // Undo goes back through the cells
    for _ in 0..10 {
        press(&w, cx, "ctrl-z");
    }
    w.update(cx, |this, _| assert_eq!((head_cell(this, 0, 1), head_cell(this, 1, 0)), ("c01".into(), "c10".into())));
    // "Remove header" takes the table away too, with the caret in one of its cells, in one step
    w.update(cx, |this, _| {
        let b = *this.hf_cell_boxes[0][0].iter().find(|b| (b.row, b.col) == (1, 1)).unwrap();
        if this.hf_edit.is_none() {
            this.open_hf(false);
        }
        assert!(this.hf_press(b.x_mm + 1.0, this.page_tops[0] + b.top_mm + b.h_mm / 2.0));
        this.hf_remove_part(false);
        assert!(!this.doc.header.has_table() && typeset::paras_text(&this.doc.header.paragraphs).is_empty());
        assert!(this.hf_edit.is_none());
        this.undo_step();
        assert!(this.doc.header.has_table());
        assert_eq!(typeset::paras_text(&this.doc.header.paragraphs), "above\nbelow");
    });
}

//! What the character buttons act on and what the ribbon shows (see `fmtscope.rs`).

use crate::*;

fn bold_of(this: &Writer, range: std::ops::Range<usize>) -> bool {
    this.doc.char_format_at(range).bold
}

fn para(t: &str) -> typeset::Paragraph {
    typeset::Paragraph {
        runs: vec![typeset::Run { text: t.into(), size_pt: Some(10.0), font: None, fmt: Default::default() }],
        ..Default::default()
    }
}

/// A document of one paragraph, then a table of two rows of two cells, then a paragraph
fn with_table(this: &mut Writer) {
    let mut d = typeset::Document::plain("before");
    let cell = |t: &str| typeset::Cellbox { paragraphs: vec![para(t)], ..Default::default() };
    d.blocks.push(typeset::Block::Table(typeset::Table {
        col_mm: vec![],
        rows: vec![vec![cell("a1 alpha"), cell("b1")], vec![cell("a2"), cell("b2")]],
        ..Default::default()
    }));
    d.blocks.push(typeset::Block::Para(para("after")));
    this.native = false;
    this.view_only = false;
    this.set_doc(d);
    this.lay();
}

fn cell_bold(this: &Writer, t: usize, r: usize, c: usize) -> Vec<bool> {
    this.doc.tables().nth(t).unwrap().rows[r][c].paragraphs.iter().flat_map(|p| p.runs.iter().map(|r| r.fmt.bold)).collect()
}

#[test]
fn the_word_of_euro_office() {
    use crate::fmtscope::eo_word;
    assert_eq!(eo_word("hello world", 3), Some(0..5));
    assert_eq!(eo_word("hello world", 5), None, "end of a word");
    assert_eq!(eo_word("hello world", 6), None, "start of a word");
    assert_eq!(eo_word("hello world", 0), None);
    // Japanese runs up to a punctuation mark or a space: kana and kanji are one word
    assert_eq!(eo_word("今日は、晴れです。", 3), Some(0..9));
    assert_eq!(eo_word("今日は、晴れです。", 15), Some(12..24));
    assert_eq!(eo_word("今日は、晴れです。", 9), None, "next to 、");
    assert_eq!(eo_word("a-b", 1), None, "the hyphen is punctuation");
    assert_eq!(eo_word("one\ntwo", 3), None, "end of a paragraph");
}

#[gpui::test]
fn a_character_button_with_the_caret_in_a_word_takes_the_word(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, cx| {
        this.native = false;
        this.ed = Editor::new("one garden gate\nsecond line");
        this.relayout();
        this.ed.move_to(7, false); // inside "garden"
        this.run_cmd("bold", cx);
        assert!(bold_of(this, 4..10), "the word");
        assert!(!bold_of(this, 0..3), "not the rest of the paragraph");
        assert!(!bold_of(this, 11..15));
        assert!(!bold_of(this, 16..22), "not the next paragraph");
        // size: the word only
        this.ed.move_to(7, false);
        this.run_cmd("incfont", cx);
        let at = |this: &Writer, p: usize| this.doc.size_at(p..p).unwrap();
        assert!(at(this, 5) > at(this, 1), "the word got bigger: {} {}", at(this, 5), at(this, 1));
        // the highlight button must not colour the paragraph (a pen mode in Euro-Office)
        this.ed.move_to(1, false);
        this.run_cmd("highlight", cx);
        assert!(this.doc.paragraphs().all(|p| p.runs.iter().all(|r| r.fmt.highlight.is_none())));
        this.ed.move_to(1, false);
        this.run_cmd("underline", cx);
        assert!(this.doc.char_format_at(0..3).underline);
    });
}

#[gpui::test]
fn at_the_end_of_a_word_only_what_is_typed_next_is_formatted(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, cx| {
        this.native = false;
        this.ed = Editor::new("one two");
        this.relayout();
        this.ed.move_to(3, false); // end of "one"
        this.run_cmd("bold", cx);
        assert!(!bold_of(this, 0..3), "nothing in the text changes");
        assert!(this.look_pressed("bold"), "the button shows what will be typed");
        this.ed.insert("X");
        this.on_edited();
        assert_eq!(this.doc.body_text(), "oneX two");
        assert!(bold_of(this, 3..4), "typed text is bold");
        assert!(!bold_of(this, 0..3));
        assert!(!bold_of(this, 4..8));
        // the next typed letter follows the letter before it
        this.ed.insert("Y");
        this.on_edited();
        assert!(bold_of(this, 4..5));
        // an empty paragraph
        this.ed = Editor::new("");
        this.relayout();
        this.run_cmd("italic", cx);
        this.ed.insert("z");
        this.on_edited();
        assert!(this.doc.char_format_at(0..1).italic);
        // moving the caret drops the pending look
        this.ed = Editor::new("ab cd");
        this.relayout();
        this.ed.move_to(2, false);
        this.run_cmd("bold", cx);
        this.ed.move_to(5, false);
        this.ed.insert("e");
        this.on_edited();
        assert!(!bold_of(this, 5..6), "the look belongs to where the button was pressed");
    });
}

#[gpui::test]
fn typing_over_a_selection_keeps_its_look(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, cx| {
        this.native = false;
        this.ed = Editor::new("abのcd");
        this.relayout();
        this.ed.move_to(2, false);
        this.ed.move_to(5, true);
        this.run_cmd("bold", cx);
        this.size(|_| 13.0);
        this.ed.move_to(2, false);
        this.ed.move_to(5, true);
        this.ed.insert("1");
        this.on_edited();
        assert_eq!(this.doc.body_text(), "ab1cd");
        assert!(bold_of(this, 2..3), "bold kept");
        assert_eq!(this.doc.size_at(2..2).map(|_| this.doc.run_at_pos(3).unwrap().size_pt), Some(Some(13.0)));
    });
}

#[gpui::test]
fn a_mixed_selection_becomes_all_bold(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, cx| {
        this.native = false;
        this.ed = Editor::new("aaabbb");
        this.relayout();
        this.ed.move_to(0, false);
        this.ed.move_to(3, true);
        this.run_cmd("bold", cx);
        this.ed.move_to(0, false);
        this.ed.move_to(6, true);
        this.run_cmd("bold", cx);
        assert!(bold_of(this, 0..6), "all bold, not all plain");
        this.run_cmd("bold", cx);
        assert!(!bold_of(this, 0..1) && !bold_of(this, 5..6), "the second press takes it off");
        // the same rule for the others
        this.ed.move_to(0, false);
        this.ed.move_to(3, true);
        this.run_cmd("italic", cx);
        this.ed.move_to(0, false);
        this.ed.move_to(6, true);
        this.run_cmd("italic", cx);
        assert!(this.doc.char_format_at(0..1).italic && this.doc.char_format_at(5..6).italic);
    });
}

#[gpui::test]
fn the_ribbon_shows_the_values_of_the_selected_text(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, cx| {
        this.native = false;
        this.ed = Editor::new("abのcd");
        this.relayout();
        this.ed.move_to(2, false);
        this.ed.move_to(5, true);
        this.size(|_| 13.0);
        assert_eq!(this.size_now_opt(), Some(13.0), "the selected character, not the one before it");
        // part of the text is 13, the rest is not: empty
        this.ed.move_to(0, false);
        this.ed.move_to(7, true);
        assert_eq!(this.size_now_opt(), None, "mixed sizes show nothing");
        // the caret takes the character before it
        this.ed.move_to(5, false);
        assert_eq!(this.size_now_opt(), Some(13.0));
        // a font
        this.ed.move_to(2, false);
        this.ed.move_to(5, true);
        this.fmt_apply(&|r| r.font = Some("Noto Sans CJK JP".into()));
        assert_eq!(this.font_now(), "Noto Sans CJK JP");
        this.ed.move_to(0, false);
        this.ed.move_to(7, true);
        assert_eq!(this.font_now(), "", "mixed fonts show nothing");
        let _ = cx;
    });
}

#[gpui::test]
fn the_buttons_look_pressed_for_the_style_and_the_paragraph(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, cx| {
        this.native = false;
        this.ed = Editor::new("one\ntwo");
        this.relayout();
        this.ed.move_to(0, false);
        assert!(this.look_pressed("align-left"));
        this.run_cmd("align-center", cx);
        assert!(!this.look_pressed("align-left"));
        assert!(!this.look_pressed("markers"));
        this.run_cmd("markers", cx);
        assert!(this.look_pressed("markers") && !this.look_pressed("numbering"));
        // bold from a style
        this.doc.styles.push(typeset::StyleInfo { id: "H1".into(), look: typeset::StyleLook { bold: Some(true), ..Default::default() }, ..Default::default() });
        this.doc.paragraphs_mut().next().unwrap().style_id = Some("H1".into());
        assert!(this.look_pressed("bold"), "bold that comes from the style");
        assert!(!this.look_pressed("italic"));
    });
}

#[gpui::test]
fn in_a_cell_the_selected_characters_or_all_selected_cells(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, cx| {
        with_table(this);
        this.switch_target(Target::Cell { table: 0, row: 0, col: 0 });
        this.ed.move_to(0, false);
        this.ed.move_to(2, true); // "a1"
        this.run_cmd("bold", cx);
        let runs = &this.doc.tables().next().unwrap().rows[0][0].paragraphs[0].runs;
        assert_eq!(runs[0].text, "a1");
        assert!(runs[0].fmt.bold && !runs[1].fmt.bold, "only the characters: {runs:?}");
        // the caret in a word of a cell: the word
        this.ed.move_to(5, false);
        this.run_cmd("italic", cx);
        let runs = &this.doc.tables().next().unwrap().rows[0][0].paragraphs[0].runs;
        assert!(runs.iter().any(|r| r.text == "alpha" && r.fmt.italic));
        assert!(runs.iter().all(|r| r.text == "alpha" || !r.fmt.italic));
        // two by two cells
        this.extent = Some((TextPoint { cell: Some((0, 0, 0)), byte: 0 }, TextPoint { cell: Some((0, 1, 1)), byte: 2 }));
        this.run_cmd("underline", cx);
        for (r, c) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
            let t = this.doc.tables().next().unwrap();
            assert!(t.rows[r][c].paragraphs[0].runs.iter().all(|x| x.fmt.underline), "cell {r},{c}");
        }
        // paragraph buttons reach all the cells
        this.run_cmd("align-right", cx);
        for (r, c) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
            let t = this.doc.tables().next().unwrap();
            assert_eq!(t.rows[r][c].paragraphs[0].align, typeset::Align::Right, "cell {r},{c}");
        }
        this.run_cmd("markers", cx);
        for (r, c) in [(0, 0), (1, 1)] {
            let t = this.doc.tables().next().unwrap();
            assert_eq!(t.rows[r][c].paragraphs[0].list, typeset::ListKind::Bullet, "cell {r},{c}");
        }
    });
}

#[gpui::test]
fn select_all_takes_the_tables_too(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, cx| {
        with_table(this);
        this.run_cmd("selectall", cx);
        this.run_cmd("bold", cx);
        assert!(bold_of(this, 0..6) && this.doc.body_text().len() > 0);
        for (r, c) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
            assert!(cell_bold(this, 0, r, c).iter().all(|b| *b) && !cell_bold(this, 0, r, c).is_empty(), "cell {r},{c}");
        }
        assert!(this.doc.paragraphs().all(|p| p.runs.iter().all(|r| r.text.is_empty() || r.fmt.bold)), "the last paragraph too");
        // copy takes the cells
        this.run_cmd("selectall", cx);
        assert!(this.extent_text().contains("b2") && this.extent_text().contains("before"));
        // Delete takes the table away
        this.extent_clear();
        assert_eq!(this.doc.tables().count(), 0, "the table is gone");
        assert_eq!(this.doc.body_text(), "");
    });
}

#[gpui::test]
fn copy_and_paste_inside_the_app_keep_the_looks(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, cx| {
        this.native = false;
        this.ed = Editor::new("one two\nthree four");
        this.relayout();
        // "two\nthree" with a bold, big "two" and a centred second paragraph
        this.ed.move_to(4, false);
        this.ed.move_to(7, true);
        this.run_cmd("bold", cx);
        this.size(|_| 20.0);
        this.ed.move_to(8, false);
        this.run_cmd("align-center", cx);
        this.ed.move_to(4, false);
        this.ed.move_to(13, true);
        this.copy_now(cx);
        // paste at the end of the document
        this.ed.move_to(18, false);
        this.paste_now(cx);
        assert_eq!(this.doc.body_text(), "one two\nthree fourtwo\nthree");
        let p = this.doc.paragraphs().nth(1).unwrap();
        let big = p.runs.iter().find(|r| r.text == "two").expect("run of the pasted word");
        assert!(big.fmt.bold && big.size_pt == Some(20.0), "{:?}", p.runs.iter().map(|r| (&r.text, r.fmt.bold, r.size_pt)).collect::<Vec<_>>());
        assert_eq!(this.doc.paragraphs().nth(2).unwrap().align, typeset::Align::Center);
        // cut and paste keep them too, and one undo takes the paste away
        this.ed.move_to(4, false);
        this.ed.move_to(7, true);
        this.cut_now(cx);
        this.ed.move_to(0, false);
        this.paste_now(cx);
        assert!(this.doc.run_at_pos(2).unwrap().fmt.bold, "{}", this.doc.body_text());
        this.undo_step();
        assert_eq!(this.doc.body_text(), "one \nthree fourtwo\nthree");
        // when the clipboard text changed, the looks are not used
        this.ed.move_to(0, false);
        this.ed.move_to(3, true);
        this.copy_now(cx);
        cx.write_to_clipboard(gpui::ClipboardItem::new_string("two".to_string()));
        this.ed.move_to(0, false);
        this.paste_now(cx);
        assert!(!this.doc.run_at_pos(2).unwrap().fmt.bold);
    });
}

#[gpui::test]
fn the_ribbon_shows_the_values_of_the_selected_cells_not_of_the_body(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, cx| {
        with_table(this);
        // The text before the table is a heading in Calibri 14; the cells are plain Cambria 11
        this.doc.styles.push(typeset::StyleInfo {
            id: "H1".into(),
            look: typeset::StyleLook { size_pt: Some(14.0), font: Some("Calibri".into()), font_latin: Some("Calibri".into()), bold: Some(true), ..Default::default() },
            ..Default::default()
        });
        this.doc.paragraphs_mut().next().unwrap().style_id = Some("H1".into());
        this.doc.font = Some("Cambria".into());
        this.doc.font_latin = Some("Cambria".into());
        this.doc.size_pt = Some(11.0);
        {
            let t = this.table_mut(0).unwrap();
            for row in t.rows.iter_mut() {
                for c in row.iter_mut() {
                    for p in c.paragraphs.iter_mut() {
                        p.align = typeset::Align::Center;
                        for r in p.runs.iter_mut() {
                            r.size_pt = None;
                        }
                    }
                }
            }
        }
        this.extent = Some((TextPoint { cell: Some((0, 0, 0)), byte: 0 }, TextPoint { cell: Some((0, 1, 1)), byte: 2 }));
        assert_eq!(this.font_now(), "Cambria");
        assert_eq!(this.size_now_opt(), Some(11.0));
        assert!(!this.look_pressed("bold"), "the heading's bold is not the cells'");
        assert!(this.look_pressed("align-center") && !this.look_pressed("align-left"));
        for (id, a) in [("align-right", typeset::Align::Right), ("align-just", typeset::Align::Justify), ("align-dist", typeset::Align::Distribute)] {
            this.run_cmd(id, cx);
            assert!(this.look_pressed(id) && !this.look_pressed("align-center"), "{id}");
            let _ = a;
        }
        let _ = cx;
    });
}

fn style_def(id: &str, name: &str, size: Option<f32>, bold: bool) -> typeset::StyleInfo {
    typeset::StyleInfo {
        id: id.into(),
        name: name.into(),
        kind: "paragraph".into(),
        look: typeset::StyleLook { size_pt: size, bold: bold.then_some(true), ..Default::default() },
        ..Default::default()
    }
}

#[gpui::test]
fn a_paragraph_style_writes_the_style_and_drops_the_paragraph_format(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, _cx| {
        with_table(this);
        let mut normal = style_def("Normal", "Normal", None, false);
        normal.default = true;
        this.doc.styles = vec![normal, style_def("Heading1", "heading 1", Some(14.0), true)];
        {
            let p = this.doc.paragraphs_mut().next().unwrap();
            p.align = typeset::Align::Center;
            p.align_explicit = true;
            p.left_twips = 720;
            p.indent_explicit = true;
            p.list = typeset::ListKind::Bullet;
            p.shade = Some("FFFF00".into());
            p.space_after_pt = 12.0;
            p.after_explicit = true;
        }
        this.ed = Editor::new(&this.doc.body_text());
        this.ed.move_to(1, false);
        let size0 = this.doc.paragraphs().next().unwrap().runs[0].size_pt;
        this.set_para_style(1);
        let p = this.doc.paragraphs().next().unwrap();
        assert_eq!(p.style, typeset::ParaStyle::Heading(1));
        assert_eq!(p.style_id.as_deref(), Some("Heading1"), "the style is written");
        assert!(p.runs.iter().all(|r| r.size_pt == size0 && !r.fmt.bold), "no direct bold or size is added");
        assert_eq!((p.align, p.align_explicit, p.left_twips, p.indent_explicit, p.list), (typeset::Align::Left, false, 0, false, typeset::ListKind::None));
        assert!(p.shade.is_none() && p.space_after_pt == 0.0 && !p.after_explicit);
        // Normal takes the style off again
        this.set_para_style(0);
        let p = this.doc.paragraphs().next().unwrap();
        assert_eq!((p.style, p.style_id.as_deref()), (typeset::ParaStyle::Body, None));
        // A heading level the document does not define gets a definition
        this.set_para_style(2);
        assert_eq!(this.doc.paragraphs().next().unwrap().style_id.as_deref(), Some("Heading2"));
        let d = this.doc.styles_new.iter().find(|s| s.id == "Heading2").expect("definition added");
        assert_eq!((d.name.as_str(), d.kind.as_str()), ("heading 2", "paragraph"));
        // Several paragraphs and the selected cells: all of them
        this.extent = Some((TextPoint { cell: None, byte: 0 }, TextPoint { cell: Some((0, 1, 1)), byte: 2 }));
        this.set_para_style(1);
        assert_eq!(this.doc.paragraphs().next().unwrap().style_id.as_deref(), Some("Heading1"));
        assert_eq!(this.doc.paragraphs().nth(1).unwrap().style_id, None, "the paragraph after the table is not selected");
        for (r, c) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
            let t = this.doc.tables().next().unwrap();
            assert_eq!(t.rows[r][c].paragraphs[0].style_id.as_deref(), Some("Heading1"), "cell {r},{c}");
        }
    });
}

#[gpui::test]
fn a_native_document_keeps_the_role_only_and_the_same_style_again_clears_the_looks(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, cx| {
        // adoc: the role only, no style id and no direct look
        this.native = true;
        this.ed = Editor::new("one");
        this.relayout();
        this.set_para_style(1);
        let p = this.doc.paragraphs().next().unwrap();
        assert_eq!((p.style, p.style_id.clone()), (typeset::ParaStyle::Heading(1), None));
        assert!(p.runs.iter().all(|r| r.size_pt.is_none() && !r.fmt.bold));
        // docx: the style again takes the characters' own looks off
        with_table(this);
        this.doc.styles = vec![style_def("Heading1", "heading 1", Some(14.0), true)];
        this.ed = Editor::new(&this.doc.body_text());
        this.ed.move_to(1, false);
        this.set_para_style(1);
        this.ed.move_to(0, false);
        this.ed.move_to(3, true);
        this.run_cmd("italic", cx);
        assert!(this.doc.char_format_at(0..3).italic);
        this.ed.move_to(1, false);
        this.set_para_style(1);
        assert!(!this.doc.char_format_at(0..3).italic, "same style again: the looks go");
        assert_eq!(this.doc.paragraphs().next().unwrap().style_id.as_deref(), Some("Heading1"));
    });
}

/// Three paragraphs: two in the style List Bullet (the bullet comes from the style), one plain
fn with_style_list(this: &mut Writer) {
    this.native = false;
    this.view_only = false;
    let mut d = typeset::Document::plain("");
    d.blocks.clear();
    for (t, id) in [("one", Some("ListBullet")), ("two", Some("ListBullet")), ("three", None)] {
        let mut p = para(t);
        p.style_id = id.map(String::from);
        d.blocks.push(typeset::Block::Para(p));
    }
    let mut normal = style_def("Normal", "Normal", None, false);
    normal.default = true;
    let mut lb = style_def("ListBullet", "List Bullet", None, false);
    lb.para.list = Some(typeset::ListKind::Bullet);
    lb.para.list_text = Some("\u{2022}".into());
    lb.para.list_id = Some(5);
    d.styles = vec![normal, lb];
    this.set_doc(d);
    this.lay();
    this.ed = Editor::new(&this.doc.body_text());
    this.relayout();
}

/// What the page shows for the list of the paragraph: the mark
fn mark_of(this: &Writer, i: usize) -> Option<String> {
    let c = typeset::theme::compose(&this.doc, &this.tmpl);
    let m = c.paragraphs().nth(i).and_then(|p| p.marker(i));
    m
}

#[gpui::test]
fn the_bullet_of_a_list_style_can_be_taken_off_and_changed_to_numbers(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, cx| {
        with_style_list(this);
        this.ed.move_to(1, false); // caret in "one"
        assert!(this.look_pressed("markers") && !this.look_pressed("numbering"), "the style's bullet shows pressed");
        assert!(mark_of(this, 0).is_some());
        // The press takes the bullets off the whole list, not the paragraph only
        this.run_cmd("markers", cx);
        assert_eq!((mark_of(this, 0), mark_of(this, 1)), (None, None), "both items lose the bullet");
        assert!(!this.look_pressed("markers"));
        assert!(this.doc.paragraphs().take(2).all(|p| p.list_off), "numId 0 is written");
        this.undo_step();
        assert!(mark_of(this, 1).is_some(), "one undo brings it back");
        // Numbering: the whole list becomes 1. 2., on the page and in the model alike
        this.run_cmd("numbering", cx);
        for i in 0..2 {
            let m = mark_of(this, i).unwrap();
            assert_eq!(m.trim(), format!("{}.", i + 1), "item {i}");
            let p = this.doc.paragraphs().nth(i).unwrap();
            assert_eq!(p.list, typeset::ListKind::Number);
            assert_eq!(p.list_text.as_deref(), Some("%1."), "the style's bullet text is not used");
        }
        assert!(mark_of(this, 2).is_none(), "the paragraph outside the list is left alone");
        assert!(this.look_pressed("numbering") && !this.look_pressed("markers"));
        // The gallery's "none" takes the list away too
        this.choose_list("sp-markers", "0", cx);
        assert_eq!((mark_of(this, 0), mark_of(this, 1)), (None, None));
    });
}

/// The button at the caret takes the bullet off the items of that level. The items below keep theirs
#[gpui::test]
fn the_bullet_button_leaves_the_items_of_another_level(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, cx| {
        this.doc = typeset::adoc::parse("* 一\n** 甲\n** 乙\n* 二\n").unwrap();
        this.native = false;
        this.view_only = false;
        this.target = Target::Body;
        this.retarget_fresh(Target::Body);
        this.relayout();
        this.ed.move_to(0, false);
        this.run_cmd("markers", cx);
        let list: Vec<bool> = this.doc.paragraphs().map(|p| p.list != typeset::ListKind::None).collect();
        assert_eq!(list, [false, true, true, false]);
        this.undo_step();
        let at = this.ed.text().find('乙').unwrap();
        this.ed.move_to(at, false);
        this.run_cmd("markers", cx);
        let list: Vec<bool> = this.doc.paragraphs().map(|p| p.list != typeset::ListKind::None).collect();
        assert_eq!(list, [true, false, false, true]);
    });
}

#[gpui::test]
fn a_bullet_on_a_plain_paragraph_takes_the_list_paragraph_style_and_loses_it_again(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, cx| {
        with_style_list(this);
        this.doc.styles.push(style_def("ListParagraph", "List Paragraph", None, false));
        this.ed.move_to(this.doc.body_text().len() - 1, false); // in "three"
        this.run_cmd("markers", cx);
        let p = this.doc.paragraphs().nth(2).unwrap();
        assert_eq!((p.list, p.style_id.as_deref()), (typeset::ListKind::Bullet, Some("ListParagraph")));
        assert!(mark_of(this, 2).is_some());
        assert!(this.look_pressed("markers"));
        this.run_cmd("markers", cx);
        let p = this.doc.paragraphs().nth(2).unwrap();
        assert_eq!((p.list, p.style_id.as_deref()), (typeset::ListKind::None, None), "the style goes with the list");
        assert!(!p.list_off && mark_of(this, 2).is_none());
    });
}

#[test]
fn euro_office_steps_the_indent_by_12_5_mm() {
    use crate::fmtscope::eo_indent_step as st;
    assert_eq!([st(0, true), st(709, true), st(1417, true), st(2126, true)], [709, 1417, 2126, 2835]);
    assert_eq!([st(2835, false), st(1417, false), st(709, false), st(0, false)], [2126, 709, 0, 0]);
    assert_eq!(st(1000, true), 1417, "to the next multiple");
    assert_eq!(st(1000, false), 709, "to the previous multiple");
    assert_eq!(st(-300, true), 0);
}

#[gpui::test]
fn the_indent_buttons_move_by_709_twips_and_keep_the_first_line(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, cx| {
        with_style_list(this);
        {
            let p = this.doc.paragraphs_mut().nth(2).unwrap();
            p.left_twips = 1417;
            p.indent_explicit = true;
            p.first_line_twips = -300;
        }
        this.ed.move_to(this.doc.body_text().len() - 1, false); // in "three"
        let at = |this: &Writer| {
            let p = this.doc.paragraphs().nth(2).unwrap();
            (p.left_twips, p.first_line_twips)
        };
        this.run_cmd("decoffset", cx);
        assert_eq!(at(this), (709, -300), "a docx indent is not ignored, the hanging stays");
        this.run_cmd("decoffset", cx);
        assert_eq!(at(this).0, 0);
        this.run_cmd("incoffset", cx);
        this.run_cmd("incoffset", cx);
        assert_eq!(at(this), (1417, -300));
        this.undo_step();
        assert_eq!(at(this).0, 709, "one undo per press");
        // In a list: the first item moves the whole list, another item changes its level
        this.ed.move_to(1, false); // "one"
        this.run_cmd("incoffset", cx);
        let (a, b) = {
            let mut it = this.doc.paragraphs();
            (it.next().unwrap().left_twips, it.next().unwrap().left_twips)
        };
        assert_eq!((a, b), (420 + 709, 420 + 709), "the whole list moved");
        this.ed.move_to(5, false); // "two"
        this.run_cmd("incoffset", cx);
        let second = this.doc.paragraphs().nth(1).unwrap();
        assert_eq!(second.indent, 1, "the level of the item");
    });
}

/// A docx of four paragraphs in a style that names a list of two levels (840/420 and 1680/420
/// twips), read as a file is
fn docx_with_a_style_list() -> typeset::Document {
    use std::io::Write;
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let o: zip::write::FileOptions<'_, ()> = Default::default();
    let ns = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main""#;
    let level = |k: usize, mark: &str, left: i32| {
        format!(r#"<w:lvl w:ilvl="{k}"><w:numFmt w:val="bullet"/><w:lvlText w:val="{mark}"/><w:lvlJc w:val="left"/><w:pPr><w:ind w:left="{left}" w:hanging="420"/></w:pPr></w:lvl>"#)
    };
    let p = |t: &str| format!(r#"<w:p><w:pPr><w:pStyle w:val="Items"/></w:pPr><w:r><w:t>{t}</w:t></w:r></w:p>"#);
    for (name, body) in [
        ("[Content_Types].xml", r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/></Types>"#.to_string()),
        ("_rels/.rels", r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"/>"#.to_string()),
        ("word/document.xml", format!("<w:document {ns}><w:body>{}{}{}</w:body></w:document>", p("one"), p("two"), p("three"))),
        ("word/styles.xml", format!(r#"<w:styles {ns}><w:style w:type="paragraph" w:styleId="Items"><w:name w:val="Items"/><w:pPr><w:numPr><w:numId w:val="7"/></w:numPr></w:pPr></w:style></w:styles>"#)),
        ("word/numbering.xml", format!(r#"<w:numbering {ns}><w:abstractNum w:abstractNumId="3">{}{}</w:abstractNum><w:num w:numId="7"><w:abstractNumId w:val="3"/></w:num></w:numbering>"#, level(0, "●", 840), level(1, "○", 1680))),
    ] {
        zip.start_file(name, o).unwrap();
        zip.write_all(body.as_bytes()).unwrap();
    }
    ooxml::read(std::io::Cursor::new(zip.finish().unwrap().into_inner())).expect("docx not read").0
}

/// An item whose list comes from its style goes to the next level of that list with the button and
/// with Tab (sdkjs `Paragraph.Shift_NumberingLvl`), with the mark and the indents of the level.
/// It got an indent of 420 twips that the page did not show until the file was opened again
#[gpui::test]
fn an_item_of_a_style_list_changes_its_level(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, cx| {
        this.view_only = false;
        this.set_doc(docx_with_a_style_list());
        this.lay();
        let at = |this: &Writer, n: usize| {
            let p = this.doc.paragraphs().nth(n).unwrap();
            (p.level(), p.left_twips, p.first_line_twips, p.list_text.clone())
        };
        this.ed.move_to(5, false); // in "two"
        this.run_cmd("incoffset", cx);
        assert_eq!(at(this, 1), (1, 1680, -420, Some("○".into())));
        assert_eq!(at(this, 2).1, 0, "the next item stays with the style");
        // The file says the level, and a reader finds the same item
        let mut out = std::io::Cursor::new(Vec::new());
        ooxml::write(&this.doc, &mut out).unwrap();
        let again = ooxml::read(std::io::Cursor::new(out.into_inner())).unwrap().0;
        let p = again.paragraphs().nth(1).unwrap();
        assert_eq!((p.level(), p.left_twips, p.first_line_twips), (1, 1680, -420));
        // The list says nothing of a third level: the item keeps its mark and moves
        this.run_cmd("incoffset", cx);
        assert_eq!(at(this, 1), (1, 1680 + 420, -420, Some("○".into())));
        this.run_cmd("decoffset", cx);
        assert_eq!(at(this, 1), (0, 840, -420, Some("●".into())));
        // The first item moves the whole list from the indent the style gives it
        this.ed.move_to(1, false);
        this.run_cmd("incoffset", cx);
        assert_eq!((at(this, 0).1, at(this, 0).2), (840 + 709, -420));
        assert_eq!((at(this, 2).1, at(this, 2).2), (840 + 709, -420));
    });
}

/// The indents on the page are those of the saved file, whatever the size of the letters: a step was
/// two characters of the paragraph on the page and 420 twips in the file. And a paragraph with an
/// indent becomes an item of the first level, not of the second (sdkjs `Paragraph.ApplyNumPr`)
#[gpui::test]
fn the_page_and_the_file_have_the_same_indents(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, cx| {
        this.view_only = false;
        let mut doc = docx_with_a_style_list();
        for (p, pt) in doc.paragraphs_mut().zip([72.0, 11.0, 24.0]) {
            p.style_id = None;
            p.runs[0].size_pt = Some(pt);
        }
        this.set_doc(doc);
        this.lay();
        let mut ps = this.doc.paragraphs_mut();
        ps.next().unwrap().indent = 1;
        let second = ps.next().unwrap();
        (second.left_twips, second.first_line_twips, second.indent, second.indent_explicit) = (220, -220, 1, true);
        drop(ps);
        this.ed.move_to(5, false);
        this.run_cmd("markers", cx);
        assert_eq!(this.doc.paragraphs().nth(1).unwrap().level(), 0);
        this.ed.move_to(9, false);
        this.run_cmd("numbering", cx);
        this.run_cmd("incoffset", cx);
        let mut out = std::io::Cursor::new(Vec::new());
        ooxml::write(&this.doc, &mut out).unwrap();
        let again = ooxml::read(std::io::Cursor::new(out.into_inner())).unwrap().0;
        let shown = |d: &typeset::Document| {
            let d = typeset::theme::compose(d, &typeset::theme::default_theme());
            d.paragraphs().map(|p| (p.left_twips, p.first_line_twips)).collect::<Vec<_>>()
        };
        assert_eq!(shown(&this.doc)[..2], [(420, 0), (420, -420)]);
        assert_eq!(shown(&this.doc), shown(&again));
    });
}

#[gpui::test]
fn clear_formatting_clears_size_too_and_resets_the_paragraph_at_the_caret(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, cx| {
        with_style_list(this);
        this.doc.styles.push(style_def("Heading1", "heading 1", Some(14.0), true));
        {
            let p = this.doc.paragraphs_mut().nth(2).unwrap();
            p.style = typeset::ParaStyle::Heading(1);
            p.style_id = Some("Heading1".into());
            p.align = typeset::Align::Center;
            for r in &mut p.runs {
                r.fmt.bold = true;
                r.size_pt = Some(18.0);
                r.fmt.highlight = Some("yellow".into());
            }
        }
        this.ed = Editor::new(&this.doc.body_text());
        let start = this.doc.body_text().find("three").unwrap();
        // Part of the paragraph selected: the characters lose bold and size, the paragraph stays
        this.ed.move_to(start, false);
        this.ed.move_to(start + 3, true);
        this.run_cmd("clearstyle", cx);
        let p = this.doc.paragraphs().nth(2).unwrap();
        assert_eq!(p.style_id.as_deref(), Some("Heading1"), "a part of a paragraph leaves the style");
        let first = &p.runs[0];
        assert!(!first.fmt.bold && first.size_pt.is_none(), "{first:?}");
        assert_eq!(first.fmt.highlight.as_deref(), Some("yellow"), "the highlight stays");
        assert!(p.runs.iter().any(|r| r.fmt.bold && r.size_pt == Some(18.0)), "the rest of the paragraph is as it was");
        // The caret: the paragraph is reset (a heading becomes Normal), and the word is cleared
        this.ed.move_to(start + 4, false);
        this.run_cmd("clearstyle", cx);
        let p = this.doc.paragraphs().nth(2).unwrap();
        assert_eq!((p.style, p.style_id.as_deref(), p.align), (typeset::ParaStyle::Body, None, typeset::Align::Left));
        // The caret in a bullet of a list style: the item and its list are gone from the paragraph
        this.ed.move_to(1, false);
        this.run_cmd("clearstyle", cx);
        assert!(mark_of(this, 0).is_none());
        let p = this.doc.paragraphs().next().unwrap();
        assert_eq!(p.style_id, None);
        // Several paragraphs selected: all of them
        this.extent = None;
        this.ed.move_to(0, false);
        this.ed.move_to(this.doc.body_text().len(), true);
        this.run_cmd("clearstyle", cx);
        assert!(this.doc.paragraphs().all(|p| p.style_id.is_none() && p.list == typeset::ListKind::None && !p.list_off));
        assert!(mark_of(this, 1).is_none(), "the second item is no longer in the list either");
    });
}

fn picture(off: usize, src: Option<&str>) -> typeset::InlineImage {
    typeset::InlineImage {
        bytes: std::sync::Arc::new(vec![1, 2, 3]),
        shape: None,
        w_mm: 10.0,
        h_mm: 5.0,
        tex: None,
        src: src.map(String::from),
        off,
        fill: None,
        parts: Vec::new(),
        valign: Default::default(),
    }
}

#[gpui::test]
fn select_all_copy_and_paste_carry_the_tables(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, cx| {
        with_table(this);
        this.run_cmd("selectall", cx);
        this.copy_now(cx);
        // The caret goes to the end of the last paragraph and the copy is pasted there
        this.extent = None;
        let end = this.doc.body_text().len();
        this.ed.move_to(end, false);
        this.paste_now(cx);
        assert_eq!(this.doc.tables().count(), 2, "the table is a table again, not text");
        let t = this.doc.tables().nth(1).unwrap();
        let cells: Vec<String> = t.rows.iter().flatten().map(|c| typeset::paras_text(&c.paragraphs)).collect();
        assert_eq!(cells, ["a1 alpha", "b1", "a2", "b2"]);
        assert_eq!(this.doc.body_text(), "before\nafterbefore\nafter", "the paragraphs around come along, the first one on the text at the caret");
        // The order of the blocks: paragraph, table, paragraph, then the copy
        let kinds: Vec<bool> = this.doc.blocks.iter().map(|b| matches!(b, typeset::Block::Table(_))).collect();
        assert_eq!(kinds, [false, true, false, true, false]);
        // One undo takes the whole paste away
        this.undo_step();
        assert_eq!(this.doc.tables().count(), 1);
        assert_eq!(this.doc.body_text(), "before\nafter");
        // Rows of one table: copied as a table of those rows
        this.extent = Some((TextPoint { cell: Some((0, 1, 0)), byte: 0 }, TextPoint { cell: Some((0, 1, 1)), byte: 2 }));
        this.copy_now(cx);
        this.extent = None;
        this.ed.move_to(0, false);
        this.paste_now(cx);
        let t = this.doc.tables().next().unwrap();
        assert_eq!((t.rows.len(), t.rows[0].len()), (1, 2), "the selected row");
        assert_eq!(typeset::paras_text(&t.rows[0][0].paragraphs), "a2");
    });
}

#[gpui::test]
fn copy_and_paste_carry_the_pictures_of_the_copied_text(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, cx| {
        this.native = false;
        this.ed = Editor::new("one\ntwo");
        this.relayout();
        this.doc.paragraphs_mut().next().unwrap().images_new.push(picture(1, None));
        this.ed.move_to(0, false);
        this.ed.move_to(7, true);
        this.copy_now(cx);
        this.ed.move_to(7, false);
        this.paste_now(cx);
        assert_eq!(this.doc.body_text(), "one\ntwoone\ntwo");
        let n: usize = this.doc.paragraphs().map(|p| p.images_new.len()).sum();
        assert_eq!(n, 2, "the picture came along");
        let p = this.doc.paragraphs().nth(1).unwrap();
        assert_eq!(p.images_new.len(), 1);
        assert_eq!((p.images_new[0].off, p.images_new[0].bytes.len()), (3 + 1, 3), "at its place in the pasted text");
    });
}

#[gpui::test]
fn a_text_document_pastes_its_pictures_and_tables_too(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, cx| {
        with_table(this);
        this.native = true;
        this.doc.paragraphs_mut().next().unwrap().images_new.push(picture(0, Some("images/a.png")));
        this.ed = Editor::new(&this.doc.body_text());
        this.run_cmd("selectall", cx);
        this.copy_now(cx);
        this.extent = None;
        let end = this.doc.body_text().len();
        this.ed.move_to(end, false);
        this.paste_now(cx);
        assert_eq!(this.doc.tables().count(), 2);
        let srcs: Vec<Option<String>> = this.doc.paragraphs().flat_map(|p| p.images_new.iter().map(|i| i.src.clone())).collect();
        assert_eq!(srcs, [Some("images/a.png".to_string()), Some("images/a.png".to_string())], "the picture is a picture, with its file");
    });
}

#[test]
fn blocks_pasted_in_the_middle_of_a_paragraph_split_it() {
    let mut d = typeset::Document::plain("abcdef");
    let t = typeset::Block::Table(typeset::Table { rows: vec![vec![typeset::Cellbox { paragraphs: vec![para("x")], ..Default::default() }]], ..Default::default() });
    let caret = d.paste_blocks(3, &[t.clone(), typeset::Block::Para(para("tail"))]).unwrap();
    let kinds: Vec<String> = d.blocks.iter().map(|b| match b {
        typeset::Block::Para(p) => typeset::paras_text(std::slice::from_ref(p)),
        _ => "[table]".into(),
    }).collect();
    assert_eq!(kinds, ["abc", "[table]", "tail", "def"]);
    assert_eq!(&d.body_text()[caret..], "def", "the caret goes before what followed the blocks");
    // At the start (or in an empty paragraph) the blocks go before it; at the end after it
    let mut d = typeset::Document::plain("abc");
    d.paste_blocks(0, &[t.clone()]).unwrap();
    assert!(matches!(d.blocks[0], typeset::Block::Table(_)) && d.blocks.len() == 2);
    let mut d = typeset::Document::plain("abc");
    d.paste_blocks(3, &[t]).unwrap();
    assert!(matches!(d.blocks[1], typeset::Block::Table(_)) && d.blocks.len() == 2);
}

/// The docx text of the body paragraphs, from the document as it is saved
fn saved_xml(this: &Writer) -> String {
    ooxml::write_document_xml(&this.doc_for_save(None))
}

#[gpui::test]
fn a_character_button_in_an_empty_paragraph_or_at_its_end_formats_the_paragraph_mark(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, cx| {
        this.native = false;
        this.ed = Editor::new("abc def\nlast");
        this.relayout();
        // At the end of "abc def": the text stays as it is, the mark is bold
        this.ed.move_to(7, false);
        this.run_cmd("bold", cx);
        let p = this.doc.paragraphs().next().unwrap();
        assert!(p.runs.iter().all(|r| !r.fmt.bold), "the text is not touched");
        assert!(p.mark.as_deref().is_some_and(|m| m.fmt.bold), "the mark is bold");
        assert!(saved_xml(this).contains("<w:pPr><w:rPr><w:b/>"), "{}", saved_xml(this));
        // Enter there: the next paragraph continues in bold
        this.ed.insert("\n");
        this.on_edited();
        let p = this.doc.paragraphs().nth(1).unwrap();
        assert!(p.runs.iter().all(|r| r.fmt.bold), "the new paragraph is bold: {:?}", p.runs);
        // In the middle of a word nothing is written to a mark
        this.doc = typeset::Document::plain("abc def\n\nlast");
        this.ed = Editor::new("abc def\n\nlast");
        this.relayout();
        this.ed.move_to(5, false);
        this.run_cmd("italic", cx);
        assert!(this.doc.paragraphs().all(|p| p.mark.is_none()));
        assert!(this.doc.char_format_at(4..7).italic);
        // An empty paragraph: its empty run holds the look, the file gets it in the mark
        this.doc = typeset::Document::plain("abc def\n\nlast");
        this.ed = Editor::new("abc def\n\nlast");
        this.relayout();
        this.ed.move_to(8, false);
        this.run_cmd("underline", cx);
        let p = this.doc.paragraphs().nth(1).unwrap();
        assert!(p.runs[0].fmt.underline);
        assert!(saved_xml(this).contains("<w:pPr><w:rPr><w:u "), "{}", saved_xml(this));
        this.undo_step();
        assert!(!this.doc.paragraphs().nth(1).unwrap().runs[0].fmt.underline, "one undo");
    });
}

/// The marks of the three paragraphs of `with_three_paras` as the layout chooses them (a preset
/// of the galleries by its own text, else `Paragraph::marker`), trimmed
fn marks_of(doc: &typeset::Document, tmpl: &typeset::theme::Theme) -> Vec<Option<String>> {
    let c = typeset::theme::compose(doc, tmpl);
    c.paragraphs()
        .take(3)
        .enumerate()
        .map(|(i, p)| {
            let level = p.indent as usize;
            let mut counters = vec![0; level + 1];
            counters[level] = i + 1;
            let m = match p.list_preset() {
                Some((preset, lv)) => preset.mark(&counters, lv),
                None => p.marker(i),
            };
            m.map(|m| m.trim().to_string())
        })
        .collect()
}

/// What the page draws for the three paragraphs, and what is drawn after a save as docx and a reopen
fn marks_page_and_file(this: &Writer) -> (Vec<Option<String>>, Vec<Option<String>>) {
    let page = marks_of(&this.doc, &this.tmpl);
    let mut buf = std::io::Cursor::new(Vec::new());
    ooxml::write(&this.doc, &mut buf).expect("write");
    buf.set_position(0);
    let (back, _) = ooxml::read(buf).expect("read");
    (page, marks_of(&back, &this.tmpl))
}

fn with_three_paras(this: &mut Writer, level: u8) {
    this.native = false;
    this.view_only = false;
    let mut d = typeset::Document::plain("");
    d.blocks.clear();
    for t in ["one", "two", "three"] {
        let mut p = para(t);
        p.indent = level;
        d.blocks.push(typeset::Block::Para(p));
    }
    this.set_doc(d);
    this.lay();
    this.ed = Editor::new(&this.doc.body_text());
    this.relayout();
    let end = this.doc.body_text().len();
    this.ed.move_to(0, false);
    this.ed.move_to(end, true);
}

#[gpui::test]
fn the_page_draws_the_marks_the_file_says_for_every_list_button_and_tile(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, cx| {
        let mut bad = Vec::new();
        let mut cases: Vec<(String, Option<(&str, String)>)> =
            vec![("button markers".into(), None), ("button numbering".into(), None)];
        for kind in ["sp-markers", "sp-numbering", "sp-multilevels"] {
            for (key, _) in Writer::gallery_items(kind) {
                cases.push((format!("{kind} {key}"), Some((kind, key))));
            }
        }
        for level in 0..3u8 {
            for (name, pick) in &cases {
                with_three_paras(this, level);
                match pick {
                    Some((kind, key)) => this.choose_list(kind, key, cx),
                    None => this.run_cmd(if name.ends_with("markers") { "markers" } else { "numbering" }, cx),
                }
                let (page, file) = marks_page_and_file(this);
                if page != file {
                    bad.push(format!("level {level} {name}: page {page:?} file {file:?}"));
                }
            }
        }
        assert!(bad.is_empty(), "{} differ:\n{}", bad.len(), bad.join("\n"));
    });
}

#[gpui::test]
fn numbering_on_the_bullets_of_a_list_style_draws_what_the_file_says(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, cx| {
        for level in 0..3u8 {
            with_style_list(this);
            for p in this.doc.paragraphs_mut() {
                p.indent = level;
            }
            this.ed.move_to(1, false);
            this.run_cmd("numbering", cx);
            let page = (0..2).map(|i| mark_of(this, i).map(|m| m.trim().to_string())).collect::<Vec<_>>();
            let mut buf = std::io::Cursor::new(Vec::new());
            ooxml::write(&this.doc, &mut buf).expect("write");
            buf.set_position(0);
            let (back, _) = ooxml::read(buf).expect("read");
            let c = typeset::theme::compose(&back, &this.tmpl);
            let file = (0..2).map(|i| c.paragraphs().nth(i).and_then(|p| p.marker(i)).map(|m| m.trim().to_string())).collect::<Vec<_>>();
            assert_eq!(page, file, "level {level}");
            assert_eq!(page[0].as_deref().map(|m| m.ends_with('.')), Some(true), "level {level}: {page:?}");
        }
    });
}

#[gpui::test]
fn the_colour_buttons_apply_the_last_colour_chosen(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, cx| {
        this.native = false;
        this.ed = Editor::new("one garden gate\nsecond line");
        this.relayout();
        let word = |this: &mut Writer, a: usize, b: usize| {
            this.ed.move_to(a, false);
            this.ed.move_to(b, true);
        };
        let colour = |this: &Writer, a: usize, b: usize| this.doc.char_format_at(a..b).color;
        // Before any colour was chosen the strip shows Euro-Office's first values
        assert_eq!(this.last_colour_of("sp-fontcolor"), "000000");
        assert_eq!(this.last_colour_of("sp-highlight"), "FFFF00");
        assert_eq!(this.last_colour_of("sp-paracolor"), "FFFFFF");
        // Font colour: a pick from the list, then the icon on another word gives the same colour
        word(this, 0, 3);
        this.choose_list("sp-fontcolor", "FF0000", cx);
        assert_eq!(colour(this, 0, 3).as_deref(), Some("FF0000"));
        word(this, 4, 10);
        this.run_cmd("fontcolor", cx);
        assert_eq!(colour(this, 4, 10).as_deref(), Some("FF0000"), "the icon repeats the last colour");
        word(this, 11, 15);
        this.run_cmd("fontcolor", cx);
        assert_eq!(colour(this, 11, 15).as_deref(), Some("FF0000"), "a second press does not go on to another colour");
        // Paragraph background
        this.ed.move_to(1, false);
        this.choose_list("sp-paracolor", "00B050", cx);
        this.ed.move_to(18, false);
        this.run_cmd("paracolor", cx);
        assert_eq!(this.doc.paragraphs().nth(1).unwrap().shade.as_deref(), Some("00B050"));
        // The strip under the icon is the last colour
        assert_eq!(this.last_colour_of("sp-paracolor"), "00B050");
    });
}

#[gpui::test]
fn the_highlight_writes_the_names_of_the_file_format_and_works_as_a_pen(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, cx| {
        this.native = false;
        this.ed = Editor::new("one garden gate\nsecond line");
        this.relayout();
        let word = |this: &mut Writer, a: usize, b: usize| {
            this.ed.move_to(a, false);
            this.ed.move_to(b, true);
        };
        let hl = |this: &Writer, a: usize, b: usize| this.doc.char_format_at(a..b).highlight;
        // The 16 colours of the palette are the 16 names of ST_HighlightColor
        assert_eq!(typeset::HIGHLIGHT_COLOURS.len(), 16);
        word(this, 0, 3);
        this.choose_list("sp-highlight", "00FF00", cx);
        assert_eq!(hl(this, 0, 3).as_deref(), Some("green"), "the name, not the colour");
        assert!(saved_xml(this).contains(r#"<w:highlight w:val="green"/>"#));
        // The pen is on now (the button shows pressed); a selection made next takes the colour
        assert!(this.look_pressed("highlight") || this.toggled("highlight"));
        word(this, 4, 10);
        this.pen_apply();
        assert_eq!(hl(this, 4, 10).as_deref(), Some("green"));
        // The same colour on a selection that has it takes it off again
        word(this, 4, 10);
        this.pen_apply();
        assert_eq!(hl(this, 4, 10), None);
        // The icon pressed again puts the pen away; pressed with no selection it only starts the pen
        this.run_cmd("highlight", cx);
        assert!(!this.toggled("highlight"));
        this.ed.move_to(12, false);
        this.run_cmd("highlight", cx);
        assert!(this.toggled("highlight"));
        assert!(this.doc.paragraphs().all(|p| p.runs.iter().all(|r| r.fmt.highlight.is_none() || r.text.starts_with("one"))), "nothing is written without a selection");
        word(this, 11, 15);
        this.pen_apply();
        assert_eq!(hl(this, 11, 15).as_deref(), Some("green"), "the pen uses the last colour");
        // A colour outside the 16 (an older file of ours, a paste) is not written as w:highlight
        word(this, 16, 22);
        this.toggle(|f| f.highlight = Some("9BBB59".into()));
        let xml = saved_xml(this);
        assert!(!xml.contains(r#"w:highlight w:val="9BBB59""#), "{xml}");
        assert!(xml.contains(r#"w:fill="9BBB59""#), "kept as a run shading: {xml}");
        // an exact colour of the 16 given as a colour is written as its name
        word(this, 16, 22);
        this.toggle(|f| f.highlight = Some("FF0000".into()));
        assert!(saved_xml(this).contains(r#"<w:highlight w:val="red"/>"#));
    });
}

#[gpui::test]
fn change_case_opens_without_a_selection_and_changes_the_word_at_the_caret(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, cx| {
        this.native = false;
        this.ed = Editor::new("one garden gate");
        this.relayout();
        assert!(Writer::MENU_IDS.contains(&"changecase"), "the button has an arrow");
        this.ed.move_to(7, false);
        this.run_from_ribbon("changecase", cx);
        assert_eq!(this.open_list, Some("casemenu"), "the list opens with nothing selected");
        this.choose_list("casemenu", "upper", cx);
        assert_eq!(this.ed.text(), "one GARDEN gate");
        // At the end of a word nothing is changed
        this.ed.move_to(3, false);
        this.run_from_ribbon("changecase", cx);
        this.choose_list("casemenu", "upper", cx);
        assert_eq!(this.ed.text(), "one GARDEN gate");
    });
}

#[gpui::test]
fn the_line_spacing_button_only_opens_its_list_and_the_options_open_the_right_panel(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, cx| {
        this.native = false;
        this.ed = Editor::new("one\ntwo");
        this.relayout();
        let before = this.doc.paragraphs().next().unwrap().line_spacing;
        this.ed.move_to(1, false);
        this.run_from_ribbon("linespace", cx);
        assert_eq!(this.open_list, Some("sp-linespace"));
        assert_eq!(this.doc.paragraphs().next().unwrap().line_spacing, before, "the text is not changed");
        this.rp_open = false;
        this.choose_list("sp-linespace", "opts", cx);
        assert!(this.rp_open && !this.rp_folded && this.dlg.is_none(), "the panel opens, not a window");
    });
}

#[gpui::test]
fn borders_at_the_caret_go_on_all_the_paragraphs_joined_with_it(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, cx| {
        this.native = false;
        this.ed = Editor::new("one\ntwo\nthree\nfour");
        this.relayout();
        this.doc.set_body_text(this.ed.text());
        // "four" is indented, so it does not stand in the same box
        this.ed.move_to(14, false);
        this.para(|p| p.left_twips = 720);
        this.ed.move_to(5, false); // in "two"
        this.run_cmd("borders", cx);
        let boxed: Vec<bool> = this.doc.paragraphs().map(|p| p.boxed).collect();
        assert_eq!(boxed, vec![true, true, true, false]);
        // pressed again at the caret it takes the box off all three
        this.run_cmd("borders", cx);
        let boxed: Vec<bool> = this.doc.paragraphs().map(|p| p.boxed).collect();
        assert_eq!(boxed, vec![false; 4]);
        // with a selection of one paragraph only that one changes
        this.ed.move_to(0, false);
        this.ed.move_to(3, true);
        this.run_cmd("borders", cx);
        let boxed: Vec<bool> = this.doc.paragraphs().map(|p| p.boxed).collect();
        assert_eq!(boxed, vec![true, false, false, false]);
    });
}

#[gpui::test]
fn the_paragraph_mark_stands_at_the_end_of_a_paragraph_only(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, _cx| {
        this.native = false;
        let long = "word ".repeat(80);
        this.ed = Editor::new(&format!("{long}\nshort\n{long}"));
        this.relayout();
        let lines: Vec<&typeset::Line> = this.page.lines.iter().filter(|l| l.from_body).collect();
        assert!(lines.len() >= 6, "the long paragraphs wrap: {} lines", lines.len());
        let ends = (0..this.page.lines.len()).filter(|i| this.page.lines[*i].from_body && crate::view::is_paragraph_end(&this.page.lines, *i)).count();
        assert_eq!(ends, 3, "one mark for each of the three paragraphs, not one for each line");
    });
}

#[gpui::test]
fn replace_takes_the_selected_text_into_the_search_box_and_keeps_the_panel(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, cx| {
        this.native = false;
        this.ed = Editor::new("one garden gate garden");
        this.relayout();
        this.ed.move_to(4, false);
        this.ed.move_to(10, true); // "garden"
        this.run_cmd("replace", cx);
        assert!(this.find_open && this.nav_open && this.nav_tab == 2);
        assert_eq!(this.find_ed.text(), "garden", "the selected word is in the search box");
        assert_eq!(this.find_field, 1, "the caret is in the replace box");
        // A second press keeps the panel open
        this.run_cmd("replace", cx);
        assert!(this.find_open && this.nav_open && this.nav_tab == 2);
        assert_eq!(this.find_ed.text(), "garden");
        // Without a selection the box keeps what was in it
        this.ed.move_to(0, false);
        this.run_cmd("replace", cx);
        assert_eq!(this.find_field, 0, "without a selection the caret is in the search box");
        this.ed.move_to(1, false);
        this.run_cmd("replace", cx);
        assert_eq!(this.find_ed.text(), "garden");
    });
}

#[gpui::test]
fn text_in_a_table_of_a_vertical_document_stays_in_its_cells(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, _cx| {
        with_table(this);
        this.doc.vertical = true;
        this.lay();
        assert!(this.page.vertical);
        let cell_lines: Vec<usize> = (0..this.page.lines.len()).filter(|i| this.page.lines[*i].cell.is_some()).collect();
        assert_eq!(cell_lines.len(), 4, "a line for each of the four cells");
        for i in &cell_lines {
            assert!(this.page.vert_w[*i] < 0.0, "the line of a cell is not folded into the columns of the body");
        }
        // The four lines stand at four different places (they were stacked at one before)
        let spots: std::collections::HashSet<(i64, i64)> = cell_lines.iter()
            .map(|i| (((this.page.lines[*i].x0_mm) * 10.0) as i64, ((this.page.lines[*i].y_mm) * 10.0) as i64))
            .collect();
        assert_eq!(spots.len(), 4, "{spots:?}");
        assert!(this.page.lines.iter().enumerate().filter(|(_, l)| l.from_body).all(|(i, _)| this.page.vert_w[i] >= 0.0));
    });
}

#[gpui::test]
fn a_second_press_of_centre_right_and_justified_goes_back_to_left(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, cx| {
        this.native = false;
        this.ed = Editor::new("one two");
        this.relayout();
        this.ed.move_to(2, false);
        for (id, a) in [("align-center", typeset::Align::Center), ("align-right", typeset::Align::Right), ("align-just", typeset::Align::Justify)] {
            this.run_cmd(id, cx);
            assert_eq!(this.doc.paragraphs().next().unwrap().align, a, "{id} once");
            this.run_cmd(id, cx);
            assert_eq!(this.doc.paragraphs().next().unwrap().align, typeset::Align::Left, "{id} twice");
        }
    });
}

#[gpui::test]
fn the_page_number_put_in_the_footer_panel_can_be_undone_after_the_panel_is_closed(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, cx| {
        this.set_doc(typeset::Document::plain("body"));
        let footer_text = |t: &Writer| typeset::paras_text(&t.doc.footer.paragraphs);
        this.open_hf(true);
        this.run_cmd("pagenum", cx);
        assert!(footer_text(this).contains(typeset::PAGE_MARK), "the mark is in the footer");
        this.hf_edit = None; // the panel is closed
        this.undo_step();
        assert!(!footer_text(this).contains(typeset::PAGE_MARK), "undo takes the mark out");
    });
}

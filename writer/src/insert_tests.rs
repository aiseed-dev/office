//! The Insert tab: what loses text or settings or puts things in the wrong place
//! (2026-12-22, comparison with Euro-Office 9.3.8).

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

fn fresh(this: &mut Writer, text: &str) {
    this.native = false;
    this.view_only = false;
    this.set_doc(Document::plain(text));
    this.lay();
}

#[gpui::test]
fn tab_in_the_link_dialog_goes_to_the_next_box_and_enter_is_ok(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, window, cx| {
        fresh(this, "one garden gate");
        this.ed.move_to(5, false);
        let before = this.doc.clone();
        this.dlg_open_link();
        assert_eq!(this.rp_field, Some("s-url"));
        this.a_tab(&ui::Tab, window, cx);
        assert_eq!(this.rp_field, Some("s-disp"), "Tab goes to the next box");
        this.a_tab(&ui::Tab, window, cx);
        assert_eq!(this.rp_field, Some("s-tip"));
        this.a_shift_tab(&ui::ShiftTab, window, cx);
        assert_eq!(this.rp_field, Some("s-disp"), "Shift+Tab goes back");
        assert!(this.doc == before, "the paragraph behind the dialog is not touched");
        // Enter in a box is OK: the address is taken and the dialog closes
        this.rp_begin("s-url");
        this.rp_ed = Editor::new("https://example.com/");
        this.enter(&ui::Enter, window, cx);
        assert!(this.dlg.is_none(), "Enter in a box of the dialog is OK");
    });
}

/// Tab in the text of a paragraph types a tab character, as Euro-Office does; at the start of a
/// paragraph that has text it moves the paragraph, and so does it in a list
#[gpui::test]
fn tab_in_the_middle_of_a_paragraph_types_a_tab(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, window, cx| {
        fresh(this, "one garden gate");
        this.ed.move_to(4, false);
        this.a_tab(&ui::Tab, window, cx);
        assert_eq!(this.doc.body_text(), "one \tgarden gate");
        assert_eq!(this.doc.paragraphs().next().map(|p| p.indent), Some(0), "the paragraph is not moved");
        // At the start of a paragraph with text Tab moves the paragraph
        this.ed.move_to(0, false);
        this.acted = false;
        this.a_tab(&ui::Tab, window, cx);
        assert_eq!(this.doc.paragraphs().next().map(|p| p.indent), Some(1));
        assert_eq!(this.doc.body_text(), "one \tgarden gate");
        // An empty paragraph gets a tab character
        fresh(this, "");
        this.a_tab(&ui::Tab, window, cx);
        assert_eq!(this.doc.body_text(), "\t");
        // An item of a list goes to the next level, and back
        fresh(this, "one\ntwo");
        for p in this.doc.paragraphs_mut() {
            p.list = typeset::ListKind::Bullet;
        }
        this.ed.move_to(4, false);
        this.a_tab(&ui::Tab, window, cx);
        assert_eq!(this.doc.paragraphs().nth(1).map(|p| p.level()), Some(1));
        this.a_shift_tab(&ui::ShiftTab, window, cx);
        assert_eq!(this.doc.paragraphs().nth(1).map(|p| p.level()), Some(0));
        assert_eq!(this.doc.body_text(), "one\ntwo");
    });
}

fn para(t: &str) -> typeset::Paragraph {
    typeset::Paragraph {
        runs: vec![typeset::Run { text: t.into(), size_pt: Some(10.0), font: None, fmt: Default::default() }],
        ..Default::default()
    }
}

/// A paragraph, then a table of three rows of three cells (A1 ... C3), then a paragraph
fn with_table(this: &mut Writer) {
    let mut d = typeset::Document::plain("before");
    let cell = |t: &str| typeset::Cellbox { paragraphs: vec![para(t)], ..Default::default() };
    let rows = (1..=3)
        .map(|r| ["A", "B", "C"].iter().map(|c| cell(&format!("{c}{r}"))).collect())
        .collect();
    d.blocks.push(typeset::Block::Table(typeset::Table { col_mm: vec![30.0; 3], rows, ..Default::default() }));
    d.blocks.push(typeset::Block::Para(para("after")));
    this.native = false;
    this.view_only = false;
    this.set_doc(d);
    this.lay();
}

fn into_cell(this: &mut Writer, row: usize, col: usize) {
    this.switch_target(Target::Cell { table: 0, row, col });
    let n = this.ed.text().len();
    this.ed.move_to(n, false);
}

/// The text of every cell of the first table, row by row
fn cells(this: &Writer) -> Vec<Vec<String>> {
    this.doc.tables().next().unwrap().rows.iter().map(|r| r.iter().map(cell_text).collect()).collect()
}

#[gpui::test]
fn after_every_table_operation_the_editor_holds_the_text_of_the_cell_with_the_caret(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    for op in [
        "t-col-left", "t-col-right", "t-row-above", "t-row-below", "t-del-row", "t-del-col",
        "t-dist-rows", "t-dist-cols", "cell-merge", "cell-split",
    ] {
        with(&win, &w, cx, |this, window, cx| {
            with_table(this);
            into_cell(this, 1, 1);
            match op {
                "cell-merge" => {
                    let a = TextPoint { cell: Some((0, 1, 1)), byte: 0 };
                    let b = TextPoint { cell: Some((0, 1, 2)), byte: 2 };
                    this.extent = Some((a, b));
                    this.cell_merge();
                }
                "cell-split" => this.cell_split_to(2, 1),
                _ => {
                    let id: &'static str = Box::leak(op.to_string().into_boxed_str());
                    this.rp_press_pub(id);
                }
            }
            // The text of the editor is the text of the cell where the caret stands
            let Target::Cell { table, row, col } = this.target else { panic!("{op}: the caret left the table") };
            let t = this.doc.tables().nth(table).unwrap();
            let shown = cell_text(&t.rows[row][col]);
            assert_eq!(this.ed.text(), shown, "{op}: editor text and the cell {row},{col}");
            // Typing then adds to that cell only
            let n = this.ed.text().len();
            this.ed.move_to(n, false);
            this.replace_text_in_range(None, "Z", window, cx);
            this.flush_target();
            let now = cells(this);
            let t = this.doc.tables().next().unwrap();
            assert_eq!(cell_text(&t.rows[row][col]), format!("{shown}Z"), "{op}: {now:?}");
            let hits = now.iter().flatten().filter(|c| c.contains('Z')).count();
            assert_eq!(hits, 1, "{op}: the typed letter is in one cell only: {now:?}");
        });
    }
}

#[gpui::test]
fn a_column_or_row_put_in_leaves_the_caret_in_the_new_cell(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    for (op, at) in [("t-col-left", (1, 1)), ("t-col-right", (1, 2)), ("t-row-above", (1, 1)), ("t-row-below", (2, 1))] {
        with(&win, &w, cx, |this, _, _| {
            with_table(this);
            into_cell(this, 1, 1);
            let id: &'static str = Box::leak(op.to_string().into_boxed_str());
            this.rp_press_pub(id);
            assert_eq!(this.target, Target::Cell { table: 0, row: at.0, col: at.1 }, "{op}");
            assert_eq!(this.ed.text(), "", "{op}: the new cell is empty");
        });
    }
}

const SECT: &str = "<w:sectPr><w:headerReference w:type=\"default\" r:id=\"rId8\"/>\
    <w:pgSz w:w=\"11906\" w:h=\"16838\"/>\
    <w:pgMar w:top=\"1985\" w:right=\"1701\" w:bottom=\"1701\" w:left=\"1701\" w:header=\"720\" w:footer=\"560\" w:gutter=\"300\"/>\
    <w:cols w:space=\"500\"/><w:docGrid w:type=\"lines\" w:linePitch=\"360\"/></w:sectPr>";

fn page_buttons_doc(this: &mut Writer) {
    let mut d = Document::plain("one garden gate");
    d.sect_raw = Some(SECT.into());
    this.native = false;
    this.view_only = false;
    this.set_doc(d);
    this.lay();
}

#[gpui::test]
fn the_page_buttons_write_only_what_they_change(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, _, _| {
        page_buttons_doc(this);
        this.choose_layout("pagemargins", "narrow");
        let raw = this.doc.sect_raw.clone().unwrap();
        for keep in ["w:header=\"720\"", "w:footer=\"560\"", "w:gutter=\"300\"", "w:space=\"500\"", "w:docGrid w:type=\"lines\" w:linePitch=\"360\"", "headerReference"] {
            assert!(raw.contains(keep), "margins: {keep} in {raw}");
        }
        assert!(!raw.contains("w:top=\"1985\""), "the top margin changed: {raw}");
        // Columns: the number only; the space of the file stays
        this.choose_layout("columns", "2");
        let raw = this.doc.sect_raw.clone().unwrap();
        assert!(raw.contains("<w:cols w:num=\"2\" w:space=\"500\"/>"), "{raw}");
        assert!(raw.contains("w:gutter=\"300\"") && raw.contains("w:docGrid"), "{raw}");
        this.choose_layout("columns", "1");
        let raw = this.doc.sect_raw.clone().unwrap();
        assert!(raw.contains("<w:cols w:space=\"500\"/>"), "{raw}");
        // Size: the numbers change, the margins stay
        this.choose_layout("pagesize", "A3");
        let raw = this.doc.sect_raw.clone().unwrap();
        assert!(raw.contains("w:header=\"720\"") && raw.contains("w:gutter=\"300\""), "{raw}");
        assert!(raw.contains("w:w=\"16838\""), "A3 is 297 x 420 mm: {raw}");
    });
}

#[gpui::test]
fn the_orientation_turns_the_margins_as_euro_office_does(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, _, _| {
        page_buttons_doc(this);
        let (t, r, b, l) = (this.pg.top_mm, this.pg.right_mm, this.pg.bottom_mm, this.pg.left_mm);
        this.choose_layout("pageorient", "landscape");
        // SectPr.SetOrientation: left, top, right, bottom become bottom, left, top, right
        assert_eq!((this.pg.left_mm, this.pg.top_mm, this.pg.right_mm, this.pg.bottom_mm), (b, l, t, r));
        let raw = this.doc.sect_raw.clone().unwrap();
        assert!(raw.contains("w:orient=\"landscape\"") && raw.contains("w:header=\"720\"") && raw.contains("w:gutter=\"300\""), "{raw}");
        this.choose_layout("pageorient", "portrait");
        assert_eq!((this.pg.top_mm, this.pg.right_mm, this.pg.bottom_mm, this.pg.left_mm), (t, r, b, l), "and back");
        let raw = this.doc.sect_raw.clone().unwrap();
        assert!(!raw.contains("landscape"), "{raw}");
    });
}

#[gpui::test]
fn a_saved_docx_keeps_header_footer_and_gutter_of_the_page(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, _, _| {
        page_buttons_doc(this);
        this.choose_layout("pageorient", "landscape");
        this.choose_layout("columns", "2");
        let mut buf = Vec::new();
        ooxml::write(&this.doc, std::io::Cursor::new(&mut buf)).unwrap();
        let (back, _) = ooxml::read(std::io::Cursor::new(&buf)).unwrap();
        let raw = back.sect_raw.expect("the section text is read back");
        for keep in ["w:header=\"720\"", "w:footer=\"560\"", "w:gutter=\"300\"", "w:space=\"500\"", "w:docGrid"] {
            assert!(raw.contains(keep), "{keep} in {raw}");
        }
        let pg = back.page.unwrap();
        assert!(pg.w_mm > pg.h_mm && pg.columns == 2);
    });
}

fn paras(this: &Writer) -> Vec<(String, bool, bool)> {
    this.doc
        .blocks
        .iter()
        .map(|b| match b {
            typeset::Block::Para(p) => (p.runs.iter().map(|r| r.text.as_str()).collect::<String>(), p.page_break_before, p.sect.is_some()),
            typeset::Block::Table(_) => ("<table>".into(), false, false),
        })
        .collect()
}

fn caret_in(this: &mut Writer, text: &str, at: usize) {
    this.native = false;
    this.view_only = false;
    this.set_doc(Document::plain(text));
    this.lay();
    this.ed.move_to(at, false);
}

#[gpui::test]
fn a_table_goes_in_at_the_caret_with_widths_and_a_paragraph_after_it(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, _, _| {
        caret_in(this, "one garden gate\nsecond", 4);
        this.insert_table_at_caret(2, 3);
        let p = paras(this);
        assert_eq!(p.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), ["one ", "<table>", "garden gate", "second"], "{p:?}");
        assert_eq!(this.target, Target::Cell { table: 0, row: 0, col: 0 }, "the caret is in cell 1");
        let t = this.doc.tables().next().unwrap();
        assert_eq!(t.col_mm.len(), 3);
        assert!((t.col_mm.iter().sum::<f32>() - this.pg.measure_mm()).abs() < 0.1, "as wide as the text");
        // Saved: the widths are in the file
        let mut buf = Vec::new();
        ooxml::write(&this.doc, std::io::Cursor::new(&mut buf)).unwrap();
        let (back, _) = ooxml::read(std::io::Cursor::new(&buf)).unwrap();
        assert_eq!(back.tables().next().unwrap().col_mm.len(), 3);
        assert!(back.tables().next().unwrap().col_mm.iter().all(|c| *c > 10.0), "{:?}", back.tables().next().unwrap().col_mm);
    });
}

#[gpui::test]
fn a_table_in_an_empty_document_and_at_the_start_and_end(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, _, _| {
        caret_in(this, "", 0);
        this.insert_table_at_caret(1, 2);
        assert_eq!(paras(this).iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), ["<table>", ""]);
        caret_in(this, "start\nend", 0);
        this.insert_table_at_caret(1, 1);
        assert_eq!(paras(this).iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), ["<table>", "start", "end"]);
        caret_in(this, "start\nend", 9);
        this.insert_table_at_caret(1, 1);
        assert_eq!(paras(this).iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), ["start", "end", "<table>", ""]);
        // In a cell: after the table
        into_cell(this, 0, 0);
        this.insert_table_at_caret(1, 1);
        assert_eq!(this.doc.tables().count(), 2);
    });
}

#[gpui::test]
fn a_page_break_splits_the_paragraph_at_the_caret(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, _, _| {
        caret_in(this, "one garden gate", 4);
        this.insert_break("page");
        assert_eq!(paras(this), [("one ".into(), false, false), ("garden gate".into(), true, false)]);
        // At the end of a paragraph the paragraph itself stays, an empty one starts the page
        caret_in(this, "one garden gate", 15);
        this.insert_break("page");
        assert_eq!(paras(this), [("one garden gate".into(), false, false), ("".into(), true, false)]);
        // At the start of the document: an empty first page
        caret_in(this, "one", 0);
        this.insert_break("page");
        assert_eq!(paras(this), [("".into(), false, false), ("one".into(), true, false)]);
    });
}

#[gpui::test]
fn a_blank_page_has_the_caret_on_it(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, _, cx| {
        caret_in(this, "one garden", 4);
        this.run_cmd("blankpage", cx);
        let p = paras(this);
        assert_eq!(p.iter().map(|x| (x.0.as_str(), x.1)).collect::<Vec<_>>(), [("one ", false), ("", true), ("garden", true)], "{p:?}");
        assert_eq!(this.ed.cursor(), 4 + 1, "the caret is in the blank paragraph");
    });
}

#[gpui::test]
fn a_section_break_goes_in_at_the_caret_with_the_kinds_of_euro_office(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    for (key, ty) in [("section", ""), ("section-cont", "continuous"), ("section-even", "evenPage"), ("section-odd", "oddPage")] {
        with(&win, &w, cx, |this, _, _| {
            page_buttons_doc(this);
            this.ed.move_to(4, false);
            this.insert_break(key);
            let p = paras(this);
            assert_eq!(p.iter().map(|x| (x.0.as_str(), x.2)).collect::<Vec<_>>(), [("one ", true), ("garden gate", false)], "{key}: {p:?}");
            // The first part keeps the header, footer, gutter and grid of the section
            let first = match &this.doc.blocks[0] { typeset::Block::Para(p) => p.sect.clone().unwrap(), _ => unreachable!() };
            for keep in ["w:header=\"720\"", "w:footer=\"560\"", "w:gutter=\"300\"", "w:docGrid"] {
                assert!(first.raw.contains(keep), "{key}: {keep} in {}", first.raw);
            }
            // The type of the part after the break is in the section that ends the document
            let last = this.doc.sect_raw.clone().unwrap();
            if ty.is_empty() {
                assert!(!last.contains("<w:type"), "{key}: {last}");
            } else {
                assert!(last.contains(&format!("<w:type w:val=\"{ty}\"/>")), "{key}: {last}");
            }
            assert_eq!(first.continuous, key == "section-cont");
            // Saved and read back: the break stays where the caret was
            let mut buf = Vec::new();
            ooxml::write(&this.doc, std::io::Cursor::new(&mut buf)).unwrap();
            let (back, _) = ooxml::read(std::io::Cursor::new(&buf)).unwrap();
            let n = back.blocks.iter().filter(|b| matches!(b, typeset::Block::Para(p) if p.sect.is_some())).count();
            assert_eq!(n, 1, "{key}");
        });
    }
}

const PNG_1X1: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00, 0x01,
    0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41,
    0x54, 0x78, 0x9C, 0x63, 0xF8, 0xFF, 0xFF, 0x3F, 0x00, 0x05, 0xFE, 0x02, 0xFE, 0xA7, 0x35, 0x81, 0x84, 0x00, 0x00, 0x00,
    0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
];

#[gpui::test]
fn a_picture_from_a_file_stands_at_the_caret_on_screen_and_in_the_file(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    let dir = std::env::temp_dir().join(format!("wr-pic-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("p.png");
    std::fs::write(&path, PNG_1X1).unwrap();
    with(&win, &w, cx, |this, _, _| {
        caret_in(this, "first\none garden gate", 6 + 4);
        this.insert_image_sized(&path, None, None, true);
        let im = this.doc.paragraphs().nth(1).unwrap().images_new[0].off;
        assert_eq!(im, 4, "the offset inside its paragraph");
        let mut buf = Vec::new();
        ooxml::write(&this.doc, std::io::Cursor::new(&mut buf)).unwrap();
        let (back, _) = ooxml::read(std::io::Cursor::new(&buf)).unwrap();
        let p = back.paragraphs().nth(1).unwrap();
        let off = p.images.iter().chain(p.images_new.iter()).map(|i| i.off).next().expect("the picture is read back");
        assert_eq!(off, 4, "and in the saved file");
    });
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui::test]
fn text_from_a_docx_brings_formats_and_tables_in_one_step_of_undo(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    let dir = std::env::temp_dir().join(format!("wr-tff-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("f.docx");
    // A document with a bold word, a heading and a table
    let mut src = Document::plain("Title\nsome bold word here");
    {
        let mut ps: Vec<&mut typeset::Paragraph> = src.paragraphs_mut().collect();
        ps[0].style = typeset::ParaStyle::Heading(1);
        let r = &mut ps[1].runs;
        let t = r[0].text.clone();
        let (a, b) = t.split_at(5);
        let (bold, rest) = b.split_at(4);
        let mk = |x: &str, bold: bool| typeset::Run { text: x.into(), size_pt: r[0].size_pt, font: None, fmt: typeset::CharFormat { bold, ..Default::default() } };
        *r = vec![mk(a, false), mk(bold, true), mk(rest, false)];
    }
    let cell = |t: &str| typeset::Cellbox { paragraphs: vec![para(t)], ..Default::default() };
    src.blocks.push(typeset::Block::Table(typeset::Table { col_mm: vec![40.0, 40.0], rows: vec![vec![cell("c1"), cell("c2")]], ..Default::default() }));
    src.blocks.push(typeset::Block::Para(para("tail")));
    let mut buf = Vec::new();
    ooxml::write(&src, std::io::Cursor::new(&mut buf)).unwrap();
    std::fs::write(&path, &buf).unwrap();
    with(&win, &w, cx, |this, window, cx| {
        caret_in(this, "one garden gate", 4);
        this.insert_text_from(&path);
        let kinds: Vec<String> = this.doc.blocks.iter().map(|b| match b { typeset::Block::Para(p) => format!("p:{}", p.runs.iter().map(|r| r.text.as_str()).collect::<String>()), typeset::Block::Table(_) => "table".into() }).collect();
        assert!(kinds.iter().any(|k| k == "table"), "the table is dropped: {kinds:?}");
        let h = this.doc.paragraphs().find(|p| p.runs.iter().any(|r| r.text == "Title")).expect("the heading text");
        assert!(matches!(h.style, typeset::ParaStyle::Heading(1)), "the heading style is lost");
        let bold = this.doc.paragraphs().flat_map(|p| p.runs.iter()).any(|r| r.fmt.bold && r.text == "bold");
        assert!(bold, "the bold word is lost: {kinds:?}");
        // One undo takes all of it back
        this.undo(&ui::Undo, window, cx);
        assert_eq!(this.doc.body_text(), "one garden gate");
        assert_eq!(this.doc.tables().count(), 0);
    });
    let _ = std::fs::remove_dir_all(&dir);
}

fn shape(page: usize, x: f32, y: f32) -> typeset::DocShape {
    typeset::DocShape {
        page,
        x_mm: x,
        y_mm: y,
        w_mm: 40.0,
        h_mm: 25.0,
        look: book::SheetShape { kind: "rect".into(), fill: Some("DDE7F0".into()), line: Some("2E5A87".into()), line_w: 1.5, alpha: 1.0, ..Default::default() },
        z: 0, boxed: None }
}

#[gpui::test]
fn shape_buttons_bookmark_and_watermark_are_one_step_of_undo_each(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, window, cx| {
        caret_in(this, "one garden gate", 4);
        this.doc.shapes = vec![shape(0, 25.0, 60.0), shape(0, 80.0, 90.0)];
        this.shape_sel = Some(0);
        this.shape_pick = vec![0, 1];
        let base = this.doc.shapes.clone();
        // order
        this.run_cmd("img-movefrwd", cx);
        assert_ne!(this.doc.shapes, base);
        this.undo(&ui::Undo, window, cx);
        assert_eq!(this.doc.shapes, base, "order");
        // align, with a list open as when it is picked from the list
        this.shape_sel = Some(0);
        this.shape_pick = vec![0, 1];
        this.open_list = Some("img-align");
        this.choose_list("img-align", "left", cx);
        assert_eq!(this.doc.shapes[1].x_mm, 25.0);
        this.undo(&ui::Undo, window, cx);
        assert_eq!(this.doc.shapes, base, "align");
        // group
        this.shape_sel = Some(0);
        this.shape_pick = vec![0, 1];
        this.run_cmd("img-group", cx);
        assert_ne!(this.doc.shapes[0].look.group, 0);
        this.undo(&ui::Undo, window, cx);
        assert_eq!(this.doc.shapes, base, "group");
        // fill (the colour window is open)
        this.shape_sel = Some(0);
        this.dlg = Some(crate::dialogs::Dlg::for_colour("sh-fill"));
        this.rp_set_colour("sh-fill", Some(0xFF0000));
        assert_eq!(this.doc.shapes[0].look.fill.as_deref(), Some("FF0000"));
        this.dlg = None;
        this.undo(&ui::Undo, window, cx);
        assert_eq!(this.doc.shapes, base, "fill");
        // bookmark: the panel is open
        this.bm_open = true;
        this.bm_ed = Editor::new("mark1");
        this.bm_add();
        assert!(this.doc.has_bookmark("mark1"));
        this.bm_open = false;
        this.undo(&ui::Undo, window, cx);
        assert!(!this.doc.has_bookmark("mark1"), "bookmark");
        // watermark: typing in the panel is one step
        this.run_cmd("watermark", cx);
        for t in ["D", "DR", "DRAFT"] {
            this.wm_ed = Editor::new(t);
            this.on_edited();
        }
        assert_eq!(this.doc.watermark.as_deref(), Some("DRAFT"));
        this.wm_edit = false;
        this.undo(&ui::Undo, window, cx);
        assert_eq!(this.doc.watermark, None, "watermark");
    });
}

fn part_of(path: &std::path::Path, name: &str) -> String {
    let f = std::fs::File::open(path).unwrap();
    let mut z = zip::ZipArchive::new(f).unwrap();
    let mut s = String::new();
    if let Ok(mut e) = z.by_name(name) {
        std::io::Read::read_to_string(&mut e, &mut s).unwrap();
    }
    s
}

/// Types in the footnote just made, which has the caret, and goes back to the body
fn type_note(this: &mut Writer, t: &str) {
    assert!(this.note_here().is_some(), "the caret is not in the note");
    this.before_edit(true);
    this.editor().insert(t);
    this.on_edited();
    this.hf_edit = None;
}

#[gpui::test]
fn footnote_ids_stay_unique_and_an_undone_note_leaves_nothing_in_the_file(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    let dir = std::env::temp_dir().join(format!("wr-fn-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("n.docx");
    let mut buf = Vec::new();
    ooxml::write(&Document::plain("one garden gate"), std::io::Cursor::new(&mut buf)).unwrap();
    std::fs::write(&path, &buf).unwrap();
    with(&win, &w, cx, |this, window, cx| {
        this.open(path.clone());
        this.ed.move_to(4, false);
        this.ed.move_to(10, true); // "garden"
        this.footnote_at_cursor();
        type_note(this, "first note");
        this.save_to_now(path.clone());
        let fx = part_of(&path, "word/footnotes.xml");
        assert!(fx.contains("first note"));
        // The note carries its own reference mark, so that Word and Euro-Office number it
        assert_eq!(fx.matches("<w:footnoteRef/>").count(), 1, "{fx}");
        assert!(fx.find("<w:footnoteRef/>").unwrap() < fx.find("first note").unwrap());
        // Read back, the note has its text once and nothing of the mark
        let back = ooxml::read(std::io::Cursor::new(std::fs::read(&path).unwrap())).unwrap();
        let note = back.0.footnotes.iter().find(|f| !f.endnote).expect("note");
        assert_eq!(typeset::paras_text(&note.paragraphs), "first note");
        // Undo the note, save: nothing of it stays
        this.undo(&ui::Undo, window, cx);
        this.undo(&ui::Undo, window, cx);
        this.save_to_now(path.clone());
        let xml = part_of(&path, "word/footnotes.xml");
        assert!(!xml.contains("first note"), "an undone note stays in footnotes.xml: {xml}");
        let refs = part_of(&path, "word/document.xml").matches("footnoteReference").count();
        assert_eq!(refs, 0);
        // A new note after that: one note, and every id once
        this.ed.move_to(4, false);
        this.ed.move_to(10, true);
        this.footnote_at_cursor();
        type_note(this, "second note");
        this.save_to_now(path.clone());
        let xml = part_of(&path, "word/footnotes.xml");
        let ids: Vec<&str> = xml.split("<w:footnote ").skip(1).filter_map(|s| s.split("w:id=\"").nth(1)).filter_map(|s| s.split('"').next()).collect();
        let mut uniq = ids.clone();
        uniq.sort();
        uniq.dedup();
        assert_eq!(ids.len(), uniq.len(), "ids twice: {ids:?}\n{xml}");
        assert!(xml.contains("second note") && !xml.contains("first note"), "{xml}");
        // Saved again, and a third note: still once each
        this.save_to_now(path.clone());
        this.ed.move_to(0, false);
        this.ed.move_to(3, true);
        this.footnote_at_cursor();
        type_note(this, "third note");
        this.save_to_now(path.clone());
        let xml = part_of(&path, "word/footnotes.xml");
        assert_eq!(xml.matches("second note").count(), 1, "{xml}");
        assert_eq!(xml.matches("third note").count(), 1, "{xml}");
        let ids: Vec<&str> = xml.split("<w:footnote ").skip(1).filter_map(|s| s.split("w:id=\"").nth(1)).filter_map(|s| s.split('"').next()).collect();
        let mut uniq = ids.clone();
        uniq.sort();
        uniq.dedup();
        assert_eq!(ids.len(), uniq.len(), "ids twice: {ids:?}");
    });
    let _ = std::fs::remove_dir_all(&dir);
}

fn header_drawn(this: &Writer) -> String {
    this.header_lines.iter().flatten().flat_map(|l| l.cells.iter().map(|c| c.ch)).collect()
}

#[gpui::test]
fn a_typed_header_is_drawn_at_once_and_after_closing_and_one_undo_takes_it_back(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, window, cx| {
        assert!(!header_drawn(this).contains("Head"));
        this.open_hf(false);
        this.replace_text_in_range(None, "Head", window, cx);
        assert_eq!(this.hf_ed.text(), "Head");
        assert!(header_drawn(this).contains("Head"), "not drawn while typing: {:?}", header_drawn(this));
        // closing the panel
        this.open_hf(false);
        assert!(this.hf_edit.is_none());
        assert!(header_drawn(this).contains("Head"), "gone after closing: {:?}", header_drawn(this));
        assert_eq!(typeset::paras_text(&this.doc.header.paragraphs), "Head");
        // one undo takes the header back, and one redo brings it again
        this.undo_step();
        assert_eq!(typeset::paras_text(&this.doc.header.paragraphs), "", "undo after closing");
        assert!(!header_drawn(this).contains("Head"));
        this.redo_step();
        assert_eq!(typeset::paras_text(&this.doc.header.paragraphs), "Head");
        assert!(header_drawn(this).contains("Head"));
    });
}

fn body_text_of_lines(this: &Writer) -> Vec<String> {
    this.page.lines.iter().filter(|l| l.from_body).map(|l| l.cells.iter().map(|c| c.ch).collect()).collect()
}

#[gpui::test]
fn page_number_and_count_at_the_caret_show_the_number_of_their_page(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, _window, cx| {
        let text = (0..70).map(|i| format!("line {i}")).collect::<Vec<_>>().join("\n");
        this.set_doc(Document::plain(&text));
        this.lay();
        this.ed.move_to(0, false);
        this.run_cmd("pagenum", cx);
        // a field at the caret, in the body and not in the footer
        assert!(typeset::paras_text(&this.doc.footer.paragraphs).is_empty());
        assert!(this.doc.paragraphs().next().unwrap().runs.iter().any(|r| r.text.contains(typeset::PAGE_MARK)));
        let last = this.ed.text().len();
        this.ed.move_to(last, false);
        this.run_cmd("numpages", cx);
        this.lay();
        let lines = body_text_of_lines(this);
        let pages = this.page_offsets.len();
        assert!(pages >= 2, "{pages}");
        assert!(lines[0].starts_with("1line 0"), "{:?}", lines[0]);
        assert!(lines.last().unwrap().ends_with(&format!("line 69{pages}")), "{:?}", lines.last());
        // the next layout of the same pages works the numbers out again, not on the numbers
        this.refresh_hf();
        assert!(body_text_of_lines(this)[0].starts_with("1line 0"));
        // saved to docx, it is a field
        let mut buf = Vec::new();
        ooxml::write(&this.doc, std::io::Cursor::new(&mut buf)).unwrap();
        let z = zip::ZipArchive::new(std::io::Cursor::new(buf)).unwrap();
        let mut z = z;
        let mut xml = String::new();
        std::io::Read::read_to_string(&mut z.by_name("word/document.xml").unwrap(), &mut xml).unwrap();
        assert!(xml.contains(" PAGE ") && xml.contains(" NUMPAGES "), "{xml}");
    });
}

#[gpui::test]
fn a_column_break_splits_the_paragraph_is_one_undo_and_is_saved_as_w_br_column(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, window, cx| {
        this.set_doc(Document::plain("left right"));
        this.lay();
        this.ed.move_to(5, false);
        this.insert_break("column");
        let paras: Vec<_> = this.doc.paragraphs().map(|p| (typeset::paras_text(std::slice::from_ref(p)), p.column_break_before)).collect();
        assert_eq!(paras, vec![("left ".to_string(), false), ("right".to_string(), true)]);
        // saved, it is a `w:br` at the head of the paragraph, and read back it is the same
        let mut buf = Vec::new();
        ooxml::write(&this.doc, std::io::Cursor::new(&mut buf)).unwrap();
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(buf.clone())).unwrap();
        let mut xml = String::new();
        std::io::Read::read_to_string(&mut z.by_name("word/document.xml").unwrap(), &mut xml).unwrap();
        assert!(xml.contains(r#"<w:r><w:br w:type="column"/></w:r>"#), "{xml}");
        let (back, _) = ooxml::read(std::io::Cursor::new(buf)).unwrap();
        let again: Vec<bool> = back.paragraphs().map(|p| p.column_break_before).collect();
        assert_eq!(again, vec![false, true]);
        // one step of undo takes it back
        this.undo(&ui::Undo, window, cx);
        assert_eq!(this.doc.paragraphs().count(), 1);
        assert!(!this.doc.paragraphs().any(|p| p.column_break_before));
    });
}

/// Writes one saved file per insert command, to be opened in Euro-Office by hand:
/// `EO_OUT=<folder> cargo test -p writer --lib -- --ignored make_files_for_euro_office`
#[gpui::test]
#[ignore]
fn make_files_for_euro_office(cx: &mut gpui::TestAppContext) {
    let out = std::path::PathBuf::from(std::env::var("EO_OUT").expect("EO_OUT"));
    std::fs::create_dir_all(&out).unwrap();
    let (win, w) = setup(cx);
    let pic = out.join("pic.png");
    std::fs::write(&pic, PNG_1X1).unwrap();
    with(&win, &w, cx, |this, window, cx| {
        let text = "first paragraph of the text\nsecond paragraph of the text\nthird paragraph of the text";
        let save = |this: &mut Writer, name: &str| {
            let p = out.join(name);
            let mut buf = Vec::new();
            ooxml::write(&this.doc, std::io::Cursor::new(&mut buf)).unwrap();
            std::fs::write(&p, buf).unwrap();
        };
        // table at the caret
        fresh(this, text);
        this.ed.move_to(10, false);
        this.insert_table_at_caret(2, 3);
        save(this, "table.docx");
        // picture at the caret (40 x 30 mm)
        fresh(this, text);
        this.ed.move_to(10, false);
        this.insert_image_sized(&pic, None, Some((40.0, 30.0)), true);
        save(this, "picture.docx");
        // the section breaks
        fresh(this, text);
        this.ed.move_to(10, false);
        this.insert_break("section-cont");
        this.ed.move_to(40, false);
        this.insert_break("section-even");
        this.ed.move_to(70, false);
        this.insert_break("section");
        save(this, "sections.docx");
        // page setup: landscape, narrow margins, two columns
        fresh(this, text);
        this.choose_list("pageorient", "landscape", cx);
        this.choose_list("pagemargins", "narrow", cx);
        this.choose_list("columns", "2", cx);
        save(this, "pagesetup.docx");
        // column break
        fresh(this, text);
        this.choose_list("columns", "2", cx);
        this.ed.move_to(30, false);
        this.insert_break("column");
        save(this, "columnbreak.docx");
        // page break and blank page
        fresh(this, text);
        this.ed.move_to(10, false);
        this.insert_break("page");
        this.ed.move_to(5, false);
        this.blank_page_at_caret();
        save(this, "pagebreaks.docx");
        // two footnotes, one of them after an undone one
        let fp = out.join("footnotes.docx");
        let mut buf = Vec::new();
        ooxml::write(&Document::plain("one garden gate and a second line"), std::io::Cursor::new(&mut buf)).unwrap();
        std::fs::write(&fp, &buf).unwrap();
        this.open(fp.clone());
        for (a, b, t) in [(4usize, 10usize, "first note"), (15, 19, "second note")] {
            this.ed.move_to(a, false);
            this.ed.move_to(b, true);
            this.footnote_at_cursor();
            type_note(this, t);
            this.save_to_now(fp.clone());
        }
        this.undo(&ui::Undo, window, cx);
        this.undo(&ui::Undo, window, cx);
        this.ed.move_to(0, false);
        this.ed.move_to(3, true);
        this.footnote_at_cursor();
        type_note(this, "third note");
        this.save_to_now(fp.clone());
    });
}

#[gpui::test]
fn a_footnote_with_a_selection_keeps_the_selected_text_and_stands_after_it(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, _window, _cx| {
        fresh(this, "one garden gate");
        this.ed.move_to(4, false);
        this.ed.move_to(10, true); // "garden"
        this.footnote_at_cursor();
        let text = this.ed.text().to_string();
        assert!(text.starts_with("one garden") && text.ends_with(" gate"), "{text:?}");
        assert_eq!(this.doc.footnotes.len(), 1);
    });
}

/// What each insert does to an .adoc and an .md file: prints the saved files
/// (`cargo test -p writer --lib -- --ignored --nocapture probe_inserts_in_adoc_and_md`)
#[gpui::test]
#[ignore]
fn probe_inserts_in_adoc_and_md(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    let dir = std::env::temp_dir().join(format!("wr-probe-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let pic = dir.join("pic.png");
    std::fs::write(&pic, PNG_1X1).unwrap();
    for (ext, src) in [("adoc", "= Title\n\nfirst paragraph here.\n\nsecond paragraph here.\n"), ("md", "# Title\n\nfirst paragraph here.\n\nsecond paragraph here.\n")] {
        for what in ["table", "textbox", "picture", "pagenum", "numpages", "page", "column", "section", "blankpage", "footnote", "equation"] {
            let path = dir.join(format!("{what}.{ext}"));
            std::fs::write(&path, src).unwrap();
            let pic = pic.clone();
            with(&win, &w, cx, |this, _window, cx| {
                this.open(path.clone());
                this.ed.move_to(src.find("first").unwrap() + 5, false);
                match what {
                    "table" => this.insert_table_at_caret(2, 2),
                    "textbox" => this.run_cmd("instext", cx),
                    "picture" => this.insert_image_sized(&pic, None, Some((20.0, 10.0)), true),
                    "pagenum" => this.run_cmd("pagenum", cx),
                    "numpages" => this.run_cmd("numpages", cx),
                    "page" => this.insert_break("page"),
                    "column" => this.insert_break("column"),
                    "section" => this.insert_break("section"),
                    "blankpage" => this.run_cmd("blankpage", cx),
                    "footnote" => { this.footnote_at_cursor(); this.fl_job = None; }
                    _ => {}
                }
                let status = this.status.to_string();
                this.save_to_now(path.clone());
                let got = std::fs::read_to_string(&path).unwrap_or_default();
                eprintln!("=== {what}.{ext}  [{status}]\n{got}");
            });
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui::test]
fn an_adoc_refuses_what_it_cannot_save_and_loses_nothing(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    let dir = std::env::temp_dir().join(format!("wr-adoc-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("a.adoc");
    let src = "= Title\n\nfirst paragraph here.\n\nsecond paragraph here.\n";
    std::fs::write(&path, src).unwrap();
    with(&win, &w, cx, |this, _window, cx| {
        this.open(path.clone());
        this.ed.move_to(src.find("first").unwrap() + 5, false);
        this.run_cmd("pagenum", cx);
        this.run_cmd("numpages", cx);
        this.insert_break("column");
        assert_eq!(this.status.to_string(), ui::t!("code_view_not_here"));
        this.save_to_now(path.clone());
    });
    // opened and saved without a change: the file is the same
    assert_eq!(std::fs::read_to_string(&path).unwrap(), src);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A picture put in at the caret of an .adoc stands as a block of its own (the paragraph is
/// split there), is saved as `image::images/…[]` with the file beside it, and is there after opening
#[gpui::test]
fn a_picture_in_an_adoc_is_a_block_of_its_own_and_survives_saving(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    let dir = std::env::temp_dir().join(format!("wr-adocpic-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let pic = dir.join("pic.png");
    std::fs::write(&pic, PNG_1X1).unwrap();
    for ext in ["adoc", "md", "html"] {
        let path = dir.join(format!("a.{ext}"));
        let src = if ext == "adoc" { "= Title\n\nfirst paragraph here.\n\nsecond paragraph here.\n" } else if ext == "html" { "<html><body><p>first paragraph here.</p><p>second paragraph here.</p></body></html>" } else { "# Title\n\nfirst paragraph here.\n\nsecond paragraph here.\n" };
        std::fs::write(&path, src).unwrap();
        let (p2, pic2) = (path.clone(), pic.clone());
        with(&win, &w, cx, |this, _window, _cx| {
            this.open(p2.clone());
            this.ed.move_to(src.find("first").unwrap() + 5, false);
            this.insert_image_sized(&pic2, None, Some((20.0, 10.0)), true);
            assert_ne!(this.status.to_string(), ui::t!("code_view_not_here"), "{ext}: refused");
            this.save_to_now(p2.clone());
        });
        let got = std::fs::read_to_string(&path).unwrap();
        if ext == "adoc" {
            assert!(got.contains("image::images/"), "{got}");
            assert!(got.contains("first") && got.contains("here."), "{got}");
            assert!(dir.join("images").is_dir(), "images folder");
        } else if ext == "md" {
            assert!(got.contains("!["), "{got}");
        } else {
            assert!(got.contains("<img"), "{got}");
        }
        let p3 = path.clone();
        with(&win, &w, cx, |this, _window, _cx| {
            this.open(p3.clone());
            let n = this.doc.paragraphs().filter(|p| !p.images.is_empty() || !p.images_new.is_empty()).count();
            assert_eq!(n, 1, "{ext}: the picture is there after opening");
            let text = this.doc.body_text();
            assert!(text.contains("first") && text.contains("here."), "{text:?}");
        });
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Typing while a shape is selected goes into the shape (Euro-Office); Enter makes a new line of
/// its text, Backspace takes a letter, one Undo takes the typing back, Esc leaves the text and
/// the body is not touched
#[gpui::test]
fn typing_in_a_selected_shape_goes_into_the_shape(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, window, cx| {
        caret_in(this, "one garden gate", 4);
        this.doc.shapes = vec![shape(0, 25.0, 60.0)];
        this.shape_sel = Some(0);
        this.shape_pick = vec![0];
        this.replace_text_in_range(None, "ab", window, cx);
        this.enter(&ui::Enter, window, cx);
        this.replace_text_in_range(None, "cd", window, cx);
        this.backspace(&ui::Backspace, window, cx);
        assert_eq!(this.doc.shapes[0].look.text.as_deref(), Some("ab\nc"));
        assert_eq!(this.doc.body_text(), "one garden gate", "the body was typed in");
        this.cancel_now(cx);
        assert!(this.shape_text.is_none());
        assert_eq!(this.shape_sel, Some(0), "the shape is no longer selected");
        this.undo(&ui::Undo, window, cx);
        assert_eq!(this.doc.shapes[0].look.text, None, "one Undo takes all the typing back");
        // Typing over the selected text, and typing in it again later, are steps of their own
        this.shape_text_begin(0);
        this.replace_text_in_range(None, "first", window, cx);
        this.shape_ed.select_all();
        this.replace_text_in_range(None, "second", window, cx);
        this.cancel_now(cx);
        this.shape_text_begin(0);
        this.replace_text_in_range(None, "!", window, cx);
        let text = this.doc.shapes[0].look.text.clone().unwrap();
        assert!(text.contains("second") && text.contains('!'), "{text}");
        for want in [Some("second"), Some("first"), None] {
            this.undo(&ui::Undo, window, cx);
            assert_eq!(this.doc.shapes[0].look.text.as_deref(), want);
        }
    });
}

/// Text typed into a shape that was just inserted is centred both ways and white, the colour of
/// the default shape style (Euro-Office: `a:fontRef` lt1, `anchor="ctr"`, `w:jc center`)
#[gpui::test]
fn text_in_a_new_shape_is_centred_and_takes_the_colour_of_the_style(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, window, cx| {
        caret_in(this, "one garden gate", 4);
        this.shape_put("rect", "Rectangle", None, false);
        this.replace_text_in_range(None, "hi", window, cx);
        let look = &this.doc.shapes[0].look;
        assert_eq!(look.text.as_deref(), Some("hi"));
        assert!(look.text_fmt.align == book::HAlign::Center && look.text_fmt.anchor == book::TextAnchor::Middle);
        assert_eq!(look.text_fmt.color.as_deref(), Some("FFFFFF"));
        let xml = ooxml::write_document_xml(&paper::doc_with_shapes(&this.doc_for_save(None)));
        assert!(xml.contains(r#"<w:jc w:val="center"/>"#) && xml.contains(r#"<w:color w:val="FFFFFF"/>"#) && xml.contains(r#"anchor="ctr""#), "{xml}");
    });
}

/// A text box of a file (an anchor with `w:txbxContent`, a copy in `mc:Fallback`) is typed in
/// when it is picked and a letter is typed or Enter is pressed: only its text changes in the saved
/// file, the copy follows, and one Undo takes all the typing back
#[gpui::test]
fn typing_in_a_text_box_of_a_file_changes_only_its_text(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, window, cx| {
        caret_in(this, "one garden gate", 4);
        let anchor = concat!(
            r#"<mc:AlternateContent><mc:Choice Requires="wps"><w:drawing><wp:anchor distT="0" relativeHeight="1" behindDoc="0" locked="0" layoutInCell="1" allowOverlap="1"><wp:simplePos x="0" y="0"/>"#,
            r#"<wp:positionH relativeFrom="column"><wp:posOffset>1800000</wp:posOffset></wp:positionH><wp:positionV relativeFrom="paragraph"><wp:posOffset>100000</wp:posOffset></wp:positionV>"#,
            r#"<wp:extent cx="2400000" cy="1500000"/><wp:wrapSquare wrapText="bothSides"/><wp:docPr id="7" name="Text Box 7"/>"#,
            r#"<a:graphic><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><wps:wsp><wps:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="2400000" cy="1500000"/></a:xfrm><a:prstGeom prst="rect"/></wps:spPr>"#,
            r#"<wps:txbx><w:txbxContent><w:p><w:r><w:rPr><w:b/></w:rPr><w:t>BOXONE</w:t></w:r></w:p><w:p><w:r><w:t>BOXTWO</w:t></w:r></w:p></w:txbxContent></wps:txbx><wps:bodyPr/></wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing></mc:Choice>"#,
            r#"<mc:Fallback><w:pict><v:shape><v:textbox><w:txbxContent><w:p><w:r><w:t>BOXONE</w:t></w:r></w:p><w:p><w:r><w:t>BOXTWO</w:t></w:r></w:p></w:txbxContent></v:textbox></v:shape></w:pict></mc:Fallback></mc:AlternateContent>"#
        );
        if let Some(typeset::Block::Para(p)) = this.doc.blocks.first_mut() {
            p.anchors.push(anchor.to_string());
        }
        this.lay();
        assert_eq!(this.doc.drawings().len(), 1);
        this.draw_sel = Some((paper::BoxKind::Anchor, 0));
        let steps = this.undo_stack.len();
        this.replace_text_in_range(None, "!", window, cx);
        this.enter(&ui::Enter, window, cx);
        this.replace_text_in_range(None, "NEW", window, cx);
        assert_eq!(this.doc.body_text(), "one garden gate", "the body was typed in");
        let a = this.doc.drawing_anchors()[0].clone();
        assert_eq!(typeset::text_box_lines(&a).unwrap(), ["BOXONE", "BOXTWO!", "NEW"], "{a}");
        assert_eq!(a.matches("NEW").count(), 2, "the copy for older readers follows: {a}");
        assert!(a.contains("<w:rPr><w:b/></w:rPr><w:t xml:space=\"preserve\">BOXONE</w:t>") || a.contains("<w:rPr><w:b/></w:rPr><w:t>BOXONE</w:t>"), "{a}");
        let xml = ooxml::write_document_xml(&this.doc_for_save(None));
        assert!(xml.contains("NEW") && xml.contains("BOXTWO!"), "{xml}");
        let _ = steps;
        this.cancel_now(cx);
        this.undo(&ui::Undo, window, cx);
        let a = this.doc.drawing_anchors()[0].clone();
        assert!(!a.contains("NEW") && !a.contains("BOXTWO!"), "undo: {a}");
    });
}

/// The Wrapping list of the Layout tab shows and changes how the text goes round a drawing of a
/// file: the choice is written into the anchor (the wrap element and `behindDoc`, 20.4.2.3), the
/// page follows, and one Undo takes it back
#[gpui::test]
fn the_wrapping_list_changes_how_text_goes_round_a_drawing(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, _window, cx| {
        caret_in(this, "one garden gate", 4);
        let anchor = concat!(
            r#"<w:drawing><wp:anchor distT="0" relativeHeight="1" behindDoc="0" locked="0" layoutInCell="1" allowOverlap="1"><wp:simplePos x="0" y="0"/>"#,
            r#"<wp:positionH relativeFrom="column"><wp:posOffset>1800000</wp:posOffset></wp:positionH><wp:positionV relativeFrom="paragraph"><wp:posOffset>100000</wp:posOffset></wp:positionV>"#,
            r#"<wp:extent cx="2400000" cy="1500000"/><wp:wrapSquare wrapText="bothSides"/><wp:docPr id="7" name="Box"/>"#,
            r#"<a:graphic><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><wps:wsp><wps:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="2400000" cy="1500000"/></a:xfrm><a:prstGeom prst="rect"/></wps:spPr>"#,
            r#"<wps:txbx><w:txbxContent><w:p><w:r><w:t>BOX</w:t></w:r></w:p></w:txbxContent></wps:txbx><wps:bodyPr/></wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing>"#
        );
        if let Some(typeset::Block::Para(p)) = this.doc.blocks.first_mut() {
            p.anchors.push(anchor.to_string());
        }
        this.lay();
        assert!(!this.wrap_available(), "nothing is selected");
        this.draw_sel = Some((paper::BoxKind::Anchor, 0));
        assert!(this.wrap_available());
        assert_eq!(this.wrap_now(), Some("square"));
        assert_eq!(this.wrap_items().iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), ["inline", "square", "tight", "through", "topbottom", "infront", "behind"]);
        this.wrap_choose("behind");
        assert_eq!(this.wrap_now(), Some("behind"));
        let a = this.doc.drawing_anchors()[0].clone();
        assert!(a.contains(r#"behindDoc="1""#) && a.contains("<wp:wrapNone/>") && !a.contains("wrapSquare"), "{a}");
        let xml = ooxml::write_document_xml(&this.doc_for_save(None));
        assert!(xml.contains(r#"behindDoc="1""#), "the file has it: {xml}");
        this.cancel_now(cx);
        // (Escape lets the drawing go)
        this.draw_sel = Some((paper::BoxKind::Anchor, 0));
        this.wrap_choose("tight");
        assert_eq!(this.wrap_now(), Some("tight"));
        assert!(this.doc.drawing_anchors()[0].contains("<wp:wrapTight wrapText=\"bothSides\"><wp:wrapPolygon"));
        this.acted = false;
        this.undo(&ui::Undo, _window, cx);
        assert_eq!(this.wrap_now(), Some("behind"), "one Undo takes the last choice back");
    });
}

/// Page shapes of one group move by the same distance and Delete takes them whole, in one Undo step
#[gpui::test]
fn a_picked_group_moves_and_goes_whole(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, window, cx| {
        caret_in(this, "one garden gate", 4);
        let mut sh = vec![shape(0, 25.0, 60.0), shape(0, 80.0, 60.0), shape(0, 25.0, 120.0)];
        sh[0].look.group = 1;
        sh[1].look.group = 1;
        this.doc.shapes = sh;
        this.shape_sel = Some(0);
        this.shape_pick = vec![0, 1];
        this.shape_drag = Some((0, (30.0, 65.0), (25.0, 60.0)));
        this.shape_move(40.0, 75.0);
        assert_eq!((this.doc.shapes[0].x_mm, this.doc.shapes[1].x_mm), (35.0, 90.0), "the mate moves by the same distance");
        assert_eq!(this.doc.shapes[2].x_mm, 25.0, "a shape outside the group stays");
        this.delete(&ui::Delete, window, cx);
        assert_eq!(this.doc.shapes.len(), 1, "Delete takes the whole group");
        assert_eq!(this.doc.shapes[0].y_mm, 120.0);
        this.undo(&ui::Undo, window, cx);
        assert_eq!(this.doc.shapes.len(), 3, "one Undo brings the group back");
    });
}

/// While text is typed in a shape the caret stands in the shape, on the line it is on, and not
/// in the body; a press in the text puts it there; Up, Down, Home and End move by the lines
/// of the shape
#[gpui::test]
fn the_caret_stands_in_the_text_of_the_shape(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, window, cx| {
        caret_in(this, "one garden gate", 4);
        this.doc.shapes = vec![shape(0, 25.0, 60.0)];
        this.shape_sel = Some(0);
        this.shape_pick = vec![0];
        this.replace_text_in_range(None, "first", window, cx);
        this.enter(&ui::Enter, window, cx);
        this.replace_text_in_range(None, "second line", window, cx);
        let (x, y, _) = this.caret_xy();
        let oy = this.page_offsets.first().copied().unwrap_or(0.0);
        assert!(x > 25.0 && x < 65.0 && y > 60.0 + oy && y < 85.0 + oy, "the caret is in the shape: {x} {y}");
        let (x2, y2) = (x, y);
        // Up goes to the first line, Home to its start
        this.up(&ui::Up, window, cx);
        let (_, y1, _) = this.caret_xy();
        assert!(y1 < y2, "Up moved to the line above");
        assert!(this.shape_ed.cursor() <= "first".len());
        this.home(&ui::Home, window, cx);
        assert_eq!(this.shape_ed.cursor(), 0);
        this.end(&ui::End, window, cx);
        assert_eq!(this.shape_ed.cursor(), "first".len(), "End stops at the end of the line, not of the text");
        this.down(&ui::Down, window, cx);
        assert_eq!(this.caret_xy().1, y2);
        // A press at the left edge of the second line puts the caret in front of its first letter
        let g = this.shape_text_geom().unwrap();
        assert!(this.shape_text_point(g.rect[0] + g.lay.lines[1].x_mm + 0.1, g.rect[1] + g.lay.lines[1].base_mm - 1.0, false, true));
        assert_eq!(this.shape_ed.cursor(), "first\n".len());
        // A drag from there to the first line selects the text between
        assert!(this.shape_text_point(g.rect[0] + g.lay.lines[0].x_mm + 3.0, g.rect[1] + g.lay.lines[0].base_mm - 1.0, true, false));
        assert!(this.shape_ed.has_selection());
        assert_eq!(this.doc.body_text(), "one garden gate");
        let _ = x2;
    });
}

/// A press on the empty part of a text box (below the last line, at the right of a short line)
/// puts the caret in the nearest line, at the nearest place across, as Euro-Office does
#[gpui::test]
fn a_press_on_the_empty_part_of_the_shape_puts_the_caret_in_the_nearest_line(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, window, cx| {
        caret_in(this, "one garden gate", 4);
        this.doc.shapes = vec![shape(0, 25.0, 60.0)];
        this.shape_sel = Some(0);
        this.shape_pick = vec![0];
        this.replace_text_in_range(None, "first", window, cx);
        this.enter(&ui::Enter, window, cx);
        this.replace_text_in_range(None, "second line", window, cx);
        let g = this.shape_text_geom().unwrap();
        let [x, y, rw, rh] = g.rect;
        let all = "first\nsecond line".len();
        // below the last line, at the right: the end of the last line
        assert!(this.shape_text_point(x + rw - 0.5, y + rh - 0.5, false, true));
        assert_eq!(this.shape_ed.cursor(), all, "bottom right");
        // below the last line, at the left: the start of the last line
        assert!(this.shape_text_point(x + 0.3, y + rh - 0.5, false, true));
        assert_eq!(this.shape_ed.cursor(), "first\n".len(), "bottom left");
        // at the right of the short first line: the end of that line
        let l0 = &g.lay.lines[0];
        assert!(this.shape_text_point(x + rw - 0.5, y + l0.base_mm - 1.0, false, true));
        assert_eq!(this.shape_ed.cursor(), "first".len(), "right of the first line");
        // the top margin above the first line: the first line
        assert!(this.shape_text_point(x + 0.3, y + 0.2, false, true));
        assert_eq!(this.shape_ed.cursor(), 0, "top left");
    });
}

/// The character and alignment buttons act on the text typed in a shape (its whole text, as a
/// shape has one look), look pressed by it, and leave the body alone; one Undo takes one press back
#[gpui::test]
fn the_home_buttons_act_on_the_text_of_the_shape(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, window, cx| {
        caret_in(this, "one garden gate", 4);
        this.doc.shapes = vec![shape(0, 25.0, 60.0)];
        this.shape_sel = Some(0);
        this.shape_pick = vec![0];
        this.replace_text_in_range(None, "ab", window, cx);
        assert!(!this.look_pressed("bold"));
        this.run_cmd("bold", cx);
        assert!(this.doc.shapes[0].look.text_fmt.bold);
        assert!(this.look_pressed("bold"), "the button looks pressed");
        this.run_cmd("align-center", cx);
        assert_eq!(this.doc.shapes[0].look.text_fmt.align, book::HAlign::Center);
        assert!(this.look_pressed("align-center"));
        this.run_cmd("bold", cx);
        assert!(!this.doc.shapes[0].look.text_fmt.bold, "a second press takes it off");
        this.toggle(|f| f.color = Some("FF0000".into()));
        assert_eq!(this.doc.shapes[0].look.text_fmt.color.as_deref(), Some("FF0000"));
        assert_eq!(this.doc.body_text(), "one garden gate");
        assert!(this.doc.paragraphs().all(|p| p.runs.iter().all(|r| !r.fmt.bold && r.fmt.color.is_none())), "the body kept its looks");
        this.undo(&ui::Undo, window, cx);
        assert_eq!(this.doc.shapes[0].look.text_fmt.color, None);
    });
}

/// A button pressed with letters selected in a shape changes those letters only (they become a run
/// of their own); what is typed after them takes the look of the letter before it; the paragraphs
/// and runs are saved as `w:p` and `w:r` and come back the same
#[gpui::test]
fn the_selected_letters_of_a_shape_take_their_own_look(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, window, cx| {
        caret_in(this, "one garden gate", 4);
        this.doc.shapes = vec![shape(0, 25.0, 60.0)];
        this.shape_sel = Some(0);
        this.shape_pick = vec![0];
        this.replace_text_in_range(None, "abcdef", window, cx);
        this.enter(&ui::Enter, window, cx);
        this.replace_text_in_range(None, "xyz", window, cx);
        // select "cd" and make it bold
        this.shape_ed.move_to(2, false);
        this.shape_ed.move_to(4, true);
        this.run_cmd("bold", cx);
        let look = &this.doc.shapes[0].look;
        let paras = look.rich().expect("runs are kept");
        assert_eq!(paras.len(), 2);
        let bold: Vec<(&str, bool)> = paras[0].runs.iter().map(|r| (r.text.as_str(), book::RunLook::of(&look.text_fmt, r).bold)).collect();
        assert_eq!(bold, vec![("ab", false), ("cd", true), ("ef", false)]);
        assert!(!look.text_fmt.bold, "the look of the whole shape stays");
        // typing inside the bold run is bold
        this.shape_ed.move_to(3, false);
        this.replace_text_in_range(None, "Q", window, cx);
        let look = &this.doc.shapes[0].look;
        assert_eq!(look.text.as_deref(), Some("abcQdef\nxyz"));
        let r = &look.rich().unwrap()[0].runs;
        assert_eq!(r.iter().find(|r| r.text.contains('Q')).map(|r| r.text.as_str()), Some("cQd"));
        // centre the second paragraph only
        this.shape_ed.move_to("abcQdef\nx".len(), false);
        this.shape_ed.move_to("abcQdef\nxy".len(), true);
        this.acted = false;
        this.run_cmd("align-center", cx);
        let look = &this.doc.shapes[0].look;
        assert_eq!(look.rich().unwrap()[0].align, None);
        assert_eq!(look.rich().unwrap()[1].align, Some(book::HAlign::Center));
        // the file keeps them
        let xml = ooxml::shape_anchor_xml(&this.doc.shapes[0], 1);
        assert!(xml.contains("<w:b/>") && xml.contains("cQd"), "{xml}");
        let back = ooxml::foreign_shapes_in(&xml.replace("joshape", "other"), &[], &[]);
        let bl = &back[0].look;
        assert_eq!(bl.text.as_deref(), Some("abcQdef\nxyz"));
        let bp = bl.rich().expect("the runs come back");
        assert_eq!(bp[0].runs.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(), vec!["ab", "cQd", "ef"]);
        assert_eq!(bp[1].align, Some(book::HAlign::Center));
        // one Undo takes the alignment back
        this.acted = false;
        this.undo(&ui::Undo, window, cx);
        assert_eq!(this.doc.shapes[0].look.rich().unwrap()[1].align, None);
    });
}

/// A text box of a file that was read has its content as paragraphs and tables: the caret, the
/// pointer, the character and alignment buttons and their pressed look work on those, a cell of a
/// table in the box can be clicked and typed in, only the touched paragraphs are rewritten in the
/// raw XML (the copy in `mc:Fallback` too), and one Undo takes a button back
#[gpui::test]
fn the_buttons_and_the_pointer_work_in_the_paragraphs_and_cells_of_a_text_box(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, window, cx| {
        caret_in(this, "one garden gate", 4);
        let content = concat!(
            r#"<w:p><w:r><w:rPr><w:b/></w:rPr><w:t>BOXONE</w:t></w:r></w:p><w:p><w:pPr><w:jc w:val="center"/></w:pPr><w:r><w:t>BOXTWO plain</w:t></w:r></w:p>"#,
            r#"<w:tbl><w:tblPr><w:tblW w:w="0" w:type="auto"/></w:tblPr><w:tblGrid><w:gridCol w:w="1500"/><w:gridCol w:w="1500"/></w:tblGrid><w:tr>"#,
            r#"<w:tc><w:tcPr><w:tcW w:w="1500" w:type="dxa"/></w:tcPr><w:p><w:r><w:t>CELLA</w:t></w:r></w:p></w:tc>"#,
            r#"<w:tc><w:tcPr><w:tcW w:w="1500" w:type="dxa"/></w:tcPr><w:p><w:r><w:t>CELLB</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"#
        );
        let anchor = format!(
            concat!(
                r#"<mc:AlternateContent><mc:Choice Requires="wps"><w:drawing><wp:anchor distT="0" relativeHeight="1" behindDoc="0" locked="0" layoutInCell="1" allowOverlap="1"><wp:simplePos x="0" y="0"/>"#,
                r#"<wp:positionH relativeFrom="column"><wp:posOffset>1800000</wp:posOffset></wp:positionH><wp:positionV relativeFrom="paragraph"><wp:posOffset>100000</wp:posOffset></wp:positionV>"#,
                r#"<wp:extent cx="2400000" cy="1500000"/><wp:wrapSquare wrapText="bothSides"/><wp:docPr id="7" name="Text Box 7"/>"#,
                r#"<a:graphic><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><wps:wsp><wps:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="2400000" cy="1500000"/></a:xfrm><a:prstGeom prst="rect"/></wps:spPr>"#,
                r#"<wps:txbx><w:txbxContent>{c}</w:txbxContent></wps:txbx><wps:bodyPr/></wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing></mc:Choice>"#,
                r#"<mc:Fallback><w:pict><v:shape><v:textbox><w:txbxContent>{c}</w:txbxContent></v:textbox></v:shape></w:pict></mc:Fallback></mc:AlternateContent>"#
            ),
            c = content
        );
        if let Some(typeset::Block::Para(p)) = this.doc.blocks.first_mut() {
            p.anchors.push(anchor);
        }
        // read as a file is: the blocks of the box come from the file's reader
        let mut buf = std::io::Cursor::new(Vec::new());
        ooxml::write(&this.doc, &mut buf).expect("docx not written");
        this.doc = ooxml::read(std::io::Cursor::new(buf.into_inner())).expect("docx not read").0;
        this.lay();
        assert!(!this.doc.text_boxes.is_empty(), "the file's reader kept no blocks of the box");
        this.draw_sel = Some((paper::BoxKind::Anchor, 0));
        this.enter(&ui::Enter, window, cx);
        assert!(this.shape_text.is_some() && this.box_text, "the box is not being typed in");
        let g = this.shape_text_geom().expect("no lines for the box");
        // the lines are those of the paragraphs and of the cells, one line for each
        let texts: Vec<String> = g.lay.lines.iter().map(|l| l.text.clone()).collect();
        assert_eq!(texts, ["BOXONE", "BOXTWO plain", "CELLA", "CELLB"], "{texts:?}");
        assert!(g.lay.lines[3].x_mm > g.lay.lines[2].x_mm + 10.0, "the cells are not side by side");
        // a press on a cell puts the caret in it, and typing goes there
        let [rx, ry, _, _] = g.rect;
        let l = &g.lay.lines[3];
        this.shape_text_point(rx + l.x_mm + 0.5, ry + l.base_mm - 1.0, false, true);
        assert_eq!(this.shape_ed.cursor(), this.shape_ed.text().find("CELLB").unwrap(), "{}", this.shape_ed.cursor());
        this.replace_text_in_range(None, "x", window, cx);
        let a = this.doc.drawing_anchors()[0].clone();
        assert_eq!(typeset::text_box_lines(&a).unwrap(), ["BOXONE", "BOXTWO plain", "CELLA", "xCELLB"], "{a}");
        let new_lines: Vec<String> = this.shape_text_geom().unwrap().lay.lines.iter().map(|l| l.text.clone()).collect();
        assert_eq!(new_lines[3], "xCELLB", "the page did not take the typing: {new_lines:?}");
        // the caret in the bold paragraph: bold looks pressed; in the plain one it does not
        this.shape_ed.move_to(3, false);
        assert!(this.look_pressed("bold"), "bold is not pressed in a bold run");
        let at = this.shape_ed.text().find("plain").unwrap();
        this.shape_ed.move_to(at + 2, false);
        assert!(!this.look_pressed("bold"));
        assert!(this.look_pressed("align-center"), "the centred paragraph does not show centred");
        assert!(this.toggled("align-center"), "the ribbon button does not show centred");
        assert_eq!(this.rp_para().map(|p| p.align), Some(Align::Center), "the paragraph panel and the rulers show another paragraph");
        // bold on the selected word "plain" only
        this.shape_ed.move_to(at, false);
        this.shape_ed.move_to(at + 5, true);
        let steps = this.undo_stack.len();
        this.fmt_apply(&|r| r.fmt.bold = true);
        let a = this.doc.drawing_anchors()[0].clone();
        assert!(a.contains(r#"<w:rPr><w:b/><w:bCs/></w:rPr><w:t xml:space="preserve">plain</w:t>"#), "{a}");
        assert!(a.contains(r#"<w:t xml:space="preserve">BOXTWO </w:t>"#), "{a}");
        assert_eq!(a.matches("<w:bCs/>").count(), 2, "the copy for older readers does not follow: {a}");
        assert_eq!(this.undo_stack.len(), steps + 1, "a button is one step of Undo");
        // right alignment on the paragraph of the caret
        this.shape_set_align(Align::Right);
        let a = this.doc.drawing_anchors()[0].clone();
        assert!(a.contains(r#"<w:jc w:val="right"/>"#) && !a.contains(r#"w:val="center""#), "{a}");
        // the save holds the same, and nothing else of the box changed
        let xml = ooxml::write_document_xml(&this.doc_for_save(None));
        assert!(xml.contains("xCELLB") && xml.contains(r#"<w:tbl>"#) && xml.contains(r#"w:w="1500""#), "{xml}");
        this.cancel_now(cx);
        this.undo(&ui::Undo, window, cx);
        this.undo(&ui::Undo, window, cx);
        let a = this.doc.drawing_anchors()[0].clone();
        assert!(!a.contains(r#"w:val="right""#) && !a.contains("<w:bCs/>") && a.contains(r#"w:val="center""#), "undo: {a}");
    });
}

/// Text from an input method into a shape: the marked text stands in the shape (not in the body),
/// the candidate window is put at the caret of the shape, a commit takes the text in and a cancel
/// takes the marked text away. The input method itself cannot be driven here, so this calls the
/// entry points the window calls for the body (`replace_and_mark_text_in_range`,
/// `replace_text_in_range`, `bounds_for_range`)
#[gpui::test]
fn input_method_text_goes_into_the_shape_at_its_caret(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, window, cx| {
        caret_in(this, "one garden gate", 4);
        this.doc.shapes = vec![shape(0, 25.0, 60.0)];
        this.shape_sel = Some(0);
        this.shape_pick = vec![0];
        let pane = Bounds::new(gpui::point(px(0.0), px(0.0)), size(px(900.0), px(900.0)));
        let body_at = this.ime_rect(pane);
        // the first unfinished letters start the text of the shape
        this.replace_and_mark_text_in_range(None, "にほ", Some(2..2), window, cx);
        assert!(this.shape_text.is_some(), "the shape did not take the keys");
        assert_eq!(this.shape_ed.text(), "にほ");
        assert_eq!(this.shape_ed.marked_range(), Some(0..6));
        assert_eq!(this.doc.body_text(), "one garden gate", "the body took the marked text");
        assert!(this.ed.marked_range().is_none());
        // the marked text is underlined on the page, in the shape
        assert!(!this.shape_marked_rects().is_empty());
        // the candidate window stands at the caret of the shape, not of the body
        let g = this.shape_text_geom().unwrap();
        let at = this.ime_rect(pane);
        assert_ne!(at, body_at);
        let page_x = at.origin.x;
        let (cx_mm, _cy_mm, _) = this.shape_caret_xy().unwrap();
        assert!(cx_mm >= g.rect[0] && cx_mm <= g.rect[0] + g.rect[2], "caret {cx_mm} outside the shape {:?}", g.rect);
        assert!(page_x > px(0.0));
        let asked = this.bounds_for_range(0..1, pane, window, cx).unwrap();
        assert_eq!(asked, at);
        // the conversion changes the marked text, then it is committed
        this.replace_and_mark_text_in_range(None, "日本", Some(2..2), window, cx);
        assert_eq!(this.shape_ed.text(), "日本");
        this.replace_text_in_range(None, "日本", window, cx);
        assert!(this.shape_ed.marked_range().is_none());
        assert_eq!(this.doc.shapes[0].look.text.as_deref(), Some("日本"));
        // a second conversion that is cancelled leaves what was committed
        this.replace_and_mark_text_in_range(None, "ご", Some(1..1), window, cx);
        assert_eq!(this.shape_ed.text(), "日本ご");
        this.replace_and_mark_text_in_range(None, "", None, window, cx);
        this.unmark_text(window, cx);
        assert_eq!(this.doc.shapes[0].look.text.as_deref(), Some("日本"), "{:?}", this.shape_ed.text());
        assert_eq!(this.doc.body_text(), "one garden gate");
    });
}

/// The same for a text box of a docx: the marked text is in the paragraph of the caret of the
/// box and the copy for older readers follows only the committed text
#[gpui::test]
fn input_method_text_goes_into_a_text_box_and_copy_cut_paste_work_in_it(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, window, cx| {
        caret_in(this, "one garden gate", 4);
        let content = concat!(
            r#"<w:p><w:r><w:rPr><w:b/></w:rPr><w:t>BOXONE</w:t></w:r></w:p>"#,
            r#"<w:p><w:pPr><w:jc w:val="center"/></w:pPr><w:r><w:t>BOXTWO</w:t></w:r></w:p>"#
        );
        let anchor = format!(
            concat!(
                r#"<mc:AlternateContent><mc:Choice Requires="wps"><w:drawing><wp:anchor distT="0" relativeHeight="1" behindDoc="0" locked="0" layoutInCell="1" allowOverlap="1"><wp:simplePos x="0" y="0"/>"#,
                r#"<wp:positionH relativeFrom="column"><wp:posOffset>1800000</wp:posOffset></wp:positionH><wp:positionV relativeFrom="paragraph"><wp:posOffset>100000</wp:posOffset></wp:positionV>"#,
                r#"<wp:extent cx="2400000" cy="1500000"/><wp:wrapSquare wrapText="bothSides"/><wp:docPr id="7" name="Text Box 7"/>"#,
                r#"<a:graphic><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><wps:wsp><wps:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="2400000" cy="1500000"/></a:xfrm><a:prstGeom prst="rect"/></wps:spPr>"#,
                r#"<wps:txbx><w:txbxContent>{c}</w:txbxContent></wps:txbx><wps:bodyPr/></wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing></mc:Choice>"#,
                r#"<mc:Fallback><w:pict><v:shape><v:textbox><w:txbxContent>{c}</w:txbxContent></v:textbox></v:shape></w:pict></mc:Fallback></mc:AlternateContent>"#
            ),
            c = content
        );
        if let Some(typeset::Block::Para(p)) = this.doc.blocks.first_mut() {
            p.anchors.push(anchor);
        }
        let mut buf = std::io::Cursor::new(Vec::new());
        ooxml::write(&this.doc, &mut buf).expect("docx not written");
        this.doc = ooxml::read(std::io::Cursor::new(buf.into_inner())).expect("docx not read").0;
        this.lay();
        this.draw_sel = Some((paper::BoxKind::Anchor, 0));
        this.enter(&ui::Enter, window, cx);
        assert!(this.shape_text.is_some() && this.box_text);
        let pane = Bounds::new(gpui::point(px(0.0), px(0.0)), size(px(900.0), px(900.0)));
        let body_at = this.ime_rect(pane);
        // caret at the end of BOXTWO; marked text there
        this.replace_and_mark_text_in_range(None, "にほ", Some(2..2), window, cx);
        assert_eq!(this.shape_ed.text(), "BOXONE\nBOXTWOにほ");
        assert!(this.shape_ed.marked_range().is_some() && this.ed.marked_range().is_none());
        assert_ne!(this.ime_rect(pane), body_at, "the candidate window stays at the body caret");
        let g = this.shape_text_geom().unwrap();
        let (x_mm, y_mm, _) = this.shape_caret_xy().unwrap();
        assert!(x_mm >= g.rect[0] && x_mm <= g.rect[0] + g.rect[2] && y_mm >= g.rect[1] && y_mm <= g.rect[1] + g.rect[3], "caret outside the box");
        this.replace_text_in_range(None, "日本", window, cx);
        let a = this.doc.drawing_anchors()[0].clone();
        assert_eq!(typeset::text_box_lines(&a).unwrap(), ["BOXONE", "BOXTWO日本"], "{a}");
        // the first paragraph of both copies is as it was
        for c in typeset::text_box_contents(&a) {
            assert!(c.starts_with(r#"<w:p><w:r><w:rPr><w:b/></w:rPr><w:t>BOXONE</w:t></w:r></w:p>"#), "{c}");
        }
        // cancel: marked text goes away with Esc-like unmark of an empty string
        this.replace_and_mark_text_in_range(None, "ご", Some(1..1), window, cx);
        this.replace_and_mark_text_in_range(None, "", None, window, cx);
        this.unmark_text(window, cx);
        assert_eq!(typeset::text_box_lines(&this.doc.drawing_anchors()[0]).unwrap(), ["BOXONE", "BOXTWO日本"]);
        // copy and cut inside the box, then paste in the box: the text moves, one step of Undo each
        let two = this.shape_ed.text().find("BOXTWO").unwrap();
        this.shape_ed.move_to(two, false);
        this.shape_ed.move_to(two + 6, true);
        this.copy_now(cx);
        this.shape_ed.move_to(this.shape_ed.text().len(), false);
        this.paste_now(cx);
        assert_eq!(typeset::text_box_lines(&this.doc.drawing_anchors()[0]).unwrap(), ["BOXONE", "BOXTWO日本BOXTWO"]);
        assert_eq!(this.doc.body_text(), "one garden gate", "a paste into the box reached the body");
        let n = this.shape_ed.text().find("BOXONE").unwrap();
        this.shape_ed.move_to(n, false);
        this.shape_ed.move_to(n + 6, true);
        this.cut_now(cx);
        assert_eq!(typeset::text_box_lines(&this.doc.drawing_anchors()[0]).unwrap(), ["", "BOXTWO日本BOXTWO"]);
        assert_eq!(this.doc.body_text(), "one garden gate");
        // a body copy pasted into the box goes to the box only
        this.cancel_now(cx);
        this.ed.move_to(4, false);
        this.ed.move_to(10, true);
        this.copy_now(cx);
        this.draw_sel = Some((paper::BoxKind::Anchor, 0));
        this.enter(&ui::Enter, window, cx);
        this.shape_ed.move_to(0, false);
        this.paste_now(cx);
        assert!(typeset::text_box_lines(&this.doc.drawing_anchors()[0]).unwrap()[0].starts_with("garden"), "{:?}", typeset::text_box_lines(&this.doc.drawing_anchors()[0]));
        assert_eq!(this.doc.body_text(), "one garden gate");
    });
}

/// The items of a list copied in one document and pasted into another make a list of their own
/// there: they do not go on from the list of that document that has the same number (`w:numId`),
/// and the saved docx has their definition. In their own document they stay in their list
#[gpui::test]
fn a_list_pasted_from_another_document_is_a_list_of_its_own(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, _, cx| {
        let file = |src: &str| {
            let mut d = typeset::adoc::parse(src).unwrap();
            for p in d.paragraphs_mut().filter(|p| p.list == ListKind::Number && src.contains("three")) {
                p.list_text = Some("(%1)".into());
            }
            let mut buf = std::io::Cursor::new(Vec::new());
            ooxml::write(&d, &mut buf).expect("docx not written");
            buf.into_inner()
        };
        let open = |this: &mut Writer, b: &[u8]| {
            this.native = false;
            this.view_only = false;
            this.set_doc(ooxml::read(std::io::Cursor::new(b.to_vec())).expect("docx not read").0);
            this.lay();
        };
        let marks = |d: &Document| {
            let (sheet, _, _) = paper::doc_to_sheet(d, None).expect("not laid out");
            sheet.lines.iter().map(|l| l.text()).filter(|t| !t.is_empty()).collect::<Vec<_>>()
        };
        let (from, to) = (file(". three\n. four\n. five\n"), file(". one\n. two\n\nend\n"));
        open(this, &from);
        // in the same document the items stay in the list
        this.ed.move_to(0, false);
        this.ed.move_to("three\nfour\n".len(), true);
        this.copy_now(cx);
        let own = this.doc.paragraphs().next().unwrap().list_id;
        assert!(own.is_some());
        this.ed.move_to(0, false);
        this.paste_now(cx);
        assert!(this.doc.paragraphs().take(5).all(|p| p.list_id == own), "another list in its own document");

        open(this, &to);
        // the same number means another list here
        let here = this.doc.paragraphs().next().unwrap().list_id;
        let end = this.doc.body_text().find("end").unwrap();
        this.ed.move_to(end, false);
        this.paste_now(cx);
        let got: Vec<_> = this.doc.paragraphs().map(|p| p.list_id).collect();
        assert_eq!((got[0], got[1]), (here, here));
        let new = got.iter().skip(2).flatten().next().copied().expect("the items lost their list");
        assert!(Some(new) != here && got.iter().skip(2).flatten().all(|n| *n == new), "{got:?}");
        let page = marks(&this.doc);
        assert!(page.iter().any(|l| l.starts_with("(1)")) && page.iter().any(|l| l.starts_with("(2)")), "{page:?}");
        // saved over the file it was read from, and read again
        let mut out = std::io::Cursor::new(Vec::new());
        ooxml::write_with(&this.doc, Some(std::io::Cursor::new(to.clone())), &mut out).expect("docx not written");
        let back = ooxml::read(std::io::Cursor::new(out.into_inner())).expect("docx not read").0;
        assert_eq!(marks(&back), page);
    });
}

/// A text box that stands in the line (`wp:inline`) is typed in as one that floats: letters,
/// a press on its text, bold, search and replace. Its place in the text stays, and the body does
/// not get the letters
#[gpui::test]
fn a_text_box_in_the_line_is_typed_in(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, window, cx| {
        let boxed = |id: usize, t: &str| {
            let c = format!(r#"<w:p><w:r><w:t>{t}</w:t></w:r></w:p>"#);
            format!(
                concat!(
                    r#"<mc:AlternateContent><mc:Choice Requires="wps"><w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0">"#,
                    r#"<wp:extent cx="1800000" cy="720000"/><wp:docPr id="{id}" name="Text Box {id}"/>"#,
                    r#"<a:graphic><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><wps:wsp><wps:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="1800000" cy="720000"/></a:xfrm><a:prstGeom prst="rect"/></wps:spPr>"#,
                    r#"<wps:txbx><w:txbxContent>{c}</w:txbxContent></wps:txbx><wps:bodyPr/></wps:wsp></a:graphicData></a:graphic></wp:inline></w:drawing></mc:Choice>"#,
                    r#"<mc:Fallback><w:pict><v:shape><v:textbox><w:txbxContent>{c}</w:txbxContent></v:textbox></v:shape></w:pict></mc:Fallback></mc:AlternateContent>"#
                ),
                id = id,
                c = c
            )
        };
        // a paragraph "ab[BOXONE]cd[BOXTWO]ef" as a file has it
        let run = |t: &str| format!("<w:r><w:t>{t}</w:t></w:r>");
        let body = format!("{}<w:r>{}</w:r>{}<w:r>{}</w:r>{}", run("ab"), boxed(7, "BOXONE"), run("cd"), boxed(8, "BOXTWO"), run("ef"));
        let doc = ooxml::parse_document_xml(&format!("<w:document><w:body><w:p>{body}</w:p></w:body></w:document>")).0;
        let mut buf = std::io::Cursor::new(Vec::new());
        ooxml::write(&doc, &mut buf).expect("docx not written");
        caret_in(this, "x", 0);
        this.set_doc(ooxml::read(std::io::Cursor::new(buf.into_inner())).expect("docx not read").0);
        this.lay();
        let lines = |this: &Writer| -> Vec<Vec<String>> {
            (0..2).map(|i| typeset::text_box_lines(&this.doc.inline_shape_xml(i).unwrap()).unwrap()).collect()
        };
        let offs = |this: &Writer| -> Vec<usize> { this.doc.inline_drawings().iter().map(|d| d.off).collect() };
        assert_eq!((lines(this), offs(this)), (vec![vec!["BOXONE".to_string()], vec!["BOXTWO".to_string()]], vec![2, 4]));

        // picked, then letters
        this.draw_sel = Some((paper::BoxKind::Inline, 1));
        this.replace_text_in_range(None, "!", window, cx);
        assert_eq!(lines(this), [["BOXONE"], ["BOXTWO!"]]);
        assert_eq!(this.doc.body_text(), "abcdef", "the letters went into the body");
        let g = this.shape_text_geom().expect("no place of the text");
        let b = this.box_of((paper::BoxKind::Inline, 1)).cloned().unwrap();
        assert_eq!(g.rect, this.drawing_rect(&b));
        assert!(this.shape_run().is_some(), "the page has no lines for the text");

        // a press on the text of the other one goes on there, and a second press stays in it
        for t in ["1", "2"] {
            let b = this.box_of((paper::BoxKind::Inline, 0)).cloned().unwrap();
            let [x, y, bw, bh] = this.drawing_rect(&b);
            let pb = this.page_box();
            this.click_at(pb.px_x(x - this.left_at(y) + bw * 0.8), pb.px_y(y + bh / 2.0), false);
            assert!(this.typing_in_box(paper::BoxKind::Inline, 0), "the press did not go into the text: {:?}", this.draw_sel);
            this.shape_ed.move_to(this.shape_ed.text().len(), false);
            this.replace_text_in_range(None, t, window, cx);
        }
        assert_eq!(lines(this), [["BOXONE12"], ["BOXTWO!"]]);

        // bold for a part of it
        this.shape_ed.move_to(0, false);
        this.shape_ed.move_to(3, true);
        this.shape_fmt_apply(&|r| r.fmt.bold = true);
        assert!(this.shape_run().unwrap().fmt.bold);
        let xml = this.doc.inline_shape_xml(0).unwrap();
        assert!(xml.contains("<w:b/>") && xml.contains("BOX</w:t>"), "{xml}");

        // search and replace find it, in the order of the text
        this.cancel_now(cx);
        this.find_ed = Editor::new("BOX");
        let hits = this.find_hits();
        assert_eq!(hits.len(), 2);
        this.find_show(&hits[1]);
        assert!(this.typing_in_box(paper::BoxKind::Inline, 1) && this.shape_ed.selection() == (0..3));
        this.repl_ed = Editor::new("Crate");
        this.replace_all();
        assert_eq!(lines(this), [["CrateONE12"], ["CrateTWO!"]]);

        // saved: the place, the text and both copies of it
        assert_eq!((this.doc.body_text(), offs(this)), ("abcdef".to_string(), vec![2, 4]));
        let mut buf = std::io::Cursor::new(Vec::new());
        ooxml::write(&this.doc, &mut buf).expect("docx not written");
        this.doc = ooxml::read(std::io::Cursor::new(buf.into_inner())).expect("docx not read").0;
        assert_eq!((lines(this), offs(this)), (vec![vec!["CrateONE12".to_string()], vec!["CrateTWO!".to_string()]], vec![2, 4]));
        for a in this.doc.paragraphs().flat_map(|p| p.anchors.iter()) {
            let c = typeset::text_box_contents(a);
            assert!(c.len() == 2 && c[0] == c[1], "the copy for older readers differs: {a}");
        }
    });
}

/// A body with a text box of a docx in its first paragraph (two paragraphs, the first bold); the
/// caret is in the text box
fn with_text_box(this: &mut Writer, body: &str, window: &mut gpui::Window, cx: &mut gpui::Context<Writer>) {
    caret_in(this, body, 0);
    let content = concat!(
        r#"<w:p><w:r><w:rPr><w:b/></w:rPr><w:t>BOXONE</w:t></w:r></w:p>"#,
        r#"<w:p><w:pPr><w:jc w:val="center"/></w:pPr><w:r><w:t>BOXTWO</w:t></w:r></w:p>"#
    );
    let anchor = format!(
        concat!(
            r#"<mc:AlternateContent><mc:Choice Requires="wps"><w:drawing><wp:anchor distT="0" relativeHeight="1" behindDoc="0" locked="0" layoutInCell="1" allowOverlap="1"><wp:simplePos x="0" y="0"/>"#,
            r#"<wp:positionH relativeFrom="column"><wp:posOffset>1800000</wp:posOffset></wp:positionH><wp:positionV relativeFrom="paragraph"><wp:posOffset>100000</wp:posOffset></wp:positionV>"#,
            r#"<wp:extent cx="2400000" cy="1500000"/><wp:wrapSquare wrapText="bothSides"/><wp:docPr id="7" name="Text Box 7"/>"#,
            r#"<a:graphic><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><wps:wsp><wps:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="2400000" cy="1500000"/></a:xfrm><a:prstGeom prst="rect"/></wps:spPr>"#,
            r#"<wps:txbx><w:txbxContent>{c}</w:txbxContent></wps:txbx><wps:bodyPr/></wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing></mc:Choice>"#,
            r#"<mc:Fallback><w:pict><v:shape><v:textbox><w:txbxContent>{c}</w:txbxContent></v:textbox></v:shape></w:pict></mc:Fallback></mc:AlternateContent>"#
        ),
        c = content
    );
    if let Some(typeset::Block::Para(p)) = this.doc.blocks.first_mut() {
        p.anchors.push(anchor);
    }
    let mut buf = std::io::Cursor::new(Vec::new());
    ooxml::write(&this.doc, &mut buf).expect("docx not written");
    this.doc = ooxml::read(std::io::Cursor::new(buf.into_inner())).expect("docx not read").0;
    this.lay();
    this.draw_sel = Some((paper::BoxKind::Anchor, 0));
    this.enter(&ui::Enter, window, cx);
    assert!(this.shape_text.is_some() && this.box_text);
}

/// Copy, cut and paste carry what the letters and paragraphs look like between the body and a text
/// box of a docx (bold, colour, size, font, alignment, lists), in one step of Undo, as Euro-Office
/// does; text that did not come from the program stays plain
#[gpui::test]
fn copy_and_paste_carry_the_looks_between_the_body_and_a_text_box(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, window, cx| {
        with_text_box(this, "one garden gate\nlist item", window, cx);
        this.cancel_now(cx);
        // the body: "garden" is bold, red, 18 pt Georgia; the second paragraph is a centred list item
        this.ed.move_to(4, false);
        this.ed.move_to(10, true);
        this.fmt_apply(&|r| {
            r.fmt.bold = true;
            r.fmt.color = Some("C00000".into());
            r.size_pt = Some(18.0);
            r.font = Some("Georgia".into());
        });
        this.ed.move_to(18, false);
        this.run_cmd("markers", cx);
        this.run_cmd("align-center", cx);
        let body_before = this.doc.body_text();
        // copy "garden gate\nlist item" and paste it at the end of the text box
        this.ed.move_to(4, false);
        this.ed.move_to(body_before.len(), true);
        this.copy_now(cx);
        this.draw_sel = Some((paper::BoxKind::Anchor, 0));
        this.enter(&ui::Enter, window, cx);
        let before = this.doc.drawing_anchors()[0].clone();
        let end = this.shape_ed.text().len();
        this.shape_ed.move_to(end, false);
        this.paste_now(cx);
        let a = this.doc.drawing_anchors()[0].clone();
        assert_eq!(typeset::text_box_lines(&a).unwrap(), ["BOXONE", "BOXTWOgarden gate", "list item"], "{a}");
        for c in typeset::text_box_contents(&a) {
            let garden = c.find("garden").expect("garden");
            let run = &c[c[..garden].rfind("<w:r>").unwrap()..garden];
            assert!(run.contains("<w:b/>"), "bold: {run}");
            assert!(run.contains(r#"<w:color w:val="C00000"/>"#), "colour: {run}");
            assert!(run.contains(r#"<w:sz w:val="36"/>"#), "size: {run}");
            assert!(run.contains(r#"w:ascii="Georgia""#), "font: {run}");
            let item = c.rfind("<w:p>").unwrap();
            let para = &c[item..];
            assert!(para.contains(r#"<w:jc w:val="center"/>"#), "alignment: {para}");
            assert!(para.contains("<w:numPr>"), "list: {para}");
            // BOXTWO keeps its own paragraph look and the letters it had
            assert!(c.contains("BOXTWO</w:t>") && !c.contains("BOXTWOgarden"), "{c}");
        }
        assert_eq!(this.doc.body_text(), body_before, "a paste into the box reached the body");
        // one step of Undo takes all of it away
        this.undo_step();
        assert_eq!(this.doc.drawing_anchors()[0], before);
        // text that was not copied in the program stays plain
        this.draw_sel = Some((paper::BoxKind::Anchor, 0));
        this.enter(&ui::Enter, window, cx);
        cx.write_to_clipboard(gpui::ClipboardItem::new_string("plain".to_string()));
        let end = this.shape_ed.text().len();
        this.shape_ed.move_to(end, false);
        this.paste_now(cx);
        let a = this.doc.drawing_anchors()[0].clone();
        assert_eq!(typeset::text_box_lines(&a).unwrap(), ["BOXONE", "BOXTWOplain"]);
        assert!(!a.contains("C00000") && !a.contains("<w:numPr>"), "{a}");
    });
}

/// The other way: bold letters of the text box come into the body bold, and the centred paragraph
/// keeps its alignment
#[gpui::test]
fn copy_from_a_text_box_into_the_body_keeps_the_looks(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, window, cx| {
        with_text_box(this, "one garden gate", window, cx);
        // BOXONE (bold) and BOXTWO (centred): copy all
        this.shape_ed.select_all();
        this.copy_now(cx);
        this.cancel_now(cx);
        this.ed.move_to(0, false);
        this.paste_now(cx);
        assert_eq!(this.doc.body_text(), "BOXONE\nBOXTWOone garden gate");
        assert!(this.doc.run_at_pos(2).unwrap().fmt.bold, "bold");
        assert!(!this.doc.run_at_pos(8).unwrap().fmt.bold);
        // the first paragraph ended with a line break inside the copy, so it keeps its own look; the
        // last one was copied up to its end and is the one that was pasted into
        this.undo_step();
        assert_eq!(this.doc.body_text(), "one garden gate");
        // cut in the box: the text goes with its looks into the clipboard piece
        this.draw_sel = Some((paper::BoxKind::Anchor, 0));
        this.enter(&ui::Enter, window, cx);
        this.shape_ed.move_to(0, false);
        this.shape_ed.move_to(6, true);
        this.cut_now(cx);
        this.cancel_now(cx);
        this.ed.move_to(0, false);
        this.paste_now(cx);
        assert!(this.doc.run_at_pos(2).unwrap().fmt.bold, "cut text keeps bold");
    });
}

/// The same for a shape of the shape gallery: the letters of a shape and of the body carry their
/// looks both ways, and a copy inside a shape keeps them
#[gpui::test]
fn copy_and_paste_carry_the_looks_between_the_body_and_a_shape(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, _, cx| {
        caret_in(this, "one garden gate", 4);
        this.ed.move_to(4, false);
        this.ed.move_to(10, true);
        this.fmt_apply(&|r| {
            r.fmt.bold = true;
            r.fmt.color = Some("C00000".into());
            r.size_pt = Some(18.0);
        });
        this.copy_now(cx);
        this.doc.shapes = vec![shape(0, 25.0, 60.0)];
        this.shape_sel = Some(0);
        this.shape_pick = vec![0];
        assert!(this.shape_text_begin(0));
        this.paste_now(cx);
        let sp = &this.doc.shapes[0].look;
        let paras = sp.paras_or_plain();
        assert_eq!(paras[0].runs[0].text, "garden");
        assert_eq!(paras[0].runs[0].bold, Some(true));
        assert_eq!(paras[0].runs[0].color.as_deref(), Some("C00000"));
        assert_eq!(paras[0].runs[0].size_pt, Some(18.0));
        // copy inside the shape, paste again at its end: the looks come along
        this.shape_ed.select_all();
        this.copy_now(cx);
        let end = this.shape_ed.text().len();
        this.shape_ed.move_to(end, false);
        this.paste_now(cx);
        let paras = this.doc.shapes[0].look.paras_or_plain();
        let all: String = paras[0].runs.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(all, "gardengarden");
        assert!(paras[0].runs.iter().all(|r| r.bold == Some(true) && r.size_pt == Some(18.0)), "{:?}", paras[0].runs);
        // and from the shape into the body
        this.shape_ed.select_all();
        this.copy_now(cx);
        this.shape_text = None;
        this.ed.move_to(0, false);
        this.paste_now(cx);
        assert!(this.doc.body_text().starts_with("gardengarden"), "{}", this.doc.body_text());
        let r = this.doc.run_at_pos(2).unwrap();
        assert!(r.fmt.bold && r.size_pt == Some(18.0) && r.fmt.color.as_deref() == Some("C00000"));
    });
}

/// Superscript and subscript (`w:vertAlign`, ECMA-376 17.3.2.42) go with a copy between the body and a
/// text box, and back
#[gpui::test]
fn copy_carries_superscript_and_subscript_between_the_body_and_a_text_box(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, window, cx| {
        with_text_box(this, "x2 H2O end", window, cx);
        this.cancel_now(cx);
        // the body: "2" of "x2" is superscript, the "2" of "H2O" is subscript
        this.ed.move_to(1, false);
        this.ed.move_to(2, true);
        this.fmt_apply(&|r| r.fmt.superscript = true);
        this.ed.move_to(4, false);
        this.ed.move_to(5, true);
        this.fmt_apply(&|r| r.fmt.subscript = true);
        // copy "x2 H2O" into the end of the text box
        this.ed.move_to(0, false);
        this.ed.move_to(6, true);
        this.copy_now(cx);
        this.draw_sel = Some((paper::BoxKind::Anchor, 0));
        this.enter(&ui::Enter, window, cx);
        let end = this.shape_ed.text().len();
        this.shape_ed.move_to(end, false);
        this.paste_now(cx);
        let a = this.doc.drawing_anchors()[0].clone();
        assert_eq!(typeset::text_box_lines(&a).unwrap()[1], "BOXTWOx2 H2O", "{a}");
        for c in typeset::text_box_contents(&a) {
            let two = c.find(">2<").expect("the 2 of x2");
            let run = &c[c[..two].rfind("<w:r>").unwrap()..two];
            assert!(run.contains(r#"<w:vertAlign w:val="superscript"/>"#), "{run}");
            let two = c.rfind(">2<").expect("the 2 of H2O");
            let run = &c[c[..two].rfind("<w:r>").unwrap()..two];
            assert!(run.contains(r#"<w:vertAlign w:val="subscript"/>"#), "{run}");
            assert_eq!(c.matches("vertAlign").count(), 2, "only the two digits move: {c}");
        }
        // and from the box into the body
        this.shape_ed.select_all();
        this.copy_now(cx);
        this.cancel_now(cx);
        this.ed.move_to(this.doc.body_text().len(), false);
        this.paste_now(cx);
        let body = this.doc.body_text();
        let at = body.rfind("BOXTWOx2").expect("pasted") + "BOXTWOx".len();
        assert!(this.doc.run_at_pos(at + 1).unwrap().fmt.superscript, "superscript came back");
        assert!(!this.doc.run_at_pos(at - 1).unwrap().fmt.superscript);
        let h = body.rfind("H2O").unwrap() + 2;
        assert!(this.doc.run_at_pos(h).unwrap().fmt.subscript, "subscript came back");
    });
}

/// A numbered paragraph and a bulleted one go into a text box and come back as list paragraphs
#[gpui::test]
fn list_paragraphs_go_into_a_text_box_and_come_back(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, window, cx| {
        with_text_box(this, "plain\nfirst\nsecond", window, cx);
        this.cancel_now(cx);
        // "first" numbered, "second" bulleted
        this.ed.move_to(8, false);
        this.run_cmd("numbering", cx);
        this.ed.move_to(this.doc.body_text().len(), false);
        this.run_cmd("markers", cx);
        let (n_kind, b_kind) = {
            let ps: Vec<_> = this.doc.paragraphs().collect();
            (ps[1].list, ps[2].list)
        };
        assert_eq!((n_kind, b_kind), (typeset::ListKind::Number, typeset::ListKind::Bullet));
        let body = this.doc.body_text();
        this.ed.move_to(body.find("first").unwrap(), false);
        this.ed.move_to(body.len(), true);
        this.copy_now(cx);
        this.draw_sel = Some((paper::BoxKind::Anchor, 0));
        this.enter(&ui::Enter, window, cx);
        let end = this.shape_ed.text().len();
        this.shape_ed.move_to(end, false);
        // a new paragraph of the box first, so that both list paragraphs start in a paragraph of their own
        this.shape_ed.insert("\n");
        let end = this.shape_ed.text().len();
        this.shape_ed.move_to(end, false);
        this.paste_now(cx);
        let a = this.doc.drawing_anchors()[0].clone();
        let lines = typeset::text_box_lines(&a).unwrap();
        assert_eq!(&lines[lines.len() - 2..], ["first", "second"], "{a}");
        for c in typeset::text_box_contents(&a) {
            let paras: Vec<&str> = c.split("<w:p>").skip(1).collect();
            let n = paras.len();
            let (num, bul) = (paras[n - 2], paras[n - 1]);
            assert!(num.contains("<w:numPr>") && bul.contains("<w:numPr>"), "{c}");
            let id = |p: &str| p[p.find("<w:numId w:val=\"").unwrap() + 16..].split('"').next().unwrap().to_string();
            assert_ne!(id(num), id(bul), "a numbered and a bulleted list have different lists: {c}");
        }
        // back into the body
        this.shape_ed.select_all();
        this.copy_now(cx);
        this.cancel_now(cx);
        this.ed.move_to(this.doc.body_text().len(), false);
        this.enter(&ui::Enter, window, cx);
        this.paste_now(cx);
        let ps: Vec<_> = this.doc.paragraphs().collect();
        let n = ps.len();
        assert_eq!((ps[n - 2].list, ps[n - 1].list), (typeset::ListKind::Number, typeset::ListKind::Bullet));
    });
}

/// Three clicks select the paragraph (Euro-Office, Paragraph.js), in the body and in a text box
#[gpui::test]
fn three_clicks_select_the_paragraph_in_the_body_and_in_a_text_box(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, window, cx| {
        with_text_box(this, "alpha beta\ngamma", window, cx);
        // in the box (two paragraphs): the caret in BOXTWO
        let at = this.shape_ed.text().find("TWO").unwrap();
        this.shape_ed.move_to(at, false);
        this.select_paragraph();
        let sel = this.shape_ed.selection();
        assert_eq!(&this.shape_ed.text()[sel], "BOXTWO");
        this.cancel_now(cx);
        // in the body
        this.ed.move_to(3, false);
        this.select_paragraph();
        let sel = this.ed.selection();
        assert_eq!(&this.ed.text()[sel], "alpha beta");
    });
}

/// Text copied in one document brings the styles that the other does not have, and takes the
/// style of the other when that has one of the same name (Euro-Office, `tryAddStyle`). A line break
/// in a paragraph stays one
#[gpui::test]
fn text_pasted_into_another_document_keeps_its_styles_and_line_breaks(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, _, cx| {
        let style = |id: &str, name: &str, base: Option<&str>, color: &str| typeset::StyleInfo {
            id: id.into(), name: name.into(), kind: "paragraph".into(), based_on: base.map(Into::into),
            look: typeset::StyleLook { color: Some(color.into()), ..Default::default() },
            ..Default::default()
        };
        let doc = |text: &str, styles: Vec<typeset::StyleInfo>, ids: &[&str]| {
            let mut d = Document::plain(text);
            d.styles = styles;
            for (p, id) in d.paragraphs_mut().zip(ids) {
                p.style_id = Some(id.to_string());
            }
            d
        };
        let from = doc("title\nitem\nend", vec![style("S1", "Common", None, "FF0000"), style("S2", "Special", Some("S3"), "00FF00"), style("S3", "Base", None, "0000FF")], &["S1", "S2"]);
        let to = doc("here\n", vec![style("C", "common", None, "111111"), style("S2", "Another", None, "222222")], &["C"]);
        this.native = false;
        this.set_doc(from);
        this.lay();
        this.doc.insert_line_break("title\nit".len());
        this.retarget_fresh(Target::Body);
        this.ed.move_to(0, false);
        this.ed.move_to("title\nit\nem\n".len(), true);
        this.copy_now(cx);
        this.set_doc(to);
        this.lay();
        let end = this.doc.body_text().len();
        this.ed.move_to(end, false);
        this.paste_now(cx);
        let got: Vec<(String, Option<String>)> = this.doc.paragraphs().map(|p| (p.runs.iter().map(|r| r.text.as_str()).collect(), p.style_id.clone())).collect();
        assert_eq!(got[1], ("title".into(), Some("C".into())));
        let id = got[2].1.clone().expect("no style");
        assert_eq!(got[2].0, "it\nem");
        assert!(id != "S2", "the style of the other document with the same id");
        let s = this.doc.styles_new.iter().find(|s| s.id == id).expect("the style did not come along");
        assert_eq!((s.name.as_str(), s.look.color.as_deref()), ("Special", Some("00FF00")));
        let base = s.based_on.clone().expect("not based on anything");
        assert!(this.doc.styles_new.iter().any(|s| s.id == base && s.name == "Base"));
    });
}

/// The mark of a footnote in pasted text has a note of its own with the same text, in this
/// document and in another; a mark that was cut and pasted keeps its note; a header takes none
#[gpui::test]
fn the_notes_of_pasted_text_come_along(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, _, cx| {
        let notes = |d: &Document| {
            let mut v = Vec::new();
            typeset::each_paragraph(&d.blocks, &mut |p| v.extend(p.runs.iter().filter_map(|r| r.fmt.footnote.clone())));
            v.iter().map(|f| d.footnotes.iter().find(|n| n.id == f.id && n.endnote == f.endnote).map(|n| typeset::paras_text(&n.paragraphs)).unwrap_or("(none)".into())).collect::<Vec<_>>()
        };
        let ids = |d: &Document| {
            let mut v = Vec::new();
            typeset::each_paragraph(&d.blocks, &mut |p| v.extend(p.runs.iter().filter_map(|r| r.fmt.footnote.clone()).map(|f| f.id)));
            v
        };
        fresh(this, "one NOTE two\nend");
        let mark = this.doc.make_footnote(4..8, false).expect("no footnote");
        this.retarget_fresh(Target::Body);
        assert_eq!((this.doc.body_text().as_str(), notes(&this.doc)), ("one  two\nend", vec!["NOTE".to_string()]));
        // copied and pasted here: a second note
        this.ed.move_to(2, false);
        this.ed.move_to(7, true);
        this.copy_now(cx);
        let end = this.doc.body_text().len();
        this.ed.move_to(end, false);
        this.paste_now(cx);
        assert_eq!(notes(&this.doc), ["NOTE", "NOTE"]);
        let now = ids(&this.doc);
        assert!(now[0] == mark.id && now[1] != now[0], "{now:?}");
        // into a document that has a note with the same number
        let from = this.doc.clone();
        fresh(this, "xx OTHER yy");
        this.doc.make_footnote(3..8, false).expect("no footnote");
        this.retarget_fresh(Target::Body);
        this.ed.move_to(0, false);
        this.paste_now(cx);
        assert_eq!(notes(&this.doc), ["NOTE", "OTHER"]);
        // saved and read again
        let mut buf = std::io::Cursor::new(Vec::new());
        ooxml::write(&this.doc, &mut buf).expect("docx not written");
        buf.set_position(0);
        let back = ooxml::read(buf).expect("docx not read").0;
        assert_eq!(notes(&back), ["NOTE", "OTHER"]);
        // cut and pasted in its own document: the note it had
        this.set_doc(from);
        this.lay();
        this.ed.move_to(2, false);
        this.ed.move_to(7, true);
        this.cut_now(cx);
        assert_eq!(notes(&this.doc), ["NOTE"]);
        this.ed.move_to(0, false);
        this.paste_now(cx);
        assert_eq!(notes(&this.doc), ["NOTE", "NOTE"]);
        assert_eq!(ids(&this.doc)[0], mark.id);
    });
}

/// A paragraph copied in a vertical cell is horizontal in the body, and one that is pasted into a
/// vertical cell is vertical there: the direction is the cell's (ECMA-376 17.4.72)
#[gpui::test]
fn the_direction_of_the_text_is_that_of_the_cell_pasted_into(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, _, cx| {
        let sect = r#"<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w="3000"/><w:gridCol w:w="3000"/></w:tblGrid><w:tr><w:trPr><w:trHeight w:val="2000" w:hRule="exact"/></w:trPr><w:tc><w:tcPr><w:textDirection w:val="tbRlV"/></w:tcPr><w:p><w:r><w:t>たて</w:t></w:r></w:p></w:tc><w:tc><w:tcPr/><w:p><w:r><w:t>よこ</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"#;
        let d = {
            let mut buf = std::io::Cursor::new(Vec::new());
            let mut z = zip::ZipWriter::new(&mut buf);
            let o: zip::write::FileOptions<'_, ()> = Default::default();
            for (n, x) in [
                ("[Content_Types].xml", r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/></Types>"#.to_string()),
                ("word/document.xml", format!(r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{sect}<w:p><w:r><w:t>end</w:t></w:r></w:p></w:body></w:document>"#)),
            ] {
                std::io::Write::write_all({ z.start_file(n, o).unwrap(); &mut z }, x.as_bytes()).unwrap();
            }
            z.finish().unwrap();
            buf.set_position(0);
            ooxml::read(buf).expect("docx not read").0
        };
        this.native = false;
        this.view_only = false;
        this.set_doc(d);
        this.lay();
        let lines = |d: &Document| paper::doc_to_sheet(d, None).unwrap().0.lines.iter().map(|l| l.text()).filter(|t| !t.is_empty()).collect::<Vec<_>>();
        assert_eq!(lines(&this.doc), ["た", "て", "よこ", "end"]);
        let copy = |this: &mut Writer, col: usize, cx: &mut gpui::Context<Writer>| {
            this.switch_target(Target::Cell { table: 0, row: 0, col });
            let end = this.ed.text().len();
            this.ed.move_to(0, false);
            this.ed.move_to(end, true);
            this.copy_now(cx);
        };
        // the horizontal words over the vertical ones
        copy(this, 1, cx);
        this.switch_target(Target::Cell { table: 0, row: 0, col: 0 });
        let end = this.ed.text().len();
        this.ed.move_to(0, false);
        this.ed.move_to(end, true);
        this.paste_now(cx);
        assert_eq!(lines(&this.doc), ["よ", "こ", "よこ", "end"]);
        // the vertical ones into the body
        copy(this, 0, cx);
        this.switch_target(Target::Body);
        this.ed.move_to(0, false);
        this.paste_now(cx);
        assert_eq!(lines(&this.doc), ["よ", "こ", "よこ", "よこend"]);
    });
}

/// On the pages after the first a press picks a shape and a drawing of the file where the page
/// draws them, and a drag puts them where the pointer is (the places were counted from the pages
/// of the layout, which stand closer together than the sheets on the screen)
#[gpui::test]
fn a_press_picks_a_shape_on_the_second_page(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, window, cx| {
        let text = (0..110).map(|i| format!("line {i}")).collect::<Vec<_>>().join("\n");
        caret_in(this, &text, 0);
        let anchor = concat!(
            r#"<w:drawing><wp:anchor distT="0" relativeHeight="1" behindDoc="0" locked="0" layoutInCell="1" allowOverlap="1"><wp:simplePos x="0" y="0"/>"#,
            r#"<wp:positionH relativeFrom="page"><wp:posOffset>3600000</wp:posOffset></wp:positionH><wp:positionV relativeFrom="page"><wp:posOffset>5400000</wp:posOffset></wp:positionV>"#,
            r#"<wp:extent cx="1440000" cy="720000"/><wp:wrapNone/><wp:docPr id="7" name="Shape 7"/><a:graphic><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape">"#,
            r#"<wps:wsp><wps:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="1440000" cy="720000"/></a:xfrm><a:prstGeom prst="rect"/></wps:spPr><wps:bodyPr/></wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing>"#
        );
        this.lay();
        assert!(this.page_tops.len() >= 3);
        // The drawing of the file stands on a paragraph of page 2, 100 mm and 150 mm from its corner
        let on2 = this.page.lines.iter().find(|l| l.y_mm > this.page_tops[1] + 40.0).unwrap().byte0;
        let k = text[..on2].matches('\n').count();
        if let Some(typeset::Block::Para(p)) = this.doc.blocks.get_mut(k) {
            p.anchors.push(anchor.to_string());
        }
        this.doc.shapes = vec![shape(1, 100.0, 60.0), shape(2, 100.0, 60.0)];
        this.lay();
        let press = |this: &mut Writer, page: usize, x: f32, y: f32| {
            this.scroll_mm = this.page_tops[page];
            let pb = this.page_box();
            this.click_at_ctrl(pb.left + x * pb.pxmm, pb.top + (this.page_tops[page] + y) * pb.pxmm, false, false);
        };
        for (page, i) in [(1, 0), (2, 1)] {
            press(this, page, 120.0, 70.0);
            assert_eq!(this.shape_sel, Some(i), "the shape of page {page}");
            assert!(this.shape_text_begin(i));
            this.replace_text_in_range(None, "typed", window, cx);
            assert_eq!(this.doc.shapes[i].look.text.as_deref(), Some("typed"));
            press(this, page, 40.0, 100.0);
            assert_eq!((this.shape_sel, this.shape_text), (None, None), "a press beside it leaves it");
        }
        press(this, 1, 120.0, 160.0);
        assert_eq!(this.draw_sel, Some((paper::BoxKind::Anchor, 0)), "the drawing of the file");
        let b = this.box_of((paper::BoxKind::Anchor, 0)).cloned().unwrap();
        let r = this.drawing_rect(&b);
        assert!((r[1] - (this.page_tops[1] + 150.0)).abs() < 0.1, "{r:?}");
        // Dragged from page 2 to page 3
        press(this, 1, 120.0, 70.0);
        let (from, to) = (this.page_tops[1] + 70.0, this.page_tops[2] + 170.0);
        let left = this.left_at(from);
        this.shape_move(120.0 - left, to);
        let sp = &this.doc.shapes[0];
        assert!(sp.page == 2 && (sp.y_mm - 160.0).abs() < 0.1 && (sp.x_mm - 100.0).abs() < 0.1, "{} {} {}", sp.page, sp.x_mm, sp.y_mm);
        // A shape put at the caret stands on the caret's page
        this.shape_drag = None;
        let at = this.page.lines.iter().find(|l| l.y_mm > this.page_tops[1] + 40.0).unwrap().byte0;
        this.ed.move_to(at, false);
        this.shape_put("rect", "Rectangle", None, false);
        let sp = this.doc.shapes.last().unwrap();
        let (_, y, _) = this.caret_xy();
        assert!(sp.page == 1 && (this.page_tops[1] + sp.y_mm - y - 6.0).abs() < 1.0, "{} {} {y}", sp.page, sp.y_mm);
    });
}

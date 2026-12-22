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
                    let a = Ten { cell: Some((0, 1, 1)), byte: 0 };
                    let b = Ten { cell: Some((0, 1, 2)), byte: 2 };
                    this.hirosa = Some((a, b));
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
        assert!(raw.contains("<w:cols w:space=\"500\" w:num=\"2\"/>"), "{raw}");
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

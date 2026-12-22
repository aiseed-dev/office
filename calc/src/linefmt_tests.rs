//! A look given to whole columns or rows is kept for the line (column and row styles), not
//! as a cell for every row or column.

use crate::*;

fn p(a1: &str) -> Pos {
    Pos::parse(a1).unwrap()
}

fn go(this: &mut Calc, a1: &str) {
    this.cursor = p(a1);
    this.anchor = None;
    this.sel_box = None;
    this.sync_input();
}

fn red(f: &mut book::CellFormat) {
    f.fill = Some("FF0000".into());
}

#[gpui::test]
fn colouring_a_whole_column_keeps_one_column_style_and_undoes_in_one_step(cx: &mut gpui::TestAppContext) {
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    c.update(cx, |this, _cx| {
        this.select_cols(0, 0);
        this.fmt(red);
        let sh = &this.book.sheets[0];
        assert_eq!(sh.cells.len(), 0, "a cell was made for a row");
        assert_eq!(sh.col_fmt.get(&0).and_then(|f| f.fill.clone()).as_deref(), Some("FF0000"));
        // Every row of the column shows it, down to the end of the sheet
        for a1 in ["A1", "A500", "A10000"] {
            assert_eq!(this.shown_cell(p(a1)).and_then(|c| c.fmt.fill.clone()).as_deref(), Some("FF0000"), "{a1}");
        }
        assert!(this.shown_cell(p("B1")).is_none());
        // One undo gives the plain column back, one redo the colour
        this.undo_sheet();
        assert!(this.book.sheets[0].col_fmt.is_empty());
        assert!(this.shown_cell(p("A500")).is_none());
        this.redo_sheet();
        assert_eq!(this.book.sheets[0].col_fmt.len(), 1);
        // The same button once more takes it off
        this.select_cols(0, 0);
        this.fmt(|f| f.fill = None);
        assert!(this.book.sheets[0].col_fmt.is_empty());
    });
}

#[gpui::test]
fn a_new_cell_takes_the_look_of_its_row_else_its_column(cx: &mut gpui::TestAppContext) {
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    c.update(cx, |this, _cx| {
        this.select_cols(0, 0);
        this.fmt(red);
        this.select_rows(2, 2);
        this.fmt(|f| f.bold = true);
        // A3 is where the row (bold) and the column (red) meet: the row was formatted after the
        // column, so the cell has both
        let a3 = this.shown_cell(p("A3")).unwrap().fmt.clone();
        assert!(a3.bold && a3.fill.is_some(), "{a3:?}");
        // A typed value takes the column's look in a row without one, the row's in the row
        go(this, "A5");
        this.input = Editor::new("five");
        assert!(this.commit());
        assert_eq!(this.sheet().get(p("A5")).unwrap().fmt.fill.as_deref(), Some("FF0000"));
        go(this, "A3");
        this.input = Editor::new("three");
        assert!(this.commit());
        let f = &this.sheet().get(p("A3")).unwrap().fmt;
        assert!(f.bold && f.fill.is_some());
        // Colouring the column again, now that the row has a look: the crossing cell is made
        // and changes with the column, the cells that are there change too
        this.select_cols(0, 0);
        this.fmt(|f| f.fill = Some("00FF00".into()));
        assert_eq!(this.sheet().get(p("A5")).unwrap().fmt.fill.as_deref(), Some("00FF00"));
        assert_eq!(this.shown_cell(p("A3")).unwrap().fmt.fill.as_deref(), Some("00FF00"));
        assert!(this.shown_cell(p("A3")).unwrap().fmt.bold);
        assert_eq!(this.shown_cell(p("A9")).unwrap().fmt.fill.as_deref(), Some("00FF00"));
    });
}

#[gpui::test]
fn inserting_and_deleting_rows_and_columns_moves_the_looks_of_the_lines(cx: &mut gpui::TestAppContext) {
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    c.update(cx, |this, _cx| {
        this.select_cols(1, 1);
        this.fmt(red);
        this.select_rows(3, 3);
        this.fmt(|f| f.bold = true);
        let sh = &mut this.book.sheets[0];
        sh.insert_col(0);
        sh.insert_row(0);
        assert!(sh.col_fmt.contains_key(&2) && !sh.col_fmt.contains_key(&1));
        assert!(sh.row_fmt.contains_key(&4) && !sh.row_fmt.contains_key(&3));
        sh.remove_col(0);
        sh.remove_row(0);
        assert!(sh.col_fmt.contains_key(&1) && sh.row_fmt.contains_key(&3));
        // The line itself deleted: its look goes
        sh.remove_col(1);
        sh.remove_row(3);
        assert!(sh.col_fmt.is_empty() && sh.row_fmt.is_empty());
    });
}

#[gpui::test]
fn a_look_on_whole_rows_keeps_the_look_of_a_coloured_column_at_the_crossing(cx: &mut gpui::TestAppContext) {
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    c.update(cx, |this, _cx| {
        // Column first, then the rows (two at once)
        this.select_cols(6, 6);
        this.fmt(red);
        this.select_rows(16, 17);
        this.fmt(|f| f.bold = true);
        for a1 in ["G17", "G18"] {
            let f = this.shown_cell(p(a1)).unwrap().fmt.clone();
            assert!(f.bold && f.fill.as_deref() == Some("FF0000"), "{a1}: {f:?}");
        }
        // Typed text there has both
        go(this, "G17");
        this.input = Editor::new("t");
        assert!(this.commit());
        let f = &this.sheet().get(p("G17")).unwrap().fmt;
        assert!(f.bold && f.fill.is_some());
        // The rest of the row is bold only
        assert!(this.shown_cell(p("H17")).unwrap().fmt.fill.is_none());
        // One undo takes the rows' look back and leaves the column's
        this.select_rows(16, 17);
        this.fmt(|f| f.italic = true);
        this.undo_sheet();
        assert!(!this.shown_cell(p("G17")).unwrap().fmt.italic);
        assert!(this.shown_cell(p("G17")).unwrap().fmt.bold);
        // The number format (another button) takes the same way
        this.select_rows(20, 20);
        this.fmt(|f| f.number_format = Some("0.00".into()));
        let f = this.shown_cell(p("G21")).unwrap().fmt.clone();
        assert!(f.fill.is_some() && f.number_format.as_deref() == Some("0.00"), "{f:?}");
        // Row first, then the column: the row's look stays at the crossing
        this.select_rows(30, 30);
        this.fmt(|f| f.italic = true);
        this.select_cols(8, 8);
        this.fmt(red);
        let f = this.shown_cell(p("I31")).unwrap().fmt.clone();
        assert!(f.italic && f.fill.is_some(), "{f:?}");
    });
}

/// Insert and Delete in the menu of the headings take every selected line, not the first one only
#[gpui::test]
fn the_heading_menu_takes_every_selected_line(cx: &mut gpui::TestAppContext) {
    let (c, cx) = cx.add_window_view(|_, cx| Calc::new(None, cx));
    let col_a = |this: &Calc| -> Vec<String> {
        (0..8).map(|r| this.book.sheets[0].get(book::Pos::new(r, 0)).map(|c| c.value.display()).unwrap_or_default()).collect()
    };
    c.update_in(cx, |this, window, cx| {
        for r in 0..6u32 {
            this.book.sheets[0].set(book::Pos::new(r, 0), book::Cell::input(&((r + 1) * 10).to_string()));
        }
        this.select_rows(2, 4);
        this.menu_action("delrow", window, cx);
        assert_eq!(col_a(this), ["10", "20", "60", "", "", "", "", ""]);
        this.undo_sheet();
        assert_eq!(col_a(this), ["10", "20", "30", "40", "50", "60", "", ""]);
        this.select_rows(1, 2);
        this.menu_action("insrow", window, cx);
        assert_eq!(col_a(this), ["10", "", "", "20", "30", "40", "50", "60"]);
        // The two new rows are selected
        assert_eq!(this.sel_rect().0.row..=this.sel_rect().1.row, 1..=2);
        this.undo_sheet();
        this.select_cols(0, 1);
        this.menu_action("inscol", window, cx);
        assert_eq!(this.book.sheets[0].get(p("C1")).map(|c| c.value.display()).as_deref(), Some("10"));
        this.menu_action("delcol", window, cx);
        assert_eq!(col_a(this), ["10", "20", "30", "40", "50", "60", "", ""]);
    });
}

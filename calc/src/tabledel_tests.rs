//! Several tables on one sheet each keep their own filter, and the tables and their filters
//! follow deleted rows, columns and cells (as Euro-Office does).

use crate::*;

fn filled(this: &mut Calc, at: (u32, u32), rows: &[&[&str]]) {
    for (r, row) in rows.iter().enumerate() {
        for (c, v) in row.iter().enumerate() {
            this.book.sheets[0].set(Pos::new(at.0 + r as u32, at.1 + c as u32), book::Cell::input(v));
        }
    }
}

fn p(a1: &str) -> Pos {
    Pos::parse(a1).unwrap()
}

/// Two tables side by side: Tbl1 at A1:B4 and Tbl2 at D1:E4, both with filter buttons
fn two_tables(this: &mut Calc) {
    filled(this, (0, 0), &[&["Name", "Qty"], &["a", "1"], &["b", "2"], &["a", "3"]]);
    filled(this, (0, 3), &[&["Kind", "Cost"], &["x", "10"], &["y", "20"], &["x", "30"]]);
    this.create_table(p("A1"), p("B4"), "TableStyleMedium2", true);
    this.create_table(p("D1"), p("E4"), "TableStyleMedium2", true);
}

#[gpui::test]
fn a_second_table_keeps_the_filter_buttons_and_criteria_of_the_first(cx: &mut gpui::TestAppContext) {
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    c.update(cx, |this, _| {
        filled(this, (0, 0), &[&["Name", "Qty"], &["a", "1"], &["b", "2"], &["a", "3"]]);
        this.create_table(p("A1"), p("B4"), "TableStyleMedium2", true);
        assert!(this.focus_filter_at(p("A1")));
        this.filter_toggle_value(0, "b");
        assert_eq!(this.sheet().filter_hidden.iter().copied().collect::<Vec<_>>(), vec![2]);
        filled(this, (0, 3), &[&["Kind", "Cost"], &["x", "10"], &["y", "20"], &["x", "30"]]);
        this.create_table(p("D1"), p("E4"), "TableStyleMedium2", true);
        assert_eq!(this.filters().count(), 2, "the buttons of the first table are kept");
        assert!(this.filters().any(|f| f.range.0 == p("A1") && f.hide.contains_key(&0)), "and its criteria");
        assert!(this.focus_filter_at(p("D2")));
        this.filter_toggle_value(3, "x");
        // Rows that either filter hides are hidden (SUBTOTAL skips them all)
        assert_eq!(this.sheet().filter_hidden.iter().copied().collect::<Vec<_>>(), vec![1, 2, 3]);
        // The model has both
        assert_eq!(this.book.sheets[0].table_filters.len(), 2);
        assert!(this.book.sheets[0].table_filters.values().all(|f| !f.cols.is_empty()));
        // Clear acts on the filter that holds the cursor
        this.cursor = p("A2");
        this.filter_clear_col(0);
        this.focus_filter_at(p("A2"));
        this.filter_clear_col(0);
        assert!(this.filters().any(|f| f.range.0 == p("D1") && !f.hide.is_empty()));
        assert!(this.filters().all(|f| f.range.0 != p("A1") || f.hide.is_empty()));
        // Save and read back
        let mut buf = std::io::Cursor::new(Vec::new());
        sheet::xlsx::write(&this.book, &mut buf).unwrap();
        buf.set_position(0);
        let (back, _) = sheet::xlsx::read(buf).unwrap();
        assert_eq!(back.sheets[0].tables.len(), 2);
        assert!(back.sheets[0].tables.iter().all(|t| t.filter));
        let f2 = back.sheets[0].table_filters.get(&back.sheets[0].tables[1].name).expect("filter of the second table");
        assert_eq!(f2.cols.len(), 1);
    });
}

#[gpui::test]
fn a_deleted_column_takes_its_filter_and_a_deleted_heading_row_is_refused(cx: &mut gpui::TestAppContext) {
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    c.update(cx, |this, _| {
        two_tables(this);
        this.focus_filter_at(p("D2"));
        this.filter_toggle_value(3, "y");
        let f = format!("SUM({}[Cost])", this.book.sheets[0].tables[1].name);
        this.book.sheets[0].set(p("G6"), book::Cell { formula: Some(f), value: book::Value::Empty, fmt: Default::default() });
        // Column D (Kind) goes: the table is one column smaller and moves, the filter on Kind goes
        this.cursor = p("D1");
        this.anchor = None;
        this.whole_lines(false, false);
        let t = &this.book.sheets[0].tables[1];
        assert_eq!((t.a, t.b), (p("D1"), p("D4")));
        assert_eq!(this.filters().count(), 2);
        assert!(this.filters().all(|f| f.hide.is_empty()), "the filter of the deleted column is gone");
        assert!(this.sheet().filter_hidden.is_empty());
        // The heading row of a table cannot go without the table
        let before = this.undo_stack.len();
        this.cursor = p("A1");
        this.anchor = None;
        this.whole_lines(false, true);
        assert_eq!(this.undo_stack.len(), before, "nothing was done");
        assert_eq!(this.book.sheets[0].tables[0].a, p("A1"));
        assert_eq!(this.status, ui::t!("table_part_cannot_move"));
        // The whole tables go with their rows; one Undo brings them back
        this.cursor = p("A1");
        this.anchor = Some(p("A4"));
        this.whole_lines(false, true);
        assert!(this.book.sheets[0].tables.is_empty());
        assert_eq!(this.filters().count(), 0);
        assert_eq!(this.book.sheets[0].get(p("F2")).and_then(|c| c.formula.clone()).as_deref(), Some("SUM(#REF!)"));
        this.undo_now();
        assert_eq!(this.book.sheets[0].tables.len(), 2);
        assert_eq!(this.filters().count(), 2);
    });
}

#[gpui::test]
fn cells_deleted_with_a_shift_move_the_table_below_with_its_filter(cx: &mut gpui::TestAppContext) {
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    c.update(cx, |this, _| {
        filled(this, (2, 0), &[&["Name", "Qty"], &["a", "1"], &["b", "2"]]);
        this.create_table(p("A3"), p("B5"), "TableStyleMedium2", true);
        this.cursor = p("A1");
        this.anchor = Some(p("B2"));
        this.shift_cells("delcell-up");
        let t = &this.book.sheets[0].tables[0];
        assert_eq!((t.a, t.b), (p("A1"), p("B3")));
        assert_eq!(this.filters().next().unwrap().range, (p("A1"), p("B3")));
        // Part of the table: refused
        this.cursor = p("A2");
        this.anchor = Some(p("A2"));
        this.shift_cells("delcell-up");
        assert_eq!(this.status, ui::t!("table_part_cannot_move"));
        assert_eq!(this.book.sheets[0].tables[0].b, p("B3"));
    });
}

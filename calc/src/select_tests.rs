//! The active cell of a selection (Euro-Office): the first cell of a drag, of Shift+arrow and of
//! a whole column or row selection. Enter and Tab move it inside the selection.

use crate::form::{Form, FormData};
use crate::*;

fn p(a1: &str) -> Pos {
    Pos::parse(a1).unwrap()
}

#[gpui::test]
fn a_drag_keeps_the_first_cell_active(cx: &mut gpui::TestAppContext) {
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    c.update(cx, |this, _cx| {
        for (a1, t) in [("A1", "one"), ("B2", "two")] {
            this.book.sheets[0].set(p(a1), book::Cell::input(t));
        }
        this.sync_input();
        let x = |this: &Calc, col: u32| this.head_w() + this.col_x(col) + this.col_px(col) / 2.0;
        let y = |this: &Calc, row: u32| this.head_h() + (0..row).map(|r| this.row_px(r)).sum::<f32>() + this.row_px(row) / 2.0;
        let (x0, y0, x1, y1) = (x(this, 0), y(this, 0), x(this, 1), y(this, 1));
        this.mouse_down_at(x0, y0, false, false, 1);
        this.mouse_drag_at(x1, y1);
        this.mouse_up();
        assert_eq!(this.sel_rect(), (p("A1"), p("B2")));
        assert_eq!(this.active_cell(), p("A1"));
        assert_eq!(this.cursor, p("A1"), "the name box, the formula bar and the format buttons read the cursor");
        assert_eq!(this.input.text(), "one");
    });
}

#[gpui::test]
fn shift_arrows_keep_the_first_cell_active_and_move_the_far_end(cx: &mut gpui::TestAppContext) {
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    c.update(cx, |this, _cx| {
        this.cursor = p("C3");
        this.extend(1, 0);
        this.extend(0, 1);
        assert_eq!(this.sel_rect(), (p("C3"), p("D4")));
        assert_eq!(this.active_cell(), p("C3"));
        this.extend(-1, 0);
        this.extend(-1, 0);
        // The far end passed the first cell: the rectangle follows it
        assert_eq!(this.sel_rect(), (p("C2"), p("D3")));
        assert_eq!(this.active_cell(), p("C3"));
    });
}

#[gpui::test]
fn enter_and_tab_walk_through_the_selection_and_keep_it(cx: &mut gpui::TestAppContext) {
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    c.update(cx, |this, _cx| {
        this.cursor = p("B2");
        this.extend(1, 1); // B2:C3, active B2
        this.select_step(true, false); // Enter
        assert_eq!(this.active_cell(), p("B3"));
        assert_eq!(this.sel_rect(), (p("B2"), p("C3")));
        this.select_step(true, false);
        assert_eq!(this.active_cell(), p("C2"), "after the end of a column the next column starts");
        this.select_step(true, false);
        this.select_step(true, false);
        assert_eq!(this.active_cell(), p("B2"), "after the last cell it wraps to the first");
        this.select_step(true, true); // Tab
        assert_eq!(this.active_cell(), p("C2"));
        this.select_step(true, true);
        assert_eq!(this.active_cell(), p("B3"));
        this.select_step(false, true); // Shift+Tab
        assert_eq!(this.active_cell(), p("C2"));
        assert_eq!(this.sel_rect(), (p("B2"), p("C3")));
        // Typing goes to the active cell
        this.input = Editor::new("x");
        assert!(this.commit());
        assert_eq!(this.sheet().get(p("C2")).unwrap().value.display(), "x");
    });
}

#[gpui::test]
fn typing_into_a_whole_column_goes_to_its_first_row_and_keeps_the_selection(cx: &mut gpui::TestAppContext) {
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    c.update(cx, |this, _cx| {
        this.select_cols(2, 2);
        this.edit_at_origin();
        assert_eq!(this.cursor, p("C1"));
        assert_eq!(this.sel_rect(), (Pos::new(0, 2), Pos::new(crate::util::LAST_ROW, 2)));
    });
}

fn fill(this: &mut Calc, rows: &[&[&str]], at: Pos) {
    for (r, row) in rows.iter().enumerate() {
        for (c, t) in row.iter().enumerate() {
            this.book.sheets[0].set(Pos::new(at.row + r as u32, at.col + c as u32), book::Cell::input(t));
        }
    }
}

#[gpui::test]
fn remove_duplicates_uses_the_selected_range_or_the_table_around_one_cell(cx: &mut gpui::TestAppContext) {
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    c.update(cx, |this, _cx| {
        // Something far away from the table, in column G
        fill(this, &[&["far"]], p("G1"));
        // A table of 3 columns at A17:C20 with a heading
        fill(this, &[&["Name", "Qty", "Note"], &["x", "1", "n"], &["y", "2", "n"], &["x", "1", "n"]], p("A17"));
        this.cursor = p("A17");
        this.anchor = Some(p("C20"));
        this.sync_input();
        this.open_dedup_dlg();
        let Some(Form { data: FormData::Dedup(d), .. }) = this.form.as_ref() else { panic!("no dialog") };
        let names: Vec<&str> = d.cols.iter().map(|c| c.1.as_str()).collect();
        assert_eq!(names, ["Name", "Qty", "Note"], "the columns of the selection, with the heading row as names");
        assert!(d.header, "'Qty' is text and '1' a number: the first row is a heading");
        assert_eq!(d.cols.iter().map(|c| c.0).collect::<Vec<_>>(), [0, 1, 2]);
        // One cell: the connected table
        this.form = None;
        this.anchor = None;
        this.cursor = p("B18");
        this.sync_input();
        this.open_dedup_dlg();
        let Some(Form { data: FormData::Dedup(d), .. }) = this.form.as_ref() else { panic!("no dialog") };
        assert_eq!(d.cols.len(), 3);
        assert_eq!(d.range, (p("A17"), p("C20")));
    });
}

#[gpui::test]
fn bold_on_a_part_of_the_text_makes_runs_not_marks(cx: &mut gpui::TestAppContext) {
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    c.update(cx, |this, cx| {
        this.path = Some("book.xlsx".into());
        this.cursor = p("A1");
        this.sync_input();
        this.input = Editor::new("abcdef");
        this.input.move_to(4, false);
        this.input.move_to(6, true);
        this.run_cmd("bold", cx);
        // Still being edited, with the text as typed and no marks in it
        assert_eq!(this.input.text(), "abcdef");
        // Underline and the colour work on the same part
        this.run_cmd("underline", cx);
        assert!(this.commit());
        let cell = this.sheet().get(p("A1")).unwrap();
        assert_eq!(cell.value.display(), "abcdef");
        assert!(!cell.fmt.bold && !cell.fmt.underline, "the cell itself is not formatted");
        let runs = this.sheet().rich_runs.get(&p("A1")).expect("runs of the cell");
        assert_eq!(runs.len(), 2);
        assert_eq!((runs[0].text.as_str(), runs[0].bold), ("abcd", None));
        assert_eq!((runs[1].text.as_str(), runs[1].bold, runs[1].underline), ("ef", Some(true), Some(true)));
        // One undo step takes the runs away
        this.undo_now();
        assert!(this.sheet().rich_runs.get(&p("A1")).is_none());
    });
}

#[gpui::test]
fn superscript_and_subscript_work_on_the_cell_and_on_selected_letters(cx: &mut gpui::TestAppContext) {
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    c.update(cx, |this, cx| {
        this.path = Some("book.xlsx".into());
        this.sheet_mut().set(p("B2"), book::Cell::input("x"));
        this.cursor = p("B2");
        this.sync_input();
        // The main part of the button applies the last choice (Subscript first); the list has both
        this.run_cmd("subscript-now", cx);
        let f = this.sheet().get(p("B2")).unwrap().fmt.clone();
        assert!(f.subscript && !f.superscript);
        this.run_cmd("subscript", cx);
        assert_eq!(this.pick_kind, "vert-pick");
        assert_eq!(this.pick_checked, ["sub"], "the one in effect is checked");
        this.apply_pick("super", cx);
        let f = this.sheet().get(p("B2")).unwrap().fmt.clone();
        assert!(f.superscript && !f.subscript, "the two never go together");
        // The main part now applies Superscript, and pressing it again takes it off
        this.run_cmd("subscript-now", cx);
        let f = this.sheet().get(p("B2")).unwrap().fmt.clone();
        assert!(!f.superscript && !f.subscript);
        // Letters of the text being edited get runs, not the cell
        this.cursor = p("A1");
        this.sync_input();
        this.input = Editor::new("m2 H2O");
        this.input.move_to(1, false);
        this.input.move_to(2, true);
        this.run_cmd("subscript-now", cx);
        assert!(this.commit());
        let cell = this.sheet().get(p("A1")).unwrap();
        assert!(!cell.fmt.superscript && !cell.fmt.subscript, "the cell itself is not formatted");
        let runs = this.sheet().rich_runs.get(&p("A1")).expect("runs of the cell");
        assert_eq!((runs[1].text.as_str(), runs[1].vert), ("2", Some(book::RunPosition::Superscript)));
    });
}

#[gpui::test]
fn clear_has_a_hyperlinks_entry_that_removes_only_the_links(cx: &mut gpui::TestAppContext) {
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    c.update(cx, |this, cx| {
        this.book.sheets[0].set(p("A1"), book::Cell::input("site"));
        this.book.sheets[0].links.insert(p("A1"), "https://example.com".into());
        this.cursor = p("A1");
        this.sync_input();
        this.run_cmd("clear", cx);
        assert_eq!(this.pick_kind, "clear-pick");
        assert!(this.pick.as_ref().unwrap().0.iter().any(|i| i.0 == "hyperlink_menu"), "no Hyperlinks entry");
        this.apply_pick("hyperlink_menu", cx);
        assert!(this.sheet().links.is_empty());
        assert_eq!(this.sheet().get(p("A1")).unwrap().value.display(), "site", "the text stays");
    });
}

/// F2 or a double click opens the text of a cell: before anything is typed, Shift+arrow and
/// Ctrl+A already select in the text, not cells of the sheet
#[gpui::test]
fn shift_arrows_select_text_as_soon_as_a_cell_is_open(cx: &mut gpui::TestAppContext) {
    let (c, cx) = cx.add_window_view(|_, cx| Calc::new(None, cx));
    c.update_in(cx, |this, w, cx| {
        this.path = Some("book.xlsx".into());
        this.book.sheets[0].set(p("C3"), book::Cell::input("abcdef"));
        this.cursor = p("C3");
        this.sync_input();
        this.edit_armed = true;
        this.edit_enter = false;
        let n = this.input.text().len();
        this.input.move_to(n, false);
        this.a_select_left(&ui::SelectLeft, w, cx);
        this.a_select_left(&ui::SelectLeft, w, cx);
        assert_eq!(this.input.selection(), 4..6);
        this.a_select_right(&ui::SelectRight, w, cx);
        assert_eq!(this.input.selection(), 5..6);
        this.a_select_left(&ui::SelectLeft, w, cx);
        this.a_select_up(&ui::SelectUp, w, cx);
        this.a_select_down(&ui::SelectDown, w, cx);
        assert_eq!(this.sel_rect(), (p("C3"), p("C3")), "no cell joined the selection");
        this.a_select_all(&ui::SelectAll, w, cx);
        assert_eq!(this.input.selection(), 0..6);
        this.input.move_to(4, false);
        this.input.move_to(6, true);
        this.run_cmd("bold", cx);
        assert!(this.commit());
        let runs = this.sheet().rich_runs.get(&p("C3")).expect("runs of the cell");
        assert_eq!((runs[1].text.as_str(), runs[1].bold), ("ef", Some(true)));
        assert!(!this.sheet().get(p("C3")).unwrap().fmt.bold);
    });
}

/// Every workbook holds the look of a part of a cell's text as runs, a `.sheet.adoc` and a
/// workbook without a name too; the text stays plain and the file keeps the look
#[gpui::test]
fn bold_on_a_part_of_the_text_makes_runs_in_every_workbook(cx: &mut gpui::TestAppContext) {
    for name in [Some("memo.sheet.adoc"), Some("memo.xlsx"), None] {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            this.path = name.map(Into::into);
            for (at, id) in [("A1", "bold"), ("A2", "italic"), ("A3", "strikeout")] {
                this.cursor = p(at);
                this.sync_input();
                this.input = Editor::new("abcdef");
                this.input.move_to(4, false);
                this.input.move_to(6, true);
                this.run_cmd(id, cx);
                assert_eq!(this.input.text(), "abcdef", "no marks in the text");
                assert!(this.commit());
                assert_eq!(this.sheet().rich_runs.get(&p(at)).map(|r| r.len()), Some(2), "{name:?} {id}");
            }
            let (back, _) = typeset::book_adoc::parse(&typeset::book_adoc::write(&this.book)).unwrap();
            assert_eq!(back.sheets[0].get(p("A1")).unwrap().value.display(), "abcdef");
            assert_eq!(back.sheets[0].rich_runs[&p("A1")][1].bold, Some(true));
            assert_eq!(back.sheets[0].rich_runs[&p("A2")][1].italic, Some(true));
            assert_eq!(back.sheets[0].rich_runs[&p("A3")][1].strike, Some(true));
        });
    }
}

/// The hyperlink window takes every selected cell; its disabled OK button draws without a
/// second hover (it stopped a debug build); Ctrl+A in one of its fields selects the text.
#[gpui::test]
fn the_link_window_takes_every_selected_cell_and_draws_and_selects_its_text(cx: &mut gpui::TestAppContext) {
    let (c, cx) = cx.add_window_view(|_, cx| Calc::new(None, cx));
    c.update_in(cx, |this, w, cx| {
        for r in 4..7u32 {
            this.book.sheets[0].set(book::Pos::new(r, 2), book::Cell::input(&format!("c{r}")));
        }
        this.anchor = Some(p("C5"));
        this.cursor = p("C7");
        this.open_link_dlg();
        // OK is disabled while the address is empty: the window has to draw
        cx.notify();
        // Ctrl+A selects the typed text of the field, not the cells under the window
        if let Some(e) = this.form_editor() {
            e.insert("https://example.com/a");
        }
        this.a_select_all(&ui::SelectAll, w, cx);
        assert_eq!(this.anchor, Some(p("C5")), "Ctrl+A selected cells under the window");
        assert_eq!(this.form_editor().map(|e| e.selection()), Some(0..21));
    });
    // A draw while the address is empty
    c.update_in(cx, |this, _, _| {
        if let Some(e) = this.form_editor() {
            e.select_all();
            e.backspace();
        }
    });
    cx.update(|w, app| { let _ = w.draw(app); });
    c.update_in(cx, |this, _, cx| {
        if let Some(e) = this.form_editor() {
            e.insert("https://example.com/a");
        }
        this.form_ok(cx);
        for a in ["C5", "C6", "C7"] {
            assert_eq!(this.book.sheets[0].links.get(&p(a)).map(String::as_str), Some("https://example.com/a"), "{a}");
        }
        assert_eq!(this.book.sheets[0].links.len(), 3);
        this.undo_now();
        assert!(this.book.sheets[0].links.is_empty(), "one Undo does not take all links back");
    });
}

/// Freezing the panes is one step of Undo and Redo, and the file gets what the screen shows.
#[gpui::test]
fn freezing_panes_is_a_step_of_undo(cx: &mut gpui::TestAppContext) {
    let (c, cx) = cx.add_window_view(|_, cx| Calc::new(None, cx));
    c.update_in(cx, |this, _, cx| {
        this.book.sheets[0].set(p("A1"), book::Cell::input("x"));
        this.cursor = p("C3");
        this.pick_kind = "freeze";
        this.apply_pick("freeze_cursor_rows_above", cx);
        assert_eq!(this.frozen, Some(p("C3")));
        this.undo_now();
        assert_eq!(this.frozen, None, "Undo did not take the frozen panes away");
        this.redo_now();
        assert_eq!(this.frozen, Some(p("C3")), "Redo did not freeze again");
        this.freeze_into_book();
        assert_eq!(this.book.sheets[0].freeze.map(|f| (f.frozen_rows, f.frozen_columns)), Some((2, 2)));
    });
}

/// Adding a comment and a reply are each one step of Undo.
#[gpui::test]
fn a_comment_and_a_reply_are_steps_of_undo(cx: &mut gpui::TestAppContext) {
    let (c, cx) = cx.add_window_view(|_, cx| Calc::new(None, cx));
    c.update_in(cx, |this, _, cx| {
        this.cursor = p("B2");
        this.prompt = Some(("comment", Editor::new("first")));
        this.finish_prompt(cx);
        assert_eq!(this.book.sheets[0].comments.get(&p("B2")).map(|t| t.entries.len()), Some(1));
        this.prompt = Some(("comment-reply", Editor::new("answer")));
        this.finish_prompt(cx);
        assert_eq!(this.book.sheets[0].comments.get(&p("B2")).map(|t| t.entries.len()), Some(2));
        this.undo_now();
        assert_eq!(this.book.sheets[0].comments.get(&p("B2")).map(|t| t.entries.len()), Some(1), "Undo did not take the reply away");
        this.undo_now();
        assert!(this.book.sheets[0].comments.get(&p("B2")).is_none(), "Undo did not take the comment away");
        this.redo_now();
        this.redo_now();
        assert_eq!(this.book.sheets[0].comments.get(&p("B2")).map(|t| t.entries.len()), Some(2));
    });
}

/// Protecting the workbook structure (with a password) is one step of Undo and Redo.
#[gpui::test]
fn protecting_the_workbook_is_a_step_of_undo(cx: &mut gpui::TestAppContext) {
    let (c, cx) = cx.add_window_view(|_, cx| Calc::new(None, cx));
    c.update_in(cx, |this, _, _| {
        let d = crate::protdlg::ProtDlg {
            kind: crate::protdlg::ProtKind::Book,
            allow: book::ProtectAllow::default(),
            show: false,
            top: 0,
            error: None,
        };
        this.protect_ok(d, vec![Editor::new("pw"), Editor::new("pw")]);
        assert!(this.book.lock_structure && this.book.lock_key.is_some());
        this.undo_now();
        assert!(!this.book.lock_structure, "Undo did not release the workbook");
        assert!(this.book.lock_key.is_none());
        this.redo_now();
        assert!(this.book.lock_structure && this.book.lock_key.is_some(), "Redo did not protect again");
    });
}

fn pivot_def(totals: bool) -> book::PivotDef {
    book::PivotDef {
        sheet: "Sheet1".into(),
        src: (p("A1"), p("B3")),
        rows_sel: vec!["a".into()],
        cols_sel: vec![],
        value: "b".into(),
        agg: "sum".into(),
        totals,
        subtotals: false,
        blank_rows: false,
        compact: true,
        chart_at: None,
        dest: p("D1"),
        size: (3, 2),
        hide: Vec::new(),
        style: String::new(),
        name: "P1".into(),
        vfilter: None,
        group_by: Vec::new(),
        show_as: String::new(),
        sort: String::new(),
        source: String::new(),
        source_name: String::new(),
        caption: String::new(),
        grand_caption: String::new(),
        subtotal_caption: String::new(),
        snap: None,
        file: None,
    }
}

/// A pivot table made by a step goes away with its Undo, and a setting of it comes back.
#[gpui::test]
fn the_pivot_tables_are_part_of_undo(cx: &mut gpui::TestAppContext) {
    let (c, cx) = cx.add_window_view(|_, cx| Calc::new(None, cx));
    c.update_in(cx, |this, _, _| {
        this.checkpoint_book();
        this.book.pivots.push(pivot_def(true));
        this.undo_now();
        assert!(this.book.pivots.is_empty(), "Undo left the pivot table behind");
        this.redo_now();
        assert_eq!(this.book.pivots.len(), 1, "Redo did not make the pivot table again");
        // A setting changed after a checkpoint of the sheet
        this.checkpoint();
        this.book.pivots[0].totals = false;
        this.undo_now();
        assert!(this.book.pivots[0].totals, "Undo did not bring the setting back");
        this.redo_now();
        assert!(!this.book.pivots[0].totals);
    });
}

/// A shape put on a sheet, a change of the sheet, a save, Undo and a save again: the file holds
/// the shape once (it was in the file twice).
#[gpui::test]
fn a_shape_is_in_the_file_once_after_undo_and_save(cx: &mut gpui::TestAppContext) {
    let (c, cx) = cx.add_window_view(|_, cx| Calc::new(None, cx));
    c.update_in(cx, |this, _, cx| {
        let dir = std::env::temp_dir().join(format!("calc-shape-undo-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("s.xlsx");
        this.book.sheets[0].set(p("A1"), book::Cell::input("x"));
        this.save_to(f.clone());
        this.shape_pending = Some(("rect".into(), Vec::new(), "Rect".into()));
        this.finish_shape_draw((100.0, 100.0), (220.0, 180.0));
        let count = |this: &Calc| this.book.sheets[0].shapes_new.len() + this.book.sheets[0].shapes.len();
        assert_eq!(count(this), 1, "the shape was not put");
        this.checkpoint();
        this.book.sheets[0].landscape = true;
        this.save_to(f.clone());
        this.undo_now();
        this.save_to(f.clone());
        let (back, _) = sheet::xlsx::read(std::fs::File::open(&f).unwrap()).unwrap();
        assert_eq!(back.sheets[0].shapes.len() + back.sheets[0].shapes_new.len(), 1, "the shape is in the file twice");
        let _ = cx;
        let _ = std::fs::remove_dir_all(dir);
    });
}

/// A value typed over a cell of a pivot table is refused; a cell beside it is written.
#[gpui::test]
fn a_cell_of_a_pivot_table_cannot_be_typed_over(cx: &mut gpui::TestAppContext) {
    let (c, cx) = cx.add_window_view(|_, cx| Calc::new(None, cx));
    c.update_in(cx, |this, _, _| {
        let name = this.sheet().name.clone();
        let mut d = pivot_def(true);
        d.sheet = name;
        this.book.pivots.push(d);
        this.book.sheets[0].set(p("D2"), book::Cell::input("10"));
        this.cursor = p("D2");
        this.sync_input();
        this.input = Editor::new("999");
        assert!(!this.commit(), "a value was typed over a pivot table");
        assert_eq!(this.sheet().get(p("D2")).unwrap().value.display(), "10");
        this.cursor = p("H2");
        this.sync_input();
        this.input = Editor::new("5");
        assert!(this.commit());
        assert_eq!(this.sheet().get(p("H2")).unwrap().value.display(), "5");
    });
}

/// A percentage that a pivot table lays out is a number shown as a percentage, not text.
#[gpui::test]
fn a_percentage_of_a_pivot_table_is_a_number(cx: &mut gpui::TestAppContext) {
    let (c, cx) = cx.add_window_view(|_, cx| Calc::new(None, cx));
    c.update_in(cx, |this, _, _| {
        let text = pivot::PCell { value: book::Value::Text("a".into()), fmt: None };
        let part = pivot::PCell { value: book::Value::Number(0.462), fmt: Some("0.00%".into()) };
        this.place_pivot_grid(0, p("D1"), &[vec![text, part]], &['h'], false, "");
        let cell = this.sheet().get(p("E1")).unwrap();
        assert!(matches!(cell.value, book::Value::Number(n) if (n - 0.462).abs() < 1e-9), "{:?}", cell.value);
        assert_eq!(cell.value.display().is_empty(), false);
        assert_eq!(crate::util::shown(this.sheet(), p("E1")).map(|c| c.value.display()).unwrap_or_default().is_empty(), false);
        assert!(this.sheet().get(p("E1")).unwrap().fmt.number_format.as_deref().is_some_and(|f| f.contains('%')), "the number format of the cell is not a percentage: {:?}", this.sheet().get(p("E1")).unwrap().fmt.number_format);
    });
}

/// Text in a shape, as in Euro-Office: typing with a shape selected goes into the shape (not the
/// cell under it), Enter is a new line, Esc leaves it, and the typing is one step of Undo; the
/// text is saved as one `a:p` for each line, with its bold and colour.
#[gpui::test]
fn typing_with_a_shape_selected_goes_into_the_shape(cx: &mut gpui::TestAppContext) {
    use gpui::EntityInputHandler;
    let (c, cx) = cx.add_window_view(|_, cx| Calc::new(None, cx));
    c.update_in(cx, |this, w, cx| {
        this.shape_pending = Some(("rect", Vec::new(), "Rect"));
        this.finish_shape_draw((100.0, 100.0), (220.0, 180.0));
        let i = this.shape_sel.expect("the new shape is selected");
        // The look of Euro-Office's shapes: accent 1, light text, centred
        let sp = &this.sheet().shapes_new[i];
        assert_eq!(sp.fill.as_deref(), Some("4472C4"));
        assert_eq!(sp.text_fmt.color.as_deref(), Some("FFFFFF"));
        assert_eq!(sp.text_fmt.align, book::HAlign::Center);
        assert_eq!(sp.text_fmt.anchor, book::TextAnchor::Middle);
        let steps = this.undo_stack.len();
        this.replace_text_in_range(None, "abc", w, cx);
        assert!(this.shape_text_active(), "typing did not start the text of the shape");
        this.a_enter(&ui::Enter, w, cx);
        this.replace_text_in_range(None, "de", w, cx);
        assert_eq!(this.sheet().value(this.cursor).display(), "", "a key reached the cell under the shape");
        // The Home buttons act on the selected letters of the text of the shape
        if let Some((_, ed)) = &mut this.prompt {
            ed.select_all();
        }
        this.run_cmd("bold", cx);
        this.a_cancel(&ui::Cancel, w, cx);
        assert!(!this.shape_text_active());
        let sp = &this.sheet().shapes_new[i];
        assert_eq!(sp.text.as_deref(), Some("abc\nde"));
        let look = |r: &book::RichRun| book::RunLook::of(&sp.text_fmt, r).bold;
        assert!(sp.paras_or_plain().iter().flat_map(|p| p.runs.iter()).all(look), "Bold did not reach the text of the shape");
        // The saved file has one paragraph for each line
        let dir = std::env::temp_dir().join(format!("calc-shape-text-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("s.xlsx");
        this.save_to(f.clone());
        let (back, _) = sheet::xlsx::read(std::fs::File::open(&f).unwrap()).unwrap();
        let sp = back.sheets[0].shapes.iter().chain(back.sheets[0].shapes_new.iter()).next().expect("shape");
        assert_eq!(sp.text.as_deref(), Some("abc\nde"));
        assert!(sp.paras_or_plain().iter().flat_map(|p| p.runs.iter()).all(|r| book::RunLook::of(&sp.text_fmt, r).bold));
        assert_eq!(sp.text_fmt.color.as_deref(), Some("FFFFFF"));
        let _ = std::fs::remove_dir_all(dir);
        // The typing is one step of Undo (the shape itself was put before)
        assert!(this.undo_stack.len() >= steps + 1);
        this.undo_now();
        this.undo_now();
        let t = this.sheet().shapes_new.first().and_then(|s| s.text.clone());
        assert_eq!(t, None, "Undo did not take the text back");
    });
}

/// The letters of a shape's text take a look of their own: a button on a selection makes a run, a
/// button with no selection sets the look of what is typed next, a new line keeps the look of the
/// paragraph, and everything is one step of Undo.
#[gpui::test]
fn the_buttons_act_on_the_letters_of_a_shape_text(cx: &mut gpui::TestAppContext) {
    use gpui::EntityInputHandler;
    let (c, cx) = cx.add_window_view(|_, cx| Calc::new(None, cx));
    c.update_in(cx, |this, w, cx| {
        this.shape_pending = Some(("rect", Vec::new(), "Rect"));
        this.finish_shape_draw((100.0, 100.0), (220.0, 180.0));
        let i = this.shape_sel.expect("selected");
        this.replace_text_in_range(None, "abcdef", w, cx);
        if let Some((_, ed)) = &mut this.prompt {
            ed.move_to(2, false);
            ed.move_to(4, true);
        }
        this.run_cmd("bold", cx);
        this.run_cmd("italic", cx);
        // At the end of the text, Bold sets what is typed next
        if let Some((_, ed)) = &mut this.prompt {
            ed.move_to(6, false);
        }
        this.run_cmd("bold", cx);
        this.replace_text_in_range(None, "XY", w, cx);
        this.shape_sync();
        // A second paragraph, right aligned
        this.a_enter(&ui::Enter, w, cx);
        this.replace_text_in_range(None, "line2", w, cx);
        this.run_cmd("align-right", cx);
        this.a_cancel(&ui::Cancel, w, cx);
        let sp = &this.sheet().shapes_new[i];
        assert_eq!(sp.text.as_deref(), Some("abcdefXY\nline2"));
        let paras = sp.rich().expect("paragraphs").to_vec();
        let runs: Vec<(String, bool, bool)> = paras[0]
            .runs
            .iter()
            .map(|r| {
                let l = book::RunLook::of(&sp.text_fmt, r);
                (r.text.clone(), l.bold, l.italic)
            })
            .collect();
        assert_eq!(
            runs,
            vec![("ab".into(), false, false), ("cd".into(), true, true), ("ef".into(), false, false), ("XY".into(), true, false)],
            "{paras:?}"
        );
        assert_eq!(sp.para_look(&paras[1]).0, book::HAlign::Right);
        assert_eq!(sp.para_look(&paras[0]).0, book::HAlign::Center);
        // Opened again, the text has the same runs
        this.shape_sel = Some(i);
        assert!(this.begin_shape_text());
        let again = this.shape_edit.as_ref().unwrap().to_paras();
        assert_eq!(again, paras);
        this.a_cancel(&ui::Cancel, w, cx);
        // One Undo takes back the whole editing
        let before = this.undo_stack.len();
        this.undo_now();
        assert_eq!(this.undo_stack.len(), before - 1);
        assert_eq!(this.sheet().shapes_new[i].text, None);
    });
}

/// A shape that another program put into the file (`Sheet::shapes`) is selected by a click, moves
/// and resizes by the mouse, takes text, and goes with Delete, one step of Undo each; one that
/// shares its anchor with others (a group, a diagram) is left alone and the status bar says so.
#[gpui::test]
fn a_shape_read_from_a_file_is_edited_like_one_made_here(cx: &mut gpui::TestAppContext) {
    use gpui::EntityInputHandler;
    let (c, cx) = cx.add_window_view(|_, cx| Calc::new(None, cx));
    c.update_in(cx, |this, w, cx| {
        let mk = |col: u32, z: u32| book::SheetShape {
            at: Pos::new(3, col),
            width_px: 120.0,
            height_px: 60.0,
            kind: "rect".into(),
            z,
            text: Some("old".into()),
            ..Default::default()
        };
        this.sheet_mut().shapes.extend([mk(1, 0), mk(6, 1), mk(8, 2), mk(8, 2)]);
        let (sx, sy, sw, sh) = this.shape_rect(&this.sheet().shapes[0]).expect("on screen");
        let (px, py) = (sx + sw / 2.0, sy + sh / 2.0);
        // A click selects it
        let before = this.undo_stack.len();
        this.mouse_down_at(px, py, false, false, 1);
        assert_eq!(this.rsel, Some(0));
        // A drag moves it
        this.rshape_drag_at(px + 100.0, py + 40.0, false);
        this.mouse_up();
        let moved = &this.sheet().shapes[0];
        assert!(moved.at != Pos::new(3, 1) || moved.dx_px > 0.0, "{moved:?}");
        assert_eq!(this.undo_stack.len(), before + 1);
        // Typing puts the text in
        this.replace_text_in_range(None, "new", w, cx);
        assert!(this.shape_text_active());
        this.a_cancel(&ui::Cancel, w, cx);
        assert_eq!(this.sheet().shapes[0].text.as_deref(), Some("oldnew"));
        // A shape of a group is not selected
        let (gx, gy, gw, gh) = this.shape_rect(&this.sheet().shapes[2]).expect("on screen");
        this.mouse_down_at(gx + gw / 2.0, gy + gh / 2.0, false, false, 1);
        assert_eq!(this.rsel, None);
        assert_eq!(this.status.to_string(), ui::t!("read_shape_is_group").to_string());
        // Delete takes the selected one away
        let (sx, sy, sw, sh) = this.shape_rect(&this.sheet().shapes[1]).expect("on screen");
        this.mouse_down_at(sx + sw / 2.0, sy + sh / 2.0, false, false, 1);
        this.mouse_up();
        assert_eq!(this.rsel, Some(1));
        this.a_delete(&ui::Delete, w, cx);
        assert_eq!(this.sheet().shapes.len(), 3);
        this.undo_now();
        assert_eq!(this.sheet().shapes.len(), 4);
    });
}

/// The text of a shape is drawn from the paper's layout of its runs, and the pointer reads the same
/// lines: a click puts the caret between the letters it is over, a drag selects, a double click takes
/// a word, Up and Down go by the lines shown.
#[gpui::test]
fn the_pointer_works_in_the_text_of_a_shape(cx: &mut gpui::TestAppContext) {
    use gpui::EntityInputHandler;
    let (c, cx) = cx.add_window_view(|_, cx| Calc::new(None, cx));
    c.update_in(cx, |this, w, cx| {
        this.shape_pending = Some(("rect", Vec::new(), "Rect"));
        this.finish_shape_draw((100.0, 100.0), (420.0, 220.0));
        this.replace_text_in_range(None, "hello world", w, cx);
        this.a_enter(&ui::Enter, w, cx);
        this.replace_text_in_range(None, "second line", w, cx);
    });
    cx.update(|w, app| {
        let _ = w.draw(app);
    });
    c.update_in(cx, |this, _, _| {
        let hit = this.shape_hit.borrow().clone().expect("the text of the shape was laid out");
        assert_eq!(hit.layout.lines.len(), 2);
        // A click at the left edge of the second line puts the caret at its start
        let l1 = &hit.layout.lines[1];
        let y = hit.y0 + (l1.top_mm + l1.h_mm / 2.0) * 96.0 / 25.4;
        this.mouse_down_at(hit.x0 + (l1.x_mm + 0.2) * 96.0 / 25.4, y, false, false, 1);
        assert_eq!(this.prompt.as_ref().unwrap().1.cursor(), "hello world\n".len());
        // A double click takes the word
        this.mouse_down_at(hit.x0 + (l1.x_mm + 0.2) * 96.0 / 25.4, y, false, false, 2);
        assert_eq!(this.prompt.as_ref().unwrap().1.selection(), "hello world\n".len().."hello world\nsecond".len());
        // A drag from the first line to the second selects over the break
        let l0 = &hit.layout.lines[0];
        let y0 = hit.y0 + (l0.top_mm + l0.h_mm / 2.0) * 96.0 / 25.4;
        this.mouse_down_at(hit.x0 + (l0.x_mm + 0.2) * 96.0 / 25.4, y0, false, false, 1);
        this.edit_drag_to(hit.x0 + (l1.x_mm + 4.0) * 96.0 / 25.4, y);
        let sel = this.prompt.as_ref().unwrap().1.selection();
        assert!(sel.start == 0 && sel.end > "hello world\n".len(), "{sel:?}");
        // Up from the second line goes to the first
        this.mouse_down_at(hit.x0 + (l1.x_mm + 4.0) * 96.0 / 25.4, y, false, false, 1);
        this.shape_text_updown(false, false);
        assert!(this.prompt.as_ref().unwrap().1.cursor() < "hello world".len());
    });
}

/// An input method composes in the shape: the text being composed is in the editor with a marked
/// range (drawn under-lined at the caret), the candidate window is asked to stand at the caret,
/// and the committed text replaces the composition. (Tested through the input handler; a real
/// input method was not tried.)
#[gpui::test]
fn an_input_method_composes_in_the_text_of_a_shape(cx: &mut gpui::TestAppContext) {
    use gpui::EntityInputHandler;
    let (c, cx) = cx.add_window_view(|_, cx| Calc::new(None, cx));
    c.update_in(cx, |this, w, cx| {
        this.shape_pending = Some(("rect", Vec::new(), "Rect"));
        this.finish_shape_draw((100.0, 100.0), (420.0, 220.0));
        this.replace_text_in_range(None, "ab", w, cx);
        this.replace_and_mark_text_in_range(None, "にほん", Some(3..3), w, cx);
        assert!(this.shape_text_active(), "composing did not start the text of the shape");
        let ed = &this.prompt.as_ref().unwrap().1;
        assert_eq!(ed.text(), "abにほん");
        assert_eq!(ed.marked_range(), Some(2.."abにほん".len()));
        assert_eq!(this.marked_text_range(w, cx), Some(2..5));
    });
    cx.update(|w, app| {
        let _ = w.draw(app);
    });
    c.update_in(cx, |this, w, cx| {
        // The candidate window stands at the caret, which is inside the shape
        let b = gpui::Bounds::new(gpui::point(gpui::px(0.0), gpui::px(0.0)), gpui::size(gpui::px(800.0), gpui::px(600.0)));
        let r = this.bounds_for_range(0..0, b, w, cx).expect("a place for the candidate window");
        let (sx, sy, sw, sh) = this.shape_rect(&this.sheet().shapes_new[0]).unwrap();
        let (x, y) = (f32::from(r.origin.x), f32::from(r.origin.y));
        assert!(x >= sx && x <= sx + sw && y >= sy && y <= sy + sh, "({x},{y}) is not in the shape {sx},{sy},{sw},{sh}");
        // The conversion is accepted: the composition is replaced
        this.replace_text_in_range(None, "日本", w, cx);
        let ed = &this.prompt.as_ref().unwrap().1;
        assert_eq!(ed.text(), "ab日本");
        assert_eq!(ed.marked_range(), None);
        this.a_cancel(&ui::Cancel, w, cx);
        assert_eq!(this.sheet().shapes_new[0].text.as_deref(), Some("ab日本"));
    });
}

/// The Shape button opens one panel with every category (not two lists of words); each shape has
/// an icon of the sprite, a choice arms the pointer to draw that shape, and with the keys too.
#[gpui::test]
fn the_shape_button_opens_one_gallery_with_every_category(cx: &mut gpui::TestAppContext) {
    let (c, cx) = cx.add_window_view(|_, cx| Calc::new(None, cx));
    c.update_in(cx, |this, _, cx| {
        this.run_cmd("insshape", cx);
        assert_eq!(this.pick_kind, "shape-all");
        let n = this.pick.as_ref().unwrap().0.len();
        assert_eq!(n, crate::shapegal::all_shapes().len());
        assert!(n >= 30, "{n}");
        for (k, _) in crate::shapegal::all_shapes() {
            assert!(face::icons::find(&crate::shapegal::shape_icon(k)).is_some(), "no icon for {k}");
        }
        this.choose_shape("ellipse", cx);
        assert_eq!(this.shape_pending.as_ref().map(|s| s.0), Some("ellipse"));
        assert!(this.pick.is_none());
    });
}

/// Ctrl+Home and Ctrl+End in the text of a shape go to the start and the end of the text; they do
/// not leave the text and jump over the cells.
#[gpui::test]
fn ctrl_end_goes_to_the_end_of_the_text_of_a_shape(cx: &mut gpui::TestAppContext) {
    use gpui::EntityInputHandler;
    let (c, cx) = cx.add_window_view(|_, cx| Calc::new(None, cx));
    c.update_in(cx, |this, w, cx| {
        this.shape_pending = Some(("rect", Vec::new(), "Rect"));
        this.finish_shape_draw((100.0, 100.0), (420.0, 220.0));
        this.replace_text_in_range(None, "one two", w, cx);
        this.a_doc_home(&ui::DocHome, w, cx);
        assert!(this.shape_text_active());
        assert_eq!(this.prompt.as_ref().unwrap().1.cursor(), 0);
        this.a_select_all(&ui::SelectAll, w, cx);
        this.a_doc_end(&ui::DocEnd, w, cx);
        assert_eq!(this.prompt.as_ref().unwrap().1.cursor(), 7);
        assert!(this.shape_text_active());
    });
}

/// A field of a paragraph is one unit and a line break is a break inside the paragraph; keys
/// never reach a cell while a shape is selected.
#[gpui::test]
fn a_field_is_one_unit_and_no_key_reaches_a_cell_under_a_shape(cx: &mut gpui::TestAppContext) {
    use gpui::EntityInputHandler;
    let (c, cx) = cx.add_window_view(|_, cx| Calc::new(None, cx));
    c.update_in(cx, |this, w, cx| {
        this.book.sheets[0].set(p("A1"), book::Cell::input("cell"));
        let mut sp = book::SheetShape {
            at: Pos::new(3, 1),
            width_px: 200.0,
            height_px: 80.0,
            kind: "rect".into(),
            z: 0,
            ..Default::default()
        };
        sp.set_paras(vec![book::ShapePara {
            runs: vec![book::RichRun { text: "Page 123 end".into(), ..Default::default() }],
            fields: vec![book::ParaField { at: 5, len: 3, xml: "<a:fld id=\"{1}\" type=\"slidenum\"><a:t>123</a:t></a:fld>".into() }],
            ..Default::default()
        }]);
        this.sheet_mut().shapes.push(sp);
        let (sx, sy, sw, sh) = this.shape_rect(&this.sheet().shapes[0]).expect("on screen");
        this.mouse_down_at(sx + sw / 2.0, sy + sh / 2.0, false, false, 1);
        this.mouse_up();
        assert_eq!(this.rsel, Some(0));
        // The text takes the letters: nothing locks it for the field
        this.replace_text_in_range(None, "Z", w, cx);
        assert!(this.shape_text_active());
        this.shape_sync();
        this.a_shift_enter(&ui::ShiftEnter, w, cx);
        this.shape_sync();
        assert_eq!(this.book.sheets[0].get(p("A1")).map(|c| c.value.clone()), Some(book::Value::Text("cell".into())));
        assert_eq!(this.prompt.as_ref().unwrap().1.text(), "Page 123 endZ\u{b}");
        // A letter typed inside the field goes after it
        this.prompt.as_mut().unwrap().1.move_to(6, false);
        this.replace_text_in_range(None, "Q", w, cx);
        this.shape_sync();
        assert_eq!(this.prompt.as_ref().unwrap().1.text(), "Page 123Q endZ\u{b}");
        // Backspace after Q takes Q; after the field it takes the whole field
        this.prompt.as_mut().unwrap().1.move_to(9, false);
        this.a_backspace(&ui::Backspace, w, cx);
        this.shape_sync();
        assert_eq!(this.prompt.as_ref().unwrap().1.text(), "Page 123 endZ\u{b}");
        this.prompt.as_mut().unwrap().1.move_to(8, false);
        this.a_backspace(&ui::Backspace, w, cx);
        this.shape_sync();
        assert_eq!(this.prompt.as_ref().unwrap().1.text(), "Page  endZ\u{b}");
        this.a_cancel(&ui::Cancel, w, cx);
        let sp = &this.sheet().shapes[0];
        assert_eq!(sp.text.as_deref(), Some("Page  endZ\u{b}"));
    });
}

/// With a shape selected the keys of the cells do nothing to the cells: typing, Backspace, paste
/// and the Shift arrows that select cells.
#[gpui::test]
fn the_keys_of_a_selected_object_never_reach_the_cells(cx: &mut gpui::TestAppContext) {
    use gpui::EntityInputHandler;
    let (c, cx) = cx.add_window_view(|_, cx| Calc::new(None, cx));
    c.update_in(cx, |this, w, cx| {
        this.book.sheets[0].set(p("A1"), book::Cell::input("cell"));
        this.sheet_mut().shapes.push(book::SheetShape {
            at: Pos::new(3, 1),
            width_px: 120.0,
            height_px: 60.0,
            kind: "rect".into(),
            z: 0,
            text: Some("old".into()),
            text_locked: true,
            ..Default::default()
        });
        let (sx, sy, sw, sh) = this.shape_rect(&this.sheet().shapes[0]).expect("on screen");
        this.mouse_down_at(sx + sw / 2.0, sy + sh / 2.0, false, false, 1);
        this.mouse_up();
        assert_eq!(this.rsel, Some(0));
        let a1 = |this: &Calc| this.book.sheets[0].get(p("A1")).map(|c| c.value.clone());
        // The text is locked: the key is refused and the cell stays
        this.replace_text_in_range(None, "ZZ", w, cx);
        this.replace_and_mark_text_in_range(None, "に", None, w, cx);
        this.a_backspace(&ui::Backspace, w, cx);
        assert_eq!(a1(this), Some(book::Value::Text("cell".into())));
        assert!(!this.shape_text_active());
        // The Shift arrows and Ctrl+Shift arrows select no cell
        let anchor = this.anchor;
        this.a_select_right(&ui::SelectRight, w, cx);
        this.a_select_down(&ui::SelectDown, w, cx);
        this.a_sel_word_right(&ui::SelectWordRight, w, cx);
        this.a_select_end(&ui::SelectEnd, w, cx);
        assert_eq!(this.anchor, anchor);
        assert_eq!(this.cursor, p("A1"));
    });
}

/// Every way of saving takes in the text typed into a shape since the caret went in, as one step
/// of Undo, and the caret stays in the text.
#[gpui::test]
fn saving_while_typing_into_a_shape_keeps_the_typed_text(cx: &mut gpui::TestAppContext) {
    use gpui::EntityInputHandler;
    let (c, cx) = cx.add_window_view(|_, cx| Calc::new(None, cx));
    c.update_in(cx, |this, w, cx| {
        let dir = std::env::temp_dir().join(format!("calc-shape-save-typing-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        this.path = Some(dir.join("s.xlsx"));
        this.sheet_mut().shapes_new.push(book::SheetShape {
            at: Pos::new(3, 1),
            width_px: 120.0,
            height_px: 60.0,
            kind: "ellipse".into(),
            text: Some("Hi".into()),
            ..Default::default()
        });
        this.shape_sel = Some(0);
        this.dirty = false;
        this.replace_text_in_range(None, "ZZ", w, cx);
        assert!(this.shape_text_active());
        assert!(ui::filemenu::FileScreen::unsaved(this), "the typed text is not counted as unsaved");
        let stored = |f: &std::path::Path| {
            let (back, _) = sheet::xlsx::read(std::fs::File::open(f).unwrap()).unwrap();
            back.sheets[0].shapes_new.first().and_then(|s| s.text.clone()).or_else(|| back.sheets[0].shapes.first().and_then(|s| s.text.clone()))
        };
        // The autorecover copy takes the text in without a step of Undo
        let steps = this.undo_stack.len();
        let copy = this.book_with_typed_shape();
        assert_eq!(copy.sheets[0].shapes_new[0].text.as_deref(), Some("HiZZ"));
        assert_eq!(this.undo_stack.len(), steps);
        assert_eq!(this.sheet().shapes_new[0].text.as_deref(), Some("Hi"));
        // Ctrl+S
        this.save(false, cx);
        let f = dir.join("s.xlsx");
        assert_eq!(stored(&f).as_deref(), Some("HiZZ"), "Save did not take the typed text");
        assert!(!this.dirty);
        assert!(this.shape_text_active(), "the caret left the text");
        // Save As to another name
        this.replace_text_in_range(None, "Q", w, cx);
        let g = dir.join("t.xlsx");
        this.save_to(g.clone());
        assert_eq!(stored(&g).as_deref(), Some("HiZZQ"), "Save As did not take the typed text");
        // Undo goes back one step for the typing since the last save, then to the first save
        this.a_cancel(&ui::Cancel, w, cx);
        assert_eq!(this.sheet().shapes_new[0].text.as_deref(), Some("HiZZQ"));
        this.undo_now();
        assert_eq!(this.sheet().shapes_new[0].text.as_deref(), Some("HiZZ"));
        this.undo_now();
        assert_eq!(this.sheet().shapes_new[0].text.as_deref(), Some("Hi"));
        let _ = std::fs::remove_dir_all(dir);
    });
}

/// A drawing of another program with pictures and shapes: delete, move and edit a mix of them,
/// save, Undo the deletion, edit again and save again. Every object not touched stays as it was
/// in the file, and the one that Undo brought back is in the file again.
#[gpui::test]
fn saves_and_undo_between_them_keep_the_drawing_of_another_program(cx: &mut gpui::TestAppContext) {
    use std::io::{Read, Write};
    let dir = std::env::temp_dir().join(format!("calc-drawing-saves-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // A file with six objects, from which the mark of this program is taken out
    let mut b = book::Book::new();
    let pic = |r: u32| book::SheetImage {
        file: String::new(),
        look: Default::default(),
        at: Pos::new(r, 0),
        dx_px: 0.0,
        dy_px: 0.0,
        width_px: 40.0,
        height_px: 30.0,
        data: book::image_format::BLANK_PNG.to_vec(),
        z: 0,
    };
    let shp = |r: u32, t: &str| book::SheetShape {
        at: Pos::new(r, 3),
        width_px: 80.0,
        height_px: 40.0,
        kind: "rect".into(),
        text: Some(t.into()),
        ..Default::default()
    };
    b.sheets[0].images_new.extend([pic(1), pic(5)]);
    b.sheets[0].shapes_new.extend([shp(2, "A"), shp(6, "B"), shp(10, "C"), shp(14, "D")]);
    let mut buf = std::io::Cursor::new(Vec::new());
    sheet::xlsx::write(&b, &mut buf).unwrap();
    let f = dir.join("d.xlsx");
    {
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(buf.into_inner())).unwrap();
        let mut w = zip::ZipWriter::new(std::fs::File::create(&f).unwrap());
        for i in 0..z.len() {
            let mut e = z.by_index(i).unwrap();
            let name = e.name().to_string();
            let mut data = Vec::new();
            e.read_to_end(&mut data).unwrap();
            if name.starts_with("xl/drawings/drawing") && name.ends_with(".xml") {
                data = String::from_utf8(data).unwrap().replace("<!--aiseed-office:own-->", "").into_bytes();
            }
            w.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            w.write_all(&data).unwrap();
        }
        w.finish().unwrap();
    }
    let anchors = |f: &std::path::Path| -> Vec<String> {
        let mut z = zip::ZipArchive::new(std::fs::File::open(f).unwrap()).unwrap();
        let mut s = String::new();
        for i in 0..z.len() {
            let mut e = z.by_index(i).unwrap();
            if e.name().starts_with("xl/drawings/drawing") && e.name().ends_with(".xml") {
                e.read_to_string(&mut s).unwrap();
            }
        }
        s.split("<xdr:oneCellAnchor>").skip(1).map(|a| a.split("</xdr:oneCellAnchor>").next().unwrap().to_string()).collect()
    };
    let joined = |a: &str| a.split("<a:t>").skip(1).filter_map(|x| x.split("</a:t>").next()).collect::<String>();
    let first = anchors(&f);
    assert_eq!(first.len(), 6);
    let c = cx.update(|cx| cx.new(|cx| Calc::new(Some(f.clone()), cx)));
    c.update(cx, |this, cx| {
        assert_eq!((this.sheet().images.len(), this.sheet().shapes.len()), (2, 4));
        // First picture and shape C go; B is typed over; D moves
        this.checkpoint();
        this.sheet_mut().images.remove(0);
        let mut p = this.sheet().shapes[1].paras_or_plain();
        p[0].runs = vec![book::RichRun { text: "B2".into(), ..Default::default() }];
        this.sheet_mut().shapes[1].set_paras(p);
        this.sheet_mut().shapes[3].dx_px += 20.0;
        this.sheet_mut().shapes.remove(2);
        this.dirty = true;
        this.save(false, cx);
        let second = anchors(&f);
        assert_eq!(second.len(), 4, "{second:#?}");
        assert!(second.iter().any(|a| joined(a) == "A"));
        assert_eq!(second.iter().find(|a| joined(a) == "A"), first.iter().find(|a| joined(a) == "A"), "A changed");
        // Undo: the step brings back what was deleted and edited
        this.undo_now();
        assert_eq!((this.sheet().images.len(), this.sheet().shapes.len()), (2, 4));
        // Edit A, save again
        let mut p = this.sheet().shapes[0].paras_or_plain();
        p[0].runs = vec![book::RichRun { text: "A2".into(), ..Default::default() }];
        this.checkpoint();
        this.sheet_mut().shapes[0].set_paras(p);
        this.dirty = true;
        this.save(false, cx);
        let third = anchors(&f);
        // Every object of the model is in the file once: 2 pictures and 4 shapes
        assert_eq!(third.len(), 6, "{third:#?}");
        let by = |v: &[String], t: &str| v.iter().find(|a| joined(a) == t).cloned();
        assert!(by(&third, "A2").is_some() && by(&third, "A").is_none());
        assert_eq!(by(&third, "B"), by(&first, "B"), "B is not as the file had it");
        // C was deleted by the first save and brought back by Undo: it is written again
        assert!(by(&third, "C").is_some(), "the shape that Undo brought back is not in the file");
        assert_eq!(by(&third, "D"), by(&first, "D"));
        assert_eq!(third.iter().filter(|a| a.contains("<xdr:pic>")).count(), 2);
        // The file read again
        let (back, _) = sheet::xlsx::read(std::fs::File::open(&f).unwrap()).unwrap();
        assert_eq!((back.sheets[0].images.len() + back.sheets[0].images_new.len(), back.sheets[0].shapes.len() + back.sheets[0].shapes_new.len()), (2, 4));
    });
    let _ = std::fs::remove_dir_all(dir);
}

/// A pivot table follows the lines inserted and deleted before it and inside the table it reads,
/// and the rename of its sheet, in the model and in the file; Undo brings the old place back.
#[gpui::test]
fn a_pivot_table_follows_inserted_rows_columns_and_a_renamed_sheet(cx: &mut gpui::TestAppContext) {
    let (c, cx) = cx.add_window_view(|_, cx| Calc::new(None, cx));
    c.update_in(cx, |this, _, cx| {
        let sh = &mut this.book.sheets[0];
        for (a1, t) in [("A1", "a"), ("B1", "b"), ("A2", "x"), ("B2", "5"), ("A3", "y"), ("B3", "7"), ("D1", "a"), ("E1", "sum"), ("D2", "x"), ("E2", "5"), ("D3", "y"), ("E3", "7")] {
            sh.set(p(a1), book::Cell::input(t));
        }
        this.book.pivots.push(pivot_def(true));
        this.book.pivots[0].chart_at = Some(p("D8"));
        // Two rows before the table (the source is A1:B3, the placed cells D1:E3)
        this.cursor = p("A1");
        this.anchor = Some(p("A2"));
        this.whole_lines(true, true);
        let d = &this.book.pivots[0];
        assert_eq!((d.src.0, d.src.1, d.dest, d.size, d.chart_at), (p("A3"), p("B5"), p("D3"), (3, 2), Some(p("D10"))));
        assert_eq!(this.sheet().get(p("D3")).unwrap().value.display(), "a", "the cells moved with it");
        // One row inside the table it reads
        this.cursor = p("A5");
        this.anchor = None;
        this.whole_lines(true, true);
        let d = &this.book.pivots[0];
        assert_eq!((d.src.0, d.src.1), (p("A3"), p("B6")));
        // A column before both
        this.cursor = p("A1");
        this.anchor = None;
        this.whole_lines(true, false);
        let d = &this.book.pivots[0];
        assert_eq!((d.src.0, d.src.1, d.dest.col), (p("B3"), p("C6"), 4));
        // Undo takes the last insertion back, with the place of the pivot table
        this.undo_now();
        let d = &this.book.pivots[0];
        assert_eq!((d.src.0, d.src.1, d.dest), (p("A3"), p("B6"), p("D3")));
        // The sheet is renamed
        this.sheet_menu_at = Some(0);
        this.prompt = Some(("sheet-rename", Editor::new("Data")));
        this.finish_prompt(cx);
        assert_eq!(this.book.pivots[0].sheet, "Data");
        assert!(this.pivot_at(p("D4")).is_some(), "the pivot table is not found on the renamed sheet");
        // And it is so in the saved file
        let dir = std::env::temp_dir().join(format!("calc-pivot-follow-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("p.xlsx");
        this.save_to(f.clone());
        let (back, _) = sheet::xlsx::read(std::fs::File::open(&f).unwrap()).unwrap();
        let d = &back.pivots[0];
        assert_eq!((d.sheet.as_str(), d.src.0, d.src.1, d.dest, d.size), ("Data", p("A3"), p("B6"), p("D3"), (4, 2)));
        let _ = std::fs::remove_dir_all(dir);
    });
}

/// A sort over a merged cell changes nothing and says why (Euro-Office refuses it).
#[gpui::test]
fn a_sort_over_a_merged_cell_changes_nothing(cx: &mut gpui::TestAppContext) {
    let (c, cx) = cx.add_window_view(|_, cx| Calc::new(None, cx));
    c.update_in(cx, |this, _, _| {
        for (a1, t) in [("A1", "h"), ("A2", "b"), ("A3", "a"), ("A4", "c")] {
            this.book.sheets[0].set(p(a1), book::Cell::input(t));
        }
        this.book.sheets[0].merges.push((p("A3"), p("B3")));
        this.cursor = p("A2");
        this.sort_active(true);
        let v = |this: &Calc, a1: &str| this.sheet().get(p(a1)).unwrap().value.display();
        assert_eq!((v(this, "A2"), v(this, "A3"), v(this, "A4")), ("b".into(), "a".into(), "c".into()));
        assert!(this.msg_box.is_some(), "the refusal is not said");
    });
}

/// A workbook made in the program (no file it came from) with pictures and shapes: saved as xlsx
/// twice in a row, saved after an Undo, and saved to .sheet.adoc and to xlsx again. Every save
/// holds all of the objects once
#[gpui::test]
fn repeated_saves_of_a_new_workbook_keep_its_shapes_and_pictures(cx: &mut gpui::TestAppContext) {
    use std::io::Read;
    let dir = std::env::temp_dir().join(format!("calc-new-saves-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let count = |f: &std::path::Path| -> (usize, usize) {
        let mut z = zip::ZipArchive::new(std::fs::File::open(f).unwrap()).unwrap();
        let mut s = String::new();
        for i in 0..z.len() {
            let mut e = z.by_index(i).unwrap();
            if e.name().starts_with("xl/drawings/drawing") && e.name().ends_with(".xml") {
                e.read_to_string(&mut s).unwrap();
            }
        }
        (s.matches("<xdr:pic>").count(), s.matches("<xdr:sp ").count() + s.matches("<xdr:sp>").count())
    };
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    c.update(cx, |this, _cx| {
        let pic = |r: u32| book::SheetImage {
            file: String::new(),
            look: Default::default(),
            at: Pos::new(r, 0),
            dx_px: 0.0,
            dy_px: 0.0,
            width_px: 40.0,
            height_px: 30.0,
            data: book::image_format::BLANK_PNG.to_vec(),
            z: 0,
        };
        let shp = |r: u32, t: &str| book::SheetShape {
            at: Pos::new(r, 3),
            width_px: 80.0,
            height_px: 40.0,
            kind: "rect".into(),
            text: Some(t.into()),
            ..Default::default()
        };
        this.sheet_mut().images_new.extend([pic(1), pic(5)]);
        this.sheet_mut().shapes_new.extend([shp(2, "A"), shp(6, "B")]);
        let f = dir.join("n.xlsx");
        this.save_to(f.clone());
        assert_eq!(count(&f), (2, 2), "first save");
        this.dirty = true;
        this.save_to(f.clone());
        assert_eq!(count(&f), (2, 2), "second save");
        // Save, Undo, save
        this.checkpoint();
        this.sheet_mut().shapes_new.remove(0);
        this.dirty = true;
        this.save_to(f.clone());
        assert_eq!(count(&f), (2, 1), "after a delete");
        this.undo_now();
        assert_eq!((this.sheet().images_new.len(), this.sheet().shapes_new.len() + this.sheet().shapes.len()), (2, 2));
        this.dirty = true;
        this.save_to(f.clone());
        assert_eq!(count(&f), (2, 2), "after undo");
        // To .sheet.adoc and back to xlsx
        let a = dir.join("n.sheet.adoc");
        this.save_to(a.clone());
        assert!(a.exists());
        let g = dir.join("m.xlsx");
        this.save_to(g.clone());
        assert_eq!(count(&g), (2, 2), "xlsx after adoc");
        this.dirty = true;
        this.save_to(g.clone());
        assert_eq!(count(&g), (2, 2), "second xlsx after adoc");
    });
    let _ = std::fs::remove_dir_all(dir);
}

/// A file of another program with pictures and shapes, saved to .sheet.adoc (which holds no
/// drawing) and from there to xlsx, then saved again over that xlsx: all objects are in each file
#[gpui::test]
fn received_drawing_survives_a_save_through_adoc_and_a_second_xlsx_save(cx: &mut gpui::TestAppContext) {
    use std::io::{Read, Write};
    let dir = std::env::temp_dir().join(format!("calc-adoc-saves-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut b = book::Book::new();
    b.sheets[0].images_new.push(book::SheetImage {
        file: String::new(),
        look: Default::default(),
        at: Pos::new(1, 0),
        dx_px: 0.0,
        dy_px: 0.0,
        width_px: 40.0,
        height_px: 30.0,
        data: book::image_format::BLANK_PNG.to_vec(),
        z: 0,
    });
    b.sheets[0].shapes_new.push(book::SheetShape {
        at: Pos::new(2, 3),
        width_px: 80.0,
        height_px: 40.0,
        kind: "rect".into(),
        text: Some("A".into()),
        ..Default::default()
    });
    let mut buf = std::io::Cursor::new(Vec::new());
    sheet::xlsx::write(&b, &mut buf).unwrap();
    let f = dir.join("d.xlsx");
    {
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(buf.into_inner())).unwrap();
        let mut w = zip::ZipWriter::new(std::fs::File::create(&f).unwrap());
        for i in 0..z.len() {
            let mut e = z.by_index(i).unwrap();
            let name = e.name().to_string();
            let mut data = Vec::new();
            e.read_to_end(&mut data).unwrap();
            if name.starts_with("xl/drawings/drawing") && name.ends_with(".xml") {
                data = String::from_utf8(data).unwrap().replace("<!--aiseed-office:own-->", "").into_bytes();
            }
            w.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            w.write_all(&data).unwrap();
        }
        w.finish().unwrap();
    }
    let count = |f: &std::path::Path| -> (usize, usize) {
        let mut z = zip::ZipArchive::new(std::fs::File::open(f).unwrap()).unwrap();
        let mut s = String::new();
        for i in 0..z.len() {
            let mut e = z.by_index(i).unwrap();
            if e.name().starts_with("xl/drawings/drawing") && e.name().ends_with(".xml") {
                e.read_to_string(&mut s).unwrap();
            }
        }
        (s.matches("<xdr:pic>").count(), s.matches("<xdr:sp ").count() + s.matches("<xdr:sp>").count())
    };
    let c = cx.update(|cx| cx.new(|cx| Calc::new(Some(f.clone()), cx)));
    c.update(cx, |this, _cx| {
        assert_eq!((this.sheet().images.len(), this.sheet().shapes.len()), (1, 1));
        this.save_to(dir.join("a.sheet.adoc"));
        let g = dir.join("g.xlsx");
        this.save_to(g.clone());
        assert_eq!(count(&g), (1, 1), "first xlsx");
        this.dirty = true;
        this.save_to(g.clone());
        assert_eq!(count(&g), (1, 1), "second xlsx");
        this.dirty = true;
        this.save_to(g.clone());
        assert_eq!(count(&g), (1, 1), "third xlsx");
    });
    let _ = std::fs::remove_dir_all(dir);
}

/// The Series window (Home > Fill > Series): the values it starts with, a linear series with a
/// step, a growth series with a stop value, a date series by months, and one Undo for each
#[gpui::test]
fn the_series_window_fills_a_series_in_one_step_of_undo(cx: &mut gpui::TestAppContext) {
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    c.update(cx, |this, cx| {
        let num = |this: &mut Calc, r: u32, c: u32, v: f64| {
            this.sheet_mut().set(Pos::new(r, c), book::Cell { formula: None, value: book::Value::Number(v), fmt: Default::default() });
        };
        let get = |this: &Calc, r: u32, c: u32| match this.sheet().get(Pos::new(r, c)).map(|x| x.value.clone()) {
            Some(book::Value::Number(x)) => Some(x),
            _ => None,
        };
        // A1 = 1 and A2 = 3 selected over A1:A5: the window starts in columns with step 2
        num(this, 0, 0, 1.0);
        num(this, 1, 0, 3.0);
        this.anchor = Some(Pos::new(0, 0));
        this.cursor = Pos::new(4, 0);
        this.open_series();
        let Some(crate::form::Form { data: crate::form::FormData::Series(d), eds, .. }) = this.form.as_ref() else { panic!("no window") };
        assert!(d.by_cols);
        assert_eq!(eds[0].text(), "2");
        this.form_ok(cx);
        let col: Vec<Option<f64>> = (0..5).map(|r| get(this, r, 0)).collect();
        assert_eq!(col, vec![Some(1.0), Some(3.0), Some(5.0), Some(7.0), Some(9.0)]);
        this.undo_now();
        assert_eq!(get(this, 1, 0), Some(3.0));
        assert_eq!(get(this, 2, 0), None);
        // Growth with a stop value: B1 = 2, selected B1 only, step 3, stop 100
        num(this, 0, 1, 2.0);
        this.anchor = Some(Pos::new(0, 1));
        this.cursor = Pos::new(0, 1);
        this.open_series();
        if let Some(crate::form::Form { data: crate::form::FormData::Series(d), eds, .. }) = this.form.as_mut() {
            d.kind = book::series::SeriesKind::Growth;
            d.by_cols = true;
            eds[0] = Editor::new("3");
            eds[1] = Editor::new("100");
        }
        this.form_ok(cx);
        let col: Vec<Option<f64>> = (0..5).map(|r| get(this, r, 1)).collect();
        assert_eq!(col, vec![Some(2.0), Some(6.0), Some(18.0), Some(54.0), None]);
        // A text in the step field keeps the window open
        this.anchor = Some(Pos::new(0, 1));
        this.cursor = Pos::new(2, 1);
        this.open_series();
        if let Some(crate::form::Form { eds, .. }) = this.form.as_mut() {
            eds[0] = Editor::new("abc");
        }
        this.form_ok(cx);
        assert!(this.form.is_some());
    });
}

/// Series window: a trend replaces the line by the fitted one, AutoFill repeats the filled cells
#[gpui::test]
fn the_series_window_fills_a_trend_and_autofill(cx: &mut gpui::TestAppContext) {
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    c.update(cx, |this, cx| {
        let num = |this: &mut Calc, r: u32, c: u32, v: f64| {
            this.sheet_mut().set(Pos::new(r, c), book::Cell { formula: None, value: book::Value::Number(v), fmt: Default::default() });
        };
        let get = |this: &Calc, r: u32, c: u32| match this.sheet().get(Pos::new(r, c)).map(|x| x.value.clone()) {
            Some(book::Value::Number(x)) => Some(x),
            _ => None,
        };
        // Trend in a row: 1, 2, 4 and three empty cells
        for (i, v) in [1.0, 2.0, 4.0].iter().enumerate() {
            num(this, 0, i as u32, *v);
        }
        this.anchor = Some(Pos::new(0, 0));
        this.cursor = Pos::new(0, 5);
        this.open_series();
        if let Some(crate::form::Form { data: crate::form::FormData::Series(d), .. }) = this.form.as_mut() {
            assert!(!d.by_cols);
            d.trend = true;
        }
        this.form_ok(cx);
        let row: Vec<f64> = (0..6).map(|c| get(this, 0, c).unwrap()).collect();
        // The line through (0,1) (1,2) (2,4): 1.5 x + 0.8333 - ...: slope 1.5, intercept 0.8333
        let fit = |x: f64| 5.0 / 6.0 + 1.5 * x;
        assert!(row.iter().enumerate().all(|(i, v)| (v - fit(i as f64)).abs() < 1e-9), "{row:?}");
        // AutoFill: 1, 2 in a row of five
        num(this, 2, 0, 1.0);
        num(this, 2, 1, 2.0);
        this.anchor = Some(Pos::new(2, 0));
        this.cursor = Pos::new(2, 4);
        this.open_series();
        if let Some(crate::form::Form { data: crate::form::FormData::Series(d), .. }) = this.form.as_mut() {
            d.kind = book::series::SeriesKind::AutoFill;
        }
        this.form_ok(cx);
        let row: Vec<Option<f64>> = (0..5).map(|c| get(this, 2, c)).collect();
        assert_eq!(row, vec![Some(1.0), Some(2.0), Some(3.0), Some(4.0), Some(5.0)]);
    });
}

/// Delete over all the cells of a pivot table takes the table away, as in Excel and
/// Euro-Office; Undo brings it back.
#[gpui::test]
fn deleting_all_the_cells_of_a_pivot_table_takes_it_away(cx: &mut gpui::TestAppContext) {
    let (c, cx) = cx.add_window_view(|_, cx| Calc::new(None, cx));
    c.update_in(cx, |this, _, _| {
        this.book.pivots.push(pivot_def(true));
        for (a, t) in [("D1", "a"), ("E1", "b"), ("D2", "x"), ("E2", "1"), ("D3", "y"), ("E3", "2")] {
            this.book.sheets[0].set(p(a), book::Cell::input(t));
        }
        // A part of it: the table stays
        this.cursor = p("D1");
        this.anchor = Some(p("E2"));
        this.clear_selection_now();
        assert_eq!(this.book.pivots.len(), 1);
        this.cursor = p("D1");
        this.anchor = Some(p("E3"));
        this.clear_selection_now();
        assert!(this.book.pivots.is_empty(), "the pivot table is still there");
        this.undo_now();
        assert_eq!(this.book.pivots.len(), 1, "Undo did not bring it back");
    });
}

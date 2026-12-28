//! A sweep over the ways to delete, insert, clear, cut, paste, fill and sort, with the kinds of
//! selection the user can make. For each press it records what changed outside the selection and
//! whether one Undo brings the book back (the table goes to $LOSS_TABLE when that is set).

use crate::*;
use std::fmt::Write as _;

fn p(a1: &str) -> Pos {
    Pos::parse(a1).unwrap()
}

/// A sheet with a block of values and formulas, a table, a merged cell, hidden rows, a picture and a
/// shape, and a second sheet that reads the first
fn fixture(this: &mut Calc) {
    for r in 0..8u32 {
        for c in 0..5u32 {
            let v = if c == 0 { format!("n{r}") } else { format!("{}", (r + 1) * 10 + c) };
            this.book.sheets[0].set(Pos::new(r, c), book::Cell::input(&v));
        }
        this.book.sheets[0].set(Pos::new(r, 5), book::Cell::input(&format!("=SUM(B{}:E{})", r + 1, r + 1)));
    }
    // a table of its own, and a merged cell
    for (r, row) in [["Name", "Qty"], ["a", "1"], ["b", "2"], ["c", "3"]].iter().enumerate() {
        for (c, v) in row.iter().enumerate() {
            this.book.sheets[0].set(Pos::new(r as u32, 8 + c as u32), book::Cell::input(v));
        }
    }
    this.create_table(p("I1"), p("J4"), "TableStyleMedium2", true);
    this.book.sheets[0].set(p("L2"), book::Cell::input("merged"));
    this.book.sheets[0].merge(p("L2"), p("M3"));
    this.book.sheets[0].row_hidden.insert(3);
    this.book.sheets[0].shapes_new.push(book::SheetShape {
        at: p("B10"),
        width_px: 80.0,
        height_px: 40.0,
        kind: "rect".into(),
        fill: Some("4472C4".into()),
        ..Default::default()
    });
    this.book.sheets[0].images_new.push(book::SheetImage {
        file: String::new(),
        look: Default::default(),
        at: p("D10"),
        dx_px: 0.0,
        dy_px: 0.0,
        width_px: 60.0,
        height_px: 40.0,
        data: book::image_format::BLANK_PNG.to_vec(),
        z: 0,
    });
    this.anchor = Some(p("N10"));
    this.cursor = p("O11");
    this.sync_input();
    this.book.sheets.push(book::Sheet::new("Other"));
    this.book.sheets[1].set(p("A1"), book::Cell::input("=Sheet1!B2+Sheet1!F3"));
    this.book.sheets[1].set(p("A2"), book::Cell::input("=SUM(Sheet1!A1:F8)"));
    recalc_book(&mut this.book, 0);
    recalc_book(&mut this.book, 1);
    this.book.sheets[0].set(p("Q1"), book::Cell::input("2"));
    this.book.sheets[0].set(p("Q2"), book::Cell::input("3"));
    this.book.sheets[0].cse.insert(p("N10"), (2, 2));
    this.book.sheets[0].set(p("N10"), book::Cell { formula: Some("B1:C2".into()), ..Default::default() });
    recalc_book(&mut this.book, 0);
    this.active = 0;
    this.cursor = p("A1");
    this.anchor = None;
    this.sync_input();
}

type Sel = (&'static str, fn(&mut Calc));

fn sels() -> Vec<Sel> {
    vec![
        ("one cell C3", |t| {
            t.anchor = None;
            t.cursor = p("C3");
        }),
        ("range B2:C5 (row 4 hidden)", |t| {
            t.anchor = Some(p("B2"));
            t.cursor = p("C5");
        }),
        ("whole row 3", |t| t.select_rows(2, 2)),
        ("rows 2:5", |t| t.select_rows(1, 4)),
        ("whole column C", |t| t.select_cols(2, 2)),
        ("columns B:D", |t| t.select_cols(1, 3)),
        ("whole sheet", |t| t.select_all_now()),
        ("range over merge K1:N4", |t| {
            t.anchor = Some(p("K1"));
            t.cursor = p("N4");
        }),
        ("part of the merge L2", |t| {
            t.anchor = None;
            t.cursor = p("L2");
        }),
        ("part of table I2:I3", |t| {
            t.anchor = Some(p("I2"));
            t.cursor = p("I3");
        }),
        ("table I1:J4", |t| {
            t.anchor = Some(p("I1"));
            t.cursor = p("J4");
        }),
        ("table body cell J3", |t| {
            t.anchor = None;
            t.cursor = p("J3");
        }),
        ("range across table edge H2:K5", |t| {
            t.anchor = Some(p("H2"));
            t.cursor = p("K5");
        }),
        ("part of array N10", |t| {
            t.anchor = None;
            t.cursor = p("N10");
        }),
        ("whole array N10:O11", |t| {
            t.anchor = Some(p("N10"));
            t.cursor = p("O11");
        }),
        ("range B2:C7 over filtered rows 5-6", |t| {
            t.book.sheets[0].filter_hidden.extend([4, 5]);
            t.book.sheets[0].row_hidden.extend([4, 5]);
            t.anchor = Some(p("B2"));
            t.cursor = p("C7");
        }),
        ("picture selected", |t| {
            t.anchor = None;
            t.cursor = p("D10");
            t.img_sel = Some(0);
        }),
        ("shape selected", |t| {
            t.anchor = None;
            t.cursor = p("B10");
            t.shape_sel = Some(0);
        }),
    ]
}

type OpFn = (&'static str, fn(&mut Calc, &mut Context<Calc>));

fn ops() -> Vec<OpFn> {
    vec![
        ("Delete key (clear_selection_now)", |t, _| t.clear_selection_now()),
        ("clear all", |t, cx| t.run_cmd("clear-all", cx)),
        ("clear contents", |t, cx| t.run_cmd("clear-formulas_and_values", cx)),
        ("clear formats", |t, cx| t.run_cmd("clear-formats", cx)),
        ("insert rows", |t, _| t.whole_lines(true, true)),
        ("delete rows", |t, _| t.whole_lines(false, true)),
        ("insert columns", |t, _| t.whole_lines(true, false)),
        ("delete columns", |t, _| t.whole_lines(false, false)),
        ("insert cells right", |t, cx| t.run_cmd("inscell-right", cx)),
        ("insert cells down", |t, cx| t.run_cmd("inscell-down", cx)),
        ("delete cells left", |t, cx| t.run_cmd("delcell-left", cx)),
        ("delete cells up", |t, cx| t.run_cmd("delcell-up", cx)),
        ("cut, paste at P20", |t, cx| {
            t.cut_now(cx);
            t.anchor = None;
            t.cursor = p("P20");
            t.sync_input();
            t.paste_now(cx);
        }),
        ("cut, paste over itself shifted (C4)", |t, cx| {
            t.cut_now(cx);
            t.anchor = None;
            t.cursor = p("C4");
            t.sync_input();
            t.paste_now(cx);
        }),
        ("copy, paste at A6", |t, cx| {
            t.copy_now(cx);
            t.anchor = None;
            t.cursor = p("A6");
            t.sync_input();
            t.paste_now(cx);
        }),
        ("copy, paste values at A6", |t, cx| {
            t.copy_now(cx);
            t.anchor = None;
            t.cursor = p("A6");
            t.sync_input();
            t.paste_special("values", cx);
        }),
        ("copy, paste transposed at P20", |t, cx| {
            t.copy_now(cx);
            t.anchor = None;
            t.cursor = p("P20");
            t.sync_input();
            t.paste_special("transpose", cx);
        }),
        ("fill down", |t, cx| t.run_cmd("fill-down", cx)),
        ("fill right", |t, cx| t.run_cmd("fill-right", cx)),
        ("fill up", |t, cx| t.run_cmd("fill-up", cx)),
        ("fill left", |t, cx| t.run_cmd("fill-left", cx)),
        ("sort ascending", |t, _| t.sort_active(true)),
        ("sort descending", |t, _| t.sort_active(false)),
    ]
}

fn dump(this: &Calc) -> Vec<String> {
    this.book.sheets.iter().map(|s| format!("{s:?}")).collect()
}

/// The cells (of the first sheet) whose content is not the same any more, as A1 names
fn changed(a: &book::Book, b: &book::Book) -> Vec<String> {
    let mut v = Vec::new();
    let (x, y) = (&a.sheets[0], &b.sheets[0]);
    let keys: std::collections::BTreeSet<Pos> = x.cells.keys().chain(y.cells.keys()).copied().collect();
    for k in keys {
        let f = |s: &book::Sheet| s.cells.get(&k).map(|c| format!("{:?}|{:?}", c.formula, c.value));
        if f(x) != f(y) {
            v.push(k.a1());
        }
    }
    v
}

#[gpui::test]
fn sweep_of_deleting_inserting_clearing_cutting_pasting_filling_and_sorting(cx: &mut gpui::TestAppContext) {
    let mut table = String::new();
    let mut faults: Vec<String> = Vec::new();
    let variants: [(&str, fn(&mut Calc)); 2] = [
        ("", |_| {}),
        ("PROTECTED ", |t| t.book.sheets[0].protected = true),
    ];
    for (vname, variant) in variants {
    for (sname, sel) in sels() {
        let sname = format!("{vname}{sname}");
        let sname = sname.as_str();
        for (oname, op) in ops() {
            let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
            c.update(cx, |this, cx| {
                fixture(this);
                variant(this);
                sel(this);
                this.sync_input();
                let before = this.book.clone();
                let before_dump = dump(this);
                let stack = this.undo_stack.len();
                this.status = "".into();
                op(this, cx);
                let asked = this.msg_yes.is_some();
                if asked {
                    this.answer_msg(true);
                }
                let after = this.book.clone();
                let ch = changed(&before, &after);
                let sh = |b: &book::Book| format!("sh{} im{} mg{} tb{}", b.sheets[0].shapes_new.len(), b.sheets[0].images_new.len(), b.sheets[0].merges.len(), b.sheets[0].tables.len());
                let other = changed_other(&before, &after);
                let did = dump(this) != before_dump;
                let status = this.status.to_string();
                // one undo (a cut shape and its paste are two steps, as in Euro-Office)
                let steps = this.undo_stack.len().saturating_sub(stack);
                let allowed = if sname.contains("shape") && oname.starts_with("cut") { 2 } else { 1 };
                if steps > allowed {
                    faults.push(format!("{sname} / {oname}: {steps} steps of Undo"));
                }
                for _ in 0..steps.max(1) {
                    this.undo_sheet();
                }
                let undo_ok = dump(this) == before_dump;
                let _ = writeln!(
                    table,
                    "| {sname} | {oname} | {} | {} cells{} | {} -> {} | {} | {} | {} |",
                    if did { "changed" } else { "nothing" },
                    ch.len(),
                    if ch.len() <= 6 && !ch.is_empty() { format!(" ({})", ch.join(" ")) } else { String::new() },
                    sh(&before),
                    sh(&after),
                    other,
                    if !did { "-" } else if undo_ok { "ok" } else { "NOT BACK" },
                    if asked { "ASKED(yes); " } else { "" }.to_string() + &status,
                );
                if did && !undo_ok {
                    faults.push(format!("{sname} / {oname}: one undo does not bring the book back"));
                }
            });
        }
    }
    }
    if let Some(path) = std::env::var_os("LOSS_TABLE") {
        std::fs::write(path, &table).unwrap();
    }
    assert!(faults.is_empty(), "{} faults:\n{}", faults.len(), faults.join("\n"));
}

fn changed_other(a: &book::Book, b: &book::Book) -> String {
    let f = |bk: &book::Book| bk.sheets[1].cells.iter().map(|(k, c)| format!("{}={}/{}", k.a1(), c.formula.clone().unwrap_or_default(), c.value.display())).collect::<Vec<_>>().join(";");
    let (x, y) = (f(a), f(b));
    if x == y { "same".into() } else { y.replace('|', "/") }
}

/// Whole rows leave out columns and the shifts left and right; whole columns leave out rows and
/// the shifts up and down (Euro-Office disables those entries). Pressing one changes nothing.
#[gpui::test]
fn insert_and_delete_leave_out_what_the_selection_cannot_take(cx: &mut gpui::TestAppContext) {
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    c.update(cx, |this, cx| {
        fixture(this);
        for (name, select, rows_ok, cols_ok, horiz_ok, vert_ok) in [
            ("whole row", (|t: &mut Calc| t.select_rows(2, 2)) as fn(&mut Calc), true, false, false, true),
            ("whole column", |t: &mut Calc| t.select_cols(2, 2), false, true, true, false),
            ("whole sheet", |t: &mut Calc| t.select_all_now(), true, true, true, true),
            ("cells", |t: &mut Calc| {
                t.anchor = Some(p("B2"));
                t.cursor = p("C3");
            }, true, true, true, true),
        ] {
            select(this);
            assert_eq!(
                (this.lines_allowed(true), this.lines_allowed(false), this.shift_allowed(true), this.shift_allowed(false)),
                (rows_ok, cols_ok, horiz_ok, vert_ok),
                "{name}"
            );
        }
        // A press of an entry that is left out changes nothing and leaves no step of Undo
        this.select_rows(2, 2);
        let before = dump(this);
        let steps = this.undo_stack.len();
        for id in ["inscols", "delcols", "inscell-right", "delcell-left"] {
            this.run_cmd(id, cx);
            assert_eq!(dump(this), before, "{id} with a row selected");
        }
        this.select_cols(2, 2);
        for id in ["insrows", "delrows", "inscell-down", "delcell-up"] {
            this.run_cmd(id, cx);
            assert_eq!(dump(this), before, "{id} with a column selected");
        }
        assert_eq!(this.undo_stack.len(), steps);
        // The list of the ribbon button leaves them out
        this.select_rows(2, 2);
        this.run_cmd("cell-del", cx);
        let keys: Vec<String> = this.pick.as_ref().map(|(i, _)| i.iter().map(|x| x.0.clone()).collect()).unwrap_or_default();
        assert_eq!(keys, ["shift_cells_up", "entire_row"], "{keys:?}");
    });
}

/// A press that would cut an array formula in two is refused and changes nothing (Euro-Office:
/// "You cannot change part of an array"); the whole array may go or move
#[gpui::test]
fn an_array_formula_is_never_cut_in_two(cx: &mut gpui::TestAppContext) {
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    c.update(cx, |this, cx| {
        fixture(this);
        let at = |t: &mut Calc, a: &str, b: Option<&str>| {
            t.anchor = b.map(p);
            t.cursor = p(a);
            t.sync_input();
        };
        let before = dump(this);
        // Inside the array: a row or a column in between, a shift through it, one of its cells
        for (a, b, id) in [
            ("N11", None, "insrows"),
            ("N11", None, "delrows"),
            ("O10", None, "inscols"),
            ("O10", None, "delcols"),
            ("N10", None, "clear-all"),
            ("N10", None, "clear-formulas_and_values"),
            ("O11", None, "clear-formats"),
            ("N11", None, "inscell-down"),
            ("O10", None, "inscell-right"),
            ("N10", None, "delcell-up"),
            ("N10", None, "delcell-left"),
        ] {
            at(this, a, b);
            this.run_cmd(id, cx);
            assert_eq!(dump(this), before, "{id} at {a}");
        }
        at(this, "N10", None);
        this.clear_selection_now();
        assert_eq!(dump(this), before, "Backspace on one cell of the array");
        // The whole array can be cleared, and its record goes with it
        at(this, "N10", Some("O11"));
        this.run_cmd("clear-all", cx);
        assert!(this.sheet().cse.is_empty(), "a cleared array stays on record");
        this.undo_sheet();
        assert_eq!(dump(this), before);
        // The row above the array may be inserted: the array moves down as a whole
        at(this, "N10", None);
        this.run_cmd("insrows", cx);
        assert_eq!(this.sheet().cse.keys().copied().collect::<Vec<_>>(), [p("N11")]);
        this.undo_sheet();
        assert_eq!(dump(this), before);
        // Both rows of the array may be deleted together
        at(this, "N10", Some("O11"));
        this.run_cmd("delrows", cx);
        assert!(this.sheet().cse.is_empty());
    });
}

/// A protected sheet is not sorted: a sort moves the cells that are locked
#[gpui::test]
fn a_protected_sheet_is_not_sorted(cx: &mut gpui::TestAppContext) {
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    c.update(cx, |this, _| {
        fixture(this);
        this.book.sheets[0].protected = true;
        this.anchor = Some(p("B2"));
        this.cursor = p("C5");
        let before = dump(this);
        this.sort_active(false);
        assert_eq!(dump(this), before);
        // Sorting is allowed and the cells are unlocked: it goes
        this.book.sheets[0].protect_allow.sort = true;
        for r in 1..5 {
            for col in 1..3 {
                let mut cell = this.book.sheets[0].get(Pos::new(r, col)).cloned().unwrap_or_default();
                cell.fmt.unlocked = true;
                this.book.sheets[0].set(Pos::new(r, col), cell);
            }
        }
        this.sort_active(false);
        assert_ne!(dump(this), before);
    });
}

/// Copy, cut and fill of B2:C3 onto places that hold something special
#[gpui::test]
fn sweep_of_pasting_and_filling_onto_special_cells(cx: &mut gpui::TestAppContext) {
    let mut table = String::new();
    let mut faults: Vec<String> = Vec::new();
    for dest in ["L2", "M3", "L3", "K1", "J3", "I1", "I4", "O10", "N10", "N11", "M10", "Q1", "B10", "D10"] {
        for (oname, cut) in [("copy", false), ("cut", true)] {
            let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
            c.update(cx, |this, cx| {
                fixture(this);
                this.anchor = Some(p("B2"));
                this.cursor = p("C3");
                this.sync_input();
                let before_book = this.book.clone();
                let before = dump(this);
                let stack = this.undo_stack.len();
                if cut { this.cut_now(cx) } else { this.copy_now(cx) }
                this.anchor = None;
                this.cursor = p(dest);
                this.sync_input();
                this.status = "".into();
                this.paste_now(cx);
                let asked = this.msg_yes.is_some();
                if asked {
                    this.answer_msg(true);
                }
                let ch = changed(&before_book, &this.book);
                let did = dump(this) != before;
                let status = this.status.to_string();
                let steps = this.undo_stack.len().saturating_sub(stack);
                for _ in 0..steps.max(1) {
                    this.undo_sheet();
                }
                let ok = dump(this) == before;
                let _ = writeln!(table, "| {oname} B2:C3 -> {dest} | {} | {} cells ({}) | {}{} | steps {steps} undo {} |", if did { "changed" } else { "nothing" }, ch.len(), ch.iter().take(8).cloned().collect::<Vec<_>>().join(" "), if asked { "ASKED; " } else { "" }, status, if ok { "ok" } else { "NOT BACK" });
                if did && !ok {
                    faults.push(format!("{oname} -> {dest}: undo does not bring the book back"));
                }
            });
        }
    }
    if let Some(path) = std::env::var_os("LOSS_TABLE3") {
        std::fs::write(path, &table).unwrap();
    }
    assert!(faults.is_empty(), "{}", faults.join("\n"));
}

/// Fill and sort refuse an array formula that they would cut, and paste with it too
#[gpui::test]
fn fill_sort_and_paste_leave_array_formulas_whole(cx: &mut gpui::TestAppContext) {
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    c.update(cx, |this, cx| {
        fixture(this);
        let before = dump(this);
        let stack = this.undo_stack.len();
        // Fill down into the second row of the array, from a row above it
        this.anchor = Some(p("N9"));
        this.cursor = p("N10");
        this.run_cmd("fill-down", cx);
        // Fill right from M10 over N10
        this.anchor = Some(p("M10"));
        this.cursor = p("N10");
        this.run_cmd("fill-right", cx);
        // Sorting any range that holds the array, or a part of it
        this.anchor = Some(p("N10"));
        this.cursor = p("O11");
        this.sort_active(true);
        this.anchor = None;
        this.cursor = p("O10");
        this.sort_active(true);
        assert_eq!(dump(this), before);
        assert_eq!(this.undo_stack.len(), stack, "a refusal leaves a step of Undo");
        // A paste onto part of the array
        this.anchor = Some(p("B2"));
        this.cursor = p("C3");
        this.copy_now(cx);
        this.anchor = None;
        this.cursor = p("O10");
        this.paste_now(cx);
        assert_eq!(dump(this), before);
        // The cut of part of the array
        this.anchor = None;
        this.cursor = p("N11");
        this.cut_now(cx);
        assert!(!this.clip_cut);
    });
}

/// With a filter applied, Delete, Clear and the formatting buttons leave the hidden rows alone
/// (Euro-Office: bIsExcludeHiddenRows); without a filter the rows that were hidden by hand are
/// cleared with the rest. One Undo brings everything back.
#[gpui::test]
fn a_filter_keeps_its_hidden_rows_out_of_delete_and_clear(cx: &mut gpui::TestAppContext) {
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    c.update(cx, |this, cx| {
        for (i, v) in ["amt", "10", "1", "10", "1", "10"].iter().enumerate() {
            this.book.sheets[0].set(Pos::new(i as u32, 0), Cell::input(v));
            this.book.sheets[0].set(Pos::new(i as u32, 1), Cell::input(&format!("n{i}")));
        }
        this.auto_filter = Some(AutoFilter { range: (Pos::new(0, 0), Pos::new(5, 0)), hide: Default::default(), conds: Default::default() });
        this.filter_set_cond(0, crate::filt::Cond::Custom { a: (crate::filt::Op::Gt, "5".into()), b: None, and: true });
        this.sync_filter_hidden();
        let shown = |t: &Calc, r: u32, c: u32| t.sheet().value(Pos::new(r, c)).display();
        assert!(this.sheet().filter_hidden.contains(&2));
        // Delete over A2:B6: rows 3 and 5 (the 1s) are hidden and stay
        for kind in ["delete", "clear-formulas_and_values", "clear-all"] {
            this.anchor = Some(Pos::new(1, 0));
            this.cursor = Pos::new(5, 1);
            let before = dump(this);
            match kind {
                "delete" => this.clear_selection_now(),
                k => this.run_cmd(k, cx),
            }
            assert_eq!([shown(this, 1, 0), shown(this, 3, 0), shown(this, 5, 0)], ["", "", ""], "{kind}");
            assert_eq!([shown(this, 2, 0), shown(this, 4, 0), shown(this, 2, 1), shown(this, 4, 1)], ["1", "1", "n2", "n4"], "{kind}");
            this.undo_sheet();
            assert_eq!(dump(this), before, "{kind}: one undo");
        }
        // The formatting buttons: bold goes to the rows that show
        this.anchor = Some(Pos::new(1, 0));
        this.cursor = Pos::new(5, 1);
        this.fmt(|f| f.bold = true);
        let bold = |t: &Calc, r: u32| t.sheet().get(Pos::new(r, 0)).is_some_and(|c| c.fmt.bold);
        assert_eq!([bold(this, 1), bold(this, 2), bold(this, 3), bold(this, 4), bold(this, 5)], [true, false, true, false, true]);
        this.undo_sheet();
        // Without the filter, a row hidden by hand is cleared as well
        this.auto_filter = None;
        this.book.sheets[0].filter_hidden.clear();
        this.book.sheets[0].row_hidden.insert(2);
        this.anchor = Some(Pos::new(1, 0));
        this.cursor = Pos::new(5, 1);
        this.clear_selection_now();
        assert_eq!(shown(this, 2, 0), "");
    });
}

/// A picture or shape that was put on the sheet goes down with the row inserted above it, and up
/// with the row deleted above it (Euro-Office); one Undo brings everything back
#[gpui::test]
fn pictures_and_shapes_move_with_inserted_and_deleted_lines(cx: &mut gpui::TestAppContext) {
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    c.update(cx, |this, _| {
        fixture(this);
        let at = |t: &Calc| (t.sheet().shapes_new[0].at, t.sheet().images_new[0].at);
        assert_eq!(at(this), (p("B10"), p("D10")));
        let before = dump(this);
        this.select_rows(4, 4);
        this.whole_lines(true, true);
        assert_eq!(at(this), (p("B11"), p("D11")));
        this.undo_sheet();
        assert_eq!(dump(this), before);
        this.select_rows(4, 5);
        this.whole_lines(false, true);
        assert_eq!(at(this), (p("B8"), p("D8")));
        this.undo_sheet();
        assert_eq!(dump(this), before);
        this.select_cols(0, 0);
        this.whole_lines(true, false);
        assert_eq!(at(this), (p("C10"), p("E10")));
        this.undo_sheet();
        // Below the inserted row nothing moves; a row below the object leaves it where it is
        this.select_rows(11, 11);
        this.whole_lines(true, true);
        assert_eq!(at(this), (p("B10"), p("D10")));
    });
}

/// Clear All takes the merged cell, the formats and the rules that lie in the range (Euro-Office:
/// cleanAll); Clear Contents keeps them
#[gpui::test]
fn clear_all_takes_merges_and_rules_but_clear_contents_keeps_them(cx: &mut gpui::TestAppContext) {
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    c.update(cx, |this, cx| {
        fixture(this);
        this.book.sheets[0].cond.push(book::CondRule {
            range: (p("L2"), p("M3")),
            kind: book::CondKind::Cmp(book::CondOp::Gt, 1.0),
            look: book::CondLook { fill: Some("FFC7CE".into()), ..Default::default() },
        });
        let before = dump(this);
        this.anchor = Some(p("K1"));
        this.cursor = p("N4");
        this.run_cmd("clear-formulas_and_values", cx);
        assert_eq!(this.sheet().merges.len(), 1);
        assert_eq!(this.sheet().cond.len(), 1);
        this.undo_sheet();
        this.run_cmd("clear-all", cx);
        assert!(this.sheet().merges.is_empty());
        assert!(this.sheet().cond.is_empty());
        this.undo_sheet();
        assert_eq!(dump(this), before);
    });
}

/// The pictures and shapes read from a file follow the lines as Euro-Office has them follow
/// (`DrawingObjects.updateDrawingObject`): one held by two cells grows with a row that comes in
/// inside it, one held by one cell only moves, one that is absolute stays; Undo and Redo bring
/// each back to where it was
#[gpui::test]
fn objects_read_from_a_file_follow_the_lines_and_undo_and_redo_bring_them_back(cx: &mut gpui::TestAppContext) {
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    c.update(cx, |this, _| {
        fixture(this);
        let sh = &mut this.book.sheets[0];
        sh.default_row_height = Some(15.0);
        let rect = |at: Pos, z: u32, h: f32| book::SheetShape { at, width_px: 64.0, height_px: h, kind: "rect".into(), z, ..Default::default() };
        sh.shapes.extend([rect(p("B10"), 1, 80.0), rect(p("D10"), 2, 80.0), rect(p("F10"), 3, 80.0)]);
        sh.anchor_kind.insert(1, book::AnchorKind::Two);
        sh.anchor_kind.insert(2, book::AnchorKind::One);
        sh.anchor_kind.insert(3, book::AnchorKind::Abs);
        let geo = |t: &Calc| -> Vec<(Pos, f32)> { t.sheet().shapes.iter().map(|s| (s.at, s.height_px)).collect() };
        let before = geo(this);
        // A row inside the objects (rows 10 to 13 are theirs)
        this.select_rows(11, 11);
        this.whole_lines(true, true);
        assert_eq!(geo(this), vec![(p("B10"), 100.0), (p("D10"), 80.0), (p("F10"), 80.0)]);
        // A row above them
        this.select_rows(2, 2);
        this.whole_lines(true, true);
        assert_eq!(geo(this), vec![(p("B11"), 100.0), (p("D11"), 80.0), (p("F10"), 80.0)]);
        let after = geo(this);
        this.undo_sheet();
        this.undo_sheet();
        assert_eq!(geo(this), before);
        this.redo_sheet();
        this.redo_sheet();
        assert_eq!(geo(this), after);
        // Two of its four rows go: it is two rows high; one held by one cell keeps its size
        this.undo_sheet();
        this.undo_sheet();
        this.select_rows(11, 12);
        this.whole_lines(false, true);
        assert_eq!(geo(this), vec![(p("B10"), 40.0), (p("D10"), 80.0), (p("F10"), 80.0)]);
        // A row above them goes
        this.undo_sheet();
        this.select_rows(2, 2);
        this.whole_lines(false, true);
        assert_eq!(geo(this), vec![(p("B9"), 80.0), (p("D9"), 80.0), (p("F10"), 80.0)]);
    });
}

/// On a protected sheet, pasting and filling go into unlocked cells and are refused as a whole when
/// any cell they would fill is locked (Euro-Office)
#[gpui::test]
fn a_protected_sheet_takes_paste_and_fill_into_unlocked_cells_only(cx: &mut gpui::TestAppContext) {
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    c.update(cx, |this, cx| {
        fixture(this);
        // Unlock B12:C13 (the area is empty in the fixture)
        for r in 11..13 {
            for col in 1..3 {
                let mut cell = this.book.sheets[0].get(Pos::new(r, col)).cloned().unwrap_or_default();
                cell.fmt.unlocked = true;
                this.book.sheets[0].set(Pos::new(r, col), cell);
            }
        }
        this.book.sheets[0].protected = true;
        let text = |t: &Calc, a: &str| t.sheet().get(p(a)).map(|c| c.value.clone()).unwrap_or(Value::Empty);
        // Inside the unlocked cells
        cx.write_to_clipboard(gpui::ClipboardItem::new_string("1\t2\n3\t4".to_string()));
        this.anchor = None;
        this.cursor = p("B12");
        this.sync_input();
        this.paste_now(cx);
        assert_eq!(text(this, "C13"), Value::Number(4.0), "{}", this.status);
        // One cell of the three rows is locked: nothing is pasted
        cx.write_to_clipboard(gpui::ClipboardItem::new_string("7\t8\n9\t10\n11\t12".to_string()));
        this.cursor = p("B12");
        this.sync_input();
        this.paste_now(cx);
        assert_eq!(text(this, "B12"), Value::Number(1.0));
        assert_eq!(text(this, "B14"), Value::Empty);
        // A fill over the unlocked cells goes, a fill into a locked one does not
        this.anchor = None;
        this.fill_handle_apply(p("B12"), p("B12"), p("C12"), false);
        assert_eq!(text(this, "C12"), Value::Number(2.0), "{}", this.status);
        this.fill_handle_apply(p("B12"), p("B12"), p("B14"), true);
        assert_eq!(text(this, "B14"), Value::Empty);
        assert_eq!(text(this, "B13"), Value::Number(3.0));
    });
}

/// A fill that would cut an array formula in two is refused
#[gpui::test]
fn the_fill_handle_does_not_cut_an_array_formula(cx: &mut gpui::TestAppContext) {
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    c.update(cx, |this, _| {
        fixture(this);
        // The fixture has an array at N10:O11
        let before = dump(this);
        this.fill_handle_apply(p("N8"), p("N8"), p("N10"), false);
        assert_eq!(dump(this), before);
        assert_eq!(this.status.to_string(), ui::t!("cant_change_array").to_string());
    });
}

/// Find with a range of cells selected looks only in the range and keeps it selected (Euro-Office:
/// findInSelection); one cell selected looks in the whole sheet
#[gpui::test]
fn find_with_a_range_selected_looks_only_in_the_range(cx: &mut gpui::TestAppContext) {
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    c.update(cx, |this, _| {
        for a in ["A1", "B2", "C3", "D4", "B5"] {
            this.sheet_mut().set(p(a), book::Cell::input("apple"));
        }
        this.anchor = Some(p("B2"));
        this.cursor = p("C4");
        this.sp.find = Editor::new("apple");
        this.sp_search();
        assert_eq!(this.sp.hits.iter().map(|h| h.pos).collect::<Vec<_>>(), vec![p("B2"), p("C3")]);
        this.sp_step(true);
        assert_eq!(this.sel_rect(), (p("B2"), p("C4")), "the range stays selected");
        this.sp_step(true);
        this.sp_step(true);
        assert_eq!(this.cursor, p("B2"), "wraps inside the range");
        assert_eq!(this.sel_rect(), (p("B2"), p("C4")));
        // One cell selected: everything
        this.anchor = None;
        this.cursor = p("A1");
        this.sp_search();
        assert_eq!(this.sp.hits.len(), 5);
    });
}

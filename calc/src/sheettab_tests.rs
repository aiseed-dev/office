//! The sheet tabs: every change of the list of sheets is one step of Undo, and Delete asks first
//! (Euro-Office: Statusbar.js deleteWorksheet, asc_deleteWorksheet in a History point).

use crate::*;

fn three(this: &mut Calc) {
    this.book.sheets[0].set(Pos::new(0, 0), book::Cell::input("7"));
    this.book.sheets.push(book::Sheet::new("Two"));
    this.book.sheets.push(book::Sheet::new("Three"));
    this.book.sheets[1].set(Pos::new(0, 0), book::Cell::input("=Sheet1!A1*2"));
    this.book.sheets[2].set(Pos::new(0, 0), book::Cell::input("=Two!A1+1"));
    recalc_all(&mut this.book);
}

fn names(this: &Calc) -> Vec<String> {
    this.book.sheets.iter().map(|s| s.name.clone()).collect()
}

fn text(this: &Calc, s: usize) -> String {
    this.book.sheets[s].get(Pos::new(0, 0)).map(|c| c.value.display()).unwrap_or_default()
}

#[gpui::test]
fn every_change_of_the_list_of_sheets_is_one_undo_step(cx: &mut gpui::TestAppContext) {
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    c.update(cx, |this, _cx| {
        three(this);
        let before = names(this);
        let ops: Vec<(&str, Box<dyn Fn(&mut Calc)>)> = vec![
            ("add", Box::new(|t| t.add_sheet())),
            ("insert", Box::new(|t| { t.sheet_menu_at = Some(1); t.sheet_menu_action("insert") })),
            ("delete", Box::new(|t| { t.delete_sheet_at(1).unwrap(); })),
            ("copy", Box::new(|t| { t.copy_sheet_at(1, None).unwrap(); })),
            ("move", Box::new(|t| { t.sheet_menu_at = Some(0); t.sheet_menu_action("move_right") })),
            ("hide", Box::new(|t| { t.set_sheet_hidden(1, true).unwrap(); })),
        ];
        for (name, op) in ops {
            let dump: Vec<String> = this.book.sheets.iter().map(|s| format!("{s:?}")).collect();
            op(this);
            assert!(this.undo_stack.len() >= 1, "{name}");
            let after: Vec<String> = this.book.sheets.iter().map(|s| format!("{s:?}")).collect();
            assert_ne!(dump, after, "{name} changed nothing");
            this.undo_sheet();
            let back: Vec<String> = this.book.sheets.iter().map(|s| format!("{s:?}")).collect();
            assert_eq!(dump, back, "{name}: Undo does not bring the sheets back");
            assert_eq!(names(this), before, "{name}");
            this.redo_sheet();
            let again: Vec<String> = this.book.sheets.iter().map(|s| format!("{s:?}")).collect();
            assert_eq!(after, again, "{name}: Redo");
            this.undo_sheet();
        }
        assert_eq!(text(this, 2), "15");
    });
}

#[gpui::test]
fn a_deleted_sheet_comes_back_with_the_formulas_that_read_it(cx: &mut gpui::TestAppContext) {
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    c.update(cx, |this, _cx| {
        three(this);
        assert_eq!(text(this, 2), "15");
        this.delete_sheet_at(1).unwrap();
        assert_eq!(names(this), ["Sheet1", "Three"]);
        assert_eq!(text(this, 1), "#REF!");
        this.undo_sheet();
        assert_eq!(names(this), ["Sheet1", "Two", "Three"]);
        assert_eq!(text(this, 1), "14");
        assert_eq!(text(this, 2), "15");
    });
}

#[gpui::test]
fn earlier_steps_survive_a_change_of_the_list_of_sheets(cx: &mut gpui::TestAppContext) {
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    c.update(cx, |this, _cx| {
        three(this);
        this.active = 2;
        this.cursor = Pos::new(1, 0);
        this.checkpoint_range(Pos::new(1, 0), Pos::new(1, 0));
        this.book.sheets[2].set(Pos::new(1, 0), book::Cell::input("typed"));
        this.delete_sheet_at(0).unwrap();
        this.undo_sheet();
        assert_eq!(names(this), ["Sheet1", "Two", "Three"]);
        this.undo_sheet();
        assert!(this.book.sheets[2].get(Pos::new(1, 0)).map(|c| c.value.display()).unwrap_or_default().is_empty());
    });
}

#[gpui::test]
fn deleting_a_sheet_asks_first_and_says_at_once_when_it_is_the_last(cx: &mut gpui::TestAppContext) {
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    c.update(cx, |this, cx| {
        this.sheet_menu_at = Some(0);
        this.sheet_menu_action("delete");
        assert!(this.form.is_none());
        assert_eq!(names(this).len(), 1);
        three(this);
        this.sheet_menu_at = Some(1);
        this.sheet_menu_action("delete");
        assert!(matches!(this.form.as_ref().map(|f| &f.data), Some(form::FormData::DeleteSheet(1))));
        assert_eq!(names(this).len(), 3);
        this.form_ok(cx);
        assert_eq!(names(this), ["Sheet1", "Three"]);
        this.undo_sheet();
        assert_eq!(names(this).len(), 3);
    });
}

#[gpui::test]
fn sheet_names_follow_euro_office(cx: &mut gpui::TestAppContext) {
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    c.update(cx, |this, cx| {
        three(this);
        let mut rename = |this: &mut Calc, t: usize, to: &str| {
            this.sheet_menu_at = Some(t);
            this.prompt = Some(("sheet-rename", Editor::new(to)));
            this.finish_prompt(cx);
        };
        // an apostrophe at either end, a forbidden sign, 32 letters, a name that only differs by case
        for bad in ["'a", "a'", "a:b", "a[b", &"x".repeat(32), "TWO", "three"] {
            rename(this, 0, bad);
            assert_eq!(names(this), ["Sheet1", "Two", "Three"], "{bad}");
        }
        // an apostrophe inside, 31 letters, and a change of case in its own name are allowed
        rename(this, 0, "it's");
        rename(this, 1, "TWO");
        rename(this, 2, &"y".repeat(31));
        assert_eq!(names(this), ["it's", "TWO", &"y".repeat(31)]);
        // a copy of a name that ends in (digit) counts on from it
        this.book.sheets[0].rename("Sheet1");
        assert_eq!(copy_sheet_name(&this.book, "Sheet1"), "Sheet1 (2)");
        this.copy_sheet_at(0, None).unwrap();
        assert_eq!(names(this)[1], "Sheet1 (2)");
        assert_eq!(copy_sheet_name(&this.book, "Sheet1 (2)"), "Sheet1 (3)");
        assert!(this.copy_sheet_at(0, Some("sheet1 (2)")).is_err());
    });
}

#[gpui::test]
fn a_copy_of_a_sheet_has_its_own_tables_names_pictures_and_formulas(cx: &mut gpui::TestAppContext) {
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    c.update(cx, |this, _cx| {
        for (r, row) in [["Name", "Qty"], ["a", "1"], ["b", "2"]].iter().enumerate() {
            for (cc, v) in row.iter().enumerate() {
                this.book.sheets[0].set(Pos::new(r as u32, cc as u32), book::Cell::input(v));
            }
        }
        this.book.sheets[0].set(Pos::new(0, 3), book::Cell::input("=SUM(B2:B3)"));
        this.create_table(Pos::new(0, 0), Pos::new(2, 1), "TableStyleMedium2", true);
        this.book.sheets[0].images_new.push(book::SheetImage { file: String::new(), look: Default::default(), at: Pos::new(5, 5), dx_px: 0.0, dy_px: 0.0, width_px: 60.0, height_px: 40.0, data: book::image_format::BLANK_PNG.to_vec(), z: 0 });
        this.copy_sheet_at(0, None).unwrap();
        let (a, b) = (&this.book.sheets[0], &this.book.sheets[1]);
        assert_eq!(b.tables.len(), 1);
        assert_ne!(a.tables[0].name, b.tables[0].name);
        assert_eq!(b.images_new.len(), 1);
        assert_eq!(b.get(Pos::new(0, 3)).unwrap().value.display(), "3");
        // the copy reads its own cells
        this.book.sheets[1].set(Pos::new(1, 1), book::Cell::input("10"));
        recalc_all(&mut this.book);
        assert_eq!(this.book.sheets[1].get(Pos::new(0, 3)).unwrap().value.display(), "12");
        assert_eq!(this.book.sheets[0].get(Pos::new(0, 3)).unwrap().value.display(), "3");
    });
}

#[gpui::test]
fn dragging_a_tab_moves_the_sheet_and_one_undo_puts_it_back(cx: &mut gpui::TestAppContext) {
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    c.update(cx, |this, _cx| {
        three(this);
        this.active = 0;
        this.drag_sheet_tab(0, 2);
        assert_eq!(names(this), ["Two", "Three", "Sheet1"]);
        assert_eq!(this.active, 2);
        assert_eq!(text(this, 0), "14");
        this.drag_sheet_tab(2, 0);
        assert_eq!(names(this), ["Sheet1", "Two", "Three"]);
        this.undo_sheet();
        this.undo_sheet();
        assert_eq!(names(this), ["Sheet1", "Two", "Three"]);
        assert_eq!(this.active, 0);
    });
}

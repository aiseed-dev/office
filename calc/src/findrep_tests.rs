//! Find and Replace against Euro-Office (WorkbookView.replaceCellText, asc_replaceText): Replace
//! works on the formulas, counts every occurrence, takes one Undo, and leaves a protected sheet alone.

use crate::search::Within;
use crate::*;

fn two_sheets(this: &mut Calc) {
    this.book.sheets[0].set(Pos::new(0, 0), Cell::input("aa aa"));
    this.book.sheets[0].set(Pos::new(1, 0), Cell::input("a"));
    this.book.sheets[0].set(Pos::new(2, 0), Cell::input("b"));
    this.book.sheets[0].set(Pos::new(2, 1), Cell::input("=A3&\"x\""));
    this.book.sheets.push(book::Sheet::new("Two"));
    this.book.sheets[1].set(Pos::new(0, 0), Cell::input("xa"));
    recalc_all(&mut this.book);
}

fn dump(this: &Calc) -> Vec<String> {
    this.book.sheets.iter().map(|s| format!("{s:?}")).collect()
}

#[gpui::test]
fn replace_all_counts_every_occurrence_and_one_undo_takes_it_all_back(cx: &mut gpui::TestAppContext) {
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    c.update(cx, |this, _cx| {
        two_sheets(this);
        let before = dump(this);
        this.sp.find = Editor::new("a");
        this.sp.repl = Editor::new("q");
        this.sp.within = Within::Workbook;
        this.sp_search();
        this.sp_replace_all();
        assert!(this.status.to_string().contains('7'), "{}", this.status);
        assert_eq!(this.book.sheets[0].get(Pos::new(0, 0)).unwrap().value.display(), "qq qq");
        assert_eq!(this.book.sheets[1].get(Pos::new(0, 0)).unwrap().value.display(), "xq");
        this.undo_sheet();
        assert_eq!(dump(this), before, "one Undo does not bring both sheets back");
    });
}

#[gpui::test]
fn replace_never_turns_a_formula_into_its_value(cx: &mut gpui::TestAppContext) {
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    c.update(cx, |this, _cx| {
        two_sheets(this);
        // "bx" is the shown value of B3, and appears nowhere in its formula
        this.sp.find = Editor::new("bx");
        this.sp.repl = Editor::new("zz");
        this.sp.values = true;
        this.sp_search();
        assert_eq!(this.sp.hits.len(), 1);
        this.sp_replace_all();
        let f = this.book.sheets[0].get(Pos::new(2, 1)).unwrap();
        assert!(f.formula.is_some(), "the formula was replaced by text");
        // a text inside the formula is replaced, and the cell stays a formula
        this.sp.find = Editor::new("\"x\"");
        this.sp.repl = Editor::new("\"y\"");
        this.sp.values = false;
        this.sp_search();
        this.sp_replace_all();
        let f = this.book.sheets[0].get(Pos::new(2, 1)).unwrap();
        assert!(f.formula.is_some());
        assert_eq!(f.value.display(), "by");
    });
}

#[gpui::test]
fn a_protected_sheet_keeps_its_cells_and_the_skipped_ones_are_said(cx: &mut gpui::TestAppContext) {
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    c.update(cx, |this, _cx| {
        two_sheets(this);
        this.book.sheets[1].protected = true;
        this.sp.find = Editor::new("a");
        this.sp.repl = Editor::new("q");
        this.sp.within = Within::Workbook;
        this.sp_search();
        this.sp_replace_all();
        assert_eq!(this.book.sheets[1].get(Pos::new(0, 0)).unwrap().value.display(), "xa");
        assert_eq!(this.book.sheets[0].get(Pos::new(0, 0)).unwrap().value.display(), "qq qq");
        assert!(this.status.to_string().contains('1'), "{}", this.status);
        // the sheet that is shown is protected: nothing is replaced
        this.active = 1;
        let before = dump(this);
        this.sp_replace_all();
        assert_eq!(dump(this), before);
    });
}

/// Letters typed into a field of the panel, or into the box of the filter list, leave the
/// selected cell alone (they started an empty entry in it, and its value was lost)
#[gpui::test]
fn typing_into_the_search_box_keeps_the_selected_cell(cx: &mut gpui::TestAppContext) {
    use gpui::EntityInputHandler as _;
    let (c, cx) = cx.add_window_view(|_, cx| Calc::new(None, cx));
    c.update_in(cx, |this, w, cx| {
        two_sheets(this);
        this.sync_input();
        let before = dump(this);
        for field in [0u8, 1, 2] {
            this.sp_show(true);
            this.sp.field = field;
            this.replace_text_in_range(None, "a", w, cx);
            this.replace_and_mark_text_in_range(None, "b", None, w, cx);
            this.replace_text_in_range(None, "b", w, cx);
            assert!(!this.editing(), "field {field} edits the cell");
        }
        assert_eq!(this.sp.find.text(), "ab");
        this.sp_close();
        this.filter_panel = Some((0, Editor::new("")));
        this.replace_text_in_range(None, "a", w, cx);
        assert_eq!(this.filter_panel.as_ref().unwrap().1.text(), "a");
        assert!(!this.editing(), "the box of the filter list edits the cell");
        this.filter_panel = None;
        this.commit();
        assert_eq!(dump(this), before);
        // Without a field the letters still go to the cell
        this.replace_text_in_range(None, "z", w, cx);
        assert_eq!(this.input.text(), "z");
    });
}

/// Up, Down and Enter work on an open drop-down of the panel; Enter replaces nothing then
#[gpui::test]
fn the_drop_downs_of_the_panel_take_the_keys(cx: &mut gpui::TestAppContext) {
    let (c, cx) = cx.add_window_view(|_, cx| Calc::new(None, cx));
    c.update_in(cx, |this, w, cx| {
        two_sheets(this);
        let before = dump(this);
        this.sp_show(true);
        this.sp.find = Editor::new("a");
        this.sp.repl = Editor::new("q");
        this.sp.field = 1;
        this.sp.combo = Some(0);
        this.a_down(&ui::Down, w, cx);
        assert!(this.sp.within == Within::Workbook);
        this.a_enter(&ui::Enter, w, cx);
        assert!(this.sp.combo.is_none());
        this.sp.combo = Some(2);
        this.a_down(&ui::Down, w, cx);
        this.a_down(&ui::Down, w, cx);
        assert!(this.sp.values);
        this.a_up(&ui::Up, w, cx);
        assert!(!this.sp.values);
        assert_eq!(dump(this), before);
    });
}

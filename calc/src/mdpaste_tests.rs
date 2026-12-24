//! Tests of pasting a Markdown table into the sheet, and of Ctrl+Shift+V

use super::*;
use book::Value;

fn clip(cx: &mut Context<Calc>, t: &str) {
    cx.write_to_clipboard(gpui::ClipboardItem::new_string(t.to_string()));
}
fn val(c: &Calc, a: &str) -> Value {
    c.sheet().value(p(a)).clone()
}
fn p(a: &str) -> Pos {
    Pos::parse(a).unwrap()
}
fn txt(s: &str) -> Value {
    Value::Text(s.into())
}
fn at(c: &mut Calc, a: &str) {
    c.anchor = None;
    c.cursor = p(a);
    c.sync_input();
}

const TABLE: &str = "| 品名 | 数 | 率 | 日付 | 比 |\n|:---|---:|---|---|---|\n| **りんご** | 1,200 | 50% | 2026-12-24 | 1-2 |\n| みかん | 3 | `=B3*2` | [x](https://example.com) | 3/4 |\n";

#[gpui::test]
fn a_markdown_table_goes_into_cells(cx: &mut gpui::TestAppContext) {
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    c.update(cx, |this, cx| {
        clip(cx, TABLE);
        at(this, "A1");
        this.paste_now(cx);
        assert_eq!((val(this, "A1"), val(this, "B1")), (txt("品名"), txt("数")));
        assert_eq!((val(this, "A2"), val(this, "B2")), (txt("りんご"), Value::Number(1200.0)), "no marks, and a number");
        assert_eq!(val(this, "C2"), Value::Number(0.5));
        assert!(matches!(val(this, "D2"), Value::Number(_)), "a date");
        assert_eq!((val(this, "E2"), val(this, "E3")), (txt("1-2"), txt("3/4")), "not dates");
        assert_eq!((val(this, "C3"), val(this, "D3")), (Value::Number(6.0), txt("x")), "a formula works");
        assert_eq!(val(this, "A4"), Value::Empty, "the line under the header is no row");
        // A line break in a cell
        clip(cx, "| a |\n|---|\n| b<br>c |");
        at(this, "G1");
        this.paste_now(cx);
        assert_eq!(val(this, "G2"), txt("b\nc"));
        assert!(this.sheet().get(p("G2")).unwrap().fmt.wrap);
        // The row is as high as the two lines, and undo gives the old height back
        assert!(this.sheet().row_height.get(&1).is_some_and(|h| *h > 30.0), "{:?}", this.sheet().row_height);
        this.undo_now();
        assert_eq!(this.sheet().row_height.get(&1), None);
        clip(cx, TABLE);
        at(this, "A1");
        // One step of undo
        this.undo_now();
        assert_eq!((val(this, "A1"), val(this, "B2")), (Value::Empty, Value::Empty));
        // Ctrl+Shift+V: the characters, one line in one cell
        this.paste_values_now(cx);
        assert_eq!(val(this, "A1"), txt("| 品名 | 数 | 率 | 日付 | 比 |"));
        assert_eq!(val(this, "B1"), Value::Empty);
    });
}

#[gpui::test]
fn text_that_is_no_markdown_table_is_pasted_as_before(cx: &mut gpui::TestAppContext) {
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    c.update(cx, |this, cx| {
        clip(cx, "**a**\t1\n- b\t2-3");
        at(this, "A1");
        this.paste_now(cx);
        assert_eq!((val(this, "A1"), val(this, "B1")), (txt("**a**"), Value::Number(1.0)));
        assert_eq!((val(this, "A2"), val(this, "B2")), (txt("- b"), txt("2-3")));
    });
}

#[gpui::test]
fn while_a_cell_is_typed_in_the_characters_go_into_it(cx: &mut gpui::TestAppContext) {
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    c.update(cx, |this, cx| {
        clip(cx, TABLE);
        for values in [false, true] {
            at(this, "A1");
            this.input = Editor::new("x");
            this.input.move_to(1, false);
            assert!(this.editing());
            if values { this.paste_values_now(cx) } else { this.paste_now(cx) }
            assert_eq!(this.input.text(), format!("x{TABLE}"), "values: {values}");
            assert_eq!(val(this, "B1"), Value::Empty);
        }
    });
}

#[gpui::test]
fn a_locked_cell_takes_no_pasted_table_and_no_pasted_values(cx: &mut gpui::TestAppContext) {
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    c.update(cx, |this, cx| {
        this.sheet_mut().set(p("A1"), book::Cell::input("keep"));
        // The cell of the cursor is open, the others are locked
        let mut open = book::Cell::default();
        open.fmt.unlocked = true;
        this.sheet_mut().set(p("C1"), open);
        this.book.sheets[0].protected = true;
        clip(cx, TABLE);
        at(this, "C1");
        this.paste_now(cx);
        assert_eq!((val(this, "C1"), val(this, "D1")), (Value::Empty, Value::Empty));
        for mode in ["values", "formulas", "transpose"] {
            at(this, "A1");
            this.paste_special(mode, cx);
            assert_eq!(val(this, "A1"), txt("keep"), "{mode}");
            assert_eq!(val(this, "A2"), Value::Empty, "{mode}");
        }
        // The Paste Special window
        at(this, "A1");
        this.paste_special_ok(crate::pastedlg::PasteDlg { what: 0, op: 0, skip_blanks: false, transpose: false }, cx);
        assert_eq!((val(this, "A1"), val(this, "A2")), (txt("keep"), Value::Empty));
        // One line into the open cell is fine
        clip(cx, "ok");
        at(this, "C1");
        this.paste_values_now(cx);
        assert_eq!(val(this, "C1"), txt("ok"));
    });
}

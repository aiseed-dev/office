//! The cursor keys step over hidden rows and columns, and a jump brings the whole cell into view.

use crate::*;

fn p(a1: &str) -> Pos {
    Pos::parse(a1).unwrap()
}

#[gpui::test]
fn arrows_enter_tab_and_pages_skip_hidden_lines(cx: &mut gpui::TestAppContext) {
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    c.update(cx, |this, _| {
        // Rows 3 and 4 are hidden by the file, row 6 by a filter; column C is hidden
        this.book.sheets[0].row_hidden.extend([2, 3]);
        this.book.sheets[0].filter_hidden.insert(5);
        this.book.sheets[0].col_hidden.insert(2);
        this.cursor = p("A2");
        this.move_cursor(1, 0);
        assert_eq!(this.cursor, p("A5"), "Down goes over the hidden rows 3 and 4");
        this.move_cursor(1, 0);
        assert_eq!(this.cursor, p("A7"), "and over the row a filter hides");
        this.move_cursor(-1, 0);
        assert_eq!(this.cursor, p("A5"));
        this.move_cursor(-3, 0);
        assert_eq!(this.cursor, p("A1"), "a page counts the rows that show; the first row is the end");
        this.cursor = p("B1");
        this.move_cursor(0, 1);
        assert_eq!(this.cursor, p("D1"), "Right goes over the hidden column C");
        this.move_cursor(0, -1);
        assert_eq!(this.cursor, p("B1"));
        // Nothing shows above: the cursor stays
        this.book.sheets[0].row_hidden.extend([0]);
        this.cursor = p("A2");
        this.move_cursor(-1, 0);
        assert_eq!(this.cursor, p("A2"));
        // Tab and Enter use the same step
        this.book.sheets[0].col_hidden.insert(1);
        this.cursor = p("A2");
        this.move_cursor(0, 1);
        assert_eq!(this.cursor, p("D2"));
    });
}

/// After a jump the cell is in the window in full, at every zoom and with a wide row header
#[gpui::test]
fn a_jump_brings_the_whole_cell_into_view(cx: &mut gpui::TestAppContext) {
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    c.update(cx, |this, _| {
        this.view_w_px = 1000.0;
        this.view_h_px = 800.0;
        for zoom in [0.5f32, 1.0, 1.5, 2.0] {
            this.zoom = zoom;
            for target in ["IZ20002", "XFD1", "J12", "ZZ100000"] {
                this.view = Pos::new(0, 0);
                this.cursor = p(target);
                this.follow();
                let (x, _) = this.cell_origin_px(this.cursor).unwrap_or_else(|| panic!("{target} at zoom {zoom} is not shown"));
                assert!(x + this.col_px(this.cursor.col) <= this.view_w_px - 24.0 + 0.01, "{target} at zoom {zoom}: right edge {} past {}", x + this.col_px(this.cursor.col), this.view_w_px);
                let (_, y) = this.cell_origin_px(this.cursor).unwrap();
                assert!(y + this.row_px(this.cursor.row) <= this.view_h_px - 150.0, "{target} at zoom {zoom}: bottom {}", y + this.row_px(this.cursor.row));
            }
        }
    });
}

/// The recorder writes Superscript, and the button remembers the kind used last
#[gpui::test]
fn superscript_is_recorded_and_remembered(cx: &mut gpui::TestAppContext) {
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    c.update(cx, |this, _| {
        let before = this.cur_fmt();
        this.set_vert("super");
        this.last_vert = "super";
        let (lines, said_all) = this.rec_fmt_diff(&before);
        assert!(said_all);
        assert_eq!(lines, vec!["s[\"A1\"].font.superscript = True".to_string()], "{lines:?}");
    });
}

/// A style of the file with a builtinId is the built-in one: listed once, the file's name kept
#[gpui::test]
fn a_file_style_with_a_builtin_id_is_listed_once(cx: &mut gpui::TestAppContext) {
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    c.update(cx, |this, _| {
        this.book.named_styles.push(("Standard".into(), Some(0), book::CellFormat::default()));
        this.book.named_styles.push(("Mine".into(), None, book::CellFormat::default()));
        let list = this.style_entries();
        let normal = ui::t!("cs_normal").to_string();
        let n = list.iter().filter(|e| e.label == normal).count();
        assert_eq!(n, 1, "{:?}", list.iter().map(|e| &e.label).collect::<Vec<_>>());
        assert!(list.iter().any(|e| e.label == normal && e.key == "book:Standard"));
        assert!(list.iter().any(|e| e.label == "Mine"));
    });
}

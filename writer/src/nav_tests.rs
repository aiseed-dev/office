//! Arrows, Home/End and Ctrl+Home/End through tables (Euro-Office, `CTable.MoveCursorUp/Down`)

use crate::*;

struct Blank;
impl gpui::Render for Blank {
    fn render(&mut self, _: &mut gpui::Window, _: &mut gpui::Context<Self>) -> impl gpui::IntoElement {
        gpui::div()
    }
}

fn open(cx: &mut gpui::TestAppContext, d: Document) -> gpui::Entity<Writer> {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    let _ = cx.add_window(|_, _| Blank);
    w.update(cx, |this, _| {
        this.native = false;
        this.view_only = false;
        this.set_doc(d);
        this.lay();
    });
    w
}

fn para(t: &str) -> typeset::Paragraph {
    typeset::Paragraph {
        runs: vec![typeset::Run { text: t.into(), size_pt: None, font: None, fmt: Default::default() }],
        ..Default::default()
    }
}

/// A cell; `\n` parts its paragraphs
fn cell(t: &str) -> typeset::Cellbox {
    typeset::Cellbox { paragraphs: t.split('\n').map(para).collect(), ..Default::default() }
}

fn table(rows: Vec<Vec<typeset::Cellbox>>) -> typeset::Block {
    let n = rows.iter().map(|r| r.iter().map(|c| c.span().max(1)).sum::<usize>()).max().unwrap_or(1);
    typeset::Block::Table(typeset::Table { col_mm: vec![40.0; n], rows, ..Default::default() })
}

fn doc(blocks: Vec<typeset::Block>) -> Document {
    let mut d = Document::plain("");
    d.blocks = blocks;
    d
}

fn p(t: &str) -> typeset::Block {
    typeset::Block::Para(para(t))
}

fn grid() -> typeset::Block {
    table(vec![vec![cell("a1"), cell("b1")], vec![cell("a2"), cell("b2")]])
}

/// Where the caret is: "body:<text of the paragraph>:<bytes into it>" or "r,c:<bytes>"
fn at(this: &Writer) -> String {
    match this.target {
        Target::Body => {
            let text = this.ed.text();
            let pos = this.ed.cursor();
            let s = text[..pos].rfind('\n').map_or(0, |i| i + 1);
            let line = text[s..].split('\n').next().unwrap();
            format!("body:{line}:{}", pos - s)
        }
        Target::Cell { table, row, col } => format!("{table}/{row},{col}:{}", this.ed.cursor()),
    }
}

fn walk(this: &mut Writer, down: bool, n: usize) -> Vec<String> {
    (0..n)
        .map(|_| {
            this.nav_vertical(down, false);
            at(this)
        })
        .collect()
}

#[gpui::test]
fn down_and_up_go_through_the_cells(cx: &mut gpui::TestAppContext) {
    let w = open(cx, doc(vec![p("before"), grid(), p("after")]));
    w.update(cx, |this, _| {
        assert_eq!(walk(this, true, 4), ["0/0,0:0", "0/1,0:0", "body:after:0", "body:after:0"]);
        assert_eq!(walk(this, false, 4), ["0/1,0:0", "0/0,0:0", "body:before:0", "body:before:0"]);
    });
}

/// The column is the one at the caret's x
#[gpui::test]
fn the_column_follows_the_caret(cx: &mut gpui::TestAppContext) {
    let w = open(cx, doc(vec![p("before"), grid(), p("after")]));
    w.update(cx, |this, _| {
        this.nav_set_for_test(Some((0, 0, 1)), 1);
        assert_eq!(walk(this, true, 1), ["0/1,1:1"]);
        assert_eq!(walk(this, false, 1), ["0/0,1:1"]);
    });
}

/// Lines and paragraphs of a cell are walked before the next row
#[gpui::test]
fn several_lines_in_a_cell(cx: &mut gpui::TestAppContext) {
    let t = table(vec![vec![cell("one\ntwo"), cell("x")], vec![cell("z"), cell("y")]]);
    let w = open(cx, doc(vec![p("before"), t, p("after")]));
    w.update(cx, |this, _| {
        assert_eq!(walk(this, true, 4), ["0/0,0:0", "0/0,0:4", "0/1,0:0", "body:after:0"]);
        assert_eq!(walk(this, false, 4), ["0/1,0:0", "0/0,0:4", "0/0,0:0", "body:before:0"]);
    });
}

#[gpui::test]
fn merged_cells(cx: &mut gpui::TestAppContext) {
    let mut wide = cell("wide");
    wide.col_span = 2;
    let mut start = cell("tall");
    start.v_merge = typeset::VMerge::Start;
    let mut go = cell("");
    go.v_merge = typeset::VMerge::Continue;
    let t = table(vec![vec![wide], vec![start, cell("b2")], vec![go, cell("b3")], vec![cell("a4"), cell("b4")]]);
    let w = open(cx, doc(vec![p("before"), t, p("after")]));
    w.update(cx, |this, _| {
        // down the left column: the merged cell is one step
        assert_eq!(walk(this, true, 4), ["0/0,0:0", "0/1,0:0", "0/3,0:0", "body:after:0"]);
        assert_eq!(walk(this, false, 4), ["0/3,0:0", "0/1,0:0", "0/0,0:0", "body:before:0"]);
        // the right column goes row by row
        this.nav_set_for_test(Some((0, 1, 1)), 0);
        assert_eq!(walk(this, true, 2), ["0/2,1:0", "0/3,1:0"]);
    });
}

#[gpui::test]
fn tables_at_the_ends_and_next_to_each_other(cx: &mut gpui::TestAppContext) {
    let w = open(cx, doc(vec![grid(), grid()]));
    w.update(cx, |this, _| {
        this.nav_doc_edge(false, false);
        assert_eq!(at(this), "0/0,0:0");
        assert_eq!(walk(this, false, 1), ["0/0,0:0"]);
        assert_eq!(walk(this, true, 3), ["0/1,0:0", "1/0,0:0", "1/1,0:0"]);
        this.nav_doc_edge(true, false);
        assert_eq!(at(this), "1/1,1:2");
        this.nav_doc_edge(false, false);
        assert_eq!(at(this), "0/0,0:0");
    });
}

#[gpui::test]
fn left_and_right_cross_the_cells(cx: &mut gpui::TestAppContext) {
    let w = open(cx, doc(vec![p("ab"), grid(), p("cd")]));
    w.update(cx, |this, _| {
        this.ed.move_to(2, false);
        let mut seen = Vec::new();
        for _ in 0..6 {
            if !this.nav_horizontal(true, false) {
                this.ed.move_char(true, false);
            }
            seen.push(at(this));
        }
        assert_eq!(seen, ["0/0,0:0", "0/0,0:1", "0/0,0:2", "0/0,1:0", "0/0,1:1", "0/0,1:2"]);
        this.nav_set_for_test(Some((0, 1, 1)), 2);
        assert!(this.nav_horizontal(true, false));
        assert_eq!(at(this), "body:cd:0");
        assert!(this.nav_horizontal(false, false));
        assert_eq!(at(this), "0/1,1:2");
        this.nav_set_for_test(Some((0, 0, 0)), 0);
        assert!(this.nav_horizontal(false, false));
        assert_eq!(at(this), "body:ab:2");
    });
}

/// Shift+Down from text takes whole rows; inside a table it takes a block of cells
#[gpui::test]
fn shift_arrows_into_and_through_a_table(cx: &mut gpui::TestAppContext) {
    let w = open(cx, doc(vec![p("before"), grid(), p("after")]));
    w.update(cx, |this, _| {
        this.ed.move_to(2, false);
        this.nav_vertical(true, true);
        assert_eq!(this.range_of().unwrap().rows, [(0, 0, 0)]);
        assert_eq!(this.range_of().unwrap().body, 2..6);
        this.nav_vertical(true, true);
        assert_eq!(this.range_of().unwrap().rows, [(0, 0, 1)]);
        this.nav_vertical(true, true);
        assert_eq!(this.range_of().unwrap().rows, [(0, 0, 1)]);
        let body = this.range_of().unwrap().body;
        // into "after" (byte 7 on) at the caret's x
        assert!(body.start == 2 && body.end > 7, "{body:?}");
        this.nav_vertical(false, true);
        this.nav_vertical(false, true);
        this.nav_vertical(false, true);
        assert!(this.extent.is_none(), "back at the start");
        assert_eq!(this.ed.selection(), 2..2);
        // from a cell downwards
        this.nav_set_for_test(Some((0, 0, 1)), 1);
        this.nav_vertical(true, true);
        assert_eq!(this.range_of().unwrap().cells, Some((0, 0, 1, 1, 1)));
        // Right at the end of a cell takes the next cell
        this.nav_set_for_test(Some((0, 0, 0)), 2);
        assert!(this.nav_horizontal(true, true));
        assert_eq!(this.range_of().unwrap().cells, Some((0, 0, 0, 0, 1)));
        // Down without Shift leaves the selection from its end
        this.nav_vertical(true, false);
        assert!(this.extent.is_none());
        assert!(at(this).starts_with("0/1,"), "{}", at(this));
    });
}

/// An empty cell or paragraph at the end of a Shift selection is still selected
#[gpui::test]
fn shift_down_into_an_empty_cell(cx: &mut gpui::TestAppContext) {
    let t = table(vec![vec![cell(""), cell("")]]);
    let w = open(cx, doc(vec![p("before"), t, p("")]));
    w.update(cx, |this, _| {
        this.ed.move_to(1, false);
        this.nav_vertical(true, true);
        assert_eq!(this.range_of().unwrap().rows, [(0, 0, 0)]);
    });
}

/// Down keeps its x through a short line
#[gpui::test]
fn the_x_is_kept_through_a_short_line(cx: &mut gpui::TestAppContext) {
    let w = open(cx, doc(vec![p("abcdefgh"), p("a"), p("abcdefgh")]));
    w.update(cx, |this, _| {
        this.ed.move_to(6, false);
        assert_eq!(walk(this, true, 2), ["body:a:1", "body:abcdefgh:6"]);
    });
}

/// From below, a selection that takes nothing of the paragraph after the table is a block of
/// cells (Euro-Office: Delete empties them)
#[gpui::test]
fn shift_up_into_a_table_from_below_takes_cells(cx: &mut gpui::TestAppContext) {
    let w = open(cx, doc(vec![p("before"), grid(), p("after")]));
    w.update(cx, |this, _| {
        this.ed.move_to(7, false);
        this.nav_vertical(false, true);
        assert_eq!(this.range_of().unwrap().cells, Some((0, 1, 1, 0, 1)));
        assert!(this.nav_horizontal(false, true));
        assert_eq!(this.range_of().unwrap().cells, Some((0, 0, 1, 0, 1)));
        this.extent_clear();
        assert_eq!(this.doc.tables().next().unwrap().rows.len(), 2);
        assert!(this.doc.tables().next().unwrap().rows.iter().flatten().all(|c| cell_text(c).is_empty()));
    });
}

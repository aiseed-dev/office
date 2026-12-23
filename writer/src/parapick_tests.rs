//! Smaller differences from Euro-Office when deleting: a paragraph picked by three clicks goes
//! with its mark, everything selected and deleted leaves a plain paragraph, and Delete before a
//! table takes the paragraph into the first cell

use crate::findall_tests::Blank;
use crate::*;

fn para(t: &str, align: typeset::Align) -> typeset::Paragraph {
    typeset::Paragraph {
        runs: vec![typeset::Run { text: t.into(), size_pt: None, font: None, fmt: Default::default() }],
        align,
        ..Default::default()
    }
}

fn open(cx: &mut gpui::TestAppContext) -> gpui::Entity<Writer> {
    let mut d = Document::plain("");
    let cell = |t: &str| typeset::Cellbox { paragraphs: vec![para(t, Default::default())], ..Default::default() };
    d.blocks = vec![
        typeset::Block::Para(para("alpha", Default::default())),
        typeset::Block::Para(para("beta", typeset::Align::Center)),
        typeset::Block::Para(para("before", Default::default())),
        typeset::Block::Table(typeset::Table { col_mm: vec![30.0, 30.0], rows: vec![vec![cell("c1"), cell("c2")]], ..Default::default() }),
        typeset::Block::Para(para("after", typeset::Align::Right)),
    ];
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, _| {
        this.native = false;
        this.view_only = false;
        this.set_doc(d);
        this.lay();
    });
    w
}

fn texts(this: &Writer) -> Vec<String> {
    this.doc.paragraphs().map(|p| p.runs.iter().map(|r| r.text.as_str()).collect()).collect()
}

#[gpui::test]
fn delete_of_a_paragraph_picked_by_three_clicks_leaves_no_empty_paragraph(cx: &mut gpui::TestAppContext) {
    let w = open(cx);
    let win = cx.add_window(|_, _| Blank);
    win.update(cx, |_, window, app| {
        w.update(app, |this, cx| {
            this.ed.move_to("alpha\nbe".len(), false);
            this.select_paragraph();
            this.new_action();
            this.delete(&ui::Delete, window, cx);
            assert_eq!(texts(this), ["alpha", "before", "after"]);
            assert_eq!(this.doc.paragraphs().nth(1).unwrap().align, typeset::Align::Left);
        })
    })
    .unwrap();
}

#[gpui::test]
fn everything_deleted_leaves_a_plain_paragraph(cx: &mut gpui::TestAppContext) {
    let w = open(cx);
    let win = cx.add_window(|_, _| Blank);
    win.update(cx, |_, window, app| {
        w.update(app, |this, cx| {
            this.select_all(&ui::SelectAll, window, cx);
            this.new_action();
            this.delete(&ui::Delete, window, cx);
            assert_eq!(texts(this), [""]);
            assert_eq!(this.doc.blocks.len(), 1);
            assert_eq!(this.doc.paragraphs().next().unwrap().align, typeset::Align::Left);
        })
    })
    .unwrap();
}

#[gpui::test]
fn delete_before_a_table_takes_the_paragraph_into_the_first_cell(cx: &mut gpui::TestAppContext) {
    let w = open(cx);
    let win = cx.add_window(|_, _| Blank);
    win.update(cx, |_, window, app| {
        w.update(app, |this, cx| {
            this.ed.move_to("alpha\nbeta\nbefore".len(), false);
            this.new_action();
            this.delete(&ui::Delete, window, cx);
            assert_eq!(texts(this), ["alpha", "beta", "after"]);
            assert_eq!(cell_text(&this.doc.tables().next().unwrap().rows[0][0]), "beforec1");
            assert_eq!(this.target, Target::Cell { table: 0, row: 0, col: 0 });
            assert_eq!(this.ed.cursor(), "before".len());
            this.new_action();
            this.undo(&ui::Undo, window, cx);
            assert_eq!(texts(this), ["alpha", "beta", "before", "after"]);
            assert_eq!(cell_text(&this.doc.tables().next().unwrap().rows[0][0]), "c1");
        })
    })
    .unwrap();
}

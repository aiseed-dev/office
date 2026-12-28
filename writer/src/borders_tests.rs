//! The Borders button and its list (see `borders.rs`): the sides take the width and the colour
//! of the list, the other sides keep the pens of the file, one Undo takes a press back, and the
//! file written has the pens.

use crate::*;

struct Blank;
impl gpui::Render for Blank {
    fn render(&mut self, _: &mut gpui::Window, _: &mut gpui::Context<Self>) -> impl gpui::IntoElement {
        gpui::div()
    }
}

fn setup(cx: &mut gpui::TestAppContext) -> (gpui::WindowHandle<Blank>, gpui::Entity<Writer>) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    let win = cx.add_window(|_, _| Blank);
    (win, w)
}

fn with<R>(
    win: &gpui::WindowHandle<Blank>,
    w: &gpui::Entity<Writer>,
    cx: &mut gpui::TestAppContext,
    f: impl FnOnce(&mut Writer, &mut gpui::Window, &mut gpui::Context<Writer>) -> R,
) -> R {
    win.update(cx, |_, window, app| w.update(app, |this, cx| f(this, window, cx))).unwrap()
}

fn xml_of(this: &Writer) -> String {
    ooxml::write_document_xml(&this.doc_for_save(None))
}

/// A paragraph whose file gives a dashed red top (space 4) and a double blue bottom
fn bordered() -> Document {
    let pen = |v: &str, sz: &str, sp: &str, c: &str| typeset::BorderPen::parse(v, Some(sz), Some(sp), Some(c));
    let mut d = Document::plain("one\ntwo");
    if let Some(typeset::Block::Para(p)) = d.blocks.first_mut() {
        p.border = typeset::ParaBorder { top: true, bottom: true, space_pt: 4.0, w_pt: 1.5, ..Default::default() };
        p.border.pens = [pen("dashed", "8", "4", "FF0000"), None, pen("double", "12", "4", "0000FF"), None, None];
        p.border_explicit = true;
    }
    d
}

#[gpui::test]
fn a_side_from_the_list_keeps_the_pens_of_the_other_sides(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, window, cx| {
        this.native = false;
        this.view_only = false;
        this.set_doc(bordered());
        this.lay();
        this.ed.move_to(1, false);
        this.choose_list("sp-bdwidth", "3", cx);
        this.choose_list("sp-bdcolour", "00AA00", cx);
        this.choose_list("sp-borders", "left", cx);
        let xml = xml_of(this);
        assert!(xml.contains(r#"<w:top w:val="dashed" w:sz="8" w:space="4" w:color="FF0000"/>"#), "{xml}");
        assert!(xml.contains(r#"<w:bottom w:val="double" w:sz="12" w:space="4" w:color="0000FF"/>"#), "{xml}");
        assert!(xml.contains(r#"<w:left w:val="single" w:sz="24" w:space="0" w:color="00AA00"/>"#), "{xml}");
        // The side that is on with the width and colour is taken off by the same press
        this.choose_list("sp-borders", "left", cx);
        assert!(!xml_of(this).contains("<w:left w:val=\"single\""), "{}", xml_of(this));
        // One Undo takes one press back
        this.choose_list("sp-borders", "right", cx);
        assert!(xml_of(this).contains("<w:right w:val=\"single\" w:sz=\"24\""));
        this.undo(&ui::Undo, window, cx);
        let xml = xml_of(this);
        assert!(!xml.contains("<w:right w:val=\"single\""), "{xml}");
        assert!(xml.contains(r#"w:val="double" w:sz="12" w:space="4""#), "{xml}");
    });
}

#[gpui::test]
fn the_button_repeats_the_last_kind_and_shows_its_state(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, _window, cx| {
        this.native = false;
        this.set_doc(Document::plain("one\ntwo"));
        this.lay();
        this.ed.move_to(1, false);
        assert!(!this.toggled("borders"));
        this.run_cmd("borders", cx);
        assert!(this.toggled("borders"), "the four outer sides are drawn");
        this.run_cmd("borders", cx);
        assert!(!this.toggled("borders"));
        this.choose_list("sp-borders", "bottom", cx);
        this.run_cmd("borders", cx);
        assert!(!this.toggled("borders"), "the button now repeats Bottom: the same width and colour take it off");
    });
}

#[gpui::test]
fn the_side_of_a_cell_goes_with_its_neighbour_in_one_step(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, window, cx| {
        let cell = |t: &str| typeset::Cellbox {
            paragraphs: vec![typeset::Paragraph { runs: vec![typeset::Run { text: t.into(), size_pt: None, font: None, fmt: Default::default() }], ..Default::default() }],
            ..Default::default()
        };
        let mut d = Document::plain("before");
        d.blocks.push(typeset::Block::Table(typeset::Table {
            col_mm: vec![30.0; 2],
            rows: vec![vec![cell("a1"), cell("b1")], vec![cell("a2"), cell("b2")]],
            ..Default::default()
        }));
        this.native = false;
        this.view_only = false;
        this.set_doc(d);
        this.lay();
        let at = this.page.cell_boxes.first().map(|b| (b.x_mm, b.top_mm)).unwrap();
        this.switch_target(Target::Cell { table: 0, row: 0, col: 0 });
        let _ = at;
        this.choose_list("sp-bdwidth", "2.25", cx);
        this.choose_list("sp-borders", "bottom", cx);
        let t = this.doc.tables().next().unwrap();
        assert_eq!(t.rows[0][0].borders.bottom, Some(true));
        assert_eq!(t.rows[1][0].borders.top, Some(true), "the cell below says the same");
        assert_eq!(t.rows[0][1].borders.bottom, None, "the others are left alone");
        let xml = xml_of(this);
        assert!(xml.contains(r#"<w:bottom w:val="single" w:sz="18" w:space="0" w:color="auto"/>"#), "{xml}");
        this.undo(&ui::Undo, window, cx);
        let t = this.doc.tables().next().unwrap();
        assert_eq!((t.rows[0][0].borders.bottom, t.rows[1][0].borders.top), (None, None), "one Undo for both cells");
    });
}

/// Inside and Inside Vertical are greyed in the Borders list outside a table: a press, also
/// with the keyboard, changes nothing and starts no Undo step
#[gpui::test]
fn a_greyed_row_of_the_border_list_does_nothing(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, window, cx| {
        this.native = false;
        this.view_only = false;
        this.set_doc(bordered());
        this.lay();
        this.ed.move_to(1, false);
        let before = xml_of(this);
        this.dirty = false;
        this.choose_list("sp-borders", "inner", cx);
        this.choose_list("sp-borders", "innerv", cx);
        assert_eq!(xml_of(this), before);
        assert!(!this.dirty, "the document is not changed");
        // the next Undo takes back nothing of the document
        this.choose_list("sp-borders", "left", cx);
        this.undo(&ui::Undo, window, cx);
        assert_eq!(xml_of(this), before);
    });
}

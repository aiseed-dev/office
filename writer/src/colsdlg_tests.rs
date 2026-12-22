//! The Columns list and its window (see `colsdlg.rs`): what they write into the section, what
//! the list shows as chosen, and that a file's columns survive a save.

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

fn sect_xml(this: &Writer) -> String {
    let xml = ooxml::write_document_xml(&this.doc_for_save(None));
    let i = xml.find("<w:sectPr").unwrap_or(0);
    xml[i..].to_string()
}

#[gpui::test]
fn the_list_sets_equal_and_unequal_columns_of_the_section_at_the_caret(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    win.update(cx, |_, _window, app| {
        w.update(app, |this, cx| {
            this.native = false;
            this.view_only = false;
            this.set_doc(typeset::Document::plain("one\ntwo"));
            this.lay();
            this.choose_list("columns", "2", cx);
            let x = sect_xml(this);
            assert!(x.contains(r#"<w:cols w:num="2" w:space="709"/>"#), "Euro-Office's 1.25 cm: {x}");
            assert_eq!(this.columns_checked(), Some("2"));
            this.choose_list("columns", "left", cx);
            let x = sect_xml(this);
            assert!(x.contains(r#"w:equalWidth="0""#) && x.matches("<w:col ").count() == 2, "{x}");
            assert_eq!(this.columns_checked(), Some("left"));
            // The narrow column is a third of the text width less the space
            let pg = this.doc.page.unwrap();
            let total = pg.measure_mm();
            assert!((pg.col_spec.widths_mm[0] - (total - 12.5) / 3.0).abs() < 0.01);
            this.choose_list("columns", "right", cx);
            assert_eq!(this.columns_checked(), Some("right"));
            this.choose_list("columns", "1", cx);
            assert!(!sect_xml(this).contains("<w:cols"), "{}", sect_xml(this));
        });
    })
    .unwrap();
}

#[gpui::test]
fn the_window_keeps_widths_and_spaces_together_and_writes_them(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    win.update(cx, |_, _window, app| {
        w.update(app, |this, cx| {
            this.native = false;
            this.view_only = false;
            this.set_doc(typeset::Document::plain("one\ntwo"));
            this.lay();
            this.choose_list("columns", "advanced", cx);
            assert!(this.dlg.is_some());
            let total = this.dn("d-ctotal");
            this.dlg_set("d-cn", 3.0);
            // Equal: three columns that fill the text width with the space between them
            let (w0, g0) = (this.dn("d-cw0"), this.dn("d-cg0"));
            assert!((3.0 * w0 + 2.0 * g0 - total).abs() < 0.01, "{w0} {g0} {total}");
            // Not equal: the width of the second column is its own and the last one takes the rest
            this.dlg_toggle("d-ceq");
            this.dlg_set("d-cw1", 3.0);
            assert!((this.dn("d-cw1") - 3.0).abs() < 0.001);
            let sum = this.dn("d-cw0") + this.dn("d-cw1") + this.dn("d-cw2") + this.dn("d-cg0") + this.dn("d-cg1");
            assert!((sum - total).abs() < 0.01, "{sum} {total}");
            this.dlg_toggle("d-csep");
            this.dlg_ok();
            let x = sect_xml(this);
            assert!(x.contains(r#"w:num="3""#) && x.contains(r#"w:sep="1""#) && x.contains(r#"w:equalWidth="0""#), "{x}");
            assert_eq!(x.matches("<w:col ").count(), 3, "{x}");
            let pg = this.doc.page.unwrap();
            assert!((pg.col_spec.widths_mm[1] - 30.0).abs() < 0.01);
            // One Undo takes it back
            this.undo_step();
            assert_eq!(this.doc.page.map_or(1, |p| p.cols()), 1);
        });
    })
    .unwrap();
}

/// A section of a file keeps its `w:cols` byte for byte when the columns are not what changes
/// (before, only the number was kept and the widths of the columns were dropped)
#[test]
fn the_columns_of_a_file_stay_as_the_file_wrote_them() {
    let cols = r#"<w:cols w:num="2" w:sep="1" w:equalWidth="0"><w:col w:w="2640" w:space="720"/><w:col w:w="6000"/></w:cols>"#;
    let raw = format!(r#"<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1417" w:right="1701" w:bottom="1417" w:left="1701" w:header="720" w:footer="720" w:gutter="0"/>{cols}</w:sectPr>"#);
    let (n, spec) = typeset::PageSetup::columns_of(&raw);
    let mut pg = typeset::PageSetup { columns: n, col_spec: spec, ..Default::default() };
    // A margin changes, the columns do not
    pg.left_mm = 20.0;
    let out = crate::sectraw::with_page(Some(&raw), &pg);
    assert!(out.contains(cols), "{out}");
    // The number changes: the element is made new
    pg.columns = 3;
    pg.col_spec = typeset::ColumnSpec::NONE;
    let out = crate::sectraw::with_page(Some(&raw), &pg);
    assert!(out.contains(r#"<w:cols w:num="3" w:space="425"/>"#) && !out.contains("<w:col "), "{out}");
}

/// Euro-Office (Document.js `SetColumnProps`): columns chosen with text selected make the
/// selected paragraphs a section of their own, with continuous breaks around it
#[gpui::test]
fn columns_chosen_with_a_selection_make_a_section_of_the_selected_paragraphs(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    win.update(cx, |_, _window, app| {
        w.update(app, |this, cx| {
            this.native = false;
            this.view_only = false;
            this.set_doc(typeset::Document::plain("one\ntwo\nthree\nfour"));
            // a file's last section (a document that has none of its own is tested above)
            this.doc.sect_raw = Some(r#"<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1417" w:right="1417" w:bottom="1417" w:left="1417" w:header="720" w:footer="720" w:gutter="0"/></w:sectPr>"#.into());
            this.lay();
            // from inside "two" to inside "three"
            this.ed.move_to(5, false);
            this.ed.move_to(10, true);
            this.choose_list("columns", "2", cx);
            let xml = ooxml::write_document_xml(&this.doc_for_save(None));
            let sects: Vec<&str> = xml.match_indices("<w:sectPr").map(|(i, _)| &xml[i..xml[i..].find("</w:sectPr>").map_or(xml.len(), |e| i + e)]).collect();
            assert_eq!(sects.len(), 3, "a break before, one after and the last section: {xml}");
            assert!(!sects[0].contains("<w:cols") && !sects[0].contains("continuous"), "the first part as it was: {}", sects[0]);
            assert!(sects[1].contains(r#"<w:cols w:num="2""#) && sects[1].contains(r#"<w:type w:val="continuous"/>"#), "{}", sects[1]);
            assert!(!sects[2].contains("<w:cols") && sects[2].contains(r#"<w:type w:val="continuous"/>"#), "{}", sects[2]);
            // the text is as it was, and one empty paragraph carries the first break
            let text: Vec<String> = this.doc.paragraphs().map(|p| p.runs.iter().map(|r| r.text.as_str()).collect()).collect();
            assert_eq!(text, ["one", "", "two", "three", "four"]);
            assert_eq!(this.ed.selection(), 6..11, "the selection stays on the same text");
            // a second choice of the same columns changes nothing
            let before = this.doc_for_save(None).blocks.len();
            this.choose_list("columns", "2", cx);
            assert_eq!(this.doc_for_save(None).blocks.len(), before);
            // without a selection the section at the caret changes
            this.ed.move_to(7, false);
            this.choose_list("columns", "3", cx);
            let xml = ooxml::write_document_xml(&this.doc_for_save(None));
            assert_eq!(xml.matches("<w:sectPr").count(), 3);
            assert!(xml.contains(r#"<w:cols w:num="3""#), "{xml}");
        });
    })
    .unwrap();
}

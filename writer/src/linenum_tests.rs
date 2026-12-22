//! The Line Numbers list and its window (see `linenum.rs`).

use crate::*;

struct Blank;
impl gpui::Render for Blank {
    fn render(&mut self, _: &mut gpui::Window, _: &mut gpui::Context<Self>) -> impl gpui::IntoElement {
        gpui::div()
    }
}

fn sect_xml(this: &Writer) -> String {
    let xml = ooxml::write_document_xml(&this.doc_for_save(None));
    let i = xml.find("<w:sectPr").unwrap_or(0);
    xml[i..].to_string()
}

#[gpui::test]
fn the_list_sets_the_numbering_of_the_section_and_the_paragraph(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    let win = cx.add_window(|_, _| Blank);
    win.update(cx, |_, window, app| {
        w.update(app, |this, cx| {
            this.native = false;
            this.view_only = false;
            this.set_doc(typeset::Document::plain("one\ntwo\nthree"));
            this.lay();
            assert_eq!(this.line_numbers_checked(), vec!["none".to_string()]);
            this.choose_list("line-numbers", "page", cx);
            let x = sect_xml(this);
            assert!(x.contains(r#"<w:lnNumType w:countBy="1"/>"#), "{x}");
            assert_eq!(this.line_numbers_checked(), vec!["page".to_string()]);
            this.choose_list("line-numbers", "section", cx);
            assert!(sect_xml(this).contains(r#"w:restart="newSection""#));
            this.choose_list("line-numbers", "continuous", cx);
            assert!(sect_xml(this).contains(r#"w:restart="continuous""#));
            // The numbers are lines of the sheet the screen and the print are made from
            this.lay();
            let numbers: Vec<String> = this.page.lines.iter().filter(|l| !l.from_body && l.para0 == usize::MAX && l.cell.is_none())
                .map(|l| l.cells.iter().map(|c| c.ch).collect()).collect();
            assert_eq!(numbers, ["1", "2", "3"]);
            // Suppress for the paragraph at the caret
            this.ed.move_to(5, false); // "two"
            this.choose_list("line-numbers", "suppress", cx);
            assert!(this.line_numbers_checked().contains(&"suppress".to_string()));
            assert!(ooxml::write_document_xml(&this.doc_for_save(None)).contains(r#"<w:suppressLineNumbers w:val="1"/>"#));
            this.lay();
            let numbers: Vec<String> = this.page.lines.iter().filter(|l| !l.from_body && l.para0 == usize::MAX && l.cell.is_none())
                .map(|l| l.cells.iter().map(|c| c.ch).collect()).collect();
            assert_eq!(numbers, ["1", "2"], "the suppressed paragraph is not counted");
            this.choose_list("line-numbers", "suppress", cx);
            assert!(!this.line_numbers_checked().contains(&"suppress".to_string()));
            // One Undo takes the last choice back
            this.undo(&ui::Undo, window, cx);
            assert!(this.line_numbers_checked().contains(&"suppress".to_string()));
            this.choose_list("line-numbers", "none", cx);
            assert!(!sect_xml(this).contains("lnNumType"));
        });
    })
    .unwrap();
}

#[gpui::test]
fn the_window_writes_start_distance_and_step(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    let win = cx.add_window(|_, _| Blank);
    win.update(cx, |_, _window, app| {
        w.update(app, |this, cx| {
            this.native = false;
            this.view_only = false;
            this.set_doc(typeset::Document::plain("one\ntwo"));
            this.lay();
            this.choose_list("line-numbers", "advanced", cx);
            assert!(this.dlg.is_some());
            this.dlg_toggle("d-lnon");
            this.dlg_set("d-lns", 3.0);
            this.dlg_set("d-lnd", 1.0);
            this.dlg_set("d-lnc", 5.0);
            this.dlg_pick("d-lnr", 1);
            this.dlg_ok();
            let x = sect_xml(this);
            // The first line is 3: the file says 2 (Word and Euro-Office write start - 1)
            assert!(x.contains(r#"<w:lnNumType w:countBy="5" w:start="2" w:distance="567" w:restart="newSection"/>"#), "{x}");
            // Opened again it shows what the section has
            this.choose_list("line-numbers", "advanced", cx);
            assert_eq!((this.dn("d-lns"), this.dn("d-lnc"), this.dn("d-lnr")), (3.0, 5.0, 1.0));
        });
    })
    .unwrap();
}

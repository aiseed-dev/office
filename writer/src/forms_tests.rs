//! Text typed next to a check box or a radio button is outside the control; behind the other
//! fields there is a way out of the field (ECMA-376 17.5.2.31 `w:sdt` inline: the content of a
//! check box is its one character, 17.5.2.7 `w14:checkbox`)

use crate::*;

pub(crate) struct Blank;
impl gpui::Render for Blank {
    fn render(&mut self, _: &mut gpui::Window, _: &mut gpui::Context<Self>) -> impl gpui::IntoElement {
        gpui::div()
    }
}

pub(crate) fn setup(cx: &mut gpui::TestAppContext) -> (gpui::WindowHandle<Blank>, gpui::Entity<Writer>) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    let win = cx.add_window(|_, _| Blank);
    (win, w)
}

pub(crate) fn with<R>(
    win: &gpui::WindowHandle<Blank>,
    w: &gpui::Entity<Writer>,
    cx: &mut gpui::TestAppContext,
    f: impl FnOnce(&mut Writer, &mut gpui::Window, &mut gpui::Context<Writer>) -> R,
) -> R {
    win.update(cx, |_, window, app| w.update(app, |this, cx| f(this, window, cx))).unwrap()
}

pub(crate) fn fresh(this: &mut Writer, d: Document) {
    this.native = false;
    this.view_only = false;
    this.track = false;
    this.track_base = None;
    this.set_doc(d);
    this.lay();
}

pub(crate) fn type_text(this: &mut Writer, s: &str) {
    this.before_edit(true);
    this.ed.insert(s);
    this.on_edited();
}

pub(crate) fn xml_of(this: &Writer) -> String {
    ooxml::write_document_xml(&this.doc_for_save(None))
}

/// The text of the `w:sdt` elements of the saved XML, and what stands outside them
fn split_sdt(xml: &str) -> (Vec<String>, String) {
    let mut inside = Vec::new();
    let mut outside = String::new();
    let body = &xml[xml.find("<w:body>").unwrap_or(0)..];
    let mut rest = body;
    while let Some(i) = rest.find("<w:sdt>") {
        outside.push_str(&texts(&rest[..i]));
        let e = rest[i..].find("</w:sdt>").map_or(rest.len(), |e| i + e);
        inside.push(texts(&rest[i..e]));
        rest = &rest[(e + 8).min(rest.len())..];
    }
    outside.push_str(&texts(rest));
    (inside, outside)
}

fn texts(x: &str) -> String {
    let mut s = String::new();
    let mut r = x;
    while let Some(i) = r.find("<w:t") {
        let a = &r[i + 4..];
        if !(a.starts_with('>') || a.starts_with(' ')) {
            r = a;
            continue;
        }
        let Some(g) = a.find('>') else { break };
        let Some(l) = a[g..].find("</w:t>") else { break };
        s.push_str(&a[g + 1..g + l]);
        r = &a[g + l..];
    }
    s
}

fn typing_after_a_box(cx: &mut gpui::TestAppContext, cmd: &'static str, track: bool) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, _window, cx| {
        fresh(this, Document::plain("one\ntwo"));
        if track {
            this.run_cmd("track-changes", cx);
        }
        this.ed.move_to(this.ed.text().len(), false);
        this.run_cmd(cmd, cx);
        type_text(this, "AGREE");
        let (inside, outside) = split_sdt(&xml_of(this));
        assert_eq!(inside.len(), 1, "{}", xml_of(this));
        assert_eq!(inside[0], "☐", "{}", xml_of(this));
        assert!(outside.ends_with("AGREE"), "{outside}");
    });
}

#[gpui::test]
fn text_typed_after_a_check_box_is_saved_outside_it(cx: &mut gpui::TestAppContext) {
    typing_after_a_box(cx, "form-checkbox", false);
}

#[gpui::test]
fn text_typed_after_a_check_box_is_saved_outside_it_with_recording_on(cx: &mut gpui::TestAppContext) {
    typing_after_a_box(cx, "form-checkbox", true);
}

#[gpui::test]
fn text_typed_after_a_radio_button_is_saved_outside_it(cx: &mut gpui::TestAppContext) {
    typing_after_a_box(cx, "form-radio", false);
}

#[gpui::test]
fn text_typed_before_a_check_box_and_after_it_in_an_opened_file_stays_outside(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, _window, cx| {
        // a box that is the whole paragraph, made and saved, then read again
        fresh(this, Document::plain("x"));
        this.ed.move_to(0, false);
        this.run_cmd("form-checkbox", cx);
        let (back, _) = ooxml::parse_document_xml(&xml_of(this));
        fresh(this, back);
        let t = this.ed.text().to_string();
        let at = t.find('☐').expect("box");
        // behind it
        this.ed.move_to(at + "☐".len(), false);
        type_text(this, "B");
        // before it
        this.ed.move_to(at, false);
        type_text(this, "A");
        let (inside, outside) = split_sdt(&xml_of(this));
        assert_eq!(inside, ["☐"], "{}", xml_of(this));
        assert!(outside.contains('A') && outside.contains('B'), "{outside}");
    });
}

#[gpui::test]
fn enter_after_a_check_box_starts_a_paragraph_and_backspace_removes_the_control(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, window, cx| {
        fresh(this, Document::plain("one"));
        this.ed.move_to(this.ed.text().len(), false);
        this.run_cmd("form-checkbox", cx);
        this.enter(&ui::Enter, window, cx);
        type_text(this, "next");
        let xml = xml_of(this);
        let (inside, outside) = split_sdt(&xml);
        assert_eq!(inside, ["☐"], "{xml}");
        assert!(outside.ends_with("next"), "{outside}");
        // Backspace behind the box takes the whole control
        let at = this.ed.text().find('☐').unwrap() + "☐".len();
        this.ed.move_to(at, false);
        this.backspace(&ui::Backspace, window, cx);
        let xml = xml_of(this);
        assert!(!xml.contains("<w:sdt>") && !xml.contains('☐'), "{xml}");
    });
}

/// At the end of a text field that ends its paragraph, typing goes inside it; after the first
/// Right (or End) the typed text is behind the field
#[gpui::test]
fn right_or_end_at_the_end_of_a_text_field_leads_out_of_it(cx: &mut gpui::TestAppContext) {
    for use_end in [false, true] {
        let (win, w) = setup(cx);
        with(&win, &w, cx, |this, window, cx| {
            fresh(this, Document::plain("one"));
            this.ed.move_to(this.ed.text().len(), false);
            this.run_cmd("form-text", cx);
            // typing right at the end of the field stays inside (as in Euro-Office)
            type_text(this, "IN");
            let (inside, _) = split_sdt(&xml_of(this));
            assert!(inside[0].ends_with("IN"), "{inside:?}");
            if use_end {
                this.end(&ui::End, window, cx);
            } else {
                this.right(&ui::Right, window, cx);
            }
            type_text(this, "OUT");
            let xml = xml_of(this);
            let (inside, outside) = split_sdt(&xml);
            assert_eq!(inside.len(), 1, "{xml}");
            assert!(inside[0].ends_with("IN") && !inside[0].contains("OUT"), "{xml}");
            assert!(outside.ends_with("OUT"), "{xml}");
        });
    }
}

/// While a document is protected for filling in forms, Right and End at the end of a field keep
/// the caret in the field (Euro-Office, CInlineLevelSdt.Get_RightPos); the field is the only
/// place that can be typed in
#[gpui::test]
fn right_and_end_at_the_end_of_a_field_stay_in_it_while_forms_are_filled(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, window, cx| {
        fresh(this, Document::plain("one two"));
        this.ed.move_to(0, false);
        this.ed.move_to(3, true);
        this.run_cmd("form-text", cx);
        let end = 3;
        this.ed.move_to(end, false);
        this.run_cmd("prot-doc", cx);
        this.choose_list("prot-doc", "forms", cx);
        this.ed.move_to(end, false);
        this.right(&ui::Right, window, cx);
        assert_eq!(this.ed.cursor(), end, "Right stays at the end of the field");
        this.end(&ui::End, window, cx);
        assert_eq!(this.ed.cursor(), end, "End stays at the end of the field");
    });
}

pub(crate) const NS: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml""#;

fn boxes_doc() -> Document {
    let xml = format!(
        concat!(
            r#"<w:document {ns}><w:body>"#,
            r#"<w:p><w:r><w:t xml:space="preserve">A </w:t></w:r><w:sdt><w:sdtPr><w14:checkbox><w14:checked w14:val="0"/>"#,
            r#"<w14:checkedState w14:val="2612" w14:font="MS Gothic"/><w14:uncheckedState w14:val="2610" w14:font="MS Gothic"/></w14:checkbox></w:sdtPr>"#,
            r#"<w:sdtContent><w:r><w:t>☐</w:t></w:r></w:sdtContent></w:sdt><w:r><w:t xml:space="preserve"> yes</w:t></w:r></w:p>"#,
            r#"<w:p><w:r><w:t xml:space="preserve">Name: </w:t></w:r><w:sdt><w:sdtPr><w:alias w:val="Name"/><w:showingPlcHdr/><w:text/></w:sdtPr>"#,
            r#"<w:sdtContent><w:r><w:rPr><w:color w:val="808080"/></w:rPr><w:t>Click to enter</w:t></w:r></w:sdtContent></w:sdt></w:p>"#,
            r#"</w:body></w:document>"#
        ),
        ns = NS
    );
    ooxml::parse_document_xml(&xml).0
}

#[gpui::test]
fn a_click_on_a_check_box_switches_it_with_the_characters_the_file_gives_it(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, _, _| {
        fresh(this, boxes_doc());
        let t = this.ed.text().to_string();
        let at = t.find('☐').expect("box");
        let one = '☐'.len_utf8();
        let steps = this.undo_stack.len();
        assert!(this.click_toggles_check(at..at + one));
        let t = this.ed.text().to_string();
        assert!(t.contains('☒') && !t.contains('☐'), "{t}");
        assert_eq!(this.undo_stack.len(), steps + 1);
        let xml = xml_of(this);
        assert!(xml.contains(r#"<w14:checked w14:val="1"/>"#), "{xml}");
        assert!(xml.contains("☒"), "{xml}");
        // and back
        let at = this.ed.text().find('☒').unwrap();
        assert!(this.click_toggles_check(at..at + '☒'.len_utf8()));
        assert!(this.ed.text().contains('☐'));
        assert!(xml_of(this).contains(r#"<w14:checked w14:val="0"/>"#));
        // a click on other text is not a switch
        assert!(!this.click_toggles_check(0..1));
    });
}

#[gpui::test]
fn a_click_in_a_field_that_shows_its_hint_selects_the_hint(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, _, _| {
        fresh(this, boxes_doc());
        let t = this.ed.text().to_string();
        let a = t.find("Click").unwrap();
        assert!(this.select_placeholder_at(a + 3));
        let sel = this.ed.selection();
        assert_eq!(&t[sel], "Click to enter");
        // a field that does not show a hint is left alone
        assert!(!this.select_placeholder_at(0));
        // the first letter typed replaces the hint and leaves no hint look behind
        type_text(this, "Bob");
        let xml = xml_of(this);
        assert!(xml.contains("Bob") && !xml.contains("Click to enter"), "{xml}");
        let (inside, _) = split_sdt(&xml);
        assert!(inside.iter().any(|s| s == "Bob"), "{inside:?}");
        assert!(!xml.contains("showingPlcHdr") && !xml.contains("808080"), "{xml}");
    });
}

//! The list and the calendar of a form field, and Tab between fields (ECMA-376 17.5.2.4 `w:date`,
//! 17.5.2.15 `w:dropDownList`, 17.5.2.5 `w:comboBox`)

use crate::forms_tests::*;
use crate::formpop::{FormKey, FormPop};
use crate::*;

fn doc() -> Document {
    let xml = format!(
        concat!(
            r#"<w:document {ns}><w:body>"#,
            r#"<w:p><w:r><w:t xml:space="preserve">Fruit: </w:t></w:r><w:sdt><w:sdtPr><w:alias w:val="Fruit"/><w:id w:val="4"/><w:showingPlcHdr/>"#,
            r#"<w:comboBox w:lastValue="x"><w:listItem w:displayText="Apple" w:value="a"/><w:listItem w:displayText="Pear" w:value="p"/></w:comboBox></w:sdtPr>"#,
            r#"<w:sdtContent><w:r><w:rPr><w:color w:val="808080"/></w:rPr><w:t>Choose</w:t></w:r></w:sdtContent></w:sdt></w:p>"#,
            r#"<w:p><w:r><w:t xml:space="preserve">Size: </w:t></w:r><w:sdt><w:sdtPr><w:alias w:val="Size"/><w:id w:val="5"/>"#,
            r#"<w:dropDownList><w:listItem w:displayText="Small" w:value="s"/><w:listItem w:displayText="Large" w:value="l"/></w:dropDownList></w:sdtPr>"#,
            r#"<w:sdtContent><w:r><w:t>Small</w:t></w:r></w:sdtContent></w:sdt></w:p>"#,
            r#"<w:p><w:r><w:t xml:space="preserve">When: </w:t></w:r><w:sdt><w:sdtPr><w:alias w:val="When"/><w:id w:val="6"/><w:showingPlcHdr/>"#,
            r#"<w:date><w:dateFormat w:val="yyyy&quot;年&quot;M&quot;月&quot;d&quot;日&quot;"/><w:lid w:val="ja-JP"/></w:date></w:sdtPr>"#,
            r#"<w:sdtContent><w:r><w:rPr><w:color w:val="808080"/></w:rPr><w:t>Pick</w:t></w:r></w:sdtContent></w:sdt></w:p>"#,
            r#"</w:body></w:document>"#
        ),
        ns = NS
    );
    ooxml::parse_document_xml(&xml).0
}

/// The `w:sdt` element of the field with this alias
fn sdt_of(xml: &str, alias: &str) -> String {
    let a = xml.find(&format!(r#"<w:alias w:val="{alias}"/>"#)).expect("alias");
    let s = xml[..a].rfind("<w:sdt>").unwrap();
    let e = xml[a..].find("</w:sdt>").unwrap() + a;
    xml[s..e].to_string()
}

fn go(this: &mut Writer, needle: &str) {
    let at = this.ed.text().find(needle).unwrap() + 1;
    this.ed.move_to(at, false);
}

#[gpui::test]
fn the_arrow_opens_the_list_and_a_choice_puts_its_text_in_with_one_undo(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, window, cx| {
        fresh(this, doc());
        go(this, "Choose");
        assert!(this.active_form().is_some());
        assert!(!this.form_boxes(&this.active_form().unwrap().0, false).is_empty(), "the frame has a place");
        this.form_toggle_pop();
        let Some(FormPop::List { items, .. }) = this.form_pop.clone() else { panic!("no list") };
        assert_eq!(items, ["Apple", "Pear"]);
        let steps = this.undo_stack.len();
        this.form_choose(1);
        assert!(this.form_pop.is_none());
        assert_eq!(this.undo_stack.len(), steps + 1, "one step of Undo");
        let xml = xml_of(this);
        let f = sdt_of(&xml, "Fruit");
        assert!(f.contains("Pear") && !f.contains("Choose") && !f.contains("showingPlcHdr") && !f.contains("808080") && !f.contains("<w:color"), "{f}");
        // The list of the file stays as it was (Euro-Office does not write a new w:lastValue)
        assert!(xml.contains(r#"w:displayText="Pear""#) && xml.contains(r#"w:lastValue="x""#), "{xml}");
        // The caret stays in the field, and the choice can be made again
        assert!(this.active_form().is_some());
        this.form_toggle_pop();
        let Some(FormPop::List { sel, .. }) = this.form_pop.clone() else { panic!("no list") };
        assert_eq!(sel, Some(1), "the list stands on what the field says");
        this.undo(&ui::Undo, window, cx);
        assert!(this.ed.text().contains("Choose"));
    });
}

#[gpui::test]
fn keys_choose_from_the_list_and_typing_in_a_drop_down_opens_it(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, _, _| {
        fresh(this, doc());
        go(this, "Small");
        // typing a letter in a drop-down list opens the list and the letter is not taken
        type_text(this, "x");
        assert!(matches!(this.form_pop, Some(FormPop::List { .. })));
        assert!(this.ed.text().contains("Small") && !this.ed.text().contains('x'));
        assert!(this.form_pop_key(FormKey::Down));
        assert!(this.form_pop_key(FormKey::Enter));
        assert!(this.ed.text().contains("Large"), "{}", this.ed.text());
        assert!(this.form_pop.is_none());
        assert!(!this.form_pop_key(FormKey::Down), "no list, the key is not taken");
    });
}

#[gpui::test]
fn the_calendar_writes_the_date_in_the_format_of_the_file_and_in_full_date(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, _, _| {
        fresh(this, doc());
        go(this, "Pick");
        this.form_toggle_pop();
        assert!(matches!(this.form_pop, Some(FormPop::Date { .. })));
        let steps = this.undo_stack.len();
        this.form_pick_date(2026, 12, 25);
        assert_eq!(this.undo_stack.len(), steps + 1);
        assert!(this.ed.text().contains("2026年12月25日"), "{}", this.ed.text());
        let xml = xml_of(this);
        assert!(xml.contains(r#"w:fullDate="2026-12-25T00:00:00Z""#), "{xml}");
        let f = sdt_of(&xml, "When");
        assert!(f.contains("2026年12月25日") && !f.contains("Pick") && !f.contains("showingPlcHdr") && !f.contains("<w:color"), "{f}");
        // A second pick changes the value in place
        go(this, "2026年");
        this.form_toggle_pop();
        let Some(FormPop::Date { cur, .. }) = this.form_pop.clone() else { panic!("no calendar") };
        assert_eq!(cur, (2026, 12, 25), "the calendar opens on the date the field holds");
        this.form_pick_date(2027, 1, 5);
        let xml = xml_of(this);
        assert!(xml.contains(r#"w:fullDate="2027-01-05T00:00:00Z""#) && xml.contains("2027年1月5日"), "{xml}");
        assert_eq!(xml.matches("w:fullDate").count(), 1, "{xml}");
    });
}

#[gpui::test]
fn tab_goes_from_field_to_field_only_while_forms_are_filled(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, window, cx| {
        fresh(this, doc());
        go(this, "ruit");
        this.ed.move_to(this.ed.cursor() + 1, false);
        // an ordinary document: Tab is a tab
        let before = this.ed.text().to_string();
        this.a_tab(&ui::Tab, window, cx);
        assert_ne!(this.ed.text(), before, "a tab character was typed");
        this.undo(&ui::Undo, window, cx);
        // protected to forms: Tab selects the next field, the last goes round to the first
        this.run_cmd("prot-doc", cx);
        this.choose_list("prot-doc", "forms", cx);
        this.ed.move_to(0, false);
        let sel_text = |this: &Writer| this.ed.text()[this.ed.selection()].to_string();
        this.a_tab(&ui::Tab, window, cx);
        assert_eq!(sel_text(this), "Choose");
        this.a_tab(&ui::Tab, window, cx);
        assert_eq!(sel_text(this), "Small");
        this.a_tab(&ui::Tab, window, cx);
        assert_eq!(sel_text(this), "Pick");
        this.a_tab(&ui::Tab, window, cx);
        assert_eq!(sel_text(this), "Choose");
        this.a_shift_tab(&ui::ShiftTab, window, cx);
        assert_eq!(sel_text(this), "Pick");
        this.a_shift_tab(&ui::ShiftTab, window, cx);
        assert_eq!(sel_text(this), "Small");
    });
}

/// Two picks, each by its own mouse press, are two steps: one Undo takes back the second only
/// (the flag that says "this action has its checkpoint" is cleared by every press)
#[gpui::test]
fn two_picks_by_two_presses_are_two_steps_of_undo(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, window, cx| {
        fresh(this, doc());
        go(this, "Choose");
        this.new_action();
        this.form_toggle_pop();
        this.form_choose(1);
        go(this, "Pick");
        this.new_action();
        this.form_toggle_pop();
        this.form_pick_date(2026, 12, 25);
        assert!(this.ed.text().contains("Pear") && this.ed.text().contains("2026年12月25日"));
        this.undo(&ui::Undo, window, cx);
        assert!(this.ed.text().contains("Pear"), "the first pick was taken back too: {}", this.ed.text());
        assert!(this.ed.text().contains("Pick") && !this.ed.text().contains("2026年"), "{}", this.ed.text());
    });
}

//! Editing the text of a text box that Word or Euro-Office wrote (`wps:txbx` / `w:txbxContent`,
//! ECMA-376 17.3.1 block content, with a copy in `mc:Fallback`, Part 3 10.1)

use crate::anchor_edit::*;
use crate::txbx::{formatted_text_box, text_box_contents};

const P_B: &str = r#"<w:p><w:pPr><w:jc w:val="center"/></w:pPr><w:r><w:rPr><w:b/><w:color w:val="FF0000"/></w:rPr><w:t>BOXTWO bold red</w:t></w:r></w:p>"#;
const TBL: &str = r#"<w:tbl><w:tblPr><w:tblW w:w="0" w:type="auto"/></w:tblPr><w:tblGrid><w:gridCol w:w="1000"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tcW w:w="1000" w:type="dxa"/></w:tcPr><w:p><w:r><w:t>c1</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"#;

fn anchor() -> String {
    format!(
        concat!(
            r#"<mc:AlternateContent><mc:Choice Requires="wps"><w:drawing><wp:anchor><wp:extent cx="2400000" cy="1500000"/>"#,
            r#"<a:graphic><a:graphicData><wps:wsp><wps:spPr/><wps:txbx><w:txbxContent>"#,
            r#"<w:p><w:r><w:t>BOXONE first</w:t></w:r></w:p>{p_b}{tbl}<w:p><w:r><w:t>BOXTHREE</w:t></w:r></w:p>"#,
            r#"</w:txbxContent></wps:txbx></wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing></mc:Choice>"#,
            r#"<mc:Fallback><w:pict><v:shape><v:textbox><w:txbxContent>"#,
            r#"<w:p><w:r><w:t>BOXONE first</w:t></w:r></w:p><w:p><w:r><w:t>BOXTWO bold red</w:t></w:r></w:p>"#,
            r#"<w:p><w:r><w:t>c1</w:t></w:r></w:p><w:p><w:r><w:t>BOXTHREE</w:t></w:r></w:p>"#,
            r#"</w:txbxContent></v:textbox></v:shape></w:pict></mc:Fallback></mc:AlternateContent>"#
        ),
        p_b = P_B,
        tbl = TBL
    )
}

fn edit(a: &str, text: &str) -> String {
    edited_anchor(a, &DrawingEdit { text: Some(text.to_string()), ..Default::default() })
}

#[test]
fn the_lines_of_a_text_box_are_its_paragraphs_once_cells_included() {
    let a = anchor();
    assert_eq!(text_box_lines(&a).unwrap(), ["BOXONE first", "BOXTWO bold red", "c1", "BOXTHREE"]);
    // the info of the drawing does not count the copy in the fallback
    assert_eq!(drawing_info(&a).unwrap().text, "BOXONE first\nBOXTWO bold red\nc1\nBOXTHREE");
}

#[test]
fn an_edit_changes_only_the_text_and_the_fallback_follows() {
    let a = anchor();
    let b = edit(&a, "BOXONE first\nBOXTWO bold RED!\nc1\nBOXTHREE");
    // formats, the table and the paragraph properties stay; the characters typed take the run's format
    assert!(b.contains(r#"<w:rPr><w:b/><w:color w:val="FF0000"/></w:rPr><w:t xml:space="preserve">BOXTWO bold RED!</w:t>"#), "{b}");
    assert!(b.contains(TBL));
    assert!(b.contains(r#"<w:pPr><w:jc w:val="center"/></w:pPr>"#));
    // nothing of the old text is left, in the choice or in the fallback
    assert_eq!(b.matches("bold red").count(), 0, "{b}");
    assert_eq!(b.matches("RED!").count(), 2, "{b}");
    assert!(b.contains("<mc:Fallback>") && b.ends_with("</mc:AlternateContent>"));
    // what the box does not hold is as it was
    assert_eq!(a.split("<w:txbxContent>").next(), b.split("<w:txbxContent>").next());
    assert_eq!(text_box_lines(&b).unwrap(), ["BOXONE first", "BOXTWO bold RED!", "c1", "BOXTHREE"]);
}

#[test]
fn a_new_line_is_a_new_paragraph_and_a_joined_one_is_gone() {
    let a = anchor();
    let b = edit(&a, "BOXONE first\nBOXTWO\n bold red\nc1\nBOXTHREE");
    assert_eq!(text_box_lines(&b).unwrap().len(), 5, "{b}");
    assert!(b.contains(TBL), "{b}");
    // the new paragraph has the paragraph properties of the one it was split from
    assert_eq!(b.matches(r#"<w:jc w:val="center"/>"#).count(), 2, "{b}");
    // (and those of the copy for older readers have those of the copy)
    assert_eq!(text_box_contents(&b)[1].matches("<w:p>").count(), 5, "{b}");
    let c = edit(&b, "BOXONE firstBOXTWO\n bold red\nc1\nBOXTHREE");
    assert_eq!(text_box_lines(&c).unwrap(), ["BOXONE firstBOXTWO", " bold red", "c1", "BOXTHREE"], "{c}");
    // the cell keeps its paragraph: a cell is never left with none
    let d = edit(&a, "BOXONE first\nBOXTWO bold red\n\nBOXTHREE");
    assert_eq!(d.matches("<w:tc>").count(), d.matches("</w:tc>").count());
    assert!(d.contains("</w:tcPr><w:p>"), "{d}");
    assert_eq!(text_box_lines(&d).unwrap(), ["BOXONE first", "BOXTWO bold red", "", "BOXTHREE"]);
}

#[test]
fn text_with_markup_characters_is_escaped() {
    let b = edit(&anchor(), "a < b & c\nBOXTWO bold red\nc1\nBOXTHREE");
    assert!(b.contains("a &lt; b &amp; c"), "{b}");
    assert_eq!(text_box_lines(&b).unwrap()[0], "a < b & c");
}

fn format(a: &str, from: usize, to: usize, runs: Vec<RunChange>, align: Option<&'static str>) -> String {
    edited_anchor(a, &DrawingEdit { format: Some(BoxFormat { from, to, runs, align, list: None }), ..Default::default() })
}

use crate::txbx::{BoxFormat, RunChange};

/// A button on part of a run cuts the run in three and changes the middle one; what the run says
/// besides the change (here the colour) stays, in Word's order (ECMA-376 17.3.2.28)
#[test]
fn a_character_button_cuts_the_run_and_keeps_the_other_properties() {
    let a = anchor();
    // "BOXTWO bold red" is the second line: it starts at 13; "bold" is 20..24
    let b = format(&a, 20, 24, vec![RunChange::Italic(true), RunChange::Size(14.0)], None);
    assert_eq!(text_box_lines(&b).unwrap(), ["BOXONE first", "BOXTWO bold red", "c1", "BOXTHREE"], "{b}");
    assert!(b.contains(r#"<w:r><w:rPr><w:b/><w:color w:val="FF0000"/></w:rPr><w:t xml:space="preserve">BOXTWO </w:t></w:r>"#), "{b}");
    assert!(
        b.contains(r#"<w:r><w:rPr><w:b/><w:i/><w:iCs/><w:color w:val="FF0000"/><w:sz w:val="28"/><w:szCs w:val="28"/></w:rPr><w:t xml:space="preserve">bold</w:t></w:r>"#),
        "{b}"
    );
    assert!(b.contains(r#"<w:t xml:space="preserve"> red</w:t>"#), "{b}");
    // the copy for older readers has the same content
    assert_eq!(b.matches(r#"<w:sz w:val="28"/>"#).count(), 2, "{b}");
}

/// Size goes after the colour, as Word writes it
#[test]
fn a_new_run_property_goes_where_word_puts_it() {
    let a = anchor();
    let b = format(&a, 13, 28, vec![RunChange::Size(20.0), RunChange::Underline(true)], None);
    assert!(b.contains(r#"<w:b/><w:color w:val="FF0000"/><w:sz w:val="40"/><w:szCs w:val="40"/><w:u w:val="single"/></w:rPr>"#), "{b}");
}

/// A paragraph button sets `w:jc` where the schema puts it, in each paragraph the range touches,
/// a cell's paragraph too, and nothing else changes (17.3.1.13)
#[test]
fn an_alignment_button_sets_w_jc_in_the_paragraphs_it_touches() {
    let a = anchor();
    // the caret in "c1" (the third line): from = to = 29
    let b = format(&a, 29, 29, Vec::new(), Some("right"));
    assert!(b.contains(r#"<w:p><w:pPr><w:jc w:val="right"/></w:pPr><w:r><w:t>c1</w:t></w:r></w:p>"#), "{b}");
    assert_eq!(b.matches(r#"w:val="right""#).count(), 2, "{b}");
    // a paragraph that has a `w:jc` has it changed, and the others are left alone
    let c = format(&a, 13, 20, Vec::new(), Some("left"));
    assert!(c.contains(r#"<w:pPr><w:jc w:val="left"/></w:pPr>"#) && !c.contains(r#"w:val="center""#), "{c}");
    assert!(c.contains("<w:t>BOXTHREE</w:t>"), "{c}");
}

/// The copy in `mc:Fallback` is not the drawing's content: an edit of one paragraph changes the
/// paragraph of the copy that it matches, and every other paragraph of the copy stays as it was
/// (no table, no formatting, other markup)
#[test]
fn an_edit_leaves_the_other_paragraphs_of_the_fallback_as_they_were() {
    let a = anchor();
    let b = edit(&a, "BOXONE first\nBOXTWO bold red\nc1\nBOXTHREE!");
    let copy = &text_box_contents(&b)[1];
    assert_eq!(
        *copy,
        concat!(
            r#"<w:p><w:r><w:t>BOXONE first</w:t></w:r></w:p><w:p><w:r><w:t>BOXTWO bold red</w:t></w:r></w:p>"#,
            r#"<w:p><w:r><w:t>c1</w:t></w:r></w:p><w:p><w:r><w:t xml:space="preserve">BOXTHREE!</w:t></w:r></w:p>"#
        ),
        "{b}"
    );
    // the drawing's own paragraphs before the edited one are as they were
    let drawing = text_box_contents(&b)[0];
    assert!(drawing.contains(P_B) && drawing.contains(TBL) && drawing.contains("<w:p><w:r><w:t>BOXONE first</w:t></w:r></w:p>"));
    // a button that changes the look gives the copy the look of the paragraph it matches only
    let f = formatted_text_box(&a, &BoxFormat { from: 0, to: 12, runs: vec![RunChange::Bold(true)], align: None, list: None }).unwrap();
    let copy = &text_box_contents(&f)[1];
    assert!(copy.contains(r#"<w:p><w:r><w:t>BOXTWO bold red</w:t></w:r></w:p>"#) && copy.contains(r#"<w:p><w:r><w:t>BOXTHREE</w:t></w:r></w:p>"#), "{copy}");
    assert!(copy.contains("<w:b/>"), "{copy}");
}

/// The text of the box, with what stands in its paragraphs besides letters, before and after an
/// edit of the letters beside it
fn boxed(content: &str, fallback: &str) -> String {
    format!(
        "<mc:AlternateContent><mc:Choice Requires=\"wps\"><w:drawing><wp:anchor><wps:txbx><w:txbxContent>{content}</w:txbxContent></wps:txbx></wp:anchor></w:drawing></mc:Choice>\
         <mc:Fallback{fallback}><w:pict><v:textbox><w:txbxContent>{content}</w:txbxContent></v:textbox></w:pict></mc:Fallback></mc:AlternateContent>"
    )
}

#[test]
fn an_edit_beside_breaks_bookmarks_links_and_symbols_keeps_them() {
    let keep = [
        r#"<w:r><w:br/></w:r>"#,
        r#"<w:bookmarkStart w:id="3" w:name="here"/>"#,
        r#"<w:hyperlink r:id="rId9"><w:r><w:rPr><w:u w:val="single"/></w:rPr><w:t>link</w:t></w:r></w:hyperlink>"#,
        r#"<w:r><w:sym w:font="Wingdings" w:char="F0E0"/></w:r>"#,
        r#"<w:bookmarkEnd w:id="3"/>"#,
    ];
    // (the copy for older readers may have attributes on its element)
    let a = boxed(&format!("<w:p><w:r><w:t>first</w:t></w:r>{}<w:r><w:t>last</w:t></w:r></w:p>", keep.concat()), r#" xmlns:v="urn:schemas-microsoft-com:vml""#);
    let was = text_box_lines(&a).unwrap().join("\n");
    let b = edit(&a, &was.replace("last", "lasting"));
    for k in keep {
        assert_eq!(b.matches(k).count(), 2, "{k}\n{b}");
    }
    assert_eq!(b.matches("lasting").count(), 2, "the copy follows: {b}");
}

#[test]
fn a_paragraph_cut_in_two_keeps_the_format_of_both_halves() {
    let p = |t: &str| format!(r#"<w:p><w:pPr><w:jc w:val="center"/></w:pPr><w:r><w:rPr><w:b/></w:rPr><w:t>{t}</w:t></w:r><w:r><w:rPr><w:i/></w:rPr><w:t>slanted</w:t></w:r></w:p>"#);
    let b = edit(&boxed(&p("boldtext"), ""), "bold\ntextslanted");
    assert_eq!(text_box_lines(&b).unwrap(), ["bold", "textslanted"]);
    let first = b.split("</w:txbxContent>").next().unwrap();
    assert_eq!(first.matches(r#"<w:jc w:val="center"/>"#).count(), 2, "{b}");
    assert_eq!(first.matches("<w:b/>").count(), 2, "{b}");
    assert_eq!(first.matches("<w:i/>").count(), 1, "{b}");
}

#[test]
fn a_format_of_a_paragraph_with_a_break_reaches_the_copy_once() {
    let a = boxed(&format!("<w:p><w:r><w:t>one</w:t><w:br/><w:t>two</w:t></w:r></w:p>{TBL}"), "");
    let b = format(&a, 0, 3, vec![RunChange::Bold(true)], None);
    assert_eq!(b.matches("<w:b/>").count() + b.matches(r#"<w:b w:val="1"/>"#).count(), 2, "{b}");
    assert_eq!(b.matches("<w:br/>").count(), 2, "{b}");
    assert_eq!(b.matches(TBL).count(), 2, "the table of the copy stays: {b}");
}

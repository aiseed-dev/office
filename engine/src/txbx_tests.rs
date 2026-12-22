//! Editing the text of a text box that Word or Euro-Office wrote (`wps:txbx` / `w:txbxContent`,
//! ECMA-376 17.3.1 block content, with a copy in `mc:Fallback`, Part 3 10.1)

use crate::anchor_edit::*;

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
    assert_eq!(b.matches(r#"<w:jc w:val="center"/>"#).count(), 4, "{b}");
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

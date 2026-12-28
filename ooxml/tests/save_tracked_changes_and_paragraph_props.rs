//! What saving an edited docx must do about tracked changes and about the
//! paragraph and table properties the model holds (2026-10-21, the save check
//! of the Flet Doc control, docs/design/flet-client.ja.adoc):
//!
//! * a document with tracked changes (ECMA-376 17.13.5) in any part is flagged
//!   when it is read, and writing it as a docx keeps the changes
//!   (`tracked_changes_round_trip.rs`),
//! * `w:keepNext` (17.3.1.15), `w:widowControl` (17.3.1.44), `w:snapToGrid`
//!   (17.3.1.32), `w:ind` (17.3.1.12), `w:spacing` (17.3.1.33), `w:jc`
//!   (17.3.1.13), `w:pBdr` (17.3.1.24) and `w:numPr` (17.3.1.19) are written
//!   back in the order of CT_PPrBase (17.3.1.26),
//! * a floating table keeps `w:tblpPr` (17.4.57) and `w:tblOverlap` (17.4.56).

use std::io::{Cursor, Read, Write};

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

fn package(parts: &[(&str, String)]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let o: zip::write::FileOptions<'_, ()> = Default::default();
    for (n, d) in parts {
        zip.start_file(*n, o).unwrap();
        zip.write_all(d.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

/// A package with `body` as the content of `w:body`, and extra parts
fn docx(body: &str, extra: Vec<(&'static str, String)>) -> Vec<u8> {
    let mut rels = String::new();
    for (name, _) in &extra {
        let kind = match *name {
            "word/footnotes.xml" => "footnotes",
            "word/comments.xml" => "comments",
            "word/header1.xml" => "header",
            "word/numbering.xml" => "numbering",
            "word/styles.xml" => "styles",
            _ => continue,
        };
        rels.push_str(&format!(
            r#"<Relationship Id="rId{kind}" Type="{REL}/{kind}" Target="{}"/>"#,
            &name["word/".len()..]
        ));
    }
    let mut parts = vec![
        ("[Content_Types].xml", r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/></Types>"#.to_string()),
        ("_rels/.rels", format!(r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL}/officeDocument" Target="word/document.xml"/></Relationships>"#)),
        ("word/document.xml", format!(r#"<w:document xmlns:w="{W}"><w:body>{body}<w:sectPr><w:pgSz w:w="11906" w:h="16838"/></w:sectPr></w:body></w:document>"#)),
        ("word/_rels/document.xml.rels", format!(r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{rels}</Relationships>"#)),
    ];
    parts.extend(extra);
    package(&parts)
}

fn save(doc: &typeset::Document, src: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    ooxml::write_with(doc, Some(Cursor::new(src)), Cursor::new(&mut out)).expect("not written");
    out
}

fn part(zip: &[u8], name: &str) -> Option<String> {
    let mut z = zip::ZipArchive::new(Cursor::new(zip)).unwrap();
    let mut f = z.by_name(name).ok()?;
    let mut s = String::new();
    f.read_to_string(&mut s).unwrap();
    Some(s)
}

fn read(src: &[u8]) -> typeset::Document {
    ooxml::read(Cursor::new(src)).expect("not read").0
}

// ---------------------------------------------------------------- tracked changes

#[test]
fn a_document_without_tracked_changes_is_not_flagged_and_saves() {
    let src = docx(r#"<w:p><w:r><w:t>plain</w:t></w:r></w:p>"#, vec![]);
    let doc = read(&src);
    assert!(!doc.tracked_changes);
    let saved = save(&doc, &src);
    assert!(part(&saved, "word/document.xml").unwrap().contains("plain"));
}

/// Every element of 17.13.5 that can sit in the body, one document each
#[test]
fn every_revision_element_in_the_body_is_flagged() {
    let cases = [
        ("ins", r#"<w:p><w:ins w:id="1" w:author="a"><w:r><w:t>x</w:t></w:r></w:ins></w:p>"#),
        ("del", r#"<w:p><w:del w:id="1" w:author="a"><w:r><w:delText>x</w:delText></w:r></w:del></w:p>"#),
        ("moveFrom", r#"<w:p><w:moveFrom w:id="1" w:author="a"><w:r><w:t>x</w:t></w:r></w:moveFrom></w:p>"#),
        ("moveTo", r#"<w:p><w:moveTo w:id="1" w:author="a"><w:r><w:t>x</w:t></w:r></w:moveTo></w:p>"#),
        ("moveFromRangeStart", r#"<w:p><w:moveFromRangeStart w:id="1" w:name="m"/><w:r><w:t>x</w:t></w:r></w:p>"#),
        ("moveToRangeEnd", r#"<w:p><w:r><w:t>x</w:t></w:r><w:moveToRangeEnd w:id="1"/></w:p>"#),
        ("rPrChange", r#"<w:p><w:r><w:rPr><w:b/><w:rPrChange w:id="1" w:author="a"><w:rPr/></w:rPrChange></w:rPr><w:t>x</w:t></w:r></w:p>"#),
        ("pPrChange", r#"<w:p><w:pPr><w:jc w:val="center"/><w:pPrChange w:id="1" w:author="a"><w:pPr/></w:pPrChange></w:pPr><w:r><w:t>x</w:t></w:r></w:p>"#),
        ("paragraph mark ins", r#"<w:p><w:pPr><w:rPr><w:ins w:id="1" w:author="a"/></w:rPr></w:pPr><w:r><w:t>x</w:t></w:r></w:p>"#),
        ("numPr ins", r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/><w:ins w:id="1" w:author="a"/></w:numPr></w:pPr><w:r><w:t>x</w:t></w:r></w:p>"#),
        ("tblPrChange", r#"<w:tbl><w:tblPr><w:tblPrChange w:id="1" w:author="a"><w:tblPr/></w:tblPrChange></w:tblPr><w:tblGrid><w:gridCol w:w="1000"/></w:tblGrid><w:tr><w:tc><w:p><w:r><w:t>x</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"#),
        ("trPrChange", r#"<w:tbl><w:tblGrid><w:gridCol w:w="1000"/></w:tblGrid><w:tr><w:trPr><w:trPrChange w:id="1" w:author="a"><w:trPr/></w:trPrChange></w:trPr><w:tc><w:p><w:r><w:t>x</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"#),
        ("tcPrChange", r#"<w:tbl><w:tblGrid><w:gridCol w:w="1000"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tcPrChange w:id="1" w:author="a"><w:tcPr/></w:tcPrChange></w:tcPr><w:p><w:r><w:t>x</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"#),
        ("cellIns", r#"<w:tbl><w:tblGrid><w:gridCol w:w="1000"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:cellIns w:id="1" w:author="a"/></w:tcPr><w:p><w:r><w:t>x</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"#),
        ("cellDel", r#"<w:tbl><w:tblGrid><w:gridCol w:w="1000"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:cellDel w:id="1" w:author="a"/></w:tcPr><w:p><w:r><w:t>x</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"#),
        ("cellMerge", r#"<w:tbl><w:tblGrid><w:gridCol w:w="1000"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:cellMerge w:id="1" w:author="a" w:vMerge="rest"/></w:tcPr><w:p><w:r><w:t>x</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"#),
        ("customXmlInsRangeStart", r#"<w:p><w:customXmlInsRangeStart w:id="1" w:author="a"/><w:r><w:t>x</w:t></w:r></w:p>"#),
        ("tblGridChange", r#"<w:tbl><w:tblGrid><w:gridCol w:w="1000"/><w:tblGridChange w:id="1"><w:tblGrid/></w:tblGridChange></w:tblGrid><w:tr><w:tc><w:p><w:r><w:t>x</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"#),
    ];
    for (name, body) in cases {
        let src = docx(body, vec![]);
        let doc = read(&src);
        assert!(doc.tracked_changes, "{name} is not flagged");
    }
}

#[test]
fn a_section_property_change_and_a_numbering_change_are_flagged() {
    let src = package(&[
        ("[Content_Types].xml", r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/></Types>"#.to_string()),
        ("_rels/.rels", format!(r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL}/officeDocument" Target="word/document.xml"/></Relationships>"#)),
        ("word/document.xml", format!(r#"<w:document xmlns:w="{W}"><w:body><w:p><w:r><w:t>x</w:t></w:r></w:p><w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:sectPrChange w:id="1" w:author="a"><w:sectPr/></w:sectPrChange></w:sectPr></w:body></w:document>"#)),
    ]);
    assert!(read(&src).tracked_changes, "sectPrChange");
    let src = docx(
        r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/><w:numberingChange w:id="1" w:author="a" w:original="1"/></w:numPr></w:pPr><w:r><w:t>x</w:t></w:r></w:p>"#,
        vec![],
    );
    assert!(read(&src).tracked_changes, "numberingChange");
}

#[test]
fn a_change_in_a_footnote_a_comment_or_a_header_is_flagged_too() {
    let change = |tag: &str| format!(r#"<{tag} xmlns:w="{W}"><w:footnote w:id="2"><w:p><w:ins w:id="9" w:author="a"><w:r><w:t>n</w:t></w:r></w:ins></w:p></w:footnote></{tag}>"#);
    let body = r#"<w:p><w:r><w:t>body has no change</w:t></w:r></w:p>"#;
    // The body is clean
    assert!(!read(&docx(body, vec![])).tracked_changes);
    for (name, xml) in [
        ("word/footnotes.xml", change("w:footnotes")),
        ("word/comments.xml", format!(r#"<w:comments xmlns:w="{W}"><w:comment w:id="0" w:author="a"><w:p><w:del w:id="9" w:author="a"><w:r><w:delText>c</w:delText></w:r></w:del></w:p></w:comment></w:comments>"#)),
        ("word/header1.xml", format!(r#"<w:hdr xmlns:w="{W}"><w:p><w:pPr><w:pPrChange w:id="9" w:author="a"><w:pPr/></w:pPrChange></w:pPr></w:p></w:hdr>"#)),
    ] {
        let doc = read(&docx(body, vec![(name, xml)]));
        assert!(doc.tracked_changes, "{name} is not flagged");
    }
}

#[test]
fn the_element_is_told_by_its_namespace_not_its_prefix() {
    // `x:` is WordprocessingML, so `x:ins` is a tracked change
    let src = package(&[
        ("[Content_Types].xml", r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/></Types>"#.to_string()),
        ("_rels/.rels", format!(r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL}/officeDocument" Target="word/document.xml"/></Relationships>"#)),
        ("word/document.xml", format!(r#"<x:document xmlns:x="{W}"><x:body><x:p><x:ins x:id="1" x:author="a"><x:r><x:t>x</x:t></x:r></x:ins></x:p></x:body></x:document>"#)),
    ]);
    assert!(read(&src).tracked_changes);
    // An `ins` of another namespace is not
    assert!(!ooxml::xml_has_tracked_changes(r#"<a:root xmlns:a="urn:other"><a:ins/><a:del/></a:root>"#));
    // And the words in text or attributes are not elements
    assert!(!ooxml::xml_has_tracked_changes(&format!(
        r#"<w:p xmlns:w="{W}"><w:r><w:t>w:ins and &lt;w:del&gt;</w:t></w:r></w:p>"#
    )));
    // The Strict namespace counts too
    assert!(ooxml::xml_has_tracked_changes(
        r#"<w:p xmlns:w="http://purl.oclc.org/ooxml/wordprocessingml/main"><w:ins/></w:p>"#
    ));
}

#[test]
fn saving_a_document_with_tracked_changes_keeps_them() {
    let src = docx(
        r#"<w:p><w:ins w:id="1" w:author="a" w:date="2026-10-31T00:00:00Z"><w:r><w:t>new</w:t></w:r></w:ins><w:del w:id="2" w:author="a" w:date="2026-10-31T00:00:00Z"><w:r><w:delText>old</w:delText></w:r></w:del></w:p>"#,
        vec![],
    );
    let doc = read(&src);
    assert!(doc.tracked_changes);
    // The text is the document as if every change were accepted
    assert!(doc.body_text().contains("new"));
    assert!(!doc.body_text().contains("old"));
    // Saving works, with and without the original, and both changes are written
    for original in [true, false] {
        let mut out = Cursor::new(Vec::new());
        let r = if original {
            ooxml::write_with(&doc, Some(Cursor::new(&src)), &mut out)
        } else {
            ooxml::write(&doc, &mut out)
        };
        assert_eq!(r, Ok(()));
        let saved = out.into_inner();
        let xml = part(&saved, "word/document.xml").unwrap();
        assert!(xml.contains(r#"w:author="a" w:date="2026-10-31T00:00:00Z"><w:r"#), "{xml}");
        assert_eq!(xml.matches("<w:ins ").count(), 1, "{xml}");
        assert_eq!(xml.matches("<w:del ").count(), 1, "{xml}");
        assert!(xml.contains("<w:delText"), "{xml}");
        assert!(xml.contains("old"), "{xml}");
    }
}

#[test]
fn the_flag_is_kept_by_a_copy_and_is_not_set_by_other_formats() {
    let src = docx(r#"<w:p><w:ins w:id="1" w:author="a"><w:r><w:t>new</w:t></w:r></w:ins></w:p>"#, vec![]);
    let doc = read(&src);
    assert!(doc.clone().tracked_changes);
    // A document made from text has none
    let (from_text, _) = typeset::adoc::parse_full("text\n").unwrap();
    assert!(!from_text.tracked_changes);
}

// ---------------------------------------------------------------- paragraph properties

/// The `<w:pPr>` of the first paragraph of the saved body
fn first_ppr(saved: &[u8]) -> String {
    let xml = part(saved, "word/document.xml").unwrap();
    let i = xml.find("<w:pPr>").unwrap_or_else(|| panic!("no w:pPr in\n{xml}"));
    xml[i..xml[i..].find("</w:pPr>").map(|e| i + e).unwrap()].to_string()
}

/// `names` appear in `ppr` in this order
fn assert_order(ppr: &str, names: &[&str]) {
    let mut at = 0;
    for n in names {
        let k = ppr[at..].find(&format!("<w:{n}")).unwrap_or_else(|| panic!("<w:{n} not in order in\n{ppr}"));
        at += k + 1;
    }
}

#[test]
fn keep_next_is_written_back_when_the_paragraph_has_nothing_else() {
    let src = docx(r#"<w:p><w:pPr><w:keepNext/></w:pPr><w:r><w:t>heading</w:t></w:r></w:p><w:p><w:r><w:t>body</w:t></w:r></w:p>"#, vec![]);
    let doc = read(&src);
    let ps: Vec<_> = doc.paragraphs().collect();
    assert_eq!(ps[0].keep_next, Some(true));
    assert_eq!(ps[1].keep_next, None);
    let saved = save(&doc, &src);
    let xml = part(&saved, "word/document.xml").unwrap();
    assert_eq!(xml.matches("<w:keepNext/>").count(), 1, "{xml}");
    let again = read(&saved);
    let ps: Vec<_> = again.paragraphs().collect();
    assert_eq!(ps[0].keep_next, Some(true));
    assert_eq!(ps[1].keep_next, None);
}

#[test]
fn the_children_of_ppr_are_written_in_the_order_of_ct_pprbase() {
    let src = docx(
        r#"<w:p><w:pPr><w:pStyle w:val="Heading1"/><w:keepNext/><w:pageBreakBefore/><w:widowControl w:val="0"/><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr><w:pBdr><w:bottom w:val="single" w:sz="8" w:space="2"/></w:pBdr><w:shd w:val="clear" w:color="auto" w:fill="DDDDDD"/><w:tabs><w:tab w:val="left" w:pos="720"/></w:tabs><w:autoSpaceDE w:val="0"/><w:snapToGrid w:val="0"/><w:spacing w:before="0" w:after="120"/><w:ind w:left="420" w:right="210"/><w:jc w:val="center"/></w:pPr><w:r><w:t>x</w:t></w:r></w:p>"#,
        vec![],
    );
    let doc = read(&src);
    let saved = save(&doc, &src);
    let ppr = first_ppr(&saved);
    assert_order(&ppr, &["pStyle", "keepNext", "pageBreakBefore", "widowControl", "numPr", "pBdr", "shd",
        "tabs", "autoSpaceDE", "snapToGrid", "spacing", "ind", "jc"]);
    // Read again, the paragraph is the same
    let a: Vec<_> = doc.paragraphs().collect();
    let b_doc = read(&saved);
    let b: Vec<_> = b_doc.paragraphs().collect();
    assert_eq!((a[0].keep_next, a[0].page_break_before, a[0].widow_control, a[0].no_grid),
               (b[0].keep_next, b[0].page_break_before, b[0].widow_control, b[0].no_grid));
    assert_eq!(b[0].widow_control, Some(false));
    assert!(b[0].no_grid == Some(true) && b[0].keep_next == Some(true));
    assert_eq!(a[0].border, b[0].border);
    assert!(b[0].border.bottom);
}

#[test]
fn widow_control_snap_to_grid_and_jc_alone_make_a_ppr() {
    for (xml, check) in [
        (r#"<w:widowControl w:val="0"/>"#, "widowControl"),
        (r#"<w:widowControl/>"#, "widowControl"),
        (r#"<w:snapToGrid w:val="0"/>"#, "snapToGrid"),
        (r#"<w:jc w:val="left"/>"#, "jc"),
        (r#"<w:autoSpaceDN w:val="0"/>"#, "autoSpaceDN"),
    ] {
        let src = docx(&format!("<w:p><w:pPr>{xml}</w:pPr><w:r><w:t>x</w:t></w:r></w:p>"), vec![]);
        let saved = save(&read(&src), &src);
        let ppr = first_ppr(&saved);
        assert!(ppr.contains(&format!("<w:{check}")), "{xml} -> {ppr}");
        if xml.contains("val=\"0\"") {
            assert!(ppr.contains("w:val=\"0\""), "{xml} -> {ppr}");
        }
    }
}

#[test]
fn the_indents_keep_the_right_side_the_characters_and_the_stated_zero() {
    let cases = [
        (r#"<w:ind w:left="420" w:right="210" w:firstLine="100"/>"#, vec!["w:left=\"420\"", "w:right=\"210\"", "w:firstLine=\"100\""]),
        (r#"<w:ind w:left="840" w:hanging="420"/>"#, vec!["w:left=\"840\"", "w:hanging=\"420\""]),
        (r#"<w:ind w:firstLineChars="100"/>"#, vec!["w:firstLineChars=\"100\""]),
        (r#"<w:ind w:hangingChars="200"/>"#, vec!["w:hangingChars=\"200\""]),
        (r#"<w:ind w:left="0" w:firstLine="0"/>"#, vec!["w:left=\"0\""]),
    ];
    for (xml, want) in cases {
        let src = docx(&format!("<w:p><w:pPr>{xml}</w:pPr><w:r><w:t>x</w:t></w:r></w:p>"), vec![]);
        let doc = read(&src);
        let saved = save(&doc, &src);
        let ppr = first_ppr(&saved);
        for w in &want {
            assert!(ppr.contains(w), "{xml} -> {ppr}");
        }
        // A character count is not written together with its twips
        if xml.contains("Chars") {
            assert!(!ppr.contains("w:firstLine=") && !ppr.contains("w:hanging="), "{xml} -> {ppr}");
        }
        // Read again, the same indents
        let again = read(&saved);
        let (a, b): (Vec<_>, Vec<_>) = (doc.paragraphs().collect(), again.paragraphs().collect());
        assert_eq!((a[0].left_twips, a[0].right_twips, a[0].first_line_twips, a[0].first_line_chars, a[0].indent_explicit),
                   (b[0].left_twips, b[0].right_twips, b[0].first_line_twips, b[0].first_line_chars, b[0].indent_explicit), "{xml}");
    }
}

#[test]
fn a_space_of_zero_the_paragraph_stated_and_the_automatic_space_are_kept() {
    let src = docx(
        r#"<w:p><w:pPr><w:spacing w:before="0" w:after="0"/></w:pPr><w:r><w:t>a</w:t></w:r></w:p><w:p><w:pPr><w:spacing w:beforeAutospacing="1" w:afterAutospacing="0"/></w:pPr><w:r><w:t>b</w:t></w:r></w:p>"#,
        vec![],
    );
    let doc = read(&src);
    let saved = save(&doc, &src);
    let xml = part(&saved, "word/document.xml").unwrap();
    assert!(xml.contains(r#"w:before="0""#) && xml.contains(r#"w:after="0""#), "{xml}");
    assert!(xml.contains(r#"w:beforeAutospacing="1""#) && xml.contains(r#"w:afterAutospacing="0""#), "{xml}");
    let again = read(&saved);
    let (a, b): (Vec<_>, Vec<_>) = (doc.paragraphs().collect(), again.paragraphs().collect());
    for i in 0..2 {
        assert_eq!((a[i].before_explicit, a[i].after_explicit, a[i].auto_before, a[i].auto_after),
                   (b[i].before_explicit, b[i].after_explicit, b[i].auto_before, b[i].auto_after), "paragraph {i}");
    }
}

#[test]
fn paragraph_borders_keep_their_sides_width_and_space() {
    let src = docx(
        r#"<w:p><w:pPr><w:pBdr><w:top w:val="single" w:sz="12" w:space="3"/><w:bottom w:val="single" w:sz="12" w:space="3"/><w:between w:val="single" w:sz="12" w:space="3"/></w:pBdr></w:pPr><w:r><w:t>x</w:t></w:r></w:p>"#,
        vec![],
    );
    let doc = read(&src);
    let saved = save(&doc, &src);
    let ppr = first_ppr(&saved);
    assert_order(&ppr, &["pBdr", "top", "bottom", "between"]);
    assert!(!ppr.contains("<w:left") && !ppr.contains("<w:right"), "{ppr}");
    assert!(ppr.contains(r#"w:sz="12""#) && ppr.contains(r#"w:space="3""#), "{ppr}");
    let again = read(&saved);
    let (a, b): (Vec<_>, Vec<_>) = (doc.paragraphs().collect(), again.paragraphs().collect());
    assert_eq!(a[0].border, b[0].border);
}

/// The first letters of the document are edited: a table or a paragraph that was not edited is
/// written as the file had it, and what is looked at here is how one is written anew
fn edit(doc: &mut typeset::Document) {
    let p = match &mut doc.blocks[0] {
        typeset::Block::Para(p) => p,
        typeset::Block::Table(t) => &mut t.rows[0][0].paragraphs[0],
    };
    p.runs[0].text.push('z');
}

#[test]
fn a_paragraph_names_the_list_it_read_when_the_package_keeps_its_numbering() {
    let numbering = format!(
        r#"<w:numbering xmlns:w="{W}"><w:abstractNum w:abstractNumId="0"><w:lvl w:ilvl="0"><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/></w:lvl></w:abstractNum><w:num w:numId="7"><w:abstractNumId w:val="0"/></w:num></w:numbering>"#
    );
    let body = r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="7"/></w:numPr></w:pPr><w:r><w:t>item</w:t></w:r></w:p>"#;
    let src = docx(body, vec![("word/numbering.xml", numbering)]);
    let doc = read(&src);
    assert_eq!(doc.paragraphs().next().unwrap().list_id, Some(7));
    let saved = save(&doc, &src);
    assert!(first_ppr(&saved).contains(r#"<w:numId w:val="7"/>"#), "{}", first_ppr(&saved));
    // The package has no numbering of its own: the two this writer makes
    let src2 = docx(body, vec![]);
    let mut doc2 = read(&src2);
    edit(&mut doc2);
    let saved2 = save(&doc2, &src2);
    let ppr = first_ppr(&saved2);
    assert!(ppr.contains(r#"<w:numId w:val="1"/>"#) || ppr.contains(r#"<w:numId w:val="2"/>"#), "{ppr}");
    assert!(!ppr.contains(r#"<w:numId w:val="7"/>"#), "{ppr}");
}

// ---------------------------------------------------------------- floating tables

fn floating(attrs: &str, overlap: &str) -> Vec<u8> {
    docx(
        &format!(
            r#"<w:p><w:r><w:t>before</w:t></w:r></w:p><w:tbl><w:tblPr><w:tblStyle w:val="TableGrid"/><w:tblpPr {attrs}/>{overlap}<w:tblW w:w="3000" w:type="dxa"/></w:tblPr><w:tblGrid><w:gridCol w:w="3000"/></w:tblGrid><w:tr><w:tc><w:p><w:r><w:t>cell</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:p/>"#
        ),
        vec![],
    )
}

fn tblp(saved: &[u8]) -> (String, String) {
    let xml = part(saved, "word/document.xml").unwrap();
    let i = xml.find("<w:tblPr>").unwrap();
    let e = xml[i..].find("</w:tblPr>").unwrap() + i;
    let pr = xml[i..e].to_string();
    let j = pr.find("<w:tblpPr").unwrap_or_else(|| panic!("no w:tblpPr in {pr}"));
    let k = pr[j..].find("/>").unwrap() + j;
    (pr[j..k + 2].to_string(), pr)
}

#[test]
fn a_floating_table_keeps_every_attribute_of_tblppr() {
    let attrs = r#"w:leftFromText="142" w:rightFromText="143" w:topFromText="144" w:bottomFromText="145" w:vertAnchor="page" w:horzAnchor="margin" w:tblpXSpec="center" w:tblpY="2880""#;
    let src = floating(attrs, "");
    let doc = read(&src);
    let t = doc.tables().next().unwrap();
    let fp = t.float_pos.as_ref().expect("float_pos");
    assert_eq!(fp.left_from_text, Some(142));
    assert_eq!(fp.vert_anchor.as_deref(), Some("page"));
    assert_eq!(fp.y, Some(2880));
    assert!(!fp.no_overlap);
    let saved = save(&doc, &src);
    let (tag, pr) = tblp(&saved);
    for want in [
        r#"w:leftFromText="142""#, r#"w:rightFromText="143""#, r#"w:topFromText="144""#, r#"w:bottomFromText="145""#,
        r#"w:vertAnchor="page""#, r#"w:horzAnchor="margin""#, r#"w:tblpXSpec="center""#, r#"w:tblpY="2880""#,
    ] {
        assert!(tag.contains(want), "{want} not in {tag}");
    }
    assert!(!tag.contains("tblpX=") && !tag.contains("tblpYSpec"), "{tag}");
    // CT_TblPrBase: tblStyle, tblpPr, tblOverlap, ... (tblW is not written yet)
    assert_order(&pr, &["tblStyle", "tblpPr"]);
    assert!(!pr.contains("tblOverlap"));
    // Read again, the same position
    let again = read(&saved);
    assert_eq!(again.tables().next().unwrap().float_pos, t.float_pos);
    assert_eq!(again.tables().next().unwrap().float_y_mm, t.float_y_mm);
}

#[test]
fn a_floating_table_keeps_the_absolute_position_and_the_overlap_setting() {
    let src = floating(r#"w:vertAnchor="text" w:horzAnchor="text" w:tblpX="1440" w:tblpYSpec="top" w:tblpY="73""#,
                       r#"<w:tblOverlap w:val="never"/>"#);
    let doc = read(&src);
    let fp = doc.tables().next().unwrap().float_pos.clone().unwrap();
    assert!(fp.no_overlap);
    assert_eq!((fp.x, fp.y, fp.y_spec.as_deref()), (Some(1440), Some(73), Some("top")));
    let saved = save(&doc, &src);
    let (tag, pr) = tblp(&saved);
    assert!(tag.contains(r#"w:tblpX="1440""#) && tag.contains(r#"w:tblpYSpec="top""#), "{tag}");
    assert_order(&pr, &["tblpPr", "tblOverlap"]);
    assert!(pr.contains(r#"<w:tblOverlap w:val="never"/>"#), "{pr}");
    assert_eq!(read(&saved).tables().next().unwrap().float_pos, Some(fp));
}

#[test]
fn a_table_that_does_not_float_gets_no_tblppr_and_overlap_is_ignored_for_it() {
    let src = docx(
        r#"<w:tbl><w:tblPr><w:tblOverlap w:val="never"/></w:tblPr><w:tblGrid><w:gridCol w:w="3000"/></w:tblGrid><w:tr><w:tc><w:p><w:r><w:t>cell</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:p/>"#,
        vec![],
    );
    let mut doc = read(&src);
    assert!(doc.tables().next().unwrap().float_pos.is_none());
    edit(&mut doc);
    let xml = part(&save(&doc, &src), "word/document.xml").unwrap();
    assert!(!xml.contains("tblpPr") && !xml.contains("tblOverlap"), "{xml}");
}

// ------------------------------------------------ step 2: three-valued properties, line spacing, level

fn doc_xml(zip: &[u8]) -> String {
    part(zip, "word/document.xml").unwrap()
}

#[test]
fn an_explicit_off_cancels_the_style_and_is_written_back() {
    // ECMA-376 17.7.2: the paragraph's value wins over the style's, an explicit off included
    let styles = format!(r#"<w:styles xmlns:w="{W}"><w:style w:type="paragraph" w:default="1" w:styleId="N"><w:name w:val="Normal"/><w:pPr><w:keepNext/><w:keepLines/><w:snapToGrid w:val="0"/><w:contextualSpacing/></w:pPr></w:style></w:styles>"#);
    let body = concat!(
        r#"<w:p><w:pPr><w:keepNext w:val="0"/><w:keepLines w:val="0"/><w:snapToGrid w:val="1"/><w:contextualSpacing w:val="0"/></w:pPr><w:r><w:t>off</w:t></w:r></w:p>"#,
        r#"<w:p><w:r><w:t>style</w:t></w:r></w:p>"#,
    );
    let src = docx(body, vec![("word/styles.xml", styles)]);
    let doc = read(&src);
    let ps: Vec<_> = doc.paragraphs().collect();
    assert_eq!((ps[0].keep_next, ps[0].keep_lines, ps[0].no_grid, ps[0].contextual_spacing),
               (Some(false), Some(false), Some(false), Some(false)));
    assert_eq!((ps[1].keep_next, ps[1].keep_lines, ps[1].no_grid, ps[1].contextual_spacing), (None, None, None, None));
    // The composed copy has the paragraph's own off over the style's on, and the style's on where the paragraph says nothing
    let d = typeset::theme::compose(&doc, &typeset::theme::default_theme());
    let c: Vec<_> = d.paragraphs().collect();
    assert_eq!((c[0].keep_next, c[0].keep_lines, c[0].no_grid), (Some(false), Some(false), Some(false)));
    assert_eq!((c[1].keep_next, c[1].keep_lines, c[1].no_grid), (Some(true), Some(true), Some(true)));
    // Written in the order of CT_PPrBase: keepNext, keepLines, ..., snapToGrid, ..., contextualSpacing
    let xml = doc_xml(&save(&doc, &src));
    assert!(xml.contains(r#"<w:keepNext w:val="0"/><w:keepLines w:val="0"/>"#), "{xml}");
    assert!(xml.contains(r#"<w:snapToGrid w:val="1"/>"#), "{xml}");
    assert!(xml.contains(r#"<w:contextualSpacing w:val="0"/>"#), "{xml}");
    let at = |s: &str| xml.find(s).unwrap();
    assert!(at("<w:snapToGrid") < at("<w:contextualSpacing"));
    // The paragraph that states nothing writes nothing of it
    assert_eq!(xml.matches("<w:keepNext").count(), 1, "{xml}");
    // And reads the same again
    let again = read(&save(&doc, &src));
    let p2: Vec<_> = again.paragraphs().collect();
    assert_eq!((p2[0].keep_next, p2[0].keep_lines, p2[0].no_grid, p2[0].contextual_spacing),
               (ps[0].keep_next, ps[0].keep_lines, ps[0].no_grid, ps[0].contextual_spacing));
}

#[test]
fn a_stated_single_line_spacing_is_written_but_a_new_paragraphs_default_is_not() {
    let body = concat!(
        r#"<w:p><w:pPr><w:spacing w:line="240" w:lineRule="auto"/></w:pPr><w:r><w:t>single</w:t></w:r></w:p>"#,
        r#"<w:p><w:pPr><w:spacing w:after="120"/></w:pPr><w:r><w:t>no line</w:t></w:r></w:p>"#,
    );
    let src = docx(body, vec![]);
    let doc = read(&src);
    let ps: Vec<_> = doc.paragraphs().collect();
    assert!(ps[0].line_explicit && !ps[1].line_explicit);
    let xml = doc_xml(&save(&doc, &src));
    assert!(xml.contains(r#"<w:spacing w:line="240" w:lineRule="auto"/>"#), "{xml}");
    assert_eq!(xml.matches("w:lineRule").count(), 1, "{xml}");
    // A paragraph made by the program has line_spacing 1.0 and has not stated it
    let mut d2 = read(&docx(r#"<w:p><w:r><w:t>x</w:t></w:r></w:p>"#, vec![]));
    if let typeset::Block::Para(p) = &mut d2.blocks[0] {
        p.line_spacing = 1.0;
        p.space_after_pt = 6.0;
    }
    let xml = doc_xml(&save(&d2, &docx(r#"<w:p><w:r><w:t>x</w:t></w:r></w:p>"#, vec![])));
    assert!(!xml.contains("w:lineRule") && !xml.contains("w:line="), "{xml}");
}

#[test]
fn the_list_level_is_written_as_stated_not_as_the_indent() {
    let numbering = format!(
        r#"<w:numbering xmlns:w="{W}"><w:abstractNum w:abstractNumId="0"><w:lvl w:ilvl="0"><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/></w:lvl><w:lvl w:ilvl="1"><w:numFmt w:val="decimal"/><w:lvlText w:val="%2."/></w:lvl></w:abstractNum><w:num w:numId="7"><w:abstractNumId w:val="0"/></w:num></w:numbering>"#
    );
    // Level 0, and an indent of 2400 twips on the paragraph: the item stays on the first level
    let body = r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="7"/></w:numPr><w:ind w:left="2400"/></w:pPr><w:r><w:t>item</w:t></w:r></w:p>"#;
    let src = docx(body, vec![("word/numbering.xml", numbering)]);
    let mut doc = read(&src);
    let p = doc.paragraphs().next().unwrap();
    assert_eq!((p.indent, p.left_twips), (0, 2400));
    assert_eq!(p.list_level.map(|l| l.level), Some(0));
    assert!(doc_xml(&save(&doc, &src)).contains(r#"<w:ilvl w:val="0"/>"#));
    // The indent changed since: the level follows it
    if let typeset::Block::Para(p) = &mut doc.blocks[0] {
        p.indent = 1;
    }
    assert!(doc_xml(&save(&doc, &src)).contains(r#"<w:ilvl w:val="1"/>"#));
}

#[test]
fn a_line_height_in_points_is_written_for_a_paragraph_with_nothing_else() {
    // `w:lineRule` exact and atLeast (17.3.1.33) with no style and no other property
    let body = concat!(
        r#"<w:p><w:pPr><w:spacing w:line="300" w:lineRule="exact"/></w:pPr><w:r><w:t>a</w:t></w:r></w:p>"#,
        r#"<w:p><w:pPr><w:spacing w:line="363" w:lineRule="atLeast"/></w:pPr><w:r><w:t>b</w:t></w:r></w:p>"#,
    );
    let src = docx(body, vec![]);
    let xml = doc_xml(&save(&read(&src), &src));
    assert!(xml.contains(r#"<w:spacing w:line="300" w:lineRule="exact"/>"#), "{xml}");
    assert!(xml.contains(r#"<w:spacing w:line="363" w:lineRule="atLeast"/>"#), "{xml}");
}

#[test]
fn the_level_stated_beside_a_numbering_of_zero_is_written_too() {
    let body = r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="0"/></w:numPr></w:pPr><w:r><w:t>a</w:t></w:r></w:p>"#;
    let src = docx(body, vec![]);
    let xml = doc_xml(&save(&read(&src), &src));
    assert!(xml.contains(r#"<w:numPr><w:ilvl w:val="0"/><w:numId w:val="0"/></w:numPr>"#), "{xml}");
}

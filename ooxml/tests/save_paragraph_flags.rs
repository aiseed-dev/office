//! The line breaking flags and the direction of a paragraph and the run
//! properties of East Asian typography (2026-10-21, step 2 of
//! docs/design/flet-client.ja.adoc):
//!
//! * `w:kinsoku` 17.3.1.16, `w:wordWrap` 17.3.1.45, `w:overflowPunct`
//!   17.3.1.21, `w:topLinePunct` 17.3.1.43 and `w:bidi` 17.3.1.6 come from the
//!   paragraph, its style and `w:pPrDefault`, and the paragraph's own are
//!   written back in the order of CT_PPrBase (17.3.1.26),
//! * `w:fitText` 17.3.2.14, `w:rtl` 17.3.2.30 and `w:eastAsianLayout`
//!   17.3.2.10 of a run are written back after `w:sz` (CT_RPr, 17.3.2.28).

use std::io::{Cursor, Read, Write};

fn docx(body: &str, styles: &str) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let o: zip::write::FileOptions<'_, ()> = Default::default();
    let mut put = |n: &str, d: &str| {
        zip.start_file(n, o).unwrap();
        zip.write_all(d.as_bytes()).unwrap();
    };
    put("[Content_Types].xml", r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/></Types>"#);
    put("_rels/.rels", r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#);
    put("word/_rels/document.xml.rels", r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>"#);
    put("word/document.xml", &format!(r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{body}</w:body></w:document>"#));
    put("word/styles.xml", &format!(r#"<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">{styles}</w:styles>"#));
    zip.finish().unwrap().into_inner()
}

fn read(src: &[u8]) -> typeset::Document {
    ooxml::read(Cursor::new(src)).expect("not read").0
}

fn saved_xml(doc: &typeset::Document) -> String {
    let mut out = Vec::new();
    ooxml::write(doc, Cursor::new(&mut out)).expect("not written");
    let mut z = zip::ZipArchive::new(Cursor::new(&out)).unwrap();
    let mut xml = String::new();
    z.by_name("word/document.xml").unwrap().read_to_string(&mut xml).unwrap();
    xml
}

#[test]
fn the_flags_of_a_paragraph_are_written_back_with_their_values_in_order() {
    let src = docx(concat!(
        r#"<w:p><w:pPr><w:kinsoku w:val="0"/><w:wordWrap w:val="off"/><w:overflowPunct w:val="0"/><w:topLinePunct w:val="1"/><w:autoSpaceDE w:val="0"/><w:bidi/><w:jc w:val="center"/><w:textDirection w:val="tbRl"/></w:pPr><w:r><w:t>a</w:t></w:r></w:p>"#,
        r#"<w:p><w:pPr><w:kinsoku/><w:bidi w:val="0"/></w:pPr><w:r><w:t>b</w:t></w:r></w:p>"#,
        r#"<w:p><w:r><w:t>c</w:t></w:r></w:p>"#,
    ), "");
    let doc = read(&src);
    let ps: Vec<_> = doc.paragraphs().collect();
    assert_eq!(ps[0].flags, typeset::ParaFlags {
        kinsoku: Some(false), word_wrap: Some(false), overflow_punct: Some(false),
        top_line_punct: Some(true), bidi: Some(true), text_dir: Some(typeset::TextDir::TbRl),
        from_file: true, ..Default::default() });
    assert_eq!(ps[1].flags, typeset::ParaFlags { kinsoku: Some(true), bidi: Some(false), from_file: true, ..Default::default() });
    assert_eq!(ps[2].flags, typeset::ParaFlags { from_file: true, ..Default::default() });
    let xml = saved_xml(&doc);
    assert!(xml.contains(concat!(
        r#"<w:kinsoku w:val="0"/><w:wordWrap w:val="0"/><w:overflowPunct w:val="0"/>"#,
        r#"<w:topLinePunct w:val="1"/><w:autoSpaceDE w:val="0"/><w:bidi w:val="1"/>"#)), "{xml}");
    assert!(xml.contains(r#"<w:kinsoku w:val="1"/><w:bidi w:val="0"/>"#), "{xml}");
    assert!(xml.contains(r#"<w:jc w:val="center"/><w:textDirection w:val="tbRl"/>"#), "{xml}");
    // A flag that nothing states is not written
    assert_eq!(xml.matches("<w:kinsoku").count(), 2, "{xml}");
    let again = read(&{
        let mut out = Vec::new();
        ooxml::write_with(&doc, Some(Cursor::new(&src[..])), Cursor::new(&mut out)).unwrap();
        out
    });
    let ps2: Vec<_> = again.paragraphs().collect();
    assert_eq!((ps2[0].flags, ps2[1].flags, ps2[2].flags), (ps[0].flags, ps[1].flags, ps[2].flags));
}

#[test]
fn the_style_and_the_default_give_the_flags_to_a_paragraph_that_states_none() {
    let src = docx(concat!(
        r#"<w:p><w:r><w:t>default</w:t></w:r></w:p>"#,
        r#"<w:p><w:pPr><w:pStyle w:val="s"/></w:pPr><w:r><w:t>style</w:t></w:r></w:p>"#,
        r#"<w:p><w:pPr><w:pStyle w:val="s"/><w:kinsoku/></w:pPr><w:r><w:t>own</w:t></w:r></w:p>"#,
    ), concat!(
        r#"<w:docDefaults><w:pPrDefault><w:pPr><w:wordWrap w:val="0"/></w:pPr></w:pPrDefault></w:docDefaults>"#,
        r#"<w:style w:type="paragraph" w:default="1" w:styleId="a"><w:name w:val="Normal"/><w:pPr><w:overflowPunct w:val="0"/></w:pPr></w:style>"#,
        r#"<w:style w:type="paragraph" w:styleId="s"><w:name w:val="S"/><w:basedOn w:val="a"/><w:pPr><w:kinsoku w:val="0"/></w:pPr></w:style>"#,
    ));
    let doc = read(&src);
    let d = typeset::theme::compose(&doc, &typeset::theme::default_theme());
    let flags = |t: &str| d.paragraphs().find(|p| p.runs.iter().any(|r| r.text == t)).unwrap().flags;
    // Normal: overflowPunct off; the default: wordWrap off
    assert_eq!(flags("default"), typeset::ParaFlags { overflow_punct: Some(false), word_wrap: Some(false), from_file: true, ..Default::default() });
    // S is based on Normal: its own kinsoku off, Normal's overflowPunct off
    assert_eq!(flags("style"), typeset::ParaFlags { kinsoku: Some(false), overflow_punct: Some(false), word_wrap: Some(false), from_file: true, ..Default::default() });
    // The paragraph's own value wins over the style's
    assert_eq!(flags("own").kinsoku, Some(true));
    // Saving writes only what the paragraph itself stated
    let xml = saved_xml(&doc);
    assert_eq!(xml.matches("<w:kinsoku").count(), 1, "{xml}");
    assert!(!xml.contains("w:wordWrap") && !xml.contains("w:overflowPunct"), "{xml}");
}

#[test]
fn fit_text_rtl_and_east_asian_layout_of_a_run_are_written_back_after_the_size() {
    let src = docx(concat!(
        r#"<w:p><w:r><w:rPr><w:sz w:val="24"/><w:fitText w:id="-917168896" w:val="1300"/></w:rPr><w:t>均等</w:t></w:r>"#,
        r#"<w:r><w:rPr><w:b/><w:fitText w:id="-917168896" w:val="1300"/></w:rPr><w:t>割付</w:t></w:r>"#,
        r#"<w:r><w:rPr><w:rtl/></w:rPr><w:t>ب</w:t></w:r>"#,
        r#"<w:r><w:rPr><w:eastAsianLayout w:id="1101822208" w:combine="1" w:combineBrackets="round"/></w:rPr><w:t>割注</w:t></w:r>"#,
        r#"<w:r><w:rPr><w:eastAsianLayout w:id="1" w:vert="1"/></w:rPr><w:t>12</w:t></w:r></w:p>"#,
    ), "");
    let doc = read(&src);
    let p = doc.paragraphs().next().unwrap();
    let f = |i: usize| &p.runs[i].fmt;
    assert_eq!(f(0).fit_text, Some(typeset::FitText { width_twips: 1300, id: Some(-917168896) }));
    assert_eq!(f(1).fit_text, f(0).fit_text);
    assert!(f(2).rtl && f(2).fit_text.is_none());
    assert_eq!(f(3).east_asian.as_ref().map(|e| (e.combine, e.combine_brackets.as_deref(), e.id)),
               Some((Some(true), Some("round"), Some(1101822208))));
    assert_eq!(f(4).east_asian.as_ref().map(|e| (e.vert, e.combine)), Some((Some(true), None)));
    let xml = saved_xml(&doc);
    assert!(xml.contains(r#"<w:sz w:val="24"/><w:fitText w:val="1300" w:id="-917168896"/>"#), "{xml}");
    assert!(xml.contains(r#"<w:rtl/>"#), "{xml}");
    assert!(xml.contains(r#"<w:eastAsianLayout w:id="1101822208" w:combine="1" w:combineBrackets="round"/>"#), "{xml}");
    assert!(xml.contains(r#"<w:eastAsianLayout w:id="1" w:vert="1"/>"#), "{xml}");
    assert_eq!(xml.matches("<w:fitText").count(), 2, "{xml}");
}

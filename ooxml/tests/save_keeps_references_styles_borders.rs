//! What saving an edited docx must keep (2026-10-21, the save check of the
//! Flet Doc control, docs/design/flet-client.ja.adoc):
//!
//! * every `w:headerReference` / `w:footerReference` written names a
//!   relationship and a part that exist (ECMA-376 17.10.5, 17.10.2),
//! * a style that names `w:numPr` is not rewritten when nothing changed, and
//!   a style that did change keeps its `w:numPr` and its children in the
//!   order of CT_Style (17.7.4.17),
//! * a cell border keeps the width, the line count and the colour the model
//!   holds (17.4.66 tcBorders, 17.18.2 ST_Border).

use std::io::{Cursor, Read, Write};

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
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

fn base_parts(document: String, rels: String) -> Vec<(&'static str, String)> {
    vec![
        ("[Content_Types].xml", r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/></Types>"#.to_string()),
        ("_rels/.rels", format!(r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL}/officeDocument" Target="word/document.xml"/></Relationships>"#)),
        ("word/document.xml", document),
        ("word/_rels/document.xml.rels", format!(r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{rels}</Relationships>"#)),
    ]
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

/// The values of `attr` in every `<tag …>` of `xml`
fn attrs(xml: &str, tag: &str, attr: &str) -> Vec<String> {
    let mut v = Vec::new();
    let mut at = 0;
    while let Some(i) = xml[at..].find(tag) {
        let s = at + i;
        let e = xml[s..].find('>').map_or(xml.len(), |e| s + e);
        if let Some(k) = xml[s..e].find(&format!("{attr}=\"")) {
            let t = &xml[s + k + attr.len() + 2..e];
            v.push(t[..t.find('"').unwrap()].to_string());
        }
        at = e;
    }
    v
}

/// Every header/footer reference of the saved document resolves to a
/// relationship whose target is a part of the package
fn assert_references_resolve(saved: &[u8]) {
    let doc = part(saved, "word/document.xml").unwrap();
    let rels = part(saved, "word/_rels/document.xml.rels").unwrap();
    let mut z = zip::ZipArchive::new(Cursor::new(saved)).unwrap();
    for tag in ["<w:headerReference", "<w:footerReference"] {
        for id in attrs(&doc, tag, "r:id") {
            let at = rels
                .find(&format!("Id=\"{id}\""))
                .unwrap_or_else(|| panic!("{tag} {id} has no relationship:\n{rels}"));
            let e = rels[at..].find("/>").unwrap() + at;
            let target = attrs(&rels[at..e + 2], "Relationship", "Target").pop().unwrap_or_else(|| {
                // Id came before Target in this relationship
                let s = rels[..at].rfind("<Relationship").unwrap();
                attrs(&rels[s..e + 2], "Relationship", "Target").pop().unwrap()
            });
            assert!(z.by_name(&format!("word/{target}")).is_ok(), "{tag} {id}: no part {target}");
        }
    }
}

/// A two-section document with a header and a footer in the first section
/// only. The last section names none and inherits them (17.10.5).
fn two_sections() -> Vec<u8> {
    let document = format!(
        r#"<w:document xmlns:w="{W}" xmlns:r="{R}"><w:body>
<w:p><w:pPr><w:sectPr><w:headerReference w:type="default" r:id="rId5"/><w:footerReference w:type="default" r:id="rId6"/><w:pgSz w:w="11906" w:h="16838"/></w:sectPr></w:pPr><w:r><w:t>one</w:t></w:r></w:p>
<w:p><w:r><w:t>two</w:t></w:r></w:p>
<w:sectPr><w:pgSz w:w="11906" w:h="16838"/></w:sectPr></w:body></w:document>"#
    );
    let mut parts = base_parts(
        document,
        format!(r#"<Relationship Id="rId5" Type="{REL}/header" Target="header1.xml"/><Relationship Id="rId6" Type="{REL}/footer" Target="footer1.xml"/>"#),
    );
    parts.push(("word/header1.xml", format!(r#"<w:hdr xmlns:w="{W}"><w:p><w:r><w:t>HEAD</w:t></w:r></w:p></w:hdr>"#)));
    parts.push(("word/footer1.xml", format!(r#"<w:ftr xmlns:w="{W}"><w:p><w:r><w:t>FOOT</w:t></w:r></w:p></w:ftr>"#)));
    package(&parts)
}

#[test]
fn a_header_only_in_the_first_section_leaves_no_dangling_reference() {
    let src = two_sections();
    let (doc, _) = ooxml::read(Cursor::new(&src)).expect("not read");
    // The last section shows the inherited header and footer
    assert_eq!(doc.header.paragraphs.len(), 1);
    assert_eq!(doc.footer.paragraphs.len(), 1);

    // Unchanged: the header and footer parts are carried over
    let saved = save(&doc, &src);
    assert_references_resolve(&saved);
    let xml = part(&saved, "word/document.xml").unwrap();
    // The first section keeps its two references; the last section gets none
    assert_eq!(attrs(&xml, "<w:headerReference", "r:id"), vec!["rId5"], "{xml}");
    assert_eq!(attrs(&xml, "<w:footerReference", "r:id"), vec!["rId6"], "{xml}");

    // Edited: the header part is made again, still under its own name
    let mut edited = doc.clone();
    edited.header.paragraphs[0].runs[0].text = "HEAD2".to_string();
    let saved = save(&edited, &src);
    assert_references_resolve(&saved);
    assert!(part(&saved, "word/header1.xml").unwrap().contains("HEAD2"));
    // Saved twice, it is still sound
    let (doc2, _) = ooxml::read(Cursor::new(&saved)).expect("not read again");
    assert_references_resolve(&save(&doc2, &saved));
}

#[test]
fn a_header_made_by_the_app_is_still_referenced() {
    // A document with no header gets one: the reference, the relationship
    // and the part all come together
    let document = format!(
        r#"<w:document xmlns:w="{W}" xmlns:r="{R}"><w:body><w:p><w:r><w:t>x</w:t></w:r></w:p><w:sectPr><w:pgSz w:w="11906" w:h="16838"/></w:sectPr></w:body></w:document>"#
    );
    let src = package(&base_parts(document, String::new()));
    let (mut doc, _) = ooxml::read(Cursor::new(&src)).expect("not read");
    let p = doc.paragraphs().next().expect("no paragraph").clone();
    doc.header.paragraphs.push(p);
    let saved = save(&doc, &src);
    assert_references_resolve(&saved);
    let xml = part(&saved, "word/document.xml").unwrap();
    assert_eq!(attrs(&xml, "<w:headerReference", "r:id").len(), 1, "{xml}");
}

const NUMBERING: &str = r#"<w:numbering xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:abstractNum w:abstractNumId="0"><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="bullet"/><w:lvlText w:val="&#8226;"/><w:pPr><w:ind w:left="720" w:hanging="360"/></w:pPr></w:lvl></w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num></w:numbering>"#;

fn with_list_style() -> (Vec<u8>, String) {
    let styles = format!(
        r#"<w:styles xmlns:w="{W}"><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/></w:style><w:style w:type="paragraph" w:styleId="ListBullet"><w:name w:val="List Bullet"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:uiPriority w:val="99"/><w:unhideWhenUsed/><w:rsid w:val="00AB12CD"/><w:pPr><w:numPr><w:numId w:val="1"/></w:numPr><w:contextualSpacing/></w:pPr><w:rPr><w:b/></w:rPr></w:style></w:styles>"#
    );
    let document = format!(
        r#"<w:document xmlns:w="{W}" xmlns:r="{R}"><w:body><w:p><w:pPr><w:pStyle w:val="ListBullet"/></w:pPr><w:r><w:t>item</w:t></w:r></w:p><w:sectPr><w:pgSz w:w="11906" w:h="16838"/></w:sectPr></w:body></w:document>"#
    );
    let mut parts = base_parts(
        document,
        format!(r#"<Relationship Id="rId1" Type="{REL}/styles" Target="styles.xml"/><Relationship Id="rId2" Type="{REL}/numbering" Target="numbering.xml"/>"#),
    );
    parts.push(("word/styles.xml", styles.clone()));
    parts.push(("word/numbering.xml", NUMBERING.to_string()));
    (package(&parts), styles)
}

#[test]
fn a_style_with_numbering_is_not_rewritten_when_nothing_changed() {
    let (src, styles) = with_list_style();
    let (doc, _) = ooxml::read(Cursor::new(&src)).expect("not read");
    let st = doc.styles.iter().find(|s| s.id == "ListBullet").expect("no style");
    // The numbering reached the style, so it differs from a read without
    // the numbering tables, the comparison that used to count it as changed
    assert!(st.para.list_left_twips.is_some(), "the style should carry its numbering indent");
    let saved = save(&doc, &src);
    assert_eq!(part(&saved, "word/styles.xml").unwrap(), styles);
}

#[test]
fn a_changed_style_keeps_its_numbering_and_the_schema_order() {
    let (src, _) = with_list_style();
    let (mut doc, _) = ooxml::read(Cursor::new(&src)).expect("not read");
    let st = doc.styles.iter_mut().find(|s| s.id == "ListBullet").unwrap();
    st.quick_style = true;
    st.para.space_after_pt = Some(6.0);
    let saved = save(&doc, &src);
    let out = part(&saved, "word/styles.xml").unwrap();
    let at = out.find("w:styleId=\"ListBullet\"").unwrap();
    let style = &out[at..out[at..].find("</w:style>").unwrap() + at];
    // The order of CT_Style, and in the paragraph properties that of CT_PPrGeneral
    let order = ["<w:name", "<w:basedOn", "<w:next", "<w:uiPriority", "<w:unhideWhenUsed",
                 "<w:qFormat", "<w:rsid", "<w:pPr>", "<w:numPr>", "<w:spacing",
                 "<w:contextualSpacing", "</w:pPr>", "<w:rPr>"];
    let mut last = 0;
    for tag in order {
        let i = style.find(tag).unwrap_or_else(|| panic!("{tag} missing in {style}"));
        assert!(i >= last, "{tag} is out of order in {style}");
        last = i;
    }
    assert!(style.contains(r#"w:after="120""#), "{style}");
    // The other style is as it was
    let normal = out.find("w:styleId=\"Normal\"").unwrap();
    assert!(out[normal..].starts_with("w:styleId=\"Normal\"><w:name w:val=\"Normal\"/><w:qFormat/></w:style>"));
    // And it reads back with the same numbering
    let (back, _) = ooxml::read(Cursor::new(&saved)).expect("not read again");
    let b = back.styles.iter().find(|s| s.id == "ListBullet").unwrap();
    assert!(b.quick_style && b.para.list_left_twips.is_some());
}

#[test]
fn a_cell_border_keeps_its_line_count_width_and_colour() {
    let document = format!(
        r#"<w:document xmlns:w="{W}"><w:body><w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w="5000"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tcBorders><w:top w:val="double" w:sz="6" w:space="0" w:color="FF0000"/><w:left w:val="single" w:sz="4" w:space="0" w:color="00FF00"/><w:bottom w:val="single" w:sz="24" w:space="0" w:color="123456"/><w:right w:val="nil"/></w:tcBorders></w:tcPr><w:p><w:r><w:t>x</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:body></w:document>"#
    );
    let src = package(&base_parts(document, String::new()));
    let (doc, _) = ooxml::read(Cursor::new(&src)).expect("not read");
    let saved = save(&doc, &src);
    let xml = part(&saved, "word/document.xml").unwrap();
    // The pen of each side is written as the file had it, `w:space` included
    // (step 2, 2026-10-21; before, the model's fields were written)
    assert!(xml.contains(r#"<w:top w:val="double" w:sz="6" w:space="0" w:color="FF0000"/>"#), "{xml}");
    assert!(xml.contains(r#"<w:left w:val="single" w:sz="4" w:space="0" w:color="00FF00"/>"#), "{xml}");
    assert!(xml.contains(r#"<w:bottom w:val="single" w:sz="24" w:space="0" w:color="123456"/>"#), "{xml}");
    assert!(xml.contains(r#"<w:right w:val="nil"/>"#), "{xml}");
    // The model after a second read is the one before
    let (back, _) = ooxml::read(Cursor::new(&saved)).expect("not read again");
    let cb = |d: &typeset::Document| d.tables().next().unwrap().rows[0][0].borders;
    assert_eq!(cb(&doc), cb(&back));
}

#[test]
fn a_cell_border_with_no_colour_is_written_auto() {
    let document = format!(
        r#"<w:document xmlns:w="{W}"><w:body><w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w="5000"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tcBorders><w:bottom w:val="single" w:sz="8"/></w:tcBorders></w:tcPr><w:p><w:r><w:t>x</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:body></w:document>"#
    );
    let src = package(&base_parts(document, String::new()));
    let (mut doc, _) = ooxml::read(Cursor::new(&src)).expect("not read");
    // A pen the file stated is written as it was: no `w:color` is `auto` (17.18.2)
    let xml = part(&save(&doc, &src), "word/document.xml").unwrap();
    assert!(xml.contains(r#"<w:bottom w:val="single" w:sz="8"/>"#), "{xml}");
    // A side made from the fields of the model has no pen to give, and says `auto`
    if let Some(typeset::Block::Table(t)) = doc.blocks.iter_mut().find(|b| matches!(b, typeset::Block::Table(_))) {
        t.rows[0][0].borders.pens = [None; 6];
    }
    let xml = part(&save(&doc, &src), "word/document.xml").unwrap();
    assert!(xml.contains(r#"<w:bottom w:val="single" w:sz="8" w:color="auto"/>"#), "{xml}");
}

#[test]
fn a_tables_style_conditions_are_written_back() {
    // ECMA-376 17.4.56 tblLook, in the order of CT_TblPrBase: after tblCellMar
    let document = format!(
        r#"<w:document xmlns:w="{W}"><w:body><w:tbl><w:tblPr><w:tblStyle w:val="T1"/><w:tblBorders><w:top w:val="single" w:sz="4" w:color="000000"/></w:tblBorders><w:tblLook w:val="04A0" w:firstRow="1" w:lastRow="0" w:firstColumn="1" w:lastColumn="0" w:noHBand="0" w:noVBand="1"/></w:tblPr><w:tblGrid><w:gridCol w:w="5000"/></w:tblGrid><w:tr><w:tc><w:p><w:r><w:t>x</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:body></w:document>"#
    );
    let src = package(&base_parts(document, String::new()));
    let (doc, _) = ooxml::read(Cursor::new(&src)).expect("not read");
    let xml = part(&save(&doc, &src), "word/document.xml").unwrap();
    assert!(
        xml.contains(r#"<w:tblLook w:val="04A0" w:firstRow="1" w:lastRow="0" w:firstColumn="1" w:lastColumn="0" w:noHBand="0" w:noVBand="1"/>"#),
        "{xml}"
    );
    let at = |t: &str| xml.find(t).unwrap_or_else(|| panic!("{t} missing in {xml}"));
    assert!(at("<w:tblBorders") < at("<w:tblLook"), "{xml}");
    assert!(at("<w:tblLook") < at("</w:tblPr>"), "{xml}");
}

fn table_doc(tbl_pr: &str) -> (Vec<u8>, String) {
    // A table style with its own borders (17.7.6 style, 17.4.38 tblBorders)
    let styles = format!(
        r#"<w:styles xmlns:w="{W}"><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style><w:style w:type="table" w:styleId="T1"><w:name w:val="T1"/><w:tblPr><w:tblBorders><w:top w:val="single" w:sz="8" w:color="FF0000"/><w:bottom w:val="single" w:sz="8" w:color="FF0000"/><w:insideH w:val="single" w:sz="4" w:color="00FF00"/></w:tblBorders></w:tblPr></w:style></w:styles>"#
    );
    let document = format!(
        r#"<w:document xmlns:w="{W}"><w:body><w:tbl><w:tblPr><w:tblStyle w:val="T1"/>{tbl_pr}</w:tblPr><w:tblGrid><w:gridCol w:w="5000"/></w:tblGrid><w:tr><w:tc><w:p><w:r><w:t>x</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:body></w:document>"#
    );
    let mut parts = base_parts(document, format!(r#"<Relationship Id="rId1" Type="{REL}/styles" Target="styles.xml"/>"#));
    parts.push(("word/styles.xml", styles.clone()));
    (package(&parts), styles)
}

fn first_table(doc: &mut typeset::Document) -> &mut typeset::Table {
    match &mut doc.blocks[0] {
        typeset::Block::Table(t) => t,
        _ => panic!("not a table"),
    }
}

/// ECMA-376 17.7.2: a direct table property is applied after the table
/// style, so the style's borders must not be written back as direct ones
#[test]
fn borders_that_come_from_the_table_style_are_not_written_as_direct() {
    let (src, _) = table_doc("");
    let (mut doc, _) = ooxml::read(Cursor::new(&src)).expect("not read");
    let t = first_table(&mut doc);
    // The reader still draws the style's borders
    assert!(t.borders.top && t.borders.bottom && t.borders.inside_h && !t.borders.left);
    let xml = part(&save(&doc, &src), "word/document.xml").unwrap();
    assert!(!xml.contains("<w:tblBorders"), "{xml}");
    assert!(xml.contains(r#"<w:tblStyle w:val="T1"/>"#), "{xml}");
}

#[test]
fn a_table_with_no_style_borders_and_none_of_its_own_gets_no_tbl_borders() {
    let document = format!(
        r#"<w:document xmlns:w="{W}"><w:body><w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w="5000"/></w:tblGrid><w:tr><w:tc><w:p><w:r><w:t>x</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:body></w:document>"#
    );
    let src = package(&base_parts(document, String::new()));
    let (doc, _) = ooxml::read(Cursor::new(&src)).expect("not read");
    let xml = part(&save(&doc, &src), "word/document.xml").unwrap();
    assert!(!xml.contains("<w:tblBorders"), "{xml}");
}

#[test]
fn direct_table_borders_are_kept() {
    let (src, _) = table_doc(r#"<w:tblBorders><w:top w:val="single" w:sz="12" w:color="0000FF"/><w:insideV w:val="single" w:sz="4" w:color="000000"/></w:tblBorders>"#);
    let (doc, _) = ooxml::read(Cursor::new(&src)).expect("not read");
    let xml = part(&save(&doc, &src), "word/document.xml").unwrap();
    assert!(xml.contains("<w:tblBorders>"), "{xml}");
    assert!(xml.contains(r#"<w:top w:val="single" w:sz="12" w:color="0000FF"/>"#), "{xml}");
    // An edge the table says nothing about stays unsaid: it is the style's (17.4.38 and its edges)
    assert!(!xml.contains("<w:left") && !xml.contains("<w:bottom"), "{xml}");
}

/// ECMA-376 17.4.38 and its edges (`bottom`: "If this element is omitted, then the bottom of this
/// table shall have the border specified by the associated table style"): an empty `w:tblBorders`,
/// as Euro-Office writes it, says nothing, and each edge left out comes from the style
#[test]
fn an_edge_the_table_does_not_name_comes_from_the_table_style() {
    for empty in ["<w:tblBorders></w:tblBorders>", "<w:tblBorders/>"] {
        let (src, _) = table_doc(empty);
        let (mut doc, _) = ooxml::read(Cursor::new(&src)).expect("not read");
        let b = first_table(&mut doc).borders;
        assert!(b.top && b.bottom && b.inside_h && !b.left && !b.right && !b.inside_v, "{empty}: {b:?}");
        let xml = part(&save(&doc, &src), "word/document.xml").unwrap();
        // The table was not edited, so it is written as the file had it: no edge is named
        assert!(!xml.contains("<w:top") && !xml.contains("<w:bottom") && !xml.contains("<w:insideH"), "{xml}");
    }
    let (src, _) = table_doc(r#"<w:tblBorders><w:top w:val="nil"/><w:left w:val="single" w:sz="4"/></w:tblBorders>"#);
    let (mut doc, _) = ooxml::read(Cursor::new(&src)).expect("not read");
    let b = first_table(&mut doc).borders;
    assert!(!b.top && b.left && b.bottom && b.inside_h && !b.right && !b.inside_v, "{b:?}");
    // An edge the app changes is written, the others are still left to the style
    first_table(&mut doc).borders.bottom = false;
    let xml = part(&save(&doc, &src), "word/document.xml").unwrap();
    assert!(xml.contains(r#"<w:bottom w:val="nil"/>"#) && !xml.contains("<w:insideH"), "{xml}");
}

#[test]
fn the_borders_of_a_table_style_are_inherited_from_the_style_it_is_based_on() {
    let (_, styles) = table_doc("");
    let styles = styles.replace("</w:styles>", r#"<w:style w:type="table" w:styleId="T2"><w:name w:val="T2"/><w:basedOn w:val="T1"/><w:tblPr><w:tblBorders><w:top w:val="nil"/></w:tblBorders></w:tblPr></w:style></w:styles>"#);
    let document = format!(
        r#"<w:document xmlns:w="{W}"><w:body><w:tbl><w:tblPr><w:tblStyle w:val="T2"/></w:tblPr><w:tblGrid><w:gridCol w:w="5000"/></w:tblGrid><w:tr><w:tc><w:p><w:r><w:t>x</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:body></w:document>"#
    );
    let mut parts = base_parts(document, format!(r#"<Relationship Id="rId1" Type="{REL}/styles" Target="styles.xml"/>"#));
    parts.push(("word/styles.xml", styles));
    let (mut doc, _) = ooxml::read(Cursor::new(&package(&parts))).expect("not read");
    let b = first_table(&mut doc).borders;
    assert!(!b.top && b.bottom && b.inside_h, "{b:?}");
}

/// A shape on a later page is read back on its page: the number stands behind the last `p` of
/// the name `joshape9000p1`
#[test]
fn a_shape_keeps_its_page() {
    let mut doc = typeset::Document::default();
    // As the app saves: each shape is an anchor of a paragraph
    let mut para = typeset::Paragraph::default();
    for (i, page) in [0usize, 1, 12].into_iter().enumerate() {
        let shape = typeset::DocShape { page, x_mm: 30.0, y_mm: 40.0, w_mm: 20.0, h_mm: 10.0, look: Default::default(), z: 0, boxed: None };
        para.anchors.push(ooxml::shape_anchor_run(&shape, 9000 + i));
    }
    doc.blocks.push(typeset::Block::Para(para));
    let mut out = Vec::new();
    ooxml::write(&doc, Cursor::new(&mut out)).unwrap();
    let (back, _) = ooxml::read(Cursor::new(&out)).unwrap();
    let mut pages: Vec<usize> = back.shapes.iter().map(|s| s.page).collect();
    pages.sort();
    assert_eq!(pages, [0, 1, 12]);
}

#[test]
fn an_edited_border_of_a_table_that_took_the_style_s_is_written() {
    let (src, _) = table_doc("");
    let (mut doc, _) = ooxml::read(Cursor::new(&src)).expect("not read");
    first_table(&mut doc).borders.left = true;
    let xml = part(&save(&doc, &src), "word/document.xml").unwrap();
    assert!(xml.contains("<w:tblBorders>"), "{xml}");
    assert!(xml.contains(r#"<w:left w:val="single""#), "{xml}");
    // The edited table is read again with the edit as its own
    let (back, _) = ooxml::read(Cursor::new(&save(&doc, &src))).expect("not read");
    let mut back = back;
    assert!(first_table(&mut back).borders.left);
    assert!(!first_table(&mut back).style_borders_unset);
}

#[test]
fn a_table_made_by_the_app_is_written_with_its_borders() {
    let mut doc = typeset::Document::default();
    let cell = typeset::Cellbox::default();
    doc.blocks.push(typeset::Block::Table(typeset::Table { rows: vec![vec![cell]], ..Default::default() }));
    let mut out = Vec::new();
    ooxml::write(&doc, Cursor::new(&mut out)).unwrap();
    let xml = part(&out, "word/document.xml").unwrap();
    assert!(xml.contains("<w:tblBorders>"), "{xml}");
    assert!(xml.contains(r#"<w:top w:val="single""#), "{xml}");
}

/// Shapes grouped on a page are written as one group (`wpg:wgp`) and read back as shapes of one
/// group, each at its place, with its text (20.4.2.39)
#[test]
fn grouped_shapes_are_written_as_a_group_and_read_back_as_one() {
    let mk = |x: f32, text: Option<&str>, group: u32| typeset::DocShape {
        page: 0, x_mm: x, y_mm: 40.0, w_mm: 20.0, h_mm: 10.0,
        look: book::SheetShape { kind: "rect".into(), group, text: text.map(String::from), ..Default::default() },
        z: 0, boxed: None };
    let shapes = [mk(30.0, Some("one"), 3), mk(70.0, None, 3)];
    let mut para = typeset::Paragraph::default();
    para.anchors.push(ooxml::shape_group_anchor_run(&[&shapes[0], &shapes[1]], 9000));
    let mut doc = typeset::Document::default();
    doc.blocks.push(typeset::Block::Para(para));
    let mut out = Vec::new();
    ooxml::write(&doc, Cursor::new(&mut out)).unwrap();
    let xml = part(&out, "word/document.xml").unwrap();
    assert_eq!(xml.matches("<wpg:wgp>").count(), 1, "{xml}");
    assert_eq!(xml.matches("<wps:wsp>").count(), 2, "{xml}");
    let (back, _) = ooxml::read(Cursor::new(&out)).unwrap();
    assert_eq!(back.shapes.len(), 2, "{:?}", back.shapes);
    assert_eq!(back.shapes[0].look.group, back.shapes[1].look.group);
    assert_ne!(back.shapes[0].look.group, 0);
    assert!((back.shapes[0].x_mm - 30.0).abs() < 0.1 && (back.shapes[1].x_mm - 70.0).abs() < 0.1, "{:?}", back.shapes);
    assert_eq!(back.shapes[0].look.text.as_deref(), Some("one"));
}

/// The text of a shape is written as one paragraph for each line with its look (bold, size,
/// colour, alignment) and read back the same (17.3.2.1, 17.3.2.38, 17.3.1.13)
#[test]
fn the_text_of_a_shape_keeps_its_lines_and_look() {
    let mut look = book::SheetShape { kind: "rect".into(), text: Some("one\ntwo".into()), ..Default::default() };
    look.text_fmt.bold = true;
    look.text_fmt.size_pt = Some(14.0);
    look.text_fmt.color = Some("FF0000".into());
    look.text_fmt.align = book::HAlign::Center;
    let shape = typeset::DocShape { page: 0, x_mm: 30.0, y_mm: 40.0, w_mm: 40.0, h_mm: 20.0, look, z: 0, boxed: None };
    let mut para = typeset::Paragraph::default();
    para.anchors.push(ooxml::shape_anchor_run(&shape, 9000));
    let mut doc = typeset::Document::default();
    doc.blocks.push(typeset::Block::Para(para));
    let mut out = Vec::new();
    ooxml::write(&doc, Cursor::new(&mut out)).unwrap();
    let xml = part(&out, "word/document.xml").unwrap();
    assert_eq!(xml.matches("<w:p><w:pPr><w:jc w:val=\"center\"/></w:pPr><w:r>").count(), 2, "{xml}");
    let (back, _) = ooxml::read(Cursor::new(&out)).unwrap();
    let l = &back.shapes[0].look;
    assert_eq!(l.text.as_deref(), Some("one\ntwo"));
    assert!(l.text_fmt.bold && l.text_fmt.size_pt == Some(14.0) && l.text_fmt.color.as_deref() == Some("FF0000"));
    assert!(matches!(l.text_fmt.align, book::HAlign::Center));
}

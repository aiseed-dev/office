//! The pen of a border side (ECMA-376 17.18.2 ST_Border; CT_Border: style,
//! `w:sz`, `w:space`, `w:color`) is kept when a docx is saved
//! (2026-10-21, step 2 of docs/design/flet-client.ja.adoc):
//!
//! * the four sides and the diagonals of a cell (`w:tcBorders`, 17.4.66),
//!   with the width of the left and right edges and the styles other than
//!   single, double and triple,
//! * the sides of a paragraph (`w:pBdr`, 17.3.1.24), `none` sides included.

use std::io::{Cursor, Read, Write};

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

fn docx(body: &str, styles: &str) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let o: zip::write::FileOptions<'_, ()> = Default::default();
    let mut put = |n: &str, d: &str| {
        zip.start_file(n, o).unwrap();
        zip.write_all(d.as_bytes()).unwrap();
    };
    put("[Content_Types].xml", r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/></Types>"#);
    put("_rels/.rels", &format!(r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL}/officeDocument" Target="word/document.xml"/></Relationships>"#));
    put("word/_rels/document.xml.rels", &format!(r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL}/styles" Target="styles.xml"/></Relationships>"#));
    put("word/document.xml", &format!(r#"<w:document xmlns:w="{W}"><w:body>{body}</w:body></w:document>"#));
    put("word/styles.xml", &format!(r#"<w:styles xmlns:w="{W}">{styles}</w:styles>"#));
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

fn cell_doc(borders: &str) -> Vec<u8> {
    docx(&format!(
        r#"<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w="2000"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tcW w:w="2000" w:type="dxa"/><w:tcBorders>{borders}</w:tcBorders></w:tcPr><w:p><w:r><w:t>a</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:p/>"#),
        "")
}

fn first_cell(doc: &typeset::Document) -> &typeset::Cellbox {
    doc.blocks.iter().find_map(|b| match b {
        typeset::Block::Table(t) => Some(&t.rows[0][0]),
        _ => None,
    }).unwrap()
}

#[test]
fn the_pen_of_every_side_of_a_cell_comes_back_as_it_was() {
    let sides = concat!(
        r#"<w:top w:val="dashSmallGap" w:sz="8" w:space="0" w:color="FF0000"/>"#,
        r#"<w:left w:val="single" w:sz="24" w:space="0" w:color="auto"/>"#,
        r#"<w:bottom w:val="double" w:sz="4" w:space="0" w:color="00B050"/>"#,
        r#"<w:right w:val="dotted" w:sz="12" w:space="0" w:color="0000FF"/>"#,
        r#"<w:tl2br w:val="dashed" w:sz="6" w:space="0" w:color="auto"/>"#,
        r#"<w:tr2bl w:val="nil"/>"#,
    );
    let doc = read(&cell_doc(sides));
    let b = first_cell(&doc).borders;
    // What the layout uses
    assert_eq!((b.left_pt, b.left_lines, b.right_pt, b.right_lines), (3.0, 1, 1.5, 1));
    assert_eq!((b.bottom_pt, b.bottom_lines), (1.5, 2));
    assert!(b.diag_down && !b.diag_up);
    let xml = saved_xml(&doc);
    for want in [
        r#"<w:top w:val="dashSmallGap" w:sz="8" w:space="0" w:color="FF0000"/>"#,
        r#"<w:left w:val="single" w:sz="24" w:space="0" w:color="auto"/>"#,
        r#"<w:bottom w:val="double" w:sz="4" w:space="0" w:color="00B050"/>"#,
        r#"<w:right w:val="dotted" w:sz="12" w:space="0" w:color="0000FF"/>"#,
        r#"<w:tl2br w:val="dashed" w:sz="6" w:space="0" w:color="auto"/>"#,
        r#"<w:tr2bl w:val="nil"/>"#,
    ] {
        assert!(xml.contains(want), "{want} is missing: {xml}");
    }
    // And in the order of CT_TcBorders
    let at = |s: &str| xml.find(s).unwrap();
    assert!(at("<w:top") < at("<w:left") && at("<w:left") < at("<w:bottom") && at("<w:bottom") < at("<w:right")
        && at("<w:right") < at("<w:tl2br") && at("<w:tl2br") < at("<w:tr2bl"));
}

#[test]
fn a_side_that_was_changed_is_written_from_the_fields() {
    let doc = read(&cell_doc(r#"<w:left w:val="dotted" w:sz="12" w:space="0" w:color="0000FF"/>"#));
    let mut doc = doc;
    if let typeset::Block::Table(t) = &mut doc.blocks[0] {
        // Someone makes the left edge 2pt wide
        t.rows[0][0].borders.left_pt = 2.0;
    }
    let xml = saved_xml(&doc);
    assert!(xml.contains(r#"<w:left w:val="single" w:sz="16" w:color="0000FF"/>"#), "{xml}");
    assert!(!xml.contains("dotted"), "{xml}");
}

#[test]
fn a_cell_edge_is_drawn_with_the_width_and_the_colour_it_states() {
    let doc = read(&cell_doc(concat!(
        r#"<w:left w:val="single" w:sz="24" w:color="FF0000"/>"#,
        r#"<w:right w:val="double" w:sz="4" w:color="auto"/>"#)));
    let (fam, _) = typeset::font::for_document(None).unwrap();
    let data = typeset::font::load(fam).unwrap();
    let m = typeset::Metrics::new(&data).unwrap();
    let s = typeset::layout(&doc, &m, &typeset::Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0 });
    let is_vertical: Vec<_> = s.rules.iter().filter(|r| (r.at[0] - r.at[2]).abs() < 1e-4).collect();
    // The left edge: one 3pt red line; the right edge: two thin lines side by side
    assert!(is_vertical.iter().any(|r| (r.pt - 3.0).abs() < 1e-3 && r.rgb == Some([255, 0, 0])), "{is_vertical:?}");
    assert_eq!(is_vertical.iter().filter(|r| (r.pt - 0.5).abs() < 1e-3 && r.rgb.is_none()).count(), 2, "{is_vertical:?}");
    let xs: Vec<f32> = is_vertical.iter().filter(|r| (r.pt - 0.5).abs() < 1e-3).map(|r| r.at[0]).collect();
    assert!(xs.iter().any(|a| xs.iter().any(|b| (a - b).abs() > 0.1)), "side by side: {xs:?}");
}

#[test]
fn the_sides_of_a_paragraph_border_keep_their_pens_none_included() {
    let src = docx(
        r#"<w:p><w:pPr><w:pBdr><w:top w:val="single" w:sz="12" w:space="1" w:color="C00000"/><w:left w:val="none"/><w:bottom w:val="dashed" w:sz="8" w:space="4" w:color="auto"/></w:pBdr></w:pPr><w:r><w:t>a</w:t></w:r></w:p>"#,
        "");
    let doc = read(&src);
    let p = doc.paragraphs().next().unwrap();
    assert!(p.border.top && p.border.bottom && !p.border.left);
    let xml = saved_xml(&doc);
    assert!(xml.contains(concat!(
        r#"<w:pBdr><w:top w:val="single" w:sz="12" w:space="1" w:color="C00000"/>"#,
        r#"<w:left w:val="none"/>"#,
        r#"<w:bottom w:val="dashed" w:sz="8" w:space="4" w:color="auto"/></w:pBdr>"#)), "{xml}");
    // The edge is drawn with its own pen
    let (fam, _) = typeset::font::for_document(None).unwrap();
    let data = typeset::font::load(fam).unwrap();
    let m = typeset::Metrics::new(&data).unwrap();
    let s = typeset::layout(&doc, &m, &typeset::Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0 });
    assert!(s.rules.iter().any(|r| (r.pt - 1.5).abs() < 1e-3 && r.rgb == Some([192, 0, 0])), "{:?}", s.rules);
    // Changing the width of the border writes it from the fields
    let mut doc = doc;
    if let typeset::Block::Para(p) = &mut doc.blocks[0] {
        p.border.w_pt = 2.0;
    }
    let xml = saved_xml(&doc);
    assert!(!xml.contains("dashed"), "{xml}");
}

#[test]
fn a_paragraph_that_says_none_on_every_side_cancels_the_border_of_its_style() {
    let styles = r#"<w:style w:type="paragraph" w:styleId="H"><w:name w:val="H"/><w:pPr><w:pBdr><w:bottom w:val="single" w:sz="8" w:space="1" w:color="auto"/></w:pBdr></w:pPr></w:style>"#;
    let src = docx(concat!(
        r#"<w:p><w:pPr><w:pStyle w:val="H"/></w:pPr><w:r><w:t>border</w:t></w:r></w:p>"#,
        r#"<w:p><w:pPr><w:pStyle w:val="H"/><w:pBdr><w:bottom w:val="none"/></w:pBdr></w:pPr><w:r><w:t>none</w:t></w:r></w:p>"#,
    ), styles);
    let doc = read(&src);
    let d = typeset::theme::compose(&doc, &typeset::theme::default_theme());
    let b = |t: &str| d.paragraphs().find(|p| p.runs.iter().any(|r| r.text == t)).unwrap().border;
    assert!(b("border").bottom);
    assert!(!b("none").present(), "the style's border came back");
    // A `none` side is written, so it keeps cancelling
    let xml = saved_xml(&doc);
    assert!(xml.contains(r#"<w:pBdr><w:bottom w:val="none"/></w:pBdr>"#), "{xml}");
}

#[test]
fn the_theme_colour_beside_the_colour_of_a_border_is_kept() {
    let side = r#"<w:bottom w:val="single" w:sz="4" w:space="0" w:color="31937B" w:themeColor="accent4" w:themeShade="BF"/>"#;
    let doc = read(&cell_doc(side));
    let xml = saved_xml(&doc);
    assert!(
        xml.contains(r#"<w:bottom w:val="single" w:sz="4" w:space="0" w:color="31937B" w:themeColor="accent4" w:themeShade="BF"/>"#),
        "{xml}");
}

#[test]
fn no_wrap_is_three_valued_in_a_cell() {
    let src = docx(r#"<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w="2000"/><w:gridCol w:w="2000"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tcW w:w="2000" w:type="dxa"/><w:noWrap w:val="0"/></w:tcPr><w:p/></w:tc><w:tc><w:tcPr><w:tcW w:w="2000" w:type="dxa"/><w:noWrap/></w:tcPr><w:p/></w:tc></w:tr></w:tbl><w:p/>"#, "");
    let doc = read(&src);
    let t = doc.tables().next().unwrap();
    assert_eq!((t.rows[0][0].no_wrap, t.rows[0][1].no_wrap), (Some(false), Some(true)));
    let xml = saved_xml(&doc);
    assert!(xml.contains(r#"<w:noWrap w:val="0"/>"#) && xml.contains("<w:noWrap/>"), "{xml}");
}

/// The pen of an edge of `w:tblBorders` (17.4.38) comes back as it was (a dotted edge, a double
/// one, a theme colour), while the edge is as the pen says
#[test]
fn the_pen_of_every_edge_of_a_table_comes_back_as_it_was() {
    let edges = concat!(
        r#"<w:top w:val="dotted" w:sz="8" w:space="0" w:color="FF0000"/>"#,
        r#"<w:left w:val="double" w:sz="6" w:space="0" w:color="auto"/>"#,
        r#"<w:bottom w:val="single" w:sz="12" w:space="0" w:color="4472C4" w:themeColor="accent1"/>"#,
        r#"<w:right w:val="dashed" w:sz="4" w:space="0" w:color="auto"/>"#,
        r#"<w:insideH w:val="nil"/>"#,
        r#"<w:insideV w:val="dotDash" w:sz="4" w:space="0" w:color="00FF00"/>"#,
    );
    let src = docx(&format!(
        r#"<w:tbl><w:tblPr><w:tblBorders>{edges}</w:tblBorders></w:tblPr><w:tblGrid><w:gridCol w:w="2000"/></w:tblGrid><w:tr><w:tc><w:p><w:r><w:t>a</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:p/>"#), "");
    let doc = read(&src);
    let xml = saved_xml(&doc);
    for want in edges.split("/>").filter(|e| !e.is_empty()) {
        assert!(xml.contains(&format!("{want}/>")), "{want} not in {xml}");
    }
    // Changing one edge leaves the pens of the others
    let mut doc = doc;
    for b in doc.blocks.iter_mut() {
        if let typeset::Block::Table(t) = b {
            t.borders.set_edge(0, Some(typeset::BorderPen::plain(3.0, 0.0, None)));
        }
    }
    let xml = saved_xml(&doc);
    assert!(xml.contains(r#"<w:top w:val="single" w:sz="24" w:space="0" w:color="auto"/>"#), "{xml}");
    assert!(xml.contains(r#"<w:left w:val="double" w:sz="6" w:space="0" w:color="auto"/>"#), "{xml}");
    assert!(xml.contains(r#"<w:bottom w:val="single" w:sz="12" w:space="0" w:color="4472C4" w:themeColor="accent1"/>"#), "{xml}");
}

/// The columns (`w:cols`, 17.6.4, `w:col` 17.6.3, `w:sep`) and the line numbering (`w:lnNumType`,
/// 17.6.8) of the section of a file come back as the file has them, and with a section the
/// program makes itself (a document that has no section text) the setup writes them
#[test]
fn the_columns_and_the_line_numbers_of_a_section_are_read_and_written() {
    let cols = r#"<w:cols w:num="2" w:sep="1" w:equalWidth="0"><w:col w:w="2640" w:space="720"/><w:col w:w="6000"/></w:cols>"#;
    let ln = r#"<w:lnNumType w:countBy="5" w:start="2" w:distance="720" w:restart="newSection"/>"#;
    let src = docx(&format!(r#"<w:p><w:r><w:t>a</w:t></w:r></w:p><w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1134" w:right="1134" w:bottom="1134" w:left="1134" w:header="851" w:footer="992" w:gutter="0"/>{ln}{cols}</w:sectPr>"#), "");
    let mut doc = read(&src);
    let pg = doc.page.expect("the page");
    assert_eq!(pg.columns, 2);
    assert!(pg.col_spec.sep && pg.uneven_columns() && (pg.col_spec.widths_mm[1] - 105.83).abs() < 0.01);
    assert_eq!((pg.line_num.count_by, pg.line_num.start, pg.line_num.restart), (5, 2, 1));
    let xml = saved_xml(&doc);
    assert!(xml.contains(cols) && xml.contains(ln), "{xml}");
    // Without the text of the section the setup is written
    doc.sect_raw = None;
    let xml = saved_xml(&doc);
    assert!(xml.contains(cols), "{xml}");
    assert!(xml.contains(r#"<w:lnNumType w:countBy="5" w:start="2" w:distance="720" w:restart="newSection"/>"#), "{xml}");
}

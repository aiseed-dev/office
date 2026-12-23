//! What saving an edited docx must keep of the table properties
//! (2026-10-21, step 2 of docs/design/flet-client.ja.adoc):
//!
//! * `w:tblW` (ECMA-376 17.4.63) of every type, `w:tblCaption` (17.4.40),
//!   `w:tblDescription` (17.4.46) and `w:bidiVisual` (17.4.1),
//! * row properties `w:cantSplit` (17.4.6), `w:gridBefore` (17.4.15),
//!   `w:gridAfter` (17.4.14), `w:wBefore` (17.4.86) and `w:wAfter` (17.4.85),
//! * cell properties `w:textDirection` (17.4.72) and `w:hideMark` (17.4.21).

use std::io::{Cursor, Read, Write};

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

fn docx(body: &str) -> Vec<u8> {
    docx_sect(body, r#"<w:pgSz w:w="11906" w:h="16838"/>"#)
}

fn docx_sect(body: &str, sect: &str) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let o: zip::write::FileOptions<'_, ()> = Default::default();
    let parts = [
        ("[Content_Types].xml", r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/></Types>"#.to_string()),
        ("_rels/.rels", format!(r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL}/officeDocument" Target="word/document.xml"/></Relationships>"#)),
        ("word/document.xml", format!(r#"<w:document xmlns:w="{W}"><w:body>{body}<w:sectPr>{sect}</w:sectPr></w:body></w:document>"#)),
        ("word/_rels/document.xml.rels", r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"></Relationships>"#.to_string()),
    ];
    for (n, d) in parts {
        zip.start_file(n, o).unwrap();
        zip.write_all(d.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn read(src: &[u8]) -> typeset::Document {
    ooxml::read(Cursor::new(src)).expect("not read").0
}

fn save(doc: &typeset::Document, src: &[u8]) -> String {
    let mut out = Vec::new();
    ooxml::write_with(doc, Some(Cursor::new(src)), Cursor::new(&mut out)).expect("not written");
    let mut z = zip::ZipArchive::new(Cursor::new(out)).unwrap();
    let mut s = String::new();
    z.by_name("word/document.xml").unwrap().read_to_string(&mut s).unwrap();
    s
}

fn table(doc: &typeset::Document) -> &typeset::Table {
    doc.blocks.iter().find_map(|b| match b {
        typeset::Block::Table(t) => Some(t),
        _ => None,
    }).expect("no table")
}

fn cell(text: &str, pr: &str) -> String {
    format!(r#"<w:tc><w:tcPr><w:tcW w:w="2000" w:type="dxa"/>{pr}</w:tcPr><w:p><w:r><w:t>{text}</w:t></w:r></w:p></w:tc>"#)
}

fn tbl(tblpr: &str, rows: &str) -> String {
    format!(r#"<w:tbl><w:tblPr>{tblpr}</w:tblPr><w:tblGrid><w:gridCol w:w="2000"/><w:gridCol w:w="2000"/><w:gridCol w:w="2000"/></w:tblGrid>{rows}</w:tbl>"#)
}

/// Round trip: read the package, save it, read the result; returns the saved
/// XML and the table read back
fn round(body: &str) -> (String, typeset::Document) {
    let src = docx(body);
    let doc = read(&src);
    let xml = save(&doc, &src);
    let again = ooxml::read(Cursor::new({
        let mut out = Vec::new();
        ooxml::write_with(&doc, Some(Cursor::new(&src[..])), Cursor::new(&mut out)).unwrap();
        out
    })).unwrap().0;
    (xml, again)
}

/// [`round`] of a document whose first letters were edited
fn round_edited(body: &str) -> (String, typeset::Document) {
    let src = docx(body);
    let mut doc = read(&src);
    edit(&mut doc);
    let xml = save(&doc, &src);
    let again = ooxml::read(Cursor::new({
        let mut out = Vec::new();
        ooxml::write_with(&doc, Some(Cursor::new(&src[..])), Cursor::new(&mut out)).unwrap();
        out
    })).unwrap().0;
    (xml, again)
}

#[test]
fn tbl_w_of_every_type_is_written_back() {
    for (pr, want) in [
        (r#"<w:tblW w:w="0" w:type="auto"/>"#, r#"<w:tblW w:w="0" w:type="auto"/>"#),
        (r#"<w:tblW w:w="9072" w:type="dxa"/>"#, r#"<w:tblW w:w="9072" w:type="dxa"/>"#),
        (r#"<w:tblW w:w="5000" w:type="pct"/>"#, r#"<w:tblW w:w="5000" w:type="pct"/>"#),
        (r#"<w:tblW w:w="0" w:type="nil"/>"#, r#"<w:tblW w:w="0" w:type="nil"/>"#),
    ] {
        let (xml, again) = round(&tbl(pr, &format!("<w:tr>{}</w:tr>", cell("a", ""))));
        assert!(xml.contains(want), "{pr}: {xml}");
        // The same table is read back
        assert_eq!(table(&again).width_stated.map(|w| (w.type_name(), w.w)),
                   table(&read(&docx(&tbl(pr, &format!("<w:tr>{}</w:tr>", cell("a", "")))))).width_stated
                       .map(|w| (w.type_name(), w.w)));
    }
}

#[test]
fn tbl_w_comes_before_jc_and_after_bidi_visual() {
    let (xml, again) = round(&tbl(
        r#"<w:tblStyle w:val="X"/><w:bidiVisual/><w:tblW w:w="5000" w:type="pct"/><w:jc w:val="center"/><w:tblCaption w:val="Cap"/><w:tblDescription w:val="Desc"/>"#,
        &format!("<w:tr>{}</w:tr>", cell("a", ""))));
    let at = |s: &str| xml.find(s).unwrap_or_else(|| panic!("{s} missing: {xml}"));
    assert!(at("<w:tblStyle") < at("<w:bidiVisual/>"));
    assert!(at("<w:bidiVisual/>") < at("<w:tblW"));
    assert!(at("<w:tblW") < at("<w:jc "));
    assert!(at("<w:jc ") < at("<w:tblCaption"));
    assert!(at("<w:tblCaption") < at("<w:tblDescription"));
    assert!(xml.contains(r#"<w:tblCaption w:val="Cap"/>"#) && xml.contains(r#"<w:tblDescription w:val="Desc"/>"#));
    let t = table(&again);
    assert!(t.bidi_visual);
    assert_eq!((t.alt_title.as_deref(), t.alt_descr.as_deref()), (Some("Cap"), Some("Desc")));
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
fn bidi_visual_off_is_not_written() {
    let src = docx(&tbl(r#"<w:bidiVisual w:val="0"/>"#, &format!("<w:tr>{}</w:tr>", cell("a", ""))));
    let mut doc = read(&src);
    edit(&mut doc);
    let xml = save(&doc, &src);
    assert!(!xml.contains("bidiVisual"), "{xml}");
}

#[test]
fn cant_split_is_written_for_the_row_that_states_it() {
    let rows = format!("<w:tr><w:trPr><w:cantSplit/></w:trPr>{}</w:tr><w:tr>{}</w:tr>", cell("a", ""), cell("b", ""));
    let (xml, again) = round(&tbl("", &rows));
    assert_eq!(xml.matches("<w:cantSplit/>").count(), 1, "{xml}");
    assert_eq!(table(&again).row_keep, vec![true, false]);
}

#[test]
fn hide_mark_and_text_direction_of_a_cell_are_written_in_order() {
    let rows = format!("<w:tr>{}{}{}{}</w:tr>",
        cell("a", r#"<w:noWrap/><w:textDirection w:val="lrTb"/><w:hideMark/>"#),
        cell("b", r#"<w:textDirection w:val="tbRlV"/><w:tcFitText/><w:vAlign w:val="center"/><w:hideMark/>"#),
        cell("c", r#"<w:textDirection w:val="rl"/>"#),
        cell("d", ""));
    let (xml, again) = round_edited(&tbl("", &rows));
    let c = &table(&again).rows[0];
    assert_eq!(c[0].text_dir, Some(typeset::TextDir::LrTb));
    assert_eq!(c[1].text_dir, Some(typeset::TextDir::TbRlV));
    // Strict `rl` is Transitional `tbRl` (Part 4, 14.11.7); it is written in the Transitional name
    assert_eq!(c[2].text_dir, Some(typeset::TextDir::TbRl));
    assert_eq!(c[3].text_dir, None);
    assert!(c[0].hide_mark && c[1].hide_mark && !c[2].hide_mark && !c[3].hide_mark);
    // Vertical text is stacked top to bottom; a stated horizontal direction is not
    assert!(!c[0].paragraphs[0].tate && c[1].paragraphs[0].tate && c[2].paragraphs[0].tate);
    assert!(c[0].no_wrap == Some(true) && c[1].no_wrap.is_none());
    assert!(xml.contains(r#"<w:noWrap/><w:textDirection w:val="lrTb"/><w:hideMark/>"#), "{xml}");
    assert!(xml.contains(r#"<w:textDirection w:val="tbRlV"/><w:tcFitText/><w:vAlign w:val="center"/><w:hideMark/>"#), "{xml}");
    assert!(xml.contains(r#"<w:textDirection w:val="tbRl"/>"#), "{xml}");
    assert_eq!(xml.matches("<w:hideMark/>").count(), 2);
}

#[test]
fn grid_before_and_after_are_written_as_row_properties_not_as_cells() {
    let rows = format!(
        r#"<w:tr><w:trPr><w:gridBefore w:val="1"/><w:gridAfter w:val="1"/><w:wBefore w:w="985" w:type="dxa"/><w:wAfter w:w="16" w:type="pct"/></w:trPr>{}</w:tr><w:tr>{}{}{}</w:tr>"#,
        cell("m", ""), cell("a", ""), cell("b", ""), cell("c", ""));
    let (xml, again) = round(&tbl("", &rows));
    assert!(xml.contains(r#"<w:gridBefore w:val="1"/><w:gridAfter w:val="1"/><w:wBefore w:w="985" w:type="dxa"/><w:wAfter w:w="16" w:type="pct"/>"#), "{xml}");
    // One cell in the first row, not three
    let first_row = &xml[xml.find("<w:tr>").unwrap()..xml.find("</w:tr>").unwrap()];
    assert_eq!(first_row.matches("<w:tc>").count(), 1, "{first_row}");
    // The model still has the pads, as before: three grid columns in the row
    let t = table(&again);
    assert_eq!(t.rows[0].len(), 3);
    assert_eq!(t.rows[0][0].row_pad.map(|p| p.after), Some(false));
    assert_eq!(t.rows[0][2].row_pad.map(|p| p.after), Some(true));
    assert_eq!(t.rows[0][0].row_pad.and_then(|p| p.w).map(|w| (w.type_name(), w.w)), Some(("dxa", 985)));
    assert_eq!(t.rows[0][2].row_pad.and_then(|p| p.w).map(|w| (w.type_name(), w.w)), Some(("pct", 16)));
}

#[test]
fn a_pad_cell_that_got_text_is_written_as_a_cell() {
    let rows = format!(r#"<w:tr><w:trPr><w:gridAfter w:val="1"/></w:trPr>{}{}</w:tr>"#, cell("a", ""), cell("b", ""));
    let src = docx(&tbl("", &rows));
    let mut doc = read(&src);
    if let typeset::Block::Table(t) = &mut doc.blocks[0] {
        let pad = t.rows[0].last_mut().unwrap();
        assert!(pad.row_pad.is_some());
        pad.paragraphs.push(typeset::Paragraph {
            runs: vec![typeset::Run { text: "typed".into(), size_pt: None, font: None, fmt: Default::default() }],
            ..Default::default()
        });
    }
    let xml = save(&doc, &src);
    assert!(xml.contains("typed"), "{xml}");
    assert!(!xml.contains("<w:gridAfter"), "{xml}");
}

#[test]
fn a_section_keeps_the_text_direction_it_states() {
    // 17.6.20: `lrTb` is the default, and it is still written back as stated
    let src = docx_sect("<w:p><w:r><w:t>a</w:t></w:r></w:p>",
        r#"<w:pgSz w:w="11906" w:h="16838"/><w:textDirection w:val="lrTb"/>"#);
    let doc = read(&src);
    assert!(!doc.vertical);
    assert!(save(&doc, &src).contains(r#"<w:textDirection w:val="lrTb"/>"#));
    // A vertical section stays vertical
    let src = docx_sect("<w:p><w:r><w:t>a</w:t></w:r></w:p>",
        r#"<w:pgSz w:w="11906" w:h="16838"/><w:textDirection w:val="tbRl"/>"#);
    let doc = read(&src);
    assert!(doc.vertical);
    assert!(save(&doc, &src).contains(r#"<w:textDirection w:val="tbRl"/>"#));
}

/// `w:tblInd` (17.4.51) round trip in both ways Word measures it: the reader takes the cell margin off
/// before Word 2013 (`compatibilityMode` under 15) and nothing from 15 on, and saving puts back the same
fn with_settings(body: &str, compat: Option<u32>) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let o: zip::write::FileOptions<'_, ()> = Default::default();
    let settings = match compat {
        Some(v) => format!(r#"<w:settings xmlns:w="{W}"><w:compat><w:compatSetting w:name="compatibilityMode" w:uri="http://schemas.microsoft.com/office/word" w:val="{v}"/></w:compat></w:settings>"#),
        None => format!(r#"<w:settings xmlns:w="{W}"/>"#),
    };
    let parts = [
        ("[Content_Types].xml", r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/></Types>"#.to_string()),
        ("_rels/.rels", format!(r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL}/officeDocument" Target="word/document.xml"/></Relationships>"#)),
        ("word/document.xml", format!(r#"<w:document xmlns:w="{W}"><w:body>{body}<w:sectPr><w:pgSz w:w="11906" w:h="16838"/></w:sectPr></w:body></w:document>"#)),
        ("word/settings.xml", settings),
        ("word/_rels/document.xml.rels", format!(r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL}/settings" Target="settings.xml"/></Relationships>"#)),
    ];
    for (n, d) in parts {
        zip.start_file(n, o).unwrap();
        zip.write_all(d.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

#[test]
fn the_table_indent_comes_back_as_it_was_in_both_measures() {
    for (compat, tbl_ind) in [(Some(15), -180), (Some(12), 108), (None, 108), (Some(15), 0)] {
        let pr = format!(r#"<w:tblInd w:w="{tbl_ind}" w:type="dxa"/>"#);
        let src = with_settings(&tbl(&pr, &format!("<w:tr>{}</w:tr>", cell("a", ""))), compat);
        let doc = read(&src);
        let xml = save(&doc, &src);
        // A 0 the file states is written too: it puts away the indent of the table's style
        assert!(xml.contains(&format!(r#"<w:tblInd w:w="{tbl_ind}" w:type="dxa"/>"#)), "{compat:?} {tbl_ind}: {xml}");
        // The same again after another read and save
        let again = {
            let mut out = Vec::new();
            ooxml::write_with(&doc, Some(Cursor::new(&src[..])), Cursor::new(&mut out)).unwrap();
            out
        };
        let xml2 = save(&read(&again), &src);
        assert_eq!(xml.contains("tblInd"), xml2.contains("tblInd"));
        assert!(xml2.contains(&format!(r#"<w:tblInd w:w="{tbl_ind}" w:type="dxa"/>"#)), "{compat:?}: {xml2}");
    }
}

/// A table that states no `w:tblInd` is saved without one, in both ways Word measures it
#[test]
fn a_table_without_an_indent_is_saved_without_one() {
    for compat in [Some(15), Some(12), None] {
        let src = with_settings(&tbl("", &format!("<w:tr>{}</w:tr>", cell("a", ""))), compat);
        let xml = save(&read(&src), &src);
        assert!(!xml.contains("<w:tblInd"), "{compat:?} {xml}");
    }
}

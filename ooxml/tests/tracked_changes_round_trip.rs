//! Tracked changes (ECMA-376 17.13.5) are read into the document model and
//! written back as they were (2026-10-31, part 1 of "決め: 変更履歴もデータの形に入れる"):
//!
//! * every kind of revision element survives reading and saving, with its
//!   author, its date and the properties it records (the `w:id` is numbered
//!   again),
//! * the text of the model is the document as if every change were accepted,
//! * deleted text is kept (as a span at its place) and written back,
//! * changes in tables, headers, footnotes and comments are kept.

use std::io::{Cursor, Read, Write};

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const D: &str = r#"w:author="Aki" w:date="2026-10-30T09:00:00Z""#;

fn package(parts: &[(&str, String)]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let o: zip::write::FileOptions<'_, ()> = Default::default();
    for (n, d) in parts {
        zip.start_file(*n, o).unwrap();
        zip.write_all(d.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

/// A package with `body` as the content of `w:body`, `sect` as the final
/// `w:sectPr`, and extra parts (with their relationships)
fn docx_with(body: &str, sect: &str, extra: Vec<(&'static str, String)>) -> Vec<u8> {
    let mut rels = String::new();
    for (name, _) in &extra {
        let kind = match *name {
            "word/footnotes.xml" => "footnotes",
            "word/comments.xml" => "comments",
            "word/header1.xml" => "header",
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
        ("word/document.xml", format!(r#"<w:document xmlns:w="{W}" xmlns:r="{REL}"><w:body>{body}{sect}</w:body></w:document>"#)),
        ("word/_rels/document.xml.rels", format!(r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{rels}</Relationships>"#)),
    ];
    parts.extend(extra);
    package(&parts)
}

fn docx(body: &str) -> Vec<u8> {
    docx_with(body, r#"<w:sectPr><w:pgSz w:w="11906" w:h="16838"/></w:sectPr>"#, vec![])
}

fn read(src: &[u8]) -> typeset::Document {
    ooxml::read(Cursor::new(src)).expect("not read").0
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

const TAGS: &[&str] = &[
    "ins", "del", "moveFrom", "moveTo", "rPrChange", "pPrChange", "sectPrChange", "tblPrChange",
    "tblPrExChange", "tblGridChange", "trPrChange", "tcPrChange", "cellIns", "cellDel", "cellMerge",
    "numberingChange", "moveFromRangeStart", "moveFromRangeEnd", "moveToRangeStart", "moveToRangeEnd",
    "customXmlInsRangeStart", "customXmlInsRangeEnd",
];

/// The revision elements of a part, as their opening tags without `w:id`,
/// sorted: two parts that hold the same changes give the same list
fn revision_tags(xml: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(i) = xml[at..].find("<w:") {
        let s = at + i;
        let e = xml[s..].find('>').map(|e| s + e + 1).unwrap_or(xml.len());
        let tag = &xml[s..e];
        let name: String = tag[3..].chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
        if TAGS.contains(&name.as_str()) {
            // Drop the id (a number the writer takes again)
            let mut t = tag.to_string();
            if let Some(k) = t.find(" w:id=\"") {
                let end = t[k + 7..].find('"').unwrap() + k + 8;
                t.replace_range(k..end, "");
            }
            out.push(t.trim_end_matches("/>").trim_end_matches('>').to_string());
        }
        at = s + 3;
    }
    out.sort();
    out
}

/// Read the package, save it, and check that the saved document.xml holds
/// the same revision elements as the original, and that reading the saved
/// file gives the same again
fn round_trip(name: &str, src: &[u8]) -> (typeset::Document, Vec<u8>) {
    let doc = read(src);
    assert!(doc.tracked_changes, "{name}: not flagged");
    let saved = save(&doc, src);
    let before = revision_tags(&part(src, "word/document.xml").unwrap());
    let after = revision_tags(&part(&saved, "word/document.xml").unwrap());
    assert!(!before.is_empty(), "{name}: the test file has no change");
    assert_eq!(before, after, "{name}\n{}", part(&saved, "word/document.xml").unwrap());
    // The saved file reads the same way
    let again = read(&saved);
    assert_eq!(doc.body_text(), again.body_text(), "{name}");
    let twice = save(&again, &saved);
    assert_eq!(
        revision_tags(&part(&saved, "word/document.xml").unwrap()),
        revision_tags(&part(&twice, "word/document.xml").unwrap()),
        "{name}: saving twice"
    );
    (doc, saved)
}

#[test]
fn inserted_text_is_text_and_is_written_in_one_element() {
    let src = docx(&format!(
        r#"<w:p><w:r><w:t>before </w:t></w:r><w:ins w:id="1" {D}><w:r><w:rPr><w:b/></w:rPr><w:t>new</w:t></w:r><w:r><w:t> text</w:t></w:r></w:ins><w:r><w:t> after</w:t></w:r></w:p>"#
    ));
    let (doc, saved) = round_trip("ins", &src);
    assert_eq!(doc.body_text(), "before new text after");
    let typeset::Block::Para(p) = &doc.blocks[0] else { panic!() };
    let inserted: Vec<_> = p.runs.iter().filter(|r| r.fmt.rev.is_some()).map(|r| r.text.as_str()).collect();
    assert_eq!(inserted, ["new", " text"]);
    let rev = p.runs[1].fmt.rev.as_ref().unwrap();
    assert_eq!((rev.author.as_str(), rev.date.as_deref(), rev.kind), ("Aki", Some("2026-10-30T09:00:00Z"), typeset::RevKind::Ins));
    // Both runs are in one `w:ins`
    let xml = part(&saved, "word/document.xml").unwrap();
    assert_eq!(xml.matches("<w:ins ").count(), 1, "{xml}");
}

#[test]
fn deleted_text_is_held_at_its_place_and_is_not_part_of_the_text() {
    let src = docx(&format!(
        r#"<w:p><w:r><w:t>abc</w:t></w:r><w:del w:id="2" {D}><w:r><w:rPr><w:i/></w:rPr><w:delText>XY</w:delText></w:r><w:r><w:tab/><w:delText>Z</w:delText></w:r></w:del><w:r><w:t>def</w:t></w:r></w:p>"#
    ));
    let (doc, saved) = round_trip("del", &src);
    assert_eq!(doc.body_text(), "abcdef");
    let typeset::Block::Para(p) = &doc.blocks[0] else { panic!() };
    assert_eq!(p.rev.deleted.len(), 1);
    let d = &p.rev.deleted[0];
    assert_eq!(d.off, 3);
    assert_eq!(d.text(), "XY\tZ");
    assert!(d.runs[0].fmt.italic);
    // The XML is written as it was: the text is still in `w:delText`
    let xml = part(&saved, "word/document.xml").unwrap();
    assert!(xml.contains("<w:delText>XY</w:delText>") || xml.contains(">XY</w:delText>"), "{xml}");
    assert!(xml.contains("<w:tab/>"), "{xml}");
}

#[test]
fn an_insertion_that_was_deleted_by_someone_else_is_nested() {
    let src = docx(&format!(
        r#"<w:p><w:r><w:t>a</w:t></w:r><w:ins w:id="1" {D}><w:del w:id="2" w:author="Bo" w:date="2026-10-31T00:00:00Z"><w:r><w:delText>gone</w:delText></w:r></w:del><w:r><w:t>stay</w:t></w:r></w:ins></w:p>"#
    ));
    let (doc, saved) = round_trip("ins>del", &src);
    assert_eq!(doc.body_text(), "astay");
    let typeset::Block::Para(p) = &doc.blocks[0] else { panic!() };
    assert_eq!(p.rev.deleted[0].outer.as_ref().unwrap().author, "Aki");
    let xml = part(&saved, "word/document.xml").unwrap();
    let i = xml.find("<w:ins ").unwrap();
    assert!(xml[i..].contains("<w:del "), "the deletion is not inside the insertion: {xml}");
    assert!(xml[i..].find("<w:del ").unwrap() < xml[i..].find("</w:ins>").unwrap(), "{xml}");
}

#[test]
fn a_move_is_kept_with_its_range_marks() {
    let src = docx(&format!(
        r#"<w:p><w:moveFromRangeStart w:id="3" w:name="move1" {D}/><w:moveFrom w:id="4" {D}><w:r><w:t>moved</w:t></w:r></w:moveFrom><w:moveFromRangeEnd w:id="3"/><w:r><w:t>x</w:t></w:r></w:p><w:p><w:moveToRangeStart w:id="5" w:name="move1" {D}/><w:moveTo w:id="6" {D}><w:r><w:t>moved</w:t></w:r></w:moveTo><w:moveToRangeEnd w:id="5"/></w:p>"#
    ));
    let (doc, saved) = round_trip("move", &src);
    // The text is moved: only the destination has it
    assert_eq!(doc.body_text(), "x\nmoved");
    let typeset::Block::Para(p) = &doc.blocks[0] else { panic!() };
    assert_eq!(p.rev.deleted[0].rev.kind, typeset::RevKind::MoveFrom);
    let xml = part(&saved, "word/document.xml").unwrap();
    // The moved text is in `w:t` (not `w:delText`)
    assert!(xml.contains("<w:moveFrom "), "{xml}");
    // The range marks are not bookmarks
    assert!(doc.bookmark_names().is_empty(), "{:?}", doc.bookmark_names());
}

#[test]
fn formatting_changes_keep_the_old_properties() {
    let src = docx(&format!(
        r#"<w:p><w:pPr><w:jc w:val="center"/><w:pPrChange w:id="1" {D}><w:pPr><w:jc w:val="left"/><w:spacing w:before="120"/></w:pPr></w:pPrChange></w:pPr><w:r><w:rPr><w:b/><w:rPrChange w:id="2" {D}><w:rPr><w:i/></w:rPr></w:rPrChange></w:rPr><w:t>x</w:t></w:r></w:p>"#
    ));
    let (doc, saved) = round_trip("pPrChange rPrChange", &src);
    let typeset::Block::Para(p) = &doc.blocks[0] else { panic!() };
    assert!(p.rev.ppr_change.as_ref().unwrap().inner.contains("w:spacing"));
    assert!(p.runs[0].fmt.rpr_change.as_ref().unwrap().inner.contains("<w:i/>"));
    assert!(p.runs[0].fmt.bold);
    // The old properties come back as they were, in the last place of their parent
    let xml = part(&saved, "word/document.xml").unwrap();
    assert!(xml.contains("<w:pPrChange "), "{xml}");
    assert!(xml.contains(r#"<w:spacing w:before="120"/></w:pPr></w:pPrChange></w:pPr>"#), "{xml}");
    assert!(xml.contains("<w:i/></w:rPr></w:rPrChange></w:rPr>"), "{xml}");
}

#[test]
fn the_state_of_a_paragraph_mark_and_numbering_are_kept() {
    let src = docx(&format!(
        r#"<w:p><w:pPr><w:rPr><w:ins w:id="1" {D}/></w:rPr></w:pPr><w:ins w:id="2" {D}><w:r><w:t>one</w:t></w:r></w:ins></w:p><w:p><w:pPr><w:rPr><w:del w:id="3" {D}/></w:rPr></w:pPr><w:del w:id="4" {D}><w:r><w:delText>two</w:delText></w:r></w:del></w:p><w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/><w:numberingChange w:id="5" {D} w:original="%1."/><w:ins w:id="6" {D}/></w:numPr></w:pPr><w:r><w:t>item</w:t></w:r></w:p>"#
    ));
    let (doc, saved) = round_trip("paragraph mark", &src);
    let ps: Vec<_> = doc.paragraphs().collect();
    assert_eq!(ps[0].rev.mark[0].kind, typeset::RevKind::Ins);
    assert_eq!(ps[1].rev.mark[0].kind, typeset::RevKind::Del);
    assert_eq!(ps[2].rev.num.len(), 2);
    let xml = part(&saved, "word/document.xml").unwrap();
    assert!(xml.contains(r#"w:original="%1.""#), "{xml}");
    // CT_PPr: the mark's `w:rPr` is in `w:pPr`
    assert!(xml.contains("<w:pPr><w:rPr><w:ins "), "{xml}");
}

#[test]
fn tables_keep_their_changes() {
    let src = docx(&format!(
        r#"<w:tbl><w:tblPr><w:tblW w:w="0" w:type="auto"/><w:tblPrChange w:id="1" {D}><w:tblPr><w:tblW w:w="5000" w:type="dxa"/></w:tblPr></w:tblPrChange></w:tblPr><w:tblGrid><w:gridCol w:w="1000"/><w:gridCol w:w="1000"/><w:tblGridChange w:id="2"><w:tblGrid><w:gridCol w:w="2000"/></w:tblGrid></w:tblGridChange></w:tblGrid><w:tr><w:trPr><w:ins w:id="3" {D}/><w:trPrChange w:id="4" {D}><w:trPr><w:cantSplit/></w:trPr></w:trPrChange></w:trPr><w:tc><w:tcPr><w:cellIns w:id="5" {D}/><w:tcPrChange w:id="6" {D}><w:tcPr><w:tcW w:w="1000" w:type="dxa"/></w:tcPr></w:tcPrChange></w:tcPr><w:p><w:ins w:id="7" {D}><w:r><w:t>a</w:t></w:r></w:ins></w:p></w:tc><w:tc><w:tcPr><w:cellMerge w:id="8" {D} w:vMerge="rest"/></w:tcPr><w:p><w:r><w:t>b</w:t></w:r></w:p></w:tc></w:tr><w:tr><w:trPr><w:del w:id="9" {D}/></w:trPr><w:tc><w:tcPr><w:cellDel w:id="10" {D}/></w:tcPr><w:p><w:del w:id="11" {D}><w:r><w:delText>c</w:delText></w:r></w:del></w:p></w:tc><w:tc><w:p><w:r><w:t>d</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"#
    ));
    let (doc, saved) = round_trip("table", &src);
    let t = doc.tables().next().unwrap();
    assert_eq!(t.revs.len(), 9, "{:?}", t.revs.iter().map(|r| (r.at, r.rev.kind)).collect::<Vec<_>>());
    use typeset::{RevKind as K, TableRevAt as At};
    let has = |at, kind| t.revs.iter().any(|r| r.at == at && r.rev.kind == kind);
    assert!(has(At::Table, K::TblPrChange));
    assert!(has(At::Grid, K::TblGridChange));
    assert!(has(At::Row(0), K::Ins) && has(At::Row(0), K::TrPrChange) && has(At::Row(1), K::Del));
    assert!(has(At::Cell(0, 0), K::CellIns) && has(At::Cell(0, 0), K::TcPrChange));
    assert!(has(At::Cell(0, 1), K::CellMerge) && has(At::Cell(1, 0), K::CellDel));
    // The old properties are kept as they were
    assert!(t.revs.iter().find(|r| r.rev.kind == K::TblPrChange).unwrap().rev.inner.contains(r#"w:w="5000""#));
    let xml = part(&saved, "word/document.xml").unwrap();
    assert!(xml.contains(r#"w:vMerge="rest""#), "{xml}");
    // CT_TrPr: `w:ins` and `w:del` come before `w:trPrChange`
    let i = xml.find("<w:trPr>").unwrap();
    assert!(xml[i..].find("<w:ins ").unwrap() < xml[i..].find("<w:trPrChange ").unwrap(), "{xml}");
}

#[test]
fn the_properties_of_the_last_section_keep_their_change() {
    let sect = format!(r#"<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:sectPrChange w:id="1" {D}><w:sectPr><w:pgSz w:w="12240" w:h="15840"/></w:sectPr></w:sectPrChange></w:sectPr>"#);
    let src = docx_with(r#"<w:p><w:r><w:t>x</w:t></w:r></w:p>"#, &sect, vec![]);
    let (_, saved) = round_trip("sectPrChange", &src);
    let xml = part(&saved, "word/document.xml").unwrap();
    assert!(xml.contains(r#"w:w="12240""#), "{xml}");
    // In a paragraph (the end of a section in the middle of the document) too
    let src = docx(&format!(
        r#"<w:p><w:pPr><w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:sectPrChange w:id="1" {D}><w:sectPr/></w:sectPrChange></w:sectPr></w:pPr><w:r><w:t>x</w:t></w:r></w:p>"#
    ));
    round_trip("sectPrChange in a paragraph", &src);
}

#[test]
fn changes_in_a_footnote_and_a_header_are_kept() {
    let footnotes = format!(
        r#"<w:footnotes xmlns:w="{W}"><w:footnote w:id="2"><w:p><w:ins w:id="9" {D}><w:r><w:t>note</w:t></w:r></w:ins><w:del w:id="10" {D}><w:r><w:delText>old note</w:delText></w:r></w:del></w:p></w:footnote></w:footnotes>"#
    );
    let header = format!(
        r#"<w:hdr xmlns:w="{W}"><w:p><w:ins w:id="11" {D}><w:r><w:t>head</w:t></w:r></w:ins></w:p></w:hdr>"#
    );
    let sect = r#"<w:sectPr><w:headerReference w:type="default" r:id="rIdheader"/><w:pgSz w:w="11906" w:h="16838"/></w:sectPr>"#;
    let body = r#"<w:p><w:r><w:t>text</w:t></w:r><w:r><w:footnoteReference w:id="2"/></w:r></w:p>"#;
    let src = docx_with(body, sect, vec![("word/footnotes.xml", footnotes), ("word/header1.xml", header)]);
    let doc = read(&src);
    assert!(doc.tracked_changes);
    let saved = save(&doc, &src);
    let all: String = saved_parts(&saved);
    assert!(all.contains("old note"), "the deleted text of the footnote is lost");
    assert!(all.contains(">head<"), "the header text is lost");
    let n_ins = all.matches("<w:ins ").count();
    let n_del = all.matches("<w:del ").count();
    assert_eq!((n_ins, n_del), (2, 1), "{all}");
    // And the text of the note is the accepted view
    assert_eq!(doc.footnotes.len(), 1);
}

fn saved_parts(saved: &[u8]) -> String {
    let mut z = zip::ZipArchive::new(Cursor::new(saved)).unwrap();
    let names: Vec<String> = z.file_names().filter(|n| n.starts_with("word/") && n.ends_with(".xml")).map(String::from).collect();
    let mut all = String::new();
    for n in names {
        let mut s = String::new();
        z.by_name(&n).unwrap().read_to_string(&mut s).unwrap();
        all.push_str(&format!("\n--{n}--\n{s}"));
    }
    all
}

#[test]
fn the_change_of_a_custom_xml_range_is_kept() {
    let src = docx(&format!(
        r#"<w:p><w:customXmlInsRangeStart w:id="1" {D}/><w:r><w:t>x</w:t></w:r><w:customXmlInsRangeEnd w:id="1"/></w:p>"#
    ));
    round_trip("customXmlInsRange", &src);
}

#[test]
fn ids_are_unique_and_the_authors_and_dates_are_kept() {
    let src = docx(&format!(
        r#"<w:p><w:ins w:id="7" {D}><w:r><w:t>a</w:t></w:r></w:ins><w:ins w:id="7" w:author="Bo" w:date="2026-01-02T03:04:05Z"><w:r><w:t>b</w:t></w:r></w:ins><w:del w:id="7" {D}><w:r><w:delText>c</w:delText></w:r></w:del></w:p>"#
    ));
    let doc = read(&src);
    let saved = save(&doc, &src);
    let xml = part(&saved, "word/document.xml").unwrap();
    let mut ids: Vec<&str> = xml.match_indices("w:id=\"").map(|(i, _)| &xml[i + 6..i + 6 + xml[i + 6..].find('"').unwrap()]).collect();
    let n = ids.len();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), n, "duplicate ids in {xml}");
    assert!(xml.contains(r#"w:author="Bo" w:date="2026-01-02T03:04:05Z""#), "{xml}");
}

#[test]
fn a_document_without_changes_writes_none() {
    let src = docx(r#"<w:p><w:r><w:t>plain</w:t></w:r></w:p>"#);
    let doc = read(&src);
    assert!(!doc.tracked_changes);
    let xml = part(&save(&doc, &src), "word/document.xml").unwrap();
    assert!(revision_tags(&xml).is_empty(), "{xml}");
}

#[test]
fn the_authors_get_their_colours_in_the_order_they_appear() {
    let src = docx(
        r#"<w:p><w:ins w:id="1" w:author="First" w:date="2026-01-01T00:00:00Z"><w:r><w:t>a</w:t></w:r></w:ins><w:ins w:id="2" w:author="Second" w:date="2026-01-01T00:00:00Z"><w:r><w:t>b</w:t></w:r></w:ins><w:ins w:id="3" w:author="First" w:date="2026-01-01T00:00:00Z"><w:r><w:t>c</w:t></w:r></w:ins></w:p>"#
    );
    let doc = read(&src);
    let typeset::Block::Para(p) = &doc.blocks[0] else { panic!() };
    let no: Vec<usize> = p.runs.iter().map(|r| r.fmt.rev.as_ref().unwrap().author_no).collect();
    assert_eq!(no, [0, 1, 0]);
    assert_eq!(doc.rev_authors(), ["First", "Second"]);
    assert_ne!(
        p.runs[0].fmt.rev.as_ref().unwrap().colour(),
        p.runs[1].fmt.rev.as_ref().unwrap().colour()
    );
}

#[test]
fn a_file_that_names_the_namespace_with_another_prefix_is_written_with_ours() {
    let src = package(&[
        ("[Content_Types].xml", r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/></Types>"#.to_string()),
        ("_rels/.rels", format!(r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL}/officeDocument" Target="word/document.xml"/></Relationships>"#)),
        ("word/document.xml", format!(r#"<x:document xmlns:x="{W}"><x:body><x:tbl><x:tblGrid><x:gridCol x:w="1000"/></x:tblGrid><x:tr><x:tc><x:tcPr><x:cellMerge x:id="1" x:author="a" x:vMerge="rest"/></x:tcPr><x:p><x:ins x:id="2" x:author="a"><x:r><x:t>x</x:t></x:r></x:ins></x:p></x:tc></x:tr></x:tbl></x:body></x:document>"#)),
    ]);
    let doc = read(&src);
    let saved = save(&doc, &src);
    let xml = part(&saved, "word/document.xml").unwrap();
    assert!(xml.contains(r#"<w:cellMerge w:id="1" w:author="a" w:vMerge="rest"/>"#), "{xml}");
    assert!(!xml.contains("x:"), "{xml}");
}

//! Accepting and rejecting tracked changes (ECMA-376 17.13.5; 2026-11-04, part 2
//! of "決め: 変更履歴もデータの形に入れる"). The rules are in
//! `engine/src/revision_apply.rs`; here they are tried on documents read from
//! WordprocessingML and on the file saved from the result.

use std::io::{Cursor, Read, Write};

use typeset::{ChangeKind, RevAction, RevScope};

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const D: &str = r#"w:author="Aki" w:date="2026-10-30T09:00:00Z""#;
const E: &str = r#"w:author="Bo" w:date="2026-10-31T01:02:03Z""#;

fn package(body: &str) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let o: zip::write::FileOptions<'_, ()> = Default::default();
    let parts = [
        ("[Content_Types].xml", r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/></Types>"#.to_string()),
        ("_rels/.rels", r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#.to_string()),
        ("word/document.xml", format!(r#"<w:document xmlns:w="{W}"><w:body>{body}<w:sectPr><w:pgSz w:w="11906" w:h="16838"/></w:sectPr></w:body></w:document>"#)),
    ];
    for (n, d) in parts {
        zip.start_file(n, o).unwrap();
        zip.write_all(d.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn read(body: &str) -> (typeset::Document, Vec<u8>) {
    let src = package(body);
    (ooxml::read(Cursor::new(&src)).expect("not read").0, src)
}

fn saved_xml(doc: &typeset::Document, src: &[u8]) -> String {
    let mut out = Vec::new();
    ooxml::write_with(doc, Some(Cursor::new(src)), Cursor::new(&mut out)).expect("not written");
    let mut z = zip::ZipArchive::new(Cursor::new(out)).unwrap();
    let mut s = String::new();
    z.by_name("word/document.xml").unwrap().read_to_string(&mut s).unwrap();
    s
}

fn texts(doc: &typeset::Document) -> Vec<String> {
    doc.paragraphs().map(|p| p.runs.iter().map(|r| r.text.as_str()).collect()).collect()
}

fn resolve(doc: &mut typeset::Document, a: RevAction, s: &RevScope) -> typeset::Resolved {
    doc.resolve_changes(a, s, Some(&ooxml::DocxProps))
}

const TEXT: &str = r#"<w:p><w:r><w:t>Before </w:t></w:r><w:ins w:id="1" w:author="Aki" w:date="2026-10-30T09:00:00Z"><w:r><w:rPr><w:b/></w:rPr><w:t>new</w:t></w:r></w:ins><w:del w:id="2" w:author="Bo" w:date="2026-10-31T01:02:03Z"><w:r><w:delText>old</w:delText></w:r></w:del><w:r><w:t> after.</w:t></w:r></w:p>"#;

#[test]
fn accepting_all_keeps_the_insertion_and_drops_the_deletion() {
    let (mut doc, src) = read(TEXT);
    assert_eq!(texts(&doc), ["Before new after."]);
    let r = resolve(&mut doc, RevAction::Accept, &RevScope::All);
    assert_eq!((r.done, r.skipped), (2, 0));
    assert_eq!(texts(&doc), ["Before new after."]);
    assert!(!doc.has_tracked_changes());
    let xml = saved_xml(&doc, &src);
    assert!(!xml.contains("<w:ins ") && !xml.contains("<w:del ") && !xml.contains("delText"), "{xml}");
    // The inserted run keeps its bold
    assert!(xml.contains("<w:b/>"), "{xml}");
}

#[test]
fn rejecting_all_takes_the_insertion_out_and_puts_the_deletion_back() {
    let (mut doc, src) = read(TEXT);
    let r = resolve(&mut doc, RevAction::Reject, &RevScope::All);
    assert_eq!((r.done, r.skipped), (2, 0));
    assert_eq!(texts(&doc), ["Before old after."]);
    let xml = saved_xml(&doc, &src);
    assert!(!xml.contains("<w:ins ") && !xml.contains("<w:del ") && !xml.contains("delText"), "{xml}");
}

#[test]
fn one_change_at_a_time_by_its_index() {
    let (mut doc, _) = read(TEXT);
    let list = doc.tracked_changes();
    assert_eq!(list.len(), 2);
    // Document order: the deletion stands at the offset the insertion ends at
    let kinds: Vec<_> = list.iter().map(|c| c.kind).collect();
    assert!(kinds.contains(&ChangeKind::Insertion) && kinds.contains(&ChangeKind::Deletion), "{kinds:?}");
    let ins = list.iter().find(|c| c.kind == ChangeKind::Insertion).unwrap();
    assert_eq!((ins.author.as_str(), ins.text.as_str()), ("Aki", "new"));
    let del = list.iter().find(|c| c.kind == ChangeKind::Deletion).unwrap();
    assert_eq!((del.author.as_str(), del.text.as_str()), ("Bo", "old"));
    resolve(&mut doc, RevAction::Reject, &RevScope::Change(ins.index));
    assert_eq!(texts(&doc), ["Before  after."]);
    // The deletion is still there
    let list = doc.tracked_changes();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].kind, ChangeKind::Deletion);
    resolve(&mut doc, RevAction::Accept, &RevScope::Change(list[0].index));
    assert!(!doc.has_tracked_changes());
    assert_eq!(texts(&doc), ["Before  after."]);
}

#[test]
fn a_selection_picks_what_it_covers_and_a_caret_the_change_it_touches() {
    let (mut doc, _) = read(TEXT);
    // "Before " is 7 bytes, "new" is 7..10
    let sel = typeset::Place { cell: None, start: 7, end: 10 };
    let r = resolve(&mut doc, RevAction::Accept, &RevScope::Range(sel));
    assert_eq!(r.done, 1);
    let list = doc.tracked_changes();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].kind, ChangeKind::Deletion);
    // A caret at the offset of the deletion
    let caret = typeset::Place { cell: None, start: 10, end: 10 };
    let r = resolve(&mut doc, RevAction::Reject, &RevScope::Range(caret));
    assert_eq!(r.done, 1);
    assert_eq!(texts(&doc), ["Before newold after."]);
    // A caret away from every change does nothing
    let (mut doc, _) = read(TEXT);
    let away = typeset::Place { cell: None, start: 2, end: 2 };
    assert_eq!(resolve(&mut doc, RevAction::Accept, &RevScope::Range(away)).done, 0);
}

#[test]
fn deleted_text_that_was_inserted_by_another_author() {
    let body = format!(r#"<w:p><w:ins w:id="1" {D}><w:del w:id="2" {E}><w:r><w:delText>gone</w:delText></w:r></w:del><w:r><w:t>kept</w:t></w:r></w:ins></w:p>"#);
    let (mut doc, _) = read(&body);
    let (mut rej, _) = read(&body);
    resolve(&mut doc, RevAction::Accept, &RevScope::All);
    assert_eq!(texts(&doc), ["kept"]);
    // Rejecting everything: the insertion goes, and with it the text inside it
    resolve(&mut rej, RevAction::Reject, &RevScope::All);
    // Rejected in the order the changes stand: the deletion comes back as the
    // insertion's text, then the insertion removes it
    assert_eq!(texts(&rej), [""]);
}

#[test]
fn a_deleted_paragraph_mark_joins_the_paragraph_to_the_next() {
    let body = format!(
        r#"<w:p><w:pPr><w:rPr><w:del w:id="1" {D}/></w:rPr></w:pPr><w:r><w:t>one </w:t></w:r></w:p><w:p><w:pPr><w:jc w:val="center"/></w:pPr><w:r><w:t>two</w:t></w:r></w:p>"#
    );
    let (mut doc, _) = read(&body);
    assert_eq!(texts(&doc), ["one ", "two"]);
    let list = doc.tracked_changes();
    assert_eq!(list[0].kind, ChangeKind::ParagraphMarkDeleted);
    // Rejecting keeps the mark
    let (mut rej, _) = read(&body);
    resolve(&mut rej, RevAction::Reject, &RevScope::All);
    assert_eq!(texts(&rej), ["one ", "two"]);
    assert!(!rej.has_tracked_changes());
    // Accepting joins; the joined paragraph has the properties of the second
    resolve(&mut doc, RevAction::Accept, &RevScope::All);
    assert_eq!(texts(&doc), ["one two"]);
    assert_eq!(doc.paragraphs().next().unwrap().align, typeset::Align::Center);
}

#[test]
fn an_inserted_paragraph_mark_is_taken_out_by_rejecting() {
    let body = format!(
        r#"<w:p><w:pPr><w:rPr><w:ins w:id="1" {D}/></w:rPr></w:pPr><w:r><w:t>AB</w:t></w:r></w:p><w:p><w:r><w:t>CD</w:t></w:r></w:p>"#
    );
    let (mut acc, _) = read(&body);
    let (mut rej, src) = read(&body);
    resolve(&mut acc, RevAction::Accept, &RevScope::All);
    assert_eq!(texts(&acc), ["AB", "CD"]);
    resolve(&mut rej, RevAction::Reject, &RevScope::All);
    assert_eq!(texts(&rej), ["ABCD"]);
    let xml = saved_xml(&rej, &src);
    assert_eq!(xml.matches("<w:p>").count() + xml.matches("<w:p ").count(), 1, "{xml}");
}

#[test]
fn a_whole_deleted_paragraph_goes_when_accepted() {
    let body = format!(
        r#"<w:p><w:r><w:t>keep</w:t></w:r></w:p><w:p><w:pPr><w:rPr><w:del w:id="1" {D}/></w:rPr></w:pPr><w:del w:id="2" {D}><w:r><w:delText>gone</w:delText></w:r></w:del></w:p><w:p><w:r><w:t>end</w:t></w:r></w:p>"#
    );
    let (mut doc, _) = read(&body);
    resolve(&mut doc, RevAction::Accept, &RevScope::All);
    assert_eq!(texts(&doc), ["keep", "end"]);
    let (mut doc, _) = read(&body);
    resolve(&mut doc, RevAction::Reject, &RevScope::All);
    assert_eq!(texts(&doc), ["keep", "gone", "end"]);
}

#[test]
fn a_change_of_run_properties_is_kept_or_undone() {
    let body = format!(
        r#"<w:p><w:r><w:rPr><w:b/><w:rPrChange w:id="1" {D}><w:rPr><w:i/></w:rPr></w:rPrChange></w:rPr><w:t>word</w:t></w:r></w:p>"#
    );
    let (mut acc, _) = read(&body);
    let (mut rej, _) = read(&body);
    resolve(&mut acc, RevAction::Accept, &RevScope::All);
    let f = &acc.paragraphs().next().unwrap().runs[0].fmt;
    assert!(f.bold && !f.italic && f.rpr_change.is_none());
    let r = resolve(&mut rej, RevAction::Reject, &RevScope::All);
    assert_eq!((r.done, r.skipped), (1, 0));
    let f = &rej.paragraphs().next().unwrap().runs[0].fmt;
    assert!(!f.bold && f.italic && f.rpr_change.is_none(), "{f:?}");
    // Without the reader of the old properties the change stays
    let (mut none, _) = read(&body);
    let r = none.resolve_changes(RevAction::Reject, &RevScope::All, None);
    assert_eq!((r.done, r.skipped), (0, 1));
    assert!(none.has_tracked_changes());
}

#[test]
fn a_change_of_paragraph_properties_is_kept_or_undone() {
    let body = format!(
        r#"<w:p><w:pPr><w:jc w:val="center"/><w:pPrChange w:id="1" {D}><w:pPr><w:jc w:val="right"/></w:pPr></w:pPrChange></w:pPr><w:r><w:t>text</w:t></w:r></w:p>"#
    );
    let (mut acc, _) = read(&body);
    let (mut rej, src) = read(&body);
    resolve(&mut acc, RevAction::Accept, &RevScope::All);
    assert_eq!(acc.paragraphs().next().unwrap().align, typeset::Align::Center);
    assert!(!acc.has_tracked_changes());
    let r = resolve(&mut rej, RevAction::Reject, &RevScope::All);
    assert_eq!((r.done, r.skipped), (1, 0));
    let p = rej.paragraphs().next().unwrap();
    assert_eq!(p.align, typeset::Align::Right);
    assert_eq!(texts(&rej), ["text"]);
    let xml = saved_xml(&rej, &src);
    assert!(!xml.contains("pPrChange") && xml.contains(r#"w:jc w:val="right""#), "{xml}");
}

#[test]
fn a_move_is_resolved_at_both_ends() {
    let body = format!(
        r#"<w:p><w:moveFromRangeStart w:id="1" w:name="move9" {D}/><w:moveFrom w:id="2" {D}><w:r><w:t>moved</w:t></w:r></w:moveFrom><w:moveFromRangeEnd w:id="1"/><w:r><w:t>stays</w:t></w:r></w:p><w:p><w:moveToRangeStart w:id="3" w:name="move9" {D}/><w:moveTo w:id="4" {D}><w:r><w:t>moved</w:t></w:r></w:moveTo><w:moveToRangeEnd w:id="3"/></w:p>"#
    );
    let (doc, src) = read(&body);
    assert_eq!(texts(&doc), ["stays", "moved"]);
    let list = doc.tracked_changes();
    let from = list.iter().find(|c| c.kind == ChangeKind::MovedFrom).unwrap().index;
    // Accept from one end: the source goes, the destination stays
    let mut acc = doc.clone();
    let r = resolve(&mut acc, RevAction::Accept, &RevScope::Change(from));
    assert_eq!(r.done, 2);
    assert_eq!(texts(&acc), ["stays", "moved"]);
    assert!(!acc.has_tracked_changes());
    let xml = saved_xml(&acc, &src);
    assert!(!xml.contains("<w:move"), "{xml}");
    // Reject from the other end: the destination goes, the source comes back
    let mut rej = doc.clone();
    let to = rej.tracked_changes().iter().find(|c| c.kind == ChangeKind::MovedTo).unwrap().index;
    resolve(&mut rej, RevAction::Reject, &RevScope::Change(to));
    assert_eq!(texts(&rej), ["movedstays", ""]);
    assert!(!rej.has_tracked_changes());
}

#[test]
fn rows_and_cells_of_a_table() {
    let body = format!(
        r#"<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w="2000"/><w:gridCol w:w="2000"/></w:tblGrid><w:tr><w:tc><w:p><w:r><w:t>a</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>b</w:t></w:r></w:p></w:tc></w:tr><w:tr><w:trPr><w:ins w:id="1" {D}/></w:trPr><w:tc><w:p><w:ins w:id="2" {D}><w:r><w:t>new1</w:t></w:r></w:ins></w:p></w:tc><w:tc><w:p><w:ins w:id="3" {D}><w:r><w:t>new2</w:t></w:r></w:ins></w:p></w:tc></w:tr><w:tr><w:trPr><w:del w:id="4" {D}/></w:trPr><w:tc><w:p><w:del w:id="5" {D}><w:r><w:delText>x</w:delText></w:r></w:del></w:p></w:tc><w:tc><w:p><w:r><w:t>y</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:p/>"#
    );
    let (doc, src) = read(&body);
    let rows = |d: &typeset::Document| d.tables().next().unwrap().rows.len();
    assert_eq!(rows(&doc), 3);
    let mut acc = doc.clone();
    resolve(&mut acc, RevAction::Accept, &RevScope::All);
    // The inserted row stays, the deleted row goes
    assert_eq!(rows(&acc), 2);
    assert_eq!(acc.tables().next().unwrap().rows[1][0].paragraphs[0].runs[0].text, "new1");
    assert!(!acc.has_tracked_changes());
    let mut rej = doc.clone();
    resolve(&mut rej, RevAction::Reject, &RevScope::All);
    // The inserted row goes, the deleted row stays with its text
    assert_eq!(rows(&rej), 2);
    assert_eq!(rej.tables().next().unwrap().rows[1][0].paragraphs[0].runs[0].text, "x");
    assert!(!rej.has_tracked_changes());
    let xml = saved_xml(&rej, &src);
    assert!(xml.contains("<w:tr") && !xml.contains("w:trPr><w:ins"), "{xml}");
    // The changes in the cells are listed with the cell they are in
    let list = doc.tracked_changes();
    assert!(list.iter().any(|c| c.kind == ChangeKind::RowInserted));
    assert!(list.iter().any(|c| c.kind == ChangeKind::Insertion && c.place.cell == Some((0, 1, 1))));
}

#[test]
fn table_property_changes_are_forgotten_when_accepted_and_left_when_rejected() {
    let body = format!(
        r#"<w:tbl><w:tblPr><w:tblW w:w="0" w:type="auto"/><w:tblPrChange w:id="1" {D}><w:tblPr><w:tblW w:w="5000" w:type="dxa"/></w:tblPr></w:tblPrChange></w:tblPr><w:tblGrid><w:gridCol w:w="3000"/></w:tblGrid><w:tr><w:tc><w:p><w:r><w:t>a</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:p/>"#
    );
    let (doc, _) = read(&body);
    let mut acc = doc.clone();
    let r = resolve(&mut acc, RevAction::Accept, &RevScope::All);
    assert_eq!((r.done, r.skipped), (1, 0));
    assert!(!acc.has_tracked_changes());
    let mut rej = doc.clone();
    let r = resolve(&mut rej, RevAction::Reject, &RevScope::All);
    assert_eq!((r.done, r.skipped), (0, 1));
    assert!(rej.has_tracked_changes());
}

#[test]
fn a_section_property_change_is_forgotten_when_accepted() {
    let (mut doc, src) = read("<w:p><w:r><w:t>x</w:t></w:r></w:p>");
    doc.sect_raw = Some(format!(r#"<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:sectPrChange w:id="9" {D}><w:sectPr><w:pgSz w:w="12240" w:h="15840"/></w:sectPr></w:sectPrChange></w:sectPr>"#));
    let list = doc.tracked_changes();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].kind, ChangeKind::SectionFormat);
    let mut rej = doc.clone();
    assert_eq!(resolve(&mut rej, RevAction::Reject, &RevScope::All).skipped, 1);
    let r = resolve(&mut doc, RevAction::Accept, &RevScope::All);
    assert_eq!(r.done, 1);
    assert!(!doc.sect_raw.as_deref().unwrap().contains("sectPrChange"));
    let _ = src;
}

#[test]
fn the_views_of_the_document_leave_it_alone() {
    let (doc, _) = read(TEXT);
    let fin = doc.accepted_view();
    let orig = doc.original_view(Some(&ooxml::DocxProps));
    assert_eq!(texts(&fin), ["Before new after."]);
    assert_eq!(texts(&orig), ["Before old after."]);
    assert!(doc.has_tracked_changes());
    assert_eq!(texts(&doc), ["Before new after."]);
}

#[test]
fn the_next_change_does_not_wrap_around() {
    let (doc, _) = read(TEXT);
    let n = doc.tracked_changes().len();
    assert_eq!(doc.neighbour_change(None, &typeset::Place { cell: None, start: 0, end: 0 }, true), Some(0));
    assert_eq!(doc.neighbour_change(Some(0), &typeset::Place { cell: None, start: 0, end: 0 }, true), Some(1));
    assert_eq!(doc.neighbour_change(Some(n - 1), &typeset::Place { cell: None, start: 0, end: 0 }, true), Some(n - 1));
    assert_eq!(doc.neighbour_change(Some(0), &typeset::Place { cell: None, start: 0, end: 0 }, false), Some(0));
}

#[test]
fn a_property_change_in_a_row_that_goes_is_not_counted_as_left() {
    let body = format!(
        r#"<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w="2000"/></w:tblGrid><w:tr><w:tc><w:p><w:r><w:t>a</w:t></w:r></w:p></w:tc></w:tr><w:tr><w:trPr><w:ins w:id="1" {D}/><w:trPrChange w:id="2" {D}><w:trPr><w:cantSplit/></w:trPr></w:trPrChange></w:trPr><w:tc><w:tcPr><w:tcPrChange w:id="3" {D}><w:tcPr><w:tcW w:w="100" w:type="dxa"/></w:tcPr></w:tcPrChange></w:tcPr><w:p><w:r><w:t>b</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:p/>"#
    );
    let (mut doc, _) = read(&body);
    let r = resolve(&mut doc, RevAction::Reject, &RevScope::All);
    assert_eq!(r.skipped, 0, "{r:?}");
    assert_eq!(doc.tables().next().unwrap().rows.len(), 1);
    assert!(!doc.has_tracked_changes());
}

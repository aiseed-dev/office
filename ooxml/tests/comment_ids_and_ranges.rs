//! A comment keeps its paragraph ids (`w14:paraId`, which `commentsExtended.xml` points at: the
//! resolved state and the replies) and the range it is on when the document is saved again
//! (ECMA-376 17.13.4.2 `w:comment`, 17.13.4.3 `w:commentRangeEnd`, 17.13.4.4 `w:commentRangeStart`).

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

fn part(bytes: &[u8], name: &str) -> Option<String> {
    let mut z = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut s = String::new();
    z.by_name(name).ok()?.read_to_string(&mut s).ok()?;
    Some(s)
}

fn source() -> Vec<u8> {
    let w14 = "http://schemas.microsoft.com/office/word/2010/wordml";
    let w15 = "http://schemas.microsoft.com/office/word/2012/wordml";
    package(&[
        ("[Content_Types].xml", r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/></Types>"#.to_string()),
        ("_rels/.rels", format!(r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL}/officeDocument" Target="word/document.xml"/></Relationships>"#)),
        ("word/_rels/document.xml.rels", format!(r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rIdc" Type="{REL}/comments" Target="comments.xml"/><Relationship Id="rIde" Type="http://schemas.microsoft.com/office/2011/relationships/commentsExtended" Target="commentsExtended.xml"/></Relationships>"#)),
        ("word/document.xml", format!(r#"<w:document xmlns:w="{W}"><w:body><w:p><w:r><w:t xml:space="preserve">one </w:t></w:r><w:commentRangeStart w:id="0"/><w:r><w:t>two</w:t></w:r><w:commentRangeEnd w:id="0"/><w:r><w:commentReference w:id="0"/></w:r><w:r><w:t xml:space="preserve"> three four</w:t></w:r></w:p><w:p><w:r><w:t>second</w:t></w:r></w:p><w:sectPr><w:pgSz w:w="11906" w:h="16838"/></w:sectPr></w:body></w:document>"#)),
        ("word/comments.xml", format!(r#"<w:comments xmlns:w="{W}" xmlns:w14="{w14}"><w:comment w:id="0" w:author="Aki" w:date="2026-10-30T09:00:00Z" w:initials="A"><w:p w14:paraId="1A2B3C4D"><w:r><w:t>check this</w:t></w:r></w:p></w:comment></w:comments>"#)),
        ("word/commentsExtended.xml", format!(r#"<w15:commentsEx xmlns:w15="{w15}"><w15:commentEx w15:paraId="1A2B3C4D" w15:done="1"/></w15:commentsEx>"#)),
    ])
}

#[test]
fn an_unrelated_edit_keeps_the_paragraph_ids_and_the_range_of_a_comment() {
    let src = source();
    let (mut doc, _) = ooxml::read(Cursor::new(&src)).unwrap();
    // read: the comment is on "two"
    let c = doc.paragraphs().next().unwrap().comments[0].clone();
    assert_eq!(c.range, Some((4, 7)));
    assert_eq!(c.para_ids, vec!["1A2B3C4D".to_string()]);
    // an edit of another paragraph
    if let Some(p) = doc.paragraphs_mut().nth(1) {
        p.runs[0].text = "second, edited".into();
    }
    let mut out = Vec::new();
    ooxml::write_with(&doc, Some(Cursor::new(&src)), Cursor::new(&mut out)).unwrap();
    let comments = part(&out, "word/comments.xml").unwrap();
    assert!(comments.contains(r#"w14:paraId="1A2B3C4D""#), "{comments}");
    let ext = part(&out, "word/commentsExtended.xml").expect("commentsExtended.xml is kept");
    assert!(ext.contains(r#"w15:paraId="1A2B3C4D""#) && ext.contains(r#"w15:done="1""#), "{ext}");
    let body = part(&out, "word/document.xml").unwrap();
    let start = body.find("<w:commentRangeStart").expect("range start");
    let end = body.find("<w:commentRangeEnd").expect("range end");
    assert!(body[..start].contains("one ") && !body[..start].contains("two"), "the range starts before 'two': {body}");
    assert!(body[start..end].contains("two") && !body[start..end].contains("three"), "{body}");
    assert!(body[end..].contains("three four"), "{body}");
    // and once more: the same result
    let (again, _) = ooxml::read(Cursor::new(&out)).unwrap();
    assert_eq!(again.paragraphs().next().unwrap().comments[0].range, Some((4, 7)));
}

#[test]
fn a_comment_that_is_removed_takes_the_extension_parts_with_it() {
    let src = source();
    let (mut doc, _) = ooxml::read(Cursor::new(&src)).unwrap();
    doc.paragraphs_mut().next().unwrap().comments.clear();
    let mut out = Vec::new();
    ooxml::write_with(&doc, Some(Cursor::new(&src)), Cursor::new(&mut out)).unwrap();
    assert!(part(&out, "word/commentsExtended.xml").is_none());
}

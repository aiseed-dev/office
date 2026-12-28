//! A docx with a part that is not well-formed XML: refused by `read`, read as far as it goes
//! by `read_damaged`

use std::io::{Cursor, Read, Write};

/// The package with `part` changed by `change`
pub(crate) fn with_part(bytes: &[u8], part: &str, change: impl Fn(&str) -> String) -> Vec<u8> {
    let mut zip_in = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let names: Vec<String> = zip_in.file_names().map(str::to_string).collect();
    for name in names {
        let mut data = Vec::new();
        zip_in.by_name(&name).unwrap().read_to_end(&mut data).unwrap();
        if name == part {
            data = change(&String::from_utf8(data).unwrap()).into_bytes();
        }
        out.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
        out.write_all(&data).unwrap();
    }
    out.finish().unwrap().into_inner()
}

fn sample() -> Vec<u8> {
    let doc = typeset::adoc::parse("= 題\n\n一段落目。\n\n**太字**の段落。\n\n|===\n|甲 |乙\n|===\n\n最後の段落。\n").unwrap();
    let mut buf = Cursor::new(Vec::new());
    crate::write_with_report(&doc, None::<Cursor<Vec<u8>>>, None, &mut buf).unwrap();
    buf.into_inner()
}

#[test]
fn a_cut_document_is_refused_and_read_as_far_as_it_goes() {
    let whole = sample();
    let (_, rep) = crate::read(Cursor::new(&whole)).unwrap();
    assert!(rep.broken.is_empty() && rep.repaired.is_none());
    // Cut inside the table: what stands before it, and the first cell, are kept
    let cut = with_part(&whole, "word/document.xml", |x| x[..x.find('乙').unwrap()].to_string());
    let e = crate::read(Cursor::new(&cut)).err().unwrap();
    assert!(e.contains("word/document.xml"), "{e}");
    let (doc, rep) = crate::read_damaged(Cursor::new(&cut)).unwrap();
    assert_eq!(rep.broken, ["word/document.xml"]);
    let text = doc.body_text();
    assert!(text.contains("一段落目") && !text.contains("最後"), "{text}");
    assert!(doc.tables().flat_map(|t| t.all_paragraphs()).any(|p| p.runs.iter().any(|r| r.text == "甲")));
    assert!(doc.paragraphs().any(|p| p.runs.iter().any(|r| r.fmt.bold && r.text == "太字")));
}

#[test]
fn a_wrong_end_tag_and_a_cut_styles_part_are_named() {
    let whole = sample();
    let bad = with_part(&whole, "word/document.xml", |x| x.replacen("</w:t>", "</w:x>", 1));
    let (doc, rep) = crate::read_damaged(Cursor::new(&bad)).unwrap();
    assert_eq!(rep.broken, ["word/document.xml"]);
    assert!(doc.body_text().contains("最後の段落"), "a wrong end tag closes the element that is open");
    let bad = with_part(&whole, "word/styles.xml", |x| x[..x.len() / 2].to_string());
    let e = crate::read(Cursor::new(&bad)).err().unwrap();
    assert!(e.contains("word/styles.xml"), "{e}");
    // A template with a faulty part is not filled
    assert!(crate::patch::fill_template(&bad, &book::Book::new()).is_err());
    // A faulty file is not patched in place
    assert_eq!(crate::replace::patch_docx(&bad, "段落", "章", true).err(), Some(crate::replace::Skip::Unreadable));
}

#[test]
fn a_utf16_part_is_read_and_not_reported() {
    let whole = sample();
    let mut zip_in = zip::ZipArchive::new(Cursor::new(&whole)).unwrap();
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let names: Vec<String> = zip_in.file_names().map(str::to_string).collect();
    for name in names {
        let mut data = Vec::new();
        zip_in.by_name(&name).unwrap().read_to_end(&mut data).unwrap();
        if name == "word/document.xml" {
            let text = String::from_utf8(data).unwrap().replacen("UTF-8", "UTF-16", 1);
            data = [0xFF, 0xFE].into_iter().chain(text.encode_utf16().flat_map(u16::to_le_bytes)).collect();
        }
        out.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
        out.write_all(&data).unwrap();
    }
    let bytes = out.finish().unwrap().into_inner();
    let (doc, rep) = crate::read(Cursor::new(&bytes)).unwrap();
    assert!(doc.body_text().contains("最後の段落"), "{}", doc.body_text());
    assert!(rep.broken.is_empty() && rep.repaired.is_some());
}

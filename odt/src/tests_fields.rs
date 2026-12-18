//! The fill-in fields of an odt: input fields, user fields and variables are listed by name
//! and filled, and what is written shows the new value.

use std::io::{Cursor, Read, Write};

const BODY: &str = r#"<text:user-field-decls><text:user-field-decl office:value-type="string" office:string-value="旧社名" text:name="会社名"/></text:user-field-decls><text:variable-decls><text:variable-decl office:value-type="string" text:name="担当"/></text:variable-decls><text:p>宛先: <text:text-input text:description="氏名">山田</text:text-input> 様</text:p><text:p><text:user-field-get text:name="会社名">旧社名</text:user-field-get>と<text:user-field-get text:name="会社名">旧社名</text:user-field-get></text:p><text:p><text:variable-set text:name="担当" office:value-type="string" office:string-value="佐藤" text:display="value">佐藤</text:variable-set>/<text:variable-get text:name="担当" office:value-type="string">佐藤</text:variable-get></text:p><text:p><text:text-input text:description="氏名">山田</text:text-input></text:p>"#;

fn package() -> Vec<u8> {
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let o = zip::write::SimpleFileOptions::default();
    z.start_file("mimetype", o).unwrap();
    z.write_all(b"application/vnd.oasis.opendocument.text").unwrap();
    z.start_file("content.xml", o).unwrap();
    z.write_all(
        format!(r#"<?xml version="1.0"?><office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"><office:body><office:text>{BODY}</office:text></office:body></office:document-content>"#).as_bytes(),
    )
    .unwrap();
    z.finish().unwrap().into_inner()
}

fn content_of(bytes: &[u8]) -> String {
    let mut z = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut s = String::new();
    z.by_name("content.xml").unwrap().read_to_string(&mut s).unwrap();
    s
}

#[test]
fn the_fields_of_an_odt_are_listed_and_filled() {
    let (mut doc, _) = crate::read(Cursor::new(package())).unwrap();
    // An input field once for each place, a user field and a variable once for each name
    let names: Vec<(String, String)> = doc.odf_fields();
    assert_eq!(
        names,
        vec![
            ("氏名".into(), "山田".into()),
            ("会社名".into(), "旧社名".into()),
            ("担当".into(), "佐藤".into()),
            ("氏名".into(), "山田".into()),
        ],
        "{names:?}"
    );
    assert_eq!(doc.odf_fill("氏名", "田中"), 2, "both input fields");
    assert_eq!(doc.odf_fill("会社名", "新社名"), 1, "a user field counts once");
    assert_eq!(doc.odf_fill("担当", "鈴木"), 1);
    assert_eq!(doc.odf_fill("無い", "x"), 0, "a name no field has");
    let shown = doc.body_text();
    assert!(shown.contains("宛先: 田中 様") && shown.contains("新社名と新社名") && shown.contains("鈴木/鈴木"), "{shown}");
    assert!(!shown.contains("山田") && !shown.contains("旧社名") && !shown.contains("佐藤"), "{shown}");

    // What is written has the declaration with the new value, so that every place shows it
    let mut out = Cursor::new(Vec::new());
    crate::write_with(&doc, &mut out, &Default::default()).unwrap();
    let out = out.into_inner();
    let c = content_of(&out);
    assert!(c.contains(r#"office:string-value="新社名""#) && c.contains(r#"text:name="会社名""#), "{c}");
    assert!(c.contains(r#"text:description="氏名">田中</text:text-input>"#), "{c}");
    assert!(c.contains(r#"office:string-value="鈴木""#), "{c}");
    // And it reads back as the filled values
    let (again, _) = crate::read(Cursor::new(out)).unwrap();
    assert_eq!(
        again.odf_fields(),
        vec![
            ("氏名".into(), "田中".into()),
            ("会社名".into(), "新社名".into()),
            ("担当".into(), "鈴木".into()),
            ("氏名".into(), "田中".into()),
        ]
    );
}

#[test]
fn a_document_that_is_not_an_odt_has_none() {
    let mut d = typeset::Document::default();
    assert!(d.odf_fields().is_empty() && d.odf_fill("氏名", "x") == 0);
}

//! A docx or docm that carries a VBA project: it is never run, the open says so, and a save
//! says that it does not write it (and does not carry the project over).

use std::io::{Cursor, Write};

fn package(vba: bool) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let o = zip::write::SimpleFileOptions::default();
    let ct = if vba {
        "application/vnd.ms-word.document.macroEnabled.main+xml"
    } else {
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"
    };
    let parts = [
        ("[Content_Types].xml", format!(r#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="bin" ContentType="application/vnd.ms-office.vbaProject"/><Override PartName="/word/document.xml" ContentType="{ct}"/></Types>"#)),
        ("word/document.xml", r#"<?xml version="1.0"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>本文</w:t></w:r></w:p></w:body></w:document>"#.to_string()),
    ];
    let rels = r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId9" Type="http://schemas.microsoft.com/office/2006/relationships/vbaProject" Target="vbaProject.bin"/></Relationships>"#;
    let parts = parts.into_iter().chain(vba.then(|| ("word/_rels/document.xml.rels", rels.to_string())));
    for (n, t) in parts {
        z.start_file(n, o).unwrap();
        z.write_all(t.as_bytes()).unwrap();
    }
    if vba {
        z.start_file("word/vbaProject.bin", o).unwrap();
        z.write_all(&[0xD0, 0xCF, 0x11, 0xE0]).unwrap();
    }
    z.finish().unwrap().into_inner()
}

#[test]
fn a_docm_is_noted_on_open_and_the_project_is_not_written() {
    let (plain, rep) = crate::read(Cursor::new(package(false))).unwrap();
    assert!(plain.macro_parts.is_empty() && !rep.unsupported.iter().any(|(n, _)| n.contains("マクロ")), "{:?}", rep.unsupported);

    let bytes = package(true);
    let (doc, rep) = crate::read(Cursor::new(bytes.clone())).unwrap();
    assert_eq!(doc.macro_parts, vec!["vba"]);
    assert!(rep.unsupported.iter().any(|(n, _)| n.contains("マクロ") && n.contains("VBA")), "{:?}", rep.unsupported);

    // Written with the file it came from, and written without it
    for original in [Some(bytes), None] {
        let mut out = Cursor::new(Vec::new());
        let w = match original {
            Some(b) => crate::write_with_report(&doc, Some(Cursor::new(b)), None, &mut out),
            None => crate::write_with_report(&doc, None::<Cursor<Vec<u8>>>, None, &mut out),
        }
        .unwrap();
        assert!(w.notes.iter().any(|n| n.contains("マクロ") && n.contains("保存で失われる")), "{:?}", w.notes);
        let mut z = zip::ZipArchive::new(Cursor::new(out.into_inner())).unwrap();
        let mut ct = String::new();
        std::io::Read::read_to_string(&mut z.by_name("[Content_Types].xml").unwrap(), &mut ct).unwrap();
        assert!(!ct.contains("macroEnabled"), "a .docx with a macro-enabled main part: {ct}");
        if let Ok(mut f) = z.by_name("word/_rels/document.xml.rels") {
            let mut r = String::new();
            std::io::Read::read_to_string(&mut f, &mut r).unwrap();
            assert!(!r.contains("vbaProject"), "{r}");
        }
        let names: Vec<&str> = z.file_names().collect();
        assert!(!names.iter().any(|n| n.to_ascii_lowercase().contains("vbaproject")), "the project was carried over: {names:?}");
    }
}

fn project_of(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut z = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut f = z.by_name("word/vbaProject.bin").ok()?;
    let mut v = Vec::new();
    std::io::Read::read_to_end(&mut f, &mut v).unwrap();
    Some(v)
}

fn save_as(doc: &kumihan::Document, original: Option<Vec<u8>>, path: &str) -> (Vec<u8>, crate::WriteReport) {
    let mut out = Cursor::new(Vec::new());
    let rep = book::macros::with_target(std::path::Path::new(path), || match original {
        Some(b) => crate::write_with_report(doc, Some(Cursor::new(b)), None, &mut out),
        None => crate::write_with_report(doc, None::<Cursor<Vec<u8>>>, None, &mut out),
    })
    .unwrap();
    (out.into_inner(), rep)
}

#[test]
fn a_docm_saved_as_docm_keeps_its_project_byte_for_byte_and_as_docx_drops_it() {
    let bytes = package(true);
    let (doc, _) = crate::read(Cursor::new(bytes.clone())).unwrap();

    let (kept, rep) = save_as(&doc, Some(bytes.clone()), "/tmp/x/a.docm");
    assert_eq!(project_of(&kept).as_deref(), Some(&[0xD0, 0xCF, 0x11, 0xE0][..]));
    assert!(!rep.notes.iter().any(|n| n.contains("マクロ")), "{:?}", rep.notes);
    let mut z = zip::ZipArchive::new(Cursor::new(&kept)).unwrap();
    let (mut ct, mut rels) = (String::new(), String::new());
    std::io::Read::read_to_string(&mut z.by_name("[Content_Types].xml").unwrap(), &mut ct).unwrap();
    std::io::Read::read_to_string(&mut z.by_name("word/_rels/document.xml.rels").unwrap(), &mut rels).unwrap();
    assert!(ct.contains("macroEnabled.main+xml") && ct.contains("vbaProject"), "{ct}");
    assert!(rels.contains("vbaProject"), "{rels}");
    // The saved file reads back with its macros noted
    assert_eq!(crate::read(Cursor::new(kept)).unwrap().0.macro_parts, vec!["vba"]);

    // The same document saved as a docx has no project and the ordinary type
    let (plain, rep) = save_as(&doc, Some(bytes), "/tmp/x/a.docx");
    assert!(project_of(&plain).is_none());
    assert!(rep.notes.iter().any(|n| n.contains("マクロ")), "{:?}", rep.notes);
    let mut ct = String::new();
    std::io::Read::read_to_string(&mut zip::ZipArchive::new(Cursor::new(plain)).unwrap().by_name("[Content_Types].xml").unwrap(), &mut ct).unwrap();
    assert!(!ct.contains("macroEnabled"), "{ct}");
}

#[test]
fn a_docx_saved_as_docm_gets_the_macro_enabled_type_and_no_project() {
    let (doc, _) = crate::read(Cursor::new(package(false))).unwrap();
    let (out, _) = save_as(&doc, None, "b.docm");
    assert!(project_of(&out).is_none());
    let mut ct = String::new();
    std::io::Read::read_to_string(&mut zip::ZipArchive::new(Cursor::new(out)).unwrap().by_name("[Content_Types].xml").unwrap(), &mut ct).unwrap();
    assert!(ct.contains("document.macroEnabled.main+xml"), "{ct}");
}

#[test]
fn a_dotx_is_the_template_type_and_a_docx_saved_from_it_is_the_document_type() {
    let (doc, _) = crate::read(Cursor::new(package(false))).unwrap();
    let ct_of = |out: Vec<u8>| {
        let mut ct = String::new();
        std::io::Read::read_to_string(&mut zip::ZipArchive::new(Cursor::new(out)).unwrap().by_name("[Content_Types].xml").unwrap(), &mut ct).unwrap();
        ct
    };
    let (tmpl, _) = save_as(&doc, None, "b.dotx");
    let ct = ct_of(tmpl.clone());
    assert!(ct.contains("wordprocessingml.template.main+xml") && !ct.contains("document.main"), "{ct}");
    // A template reads like the document it holds
    let (back, _) = crate::read(Cursor::new(tmpl.clone())).unwrap();
    assert_eq!(back.paragraphs().count(), doc.paragraphs().count());
    // Saved under a document name with the template as the original, it is a document
    let (out, _) = save_as(&back, Some(tmpl), "c.docx");
    let ct = ct_of(out);
    assert!(ct.contains("wordprocessingml.document.main+xml") && !ct.contains("template.main"), "{ct}");
}

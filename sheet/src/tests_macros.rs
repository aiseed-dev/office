//! An xlsm or an ods that carries macros: they are never run, the open says so, and a save
//! says that it does not write them (and does not carry them over).

use std::io::{Cursor, Read, Write};

use book::{Book, Cell, Pos};

fn book() -> Book {
    let mut b = Book::new();
    b.sheets[0].set(Pos::new(0, 0), Cell::input("値"));
    b
}

/// A package with the entries of `src` and the extra ones; `edit` may change a text entry
fn with_parts(src: &[u8], extra: &[(&str, &[u8])], edit: &dyn Fn(&str, String) -> String) -> Vec<u8> {
    let mut zip_in = zip::ZipArchive::new(Cursor::new(src)).unwrap();
    let mut zout = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let o = zip::write::SimpleFileOptions::default();
    for i in 0..zip_in.len() {
        let mut f = zip_in.by_index(i).unwrap();
        let name = f.name().to_string();
        let mut data = Vec::new();
        f.read_to_end(&mut data).unwrap();
        if name.ends_with(".xml") || name.ends_with(".rels") {
            data = edit(&name, String::from_utf8(data).unwrap()).into_bytes();
        }
        zout.start_file(name, o).unwrap();
        zout.write_all(&data).unwrap();
    }
    for (n, d) in extra {
        zout.start_file(*n, o).unwrap();
        zout.write_all(d).unwrap();
    }
    zout.finish().unwrap().into_inner()
}

fn names(bytes: &[u8]) -> Vec<String> {
    zip::ZipArchive::new(Cursor::new(bytes)).unwrap().file_names().map(str::to_string).collect()
}

#[test]
fn an_xlsm_is_noted_on_open_and_the_project_is_not_written() {
    let mut plain = Cursor::new(Vec::new());
    crate::xlsx::write(&book(), &mut plain).unwrap();
    let plain = plain.into_inner();
    let (b, rep) = crate::xlsx::read(Cursor::new(&plain)).unwrap();
    assert!(b.macro_parts.is_empty() && !rep.unsupported.iter().any(|(n, _)| n == "macros"));

    let xlsm = with_parts(&plain, &[("xl/vbaProject.bin", &[0xD0, 0xCF, 0x11, 0xE0])], &|n, t| {
        if n == "[Content_Types].xml" {
            t.replace("application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml", "application/vnd.ms-excel.sheet.macroEnabled.main+xml")
        } else {
            t
        }
    });
    let (b, rep) = crate::xlsx::read(Cursor::new(&xlsm)).unwrap();
    assert_eq!(b.macro_parts, vec!["vba"]);
    assert!(rep.unsupported.iter().any(|(n, _)| n == "macros"), "{:?}", rep.unsupported);
    for original in [Some(xlsm.clone()), None] {
        let mut out = Cursor::new(Vec::new());
        let w = crate::xlsx::write_with_report(&b, original.map(Cursor::new), &mut out).unwrap();
        assert!(w.notes.iter().any(|n| n.contains("マクロ") && n.contains("保存で失われる")), "{:?}", w.notes);
        let out = out.into_inner();
        assert!(!names(&out).iter().any(|n| n.to_ascii_lowercase().contains("vbaproject")), "carried over: {:?}", names(&out));
        let mut ct = String::new();
        zip::ZipArchive::new(Cursor::new(&out)).unwrap().by_name("[Content_Types].xml").unwrap().read_to_string(&mut ct).unwrap();
        assert!(!ct.contains("macroEnabled"), "an .xlsx with a macro-enabled main part: {ct}");
    }
}

#[test]
fn an_ods_with_macros_is_noted_on_open_and_not_written() {
    let (plain_bytes, rep) = crate::ods::write(&book());
    assert!(rep.left_out.is_empty());
    let (b, rep) = crate::ods::read(Cursor::new(&plain_bytes)).unwrap();
    assert!(b.macro_parts.is_empty() && !rep.unsupported.iter().any(|(n, _)| n == "macros"), "{:?}", rep.unsupported);

    for (extra, listeners) in [
        (vec![("Basic/Standard/Module1.xml", &b"<x/>"[..])], false),
        (vec![("Scripts/python/a.py", &b"def f(): pass"[..])], false),
        (vec![], true),
    ] {
        let bytes = with_parts(&plain_bytes, &extra, &|n, t| {
            if listeners && n == "content.xml" {
                t.replace("<office:body>", "<office:event-listeners><script:event-listener script:event-name=\"dom:load\" xlink:href=\"vnd.sun.star.script:a$b?language=Basic&amp;location=document\"/></office:event-listeners><office:body>")
                    .replacen("<office:document-content ", "<office:document-content xmlns:script=\"urn:oasis:names:tc:opendocument:xmlns:script:1.0\" ", 1)
            } else {
                t
            }
        });
        let (b, rep) = crate::ods::read(Cursor::new(&bytes)).unwrap();
        assert!(!b.macro_parts.is_empty(), "{extra:?} {listeners}");
        assert!(rep.unsupported.iter().any(|(n, _)| n == "macros"), "{:?}", rep.unsupported);
        let (out, w) = crate::ods::write(&b);
        assert!(w.left_out.iter().any(|(n, _)| n == "macros"), "{:?}", w.left_out);
        assert!(!names(&out).iter().any(|n| n.starts_with("Basic/") || n.starts_with("Scripts/")));
    }
}

#[test]
fn an_xlsm_saved_as_xlsm_keeps_its_project_byte_for_byte_and_as_xlsx_drops_it() {
    let mut plain = Cursor::new(Vec::new());
    crate::xlsx::write(&book(), &mut plain).unwrap();
    let xlsm = with_parts(&plain.into_inner(), &[("xl/vbaProject.bin", &[0xD0, 0xCF, 0x11, 0xE0, 7, 8])], &|n, t| {
        if n == "[Content_Types].xml" {
            t.replace("application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml", "application/vnd.ms-excel.sheet.macroEnabled.main+xml")
                .replace("</Types>", "<Default Extension=\"bin\" ContentType=\"application/vnd.ms-office.vbaProject\"/></Types>")
        } else if n == "xl/_rels/workbook.xml.rels" {
            t.replace("</Relationships>", "<Relationship Id=\"rIdVba\" Type=\"http://schemas.microsoft.com/office/2006/relationships/vbaProject\" Target=\"vbaProject.bin\"/></Relationships>")
        } else {
            t
        }
    });
    let (b, _) = crate::xlsx::read(Cursor::new(&xlsm)).unwrap();
    let save = |path: &str| {
        let mut out = Cursor::new(Vec::new());
        let w = book::macros::with_target(std::path::Path::new(path), || {
            crate::xlsx::write_with_report(&b, Some(Cursor::new(xlsm.clone())), &mut out)
        })
        .unwrap();
        (out.into_inner(), w)
    };
    let text = |bytes: &[u8], name: &str| {
        let mut s = String::new();
        zip::ZipArchive::new(Cursor::new(bytes)).unwrap().by_name(name).unwrap().read_to_string(&mut s).unwrap();
        s
    };
    let (kept, w) = save("a.xlsm");
    let mut v = Vec::new();
    zip::ZipArchive::new(Cursor::new(&kept)).unwrap().by_name("xl/vbaProject.bin").unwrap().read_to_end(&mut v).unwrap();
    assert_eq!(v, [0xD0, 0xCF, 0x11, 0xE0, 7, 8]);
    assert!(!w.notes.iter().any(|n| n.contains("マクロ")), "{:?}", w.notes);
    assert!(text(&kept, "[Content_Types].xml").contains("sheet.macroEnabled.main+xml"));
    assert!(text(&kept, "xl/_rels/workbook.xml.rels").contains("vbaProject"));
    assert_eq!(crate::xlsx::read(Cursor::new(&kept)).unwrap().0.macro_parts, vec!["vba"]);

    let (dropped, w) = save("a.xlsx");
    assert!(!names(&dropped).iter().any(|n| n.to_ascii_lowercase().contains("vbaproject")));
    assert!(w.notes.iter().any(|n| n.contains("マクロ")));
    assert!(!text(&dropped, "[Content_Types].xml").contains("macroEnabled"));
    assert!(!text(&dropped, "xl/_rels/workbook.xml.rels").contains("vbaProject"));
}

//! An xlsx with a part that is not well-formed XML: refused by `read`, read as far as it goes
//! by `read_damaged`

use std::io::{Cursor, Read, Write};

use book::{Book, Cell, Pos};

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
    let mut b = Book::new();
    for r in 1..=9 {
        b.sheets[0].set(Pos::parse(&format!("A{r}")).unwrap(), Cell::input(&format!("{}", r * 1111)));
        b.sheets[0].set(Pos::parse(&format!("B{r}")).unwrap(), Cell::input(&format!("行{r}")));
    }
    let mut buf = Cursor::new(Vec::new());
    crate::xlsx::write(&b, &mut buf).unwrap();
    buf.into_inner()
}

fn value(b: &Book, at: &str) -> String {
    b.sheets[0].get(Pos::parse(at).unwrap()).map(|c| c.value.display()).unwrap_or_default()
}

#[test]
fn a_cut_sheet_is_refused_and_read_as_far_as_it_goes() {
    let whole = sample();
    let (_, rep) = crate::xlsx::read(Cursor::new(&whole)).unwrap();
    assert!(rep.broken.is_empty() && rep.repaired.is_none());
    // Cut in the middle of the number of A7: half a number is not a value
    let cut = with_part(&whole, "xl/worksheets/sheet1.xml", |x| x[..x.find("7777").unwrap() + 2].to_string());
    let e = crate::xlsx::read(Cursor::new(&cut)).err().unwrap();
    assert!(e.contains("xl/worksheets/sheet1.xml"), "{e}");
    let (b, rep) = crate::xlsx::read_damaged(Cursor::new(&cut)).unwrap();
    assert_eq!(rep.broken, ["xl/worksheets/sheet1.xml"]);
    assert_eq!((value(&b, "A6"), value(&b, "A7"), value(&b, "A9")), ("6666".into(), String::new(), String::new()));
    // What was read can be saved with the parts carried over, and the file is then sound
    let mut out = Cursor::new(Vec::new());
    crate::xlsx::write_with(&b, Some(Cursor::new(rep.repaired.unwrap())), &mut out).unwrap();
    let (again, _) = crate::xlsx::read(Cursor::new(out.into_inner())).unwrap();
    assert_eq!(value(&again, "A6"), "6666");
}

#[test]
fn faulty_workbook_shared_strings_and_styles_are_named() {
    let whole = sample();
    for part in ["xl/workbook.xml", "xl/sharedStrings.xml", "xl/styles.xml"] {
        let bad = with_part(&whole, part, |x| x[..x.len() - 20].to_string());
        let e = crate::xlsx::read(Cursor::new(&bad)).err().unwrap();
        assert!(e.contains(part), "{part}: {e}");
        assert!(crate::xlsx::patch::fill_template(&bad, &Book::new(), None).is_err(), "{part}");
    }
}

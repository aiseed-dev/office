//! The list of sheets of a saved workbook: sheets that were added, removed, renamed, moved or
//! copied after a file was opened are saved like that, and what the writer carries over from
//! the original (page setup, drawings, names) stays with its own sheet.

use book::{Book, Cell, Pos, Sheet};
use std::io::Cursor;

fn p(a1: &str) -> Pos {
    Pos::parse(a1).unwrap()
}

/// Three sheets, each with its own paper size (carried from the original as text)
fn original() -> Vec<u8> {
    let mut b = Book::new();
    b.sheets.clear();
    for (name, v) in [("one", "1"), ("two", "2"), ("three", "3")] {
        let mut s = Sheet::new(name);
        s.set(p("A1"), Cell::input(v));
        b.sheets.push(s);
    }
    b.sheets[2].set(p("B1"), Cell::input("=two!A1*10"));
    let mut out = Cursor::new(Vec::new());
    sheet::xlsx::write(&b, &mut out).unwrap();
    out.into_inner()
}

fn read(bytes: &[u8]) -> Book {
    sheet::xlsx::read(Cursor::new(bytes)).unwrap().0
}

fn save(b: &Book, original: &[u8]) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    sheet::xlsx::write_with(b, Some(Cursor::new(original)), &mut out).unwrap();
    out.into_inner()
}

fn list(b: &Book) -> Vec<(String, String)> {
    b.sheets.iter().map(|s| (s.name.clone(), s.get(p("A1")).map(|c| c.value.display()).unwrap_or_default())).collect()
}

fn pairs(v: &[(&str, &str)]) -> Vec<(String, String)> {
    v.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
}

fn part(bytes: &[u8], name: &str) -> String {
    use std::io::Read;
    let mut z = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut s = String::new();
    z.by_name(name).unwrap().read_to_string(&mut s).unwrap();
    s
}

#[test]
fn an_added_sheet_is_in_the_saved_file() {
    let src = original();
    let mut b = read(&src);
    let mut s = Sheet::new("four");
    s.set(p("A1"), Cell::input("4"));
    b.sheets.push(s);
    b.number_sheets();
    let saved = save(&b, &src);
    let want = pairs(&[("one", "1"), ("two", "2"), ("three", "3"), ("four", "4")]);
    assert_eq!(list(&read(&saved)), want);
    // Saved again over the file just written, and once more after it was opened
    assert_eq!(list(&read(&save(&b, &saved))), want);
    assert_eq!(list(&read(&save(&read(&saved), &saved))), want);
}

#[test]
fn a_removed_sheet_goes_and_the_others_keep_their_names() {
    let src = original();
    let mut b = read(&src);
    b.remove_sheet(0);
    let saved = save(&b, &src);
    assert_eq!(list(&read(&saved)), pairs(&[("two", "2"), ("three", "3")]));
}

#[test]
fn a_renamed_sheet_keeps_its_new_name_and_its_references() {
    let src = original();
    let mut b = read(&src);
    book::rename_sheet_refs(&mut b, "two", "R & D");
    b.sheets[1].rename("R & D");
    let mut back = read(&save(&b, &src));
    book::calc::recalc_all(&mut back);
    assert_eq!(list(&back), pairs(&[("one", "1"), ("R & D", "2"), ("three", "3")]));
    assert_eq!(back.sheets[2].get(p("B1")).unwrap().value.display(), "20");
    assert_eq!(back.sheets[2].get(p("B1")).unwrap().formula.as_deref(), Some("'R & D'!A1*10"));
}

#[test]
fn moved_and_inserted_sheets_keep_what_is_theirs() {
    let src = original();
    // The original with a page setup of its own on every sheet
    let src = {
        use std::io::{Read, Write};
        let mut z = zip::ZipArchive::new(Cursor::new(&src)).unwrap();
        let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for i in 0..z.len() {
            let mut f = z.by_index(i).unwrap();
            let name = f.name().to_string();
            let mut s = Vec::new();
            f.read_to_end(&mut s).unwrap();
            if let Some(n) = name.strip_prefix("xl/worksheets/sheet").and_then(|r| r.strip_suffix(".xml")) {
                let t = String::from_utf8(s).unwrap();
                let at = t.find("<pageSetup").map(|i| (i, i + t[i..].find("/>").unwrap() + 2));
                let new = format!("<pageSetup paperSize=\"9\" firstPageNumber=\"{n}0\" useFirstPageNumber=\"1\"/>");
                let t = match at {
                    Some((a, b)) => format!("{}{new}{}", &t[..a], &t[b..]),
                    None => t.replace("</worksheet>", &format!("{new}</worksheet>")),
                };
                s = t.into_bytes();
            }
            w.start_file(name, zip::write::FileOptions::<()>::default()).unwrap();
            w.write_all(&s).unwrap();
        }
        w.finish().unwrap().into_inner()
    };
    let mut b = read(&src);
    let last = b.sheets.pop().unwrap();
    b.sheets.insert(0, last);
    b.sheets.insert(1, Sheet::new("new"));
    b.number_sheets();
    let saved = save(&b, &src);
    assert_eq!(list(&read(&saved)), pairs(&[("three", "3"), ("new", ""), ("one", "1"), ("two", "2")]));
    let first = |n: usize| {
        let s = part(&saved, &format!("xl/worksheets/sheet{n}.xml"));
        let i = s.find("firstPageNumber=\"")? + 17;
        Some(s[i..].split('"').next().unwrap().to_string())
    };
    assert_eq!([first(1), first(3), first(4)], [Some("30".into()), Some("10".into()), Some("20".into())]);
    assert_ne!(first(2), Some("20".into()), "the new sheet took the page setup of another one");
}

#[test]
fn a_copied_sheet_is_a_sheet_of_its_own() {
    let src = original();
    let mut b = read(&src);
    let copy = b.copy_of_sheet(0, "one (2)");
    // In front of its original, as "Move or copy" can put it
    b.sheets.insert(0, copy);
    b.number_sheets();
    b.sheets[0].set(p("A1"), Cell::input("9"));
    let back = read(&save(&b, &src));
    assert_eq!(list(&back), pairs(&[("one (2)", "9"), ("one", "1"), ("two", "2"), ("three", "3")]));
}

#[test]
fn names_kept_as_text_follow_their_sheet() {
    let src = original();
    let mut b = read(&src);
    // Forms the reader keeps as they are: a constant of sheet two, and a formula on sheet one
    b.names_raw.push("<definedName name=\"rate\" localSheetId=\"1\">0.1</definedName>".into());
    b.names_raw.push("<definedName name=\"gone\">OFFSET(one!$A$1,0,0)</definedName>".into());
    b.remove_sheet(0);
    let wb = part(&save(&b, &src), "xl/workbook.xml");
    assert!(wb.contains("<definedName name=\"rate\" localSheetId=\"0\">0.1</definedName>"), "{wb}");
    assert!(wb.contains("<definedName name=\"gone\">OFFSET(#REF!,0,0)</definedName>"), "{wb}");
}

#[test]
fn an_untouched_list_of_sheets_is_written_as_it_was() {
    let src = original();
    let once = save(&read(&src), &src);
    let sheets = |b: &[u8]| {
        let s = part(b, "xl/workbook.xml");
        s[s.find("<sheets").unwrap()..s.find("</sheets>").unwrap()].to_string()
    };
    assert_eq!(sheets(&src), sheets(&once));
}

fn names_of(bytes: &[u8]) -> Vec<String> {
    let z = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    z.file_names().map(|s| s.to_string()).collect()
}

fn with_shape(s: &mut Sheet) {
    s.shapes_new.push(book::SheetShape { kind: "rect".into(), width_px: 50.0, height_px: 20.0, ..Default::default() });
}

#[test]
fn the_drawing_of_a_removed_sheet_goes_with_it() {
    let mut b = read(&original());
    with_shape(&mut b.sheets[0]);
    with_shape(&mut b.sheets[1]);
    let src = save(&b, &original());
    let drawings = |v: &[u8]| {
        let mut d: Vec<String> = names_of(v).into_iter().filter(|n| n.starts_with("xl/drawings/drawing")).collect();
        d.sort();
        d
    };
    assert_eq!(drawings(&src).len(), 2);
    let mut b = read(&src);
    b.remove_sheet(0);
    let saved = save(&b, &src);
    assert_eq!(drawings(&saved), ["xl/drawings/drawingC2.xml"]);
    let ct = part(&saved, "[Content_Types].xml");
    assert!(!ct.contains("drawingC1.xml") && ct.contains("drawingC2.xml"), "{ct}");
    assert_eq!(read(&saved).sheets[0].shapes_new.len(), 1);
}

#[test]
fn a_new_sheet_with_a_drawing_does_not_write_over_that_of_a_moved_one() {
    let mut b = read(&original());
    with_shape(&mut b.sheets[0]);
    let src = save(&b, &original());
    let mut b = read(&src);
    let mut s = Sheet::new("new");
    with_shape(&mut s);
    with_shape(&mut s);
    b.sheets.insert(0, s);
    b.number_sheets();
    let saved = save(&b, &src);
    let mut names = names_of(&saved);
    let n = names.len();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), n, "a part is written twice");
    let back = read(&saved);
    assert_eq!([back.sheets[0].shapes_new.len(), back.sheets[1].shapes_new.len()], [2, 1]);
}

#[test]
fn a_copied_sheet_has_its_own_tables_and_drawings() {
    let mut b = read(&original());
    with_shape(&mut b.sheets[0]);
    b.sheets[0].tables.push(book::TableDef { name: "T".into(), a: p("A1"), b: p("A3"), ..Default::default() });
    let src = save(&b, &original());
    let mut b = read(&src);
    let copy = b.copy_of_sheet(0, "copy");
    b.sheets.push(copy);
    b.number_sheets();
    let back = read(&save(&b, &src));
    let last = back.sheets.last().unwrap();
    assert_eq!((last.name.as_str(), last.shapes_new.len(), last.tables[0].name.as_str()), ("copy", 1, "T_1"));
}

/// The sheet on show (`activeTab`) is counted by place; a workbook.xml with a namespace prefix
/// (the Open XML SDK writes one) gets its sheets too
#[test]
fn the_sheet_on_show_follows_and_a_prefix_is_kept() {
    let src = original();
    let edit = |from: &str, f: &dyn Fn(String) -> String| {
        use std::io::{Read, Write};
        let mut z = zip::ZipArchive::new(Cursor::new(&src)).unwrap();
        let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for i in 0..z.len() {
            let mut e = z.by_index(i).unwrap();
            let name = e.name().to_string();
            let mut s = Vec::new();
            e.read_to_end(&mut s).unwrap();
            if name == from {
                s = f(String::from_utf8(s).unwrap()).into_bytes();
            }
            w.start_file(name, zip::write::FileOptions::<()>::default()).unwrap();
            w.write_all(&s).unwrap();
        }
        w.finish().unwrap().into_inner()
    };
    let active = edit("xl/workbook.xml", &|s| s.replace("<sheets>", "<bookViews><workbookView activeTab=\"2\" firstSheet=\"1\"/></bookViews><sheets>"));
    let mut b = read(&active);
    b.remove_sheet(0);
    let wb = part(&save(&b, &active), "xl/workbook.xml");
    assert!(wb.contains("<workbookView activeTab=\"1\"/>"), "{wb}");
    let prefixed = edit("xl/workbook.xml", &|s| {
        s.replace("<workbook xmlns=", "<x:workbook xmlns:x=")
            .replace("</workbook>", "</x:workbook>")
            .replace("<sheet", "<x:sheet")
            .replace("</sheet", "</x:sheet")
    });
    let mut b = read(&prefixed);
    b.sheets.push(Sheet::new("four"));
    let saved = save(&b, &prefixed);
    assert_eq!(read(&saved).sheets.len(), 4, "{}", part(&saved, "xl/workbook.xml"));
}

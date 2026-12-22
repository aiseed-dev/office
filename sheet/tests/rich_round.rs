//! Rich text of a cell (a part of the text bold, underlined, coloured) goes through an xlsx:
//! `<si><r><rPr>` of the shared strings (ECMA-376 18.4.4, 18.4.7).
use book::{Book, Cell, Pos, RichRun};
use sheet::xlsx;

fn p(a1: &str) -> Pos {
    Pos::parse(a1).unwrap()
}

fn rich_book() -> Book {
    let mut b = Book::new();
    let s = &mut b.sheets[0];
    s.set(p("A1"), Cell::input("abcdef"));
    s.set(p("A2"), Cell::input("plain"));
    s.rich_runs.insert(
        p("A1"),
        vec![
            RichRun { text: "abcd".into(), ..Default::default() },
            RichRun { text: "ef".into(), bold: Some(true), underline: Some(true), strike: Some(true), color: Some("FF0000".into()), size_pt: Some(14.0), ..Default::default() },
        ],
    );
    b
}

fn write_bytes(b: &Book, original: Option<&[u8]>) -> Vec<u8> {
    let mut buf = std::io::Cursor::new(Vec::new());
    match original {
        Some(o) => xlsx::write_with(b, Some(std::io::Cursor::new(o.to_vec())), &mut buf).expect("write"),
        None => xlsx::write(b, &mut buf).expect("write"),
    }
    buf.into_inner()
}

fn part(bytes: &[u8], name: &str) -> String {
    use std::io::Read;
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut s = String::new();
    z.by_name(name).unwrap().read_to_string(&mut s).unwrap();
    s
}

#[test]
fn the_runs_of_a_cell_are_written_and_read_back() {
    let b = rich_book();
    let bytes = write_bytes(&b, None);
    let sst = part(&bytes, "xl/sharedStrings.xml");
    assert!(sst.contains("<r><rPr>"), "no runs in {sst}");
    assert!(sst.contains("<strike/>") && sst.contains("<u/>") && sst.contains("<b/>"), "{sst}");
    assert!(!sst.contains("**"), "{sst}");
    let (back, _) = xlsx::read(std::io::Cursor::new(bytes)).unwrap();
    let runs = &back.sheets[0].rich_runs[&p("A1")];
    assert_eq!(runs.iter().map(|r| r.text.as_str()).collect::<String>(), "abcdef");
    let ef = runs.iter().find(|r| r.text == "ef").expect("a run ef");
    assert_eq!((ef.bold, ef.underline, ef.strike, ef.color.as_deref(), ef.size_pt), (Some(true), Some(true), Some(true), Some("FF0000"), Some(14.0)));
    let abcd = runs.iter().find(|r| r.text == "abcd").expect("a run abcd");
    assert_eq!((abcd.bold, abcd.underline), (None, None));
    assert!(abcd.size_pt.is_some() && abcd.font.is_some(), "the plain part is written out with the font and the size of the cell");
    assert!(back.sheets[0].rich_runs.get(&p("A2")).is_none(), "a plain cell has no runs");
}

#[test]
fn a_file_with_rich_text_saved_again_keeps_its_runs_and_its_strings() {
    let b = rich_book();
    let first = write_bytes(&b, None);
    let (back, _) = xlsx::read(std::io::Cursor::new(first.clone())).unwrap();
    // Opened and saved with no edit: the shared strings are the ones of the file
    let second = write_bytes(&back, Some(&first));
    assert_eq!(part(&first, "xl/sharedStrings.xml"), part(&second, "xl/sharedStrings.xml"));
    // The text of the cell edited, the runs removed: the cell is plain again
    let mut edited = back.clone();
    edited.sheets[0].set(p("A1"), Cell::input("abcdefg"));
    edited.sheets[0].rich_runs.remove(&p("A1"));
    let third = write_bytes(&edited, Some(&first));
    assert!(!part(&third, "xl/sharedStrings.xml").contains("<r>"));
}

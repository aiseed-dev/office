//! A large-table sheet is saved as ordinary cells: xlsx, ods and `.sheet.adoc`.
//!
//! Each test writes a book that has a large-table sheet and the same book
//! built from cells from the start, reads both back, and compares them.

use book::{Book, Cell, CellFormat, Pos, Sheet, TableDef, Value};
use book::calc::recalc_all;
use book::datatable::DataTable;

fn t(s: &str) -> Value {
    Value::Text(s.into())
}
fn n(x: f64) -> Value {
    Value::Number(x)
}
fn p(a1: &str) -> Pos {
    Pos::parse(a1).unwrap()
}

const NAMES: [&str; 4] = ["品名", "金額", "日付", "済"];

fn rows() -> Vec<Vec<Value>> {
    vec![
        vec![t("りんご"), n(100.0), n(46000.0), Value::Bool(true)],
        vec![t("みかん"), Value::Empty, n(46001.0), Value::Bool(false)],
        vec![t("りんご"), n(300.5), n(46002.0), Value::Empty],
        vec![Value::Empty, n(400.0), Value::Empty, Value::Bool(true)],
    ]
}

fn date_format() -> CellFormat {
    CellFormat { number_format: Some("yyyy/m/d".into()), ..Default::default() }
}

fn summary() -> Sheet {
    let mut s = Sheet::new("集計");
    s.set(p("A1"), Cell::input("=SUM(売上[金額])"));
    s.set(p("A2"), Cell::input("=COUNTA(売上[品名])"));
    s
}

/// The book with a large-table sheet
fn with_data() -> Book {
    let mut b = Book::new();
    b.sheets[0] = summary();
    let mut big = Sheet::new("売上");
    let mut d = DataTable::from_rows(NAMES, &rows()).unwrap();
    d.set_format(2, date_format()).unwrap();
    big.set_data(d);
    assert!(big.cells.is_empty());
    b.sheets.push(big);
    b
}

/// The same book made of cells
fn with_cells() -> Book {
    let mut b = Book::new();
    b.sheets[0] = summary();
    let mut s = Sheet::new("売上");
    for (c, name) in NAMES.iter().enumerate() {
        s.set(Pos::new(0, c as u32), Cell::input(name));
    }
    for (r, row) in rows().into_iter().enumerate() {
        for (c, v) in row.into_iter().enumerate() {
            // An empty place of the date column keeps the column's format
            let fmt = if c == 2 { date_format() } else { CellFormat::default() };
            if v.is_empty() && fmt.is_plain() {
                continue;
            }
            s.set(Pos::new(r as u32 + 1, c as u32), Cell { formula: None, value: v, fmt });
        }
    }
    s.tables.push(TableDef {
        name: "売上".into(),
        style: Some(String::new()),
        a: Pos::new(0, 0),
        b: Pos::new(4, 3),
        header: true,
        banded_rows: false,
        filter: false,
        ..Default::default()
    });
    b.sheets.push(s);
    b
}

/// What a sheet holds: value, number format and formula of each place
fn look(s: &Sheet) -> Vec<(Pos, Value, Option<String>, Option<String>)> {
    let (rows, cols) = s.extent();
    let mut v = Vec::new();
    for r in 0..rows {
        for c in 0..cols {
            let at = Pos::new(r, c);
            let cell = s.cell_view(at);
            let (f, nf) = cell.map(|c| (c.formula, c.fmt.number_format)).unwrap_or((None, None));
            let val = s.value(at);
            if !val.is_empty() || f.is_some() {
                v.push((at, val, nf, f));
            }
        }
    }
    v
}

fn tables(s: &Sheet) -> Vec<(String, Pos, Pos, bool)> {
    s.tables.iter().map(|t| (t.name.clone(), t.a, t.b, t.header)).collect()
}

fn assert_same(a: &Book, b: &Book) {
    assert_eq!(a.sheets.len(), b.sheets.len());
    for (x, y) in a.sheets.iter().zip(&b.sheets) {
        assert_eq!(x.name, y.name);
        assert_eq!(look(x), look(y), "sheet {}", x.name);
        assert_eq!(tables(x), tables(y), "tables of {}", x.name);
    }
}

fn through_xlsx(b: &Book) -> Book {
    let mut buf = std::io::Cursor::new(Vec::new());
    sheet::xlsx::write(b, &mut buf).expect("write");
    buf.set_position(0);
    let (mut back, _) = sheet::xlsx::read(buf).expect("read");
    recalc_all(&mut back);
    back
}

fn through_ods(b: &Book) -> Book {
    let (bytes, _) = sheet::ods::write(b);
    let (mut back, _) = sheet::ods::read(std::io::Cursor::new(bytes)).expect("read");
    recalc_all(&mut back);
    back
}

#[test]
fn a_large_table_sheet_is_saved_as_xlsx_like_cells() {
    let mut data = with_data();
    let mut cells = with_cells();
    recalc_all(&mut data);
    recalc_all(&mut cells);
    let from_data = through_xlsx(&data);
    let from_cells = through_xlsx(&cells);
    assert_same(&from_data, &from_cells);
    // Read again, it is an ordinary sheet with the header, the values and the format
    let big = &from_data.sheets[1];
    assert!(big.data.is_none());
    assert_eq!(big.value(p("A1")), t("品名"));
    assert_eq!(big.value(p("B4")), n(300.5));
    assert_eq!(big.cell_view(p("C2")).unwrap().fmt.number_format.as_deref(), Some("yyyy/m/d"));
    assert_eq!(big.value(p("D3")), Value::Bool(false));
    assert_eq!(big.value(p("B3")), Value::Empty);
    assert_eq!(from_data.sheets[0].value(p("A1")), n(800.5));
    assert_eq!(from_data.sheets[0].value(p("A2")), n(3.0));
    assert_eq!(tables(big), vec![("売上".to_string(), p("A1"), p("D5"), true)]);
}

#[test]
fn a_large_table_sheet_is_saved_as_ods_like_cells() {
    let mut data = with_data();
    let mut cells = with_cells();
    recalc_all(&mut data);
    recalc_all(&mut cells);
    let from_data = through_ods(&data);
    let from_cells = through_ods(&cells);
    assert_same(&from_data, &from_cells);
    let big = &from_data.sheets[1];
    assert!(big.data.is_none());
    assert_eq!(big.value(p("B4")), n(300.5));
    assert_eq!(big.value(p("D2")), Value::Bool(true));
    assert!(big.cell_view(p("C2")).unwrap().fmt.number_format.is_some());
    // The formula has the result it has from cells (a table name in a formula is
    // not read from ods yet, so that result is an error for both)
    assert_eq!(from_data.sheets[0].value(p("A1")), from_cells.sheets[0].value(p("A1")));
}

#[test]
fn a_large_table_sheet_is_saved_as_adoc_like_cells() {
    let data = with_data();
    let cells = with_cells();
    let a = typeset::book_adoc::write(&data);
    let b = typeset::book_adoc::write(&cells);
    assert_eq!(a, b);
    let (mut back, _) = typeset::book_adoc::parse(&a).expect("read");
    recalc_all(&mut back);
    let big = back.sheets.iter().find(|s| s.name == "売上").expect("sheet");
    assert!(big.data.is_none());
    assert_eq!(big.value(p("A1")), t("品名"));
    assert_eq!(big.value(p("B4")), n(300.5));
    assert_eq!(big.value(p("D3")), Value::Bool(false));
    assert_eq!(back.sheets[0].value(p("A1")), n(800.5));
    // The look is made from the column formats
    let look = typeset::booktmpl::from_book(&data);
    let from_cells = typeset::booktmpl::from_book(&cells);
    assert_eq!(look, from_cells);
}

#[test]
fn the_book_itself_keeps_its_table_after_saving() {
    let data = with_data();
    let _ = through_xlsx(&data);
    let _ = through_ods(&data);
    let _ = typeset::book_adoc::write(&data);
    assert!(data.sheets[1].data.is_some());
    assert!(data.sheets[1].cells.is_empty());
}

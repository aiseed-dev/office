//! A text document with a `table::` line (a table kept in another file, step 9 of
//! docs/design/large-table.ja.adoc) is written as docx without a table that has no rows.

#[test]
fn a_document_with_a_table_macro_line_is_written_as_docx() {
    let src = "前です。\n\n.売上\ntable::a.parquet[]\n\n後です。\n";
    let d = typeset::adoc::parse(src).unwrap();
    assert_eq!(typeset::adoc::write(&d), src);
    let mut out = Vec::new();
    ooxml::write(&d, std::io::Cursor::new(&mut out)).expect("write");
    let (d2, _) = ooxml::read(std::io::Cursor::new(out)).expect("read");
    assert!(d2.blocks.iter().all(|b| matches!(b, typeset::Block::Para(_))), "a table without rows was written");
    let text: String = d2.paragraphs().flat_map(|p| p.runs.iter().map(|r| r.text.clone())).collect();
    assert!(text.contains("前です。") && text.contains("後です。"));
}

/// Once the rows are filled in (`typeset::fill_external_tables`), the docx has them as an ordinary
/// table: the rows the screen shows and the line that says how many are left out.
#[test]
fn a_filled_table_is_written_as_an_ordinary_table() {
    use book::{ColumnSpec, ColumnValues, DataTable};
    let src = "前です。\n\ntable::a.parquet[rows=3]\n\n後です。\n";
    let mut d = typeset::adoc::parse(src).unwrap();
    let data = DataTable::from_columns(vec![
        ColumnSpec::new("品名", ColumnValues::Text((0..10).map(|i| Some(format!("品{i}"))).collect())),
        ColumnSpec::new("数量", ColumnValues::Number((0..10).map(|i| Some(i as f64)).collect())),
    ])
    .unwrap();
    let data = std::sync::Arc::new(data);
    typeset::fill_external_tables(&mut d, |_| Ok(data.clone()));
    // The text is still the line
    assert_eq!(typeset::adoc::write(&d), src);
    let mut out = Vec::new();
    ooxml::write(&d, std::io::Cursor::new(&mut out)).expect("write");
    let (d2, _) = ooxml::read(std::io::Cursor::new(out)).expect("read");
    let t = d2.tables().next().expect("the table is written");
    // header, 3 rows, the line
    assert_eq!(t.rows.len(), 5);
    let text = |c: &typeset::Cellbox| -> String {
        c.paragraphs.iter().flat_map(|p| p.runs.iter().map(|r| r.text.clone())).collect()
    };
    assert_eq!(text(&t.rows[0][0]), "品名");
    assert_eq!(text(&t.rows[3][0]), "品2");
    assert_eq!(text(&t.rows[4][0]), "全 10 行のうち 3 行を表示しています");
    assert!(t.external.is_none(), "a docx table is an ordinary table");
}

/// The title of a table is written as a paragraph just before the table
#[test]
fn the_title_of_a_table_is_written_as_a_paragraph_before_it() {
    let d = typeset::adoc::parse("前です。\n\n.売上\n|===\n|あ |い\n\n|う |え\n|===\n\n後です。\n").unwrap();
    let mut out = Vec::new();
    ooxml::write(&d, std::io::Cursor::new(&mut out)).expect("write");
    let (d2, _) = ooxml::read(std::io::Cursor::new(out)).expect("read");
    let kinds: Vec<String> = d2.blocks.iter().map(|b| match b {
        typeset::Block::Para(p) => p.runs.iter().map(|r| r.text.as_str()).collect(),
        typeset::Block::Table(_) => "<table>".to_string(),
    }).collect();
    assert_eq!(kinds, ["前です。", "売上", "<table>", "後です。"]);
}

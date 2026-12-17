//! A text document with a `table::` line (a table kept in another file, step 9 of
//! docs/sekkei/ookii-hyou.ja.adoc) is written as docx without a table that has no rows.

#[test]
fn a_document_with_a_table_macro_line_is_written_as_docx() {
    let src = "前です。\n\n.売上\ntable::a.parquet[]\n\n後です。\n";
    let d = kumihan::adoc::parse(src).unwrap();
    assert_eq!(kumihan::adoc::write(&d), src);
    let mut out = Vec::new();
    ooxml::write(&d, std::io::Cursor::new(&mut out)).expect("write");
    let (d2, _) = ooxml::read(std::io::Cursor::new(out)).expect("read");
    assert!(d2.blocks.iter().all(|b| matches!(b, kumihan::Block::Para(_))), "a table without rows was written");
    let text: String = d2.paragraphs().flat_map(|p| p.runs.iter().map(|r| r.text.clone())).collect();
    assert!(text.contains("前です。") && text.contains("後です。"));
}

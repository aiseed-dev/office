//! Tests of the table kept in columns and of the large-table sheet.

use super::*;
use crate::calc::{recalc_all, recalc_book};

fn t(s: &str) -> Value {
    Value::Text(s.into())
}
fn n(x: f64) -> Value {
    Value::Number(x)
}
fn p(a1: &str) -> Pos {
    Pos::parse(a1).unwrap()
}

/// 4 rows: 品名 (text), 金額 (number, one empty), 日付 (number, date format), 済 (logical)
fn sample() -> DataTable {
    let mut d = DataTable::from_rows(
        ["品名", "金額", "日付", "済"],
        &[
            vec![t("りんご"), n(100.0), n(46000.0), Value::Bool(true)],
            vec![t("みかん"), Value::Empty, n(46001.0), Value::Bool(false)],
            vec![t("りんご"), n(300.0), n(46002.0), Value::Empty],
            vec![Value::Empty, n(400.0), Value::Empty, Value::Bool(true)],
        ],
    )
    .unwrap();
    d.set_format(2, CellFormat { number_format: Some("yyyy/m/d".into()), ..Default::default() }).unwrap();
    d
}

fn data_sheet(name: &str) -> Sheet {
    let mut s = Sheet::new(name);
    s.set_data(sample());
    s
}

// ---- the type

#[test]
fn a_table_reads_back_what_it_was_built_from() {
    let d = sample();
    assert_eq!((d.rows(), d.cols()), (4, 4));
    assert_eq!(d.name(1), Some("金額"));
    assert_eq!(d.name(9), None);
    assert_eq!(d.kind(0), Some(ColumnKind::Text));
    assert_eq!(d.kind(1), Some(ColumnKind::Number));
    assert_eq!(d.kind(3), Some(ColumnKind::Logical));
    assert_eq!(d.value(0, 0), t("りんご"));
    assert_eq!(d.value(1, 1), Value::Empty);
    assert_eq!(d.value(1, 3), Value::Bool(false));
    assert_eq!(d.value(99, 0), Value::Empty);
    assert_eq!(d.col_index("日付"), Some(2));
    assert_eq!(d.format(2).unwrap().number_format.as_deref(), Some("yyyy/m/d"));
    // The text that repeats is kept once
    assert!(d.heap_bytes() > 0);
}

#[test]
fn a_column_that_is_all_empty_is_text() {
    let d = DataTable::from_rows(["a"], &[vec![Value::Empty], vec![Value::Empty]]).unwrap();
    assert_eq!(d.kind(0), Some(ColumnKind::Text));
    assert_eq!(d.rows(), 2);
}

#[test]
fn constructors_refuse_with_the_place() {
    let e = |r: Result<DataTable, String>| r.err().unwrap();
    assert_eq!(e(DataTable::from_rows(Vec::<String>::new(), &[])), "列が 1 つもありません。");
    assert_eq!(e(DataTable::from_columns(vec![])), "列が 1 つもありません。");
    assert_eq!(e(DataTable::from_rows(["a", ""], &[])), "2 番目の列の名前が空です。");
    assert_eq!(e(DataTable::from_rows(["a", "b", "a"], &[])), "列の名前「a」が、1 番目と 3 番目で重複しています。");
    assert_eq!(
        e(DataTable::from_rows(["a", "b"], &[vec![n(1.0)]])),
        "1 行目は 1 列ですが、列の名前は 2 個です。"
    );
    assert_eq!(
        e(DataTable::from_rows(["金額"], &[vec![Value::Empty], vec![n(1.0)], vec![t("あ")]])),
        "列「金額」の 3 行目は文字列ですが、この列は 2 行目から数値です。1 つの列には、1 種類の値だけを入れられます。"
    );
    assert_eq!(
        e(DataTable::from_rows(["a"], &[vec![t("x")], vec![Value::Bool(true)]])),
        "列「a」の 2 行目は論理値ですが、この列は 1 行目から文字列です。1 つの列には、1 種類の値だけを入れられます。"
    );
    assert_eq!(
        e(DataTable::from_rows(["a"], &[vec![Value::Error("#N/A".into())]])),
        "列「a」の 1 行目はエラー値(#N/A)なので、大きな表には入れられません。"
    );
    assert_eq!(
        e(DataTable::from_rows(["a"], &[vec![n(f64::NAN)]])),
        "列「a」の 1 行目は数値として扱えない値なので、大きな表には入れられません。"
    );
    assert_eq!(
        e(DataTable::from_rows(["a"], &[vec![Value::Zoned { unix: 0.0, serial: 0.0, zone: "UTC".into() }]])),
        "列「a」の 1 行目は時間帯つきの時刻なので、大きな表には入れられません。"
    );
    let short = vec![
        ColumnSpec::new("a", ColumnValues::Number(vec![Some(1.0), None])),
        ColumnSpec::new("b", ColumnValues::Text(vec![None])),
    ];
    assert_eq!(
        e(DataTable::from_columns(short)),
        "列「b」は 1 行ですが、列「a」は 2 行です。列の行数をそろえてください。"
    );
    assert_eq!(
        e(DataTable::from_columns(vec![ColumnSpec::new("a", ColumnValues::Number(vec![Some(f64::NAN)]))])),
        "列「a」の 1 行目は、数値として扱えない値です。"
    );
    // From typed columns: it works, and a date column keeps its format
    let ok = DataTable::from_columns(vec![
        ColumnSpec::new("a", ColumnValues::Number(vec![Some(1.0), None])),
        ColumnSpec::new("b", ColumnValues::Logical(vec![None, Some(true)])),
    ])
    .unwrap();
    assert_eq!(ok.value(0, 0), n(1.0));
    assert_eq!(ok.value(1, 1), Value::Bool(true));
}

#[test]
fn writes_are_checked() {
    let mut d = sample();
    d.set(1, 1, &n(250.0)).unwrap();
    assert_eq!(d.value(1, 1), n(250.0));
    // Empty always fits
    d.set(1, 1, &Value::Empty).unwrap();
    assert_eq!(d.value(1, 1), Value::Empty);
    d.set(0, 0, &t("")).unwrap();
    assert_eq!(d.value(0, 0), t(""));
    assert_eq!(d.set(0, 1, &t("あ")).unwrap_err(), "列「金額」は数値の列なので、文字列は入れられません。");
    assert_eq!(d.set(0, 0, &n(1.0)).unwrap_err(), "列「品名」は文字列の列なので、数値は入れられません。");
    assert_eq!(d.set(0, 3, &n(1.0)).unwrap_err(), "列「済」は論理値の列なので、数値は入れられません。");
    assert_eq!(d.set(0, 1, &Value::Error("#N/A".into())).unwrap_err(), "列「金額」には、エラー値(#N/A)は入れられません。");
    assert_eq!(d.set(0, 1, &n(f64::NAN)).unwrap_err(), "列「金額」には、数値として扱えない値は入れられません。");
    assert_eq!(
        d.set(4, 0, &t("x")).unwrap_err(),
        "データの 5 行目、1 列目は、表の外です(表は 4 行 × 4 列です)。"
    );
    assert_eq!(d.value(0, 1), n(100.0), "a refused write changes nothing");

    // Rename
    d.rename_col(0, "商品").unwrap();
    assert_eq!(d.name(0), Some("商品"));
    d.rename_col(0, "商品").unwrap();
    assert_eq!(d.rename_col(0, "").unwrap_err(), "列の名前が空です。");
    assert_eq!(d.rename_col(0, "金額").unwrap_err(), "列の名前「金額」は、2 列目と重複します。");
    assert_eq!(d.rename_col(9, "x").unwrap_err(), "10 列目は、表の外です(表は 4 列です)。");

    // Rows
    d.insert_rows(1, 2).unwrap();
    assert_eq!((d.rows(), d.value(1, 0), d.value(3, 0)), (6, Value::Empty, t("みかん")));
    d.insert_rows(6, 1).unwrap();
    assert_eq!(d.rows(), 7);
    assert_eq!(d.insert_rows(8, 1).unwrap_err(), "データの 9 行目は、表の外です(表は 7 行です)。");
    d.delete_rows(1, 2).unwrap();
    assert_eq!(d.value(1, 0), t("みかん"));
    assert_eq!(
        d.delete_rows(5, 3).unwrap_err(),
        "データの 6 行目から 3 行は削除できません(表は 5 行です)。"
    );
    d.delete_rows(4, 1).unwrap();
    assert_eq!(d.rows(), 4);

    // Columns
    d.insert_col(1, "数量", ColumnKind::Number).unwrap();
    assert_eq!((d.cols(), d.name(1), d.value(0, 1)), (5, Some("数量"), Value::Empty));
    d.set(0, 1, &n(3.0)).unwrap();
    assert_eq!(d.insert_col(1, "数量", ColumnKind::Text).unwrap_err(), "列の名前「数量」は、2 列目と重複します。");
    assert_eq!(d.insert_col(1, "", ColumnKind::Text).unwrap_err(), "列の名前が空です。");
    assert_eq!(d.insert_col(9, "z", ColumnKind::Text).unwrap_err(), "10 列目は、表の外です(表は 5 列です)。");
    d.delete_col(1).unwrap();
    assert_eq!((d.cols(), d.name(1)), (4, Some("金額")));
    assert_eq!(d.delete_col(9).unwrap_err(), "10 列目は、表の外です(表は 4 列です)。");
    let mut one = DataTable::from_rows(["a"], &[]).unwrap();
    assert_eq!(one.delete_col(0).unwrap_err(), "最後の列は削除できません。");
    assert_eq!(d.set_format(9, CellFormat::default()).unwrap_err(), "10 列目は、表の外です(表は 4 列です)。");
}

// ---- the sheet

#[test]
fn a_large_table_sheet_answers_from_the_table() {
    let s = data_sheet("売上");
    assert_eq!(s.extent(), (5, 4));
    assert_eq!(s.print_extent(), (5, 4));
    assert_eq!(s.size(), (5, 4));
    assert_eq!(s.value(p("A1")), t("品名"));
    assert_eq!(s.value(p("B2")), n(100.0));
    assert_eq!(s.value(p("B3")), Value::Empty);
    assert_eq!(s.value(p("D3")), Value::Bool(false));
    assert_eq!(s.value(p("A9")), Value::Empty);
    assert_eq!(s.value(p("E1")), Value::Empty);
    assert!(s.cells.is_empty());
    // The format of the column, a plain header
    let c = s.cell_view(p("C2")).unwrap();
    assert_eq!(c.value, n(46000.0));
    assert_eq!(c.fmt.number_format.as_deref(), Some("yyyy/m/d"));
    assert!(c.formula.is_none());
    assert!(s.cell_view(p("C1")).unwrap().fmt.is_plain());
    assert_eq!(s.cell_view(p("A1")).unwrap().value, t("品名"));
    // A place that holds nothing (plain format) is None, as on an ordinary sheet
    assert!(s.cell_view(p("B3")).is_none());
    assert!(s.cell_view(p("A9")).is_none());
    // On an ordinary sheet it is a clone
    let mut o = Sheet::new("o");
    o.set(p("A1"), Cell::input("5"));
    assert_eq!(o.cell_view(p("A1")).unwrap().value, n(5.0));
    assert!(o.cell_view(p("A2")).is_none());
}

#[test]
fn set_goes_into_the_table_and_never_into_cells() {
    let mut s = data_sheet("売上");
    s.set(p("B2"), Cell::input("999"));
    assert_eq!(s.value(p("B2")), n(999.0));
    // A value of another kind is dropped
    s.set(p("B2"), Cell::input("あ"));
    assert_eq!(s.value(p("B2")), n(999.0));
    // A formula is dropped
    s.set(p("B2"), Cell::input("=1+1"));
    assert_eq!(s.value(p("B2")), n(999.0));
    // Outside the table
    s.set(p("F9"), Cell::input("1"));
    s.set(p("A9"), Cell::input("1"));
    s.set(p("E1"), Cell::input("見出し"));
    assert!(s.cells.is_empty());
    assert_eq!(s.extent(), (5, 4));
    // A text on row 0 renames the column
    s.set(p("B1"), Cell::input("売上額"));
    assert_eq!(s.value(p("B1")), t("売上額"));
    // The cell's own format is not kept
    s.set(p("A2"), Cell { value: t("ばなな"), fmt: CellFormat { bold: true, ..Default::default() }, formula: None });
    assert_eq!(s.value(p("A2")), t("ばなな"));
    assert!(s.cell_view(p("A2")).unwrap().fmt.is_plain());
    // Clearing a cell
    s.set(p("A2"), Cell::default());
    assert_eq!(s.value(p("A2")), Value::Empty);
    assert!(s.cells.is_empty());
}

#[test]
fn set_checked_says_why() {
    let mut s = data_sheet("売上");
    assert!(s.set_checked(p("B2"), Cell::input("1")).is_ok());
    assert_eq!(
        s.set_checked(p("B2"), Cell::input("あ")).unwrap_err(),
        "セル B2 に値を入れられません。列「金額」は数値の列なので、文字列は入れられません。"
    );
    assert_eq!(
        s.set_checked(p("B2"), Cell::input("=1+1")).unwrap_err(),
        "セル B2 に数式は入れられません。大きな表のシートには、値だけを入れられます。"
    );
    assert_eq!(
        s.set_checked(p("F2"), Cell::input("1")).unwrap_err(),
        "セル F2 は、大きな表の外です。このシートは、1 行目の見出しと、その下の 4 行 × 4 列のデータだけを持ちます。"
    );
    assert_eq!(
        s.set_checked(p("A6"), Cell::input("1")).unwrap_err(),
        "セル A6 は、大きな表の外です。このシートは、1 行目の見出しと、その下の 4 行 × 4 列のデータだけを持ちます。"
    );
    assert_eq!(
        s.set_checked(p("A1"), Cell::input("3")).unwrap_err(),
        "セル A1 は見出しです。見出しには、文字列を入力してください。"
    );
    assert_eq!(
        s.set_checked(p("A1"), Cell::input("金額")).unwrap_err(),
        "列の名前「金額」は、2 列目と重複します。"
    );
    assert_eq!(s.set_checked(p("A1"), Cell::default()).unwrap_err(), "セル A1 は見出しです。見出しには、文字列を入力してください。");
    // An ordinary sheet never refuses
    let mut o = Sheet::new("o");
    assert!(o.set_checked(p("A1"), Cell::input("=1")).is_ok());
    assert!(s.cells.is_empty());
}

#[test]
fn the_table_definition_stays_in_step() {
    let mut s = data_sheet("売上");
    let def = |s: &Sheet| (s.tables.len(), s.tables[0].name.clone(), s.tables[0].a, s.tables[0].b, s.tables[0].header, s.tables[0].totals);
    assert_eq!(def(&s), (1, "売上".into(), p("A1"), p("D5"), true, false));
    s.insert_row(2);
    assert_eq!(def(&s).3, p("D6"));
    assert_eq!(s.value(p("A3")), Value::Empty);
    assert_eq!(s.value(p("A4")), t("みかん"));
    s.remove_row(2);
    assert_eq!(def(&s).3, p("D5"));
    assert_eq!(s.value(p("A3")), t("みかん"));
    // The header row cannot be inserted before or deleted
    s.insert_row(0);
    s.remove_row(0);
    assert_eq!(def(&s).3, p("D5"));
    assert_eq!(s.value(p("A1")), t("品名"));
    s.insert_col(1);
    assert_eq!(def(&s).3, p("E5"));
    assert_eq!(s.value(p("B1")), t("列1"));
    assert_eq!(s.value(p("C1")), t("金額"));
    s.remove_col(1);
    assert_eq!(def(&s).3, p("D5"));
    assert_eq!(s.value(p("B1")), t("金額"));
    s.edit_data(|d| d.insert_rows(4, 3)).unwrap();
    assert_eq!(def(&s).3, p("D8"));
    s.edit_data(|d| d.delete_rows(0, 7)).unwrap();
    assert_eq!(def(&s).3, p("D1"));
    s.edit_data(|d| d.insert_col(4, "備考", ColumnKind::Text)).unwrap();
    assert_eq!(def(&s).3, p("E1"));
    // A rename of the sheet
    s.rename("注文");
    assert_eq!(def(&s).1, "注文");
    assert_eq!(s.name, "注文");
    // The cells are still empty
    assert!(s.cells.is_empty());
    // A failing edit leaves the table as it was
    assert!(s.edit_data(|d| d.delete_col(9)).is_err());
    assert_eq!(def(&s).3, p("E1"));
    // An ordinary sheet is not edited as a table
    let mut o = Sheet::new("o");
    assert_eq!(o.edit_data(|_| Ok(())).unwrap_err(), "このシートは、大きな表のシートではありません。");
    o.rename("p");
    assert!(o.tables.is_empty());
}

#[test]
fn set_data_clears_what_belongs_to_cells() {
    let mut s = Sheet::new("売上");
    s.set(p("A1"), Cell::input("x"));
    s.merges.push((p("A1"), p("B1")));
    s.links.insert(p("A1"), "http://x".into());
    s.style_of.insert(p("A1"), 3);
    s.spills.insert(p("A1"), (2, 2));
    s.col_mm.insert(0, 30.0);
    s.row_height.insert(0, 20.0);
    s.tables.push(TableDef { name: "古い".into(), ..Default::default() });
    s.set_data(sample());
    assert!(s.cells.is_empty() && s.merges.is_empty() && s.links.is_empty());
    assert!(s.style_of.is_empty() && s.spills.is_empty());
    assert_eq!(s.col_mm.get(&0), Some(&30.0), "widths stay");
    assert_eq!(s.row_height.get(&0), Some(&20.0), "heights stay");
    assert_eq!(s.tables.len(), 1);
    assert_eq!(s.tables[0].name, "売上");
}

// ---- the two conversions

fn table_shaped() -> Sheet {
    let mut s = Sheet::new("売上");
    let date = CellFormat { number_format: Some("yyyy/m/d".into()), ..Default::default() };
    for (c, h) in ["品名", "金額", "日付", "済"].iter().enumerate() {
        s.set(Pos::new(0, c as u32), Cell { formula: None, value: t(h), fmt: CellFormat::default() });
    }
    let rows: Vec<[Value; 4]> = vec![
        [t("りんご"), n(100.0), n(46000.0), Value::Bool(true)],
        [t("みかん"), Value::Empty, n(46001.0), Value::Bool(false)],
        [Value::Empty, n(300.0), Value::Empty, Value::Empty],
    ];
    for (r, row) in rows.into_iter().enumerate() {
        for (c, v) in row.into_iter().enumerate() {
            let fmt = if c == 2 { date.clone() } else { CellFormat::default() };
            s.set(Pos::new(r as u32 + 1, c as u32), Cell { formula: None, value: v, fmt });
        }
    }
    s
}

fn snapshot(s: &Sheet) -> Vec<(Pos, Option<String>, Value, CellFormat)> {
    s.cells.iter().map(|(p, c)| (*p, c.formula.clone(), c.value.clone(), c.fmt.clone())).collect()
}

#[test]
fn cells_become_a_table_and_come_back() {
    let mut s = table_shaped();
    let before = snapshot(&s);
    assert!(!before.is_empty());
    s.to_data().unwrap();
    assert!(s.cells.is_empty());
    let d = s.data.as_ref().unwrap();
    assert_eq!((d.rows(), d.cols()), (3, 4));
    assert_eq!(d.format(2).unwrap().number_format.as_deref(), Some("yyyy/m/d"));
    assert_eq!(s.value(p("B4")), n(300.0));
    assert_eq!(s.tables[0].b, p("D4"));
    s.data_to_cells();
    assert!(s.data.is_none());
    assert_eq!(snapshot(&s), before);
    // The table definition stays for the formulas that name it, and can be taken again
    assert_eq!(s.tables.len(), 1);
    s.to_data().unwrap();
    assert_eq!(s.tables.len(), 1);
}

#[test]
fn a_header_only_sheet_becomes_a_table_without_rows() {
    let mut s = Sheet::new("a");
    s.set(p("A1"), Cell::input("名前"));
    s.to_data().unwrap();
    assert_eq!(s.data.as_ref().unwrap().rows(), 0);
    assert_eq!(s.extent(), (1, 1));
    assert_eq!(s.tables[0].b, p("A1"));
}

#[test]
fn to_data_refuses_and_leaves_the_sheet_alone() {
    fn refused(mut s: Sheet) -> String {
        let before = snapshot(&s);
        let (merges, tables) = (s.merges.clone(), s.tables.len());
        let e = s.to_data().unwrap_err();
        assert!(s.data.is_none(), "{e}");
        assert_eq!(snapshot(&s), before, "{e}");
        assert_eq!((s.merges.clone(), s.tables.len()), (merges, tables), "{e}");
        e
    }
    // empty sheet, no header at A1
    assert_eq!(refused(Sheet::new("a")), "1 行目(A1 から)に、見出しがありません。見出しは、文字列で A1 から並べてください。");
    let mut s = table_shaped();
    s.set(p("A1"), Cell::input("3"));
    assert_eq!(refused(s), "1 行目(A1 から)に、見出しがありません。見出しは、文字列で A1 から並べてください。");
    // a gap in the header
    let mut s = table_shaped();
    s.set(p("C1"), Cell::default());
    assert!(refused(s).starts_with("1 行目の見出しが、C1 で途切れています。"));
    // a repeated header
    let mut s = table_shaped();
    s.set(p("C1"), Cell::input("品名"));
    assert_eq!(refused(s), "見出し「品名」が、A1 と C1 で重複しています。");
    // a merge
    let mut s = table_shaped();
    s.merges.push((p("A5"), p("B5")));
    assert_eq!(refused(s), "セルの結合があります(A5:B5)。大きな表のシートでは、セルを結合できません。");
    // a formula
    let mut s = table_shaped();
    s.set(p("B2"), Cell::input("=1+1"));
    assert_eq!(refused(s), "セル B2 に数式があります。大きな表のシートでは、数式を持てません。");
    // a mixed column
    let mut s = table_shaped();
    s.set(p("B3"), Cell::input("あ"));
    assert_eq!(
        refused(s),
        "セル B3 は文字列ですが、列「金額」は B2 から数値です。1 つの列には、1 種類の値だけを入れられます。"
    );
    // a cell outside: right of the header, and a gap
    let mut s = table_shaped();
    s.set(p("F2"), Cell::input("1"));
    assert_eq!(refused(s), "セル F2 が、見出しの右にあります。大きな表のシートは、見出しの列の外にセルを持てません。");
    let mut s = table_shaped();
    s.set(p("F1"), Cell::input("備考"));
    assert!(refused(s).starts_with("1 行目の見出しが、E1 で途切れています。"));
    // an error value
    let mut s = table_shaped();
    s.set(p("B3"), Cell { formula: None, value: Value::Error("#N/A".into()), fmt: CellFormat::default() });
    assert_eq!(refused(s), "セル B3 はエラー値(#N/A)です。大きな表のシートには入れられません。");
    // a comment, a link
    let mut s = table_shaped();
    s.links.insert(p("A2"), "http://x".into());
    assert!(refused(s).starts_with("セルにハイパーリンクがあります。"));
    // a table definition that is not this table
    let mut s = table_shaped();
    s.tables.push(TableDef { name: "別".into(), a: p("A1"), b: p("B2"), ..Default::default() });
    assert_eq!(refused(s), "テーブル「別」(A1:B2)があります。大きな表のシートは、シート全体を 1 つの表にします。");
    // already a table
    let mut s = data_sheet("売上");
    assert_eq!(s.to_data().unwrap_err(), "このシートは、すでに大きな表のシートです。");
}

#[test]
fn the_book_is_expanded_only_for_a_copy() {
    let mut b = Book::new();
    b.sheets[0] = Sheet::new("様式");
    b.sheets[0].set(p("A1"), Cell::input("x"));
    assert!(!b.has_data());
    assert!(matches!(b.expanded(), Cow::Borrowed(_)));
    let mut big = Sheet::new("売上");
    big.set_data(sample());
    b.sheets.push(big);
    assert!(b.has_data());
    let e = b.expanded();
    assert!(matches!(e, Cow::Owned(_)));
    assert!(e.sheets[1].data.is_none());
    assert_eq!(e.sheets[1].value(p("B2")), n(100.0));
    assert_eq!(e.sheets[1].cells.len(), 4 + 3 + 3 + 4 + 3, "header + the values that are there");
    assert_eq!(e.sheets[1].cell_view(p("C2")).unwrap().fmt.number_format.as_deref(), Some("yyyy/m/d"));
    assert_eq!(e.sheets[0].value(p("A1")), t("x"));
    // The book itself is as it was
    assert!(b.sheets[1].data.is_some() && b.sheets[1].cells.is_empty());
}

// ---- formulas

fn book_with_table() -> Book {
    let mut b = Book::new();
    b.sheets[0] = Sheet::new("集計");
    let mut big = Sheet::new("売上");
    big.set_data(sample());
    b.sheets.push(big);
    b
}

fn calc(b: &mut Book, formulas: &[(&str, &str)]) {
    for (a1, f) in formulas {
        b.sheets[0].set(p(a1), Cell::input(f));
    }
    recalc_all(b);
}

fn got(b: &Book, a1: &str) -> String {
    b.sheets[0].value(p(a1)).display()
}

#[test]
fn another_sheet_reads_the_table() {
    let mut b = book_with_table();
    calc(
        &mut b,
        &[
            ("A1", "=SUM(売上[金額])"),
            ("A2", "=売上!C2"),
            ("A3", "=SUM(売上!B:B)"),
            ("A4", "=VLOOKUP(\"みかん\",売上!A:C,3,FALSE)"),
            ("A5", "=COUNTA(売上[品名])"),
            ("A6", "=AVERAGE(売上[金額])"),
            ("A7", "=売上!C2=DATE(2025,12,9)"),
            ("A8", "=売上!C2<売上!C3"),
            ("A9", "=COUNT(売上[金額])"),
            ("A10", "=売上[金額]"),
            ("A11", "=SUM(売上[@金額])"),
            ("A12", "=SUM(売上[足りない])"),
            ("A13", "=SUM(無い表[金額])"),
            ("A14", "=COUNTIF(売上[済],TRUE)"),
        ],
    );
    assert_eq!(got(&b, "A1"), "800");
    assert_eq!(got(&b, "A2"), "46000");
    assert_eq!(got(&b, "A3"), "800");
    assert_eq!(got(&b, "A4"), "46001");
    assert_eq!(got(&b, "A5"), "3");
    // 100, 300, 400: the empty value is not a number
    assert_eq!(got(&b, "A6"), "266.666666666667");
    // 46000 is 2025-12-09 in the 1900 date system
    assert_eq!(got(&b, "A7"), "TRUE");
    assert_eq!(got(&b, "A8"), "TRUE");
    assert_eq!(got(&b, "A9"), "3");
    // Row 10 is below the table: no cell of the column stands in the row of the formula
    assert_eq!(got(&b, "A10"), "#VALUE!");
    // [@列] means the own sheet's table only
    assert_eq!(got(&b, "A11"), "#REF!");
    assert_eq!(got(&b, "A12"), "#REF!");
    assert_eq!(got(&b, "A13"), "#REF!");
    assert_eq!(got(&b, "A14"), "2");
    // Nothing was written into the table's sheet
    assert!(b.sheets[1].cells.is_empty());
    assert_eq!(b.sheets[1].value(p("B2")), n(100.0));
}

#[test]
fn a_table_of_the_own_sheet_wins() {
    let mut b = Book::new();
    b.sheets[0] = Sheet::new("集計");
    b.sheets[0].set(p("A1"), Cell::input("金額"));
    b.sheets[0].set(p("A2"), Cell::input("1"));
    b.sheets[0].set(p("A3"), Cell::input("2"));
    b.sheets[0].tables.push(TableDef { name: "売上".into(), a: p("A1"), b: p("A3"), ..Default::default() });
    let mut big = Sheet::new("売上");
    big.set_data(sample());
    b.sheets.push(big);
    calc(&mut b, &[("C1", "=SUM(売上[金額])")]);
    assert_eq!(got(&b, "C1"), "3");
}

#[test]
fn recalculating_a_large_table_sheet_writes_nothing() {
    let mut b = book_with_table();
    b.calc_iter = None;
    recalc_book(&mut b, 1);
    recalc_all(&mut b);
    assert!(b.sheets[1].cells.is_empty());
    assert!(b.sheets[1].spills.is_empty());
    assert_eq!(b.sheets[1].value(p("B2")), n(100.0));
}

#[cfg(feature = "polars")]
#[test]
fn a_df_on_an_ordinary_sheet_defines_a_column_of_a_large_table() {
    let mut b = book_with_table();
    calc(&mut b, &[("A1", "=df(売上[税額] = 売上[金額] * 0.1)"), ("A2", "=SUM(売上[税額])")]);
    assert_eq!(got(&b, "A1"), "売上[税額]");
    // The column is appended to the table of the other sheet, with its values
    let d = b.sheets[1].data.as_ref().unwrap();
    assert_eq!((d.rows(), d.cols()), (4, 5));
    assert_eq!(d.name(4), Some("税額"));
    assert_eq!(d.kind(4), Some(ColumnKind::Number));
    let want = [Some(10.0), None, Some(30.0), Some(40.0)];
    for (r, w) in want.iter().enumerate() {
        match (d.value(r, 4), w) {
            (Value::Number(x), Some(w)) => assert!((x - w).abs() < 1e-9, "row {r}: {x}"),
            (Value::Empty, None) => {}
            (v, w) => panic!("row {r}: {v:?} {w:?}"),
        }
    }
    // The large-table sheet still has no cells, and its table grew by a column
    assert!(b.sheets[1].cells.is_empty());
    assert_eq!(b.sheets[1].tables[0].b, p("E5"));
    // A formula on the first sheet reads the new column (after recalc_all)
    assert_eq!(got(&b, "A2"), "80");

    // Editing a value of the large table and calculating that sheet updates the column
    b.sheets[1].set_checked(p("B2"), Cell::input("1000")).unwrap();
    recalc_book(&mut b, 1);
    let d = b.sheets[1].data.as_ref().unwrap();
    assert_eq!(d.value(0, 4), Value::Number(100.0));
    assert_eq!(got(&b, "A2"), "170");
    // Calculating again changes nothing
    recalc_all(&mut b);
    assert_eq!(b.sheets[1].data.as_ref().unwrap().value(0, 4), Value::Number(100.0));
}

#[cfg(feature = "polars")]
#[test]
fn a_df_replaces_an_existing_column_of_a_large_table_and_may_change_its_kind() {
    let mut b = book_with_table();
    calc(&mut b, &[("A1", "=df(売上[品名] = 売上[金額] > 150)")]);
    let d = b.sheets[1].data.as_ref().unwrap();
    assert_eq!((d.rows(), d.cols()), (4, 4));
    assert_eq!(d.kind(0), Some(ColumnKind::Logical));
    assert_eq!(d.value(0, 0), Value::Bool(false));
    assert_eq!(d.value(2, 0), Value::Bool(true));
    assert_eq!(d.value(1, 0), Value::Empty);
}

#[cfg(feature = "polars")]
#[test]
fn a_df_looks_up_a_large_table_with_replace_strict_and_dates() {
    let mut b = book_with_table();
    b.sheets[0].set(p("A5"), Cell::input("品名"));
    b.sheets[0].set(p("B5"), Cell::input("区分"));
    b.sheets[0].set(p("A6"), Cell::input("りんご"));
    b.sheets[0].set(p("B6"), Cell::input("果物"));
    b.sheets[0].set(p("A7"), Cell::input("みかん"));
    b.sheets[0].set(p("B7"), Cell::input("柑橘"));
    b.sheets[0].tables.push(TableDef { name: "区分表".into(), a: p("A5"), b: p("B7"), header: true, ..Default::default() });
    calc(
        &mut b,
        &[
            ("D1", "=df(売上[区分] = 売上[品名].fill_null('なし').replace_strict(区分表[品名], 区分表[区分], default='他'))"),
            ("D2", "=df(売上[年] = 売上[日付].dt.year())"),
        ],
    );
    assert_eq!(got(&b, "D1"), "売上[区分]");
    let d = b.sheets[1].data.as_ref().unwrap();
    let c = d.col_index("区分").unwrap();
    assert_eq!(d.value(0, c), t("果物"));
    assert_eq!(d.value(1, c), t("柑橘"));
    assert_eq!(d.value(3, c), t("他"));
    let c = d.col_index("年").unwrap();
    assert_eq!(d.value(0, c), n(2025.0));
}

#[test]
fn a_df_cannot_define_a_column_of_an_ordinary_table_on_another_sheet() {
    let mut b = Book::new();
    b.sheets[0] = Sheet::new("集計");
    let mut other = Sheet::new("別");
    other.set(p("A1"), Cell::input("数量"));
    other.set(p("A2"), Cell::input("2"));
    other.tables.push(TableDef { name: "小".into(), a: p("A1"), b: p("A2"), header: true, ..Default::default() });
    b.sheets.push(other);
    calc(&mut b, &[("A1", "=df(小[倍] = 小[数量] * 2)")]);
    #[cfg(feature = "polars")]
    assert_eq!(
        got(&b, "A1"),
        "表 小 は別のシートにあります。df は、同じシートの表と、大きな表の列を計算できます"
    );
    assert!(!b.sheets[1].cells.contains_key(&p("B1")));
}

#[cfg(feature = "polars")]
#[test]
fn a_column_of_a_large_table_is_only_for_lookups_in_an_own_table() {
    let mut b = book_with_table();
    b.sheets[0].set(p("A1"), Cell::input("数量"));
    b.sheets[0].set(p("A2"), Cell::input("2"));
    b.sheets[0].tables.push(TableDef { name: "小".into(), a: p("A1"), b: p("A2"), header: true, ..Default::default() });
    calc(&mut b, &[("C1", "=df(小[倍] = 売上[金額] * 2)")]);
    assert!(got(&b, "C1").contains("別の表の列は"), "{}", got(&b, "C1"));
    assert!(b.sheets[1].cells.is_empty());
    assert_eq!(b.sheets[1].data.as_ref().unwrap().cols(), 4);
}

#[cfg(not(feature = "polars"))]
#[test]
fn a_df_says_when_polars_is_missing() {
    let mut b = book_with_table();
    calc(&mut b, &[("A1", "=df(売上[税額] = 売上[金額] * 0.1)")]);
    assert_eq!(got(&b, "A1"), "この版では df を計算できません(polars が入っていません)");
}

// ---- memory and time

fn vm_rss_kb() -> usize {
    let s = std::fs::read_to_string("/proc/self/status").unwrap();
    s.lines()
        .find(|l| l.starts_with("VmRSS:"))
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|v| v.parse().ok())
        .unwrap()
}

/// 100,000 rows x 10 columns: 4 text columns that repeat, 5 numbers, 1 logical.
/// Run: `cargo test --release -q -p book --lib a_large_table_costs_little_memory -- --ignored --nocapture`
#[test]
#[ignore]
fn a_large_table_costs_little_memory() {
    use std::time::Instant;
    const ROWS: usize = 100_000;
    let names = ["品名", "区分", "担当", "地域", "金額", "数量", "単価", "割合", "日付", "済"];
    let make = |r: usize, c: usize| -> Value {
        match c {
            0 => t(&format!("品目{}", r % 500)),
            1 => t(&format!("区分{}", r % 12)),
            2 => t(&format!("担当者{}", r % 80)),
            3 => t(&format!("地域{}", r % 47)),
            4 => n((r % 1000) as f64 * 10.0),
            5 => n((r % 7) as f64),
            6 => n((r % 100) as f64 + 0.5),
            7 => n((r % 100) as f64 / 100.0),
            8 => n(45000.0 + (r % 365) as f64),
            _ => Value::Bool(r.is_multiple_of(3)),
        }
    };

    // As a table, filled value by value so that no temporary copy of the rows
    // is part of the measure
    let before = vm_rss_kb();
    let kinds = [
        ColumnKind::Text,
        ColumnKind::Text,
        ColumnKind::Text,
        ColumnKind::Text,
        ColumnKind::Number,
        ColumnKind::Number,
        ColumnKind::Number,
        ColumnKind::Number,
        ColumnKind::Number,
        ColumnKind::Logical,
    ];
    let mut table = DataTable::from_columns(vec![ColumnSpec::new(names[0], ColumnValues::Text(vec![]))]).unwrap();
    for c in 1..10 {
        table.insert_col(c, names[c], kinds[c]).unwrap();
    }
    table.insert_rows(0, ROWS).unwrap();
    for r in 0..ROWS {
        for c in 0..10 {
            table.set(r, c, &make(r, c)).unwrap();
        }
    }
    table.set_format(8, CellFormat { number_format: Some("yyyy/m/d".into()), ..Default::default() }).unwrap();
    let t_after = vm_rss_kb();
    let mut sheet_t = Sheet::new("売上");
    sheet_t.set_data(table);
    let heap = sheet_t.data.as_ref().unwrap().heap_bytes();

    // As cells
    let m0 = vm_rss_kb();
    let mut sheet_c = Sheet::new("売上");
    for r in 0..=ROWS {
        for c in 0..10 {
            let v = if r == 0 { t(names[c]) } else { make(r - 1, c) };
            sheet_c.cells.insert(Pos::new(r as u32, c as u32), Cell { formula: None, value: v, fmt: CellFormat::default() });
        }
    }
    let m1 = vm_rss_kb();
    println!("table: heap_bytes {} MB; RSS {} MB over start ({} values)", heap / 1_000_000, (t_after - before) / 1024, ROWS * 10);
    println!("cells: {} MB RSS ({} cells, {} bytes a cell)", (m1 - m0) / 1024, sheet_c.cells.len(), (m1 - m0) * 1024 / sheet_c.cells.len());

    // Time: the sum and a lookup from another sheet
    let run = |big: Sheet, label: &str| {
        let mut b = Book::new();
        b.sheets[0] = Sheet::new("集計");
        b.sheets.push(big);
        if b.sheets[1].data.is_none() {
            b.sheets[1].tables.push(TableDef { name: "売上".into(), a: p("A1"), b: Pos::new(ROWS as u32, 9), ..Default::default() });
        }
        b.sheets[0].set(p("A1"), Cell::input("=SUM(売上[金額])"));
        let s = Instant::now();
        recalc_book(&mut b, 0);
        let sum = s.elapsed();
        let v1 = b.sheets[0].value(p("A1")).display();
        b.sheets[0].set(p("A2"), Cell::input("=VLOOKUP(\"品目499\",売上!A:E,5,FALSE)"));
        let s = Instant::now();
        recalc_book(&mut b, 0);
        let both = s.elapsed();
        println!("{label}: SUM(売上[金額]) = {v1} in {sum:?}; with the VLOOKUP ({}) {both:?} in all", b.sheets[0].value(p("A2")).display());
    };
    run(sheet_t, "table");
    run(sheet_c, "cells");
}

// ---- renaming the sheet of a table

fn rename_book() -> Book {
    let mut b = book_with_table();
    calc(
        &mut b,
        &[
            ("A1", "=SUM(売上[金額])"),
            ("A2", "=COUNTA(売上[品名])+SUM(売上[金額])"),
            ("A3", "=\"売上[金額]\"&SUM(売上[金額])"),
            ("A4", "=SUM(大売上[金額])"),
        ],
    );
    b
}

fn check_renamed(b: &mut Book) {
    recalc_all(b);
    assert_eq!(got(b, "A1"), "800");
    assert_eq!(got(b, "A2"), "803");
    // The text inside the quotes is not a reference
    assert_eq!(got(b, "A3"), "売上[金額]800");
    assert_eq!(b.sheets[0].get(p("A1")).unwrap().formula.as_deref(), Some("SUM(実績[金額])"));
    assert_eq!(b.sheets[0].get(p("A3")).unwrap().formula.as_deref(), Some("\"売上[金額]\"&SUM(実績[金額])"));
    // The tail of another word is not the table
    assert_eq!(b.sheets[0].get(p("A4")).unwrap().formula.as_deref(), Some("SUM(大売上[金額])"));
    assert_eq!(b.sheets[1].tables[0].name, "実績");
}

#[test]
fn renaming_a_large_table_sheet_keeps_the_formulas_that_name_its_table() {
    // The rewrite runs before Sheet::rename (as pysheet and calc call it)
    let mut b = rename_book();
    crate::refs::rename_sheet_refs(&mut b, "売上", "実績");
    b.sheets[1].rename("実績");
    check_renamed(&mut b);
    // and after it
    let mut b = rename_book();
    b.sheets[1].rename("実績");
    crate::refs::rename_sheet_refs(&mut b, "売上", "実績");
    check_renamed(&mut b);
}

#[test]
fn renaming_an_ordinary_sheet_leaves_the_tables_it_holds() {
    let mut b = Book::new();
    b.sheets[0] = Sheet::new("集計");
    b.sheets[0].set(p("A1"), Cell::input("金額"));
    b.sheets[0].set(p("A2"), Cell::input("5"));
    b.sheets[0].tables.push(TableDef { name: "売上".into(), a: p("A1"), b: p("A2"), ..Default::default() });
    b.sheets.push(Sheet::new("別"));
    b.sheets[1].set(p("A1"), Cell::input("=SUM(売上[金額])"));
    crate::refs::rename_sheet_refs(&mut b, "集計", "合計表");
    b.sheets[0].rename("合計表");
    assert_eq!(b.sheets[1].get(p("A1")).unwrap().formula.as_deref(), Some("SUM(売上[金額])"));
    recalc_all(&mut b);
    assert_eq!(b.sheets[1].value(p("A1")), n(5.0));
}

#[test]
fn data_paths_are_checked() {
    for ok in ["a.parquet", "data/売上.parquet", "A.PARQUET", "a b/c.d.parquet"] {
        assert!(check_data_path(ok).is_ok(), "{ok}");
    }
    for bad in [
        "", "/a.parquet", "a\\b.parquet", "C:/a.parquet", "https://x/a.parquet", "../a.parquet",
        "a/../b.parquet", "./a.parquet", "a//b.parquet", "a/", "a\u{7}.parquet", "a.csv", "a.parquet.txt",
    ] {
        assert!(check_data_path(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn default_data_path_replaces_unsafe_characters() {
    assert_eq!(default_data_path("決算", "売上"), "決算-売上.parquet");
    assert_eq!(default_data_path("a/b", "c:d*e?"), "a_b-c_d_e_.parquet");
    assert_eq!(default_data_path("x\ty", "\"<>|\\"), "x_y-_____.parquet");
}

#[test]
fn data_file_is_kept_by_set_data_and_rename_and_cleared_by_data_to_cells() {
    let mut s = data_sheet("売上");
    s.data_file = Some(DataFile { path: "x.parquet".into(), attrs: String::new(), missing: false });
    let t = (*s.data.clone().unwrap()).clone();
    s.set_data(t);
    assert!(s.data_file.is_some());
    s.rename("新");
    assert_eq!(s.data_file.as_ref().unwrap().path, "x.parquet");
    s.data_to_cells();
    assert!(s.data_file.is_none());
}

#[test]
fn check_put_and_put_all_take_cells_together_or_not_at_all() {
    let mut s = data_sheet("売上");
    let cell = |v: Value| Cell { formula: None, value: v, fmt: CellFormat::default() };
    // Everything fits: the same answer as writing them one by one
    let ok = vec![(p("B2"), cell(n(1.0))), (p("A3"), cell(t("x")))];
    let refs: Vec<(Pos, &Cell)> = ok.iter().map(|(p, c)| (*p, c)).collect();
    assert!(s.check_put(&refs).is_ok());
    // The second cell is a text in a number column: the reason names the place and nothing is written
    let bad = vec![(p("B2"), cell(n(5.0))), (p("B3"), cell(t("あ"))), (p("A2"), cell(t("y")))];
    let why = s.put_all(bad).unwrap_err();
    assert!(why.contains("B3") && why.contains("金額"), "{why}");
    assert_eq!(s.value(p("B2")), n(100.0));
    assert_eq!(s.value(p("A2")), t("りんご"));
    s.put_all(ok).unwrap();
    assert_eq!(s.value(p("B2")), n(1.0));
    assert_eq!(s.value(p("A3")), t("x"));
    // A place outside, a formula, and an empty or repeated header name are refused
    assert!(s.put_all(vec![(p("A9"), cell(t("z")))]).is_err());
    let f = Cell { formula: Some("1+1".into()), value: n(2.0), fmt: CellFormat::default() };
    assert!(s.put_all(vec![(p("B2"), f)]).unwrap_err().contains("数式"));
    assert!(s.put_all(vec![(p("A1"), cell(t("")))]).unwrap_err().contains("空"));
    assert!(s.put_all(vec![(p("A1"), cell(t("金額")))]).unwrap_err().contains("重複"));
    assert!(s.put_all(vec![(p("A1"), cell(n(3.0)))]).is_err());
    // A swap of two names is judged one after the other: the second name is taken by the first
    assert!(s.put_all(vec![(p("A1"), cell(t("金額"))), (p("B1"), cell(t("品名")))]).is_err());
    // A rename in the same batch frees the old name for the next cell
    s.put_all(vec![(p("A1"), cell(t("品"))), (p("B1"), cell(t("品名")))]).unwrap();
    assert_eq!(s.value(p("B1")), t("品名"));
    // An ordinary sheet takes anything
    let mut o = Sheet::new("o");
    o.put_all(vec![(p("C3"), cell(t("q")))]).unwrap();
    assert_eq!(o.value(p("C3")), t("q"));
}

#[test]
fn delete_cols_is_all_or_nothing_and_keeps_one_column() {
    let mut d = sample();
    assert!(d.delete_cols(3, 2).is_err());
    assert_eq!(d.cols(), 4);
    assert!(d.delete_cols(0, 4).unwrap_err().contains("最後"));
    assert_eq!(d.cols(), 4);
    d.delete_cols(1, 2).unwrap();
    assert_eq!((d.cols(), d.name(0), d.name(1)), (2, Some("品名"), Some("済")));
}

#[test]
fn column_stats_and_has_value_do_not_build_cells() {
    let d = sample();
    // 金額: 100, empty, 300, 400
    assert_eq!(d.column_stats(1, 0, 3), (3, 3, 100.0, 400.0, 800.0));
    assert_eq!(d.column_stats(1, 1, 1), (0, 0, 0.0, 0.0, 0.0));
    // The range may reach past the end
    assert_eq!(d.column_stats(1, 2, 1_000_000), (2, 2, 300.0, 400.0, 700.0));
    assert_eq!(d.column_stats(0, 0, 3).0, 3); // texts count, no number
    assert_eq!(d.column_stats(3, 0, 3).0, 3); // logical values count
    assert_eq!(d.column_stats(9, 0, 3), (0, 0, 0.0, 0.0, 0.0));
    assert!(d.sheet_has_value(p("A1")));
    assert!(d.sheet_has_value(p("B2")));
    assert!(!d.sheet_has_value(p("B3")));
    assert!(!d.sheet_has_value(p("A5")));
    assert!(!d.sheet_has_value(p("E1")));
}

#[test]
fn inserting_and_removing_lines_of_a_large_table_moves_heights_and_widths() {
    let mut s = data_sheet("売上");
    s.row_height.insert(3, 30.0);
    s.col_mm.insert(2, 25.0);
    s.insert_row(2);
    assert_eq!(s.extent().0, 6);
    assert_eq!(s.row_height.get(&4), Some(&30.0));
    s.remove_row(2);
    assert_eq!(s.row_height.get(&3), Some(&30.0));
    s.insert_col(1);
    assert_eq!(s.col_mm.get(&3), Some(&25.0));
    s.remove_col(1);
    assert_eq!(s.col_mm.get(&2), Some(&25.0));
    // A change the table refuses moves nothing: no row above the header, nothing past the end
    s.insert_row(0);
    s.remove_row(0);
    s.remove_row(99);
    assert_eq!(s.row_height.get(&3), Some(&30.0));
    assert_eq!(s.extent().0, 5);
}

// ---- sorting the rows, and the helpers of the filter (polars)

/// 6 rows: a text, a number and a logical column, with empties and a text that differs
/// only by case. The last column numbers the rows so that the order can be read back.
#[cfg(feature = "polars")]
fn sortable() -> DataTable {
    DataTable::from_rows(
        ["名前", "点", "済", "行"],
        &[
            vec![t("b"), n(2.0), Value::Bool(true), n(0.0)],
            vec![t("A"), n(1.0), Value::Bool(false), n(1.0)],
            vec![Value::Empty, n(2.0), Value::Empty, n(2.0)],
            vec![t("a"), Value::Empty, Value::Bool(true), n(3.0)],
            vec![t("B"), n(1.0), Value::Bool(false), n(4.0)],
            vec![t("c"), n(3.0), Value::Bool(true), n(5.0)],
        ],
    )
    .unwrap()
}

/// The numbers of the last column, which say where each row came from
#[cfg(feature = "polars")]
fn origin(d: &DataTable) -> Vec<f64> {
    (0..d.rows()).map(|r| if let Value::Number(x) = d.value(r, 3) { x } else { f64::NAN }).collect()
}

#[cfg(feature = "polars")]
#[test]
fn sorting_a_number_column_moves_whole_rows_and_puts_empties_last_both_ways() {
    let mut d = sortable();
    assert_eq!(d.sort_rows(&[(1, true)], false), Ok(true));
    // 1, 1, 2, 2, 3, empty; equal numbers keep their order
    assert_eq!(origin(&d), vec![1.0, 4.0, 0.0, 2.0, 5.0, 3.0]);
    assert_eq!(d.value(0, 0), t("A"));
    assert_eq!(d.value(5, 0), t("a"));
    assert_eq!(d.rows(), 6);
    let mut d = sortable();
    assert_eq!(d.sort_rows(&[(1, false)], false), Ok(true));
    // 3, 2, 2, 1, 1, empty: the empty one is still last, and equal rows keep their order
    assert_eq!(origin(&d), vec![5.0, 0.0, 2.0, 1.0, 4.0, 3.0]);
}

#[cfg(feature = "polars")]
#[test]
fn texts_sort_without_case_by_default_and_with_case_when_asked() {
    let mut d = sortable();
    d.sort_rows(&[(0, true)], false).unwrap();
    // A and a are equal, B and b are equal; the empty one is last
    assert_eq!(origin(&d), vec![1.0, 3.0, 0.0, 4.0, 5.0, 2.0]);
    let mut d = sortable();
    d.sort_rows(&[(0, true)], true).unwrap();
    // Capitals come before small letters
    assert_eq!(origin(&d), vec![1.0, 4.0, 3.0, 0.0, 5.0, 2.0]);
    let mut d = sortable();
    d.sort_rows(&[(0, false)], false).unwrap();
    assert_eq!(origin(&d), vec![5.0, 0.0, 4.0, 1.0, 3.0, 2.0]);
}

#[cfg(feature = "polars")]
#[test]
fn two_keys_sort_the_second_inside_the_first() {
    let mut d = sortable();
    // By the number up, then by the text down
    d.sort_rows(&[(1, true), (0, false)], false).unwrap();
    // 1: A (row 1), B (row 4) -> down gives B then A; 2: b (row 0), empty (row 2); 3; empty
    assert_eq!(origin(&d), vec![4.0, 1.0, 0.0, 2.0, 5.0, 3.0]);
    // The same column twice is allowed (the second level only breaks no ties)
    let mut d = sortable();
    assert_eq!(d.sort_rows(&[(1, true), (1, false)], false), Ok(true));
    assert_eq!(origin(&d), vec![1.0, 4.0, 0.0, 2.0, 5.0, 3.0]);
}

#[cfg(feature = "polars")]
#[test]
fn a_logical_column_sorts_false_before_true_and_empties_last() {
    let mut d = sortable();
    d.sort_rows(&[(2, true)], false).unwrap();
    assert_eq!(origin(&d), vec![1.0, 4.0, 0.0, 3.0, 5.0, 2.0]);
    let mut d = sortable();
    d.sort_rows(&[(2, false)], false).unwrap();
    assert_eq!(origin(&d), vec![0.0, 3.0, 5.0, 1.0, 4.0, 2.0]);
}

#[cfg(feature = "polars")]
#[test]
fn sorting_says_whether_the_order_changed_and_refuses_a_column_that_is_not_there() {
    let mut d = sortable();
    assert_eq!(d.sort_rows(&[(3, true)], false), Ok(false)); // already in order
    assert!(d.sort_rows(&[(9, true)], false).is_err());
    assert_eq!(d.sort_rows(&[], false), Ok(false));
    // A table of one row, or none, is in order
    let mut one = DataTable::from_rows(["a"], &[vec![n(1.0)]]).unwrap();
    assert_eq!(one.sort_rows(&[(0, true)], false), Ok(false));
    let mut none = DataTable::from_rows(["a"], &[]).unwrap();
    assert_eq!(none.sort_rows(&[(0, true)], false), Ok(false));
    // The formats stay with their columns
    let mut s = sample();
    s.sort_rows(&[(1, true)], false).unwrap();
    assert_eq!(s.format(2).unwrap().number_format.as_deref(), Some("yyyy/m/d"));
    assert_eq!(s.value(0, 0), t("りんご"));
    assert_eq!(s.value(3, 1), Value::Empty);
}

#[cfg(feature = "polars")]
fn sorted_counts(mut v: Vec<(Value, usize)>) -> Vec<(String, usize)> {
    let mut out: Vec<(String, usize)> = v.drain(..).map(|(x, k)| (format!("{x:?}"), k)).collect();
    out.sort();
    out
}

#[cfg(feature = "polars")]
#[test]
fn the_distinct_values_of_a_column_come_with_their_counts() {
    let d = sortable();
    let c = d.distinct_counts(0, None).unwrap();
    assert_eq!(c.len(), 6); // b, A, empty, a, B, c are all different
    assert!(c.contains(&(Value::Empty, 1)));
    let c = d.distinct_counts(1, None).unwrap();
    assert_eq!(c.len(), 4);
    assert!(c.contains(&(n(2.0), 2)));
    assert!(c.contains(&(n(1.0), 2)));
    assert!(c.contains(&(Value::Empty, 1)));
    let c = d.distinct_counts(2, None).unwrap();
    assert!(c.contains(&(Value::Bool(true), 3)));
    assert!(c.contains(&(Value::Bool(false), 2)));
    assert!(c.contains(&(Value::Empty, 1)));
    // Only the rows that are marked
    let mask = [true, true, false, false, true, true];
    let c = d.distinct_counts(1, Some(&mask)).unwrap();
    assert_eq!(
        sorted_counts(c),
        sorted_counts(vec![(n(2.0), 1), (n(1.0), 2), (n(3.0), 1)])
    );
    assert!(d.distinct_counts(1, Some(&mask[..2])).is_err());
    assert!(d.distinct_counts(9, None).is_err());
}

#[cfg(feature = "polars")]
#[test]
fn the_rows_of_a_set_of_values_are_marked() {
    let d = sortable();
    assert_eq!(d.rows_in(1, &[n(2.0), n(3.0)]).unwrap(), vec![true, false, true, false, false, true]);
    assert_eq!(d.rows_in(1, &[Value::Empty]).unwrap(), vec![false, false, false, true, false, false]);
    assert_eq!(d.rows_in(0, &[t("a"), t("c")]).unwrap(), vec![false, false, false, true, false, true]);
    assert_eq!(d.rows_in(2, &[Value::Bool(false), Value::Empty]).unwrap(), vec![false, true, true, false, true, false]);
    // Nothing kept: nothing marked. A value of another kind matches nothing
    assert_eq!(d.rows_in(0, &[]).unwrap(), vec![false; 6]);
    assert_eq!(d.rows_in(0, &[n(1.0)]).unwrap(), vec![false; 6]);
    assert!(d.rows_in(9, &[]).is_err());
}

#[cfg(feature = "polars")]
#[test]
fn a_million_rows_sort_and_count_in_a_moment() {
    let rows = 1_000_000usize;
    let nums: Vec<Option<f64>> = (0..rows).map(|i| Some(((i * 7919) % 1000) as f64)).collect();
    let texts: Vec<Option<String>> = (0..rows).map(|i| Some(format!("t{}", (i * 31) % 500))).collect();
    let mut d = DataTable::from_columns(vec![
        ColumnSpec::new("n", ColumnValues::Number(nums)),
        ColumnSpec::new("t", ColumnValues::Text(texts)),
    ])
    .unwrap();
    let c = d.distinct_counts(0, None).unwrap();
    assert_eq!(c.len(), 1000);
    assert_eq!(c.iter().map(|(_, k)| k).sum::<usize>(), rows);
    let m = d.rows_in(1, &[t("t1")]).unwrap();
    assert_eq!(m.iter().filter(|b| **b).count(), 2000);
    assert_eq!(d.sort_rows(&[(0, true), (1, false)], false), Ok(true));
    assert_eq!(d.value(0, 0), n(0.0));
    assert_eq!(d.value(rows - 1, 0), n(999.0));
}

#[cfg(not(feature = "polars"))]
#[test]
fn without_polars_sorting_and_the_filter_helpers_refuse() {
    let mut d = sample();
    assert!(d.sort_rows(&[(1, true)], false).unwrap_err().contains("polars"));
    assert!(d.distinct_counts(0, None).unwrap_err().contains("polars"));
    assert!(d.rows_in(0, &[]).unwrap_err().contains("polars"));
}

/// A table without a header row is found by the column names the file gave it, on its own sheet
/// and from another: `SUM(Tbl1[qty])` kept working in Excel when the header row was switched off.
#[test]
fn a_table_without_a_header_row_is_read_by_its_column_names() {
    let mut b = Book::new();
    b.sheets[0].set(p("A1"), Cell::input("4"));
    b.sheets[0].set(p("A2"), Cell::input("7"));
    b.sheets[0].set(p("B1"), Cell::input("10"));
    b.sheets[0].set(p("B2"), Cell::input("20"));
    b.sheets[0].tables.push(TableDef {
        name: "Tbl1".into(),
        a: p("A1"),
        b: p("B2"),
        header: false,
        col_names: vec!["qty".into(), "price".into()],
        ..Default::default()
    });
    b.sheets[0].set(p("D1"), Cell::input("=SUM(Tbl1[qty])"));
    b.sheets[0].set(p("D2"), Cell::input("=SUM(Tbl1[[#Data],[price]])"));
    b.sheets[0].set(p("D3"), Cell::input("=SUM(Tbl1[price])"));
    recalc_all(&mut b);
    assert_eq!(b.sheets[0].value(p("D1")).display(), "11");
    assert_eq!(b.sheets[0].value(p("D2")).display(), "30");
    assert_eq!(b.sheets[0].value(p("D3")).display(), "30");
}

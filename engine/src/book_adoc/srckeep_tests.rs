//! Tests of source keeping: a `.sheet.adoc` that is read and written again keeps its text,
//! and an edit changes only the lines of what was edited. All texts are made up.

use super::*;

/// A hand-written workbook with a head, notes, a title with a comment before it,
/// `cols` and `options="header"`, spacing the generator does not write, a row of one cell
/// per line, a comment inside the table, a ` +` line break, merged cells and formulas
const HAND: &str = "= 月の売上(見本)
:書式: 標準
:author: 見本 太郎

// 2026 年の分。行は月の順に足していく

.売上
[cols=\"2,1,1,1\",options=\"header\"]
|===
| 月 | 店舗 | 通販 | 合計

| 1月 | 120 | 80 | =B2+C2
// 2月は暫定
| 2月 | 135 | 95 | =B3+C3
| 3月
| 150
| 110
| =B4+C4

| 計 | =SUM(B2:B4) | =SUM(C2:C4) | =SUM(D2:D4)
|===

// 下の表は連絡先
.メモ
[cols=\"1,3\"]
|===
|担当 |見本 花子
|住所 |見本市
見本町 1 丁目
|備考 |文房具の小売 +
事務用品の配達
|===

.結合
|===
2+|題
|左 |右
|===
";

fn book_of() -> Book {
    let mut b = Book::new();
    b.sheets.clear();
    let mut s = Sheet::new("売上台帳");
    for (a1, v) in [("A1", "月"), ("B1", "品名"), ("A2", "4月"), ("B2", "ペン")] {
        s.set(Pos::parse(a1).unwrap(), Cell::input(v));
    }
    s.tables.push(TableDef { name: "売上台帳".into(), a: Pos::new(0, 0), b: Pos::new(1, 1), header: true, ..Default::default() });
    b.sheets.push(s);
    b
}

fn cell(b: &Book, sheet: usize, a1: &str) -> String {
    b.sheets[sheet].value(Pos::parse(a1).unwrap()).display()
}

fn diff_lines(a: &str, b: &str) -> (Vec<String>, Vec<String>) {
    let (x, y): (Vec<&str>, Vec<&str>) = (a.lines().collect(), b.lines().collect());
    let (mut p, mut s) = (0, 0);
    while p < x.len() && p < y.len() && x[p] == y[p] {
        p += 1;
    }
    while s < x.len() - p && s < y.len() - p && x[x.len() - 1 - s] == y[y.len() - 1 - s] {
        s += 1;
    }
    (x[p..x.len() - s].iter().map(|l| l.to_string()).collect(), y[p..y.len() - s].iter().map(|l| l.to_string()).collect())
}

#[test]
fn a_hand_written_workbook_is_read_with_everything_it_says() {
    let (b, _) = parse(HAND).unwrap();
    let names: Vec<&str> = b.sheets.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["売上", "メモ", "結合"], "the comment before the title lost the name");
    assert_eq!(cell(&b, 0, "D2"), "200");
    assert_eq!(cell(&b, 0, "A4"), "3月");
    assert_eq!(cell(&b, 0, "D5"), "690");
    assert!(b.sheets[0].tables.iter().any(|t| t.header), "options=\"header\" gives the header");
    assert_eq!(b.sheets[2].merges, vec![(Pos::new(0, 0), Pos::new(0, 1))]);
    assert_eq!(b.props.title, "月の売上(見本)");
    assert_eq!(b.format.as_deref(), Some("標準"));
}

#[test]
fn an_unedited_workbook_is_written_as_the_same_bytes() {
    let (b, _) = parse(HAND).unwrap();
    assert_eq!(write(&b), HAND);
    // CRLF line ends stay
    let crlf = HAND.replace('\n', "\r\n");
    let (b, _) = parse(&crlf).unwrap();
    assert_eq!(write(&b), crlf);
    // A workbook saved by the generator comes back the same, as before
    let g = write(&book_of());
    let (b, _) = parse(&g).unwrap();
    assert_eq!(write(&b), g);
}

#[test]
fn editing_one_cell_changes_only_its_row() {
    let (mut b, _) = parse(HAND).unwrap();
    b.sheets[0].set(Pos::parse("B3").unwrap(), Cell::input("140"));
    recalc_all(&mut b);
    let out = write(&b);
    let (old, new) = diff_lines(HAND, &out);
    assert_eq!(old, ["| 2月 | 135 | 95 | =B3+C3"], "{out}");
    assert_eq!(new, ["|2月 |140 |95 |=B3+C3"], "{out}");
    assert!(out.contains("// 2月は暫定\n|2月"), "the comment on the row stays\n{out}");
    // The edited text reads back as the edit
    let (back, _) = parse(&out).unwrap();
    assert_eq!(cell(&back, 0, "D3"), "235");
    assert_eq!(back.sheets[0].name, "売上");
}

#[test]
fn a_row_written_one_cell_per_line_is_one_unit() {
    let (mut b, _) = parse(HAND).unwrap();
    b.sheets[0].set(Pos::parse("C4").unwrap(), Cell::input("999"));
    let out = write(&b);
    let (old, new) = diff_lines(HAND, &out);
    assert_eq!(old, ["| 3月", "| 150", "| 110", "| =B4+C4"], "{out}");
    assert_eq!(new, ["|3月 |150 |999 |=B4+C4"], "{out}");
}

#[test]
fn a_cell_with_a_line_break_keeps_its_text() {
    let (mut b, _) = parse(HAND).unwrap();
    b.sheets[1].set(Pos::parse("B1").unwrap(), Cell::input("見本 次郎"));
    let out = write(&b);
    assert!(out.contains("|備考 |文房具の小売 +\n事務用品の配達\n"), "{out}");
    assert!(out.contains("// 下の表は連絡先\n.メモ\n[cols=\"1,3\"]\n"), "{out}");
    let (old, new) = diff_lines(HAND, &out);
    assert_eq!(old, ["|担当 |見本 花子"], "{out}");
    assert_eq!(new, ["|担当 |見本 次郎"], "{out}");
}

#[test]
fn a_row_added_at_the_end_is_the_only_change() {
    let (mut b, _) = parse(HAND).unwrap();
    b.sheets[0].set(Pos::parse("A6").unwrap(), Cell::input("備考"));
    b.sheets[0].set(Pos::parse("B6").unwrap(), Cell::input("あ"));
    let out = write(&b);
    let (old, new) = diff_lines(HAND, &out);
    assert!(old.is_empty(), "{old:?}\n{out}");
    assert_eq!(new.len(), 1, "{out}");
    assert!(new[0].starts_with("|備考 |あ"), "{new:?}");
    let (back, _) = parse(&out).unwrap();
    assert_eq!(cell(&back, 0, "A6"), "備考");
    assert_eq!(cell(&back, 0, "A5"), "計");
}

#[test]
fn an_inserted_row_keeps_the_rows_around_it() {
    let (mut b, _) = parse(HAND).unwrap();
    b.sheets[1].insert_row(1);
    b.sheets[1].set(Pos::parse("A2").unwrap(), Cell::input("電話"));
    b.sheets[1].set(Pos::parse("B2").unwrap(), Cell::input("電話番号"));
    let out = write(&b);
    let (old, new) = diff_lines(HAND, &out);
    assert!(old.is_empty(), "{old:?}\n{out}");
    assert_eq!(new.len(), 1, "{new:?}");
    assert!(new[0].starts_with("|電話 |電話番号"), "{new:?}");
    assert!(out.contains("|備考 |文房具の小売 +\n事務用品の配達\n"), "{out}");
}

#[test]
fn a_deleted_row_takes_only_its_own_lines() {
    let (mut b, _) = parse(HAND).unwrap();
    b.sheets[1].remove_row(1);
    let out = write(&b);
    let (old, new) = diff_lines(HAND, &out);
    assert_eq!(old, ["|住所 |見本市", "見本町 1 丁目"], "{out}");
    assert!(new.is_empty(), "{new:?}");
}

#[test]
fn a_row_whose_references_shift_is_written_again() {
    // Inserting a row above shifts `=B2+C2` to `=B3+C3`: those rows change, the others do not
    let (mut b, _) = parse(HAND).unwrap();
    b.sheets[0].insert_row(1);
    let out = write(&b);
    assert!(out.contains("=B3+C3"), "{out}");
    assert!(out.contains("// 下の表は連絡先\n.メモ\n"), "{out}");
    assert!(out.starts_with("= 月の売上(見本)\n:書式: 標準\n:author: 見本 太郎\n\n// 2026 年の分"), "{out}");
    assert!(out.contains("| 月 | 店舗 | 通販 | 合計\n\n"), "{out}");
    let (back, _) = parse(&out).unwrap();
    assert_eq!(cell(&back, 0, "D3"), "200", "{out}");
}

#[test]
fn a_renamed_sheet_changes_only_its_title_line() {
    let (mut b, _) = parse(HAND).unwrap();
    b.sheets[1].name = "連絡".into();
    let out = write(&b);
    let (old, new) = diff_lines(HAND, &out);
    assert_eq!(old, [".メモ"], "{out}");
    assert_eq!(new, [".連絡"], "{out}");
}

#[test]
fn a_new_sheet_is_added_after_the_others() {
    let (mut b, _) = parse(HAND).unwrap();
    let mut s = Sheet::new("追加");
    s.set(Pos::new(0, 0), Cell::input("あ"));
    b.sheets.push(s);
    let out = write(&b);
    assert!(out.starts_with(HAND.trim_end_matches('\n')), "{out}");
    let (back, _) = parse(&out).unwrap();
    assert_eq!(back.sheets.len(), 4);
    assert_eq!(cell(&back, 3, "A1"), "あ");
    // and a deleted sheet takes its lines
    let (mut b, _) = parse(HAND).unwrap();
    b.sheets.remove(1);
    let out = write(&b);
    assert!(!out.contains("メモ") && out.contains(".結合") && out.contains(".売上\n[cols"), "{out}");
}

#[test]
fn a_changed_book_setting_changes_only_its_line() {
    let (mut b, _) = parse(HAND).unwrap();
    b.props.creators = vec!["見本 花子".into()];
    let out = write(&b);
    let (old, new) = diff_lines(HAND, &out);
    assert_eq!(old, [":author: 見本 太郎"], "{out}");
    assert_eq!(new, [":author: 見本 花子"], "{out}");
    // A new setting is added to the head
    let (mut b, _) = parse(HAND).unwrap();
    b.props.keywords = "見本".into();
    let out = write(&b);
    let (old, new) = diff_lines(HAND, &out);
    assert!(old.is_empty() && new == [":keywords: 見本"], "{old:?} {new:?}\n{out}");
}

#[test]
fn the_role_tables_follow_the_sheet() {
    let (mut b, _) = parse(HAND).unwrap();
    b.sheets[0].row_hidden.insert(2);
    let out = write(&b);
    assert!(out.contains("[.hidden]") || out.contains("[."), "{out}");
    let (back, _) = parse(&out).unwrap();
    assert!(back.sheets[0].row_hidden.contains(&2), "{out}");
    // The rest of the text is as it was
    assert!(out.contains("// 下の表は連絡先\n.メモ\n"), "{out}");
    assert!(out.contains("| 1月 | 120 | 80 | =B2+C2\n// 2月は暫定\n"), "{out}");
    // Written again without a change, it is the same
    let (b2, _) = parse(&out).unwrap();
    assert_eq!(write(&b2), out);
}

#[test]
fn a_sheet_name_after_a_comment_and_a_header_option_are_read() {
    for attr in ["[cols=\"1,1\",options=\"header\"]", "[%header,cols=\"1,1\"]", "[options=header]"] {
        let src = format!("// note\n\n.台帳\n// inside\n{attr}\n|===\n|a |b\n|1 |2\n|===\n");
        let (b, _) = parse(&src).unwrap();
        assert_eq!(b.sheets[0].name, "台帳", "{attr}");
        assert!(b.sheets[0].tables.iter().any(|t| t.header), "{attr}");
        assert_eq!(write(&b), src, "{attr}");
    }
}

#[test]
fn a_header_that_is_turned_off_is_written_again() {
    let (mut b, _) = parse(HAND).unwrap();
    b.sheets[0].tables.clear();
    let out = write(&b);
    // The sheet is not what the text said any more: it is written whole and still reads
    let (back, _) = parse(&out).unwrap();
    assert_eq!(back.sheets[0].name, "売上");
    assert_eq!(cell(&back, 0, "A2"), "1月");
    assert!(out.contains("// 下の表は連絡先\n.メモ\n"), "{out}");
}

#[test]
fn a_table_kept_in_a_file_keeps_its_lines() {
    let src = "= 大きな表\n\n// 実体は隣のファイル\n.売上\ntable::data/売上.parquet[x=1]\n\n.集計\n|===\n|あ |い\n|===\n";
    let (b, _) = parse(src).unwrap();
    assert_eq!(write(&b), src);
    let mut b = b;
    b.sheets[1].set(Pos::new(1, 0), Cell::input("3"));
    let out = write(&b);
    let (old, new) = diff_lines(src, &out);
    assert!(old.is_empty() && new.len() == 1, "{old:?} {new:?}\n{out}");
    assert!(out.contains(".売上\ntable::data/売上.parquet[x=1]\n"), "{out}");
}

#[test]
fn a_workbook_that_cannot_be_explained_is_written_by_the_generator() {
    // A table the keeping cannot cut (an unclosed one is an error for the reader itself)
    let (b, _) = parse("= 文書\n\n本文です。\n\n.表\n|===\n|あ |い\n|===\n").unwrap();
    let out = write(&b);
    assert!(out.contains(".表\n|===\n|あ |い\n|===\n"), "{out}");
}

#[test]
fn a_book_that_was_not_read_from_text_is_written_by_the_generator() {
    let b = book_of();
    assert!(b.text_source.is_none());
    assert!(write(&b).contains(".売上台帳\n|===\n|月 |品名"));
}

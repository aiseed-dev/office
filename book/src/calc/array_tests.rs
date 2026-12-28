//! Functions with arrays and with arguments that are left out, as the function pages of
//! Microsoft Support describe them (read 2026-12-28)
use super::*;
use crate::{Cell, Pos, Sheet, Value};

/// The answer of a formula in H1 beside a small table, with all cells it spills into: the cells
/// of a row are separated by `,` and the rows by `;`
fn spilled(formula: &str) -> String {
    let mut s = Sheet::default();
    for (r, row) in [["b", "2", "9"], ["a", "10", "8"], ["a", "9", "7"], ["B", "1", "6"]].iter().enumerate() {
        for (c, v) in row.iter().enumerate() {
            s.set(Pos::new(r as u32, c as u32), Cell::input(v));
        }
    }
    s.set(Pos::new(0, 4), Cell::input("1"));
    s.set(Pos::new(1, 4), Cell { value: Value::Text("1".into()), ..Default::default() });
    s.set(Pos::new(2, 4), Cell { value: Value::Bool(true), ..Default::default() });
    s.set(Pos::new(4, 4), Cell::input("x"));
    let at = Pos::new(0, 7);
    s.set(at, Cell::input(formula));
    recalc(&mut s);
    let (h, w) = s.spills.get(&at).copied().unwrap_or((1, 1));
    let row = |r| (0..w).map(|c| s.value(Pos::new(r, 7 + c)).display()).collect::<Vec<_>>().join(",");
    (0..h).map(row).collect::<Vec<_>>().join(";")
}

fn check(cases: &[(&str, &str)]) {
    let wrong: Vec<String> = cases.iter().filter(|(f, want)| spilled(f) != *want).map(|(f, want)| format!("{f}: {} not {want}", spilled(f))).collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn an_argument_left_out_between_commas_has_its_default() {
    check(&[
        ("=SORT(A1:C4,,-1)", "b,2,9;B,1,6;a,10,8;a,9,7"),
        ("=SEQUENCE(2,,5)", "5;6"),
        ("=SEQUENCE(,3)", "1,2,3"),
        ("=TAKE(A1:C4,,2)", "b,2;a,10;a,9;B,1"),
        ("=TAKE(A1:C4,,-1)", "9;8;7;6"),
        ("=DROP(A1:C4,,1)", "2,9;10,8;9,7;1,6"),
        ("=TAKE(A1:C4,0)", "#CALC!"),
        ("=RANDARRAY(,2,5,5,TRUE)", "5,5"),
        ("=TOCOL(A1:B2,,TRUE)", "b;a;2;10"),
    ]);
}

#[test]
fn sort_takes_several_keys_and_knows_the_kinds_of_values() {
    check(&[
        ("=SORT(A1:C4,{1,2},{1,-1})", "a,10,8;a,9,7;b,2,9;B,1,6"),
        ("=SORT(A1:C4,{1,2})", "a,9,7;a,10,8;B,1,6;b,2,9"),
        ("=SORT(A1:C4,1,2)", "#VALUE!"),
        ("=SORT(A1:C4,4)", "#VALUE!"),
        // Numbers, text, logical values, and the empty cell last
        ("=SORT(E1:E5)", "1;1;x;TRUE;0"),
        ("=SORT(E1:E5,,-1)", "TRUE;x;1;1;0"),
        ("=SORTBY(A1:C4,A1:A4,1,B1:B4,-1)", "a,10,8;a,9,7;b,2,9;B,1,6"),
        ("=SORTBY(A1:B4,C1:C4)", "B,1;a,9;a,10;b,2"),
        // A row sorts the columns
        ("=SORTBY(A1:C4,{3,1,2})", "2,9,b;10,8,a;9,7,a;1,6,B"),
        ("=SORTBY(A1:C4,A1:A3)", "#VALUE!"),
    ]);
}

#[test]
fn filter_unique_and_the_stacks() {
    check(&[
        ("=FILTER(A1:C4,{1,0,1})", "b,9;a,8;a,7;B,6"),
        ("=FILTER(A1:C4,B1:B4>99)", "#CALC!"),
        ("=FILTER(A1:C4,B1:B4>99,\"none\")", "none"),
        ("=FILTER(A1:C4,A1:A4)", "#VALUE!"),
        ("=UNIQUE(A1:A4)", "b;a"),
        ("=ROWS(UNIQUE(E1:E3))", "3"),
        ("=VSTACK(A1:B1,C1)", "b,2;9,#N/A"),
        ("=HSTACK(B1:B3,C1)", "2,9;10,#N/A;9,#N/A"),
        ("=TOROW(VSTACK(A1:B1,C1),2)", "b,2,9"),
        ("=TOCOL(E1:E5,1)", "1;1;TRUE;x"),
        ("=TOCOL(E1:E5,4)", "#VALUE!"),
        ("=RANDARRAY(1,1,5,3)", "#VALUE!"),
    ]);
}

#[test]
fn texts_are_split_at_several_delimiters() {
    check(&[
        ("=TEXTSPLIT(\"a-b;c\",\"-\",\";\")", "a,b;c,#N/A"),
        ("=TEXTSPLIT(\"a-b;c\",\"-\",\";\",,,\"*\")", "a,b;c,*"),
        ("=TEXTSPLIT(\"1.2-3\",{\".\",\"-\"})", "1,2,3"),
        ("=TEXTSPLIT(\"1x2X3\",\"x\",,,1)", "1,2,3"),
        ("=TEXTSPLIT(\"a--b\",\"-\",,TRUE)", "a,b"),
        ("=TEXTBEFORE(\"a-b/c\",{\"/\",\"-\"},2)", "a-b"),
        ("=TEXTBEFORE({\"a-b\";\"c-d\"},\"-\")", "a;c"),
    ]);
}

#[test]
fn text_before_and_after_with_all_arguments() {
    let red = |f: &str| f.replace("A2", "\"Little Red Riding Hood's red hood\"").replace("A3", "\"Little red Riding Hood's red hood\"");
    check(&[
        (&red("=TEXTBEFORE(A3,\"red\",2)"), "Little red Riding Hood's "),
        (&red("=TEXTBEFORE(A3,\"red\",-2)"), "Little "),
        (&red("=TEXTBEFORE(A3,\"Red\",,FALSE)"), "#N/A"),
        (&red("=TEXTBEFORE(A3,\"Red\",,TRUE)"), "Little "),
        (&red("=TEXTBEFORE(A3,\"red\",3)"), "#N/A"),
        (&red("=TEXTAFTER(A2,\"basket\")"), "#N/A"),
        (&red("=TEXTAFTER(A2,\"basket\",,,,\"no\")"), "no"),
        (&red("=TEXTAFTER(A3,\"red\",-2)"), " Riding Hood's red hood"),
        ("=TEXTBEFORE(\"Socrates\",\" \",,,1)", "Socrates"),
        ("=TEXTAFTER(\"Socrates\",\" \",,,1)", ""),
        ("=TEXTAFTER(\"one two\",\" \",-2,,1)", "one two"),
        ("=TEXTBEFORE(\"Socrates\",\" \",0)", "#VALUE!"),
        ("=TEXTBEFORE(\"abc\",\"\")", ""),
        ("=TEXTBEFORE(\"abc\",\"\",-1)", "abc"),
        ("=TEXTAFTER(\"abc\",\"\")", "abc"),
        ("=TEXTAFTER(\"abc\",\"\",-1)", ""),
    ]);
}

/// ECMA-376 18.17.7.94, .119, .210, .304
#[test]
fn a_place_below_1_is_no_place_in_a_text() {
    check(&[
        ("=MID(\"abc\",0,2)", "#VALUE!"),
        ("=MID(\"abcdef\",4,5)", "def"),
        ("=FIND(\"a\",\"abc\",0)", "#VALUE!"),
        ("=FIND(\"\",\"abc\",9)", "#VALUE!"),
        ("=SEARCH(\"de\",\"abcdEF\")", "4"),
        ("=SUBSTITUTE(\"abcaaabca\",\"a\",\"xx\",3)", "abcaxxabca"),
        ("=SUBSTITUTE(\"aaa\",\"a\",\"b\",0)", "#VALUE!"),
        ("=DOLLAR(-1234.567,4)", "($1,234.5670)"),
        ("=DOLLAR(1234.567,-2)", "$1,200"),
        ("=FIXED(1234.5,0,TRUE)", "1235"),
    ]);
}

/// Function pages of SUMIF and AVERAGEIF
#[test]
fn the_cells_to_add_have_the_size_of_the_range_with_the_criterion() {
    check(&[
        ("=SUMIF(B1:B4,\">1\",C1)", "24"),
        ("=SUMIF(B1:B4,\">1\",C1:C2)", "24"),
        ("=SUMIF(A1:A2,\"a\",B1:C4)", "10"),
        ("=AVERAGEIF(A1:A4,\"a\",B1:B2)", "9.5"),
        ("=SUMIFS(B1:B4,C1:C3,\">1\")", "#VALUE!"),
    ]);
}

/// E1:E5 holds 1, the text 1, TRUE, nothing and x
#[test]
fn a_criterion_with_a_wildcard_matches_text_only() {
    check(&[
        ("=COUNTIF(A1:A4,\"*\")", "4"),
        ("=COUNTIF(B1:B4,\"*\")", "0"),
        ("=COUNTIF(E1:E5,\"*\")", "2"),
        ("=COUNTIF(E1:E5,\"?\")", "2"),
        ("=COUNTIF(E1:E5,\"<>*\")", "3"),
        ("=COUNTIF(E1:E5,\"=\")", "1"),
        ("=COUNTIF(E1:E5,\"<>\")", "4"),
        ("=COUNTIF(E1:E5,\"\")", "1"),
        ("=SUMIF(A1:A4,\"<>\",B1:B4)", "22"),
    ]);
}

#[test]
fn wrong_numbers_for_a_weekend_and_a_basis() {
    check(&[
        ("=WORKDAY.INTL(DATE(2012,1,1),30,0)", "#NUM!"),
        ("=WORKDAY.INTL(DATE(2012,1,1),30,\"1111111\")", "#VALUE!"),
        ("=NETWORKDAYS.INTL(DATE(2012,1,1),DATE(2012,1,31),0)", "#NUM!"),
        ("=NETWORKDAYS.INTL(DATE(2012,1,1),DATE(2012,1,31),\"1111111\")", "0"),
        ("=YEARFRAC(DATE(2012,1,1),DATE(2012,7,30),5)", "#NUM!"),
        ("=INDIRECT(\"B1\",FALSE)", "#REF!"),
        ("=INDIRECT(\"B1\",)", "#REF!"),
        ("=INDIRECT(\"R1C2\",FALSE)", "2"),
    ]);
}

#[test]
fn let_gives_names_to_arrays() {
    check(&[
        ("=LET(x,SORT(B1:B4),SUM(TAKE(x,2)))", "3"),
        ("=LET(x,B1:B4,x*2)", "4;20;18;2"),
        ("=LET(r,B1:B4,SUM(r)/COUNT(r))", "5.5"),
        ("=LET(d,A1:C4,FILTER(d,INDEX(d,0,2)>5))", "a,10,8;a,9,7"),
        ("=LET(x,1,LET(x,2,x)+x)", "3"),
        ("=LET(x,B1,x+1)", "3"),
    ]);
}

#[test]
fn xlookup_gives_back_a_whole_row_and_looks_for_several() {
    check(&[
        ("=XLOOKUP(\"a\",A1:A4,B1:C4)", "10,8"),
        ("=XLOOKUP(2,A1:C1,A2:C4)", "10;9;1"),
        ("=XLOOKUP(\"zz\",A1:A4,B1:C4,\"none\")", "none"),
        ("=XLOOKUP(A1:A2,A1:A4,B1:B4)", "2;10"),
        ("=SUM(XLOOKUP(\"a\",A1:A4,B1:C4))", "18"),
        ("=XLOOKUP(\"a\",A1:A4,B1:B4,,0,-1)", "9"),
    ]);
}

/// Column B of a sheet from row 1 on, with `=SEQUENCE(3,1)` in B2, after `f` and a calculation
fn beside_a_spill(f: impl FnOnce(&mut Sheet)) -> String {
    let mut s = Sheet::default();
    s.set(Pos::new(1, 1), Cell::input("=SEQUENCE(3,1)"));
    recalc(&mut s);
    f(&mut s);
    recalc(&mut s);
    let last = s.cells.keys().map(|p| p.row).max().unwrap_or(0);
    (0..=last).map(|r| s.value(Pos::new(r, 1)).display()).collect::<Vec<_>>().join(",")
}

#[test]
fn what_a_person_enters_into_a_spill_stays() {
    let enter = |v: &'static str| move |s: &mut Sheet| s.set(Pos::new(2, 1), Cell::input(v));
    assert_eq!(beside_a_spill(|_| {}), ",1,2,3");
    assert_eq!(beside_a_spill(enter("x")), ",#SPILL!,x");
    assert_eq!(beside_a_spill(enter("=1+1")), ",#SPILL!,2");
    // Nothing entered: the array comes back, as after Delete in Excel
    assert_eq!(beside_a_spill(enter("")), ",1,2,3");
    // The array comes back too when the value is taken away
    let twice = |s: &mut Sheet| {
        enter("x")(s);
        recalc(s);
        enter("")(s);
    };
    assert_eq!(beside_a_spill(twice), ",1,2,3");
    // The value the array had put there counts as entered when the program says so
    let same = |s: &mut Sheet| {
        enter("2")(s);
        s.entered(Pos::new(2, 1));
    };
    assert_eq!(beside_a_spill(same), ",#SPILL!,2");
    // A format is no value
    let look = |s: &mut Sheet| {
        let mut c = s.get(Pos::new(2, 1)).cloned().unwrap();
        c.fmt.bold = true;
        s.set(Pos::new(2, 1), c);
    };
    assert_eq!(beside_a_spill(look), ",1,2,3");
}

#[test]
fn a_spill_moves_with_rows_and_columns() {
    assert_eq!(beside_a_spill(|s| s.insert_row(0)), ",,1,2,3");
    assert_eq!(beside_a_spill(|s| s.insert_row(2)), ",1,2,3");
    assert_eq!(beside_a_spill(|s| s.insert_row(3)), ",1,2,3");
    assert_eq!(beside_a_spill(|s| s.insert_row(4)), ",1,2,3");
    assert_eq!(beside_a_spill(|s| s.remove_row(0)), "1,2,3");
    assert_eq!(beside_a_spill(|s| s.remove_row(2)), ",1,2,3");
    assert_eq!(beside_a_spill(|s| s.remove_row(3)), ",1,2,3");
    // The last row of the array goes, and what stands below it comes nearer: it stays
    let below = |s: &mut Sheet| {
        s.set(Pos::new(4, 1), Cell::input("x"));
        s.remove_row(3);
    };
    assert_eq!(beside_a_spill(below), ",#SPILL!,,x");
    // The row of the formula goes: nothing of the array is left
    assert_eq!(beside_a_spill(|s| s.remove_row(1)), "");
    assert_eq!(beside_a_spill(|s| { s.insert_col(0); s.remove_col(0) }), ",1,2,3");
    assert_eq!(beside_a_spill(|s| { s.insert_cells(Pos::new(0, 1), Pos::new(0, 1), false).unwrap(); }), ",,1,2,3");
    assert_eq!(beside_a_spill(|s| { s.move_range(Pos::new(1, 1), Pos::new(1, 1), 2, 0, false); }), ",,,1,2,3");
}

#[test]
fn a_reference_that_names_its_own_sheet_is_a_plain_one() {
    let mut b = crate::Book::default();
    b.sheets.push(Sheet { name: "予 定".into(), ..Default::default() });
    b.sheets.push(Sheet { name: "S2".into(), ..Default::default() });
    let mut put = |i: usize, at: &str, v: &str| b.sheets[i].set(Pos::parse(at).unwrap(), Cell::input(v));
    // Calculated in the order of the references, not of the cells
    put(0, "A1", "='予 定'!A2+1");
    put(0, "A2", "='予 定'!A3+1");
    put(0, "A3", "5");
    put(0, "B1", "=SUM('予 定'!A1:A3)");
    // Circles, which grew with every calculation
    put(1, "A1", "=S2!A1+1");
    put(1, "C2", "=SUM(s2!C1:C3)");
    put(1, "D1", "=S2!A3*2");
    crate::calc::recalc_all(&mut b);
    crate::calc::recalc_all(&mut b);
    let shown = |i: usize, at: &str| b.sheets[i].value(Pos::parse(at).unwrap()).display();
    assert_eq!([shown(0, "A1"), shown(0, "A2"), shown(0, "B1")], ["7", "6", "18"]);
    assert_eq!([shown(1, "A1"), shown(1, "C2"), shown(1, "D1")], ["#CIRC!", "#CIRC!", "0"]);
}

#[test]
fn a_formula_beside_an_unreadable_one_is_calculated_again() {
    let mut s = Sheet::default();
    s.set(Pos::new(0, 0), Cell::input("=1/0"));
    s.set(Pos::new(1, 0), Cell::input("=IF(A1>5,1,A1)"));
    recalc(&mut s);
    assert_eq!(s.value(Pos::new(1, 0)).display(), "#DIV/0!");
    s.set(Pos::new(0, 0), Cell::input("=1+"));
    recalc(&mut s);
    assert_eq!((s.value(Pos::new(0, 0)).display(), s.value(Pos::new(1, 0)).display()), ("#ERROR!".into(), "#ERROR!".into()));
}

/// A structured reference as the cells it names, for a file that has none
#[test]
fn structured_references_as_plain_ones() {
    let mut b = crate::Book::new();
    for (i, row) in [["item", "sum (a)"], ["x", "1"], ["y", "2"], ["total", "3"]].iter().enumerate() {
        for (c, t) in row.iter().enumerate() {
            b.sheets[0].set(Pos::new(i as u32, c as u32), crate::Cell::input(t));
        }
    }
    b.sheets[0].tables.push(crate::TableDef {
        name: "T".into(),
        a: Pos::new(0, 0),
        b: Pos::new(3, 1),
        header: true,
        totals: true,
        ..Default::default()
    });
    b.sheets.push(crate::Sheet::new("My sheet"));
    let f = |si: usize, at: &str, f: &str| crate::calc::plain_table_refs(&b, si, Pos::parse(at).unwrap(), f);
    assert_eq!(f(0, "D1", "SUM(T[sum (a)])*2").as_deref(), Some("SUM($B$2:$B$3)*2"));
    assert_eq!(f(0, "D3", "T[[#This Row],[item]:[sum (a)]]&\"T[item]\"").as_deref(), Some("$A3:$B3&\"T[item]\""));
    assert_eq!(f(0, "D3", "T[[#Totals],[sum (a)]]+T[none]+U[a]").as_deref(), Some("$B$4+#REF!+#REF!"));
    assert_eq!(f(1, "A1", "ROWS(T[#All])").as_deref(), Some("ROWS(Sheet1!$A$1:$B$4)"));
    assert_eq!(f(0, "D1", "[0]!rate*2").as_deref(), Some("rate*2"));
    assert_eq!(f(0, "D1", "[1]Data!A1+'a[b'!B2"), None);
}

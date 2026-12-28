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

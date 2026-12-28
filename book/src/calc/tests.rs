//! 式と再計算の試験。


use crate::{Pos, Sheet, Value};

use super::parse::*;
use super::run::*;

#[cfg(test)]
// **日本語の試験名は家の作法。** ラテン大文字(XMATCH・calcPr・NA)が
// 混じると non_snake_case が鳴るが、読みやすさを取る。製品のコードには許さない
#[allow(non_snake_case)]
mod basic {
    use super::*;
    use crate::Cell;

    fn s(pairs: &[(&str, &str)]) -> Sheet {
        let mut sh = Sheet::new("Sheet1");
        for (a1, input) in pairs {
            sh.set(Pos::parse(a1).unwrap(), Cell::input(input));
        }
        recalc(&mut sh);
        sh
    }
    fn v(sh: &Sheet, a1: &str) -> String {
        sh.value(Pos::parse(a1).unwrap()).display()
    }

    #[test]
    fn arithmetic_and_parentheses() {
        let sh = s(&[("A1", "=1+2*3"), ("A2", "=(1+2)*3"), ("A3", "=10/4"),
                     ("A4", "=2^10"), ("A5", "=-3+1")]);
        assert_eq!(v(&sh, "A1"), "7");
        assert_eq!(v(&sh, "A2"), "9");
        assert_eq!(v(&sh, "A3"), "2.5");
        assert_eq!(v(&sh, "A4"), "1024");
        assert_eq!(v(&sh, "A5"), "-2");
    }

    /// **空のセルを指す式は 0 になります。**
    ///
    /// Excel と同じです。式のあるセルは、答えが空になっても空のセルには
    /// なりません。日野市の労務台帳(r6daicho_itaku.xlsx)は入力用の
    /// シートを指す式ばかりで、Excel の PDF には 0 が並ぶのに、こちらは
    /// 25 か所が空でした(2026-09-09)。
    /// ROWS and COLUMNS count an array answer, not only a reference.
    #[test]
    fn rows_and_columns_take_an_array_argument() {
        let sh = s(&[("A1", "a"), ("A2", "b"), ("A3", "a"), ("A4", "c"), ("A5", "b"),
                     ("C1", "=ROWS(UNIQUE(A1:A5))"), ("C2", "=ROWS(A1:A5)"),
                     ("C3", "=COUNTA(UNIQUE(A1:A5))"), ("C4", "=COLUMNS(TRANSPOSE(A1:A5))"),
                     ("C5", "=ROWS({1;2;3})"), ("C6", "=ROWS(FILTER(A1:A5,A1:A5<>\"a\"))"),
                     ("C7", "=COUNTA(UNIQUE(A1:A5))+ROWS(UNIQUE(A1:A5))"),
                     ("C8", "=INDEX(UNIQUE(A1:A5),3)")]);
        assert_eq!(v(&sh, "C1"), "3");
        assert_eq!(v(&sh, "C2"), "5");
        assert_eq!(v(&sh, "C3"), "3");
        assert_eq!(v(&sh, "C4"), "5");
        assert_eq!(v(&sh, "C5"), "3");
        assert_eq!(v(&sh, "C6"), "3");
        assert_eq!(v(&sh, "C7"), "6");
        assert_eq!(v(&sh, "C8"), "c");
    }

    /// An array of criteria answers one count per criterion and spills;
    /// the count-distinct formula depends on it.
    #[test]
    fn countif_with_an_array_of_criteria_spills() {
        let sh = s(&[("A1", "a"), ("A2", "b"), ("A3", "a"), ("A4", "c"), ("A5", "b"),
                     ("C1", "=COUNTIF(A1:A5,A1:A5)"),
                     ("E1", "=SUMPRODUCT(1/COUNTIF(A1:A5,A1:A5))"),
                     ("E2", "=COUNTIF(A1:A5,\"a\")"),
                     ("E3", "=COUNTIF(A1:A5,A2)"),
                     ("E4", "=SUM(COUNTIF(A1:A5,A1:A5))"),
                     ("E5", "=SUMPRODUCT(1/COUNTIF(A1:A5,UNIQUE(A1:A5)))")]);
        let col: Vec<String> = (1..=5).map(|r| v(&sh, &format!("C{r}"))).collect();
        assert_eq!(col, ["2", "2", "2", "1", "2"]);
        assert_eq!(v(&sh, "E1"), "3");
        assert_eq!(v(&sh, "E2"), "2");
        assert_eq!(v(&sh, "E3"), "2");
        assert_eq!(v(&sh, "E4"), "9");
        assert_eq!(v(&sh, "E5"), "2"); // 1/2 + 1/2 + 1/1
    }

    #[test]
    fn sumif_averageif_and_the_ifs_family_take_an_array_of_criteria() {
        let sh = s(&[("A1", "a"), ("A2", "b"), ("A3", "a"), ("A4", "c"),
                     ("B1", "1"), ("B2", "2"), ("B3", "3"), ("B4", "4"),
                     ("D1", "a"), ("D2", "c"),
                     ("F1", "=SUMIF(A1:A4,D1:D2,B1:B4)"),
                     ("G1", "=AVERAGEIF(A1:A4,D1:D2,B1:B4)"),
                     ("H1", "=COUNTIFS(A1:A4,D1:D2,B1:B4,\">1\")"),
                     ("I1", "=SUMIFS(B1:B4,A1:A4,D1:D2)"),
                     ("J1", "=SUMPRODUCT(SUMIF(A1:A4,D1:D2,B1:B4))")]);
        assert_eq!((v(&sh, "F1"), v(&sh, "F2")), ("4".into(), "4".into()));
        assert_eq!((v(&sh, "G1"), v(&sh, "G2")), ("2".into(), "4".into()));
        assert_eq!((v(&sh, "H1"), v(&sh, "H2")), ("1".into(), "1".into()));
        assert_eq!((v(&sh, "I1"), v(&sh, "I2")), ("4".into(), "4".into()));
        assert_eq!(v(&sh, "J1"), "8");
    }

    #[test]
    fn a_formula_that_points_at_a_blank_cell_shows_zero() {
        let sh = s(&[("A1", "=B1"), ("A2", "=IF(B1=\"\",\"\",1)"), ("A3", "=B1+1")]);
        assert_eq!(v(&sh, "A1"), "0", "空のセルを指す式が 0 になっていない");
        // 「空文字」を返す式はそのまま空文字です(0 にはしません)
        assert_eq!(v(&sh, "A2"), "");
        assert_eq!(v(&sh, "A3"), "1");
    }

    #[test]
    fn cell_references_and_chains_resolve() {
        // 定義の順序が逆でも解ける(依存を先に解く)
        let sh = s(&[("C1", "=B1*2"), ("B1", "=A1+10"), ("A1", "5")]);
        assert_eq!(v(&sh, "B1"), "15");
        assert_eq!(v(&sh, "C1"), "30");
    }

    #[test]
    fn ranges_and_functions() {
        let sh = s(&[("A1", "10"), ("A2", "20"), ("A3", "30"), ("A4", "文字"),
                     ("B1", "=SUM(A1:A3)"), ("B2", "=AVERAGE(A1:A3)"),
                     ("B3", "=COUNT(A1:A4)"), ("B4", "=COUNTA(A1:A4)"),
                     ("B5", "=MAX(A1:A3)"), ("B6", "=MIN(A1:A3)")]);
        assert_eq!(v(&sh, "B1"), "60");
        assert_eq!(v(&sh, "B2"), "20");
        assert_eq!(v(&sh, "B3"), "3", "COUNT は数値だけ数える");
        assert_eq!(v(&sh, "B4"), "4", "COUNTA は空でないものを数える");
        assert_eq!(v(&sh, "B5"), "30");
        assert_eq!(v(&sh, "B6"), "10");
    }

    #[test]
    fn a_missed_lookup_can_be_caught_by_iferror() {
        // 実測で出た形: 見つからない VLOOKUP を IFERROR・IF で受ける
        let sh = s(&[
            ("A2", "りんご"), ("B2", "100"),
            ("A3", "みかん"), ("B3", "80"),
            ("C1", "=IFERROR(VLOOKUP(\"zzz\",A2:B3,2),\"\")"),
            ("C2", "=IFERROR(VLOOKUP(\"みかん\",A2:B3,2),\"\")"),
            ("C3", "=IF(ISBLANK(G4),\"\",VLOOKUP(\"zzz\",A2:B3,2))"),
        ]);
        assert_eq!(v(&sh, "C1"), "", "外れたら第2引数に落ちる");
        assert_eq!(v(&sh, "C2"), "80", "当たればそのまま");
        assert_eq!(v(&sh, "C3"), "", "使わない側のエラーを踏まない");
    }

    #[test]
    fn a_quotation_calculates() {
        // 事務で実際に使う形: 単価×数量、小計、消費税、合計
        let sh = s(&[
            ("A1", "ザボガードF F-02"), ("B1", "4"), ("C1", "125000"), ("D1", "=B1*C1"),
            ("A2", "エンブM"),          ("B2", "2"), ("C2", "98000"),  ("D2", "=B2*C2"),
            ("D3", "=SUM(D1:D2)"),
            ("D4", "=ROUND(D3*0.1,0)"),
            ("D5", "=D3+D4"),
        ]);
        assert_eq!(v(&sh, "D1"), "500000");
        assert_eq!(v(&sh, "D2"), "196000");
        assert_eq!(v(&sh, "D3"), "696000");
        assert_eq!(v(&sh, "D4"), "69600", "消費税");
        assert_eq!(v(&sh, "D5"), "765600", "税込合計");
    }

    #[test]
    fn conditions_and_strings() {
        let sh = s(&[("A1", "12"), ("B1", "=IF(A1>10,\"超過\",\"適正\")"),
                     ("B2", "=IF(A1>100,\"超過\",\"適正\")"),
                     ("B3", "=\"H\"&A1&\"まで\""),
                     ("B4", "=CONCATENATE(\"合計\",A1,\"枚\")"),
                     ("B5", "=LEN(\"サンプル商事\")")]);
        assert_eq!(v(&sh, "B1"), "超過");
        assert_eq!(v(&sh, "B2"), "適正");
        assert_eq!(v(&sh, "B3"), "H12まで");
        assert_eq!(v(&sh, "B4"), "合計12枚");
        assert_eq!(v(&sh, "B5"), "6", "日本語は文字数で数える");
    }

    #[test]
    fn division_by_zero_is_an_error() {
        let sh = s(&[("A1", "0"), ("B1", "=10/A1")]);
        assert_eq!(v(&sh, "B1"), "#DIV/0!", "黙って0を返さない");
    }

    #[test]
    fn text_mixed_into_arithmetic_gives_a_value_error() {
        // **0 として続けない。** 文字の混じった列の合計が「それらしい数」に
        // なるのが一番困る(2026-08-10 に ironcalc と突き合わせて判明 —
        // ="あ"+1 が 1 になっていた)
        for f in ["=\"あ\"+1", "=1+\"あ\"", "=\"あ\"*2", "=-\"あ\"", "=2^\"あ\""] {
            let sh = s(&[("A1", f)]);
            assert_eq!(v(&sh, "A1"), "#VALUE!", "{f}");
        }
    }

    #[test]
    fn a_type_error_beats_a_division_by_zero() {
        // Excel も ="あ"/0 は #VALUE!。#DIV/0! ではない
        let sh = s(&[("A1", "=\"あ\"/0"), ("A2", "=5/0")]);
        assert_eq!(v(&sh, "A1"), "#VALUE!");
        assert_eq!(v(&sh, "A2"), "#DIV/0!");
    }

    #[test]
    fn numeric_text_and_booleans_read_as_numbers() {
        // ="5"+1 は 6(Excel も同じ)。真偽は 1/0。& は連結なので数にしない
        let sh = s(&[("A1", "=\"5\"+1"), ("A2", "=TRUE+1"), ("A3", "=\"あ\"&1")]);
        assert_eq!(v(&sh, "A1"), "6");
        assert_eq!(v(&sh, "A2"), "2");
        assert_eq!(v(&sh, "A3"), "あ1");
    }

    #[test]
    fn aggregation_skips_text_unlike_plain_arithmetic() {
        // **混ぜてはいけない2つの数の取り方。** SUM は飛ばし、四則は断る
        // In a range the text is left out; written in the formula it is an error (Excel)
        let sh = s(&[("A1", "=SUM(1,\"あ\",2)"), ("B1", "1"), ("B2", "あ"), ("B3", "2"), ("A2", "=SUM(B1:B3)"), ("A3", "=SUM(B2)")]);
        assert_eq!(v(&sh, "A1"), "#VALUE!");
        assert_eq!(v(&sh, "A2"), "3");
        assert_eq!(v(&sh, "A3"), "0");
    }


    #[test]
    fn iterative_calculation_converges_a_cycle() {
        // A1 = A1/2 + 1 の不動点は 2。反復なしなら #CIRC!
        let mut b = crate::Book::new();
        b.sheets[0].set(Pos::parse("A1").unwrap(), Cell::input("=A1/2+1"));
        recalc_book(&mut b, 0);
        assert_eq!(
            b.sheets[0].value(Pos::parse("A1").unwrap()).display(),
            "#CIRC!",
            "反復なしで循環が通った"
        );
        b.calc_iter = Some((100, 1e-9));
        recalc_book(&mut b, 0);
        let got = b.sheets[0].value(Pos::parse("A1").unwrap()).as_number();
        assert!((got - 2.0).abs() < 1e-6, "不動点に収束しない: {got}");
        // 相互参照(A2=B2+1, B2=A2 は発散 — 上限で止まりエラーにならない)
        b.sheets[0].set(Pos::parse("A2").unwrap(), Cell::input("=B2+1"));
        b.sheets[0].set(Pos::parse("B2").unwrap(), Cell::input("=A2"));
        recalc_book(&mut b, 0);
        let a2 = b.sheets[0].value(Pos::parse("A2").unwrap());
        assert!(matches!(a2, Value::Number(_)), "上限で止まらずエラー: {a2:?}");
    }

    #[test]
    fn circular_references_are_detected() {
        let sh = s(&[("A1", "=B1+1"), ("B1", "=A1+1")]);
        assert!(v(&sh, "A1").contains("CIRC") || v(&sh, "B1").contains("CIRC"),
            "循環を検出していない: A1={} B1={}", v(&sh, "A1"), v(&sh, "B1"));
    }

    #[test]
    fn an_unknown_function_is_a_name_error() {
        // XLOOKUP も実装済みになった(2026-08-05)ので、本当に無い名前で確かめる
        let sh = s(&[("A1", "=NAINAMAE(1,B1:C9,2)")]);
        assert_eq!(v(&sh, "A1"), "#NAME?", "できないものはできないと言う");
    }

    #[test]
    fn a_broken_formula_does_not_panic() {
        for f in ["=1+", "=(1+2", "=SUM(", "=@#$", "=A1+"] {
            let sh = s(&[("A1", "1"), ("Z9", f)]);
            let got = v(&sh, "Z9");
            assert!(got.starts_with('#'), "{f} → {got}(エラー値になっていない)");
        }
    }
}

#[cfg(test)]
mod more_fn_tests {
    use crate::{Cell, Pos, Sheet, Value};

    fn eval(formula: &str, data: &[(&str, f64)]) -> Value {
        let mut s = Sheet { name: "表".into(), ..Default::default() };
        for (a1, n) in data {
            s.set(Pos::parse(a1).unwrap(), Cell {
                formula: None, value: Value::Number(*n), fmt: Default::default() });
        }
        let out = Pos::parse("Z1").unwrap();
        // 式は = を外して持つ約束(Cell::input と同じ形にする)
        s.set(out, Cell::input(formula));
        crate::calc::recalc(&mut s);
        s.get(out).unwrap().value.clone()
    }

    fn n(formula: &str) -> f64 {
        match eval(formula, &[]) {
            Value::Number(x) => x,
            v => panic!("数でない: {v:?}"),
        }
    }

    #[test]
    fn rounding_down_and_up() {
        assert!((n("=ROUNDDOWN(3.567,2)") - 3.56).abs() < 1e-9);
        assert!((n("=ROUNDUP(3.501,1)") - 3.6).abs() < 1e-9);
        // 負の数で符号が入れ替わらない
        assert!((n("=ROUNDUP(-3.501,1)") + 3.6).abs() < 1e-9);
        assert!((n("=ROUNDDOWN(-3.567,2)") + 3.56).abs() < 1e-9);
    }

    #[test]
    fn the_modulus_cannot_divide_by_zero() {
        // 黙って0を返すと、集計が静かに狂う
        assert_eq!(eval("=MOD(10,0)", &[]), Value::Error("#DIV/0!".into()));
        assert!((n("=MOD(10,3)") - 1.0).abs() < 1e-9);
    }

    #[test]
    fn the_square_root_of_a_negative_is_an_error() {
        assert_eq!(eval("=SQRT(-1)", &[]), Value::Error("#NUM!".into()));
        assert!((n("=SQRT(9)") - 3.0).abs() < 1e-9);
    }

    #[test]
    fn conditional_sums() {
        let d = [("A1", 100.0), ("A2", 200.0), ("A3", 50.0)];
        assert!((match eval("=SUMIF(A1:A3,\">80\")", &d) {
            Value::Number(x) => x, v => panic!("{v:?}") } - 300.0).abs() < 1e-9);
        assert!((match eval("=COUNTIF(A1:A3,\">80\")", &d) {
            Value::Number(x) => x, v => panic!("{v:?}") } - 2.0).abs() < 1e-9);
    }

    #[test]
    fn text_can_be_sliced() {
        // 日本語は文字数で数える(バイトではない)
        assert_eq!(eval("=LEFT(\"サンプル商事\",2)", &[]), Value::Text("サン".into()));
        assert_eq!(eval("=RIGHT(\"サンプル商事\",3)", &[]), Value::Text("ル商事".into()));
        // MID は1始まり
        assert_eq!(eval("=MID(\"サンプル商事\",3,2)", &[]), Value::Text("プル".into()));
    }

    #[test]
    fn blanks_and_errors_can_be_told_apart() {
        assert_eq!(eval("=ISBLANK(A9)", &[]), Value::Bool(true));
        assert_eq!(eval("=ISBLANK(A1)", &[("A1", 5.0)]), Value::Bool(false));
    }

    #[test]
    fn functions_that_take_an_error() {
        // IFERROR は第1引数のエラーを捕まえて第2引数に落ちる
        // (以前は引数の先行エラー弾きで #N/A が素通りしていた)
        assert_eq!(eval("=IFERROR(MOD(1,0),\"×\")", &[]), Value::Text("×".into()));
        assert_eq!(eval("=IFERROR(A1,\"×\")", &[("A1", 5.0)]), Value::Number(5.0));
        // ISERROR も同じ弾きで壊れていた(エラーを見て TRUE を返せなかった)
        assert_eq!(eval("=ISERROR(MOD(1,0))", &[]), Value::Bool(true));
        assert_eq!(eval("=ISERROR(1)", &[]), Value::Bool(false));
        // IF は選ばなかった側のエラーを踏まない。条件のエラーは伝える
        assert_eq!(eval("=IF(1,\"可\",MOD(1,0))", &[]), Value::Text("可".into()));
        assert_eq!(eval("=IF(0,MOD(1,0),\"否\")", &[]), Value::Text("否".into()));
        assert_eq!(eval("=IF(MOD(1,0),1,2)", &[]), Value::Error("#DIV/0!".into()));
        // 選んだ側がエラーならそのまま伝える
        assert_eq!(eval("=IF(1,MOD(1,0),\"否\")", &[]), Value::Error("#DIV/0!".into()));
    }

    #[test]
    fn products_and_powers() {
        assert!((n("=PRODUCT(2,3,4)") - 24.0).abs() < 1e-9);
        assert!((n("=POWER(2,10)") - 1024.0).abs() < 1e-9);
    }

    #[test]
    fn text_formatting() {
        assert_eq!(eval("=TRIM(\"  余白  \")", &[]), Value::Text("余白".into()));
        assert_eq!(eval("=UPPER(\"abc\")", &[]), Value::Text("ABC".into()));
    }
}

#[cfg(test)]
mod name_tests {
    use super::*;
    use crate::Cell;

    #[test]
    fn a_name_can_be_used_in_a_formula() {
        let mut s = Sheet::new("表");
        s.set(Pos::parse("A1").unwrap(), Cell::input("100"));
        s.set(Pos::parse("B1").unwrap(), Cell::input("=単価*2"));
        s.names.push(crate::DefinedName::new("単価", "A1"));
        recalc(&mut s);
        assert_eq!(s.value(Pos::parse("B1").unwrap()), Value::Number(200.0),
            "名前が参照に展開されない");
    }

    #[test]
    fn a_range_name_works_in_sum() {
        let mut s = Sheet::new("表");
        for (r, v) in [(0, "10"), (1, "20"), (2, "30")] {
            s.set(Pos::new(r, 0), Cell::input(v));
        }
        s.set(Pos::new(3, 0), Cell::input("=SUM(明細)"));
        s.names.push(crate::DefinedName::new("明細", "A1:A3"));
        recalc(&mut s);
        assert_eq!(s.value(Pos::new(3, 0)), Value::Number(60.0));
    }

    #[test]
    fn a_partial_name_match_does_not_substitute() {
        let mut s = Sheet::new("表");
        for (p, v) in [("A1", "3"), ("B1", "5")] {
            s.set(Pos::parse(p).unwrap(), Cell::input(v));
        }
        s.set(Pos::new(1, 0), Cell::input("=単価計"));
        s.set(Pos::new(2, 0), Cell::input("=\"単価\"&A1"));
        s.names.push(crate::DefinedName::new("単価", "A1"));
        s.names.push(crate::DefinedName::new("単価計", "B1"));
        recalc(&mut s);
        assert_eq!(s.value(Pos::new(1, 0)), Value::Number(5.0));
        assert_eq!(s.value(Pos::new(2, 0)), Value::Text("単価3".into()));
    }
}

#[cfg(test)]
mod fn_ext_tests {
    use super::*;
    use crate::Cell;

    fn sheet_with(cells: &[(&str, &str)]) -> Sheet {
        let mut s = Sheet { name: "表".into(), ..Default::default() };
        for (a1, v) in cells {
            s.set(Pos::parse(a1).unwrap(), Cell::input(v));
        }
        s
    }

    fn value_of(s: &mut Sheet, f: &str) -> Value {
        s.set(Pos::parse("Z99").unwrap(), Cell::input(f));
        recalc(s);
        s.value(Pos::parse("Z99").unwrap())
    }

    #[test]
    fn vlookup_looks_up_a_table() {
        let mut s = sheet_with(&[
            ("A1", "甲"), ("B1", "100"),
            ("A2", "乙"), ("B2", "200"),
            ("A3", "丙"), ("B3", "300"),
        ]);
        assert_eq!(value_of(&mut s, "=VLOOKUP(\"乙\",A1:B3,2)"), Value::Number(200.0));
        assert_eq!(
            value_of(&mut s, "=VLOOKUP(\"丁\",A1:B3,2)"),
            Value::Error("#N/A".into()),
            "無い鍵は正直に #N/A"
        );
    }

    #[test]
    fn index_and_match_work_as_a_pair() {
        let mut s = sheet_with(&[
            ("A1", "品"), ("B1", "数"),
            ("A2", "筆"), ("B2", "12"),
            ("A3", "紙"), ("B3", "34"),
        ]);
        assert_eq!(value_of(&mut s, "=MATCH(\"紙\",A1:A3,0)"), Value::Number(3.0));
        assert_eq!(value_of(&mut s, "=INDEX(A1:B3,3,2)"), Value::Number(34.0));
        assert_eq!(
            value_of(&mut s, "=INDEX(B1:B3,MATCH(\"筆\",A1:A3,0))"),
            Value::Number(12.0),
            "INDEX+MATCH の常套が動かない"
        );
    }

    #[test]
    fn the_date_serial_round_trips_with_the_calendar() {
        let mut s = sheet_with(&[]);
        // 2026-08-04 の通し番号(1899-12-30 起点)
        let serial = match value_of(&mut s, "=DATE(2026,8,4)") {
            Value::Number(n) => n,
            v => panic!("数でない: {v:?}"),
        };
        assert_eq!(value_of(&mut s, &format!("=YEAR({serial})")), Value::Number(2026.0));
        assert_eq!(value_of(&mut s, &format!("=MONTH({serial})")), Value::Number(8.0));
        assert_eq!(value_of(&mut s, &format!("=DAY({serial})")), Value::Number(4.0));
        // 2026-08-04 は火曜(Excel の既定: 日=1 → 火=3)
        assert_eq!(value_of(&mut s, &format!("=WEEKDAY({serial})")), Value::Number(3.0));
        // The 1900 system has the fictitious 1900-02-29: Excel's DATE(1900,1,1) is 1 and DATE(1900,2,28) is 59
        // (checked in Excel 16.0 build 20625 on 2026-11-25), and it reads those serials back
        assert_eq!(value_of(&mut s, "=DATE(1900,1,1)"), Value::Number(1.0));
        assert_eq!(value_of(&mut s, "=DATE(1900,2,28)"), Value::Number(59.0));
        assert_eq!(value_of(&mut s, "=DATE(1900,2,29)"), Value::Number(60.0));
        assert_eq!(value_of(&mut s, "=DATE(1900,3,1)"), Value::Number(61.0));
        assert_eq!(value_of(&mut s, "=MONTH(60)"), Value::Number(2.0));
        assert_eq!(value_of(&mut s, "=DAY(60)"), Value::Number(29.0));
        assert_eq!(value_of(&mut s, "=DAY(59)"), Value::Number(28.0));
        // The number-format display and the weekday follow the same count (Excel shows serial 0 as 1900-01-00)
        let text = |s: &mut Sheet, f: &str| match value_of(s, f) {
            Value::Text(t) => t,
            v => panic!("not text: {v:?}"),
        };
        for (serial, date, wd) in [
            (0, "1900-01-00", "土"),
            (1, "1900-01-01", "日"),
            (2, "1900-01-02", "月"),
            (59, "1900-02-28", "火"),
            (60, "1900-02-29", "水"),
            (61, "1900-03-01", "木"),
            (62, "1900-03-02", "金"),
        ] {
            assert_eq!(text(&mut s, &format!("=TEXT({serial},\"yyyy-mm-dd\")")), date, "{serial}");
            assert_eq!(text(&mut s, &format!("=TEXT({serial},\"ddd\")")), wd, "{serial}");
        }
        assert_eq!(value_of(&mut s, "=WEEKDAY(1)"), Value::Number(1.0));
        assert_eq!(value_of(&mut s, "=WEEKDAY(61)"), Value::Number(5.0));
        // Excel 16.0 build 20625 (2026-11-26): serial 0 is in week 0 of the year
        assert_eq!(value_of(&mut s, "=WEEKNUM(0)"), Value::Number(0.0));
        assert_eq!(value_of(&mut s, "=WEEKNUM(1)"), Value::Number(1.0));
        assert_eq!(value_of(&mut s, "=WEEKNUM(8)"), Value::Number(2.0));
        assert_eq!(value_of(&mut s, "=ISOWEEKNUM(0)"), Value::Number(52.0));
    }

    #[test]
    fn financial_formulas_match_the_textbook_values() {
        let mut s = sheet_with(&[]);
        // 年利12%を月利1%、60回、100万円借入 → 月々の返済(教科書値 -22244.45…)
        let pmt = match value_of(&mut s, "=PMT(0.01,60,1000000)") {
            Value::Number(n) => n,
            v => panic!("数でない: {v:?}"),
        };
        assert!((pmt + 22244.45).abs() < 0.5, "PMT が教科書とずれる: {pmt}");
        // 利率0なら単純割り
        assert_eq!(value_of(&mut s, "=PMT(0,10,1000)"), Value::Number(-100.0));
        // FV: 毎月1万円・月利0.5%・12回
        let fv = match value_of(&mut s, "=FV(0.005,12,-10000)") {
            Value::Number(n) => n,
            v => panic!("数でない: {v:?}"),
        };
        assert!((fv - 123355.62).abs() < 1.0, "FV がずれる: {fv}");
    }
}

/// 第1段の拡充(2026-08-05)— 日常と帳票を閉じる約37個。
#[cfg(test)]
mod stage1_tests {
    use super::*;
    use crate::Cell;

    fn sheet_with(cells: &[(&str, &str)]) -> Sheet {
        let mut s = Sheet { name: "表".into(), ..Default::default() };
        for (a1, v) in cells {
            s.set(Pos::parse(a1).unwrap(), Cell::input(v));
        }
        s
    }

    fn value_of(s: &mut Sheet, f: &str) -> Value {
        s.set(Pos::parse("Z99").unwrap(), Cell::input(f));
        recalc(s);
        s.value(Pos::parse("Z99").unwrap())
    }

    fn n(s: &mut Sheet, f: &str) -> f64 {
        match value_of(s, f) {
            Value::Number(x) => x,
            v => panic!("{f} が数でない: {v:?}"),
        }
    }

    fn t(s: &mut Sheet, f: &str) -> String {
        match value_of(s, f) {
            Value::Text(x) => x,
            v => panic!("{f} が文字でない: {v:?}"),
        }
    }

    #[test]
    fn aggregation_with_several_conditions() {
        // 台帳: 品名・区分・金額
        let mut s = sheet_with(&[
            ("A1", "筆"), ("B1", "文具"), ("C1", "100"),
            ("A2", "紙"), ("B2", "文具"), ("C2", "200"),
            ("A3", "机"), ("B3", "家具"), ("C3", "900"),
            ("A4", "筆"), ("B4", "文具"), ("C4", "150"),
        ]);
        assert_eq!(n(&mut s, "=SUMIFS(C1:C4,B1:B4,\"文具\",A1:A4,\"筆\")"), 250.0);
        assert_eq!(n(&mut s, "=COUNTIFS(B1:B4,\"文具\",C1:C4,\">120\")"), 2.0);
        assert_eq!(n(&mut s, "=AVERAGEIF(B1:B4,\"文具\",C1:C4)"), 150.0);
        assert_eq!(n(&mut s, "=AVERAGEIFS(C1:C4,B1:B4,\"文具\")"), 150.0);
        assert_eq!(n(&mut s, "=MINIFS(C1:C4,B1:B4,\"文具\")"), 100.0);
        assert_eq!(n(&mut s, "=MAXIFS(C1:C4,B1:B4,\"文具\")"), 200.0);
        // 1件も合わない MINIFS は 0(Excel の約束)、AVERAGEIF は #DIV/0!
        assert_eq!(n(&mut s, "=MINIFS(C1:C4,B1:B4,\"食品\")"), 0.0);
        assert_eq!(
            value_of(&mut s, "=AVERAGEIF(B1:B4,\"食品\",C1:C4)"),
            Value::Error("#DIV/0!".into())
        );
    }

    #[test]
    fn three_argument_sumif_can_use_a_separate_sum_range() {
        // =SUMIF(条件範囲, 条件, 合計範囲) — Excel で最も多い書き方。
        // 条件は B 列で見て、足すのは C 列
        let mut s = sheet_with(&[
            ("A1", "筆"), ("B1", "文具"), ("C1", "100"),
            ("A2", "紙"), ("B2", "文具"), ("C2", "200"),
            ("A3", "机"), ("B3", "家具"), ("C3", "900"),
        ]);
        assert_eq!(n(&mut s, "=SUMIF(B1:B3,\"文具\",C1:C3)"), 300.0);
        // 3つ目を省いたら、条件を見た範囲そのものを足す
        assert_eq!(n(&mut s, "=SUMIF(C1:C3,\">150\")"), 1100.0);
        // 1件も合わなければ 0(Excel の約束)
        assert_eq!(n(&mut s, "=SUMIF(B1:B3,\"食品\",C1:C3)"), 0.0);
        // The range of the sums starts at its first cell and has the size of the range of the
        // criterion, whatever its own size is (Excel)
        assert_eq!(n(&mut s, "=SUMIF(B1:B3,\"文具\",C1:C2)"), 300.0);
        assert_eq!(n(&mut s, "=SUMIF(B1:B3,\"家具\",C1)"), 900.0);
    }

    #[test]
    fn sumproduct_multiplies_and_adds() {
        let mut s = sheet_with(&[
            ("A1", "4"), ("B1", "100"),
            ("A2", "2"), ("B2", "250"),
        ]);
        assert_eq!(n(&mut s, "=SUMPRODUCT(A1:A2,B1:B2)"), 900.0);
        assert_eq!(
            value_of(&mut s, "=SUMPRODUCT(A1:A2,B1:B1)"),
            Value::Error("#VALUE!".into()),
            "大きさ違いを黙って計算しない"
        );
    }

    #[test]
    fn ifs_switch_and_choose() {
        let mut s = sheet_with(&[("A1", "85")]);
        assert_eq!(
            t(&mut s, "=IFS(A1>=90,\"秀\",A1>=80,\"優\",TRUE,\"可\")"),
            "優"
        );
        assert_eq!(
            value_of(&mut s, "=IFS(A1>=90,\"秀\")"),
            Value::Error("#N/A".into()),
            "どれも真でないなら正直に #N/A"
        );
        // 選ばなかった枝のエラー(1/0)を踏まない
        assert_eq!(t(&mut s, "=IFS(TRUE,\"良\",TRUE,1/0)"), "良");
        assert_eq!(t(&mut s, "=SWITCH(2,1,\"甲\",2,\"乙\",\"他\")"), "乙");
        assert_eq!(t(&mut s, "=SWITCH(9,1,\"甲\",2,\"乙\",\"他\")"), "他");
        assert_eq!(t(&mut s, "=CHOOSE(2,\"松\",\"竹\",\"梅\")"), "竹");
        assert_eq!(
            value_of(&mut s, "=CHOOSE(9,\"松\",\"竹\")"),
            Value::Error("#VALUE!".into())
        );
    }

    #[test]
    fn xlookup_looks_up_by_exact_match() {
        let mut s = sheet_with(&[
            ("A1", "F-01"), ("B1", "防火戸"),
            ("A2", "F-02"), ("B2", "防火ダンパー"),
        ]);
        assert_eq!(t(&mut s, "=XLOOKUP(\"F-02\",A1:A2,B1:B2)"), "防火ダンパー");
        assert_eq!(
            value_of(&mut s, "=XLOOKUP(\"F-09\",A1:A2,B1:B2)"),
            Value::Error("#N/A".into())
        );
        assert_eq!(t(&mut s, "=XLOOKUP(\"F-09\",A1:A2,B1:B2,\"該当なし\")"), "該当なし");
    }

    #[test]
    fn date_arithmetic_follows_the_calendar() {
        let mut s = sheet_with(&[]);
        // 2026-08-05 から: 月末・翌月・月をまたぐ日の丸め
        assert_eq!(
            n(&mut s, "=EOMONTH(DATE(2026,8,5),0)"),
            n(&mut s, "=DATE(2026,8,31)")
        );
        assert_eq!(
            n(&mut s, "=EDATE(DATE(2026,8,5),1)"),
            n(&mut s, "=DATE(2026,9,5)")
        );
        // 1/31 の1ヶ月後は 2/28(在らぬ 2/31 を作らない)
        assert_eq!(
            n(&mut s, "=EDATE(DATE(2026,1,31),1)"),
            n(&mut s, "=DATE(2026,2,28)")
        );
        // 12月から年をまたぐ
        assert_eq!(
            n(&mut s, "=EOMONTH(DATE(2026,12,1),0)"),
            n(&mut s, "=DATE(2026,12,31)")
        );
        assert_eq!(n(&mut s, "=DATEDIF(DATE(2020,4,1),DATE(2026,8,5),\"Y\")"), 6.0);
        assert_eq!(n(&mut s, "=DATEDIF(DATE(2026,5,1),DATE(2026,8,5),\"M\")"), 3.0);
        assert_eq!(n(&mut s, "=DATEDIF(DATE(2026,8,1),DATE(2026,8,5),\"D\")"), 4.0);
        assert_eq!(
            n(&mut s, "=DATEVALUE(\"2026/8/5\")"),
            n(&mut s, "=DATE(2026,8,5)")
        );
        assert_eq!(
            n(&mut s, "=DATEVALUE(\"2026年8月5日\")"),
            n(&mut s, "=DATE(2026,8,5)")
        );
        // 時刻
        assert_eq!(n(&mut s, "=TIME(6,0,0)"), 0.25);
        assert_eq!(n(&mut s, "=HOUR(TIME(18,30,45))"), 18.0);
        assert_eq!(n(&mut s, "=MINUTE(TIME(18,30,45))"), 30.0);
        assert_eq!(n(&mut s, "=SECOND(TIME(18,30,45))"), 45.0);
    }

    #[test]
    fn working_day_arithmetic() {
        let mut s = sheet_with(&[]);
        // 2026-08-05 は水曜。3営業日後は月曜(8/10)
        assert_eq!(
            n(&mut s, "=WORKDAY(DATE(2026,8,5),3)"),
            n(&mut s, "=DATE(2026,8,10)")
        );
        // 休みを教えれば飛ばす(8/10 を祝日に)
        assert_eq!(
            n(&mut s, "=WORKDAY(DATE(2026,8,5),3,DATE(2026,8,10))"),
            n(&mut s, "=DATE(2026,8,11)")
        );
        // 8/3(月)〜8/9(日)の平日は5日
        assert_eq!(
            n(&mut s, "=NETWORKDAYS(DATE(2026,8,3),DATE(2026,8,9))"),
            5.0
        );
    }

    #[test]
    fn string_tools() {
        let mut s = sheet_with(&[]);
        assert_eq!(t(&mut s, "=SUBSTITUTE(\"防火戸の戸\",\"戸\",\"扉\")"), "防火扉の扉");
        assert_eq!(t(&mut s, "=SUBSTITUTE(\"防火戸の戸\",\"戸\",\"扉\",2)"), "防火戸の扉");
        assert_eq!(n(&mut s, "=FIND(\"戸\",\"防火戸の戸\")"), 3.0);
        assert_eq!(n(&mut s, "=FIND(\"戸\",\"防火戸の戸\",4)"), 5.0);
        assert_eq!(
            value_of(&mut s, "=FIND(\"X\",\"防火戸\")"),
            Value::Error("#VALUE!".into())
        );
        assert_eq!(n(&mut s, "=SEARCH(\"abc\",\"xxABCxx\")"), 3.0, "SEARCH は大小を見ない");
        assert_eq!(n(&mut s, "=VALUE(\"¥1,234\")"), 1234.0);
        assert_eq!(n(&mut s, "=VALUE(\"25%\")"), 0.25);
        assert_eq!(t(&mut s, "=TEXTJOIN(\"、\",TRUE,\"松\",\"\",\"竹\")"), "松、竹");
        assert_eq!(t(&mut s, "=TEXTJOIN(\"-\",FALSE,\"a\",\"\",\"b\")"), "a--b");
        assert_eq!(t(&mut s, "=REPT(\"は\",3)"), "ははは");
        assert_eq!(t(&mut s, "=CHAR(65)"), "A");
        assert_eq!(n(&mut s, "=CODE(\"A\")"), 65.0);
    }

    #[test]
    fn text_renders_through_a_number_format() {
        let mut s = sheet_with(&[]);
        assert_eq!(t(&mut s, "=TEXT(DATE(2026,8,5),\"yyyy/m/d\")"), "2026/8/5");
        assert_eq!(t(&mut s, "=TEXT(DATE(2026,8,5),\"yyyy年m月d日\")"), "2026年8月5日");
        // 2026-08-05 は水曜
        assert_eq!(t(&mut s, "=TEXT(DATE(2026,8,5),\"aaa\")"), "水");
        assert_eq!(t(&mut s, "=TEXT(DATE(2026,8,5),\"aaaa\")"), "水曜日");
        assert_eq!(t(&mut s, "=TEXT(TIME(9,5,0),\"h:mm\")"), "9:05");
        assert_eq!(t(&mut s, "=TEXT(1234567,\"#,##0\")"), "1,234,567", "数の形式も同じ道");
        assert_eq!(t(&mut s, "=TEXT(0.25,\"0%\")"), "25%");
    }

    #[test]
    fn functions_that_answer_a_position() {
        let mut s = sheet_with(&[("B2", "9")]);
        // Z99 で計算しているので、引数なしは自分の位置
        assert_eq!(n(&mut s, "=ROW()"), 99.0);
        assert_eq!(n(&mut s, "=COLUMN()"), 26.0);
        assert_eq!(n(&mut s, "=ROW(B2)"), 2.0);
        assert_eq!(n(&mut s, "=COLUMN(B2)"), 2.0);
        assert_eq!(n(&mut s, "=ROWS(A1:B3)"), 3.0);
        assert_eq!(n(&mut s, "=COLUMNS(A1:B3)"), 2.0);
    }

    #[test]
    fn rank_and_largest_first() {
        let mut s = sheet_with(&[
            ("A1", "70"), ("A2", "90"), ("A3", "80"), ("A4", "90"),
        ]);
        assert_eq!(n(&mut s, "=LARGE(A1:A4,1)"), 90.0);
        assert_eq!(n(&mut s, "=LARGE(A1:A4,3)"), 80.0);
        assert_eq!(n(&mut s, "=SMALL(A1:A4,1)"), 70.0);
        assert_eq!(n(&mut s, "=RANK(80,A1:A4)"), 3.0, "同値の90が2つで80は3位");
        assert_eq!(n(&mut s, "=RANK(90,A1:A4)"), 1.0, "同値は同順位");
        assert_eq!(n(&mut s, "=RANK(70,A1:A4,1)"), 1.0, "昇順なら最小が1位");
        assert_eq!(
            value_of(&mut s, "=LARGE(A1:A4,9)"),
            Value::Error("#NUM!".into())
        );
    }
}

/// 第2段の拡充(2026-08-05)— 統計・数学で「表計算らしさ」を出す約45個。
#[cfg(test)]
mod stage2_tests {
    use super::*;
    use crate::Cell;

    fn sheet_with(cells: &[(&str, &str)]) -> Sheet {
        let mut s = Sheet { name: "表".into(), ..Default::default() };
        for (a1, v) in cells {
            s.set(Pos::parse(a1).unwrap(), Cell::input(v));
        }
        s
    }

    fn value_of(s: &mut Sheet, f: &str) -> Value {
        s.set(Pos::parse("Z99").unwrap(), Cell::input(f));
        recalc(s);
        s.value(Pos::parse("Z99").unwrap())
    }

    fn n(s: &mut Sheet, f: &str) -> f64 {
        match value_of(s, f) {
            Value::Number(x) => x,
            v => panic!("{f} が数でない: {v:?}"),
        }
    }

    #[test]
    fn statistics_for_grading() {
        let mut s = sheet_with(&[
            ("A1", "70"), ("A2", "80"), ("A3", "80"), ("A4", "90"), ("A5", "100"),
        ]);
        assert_eq!(n(&mut s, "=MEDIAN(A1:A5)"), 80.0);
        assert_eq!(n(&mut s, "=MEDIAN(A1:A4)"), 80.0, "偶数個は真ん中2つの平均");
        assert_eq!(n(&mut s, "=MODE(A1:A5)"), 80.0);
        assert_eq!(
            value_of(&mut s, "=MODE(A1:A2)"),
            Value::Error("#N/A".into()),
            "重複が無ければ最頻値は無い"
        );
        // 母集団の分散: 平均84、偏差平方和 (196+16+16+36+256)=520 → 104
        assert!((n(&mut s, "=VARP(A1:A5)") - 104.0).abs() < 1e-9);
        assert!((n(&mut s, "=VAR(A1:A5)") - 130.0).abs() < 1e-9, "標本分散は n-1 で割る");
        assert!((n(&mut s, "=STDEVP(A1:A5)") - 104.0f64.sqrt()).abs() < 1e-9);
        assert!((n(&mut s, "=STDEV(A1:A5)") - 130.0f64.sqrt()).abs() < 1e-9);
        assert_eq!(
            value_of(&mut s, "=STDEV(A1)"),
            Value::Error("#DIV/0!".into()),
            "1個から標本標準偏差は出ない"
        );
        assert_eq!(n(&mut s, "=PERCENTILE(A1:A5,0.5)"), 80.0);
        assert_eq!(n(&mut s, "=PERCENTILE(A1:A5,0.25)"), 80.0);
        assert_eq!(n(&mut s, "=QUARTILE(A1:A5,0)"), 70.0, "第0四分位は最小");
        assert_eq!(n(&mut s, "=QUARTILE(A1:A5,4)"), 100.0, "第4四分位は最大");
        assert_eq!(n(&mut s, "=SUMSQ(3,4)"), 25.0);
    }

    #[test]
    fn correlation_and_regression() {
        // y = 2x + 1 きっかり(相関1・傾き2・切片1)
        let mut s = sheet_with(&[
            ("A1", "1"), ("B1", "3"),
            ("A2", "2"), ("B2", "5"),
            ("A3", "3"), ("B3", "7"),
        ]);
        assert!((n(&mut s, "=CORREL(A1:A3,B1:B3)") - 1.0).abs() < 1e-12);
        assert!((n(&mut s, "=SLOPE(B1:B3,A1:A3)") - 2.0).abs() < 1e-12);
        assert!((n(&mut s, "=INTERCEPT(B1:B3,A1:A3)") - 1.0).abs() < 1e-12);
        assert!((n(&mut s, "=FORECAST(10,B1:B3,A1:A3)") - 21.0).abs() < 1e-12);
        assert_eq!(
            value_of(&mut s, "=CORREL(A1:A3,B1:B2)"),
            Value::Error("#N/A".into()),
            "大きさ違いを黙って計算しない"
        );
    }

    #[test]
    fn combinatorics_and_number_theory() {
        let mut s = sheet_with(&[]);
        assert_eq!(n(&mut s, "=FACT(5)"), 120.0);
        assert_eq!(n(&mut s, "=COMBIN(10,3)"), 120.0);
        assert_eq!(n(&mut s, "=PERMUT(10,3)"), 720.0);
        assert_eq!(n(&mut s, "=GCD(12,18,24)"), 6.0);
        assert_eq!(n(&mut s, "=LCM(4,6)"), 12.0);
        assert_eq!(value_of(&mut s, "=FACT(200)"), Value::Error("#NUM!".into()));
    }

    #[test]
    fn trigonometry_and_logarithms() {
        let mut s = sheet_with(&[]);
        assert!((n(&mut s, "=SIN(PI()/2)") - 1.0).abs() < 1e-12);
        assert!((n(&mut s, "=COS(0)") - 1.0).abs() < 1e-12);
        assert!((n(&mut s, "=TAN(PI()/4)") - 1.0).abs() < 1e-12);
        assert!((n(&mut s, "=DEGREES(PI())") - 180.0).abs() < 1e-12);
        assert!((n(&mut s, "=RADIANS(180)") - std::f64::consts::PI).abs() < 1e-12);
        assert!((n(&mut s, "=ASIN(1)") - std::f64::consts::FRAC_PI_2).abs() < 1e-12);
        // Excel の約束: ATAN2(x, y) で点 (1,1) は 45度
        assert!((n(&mut s, "=ATAN2(1,1)") - std::f64::consts::FRAC_PI_4).abs() < 1e-12);
        assert!((n(&mut s, "=EXP(1)") - std::f64::consts::E).abs() < 1e-12);
        assert!((n(&mut s, "=LN(EXP(2))") - 2.0).abs() < 1e-12);
        assert_eq!(n(&mut s, "=LOG10(1000)"), 3.0);
        assert_eq!(n(&mut s, "=LOG(8,2)"), 3.0);
        assert_eq!(n(&mut s, "=LOG(100)"), 2.0, "底の既定は10");
        assert_eq!(value_of(&mut s, "=LN(0)"), Value::Error("#NUM!".into()));
        assert_eq!(value_of(&mut s, "=ASIN(2)"), Value::Error("#NUM!".into()));
    }

    #[test]
    fn the_rounding_family() {
        let mut s = sheet_with(&[]);
        assert_eq!(n(&mut s, "=CEILING(6.1,2)"), 8.0);
        assert_eq!(n(&mut s, "=FLOOR(6.9,2)"), 6.0);
        assert_eq!(n(&mut s, "=CEILING(-2.5,-2)"), -4.0, "負の基準は0から遠ざかる");
        assert_eq!(n(&mut s, "=MROUND(7,3)"), 6.0);
        assert_eq!(n(&mut s, "=MROUND(8,3)"), 9.0);
        assert_eq!(n(&mut s, "=EVEN(3)"), 4.0);
        assert_eq!(n(&mut s, "=EVEN(-3)"), -4.0, "0から遠ざかる");
        assert_eq!(n(&mut s, "=ODD(2)"), 3.0);
        assert_eq!(n(&mut s, "=SIGN(-5)"), -1.0);
        assert_eq!(n(&mut s, "=SIGN(0)"), 0.0);
        assert_eq!(
            value_of(&mut s, "=CEILING(2.5,-2)"),
            Value::Error("#NUM!".into()),
            "符号違いを黙って丸めない"
        );
    }

    #[test]
    fn random_numbers_stay_in_range() {
        let mut s = sheet_with(&[]);
        for _ in 0..20 {
            let r = n(&mut s, "=RAND()");
            assert!((0.0..1.0).contains(&r), "RAND が範囲外: {r}");
            let d = n(&mut s, "=RANDBETWEEN(1,6)");
            assert!((1.0..=6.0).contains(&d) && d.fract() == 0.0, "さいころが変: {d}");
        }
        assert_eq!(value_of(&mut s, "=RANDBETWEEN(6,1)"), Value::Error("#NUM!".into()));
    }

    #[test]
    fn information_functions() {
        let mut s = sheet_with(&[("A1", "9"), ("A2", "文字")]);
        assert_eq!(value_of(&mut s, "=ISNUMBER(A1)"), Value::Bool(true));
        assert_eq!(value_of(&mut s, "=ISNUMBER(A2)"), Value::Bool(false));
        assert_eq!(value_of(&mut s, "=ISNUMBER(1/0)"), Value::Bool(false), "エラーは数でない");
        assert_eq!(value_of(&mut s, "=ISTEXT(A2)"), Value::Bool(true));
        assert_eq!(value_of(&mut s, "=ISEVEN(4)"), Value::Bool(true));
        assert_eq!(value_of(&mut s, "=ISODD(4)"), Value::Bool(false));
        assert_eq!(n(&mut s, "=COUNTBLANK(A1:A5)"), 3.0);
    }
}

/// 第3段の拡充(2026-08-05)— 計算で決まる参照とスピル。
#[cfg(test)]
mod stage3_tests {
    use super::*;
    use crate::Cell;

    fn sheet_with(cells: &[(&str, &str)]) -> Sheet {
        let mut s = Sheet { name: "表".into(), ..Default::default() };
        for (a1, v) in cells {
            s.set(Pos::parse(a1).unwrap(), Cell::input(v));
        }
        s
    }

    fn v(s: &Sheet, a1: &str) -> Value {
        s.value(Pos::parse(a1).unwrap())
    }

    #[test]
    fn offset_shifts_a_reference() {
        let mut s = sheet_with(&[
            ("A1", "10"), ("B1", "20"),
            ("A2", "30"), ("B2", "40"),
            ("A3", "50"),
            ("Z1", "=OFFSET(A1,1,1)"),
            ("Z2", "=SUM(OFFSET(A1,0,0,3,1))"),
            ("Z3", "=OFFSET(A1,-1,0)"),
            ("Z4", "=OFFSET(A1,0,0,2,2)"),
        ]);
        recalc(&mut s);
        assert_eq!(v(&s, "Z1"), Value::Number(40.0), "1行1列ずらして B2");
        assert_eq!(v(&s, "Z2"), Value::Number(90.0), "高さ3の範囲を SUM に渡す");
        assert_eq!(v(&s, "Z3"), Value::Error("#REF!".into()), "表の外は正直に #REF!");
        assert_eq!(v(&s, "Z4"), Value::Error("#VALUE!".into()),
            "複数セルを1セルの場所に置けない");
    }

    #[test]
    fn indirect_resolves_a_reference_from_text() {
        let mut s = sheet_with(&[
            ("B2", "99"),
            ("C1", "2"),
            ("Z1", "=INDIRECT(\"B2\")"),
            ("Z2", "=INDIRECT(\"B\"&C1)"),
            ("Z3", "=SUM(INDIRECT(\"B1:B3\"))"),
            ("Z4", "=INDIRECT(\"別の表!A1\")"),
            ("Z5", "=INDIRECT(\"ほげ\")"),
        ]);
        recalc(&mut s);
        assert_eq!(v(&s, "Z1"), Value::Number(99.0));
        assert_eq!(v(&s, "Z2"), Value::Number(99.0), "組み立てた参照が解けない");
        assert_eq!(v(&s, "Z3"), Value::Number(99.0), "範囲の間接参照が関数に渡らない");
        assert_eq!(v(&s, "Z4"), Value::Error("#REF!".into()),
            "別のシートはまだ — 黙って自シートと読まない");
        assert_eq!(v(&s, "Z5"), Value::Error("#REF!".into()));
    }

    #[test]
    fn indirection_keeps_up_when_the_target_is_a_formula() {
        // A1 は B1 を間接参照、B1 は C1 の式 — 依存が読めないので複数周で収束
        let mut s = sheet_with(&[
            ("A1", "=INDIRECT(\"B1\")"),
            ("B1", "=C1+1"),
            ("C1", "5"),
        ]);
        recalc(&mut s);
        assert_eq!(v(&s, "A1"), Value::Number(6.0), "1周目の古い値で止まっている");
    }

    #[test]
    fn sequence_spills() {
        let mut s = sheet_with(&[("A1", "=SEQUENCE(3,2)")]);
        recalc(&mut s);
        for (a1, n) in [("A1", 1.0), ("B1", 2.0), ("A2", 3.0), ("B2", 4.0),
                        ("A3", 5.0), ("B3", 6.0)] {
            assert_eq!(v(&s, a1), Value::Number(n), "{a1} が違う");
        }
        assert_eq!(s.spills.get(&Pos::parse("A1").unwrap()), Some(&(3, 2)));
        // 縮めたら残骸は消える
        s.set(Pos::parse("A1").unwrap(), Cell::input("=SEQUENCE(2,1)"));
        recalc(&mut s);
        assert_eq!(v(&s, "A2"), Value::Number(2.0));
        assert_eq!(v(&s, "A3"), Value::Empty, "縮めた後に残骸が残った");
        assert_eq!(v(&s, "B1"), Value::Empty);
        assert_eq!(s.spills.get(&Pos::parse("A1").unwrap()), Some(&(2, 1)));
    }

    #[test]
    fn text_and_range_of_binomial_missing_from_libreoffice() {
        // この3つは LibreOffice に無いので答えの表に載らない。
        // 正は Excel の公式ドキュメントの例
        let mut s = sheet_with(&[
            ("A1", "=BINOM.DIST.RANGE(60,0.75,48)"),
            ("A2", "=BINOM.DIST.RANGE(60,0.75,45,50)"),
            ("A3", "=ARRAYTOTEXT({1,2;3,4})"),
            ("A4", "=ARRAYTOTEXT({1,\"あ\";3,4},1)"),
            ("A5", "=VALUETOTEXT(\"あい\",1)"),
            ("A6", "=VALUETOTEXT(1.25)"),
        ]);
        recalc(&mut s);
        let n = |a1: &str| match v(&s, a1) {
            Value::Number(x) => x,
            other => panic!("{a1} が数でない: {other:?}"),
        };
        assert!((n("A1") - 0.083_974_967_429_051).abs() < 1e-12);
        assert!((n("A2") - 0.523_629_793_471_887).abs() < 1e-12);
        assert_eq!(v(&s, "A3"), Value::Text("1, 2, 3, 4".into()));
        assert_eq!(v(&s, "A4"), Value::Text("{1,\"あ\";3,4}".into()));
        assert_eq!(v(&s, "A5"), Value::Text("\"あい\"".into()));
        assert_eq!(v(&s, "A6"), Value::Text("1.25".into()));
    }

    #[test]
    fn array_constants_pass_into_functions_and_spill() {
        let mut s = sheet_with(&[
            ("A1", "=SUM({1,2;3,4})"),
            ("A2", "=VLOOKUP(2,{1,10;2,20},2,FALSE)"),
            ("A3", "=SUM({-1,2})"),
            ("A4", "=SUM({1,2,3}*{2,2,2})"),
            ("C1", "={5,6;7,8}"),
        ]);
        recalc(&mut s);
        assert_eq!(v(&s, "A1"), Value::Number(10.0));
        assert_eq!(v(&s, "A2"), Value::Number(20.0), "表を引く関数に形が渡らない");
        assert_eq!(v(&s, "A3"), Value::Number(1.0), "負の符号が読めない");
        assert_eq!(v(&s, "A4"), Value::Number(12.0), "要素ごとの演算が効かない");
        // 単独の配列定数は隣へあふれる
        for (a1, n) in [("C1", 5.0), ("D1", 6.0), ("C2", 7.0), ("D2", 8.0)] {
            assert_eq!(v(&s, a1), Value::Number(n), "{a1} が違う");
        }
        assert_eq!(s.spills.get(&Pos::parse("C1").unwrap()), Some(&(2, 2)));
    }

    #[test]
    fn an_occupied_cell_blocks_the_spill() {
        let mut s = sheet_with(&[
            ("A1", "=SEQUENCE(3,1)"),
            ("A3", "既にある"),
        ]);
        recalc(&mut s);
        assert_eq!(v(&s, "A1"), Value::Error("#SPILL!".into()),
            "先客を黙って潰してはいけない");
        assert_eq!(v(&s, "A3"), Value::Text("既にある".into()), "先客が消えた");
        assert_eq!(v(&s, "A2"), Value::Empty, "途中まで書いてはいけない");
        // 先客がどけば次の再計算であふれる
        s.set(Pos::parse("A3").unwrap(), Cell::default());
        recalc(&mut s);
        assert_eq!(v(&s, "A1"), Value::Number(1.0));
        assert_eq!(v(&s, "A3"), Value::Number(3.0));
    }

    #[test]
    fn filter_sort_and_unique() {
        let mut s = sheet_with(&[
            ("A1", "筆"), ("B1", "100"), ("C1", "1"),
            ("A2", "紙"), ("B2", "300"), ("C2", "0"),
            ("A3", "机"), ("B3", "200"), ("C3", "1"),
            ("E1", "=FILTER(A1:B3,C1:C3)"),
            ("H1", "=SORT(A1:B3,2,-1)"),
            ("K1", "=UNIQUE(C1:C3)"),
            ("M1", "=FILTER(A1:B3,B1:B3>999,\"該当なし\")"),
        ]);
        recalc(&mut s);
        // FILTER: C=1 の行だけ
        assert_eq!(v(&s, "E1"), Value::Text("筆".into()));
        assert_eq!(v(&s, "F1"), Value::Number(100.0));
        assert_eq!(v(&s, "E2"), Value::Text("机".into()));
        // SORT: 金額の大きい順
        assert_eq!(v(&s, "H1"), Value::Text("紙".into()));
        assert_eq!(v(&s, "H2"), Value::Text("机".into()));
        assert_eq!(v(&s, "H3"), Value::Text("筆".into()));
        // UNIQUE: 1 と 0
        assert_eq!(v(&s, "K1"), Value::Number(1.0));
        assert_eq!(v(&s, "K2"), Value::Number(0.0));
        assert_eq!(s.spills.get(&Pos::parse("K1").unwrap()), Some(&(2, 1)));
        // 1件も無いときは第3引数
        assert_eq!(v(&s, "M1"), Value::Text("該当なし".into()));
    }

    #[test]
    fn a_spill_leaves_its_record() {
        // xlsx を往復する分は sheet の側(交換の受け持ち)に置いてあります
        let mut s = sheet_with(&[("A1", "=SEQUENCE(3,1)"), ("C1", "=SUM(A1:A3)")]);
        recalc(&mut s);
        assert_eq!(v(&s, "C1"), Value::Number(6.0), "スピルの結果を普通の式が拾えない");
        assert_eq!(s.spills.get(&Pos::parse("A1").unwrap()), Some(&(3, 1)),
            "スピルの記録が残らない");
    }

    #[test]
    fn an_array_formula_combined_with_operators_spills_too() {
        // 2026-08-05 まで #配列単独 と断っていた形。要素ごとに計算して広がる
        let mut s = sheet_with(&[("A1", "=SEQUENCE(3,1)+1")]);
        recalc(&mut s);
        assert_eq!(v(&s, "A1"), Value::Number(2.0));
        assert_eq!(v(&s, "A2"), Value::Number(3.0));
        assert_eq!(v(&s, "A3"), Value::Number(4.0));
    }
}

/// 第4段の拡充(2026-08-05)— Excel で作った実物のファイルが読める穴埋め。
#[cfg(test)]
mod stage4_tests {
    use super::*;
    use crate::Cell;

    fn sheet_with(cells: &[(&str, &str)]) -> Sheet {
        let mut s = Sheet { name: "表".into(), ..Default::default() };
        for (a1, v) in cells {
            s.set(Pos::parse(a1).unwrap(), Cell::input(v));
        }
        s
    }

    fn value_of(s: &mut Sheet, f: &str) -> Value {
        s.set(Pos::parse("Z99").unwrap(), Cell::input(f));
        recalc(s);
        s.value(Pos::parse("Z99").unwrap())
    }

    fn n(s: &mut Sheet, f: &str) -> f64 {
        match value_of(s, f) {
            Value::Number(x) => x,
            v => panic!("{f} が数でない: {v:?}"),
        }
    }

    fn t(s: &mut Sheet, f: &str) -> String {
        match value_of(s, f) {
            Value::Text(x) => x,
            v => panic!("{f} が文字でない: {v:?}"),
        }
    }

    #[test]
    fn subtotal_is_the_filter_staple() {
        let mut s = sheet_with(&[
            ("A1", "10"), ("A2", "20"), ("A3", "30"), ("A4", "文字"),
        ]);
        assert_eq!(n(&mut s, "=SUBTOTAL(9,A1:A4)"), 60.0, "9=SUM");
        assert_eq!(n(&mut s, "=SUBTOTAL(109,A1:A4)"), 60.0, "109 も SUM と同じに扱う");
        assert_eq!(n(&mut s, "=SUBTOTAL(1,A1:A3)"), 20.0, "1=AVERAGE");
        assert_eq!(n(&mut s, "=SUBTOTAL(2,A1:A4)"), 3.0, "2=COUNT(数だけ)");
        assert_eq!(n(&mut s, "=SUBTOTAL(3,A1:A4)"), 4.0, "3=COUNTA");
        assert_eq!(n(&mut s, "=SUBTOTAL(4,A1:A3)"), 30.0);
        assert_eq!(n(&mut s, "=SUBTOTAL(5,A1:A3)"), 10.0);
    }

    #[test]
    fn renamed_and_selection_functions() {
        let mut s = sheet_with(&[("A1", "70"), ("A2", "90"), ("A3", "90")]);
        assert_eq!(t(&mut s, "=CONCAT(\"防火\",\"戸\")"), "防火戸");
        assert_eq!(t(&mut s, "=IFNA(NA(),\"無し\")"), "無し");
        assert_eq!(value_of(&mut s, "=ISNA(NA())"), Value::Bool(true));
        assert_eq!(value_of(&mut s, "=ISNA(1/0)"), Value::Bool(false), "#DIV/0! は NA でない");
        assert_eq!(value_of(&mut s, "=ISERR(1/0)"), Value::Bool(true));
        assert_eq!(n(&mut s, "=RANK.EQ(90,A1:A3)"), 1.0);
        assert_eq!(n(&mut s, "=RANK.AVG(90,A1:A3)"), 1.5, "同値2つの順位の平均");
        assert_eq!(value_of(&mut s, "=TRUE()"), Value::Bool(true), "括弧つきの TRUE()");
        assert_eq!(t(&mut s, "=HYPERLINK(\"https://例\",\"表示名\")"), "表示名");
    }

    #[test]
    fn the_new_rounding_and_quotient() {
        let mut s = sheet_with(&[]);
        assert_eq!(n(&mut s, "=CEILING.MATH(6.1)"), 7.0, "基準の既定は1");
        assert_eq!(n(&mut s, "=CEILING.MATH(-6.1,2)"), -6.0, "負は0へ寄るのが既定");
        assert_eq!(n(&mut s, "=FLOOR.MATH(-6.1,2)"), -8.0);
        assert_eq!(n(&mut s, "=QUOTIENT(7,2)"), 3.0);
        assert_eq!(n(&mut s, "=QUOTIENT(-7,2)"), -3.0, "商は0へ切る");
        assert_eq!(value_of(&mut s, "=QUOTIENT(7,0)"), Value::Error("#DIV/0!".into()));
    }

    #[test]
    fn the_classic_lookup_and_transpose() {
        let mut s = sheet_with(&[
            ("A1", "10"), ("B1", "甲"),
            ("A2", "20"), ("B2", "乙"),
            ("A3", "30"), ("B3", "丙"),
            ("D1", "=LOOKUP(25,A1:A3,B1:B3)"),
            ("E1", "=TRANSPOSE(A1:B3)"),
        ]);
        recalc(&mut s);
        assert_eq!(s.value(Pos::parse("D1").unwrap()), Value::Text("乙".into()),
            "25以下でいちばん大きい 20 の行");
        // 3行2列 → 2行3列にあふれる
        assert_eq!(s.value(Pos::parse("E1").unwrap()), Value::Number(10.0));
        assert_eq!(s.value(Pos::parse("G1").unwrap()), Value::Number(30.0));
        assert_eq!(s.value(Pos::parse("E2").unwrap()), Value::Text("甲".into()));
        assert_eq!(s.value(Pos::parse("G2").unwrap()), Value::Text("丙".into()));
    }

    #[test]
    fn date_weeks_and_day_counts() {
        let mut s = sheet_with(&[]);
        assert_eq!(n(&mut s, "=DAYS(DATE(2026,8,5),DATE(2026,8,1))"), 4.0);
        assert_eq!(n(&mut s, "=DAYS360(DATE(2026,1,31),DATE(2026,3,1))"), 31.0,
            "30/360 の数え方");
        assert!((n(&mut s, "=YEARFRAC(DATE(2026,1,1),DATE(2026,7,1))") - 0.5).abs() < 1e-9);
        // 2026-01-01 は木曜 → 第1週。2026-08-05 は?(自前の暦で数える)
        assert_eq!(n(&mut s, "=WEEKNUM(DATE(2026,1,1))"), 1.0);
        assert_eq!(n(&mut s, "=ISOWEEKNUM(DATE(2026,1,1))"), 1.0,
            "木曜を含む週が ISO の第1週");
        assert_eq!(t(&mut s, "=ADDRESS(5,2)"), "$B$5");
        assert_eq!(t(&mut s, "=ADDRESS(5,2,4)"), "B5", "4=相対");
    }

    #[test]
    fn the_iterative_financial_solution() {
        let mut s = sheet_with(&[
            ("A1", "-1000"), ("A2", "500"), ("A3", "500"), ("A4", "500"),
        ]);
        // IRR: -1000 + 500/(1+r) + 500/(1+r)^2 + 500/(1+r)^3 = 0 → 約 23.4%
        let irr = n(&mut s, "=IRR(A1:A4)");
        assert!((irr - 0.2337).abs() < 0.001, "IRR がずれる: {irr}");
        // RATE: PMT(0.01,60,1000000) の逆算 → 月利1%
        let rate = n(&mut s, "=RATE(60,-22244.4477,1000000)");
        assert!((rate - 0.01).abs() < 1e-6, "RATE がずれる: {rate}");
        // NPV: 利率0なら単純合計
        assert!((n(&mut s, "=NPV(0,A2:A4)") - 1500.0).abs() < 1e-9);
    }

    #[test]
    fn the_rest_of_the_text_tools() {
        let mut s = sheet_with(&[]);
        assert_eq!(t(&mut s, "=PROPER(\"hello world\")"), "Hello World");
        assert_eq!(value_of(&mut s, "=EXACT(\"Abc\",\"abc\")"), Value::Bool(false));
        assert_eq!(value_of(&mut s, "=EXACT(\"戸\",\"戸\")"), Value::Bool(true));
        assert_eq!(t(&mut s, "=FIXED(1234.567,1)"), "1,234.6");
        assert_eq!(t(&mut s, "=YEN(1234567)"), "¥1,234,567.00");
        assert_eq!(t(&mut s, "=YEN(1234567,0)"), "¥1,234,567");
        assert_eq!(n(&mut s, "=NUMBERVALUE(\"1.234,56\",\",\",\".\")"), 1234.56,
            "欧州式の区切りも読める");
        assert_eq!(t(&mut s, "=T(\"文字\")"), "文字");
        assert_eq!(t(&mut s, "=T(123)"), "");
        assert_eq!(n(&mut s, "=N(TRUE)"), 1.0);
        assert_eq!(n(&mut s, "=TYPE(\"a\")"), 2.0);
        assert_eq!(n(&mut s, "=TYPE(1/0)"), 16.0, "エラーの型は16");
        assert_eq!(t(&mut s, "=UNICHAR(12354)"), "あ");
        assert_eq!(n(&mut s, "=UNICODE(\"あ\")"), 12354.0);
    }

    #[test]
    fn the_byte_length_family_counts_full_width_as_two() {
        let mut s = sheet_with(&[]);
        assert_eq!(n(&mut s, "=LENB(\"防火戸\")"), 6.0);
        assert_eq!(n(&mut s, "=LENB(\"abc\")"), 3.0);
        assert_eq!(n(&mut s, "=LENB(\"ｱｲｳ\")"), 3.0, "半角カナは1");
        assert_eq!(t(&mut s, "=LEFTB(\"防火戸\",4)"), "防火");
        assert_eq!(t(&mut s, "=LEFTB(\"防火戸\",3)"), "防", "半端な1バイトは取らない");
        assert_eq!(t(&mut s, "=RIGHTB(\"防火戸\",2)"), "戸");
        assert_eq!(t(&mut s, "=MIDB(\"防火戸\",3,2)"), "火");
    }

    #[test]
    fn full_width_and_half_width_conversion() {
        let mut s = sheet_with(&[]);
        assert_eq!(t(&mut s, "=ASC(\"ＡＢＣ１２３\")"), "ABC123");
        assert_eq!(t(&mut s, "=ASC(\"カタカナ\")"), "ｶﾀｶﾅ");
        assert_eq!(t(&mut s, "=ASC(\"ガンダム\")"), "ｶﾞﾝﾀﾞﾑ", "濁点は2文字に割れる");
        assert_eq!(t(&mut s, "=JIS(\"ｶﾞﾝﾀﾞﾑ\")"), "ガンダム", "濁点が1文字に組み直る");
        assert_eq!(t(&mut s, "=JIS(\"abc 123\")"), "ａｂｃ　１２３");
        // 往復して戻る
        assert_eq!(t(&mut s, "=JIS(ASC(\"パピプペポ・ヴ\"))"), "パピプペポ・ヴ");
    }

    #[test]
    fn japanese_era_text() {
        let mut s = sheet_with(&[]);
        assert_eq!(t(&mut s, "=DATESTRING(DATE(2026,8,5))"), "令和08年08月05日");
        assert_eq!(t(&mut s, "=DATESTRING(DATE(1989,1,7))"), "昭和64年01月07日",
            "改元の前日は前の元号");
        assert_eq!(t(&mut s, "=DATESTRING(DATE(1989,1,8))"), "平成01年01月08日");
        assert_eq!(t(&mut s, "=DATESTRING(DATE(2019,5,1))"), "令和01年05月01日");
    }

    #[test]
    fn the_a_suffixed_stats_count_text_as_zero() {
        let mut s = sheet_with(&[("A1", "10"), ("A2", "文字"), ("A3", "20")]);
        assert_eq!(n(&mut s, "=AVERAGEA(A1:A3)"), 10.0, "(10+0+20)/3");
        assert_eq!(n(&mut s, "=MAXA(A1:A3)"), 20.0);
        assert_eq!(n(&mut s, "=MINA(A1:A3)"), 0.0, "文字の0が最小");
    }
}

/// 残件の掃討(2026-08-05)— 和暦の表示形式・配列の入れ子・
/// ふりがな・別のシートへの間接参照。
#[cfg(test)]
mod stage5_tests {
    use super::*;
    use crate::Cell;

    fn sheet_with(cells: &[(&str, &str)]) -> Sheet {
        let mut s = Sheet { name: "表".into(), ..Default::default() };
        for (a1, v) in cells {
            s.set(Pos::parse(a1).unwrap(), Cell::input(v));
        }
        s
    }

    fn value_of(s: &mut Sheet, f: &str) -> Value {
        s.set(Pos::parse("Z99").unwrap(), Cell::input(f));
        recalc(s);
        s.value(Pos::parse("Z99").unwrap())
    }

    fn t(s: &mut Sheet, f: &str) -> String {
        match value_of(s, f) {
            Value::Text(x) => x,
            v => panic!("{f} が文字でない: {v:?}"),
        }
    }

    #[test]
    fn the_japanese_era_number_format() {
        let mut s = sheet_with(&[]);
        assert_eq!(t(&mut s, "=TEXT(DATE(2026,8,5),\"ggge年m月d日\")"), "令和8年8月5日");
        assert_eq!(t(&mut s, "=TEXT(DATE(2026,8,5),\"gge\")"), "令8");
        assert_eq!(t(&mut s, "=TEXT(DATE(2026,8,5),\"ge\")"), "R8");
        assert_eq!(t(&mut s, "=TEXT(DATE(1989,1,7),\"ggge年\")"), "昭和64年");
        assert_eq!(t(&mut s, "=TEXT(DATE(2026,8,5),\"ggg ee\")"), "令和 08", "ee は0詰め");
    }

    #[test]
    fn arrays_can_be_mixed_into_a_formula() {
        let mut s = sheet_with(&[
            ("A1", "10"), ("B1", "1"),
            ("A2", "20"), ("B2", "0"),
            ("A3", "30"), ("B3", "1"),
        ]);
        assert_eq!(value_of(&mut s, "=SUM(FILTER(A1:A3,B1:B3))"), Value::Number(40.0),
            "SUM(FILTER(…)) の定番が通らない");
        assert_eq!(value_of(&mut s, "=COUNTA(UNIQUE(B1:B3))"), Value::Number(2.0));
        assert_eq!(value_of(&mut s, "=SUM(SEQUENCE(10))"), Value::Number(55.0));
        assert_eq!(value_of(&mut s, "=SUM(FILTER(A1:A3,B1:B3))+1"), Value::Number(41.0),
            "集計に食わせた残りの四則も通る");
    }

    #[test]
    fn phonetic_reads_the_reading() {
        // 保存で読みが残るかは sheet の側(交換の受け持ち)で確かめます
        let mut s = sheet_with(&[("A1", "日本"), ("A2", "ふりがな無し")]);
        s.phonetics.insert(Pos::parse("A1").unwrap(), "ニホン".into());
        // PHONETIC 関数: 読みがあれば読み、無ければ字そのもの
        assert_eq!(value_of(&mut s, "=PHONETIC(A1)"), Value::Text("ニホン".into()));
        assert_eq!(value_of(&mut s, "=PHONETIC(A2)"), Value::Text("ふりがな無し".into()));
    }

    #[test]
    fn an_indirect_reference_to_another_sheet() {
        let mut book = crate::Book::new();
        book.sheets[0] = sheet_with(&[("A1", "=INDIRECT(\"台帳!B2\")"),
            ("A2", "=SUM(INDIRECT(\"台帳!B1:B3\"))"),
            ("A3", "=INDIRECT(\"'台帳'!B2\")")]);
        book.sheets[0].name = "表紙".into();
        let mut ledger = sheet_with(&[("B1", "10"), ("B2", "20"), ("B3", "=B1+B2")]);
        ledger.name = "台帳".into();
        book.sheets.push(ledger);
        recalc_all(&mut book);
        let v = |a1: &str| book.sheets[0].value(Pos::parse(a1).unwrap());
        assert_eq!(v("A1"), Value::Number(20.0), "別のシートの1セルが引けない");
        assert_eq!(v("A2"), Value::Number(60.0), "別のシートの範囲が SUM に渡らない");
        assert_eq!(v("A3"), Value::Number(20.0), "'名前'! の引用が剥けない");
        // 1枚だけの再計算では正直に #REF!
        let mut alone = sheet_with(&[("A1", "=INDIRECT(\"台帳!B2\")")]);
        recalc(&mut alone);
        assert_eq!(alone.value(Pos::parse("A1").unwrap()), Value::Error("#REF!".into()));
    }

    /// A direct reference to a later sheet that has formulas of its own reads the value that
    /// sheet calculates (that takes a second round); references to a sheet without formulas
    /// and to an earlier sheet are final in the first
    #[test]
    fn direct_references_to_other_sheets_read_the_calculated_values() {
        let mut book = crate::Book::new();
        book.sheets[0] = sheet_with(&[("A1", "=SUMIFS(後!B1:B3,後!A1:A3,\"a\")"), ("A2", "=前!A1*2"), ("A3", "=後!C1")]);
        book.sheets[0].name = "中".into();
        let mut before = sheet_with(&[("A1", "21")]);
        before.name = "前".into();
        let mut after = sheet_with(&[("A1", "a"), ("A2", "b"), ("A3", "a"), ("B1", "=1+1"), ("B2", "5"), ("B3", "=B1*10"), ("C1", "=B3+1")]);
        after.name = "後".into();
        book.sheets.insert(0, before);
        book.sheets.push(after);
        recalc_all(&mut book);
        let v = |a1: &str| book.sheets[1].value(Pos::parse(a1).unwrap());
        assert_eq!(v("A1"), Value::Number(22.0));
        assert_eq!(v("A2"), Value::Number(42.0));
        assert_eq!(v("A3"), Value::Number(21.0));
    }

    /// A criteria range of another sheet that is long enough to be indexed gives the same
    /// answers as a scan: `0.1 + 0.2` against `0.3`, upper and lower case, empty and text
    /// cells, and criteria that are not plain equalities (they scan)
    #[test]
    fn indexed_criteria_ranges_of_another_sheet_answer_as_a_scan_does() {
        let mut data = Sheet { name: "元".into(), ..Default::default() };
        let rows = 700;
        let mut keys: Vec<Option<f64>> = Vec::new();
        let mut labels: Vec<String> = Vec::new();
        for i in 0..rows {
            let (key_text, key) = match i % 7 {
                0 => ("0.3".to_string(), Some(0.3)),
                1 => ("=0.1+0.2".to_string(), Some(0.1 + 0.2)),
                2 => ("3".to_string(), Some(3.0)),
                3 => ("2".to_string(), Some(2.0)),
                4 => ("x".to_string(), None),
                5 => (String::new(), None),
                _ => (((i % 5) as f64).to_string(), Some((i % 5) as f64)),
            };
            keys.push(key);
            let label = ["Store", "STORE", "online", "Store2"][i % 4].to_string();
            data.set(Pos::new(i as u32, 0), Cell::input(&key_text));
            data.set(Pos::new(i as u32, 1), Cell::input(&label));
            data.set(Pos::new(i as u32, 2), Cell::input(&((i + 1) as f64 * 1.5).to_string()));
            labels.push(label);
        }
        let mut report = Sheet { name: "表".into(), ..Default::default() };
        let fs = [
            "=SUMIFS(元!C:C,元!A:A,0.3)",
            "=SUMIFS(元!C:C,元!A:A,3,元!B:B,\"store\")",
            "=COUNTIFS(元!B:B,\"Store\")",
            "=COUNTIFS(元!B:B,\"st*\")",
            "=COUNTIFS(元!A:A,\">2\",元!B:B,\"online\")",
            "=SUMIFS(元!C:C,元!B:B,\"nothing\")",
            "=AVERAGEIFS(元!C:C,元!A:A,3)",
        ];
        for (k, f) in fs.iter().enumerate() {
            report.set(Pos::new(k as u32, 0), Cell::input(f));
        }
        let mut book = crate::Book::new();
        book.sheets[0] = report;
        book.sheets.push(data);
        recalc_all(&mut book);
        let got = |k: u32| book.sheets[0].value(Pos::new(k, 0));
        let val = |i: usize| (i + 1) as f64 * 1.5;
        let near = |a: f64, b: f64| (a - b).abs() <= f64::EPSILON * a.abs().max(b.abs());
        let sum_where = |f: &dyn Fn(usize) -> bool| (0..rows).filter(|i| f(*i)).map(val).sum::<f64>();
        let cnt_where = |f: &dyn Fn(usize) -> bool| (0..rows).filter(|i| f(*i)).count() as f64;
        let is = |i: usize, x: f64| keys[i].is_some_and(|k| near(k, x));
        assert_eq!(got(0), Value::Number(sum_where(&|i| is(i, 0.3))));
        assert_eq!(got(1), Value::Number(sum_where(&|i| is(i, 3.0) && labels[i].eq_ignore_ascii_case("store"))));
        assert_eq!(got(2), Value::Number(cnt_where(&|i| labels[i].eq_ignore_ascii_case("store"))));
        assert_eq!(got(3), Value::Number(cnt_where(&|i| labels[i].to_lowercase().starts_with("st"))));
        assert_eq!(got(4), Value::Number(cnt_where(&|i| keys[i].is_some_and(|k| k > 2.0) && labels[i] == "online")));
        assert_eq!(got(5), Value::Number(0.0));
        let n3 = cnt_where(&|i| is(i, 3.0));
        assert_eq!(got(6), Value::Number(sum_where(&|i| is(i, 3.0)) / n3));
        assert!(n3 > 50.0);
    }

    #[test]
    fn three_argument_sumif_indirecting_to_another_sheet() {
        // 実物の xlsx で出た形。条件範囲と合計範囲が別々に INDIRECT で来る
        let mut book = crate::Book::new();
        book.sheets[0] =
            sheet_with(&[("A1", "=SUMIF(INDIRECT(\"4月!A1:A3\"),\"りんご\",INDIRECT(\"4月!B1:B3\"))")]);
        book.sheets[0].name = "表紙".into();
        let mut april = sheet_with(&[
            ("A1", "りんご"), ("B1", "100"),
            ("A2", "みかん"), ("B2", "200"),
            ("A3", "りんご"), ("B3", "50"),
        ]);
        april.name = "4月".into();
        book.sheets.push(april);
        recalc_all(&mut book);
        assert_eq!(
            book.sheets[0].value(Pos::parse("A1").unwrap()),
            Value::Number(150.0),
            "3引数 SUMIF が黙って違う数を返している"
        );
    }
}

/// 配列数式と演算子の組み合わせ(2026-08-05)。
#[cfg(test)]
mod stage6_tests {
    use super::*;
    use crate::Cell;

    fn sheet_with(cells: &[(&str, &str)]) -> Sheet {
        let mut s = Sheet { name: "表".into(), ..Default::default() };
        for (a1, v) in cells {
            s.set(Pos::parse(a1).unwrap(), Cell::input(v));
        }
        s
    }

    fn v(s: &Sheet, a1: &str) -> Value {
        s.value(Pos::parse(a1).unwrap())
    }

    #[test]
    fn element_wise_arithmetic_and_concatenation() {
        let mut s = sheet_with(&[
            ("A1", "10"), ("A2", "20"), ("A3", "30"),
            ("C1", "=SEQUENCE(3,1)*10+A1:A3"),
            ("E1", "=\"第\"&SEQUENCE(3,1)&\"回\""),
        ]);
        recalc(&mut s);
        assert_eq!(v(&s, "C1"), Value::Number(20.0), "10*1+10");
        assert_eq!(v(&s, "C2"), Value::Number(40.0));
        assert_eq!(v(&s, "C3"), Value::Number(60.0));
        assert_eq!(v(&s, "E1"), Value::Text("第1回".into()));
        assert_eq!(v(&s, "E3"), Value::Text("第3回".into()));
    }

    /// **6つの記号が同じ基準で比べる**(2026-08-22)。
    ///
    /// 前は `=` と `<>` だけが甘く、`<` `>` `<=` `>=` は厳密でした。
    /// そのため `=0.1+0.2=0.3` も `=(0.1+0.2)>0.3` も真という、同時には
    /// 成り立たないはずの答えが出ていました。
    #[test]
    fn equal_means_neither_greater_nor_less() {
        let mut s = sheet_with(&[
            ("A1", "=0.1+0.2=0.3"),
            ("A2", "=(0.1+0.2)>0.3"),
            ("A3", "=(0.1+0.2)<0.3"),
            ("A4", "=(0.1+0.2)>=0.3"),
            ("A5", "=(0.1+0.2)<=0.3"),
            ("A6", "=(0.1+0.2)<>0.3"),
        ]);
        recalc(&mut s);
        assert_eq!(v(&s, "A1"), Value::Bool(true), "= が甘くない");
        assert_eq!(v(&s, "A2"), Value::Bool(false), "等しいのに大きい");
        assert_eq!(v(&s, "A3"), Value::Bool(false), "等しいのに小さい");
        assert_eq!(v(&s, "A4"), Value::Bool(true), ">= が成り立たない");
        assert_eq!(v(&s, "A5"), Value::Bool(true), "<= が成り立たない");
        assert_eq!(v(&s, "A6"), Value::Bool(false), "<> が甘くない");
    }

    /// **甘さは相対**(2026-08-22)。前は差に `f64::EPSILON` を
    /// そのまま当てていたので、小さい数では甘すぎました。
    #[test]
    fn the_tolerance_is_the_same_for_small_and_large_numbers() {
        let mut s = sheet_with(&[
            // 9倍違う。**前はこれが真でした**
            ("A1", "=0.000000000000000001=0.000000000000000009"),
            ("A2", "=0.000000000000000001<0.000000000000000009"),
            // 2倍違う。**前はこれも真でした**
            ("A3", "=0.00000000000000000001=0.00000000000000000002"),
            // 大きい数。刻みより小さい差は等しい
            ("A4", "=10000000000=10000000001"),
            ("A5", "=1000000000000000=1000000000000000.1"),
            // 0 どうしは等しい(割り算をしない)
            ("A6", "=0=0"),
            ("A7", "=0>0"),
        ]);
        recalc(&mut s);
        assert_eq!(v(&s, "A1"), Value::Bool(false), "9倍違うのに等しい");
        assert_eq!(v(&s, "A2"), Value::Bool(true), "小さい方が小さくない");
        assert_eq!(v(&s, "A3"), Value::Bool(false), "2倍違うのに等しい");
        assert_eq!(v(&s, "A4"), Value::Bool(false), "1 は 1e10 の刻みより大きい");
        assert_eq!(v(&s, "A5"), Value::Bool(true), "刻みより小さい差は等しい");
        assert_eq!(v(&s, "A6"), Value::Bool(true));
        assert_eq!(v(&s, "A7"), Value::Bool(false));
    }

    #[test]
    fn comparison_and_parentheses() {
        let mut s = sheet_with(&[
            ("A1", "=SEQUENCE(3,1)>=2"),
            ("C1", "=(SEQUENCE(2,1)+1)*2"),
        ]);
        recalc(&mut s);
        assert_eq!(v(&s, "A1"), Value::Bool(false));
        assert_eq!(v(&s, "A2"), Value::Bool(true));
        assert_eq!(v(&s, "A3"), Value::Bool(true));
        assert_eq!(v(&s, "C1"), Value::Number(4.0));
        assert_eq!(v(&s, "C2"), Value::Number(6.0));
    }

    #[test]
    fn mismatched_shapes_give_an_error() {
        // {1;2;3} + {1;2} → 3行目は #N/A(Excel の配列数式と同じ)
        let mut s = sheet_with(&[("A1", "=SEQUENCE(3,1)+SEQUENCE(2,1)")]);
        recalc(&mut s);
        assert_eq!(v(&s, "A1"), Value::Number(2.0));
        assert_eq!(v(&s, "A2"), Value::Number(4.0));
        assert_eq!(v(&s, "A3"), Value::Error("#N/A".into()));
    }

    #[test]
    fn element_wise_calculation_works_inside_arguments() {
        let mut s = sheet_with(&[
            ("A1", "1"), ("A2", "2"), ("A3", "3"),
            ("C1", "=SUM(SEQUENCE(3,1)*2)"),
            ("C2", "=SUM(A1:A3*10)"),
            ("C3", "=SUMPRODUCT(A1:A3,A1:A3)"),
        ]);
        recalc(&mut s);
        assert_eq!(v(&s, "C1"), Value::Number(12.0), "SUM(SEQUENCE*2)");
        assert_eq!(v(&s, "C2"), Value::Number(60.0), "範囲の要素ごとの倍が SUM に渡らない");
        assert_eq!(v(&s, "C3"), Value::Number(14.0), "既存の SUMPRODUCT はそのまま");
    }

    #[test]
    fn falling_back_to_an_aggregate_keeps_a_single_value() {
        let mut s = sheet_with(&[("A1", "=SUM(SEQUENCE(3,1))+1"), ("B1", "9")]);
        recalc(&mut s);
        assert_eq!(v(&s, "A1"), Value::Number(7.0));
        assert!(s.spills.is_empty(), "1つの値なのにスピルの記録が残った");
        assert_eq!(v(&s, "B1"), Value::Number(9.0), "隣に何も書いていない");
    }
}

#[cfg(test)]
mod py_cell_tests {
    use super::*;
    use crate::Cell;

    #[test]
    fn a_py_cell_keeps_its_value_and_is_not_rerun() {
        let mut s = Sheet { name: "表".into(), ..Default::default() };
        s.set(Pos::parse("A1").unwrap(), Cell::input("10"));
        let mut py = Cell::input("=PY(\"倍\",A1)");
        py.value = Value::Number(20.0); // 前に計算した値
        s.set(Pos::parse("B1").unwrap(), py);
        s.set(Pos::parse("C1").unwrap(), Cell::input("=B1+5"));
        recalc(&mut s);
        assert_eq!(s.value(Pos::parse("B1").unwrap()), Value::Number(20.0), "PY の値が流された");
        assert_eq!(s.value(Pos::parse("C1").unwrap()), Value::Number(25.0), "下流が古い値を見ない");
        // 一度も計算していない PY は #PY? の印
        s.set(Pos::parse("D1").unwrap(), Cell::input("=PY(\"倍\",A1)"));
        recalc(&mut s);
        assert_eq!(s.value(Pos::parse("D1").unwrap()), Value::Error("#PY?".into()));
        // 式の途中の PY は正直に断る
        s.set(Pos::parse("E1").unwrap(), Cell::input("=PY(\"倍\",A1)+1"));
        recalc(&mut s);
        assert_eq!(s.value(Pos::parse("E1").unwrap()), Value::Error("#PY単独".into()));
    }

    #[test]
    fn a_py_call_resolves_to_its_arguments() {
        let mut s = Sheet { name: "表".into(), ..Default::default() };
        s.set(Pos::parse("A1").unwrap(), Cell::input("1"));
        s.set(Pos::parse("A2").unwrap(), Cell::input("2"));
        s.set(Pos::parse("B1").unwrap(), Cell::input("3"));
        s.set(Pos::parse("B2").unwrap(), Cell::input("4"));
        recalc(&mut s);
        let (name, args) =
            eval_py_call(&s, "PY(\"集計\", A1:B2, 10, \"甲\")").expect("解けない");
        assert_eq!(name, "集計");
        assert_eq!(args.len(), 3);
        match &args[0] {
            PyArg::Rect(cols, vs) => {
                assert_eq!(*cols, 2);
                assert_eq!(vs.len(), 4, "2x2 のはず");
            }
            _ => panic!("範囲が形を失った"),
        }
        match (&args[1], &args[2]) {
            (PyArg::One(Value::Number(n)), PyArg::One(Value::Text(t))) => {
                assert_eq!(*n, 10.0);
                assert_eq!(t, "甲");
            }
            _ => panic!("引数の型が違う"),
        }
    }
}

/// 直書きの別シート参照(2026-08-08。それまでは `!` を読めず #ERROR! だった)。
/// 他所の xlsx にはこの形の式が並の頻度で入っている — 乗り換えの壁だった所
#[cfg(test)]
mod cross_sheet_tests {
    use super::*;
    use crate::Cell;

    fn sheet_named(name: &str, cells: &[(&str, &str)]) -> Sheet {
        let mut s = Sheet { name: name.into(), ..Default::default() };
        for (a1, v) in cells {
            s.set(Pos::parse(a1).unwrap(), Cell::input(v));
        }
        s
    }

    /// **列全体・行全体の参照。** `A:B`・`前月!A:B`・`1:3`。他所の xlsx で
    /// VLOOKUP の表に列全体を渡す形が並の頻度で出てくる(2026-09-08、Excel と
    /// 並べて見つけた。棚卸表の `VLOOKUP(A7,前月!A:B,2,FALSE)` が #ERROR! だった)
    #[test]
    fn whole_columns_and_rows_are_ranges() {
        assert_eq!(ans("=SUM(4月!B:B)"), Value::Number(300.0), "別シートの列全体");
        assert_eq!(ans("=VLOOKUP(\"文\",4月!B:B,1,FALSE)"), Value::Text("文".into()));
        assert_eq!(ans("=ROWS(4月!A:A)"), Value::Number(1_048_576.0), "列全体の行数は Excel と同じ");
        let mut book = crate::Book::new();
        // 行全体の式は、その行の外(5行目)に置く。同じ行に置くと自分を含んで循環になる
        book.sheets[0] = sheet_named("表", &[("A1", "1"), ("A2", "2"), ("B2", "10"), ("C1", "=SUM(A:A)"), ("C5", "=SUM(2:2)"), ("C3", "=SUM($A:$B)")]);
        recalc_all(&mut book);
        let v = |a1: &str| book.sheets[0].value(Pos::parse(a1).unwrap());
        assert_eq!(v("C1"), Value::Number(3.0), "自シートの列全体");
        assert_eq!(v("C5"), Value::Number(12.0), "行全体");
        assert_eq!(v("C3"), Value::Number(13.0), "$ つきの列全体");
    }

    /// 表紙 + 4月 + '5月 実績' の3枚。表紙の式を引数で差し替えて値を見る
    fn ans(formula: &str) -> Value {
        let mut book = crate::Book::new();
        book.sheets[0] = sheet_named("表紙", &[("A1", formula)]);
        book.sheets.push(sheet_named("4月", &[("B1", "100"), ("B2", "200"), ("B3", "文")]));
        book.sheets.push(sheet_named("5月 実績", &[("B2", "50")]));
        recalc_all(&mut book);
        book.sheets[0].value(Pos::parse("A1").unwrap())
    }

    #[test]
    fn a_literal_cross_sheet_reference_resolves() {
        // 1セル・和文のシート名(Excel が普通に書く形)
        assert_eq!(ans("=4月!B1"), Value::Number(100.0));
        // 範囲は関数の中で並びとして渡る
        assert_eq!(ans("=SUM(4月!B1:B2)"), Value::Number(300.0));
        assert_eq!(ans("=COUNTA(4月!B1:B3)"), Value::Number(3.0));
        // 式の中で他の値と混ぜられる
        assert_eq!(ans("=4月!B1*2+1"), Value::Number(201.0));
        // 引用符つき(空白を含む名前)
        assert_eq!(ans("='5月 実績'!B2"), Value::Number(50.0));
        // 自分のシート名は普通の参照として働く
        let mut book = crate::Book::new();
        book.sheets[0] = sheet_named("表紙", &[("A1", "=表紙!C3"), ("C3", "7")]);
        recalc_all(&mut book);
        assert_eq!(book.sheets[0].value(Pos::parse("A1").unwrap()), Value::Number(7.0));
    }

    #[test]
    fn an_unknown_sheet_or_a_single_sheet_calculation_is_a_ref_error() {
        // 黙って自分のシートと読まない
        assert_eq!(ans("=無い月!B1"), Value::Error("#REF!".into()));
        // 1枚だけの再計算(others が空)でも #REF! — 嘘の値を出さない
        let mut only = sheet_named("表紙", &[("A1", "=4月!B1")]);
        recalc(&mut only);
        assert_eq!(only.value(Pos::parse("A1").unwrap()), Value::Error("#REF!".into()));
    }

    #[test]
    fn the_existing_notation_is_not_broken() {
        // INDIRECT の道は今までどおり
        assert_eq!(ans("=INDIRECT(\"4月!B1\")"), Value::Number(100.0));
        assert_eq!(ans("=SUM(INDIRECT(\"4月!B1:B2\"))"), Value::Number(300.0));
        // 同じシートの参照・範囲・関数名は `!` を足しても変わらない
        let mut s = sheet_named("表紙", &[
            ("A1", "10"), ("A2", "20"),
            ("B1", "=SUM(A1:A2)"), ("B2", "=A1<>A2"), ("B3", "=NOT(A1=A2)"),
        ]);
        recalc(&mut s);
        assert_eq!(s.value(Pos::parse("B1").unwrap()), Value::Number(30.0));
        assert_eq!(s.value(Pos::parse("B2").unwrap()), Value::Bool(true));
        assert_eq!(s.value(Pos::parse("B3").unwrap()), Value::Bool(true));
    }

    #[test]
    fn chained_formulas_across_sheets_resolve() {
        // 4月!B1 → 集計!A1 → 表紙!A1 の2段(再計算の周回が足りるか)
        let mut book = crate::Book::new();
        book.sheets[0] = sheet_named("表紙", &[("A1", "=集計!A1+1")]);
        book.sheets.push(sheet_named("集計", &[("A1", "=4月!B1*2")]));
        book.sheets.push(sheet_named("4月", &[("B1", "100")]));
        recalc_all(&mut book);
        assert_eq!(book.sheets[0].value(Pos::parse("A1").unwrap()), Value::Number(201.0));
    }
}

/// SUBTOTAL/AGGREGATE の 101〜111(隠した行を飛ばす)。2026-08-08 実装 —
/// それまでは 1〜11 と同じに扱っていて、畳んだ台帳で黙って違う数が出ていた
#[cfg(test)]
mod subtotal_hidden_tests {
    use super::*;
    use crate::Cell;

    fn sheet4() -> Sheet {
        let mut s = Sheet { name: "表".into(), ..Default::default() };
        for (a1, v) in [("A1", "10"), ("A2", "20"), ("A3", "30"), ("A4", "40")] {
            s.set(Pos::parse(a1).unwrap(), Cell::input(v));
        }
        s
    }

    fn val(s: &mut Sheet, f: &str) -> Value {
        s.set(Pos::parse("C1").unwrap(), Cell::input(f));
        recalc(s);
        s.value(Pos::parse("C1").unwrap())
    }

    #[test]
    fn only_the_one_hundred_series_skips_hidden_rows() {
        let mut s = sheet4();
        // 2行目(A2=20)を畳む
        s.row_hidden.insert(1);
        // 9 = SUM(全部数える)/ 109 = SUM(隠した行を飛ばす)
        assert_eq!(val(&mut s, "=SUBTOTAL(9,A1:A4)"), Value::Number(100.0));
        assert_eq!(val(&mut s, "=SUBTOTAL(109,A1:A4)"), Value::Number(80.0), "隠した行を飛ばしていない");
        // 平均・個数・最大・最小も同じ規則
        assert_eq!(val(&mut s, "=SUBTOTAL(101,A1:A4)"), Value::Number(80.0 / 3.0));
        assert_eq!(val(&mut s, "=SUBTOTAL(102,A1:A4)"), Value::Number(3.0));
        assert_eq!(val(&mut s, "=SUBTOTAL(104,A1:A4)"), Value::Number(40.0));
        assert_eq!(val(&mut s, "=SUBTOTAL(105,A1:A4)"), Value::Number(10.0));
        // AGGREGATE は第2引数のオプション(1・3・5・7)が隠れた行を飛ばす
        assert_eq!(val(&mut s, "=AGGREGATE(9,1,A1:A4)"), Value::Number(80.0));
        assert_eq!(val(&mut s, "=AGGREGATE(9,0,A1:A4)"), Value::Number(100.0));
    }

    #[test]
    fn without_hidden_rows_nothing_changes() {
        let mut s = sheet4();
        assert_eq!(val(&mut s, "=SUBTOTAL(9,A1:A4)"), Value::Number(100.0));
        assert_eq!(val(&mut s, "=SUBTOTAL(109,A1:A4)"), Value::Number(100.0));
        // 隠れ行を飛ばすのは SUBTOTAL の中だけ — 普通の SUM は影響を受けない
        let mut s2 = sheet4();
        s2.row_hidden.insert(1);
        assert_eq!(val(&mut s2, "=SUM(A1:A4)"), Value::Number(100.0));
        assert_eq!(val(&mut s2, "=AVERAGE(A1:A4)"), Value::Number(25.0));
    }
}

/// 構造化参照(2026-08-08 実装。台帳 第3便 [中])。
/// 表オブジェクトの列を見出しの字で引く — Excel の `=SUM(Table1[金額])`
#[cfg(test)]
mod table_ref_tests {
    use super::*;
    use crate::{Cell, TableDef};

    /// A1:C4 の表(見出し + 3行)。名前は「売上表」
    fn with_table(totals: bool) -> Sheet {
        let mut s = Sheet { name: "表".into(), ..Default::default() };
        let rows = [
            ("A1", "品名"), ("B1", "数量"), ("C1", "金額"),
            ("A2", "筆"), ("B2", "2"), ("C2", "100"),
            ("A3", "紙"), ("B3", "3"), ("C3", "200"),
            ("A4", "机"), ("B4", "1"), ("C4", "900"),
        ];
        for (a1, v) in rows {
            s.set(Pos::parse(a1).unwrap(), Cell::input(v));
        }
        if totals {
            s.set(Pos::parse("A5").unwrap(), Cell::input("合計"));
            s.set(Pos::parse("C5").unwrap(), Cell::input("1200"));
        }
        s.tables.push(TableDef {
            name: "売上表".into(),
            a: Pos::parse("A1").unwrap(),
            b: Pos::parse(if totals { "C5" } else { "C4" }).unwrap(),
            header: true,
            totals,
            ..Default::default()
        });
        s
    }

    /// Every row reads the row above through the whole table, as the loan calculators of Excel
    /// do. The rows are calculated in one go, far more of them than the sheet is calculated over
    #[test]
    fn rows_that_read_the_row_above_with_index() {
        let mut s = Sheet::new("S");
        let last = 401;
        for (c, t) in ["no", "start", "paid", "rest"].iter().enumerate() {
            s.set(Pos::new(0, c as u32), Cell::input(t));
        }
        s.tables.push(TableDef { name: "L".into(), a: Pos::new(0, 0), b: Pos::new(last - 1, 3), header: true, ..Default::default() });
        for r in 1..last {
            let f = [
                "=ROW()-1",
                "=IF(ROW()-ROW(L[[#Headers],[start]])=1,1000,IF(L[[#This Row],[no]]=\"\",0,INDEX(L[],ROW()-2,4)))",
                "=IF(L[[#This Row],[start]]>0,2,0)",
                "=L[[#This Row],[start]]-L[[#This Row],[paid]]",
            ];
            for (c, f) in f.iter().enumerate() {
                s.set(Pos::new(r, c as u32), Cell::input(f));
            }
        }
        recalc(&mut s);
        for r in 1..last {
            assert_eq!(s.value(Pos::new(r, 3)), Value::Number(1000.0 - 2.0 * f64::from(r)), "row {}", r + 1);
        }
        s.set(Pos::parse("C3").unwrap(), Cell::input("100"));
        recalc(&mut s);
        assert_eq!(s.value(Pos::new(last - 1, 3)), Value::Number(1000.0 - 98.0 - 2.0 * f64::from(last - 1)));
    }

    /// INDEX reads one cell of its range: only that one can make a circle
    #[test]
    fn index_over_a_range_with_its_own_cell() {
        let mut s = Sheet::new("S");
        for (a, v) in [
            ("A1", "5"), ("A2", "=INDEX(A1:A3,1)+1"), ("A3", "=SUM(INDEX(A:A,1):INDEX(A:A,ROW()-1))"),
            ("B1", "1"), ("B2", "=INDEX(B1:B3,2)"),
            ("C1", "=INDEX(C1:C3,2)"), ("C2", "=INDEX(C1:C3,3)"), ("C3", "7"),
            ("D1", "=IF(TRUE,3,INDEX(D1:D3,1))"), ("D2", "=INDEX(D1:D3,ROW()-1)"),
            ("E1", "=INDEX(E1:E3,2)"), ("E2", "=INDEX(E1:E3,1)"),
        ] {
            s.set(Pos::parse(a).unwrap(), Cell::input(v));
        }
        recalc(&mut s);
        let v = |a: &str| s.value(Pos::parse(a).unwrap()).display();
        assert_eq!((v("A2"), v("A3")), ("6".into(), "11".into()));
        assert_eq!(v("B2"), "#CIRC!");
        assert_eq!((v("C1"), v("C2")), ("7".into(), "7".into()));
        assert_eq!((v("D1"), v("D2")), ("3".into(), "3".into()));
        assert!(v("E1") == "#CIRC!" && v("E2") == "#CIRC!", "{} {}", v("E1"), v("E2"));
    }

    fn at(s: &mut Sheet, cell: &str, f: &str) -> Value {
        s.set(Pos::parse(cell).unwrap(), Cell::input(f));
        recalc(s);
        s.value(Pos::parse(cell).unwrap())
    }

    #[test]
    fn a_table_column_can_be_looked_up_by_its_header_text() {
        let mut s = with_table(false);
        assert_eq!(at(&mut s, "E1", "=SUM(売上表[金額])"), Value::Number(1200.0));
        assert_eq!(at(&mut s, "E2", "=AVERAGE(売上表[数量])"), Value::Number(2.0));
        assert_eq!(at(&mut s, "E3", "=COUNTA(売上表[品名])"), Value::Number(3.0));
        // Where one value is wanted: the cell in the row of the formula (18.17.2.7)
        assert_eq!(at(&mut s, "E4", "=売上表[金額]"), s.value(Pos::parse("C4").unwrap()));
        assert_eq!(at(&mut s, "E9", "=売上表[金額]"), Value::Error("#VALUE!".into()));
        // 知らない列・知らない表は #REF!(黙って違う所を読まない)
        assert_eq!(at(&mut s, "E5", "=SUM(売上表[無い列])"), Value::Error("#REF!".into()));
        assert_eq!(at(&mut s, "E6", "=SUM(無い表[金額])"), Value::Error("#REF!".into()));
    }

    #[test]
    fn the_total_row_sits_outside_the_data_body() {
        let mut s = with_table(true);
        // C5 の 1200 は合計行なので二重に数えない
        assert_eq!(at(&mut s, "E1", "=SUM(売上表[金額])"), Value::Number(1200.0));
    }

    #[test]
    fn a_this_row_reference_points_at_the_same_rows_column() {
        let mut s = with_table(false);
        // 表を D 列(税)まで広げて、その中で [@金額] を使う。
        // **名前を省いた形は表の中でだけ効く**(Excel と同じ)
        s.set(Pos::parse("D1").unwrap(), Cell::input("税"));
        s.tables[0].b = Pos::parse("D4").unwrap();
        assert_eq!(at(&mut s, "D3", "=[@金額]*2"), Value::Number(400.0));
        // 表の名前つきなら表の外の同じ行からも引ける
        assert_eq!(at(&mut s, "E3", "=売上表[@数量]"), Value::Number(3.0));
        // 見出しの行では引けない
        assert_eq!(at(&mut s, "E1", "=売上表[@金額]"), Value::Error("#REF!".into()));
        // 表の外で名前を省いたら引けない(どの表か決まらない)
        assert_eq!(at(&mut s, "G3", "=[@金額]"), Value::Error("#REF!".into()));
    }

    /// The forms Excel writes in a file (ECMA-376 18.17.2.7): the item specifiers in a
    /// bracket of their own, a column range, and the whole-table items
    #[test]
    fn item_specifiers_and_column_ranges_are_read() {
        let mut s = with_table(true);
        s.set(Pos::parse("D1").unwrap(), Cell::input("税"));
        s.tables[0].b = Pos::parse("D5").unwrap();
        assert_eq!(at(&mut s, "D3", "=売上表[[#This Row],[金額]]*2"), Value::Number(400.0));
        assert_eq!(at(&mut s, "D4", "=SUM(売上表[[#This Row],[数量]:[金額]])"), Value::Number(901.0));
        assert_eq!(at(&mut s, "F1", "=SUM(売上表[[#Data],[金額]])"), Value::Number(1200.0));
        assert_eq!(at(&mut s, "F2", "=SUM(売上表[[#Data],[数量]:[金額]])"), Value::Number(1206.0));
        assert_eq!(at(&mut s, "F3", "=SUM(売上表[[#Totals],[金額]])"), Value::Number(1200.0));
        assert_eq!(at(&mut s, "F4", "=COUNTA(売上表[[#Headers],[品名]:[金額]])"), Value::Number(3.0));
        assert_eq!(at(&mut s, "F5", "=COUNTA(売上表[#All])"), Value::Number(17.0));
        assert_eq!(at(&mut s, "F6", "=SUM(売上表[[#Headers],[#Data],[金額]])"), Value::Number(1200.0));
        // Row 7 is outside the table
        assert_eq!(at(&mut s, "F7", "=売上表[@[金額]]"), Value::Error("#REF!".into()));
        assert_eq!(at(&mut s, "D2", "=売上表[@[金額]]"), Value::Number(100.0));
        // A heading that is not there is #REF!; `#This Row` with another item cannot be read
        assert_eq!(at(&mut s, "F8", "=SUM(売上表[[#This Row],[無い列]])"), Value::Error("#REF!".into()));
        assert_eq!(at(&mut s, "F9", "=SUM(売上表[[#Data],[#This Row],[金額]])"), Value::Error("#ERROR!".into()));
    }

    /// The spaces inside the brackets belong to the column name: a heading may end in spaces
    #[test]
    fn spaces_at_the_end_of_a_column_name_are_part_of_it() {
        let mut s = with_table(false);
        s.set(Pos::parse("D1").unwrap(), Cell::input("年間  "));
        s.set(Pos::parse("D2").unwrap(), Cell::input("1200"));
        s.set(Pos::parse("D3").unwrap(), Cell::input("2400"));
        s.set(Pos::parse("D4").unwrap(), Cell::input("0"));
        s.tables[0].b = Pos::parse("D4").unwrap();
        assert_eq!(at(&mut s, "G2", "=売上表[[#This Row],[年間  ]]/12"), Value::Number(100.0));
        assert_eq!(at(&mut s, "G3", "=SUBTOTAL(109,売上表[[年間  ]])"), Value::Number(3600.0));
        assert_eq!(at(&mut s, "G4", "=SUM(売上表[年間  ])"), Value::Number(3600.0));
        assert_eq!(at(&mut s, "H2", "=売上表[@[年間  ]]"), Value::Number(1200.0));
        // A reference typed without the spaces still finds the heading when none is equal
        assert_eq!(at(&mut s, "G5", "=SUM(売上表[年間])"), Value::Number(3600.0));
        // The exact heading wins over one that differs only by spaces
        s.set(Pos::parse("E1").unwrap(), Cell::input("年間"));
        s.set(Pos::parse("E2").unwrap(), Cell::input("5"));
        s.tables[0].b = Pos::parse("E4").unwrap();
        assert_eq!(at(&mut s, "G6", "=SUM(売上表[年間])"), Value::Number(5.0));
        assert_eq!(at(&mut s, "G7", "=SUM(売上表[年間  ])"), Value::Number(3600.0));
    }

    /// A column name with a space or a mark in it, and with an escaped bracket
    #[test]
    fn a_column_name_with_marks_is_read() {
        let mut s = with_table(false);
        s.set(Pos::parse("D1").unwrap(), Cell::input("金額 (¥)"));
        s.set(Pos::parse("D3").unwrap(), Cell::input("7"));
        s.set(Pos::parse("E1").unwrap(), Cell::input("a[b]"));
        s.set(Pos::parse("E3").unwrap(), Cell::input("9"));
        s.tables[0].b = Pos::parse("E4").unwrap();
        assert_eq!(at(&mut s, "G3", "=売上表[[#This Row],[金額 (¥)]]"), Value::Number(7.0));
        assert_eq!(at(&mut s, "H3", "=売上表[[#This Row],[a'[b']]]"), Value::Number(9.0));
    }

    #[test]
    fn without_a_table_the_old_reading_applies() {
        // 表オブジェクトが無いシートで [ が出たら式のエラー(黙って0にしない)
        let mut s = Sheet { name: "表".into(), ..Default::default() };
        s.set(Pos::parse("A1").unwrap(), Cell::input("=SUM(無い表[金額])"));
        recalc(&mut s);
        assert_eq!(s.value(Pos::parse("A1").unwrap()), Value::Error("#REF!".into()));
    }
}

/// LET(2026-08-08 実装。台帳 第3便 [中])。
/// 長い式の途中結果に名前を付けて、読みやすく・二度計算しない
#[cfg(test)]
mod let_tests {
    use super::*;
    use crate::Cell;

    fn v(f: &str) -> Value {
        let mut s = Sheet { name: "表".into(), ..Default::default() };
        for (a1, x) in [("A1", "10"), ("A2", "20"), ("A3", "30")] {
            s.set(Pos::parse(a1).unwrap(), Cell::input(x));
        }
        s.set(Pos::parse("E1").unwrap(), Cell::input(f));
        recalc(&mut s);
        s.value(Pos::parse("E1").unwrap())
    }

    #[test]
    fn names_can_be_bundled_into_a_formula() {
        assert_eq!(v("=LET(x,5,x*2)"), Value::Number(10.0));
        // 複数の束縛。後の束縛から前の名前が見える
        assert_eq!(v("=LET(x,5,y,x+1,x*y)"), Value::Number(30.0));
        // セルや関数の結果も束ねられる(二度計算しないのが本来の狙い)
        assert_eq!(v("=LET(s,SUM(A1:A3),s/3)"), Value::Number(20.0));
        // 本体が名前1つだけ(次が `)` なので束縛と取り違えない)
        assert_eq!(v("=LET(x,7,x)"), Value::Number(7.0));
        // 入れ子。内側の同じ名前が外側を隠す
        assert_eq!(v("=LET(x,1,LET(x,2,x))"), Value::Number(2.0));
        // 内側を抜けたら外側の名前に戻る
        assert_eq!(v("=LET(x,1,LET(y,2,y)+x)"), Value::Number(3.0));
    }

    #[test]
    fn text_and_booleans_can_be_bundled_too() {
        assert_eq!(v("=LET(t,\"あ\",t&\"い\")"), Value::Text("あい".into()));
        assert_eq!(v("=LET(b,A1>5,IF(b,\"大\",\"小\"))"), Value::Text("大".into()));
    }

    #[test]
    fn a_different_shape_is_refused_honestly() {
        // 名前と値だけで本体が無い
        assert_eq!(v("=LET(x,5)"), Value::Error("#VALUE!".into()));
        // LET の外へ名前は漏れない
        assert_eq!(v("=LET(x,5,x)+x"), Value::Error("#NAME?".into()));
        // 知らない名前は今までどおり #NAME?
        assert_eq!(v("=UNKNOWNNAME+1"), Value::Error("#NAME?".into()));
        // 和文の知らない名前も #NAME?(2026-08-09 に揃った — plugins の関数を
        // `=集計(A1)` と日本語で書けるように、名前の頭を ASCII に限るのをやめた。
        // それまでは字句で落ちて #ERROR! だった)
        assert_eq!(v("=しらない名前+1"), Value::Error("#NAME?".into()));
    }
}

/// TEXTSPLIT / TEXTBEFORE / TEXTAFTER(2026-08-08 実装。台帳 第3便 [中])
#[cfg(test)]
mod text_split_tests {
    use super::*;
    use crate::Cell;

    fn v(f: &str) -> Value {
        let mut s = Sheet { name: "表".into(), ..Default::default() };
        s.set(Pos::parse("E1").unwrap(), Cell::input(f));
        recalc(&mut s);
        s.value(Pos::parse("E1").unwrap())
    }

    #[test]
    fn takes_the_parts_before_and_after_a_separator() {
        assert_eq!(v("=TEXTBEFORE(\"甲-乙-丙\",\"-\")"), Value::Text("甲".into()));
        assert_eq!(v("=TEXTAFTER(\"甲-乙-丙\",\"-\")"), Value::Text("乙-丙".into()));
        // 何番目か(2つ目の区切り)
        assert_eq!(v("=TEXTBEFORE(\"甲-乙-丙\",\"-\",2)"), Value::Text("甲-乙".into()));
        assert_eq!(v("=TEXTAFTER(\"甲-乙-丙\",\"-\",2)"), Value::Text("丙".into()));
        // 負は後ろから
        assert_eq!(v("=TEXTAFTER(\"甲-乙-丙\",\"-\",-1)"), Value::Text("丙".into()));
        assert_eq!(v("=TEXTBEFORE(\"甲-乙-丙\",\"-\",-1)"), Value::Text("甲-乙".into()));
        // #N/A when it is not found, or the sixth argument
        assert_eq!(v("=TEXTBEFORE(\"甲乙\",\"-\")"), Value::Error("#N/A".into()));
        assert_eq!(v("=TEXTBEFORE(\"甲乙\",\"-\",1,,,\"無\")"), Value::Text("無".into()));
        // An empty delimiter is found at the start; there is no number 0
        assert_eq!(v("=TEXTBEFORE(\"甲乙\",\"\")"), Value::Text(String::new()));
        assert_eq!(v("=TEXTAFTER(\"甲-乙\",\"-\",0)"), Value::Error("#VALUE!".into()));
    }

    #[test]
    fn textsplit_spills_sideways() {
        let mut s = Sheet { name: "表".into(), ..Default::default() };
        s.set(Pos::parse("A1").unwrap(), Cell::input("=TEXTSPLIT(\"甲,乙,丙\",\",\")"));
        recalc(&mut s);
        assert_eq!(s.value(Pos::parse("A1").unwrap()), Value::Text("甲".into()));
        assert_eq!(s.value(Pos::parse("B1").unwrap()), Value::Text("乙".into()));
        assert_eq!(s.value(Pos::parse("C1").unwrap()), Value::Text("丙".into()));
    }

    #[test]
    fn a_row_separator_splits_vertically_too() {
        let mut s = Sheet { name: "表".into(), ..Default::default() };
        s.set(
            Pos::parse("A1").unwrap(),
            Cell::input("=TEXTSPLIT(\"甲,乙;丙,丁\",\",\",\";\")"),
        );
        recalc(&mut s);
        assert_eq!(s.value(Pos::parse("A1").unwrap()), Value::Text("甲".into()));
        assert_eq!(s.value(Pos::parse("B1").unwrap()), Value::Text("乙".into()));
        assert_eq!(s.value(Pos::parse("A2").unwrap()), Value::Text("丙".into()));
        assert_eq!(s.value(Pos::parse("B2").unwrap()), Value::Text("丁".into()));
        // 区切りが両方とも空なら #VALUE!
        let mut s2 = Sheet { name: "表".into(), ..Default::default() };
        s2.set(Pos::parse("A1").unwrap(), Cell::input("=TEXTSPLIT(\"甲乙\",\"\")"));
        recalc(&mut s2);
        assert_eq!(s2.value(Pos::parse("A1").unwrap()), Value::Error("#VALUE!".into()));
    }
}

/// 串刺し集計(2026-08-08 実装。台帳 第3便 [中])。
/// `=SUM(4月:6月!B2)` — ブックの並び順で2枚の間の全シートを集める
#[cfg(test)]
mod sheet3_tests {
    use super::*;
    use crate::Cell;

    /// 表紙 / 4月 / 5月 / 6月 / 別 の5枚(この並び)
    fn book5(formula: &str) -> crate::Book {
        let mut b = crate::Book::new();
        let mut cover = Sheet { name: "表紙".into(), ..Default::default() };
        cover.set(Pos::parse("A1").unwrap(), Cell::input(formula));
        b.sheets[0] = cover;
        for (n, v) in [("4月", "10"), ("5月", "20"), ("6月", "30"), ("別", "999")] {
            let mut s = Sheet { name: n.into(), ..Default::default() };
            s.set(Pos::parse("B2").unwrap(), Cell::input(v));
            b.sheets.push(s);
        }
        b
    }

    fn ans(formula: &str) -> Value {
        let mut b = book5(formula);
        recalc_all(&mut b);
        b.sheets[0].value(Pos::parse("A1").unwrap())
    }

    #[test]
    fn aggregates_across_two_sheets_by_order() {
        // 4月〜6月 = 10+20+30(「別」の 999 は入らない)
        assert_eq!(ans("=SUM(4月:6月!B2)"), Value::Number(60.0));
        assert_eq!(ans("=SUM(4月:5月!B2)"), Value::Number(30.0));
        // 逆順に書いても同じ(Excel と同じ)
        assert_eq!(ans("=SUM(6月:4月!B2)"), Value::Number(60.0));
        // 1枚だけを挟む形
        assert_eq!(ans("=SUM(5月:5月!B2)"), Value::Number(20.0));
        // 平均・個数も同じ並びで効く
        assert_eq!(ans("=AVERAGE(4月:6月!B2)"), Value::Number(20.0));
        assert_eq!(ans("=COUNT(4月:6月!B2)"), Value::Number(3.0));
    }

    #[test]
    fn the_order_holds_even_across_its_own_sheet() {
        // 表紙(1枚目)を含む範囲。自分の A1 は式なので B2 を見る
        let mut b = book5("=SUM(表紙:5月!B2)");
        b.sheets[0].set(Pos::parse("B2").unwrap(), Cell::input("5"));
        recalc_all(&mut b);
        // 表紙 5 + 4月 10 + 5月 20
        assert_eq!(b.sheets[0].value(Pos::parse("A1").unwrap()), Value::Number(35.0));
    }

    #[test]
    fn unknown_names_and_range_shapes() {
        assert_eq!(ans("=SUM(4月:無い月!B2)"), Value::Error("#REF!".into()));
        // 範囲を跨ぐ形(B2:B3)も集められる
        let mut b = book5("=SUM(4月:6月!B2:B3)");
        for (i, v) in [("4月", "1"), ("5月", "2"), ("6月", "3")] {
            let k = b.sheets.iter().position(|s| s.name == i).unwrap();
            b.sheets[k].set(Pos::parse("B3").unwrap(), Cell::input(v));
        }
        recalc_all(&mut b);
        // B2 の 10+20+30 と B3 の 1+2+3
        assert_eq!(b.sheets[0].value(Pos::parse("A1").unwrap()), Value::Number(66.0));
    }
}

#[cfg(test)]
mod new_fn_tests {
    use super::*;
    use crate::Cell;

    /// A1 に式を入れて計算し、表示を返す。表は B 列から置く
    fn ev(formula: &str, table: &[(&str, &str)]) -> String {
        let mut s = Sheet::default();
        for (a1, v) in table {
            s.set(Pos::parse(a1).unwrap(), Cell::input(v));
        }
        s.set(Pos::parse("A1").unwrap(), Cell::input(formula));
        recalc(&mut s);
        s.get(Pos::parse("A1").unwrap()).unwrap().value.display()
    }

    #[test]
    // **日本語の試験名は家の作法。** ラテン大文字が混じると non_snake_case が鳴る
    #[allow(non_snake_case)]
    fn replace_counts_in_characters() {
        // **バイトで数えると日本語で崩れる**
        assert_eq!(ev("=REPLACE(\"あいうえお\",2,2,\"XY\")", &[]), "あXYえお");
        assert_eq!(ev("=REPLACE(\"abcdef\",1,3,\"Z\")", &[]), "Zdef");
        // 位置が 0 以下は断る(黙って先頭に入れない)
        assert_eq!(ev("=REPLACE(\"abc\",0,1,\"Z\")", &[]), "#VALUE!");
    }

    #[test]
    // **日本語の試験名は家の作法。** ラテン大文字が混じると non_snake_case が鳴る
    #[allow(non_snake_case)]
    fn xmatch_searches_backwards_and_refuses_approximate() {
        let t = [("B1", "い"), ("B2", "ろ"), ("B3", "い")];
        assert_eq!(ev("=XMATCH(\"い\",B1:B3)", &t), "1");
        assert_eq!(ev("=XMATCH(\"い\",B1:B3,0,-1)", &t), "3", "後ろから探せていない");
        assert_eq!(ev("=XMATCH(\"は\",B1:B3)", &t), "#N/A");
        // 一致モード 1(完全一致か次に大きい値)。同じ値があればその位置
        assert_eq!(ev("=XMATCH(\"い\",B1:B3,1)", &t), "1");
    }

    #[test]
    fn database_functions_filter_by_a_criteria_table() {
        // 表: B1:C4(見出し + 3行)、条件表: E1:E2
        let t = [
            ("B1", "品"), ("C1", "額"),
            ("B2", "机"), ("C2", "100"),
            ("B3", "椅子"), ("C3", "200"),
            ("B4", "机"), ("C4", "300"),
            ("E1", "品"), ("E2", "机"),
        ];
        assert_eq!(ev("=DSUM(B1:C4,\"額\",E1:E2)", &t), "400");
        assert_eq!(ev("=DAVERAGE(B1:C4,\"額\",E1:E2)", &t), "200");
        assert_eq!(ev("=DCOUNT(B1:C4,\"額\",E1:E2)", &t), "2");
        assert_eq!(ev("=DMAX(B1:C4,\"額\",E1:E2)", &t), "300");
        // DGET は**1件でなければ返さない**(2件あるので #NUM!)
        assert_eq!(ev("=DGET(B1:C4,\"額\",E1:E2)", &t), "#NUM!");
        // 列は番号でも指せる
        assert_eq!(ev("=DSUM(B1:C4,2,E1:E2)", &t), "400");
    }

    #[test]
    fn the_extended_spill_returns_a_sequence() {
        let mut s = Sheet::default();
        for (a1, v) in [("B1", "3"), ("B2", "1"), ("B3", "2"),
                        ("C1", "さ"), ("C2", "あ"), ("C3", "い")] {
            s.set(Pos::parse(a1).unwrap(), Cell::input(v));
        }
        // SORTBY: C 列を B 列の順で並べ替える
        s.set(Pos::parse("E1").unwrap(), Cell::input("=SORTBY(C1:C3,B1:B3)"));
        recalc(&mut s);
        let g = |a1: &str| s.get(Pos::parse(a1).unwrap()).map(|c| c.value.display()).unwrap_or_default();
        assert_eq!((g("E1"), g("E2"), g("E3")), ("あ".into(), "い".into(), "さ".into()));

        // TAKE / DROP
        let mut s2 = Sheet::default();
        for (i, v) in ["1", "2", "3", "4"].iter().enumerate() {
            s2.set(Pos::new(i as u32, 1), Cell::input(v));
        }
        s2.set(Pos::parse("D1").unwrap(), Cell::input("=TAKE(B1:B4,2)"));
        s2.set(Pos::parse("E1").unwrap(), Cell::input("=DROP(B1:B4,-3)"));
        recalc(&mut s2);
        let h = |a1: &str| s2.get(Pos::parse(a1).unwrap()).map(|c| c.value.display()).unwrap_or_default();
        assert_eq!((h("D1"), h("D2")), ("1".into(), "2".into()), "TAKE が先頭2つでない");
        assert_eq!(h("E1"), "1", "DROP(-3) が先頭1つでない");

        // VSTACK は縦に積む
        let mut s3 = Sheet::default();
        s3.set(Pos::parse("B1").unwrap(), Cell::input("1"));
        s3.set(Pos::parse("C1").unwrap(), Cell::input("2"));
        s3.set(Pos::parse("E1").unwrap(), Cell::input("=VSTACK(B1,C1)"));
        recalc(&mut s3);
        let k = |a1: &str| s3.get(Pos::parse(a1).unwrap()).map(|c| c.value.display()).unwrap_or_default();
        assert_eq!((k("E1"), k("E2")), ("1".into(), "2".into()), "縦に積めていない");
    }
}

#[cfg(test)]
mod cell_filename_tests {
    use super::*;
    use crate::Book;

    /// Excel's `CELL("filename")` is **`path[file name]sheet name`**.
    /// Real workbooks take the part after `]` from this as the sheet name
    #[test]
    fn lays_out_the_path_file_name_and_sheet_name() {
        let sep = std::path::MAIN_SEPARATOR;
        assert_eq!(
            cell_filename(&format!("{sep}帳票{sep}売上.xlsx"), "4月"),
            format!("{sep}帳票{sep}[売上.xlsx]4月")
        );
        // A bare name with no path does not break it either
        assert_eq!(cell_filename("売上.xlsx", "4月"), "[売上.xlsx]4月");
    }

    /// **保存していないブックは空文字**(Excel と同じ)。
    /// `#NAME?` にはしない — 実装できる物を誤りにして回避させない
    #[test]
    fn before_saving_it_is_an_empty_string() {
        assert_eq!(cell_filename("", "Sheet1"), "");
    }

    /// 常套句がそのまま通ること。`=MID(CELL("filename",A1),
    /// FIND("]",CELL("filename",A1))+1, 31)` でシート名が取れる
    #[test]
    fn the_idiom_for_extracting_a_sheet_name_works() {
        let mut b = Book::new();
        b.path = format!("{s}home{s}dev{s}売上.xlsx", s = std::path::MAIN_SEPARATOR);
        b.sheets[0].name = "四月".into();
        let s = &mut b.sheets[0];
        s.set(Pos::parse("A1").unwrap(), crate::Cell::input("=CELL(\"filename\",A1)"));
        s.set(
            Pos::parse("A2").unwrap(),
            crate::Cell::input(
                "=MID(CELL(\"filename\",A1), FIND(\"]\",CELL(\"filename\",A1))+1, 31)",
            ),
        );
        recalc_book(&mut b, 0);
        let g = |a1: &str| {
            b.sheets[0].get(Pos::parse(a1).unwrap()).map(|c| c.value.display()).unwrap_or_default()
        };
        assert!(g("A1").ends_with("[売上.xlsx]四月"), "いま {}", g("A1"));
        assert_eq!(g("A2"), "四月", "シート名が取り出せない");
    }

    /// The kinds about the look of a cell are not known: an error, not a value that looks right
    #[test]
    fn the_kinds_about_the_look_of_a_cell_are_errors() {
        let mut b = Book::new();
        b.path = "/tmp/x.xlsx".into();
        b.sheets[0].set(Pos::parse("A1").unwrap(), crate::Cell::input("=CELL(\"format\",A2)"));
        recalc_book(&mut b, 0);
        assert_eq!(
            b.sheets[0].get(Pos::parse("A1").unwrap()).map(|c| c.value.display()).unwrap_or_default(),
            "#N/A"
        );
    }

    /// A single-sheet recalculation (with no workbook) does not know the path,
    /// so the answer is an empty string
    #[test]
    fn recalculation_without_a_workbook_yields_an_empty_string() {
        let mut s = Sheet::new("Sheet1");
        s.set(Pos::parse("A1").unwrap(), crate::Cell::input("=CELL(\"filename\")"));
        recalc(&mut s);
        assert_eq!(
            s.get(Pos::parse("A1").unwrap()).map(|c| c.value.display()).unwrap_or_default(),
            ""
        );
    }
}

/// **シート以外の表でも式が動く**(DESIGN「エンジンの統一」2段目)。
///
/// 式の計算は `Sheet` ではなく [`Grid`](crate::grid::Grid)(値を引ける表)を
/// 受けるようになった。ここでは**この試験だけの表**を書いて渡し、
/// `Sheet` でなくても同じ答えが出ることを確かめる。
///
/// 製品の中で `Grid` を実装しているのは、いまのところ `Sheet` だけ。
/// 文書の表の計算は `ops::table` がシートに写して行う(道を1本にするため)
#[cfg(test)]
#[allow(non_snake_case)]
mod calculation_works_on_tables_outside_a_sheet {
    use crate::calc::eval_in;
    use crate::grid::Grid;
    use crate::{Pos, TableDef, Value};

    /// 九九の表。**セルの値を式で答える**だけの、いちばん小さい表。
    /// 中身を持たなくても計算に載ることを示す
    struct TimesTable {
        defs: Vec<TableDef>,
    }

    impl TimesTable {
        fn new() -> TimesTable {
            // 1行目を見出しにして、構造化参照も通ることを見る
            TimesTable {
                defs: vec![TableDef {
                    name: "九九".into(),
                    a: Pos::new(0, 0),
                    b: Pos::new(9, 9),
                    header: true,
                    ..Default::default()
                }],
            }
        }
    }

    impl Grid for TimesTable {
        fn name(&self) -> &str {
            "九九"
        }
        fn value(&self, p: Pos) -> Value {
            // 見出しの行は列の名前、それ以外は掛け算の答え
            if p.row == 0 {
                return Value::Text(format!("{}の段", p.col + 1));
            }
            Value::Number(((p.row + 1) * (p.col + 1)) as f64)
        }
        fn tables(&self) -> &[TableDef] {
            &self.defs
        }
    }

    /// 番地の参照と範囲。B2 は 2×2 = 4
    #[test]
    fn lookup_by_address() {
        let g = TimesTable::new();
        assert_eq!(eval_in(&g, Pos::new(0, 0), "=B2"), Value::Number(4.0));
        // B2:B4 = 4, 6, 8
        assert_eq!(eval_in(&g, Pos::new(0, 0), "=SUM(B2:B4)"), Value::Number(18.0));
    }

    /// **構造化参照。** 表の名前と見出しの字で列を引く
    #[test]
    fn lookup_by_table_name_and_header() {
        let g = TimesTable::new();
        // 「3の段」= C 列の本体(2行目〜10行目)= 6,9,12,…,30
        assert_eq!(eval_in(&g, Pos::new(0, 0), "=SUM(九九[3の段])"), Value::Number(162.0));
        assert_eq!(eval_in(&g, Pos::new(0, 0), "=MAX(九九[3の段])"), Value::Number(30.0));
    }

    /// 既定のまま置いた物は既定どおり — ふりがなも隠した行も無い
    #[test]
    fn what_is_not_held_keeps_its_default() {
        let g = TimesTable::new();
        assert!(!g.any_row_hidden());
        assert!(!g.row_hidden(3));
        assert_eq!(g.phonetic(Pos::new(1, 1)), None);
    }
}

/// 引数の一部しか受けていなかった関数を Excel と同じに揃えた(2026-09-02)。
/// 期待値は Excel の仕様どおりの値
#[cfg(test)]
mod excel_argument_tests {
    use super::*;
    use crate::Cell;

    fn sheet_with(cells: &[(&str, &str)]) -> Sheet {
        let mut s = Sheet::new("Sheet1");
        for (a1, v) in cells {
            s.set(Pos::parse(a1).unwrap(), Cell::input(v));
        }
        s
    }

    fn val(s: &mut Sheet, f: &str) -> Value {
        s.set(Pos::parse("Z1").unwrap(), Cell::input(f));
        recalc(s);
        s.value(Pos::parse("Z1").unwrap())
    }

    fn t(s: &mut Sheet, f: &str) -> String {
        val(s, f).display()
    }

    fn n(s: &mut Sheet, f: &str) -> f64 {
        match val(s, f) {
            Value::Number(x) => x,
            other => panic!("{f} が数でない: {other:?}"),
        }
    }

    /// 期待値は小数 4 桁で書いてあるので、その桁で比べる
    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-4 * b.abs().max(1.0)
    }

    #[test]
    fn left_and_right_take_one_character_when_the_count_is_omitted() {
        let mut s = sheet_with(&[]);
        assert_eq!(t(&mut s, "=LEFT(\"abc\")"), "a");
        assert_eq!(t(&mut s, "=RIGHT(\"abc\")"), "c");
        assert_eq!(t(&mut s, "=LEFT(\"abc\",2)"), "ab");
        assert_eq!(t(&mut s, "=LEFT(\"abc\",-1)"), "#VALUE!");
    }

    #[test]
    fn vlookup_and_hlookup_match_approximately_by_default() {
        let mut s = sheet_with(&[
            ("A1", "1"), ("B1", "a"), ("A2", "5"), ("B2", "b"), ("A3", "10"), ("B3", "c"),
            ("D1", "apple"), ("E1", "x"), ("D2", "banana"), ("E2", "y"),
        ]);
        assert_eq!(t(&mut s, "=VLOOKUP(7,A1:B3,2)"), "b", "省略なら近似一致");
        assert_eq!(t(&mut s, "=VLOOKUP(7,A1:B3,2,TRUE)"), "b");
        assert_eq!(t(&mut s, "=VLOOKUP(100,A1:B3,2)"), "c");
        assert_eq!(t(&mut s, "=VLOOKUP(0,A1:B3,2)"), "#N/A", "最小より小さい");
        assert_eq!(t(&mut s, "=VLOOKUP(7,A1:B3,2,FALSE)"), "#N/A", "完全一致");
        assert_eq!(t(&mut s, "=VLOOKUP(5,A1:B3,2,FALSE)"), "b");
        assert_eq!(t(&mut s, "=VLOOKUP(5,A1:B3,3)"), "#REF!", "列番号が表の外");
        assert_eq!(t(&mut s, "=VLOOKUP(\"B*\",D1:E2,2,FALSE)"), "y", "ワイルドカードと大小");
        assert_eq!(t(&mut s, "=HLOOKUP(7,{1,5,10;\"a\",\"b\",\"c\"},2)"), "b");
        assert_eq!(t(&mut s, "=HLOOKUP(5,{1,5,10;\"a\",\"b\",\"c\"},2,FALSE)"), "b");
    }

    #[test]
    fn match_takes_all_three_match_types() {
        let mut s = sheet_with(&[]);
        assert_eq!(n(&mut s, "=MATCH(7,{1,5,10},1)"), 2.0);
        assert_eq!(n(&mut s, "=MATCH(7,{1,5,10})"), 2.0, "省略は 1");
        assert_eq!(n(&mut s, "=MATCH(7,{10,5,1},-1)"), 1.0, "降順で以上の最小");
        assert_eq!(n(&mut s, "=MATCH(5,{10,5,1},-1)"), 2.0);
        assert_eq!(n(&mut s, "=MATCH(4,{10,5,1},-1)"), 2.0);
        assert_eq!(t(&mut s, "=MATCH(7,{1,5,10},0)"), "#N/A");
        assert_eq!(n(&mut s, "=MATCH(\"b?\",{\"aa\",\"ba\",\"bc\"},0)"), 2.0);
        assert_eq!(n(&mut s, "=MATCH(\"BA\",{\"aa\",\"ba\"},0)"), 2.0, "大小は見ない");
    }

    #[test]
    fn index_takes_the_area_number_and_a_single_row_index() {
        let mut s = sheet_with(&[("A1", "1"), ("B1", "2"), ("A2", "3"), ("B2", "4")]);
        assert_eq!(n(&mut s, "=INDEX(A1:B2,2,1)"), 3.0);
        assert_eq!(n(&mut s, "=INDEX(A1:B2,2,1,1)"), 3.0, "領域番号 1");
        assert_eq!(t(&mut s, "=INDEX(A1:B2,2,1,2)"), "#REF!", "領域は1つしか無い");
        assert_eq!(t(&mut s, "=INDEX(A1:B2,3,1)"), "#REF!");
        assert_eq!(n(&mut s, "=INDEX(A1:B1,2)"), 2.0, "1行の範囲では列の番号");
    }

    #[test]
    fn xlookup_and_xmatch_take_match_and_search_modes() {
        let mut s = sheet_with(&[
            ("A1", "1"), ("B1", "a"), ("A2", "5"), ("B2", "b"), ("A3", "10"), ("B3", "c"),
            ("D1", "5"), ("D2", "5"), ("E1", "first"), ("E2", "last"),
        ]);
        assert_eq!(t(&mut s, "=XLOOKUP(7,A1:A3,B1:B3,\"none\")"), "none", "既定は完全一致");
        assert_eq!(t(&mut s, "=XLOOKUP(7,A1:A3,B1:B3,\"none\",-1)"), "b", "次に小さい");
        assert_eq!(t(&mut s, "=XLOOKUP(7,A1:A3,B1:B3,\"none\",1)"), "c", "次に大きい");
        assert_eq!(t(&mut s, "=XLOOKUP(\"B*\",B1:B3,A1:A3,\"none\",2)"), "5", "ワイルドカード");
        assert_eq!(t(&mut s, "=XLOOKUP(5,D1:D2,E1:E2,\"none\",0,1)"), "first");
        assert_eq!(t(&mut s, "=XLOOKUP(5,D1:D2,E1:E2,\"none\",0,-1)"), "last", "末尾から");
        assert_eq!(n(&mut s, "=XMATCH(7,A1:A3,-1)"), 2.0);
        assert_eq!(n(&mut s, "=XMATCH(7,A1:A3,1)"), 3.0);
        assert_eq!(n(&mut s, "=XMATCH(5,D1:D2,0,-1)"), 2.0);
        assert_eq!(t(&mut s, "=XMATCH(7,A1:A3)"), "#N/A");
    }

    #[test]
    fn indirect_reads_r1c1_when_told_so() {
        let mut s = sheet_with(&[("A2", "7"), ("B2", "42"), ("A3", "8")]);
        assert_eq!(n(&mut s, "=INDIRECT(\"R2C2\",FALSE)"), 42.0);
        assert_eq!(n(&mut s, "=INDIRECT(\"B2\",TRUE)"), 42.0);
        assert_eq!(n(&mut s, "=SUM(INDIRECT(\"R2C1:R3C1\",FALSE))"), 15.0);
        // Z1 から見て R[1]C[-25] は A2
        assert_eq!(n(&mut s, "=INDIRECT(\"R[1]C[-25]\",FALSE)"), 7.0);
        assert_eq!(t(&mut s, "=INDIRECT(\"R2C2\")"), "#REF!", "A1 形式としては読めない");
    }

    #[test]
    fn address_takes_every_reference_kind_the_style_and_the_sheet_name() {
        let mut s = sheet_with(&[]);
        assert_eq!(t(&mut s, "=ADDRESS(2,3)"), "$C$2");
        assert_eq!(t(&mut s, "=ADDRESS(2,3,2)"), "C$2");
        assert_eq!(t(&mut s, "=ADDRESS(2,3,3)"), "$C2");
        assert_eq!(t(&mut s, "=ADDRESS(2,3,4)"), "C2");
        assert_eq!(t(&mut s, "=ADDRESS(2,3,1,FALSE)"), "R2C3");
        assert_eq!(t(&mut s, "=ADDRESS(2,3,2,FALSE)"), "R2C[3]");
        assert_eq!(t(&mut s, "=ADDRESS(2,3,4,FALSE)"), "R[2]C[3]");
        assert_eq!(t(&mut s, "=ADDRESS(2,3,1,TRUE,\"Sheet1\")"), "Sheet1!$C$2");
        assert_eq!(t(&mut s, "=ADDRESS(2,3,1,TRUE,\"My Sheet\")"), "'My Sheet'!$C$2");
        assert_eq!(t(&mut s, "=ADDRESS(2,3,5)"), "#VALUE!");
    }

    #[test]
    fn sort_and_unique_work_by_column_and_unique_can_keep_only_singles() {
        let mut s = sheet_with(&[
            ("A1", "3"), ("B1", "1"), ("C1", "2"),
            ("A2", "1"), ("A3", "2"), ("A4", "1"),
            ("H1", "=SORT(A1:C1,1,1,TRUE)"),
            ("H2", "=UNIQUE(A2:A4,FALSE,TRUE)"),
            ("H3", "=UNIQUE(A1:C1,TRUE)"),
            ("H5", "=UNIQUE({1,2,1},TRUE)"),
        ]);
        recalc(&mut s);
        let g = |a1: &str| s.value(Pos::parse(a1).unwrap());
        assert_eq!((g("H1"), g("I1"), g("J1")),
            (Value::Number(1.0), Value::Number(2.0), Value::Number(3.0)), "列方向の並べ替え");
        assert_eq!(g("H2"), Value::Number(2.0), "1回だけ出る物");
        assert_eq!(g("I2"), Value::Empty);
        assert_eq!((g("H5"), g("I5"), g("J5")),
            (Value::Number(1.0), Value::Number(2.0), Value::Empty), "列の比較");
    }

    #[test]
    fn criteria_take_wildcards_and_not_equal_text() {
        let mut s = sheet_with(&[
            ("A1", "apple"), ("B1", "10"), ("A2", "banana"), ("B2", "20"),
            ("A3", "apricot"), ("B3", "30"), ("A4", "*"), ("B4", "40"),
            ("D1", "5"), ("D2", "x"),
        ]);
        assert_eq!(n(&mut s, "=COUNTIF(A1:A4,\"a*\")"), 2.0);
        assert_eq!(n(&mut s, "=COUNTIF(A1:A4,\"A*\")"), 2.0, "大小は見ない");
        assert_eq!(n(&mut s, "=COUNTIF(A1:A4,\"?????\")"), 1.0);
        assert_eq!(n(&mut s, "=COUNTIF(A1:A4,\"~*\")"), 1.0, "~ で * そのもの");
        assert_eq!(n(&mut s, "=COUNTIF(A1:A4,\"<>apple\")"), 3.0);
        assert_eq!(n(&mut s, "=COUNTIF(D1:D3,\"<>5\")"), 2.0, "文字も空も 5 ではない");
        assert_eq!(n(&mut s, "=COUNTIF(D1:D3,\">3\")"), 1.0, "文字は数の比較に入らない");
        assert_eq!(n(&mut s, "=SUMIF(A1:A4,\"<>apple\",B1:B4)"), 90.0);
        assert_eq!(n(&mut s, "=SUMIF(A1:A4,\"*an*\",B1:B4)"), 20.0);
        assert_eq!(n(&mut s, "=SUMIFS(B1:B4,A1:A4,\"a*\",B1:B4,\">15\")"), 30.0);
        assert_eq!(n(&mut s, "=AVERAGEIF(A1:A4,\"ap*\",B1:B4)"), 20.0);
        assert_eq!(n(&mut s, "=MAXIFS(B1:B4,A1:A4,\"<>*an*\")"), 40.0);
    }

    #[test]
    fn database_functions_take_wildcards_in_the_criteria() {
        let mut s = sheet_with(&[
            ("A1", "品名"), ("B1", "金額"),
            ("A2", "りんご"), ("B2", "100"),
            ("A3", "りんご酢"), ("B3", "200"),
            ("A4", "みかん"), ("B4", "300"),
            ("D1", "品名"), ("D2", "りんご*"),
            ("F1", "品名"), ("F2", "<>りんご"),
        ]);
        assert_eq!(n(&mut s, "=DSUM(A1:B4,\"金額\",D1:D2)"), 300.0);
        assert_eq!(n(&mut s, "=DCOUNT(A1:B4,\"金額\",D1:D2)"), 2.0);
        assert_eq!(n(&mut s, "=DSUM(A1:B4,\"金額\",F1:F2)"), 500.0);
        assert_eq!(n(&mut s, "=DMAX(A1:B4,\"金額\",F1:F2)"), 300.0);
    }

    #[test]
    fn search_takes_wildcards_but_find_does_not() {
        let mut s = sheet_with(&[]);
        assert_eq!(n(&mut s, "=SEARCH(\"b?n\",\"xbanana\")"), 2.0);
        assert_eq!(n(&mut s, "=SEARCH(\"*na\",\"banana\")"), 1.0);
        assert_eq!(n(&mut s, "=SEARCH(\"n*a\",\"banana\",4)"), 5.0, "開始位置から");
        assert_eq!(n(&mut s, "=SEARCH(\"~?\",\"a?b\")"), 2.0, "~ で ? そのもの");
        assert_eq!(t(&mut s, "=SEARCH(\"z*\",\"banana\")"), "#VALUE!");
        assert_eq!(t(&mut s, "=FIND(\"b?n\",\"xbanana\")"), "#VALUE!");
    }

    #[test]
    fn roman_takes_the_four_short_forms() {
        let mut s = sheet_with(&[]);
        assert_eq!(t(&mut s, "=ROMAN(499)"), "CDXCIX");
        assert_eq!(t(&mut s, "=ROMAN(499,0)"), "CDXCIX");
        assert_eq!(t(&mut s, "=ROMAN(499,1)"), "LDVLIV");
        assert_eq!(t(&mut s, "=ROMAN(499,2)"), "XDIX");
        assert_eq!(t(&mut s, "=ROMAN(499,3)"), "VDIV");
        assert_eq!(t(&mut s, "=ROMAN(499,4)"), "ID");
        assert_eq!(t(&mut s, "=ROMAN(499,FALSE)"), "ID");
        assert_eq!(t(&mut s, "=ROMAN(499,TRUE)"), "CDXCIX");
        assert_eq!(t(&mut s, "=ROMAN(2024)"), "MMXXIV");
        assert_eq!(t(&mut s, "=ROMAN(3999,4)"), "MMMIM");
        assert_eq!(t(&mut s, "=ROMAN(499,5)"), "#VALUE!");
    }

    #[test]
    fn ceiling_and_floor_math_take_the_mode() {
        let mut s = sheet_with(&[]);
        assert_eq!(n(&mut s, "=CEILING.MATH(-6.1,2)"), -6.0);
        assert_eq!(n(&mut s, "=CEILING.MATH(-6.1,2,1)"), -8.0, "0 から遠い方へ");
        assert_eq!(n(&mut s, "=CEILING.MATH(6.1,2,1)"), 8.0, "正の数は変わらない");
        assert_eq!(n(&mut s, "=FLOOR.MATH(-6.1,2)"), -8.0);
        assert_eq!(n(&mut s, "=FLOOR.MATH(-6.1,2,1)"), -6.0, "0 に近い方へ");
        assert_eq!(n(&mut s, "=FLOOR.MATH(6.1,2,1)"), 6.0);
    }

    #[test]
    fn subtotal_skips_filtered_rows_and_the_hundreds_skip_hidden_rows_too() {
        let mut s = sheet_with(&[("A1", "10"), ("A2", "20"), ("A3", "30"), ("A4", "40")]);
        // 2行目(20)を絞り込みで隠す
        s.filter_hidden.insert(1);
        assert_eq!(n(&mut s, "=SUBTOTAL(9,A1:A4)"), 80.0, "1〜11 も絞り込みの行は飛ばす");
        assert_eq!(n(&mut s, "=SUBTOTAL(109,A1:A4)"), 80.0);
        assert_eq!(n(&mut s, "=SUBTOTAL(102,A1:A4)"), 3.0);
        assert_eq!(n(&mut s, "=SUM(A1:A4)"), 100.0, "普通の SUM は影響を受けない");
        // 3行目(30)を手で隠す
        s.row_hidden.insert(2);
        assert_eq!(n(&mut s, "=SUBTOTAL(9,A1:A4)"), 80.0, "手で隠した行は 1〜11 では数える");
        assert_eq!(n(&mut s, "=SUBTOTAL(109,A1:A4)"), 50.0);
        assert_eq!(n(&mut s, "=AGGREGATE(9,1,A1:A4)"), 50.0, "オプション 1 は隠れた行を飛ばす");
    }

    #[test]
    fn weekday_takes_every_return_type() {
        let mut s = sheet_with(&[("A1", "=DATE(2026,9,2)")]); // 水曜
        for (kind, want) in [(1, 4), (2, 3), (3, 2), (11, 3), (12, 2), (13, 1), (14, 7),
                             (15, 6), (16, 5), (17, 4)] {
            assert_eq!(n(&mut s, &format!("=WEEKDAY(A1,{kind})")), want as f64, "種類 {kind}");
        }
        assert_eq!(n(&mut s, "=WEEKDAY(A1)"), 4.0);
        assert_eq!(t(&mut s, "=WEEKDAY(A1,5)"), "#NUM!");
    }

    #[test]
    fn weeknum_takes_every_return_type() {
        let mut s = sheet_with(&[]);
        // 2026-01-01 は木曜、01-04 は日曜、01-05 は月曜
        assert_eq!(n(&mut s, "=WEEKNUM(DATE(2026,1,1))"), 1.0);
        assert_eq!(n(&mut s, "=WEEKNUM(DATE(2026,1,4))"), 2.0, "日曜始まり");
        assert_eq!(n(&mut s, "=WEEKNUM(DATE(2026,1,4),2)"), 1.0, "月曜始まり");
        assert_eq!(n(&mut s, "=WEEKNUM(DATE(2026,1,5),2)"), 2.0);
        assert_eq!(n(&mut s, "=WEEKNUM(DATE(2026,1,5),11)"), 2.0);
        assert_eq!(n(&mut s, "=WEEKNUM(DATE(2026,1,5),15)"), 2.0, "金曜始まり");
        assert_eq!(n(&mut s, "=WEEKNUM(DATE(2026,1,1),15)"), 1.0);
        assert_eq!(n(&mut s, "=WEEKNUM(DATE(2026,1,4),17)"), 2.0, "日曜始まり");
        assert_eq!(n(&mut s, "=WEEKNUM(DATE(2026,1,4),21)"), 1.0, "ISO");
        assert_eq!(n(&mut s, "=WEEKNUM(DATE(2025,12,31),21)"), 1.0, "ISO では翌年の第1週");
        assert_eq!(t(&mut s, "=WEEKNUM(DATE(2026,1,4),3)"), "#NUM!");
    }

    #[test]
    fn days360_takes_the_european_method() {
        let mut s = sheet_with(&[]);
        assert_eq!(n(&mut s, "=DAYS360(DATE(2026,1,30),DATE(2026,3,31))"), 60.0);
        assert_eq!(n(&mut s, "=DAYS360(DATE(2026,1,29),DATE(2026,3,31))"), 62.0, "米国方式");
        assert_eq!(n(&mut s, "=DAYS360(DATE(2026,1,29),DATE(2026,3,31),TRUE)"), 61.0, "ヨーロッパ方式");
        assert_eq!(n(&mut s, "=DAYS360(DATE(2026,2,28),DATE(2026,3,31))"), 30.0, "2月末は 30 日");
        assert_eq!(n(&mut s, "=DAYS360(DATE(2026,2,28),DATE(2026,3,31),TRUE)"), 32.0);
        assert_eq!(n(&mut s, "=DAYS360(DATE(2026,1,31),DATE(2026,3,1))"), 31.0);
    }

    #[test]
    fn yearfrac_basis_one_uses_the_actual_year_length() {
        let mut s = sheet_with(&[]);
        assert!(close(n(&mut s, "=YEARFRAC(DATE(2024,1,1),DATE(2024,7,1),1)"), 182.0 / 366.0));
        assert!(close(n(&mut s, "=YEARFRAC(DATE(2025,1,1),DATE(2025,7,1),1)"), 181.0 / 365.0));
        assert!(close(n(&mut s, "=YEARFRAC(DATE(2023,6,1),DATE(2024,6,1),1)"), 1.0), "閏日を挟む1年");
        assert!(close(n(&mut s, "=YEARFRAC(DATE(2023,1,1),DATE(2025,1,1),1)"), 731.0 / (1096.0 / 3.0)));
        assert!(close(n(&mut s, "=YEARFRAC(DATE(2024,2,29),DATE(2024,8,31),0)"), 0.5), "米国方式の2月末");
        assert!(close(n(&mut s, "=YEARFRAC(DATE(2026,7,1),DATE(2026,1,1))"), 0.5), "逆でも正");
    }

    #[test]
    fn payments_take_the_type_and_rate_takes_a_guess() {
        let mut s = sheet_with(&[]);
        assert!(close(n(&mut s, "=PMT(0.01,60,1000000)"), -22244.4477));
        assert!(close(n(&mut s, "=PMT(0.01,60,1000000,0,1)"), -22024.2056), "期首払い");
        assert!(close(n(&mut s, "=PV(0.05,10,-100,0,1)"), 810.7822));
        assert!(close(n(&mut s, "=PV(0.05,10,-100)"), 772.1735));
        assert!(close(n(&mut s, "=FV(0.05,10,-100,0,1)"), 1320.6787));
        assert!(close(n(&mut s, "=NPER(0.01,-100,1000,0,1)"), 10.4780));
        assert!(close(n(&mut s, "=NPER(0.01,-100,1000)"), 10.5883));
        assert!(close(n(&mut s, "=RATE(60,-22244.4477,1000000)"), 0.01));
        assert!(close(n(&mut s, "=RATE(60,-22024.2056,1000000,0,1)"), 0.01), "期首払い");
        assert!(close(n(&mut s, "=RATE(60,-22244.4477,1000000,0,0,0.05)"), 0.01), "推定値から");
    }
}

/// XLOOKUP / XMATCH の二分探索(検索モード 2 と -2)。
#[cfg(test)]
mod binary_search_tests {
    use super::*;
    use crate::Cell;

    fn sheet_with(cells: &[(&str, &str)]) -> Sheet {
        let mut s = Sheet::new("Sheet1");
        for (a1, v) in cells {
            s.set(Pos::parse(a1).unwrap(), Cell::input(v));
        }
        s
    }
    fn value_of(s: &mut Sheet, f: &str) -> Value {
        let p = Pos::parse("Z100").unwrap();
        s.set(p, Cell::input(f));
        recalc(s);
        s.value(p)
    }

    #[test]
    fn a_sorted_range_is_found_by_binary_search() {
        let mut s = sheet_with(&[
            ("A1", "1"), ("B1", "a"),
            ("A2", "3"), ("B2", "b"),
            ("A3", "5"), ("B3", "c"),
            ("A4", "7"), ("B4", "d"),
            ("A5", "9"), ("B5", "e"),
        ]);
        // 昇順の並び。完全一致
        assert_eq!(value_of(&mut s, "=XMATCH(7,A1:A5,0,2)"), Value::Number(4.0));
        assert_eq!(value_of(&mut s, "=XLOOKUP(7,A1:A5,B1:B5,\"無し\",0,2)"), Value::Text("d".into()));
        // 完全一致か次に小さい値(-1)、次に大きい値(1)
        assert_eq!(value_of(&mut s, "=XLOOKUP(6,A1:A5,B1:B5,\"無し\",-1,2)"), Value::Text("c".into()));
        assert_eq!(value_of(&mut s, "=XLOOKUP(6,A1:A5,B1:B5,\"無し\",1,2)"), Value::Text("d".into()));
        // 端より外
        assert_eq!(value_of(&mut s, "=XLOOKUP(0,A1:A5,B1:B5,\"無し\",-1,2)"), Value::Text("無し".into()));
        assert_eq!(value_of(&mut s, "=XLOOKUP(10,A1:A5,B1:B5,\"無し\",1,2)"), Value::Text("無し".into()));
        assert_eq!(value_of(&mut s, "=XLOOKUP(10,A1:A5,B1:B5,\"無し\",0,2)"), Value::Text("無し".into()));
        // 文字も二分探索で引ける(大文字と小文字は区別しない)
        assert_eq!(value_of(&mut s, "=XMATCH(\"C\",B1:B5,0,2)"), Value::Number(3.0));
    }

    #[test]
    fn a_descending_range_uses_search_mode_minus_two() {
        let mut s = sheet_with(&[
            ("A1", "9"), ("A2", "7"), ("A3", "5"), ("A4", "3"), ("A5", "1"),
        ]);
        assert_eq!(value_of(&mut s, "=XMATCH(3,A1:A5,0,-2)"), Value::Number(4.0));
        // 次に大きい値は上の側、次に小さい値は下の側
        assert_eq!(value_of(&mut s, "=XMATCH(6,A1:A5,1,-2)"), Value::Number(2.0));
        assert_eq!(value_of(&mut s, "=XMATCH(6,A1:A5,-1,-2)"), Value::Number(3.0));
        assert_eq!(value_of(&mut s, "=XMATCH(6,A1:A5,0,-2)"), Value::Error("#N/A".into()));
    }

    #[test]
    fn an_unsorted_range_gives_no_guarantee_under_binary_search() {
        // 並びが崩れている範囲。5 は2番目にあるが、二分探索は真ん中の 3 を
        // 見て右半分(7, 9)へ進むので見つけられない。
        // Excel も同じで、並んでいない範囲への二分探索の答えは保証されない
        let mut s = sheet_with(&[
            ("A1", "1"), ("A2", "5"), ("A3", "3"), ("A4", "7"), ("A5", "9"),
        ]);
        assert_eq!(value_of(&mut s, "=XMATCH(3,A1:A5,0,1)"), Value::Number(3.0), "線形探索なら見つかる");
        assert_eq!(
            value_of(&mut s, "=XMATCH(5,A1:A5,0,2)"),
            Value::Error("#N/A".into()),
            "二分探索は並びが崩れていると見つからないことがある"
        );
    }

    #[test]
    fn a_wildcard_cannot_be_combined_with_binary_search() {
        let mut s = sheet_with(&[("A1", "abc"), ("A2", "bcd")]);
        assert_eq!(value_of(&mut s, "=XMATCH(\"b*\",A1:A2,2,2)"), Value::Error("#VALUE!".into()));
        assert_eq!(value_of(&mut s, "=XMATCH(\"b*\",A1:A2,2,1)"), Value::Number(2.0));
        // 知らない検索モードも #VALUE!
        assert_eq!(value_of(&mut s, "=XMATCH(\"abc\",A1:A2,0,3)"), Value::Error("#VALUE!".into()));
    }
}

/// 参照の和 `(A1:B2,C3:D4)` と INDEX の領域番号。
#[cfg(test)]
mod reference_union_tests {
    use super::*;
    use crate::Cell;

    fn sheet_with(cells: &[(&str, &str)]) -> Sheet {
        let mut s = Sheet::new("Sheet1");
        for (a1, v) in cells {
            s.set(Pos::parse(a1).unwrap(), Cell::input(v));
        }
        s
    }
    fn value_of(s: &mut Sheet, f: &str) -> Value {
        let p = Pos::parse("Z100").unwrap();
        s.set(p, Cell::input(f));
        recalc(s);
        s.value(p)
    }

    fn two_areas() -> Sheet {
        // A1:B2 と D4:E5 の2つの領域
        sheet_with(&[
            ("A1", "1"), ("B1", "2"),
            ("A2", "3"), ("B2", "4"),
            ("D4", "10"), ("E4", "20"),
            ("D5", "30"), ("E5", "40"),
        ])
    }

    #[test]
    fn index_picks_an_area_by_its_number() {
        let mut s = two_areas();
        assert_eq!(value_of(&mut s, "=INDEX((A1:B2,D4:E5),2,1)"), Value::Number(3.0), "領域番号を省けば1つ目");
        assert_eq!(value_of(&mut s, "=INDEX((A1:B2,D4:E5),2,1,1)"), Value::Number(3.0));
        assert_eq!(value_of(&mut s, "=INDEX((A1:B2,D4:E5),2,1,2)"), Value::Number(30.0));
        assert_eq!(value_of(&mut s, "=INDEX((A1:B2,D4:E5),1,2,2)"), Value::Number(20.0));
        // 領域の数を超えた番号は #REF!
        assert_eq!(value_of(&mut s, "=INDEX((A1:B2,D4:E5),1,1,3)"), Value::Error("#REF!".into()));
        // 和でない範囲に 2 を渡しても #REF!(今までどおり)
        assert_eq!(value_of(&mut s, "=INDEX(A1:B2,1,1,2)"), Value::Error("#REF!".into()));
    }

    #[test]
    fn aggregates_count_every_area() {
        let mut s = two_areas();
        assert_eq!(value_of(&mut s, "=SUM((A1:B2,D4:E5))"), Value::Number(110.0));
        assert_eq!(value_of(&mut s, "=COUNT((A1:B2,D4:E5))"), Value::Number(8.0));
        assert_eq!(value_of(&mut s, "=MAX((A1:B2,D4:E5))"), Value::Number(40.0));
        // 3つ以上も、入れ子の括弧も
        assert_eq!(value_of(&mut s, "=SUM((A1:A2,B1:B2,D4:E5))"), Value::Number(110.0));
        assert_eq!(value_of(&mut s, "=SUM(((A1:B2),D4:E5))"), Value::Number(110.0));
    }

    #[test]
    fn a_function_that_needs_one_range_refuses_the_union() {
        let mut s = two_areas();
        assert_eq!(value_of(&mut s, "=VLOOKUP(3,(A1:B2,D4:E5),2,FALSE)"), Value::Error("#VALUE!".into()));
        // 四則にも使えない。セルに単独で置いても #VALUE!
        assert_eq!(value_of(&mut s, "=(A1:B2,D4:E5)*2"), Value::Error("#VALUE!".into()));
        assert_eq!(value_of(&mut s, "=(A1:B2,D4:E5)"), Value::Error("#VALUE!".into()));
        // 範囲でない物を和にはできない(式の誤り)
        assert_eq!(value_of(&mut s, "=SUM((1,2))"), Value::Error("#ERROR!".into()));
    }
}

/// `=df(...)` — column definitions, written in polars syntax and computed
/// with Rust polars (docs/en/df-manual.adoc).
#[cfg(all(test, feature = "polars"))]
mod df_tests {
    use super::*;
    use crate::{Cell, TableDef};

    /// A1:C4 の表「売上」(見出し + 3行)。品名・単価・数量
    fn quotation() -> Sheet {
        let mut s = Sheet::new("Sheet1");
        let rows = [
            ("A1", "品名"), ("B1", "単価"), ("C1", "数量"),
            ("A2", "A4 コピー用紙"), ("B2", "420"), ("C2", "30"),
            ("A3", "トナー"), ("B3", "8900"), ("C3", "2"),
            ("A4", "ファイル"), ("B4", "180"), ("C4", "50"),
        ];
        for (a1, v) in rows {
            s.set(Pos::parse(a1).unwrap(), Cell::input(v));
        }
        s.tables.push(TableDef {
            name: "売上".into(),
            a: Pos::parse("A1").unwrap(),
            b: Pos::parse("C4").unwrap(),
            header: true,
            ..Default::default()
        });
        s
    }
    fn put(s: &mut Sheet, cell: &str, f: &str) {
        s.set(Pos::parse(cell).unwrap(), Cell::input(f));
    }
    fn v(s: &Sheet, a1: &str) -> Value {
        s.value(Pos::parse(a1).unwrap())
    }
    fn t(s: &Sheet, a1: &str) -> String {
        v(s, a1).display()
    }
    fn n(x: f64) -> Value {
        Value::Number(x)
    }

    /// Every method of the manual gives what polars gives (df_answers.tsv). A cell has one kind
    /// of number, so where polars tells 3 from 3.0 the table has no line.
    #[test]
    fn df_answers_of_polars() {
        let columns: [(&str, [&str; 6]); 6] = [
            ("n", ["3", "1", "8", "3", "5", "2"]),
            ("x", ["2.5", "-1.25", "", "4.45", "0.5", "3"]),
            ("w", ["abc", "Abc", "", "b a", "aca", " z "]),
            ("g", ["p", "q", "p", "p", "q", "q"]),
            ("d", ["2026-01-31", "2024-02-29", "", "2026-12-26", "2025-07-01", "2026-03-08"]),
            ("b", ["TRUE", "FALSE", "TRUE", "", "FALSE", "TRUE"]),
        ];
        let day = |x: &str| crate::calc::typed::interpret(x, false).unwrap().value;
        let mut base = Sheet::new("S");
        for (c, (name, rows)) in columns.iter().enumerate() {
            base.set(Pos::new(0, c as u32), Cell::input(name));
            for (r, x) in rows.iter().enumerate().filter(|(_, x)| !x.is_empty()) {
                let cell = match *name {
                    "w" => Cell { value: Value::Text(x.to_string()), ..Default::default() },
                    "d" => Cell { value: Value::Number(day(x)), ..Default::default() },
                    _ => Cell::input(x),
                };
                base.set(Pos::new(r as u32 + 1, c as u32), cell);
            }
        }
        base.tables.push(TableDef { name: "T".into(), a: Pos::new(0, 0), b: Pos::new(6, 5), header: true, ..Default::default() });
        let mut wrong = Vec::new();
        for line in include_str!("df_answers.tsv").lines().filter(|l| !l.starts_with('#')) {
            let mut parts = line.split('\t');
            let f = parts.next().unwrap();
            let mut s = base.clone();
            put(&mut s, "J1", &format!("=df(T[r] = {f})"));
            recalc(&mut s);
            for (r, want) in parts.enumerate() {
                let got = s.value(Pos::new(r as u32 + 1, 6));
                let same = match (&got, want) {
                    (Value::Empty, "(none)") => true,
                    (Value::Bool(b), "TRUE" | "FALSE") => *b == (want == "TRUE"),
                    (Value::Error(e), "inf" | "-inf") => e == "#DIV/0!",
                    (Value::Error(e), "nan") => e == "#NUM!",
                    (Value::Text(t), w) if w.starts_with('"') => *t == w[1..w.len() - 1],
                    (Value::Number(n), w) if w.starts_with('#') => *n == day(&w[1..]),
                    (Value::Number(n), w) => w.parse::<f64>().is_ok_and(|w| (n - w).abs() <= 1e-12 * w.abs().max(1.0)),
                    _ => false,
                };
                if !same {
                    wrong.push(format!("{f} row {}: {got:?} instead of {want} ({})", r + 1, t(&s, "J1")));
                }
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn a_column_needs_room_and_a_header_row() {
        let mut s = quotation();
        put(&mut s, "D3", "memo");
        put(&mut s, "F1", "=df(売上[金額] = 売上[単価] * 2)");
        recalc(&mut s);
        assert_eq!(t(&s, "F1"), "売上[金額] を足す場所(D 列)が空いていません");
        assert_eq!(t(&s, "D3"), "memo");
        s.tables[0].header = false;
        recalc(&mut s);
        assert_eq!(t(&s, "F1"), "表 売上 に見出しの行が無いので、列を名前で引けません");
    }

    #[test]
    fn a_column_is_defined_once_and_fills_every_row() {
        let mut s = quotation();
        put(&mut s, "F1", "=df(売上[金額] = 売上[単価] * 売上[数量])");
        recalc(&mut s);
        // The column is added at the right end; its header is the name
        assert_eq!(t(&s, "D1"), "金額");
        assert_eq!(s.tables[0].b, Pos::parse("D4").unwrap(), "the table grows by a column");
        assert_eq!(v(&s, "D2"), n(12600.0));
        assert_eq!(v(&s, "D3"), n(17800.0));
        assert_eq!(v(&s, "D4"), n(9000.0));
        // The cell shows the name of the defined column
        assert_eq!(t(&s, "F1"), "売上[金額]");
        // An ordinary formula reads the defined column
        put(&mut s, "F2", "=SUM(売上[金額])");
        recalc(&mut s);
        assert_eq!(v(&s, "F2"), n(39400.0));
    }

    #[test]
    fn a_new_row_fills_itself() {
        let mut s = quotation();
        put(&mut s, "F1", "=df(売上[金額] = 売上[単価] * 売上[数量])");
        recalc(&mut s);
        // A row added and the table widened: the next recalculation fills it
        put(&mut s, "A5", "封筒");
        put(&mut s, "B5", "12");
        put(&mut s, "C5", "100");
        s.tables[0].b = Pos::parse("D5").unwrap();
        recalc(&mut s);
        assert_eq!(v(&s, "D5"), n(1200.0));
    }

    #[test]
    fn several_definitions_and_a_constant() {
        let mut s = quotation();
        put(&mut s, "F1", "=df(税率 = 0.1, 売上[金額] = 売上[単価] * 売上[数量], 売上[税額] = 売上[金額] * 税率)");
        recalc(&mut s);
        assert_eq!(t(&s, "D1"), "金額");
        assert_eq!(t(&s, "E1"), "税額");
        assert_eq!(v(&s, "E2"), n(1260.0));
        assert_eq!(v(&s, "E3"), n(1780.0));
        assert_eq!(v(&s, "E4"), n(900.0));
        assert_eq!(t(&s, "F1"), "売上[金額], 売上[税額]", "a constant is not a column, so it is not shown");
    }

    #[test]
    fn a_constant_reads_a_defined_name_and_a_cell() {
        let mut s = quotation();
        s.names.push(crate::DefinedName::new("割引", "H1"));
        put(&mut s, "H1", "0.5");
        put(&mut s, "H2", "100");
        put(&mut s, "F1", "=df(基準 = h2 + 1, 売上[x] = 売上[単価] * 割引 + 基準)");
        recalc(&mut s);
        assert_eq!(v(&s, "D2"), n(420.0 * 0.5 + 101.0));
    }

    #[test]
    fn the_order_comes_from_the_dependencies_not_the_text() {
        let mut s = quotation();
        // The tax is written first and the amount after it, in another cell
        put(&mut s, "F1", "=df(売上[税額] = 売上[金額] * 0.1)");
        put(&mut s, "F2", "=df(売上[金額] = 売上[単価] * 売上[数量])");
        recalc(&mut s);
        assert_eq!(v(&s, "D2"), n(12600.0));
        assert_eq!(t(&s, "E1"), "税額");
        assert_eq!(v(&s, "E2"), n(1260.0));
        assert_eq!(t(&s, "F1"), "売上[税額]");
        assert_eq!(t(&s, "F2"), "売上[金額]");
    }

    #[test]
    fn an_existing_column_is_filled_in_place() {
        let mut s = quotation();
        put(&mut s, "D1", "金額");
        put(&mut s, "D2", "1");
        put(&mut s, "D3", "=B3");
        s.tables[0].b = Pos::parse("D4").unwrap();
        put(&mut s, "F1", "=df(売上[金額] = 売上[単価] * 売上[数量])");
        recalc(&mut s);
        assert_eq!(s.tables[0].b, Pos::parse("D4").unwrap(), "the table does not grow");
        assert_eq!(v(&s, "D2"), n(12600.0));
        assert_eq!(v(&s, "D3"), n(17800.0), "a formula that was in the column gives way to the definition");
        assert_eq!(s.get(Pos::parse("D3").unwrap()).unwrap().formula, None);
    }

    #[test]
    fn the_same_column_defined_twice_is_refused_on_both() {
        let mut s = quotation();
        put(&mut s, "F1", "=df(売上[金額] = 売上[単価] * 売上[数量])");
        put(&mut s, "F3", "=df(売上[金額] = 売上[単価])");
        recalc(&mut s);
        let e = Value::Error("売上[金額] を2回定義しています(F1 と F3)".into());
        assert_eq!(v(&s, "F1"), e);
        assert_eq!(v(&s, "F3"), e);
        assert_eq!(v(&s, "D1"), Value::Empty, "neither is used");
    }

    #[test]
    fn a_loop_is_refused_and_named_in_order() {
        let mut s = quotation();
        put(&mut s, "F1", "=df(売上[金額] = 売上[税額] * 10, 売上[税額] = 売上[金額] * 0.1)");
        recalc(&mut s);
        assert_eq!(
            v(&s, "F1"),
            Value::Error("定義が循環しています(売上[金額] → 売上[税額] → 売上[金額])".into())
        );
        assert_eq!(v(&s, "D1"), Value::Empty);
    }

    #[test]
    fn an_excel_function_is_refused_with_how_to_write_it() {
        let mut s = quotation();
        put(&mut s, "F1", "=df(売上[累計] = SUM(売上[単価]))");
        put(&mut s, "F2", "=df(売上[x] = IF(売上[単価] > 1, 1, 2))");
        put(&mut s, "F3", "=df(売上[y] = 売上[単価] = 1)");
        put(&mut s, "F4", "=df(売上[z] = 売上[単価] ^ 2)");
        recalc(&mut s);
        assert_eq!(
            v(&s, "F1"),
            Value::Error("df の中では Excel の関数 SUM は使えません。列.sum() と書きます".into())
        );
        assert_eq!(
            v(&s, "F2"),
            Value::Error("df の中では Excel の関数 IF は使えません。pl.when(条件).then(値).otherwise(値) と書きます".into())
        );
        assert_eq!(v(&s, "F3"), Value::Error("等しいかどうかは == と書きます".into()));
        assert_eq!(v(&s, "F4"), Value::Error("べき乗は ** と書きます".into()));
        assert_eq!(v(&s, "D1"), Value::Empty);
    }

    #[test]
    fn a_column_written_for_a_name_says_so() {
        let mut s = quotation();
        put(&mut s, "F2", "=df(税率 = 売上[単価])");
        recalc(&mut s);
        assert_eq!(
            v(&s, "F2"),
            Value::Error("名前 税率 の右辺には列を書けません(列の定義は 表[列] = 数式 と書きます)".into())
        );
    }

    #[test]
    fn a_column_of_another_table_is_only_for_lookups() {
        let mut s = quotation();
        s.tables.push(TableDef { name: "科目表".into(), a: Pos::parse("H1").unwrap(), b: Pos::parse("H3").unwrap(), header: true, ..Default::default() });
        put(&mut s, "H1", "名前");
        put(&mut s, "F2", "=df(売上[科目名] = 科目表[名前])");
        recalc(&mut s);
        assert_eq!(
            v(&s, "F2"),
            Value::Error("別の表の列は、.replace_strict(...)、.replace(...)、.is_in(...) の中でだけ使えます(科目表[名前])".into())
        );
    }

    #[test]
    fn a_missing_table_or_column_is_named() {
        let mut s = quotation();
        put(&mut s, "F1", "=df(仕入[金額] = 仕入[単価])");
        put(&mut s, "F2", "=df(売上[金額] = 売上[原価] * 2)");
        put(&mut s, "F3", "=df(売上[x] = 無い * 2)");
        recalc(&mut s);
        assert_eq!(v(&s, "F1"), Value::Error("表 仕入 が見つかりません".into()));
        assert_eq!(v(&s, "F2"), Value::Error("売上[原価] が見つかりません".into()));
        assert_eq!(v(&s, "F3"), Value::Error("名前 無い が見つかりません".into()));
    }

    #[test]
    fn a_definition_that_uses_a_failed_one_is_not_used_either() {
        let mut s = quotation();
        put(&mut s, "F1", "=df(売上[金額] = 売上[原価] * 2)");
        put(&mut s, "F2", "=df(売上[税額] = 売上[金額] * 0.1)");
        recalc(&mut s);
        assert_eq!(v(&s, "F2"), Value::Error("売上[税額] は、エラーになった 売上[金額] を使っています".into()));
    }

    #[test]
    fn a_column_that_reads_formula_cells_settles() {
        // The unit price column is a formula of another cell: the df reads its answer
        // (it takes a pass or two to settle)
        let mut s = quotation();
        put(&mut s, "B2", "=H1*2");
        put(&mut s, "H1", "210");
        put(&mut s, "F1", "=df(売上[金額] = 売上[単価] * 売上[数量])");
        recalc(&mut s);
        assert_eq!(v(&s, "D2"), n(12600.0));
    }

    #[test]
    fn when_then_otherwise_round_and_a_running_total() {
        let mut s = quotation();
        put(
            &mut s,
            "K1",
            "=df(売上[区分] = pl.when(売上[単価] > 1000).then('高').when(売上[単価] > 300).then('中').otherwise('低'), \
             売上[半額] = (売上[単価] / 8).round(0), 売上[累計] = 売上[数量].cum_sum())",
        );
        recalc(&mut s);
        assert_eq!(t(&s, "D2"), "中");
        assert_eq!(t(&s, "D3"), "高");
        assert_eq!(t(&s, "D4"), "低");
        // half to even, as Python polars: 420 / 8 = 52.5 -> 52, 180 / 8 = 22.5 -> 22
        assert_eq!(v(&s, "E2"), n(52.0));
        assert_eq!(v(&s, "E4"), n(22.0));
        assert_eq!(v(&s, "E3"), n(1112.0));
        assert_eq!(t(&s, "K1"), "売上[区分], 売上[半額], 売上[累計]");
        assert_eq!(v(&s, "F2"), n(30.0));
        assert_eq!(v(&s, "F3"), n(32.0));
        assert_eq!(v(&s, "F4"), n(82.0));
    }

    #[test]
    fn rounding_half_away_from_zero_is_the_excel_way() {
        let mut s = quotation();
        put(&mut s, "F1", "=df(売上[a] = (売上[単価] / 8).round(0, mode=\"half_away_from_zero\"))");
        recalc(&mut s);
        assert_eq!(v(&s, "D2"), n(53.0));
        assert_eq!(v(&s, "D4"), n(23.0));
    }

    #[test]
    fn an_aggregate_is_broadcast_to_every_row() {
        let mut s = quotation();
        put(&mut s, "F1", "=df(売上[合計] = 売上[数量].sum(), 売上[割合] = 売上[数量] / 売上[合計])");
        recalc(&mut s);
        assert_eq!(v(&s, "D2"), n(82.0));
        assert_eq!(v(&s, "D4"), n(82.0));
        assert_eq!(v(&s, "E3"), n(2.0 / 82.0));
    }

    #[test]
    fn string_methods() {
        let mut s = quotation();
        put(&mut s, "K1", "=df(売上[頭] = 売上[品名].str.slice(0, 2), 売上[字数] = 売上[品名].str.len_chars(), 売上[大] = 売上[品名].str.to_uppercase())");
        recalc(&mut s);
        assert_eq!(t(&s, "D2"), "A4");
        assert_eq!(t(&s, "D3"), "トナ");
        assert_eq!(v(&s, "E3"), n(3.0));
        assert_eq!(t(&s, "F2"), "A4 コピー用紙");
        assert_eq!(t(&s, "K1"), "売上[頭], 売上[字数], 売上[大]");
    }

    /// Run on the 2 MiB stack of a test thread, as CI and a debug build do: a deep or
    /// long right side is refused before it can overflow the stack
    #[test]
    fn a_deep_or_long_formula_is_refused_on_a_small_stack() {
        let r = std::thread::Builder::new()
            .stack_size(2 << 20)
            .spawn(|| {
                let mut s = quotation();
                let deep = format!("{}売上[単価]{}", "(".repeat(500), ")".repeat(500));
                let long = format!("売上[単価]{}", " + 1".repeat(900));
                let ok = format!("{}売上[単価]{}", "(".repeat(30), ")".repeat(30));
                put(&mut s, "F1", &format!("=df(売上[a] = {deep})"));
                put(&mut s, "F2", &format!("=df(売上[b] = {long})"));
                put(&mut s, "F3", &format!("=df(売上[c] = {ok} * 2)"));
                recalc(&mut s);
                (t(&s, "F1"), t(&s, "F2"), t(&s, "F3"), v(&s, "F2"))
            })
            .unwrap()
            .join()
            .unwrap();
        assert!(r.0.contains("深すぎ"), "{}", r.0);
        assert!(r.1.contains("深すぎ"), "{}", r.1);
        assert_eq!(r.2, "売上[c]");
    }

    #[test]
    fn text_is_searched_and_replaced_by_pattern_or_literally() {
        let mut s = quotation();
        put(&mut s, "K1", "=df(売上[紙] = 売上[品名].str.contains('用紙'), 売上[英] = 売上[品名].str.contains('^[A-Z]'), 売上[置] = 売上[品名].str.replace('[0-9]', '#'), 売上[点] = 売上[品名].str.replace_all('.', '-', literal=True))");
        recalc(&mut s);
        assert_eq!(t(&s, "K1"), "売上[紙], 売上[英], 売上[置], 売上[点]");
        assert_eq!(v(&s, "D2"), Value::Bool(true));
        assert_eq!(v(&s, "D3"), Value::Bool(false));
        assert_eq!(v(&s, "E2"), Value::Bool(true));
        assert_eq!(v(&s, "E3"), Value::Bool(false));
        assert_eq!(t(&s, "F2"), "A# コピー用紙");
        assert_eq!(t(&s, "G3"), "トナー");
    }

    #[test]
    fn a_date_serial_is_read_as_a_date() {
        let mut s = quotation();
        // 46000 is 2025-12-09 in the 1900 system
        put(&mut s, "B2", "46000");
        put(&mut s, "B3", "46023");
        put(&mut s, "K1", "=df(売上[年] = 売上[単価].dt.year(), 売上[月] = 売上[単価].dt.month(), 売上[曜日] = 売上[単価].dt.weekday())");
        recalc(&mut s);
        assert_eq!(v(&s, "D2"), n(2025.0));
        assert_eq!(v(&s, "E2"), n(12.0));
        assert_eq!(v(&s, "F2"), n(2.0), "Tuesday is 2, Monday is 1");
        assert_eq!(v(&s, "D3"), n(2026.0));
        assert_eq!(v(&s, "E3"), n(1.0));
    }

    #[test]
    fn a_date_result_is_a_serial_number_with_a_date_format() {
        let mut s = quotation();
        put(&mut s, "B2", "46000");
        put(&mut s, "F1", "=df(売上[日] = 売上[単価].cast(pl.Float64))");
        recalc(&mut s);
        assert_eq!(v(&s, "D2"), n(46000.0));
        // A date made by the polars cast: days since 1970 turn back into serial numbers
        put(&mut s, "F2", "=df(売上[日付] = pl.lit(20000).cast(pl.Int32).cast(pl.Date))");
        recalc(&mut s);
        assert_eq!(v(&s, "E2"), n(20000.0 + 25569.0));
        assert_eq!(
            s.get(Pos::parse("E2").unwrap()).unwrap().fmt.number_format.as_deref(),
            Some("yyyy-mm-dd")
        );
    }

    /// A text is a date when it would be one typed into a cell; an amount or a time is not
    #[test]
    fn only_a_text_that_is_a_date_becomes_a_date() {
        for (text, want) in [("2026/1/5", Some(46027.0)), ("令和8年1月5日", Some(46027.0)), ("¥500", None), ("42", None), ("12.5%", None), ("12:30", None), ("1E3", None), ("甲", None)] {
            let mut s = quotation();
            put(&mut s, "F1", &format!("=df(売上[日付] = pl.lit(\"{text}\").cast(pl.Date))"));
            recalc(&mut s);
            let got = v(&s, "D2");
            match want {
                Some(x) => assert_eq!(got, n(x), "{text}"),
                None => assert!(!matches!(got, Value::Number(_)), "{text}: {got:?}"),
            }
        }
    }

    #[test]
    fn replace_strict_reads_another_table_of_the_sheet() {
        let mut s = quotation();
        put(&mut s, "H1", "品名");
        put(&mut s, "I1", "科目");
        put(&mut s, "H2", "トナー");
        put(&mut s, "I2", "消耗品費");
        put(&mut s, "H3", "ファイル");
        put(&mut s, "I3", "事務用品費");
        put(&mut s, "H4", "A4 コピー用紙");
        put(&mut s, "I4", "用紙代");
        s.tables.push(TableDef { name: "科目表".into(), a: Pos::parse("H1").unwrap(), b: Pos::parse("I4").unwrap(), header: true, ..Default::default() });
        put(&mut s, "F1", "=df(売上[科目] = 売上[品名].replace_strict(科目表[品名], 科目表[科目]))");
        recalc(&mut s);
        assert_eq!(t(&s, "D2"), "用紙代");
        assert_eq!(t(&s, "D3"), "消耗品費");
        assert_eq!(t(&s, "D4"), "事務用品費");
        // A key that is not in the other table is an error of polars, shown on the cell
        put(&mut s, "A5", "封筒");
        s.tables[0].b = Pos::parse("D5").unwrap();
        recalc(&mut s);
        let e = v(&s, "F1");
        assert!(matches!(&e, Value::Error(m) if m.starts_with("売上[科目] の計算でエラーになりました: ")), "{e:?}");
        // with a default it works
        put(&mut s, "F1", "=df(売上[科目] = 売上[品名].replace_strict(科目表[品名], 科目表[科目], default='その他'))");
        recalc(&mut s);
        assert_eq!(t(&s, "D5"), "その他");
    }

    #[test]
    fn is_in_with_a_list_and_with_a_column() {
        let mut s = quotation();
        put(&mut s, "F1", "=df(売上[安い] = 売上[単価].is_in([180, 420]))");
        recalc(&mut s);
        assert_eq!(v(&s, "D2"), Value::Bool(true));
        assert_eq!(v(&s, "D3"), Value::Bool(false));
        assert_eq!(v(&s, "D4"), Value::Bool(true));
        put(&mut s, "H1", "単価");
        put(&mut s, "H2", "8900");
        s.tables.push(TableDef { name: "高値".into(), a: Pos::parse("H1").unwrap(), b: Pos::parse("H2").unwrap(), header: true, ..Default::default() });
        put(&mut s, "F2", "=df(売上[高い] = 売上[単価].is_in(高値[単価]))");
        recalc(&mut s);
        assert_eq!(v(&s, "E2"), Value::Bool(false));
        assert_eq!(v(&s, "E3"), Value::Bool(true));
    }

    #[test]
    fn dividing_by_zero_is_div_0() {
        let mut s = quotation();
        put(&mut s, "C3", "0");
        put(&mut s, "F1", "=df(売上[割] = 売上[単価] / 売上[数量])");
        recalc(&mut s);
        assert_eq!(v(&s, "D2"), n(14.0));
        assert_eq!(v(&s, "D3"), Value::Error("#DIV/0!".into()));
    }

    #[test]
    fn an_error_of_polars_is_shown_on_the_df_cell() {
        let mut s = quotation();
        // A text with a number
        put(&mut s, "F1", "=df(売上[x] = 売上[品名] * 売上[単価])");
        recalc(&mut s);
        let e = v(&s, "F1");
        assert!(matches!(&e, Value::Error(m) if m.starts_with("売上[x] の計算でエラーになりました: ")), "{e:?}");
        assert_eq!(v(&s, "D1"), Value::Empty, "nothing is written");
    }

    #[test]
    fn what_polars_cannot_do_here_is_refused() {
        let mut s = quotation();
        put(&mut s, "F1", "=df(売上[x] = 売上[単価].rolling_mean(2))");
        recalc(&mut s);
        assert_eq!(v(&s, "F1"), Value::Error("df で使えない操作です(.rolling_mean)".into()));
    }

    #[test]
    fn a_df_with_other_text_after_it_is_an_ordinary_formula() {
        let mut s = quotation();
        put(&mut s, "F1", "=df(税率 = 1) + 1");
        recalc(&mut s);
        assert!(matches!(v(&s, "F1"), Value::Error(_)));
    }

    #[test]
    fn a_polars_type_is_not_shifted_as_a_cell() {
        // Inserting a row above row 1 must not turn `pl.Int64` into `pl.Int65`
        let f = "=df(売上[x] = 売上[単価].cast(pl.Int64) + B2 + 'B2')";
        assert_eq!(crate::shift_refs(f, 0, 1, true), "=df(売上[x] = 売上[単価].cast(pl.Int64) + B3 + 'B2')");
        // An ordinary formula is shifted as before
        assert_eq!(crate::shift_refs("=A1+B2", 0, 1, true), "=A2+B3");
    }
}

#[cfg(test)]
mod time_zone_tests {
    use super::super::funcs::today_serial;

    // NOW() in Tokyo and in Los Angeles at the same moment differ by the two
    // offsets (16 or 17 hours, depending on daylight saving time in LA)
    #[test]
    fn now_follows_the_calculation_zone() {
        if std::env::var_os("JO_TZ_OFF_HOURS").is_some() {
            return; // the override would hide the zone
        }
        let now = || {
            let (d, f) = today_serial(25569);
            d + f
        };
        let tokyo = {
            let _z = crate::tz::CalcZone::set("Asia/Tokyo");
            now()
        };
        let la = {
            let _z = crate::tz::CalcZone::set("America/Los_Angeles");
            now()
        };
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        let want = (crate::tz::offset_secs("Asia/Tokyo", secs)
            - crate::tz::offset_secs("America/Los_Angeles", secs)) as f64
            / 86400.0;
        assert!(((tokyo - la) - want).abs() < 2.0 / 86400.0, "Tokyo {tokyo} / LA {la}");
    }
}

/// Formulas nested 100,000 deep must fail with an ordinary error. They run on a
/// thread with an ordinary 8 MiB stack, so an overflow shows as a failed test
/// process.
#[cfg(test)]
mod deep_nesting {
    use super::*;
    use crate::Cell;
    use crate::calc::funcs::AP;

    const N: usize = 100_000;

    fn on_8mb<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
        std::thread::Builder::new().stack_size(8 << 20).spawn(f).unwrap().join().unwrap()
    }

    fn parens(n: usize) -> String {
        format!("{}1{}", "(".repeat(n), ")".repeat(n))
    }
    fn calls(n: usize, name: &str) -> String {
        format!("{}1{}", format!("{name}(").repeat(n), ")".repeat(n))
    }
    fn unary(n: usize, sign: &str) -> String {
        format!("{}1", sign.repeat(n))
    }
    fn power(n: usize) -> String {
        format!("{}1", "2^".repeat(n))
    }

    /// The formula goes through the whole recalculation and the sheet is dropped.
    fn recalc_text(f: String) -> String {
        on_8mb(move || {
            let mut sh = Sheet::new("Sheet1");
            sh.set(Pos::parse("A1").unwrap(), Cell::input(&format!("={f}")));
            recalc(&mut sh);
            let shown = sh.value(Pos::parse("A1").unwrap()).display();
            drop(sh);
            shown
        })
    }

    /// The limit counts the nesting inside one formula. A long chain of cells
    /// that depend on each other is not nesting: 2,000 cells in a chain, each
    /// with some parentheses of its own, still calculate.
    #[test]
    fn a_long_chain_of_cells_is_not_a_deep_formula() {
        let shown = on_8mb(|| {
            let mut sh = Sheet::new("Sheet1");
            let n = 2_000u32;
            for r in 0..n {
                let f = format!("=((A{}+1))", r + 2);
                sh.set(Pos::new(r, 0), Cell::input(&f));
            }
            sh.set(Pos::new(n, 0), Cell::input("0"));
            recalc(&mut sh);
            sh.value(Pos::new(0, 0)).display()
        });
        assert_eq!(shown, "2000");
    }

    /// The scalar parser alone: the error text it gives.
    fn scalar_err(f: String) -> Result<(), String> {
        on_8mb(move || {
            let sh = Sheet::new("Sheet1");
            let toks = lex(&f)?;
            let resolved = std::collections::HashMap::new();
            let mut p = P {
                t: &toks, i: 0, sheet: &sh, resolved: &resolved, at: Pos::new(0, 0),
                others: &[], sheet_at: 0, skip_hidden: Default::default(), skip_nested: Default::default(),
                lets: Vec::new(), names: None, book_path: "", date1904: false,
            };
            p.expr().map(|_| ())
        })
    }

    /// The array parser alone.
    fn array_err(f: String) -> Result<(), String> {
        on_8mb(move || {
            let sh = Sheet::new("Sheet1");
            let toks = lex(&f)?;
            let resolved = std::collections::HashMap::new();
            let mut p = P {
                t: &toks, i: 0, sheet: &sh, resolved: &resolved, at: Pos::new(0, 0),
                others: &[], sheet_at: 0, skip_hidden: Default::default(), skip_nested: Default::default(),
                lets: Vec::new(), names: None, book_path: "", date1904: false,
            };
            AP { p: &mut p }.expr().map(|_| ())
        })
    }

    fn too_deep(r: Result<(), String>) {
        let e = r.expect_err("nested too deep must be an error");
        assert!(e.contains("深すぎ"), "{e}");
    }

    #[test]
    fn parentheses_scalar() {
        too_deep(scalar_err(parens(N)));
    }
    #[test]
    fn parentheses_array() {
        too_deep(array_err(parens(N)));
    }
    #[test]
    fn nested_calls_scalar() {
        too_deep(scalar_err(calls(N, "SUM")));
    }
    #[test]
    fn nested_spilling_calls() {
        too_deep(array_err(calls(N, "SORT")));
    }
    #[test]
    fn nested_calls_with_parentheses_in_arguments() {
        too_deep(scalar_err(format!("SUM({})", parens(N))));
    }
    #[test]
    fn minus_chain() {
        too_deep(scalar_err(unary(N, "-")));
        too_deep(array_err(unary(N, "-")));
    }
    #[test]
    fn plus_chain() {
        too_deep(scalar_err(unary(N, "+")));
        too_deep(array_err(unary(N, "+")));
    }
    #[test]
    fn power_chain() {
        // `^` binds to the left, so a long chain is a loop and not a nesting (2^3^2 is 64)
        assert!(scalar_err(power(N)).is_ok());
        assert!(array_err(power(N)).is_ok());
        assert_eq!(recalc_text(power(N)), "#NUM!", "an overflow is #NUM!");
    }
    #[test]
    fn nested_let() {
        too_deep(scalar_err(format!("{}1{}", "LET(a,".repeat(N), ")".repeat(N))));
    }
    #[test]
    fn nested_braces_are_not_recursive() {
        // `{` inside an array constant is refused at once; there is no nesting
        assert!(scalar_err("{".repeat(N)).is_err());
        assert!(array_err("{".repeat(N)).is_err());
    }

    #[test]
    fn whole_recalculation_gives_an_error_value() {
        for f in [
            parens(N), calls(N, "SUM"), calls(N, "SORT"), unary(N, "-"), unary(N, "+"),
            format!("{}1{}", "LET(a,".repeat(N), ")".repeat(N)),
            // the file form of a formula passes through `xlfn::add`
            format!("{}1{}", "LET(a,".repeat(N), ")".repeat(N)),
        ] {
            assert_eq!(recalc_text(f), "#ERROR!");
        }
    }

    #[test]
    fn xlfn_add_and_strip_survive_deep_let() {
        on_8mb(|| {
            let f = format!("{}1{}", "LET(a,".repeat(N), ")".repeat(N));
            let _ = crate::xlfn::add(&f);
            let _ = crate::xlfn::strip(&f);
        });
    }

    #[test]
    fn nesting_below_the_limit_still_works() {
        assert_eq!(recalc_text(parens(200)), "1");
        assert_eq!(recalc_text(calls(200, "SUM")), "1");
        assert_eq!(recalc_text(unary(200, "-")), "1");
        assert_eq!(recalc_text(unary(201, "-")), "-1");
        assert_eq!(recalc_text(power(3)), "16");
        assert_eq!(recalc_text(format!("SUM({})", parens(200))), "1");
    }

    #[test]
    fn the_limit_is_256() {
        assert_eq!(MAX_FORMULA_DEPTH, 256);
    }
}

/// Chains of cells, names and definitions that depend on each other, as long
/// as a received file can make them. Every case runs on an 8 MiB stack, so an
/// overflow ends the test process instead of being assumed away.
#[cfg(test)]
mod long_chains {
    use super::*;
    use crate::Cell;
    #[cfg(feature = "polars")]
    use crate::TableDef;

    const BIG: u32 = 200_000;
    const N: u32 = 100_000;
    #[cfg(feature = "polars")]
    const COLS: u32 = 2_000;

    fn on_8mb<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
        std::thread::Builder::new().stack_size(8 << 20).spawn(f).unwrap().join().unwrap()
    }
    fn shown(s: &Sheet, row: u32) -> String {
        s.value(Pos::new(row, 0)).display()
    }

    /// Each cell reads the cell below it; the last cell is 0.
    fn forward(n: u32) -> Sheet {
        let mut sh = Sheet::new("Sheet1");
        for r in 0..n - 1 {
            sh.set(Pos::new(r, 0), Cell::input(&format!("=A{}+1", r + 2)));
        }
        sh.set(Pos::new(n - 1, 0), Cell::input("0"));
        sh
    }
    /// Each cell reads the cell above it; the first cell is 0.
    fn backward(n: u32) -> Sheet {
        let mut sh = Sheet::new("Sheet1");
        sh.set(Pos::new(0, 0), Cell::input("0"));
        for r in 1..n {
            sh.set(Pos::new(r, 0), Cell::input(&format!("=A{}+1", r)));
        }
        sh
    }
    /// The last cell reads the first one.
    fn ring(n: u32) -> Sheet {
        let mut sh = forward(n);
        sh.set(Pos::new(n - 1, 0), Cell::input("=A1+1"));
        sh
    }

    #[test]
    fn a_chain_of_200000_cells_reading_the_next_row() {
        let (first, last) = on_8mb(|| {
            let mut sh = forward(BIG);
            recalc(&mut sh);
            
            (shown(&sh, 0), shown(&sh, BIG - 1))
        });
        assert_eq!(first, (BIG - 1).to_string());
        assert_eq!(last, "0");
    }

    #[test]
    fn a_chain_of_200000_cells_reading_the_previous_row() {
        let (first, last) = on_8mb(|| {
            let mut sh = backward(BIG);
            recalc(&mut sh);
            
            (shown(&sh, 0), shown(&sh, BIG - 1))
        });
        assert_eq!(first, "0");
        assert_eq!(last, (BIG - 1).to_string());
    }

    #[test]
    fn a_ring_of_200000_cells_is_circular() {
        let (first, last) = on_8mb(|| {
            let mut sh = ring(BIG);
            recalc(&mut sh);
            
            (shown(&sh, 0), shown(&sh, BIG - 1))
        });
        assert_eq!(first, "#CIRC!");
        assert_eq!(last, "#CIRC!");
    }

    #[test]
    fn a_ring_of_200000_cells_with_iterative_calculation_ends() {
        let (first, last) = on_8mb(|| {
            let mut b = crate::Book::new();
            b.sheets[0] = ring(BIG);
            b.calc_iter = Some((2, 1e-9));
            recalc_book(&mut b, 0);
            
            (shown(&b.sheets[0], 0), shown(&b.sheets[0], BIG - 1))
        });
        assert!(!first.starts_with('#'), "{first}");
        assert!(!last.starts_with('#'), "{last}");
    }

    /// The same chain of two sheets: each sheet reads its own next row, and the
    /// bottom of the first sheet reads the top of the second.
    #[test]
    fn a_chain_across_two_sheets() {
        let (a, b) = on_8mb(|| {
            let mut book = crate::Book::new();
            let mut one = forward(N);
            one.set(Pos::new(N - 1, 0), Cell::input("=Second!A1+1"));
            let mut two = forward(N);
            two.name = "Second".into();
            book.sheets[0] = one;
            book.sheets.push(two);
            recalc_all(&mut book);
            
            (shown(&book.sheets[0], 0), shown(&book.sheets[1], 0))
        });
        assert_eq!(b, (N - 1).to_string());
        assert_eq!(a, (2 * N - 1).to_string());
    }

    /// Names are expanded to their ranges in one pass and a name is not
    /// expanded again inside another name, so a chain of names cannot recurse.
    #[test]
    fn names_that_refer_to_each_other_do_not_recurse() {
        let shown = on_8mb(|| {
            let mut sh = Sheet::new("Sheet1");
            for i in 0..2_000 {
                sh.names.push(crate::DefinedName::new(format!("n{i}"), format!("n{}", i + 1)));
            }
            sh.set(Pos::parse("A1").unwrap(), Cell::input("=n0"));
            recalc(&mut sh);
            sh.value(Pos::parse("A1").unwrap()).display()
        });
        assert!(!shown.is_empty());
    }

    /// Array formulas that each read the previous one are evaluated in a loop
    /// over the sheet, not by recursion.
    #[test]
    fn array_formulas_reading_the_previous_one() {
        let last = on_8mb(|| {
            let mut sh = Sheet::new("Sheet1");
            sh.set(Pos::new(0, 0), Cell::input("0"));
            for r in 1..N {
                sh.set(Pos::new(r, 0), Cell::input(&format!("=TRANSPOSE(A{})+1", r)));
            }
            recalc(&mut sh);
            
            shown(&sh, N - 1)
        });
        assert!(!last.is_empty());
    }

    #[cfg(feature = "polars")]
    fn sales_with_a_row() -> Sheet {
        let mut s = Sheet::new("Sheet1");
        s.set(Pos::parse("A1").unwrap(), Cell::input("単価"));
        s.set(Pos::parse("A2").unwrap(), Cell::input("1"));
        s.tables.push(TableDef {
            name: "売上".into(),
            a: Pos::parse("A1").unwrap(),
            b: Pos::parse("A2").unwrap(),
            header: true,
            ..Default::default()
        });
        s
    }

    #[cfg(feature = "polars")]
    fn df_names_chain(n: u32) -> Value {
        on_8mb(move || {
            let mut s = sales_with_a_row();
            let mut defs = vec!["値0 = 1".to_string()];
            for i in 1..n {
                defs.push(format!("値{i} = 値{} + 1", i - 1));
            }
            s.set(Pos::parse("F1").unwrap(), Cell::input(&format!("=df({})", defs.join(", "))));
            recalc(&mut s);
            
            s.value(Pos::parse("F1").unwrap())
        })
    }

    /// Names in one `=df(...)`, each using the previous one. The calculation
    /// of the names grows with the square of their number, so the regular test
    /// uses 20,000 and the 100,000 case is kept below as an ignored test.
    #[cfg(feature = "polars")]
    #[test]
    fn df_names_that_each_use_the_previous_one() {
        let shown = df_names_chain(20_000);
        assert!(!matches!(shown, Value::Error(_)), "{:?}", shown.display());
    }

    #[cfg(feature = "polars")]
    #[test]
    #[ignore]
    fn df_100000_names_that_each_use_the_previous_one() {
        let shown = df_names_chain(N);
        assert!(!matches!(shown, Value::Error(_)), "{:?}", shown.display());
    }

    /// Column definitions that each use the previous column, written in
    /// reverse order so the walk has to go to the end first. Only 2,000 of
    /// them: every new column makes the table wider and the work grows with
    /// the square of the width (100,000 columns take longer than ten minutes),
    /// so the depth of the walk itself is tested with the names above.
    #[cfg(feature = "polars")]
    #[test]
    fn df_columns_that_each_use_the_previous_one() {
        let shown = on_8mb(|| {
            let mut s = sales_with_a_row();
            let mut defs = Vec::new();
            for i in (1..COLS).rev() {
                let prev = if i == 1 { "単価".to_string() } else { format!("c{}", i - 1) };
                defs.push(format!("売上[c{i}] = 売上[{prev}] + 1"));
            }
            // below the table, so that the new columns on its right are free
            s.set(Pos::parse("A10").unwrap(), Cell::input(&format!("=df({})", defs.join(", "))));
            recalc(&mut s);
            
            (s.value(Pos::parse("A10").unwrap()), s.value(Pos::new(1, COLS - 1)))
        });
        assert!(!matches!(shown.0, Value::Error(_)), "{:?}", shown.0.display());
        assert_eq!(shown.1, Value::Number(COLS as f64));
    }

    /// Speed of the ordinary running-total shape: 100,000 formula cells that
    /// each read the cell above. Run with `--release -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn timing_of_100000_running_totals() {
        let mut best = u128::MAX;
        for _ in 0..5 {
            let mut sh = backward(N);
            let t = std::time::Instant::now();
            recalc(&mut sh);
            best = best.min(t.elapsed().as_millis());
            assert_eq!(shown(&sh, N - 1), (N - 1).to_string());
        }
        println!("recalc of 100000 running totals: best of 5 = {best} ms");
    }
}

mod across_sheets {
    use crate::calc::{reads_itself, recalc_all, recalc_book};
    use crate::{Book, Cell, Pos, Sheet};

    fn book(sheets: &[(&str, &[(&str, &str)])]) -> Book {
        let mut b = Book::new();
        b.sheets.clear();
        for (name, cells) in sheets {
            let mut s = Sheet::new(name);
            for (at, v) in *cells {
                s.set(Pos::parse(at).unwrap(), Cell::input(v));
            }
            b.sheets.push(s);
        }
        b
    }
    fn at(b: &Book, sheet: usize, a1: &str) -> String {
        b.sheets[sheet].value(Pos::parse(a1).unwrap()).display()
    }
    fn put(b: &mut Book, sheet: usize, a1: &str, v: &str) {
        b.sheets[sheet].set(Pos::parse(a1).unwrap(), Cell::input(v));
        recalc_book(b, sheet);
    }

    #[test]
    fn a_change_reaches_the_sheets_that_read_it() {
        let mut b = book(&[
            ("total", &[("A1", "='mid dle'!A1+1")]),
            ("mid dle", &[("A1", "=SUM(data!A1:A2)*2")]),
            ("data", &[("A1", "1"), ("A2", "2")]),
            ("apart", &[("A1", "5")]),
        ]);
        recalc_all(&mut b);
        assert_eq!(at(&b, 0, "A1"), "7");
        put(&mut b, 2, "A1", "10");
        assert_eq!([at(&b, 1, "A1"), at(&b, 0, "A1")], ["24", "25"]);
    }

    #[test]
    fn a_chain_of_later_sheets_is_calculated_to_its_end() {
        let mut b = book(&[
            ("a", &[("A1", "=b!A1+1")]),
            ("b", &[("A1", "=c!A1+1")]),
            ("c", &[("A1", "=d!A1+1")]),
            ("d", &[("A1", "=e!A1+1")]),
            ("e", &[("A1", "=1+1")]),
        ]);
        recalc_all(&mut b);
        assert_eq!(at(&b, 0, "A1"), "6");
    }

    #[test]
    fn two_sheets_that_read_each_other_settle() {
        let mut b = book(&[
            ("in", &[("A1", "3"), ("B1", "=out!B1+1")]),
            ("out", &[("A1", "=in!A1*2"), ("B1", "=A1+1"), ("C1", "=in!B1*10")]),
        ]);
        recalc_all(&mut b);
        put(&mut b, 0, "A1", "5");
        assert_eq!([at(&b, 1, "A1"), at(&b, 0, "B1"), at(&b, 1, "C1")], ["10", "12", "120"]);
        assert!(reads_itself(&b, 0));
    }

    #[test]
    fn a_run_of_sheets_a_table_and_indirect_are_followed() {
        let mut b = book(&[
            ("s1", &[("A1", "1")]),
            ("s2", &[("A1", "2")]),
            ("s3", &[("A1", "3")]),
            ("sum", &[("A1", "=SUM(s1:s3!A1)"), ("A2", "=INDIRECT(\"s2!A1\")*1"), ("A3", "=\"s1!A1\"")]),
        ]);
        recalc_all(&mut b);
        put(&mut b, 1, "A1", "20");
        assert_eq!([at(&b, 3, "A1"), at(&b, 3, "A2")], ["24", "20"]);
        assert!(!reads_itself(&b, 1));
    }

    #[test]
    fn a_removed_sheet_leaves_ref_errors() {
        let mut b = book(&[("a", &[("A1", "1")]), ("b", &[("A1", "=a!A1+1"), ("A2", "=SUM(a!A1:A3,2)"), ("A3", "=IFERROR(a!A1,\"none\")"), ("A4", "=ISNA(#N/A)"), ("A5", "=SUM(#REF!$A$1:B2)"), ("A6", "=c!#REF!+1"), ("A7", "=IFERROR('c'!#REF!,\"none\")")]), ("c", &[("A1", "=b!A1")])]);
        recalc_all(&mut b);
        b.remove_sheet(0);
        recalc_all(&mut b);
        assert_eq!([at(&b, 0, "A1"), at(&b, 0, "A2"), at(&b, 0, "A3"), at(&b, 1, "A1"), at(&b, 0, "A4"), at(&b, 0, "A5"), at(&b, 0, "A6"), at(&b, 0, "A7")], ["#REF!", "#REF!", "none", "#REF!", "TRUE", "#REF!", "#REF!", "none"]);
    }

    /// A circular reference over two sheets ends (it must not run for ever)
    #[test]
    fn a_circle_over_two_sheets_ends() {
        let mut b = book(&[("a", &[("A1", "=b!A1+1")]), ("b", &[("A1", "=a!A1+1")])]);
        recalc_all(&mut b);
        put(&mut b, 0, "B1", "1");
    }
}

#[cfg(test)]
mod value_rules {
    use super::super::run::*;
    use crate::{Book, Cell, DefinedName, Pos, Sheet};

    fn put(b: &mut Book, si: usize, a1: &str, t: &str) {
        b.sheets[si].set(Pos::parse(a1).unwrap(), Cell::input(t));
    }
    fn get(b: &Book, si: usize, a1: &str) -> String {
        b.sheets[si].value(Pos::parse(a1).unwrap()).display()
    }
    /// Data in S1!C1:C6 (head, 10, TRUE, abc, 30, empty), the formulas in S1!E1…
    fn run(fs: &[&str]) -> Book {
        let mut b = Book::new();
        b.sheets[0].name = "S1".into();
        b.sheets.push(Sheet::new("T"));
        for (i, v) in ["head", "10", "=TRUE", "abc", "30"].iter().enumerate() {
            put(&mut b, 0, &format!("C{}", i + 1), v);
        }
        b.sheets[1].names.push(DefinedName::new("kin", "S1!$C$2:$C$5"));
        for (i, f) in fs.iter().enumerate() {
            put(&mut b, 0, &format!("E{}", i + 1), f);
        }
        recalc_book(&mut b, 0);
        b
    }
    fn check(cases: &[(&str, &str)]) {
        let b = run(&cases.iter().map(|c| c.0).collect::<Vec<_>>());
        for (i, (f, want)) in cases.iter().enumerate() {
            assert_eq!(get(&b, 0, &format!("E{}", i + 1)), *want, "{f}");
        }
    }

    /// ECMA-376 18.17.7.306: in a range only numbers count; text and logical values are left out
    #[test]
    fn ranges_count_numbers_only() {
        check(&[
            ("=SUM(C1:C6)", "40"), ("=AVERAGE(C1:C6)", "20"), ("=MIN(C1:C6)", "10"), ("=MAX(C1:C6)", "30"),
            ("=PRODUCT(C1:C6)", "300"), ("=MEDIAN(C1:C6)", "20"), ("=SUMSQ(C1:C6)", "1000"),
            ("=STDEV(C1:C6)", "14.142135623731"), ("=VAR(C1:C6)", "200"), ("=SUMPRODUCT(C1:C6,C1:C6)", "1000"),
            ("=SUMIF(C1:C6,\">5\")", "40"), ("=SUM(C3)", "0"), ("=SUM(1,TRUE,\"3\")", "5"),
            ("=SUM(\"abc\")", "#VALUE!"), ("=AVERAGE(1,\"x\")", "#VALUE!"), ("=COUNT(C1:C6)", "2"),
        ]);
    }

    /// Text where a number is wanted is read as typed, never counted as 0; an empty cell is 0 and
    /// keeps its place among the arguments
    #[test]
    fn text_and_empty_cells_as_number_arguments() {
        check(&[
            ("=YEAR(\"2026/1/5\")", "2026"), ("=MONTH(\"2026-3-5\")", "3"), ("=DAY(\"2026/1/5 13:30\")", "5"),
            ("=HOUR(\"13:30\")", "13"), ("=MINUTE(\"13:30\")", "30"), ("=SECOND(\"13:30:15\")", "15"),
            ("=YEAR(\"abc\")", "#VALUE!"), ("=YEAR(C4)", "#VALUE!"), ("=DAYS(\"2026/1/5\",\"2026/1/1\")", "4"),
            ("=EDATE(\"2026/1/31\",1)-DATE(2026,2,28)", "0"), ("=DATEDIF(\"2026/1/1\",\"2026/3/1\",\"d\")", "59"),
            ("=WEEKDAY(\"2026/12/22\")", "3"), ("=TIMEVALUE(\"1:30 PM\")*24", "13.5"),
            ("=ROUND(C4,0)", "#VALUE!"), ("=ABS(C4)", "#VALUE!"), ("=ABS(\"-5\")", "5"), ("=ROUND(\"1,234.56\",1)", "1234.6"),
            ("=LEFT(\"abc\",C4)", "#VALUE!"), ("=LEFT(\"abc\",\"2\")", "ab"), ("=\"nan\"+1", "#VALUE!"),
            ("=MOD(C6,3)", "0"), ("=POWER(C6,2)", "0"), ("=ROUNDUP(C6,1)", "0"), ("=ROUNDDOWN(C6,-3)", "0"),
            ("=ROUND(1/0,2)", "#DIV/0!"),
        ]);
    }

    /// A product is taken for the number its 15 digits say, and a half is rounded away from zero
    #[test]
    fn rounding_functions_work_on_fifteen_digits() {
        check(&[
            ("=ROUND(1.005,2)", "1.01"), ("=ROUND(-1.005,2)", "-1.01"), ("=ROUNDDOWN(4.35,2)", "4.35"), ("=TRUNC(8.2,2)", "8.2"),
            ("=ROUNDDOWN(8.2*100,0)", "820"), ("=INT(4.35*100)", "435"), ("=ROUNDUP(1.1*1.1,2)", "1.21"), ("=INT(-2.5)", "-3"),
            ("=FLOOR(4.35,0.05)", "4.35"), ("=CEILING(4.35,0.05)", "4.35"), ("=MROUND(2.675,0.05)", "2.7"),
            ("=FIXED(2.675,2)", "2.68"), ("=TEXT(0.5,\"#,##0\")", "1"), ("=TEXT(2.5,\"0\")", "3"), ("=TEXT(-2.5,\"0\")", "-3"),
            ("=TEXT(0.125,\"0.00\")", "0.13"), ("=TEXT(0.285,\"0%\")", "29%"), ("=TEXT(9.99,\"0.0E+00\")", "1.0E+01"),
        ]);
    }

    #[test]
    fn logical_functions_do_not_take_text_for_false() {
        check(&[
            ("=IF(C4,1,2)", "#VALUE!"), ("=IF(\"true\",1,2)", "1"), ("=IF(C6,1,2)", "2"), ("=IF(C2,1,2)", "1"),
            ("=AND(\"x\",TRUE)", "#VALUE!"), ("=AND(C2:C6)", "TRUE"), ("=AND(C4)", "#VALUE!"), ("=OR(C4,FALSE)", "FALSE"),
            ("=OR(C6)", "#VALUE!"), ("=NOT(C6)", "TRUE"), ("=NOT(C4)", "#VALUE!"), ("=XOR(TRUE,TRUE,C2)", "TRUE"),
        ]);
    }

    #[test]
    fn percent_power_and_comparison() {
        check(&[
            ("=10%", "0.1"), ("=C2*10%", "1"), ("=50%*2", "1"), ("=2^50%", "1.4142135623731"), ("=-50%", "-0.5"),
            ("=2^3^2", "64"), ("=-2^2", "4"), ("=2^-1", "0.5"),
            ("=\"a\"=\"A\"", "TRUE"), ("=\"a\"<\"B\"", "TRUE"), ("=\"12\"=12", "FALSE"),
            ("=1<\"a\"", "TRUE"), ("=\"a\"<TRUE", "TRUE"), ("=TRUE>5", "TRUE"), ("=C1<>\"HEAD\"", "FALSE"),
        ]);
    }

    #[test]
    fn text_and_dates() {
        check(&[
            ("=DATE(26,1,1)", "9498"), ("=DATE(2026,1,5)", "46027"), ("=VALUE(\"2026/1/5\")", "46027"),
            ("=DATEVALUE(\"2026-01-05\")", "46027"), ("=\"2026/1/5\"+1", "46028"), ("=TRIM(\"  a   b  \")", "a b"),
            ("=\"a\"\"b\"", "a\"b"), ("=LEN(\"a\"\"b\")", "3"),
        ]);
    }

    #[test]
    fn references_and_names() {
        check(&[
            ("=SUM(C1:C6 C2:C3)", "10"), ("=SUM(C1:C2 C4:C5)", "#NULL!"), ("=OFFSET(S1!C1,1,0)", "10"),
            ("=SUM(S1!C1:C6 S1!C2:C5)", "40"),
        ]);
        let mut b = run(&["=1"]);
        // A name defined on another sheet, and a quote in a sheet name
        put(&mut b, 1, "A1", "=SUM(kin)");
        put(&mut b, 1, "A2", "=OFFSET(S1!C1,1,0)");
        b.sheets.push(Sheet::new("a'b"));
        put(&mut b, 2, "A1", "7");
        put(&mut b, 1, "A3", "='a''b'!A1+1");
        recalc_all(&mut b);
        assert_eq!(get(&b, 1, "A1"), "40", "a name of the workbook defined on another sheet");
        assert_eq!(get(&b, 1, "A2"), "10", "OFFSET from another sheet");
        assert_eq!(get(&b, 1, "A3"), "8");
        // T reads S1 through the name only: a change of S1 reaches it
        put(&mut b, 0, "C2", "100");
        recalc_book(&mut b, 0);
        assert_eq!(get(&b, 1, "A1"), "130");
    }
}

#[cfg(test)]
mod cycle_two_sheets_tests {
    use crate::*;
    use crate::calc::recalc_all;

    fn set(b: &mut Book, sh: usize, a1: &str, f: &str) {
        b.sheets[sh].set(Pos::parse(a1).unwrap(), Cell::input(f));
    }
    fn show(b: &Book, sh: usize, a1: &str) -> String {
        b.sheets[sh].value(Pos::parse(a1).unwrap()).display()
    }

    /// A circular reference over two sheets shows what the same one on one sheet shows: an
    /// error without iterative calculation, and the same numbers with it (it used to drift
    /// after 20 turns of the sheets).
    #[test]
    fn a_cycle_over_two_sheets_shows_what_one_sheet_shows() {
        // On one sheet
        let mut one = Book::new();
        set(&mut one, 0, "A1", "=B1+1");
        set(&mut one, 0, "B1", "=A1");
        recalc_all(&mut one);
        // Over two sheets
        let mut two = Book::new();
        two.sheets.push(Sheet::new("Sheet2"));
        set(&mut two, 0, "A1", "=Sheet2!A1+1");
        set(&mut two, 1, "A1", "=Sheet1!A1");
        recalc_all(&mut two);
        let (o, t) = (show(&one, 0, "A1"), show(&two, 0, "A1"));
        assert!(o.contains("CIRC"), "one sheet: {o}");
        assert!(t.contains("CIRC") || show(&two, 1, "A1").contains("CIRC"), "two sheets: {t} / {}", show(&two, 1, "A1"));
        // With iterative calculation
        one.calc_iter = Some((100, 1e-3));
        two.calc_iter = Some((100, 1e-3));
        recalc_all(&mut one);
        recalc_all(&mut two);
        let (o, t) = (show(&one, 0, "A1"), show(&two, 0, "A1"));
        assert_eq!(o, t, "the same cycle shows {o} on one sheet and {t} over two");
    }
}

/// Defined names that are not a plain area (ECMA-376 18.2.5): constants and formulas
#[cfg(test)]
mod name_formula_tests {
    use super::*;
    use crate::{Book, Cell, DefinedName};

    fn raw(name: &str, body: &str) -> String {
        let esc = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;");
        format!("<definedName name=\"{}\">{}</definedName>", esc(name), esc(body))
    }

    fn book(names: &[(&str, &str)]) -> Book {
        let mut a = Sheet::new("表");
        for (p, v) in [("A1", "1"), ("B1", "2"), ("A2", "3"), ("B2", "4")] {
            a.set(Pos::parse(p).unwrap(), Cell::input(v));
        }
        let mut b = Book { sheets: vec![a, Sheet::new("別")], ..Default::default() };
        b.names_raw = names.iter().map(|(n, t)| raw(n, t)).collect();
        b
    }

    fn put(b: &mut Book, si: usize, at: &str, f: &str) {
        b.sheets[si].set(Pos::parse(at).unwrap(), Cell::input(f));
    }

    fn shown(b: &Book, si: usize, at: &str) -> String {
        b.sheets[si].value(Pos::parse(at).unwrap()).display()
    }

    fn one(names: &[(&str, &str)], f: &str) -> String {
        let mut b = book(names);
        put(&mut b, 0, "E5", f);
        recalc_all(&mut b);
        shown(&b, 0, "E5")
    }

    #[test]
    fn constants_and_formulas() {
        assert_eq!(one(&[("税", "0.1")], "=税*10"), "1");
        assert_eq!(one(&[("税", "1+2")], "=税*2"), "6");
        assert_eq!(one(&[("税", "-2")], "=税^2"), "4");
        assert_eq!(one(&[("字", "\"x\"")], "=字&1"), "x1");
        assert_eq!(one(&[("真", "TRUE")], "=IF(真,1,2)"), "1");
        assert_eq!(one(&[("誤", "#N/A")], "=ISNA(誤)"), "TRUE");
        assert_eq!(one(&[("列", "{1,2,3}")], "=SUM(列)"), "6");
        assert_eq!(one(&[("倍", "表!$A$2*2")], "=倍"), "6");
        assert_eq!(one(&[("合", "SUM(表!$A$1:$A$2)")], "=合+0"), "4");
        assert_eq!(one(&[("動", "OFFSET(表!$A$1,0,0,2,1)")], "=SUM(動)"), "4");
        assert_eq!(one(&[("引", "INDEX(表!$A$1:$B$2,2,2)")], "=引"), "4");
        assert_eq!(one(&[("間", "INDIRECT(\"表!A1:A2\")")], "=SUM(間)"), "4");
        assert_eq!(one(&[("税", "0.1"), ("倍", "表!$A$2*2"), ("二", "倍+税")], "=二"), "6.1");
        assert_eq!(one(&[("複", "表!$A$1:$A$2,表!$B$1")], "=SUM(複)"), "6");
        assert_eq!(one(&[("始", "表!$A$1"), ("終", "表!$B$2")], "=SUM(始:終)"), "10");
        assert_eq!(one(&[("甲", "表!$A$1:$B$2"), ("乙", "表!$B$1:$B$5")], "=SUM(甲 乙)"), "6");
    }

    #[test]
    fn names_are_not_replaced_where_they_are_not_names() {
        let n = &[("税", "5")];
        assert_eq!(one(n, "=\"税\"&税"), "税5");
        assert_eq!(one(n, "=LET(税,2,税*2)"), "4");
        assert_eq!(one(n, "=LET(x,税,税,2,x*10+税)"), "52");
        assert_eq!(one(&[("SUM", "5")], "=SUM(1,2)"), "3");
        assert_eq!(one(&[("表", "5")], "=表!A1+表"), "6");
        assert_eq!(one(n, "=税込"), "#NAME?");
    }

    #[test]
    fn a_name_of_the_sheet_comes_before_the_one_of_the_workbook() {
        let mut b = book(&[("税", "1")]);
        b.names_raw.push("<definedName name=\"税\" localSheetId=\"1\">2</definedName>".into());
        put(&mut b, 0, "E1", "=税");
        put(&mut b, 1, "E1", "=税");
        put(&mut b, 0, "E2", "=別!税*10");
        recalc_all(&mut b);
        assert_eq!(shown(&b, 0, "E1"), "1");
        assert_eq!(shown(&b, 1, "E1"), "2");
        assert_eq!(shown(&b, 0, "E2"), "20");
    }

    #[test]
    fn a_name_that_refers_to_itself_is_an_error() {
        assert!(one(&[("甲", "乙+1"), ("乙", "甲+1")], "=甲").starts_with('#'));
        assert!(one(&[("甲", "甲")], "=SUM(甲)").starts_with('#'));
        // twice the names each step must not blow up
        let mut n: Vec<(String, String)> = (0..40).map(|i| (format!("n_{i}"), format!("n_{}+n_{}", i + 1, i + 1))).collect();
        n.push(("n_40".into(), "1".into()));
        let n: Vec<(&str, &str)> = n.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        let mut b = book(&n);
        b.sheets[0].set(Pos::new(4, 4), Cell { formula: Some("n_0".into()), value: Value::Number(7.0), ..Default::default() });
        recalc_all(&mut b);
        assert_eq!(shown(&b, 0, "E5"), "7");
    }

    #[test]
    fn a_relative_reference_moves_with_the_cell() {
        let mut b = book(&[("左上", "表!A1"), ("列固定", "表!$A1"), ("前", "表!XFD1")]);
        put(&mut b, 0, "C1", "=左上");
        put(&mut b, 0, "D2", "=列固定");
        put(&mut b, 0, "B5", "=前");
        put(&mut b, 0, "A5", "9");
        recalc_all(&mut b);
        // C1 reads C1 itself: a circle
        assert_eq!(shown(&b, 0, "C1"), "#CIRC!");
        assert_eq!(shown(&b, 0, "D2"), "3");
        assert_eq!(shown(&b, 0, "B5"), "9");
        // on another sheet the same offsets are read from the sheet of the name
        put(&mut b, 1, "A2", "=左上");
        recalc_all(&mut b);
        assert_eq!(shown(&b, 1, "A2"), "3");
        // a name of the model with a $ is as written, without one it is absolute
        b.sheets[0].names.push(DefinedName::new("混", "$A1"));
        b.sheets[0].names.push(DefinedName::new("固", "A1"));
        put(&mut b, 0, "E2", "=混*10+固");
        recalc_all(&mut b);
        assert_eq!(shown(&b, 0, "E2"), "31");
    }

    #[test]
    fn a_change_reaches_the_cells_that_use_the_name() {
        let mut b = book(&[("倍", "表!$A$2*2"), ("二", "倍+1")]);
        put(&mut b, 1, "A1", "=二");
        put(&mut b, 0, "A2", "=A1+2");
        recalc_all(&mut b);
        assert_eq!(shown(&b, 1, "A1"), "7");
        put(&mut b, 0, "A1", "10");
        recalc_book(&mut b, 0);
        assert_eq!(shown(&b, 1, "A1"), "25");
    }

    #[test]
    fn a_circle_through_a_name_is_found() {
        assert_eq!(one(&[("自", "表!$E$5")], "=自+1"), "#CIRC!");
    }

    #[test]
    fn a_kept_formula_keeps_its_spilled_cells() {
        let mut b = book(&[("外", "[1]Sheet1!$A$1:$A$3")]);
        b.sheets[0].set(Pos::new(4, 4), Cell { formula: Some("SORT(外)".into()), value: Value::Number(1.0), ..Default::default() });
        b.sheets[0].set(Pos::new(5, 4), Cell { value: Value::Number(2.0), ..Default::default() });
        b.sheets[0].spills.insert(Pos::new(4, 4), (2, 1));
        recalc_all(&mut b);
        assert_eq!((shown(&b, 0, "E5"), shown(&b, 0, "E6")), ("1".into(), "2".into()));
        assert_eq!(b.sheets[0].spills.get(&Pos::new(4, 4)), Some(&(2, 1)));
    }

    #[test]
    fn a_name_that_cannot_be_calculated_keeps_the_value() {
        let kept = |names: &[(&str, &str)], f: &str| {
            let mut b = book(names);
            b.sheets[0].set(Pos::new(4, 4), Cell { formula: Some(f.into()), value: Value::Number(777.0), ..Default::default() });
            b.sheets[0].set(Pos::new(5, 4), Cell { formula: Some("E5+1".into()), value: Value::Number(0.0), ..Default::default() });
            recalc_all(&mut b);
            (shown(&b, 0, "E5"), shown(&b, 0, "E6"))
        };
        let same = ("777".to_string(), "778".to_string());
        assert_eq!(kept(&[("外", "[1]Sheet1!$A$1")], "外*2"), same);
        assert_eq!(kept(&[("新", "_xlfn.NOSUCHFN(1)")], "新"), same);
        assert_eq!(kept(&[("新", "_xlfn.NOSUCHFN(1)"), ("中", "新+1")], "中"), same);
        assert_eq!(kept(&[("呼", "_xlfn.LAMBDA(_xlpm.x,_xlpm.x)")], "呼(1)"), same);
        assert_eq!(kept(&[], "[1]!外の名前+1"), same);
        assert_eq!(kept(&[], "SUM([1]Sheet1!A1:A3)"), same);
        let mut b = book(&[]);
        b.names_raw.push("<definedName name=\"命令\" xlm=\"1\">表!$A$1</definedName>".into());
        b.sheets[0].set(Pos::new(4, 4), Cell { formula: Some("命令".into()), value: Value::Number(777.0), ..Default::default() });
        recalc_all(&mut b);
        assert_eq!(shown(&b, 0, "E5"), "777");
        // no such name at all
        assert_eq!(kept(&[("税", "1")], "無い+税").0, "#NAME?");
        // typed now, so there is no value to keep
        assert_eq!(one(&[("新", "_xlfn.NOSUCHFN(1)")], "=新"), "#NAME?");
    }
}

#[cfg(test)]
mod operator_tests {
    use super::*;
    use crate::Cell;

    fn ev(cells: &[(&str, &str)], formula: &str) -> String {
        let mut s = Sheet::default();
        for (a1, v) in cells {
            s.set(Pos::parse(a1).unwrap(), Cell::input(v));
        }
        s.set(Pos::parse("Z9").unwrap(), Cell::input(formula));
        recalc(&mut s);
        s.get(Pos::parse("Z9").unwrap()).unwrap().value.display()
    }

    /// ECMA-376 18.17.2.2: negation, percent, `^`, `* /`, `+ -`, `&`, comparisons, each level
    /// from the left
    #[test]
    fn the_precedence_of_the_operators() {
        for (f, want) in [
            ("=\"FY-\"&2026-1", "FY-2025"),
            ("=1+2&3+4", "37"),
            ("=1&2=\"12\"", "TRUE"),
            ("=2*3&\"a\"", "6a"),
            ("=-2^2", "4"),
            ("=2^3^2", "64"),
            ("=2^-1", "0.5"),
            ("=50%*4", "2"),
            ("=4^50%", "2"),
            ("=-50%", "-0.5"),
            ("=1-2-3", "-4"),
            ("=8/4/2", "1"),
            ("=1=1=TRUE", "TRUE"),
            ("=SUM(\"a\"&1+1)", "#VALUE!"),
            // the same in an array formula
            ("=SUM(SEQUENCE(2)&\"\"=\"1\"&\"\")", "0"),
            ("=INDEX(\"x\"&SEQUENCE(2)+1,2)", "x3"),
        ] {
            assert_eq!(ev(&[], f), want, "{f}");
        }
    }

    /// An empty text is not a number (18.17.2.6): Excel gives #VALUE! for `=""+1`
    #[test]
    fn an_empty_text_is_not_a_number() {
        for f in ["=A1+1", "=A1*2", "=-A1", "=A1%", "=1-A1", "=2^A1", "=\"\"+1", "=\" \"+1"] {
            assert_eq!(ev(&[("A1", "=\"\"")], f), "#VALUE!", "{f}");
        }
        assert_eq!(ev(&[("A1", "=\"\"")], "=IFERROR(A1+1,\"no\")"), "no");
        assert_eq!(ev(&[], "=A1+1"), "1");
        assert_eq!(ev(&[("A1", "=\"\"")], "=SUM(A1,1)"), "1");
    }
}

#[cfg(test)]
mod date_overflow_tests {
    use super::*;
    use crate::Cell;

    fn ev(formula: &str) -> String {
        let mut s = Sheet::default();
        s.set(Pos::parse("A1").unwrap(), Cell::input(formula));
        recalc(&mut s);
        s.get(Pos::parse("A1").unwrap()).unwrap().value.display()
    }

    /// ECMA-376 18.17.7.74 DATE: month and day out of range carry into the year and month;
    /// 18.17.7.323 TIME
    #[test]
    fn month_and_day_out_of_range_carry_over() {
        for (f, want) in [
            ("=DATE(2026,24,23)", "=DATE(2027,12,23)"),
            ("=DATE(2026,13,1)", "=DATE(2027,1,1)"),
            ("=DATE(2026,0,1)", "=DATE(2025,12,1)"),
            ("=DATE(2026,-12,15)", "=DATE(2024,12,15)"),
            ("=DATE(2026,1,0)", "=DATE(2025,12,31)"),
            ("=DATE(2026,3,-1)", "=DATE(2026,2,27)"),
            ("=DATE(2024,2,30)", "=DATE(2024,3,1)"),
            ("=DATE(2026,14,0)", "=DATE(2027,1,31)"),
            ("=DATE(1900,1,60)", "60"),
            ("=DATE(1900,1,61)", "61"),
            ("=DATE(1900,14,1)", "=DATE(1901,2,1)"),
            ("=EDATE(DATE(2026,1,31),25)", "=DATE(2028,2,29)"),
            ("=EDATE(DATE(2026,3,15),-15)", "=DATE(2024,12,15)"),
            ("=EOMONTH(DATE(2026,1,31),23)", "=DATE(2027,12,31)"),
            ("=EOMONTH(DATE(2026,1,31),-1)", "=DATE(2025,12,31)"),
        ] {
            assert_eq!(ev(f), ev(want), "{f}");
        }
        assert_eq!(ev("=DATE(2026,1.9,1)"), ev("=DATE(2026,1,1)"));
        for f in ["=DATE(1900,1,-1)", "=DATE(9999,13,1)", "=DATE(2026,1,1E+12)", "=EDATE(1,-2)", "=EOMONTH(1,-3)", "=TIME(0,-1,0)", "=TIME(40000,0,0)"] {
            assert_eq!(ev(f), "#NUM!", "{f}");
        }
        assert_eq!(ev("=TIME(25,0,0)*24"), "1");
        assert_eq!(ev("=TIME(0,90,0)*1440"), "90");
        assert_eq!(ev("=TIME(1.9,0,0)*24"), "1");
        assert_eq!(ev("=TIME(1,-30,0)*1440"), "30");
        assert_eq!(ev("=DATEVALUE(\"2026/13/45\")"), "#VALUE!");
    }
}

#[cfg(test)]
mod table_reference_tests {
    use super::*;
    use crate::{Cell, TableDef};

    /// A table T in B2:D5 (heads "x", " ", "y z"; data 3 rows) and formulas in column F
    fn ev(formula: &str) -> String {
        let mut s = Sheet::new("S");
        for (a1, v) in [
            ("B2", "x"), ("C2", " "), ("D2", "y z"),
            ("B3", "1"), ("C3", "2"), ("D3", "3"),
            ("B4", "4"), ("C4", "5"), ("D4", "6"),
            ("B5", "7"), ("C5", "8"), ("D5", "9"),
        ] {
            s.set(Pos::parse(a1).unwrap(), Cell::input(v));
        }
        s.tables.push(TableDef { name: "T".into(), a: Pos::parse("B2").unwrap(), b: Pos::parse("D5").unwrap(), header: true, ..Default::default() });
        s.set(Pos::parse("F4").unwrap(), Cell::input(formula));
        recalc(&mut s);
        s.get(Pos::parse("F4").unwrap()).unwrap().value.display()
    }

    /// ECMA-376 18.17.2.7, 18.17.2.2 (the range operator)
    #[test]
    fn the_forms_excel_writes() {
        for (f, want) in [
            // `T[]` is the data of the table
            ("=SUM(T[])", "45"),
            ("=VLOOKUP(4,T[],3,0)", "6"),
            ("=INDEX(T[],2,2)", "5"),
            ("=SUM(T[[#This Row],[x]:[ ]])", "9"),
            ("=SUM(T[[#This Row],[ ]])", "5"),
            ("=ROW(T[[#Headers],[x]])", "2"),
            ("=ROW()-ROW(T[[#Headers],[x]])", "2"),
            ("=COLUMN(T[y z])", "4"),
            ("=ROW(T[[#This Row],[x]])", "4"),
            ("=ROWS(T[#All])", "4"),
            ("=ROW(T[#Data])", "3"),
            ("=COUNTA(T[#All])", "11"), // the blank heading is not counted
            // a range between a reference and the answer of INDEX or OFFSET
            ("=SUM(B3:INDEX(B3:B5,2))", "5"),
            ("=SUM(INDEX(B3:B5,2):B5)", "11"),
            ("=SUM(T[[#This Row],[x]]:INDEX(T[],ROW()-ROW(T[[#Headers],[x]]),3))", "15"),
            ("=AVERAGE(T[[#Headers],[x]]:INDEX(T[#Headers],1,2),10)", "10"),
            ("=SUM(B3:OFFSET(B3,1,1))", "12"),
            ("=ROWS(B3:INDEX(B3:D5,3,0))", "3"),
        ] {
            assert_eq!(ev(f), want, "{f}");
        }
    }

    /// A `#` written with its escape is part of a heading (18.17.2.7)
    #[test]
    fn a_heading_that_begins_with_a_number_sign() {
        let mut s = Sheet::new("S");
        for (a1, v) in [("A1", "#"), ("B1", "# left"), ("A2", "1"), ("B2", "2")] {
            s.set(Pos::parse(a1).unwrap(), Cell::input(v));
        }
        s.tables.push(TableDef { name: "T".into(), a: Pos::parse("A1").unwrap(), b: Pos::parse("B2").unwrap(), header: true, ..Default::default() });
        for (at, f) in [("C2", "=T[[#This Row],['#]]+T[['# left]]"), ("D2", "=SUM(T['#])+SUM(T[[#Data],['#]:['# left]])")] {
            s.set(Pos::parse(at).unwrap(), Cell::input(f));
        }
        recalc(&mut s);
        assert_eq!(s.value(Pos::parse("C2").unwrap()).display(), "3");
        assert_eq!(s.value(Pos::parse("D2").unwrap()).display(), "4");
    }

    #[test]
    fn a_heading_with_a_line_break_written_with_a_carriage_return() {
        let mut s = Sheet::new("S");
        s.set(Pos::new(0, 0), Cell { value: Value::Text("a\nb".into()), ..Default::default() });
        s.set(Pos::new(1, 0), Cell::input("5"));
        s.tables.push(TableDef { name: "T".into(), a: Pos::new(0, 0), b: Pos::new(1, 0), header: true, ..Default::default() });
        s.set(Pos::new(1, 2), Cell { formula: Some("T[[#This Row],[a\r\nb]]+1".into()), ..Default::default() });
        recalc(&mut s);
        assert_eq!(s.value(Pos::new(1, 2)).display(), "6");
    }

    /// An argument left out between commas is an empty value
    #[test]
    fn arguments_left_out() {
        for (f, want) in [
            ("=INDEX(B3:D3,,2)", "2"),
            ("=SUM(INDEX(B3:D5,,1))", "12"),
            ("=SUM(OFFSET(B3,1,,2))", "11"),
            ("=SUM(OFFSET(B3,,1,,2))", "5"),
            ("=IF(1,,2)", "0"),
            ("=SUM(1,,2)", "3"),
        ] {
            assert_eq!(ev(f), want, "{f}");
        }
    }
}

#[cfg(test)]
mod opened_file_tests {
    use super::*;
    use crate::{Book, Cell};

    fn p(a: &str) -> Pos {
        Pos::parse(a).unwrap()
    }
    /// A formula with the value the file holds for it
    fn file(b: &mut Book, si: usize, at: &str, f: &str, v: Value) {
        b.sheets[si].set(p(at), Cell { formula: Some(f.into()), value: v, ..Default::default() });
    }
    fn typed(b: &mut Book, at: &str, t: &str) {
        b.sheets[0].set(p(at), Cell::input(t));
        recalc_book(b, 0);
    }
    fn get(b: &Book, at: &str) -> Value {
        b.sheets[0].value(p(at))
    }
    fn n(x: f64) -> Value {
        Value::Number(x)
    }
    fn text(t: &str) -> Value {
        Value::Text(t.into())
    }

    /// A1 is an input. B1 has another value in the file than this engine finds, B2 is a
    /// function it does not have, and C1, C2 read them
    fn book() -> Book {
        let mut b = Book::new();
        b.sheets.push(Sheet::new("T"));
        b.sheets[0].set(p("A1"), Cell::input("3"));
        b.sheets[0].set(p("A9"), Cell::input("1"));
        file(&mut b, 0, "B1", "A1*2", n(5.0));
        file(&mut b, 0, "C1", "B1*10", n(50.0));
        file(&mut b, 0, "B2", "NOSUCHFN(A1)", n(7.0));
        file(&mut b, 0, "C2", "B2+1", n(8.0));
        file(&mut b, 1, "A1", "Sheet1!B1+1", n(6.0));
        b
    }
    fn values(b: &Book) -> Vec<Value> {
        let mut v: Vec<Value> = ["B1", "C1", "B2", "C2"].iter().map(|a| get(b, a)).collect();
        v.push(b.sheets[1].value(p("A1")));
        v
    }
    fn of_the_file() -> Vec<Value> {
        vec![n(5.0), n(50.0), n(7.0), n(8.0), n(6.0)]
    }

    #[test]
    fn opening_and_unrelated_edits_keep_the_values_of_the_file() {
        let mut b = book();
        recalc_opened(&mut b);
        assert_eq!(values(&b), of_the_file());
        typed(&mut b, "A9", "2");
        typed(&mut b, "D1", "=A9+1");
        assert_eq!(values(&b), of_the_file());
        recalc_all(&mut b);
        assert_eq!(values(&b), of_the_file());
    }

    #[test]
    fn a_changed_input_is_calculated_through_the_kept_cells() {
        let mut b = book();
        recalc_opened(&mut b);
        typed(&mut b, "A1", "4");
        // B2 cannot be calculated and keeps its value
        assert_eq!(values(&b), vec![n(8.0), n(80.0), n(7.0), n(8.0), n(9.0)]);
    }

    #[test]
    fn a_chain_to_a_formula_without_a_value_goes_through_the_kept_cells() {
        let mut b = book();
        file(&mut b, 0, "D1", "C1+C2", Value::Empty);
        recalc_opened(&mut b);
        assert_eq!(get(&b, "D1"), n(58.0));
        assert_eq!(values(&b), of_the_file());
    }

    #[test]
    fn the_command_to_calculate_takes_all_but_what_it_cannot() {
        let mut b = book();
        recalc_opened(&mut b);
        recalc_full(&mut b);
        assert_eq!(values(&b), vec![n(6.0), n(60.0), n(7.0), n(8.0), n(7.0)]);
    }

    #[test]
    fn a_formula_typed_with_an_unknown_function_is_a_name_error() {
        let mut b = book();
        recalc_opened(&mut b);
        typed(&mut b, "B2", "=NOSUCHFN(A1)");
        assert_eq!(get(&b, "B2"), Value::Error("#NAME?".into()));
        typed(&mut b, "E1", "=IFERROR(NOSUCHFN(1),5)");
        assert_eq!(get(&b, "E1"), n(5.0));
    }

    #[test]
    fn a_formula_put_in_a_kept_cell_does_not_take_its_value() {
        let mut b = book();
        recalc_opened(&mut b);
        // another formula that happens to give what the old one gave
        typed(&mut b, "B1", "=A1+3");
        assert_eq!(get(&b, "B1"), n(6.0));
    }

    #[test]
    fn a_value_of_the_file_under_an_unknown_function_stays_where_the_cell_is_moved() {
        let mut b = book();
        recalc_opened(&mut b);
        let cell = b.sheets[0].cells.remove(&p("B2")).unwrap();
        b.sheets[0].set(p("E7"), cell);
        recalc_full(&mut b);
        assert_eq!(get(&b, "E7"), n(7.0));
    }

    /// A value this program computed itself is not one of the file: it does not stay when the
    /// function is gone
    #[test]
    fn a_value_computed_here_does_not_stay_under_an_unknown_function() {
        let mut b = book();
        file(&mut b, 0, "E1", "NOSUCHFN(1)", n(3.0));
        recalc_all(&mut b);
        assert_eq!(get(&b, "E1"), Value::Error("#NAME?".into()));
    }

    #[test]
    fn kept_cells_move_with_inserted_and_removed_rows() {
        let mut b = book();
        recalc_opened(&mut b);
        b.sheets[0].insert_row(0);
        recalc_book(&mut b, 0);
        assert_eq!((get(&b, "B2"), get(&b, "B3"), get(&b, "C2")), (n(5.0), n(7.0), n(50.0)));
        b.sheets[0].remove_row(0);
        recalc_book(&mut b, 0);
        assert_eq!(values(&b)[..4], of_the_file()[..4]);
    }

    #[test]
    fn volatile_formulas_and_what_reads_them_are_calculated_on_opening() {
        let mut b = book();
        file(&mut b, 0, "D1", "TODAY()", n(1.0));
        file(&mut b, 0, "D2", "D1+1", n(2.0));
        file(&mut b, 0, "D3", "OFFSET(A1,0,0)", n(99.0));
        recalc_opened(&mut b);
        let Value::Number(today) = get(&b, "D1") else { panic!() };
        assert!(today > 40000.0);
        assert_eq!((get(&b, "D2"), get(&b, "D3")), (n(today + 1.0), n(3.0)));
        assert_eq!(values(&b), of_the_file());
    }

    #[test]
    fn a_file_that_asks_for_it_is_calculated_on_opening() {
        for sheet in [false, true] {
            let mut b = book();
            b.full_calc_on_load = !sheet;
            b.sheets[1].full_calc_on_load = sheet;
            recalc_opened(&mut b);
            assert_eq!(values(&b), vec![n(6.0), n(60.0), n(7.0), n(8.0), n(7.0)]);
        }
    }

    #[test]
    fn every_type_of_value_stays() {
        let mut b = book();
        let held = [text(""), text(" x "), Value::Bool(true), Value::Error("#N/A".into()), Value::Error("#REF!".into()), n(0.30000000000000004)];
        for (i, v) in held.iter().enumerate() {
            file(&mut b, 0, &format!("F{}", i + 1), "A1+0.3-3.3", v.clone());
        }
        // volatile: the whole book is calculated
        file(&mut b, 0, "D1", "RAND()", n(0.5));
        recalc_opened(&mut b);
        typed(&mut b, "A9", "5");
        for (i, v) in held.iter().enumerate() {
            assert_eq!(get(&b, &format!("F{}", i + 1)), *v);
        }
    }

    #[test]
    fn a_syntax_that_does_not_read_keeps_the_value() {
        let mut b = book();
        file(&mut b, 0, "E1", "A1 ?? 2", n(11.0));
        recalc_opened(&mut b);
        recalc_full(&mut b);
        assert_eq!(get(&b, "E1"), n(11.0));
    }

    /// An array formula that gives other values than the file keeps the file's cells
    #[test]
    fn array_formulas_keep_the_cells_of_the_file() {
        let mut b = book();
        file(&mut b, 0, "G1", "SORT(H1:H2)", n(100.0));
        b.sheets[0].set(p("G2"), Cell { value: n(200.0), ..Default::default() });
        b.sheets[0].set(p("H1"), Cell::input("2"));
        b.sheets[0].set(p("H2"), Cell::input("1"));
        b.sheets[0].spills.insert(p("G1"), (2, 1));
        b.sheets[0].mark_spills();
        file(&mut b, 0, "D1", "RAND()", n(0.5));
        recalc_opened(&mut b);
        typed(&mut b, "A9", "5");
        assert_eq!((get(&b, "G1"), get(&b, "G2")), (n(100.0), n(200.0)));
        assert_eq!(b.sheets[0].spills.get(&p("G1")), Some(&(2, 1)));
        typed(&mut b, "H1", "0");
        assert_eq!((get(&b, "G1"), get(&b, "G2")), (n(0.0), n(1.0)));
    }
}

/// Errors in comparisons, arrays inside functions, and ranges where one value is wanted
mod one_value_and_array_tests {
    use super::*;
    use crate::Cell;

    /// A1:A4 = 1 2 3 4, B1:B4 = dates of March, May, May, June 2023, C1 = #N/A, D1:D3 = a, (empty), b
    fn sheet() -> Sheet {
        let mut s = Sheet::new("S");
        for (p, v) in [("A1", "1"), ("A2", "2"), ("A3", "3"), ("A4", "4"), ("B1", "45000"), ("B2", "45050"), ("B3", "45060"),
            ("B4", "45090"), ("C1", "=NA()"), ("D1", "a"), ("D3", "b")] {
            s.set(Pos::parse(p).unwrap(), Cell::input(v));
        }
        s
    }

    fn answers(cases: &[(&str, &str, &str)]) {
        for (at, f, want) in cases {
            let mut s = sheet();
            let p = Pos::parse(at).unwrap();
            s.set(p, Cell::input(f));
            recalc(&mut s);
            assert_eq!(s.value(p).display(), *want, "{f} in {at}");
        }
    }

    #[test]
    fn an_error_beside_a_comparison_or_an_ampersand_is_the_answer() {
        answers(&[
            ("H1", r#"=IF(C1>5,"a","b")"#, "#N/A"),
            ("H1", r#"=IF(C1="","a","b")"#, "#N/A"),
            ("H1", "=ISERROR(C1>1)", "TRUE"),
            ("H1", r#"=ISNA(C1&"x")"#, "TRUE"),
            ("H1", r#"=IFERROR(IF(1/0>1,1,2),"e")"#, "e"),
            ("H1", "=AND(C1>1,TRUE)", "#N/A"),
            ("H1", "=IFNA(C1=1,0)", "0"),
        ]);
    }

    /// 18.17.2.7: `SUM(SQRT({1,2,3,4}))` returns 6.14 when entered normally
    #[test]
    fn a_function_of_one_value_answers_for_each_element_inside_another_function() {
        answers(&[
            ("H1", "=ROUND(SUM(SQRT({1,2,3,4})),2)", "6.15"),
            ("H1", "=SUMPRODUCT((MONTH(B1:B4)=5)*A1:A4)", "5"),
            ("H1", "=SUMPRODUCT(LEN(D1:D3))", "2"),
            ("H1", "=SUMPRODUCT(--ISNUMBER(A1:D1))", "2"),
            ("H1", "=SUM(IF(A1:A4>2,A1:A4,0))", "7"),
            ("H1", "=MIN(IF(A1:A4>2,B1:B4))", "45060"),
            ("H1", "=SUM(IFERROR(A1:A4/(A1:A4-2),0))", "4"),
            ("H1", "=SUMPRODUCT((MOD(ROW(A1:A4),2)=0)*A1:A4)", "6"),
            ("H1", "=SUM(LARGE(A1:A4,{1,2}))", "7"),
            ("H1", "=SUM(LARGE(A1:A4,ROW(INDIRECT(\"1:3\"))))", "9"),
            ("H1", r#"=TEXTJOIN(",",TRUE,IF(A1:A4>2,A1:A4&"x",""))"#, "3x,4x"),
            ("H1", "=VLOOKUP(3,CHOOSE({1,2},A1:A4,B1:B4),2,FALSE)", "45060"),
            ("H1", "=SUM(INDEX({1,2;3,4},0,2))", "6"),
            ("H1", "=SUM(IF(TRUE,A1:A4,0))", "10"),
            ("H1", "=SUM(CHOOSE(2,A1:A2,A1:A4))", "10"),
            // The holidays are a list, not one value
            ("H1", "=NETWORKDAYS(45047,45051,B1:B4)", "4"),
        ]);
    }

    /// 18.17.2.7: `ABS(B1:B3)` in A2 takes B2
    #[test]
    fn a_range_where_one_value_is_wanted_is_the_cell_in_the_row_or_column_of_the_formula() {
        answers(&[
            ("H3", "=ABS(A1:A4)", "3"),
            ("H3", "=A1:A4*10", "30"),
            ("H9", "=A1:A4*10", "#VALUE!"),
            ("H3", "=VLOOKUP(A:A,A1:B4,2,FALSE)", "45060"),
            ("B9", "=A2:C2+0", "45050"),
            ("H2", r#"=IF(A1:A4=2,"two","no")"#, "two"),
            ("H2", "=IF(TRUE,A1:A4,0)", "2"),
            ("H2", "=A1:B4", "#VALUE!"),
            ("H9", "=SUM(A1:A4)", "10"),
        ]);
    }

    #[test]
    fn a_number_too_large_is_an_error() {
        answers(&[
            ("H1", "=EXP(1000)", "#NUM!"),
            ("H1", "=POWER(0,-1)", "#NUM!"),
            ("H1", "=1E300*1E300", "#NUM!"),
            ("H1", "=IFERROR(COSH(1000),1)", "1"),
        ]);
    }

    /// E1:E6 = 1, #DIV/0!, x, (empty), "", 0
    fn with_errors(cases: &[(&str, &str)]) {
        for (f, want) in cases {
            let mut s = sheet();
            for (p, v) in [("E1", "1"), ("E2", "=1/0"), ("E3", "x"), ("E5", r#"="""#), ("E6", "0"), ("H1", *f)] {
                s.set(Pos::parse(p).unwrap(), Cell::input(v));
            }
            recalc(&mut s);
            assert_eq!(s.value(Pos::parse("H1").unwrap()).display(), *want, "{f}");
        }
    }

    #[test]
    fn functions_that_count_go_on_past_an_error_in_the_range() {
        with_errors(&[
            ("=COUNT(E1:E6)", "2"),
            ("=COUNTA(E1:E6)", "5"),
            ("=COUNTBLANK(E1:E6)", "2"),
            ("=COUNTIF(E1:E6,1)", "1"),
            ("=COUNTIF(E1:E6,\"x\")", "1"),
            ("=COUNTIF(E1:E6,E2)", "1"),
            ("=COUNTIF(E1:E6,\"#DIV/0!\")", "1"),
            ("=SUMIF(E1:E6,\">0\")", "1"),
            ("=SUMIF(E1:E6,\"x\",A1:A6)", "3"),
            ("=SUMIF(A1:A6,2,E1:E6)", "#DIV/0!"),
            ("=SUMIFS(E1:E6,A1:A6,2)", "#DIV/0!"),
            ("=AVERAGEIF(A1:A6,\"<>2\",E1:E6)", "0.5"),
            // Text and empty cells are no 0 in an average
            ("=AVERAGEIFS(E1:E6,A1:A6,\"<>2\")", "0.5"),
            ("=MINIFS(E1:E4,A1:A4,\"<>2\")", "1"),
            ("=SUMPRODUCT(E1:E6)", "#DIV/0!"),
            ("=SUM(E1:E6)", "#DIV/0!"),
            ("=COUNT(\"4\",TRUE,\"x\")", "2"),
            ("=SUBTOTAL(9,E1:E6)", "#DIV/0!"),
            ("=SUBTOTAL(3,E1:E6)", "5"),
            ("=AGGREGATE(9,6,E1:E6)", "1"),
            ("=AGGREGATE(9,4,E1:E6)", "#DIV/0!"),
            ("=AGGREGATE(14,6,A1:A4/(A1:A4<>2),1)", "4"),
            ("=AGGREGATE(12,6,A1:A4)", "2.5"),
        ]);
    }

    #[test]
    fn a_criterion_is_read_as_if_typed_into_a_cell() {
        answers(&[
            ("H1", "=COUNTIF(B1:B4,\">=2023/5/1\")", "3"),
            ("H1", "=SUMIFS(A1:A4,B1:B4,\">=2023/5/1\",B1:B4,\"<2023/6/1\")", "5"),
            ("H1", "=COUNTIF(B1:B4,\"2023/5/4\")", "1"),
            ("H1", "=COUNTIF({0.1,1000},\"10%\")", "1"),
            ("H1", "=COUNTIF({0.1,1000},\">=1,000\")", "1"),
            ("H1", "=COUNTIF({\"1-2\",\"a\"},\"1-2\")", "1"),
            // An empty cell as the criterion is 0; the empty text matches empty cells
            ("H1", "=COUNTIF(D1:D3,G1)", "0"),
            ("H1", "=COUNTIF(D1:D3,\"\")", "1"),
        ]);
    }

    #[test]
    fn an_approximate_search_takes_the_last_of_equal_values() {
        answers(&[
            ("H1", "=VLOOKUP(2,{1,10;2,20;2,30;3,40},2)", "30"),
            ("H1", "=MATCH(9E9,{5,9,3})", "3"),
            ("H1", "=MATCH(\"B\",{\"a\",\"b\",\"c\"})", "2"),
            ("H1", "=MATCH(4,{5,4,3},-1)", "2"),
            ("H1", "=MATCH(4.5,{5,4,3},-1)", "1"),
            ("H1", "=MATCH(0,{1,2})", "#N/A"),
            ("H1", "=LOOKUP(2,1/(D1:D3<>\"\"),D1:D3)", "b"),
            ("H1", "=LOOKUP(\"B\",{\"a\",\"b\",\"c\"},{1,2,3})", "2"),
            ("H1", "=LOOKUP(2,{1,10;2,20;3,30})", "20"),
            ("H1", "=LOOKUP(2,{1,2,3;4,5,6})", "5"),
        ]);
    }

    #[test]
    fn small_differences_from_the_other_programs() {
        answers(&[
            ("H1", "=NUMBERVALUE(\"3.5%\")", "0.035"),
            ("H1", "=NUMBERVALUE(\"\")", "0"),
            ("H1", "=LEFTB(\"Calc\")&RIGHTB(\"Calc\")", "Cc"),
            ("H1", "=WORKDAY.INTL(45000,5,,45001)", "45008"),
            ("H1", "=TEXTJOIN({\",\",\";\"},TRUE,{\"a\",\"b\",\"c\"})", "a,b;c"),
            ("H1", "=TEXT(G1,\"0.0\")", "0.0"),
            ("H1", "=STDEV(1E30,1E30,1E30)", "0"),
            ("H1", "=TYPE({1,2})", "64"),
            ("H1", "=SWITCH(\"A\",\"a\",\"yes\",\"no\")", "yes"),
            ("H1", "=VALUE(G1)&COUNTA(1,,2)&COUNT(1,,2)", "033"),
            ("H1", "=ROUND(TIMEVALUE(\" 2019/1/9 8:30\"),4)", "0.3542"),
            ("H1", "=TIMEVALUE(\"x:30:00\")", "#VALUE!"),
            ("H1", "=CONVERT(1,\"ha\",\"m^2\")", "10000"),
            ("H1", "=CONVERT(1,\"km2\",\"ha\")", "100"),
            ("H1", "=CONVERT(1,\"m3\",\"l\")", "1000"),
            ("H1", "=CONVERT(1,\"kibyte\",\"bit\")", "8192"),
            ("H1", "=CELL(\"row\",B3)&CELL(\"col\",B3)&CELL(\"address\",B3)&CELL(\"type\",D1)", "32$B$3l"),
        ]);
    }

    /// `=A9` with an empty A9 is the number 0, for the formulas that read it too
    #[test]
    fn a_reference_to_an_empty_cell_is_zero() {
        let mut s = Sheet::new("S");
        let p = |a: &str| Pos::parse(a).unwrap();
        let cells = [
            ("T1", "=A90", "0"),
            ("T2", "=AVERAGE(T1,6)", "3"),
            ("T3", "=COUNT(T1)&COUNTA(T1)&ISBLANK(T1)", "11FALSE"),
            ("T4", "=MAX(T1,-5)", "0"),
            ("T5", "=IF(T1=\"\",\"empty\",\"zero\")", "zero"),
            ("T6", "=IF(A90=\"\",\"empty\",\"zero\")", "empty"),
        ];
        for (a, f, _) in cells {
            s.set(p(a), Cell::input(f));
        }
        recalc(&mut s);
        for (a, f, want) in cells {
            assert_eq!(s.value(p(a)).display(), want, "{f}");
        }
    }

    /// The database functions (ECMA-376 Part 1, 18.17.7.77 and after)
    #[test]
    fn database_functions_read_their_conditions() {
        let mut s = Sheet::new("S");
        let table = [
            ("A1", "Name"), ("B1", "Age"), ("A2", "Pea"), ("B2", "1"), ("A3", "Pear"), ("B3", "'t"), ("A4", "Fig"), ("B4", "4"), ("B5", "8"),
            // text: what begins with it; `=text`: only that; a blank line: every record
            ("D1", "name"), ("D2", "pea"), ("E1", "Name"), ("E2", "=\"=pea\""), ("F1", "Name"), ("G1", "Age"), ("G2", ">2"),
        ];
        for (a, v) in table {
            s.set(Pos::parse(a).unwrap(), Cell::input(v));
        }
        for (f, want) in [
            ("=DCOUNTA(A1:B5,\"Name\",D1:D2)", "2"),
            ("=DCOUNT(A1:B5,\"AGE\",D1:D2)", "1"),
            ("=DCOUNT(A1:B5,,D1:D2)", "2"),
            ("=DCOUNTA(A1:B5,2,E1:E2)", "1"),
            ("=DSUM(A1:B5,2,F1:F2)", "13"),
            ("=DMIN(A1:B5,2,G1:G2)", "4"),
            ("=DPRODUCT(A1:B5,2,G1:G2)", "32"),
            ("=DGET(A1:B5,2,E1:E2)", "1"),
        ] {
            s.set(Pos::parse("J1").unwrap(), Cell::input(f));
            recalc(&mut s);
            assert_eq!(s.value(Pos::parse("J1").unwrap()).display(), want, "{f}");
        }
    }

    #[test]
    fn arguments_of_old_functions_and_units() {
        answers(&[
            ("T1", "=ROUND(TDIST(1.96,60,1),6)&\"/\"&ROUND(TDIST(1.96,60,2),6)", "0.027322/0.054645"),
            ("T1", "=ROUND(BETADIST(2,8,10,1,3),6)", "0.685471"),
            ("T1", "=BETA.INV(1,2,3,4,5)", "5"),
            ("T1", "=QUARTILE({1,2,3,4,5},1.9)", "2"),
            ("T1", "=FLOOR.MATH(-7.3,,1)&CEILING.MATH(7.3,,1)", "-78"),
            ("T1", "=WORKDAY.INTL(45000,1,\"3\")", "#VALUE!"),
            ("T1", "=CONVERT(1,\"K\",\"Rank\")&\"/\"&CONVERT(80,\"Reau\",\"C\")", "1.8/100"),
            // The most frequent number; of several, the one that comes first
            ("T1", "=MODE({5,4,4,3,5,3})&MODE.SNGL({3,4,4})", "54"),
            ("T1", "=COUNTIF(T2:T3,\">2\")", "0"),
            ("T1", "=DBCS(\"ab1\")", "ａｂ１"),
            ("T1", "=DOLLAR(1234.567,1)", "$1,234.6"),
        ]);
    }

    /// INDIRECT with a sheet name written in another case or with `!` in it, and SUBTOTAL over
    /// another sheet, where hidden rows and nested subtotals are left out too
    #[test]
    fn references_to_another_sheet() {
        let p = |a: &str| Pos::parse(a).unwrap();
        let mut b = crate::Book::new();
        let mut o = Sheet::new("My!Data");
        for (a, v) in [("A1", "1"), ("A2", "2"), ("A3", "4"), ("A4", "=SUBTOTAL(9,A1:A3)")] {
            o.set(p(a), Cell::input(v));
        }
        o.filter_hidden.insert(1);
        b.sheets.push(o);
        for (a, f) in [("A1", "=INDIRECT(\"'my!data'!A3\")"), ("A2", "=SUBTOTAL(9,'My!Data'!A1:A4)"), ("A3", "=SUM('My!Data'!A1:A4)")] {
            b.sheets[0].set(p(a), Cell::input(f));
        }
        recalc_all(&mut b);
        assert_eq!(["A1", "A2", "A3"].map(|a| b.sheets[0].value(p(a)).display()), ["4", "5", "12"]);
    }

    /// `date1` is a name: the last column is XFD
    #[test]
    fn a_name_longer_than_a_column_is_no_cell() {
        let mut s = sheet();
        s.names.push(crate::DefinedName { name: "date1".into(), range: "$A$3".into(), ..Default::default() });
        s.names.push(crate::DefinedName { name: "並び".into(), range: "$A$1:$A$4".into(), ..Default::default() });
        let p = |a: &str| Pos::parse(a).unwrap();
        for (a, f) in [("H1", "=date1*2"), ("H2", "=SUM(INDIRECT(\"並び\"))"), ("H3", "=INDIRECT(\"無い\")")] {
            s.set(p(a), Cell::input(f));
        }
        recalc(&mut s);
        assert_eq!(["H1", "H2", "H3"].map(|a| s.value(p(a)).display()), ["6", "10", "#REF!"]);
        assert_eq!((Pos::parse("XFD1").is_some(), Pos::parse("XFE1"), Pos::parse("DATE1")), (true, None, None));
    }

    /// An array formula over a range wider than its answer: one row fills every row
    #[test]
    fn one_row_of_answers_fills_every_row_of_an_array_formula() {
        let mut s = sheet();
        let p = |a: &str| Pos::parse(a).unwrap();
        s.set(p("F1"), Cell::input("=TRANSPOSE(A1:A2)"));
        s.cse.insert(p("F1"), (2, 3));
        recalc(&mut s);
        assert_eq!(["F1", "G1", "F2", "G2", "H2"].map(|a| s.value(p(a)).display()), ["1", "2", "1", "2", "#N/A"]);
    }
}

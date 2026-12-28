//! モデルの試験。


use super::fmt::*;
use super::refs::*;
use super::types::*;

/// **刷る範囲は、中身か飾りのあるセルまで。**
///
/// 2026-08-30、国税庁の酒税の表で見つけました。値も飾りも無いセルが右と
/// 下に並んでいて、それを数えたぶん紙が増えていました(12列のうち中身が
/// あるのは9列)。**空でも罫線のあるセルは刷ります** — 表の枠の一部です。
/// **負の数は書式の負の区画で描く。**
///
/// 2026-08-31、国税庁の酒税の表(Fable の指摘3)。役所の表は負の数を
/// 「△ 5,148」と書きます。書式は `正;負;ゼロ;文字` の区画に分かれますが、
/// 負の区画を見ずに `-` を付けていました。
#[cfg(test)]
mod negative_section_tests {
    use super::*;

    #[test]
    fn a_negative_uses_its_own_section_of_the_format() {
        let n = |v: f64, f: &str| format_value(&Value::Number(v), Some(f), false);
        assert_eq!(n(-5148.0, "#,##0;\"△ \"#,##0"), "△ 5,148", "△ の区画を見ていない");
        assert_eq!(n(1234.0, "#,##0;\"△ \"#,##0"), "1,234", "正の数まで変えた");
        // 括弧の書式(欧米の会計)も同じ道
        assert_eq!(n(-5148.0, "#,##0;[Red](#,##0)"), "(5,148)");
        // 負の区画が無ければ、今までどおり `-` を付けます
        assert_eq!(n(-5148.0, "#,##0"), "-5,148", "区画が無いのに符号が消えた");
    }
}

#[cfg(test)]
mod print_extent_tests {
    use super::*;

    #[test]
    fn the_print_range_stops_at_the_last_thing_worth_printing() {
        let mut s = Sheet { name: "見本".into(), ..Default::default() };
        s.set(Pos::new(0, 0), Cell {
            formula: None, value: Value::Text("あ".into()), fmt: Default::default() });
        // **書式だけ持っていて、値も罫線も塗りも無いセル。**
        // xlsx にはこれが右と下に並んでいることがよくあります
        let mut only = CellFormat::default();
        only.color = Some("FF0000".into());
        s.set(Pos::new(9, 9), Cell { formula: None, value: Value::Empty, fmt: only });
        assert_eq!(s.extent(), (10, 10), "セルの置かれた範囲は変わらない");
        assert_eq!(s.print_extent(), (1, 1), "空のセルまで刷ろうとしている");
        // 罫線を持たせると、刷る範囲に入る
        let mut fmt = CellFormat::default();
        fmt.borders.bottom = Edge::THIN;
        s.set(Pos::new(4, 4), Cell { formula: None, value: Value::Empty, fmt });
        assert_eq!(s.print_extent(), (5, 5), "罫線のあるセルが落ちた");
    }

    /// **表の右の縁を、隣の列の「左の罫線」として書いた帳票。**
    ///
    /// その1列を刷る範囲に数えると、紙が1枚増えます。国税庁の酒税の
    /// 総括表は5シート中4つがこの形でした(2026-08-31)。
    #[test]
    fn a_column_holding_only_a_left_border_is_not_printed() {
        let mut s = Sheet { name: "見本".into(), ..Default::default() };
        for r in 0..3 {
            let mut fmt = CellFormat::default();
            fmt.borders.right = Edge::THIN;
            s.set(Pos::new(r, 0), Cell {
                formula: None, value: Value::Text("あ".into()), fmt });
            // 右隣は、左の罫線だけを持つ空のセル
            let mut left_cell = CellFormat::default();
            left_cell.borders.left = Edge::THIN;
            s.set(Pos::new(r, 1), Cell { formula: None, value: Value::Empty, fmt: left_cell });
        }
        assert_eq!(s.print_extent(), (3, 1), "左の罫線だけの列を刷る範囲に数えた");
        // 上の罫線が付いたら、その列は縁ではないので数える
        let mut above = CellFormat::default();
        above.borders.left = Edge::THIN;
        above.borders.top = Edge::THIN;
        s.set(Pos::new(0, 1), Cell { formula: None, value: Value::Empty, fmt: above });
        assert_eq!(s.print_extent(), (3, 2), "縁ではない列まで落とした");
    }

    /// A merge whose top-left cell is printed is printed whole, though the
    /// rest of its cells are not in the file
    #[test]
    fn a_printed_merge_is_printed_whole() {
        let mut s = Sheet { name: "見本".into(), ..Default::default() };
        s.set(Pos::new(0, 0), Cell {
            formula: None, value: Value::Text("題".into()), fmt: Default::default() });
        s.merges.push((Pos::new(0, 0), Pos::new(1, 3)));
        // An empty merge adds nothing
        s.merges.push((Pos::new(5, 5), Pos::new(6, 8)));
        assert_eq!(s.print_extent(), (2, 4));
    }
}

#[cfg(test)]
mod r1c1_tests {

    use super::*;

    #[test]
    fn a1_and_r1c1_convert_both_ways() {
        let at = Pos::parse("E5").unwrap();
        // 相対・絶対・混在・範囲
        let f = "A1+$B$2*SUM(C3:D4)-E5";
        let r = formula_to_r1c1(f, at);
        assert_eq!(r, "R[-4]C[-4]+R2C2*SUM(R[-2]C[-2]:R[-1]C[-1])-RC", "{r}");
        assert_eq!(formula_from_r1c1(&r, at), "A1+$B$2*SUM(C3:D4)-E5");
        // 関数名 LOG10( と文字列は触らない
        let f2 = "LOG10(A1)&\"B2 のまま\"";
        let r2 = formula_to_r1c1(f2, at);
        assert_eq!(r2, "LOG10(R[-4]C[-4])&\"B2 のまま\"", "{r2}");
        assert_eq!(formula_from_r1c1(&r2, at), f2);
        // ROUND( の R は参照ではない
        assert_eq!(formula_from_r1c1("ROUND(R[1]C,2)", at), "ROUND(E6,2)");
        // 範囲の外に出る相対参照は #REF!
        assert_eq!(formula_from_r1c1("R[-9]C", at), "#REF!");
    }
}

#[cfg(test)]
mod merge_tests {
    use super::*;

    fn s_with(cells: &[(&str, &str)]) -> Sheet {
        let mut s = Sheet::new("試");
        for (p, v) in cells {
            s.set(Pos::parse(p).unwrap(), Cell::input(v));
        }
        s
    }

    fn p(s: &str) -> Pos {
        Pos::parse(s).unwrap()
    }

    #[test]
    fn merging_clears_all_but_the_top_left_and_keeps_formats() {
        let mut s = s_with(&[("A1", "題"), ("B1", "消える"), ("B2", "123")]);
        let mut c = s.get(p("B1")).cloned().unwrap();
        c.fmt.number_format = Some("@".into());
        s.set(p("B1"), c);
        let promoted = s.merge(p("A1"), p("B2"));
        assert!(!promoted, "左上に中身があるので移さない");
        assert_eq!(s.merges, vec![(p("A1"), p("B2"))]);
        assert_eq!(s.value(p("A1")), Value::Text("題".into()));
        assert!(s.value(p("B1")).is_empty(), "呑まれた中身は消える");
        assert!(s.value(p("B2")).is_empty());
        assert_eq!(
            s.get(p("B1")).unwrap().fmt.number_format.as_deref(),
            Some("@"),
            "書式は残る"
        );
    }

    #[test]
    fn the_first_content_moves_to_an_empty_top_left_with_its_format() {
        let mut s = s_with(&[("B1", "題")]);
        let mut c = s.get(p("B1")).cloned().unwrap();
        c.fmt.number_format = Some("@".into());
        s.set(p("B1"), c);
        let promoted = s.merge(p("A1"), p("C1"));
        assert!(promoted, "移したと言う(呼び側が言葉で言うため)");
        assert_eq!(s.value(p("A1")), Value::Text("題".into()));
        assert_eq!(
            s.get(p("A1")).unwrap().fmt.number_format.as_deref(),
            Some("@"),
            "値だけでなく書式ごと移る"
        );
        assert!(s.value(p("B1")).is_empty());
    }

    #[test]
    fn overlapping_merges_are_released_first_and_the_count_returned() {
        let mut s = s_with(&[]);
        s.merge(p("A1"), p("B2"));
        s.merge(p("B2"), p("C3")); // 重なる → 前のが外れる(入れ子は帳票を壊す)
        assert_eq!(s.merges, vec![(p("B2"), p("C3"))]);
        s.merge(p("E1"), p("F1"));
        assert_eq!(s.unmerge(p("A1"), p("Z9")), 2, "掛かる結合を数えて外す");
        assert!(s.merges.is_empty());
        // 向きが逆でも直す
        let mut s = s_with(&[]);
        s.merge(p("B2"), p("A1"));
        assert_eq!(s.merges, vec![(p("A1"), p("B2"))]);
    }
}

#[cfg(test)]
mod cell_basics {
    use super::*;

    #[test]
    fn a1_style_reads_and_writes() {
        for (s, r, c) in [("A1", 0, 0), ("B3", 2, 1), ("Z1", 0, 25),
                          ("AA1", 0, 26), ("AB10", 9, 27), ("$C$5", 4, 2)] {
            let p = Pos::parse(s).unwrap_or_else(|| panic!("{s} を読めない"));
            assert_eq!((p.row, p.col), (r, c), "{s}");
        }
        for s in ["A1", "B3", "Z1", "AA1", "AB10"] {
            assert_eq!(Pos::parse(s).unwrap().a1(), s);
        }
        assert!(Pos::parse("A0").is_none(), "0行は無い");
        assert!(Pos::parse("1A").is_none());
    }

    #[test]
    fn input_splits_into_formula_and_value() {
        assert_eq!(Cell::input("123").value, Value::Number(123.0));
        assert_eq!(Cell::input("1.5").value, Value::Number(1.5));
        assert_eq!(Cell::input("サンプル商事").value, Value::Text("サンプル商事".into()));
        assert_eq!(Cell::input("TRUE").value, Value::Bool(true));
        assert_eq!(Cell::input("=SUM(A1:A3)").formula.as_deref(), Some("SUM(A1:A3)"));
        assert!(Cell::input("  ").formula.is_none());
    }

    #[test]
    fn the_edit_box_shows_the_formula_again() {
        let mut c = Cell::input("=A1+1");
        c.value = Value::Number(42.0);
        assert_eq!(c.editable(), "=A1+1", "計算後も編集欄には式を出す");
        assert_eq!(c.value.display(), "42");
    }

    #[test]
    fn number_display_suits_office_work() {
        assert_eq!(Value::Number(1000.0).display(), "1000", "整数に .0 を付けない");
        assert_eq!(Value::Number(1.5).display(), "1.5");
        assert_eq!(Value::Empty.display(), "");
    }

    /// **手引きに書いた数の見え方を、そのまま試験にする**(2026-08-22)。
    ///
    /// `docs/ja/from-excel.adoc` の「数値の精度と入力の注意点」には、
    /// Excel と違う所を1行ずつ書いてあります。文書だけに書いてあると、
    /// 実装が動いたときに黙ってずれます。ここで留めます。
    ///
    /// 2026-09-03 に書き替えました。発注者「独自の判断でなくて、
    /// LibreOffice に合わせて。PDF の表示を合わせるのに必要です」。
    /// 下の答えは全部、LibreOffice に同じ式を打たせて写した物です。
    #[test]
    fn numbers_display_as_the_manual_says() {
        let d = |n: f64| Value::Number(n).display();

        // 「16桁の 4111111111111111 はそのまま出る」
        // (2^53 未満の整数は、桁数によらず整数のまま)
        assert_eq!(d(4111111111111111.0), "4111111111111111");
        // 2^53 を超える整数は指数の形になる
        assert_eq!(d(9999999999999999.0), "1E+016");
        assert_eq!(d(1e21), "1E+021");
        // 10 の指数が -15 より大きければ小数点の形のまま
        assert_eq!(d(1e-7), "0.0000001");
        // **有効数字15桁。** 16桁目から先は二進との変換で出る残りかす
        assert_eq!(d(0.1 + 0.2), "0.3");
        assert_eq!(d(1.1 - 1.0), "0.1");
        assert_eq!(d(1.0 / 3.0), "0.333333333333333");
        assert_eq!(d(4.1 - 4.0), "0.0999999999999996");
        // 論理値は TRUE / FALSE(大文字)
        assert_eq!(Value::Bool(true).display(), "TRUE");
        assert_eq!(Value::Bool(false).display(), "FALSE");
    }

    /// **書式の無いセルの数を、LibreOffice に打たせた答えと突き合わせる。**
    ///
    /// 発注者 2026-09-03「独自の判断でなくて、LibreOffice に合わせて。
    /// PDF の表示を合わせるのに必要です」。右の字は全部、同じ式を
    /// LibreOffice Calc に打たせて CSV に書かせた物を写しました。
    ///
    /// 境目を厚めに入れてあります。1E15 は小数点の形、1E16 は指数の形。
    /// 1E-14 は小数点の形、1E-15 は指数の形。ここがずれると、
    /// 大きい数と小さい数だけが静かに違う顔になります。
    #[test]
    fn plain_numbers_read_the_way_libreoffice_writes_them() {
        let d = |n: f64| Value::Number(n).display();
        for (n, expected) in [
            (0.0, "0"),
            (1.0 / 3.0 * 3.0, "1"),
            (1.1 - 1.0, "0.1"),
            (0.1 + 0.2, "0.3"),
            (4.1 - 4.0, "0.0999999999999996"),
            (1.0 / 49.0 * 49.0, "1"),
            (1.0 / 3.0, "0.333333333333333"),
            (2.0 / 3.0, "0.666666666666667"),
            (-2.0 / 3.0, "-0.666666666666667"),
            (100.1 - 100.0, "0.0999999999999943"),
            (1000000.0000000001, "1000000"),
            (1.0 / 3.0 * 10000000.0, "3333333.33333333"),
            // 2^53 未満の整数は、桁数によらず整数のまま
            (1e14, "100000000000000"),
            (1e15, "1000000000000000"),
            (1.5e15, "1500000000000000"),
            (1234567890123456.0, "1234567890123456"),
            // 2^53 を超えたら指数の形。指数は符号と3桁
            (9.99e15, "9.99E+015"),
            (1e16, "1E+016"),
            (1e20, "1E+020"),
            (-1.5e20, "-1.5E+020"),
            (1e100, "1E+100"),
            (123456789012345678.0, "1.23456789012346E+017"),
            // 小さい側の境目
            (1e-14, "0.00000000000001"),
            (1.5e-14, "0.000000000000015"),
            (1e-15, "1E-015"),
            (1.5e-15, "1.5E-015"),
            (9.99e-15, "9.99E-015"),
            (1e-20, "1E-020"),
            (1e-300, "1E-300"),
            (0.0001, "0.0001"),
            // log10 が境目で丸まる所(直さないと 100000000000000 と出ます)
            (99999999999999.9, "99999999999999.9"),
            (999999999999999.9, "1000000000000000"),
        ] {
            assert_eq!(d(n), expected, "{n:?} の見え方が LibreOffice と違います");
        }
    }

    /// **足し算と引き算で打ち消し合ったら、値そのものを 0 にする。**
    ///
    /// LibreOffice の `rtl::math::approxAdd` / `approxSub` と同じです。
    /// これが無いと `=1-0.9-0.1` に -2.78e-17 が残り、画面では 0 に見えるのに
    /// `=(1-0.9-0.1)=0` が FALSE になります。
    #[test]
    fn a_cancelling_subtraction_lands_on_zero() {
        let mut b = crate::Book::new();
        let formulas = [
            ("1-0.9-0.1", "0"),
            ("0.5-0.4-0.1", "0"),
            ("0.3-0.1-0.2", "0"),
            ("-0.5-0.4-0.1", "-1"),
            ("(1-0.9-0.1)=0", "TRUE"),
            // 打ち消し合わない引き算は、そのまま引く
            ("1.1-1", "0.1"),
            ("4.1-4", "0.0999999999999996"),
            // 別の数どうしは 0 にしない
            ("3-2", "1"),
            ("0.3-0.1", "0.2"),
        ];
        for (i, (f, _)) in formulas.iter().enumerate() {
            b.sheets[0].set(Pos::new(i as u32, 0), Cell {
                formula: Some(f.to_string()), ..Default::default() });
        }
        crate::calc::recalc_all(&mut b);
        for (i, (f, expected)) in formulas.iter().enumerate() {
            let v = b.sheets[0].get(Pos::new(i as u32, 0)).unwrap().value.display();
            assert_eq!(&v, expected, "={f} の答えが LibreOffice と違います");
        }
    }

    /// **指数の書き方を数として読む。** `=1.5E3` は 1500 です。
    /// Excel も LibreOffice も読みます。数の後ろにセル参照は来られないので、
    /// `=1E15` を「1 と セル E15」と取り違えることはありません。
    #[test]
    fn a_formula_reads_scientific_notation() {
        let mut b = crate::Book::new();
        let formulas = [("1.5E3", "1500"), ("1E15", "1000000000000000"),
                     ("1E-14", "0.00000000000001"), ("2E3+1", "2001"),
                     ("1E-11+1", "1.00000000001")];
        for (i, (f, _)) in formulas.iter().enumerate() {
            b.sheets[0].set(Pos::new(i as u32, 0), Cell {
                formula: Some(f.to_string()), ..Default::default() });
        }
        crate::calc::recalc_all(&mut b);
        for (i, (f, expected)) in formulas.iter().enumerate() {
            let v = b.sheets[0].get(Pos::new(i as u32, 0)).unwrap().value.display();
            assert_eq!(&v, expected, "={f} を数として読めていません");
        }
    }
}

#[cfg(test)]
mod rowcol_tests {
    use super::*;

    fn sheet() -> Sheet {
        let mut s = Sheet { name: "表".into(), ..Default::default() };
        for r in 0..3 {
            s.set(Pos { row: r, col: 0 }, Cell {
                formula: None, value: Value::Number(r as f64), fmt: Default::default() });
        }
        s
    }

    fn at(s: &Sheet, r: u32) -> Option<f64> {
        match s.get(Pos { row: r, col: 0 }).map(|c| c.value.clone()) {
            Some(Value::Number(n)) => Some(n),
            _ => None,
        }
    }

    #[test]
    fn inserting_a_row_pushes_down() {
        let mut s = sheet();
        s.insert_row(1);
        assert_eq!(at(&s, 0), Some(0.0));
        assert_eq!(at(&s, 1), None, "挿した行が空でない");
        assert_eq!(at(&s, 2), Some(1.0), "下がっていない");
        assert_eq!(at(&s, 3), Some(2.0));
    }

    #[test]
    fn deleting_a_row_closes_the_gap() {
        let mut s = sheet();
        s.remove_row(1);
        assert_eq!(at(&s, 0), Some(0.0));
        assert_eq!(at(&s, 1), Some(2.0), "詰まっていない");
        assert_eq!(at(&s, 2), None, "元の場所が残っている");
    }

    #[test]
    fn columns_move_the_same_way() {
        let mut s = Sheet { name: "表".into(), ..Default::default() };
        s.set(Pos { row: 0, col: 0 }, Cell {
            formula: None, value: Value::Text("左".into()), fmt: Default::default() });
        s.set(Pos { row: 0, col: 1 }, Cell {
            formula: None, value: Value::Text("右".into()), fmt: Default::default() });
        s.insert_col(1);
        assert!(s.get(Pos { row: 0, col: 1 }).is_none());
        assert_eq!(s.get(Pos { row: 0, col: 2 }).map(|c| c.value.clone()),
                   Some(Value::Text("右".into())));
        s.remove_col(0);
        assert_eq!(s.get(Pos { row: 0, col: 1 }).map(|c| c.value.clone()),
                   Some(Value::Text("右".into())));
    }

    #[test]
    fn borders_move_along() {
        // 帳票の枠が置き去りになると書類が壊れる
        let mut s = Sheet { name: "枠".into(), ..Default::default() };
        s.set(Pos { row: 1, col: 0 }, Cell {
            formula: None, value: Value::Empty,
            fmt: CellFormat { borders: Borders::ALL, ..Default::default() } });
        s.insert_row(0);
        assert!(s.get(Pos { row: 1, col: 0 }).is_none(), "元の場所に残っている");
        assert_eq!(s.get(Pos { row: 2, col: 0 }).map(|c| c.fmt.borders), Some(Borders::ALL));
    }

    #[test]
    fn duplicates_in_a_range_leave_the_cells_outside_it_alone() {
        // A1:B4 has a duplicate row; D1:D4 beside it and A5 below must not move
        let mut s = Sheet { name: "s".into(), ..Default::default() };
        for (r, (x, y)) in [("a", "1"), ("b", "2"), ("a", "1"), ("c", "3")].iter().enumerate() {
            s.set(Pos { row: r as u32, col: 0 }, Cell::input(x));
            s.set(Pos { row: r as u32, col: 1 }, Cell::input(y));
            s.set(Pos { row: r as u32, col: 3 }, Cell::input(&format!("side{r}")));
        }
        s.set(Pos { row: 4, col: 0 }, Cell::input("below"));
        let n = s.remove_duplicates_in_range(Pos { row: 0, col: 0 }, Pos { row: 3, col: 1 }, false, &[]);
        assert_eq!(n, 1);
        let at = |s: &Sheet, r: u32, c: u32| s.get(Pos { row: r, col: c }).map(|x| x.value.display()).unwrap_or_default();
        assert_eq!([at(&s, 0, 0), at(&s, 1, 0), at(&s, 2, 0), at(&s, 3, 0)], ["a", "b", "c", ""].map(String::from));
        assert_eq!([at(&s, 0, 3), at(&s, 2, 3), at(&s, 3, 3)], ["side0", "side2", "side3"].map(String::from));
        assert_eq!(at(&s, 4, 0), "below");
    }

    #[test]
    fn duplicates_compare_the_shown_text_as_euro_office_does() {
        let mut s = Sheet { name: "s".into(), ..Default::default() };
        let rows = ["x", "X", "y", "x", "x ", "1", "1", "", ""];
        for (r, x) in rows.iter().enumerate() {
            s.set(Pos { row: r as u32, col: 0 }, Cell::input(x));
        }
        // the text "1" next to the number 1
        s.set(Pos { row: 5, col: 0 }, Cell { value: Value::Number(1.0), ..Default::default() });
        s.set(Pos { row: 6, col: 0 }, Cell { value: Value::Text("1".into()), ..Default::default() });
        let n = s.remove_duplicates_in_range(Pos { row: 0, col: 0 }, Pos { row: 8, col: 0 }, false, &[]);
        // the second x, the text 1 and the second empty row go; "x " stays
        assert_eq!(n, 3);
    }

    #[test]
    fn an_empty_sheet_does_not_panic() {
        let mut s = Sheet { name: "空".into(), ..Default::default() };
        s.insert_row(0);
        s.remove_row(0);
        s.insert_col(0);
        s.remove_col(0);
        assert!(s.cells.is_empty());
    }
}

#[cfg(test)]
mod format_tests {
    use super::*;

    fn f(n: f64, code: &str) -> String {
        format_value(&Value::Number(n), Some(code), false)
    }

    /// The third section is for zero, and an empty section shows nothing
    /// (ECMA-376 18.8.31)
    #[test]
    fn a_zero_section_is_used_and_an_empty_section_hides_the_number() {
        assert_eq!(f(0.0, "#,##0;\\-#,##0;;"), "");
        assert_eq!(f(1234.0, "#,##0;\\-#,##0;;"), "1,234");
        assert_eq!(f(-5.0, "#,##0;\\-#,##0;;"), "-5");
        assert_eq!(f(0.0, "0;-0;\"zero\""), "zero");
        assert_eq!(f(0.0, "0;-0"), "0", "with two sections zero takes the first");
        assert_eq!(f(7.0, ";;;"), "");
        assert_eq!(f(-7.0, "0;;0"), "", "an empty negative section hides negatives");
        assert_eq!(f(1234.0, "General;General"), "1234");
        // The accounting format shows a zero as a dash, not as 0.00
        let acc = "_ \"¥\"* #,##0.00_ ;_ \"¥\"* \\-#,##0.00_ ;_ \"¥\"* \"-\"??_ ;_ @_ ";
        assert_eq!(f(0.0, acc), "¥-  ");
        assert_eq!(f(1234.5, acc), "¥1,234.50");
    }

    /// Fraction formats: the whole part, then the nearest fraction with a
    /// denominator of as many digits as there are places, or the fixed one
    #[test]
    fn fraction_formats() {
        assert_eq!(f(0.75, "# ?/?"), "3/4");
        assert_eq!(f(1.5, "# ?/?"), "1 1/2");
        assert_eq!(f(2.0, "# ?/?"), "2");
        #[allow(clippy::approx_constant)] // a fraction test input, not the constant
        let pi_like = 3.14159;
        assert_eq!(f(pi_like, "# ??/??"), "3 14/99");
        assert_eq!(f(0.3333, "# ?/?"), "1/3");
        assert_eq!(f(1.25, "?/?"), "5/4");
        assert_eq!(f(0.5, "# ?/8"), "4/8");
        assert_eq!(f(-0.75, "# ?/?"), "-3/4");
        // A slash in quotes is text
        assert_eq!(f(12.0, "0\"/月\""), "12/月");
    }

    #[test]
    fn leading_zero_format() {
        // **品番・会員番号・郵便番号の定番。** 2026-08-15 に種苗の会の
        // 注文書の見本を実機で見て、番号の欄が 0001 でなく 1 で並んで
        // いるので気づいた(#,##0.00 や ¥#,##0 は効いていたので
        // 書式そのものが動いていないようには見えなかった)
        assert_eq!(f(1.0, "0000"), "0001");
        assert_eq!(f(23.0, "0000"), "0023");
        assert_eq!(f(12345.0, "0000"), "12345", "桁が多いときは切らない");
        assert_eq!(f(7.0, "000000"), "000007", "郵便番号の桁");
        // 詰めるのは桁区切りの前(Excel も 00,000 で 1234 → 01,234)
        assert_eq!(f(1234.0, "00,000"), "01,234");
        // # は詰めない。既に効いていた書式を壊していないこと
        assert_eq!(f(1.0, "#,##0"), "1");
        assert_eq!(f(360.0, "¥#,##0"), "¥360");
        assert_eq!(f(1234.5, "#,##0.00"), "1,234.50");
        assert_eq!(f(0.0, "0000"), "0000");
    }

    #[test]
    fn exponent_and_text_formats() {
        assert_eq!(f(12345.0, "0.00E+00"), "1.23E+04");
        assert_eq!(f(0.00123, "0.00E+00"), "1.23E-03");
        assert_eq!(f(-4500.0, "0.00E+00"), "-4.50E+03");
        assert_eq!(f(0.0, "0.00E+00"), "0.00E+00");
        assert_eq!(f(1234.5, "@"), "1234.5", "テキスト形式は素のまま");
    }

    #[test]
    fn thousands_separator() {
        assert_eq!(f(1234567.0, "#,##0"), "1,234,567");
        assert_eq!(f(0.0, "#,##0"), "0");
        assert_eq!(f(999.0, "#,##0"), "999");
    }

    #[test]
    fn decimal_format() {
        // 見たいのは「桁を落として丸める」ことだけ。**3.14159 と書かない** —
        // clippy が π の近似と見て撥ねる(approx_constant)。数に意味は無いので
        // 別の数にする。3桁目で切り下がる同じ場合を見ている
        assert_eq!(f(1.23456, "0.00"), "1.23");
        assert_eq!(f(3.0, "0.00"), "3.00");
        assert_eq!(f(1234.5, "#,##0.0"), "1,234.5");
    }

    #[test]
    fn percent_format() {
        assert_eq!(f(0.25, "0%"), "25%");
        assert_eq!(f(0.1234, "0.00%"), "12.34%");
    }

    #[test]
    fn escaped_and_quoted_symbols_are_text() {
        // ECMA-376 18.8.31: a `\` or a quoted string shows the characters as they are
        assert_eq!(f(300.0, "0\\%"), "300%");
        assert_eq!(f(300.0, "0\"%\""), "300%");
        assert_eq!(f(0.25, "0%"), "25%");
        assert_eq!(f(5.0, "0\"E+\""), "5E+");
        assert_eq!(f(5.0, "0\\E\\+"), "5E+");
        assert_eq!(f(12.0, "0\".\""), "12.");
        assert_eq!(f(12.0, "0\\."), "12.");
        assert_eq!(f(7.0, "\"0\"0"), "07");
        assert_eq!(f(1234.0, "#,##0\\,"), "1,234,");
    }

    #[test]
    fn a_custom_general_code_is_general() {
        // LibreOffice writes numFmtId 164 with formatCode="General"; it showed `General80`
        assert_eq!(f(80.0, "General"), "80");
        assert_eq!(f(0.5, "general"), "0.5");
        assert_eq!(f(1234.5, "[$-409]General"), "1234.5");
    }

    #[test]
    fn currency_format() {
        assert_eq!(f(1200.0, "¥#,##0"), "¥1,200");
    }

    #[test]
    fn negative_numbers() {
        assert_eq!(f(-1234.0, "#,##0"), "-1,234");
        assert_eq!(f(-0.5, "0%"), "-50%");
    }

    #[test]
    fn with_no_format_the_value_shows_as_is() {
        assert_eq!(format_value(&Value::Number(1234.0), None, false), "1234");
    }

    #[test]
    fn non_numbers_are_left_alone() {
        assert_eq!(format_value(&Value::Text("品名".into()), Some("#,##0"), false), "品名");
        assert_eq!(format_value(&Value::Error("#DIV/0!".into()), Some("0%"), false), "#DIV/0!");
    }
}

#[cfg(test)]
mod ref_tests {
    use super::*;

    #[test]
    fn refs_below_an_inserted_row_move_down() {
        assert_eq!(shift_refs("=A5+B6", 2, 1, true), "=A6+B7");
    }

    #[test]
    fn rows_above_an_inserted_row_stay() {
        assert_eq!(shift_refs("=A1+A2", 5, 1, true), "=A1+A2");
    }

    #[test]
    fn rows_below_a_deleted_row_move_up() {
        assert_eq!(shift_refs("=A5", 2, -1, true), "=A4");
    }

    #[test]
    fn a_ref_to_a_deleted_row_becomes_a_ref_error() {
        // 黙って隣のセルを指すより、壊れたと言う方がよい
        assert_eq!(shift_refs("=A3+B1", 2, -1, true), "=#REF!+B1");
    }

    #[test]
    fn absolute_refs_keep_their_shape() {
        // 利用者が書いた $ を勝手に消さない
        assert_eq!(shift_refs("=$A$5", 2, 1, true), "=$A$6");
        assert_eq!(shift_refs("=$A5", 2, 1, true), "=$A6");
    }

    #[test]
    fn column_insert_and_delete_work_too() {
        assert_eq!(shift_refs("=C1+A1", 1, 1, false), "=D1+A1");
        assert_eq!(shift_refs("=C1", 1, -1, false), "=B1");
    }

    #[test]
    fn a_function_name_is_not_mistaken_for_a_ref() {
        assert_eq!(shift_refs("=SUM(A5:A9)", 2, 1, true), "=SUM(A6:A10)");
        assert_eq!(shift_refs("=IF(A5>0,1,0)", 2, 1, true), "=IF(A6>0,1,0)");
    }

    #[test]
    fn inside_a_string_is_left_alone() {
        assert_eq!(shift_refs(r#"="A5は合計"&A5"#, 2, 1, true), r#"="A5は合計"&A6"#);
    }

    #[test]
    fn a_formula_of_numbers_only_does_not_change() {
        assert_eq!(shift_refs("=1+2*3", 0, 1, true), "=1+2*3");
    }
}

#[cfg(test)]
mod rowcol_formula_tests {
    use super::*;

    fn sheet() -> Sheet {
        let mut s = Sheet { name: "帳票".into(), ..Default::default() };
        for r in 0..3 {
            s.set(Pos { row: r, col: 0 }, Cell {
                formula: None, value: Value::Number((r + 1) as f64), fmt: Default::default() });
        }
        // A4 = SUM(A1:A3)
        s.set(Pos { row: 3, col: 0 }, Cell {
            formula: Some("=SUM(A1:A3)".into()), value: Value::Empty, fmt: Default::default() });
        s
    }

    fn f(s: &Sheet, r: u32) -> Option<String> {
        s.get(Pos { row: r, col: 0 }).and_then(|c| c.formula.clone())
    }

    #[test]
    fn inserting_a_row_stretches_formula_refs() {
        // これを直さないと、行を挿した瞬間に合計が合わなくなる
        let mut s = sheet();
        s.insert_row(1);
        assert_eq!(f(&s, 4).as_deref(), Some("=SUM(A1:A4)"), "参照が伸びていない");
    }

    #[test]
    fn deleting_a_row_shrinks_formula_refs() {
        let mut s = sheet();
        s.remove_row(1);
        assert_eq!(f(&s, 2).as_deref(), Some("=SUM(A1:A2)"), "参照が縮んでいない");
    }

    #[test]
    fn deleting_the_target_yields_a_ref_error() {
        let mut s = Sheet { name: "表".into(), ..Default::default() };
        s.set(Pos { row: 0, col: 0 }, Cell {
            formula: Some("=A3".into()), value: Value::Empty, fmt: Default::default() });
        s.remove_row(2);
        assert_eq!(f(&s, 0).as_deref(), Some("=#REF!"), "壊れたのに黙って別のセルを指した");
    }
}

#[cfg(test)]
mod col_formula_tests {
    use super::*;

    #[test]
    fn inserting_or_deleting_columns_fixes_formulas() {
        let mut s = Sheet { name: "表".into(), ..Default::default() };
        s.set(Pos { row: 0, col: 3 }, Cell {
            formula: Some("=B1+C1".into()), value: Value::Empty, fmt: Default::default() });
        s.insert_col(1);
        assert_eq!(s.get(Pos { row: 0, col: 4 }).and_then(|c| c.formula.clone()).as_deref(),
                   Some("=C1+D1"), "列を挿しても参照が動いていない");
        s.remove_col(1);
        assert_eq!(s.get(Pos { row: 0, col: 3 }).and_then(|c| c.formula.clone()).as_deref(),
                   Some("=B1+C1"), "列を抜いても参照が戻っていない");
    }
}

#[cfg(test)]
mod sort_tests {
    use super::*;

    fn table(rows: &[(&str, f64)], header: bool) -> Sheet {
        let mut s = Sheet { name: "表".into(), ..Default::default() };
        let mut r = 0u32;
        if header {
            s.set(Pos { row: 0, col: 0 }, Cell {
                formula: None, value: Value::Text("品名".into()), fmt: Default::default() });
            s.set(Pos { row: 0, col: 1 }, Cell {
                formula: None, value: Value::Text("金額".into()), fmt: Default::default() });
            r = 1;
        }
        for (name, n) in rows {
            s.set(Pos { row: r, col: 0 }, Cell {
                formula: None, value: Value::Text((*name).into()), fmt: Default::default() });
            s.set(Pos { row: r, col: 1 }, Cell {
                formula: None, value: Value::Number(*n), fmt: Default::default() });
            r += 1;
        }
        s
    }

    fn col0(s: &Sheet, r: u32) -> String {
        s.get(Pos { row: r, col: 0 }).map(|c| c.value.display()).unwrap_or_default()
    }

    #[test]
    fn can_sort_numerically() {
        let mut s = table(&[("丙", 300.0), ("甲", 100.0), ("乙", 200.0)], false);
        s.sort_by_column(1, true, false);
        assert_eq!(col0(&s, 0), "甲");
        assert_eq!(col0(&s, 2), "丙");
    }

    #[test]
    fn the_header_row_stays() {
        // 帳票の並べ替えで見出しが混ざるのは事故
        let mut s = table(&[("丙", 300.0), ("甲", 100.0)], true);
        s.sort_by_column(1, true, true);
        assert_eq!(col0(&s, 0), "品名", "見出しが並べ替えに巻き込まれた");
        assert_eq!(col0(&s, 1), "甲");
    }

    #[test]
    fn a_whole_row_moves() {
        // 選んだ列だけ動かすと、隣の列との対応が壊れて静かに嘘の表になる
        let mut s = table(&[("丙", 300.0), ("甲", 100.0)], false);
        s.sort_by_column(1, true, false);
        let amount = |r: u32| s.get(Pos { row: r, col: 1 }).map(|c| c.value.clone());
        assert_eq!(col0(&s, 0), "甲");
        assert_eq!(amount(0), Some(Value::Number(100.0)), "名前と金額の対応が壊れた");
    }

    #[test]
    fn can_sort_descending_too() {
        let mut s = table(&[("甲", 100.0), ("丙", 300.0)], false);
        s.sort_by_column(1, false, false);
        assert_eq!(col0(&s, 0), "丙");
    }

    #[test]
    fn blanks_sort_last() {
        let mut s = table(&[("甲", 100.0)], false);
        s.set(Pos { row: 1, col: 0 }, Cell {
            formula: None, value: Value::Text("空欄".into()), fmt: Default::default() });
        s.sort_by_column(1, true, false);
        assert_eq!(col0(&s, 0), "甲", "空が先に来た");
    }

    #[test]
    fn data_bar_and_colour_scale_use_their_scale() {
        use crate::{CondKind, CondRule};
        let mut s = Sheet::new("試");
        for (i, v) in ["10", "20", "30"].iter().enumerate() {
            s.set(Pos::new(i as u32, 0), Cell::input(v));
        }
        let rule = CondRule {
            range: (Pos::new(0, 0), Pos::new(2, 0)),
            kind: CondKind::Bar("638EC6".into()),
            look: CondLook::default(),
        };
        let aux = rule.aux(&s);
        assert_eq!(aux.min, 10.0);
        assert_eq!(aux.max, 30.0);
        let t = rule.scalar(Pos::new(1, 0), &Value::Number(20.0), &aux).unwrap();
        assert!((t - 0.5).abs() < 1e-9, "真ん中が 0.5 でない: {t}");
        // 範囲の外は None
        assert!(rule.scalar(Pos::new(9, 9), &Value::Number(20.0), &aux).is_none());
        // スケールの色: 両端は端の色、真ん中は中間色
        let sc = CondRule {
            range: (Pos::new(0, 0), Pos::new(2, 0)),
            kind: CondKind::Scale("FF0000".into(), Some("FFFF00".into()), "00FF00".into()),
            look: CondLook::default(),
        };
        assert_eq!(sc.scale_color(0.0).unwrap(), "FF0000");
        assert_eq!(sc.scale_color(0.5).unwrap(), "FFFF00");
        assert_eq!(sc.scale_color(1.0).unwrap(), "00FF00");
    }

    #[test]
    fn coloured_rows_can_be_gathered_on_top() {
        let mut s = table(&[("甲", 100.0), ("乙", 200.0), ("丙", 300.0)], true);
        // 「丙」の行(row 3)のキー列に塗り
        let p = Pos { row: 3, col: 0 };
        let mut c = s.cells.get(&p).cloned().unwrap();
        c.fmt.fill = Some("FFFF00".into());
        s.cells.insert(p, c);
        s.sort_color_top(0, true, "FFFF00", true);
        assert_eq!(col0(&s, 0), "品名", "見出しが動いた");
        assert_eq!(col0(&s, 1), "丙", "色の行が上に来ない");
        assert_eq!(col0(&s, 2), "甲", "残りの順が崩れた");
        assert_eq!(col0(&s, 3), "乙");
    }

    #[test]
    fn duplicate_rows_can_be_dropped() {
        let mut s = table(&[("甲", 100.0), ("甲", 100.0), ("乙", 200.0)], false);
        let n = s.remove_duplicate_rows(false);
        assert_eq!(n, 1, "落とした件数が違う");
        assert_eq!(col0(&s, 0), "甲");
        assert_eq!(col0(&s, 1), "乙");
        assert_eq!(col0(&s, 2), "", "詰まっていない");
    }

    #[test]
    fn rows_that_move_up_after_removing_duplicates_keep_their_formulas_right() {
        let mut s = table(&[("甲", 100.0), ("甲", 100.0), ("乙", 200.0)], false);
        // C3 = B3 * 2 sits in the row that moves up to row 2
        s.cells.insert(Pos::new(2, 2), Cell { formula: Some("B3*2".into()), ..Default::default() });
        assert_eq!(s.remove_duplicate_rows(false), 1);
        assert_eq!(s.cells.get(&Pos::new(1, 2)).and_then(|c| c.formula.clone()).as_deref(), Some("B2*2"));
    }

    #[test]
    fn a_sort_leaves_the_rows_a_filter_hides_where_they_are() {
        let mut s = table(&[("丙", 3.0), ("乙", 2.0), ("甲", 1.0), ("丁", 4.0)], false);
        s.filter_hidden.insert(1);
        s.sort_by_column(0, true, false);
        assert_eq!(col0(&s, 1), "乙", "the hidden row moved");
        assert_eq!([col0(&s, 0), col0(&s, 2), col0(&s, 3)], ["丁", "丙", "甲"].map(String::from));
    }

    #[test]
    fn a_sort_leaves_the_rows_the_user_hides_where_they_are_and_blanks_go_last_down_too() {
        // Euro-Office, seen on 2026-12-23: the hidden row keeps its place; in a descending sort
        // an empty cell goes last, not first
        let mut s = table(&[("丙", 3.0), ("乙", 2.0), ("甲", 1.0), ("丁", 4.0)], false);
        s.row_hidden.insert(1);
        s.sort_region(Pos::new(0, 0), Pos::new(4, 1), &[(0, false)], false, false, false, false);
        assert_eq!(col0(&s, 1), "乙", "the hidden row moved");
        assert_eq!([col0(&s, 0), col0(&s, 2), col0(&s, 3)], ["甲", "丙", "丁"].map(String::from));
        assert_eq!(col0(&s, 4), "", "the empty row did not go last");
    }

    #[test]
    fn the_header_row_is_not_counted_as_duplicate() {
        let mut s = table(&[("品名", 0.0)], true);
        assert_eq!(s.remove_duplicate_rows(true), 0);
        assert_eq!(col0(&s, 0), "品名");
    }

    #[test]
    fn an_empty_sheet_does_not_panic() {
        let mut s = Sheet { name: "空".into(), ..Default::default() };
        s.sort_by_column(0, true, true);
        assert_eq!(s.remove_duplicate_rows(true), 0);
    }
}

#[cfg(test)]
mod cellshift_tests {
    use super::*;

    fn s3() -> Sheet {
        let mut s = Sheet::new("表");
        s.set(Pos::parse("A1").unwrap(), Cell::input("1"));
        s.set(Pos::parse("A2").unwrap(), Cell::input("2"));
        s.set(Pos::parse("B1").unwrap(), Cell::input("=A2*10"));
        s
    }

    #[test]
    fn shifting_down_moves_refs_along() {
        let mut s = s3();
        // A1 の場所に1セル挿入(A列だけ下へ)
        s.insert_cells(Pos::parse("A1").unwrap(), Pos::parse("A1").unwrap(), false).unwrap();
        assert!(s.get(Pos::parse("A1").unwrap()).is_none(), "挿した場所が空でない");
        assert_eq!(s.value(Pos::parse("A2").unwrap()), Value::Number(1.0));
        assert_eq!(s.value(Pos::parse("A3").unwrap()), Value::Number(2.0));
        // B1 は動かないが、指していた A2 は A3 へ動いた
        assert_eq!(
            s.get(Pos::parse("B1").unwrap()).and_then(|c| c.formula.clone()).as_deref(),
            Some("A3*10"),
            "動いたセルへの参照が付いて動いていない"
        );
    }

    #[test]
    fn shifting_right_moves_only_that_row() {
        let mut s = s3();
        s.insert_cells(Pos::parse("A1").unwrap(), Pos::parse("A1").unwrap(), true).unwrap();
        assert_eq!(s.value(Pos::parse("B1").unwrap()), Value::Number(1.0), "右へ動いていない");
        // 2行目は帯の外。動かない
        assert_eq!(s.value(Pos::parse("A2").unwrap()), Value::Number(2.0));
        // 元の B1 の式は C1 へ動き、A2 への参照はそのまま
        assert_eq!(
            s.get(Pos::parse("C1").unwrap()).and_then(|c| c.formula.clone()).as_deref(),
            Some("A2*10")
        );
    }

    #[test]
    fn shifting_up_turns_lost_refs_into_ref_error() {
        let mut s = s3();
        // A1 を削除して上へ詰める → A2(=1)ではなく元A1が消え、A2の中身が A1 へ
        s.delete_cells(Pos::parse("A1").unwrap(), Pos::parse("A1").unwrap(), false).unwrap();
        assert_eq!(s.value(Pos::parse("A1").unwrap()), Value::Number(2.0), "詰まっていない");
        // B1 が指していた A2 は A1 へ動いた
        assert_eq!(
            s.get(Pos::parse("B1").unwrap()).and_then(|c| c.formula.clone()).as_deref(),
            Some("A1*10")
        );
        // こんどは参照先そのものを消す
        let mut s2 = s3();
        s2.delete_cells(Pos::parse("A2").unwrap(), Pos::parse("A2").unwrap(), false).unwrap();
        assert_eq!(
            s2.get(Pos::parse("B1").unwrap()).and_then(|c| c.formula.clone()).as_deref(),
            Some("#REF!*10"),
            "消えた参照が黙って別のセルを指した"
        );
    }

    #[test]
    fn a_merge_across_the_band_is_refused() {
        let mut s = s3();
        s.merges.push((Pos::parse("A1").unwrap(), Pos::parse("B1").unwrap()));
        let r = s.insert_cells(Pos::parse("A1").unwrap(), Pos::parse("A1").unwrap(), false);
        assert!(r.is_err(), "結合をまたぐシフトを黙って通した");
    }
}

#[cfg(test)]
mod offset_tests {
    use super::*;

    #[test]
    fn relative_refs_all_shift() {
        assert_eq!(offset_refs("=A1+B2", 1, 0), "=A2+B3");
        assert_eq!(offset_refs("=SUM(A1:A3)", 2, 0), "=SUM(A3:A5)");
    }

    #[test]
    fn the_locked_side_stays_put() {
        assert_eq!(offset_refs("=$A$1+A1", 1, 1), "=$A$1+B2");
        assert_eq!(offset_refs("=A$1", 3, 0), "=A$1", "行を固定したのに動いた");
        assert_eq!(offset_refs("=$A1", 0, 3), "=$A1", "列を固定したのに動いた");
    }

    #[test]
    fn off_the_sheet_becomes_a_ref_error() {
        assert_eq!(offset_refs("=A1", -1, 0), "=#REF!");
    }

    #[test]
    fn strings_and_function_names_are_left_alone() {
        assert_eq!(offset_refs(r#"="A1"&A1"#, 1, 0), r#"="A1"&A2"#);
        assert_eq!(offset_refs("=SUM(A1)", 1, 0), "=SUM(A2)");
    }
}

#[cfg(test)]
mod validation_tests {
    use super::*;

    #[test]
    fn a_literal_option_list_splits() {
        let v = Validation::list(
            (Pos::new(1, 1), Pos::new(9, 1)),
            r#""甲, 乙,丙""#.into(),
        );
        let s = Sheet::default();
        assert_eq!(v.options(&s), vec!["甲", "乙", "丙"], "空白ごと候補にした");
        assert!(v.contains(Pos::new(5, 1)));
        assert!(!v.contains(Pos::new(5, 2)));
    }

    #[test]
    fn range_options_come_from_the_sheet_values() {
        let mut s = Sheet::default();
        for (r, t) in [(1, "東京"), (2, "大阪"), (3, "東京"), (4, "")] {
            s.set(Pos::new(r, 3), Cell::input(t));
        }
        let v = Validation::list(
            (Pos::new(0, 0), Pos::new(0, 0)),
            "$D$2:$D$5".into(),
        );
        assert_eq!(v.options(&s), vec!["東京", "大阪"], "重複と空欄が候補に入った");
        // 解決できない参照は空(制限なしと扱う側の約束)
        let alien = Validation::list(
            (Pos::new(0, 0), Pos::new(0, 0)),
            "Sheet2!$A$1:$A$3".into(),
        );
        assert!(alien.options(&s).is_empty());
    }

    #[test]
    fn header_group_splits_and_joins() {
        let (l, c, r) = hf_split("&L左&C中&R右");
        assert_eq!((l.as_str(), c.as_str(), r.as_str()), ("左", "中", "右"));
        // 印なしは中(xlsx の慣わし)
        assert_eq!(hf_split("題").1, "題");
        assert_eq!(hf_join("", "月次", "&P / &N"), "&C月次&R&P / &N");
        assert_eq!(hf_join("", "", ""), "");
    }

    #[test]
    fn position_based_rules_can_be_looked_up() {
        let mut s = Sheet::default();
        s.validations.push(Validation::list(
            (Pos::new(1, 1), Pos::new(3, 1)),
            r#""a,b""#.into(),
        ));
        assert!(s.validation_at(Pos::new(2, 1)).is_some());
        assert!(s.validation_at(Pos::new(2, 2)).is_none());
    }

    #[test]
    fn an_unreadable_number_rule_blocks_nothing() {
        // 式がセル参照の整数規則 — 判定できないので、文字を打っても止めない
        // (読めない規則で入力を止めない方針。実物の xlsx にはよくある形)
        let s = Sheet::default();
        let mut v = Validation::list((Pos::new(0, 0), Pos::new(0, 0)), "$D$1".into());
        v.kind = "whole".into();
        v.op = "greaterThan".into();
        assert!(v.passes(&s, "abc"), "判定できない規則が文字を堰き止めた");
        assert!(v.passes(&s, "5"));
        // 式が数なら判定できる — 文字はちゃんと止める
        v.formula = "0".into();
        assert!(!v.passes(&s, "abc"));
        assert!(v.passes(&s, "5"));
        assert!(!v.passes(&s, "-1"));
    }
}


#[cfg(test)]
mod shape_tests {
    use super::*;

    #[test]
    fn borders_print_as_wide_as_excel_prints_them() {
        // measured on Excel's PDFs (2026-09-24): thin 1pt, medium 2pt and
        // thick 3pt at 100%, scaled with the page; a hairline stays 0.12pt
        assert_eq!(BStyle::Thin.print_pt(1.0), 1.0);
        assert!((BStyle::Thin.print_pt(0.98) - 0.98).abs() < 1e-6);
        assert!((BStyle::Medium.print_pt(0.62) - 1.24).abs() < 1e-6);
        assert!((BStyle::Thick.print_pt(0.62) - 1.86).abs() < 1e-6);
        assert_eq!(BStyle::Hair.print_pt(0.5), 0.12);
        assert_eq!((BStyle::Dotted.print_pt(0.5), BStyle::MediumDashed.print_pt(0.5)), (0.5, 1.0));
        assert_eq!((BStyle::Dashed.print_dashes(), BStyle::Thin.print_dashes().len()), (&[3.0, 1.0][..], 0));
    }

    #[test]
        fn a_dashed_line_is_dashed_in_the_svg() {
        // sysDash is 3 widths on, 1 off (ECMA-376 20.1.10.49); 0.75pt = 1px
        let sh = SheetShape {
            width_px: 200.0,
            height_px: 100.0,
            kind: "rect".into(),
            line: Some("BCBCBC".into()),
            line_w: 0.75,
            dash: Some("sysDash".into()),
            ..Default::default()
        };
        let svg = sh.to_svg();
        assert!(svg.contains(r#"stroke-dasharray="3.00 1.00""#), "{svg}");
        assert_eq!(dash_units("dashDot"), Some(vec![4.0, 3.0, 1.0, 3.0]));
        assert_eq!(dash_units("solid"), None);
    }

    /// The numbers of the `<line>` element of a shape's SVG: x1, y1, x2, y2
    fn line_ends(sh: &SheetShape) -> [f32; 4] {
        let svg = sh.to_svg();
        let at = svg.find("<line ").unwrap_or_else(|| panic!("{svg}"));
        let el = &svg[at..svg[at..].find("/>").unwrap() + at];
        let get = |k: &str| -> f32 {
            let i = el.find(&format!(" {k}=\"")).unwrap() + k.len() + 3;
            el[i..].split('"').next().unwrap().parse().unwrap()
        };
        [get("x1"), get("y1"), get("x2"), get("y2")]
    }

    /// A straight line shape is drawn exactly between its end points: a level line is level
    /// even when its box is thinner than the 4 px floor of the canvas, and an upright one is
    /// upright. The end points are the real box (no inset), centred in the floored canvas
    #[test]
    fn a_line_shape_is_drawn_between_its_end_points() {
        let line = |w: f32, h: f32| SheetShape {
            width_px: w,
            height_px: h,
            kind: "line".into(),
            line: Some("000000".into()),
            line_w: 0.75,
            ..Default::default()
        };
        let [x1, y1, x2, y2] = line_ends(&line(330.0, 0.001));
        assert!((y1 - y2).abs() < 0.01, "a level line is tilted: {y1} {y2}");
        assert_eq!((x2 - x1, x1), (330.0, 0.0));
        let [x1, y1, x2, y2] = line_ends(&line(0.0, 120.0));
        assert_eq!(x1, x2, "an upright line is tilted");
        assert_eq!(y2 - y1, 120.0);
        // A diagonal keeps its full extent; the pen's half width is outside the box
        let [x1, y1, x2, y2] = line_ends(&line(80.0, 40.0));
        assert_eq!([x1, y1, x2, y2], [0.0, 0.0, 80.0, 40.0]);
        assert!(line(80.0, 40.0).pad() >= 1.0);
        // A flip turns the box about its centre, so the end points stay in the canvas
        let mut f = line(80.0, 40.0);
        f.flip_v = true;
        assert_eq!(line_ends(&f), [0.0, 0.0, 80.0, 40.0]);
        assert!(f.to_svg().contains("scale(1 -1)"));
        f.flip_h = true;
        assert!(f.to_svg().contains("scale(-1 -1)"));
    }

    /// A path with no fill is an open line (a line of a chart): it is not closed back to
    /// its first point; a filled path is closed
    #[test]
    fn an_unfilled_path_is_not_closed_in_the_svg() {
        let pts = |v: &[(f32, f32)]| v.iter().map(|&at| PathPoint { at, ..Default::default() }).collect::<Vec<_>>();
        let mut sh = SheetShape {
            width_px: 100.0,
            height_px: 50.0,
            kind: "path".into(),
            line: Some("4472C4".into()),
            points: pts(&[(0.0, 1.0), (0.5, 0.0), (1.0, 0.5)]),
            ..Default::default()
        };
        assert!(!sh.to_svg().contains('Z'), "{}", sh.to_svg());
        sh.fill = Some("ED7D31".into());
        assert!(sh.to_svg().contains('Z'));
    }

    #[test]
    fn shape_svg_carries_size_and_colour() {
        let sh = SheetShape {
            at: Pos::new(0, 0),
            width_px: 200.0,
            height_px: 100.0,
            kind: "ellipse".into(),
            fill: Some("FFF2CC".into()),
            line: Some("1B6E3C".into()),
            ..Default::default()
        };
        let svg = sh.to_svg();
        assert!(svg.contains(r#"width="200""#), "{svg}");
        assert!(svg.contains("#FFF2CC") && svg.contains("#1B6E3C"));
        assert!(svg.contains("<ellipse"));
        // 知らない種類は四角で描く(黙って消さない)。
        // **例に使う名前は「まだ描けない物」でなければならない** —
        // hexagon はここの例だったが 2026-08-13 に、cube も定義データ
        // (187種)で描けるようになった
        let unknown = SheetShape { kind: "nonesuch".into(), ..sh };
        assert!(!can_draw("nonesuch"), "例に使った形が描けるようになっている");
        assert!(unknown.to_svg().contains("<rect"));
    }
}

#[cfg(test)]
mod valign_tests {
    use super::*;

    #[test]
    fn vertical_distributed_align_round_trips() {
        // **`_ => Bottom` に落ちていた。** 日銀の統計表が使っており、
        // 畳むと保存で消える(2026-08-10)
        assert_eq!(VAlign::from_xlsx("distributed"), VAlign::Distribute);
        assert_eq!(VAlign::Distribute.as_xlsx(), Some("distributed"));
        // 既定(下)は書かない — 触っていない帳票に差分を出さないため
        assert_eq!(VAlign::from_xlsx("bottom"), VAlign::Bottom);
        assert_eq!(VAlign::Bottom.as_xlsx(), None);
    }

    #[test]
    fn an_unknown_vertical_align_falls_to_bottom() {
        // `justify` は実物 31 枚に出ないので変種を作っていない。
        // **出てから足す** — その判断ごと押さえておく
        assert_eq!(VAlign::from_xlsx("justify"), VAlign::Bottom);
        assert_eq!(VAlign::from_xlsx("なにか"), VAlign::Bottom);
    }
}

#[cfg(test)]
mod input_fmt_tests {
    use super::*;

    #[test]
    fn formulas_returning_dates_suggest_a_date_format() {
        // **値は合っていても、形式が無いと画面に通し番号が出る。**
        // =DATE(2026,8,10) は 46244(2026-08-10 に ironcalc と突き合わせて判明)
        for f in ["=DATE(2026,8,10)", "=TODAY()", "=EOMONTH(A1,0)", "=today()"] {
            assert_eq!(Cell::date_format_of(f), Some("yyyy/m/d"), "{f}");
        }
        assert_eq!(Cell::date_format_of("=NOW()"), Some("yyyy/m/d h:mm"));
        assert_eq!(Cell::date_format_of("=TIME(9,30,0)"), Some("h:mm"));
    }

    #[test]
    fn no_date_format_for_functions_returning_numbers() {
        // **年 2026 に日付の形式を付けると 1905年7月18日 になる。**
        // 日付の関数だからと一括りにしない
        for f in ["=YEAR(TODAY())", "=MONTH(A1)", "=DAY(A1)", "=WEEKDAY(A1)", "=DATEDIF(A1,A2,\"D\")"] {
            assert_eq!(Cell::date_format_of(f), None, "{f}");
        }
        // 括弧が続かないなら関数ではない
        assert_eq!(Cell::date_format_of("=DATE"), None);
        assert_eq!(Cell::date_format_of("=A1+1"), None);
        assert_eq!(Cell::date_format_of("普通の字"), None);
    }
}

#[cfg(test)]
mod bracket_tests {
    use super::*;

    fn f(n: f64, code: &str) -> String {
        format_value(&Value::Number(n), Some(code), false)
    }

    /// **角かっこを画面に出さない。** 前は読み飛ばしておらず、
    /// `[Red]46,240` や `[$-446240` がそのまま出ていた
    /// (2026-08-10。実物26枚のうち4枚がこの形の書式を持っていた)
    #[test]
    fn square_brackets_do_not_show() {
        for (n, code) in [
            (1234.0, "[Red]#,##0"),
            (1234.0, "[赤]#,##0"),
            (46240.0, "[$-409]mmmm yyyy"),
            (46240.0, "[$-411]yyyy/m/d"),
        ] {
            let got = f(n, code);
            assert!(!got.contains('['), "{code} → {got}");
            assert!(!got.contains(']'), "{code} → {got}");
        }
    }

    /// **Excel は通貨記号を引用符で書く。** `"¥"#,##0` の `"` で切っていて、
    /// 円記号を丸ごと落としていた — 実物の会計書式がこの形
    #[test]
    fn quoted_currency_signs_are_kept() {
        assert_eq!(f(1234.0, r##""¥"#,##0"##), "¥1,234");
        // 角かっこの中に記号を書く形(こちらも Excel の綴り)
        assert_eq!(f(1234.0, "[$¥-411]#,##0"), "¥1,234");
        assert_eq!(f(1234.0, "[$€-407]#,##0"), "€1,234");
        // 実物26枚に入っている会計書式まるごと
        assert_eq!(f(1234.0, r##""¥"#,##0_);[Red]\("¥"#,##0\)"##), "¥1,234");
    }

    /// 日付の書式は**最初の節だけ**。`;@` が画面に出ていた
    #[test]
    fn the_text_section_is_not_shown() {
        assert_eq!(f(46240.0, "yyyy/m/d;@"), "2026/8/6");
        assert!(!f(46240.0, "[$-409]mmmm\\ yyyy;@").contains(';'));
    }

    /// `\` は次の1字を字として出す逃げ。読まないと `\` が画面に出る
    #[test]
    fn escape_characters_do_not_show() {
        assert_eq!(f(46240.0, "yyyy\\年m\\月"), "2026年8月");
        assert!(!f(46240.0, "[$-409]mmmm\\ yyyy").contains('\\'));
    }

    /// **経過時間は 24 時で巻き戻さない。** 勤怠表の合計がこの書式で、
    /// 前は `[h]:mm` が `[0]:00` になっていた
    #[test]
    fn elapsed_time_does_not_wrap() {
        // 1.0625 日 = 25 時間 30 分
        assert_eq!(f(1.0625, "[h]:mm"), "25:30");
        assert_eq!(f(1.0625, "[mm]"), "1530");
        assert_eq!(f(0.5, "[h]:mm"), "12:00");
        // 札が無ければ普段どおり巻き戻す
        assert_eq!(f(1.0625, "h:mm"), "1:30");
    }

    /// 直したことで**普通の書式が壊れていない**こと
    #[test]
    fn a_plain_format_does_not_change() {
        assert_eq!(f(46240.0, "yyyy/m/d"), "2026/8/6");
        assert_eq!(f(1234.5, "#,##0.0"), "1,234.5");
        assert_eq!(f(1234.0, "¥#,##0"), "¥1,234");
        assert_eq!(f(0.5, "h:mm"), "12:00");
        assert_eq!(f(46240.0, "ggge\"年\"m\"月\"d\"日\""), "令和8年8月6日");
        assert_eq!(f(0.1234, "0.00%"), "12.34%");
    }

    /// **範囲の移動**(2026-08-13)。切り貼りの作法 —
    /// 外から指す式は付いて動き、中の式はそのまま(translate で動く)
    #[test]
    fn moving_carries_formulas_that_point_in() {
        let mut s = Sheet { name: "表".into(), ..Default::default() };
        s.set(Pos::new(0, 0), Cell::input("10"));            // A1 = 10
        s.set(Pos::new(0, 1), Cell::input("=A1*2"));         // B1 = A1*2
        s.set(Pos::new(0, 3), Cell::input("=B1+1"));         // D1 = B1+1
        let n = s.move_range(Pos::new(0, 1), Pos::new(0, 1), 5, 0, false);
        assert_eq!(n, 1, "動いたセルの数");
        // 中の式はそのまま(A1 を指し続ける)
        assert_eq!(
            s.get(Pos::new(5, 1)).unwrap().formula.as_deref(),
            Some("A1*2"),
            "中の式が勝手に動いた"
        );
        // 外の式は追随する(B1 → B6)
        assert_eq!(
            s.get(Pos::new(0, 3)).unwrap().formula.as_deref(),
            Some("B6+1"),
            "外から指す式が付いて動いていない"
        );
        assert!(s.get(Pos::new(0, 1)).map(|c| c.value.is_empty()).unwrap_or(true),
                "元の場所が空になっていない");
    }

    #[test]
    fn translate_shifts_relative_refs_inside() {
        let mut s = Sheet { name: "表".into(), ..Default::default() };
        s.set(Pos::new(0, 0), Cell::input("10"));
        s.set(Pos::new(0, 1), Cell::input("=A1*2"));
        s.move_range(Pos::new(0, 1), Pos::new(0, 1), 5, 0, true);
        assert_eq!(
            s.get(Pos::new(5, 1)).unwrap().formula.as_deref(),
            Some("A6*2"),
            "translate で中の参照がずれていない(openpyxl と同じ定義)"
        );
    }

    #[test]
    fn a_move_overwrites_the_target_and_stays_on_the_sheet() {
        let mut s = Sheet { name: "表".into(), ..Default::default() };
        s.set(Pos::new(0, 0), Cell::input("元"));
        s.set(Pos::new(2, 0), Cell::input("先"));
        s.move_range(Pos::new(0, 0), Pos::new(0, 0), 2, 0, false);
        assert_eq!(s.get(Pos::new(2, 0)).unwrap().value.display(), "元", "上書きしていない");
        // 負の座標へは動かさない(黙って端に寄せない)
        let before = s.cells.len();
        assert_eq!(s.move_range(Pos::new(0, 0), Pos::new(0, 0), -5, 0, false), 0);
        assert_eq!(s.cells.len(), before, "紙の外へ動かした");
    }

}

#[cfg(test)]
mod month_name_tests {
    use super::*;

    /// 2026-08-06(木)
    fn f(code: &str) -> String {
        format_value(&Value::Number(46240.0), Some(code), false)
    }

    /// **月名・曜日名は書式コードの地域で決まる。** 読む人の言語ではない —
    /// `[$-407]` の入ったセルは日本語で開いても独語で出る
    /// (「その帳票が独語で作られた」が残るだけ)
    #[test]
    fn locale_gives_month_and_weekday_names() {
        assert_eq!(f("[$-409]mmmm d, yyyy"), "August 6, 2026");
        assert_eq!(f("[$-407]dddd, d. mmmm yyyy"), "Donnerstag, 6. August 2026");
        assert_eq!(f("[$-40c]dddd d mmmm yyyy"), "jeudi 6 août 2026");
        assert_eq!(f("[$-412]yyyy\"년\" m\"월\" d\"일\" dddd"), "2026년 8월 6일 목요일");
    }

    /// **属格を落とさない。** 露語は「8月」と「8月の」で形が違い、
    /// 日と並ぶときは属格。Август ではなく августа
    #[test]
    fn russian_uses_the_genitive() {
        assert_eq!(f("[$-419]d mmmm yyyy \"г.\""), "6 августа 2026 г.");
        // 日が無ければ主格
        assert_eq!(f("[$-419]mmmm"), "Август");
    }

    /// 短縮と頭文字。mmm=短縮 / mmmm=完全 / mmmmm=頭文字1つ
    #[test]
    fn long_and_short_month_names_are_used_apart() {
        assert_eq!(f("[$-409]mmm d"), "Aug 6");
        assert_eq!(f("[$-409]mmmmm"), "A");
        // **2つまでは数**(名前ではない)。`mm` 単独は月とも分とも取れる
        // 曖昧な形なので日付と見なさない — ここは前からの割り切り
        assert_eq!(f("[$-409]mm/d"), "08/6");
    }

    /// **地域指定が無ければ日本語。** 実物では月名を使う書式は必ず
    /// 指定を持っていた(26枚で2件、いずれも指定つき)ので、
    /// 指定なしは実質こちらで作った書式。素の言語でよい
    #[test]
    fn with_no_locale_it_is_japanese() {
        assert_eq!(f("aaaa"), "木曜日");
        assert_eq!(f("aaa"), "木");
        assert_eq!(f("mmmm"), "8月");
        assert_eq!(f("yyyy\"年\"m\"月\"d\"日\""), "2026年8月6日");
    }

    /// 知らない地域は日本語に落ちる。**近い言語へ勝手に寄せない**
    #[test]
    fn an_unknown_locale_is_not_forced() {
        assert_eq!(f("[$-4ff]mmmm"), "8月");
    }

    /// 月名を入れたことで**数と時刻が壊れていない**こと
    #[test]
    fn numbers_and_times_do_not_change() {
        assert_eq!(f("yyyy/m/d"), "2026/8/6");
        assert_eq!(f("ggge\"年\"m\"月\"d\"日\""), "令和8年8月6日");
        assert_eq!(format_value(&Value::Number(0.5), Some("h:mm"), false), "12:00");
        assert_eq!(format_value(&Value::Number(0.5), Some("h:mm:ss"), false), "12:00:00");
        assert_eq!(format_value(&Value::Number(1234.5), Some("#,##0.0"), false), "1,234.5");
    }
}

/// 図形ギャラリー(台帳 第2便の [中])。**形が形に見えるか**を縛る。
#[cfg(test)]
mod preset_shape_tests {
    use crate::{can_draw, preset_pts, preset_pts_adj, preset_svg, SheetShape};
    use crate::Pos;

    /// 本家の分類に並ぶ、いま描ける形の全部
    const KINDS: &[&str] = &[
        "triangle", "rtTriangle", "parallelogram", "trapezoid", "pentagon", "hexagon",
        "octagon", "plus", "stadium",
        "star4", "star5", "star6", "star8",
        "leftArrow", "upArrow", "downArrow", "leftRightArrow", "upDownArrow",
        "mathPlus", "mathMinus", "mathEqual", "mathNotEqual", "mathMultiply",
        "flowChartProcess", "flowChartDecision", "flowChartInputOutput",
        "flowChartConnector", "flowChartTerminator", "flowChartDocument",
        "wedgeRectCallout", "wedgeEllipseCallout",
        "leftBrace", "rightBrace",
    ];

    fn shape(kind: &str) -> SheetShape {
        SheetShape {
            at: Pos::new(0, 0),
            width_px: 120.0,
            height_px: 70.0,
            kind: kind.into(),
            fill: Some("DCE6F1".into()),
            line: Some("1B6E3C".into()),
            ..Default::default()
        }
    }

    #[test]
    fn no_added_shape_falls_back_to_a_rectangle() {
        for k in KINDS {
            assert!(can_draw(k), "{k} が描けない形のまま");
            assert!(preset_svg(k, 0.0, 0.0, 100.0, 60.0, "").is_some(), "{k} の作図が無い");
        }
    }

    #[test]
    fn existing_shapes_count_as_drawable() {
        // **判断は can_draw 1箇所**(描く側と数える側で表が割れない)
        for k in ["rect", "roundRect", "ellipse", "rightArrow", "diamond", "line",
                  "spark", "spark-col", "spark-wl", "ink", "marker"] {
            assert!(can_draw(k), "{k} を描けない形に数えている");
        }
    }

    #[test]
    fn paper_points_exist_for_every_preset_shape() {
        // 紙(PDF)は preset_pts の点の列で描く。preset_svg に SVG の
        // 新しい書き方を足して preset_pts が読めないままだと、画面だけ
        // 描けて紙では四角になる — 表の割れをここで止める
        for k in KINDS {
            let subs = preset_pts(k, 0.0, 0.0, 100.0, 60.0)
                .unwrap_or_else(|| panic!("{k} が紙の点にならない"));
            assert!(!subs.is_empty() && subs.iter().all(|p| p.pts.len() >= 2), "{k} の点が足りない");
            for p in &subs {
                for (x, y) in &p.pts {
                    assert!(x.is_finite() && y.is_finite(), "{k} の点に NaN");
                    assert!(
                        (-25.0..=125.0).contains(x) && (-15.0..=75.0).contains(y),
                        "{k} が箱から出た: {x},{y}"
                    );
                }
            }
        }
    }

    #[test]
    fn every_spec_shape_yields_finite_points() {
        // 定義データの全形(187種)が、式 → 点の列まで通ること。
        // 式の解釈を1つ間違えると NaN や桁違いの座標になって、
        // 画面から図形が消える(絵は「出ない」としか言わない)
        let mut n = 0;
        for sh in crate::preset_gen::SHAPES {
            let subs = preset_pts(sh.name, 0.0, 0.0, 100.0, 60.0)
                .unwrap_or_else(|| panic!("{} が点にならない", sh.name));
            assert!(subs.iter().any(|p| p.pts.len() >= 2), "{} の点が足りない", sh.name);
            for p in &subs {
                for (x, y) in &p.pts {
                    assert!(x.is_finite() && y.is_finite(), "{} の点に NaN", sh.name);
                    // 吹き出しの尻尾は箱を出るのが正しい(既定の調整値でも
                    // 箱の外へ 1.5 倍まで)。それより遠いのは式の間違い
                    assert!(
                        (-150.0..=250.0).contains(x) && (-90.0..=150.0).contains(y),
                        "{} が桁違いに飛んだ: {x},{y}",
                        sh.name
                    );
                }
            }
            n += 1;
        }
        assert_eq!(n, 187, "形の数が変わった(生成し直しの漏れ?)");
    }

    /// The angles of an arc are those seen from the middle of its ellipse, in the space of the path:
    /// the crescent of a moon in a wide box stays in its box and ends at the corners
    #[test]
    fn the_arcs_of_a_wide_preset_end_where_they_should() {
        let moon = preset_pts("moon", 0.0, 0.0, 200.0, 60.0).unwrap();
        let p = &moon[0].pts;
        assert!(p.iter().any(|q| (q.0 - 200.0).abs() < 0.5 && (q.1 - 60.0).abs() < 0.5), "{p:?}");
        assert!(p.iter().all(|q| q.0 > -0.5 && q.0 < 200.5 && q.1 > -0.5 && q.1 < 60.5), "{p:?}");
        // The outline comes back to where it began
        let (a, b) = (p[0], p[p.len() - 1]);
        assert!((a.0 - b.0).abs() < 0.5 && (a.1 - b.1).abs() < 0.5, "{a:?} {b:?}");
        let ring = preset_pts("donut", 0.0, 0.0, 200.0, 60.0).unwrap();
        assert_eq!(ring.iter().map(|p| p.joined).collect::<Vec<_>>(), [false, true]);
    }

    #[test]
    fn an_adjust_value_changes_the_brace_curl() {
        // 酒税の様式の大かっこは adj1=43032〜73447 を持つ。調整値が
        // 効かないと、つまみを読んでも絵が変わらない
        let flat = preset_pts_adj("leftBrace", 0.0, 0.0, 10.0, 80.0, &[("adj1".into(), 10000.0)])
            .expect("leftBrace が描けない");
        let curl = preset_pts_adj("leftBrace", 0.0, 0.0, 10.0, 80.0, &[("adj1".into(), 70000.0)])
            .expect("leftBrace が描けない");
        assert!(!flat[0].pts.is_empty() && !curl[0].pts.is_empty());
        assert_ne!(flat[0].pts, curl[0].pts, "調整値を変えても点が同じ");
    }

    #[test]
    fn a_brace_is_an_open_stroke() {
        // 大かっこ(酒税の様式で23個)の線は閉じない — 閉じると「{」の
        // 上端と下端が1本で結ばれて、四角に見える。定義データでは
        // 塗り用(線なし)と線用(塗りなし)の2本に分かれている
        for k in ["leftBrace", "rightBrace"] {
            let subs = preset_pts(k, 0.0, 0.0, 10.0, 80.0).unwrap();
            let strokes: Vec<_> = subs.iter().filter(|p| p.stroke).collect();
            assert_eq!(strokes.len(), 1, "{k} の線が1本でない");
            assert!(!strokes[0].closed, "{k} の線が閉じている");
            assert!(!strokes[0].fill, "{k} の線の輪郭を塗ることにしている");
        }
    }

    #[test]
    fn an_unknown_shape_answers_not_drawable() {
        // 数えられて Report に載る側。**黙って四角にしない**ための入り口
        // cube も heart も定義データ(187種)に入ったので、いまは描ける。
        // 描けないのは、定義に無い名前だけ
        for k in ["nonesuch", "star99", "テスト", ""] {
            assert!(!can_draw(k), "{k} を描けることにしている");
        }
    }

    #[test]
    fn every_shape_becomes_valid_svg() {
        // 座標の式を間違えると NaN が出て `points="NaN,NaN"` になり、
        // 画面から figure が消える(絵は「出ない」としか言わない)
        for k in KINDS {
            let svg = shape(k).to_svg();
            let mut r = quick_xml::Reader::from_str(&svg);
            let mut buf = Vec::new();
            loop {
                match r.read_event_into(&mut buf) {
                    Ok(quick_xml::events::Event::Eof) => break,
                    Err(e) => panic!("{k} の SVG が壊れている: {e}\n{svg}"),
                    _ => {}
                }
                buf.clear();
            }
            assert!(!svg.contains("NaN"), "{k} の座標に NaN がある:\n{svg}");
            assert!(!svg.contains("inf"), "{k} の座標が無限大:\n{svg}");
        }
    }

    #[test]
    fn a_collapsed_size_does_not_panic() {
        // 幅も高さも 0 の図形(ドラッグの途中で来る)
        for k in KINDS {
            let mut sp = shape(k);
            sp.width_px = 0.0;
            sp.height_px = 0.0;
            let svg = sp.to_svg();
            assert!(!svg.contains("NaN"), "{k} が潰れた大きさで NaN:\n{svg}");
        }
    }
}

/// **`=` の後ろに空白があれば式にしない**(2026-08-19 発注者確定)。
///
/// `= 大` はセルの見出し(`cellmark`)で、`=SUM(A1)` は式。決めは
/// `typeset::adoc::is_formula_cell` の1つだけを見る — 打ち込みと
/// `.adoc` の読み書きで**同じ字が同じ意味**になる
#[cfg(test)]
#[allow(non_snake_case)]
mod telling_formulas_from_text {
    use crate::{Cell, Value};

    #[test]
    fn an_equals_without_a_space_is_a_formula() {
        assert_eq!(Cell::input("=SUM(A1:A3)").formula.as_deref(), Some("SUM(A1:A3)"));
        assert_eq!(Cell::input("=A1*B1").formula.as_deref(), Some("A1*B1"));
        assert_eq!(Cell::input("=-1").formula.as_deref(), Some("-1"));
    }

    #[test]
    fn an_equals_with_a_space_is_text() {
        let c = Cell::input("= 大");
        assert_eq!(c.formula, None, "見出しを式にした");
        assert_eq!(c.value, Value::Text("= 大".into()));

        // 見出しの段(=== 小)も同じ
        assert_eq!(Cell::input("=== 小").formula, None);
        // Excel 風の `= 1+2` は式にならない(承知の上の割り切り)
        assert_eq!(Cell::input("= 1+2").formula, None);
    }

    /// `=` 1文字だけは式ではない(ただの字)
    #[test]
    fn a_lone_equals_is_text() {
        let c = Cell::input("=");
        assert_eq!(c.formula, None);
        assert_eq!(c.value, Value::Text("=".into()));
    }
}


/// The locale of an ods number style (`[LOC=…]`) sets the separators; the locale code of an xlsx
/// (`[$-407]`) does not; and a currency sign stands where its code writes it
#[cfg(test)]
mod number_locale_tests {
    use crate::{format_value, Value};

    fn n(x: f64, code: &str) -> String {
        format_value(&Value::Number(x), Some(code), false)
    }

    #[test]
    fn the_locale_of_an_ods_style_sets_the_separators_and_that_of_an_xlsx_code_does_not() {
        assert_eq!(n(1234567.891, "[LOC=407]#,##0.00"), "1.234.567,89");
        assert_eq!(n(1234567.891, "[LOC=407]#,##0.00;[LOC=407]-#,##0.00"), "1.234.567,89");
        assert_eq!(n(-1234.5, "[LOC=407]#,##0.00;[LOC=407]-#,##0.00"), "-1.234,50");
        assert_eq!(n(1234567.891, "[$-407]#,##0.00"), "1,234,567.89");
        assert_eq!(n(1234567.891, "[$-40C]#,##0.00"), "1,234,567.89");
        // A date is left alone by the locale of an ods number style
        assert_eq!(n(40957.0, "[LOC=407]yyyy.mm.dd"), "2012.02.18");
    }

    #[test]
    fn a_currency_sign_stands_where_the_code_writes_it() {
        assert_eq!(n(2580.0, "[$€-407]#,##0"), "€2,580");
        assert_eq!(n(2580.0, "#,##0 [$€-407]"), "2,580 €");
        assert_eq!(n(2580.5, "#,##0.00[$¥-411]"), "2,580.50¥");
        // Both signs of two sections are not added up
        assert_eq!(n(-2580.0, "[$€-407]#,##0;[Red]-[$€-407]#,##0"), "-€2,580");
        assert_eq!(n(0.0, "[$€-407]#,##0;-[$€-407]#,##0;[$€-407]\"-\""), "€-");
    }

    /// The options of the Sort window: case sensitive, and left to right.
    #[test]
    fn sort_options_case_and_left_to_right() {
        use crate::{Cell, Pos, Sheet};
        let text = |s: &mut Sheet, r: u32, c: u32, t: &str| s.set(Pos::new(r, c), Cell::input(t));
        let mut s = Sheet::default();
        for (r, t) in ["h", "b", "A", "a", "B"].iter().enumerate() {
            text(&mut s, r as u32, 0, t);
        }
        let col = |s: &Sheet| (1..5).map(|r| s.get(Pos::new(r, 0)).unwrap().value.display()).collect::<Vec<_>>();
        let mut t = s.clone();
        t.sort_with(&[(0, true)], true, false, false, false);
        // Without regard to case the equal ones keep their order: b A a B -> A a b B
        assert_eq!(col(&t), ["A", "a", "b", "B"]);
        let mut t = s.clone();
        t.sort_with(&[(0, true)], true, true, false, false);
        assert_eq!(col(&t), ["A", "B", "a", "b"]);
        // Left to right: the first column stays, the others go by row 0 ... here row 1
        let mut w = Sheet::default();
        for (c, (h, v)) in [("h", "x"), ("c3", "3"), ("c1", "1"), ("c2", "2")].iter().enumerate() {
            text(&mut w, 0, c as u32, h);
            text(&mut w, 1, c as u32, v);
        }
        w.sort_with(&[(1, true)], true, false, true, false);
        let heads: Vec<String> = (0..4).map(|c| w.get(Pos::new(0, c)).unwrap().value.display()).collect();
        assert_eq!(heads, ["h", "c1", "c2", "c3"]);
    }

    /// A sort that uses the phonetic guide: texts go by their readings, in dictionary order, and
    /// the readings stay with their cells.
    #[test]
    fn sort_uses_the_phonetic_guide() {
        use crate::{Cell, Pos, Sheet};
        let mut s = Sheet::default();
        s.set(Pos::new(0, 0), Cell::input("氏名"));
        s.set(Pos::new(0, 1), Cell::input("No"));
        // By code the kanji go 加 安 斎 渡; by the readings アンドウ, サイトウ, ワタナベ
        let rows = [("渡辺", "ワタナベ"), ("斎藤", "サイトウ"), ("安藤", "アンドウ"), ("加藤", "")];
        for (i, (name, reading)) in rows.iter().enumerate() {
            let r = i as u32 + 1;
            s.set(Pos::new(r, 0), Cell::input(name));
            s.set(Pos::new(r, 1), Cell::input(&r.to_string()));
            if !reading.is_empty() {
                s.phonetics.insert(Pos::new(r, 0), reading.to_string());
                s.phonetic_show.insert(Pos::new(r, 0));
            }
        }
        let names = |s: &Sheet| (1..5).map(|r| s.get(Pos::new(r, 0)).unwrap().value.display()).collect::<Vec<_>>();
        let nos = |s: &Sheet| (1..5).map(|r| s.get(Pos::new(r, 1)).unwrap().value.display()).collect::<Vec<_>>();
        // 加藤 has no reading: its own text counts, and kanji come after kana
        let mut t = s.clone();
        t.sort_by_column(0, true, true);
        assert_eq!(names(&t), ["安藤", "斎藤", "渡辺", "加藤"]);
        assert_eq!(nos(&t), ["3", "2", "1", "4"]);
        // The readings moved with their cells, and so did the "shown" marks
        assert_eq!(t.phonetics.get(&Pos::new(1, 0)).map(String::as_str), Some("アンドウ"));
        assert_eq!(t.phonetics.get(&Pos::new(3, 0)).map(String::as_str), Some("ワタナベ"));
        assert!(!t.phonetics.contains_key(&Pos::new(4, 0)));
        assert!(t.phonetic_show.contains(&Pos::new(2, 0)) && !t.phonetic_show.contains(&Pos::new(4, 0)));
        // Descending is the same order turned round
        let mut t = s.clone();
        t.sort_by_columns(&[(0, false)], true);
        assert_eq!(names(&t), ["加藤", "渡辺", "斎藤", "安藤"]);
        // Without the guide: by the text, as before (and the readings still move)
        let mut t = s.clone();
        t.sort_with(&[(0, true)], true, false, false, false);
        assert_eq!(names(&t), ["加藤", "安藤", "斎藤", "渡辺"]);
        assert_eq!(t.phonetics.get(&Pos::new(2, 0)).map(String::as_str), Some("アンドウ"));
        // A column with no reading at all is not touched by the option: the text decides
        let mut u = Sheet::default();
        for (i, w) in ["がか", "かか", "かが"].iter().enumerate() {
            u.set(Pos::new(i as u32, 0), Cell::input(w));
        }
        let mut v = u.clone();
        v.sort_with(&[(0, true)], false, false, false, true);
        let col: Vec<String> = (0..3).map(|r| v.get(Pos::new(r, 0)).unwrap().value.display()).collect();
        assert_eq!(col, ["かか", "かが", "がか"]);
        // By code かき comes before がか; in dictionary order が か comes first
        let mut x = Sheet::default();
        for (i, w) in ["かき", "がか"].iter().enumerate() {
            x.set(Pos::new(i as u32, 0), Cell::input(w));
            x.phonetics.insert(Pos::new(i as u32, 0), w.to_string());
        }
        let mut y = x.clone();
        x.sort_with(&[(0, true)], false, false, false, true);
        let col = |s: &Sheet| (0..2).map(|r| s.get(Pos::new(r, 0)).unwrap().value.display()).collect::<Vec<_>>();
        assert_eq!(col(&x), ["がか", "かき"]);
        y.sort_with(&[(0, true)], false, false, false, false);
        assert_eq!(col(&y), ["かき", "がか"]);
    }

    /// The rule types that have a type of their own are decided by the values of the range.
    #[test]
    fn newer_conditional_format_types_are_evaluated() {
        use crate::{Cell, CondKind, CondLook, CondMore as M, CondPeriod, CondRule, Pos, Sheet, Value};
        let mut s = Sheet::default();
        for (r, x) in [1.0, 2.0, 3.0, 4.0, 100.0].iter().enumerate() {
            s.set(Pos::new(r as u32, 0), Cell { value: Value::Number(*x), ..Default::default() });
        }
        s.set(Pos::new(5, 0), Cell { value: Value::Error("#N/A".into()), ..Default::default() });
        let range = (Pos::new(0, 0), Pos::new(6, 0));
        let hit = |m: M, r: u32| {
            let rule = CondRule { range, kind: CondKind::More(m), look: CondLook::default() };
            let aux = rule.aux(&s);
            rule.hits(Pos::new(r, 0), &s.value(Pos::new(r, 0)), &aux)
        };
        // Top 20 percent of 5 numbers is the one highest
        assert!(hit(M::TopPercent(20, false), 4));
        assert!(!hit(M::TopPercent(20, false), 3));
        assert!(hit(M::TopPercent(20, true), 0));
        // Above the average (22) and above it by one standard deviation (about 43.7)
        assert!(hit(M::AvgEx { below: false, equal: false, std: 0 }, 4));
        assert!(!hit(M::AvgEx { below: false, equal: false, std: 0 }, 3));
        assert!(hit(M::AvgEx { below: true, equal: true, std: 0 }, 3));
        assert!(hit(M::AvgEx { below: false, equal: false, std: 1 }, 4));
        assert!(hit(M::Errors(true), 5));
        assert!(!hit(M::Errors(true), 0));
        assert!(hit(M::Blanks(true), 6));
        assert!(hit(M::Blanks(false), 0));
        // The periods, from a fixed day: Wednesday 2026-11-25 is the serial number 46351
        let today = 46351;
        assert!(CondPeriod::ThisWeek.holds(today - 3, today)); // Sunday
        assert!(CondPeriod::ThisWeek.holds(today + 3, today)); // Saturday
        assert!(!CondPeriod::ThisWeek.holds(today + 4, today));
        assert!(CondPeriod::LastWeek.holds(today - 4, today));
        assert!(CondPeriod::NextWeek.holds(today + 4, today));
        assert!(CondPeriod::Last7Days.holds(today - 6, today) && !CondPeriod::Last7Days.holds(today - 7, today));
        assert!(CondPeriod::LastMonth.holds(today - 30, today));
        assert!(CondPeriod::NextMonth.holds(today + 6, today));
        assert!(!CondPeriod::ThisMonth.holds(today + 6, today));
    }
}

/// The per-cell tables (readings, links, comments...) follow their cells when lines or cells are
/// inserted, deleted or moved.
mod cell_tables_tests {
    use crate::{Cell, Pos, Sheet};

    fn at(r: u32, c: u32) -> Pos {
        Pos::new(r, c)
    }

    /// B2 holds a text with a reading, a link and a comment; A1 has a reading too
    fn sheet() -> Sheet {
        let mut s = Sheet::default();
        for p in [at(0, 0), at(1, 1), at(2, 2)] {
            s.set(p, Cell::input("字"));
        }
        for (p, r) in [(at(0, 0), "ア"), (at(1, 1), "イ"), (at(2, 2), "ウ")] {
            s.phonetics.insert(p, r.into());
            s.phonetic_seg.insert(p, "0-1".into());
            s.phonetic_show.insert(p);
        }
        s.links.insert(at(1, 1), "https://example.com".into());
        s.comments.insert(at(1, 1), crate::CommentThread::default());
        s
    }

    fn reading(s: &Sheet, p: Pos) -> Option<&str> {
        s.phonetics.get(&p).map(String::as_str)
    }

    /// Every field of `Sheet` that is keyed by a cell position is listed here or in `remap_cell_tables`
    #[test]
    fn every_per_cell_table_is_moved_or_left_out_on_purpose() {
        // Moved by `Sheet::remap_cell_tables`
        let moved = [
            "links", "link_tips", "link_display", "comments", "comment_keep", "comment_vml",
            "rich_runs", "phonetics", "phonetic_seg", "phonetic_show", "phonetic_look", "file_values", "spills", "spilled",
        ];
        // Left out: `cells` is moved by each operation; `style_of` is checked against the cell's
        // format when saved; `cse` is built again by the recalculation
        let left_out = ["cells", "style_of", "cse"];
        let src = include_str!("types.rs");
        let body = src.split("pub struct Sheet {").nth(1).expect("Sheet").split("\n}\n").next().unwrap();
        for line in body.lines() {
            let l = line.trim();
            let Some(rest) = l.strip_prefix("pub ") else { continue };
            let Some((name, ty)) = rest.split_once(':') else { continue };
            let keyed = ty.contains("Map<Pos,") || ty.contains("Set<Pos>");
            if keyed {
                let name = name.trim();
                assert!(
                    moved.contains(&name) || left_out.contains(&name),
                    "`{name}` is kept per cell: move it in Sheet::remap_cell_tables (or leave it out in this test, with the reason)"
                );
            }
        }
    }

    #[test]
    fn insert_and_delete_row_move_the_readings() {
        let mut s = sheet();
        s.insert_row(1);
        assert_eq!(reading(&s, at(0, 0)), Some("ア"));
        assert_eq!(reading(&s, at(2, 1)), Some("イ"));
        assert_eq!(reading(&s, at(3, 2)), Some("ウ"));
        assert!(!s.phonetics.contains_key(&at(1, 1)));
        assert!(s.phonetic_show.contains(&at(2, 1)) && !s.phonetic_show.contains(&at(1, 1)));
        assert!(s.phonetic_seg.contains_key(&at(2, 1)));
        assert!(s.links.contains_key(&at(2, 1)) && s.comments.contains_key(&at(2, 1)));
        s.remove_row(2); // the row of B2 goes away with its reading
        assert_eq!(s.phonetics.len(), 2);
        assert_eq!(reading(&s, at(2, 2)), Some("ウ"));
        assert!(s.links.is_empty() && s.comments.is_empty() && s.phonetic_show.len() == 2);
    }

    #[test]
    fn insert_and_delete_column_move_the_readings() {
        let mut s = sheet();
        s.insert_col(0);
        assert_eq!(reading(&s, at(0, 1)), Some("ア"));
        assert_eq!(reading(&s, at(1, 2)), Some("イ"));
        s.remove_col(1);
        assert!(!s.phonetics.contains_key(&at(0, 1)));
        assert_eq!(reading(&s, at(1, 1)), Some("イ"));
        assert_eq!(reading(&s, at(2, 2)), Some("ウ"));
        assert_eq!(s.phonetics.len(), 2);
    }

    #[test]
    fn insert_and_delete_cells_move_the_readings() {
        let mut s = sheet();
        s.insert_cells(at(1, 1), at(1, 1), false).unwrap(); // shift down
        assert_eq!(reading(&s, at(2, 1)), Some("イ"));
        assert_eq!(reading(&s, at(2, 2)), Some("ウ"));
        assert!(s.links.contains_key(&at(2, 1)));
        s.insert_cells(at(2, 1), at(2, 1), true).unwrap(); // shift right
        assert_eq!(reading(&s, at(2, 2)), Some("イ"));
        assert_eq!(reading(&s, at(2, 3)), Some("ウ"));
        s.delete_cells(at(2, 2), at(2, 2), true).unwrap(); // shift left: the reading of C3 goes
        assert_eq!(reading(&s, at(2, 2)), Some("ウ"));
        assert_eq!(s.phonetics.len(), 2);
        s.delete_cells(at(0, 0), at(0, 0), false).unwrap(); // shift up
        assert_eq!(s.phonetics.len(), 1);
        assert_eq!(reading(&s, at(2, 2)), Some("ウ"));
    }

    #[test]
    fn moving_a_range_takes_the_readings_and_replaces_those_at_the_destination() {
        let mut s = sheet();
        // B2 moves onto C3: the reading of C3 is replaced by that of B2
        s.move_range(at(1, 1), at(1, 1), 1, 1, false);
        assert!(!s.phonetics.contains_key(&at(1, 1)));
        assert_eq!(reading(&s, at(2, 2)), Some("イ"));
        assert_eq!(reading(&s, at(0, 0)), Some("ア"));
        assert_eq!(s.phonetics.len(), 2);
        assert!(s.phonetic_show.contains(&at(2, 2)) && s.links.contains_key(&at(2, 2)));
    }

    /// Rows "c", "a", "b" with a comment and a link on each: after a sort the entries stand on
    /// the row of their text
    fn sortable() -> Sheet {
        let mut s = Sheet::default();
        for (r, t) in ["c", "a", "b"].iter().enumerate() {
            let p = at(r as u32, 0);
            s.set(p, Cell::input(t));
            s.links.insert(p, format!("https://example.com/{t}"));
            s.link_tips.insert(p, t.to_string());
            s.comments.insert(p, crate::CommentThread::default());
            s.phonetics.insert(p, t.to_uppercase());
        }
        s
    }

    fn link_texts(s: &Sheet) -> Vec<(String, String)> {
        (0..3)
            .map(|r| (s.get(at(r, 0)).unwrap().value.display(), s.links.get(&at(r, 0)).cloned().unwrap_or_default()))
            .collect()
    }

    #[test]
    fn sorts_move_every_per_cell_table_with_the_rows() {
        let want = |t: &str| (t.to_string(), format!("https://example.com/{t}"));
        let mut s = sortable();
        s.sort_by_column(0, true, false);
        assert_eq!(link_texts(&s), [want("a"), want("b"), want("c")]);
        assert_eq!(s.link_tips.get(&at(0, 0)).map(String::as_str), Some("a"));
        assert_eq!(s.phonetics.get(&at(2, 0)).map(String::as_str), Some("C"));
        assert_eq!(s.comments.len(), 3);
        let mut s = sortable();
        s.sort_range(at(0, 0), at(2, 0), 0, false, false);
        assert_eq!(link_texts(&s), [want("c"), want("b"), want("a")]);
        let mut s = sortable();
        s.sort_color_top(0, true, "FF0000", false); // nothing matches: the order stays
        assert_eq!(link_texts(&s), [want("c"), want("a"), want("b")]);
        s.cells.get_mut(&at(2, 0)).unwrap().fmt.fill = Some("FF0000".into());
        s.sort_color_top(0, true, "FF0000", false);
        assert_eq!(link_texts(&s), [want("b"), want("c"), want("a")]);
    }

    fn formula_cell(f: &str, v: f64) -> Cell {
        let mut c = Cell::default();
        c.formula = Some(f.to_string());
        c.value = crate::Value::Number(v);
        c
    }

    fn num(n: f64) -> Cell {
        let mut c = Cell::default();
        c.value = crate::Value::Number(n);
        c
    }

    /// Name, amount, price, and a total that refers to its own row
    fn invoice() -> Sheet {
        let mut s = Sheet::default();
        for (c, h) in ["Name", "Qty", "Price", "Total"].iter().enumerate() {
            s.set(at(0, c as u32), Cell::input(h));
        }
        for (i, (n, q, p)) in [("x", 30.0, 2.0), ("y", 10.0, 3.0), ("z", 20.0, 4.0)].iter().enumerate() {
            let r = i as u32 + 1;
            s.set(at(r, 0), Cell::input(n));
            s.cells.insert(at(r, 1), num(*q));
            s.cells.insert(at(r, 2), num(*p));
            s.cells.insert(at(r, 3), formula_cell(&format!("=B{0}*C{0}", r + 1), q * p));
        }
        s
    }

    fn formulas_of(s: &Sheet, col: u32, rows: std::ops::RangeInclusive<u32>) -> Vec<String> {
        rows.map(|r| s.get(at(r, col)).and_then(|c| c.formula.clone()).unwrap_or_default()).collect()
    }

    #[test]
    fn a_sort_moves_the_relative_references_of_a_formula_with_its_row() {
        let mut s = invoice();
        s.sort_by_column(1, true, true);
        assert_eq!(s.get(at(1, 0)).unwrap().value.display(), "y");
        assert_eq!(formulas_of(&s, 3, 1..=3), ["=B2*C2", "=B3*C3", "=B4*C4"]);
        // The same sort turned on its side: columns move, references follow the column
        let mut t = Sheet::default();
        t.cells.insert(at(0, 0), num(2.0));
        t.cells.insert(at(0, 1), num(1.0));
        t.cells.insert(at(1, 0), formula_cell("=A1*10", 20.0));
        t.cells.insert(at(1, 1), formula_cell("=B1*10", 10.0));
        t.sort_with(&[(0, true)], false, false, true, false);
        assert_eq!(formulas_of(&t, 0, 1..=1), ["=A1*10"]);
        assert_eq!(formulas_of(&t, 1, 1..=1), ["=B1*10"]);
        assert_eq!(t.get(at(0, 0)).unwrap().value.display(), "1");
    }

    #[test]
    fn a_sort_keeps_absolute_references_other_sheets_and_formulas_outside_the_range() {
        let mut s = invoice();
        s.cells.insert(at(1, 3), formula_cell("=$B$1+B2+Sheet2!A2+Sheet2!A2:B3", 0.0));
        s.cells.insert(at(8, 0), formula_cell("=SUM(D2:D4)", 0.0));
        s.sort_by_column(1, true, true);
        // The row of "x" (30) is now the last
        assert_eq!(s.get(at(3, 3)).unwrap().formula.as_deref(), Some("=$B$1+B4+Sheet2!A2+Sheet2!A2:B3"));
        assert_eq!(s.get(at(8, 0)).unwrap().formula.as_deref(), Some("=SUM(D2:D4)"));
    }

    #[test]
    fn the_current_region_stops_at_empty_lines_and_the_heading_is_guessed() {
        let mut s = invoice();
        s.set(at(6, 0), Cell::input("apart")); // one empty row between
        s.set(at(0, 6), Cell::input("far")); // two empty columns between
        assert_eq!(s.current_region(at(2, 1), at(2, 1)), (at(0, 0), at(3, 3)));
        assert_eq!(s.current_region(at(6, 0), at(6, 0)), (at(6, 0), at(6, 0)));
        assert!(s.guess_header(at(0, 0), at(3, 3)));
        // All text: no heading is guessed
        let mut t = Sheet::default();
        for (r, v) in ["a", "b", "c"].iter().enumerate() {
            t.set(at(r as u32, 0), Cell::input(v));
        }
        assert!(!t.guess_header(at(0, 0), at(2, 0)));
    }

    #[test]
    fn a_sort_from_left_to_right_moves_the_tables_with_the_columns() {
        let mut s = Sheet::default();
        for (c, t) in ["b", "a"].iter().enumerate() {
            let p = at(0, c as u32);
            s.set(p, Cell::input(t));
            s.links.insert(p, t.to_string());
        }
        s.sort_with(&[(0, true)], false, true, true, false);
        assert_eq!(s.links.get(&at(0, 0)).map(String::as_str), Some("a"));
        assert_eq!(s.links.get(&at(0, 1)).map(String::as_str), Some("b"));
    }

    #[test]
    fn removing_duplicate_rows_moves_the_tables_and_drops_those_of_removed_rows() {
        let mut s = Sheet::default();
        for (r, t) in ["x", "x", "y"].iter().enumerate() {
            let p = at(r as u32, 0);
            s.set(p, Cell::input(t));
            s.links.insert(p, format!("{t}{r}"));
        }
        assert_eq!(s.remove_duplicate_rows(false), 1);
        assert_eq!(s.links.len(), 2);
        assert_eq!(s.links.get(&at(0, 0)).map(String::as_str), Some("x0"));
        assert_eq!(s.links.get(&at(1, 0)).map(String::as_str), Some("y2"));
    }

    #[test]
    fn reading_can_be_copied_and_put() {
        let mut s = sheet();
        let ph = s.ph_get(at(1, 1));
        assert!(ph.is_some());
        s.ph_set(at(5, 5), ph);
        assert_eq!(reading(&s, at(5, 5)), Some("イ"));
        s.ph_set(at(5, 5), None);
        assert!(s.ph_get(at(5, 5)).is_none());
    }
}

#[cfg(test)]
mod cut_to_another_sheet_tests {
    use super::*;

    /// A cut that goes to another sheet takes the conditional formats and the data validations
    /// that lie wholly in the block with it, as a cut inside the sheet does
    #[test]
    fn conditional_formats_and_validations_go_with_the_cells() {
        let at = |r: u32, c: u32| Pos { row: r, col: c };
        let mut b = Book::new();
        b.sheets.push(Sheet { name: "Sheet2".into(), ..Default::default() });
        let rule = |a: Pos, z: Pos| CondRule { range: (a, z), kind: CondKind::Dup(false), look: CondLook::default() };
        b.sheets[0].cond.push(rule(at(1, 1), at(2, 1)));
        b.sheets[0].cond.push(rule(at(1, 1), at(9, 1))); // reaches out of the block: stays
        b.sheets[0].validations.push(Validation::list((at(1, 2), at(2, 2)), "\"a,b\"".into()));
        // The block B2:C3 goes 10 rows down to Sheet2
        retarget_refs(&mut b, 0, at(1, 1), at(2, 2), 1, 10, 0);
        assert_eq!(b.sheets[0].cond.len(), 1, "the rule that reaches out stays");
        assert_eq!(b.sheets[0].cond[0].range, (at(1, 1), at(9, 1)));
        assert_eq!(b.sheets[1].cond.len(), 1);
        assert_eq!(b.sheets[1].cond[0].range, (at(11, 1), at(12, 1)));
        assert!(b.sheets[0].validations.is_empty());
        assert_eq!(b.sheets[1].validations.len(), 1);
        assert_eq!(b.sheets[1].validations[0].range, (at(11, 2), at(12, 2)));
    }
}

#[cfg(test)]
mod line_edit_tests {
    use super::*;

    fn at(r: u32, c: u32) -> Pos {
        Pos { row: r, col: c }
    }
    fn two_sheets() -> Book {
        let mut b = Book::new();
        let first = b.sheets[0].name.clone();
        b.sheets[0].name = "S1".into();
        let _ = first;
        b.sheets.push(Sheet { name: "T 2".into(), ..Default::default() });
        b
    }
    fn put(b: &mut Book, si: usize, p: Pos, f: &str) {
        let mut c = Cell::default();
        c.formula = Some(f.to_string());
        b.sheets[si].cells.insert(p, c);
    }
    fn f(b: &Book, si: usize, p: Pos) -> String {
        b.sheets[si].cells.get(&p).and_then(|c| c.formula.clone()).unwrap_or_default()
    }

    /// Before: only the formulas of the sheet itself followed an inserted row, and a
    /// reference to another sheet in it moved as if it pointed into this sheet
    #[test]
    fn an_inserted_row_reaches_the_other_sheets_and_names() {
        let mut b = two_sheets();
        put(&mut b, 1, at(0, 0), "S1!D5+S1!$A$2:B9");
        put(&mut b, 1, at(1, 0), "D5"); // its own D5: stays
        put(&mut b, 0, at(0, 5), "'T 2'!D5+D5"); // D5 of S1 moves, D5 of T 2 does not
        b.sheets[0].names.push(DefinedName::new("kin", "S1!$C$3:$C$8"));
        b.sheets[1].validations.push(Validation::list((at(2, 0), at(4, 0)), "S1!$A$2:$A$9".into()));
        b.sheets[0].validations.push(Validation::list((at(2, 0), at(4, 0)), "\"a,b\"".into()));
        b.insert_row_at(0, 3);
        assert_eq!(f(&b, 1, at(0, 0)), "S1!D6+S1!$A$2:B10");
        assert_eq!(f(&b, 1, at(1, 0)), "D5");
        assert_eq!(f(&b, 0, at(0, 5)), "'T 2'!D5+D5".replace("+D5", "+D6"));
        assert_eq!(b.sheets[0].names[0].range, "S1!$C$3:$C$9");
        assert_eq!(b.sheets[1].validations[0].formula, "S1!$A$2:$A$10");
        assert_eq!(b.sheets[0].validations[0].range, (at(2, 0), at(5, 0)), "the rule's range grows");
    }

    #[test]
    fn a_deleted_row_shrinks_ranges_and_breaks_single_references() {
        let mut b = two_sheets();
        put(&mut b, 1, at(0, 0), "SUM(S1!A1:A5)+S1!A3+SUM(S1!A3:A3)+S1!B7+SUM(S1!3:4)+SUM(S1!A:A)");
        b.sheets[0].cond.push(CondRule { range: (at(2, 0), at(2, 3)), kind: CondKind::Dup(false), look: CondLook::default() });
        b.sheets[0].cond.push(CondRule { range: (at(0, 0), at(5, 0)), kind: CondKind::Formula("$A3>1".into()), look: CondLook::default() });
        b.remove_row_at(0, 2);
        assert_eq!(f(&b, 1, at(0, 0)), "SUM(S1!A1:A4)+S1!#REF!+SUM(S1!#REF!)+S1!B6+SUM(S1!3:3)+SUM(S1!A:A)");
        assert_eq!(b.sheets[0].cond.len(), 1, "the rule on the deleted row goes");
        assert_eq!(b.sheets[0].cond[0].range, (at(0, 0), at(4, 0)));
        assert!(matches!(&b.sheets[0].cond[0].kind, CondKind::Formula(s) if s == "#REF!>1"), "{:?}", b.sheets[0].cond[0].kind);
    }

    #[test]
    fn columns_follow_in_the_same_way() {
        let mut b = two_sheets();
        put(&mut b, 1, at(0, 0), "S1!C2+SUM(S1!B:D)+S1!3:4");
        b.insert_col_at(0, 2);
        assert_eq!(f(&b, 1, at(0, 0)), "S1!D2+SUM(S1!B:E)+S1!3:4");
        b.remove_col_at(0, 1);
        assert_eq!(f(&b, 1, at(0, 0)), "S1!C2+SUM(S1!B:D)+S1!3:4");
    }

    #[test]
    fn shifted_cells_move_the_references_of_the_other_sheets() {
        let mut b = two_sheets();
        put(&mut b, 1, at(0, 0), "S1!A1+S1!A5+SUM(S1!A1:A5)+D5");
        put(&mut b, 0, at(5, 0), "A5+'T 2'!A5");
        // Insert cells A3:A3 and shift down: A5 becomes A6, the range grows
        b.insert_cells_at(0, at(2, 0), at(2, 0), false).unwrap();
        assert_eq!(f(&b, 1, at(0, 0)), "S1!A1+S1!A6+SUM(S1!A1:A6)+D5");
        assert_eq!(f(&b, 0, at(6, 0)), "A6+'T 2'!A5");
        b.delete_cells_at(0, at(2, 0), at(2, 0), false).unwrap();
        assert_eq!(f(&b, 1, at(0, 0)), "S1!A1+S1!A5+SUM(S1!A1:A5)+D5");
    }

    fn rect(a: (u32, u32), z: (u32, u32)) -> (Pos, Pos) {
        (at(a.0, a.1), at(z.0, z.1))
    }

    fn rules(b: &Book) -> (Vec<(Pos, Pos)>, Vec<(Pos, Pos)>) {
        let s = &b.sheets[0];
        (s.cond.iter().map(|r| r.range).collect(), s.validations.iter().map(|v| v.range).collect())
    }

    fn with_ranges(rs: &[((u32, u32), (u32, u32))]) -> Book {
        let mut b = two_sheets();
        for (a, z) in rs {
            b.sheets[0].cond.push(CondRule {
                range: rect(*a, *z),
                kind: CondKind::Cmp(CondOp::Gt, 1.0),
                look: CondLook::default(),
            });
            b.sheets[0].validations.push(Validation::list(rect(*a, *z), "\"a,b\"".into()));
        }
        b
    }

    /// Euro-Office (`Range.isIntersectForShift`, `Range.forShift`, `CDataValidation.shift`):
    /// ranges of the rules and of the print areas when cells go in or out
    #[test]
    fn cells_inserted_move_the_ranges_of_rules_and_print_areas() {
        let mut b = with_ranges(&[((0, 0), (9, 0)), ((4, 0), (7, 0)), ((0, 0), (9, 1)), ((0, 2), (9, 2))]);
        b.sheets[0].print_areas = vec![rect((0, 0), (9, 0)), rect((1, 1), (9, 4))];
        // Insert A3 and shift down
        b.insert_cells_at(0, at(2, 0), at(2, 0), false).unwrap();
        let (cf, dv) = rules(&b);
        assert_eq!(
            cf,
            vec![
                rect((0, 0), (10, 0)),
                rect((5, 0), (8, 0)),
                rect((3, 0), (10, 0)),
                rect((0, 0), (1, 1)),
                rect((2, 1), (9, 1)),
                rect((0, 2), (9, 2)),
            ]
        );
        assert_eq!(cf, dv);
        // The print area in the column grows; the one that holds other columns stays
        assert_eq!(b.sheets[0].print_areas, vec![rect((0, 0), (10, 0)), rect((1, 1), (9, 4))]);
        // Delete A3 and shift up: back, the part that moved goes back with its cells
        b.delete_cells_at(0, at(2, 0), at(2, 0), false).unwrap();
        let (cf, _) = rules(&b);
        assert_eq!(cf[0], rect((0, 0), (9, 0)));
        assert_eq!(cf[1], rect((4, 0), (7, 0)));
        assert_eq!(b.sheets[0].print_areas, vec![rect((0, 0), (9, 0)), rect((1, 1), (9, 4))]);
    }

    #[test]
    fn cells_deleted_cut_or_drop_the_ranges_of_rules() {
        let mut b = with_ranges(&[((2, 0), (3, 0)), ((2, 0), (6, 0)), ((0, 0), (5, 0)), ((0, 1), (5, 1))]);
        // Delete A3:A4 and shift up: the first lies in them and goes, the second is cut at its
        // top, the third at its bottom
        b.delete_cells_at(0, at(2, 0), at(3, 0), false).unwrap();
        let (cf, dv) = rules(&b);
        assert_eq!(cf, vec![rect((2, 0), (4, 0)), rect((0, 0), (3, 0)), rect((0, 1), (5, 1))]);
        assert_eq!(cf, dv);
        // To the left: B1:B6 and the cells to its right
        let mut b = with_ranges(&[((0, 1), (5, 1)), ((0, 1), (5, 3)), ((0, 4), (2, 6))]);
        b.delete_cells_at(0, at(0, 1), at(5, 1), true).unwrap();
        let (cf, _) = rules(&b);
        assert_eq!(cf, vec![rect((0, 1), (5, 2)), rect((0, 3), (2, 5))]);
    }

    #[test]
    fn print_titles_and_raw_rules_follow_inserted_and_deleted_lines() {
        let mut b = two_sheets();
        b.sheets[0].print_title_rows = Some((1, 2));
        b.sheets[0].print_title_cols = Some((0, 1));
        b.sheets[0].cond_raw = vec![
            "<conditionalFormatting sqref=\"B4:C6\"><cfRule type=\"dataBar\" priority=\"1\"><formula>B4&gt;A4</formula></cfRule></conditionalFormatting>".into(),
        ];
        b.sheets[0].cond_x14_raw = vec![(None, "<x14:conditionalFormatting><x14:cfRule type=\"dataBar\" id=\"{1}\"><xm:f>B4</xm:f></x14:cfRule><xm:sqref>D1:D2</xm:sqref></x14:conditionalFormatting>".into())];
        // A row inserted inside the title rows: the titles grow, the rules below move down
        b.insert_row_at(0, 2);
        assert_eq!(b.sheets[0].print_title_rows, Some((1, 3)));
        assert!(b.sheets[0].cond_raw[0].contains("sqref=\"B5:C7\""), "{}", b.sheets[0].cond_raw[0]);
        assert!(b.sheets[0].cond_raw[0].contains("<formula>B5&gt;A5</formula>"), "{}", b.sheets[0].cond_raw[0]);
        assert!(b.sheets[0].cond_x14_raw[0].1.contains("<xm:sqref>D1:D2</xm:sqref>"), "{}", b.sheets[0].cond_x14_raw[0].1);
        assert!(b.sheets[0].cond_x14_raw[0].1.contains("<xm:f>B5</xm:f>"));
        // The columns: a column inserted before A moves the title columns on
        b.insert_col_at(0, 0);
        assert_eq!(b.sheets[0].print_title_cols, Some((1, 2)));
        // Deleting every title row takes the titles away; a rule whose cells are gone goes
        b.remove_row_at(0, 1);
        b.remove_row_at(0, 1);
        b.remove_row_at(0, 1);
        assert_eq!(b.sheets[0].print_title_rows, None);
        b.sheets[0].cond_raw = vec!["<conditionalFormatting sqref=\"A2\"><cfRule type=\"x\"/></conditionalFormatting>".into()];
        b.remove_row_at(0, 1);
        assert!(b.sheets[0].cond_raw.is_empty());
    }

    #[test]
    fn a_name_and_a_formula_follow_a_part_of_a_range_as_in_euro_office() {
        let mut b = two_sheets();
        put(&mut b, 0, at(0, 5), "SUM(B3:B5)+SUM(B4:C5)+SUM(A1:C5)");
        b.sheets[0].names.push(DefinedName::new("rng", "$B$3:$B$5"));
        // Delete B3:B3 and shift up: the first range loses its top cell, the second (it holds
        // other columns) and the third stay
        b.delete_cells_at(0, at(2, 1), at(2, 1), false).unwrap();
        assert_eq!(f(&b, 0, at(0, 5)), "SUM(B3:B4)+SUM(B4:C5)+SUM(A1:C5)");
        assert_eq!(b.sheets[0].names[0].range, "$B$3:$B$4");
    }
}

#[cfg(test)]
mod validation_book_tests {
    use super::*;

    fn at(r: u32, c: u32) -> Pos {
        Pos { row: r, col: c }
    }
    fn book() -> Book {
        let mut b = Book::new();
        b.sheets[0].name = "Input".into();
        let mut list = Sheet::new("Lists");
        for (i, v) in ["red", "green", "Blue"].iter().enumerate() {
            list.set(at(i as u32, 0), Cell::input(v));
        }
        list.set(at(0, 2), Cell::input("10"));
        list.set(at(1, 2), Cell::input("20"));
        list.names.push(DefinedName::new("colours", "$A$1:$A$3"));
        b.sheets.push(list);
        b
    }
    fn rule(kind: &str, op: &str, f1: &str, f2: &str) -> Validation {
        Validation {
            range: (at(0, 0), at(5, 0)),
            formula: f1.into(),
            kind: kind.into(),
            op: op.into(),
            formula2: f2.into(),
            input_msg: None,
            error_msg: None,
            allow_blank: true,
            hide_arrow: false,
        }
    }

    /// The relative references of a rule belong to its top-left cell: another cell of the rule
    /// reads the cells beside itself, and a part cut out of the rule keeps doing so
    #[test]
    fn a_rule_reads_the_cells_beside_the_cell_it_checks() {
        let mut b = book();
        for (r, v) in ["10", "20", "30"].iter().enumerate() {
            b.sheets[0].set(Pos::new(r as u32, 1), Cell::input(v));
        }
        let mut v = rule("whole", "lessThanOrEqual", "B1", "");
        v.range = (Pos::new(0, 0), Pos::new(2, 0));
        let ok = |b: &Book, r: u32, t: &str| b.sheets[0].validation_at(Pos::new(r, 0)).unwrap().for_cell(Pos::new(r, 0)).passes_in(b, 0, t);
        b.sheets[0].validations = vec![v];
        assert!(ok(&b, 0, "10") && !ok(&b, 0, "11") && ok(&b, 2, "30") && !ok(&b, 2, "31"));
        b.sheets[0].clear_validations_in(Pos::new(0, 0), Pos::new(1, 0));
        assert_eq!(b.sheets[0].validations.len(), 1);
        assert_eq!(b.sheets[0].validations[0].formula, "B3");
        assert!(ok(&b, 2, "30") && !ok(&b, 2, "31"));
        // A number typed in full-width digits is that number
        assert!(ok(&b, 2, "３０") && !ok(&b, 2, "３１"));
    }

    /// Before: a list on another sheet, or a name, had no choices (so nothing was checked and
    /// the arrow was empty), and a limit that is a cell, a name, a date or a formula was not judged.
    #[test]
    fn lists_and_limits_are_read_from_the_whole_workbook() {
        let b = book();
        let other = rule("list", "", "Lists!$A$1:$A$3", "");
        assert_eq!(other.options_in(&b, 0), ["red", "green", "Blue"]);
        assert!(other.passes_in(&b, 0, "green") && other.passes_in(&b, 0, "BLUE"));
        assert!(!other.passes_in(&b, 0, "pink"));
        let named = rule("list", "", "colours", "");
        assert_eq!(named.options_in(&b, 0).len(), 3, "a name of the workbook, held on another sheet");
        let quoted = rule("list", "", "'Lists'!A1:A2", "");
        assert_eq!(quoted.options_in(&b, 0), ["red", "green"]);
        // A list that depends on another cell: the name, or the cells, written there
        let mut c = book();
        c.sheets[0].set(at(4, 5), Cell::input("colours"));
        assert_eq!(rule("list", "", "INDIRECT($F$5)", "").options_in(&c, 0), ["red", "green", "Blue"]);
        assert_eq!(rule("list", "", "INDIRECT(\"Lists!A\"&2)", "").options_in(&c, 0), ["green"]);
        assert!(rule("list", "", "INDIRECT($F$6)", "").options_in(&c, 0).is_empty());
        // A limit in a cell of another sheet, and a formula
        let cell = rule("whole", "between", "Lists!C1", "Lists!C2");
        assert!(cell.passes_in(&b, 0, "15") && !cell.passes_in(&b, 0, "25") && !cell.passes_in(&b, 0, "1.5"));
        let formula = rule("decimal", "lessThan", "Lists!C1*2", "");
        assert!(formula.passes_in(&b, 0, "19.5") && !formula.passes_in(&b, 0, "20"));
        // A date: the limit is a serial number or DATE(), the text typed is read as a date
        let date = rule("date", "greaterThanOrEqual", "DATE(2026,1,1)", "");
        assert!(date.passes_in(&b, 0, "2026/3/1") && !date.passes_in(&b, 0, "2025/12/31") && !date.passes_in(&b, 0, "abc"));
        let serial = rule("date", "between", "46023", "46387");
        assert!(serial.passes_in(&b, 0, "2026/6/1") && !serial.passes_in(&b, 0, "2027/6/1"));
        let time = rule("time", "lessThan", "0.5", "");
        assert!(time.passes_in(&b, 0, "9:00") && !time.passes_in(&b, 0, "15:00"));
        assert!(rule("textLength", "lessThanOrEqual", "3", "").passes_in(&b, 0, "abc"));
        // What cannot be judged lets everything through
        assert!(rule("custom", "", "A1>0", "").passes_in(&b, 0, "x"));
        assert!(rule("whole", "equal", "Nowhere!A1", "").passes_in(&b, 0, "5"));
    }

    /// Before: renaming or deleting a sheet changed cells and names only; a list on that sheet and
    /// a rule or a chart that read it kept the old name
    #[test]
    fn renaming_and_deleting_a_sheet_reaches_validations_and_conditional_formats() {
        let mut b = book();
        b.sheets[0].validations.push(rule("list", "", "Lists!$A$1:$A$3", ""));
        b.sheets[0].cond.push(CondRule {
            range: (at(0, 0), at(3, 0)),
            kind: CondKind::Formula("Lists!$C$1>5".into()),
            look: CondLook::default(),
        });
        rename_sheet_refs(&mut b, "Lists", "Choices");
        b.sheets[1].rename("Choices");
        assert_eq!(b.sheets[0].validations[0].formula, "Choices!$A$1:$A$3");
        assert!(matches!(&b.sheets[0].cond[0].kind, CondKind::Formula(f) if f == "Choices!$C$1>5"));
        b.remove_sheet(1);
        assert_eq!(b.sheets[0].validations[0].formula, "#REF!");
        assert!(matches!(&b.sheets[0].cond[0].kind, CondKind::Formula(f) if f == "#REF!>5"));
    }
}

#[cfg(test)]
mod validation_split_tests {
    use super::*;

    /// Before: a rule changed on a part of its range was taken off the whole range
    #[test]
    fn clearing_the_middle_of_a_rule_keeps_the_rest() {
        let at = |r: u32, c: u32| Pos { row: r, col: c };
        let mut s = Sheet::new("S");
        s.validations.push(Validation::list((at(0, 0), at(9, 2)), "\"a,b\"".into()));
        assert!(s.clear_validations_in(at(3, 1), at(5, 1)));
        let mut cells = 0;
        for v in &s.validations {
            for r in v.range.0.row..=v.range.1.row {
                for c in v.range.0.col..=v.range.1.col {
                    assert!(!((3..=5).contains(&r) && c == 1), "the cleared cell {r},{c} still has a rule");
                    cells += 1;
                }
            }
            assert_eq!(v.kind, "list");
        }
        assert_eq!(cells, 30 - 3, "every other cell of the range keeps its rule");
        assert!(!s.clear_validations_in(at(20, 0), at(21, 0)));
        // The whole range at once
        assert!(s.clear_validations_in(at(0, 0), at(9, 2)));
        assert!(s.validations.is_empty());
    }
}

#[cfg(test)]
mod fresh_sheet_tests {
    use super::*;

    /// Before: a sheet added to an opened book had the built-in row height (18.75 pt, 25 px) while
    /// the file's sheets said 15 pt (20 px)
    #[test]
    fn a_new_sheet_has_the_default_row_height_of_the_workbook() {
        let mut b = Book::new();
        b.sheets[0].default_row_height = Some(15.0);
        b.sheets[0].default_col_xlsx = Some(9.5);
        let s = b.fresh_sheet("New");
        assert_eq!(s.default_row_height, Some(15.0));
        assert_eq!(s.default_col_xlsx, Some(9.5));
        assert_eq!(s.name, "New");
        // A workbook that says nothing gives a sheet that says nothing
        assert_eq!(Book::new().fresh_sheet("X").default_row_height, None);
    }

    /// `[$-F800]` is the long date of the system, whatever stands after it; `[$-F400]` its time
    #[test]
    fn the_system_long_date_and_time() {
        let n = Value::Number(41902.5);
        assert_eq!(format_value_plain(&n, Some(r"[$-F800]dddd\,\ mmmm\ dd\,\ yyyy"), false), "2014年9月20日");
        assert_eq!(format_value_plain(&n, Some(r"[$-F400]h:mm:ss\ AM/PM"), false), "12:00:00");
        assert_eq!(crate::datetime_names::names("en-au").lang, "en-gb");
    }

    /// A data bar whose end is a number written as a reference (`cfvo type="num" val="$D$5"`)
    #[test]
    fn a_point_of_a_bar_may_name_a_cell() {
        let mut b = Book::new();
        b.sheets[0].set(Pos::new(4, 3), Cell::input("50"));
        b.sheets[0].set(Pos::new(4, 4), Cell::input("20"));
        let vos = vec![CondVo::new(CondVoKind::Num, "0"), CondVo::new(CondVoKind::Num, "$D$5")];
        let kind = CondKind::Bar("638EC6".into()).with_vos(vos);
        b.sheets[0].cond.push(CondRule { range: (Pos::new(4, 4), Pos::new(4, 4)), kind, look: CondLook::default() });
        assert_eq!(b.cond_ready(0, &|_| true)[0].1.vo, [0.0, 50.0]);
    }

    /// The accounting formats set the currency sign at one edge and the digits at the other, with
    /// blanks as wide as the signs after `_`
    #[test]
    fn the_gaps_and_the_filling_of_a_number_format() {
        let code = r##"_ "¥"* #,##0_ ;_ "¥"* \-#,##0_ ;_ "¥"* "-"_ ;_ @_ "##;
        let of = |v: Value| format_spaced(&v, Some(code), false).unwrap();
        let yen = |t: &str| Spaced { before: " ".into(), after: " ".into(), left: Some(("¥".into(), ' ')), text: t.into() };
        assert_eq!(of(Value::Number(1234.0)), yen("1,234"));
        assert_eq!(of(Value::Number(-5.0)), yen("-5"));
        assert_eq!(of(Value::Number(0.0)), yen("-"));
        assert_eq!(of(Value::Number(1234.0)).joined(), format_value(&Value::Number(1234.0), Some(code), false));
        assert_eq!(of(Value::Text("a".into())), Spaced { before: " ".into(), after: " ".into(), text: "a".into(), left: None });
        // Another sign, a gap inside, and marks that are only text
        let n = Value::Number(7.0);
        let s = format_spaced(&n, Some("**0_)\\_"), false).unwrap();
        assert_eq!((s.left, s.text.as_str()), (Some((String::new(), '*')), "7 _"));
        assert_eq!(format_spaced(&n, Some("0\"_*\"\\*"), false), None);
        assert_eq!(format_spaced(&Value::Number(45000.0), Some("yyyy_)"), false).unwrap().after, ")");
    }

    /// The name of a sheet in a formula: quotes doubled, both ends of `first:last`, any case; not
    /// the sheet of another workbook, a longer word, text or the escape of a structured reference
    #[test]
    fn a_renamed_sheet_is_renamed_in_every_form_of_a_reference() {
        let r = |f: &str, old: &str, new: &str| crate::rename_refs_in(f, old, new);
        assert_eq!(r("'O''Neil'!A1+1", "O'Neil", "x").as_deref(), Some("x!A1+1"));
        assert_eq!(r("x!A1+X!B2", "x", "O'Neil").as_deref(), Some("'O''Neil'!A1+'O''Neil'!B2"));
        assert_eq!(r("SUM(Apr:Jun!A1)", "Jun", "7 月").as_deref(), Some("SUM('Apr:7 月'!A1)"));
        assert_eq!(r("SUM('4 月:Jun'!A1)", "4 月", "Apr").as_deref(), Some("SUM(Apr:Jun!A1)"));
        assert_eq!(r("[1]x!A1+xx!A1&\"x!A1\"", "x", "y"), None);
        assert_eq!(r("T['#]+x!A1", "x", "y").as_deref(), Some("T['#]+y!A1"));
        for (n, q) in [("A1", "'A1'"), ("R1C1", "'R1C1'"), ("rc", "'rc'"), ("TRUE", "'TRUE'"), ("4月", "'4月'"), ("売上_1", "売上_1"), ("Rate", "Rate")] {
            assert_eq!(crate::quote_sheet(n), q);
        }
    }

    /// Words that a program reads as a number, and a number too large for a cell, are text
    #[test]
    fn nan_and_infinity_are_text() {
        for t in ["nan", "NaN", "inf", "-Infinity", "1e400"] {
            assert_eq!(Cell::input(t).value, Value::Text(t.into()));
        }
        assert_eq!(Cell::input("1e3").value, Value::Number(1000.0));
    }

    /// The text of a value for a file reads back as the same number
    #[test]
    fn the_exact_text_of_a_number() {
        for (n, t) in [(1.0 / 3.0, "0.3333333333333333"), (0.1, "0.1"), (208.33333333333334, "208.33333333333334"), (1500000.0, "1500000")] {
            assert_eq!(Value::Number(n).exact(), t);
        }
        for n in [2.0f64.powi(-40) / 3.0, 1e21 / 7.0, -1e-300 / 3.0] {
            assert_eq!(Value::Number(n).exact().parse::<f64>().unwrap(), n);
        }
    }
}

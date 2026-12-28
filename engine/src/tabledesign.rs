//! **表のデザイン** — 見出しの帯・合計行・縞々・最初と最後の列・範囲へ戻す。
//!
//! 画面(calc のリボンの「表のデザイン」)と **Python の口**(ops の
//! `table_style` / `table_total` / `table_to_range`)が**同じここ**を呼ぶ。
//!
//! 2026-08-16 に calc から移した。理由は記録の穴 — 手で押すと
//! 「この操作はまだ Python で書けません」と註が出ていた(発注者
//! 「これを全部走るようにしろ」)。画面にしか無い操作は、記録しても走らない。
//! **画面と Python が同じ実装を呼ぶなら、穴は原理的に開かない。**

use book::{Cell, Edge, Pos, Sheet, Value};

/// 表の飾り。`td-*` のボタンと1対1
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Deco {
    /// 1行目を見出しの帯に(太字・薄緑・上罫線)
    Header,
    /// 1行おきの縞々
    BandRow,
    /// 1列おきの縞々
    BandCol,
    /// 最初の列を太字に
    FirstCol,
    /// 最後の列を太字に
    LastCol,
}

impl Deco {
    /// Python の口で使う名前(`s["A1:D9"].table_style("header")`)
    pub fn from_name(s: &str) -> Option<Self> {
        Some(match s {
            "header" => Deco::Header,
            "band_row" => Deco::BandRow,
            "band_col" => Deco::BandCol,
            "first_col" => Deco::FirstCol,
            "last_col" => Deco::LastCol,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Deco::Header => "header",
            Deco::BandRow => "band_row",
            Deco::BandCol => "band_col",
            Deco::FirstCol => "first_col",
            Deco::LastCol => "last_col",
        }
    }
}

/// 縞々と見出しの帯の色。**セルの塗りとして書く** — 表の様式に頼らないので、
/// Excel で開いても、表オブジェクトを外しても、見た目が残る
const HEADER_FILL: &str = "D5E8DC";
const BAND_FILL: &str = "F1F6F3";

/// 飾りを掛ける(または外す)。返りは書き替えた欄の数。
///
/// **`on = false` では塗りを剥がさない。** 掛ける前の姿を覚えていないので、
/// 剥がすと「元は水色だった」欄まで白にしてしまう。外すのは表の性質
/// (`TableDef` の旗)だけ — 保存したときに Excel が縞を描かなくなる。
/// 色を消したいときは「書式のクリア」で消す。**できないことを、できるように
/// 見せない。**
pub fn deco(s: &mut Sheet, a: Pos, b: Pos, what: Deco, on: bool) -> usize {
    // 表の中なら、表オブジェクトの旗も合わせる(xlsx へ往復する)
    if let Some(i) = s.tables.iter().position(|t| t.contains(a)) {
        let t = &mut s.tables[i];
        match what {
            Deco::Header => t.header = on,
            Deco::BandRow => t.banded_rows = on,
            Deco::BandCol => t.banded_cols = on,
            Deco::FirstCol => t.first_col = on,
            Deco::LastCol => t.last_col = on,
        }
    }
    if !on {
        return 0;
    }
    let mut n = 0usize;
    for r in a.row..=b.row {
        for c in a.col..=b.col {
            let p = Pos::new(r, c);
            let mut cell = s.get(p).cloned().unwrap_or_default();
            let touched = match what {
                Deco::Header if r == a.row => {
                    cell.fmt.bold = true;
                    cell.fmt.fill = Some(HEADER_FILL.into());
                    cell.fmt.borders.top = Edge::THIN;
                    true
                }
                Deco::BandRow if r > a.row && (r - a.row).is_multiple_of(2) => {
                    cell.fmt.fill = Some(BAND_FILL.into());
                    true
                }
                Deco::BandCol if (c - a.col) % 2 == 1 => {
                    cell.fmt.fill = Some(BAND_FILL.into());
                    true
                }
                Deco::FirstCol if c == a.col => {
                    cell.fmt.bold = true;
                    true
                }
                Deco::LastCol if c == b.col => {
                    cell.fmt.bold = true;
                    true
                }
                _ => false,
            };
            if touched {
                s.set(p, cell);
                n += 1;
            }
        }
    }
    n
}

/// すぐ下の行に中身があるか。**黙って上書きしない**ための確認
pub fn below_used(s: &Sheet, a: Pos, b: Pos) -> bool {
    (a.col..=b.col).any(|c| {
        s.get(Pos::new(b.row + 1, c))
            .map(|cell| !cell.value.display().is_empty() || cell.formula.is_some())
            .unwrap_or(false)
    })
}

/// The total row of a table, as Excel and Euro-Office put it on (ECMA-376 18.5.1.2
/// `totalsRowCount`, 18.5.1.3 `tableColumn@totalsRowFunction` and `@totalsRowLabel`): the word
/// for "Total" in the first column and one `SUBTOTAL` in the last column, `SUBTOTAL(109,…)`
/// when the column holds only numbers and `SUBTOTAL(103,…)` (count) when it holds text. The
/// other cells stay empty until a function is chosen for them. With one column only the
/// formula is written. Returns the number of cells written.
pub fn add_total_row(s: &mut Sheet, a: Pos, b: Pos) -> usize {
    add_total_row_with(s, a, b, "合計", &[])
}

/// [`add_total_row`] with the word for "Total", and with `keep`: what the row held when it was
/// switched off (see `TableDef::total_keep`). When `keep` holds anything it is put back as it was
/// and no default is added.
pub fn add_total_row_with(s: &mut Sheet, a: Pos, b: Pos, label: &str, keep: &[Option<String>]) -> usize {
    let header =
        (a.col..=b.col).any(|c| matches!(s.get(Pos::new(a.row, c)).map(|x| &x.value), Some(Value::Text(_))));
    let from = if header && b.row > a.row { a.row + 1 } else { a.row };
    let total = b.row + 1;
    let restore = keep.iter().any(|k| k.is_some());
    let mut n = 0usize;
    for (i, c) in (a.col..=b.col).enumerate() {
        // Euro-Office counts instead of summing as soon as one cell of the column is not a number
        let all_numbers = (from..=b.row)
            .all(|r| matches!(s.get(Pos::new(r, c)).map(|x| &x.value), None | Some(Value::Empty) | Some(Value::Number(_))));
        let p = Pos::new(total, c);
        let fmt0 = s.get(p).map(|x| x.fmt.clone()).unwrap_or_default();
        let text: Option<String> = if restore {
            keep.get(i).cloned().flatten()
        } else if c == b.col {
            let code = if all_numbers { 109 } else { 103 };
            Some(format!("=SUBTOTAL({code},{}:{})", Pos::new(from, c).a1(), Pos::new(b.row, c).a1()))
        } else if c == a.col {
            Some(label.to_string())
        } else {
            None
        };
        let mut cell = text.map(|t| Cell::input(&t)).unwrap_or_default();
        cell.fmt = fmt0;
        cell.fmt.bold = true;
        cell.fmt.borders.top = Edge::THIN;
        s.set(p, cell);
        n += 1;
    }
    // 表の中なら「合計行がある」を立てる(xlsx へ往復する)
    if let Some(i) = s.tables.iter().position(|t| t.contains(a)) {
        s.tables[i].totals = true;
        s.tables[i].total_keep.clear();
        if s.tables[i].b.row < total {
            s.tables[i].b.row = total;
        }
    }
    n
}

/// What the total row of a table holds now, one entry per column, in the form
/// `TableDef::total_keep` keeps it: a formula as `=…`, a text or a number as shown, `None` for
/// an empty cell.
pub fn total_row_contents(s: &Sheet, t: &book::TableDef) -> Vec<Option<String>> {
    (t.a.col..=t.b.col)
        .map(|c| {
            let cell = s.get(Pos::new(t.b.row, c))?;
            if let Some(f) = &cell.formula {
                return Some(format!("={}", f.trim_start_matches('=')));
            }
            let v = cell.value.display();
            (!v.is_empty()).then_some(v)
        })
        .collect()
}

/// 表オブジェクトを外して普通の範囲に戻す。**書式と式は残る。**
/// 返りは外した表の名前(その場所に表が無ければ `None`)
pub fn to_range(s: &mut Sheet, at: Pos) -> Option<String> {
    let i = s.tables.iter().position(|t| t.contains(at))?;
    Some(s.tables.remove(i).name)
}

/// [`to_range`] that first writes the look the table's style gave each cell into the cell's
/// own format (a fill, a font colour, bold, edges it did not state itself), so that the range
/// looks as the table did, as Excel's Convert to Range does. `theme` is the book's theme colours,
/// `style_of` gives its cell styles.
pub fn to_range_keeping_look(s: &mut Sheet, at: Pos, theme: &[String], style_of: book::table_style::StyleOf) -> Option<String> {
    let t = s.tables.iter().find(|t| t.contains(at))?;
    let cells = (t.a.row..=t.b.row).flat_map(|r| (t.a.col..=t.b.col).map(move |c| Pos::new(r, c)));
    let dressed: Vec<_> = cells
        .filter_map(|p| {
            let mut cell = s.get(p).cloned().unwrap_or_default();
            book::table_style::dress(s, theme, style_of, p, &mut cell.fmt).then_some((p, cell))
        })
        .collect();
    for (p, cell) in dressed {
        s.set(p, cell);
    }
    to_range(s, at)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one_table() -> Sheet {
        let mut s = Sheet::default();
        for (r, row) in [["品", "数"], ["鉛筆", "3"], ["消しゴム", "5"]].iter().enumerate() {
            for (c, v) in row.iter().enumerate() {
                s.set(Pos::new(r as u32, c as u32), Cell::input(v));
            }
        }
        s
    }

    #[test]
    fn the_header_band_covers_only_the_first_row() {
        let mut s = one_table();
        let n = deco(&mut s, Pos::new(0, 0), Pos::new(2, 1), Deco::Header, true);
        assert_eq!(n, 2, "1行目の2欄だけ");
        assert!(s.get(Pos::new(0, 0)).unwrap().fmt.bold);
        assert!(!s.get(Pos::new(1, 0)).unwrap().fmt.bold, "2行目は触らない");
    }

    #[test]
    fn removing_the_design_keeps_the_fill() {
        // 掛ける前の姿を覚えていないので、剥がすと元の色まで消える。
        // 外すのは表の旗だけ、が約束(できないことをできるように見せない)
        let mut s = one_table();
        deco(&mut s, Pos::new(0, 0), Pos::new(2, 1), Deco::Header, true);
        let n = deco(&mut s, Pos::new(0, 0), Pos::new(2, 1), Deco::Header, false);
        assert_eq!(n, 0);
        assert!(s.get(Pos::new(0, 0)).unwrap().fmt.bold, "塗りは残る");
    }

    #[test]
    fn the_total_row_puts_sum_only_in_numeric_columns() {
        let mut s = one_table();
        add_total_row(&mut s, Pos::new(0, 0), Pos::new(2, 1));
        assert_eq!(s.get(Pos::new(3, 0)).unwrap().value.display(), "合計");
        assert_eq!(s.get(Pos::new(3, 1)).unwrap().formula.as_deref(), Some("SUBTOTAL(109,B2:B3)"));
    }

    #[test]
    fn the_total_row_has_the_word_first_and_one_function_last_as_excel() {
        let mut s = Sheet::default();
        for (r, row) in [["品", "日付", "数", "備考"], ["鉛筆", "45000", "3", "a"], ["消しゴム", "45001", "5", "b"]].iter().enumerate() {
            for (c, v) in row.iter().enumerate() {
                s.set(Pos::new(r as u32, c as u32), Cell::input(v));
            }
        }
        add_total_row(&mut s, Pos::new(0, 0), Pos::new(2, 3));
        assert_eq!(s.get(Pos::new(3, 0)).unwrap().value.display(), "合計");
        // The date and number columns are left empty
        for c in 1..=2 {
            let cell = s.get(Pos::new(3, c)).unwrap();
            assert!(cell.formula.is_none() && cell.value.display().is_empty(), "column {c} must stay empty");
        }
        // The last column holds text: a count (103)
        assert_eq!(s.get(Pos::new(3, 3)).unwrap().formula.as_deref(), Some("SUBTOTAL(103,D2:D3)"));
    }

    #[test]
    fn a_table_of_one_column_gets_only_the_formula() {
        let mut s = Sheet::default();
        for (r, v) in ["数", "3", "5"].iter().enumerate() {
            s.set(Pos::new(r as u32, 0), Cell::input(v));
        }
        add_total_row(&mut s, Pos::new(0, 0), Pos::new(2, 0));
        assert_eq!(s.get(Pos::new(3, 0)).unwrap().formula.as_deref(), Some("SUBTOTAL(109,A2:A3)"));
    }

    #[test]
    fn what_the_row_held_is_put_back_instead_of_the_defaults() {
        let mut s = one_table();
        s.tables.push(book::TableDef { a: Pos::new(0, 0), b: Pos::new(2, 1), ..Default::default() });
        add_total_row_with(&mut s, Pos::new(0, 0), Pos::new(2, 1), "Total", &[Some("Gesamt".into()), Some("=SUBTOTAL(101,B2:B3)".into())]);
        assert_eq!(s.get(Pos::new(3, 0)).unwrap().value.display(), "Gesamt");
        assert_eq!(s.get(Pos::new(3, 1)).unwrap().formula.as_deref(), Some("SUBTOTAL(101,B2:B3)"));
        let t = s.tables[0].clone();
        assert!(t.totals && t.b.row == 3);
        let kept = total_row_contents(&s, &t);
        assert_eq!(kept, vec![Some("Gesamt".to_string()), Some("=SUBTOTAL(101,B2:B3)".to_string())]);
    }

    #[test]
    fn converting_to_a_range_keeps_the_look_of_the_table_style() {
        let mut s = one_table();
        s.tables.push(book::TableDef {
            name: "T".into(),
            a: Pos::new(0, 0),
            b: Pos::new(2, 1),
            ..Default::default()
        });
        assert!(s.get(Pos::new(0, 0)).unwrap().fmt.fill.is_none());
        let name = to_range_keeping_look(&mut s, Pos::new(1, 0), &[], &|_| None);
        assert_eq!(name.as_deref(), Some("T"));
        assert!(s.tables.is_empty());
        // The header row of TableStyleMedium2 is bold on a blue fill
        let h = &s.get(Pos::new(0, 0)).unwrap().fmt;
        assert!(h.bold && h.fill.is_some(), "{h:?}");
    }

    #[test]
    fn name_and_spelling_round_trip() {
        for d in [Deco::Header, Deco::BandRow, Deco::BandCol, Deco::FirstCol, Deco::LastCol] {
            assert_eq!(Deco::from_name(d.name()), Some(d));
        }
        assert_eq!(Deco::from_name("なにか"), None);
    }
}

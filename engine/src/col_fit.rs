//! **Columns that are made wider for the numbers put into them.**
//!
//! A number never runs out of its cell: one that does not fit shows as `#`. As Euro-Office
//! (`_addCellTextToCache`, sdkjs cell/view/WorksheetView.js) and Excel do, a number or a date
//! that is entered makes its column wider, unless the column was given a width. A
//! `.sheet.adoc` has no widths of its own, so the columns its look says nothing about are
//! fitted when it is opened.
//!
//! The widths made here are also in [`book::Sheet::col_mm_auto`]. The look of a `.sheet.adoc`
//! leaves them out: they are made again at the next opening.

use book::{Book, CellFormat, Pos, Value};
use std::collections::{BTreeMap, HashMap};

const PX_PER_MM: f32 = 96.0 / 25.4;
/// What the screen keeps clear beside a number, the line of the grid, and a pixel for the
/// rounding of the zooms
const CLEAR_PX: f32 = 7.0;
/// Excel shows a number without a format with at most 11 characters
const GENERAL_LEN: usize = 11;

/// The advances (em) of the letters met, one table for each face
#[derive(Default)]
struct Advances(HashMap<(String, bool, bool), HashMap<char, f32>>);

impl Advances {
    fn width_px(&mut self, text: &str, f: &CellFormat, std: Option<&(String, f32)>) -> f32 {
        let name = f.font.as_deref().or(std.map(|s| s.0.as_str())).unwrap_or("");
        let pt = f.size_c.map(|c| c as f32 / 100.0).or(std.map(|s| s.1).filter(|p| *p > 0.0)).unwrap_or(book::DEFAULT_CELL_PT);
        let table = self.0.entry((name.to_string(), f.bold, f.italic)).or_default();
        let em: f32 = text
            .chars()
            .map(|c| {
                *table.entry(c).or_insert_with(|| {
                    let named = (!name.is_empty()).then_some(name);
                    crate::font::letter_advance_em(named, f.bold, f.italic, c).unwrap_or(if c.is_ascii() { 0.56 } else { 1.0 })
                })
            })
            .sum();
        em * pt * 96.0 / 72.0
    }
}

/// The text of a number that has to be seen whole. Without a number format the decimals can
/// go, so only the whole part counts (Euro-Office, `dropDecimalAutofit`)
fn whole_text(n: f64, code: Option<&str>, date1904: bool) -> String {
    if code.is_some_and(|c| !c.is_empty() && !c.eq_ignore_ascii_case("general")) {
        return book::format_value(&Value::Number(n), code, date1904);
    }
    let shown = Value::Number(n).display();
    let whole = if shown.contains('E') { shown } else { shown.split('.').next().unwrap_or_default().to_string() };
    if whole.len() <= GENERAL_LEN {
        return whole;
    }
    book::general_candidates(n).into_iter().find(|s| s.len() <= GENERAL_LEN).unwrap_or(whole)
}

/// Makes the columns wide enough for the numbers of the cells from `a` to `b` of sheet `si`.
/// Gives the columns that changed, with the width and the automatic width they had.
///
/// Left as they are: columns with a width that was given, hidden columns, and cells that are
/// merged over columns, turned, or shrunk to fit.
pub fn widen(book: &mut Book, si: usize, a: Pos, b: Pos) -> Vec<(u32, Option<f32>, Option<f32>)> {
    let (basis, std, date1904) = (book.col_basis, book.default_font.clone(), book.date1904);
    let Some(sh) = book.sheets.get_mut(si).filter(|s| s.data.is_none()) else { return Vec::new() };
    let given = |c: &u32| sh.col_hidden.contains(c) || sh.col_mm.get(c).is_some_and(|w| sh.col_mm_auto.get(c) != Some(w));
    let mut advances = Advances::default();
    let mut need: BTreeMap<u32, f32> = BTreeMap::new();
    for (p, cell) in sh.cells.range(Pos::new(a.row, 0)..=Pos::new(b.row, u32::MAX)) {
        let Value::Number(n) = cell.value else { continue };
        let f = &cell.fmt;
        if p.col < a.col || p.col > b.col || given(&p.col) || f.shrink || f.rotation.is_some_and(|r| r != 0) {
            continue;
        }
        if sh.merges.iter().any(|(x, y)| x.col < y.col && (x.row..=y.row).contains(&p.row) && (x.col..=y.col).contains(&p.col)) {
            continue;
        }
        let text = whole_text(n, f.number_format.as_deref(), date1904);
        let px = text.lines().map(|l| advances.width_px(l, f, std.as_ref())).fold(0.0, f32::max);
        // Wide enough on the screen, and on paper, where a column can be narrower
        let screen = (px + CLEAR_PX).ceil() / PX_PER_MM;
        let paper = (px + CLEAR_PX) / PX_PER_MM / basis.print_col_mm(1.0);
        let mm = need.entry(p.col).or_insert(0.0);
        *mm = mm.max(screen).max(paper);
    }
    let mut changed = Vec::new();
    for (c, mm) in need {
        let mm = mm.min(basis.chars_to_mm(255.0));
        if mm > sh.col_width_mm(c, &basis) {
            changed.push((c, sh.col_mm.insert(c, mm), sh.col_mm_auto.insert(c, mm)));
        }
    }
    changed
}

/// [`widen`] for every cell of the workbook
pub fn widen_all(book: &mut Book) {
    for si in 0..book.sheets.len() {
        widen(book, si, Pos::new(0, 0), Pos::new(u32::MAX, u32::MAX));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use book::Cell;

    fn put(b: &mut Book, at: &str, n: f64, code: Option<&str>) -> Pos {
        let p = Pos::parse(at).unwrap();
        let fmt = CellFormat { number_format: code.map(str::to_string), ..Default::default() };
        b.sheets[0].set(p, Cell { formula: None, value: Value::Number(n), fmt });
        p
    }

    #[test]
    fn a_long_date_makes_its_column_wider_once() {
        let mut b = Book::new();
        let p = put(&mut b, "B2", 46053.5, Some("yyyy/mm/dd hh:mm:ss"));
        let before = b.sheets[0].col_width_mm(1, &b.col_basis);
        assert_eq!(widen(&mut b, 0, p, p), [(1, None, None)]);
        let wide = b.sheets[0].col_mm[&1];
        assert!(wide > before * 1.3, "{before} -> {wide}");
        assert!(widen(&mut b, 0, p, p).is_empty());
        // A longer one makes it wider again; a shorter one leaves it
        let q = put(&mut b, "B3", 46053.5, Some("yyyy\"年\"mm\"月\"dd\"日\" hh:mm:ss"));
        assert_eq!(widen(&mut b, 0, q, q), [(1, Some(wide), Some(wide))]);
        let q = put(&mut b, "B4", 1.0, None);
        assert!(widen(&mut b, 0, q, q).is_empty());
    }

    #[test]
    fn a_column_with_a_width_of_its_own_stays() {
        let mut b = Book::new();
        let p = put(&mut b, "A1", 46053.5, Some("yyyy/mm/dd hh:mm:ss"));
        b.sheets[0].col_mm.insert(0, 8.0);
        assert!(widen(&mut b, 0, p, p).is_empty());
        b.sheets[0].col_mm.clear();
        b.sheets[0].merges.push((p, Pos::new(0, 1)));
        assert!(widen(&mut b, 0, p, p).is_empty());
    }

    #[test]
    fn decimals_without_a_format_do_not_count() {
        assert_eq!(whole_text(1.0 / 3.0, None, false), "0");
        assert_eq!(whole_text(-1234.5678, None, false), "-1234");
        assert_eq!(whole_text(123456789012.0, None, false), "1.23457E+11");
        assert_eq!(whole_text(0.5, Some("0.00%"), false), "50.00%");
        let mut b = Book::new();
        let p = put(&mut b, "A1", 0.123456789012, None);
        assert!(widen(&mut b, 0, p, p).is_empty());
    }
}

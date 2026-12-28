//! **How tall Excel makes a row that has no height of its own.**
//!
//! ECMA-376 gives a row's height in `ht` (18.3.1.73) and says nothing of how
//! to work one out when the file leaves it out. Excel then fits the row to
//! its cells when it opens the file: a bigger font makes the row taller, and
//! so do the lines of a cell that wraps. A file that Excel saved always has
//! the `ht`, but a workbook made by another program (including what
//! officework wrote before) often does not, and its rows came out as tall as
//! the default row whatever they held.
//!
//! The height of a line is what Excel measured: `row_fit.txt` has it for the
//! fonts of a Japanese Office and every size from 6 to 72pt
//! (`tools/gen_row_fit.py`, Excel 16.0.20527 on Windows 11, 2026-11-04). The
//! rest is the rule Excel showed in those measures:
//!
//! * a row is as tall as its tallest cell, and no shorter than the default row;
//! * a cell is as tall as its lines: one, or the lines of a wrapped text (a
//!   newline starts a line only in a cell that wraps), each as tall as a line
//!   of its font and size;
//! * a text is wrapped at the column's width less 5 pixels, as Excel keeps
//!   the grid line and the padding out of it;
//! * a merged cell does not fit its rows, nor does a hidden row.

use std::collections::HashMap;
use std::ops::RangeInclusive;
use std::sync::OnceLock;

use crate::{ColBasis, Pos, Sheet, Value};

/// The pixels of a column that hold no text (padding and the grid line)
const COLUMN_PAD_PX: f32 = 5.0;
/// Excel stops a row at 409.5pt
const MAX_ROW_PT: f32 = 409.5;
const FIRST_PT: f32 = 6.0;
const LAST_PT: f32 = 72.0;

/// A font name as the table keys it: no spaces, lower case, the full-width
/// letters of "ＭＳ" as ASCII, and the English names Excel also takes
fn key(name: &str) -> String {
    let k: String = name
        .chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(|c| c.to_lowercase())
        .map(|c| match c { 'ｍ' => 'm', 'ｓ' => 's', 'ｐ' => 'p', _ => c })
        .collect();
    match k.as_str() {
        "yugothic" => "游ゴシック".into(),
        "yumincho" => "游明朝".into(),
        "mspgothic" => "mspゴシック".into(),
        "msgothic" => "msゴシック".into(),
        "mspmincho" => "msp明朝".into(),
        "msmincho" => "ms明朝".into(),
        "meiryo" => "メイリオ".into(),
        _ => k,
    }
}

fn table() -> &'static HashMap<String, Vec<f32>> {
    static T: OnceLock<HashMap<String, Vec<f32>>> = OnceLock::new();
    T.get_or_init(|| {
        let mut t = HashMap::new();
        for line in include_str!("row_fit.txt").lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((names, vals)) = line.split_once(':') else { continue };
            let vals: Vec<f32> = vals.split_whitespace().filter_map(|v| v.parse().ok()).collect();
            for n in names.split('|') {
                t.insert(key(n), vals.clone());
            }
        }
        t
    })
}

/// **The height of a line (pixels at 96 dpi) in the font and size Excel
/// measured**, or None for a font that was not measured
pub fn line_px(font: &str, pt: f32) -> Option<f32> {
    let vals = table().get(&key(font))?;
    // Half points; above the last size the height grows with the size
    let at = |p: f32| vals[(((p - FIRST_PT) * 2.0).round().max(0.0) as usize).min(vals.len() - 1)];
    if pt > LAST_PT {
        return Some(at(LAST_PT) * pt / LAST_PT);
    }
    Some(at(pt.max(FIRST_PT)))
}

fn default_table() -> &'static HashMap<String, Vec<(f32, f32)>> {
    static T: OnceLock<HashMap<String, Vec<(f32, f32)>>> = OnceLock::new();
    T.get_or_init(|| {
        let mut t = HashMap::new();
        for line in include_str!("row_default.txt").lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((names, vals)) = line.split_once(':') else { continue };
            let vals: Vec<(f32, f32)> = vals
                .split_whitespace()
                .filter_map(|v| v.split_once('='))
                .filter_map(|(s, p)| Some((s.parse().ok()?, p.parse().ok()?)))
                .collect();
            for n in names.split('|') {
                t.insert(key(n), vals.clone());
            }
        }
        t
    })
}

/// **The height of the default row (pixels at 96 dpi) of a workbook whose
/// standard font is `font` at `pt`**: the row of a sheet with no
/// `sheetFormatPr`, which Excel makes as tall as a line of that font
/// (ECMA-376 18.3.1.81 leaves the height out when the file does not give it).
/// None for a font that was not measured.
pub fn default_row_px(font: &str, pt: f32) -> Option<f32> {
    if let Some(px) = default_table()
        .get(&key(font))
        .and_then(|v| v.iter().find(|(s, _)| (*s - pt).abs() < 0.01))
        .map(|(_, px)| *px)
    {
        return Some(px);
    }
    line_px(font, pt).map(f32::floor)
}

/// The width of a space (em) in the fonts Office ships, read from the fonts in PDFs that Excel 16
/// and Word 16 made (2026-12-28). The face that stands for one here may have another
const SPACE_EM: &[(&str, f32)] = &[
    ("Meiryo UI", 0.34),
    ("ＭＳ 明朝", 0.5),
    ("ＭＳ ゴシック", 0.5),
    ("Aptos", 0.203),
    ("Arial", 0.278),
    ("Calibri", 0.226),
    ("Cambria", 0.22),
    ("Century Gothic", 0.277),
    ("Garamond", 0.25),
    ("Gill Sans MT", 0.278),
    ("Segoe UI", 0.274),
    ("Times New Roman", 0.25),
    ("Trebuchet MS", 0.301),
];

/// **One step of indentation (points)**: three spaces of the standard font of the book (ECMA-376
/// 18.8.1 `indent`), whatever the font of the cell. Excel 16 prints it with this width at every
/// scale: 11.2pt with Meiryo UI 11pt at 34% as at 100% (2026-12-28)
pub fn indent_pt(standard: &str, pt: f32) -> f32 {
    let k = key(standard);
    let em = SPACE_EM.iter().find(|(n, _)| key(n) == k).map(|(_, em)| *em);
    let pt = if pt > 0.0 { pt } else { crate::DEFAULT_CELL_PT };
    3.0 * pt * em.unwrap_or_else(|| crate::cell_wrap::char_em(standard, ' '))
}

/// A line's height in pixels for a font that may be unnamed or unknown: the
/// book's standard font stands in for one not measured, and Yu Gothic (what
/// Excel sets a font with no name in) for that
fn line_of(font: &str, pt: f32, standard: &str) -> f32 {
    line_px(font, pt)
        .or_else(|| line_px(standard, pt))
        .or_else(|| line_px("游ゴシック", pt))
        .unwrap_or(pt * 4.0 / 3.0 * 1.667)
}

/// **How many lines a text takes** in `avail` pixels, set at `em_px` pixels to
/// the em in `font`. It is [`crate::cell_wrap::line_ranges`], the routine the
/// page is drawn with, counted with the widths of the font when `paper` has
/// told the book how to measure it
fn lines_of_in(text: &str, font: &str, avail: f32, em_px: f32) -> usize {
    crate::cell_wrap::count_lines(text, avail, |c| crate::cell_wrap::char_em(font, c) * em_px)
}

#[cfg(test)]
fn lines_of(text: &str, avail: f32, em_px: f32) -> usize {
    lines_of_in(text, "", avail, em_px)
}

/// **Fit the rows of a sheet that have no height** to what they hold, as
/// Excel does when it opens the file. The heights go in `row_height`, and in
/// `row_height_auto` so that saving writes them without `customHeight`.
///
/// `standard` is the book's standard font (name, points).
pub fn fit_rows(sh: &mut Sheet, standard: Option<&(String, f32)>, basis: &ColBasis) {
    fit_some(sh, 0..=u32::MAX, standard, basis);
}

/// [`fit_rows`] for the rows of `rows` only
fn fit_some(sh: &mut Sheet, rows: RangeInclusive<u32>, standard: Option<&(String, f32)>, basis: &ColBasis) {
    let (std_name, std_pt) = standard
        .map(|(n, p)| (n.clone(), if *p > 0.0 { *p } else { crate::DEFAULT_CELL_PT }))
        .unwrap_or((String::new(), crate::DEFAULT_CELL_PT));
    // A font with no name is set by Excel in Yu Gothic (Japanese) or Calibri
    let std_named = if std_name.is_empty() {
        if crate::unnamed_digit_em() > 0.55 { "游ゴシック".to_string() } else { "Calibri".to_string() }
    } else {
        std_name
    };
    // The row nobody told the height of: the sheet's default, else the
    // default row of the standard font. A sheet with no `sheetFormatPr` gets
    // that height as its default, so that the rows it draws, fits and prints
    // are as tall as Excel makes them (they were 18.75pt whatever the font)
    let std_line = line_of(&std_named, std_pt, "游ゴシック");
    if sh.default_row_height.is_none() {
        sh.default_row_height = default_row_px(&std_named, std_pt).map(|px| px * 0.75);
    }
    let floor = sh.default_row_height.unwrap_or(std_line * 0.75);
    let step = indent_pt(&std_named, std_pt);
    // The lines were measured in a workbook of Yu Gothic, where a line of the
    // standard font is the default row. Where the file's default row is a
    // pixel or two lower than a line of its standard font (MS PGothic 11pt:
    // 19 pixels for a line of 19.25), the same pixels come off a row that grows
    let delta = std_line - floor / 0.75;
    let delta = if (0.0..=2.0).contains(&delta) { delta } else { 0.0 };
    let mut want: HashMap<u32, f32> = HashMap::new();
    for (p, cell) in sh.cells.range(Pos::new(*rows.start(), 0)..=Pos::new(*rows.end(), u32::MAX)) {
        if sh.row_height.contains_key(&p.row) || sh.row_hidden.contains(&p.row) {
            continue;
        }
        let pt = cell.fmt.size_c.map_or(std_pt, |c| c as f32 / 100.0);
        let font = cell.fmt.font.as_deref();
        let line = line_of(font.unwrap_or(&std_named), pt, &std_named);
        let lines = match &cell.value {
            Value::Empty => continue,
            Value::Text(text) => {
                if text.is_empty() || cell.fmt.rotation.is_some_and(|r| r != 0) {
                    continue;
                }
                if cell.fmt.wrap && !cell.fmt.shrink {
                    let col_px = sh.col_width_mm(p.col, basis) * 96.0 / 25.4;
                    let indent = if cell.fmt.indent > 0 { f32::from(cell.fmt.indent) * step / 0.75 } else { 0.0 };
                    lines_of_in(text, font.unwrap_or(&std_named), (col_px - COLUMN_PAD_PX - indent).max(1.0), pt * 4.0 / 3.0)
                } else {
                    1
                }
            }
            // A number or a date is one line, in its size
            _ => 1,
        };
        // A font whose rows Excel was not measured for is drawn in the step of its own
        // height (`cell_wrap::line_pitch`, the page's routine): the row holds exactly
        // the lines that are drawn, with a pixel of padding above and below
        let drawn = if lines > 1 && line_px(font.unwrap_or(&std_named), pt).is_none() {
            crate::cell_wrap::line_pitch(font.unwrap_or(&std_named), pt, basis.dpi == 96.0)
                .map(|(last, step)| ((lines - 1) as f32 * step + last) / 0.75 + 2.0)
        } else {
            None
        };
        let px = drawn.unwrap_or(if lines == 1 { line } else { (lines as f32 * line).round() }) - delta;
        // The guide of the cell stands over its text, in a row of its own height (ECMA-376
        // 18.3.1.73 gives no amount; see `phonetic.rs`)
        let px = px + crate::guide_extra_pt(sh, *p) / 0.75;
        note(&mut want, *p, px, sh);
    }
    for (row, px) in want {
        let pt = (px * 0.75).min(MAX_ROW_PT);
        if pt > floor + 0.01 {
            sh.row_height.insert(row, pt);
            sh.row_height_auto.insert(row, pt);
        }
    }
}

/// **Fit again the rows whose height is automatic**, after a cell changed.
/// A height that is in `row_height_auto` with the same value as in
/// `row_height` was made by [`fit_rows`] (or read without `customHeight`),
/// so it is dropped and worked out anew. Heights set by hand stay.
pub fn refit_rows(sh: &mut Sheet, standard: Option<&(String, f32)>, basis: &ColBasis) {
    refit_some(sh, 0..=u32::MAX, standard, basis);
}

/// [`refit_rows`] for the rows of `rows` only: the others keep the height they have (one from a
/// file was measured by the program that wrote it), and a long sheet is not measured again
pub fn refit_some(sh: &mut Sheet, rows: RangeInclusive<u32>, standard: Option<&(String, f32)>, basis: &ColBasis) {
    let auto: Vec<u32> = sh
        .row_height_auto
        .range(rows.clone())
        .filter(|(r, h)| sh.row_height.get(r) == Some(h))
        .map(|(r, _)| *r)
        .collect();
    for r in auto {
        sh.row_height.remove(&r);
        sh.row_height_auto.remove(&r);
    }
    fit_some(sh, rows, standard, basis);
}

/// Keep the tallest height of a row; a cell inside a merge counts for nothing
fn note(want: &mut HashMap<u32, f32>, p: Pos, px: f32, sh: &Sheet) {
    if sh.merges.iter().any(|(a, b)| (a.row..=b.row).contains(&p.row) && (a.col..=b.col).contains(&p.col)) {
        return;
    }
    let e = want.entry(p.row).or_insert(0.0);
    if px > *e {
        *e = px;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Cell;

    /// What Excel 16.0.20527 gave a row of one line in each size (2026-11-04)
    #[test]
    fn a_line_is_as_tall_as_excel_made_it() {
        // 12, 14, 16, 18, 20, 24 and 36pt Yu Gothic: 19.5, 24, 25.5, 30, 33,
        // 39.75 and 58.5pt rows
        for (pt, row_pt) in [(12.0, 19.5), (14.0, 24.0), (16.0, 25.5), (18.0, 30.0), (20.0, 33.0), (24.0, 39.75), (36.0, 58.5)] {
            assert_eq!(line_px("游ゴシック", pt).unwrap() * 0.75, row_pt, "{pt}pt");
            assert_eq!(line_px("Yu Gothic", pt), line_px("游ゴシック", pt));
        }
        // MS PGothic and MS Mincho are of one height (in a workbook whose
        // standard font is Yu Gothic)
        assert_eq!(line_px("ＭＳ Ｐゴシック", 14.0), Some(24.0));
        assert_eq!(line_px("MS Mincho", 14.0), Some(24.0));
        assert_eq!(line_px("そんな書体", 14.0), None);
    }

    /// A row without a height that holds a cell with its phonetic guide is fitted to the text and
    /// the guide together; a row with a height of its own is not touched
    #[test]
    fn a_row_without_a_height_holds_the_guide_too() {
        let std = ("游ゴシック".to_string(), 11.0);
        let mut plain = Sheet::default();
        plain.set(Pos::new(0, 0), crate::Cell::input("斎藤"));
        fit_rows(&mut plain, Some(&std), &ColBasis::default());
        let base = plain.row_height.get(&0).copied().unwrap_or_else(|| plain.default_row_height.unwrap());

        let mut sh = Sheet::default();
        sh.set(Pos::new(0, 0), crate::Cell::input("斎藤"));
        sh.set(Pos::new(1, 0), crate::Cell::input("田中"));
        sh.row_height.insert(1, 30.0);
        for r in [0, 1] {
            sh.phonetics.insert(Pos::new(r, 0), "サイトウ".into());
            sh.phonetic_show.insert(Pos::new(r, 0));
        }
        fit_rows(&mut sh, Some(&std), &ColBasis::default());
        let want = base + 11.0 * crate::GUIDE_SCALE * crate::GUIDE_LINE;
        assert!((sh.row_height[&0] - want).abs() < 1.0, "{} vs {want}", sh.row_height[&0]);
        assert_eq!(sh.row_height_auto.get(&0), sh.row_height.get(&0));
        assert_eq!(sh.row_height[&1], 30.0);
        assert!(!sh.row_height_auto.contains_key(&1));
    }

    #[test]
    fn refit_follows_a_changed_cell_and_keeps_hand_set_heights() {
        let std = ("游ゴシック".to_string(), 11.0);
        let basis = ColBasis::default();
        let mut sh = Sheet::default();
        sh.set_col_xlsx(0, 10.0, &basis);
        let wrap = crate::CellFormat { wrap: true, ..Default::default() };
        for r in 0..2 {
            sh.set(Pos { row: r, col: 0 }, Cell { formula: None, value: Value::Text("短い".into()), fmt: wrap.clone() });
        }
        fit_rows(&mut sh, Some(&std), &basis);
        let one = sh.default_row_height.unwrap();
        sh.row_height.insert(1, 40.0);
        let long = "とても長い品名がここに入ります".to_string();
        for r in 0..2 {
            sh.set(Pos { row: r, col: 0 }, Cell { formula: None, value: Value::Text(long.clone()), fmt: wrap.clone() });
        }
        refit_rows(&mut sh, Some(&std), &basis);
        assert!(sh.row_height[&0] > one + 10.0);
        assert!(sh.row_height_auto.contains_key(&0));
        assert_eq!(sh.row_height[&1], 40.0);
        // Only the rows asked for are measured again
        let high = sh.row_height[&0];
        sh.set(Pos { row: 0, col: 0 }, Cell { formula: None, value: Value::Text("短".into()), fmt: wrap.clone() });
        refit_some(&mut sh, 1..=9, Some(&std), &basis);
        assert_eq!(sh.row_height[&0], high);
        // Back to short text: the automatic height goes away
        sh.set(Pos { row: 0, col: 0 }, Cell { formula: None, value: Value::Text("短".into()), fmt: wrap });
        refit_rows(&mut sh, Some(&std), &basis);
        assert!(!sh.row_height.contains_key(&0));
    }

    /// The default row of a sheet with no `sheetFormatPr` is a line of the
    /// standard font: 18.75pt for Yu Gothic 11pt, 15pt for Calibri 11pt,
    /// 14.25pt for MS PGothic 11pt (Excel 16.0.20527, 2026-11-04)
    #[test]
    fn the_default_row_follows_the_standard_font() {
        assert_eq!(default_row_px("游ゴシック", 11.0), Some(25.0));
        assert_eq!(default_row_px("Calibri", 11.0), Some(20.0));
        assert_eq!(default_row_px("Meiryo UI", 11.0), Some(21.0));
        assert_eq!(default_row_px("ＭＳ Ｐゴシック", 11.0), Some(19.0));
        assert_eq!(default_row_px("MS PGothic", 11.0), Some(19.0));
        assert_eq!(default_row_px("そんな書体", 11.0), None);

        let mut sh = Sheet::default();
        assert_eq!(sh.default_row_height, None);
        fit_rows(&mut sh, Some(&("ＭＳ Ｐゴシック".to_string(), 11.0)), &ColBasis::default());
        assert_eq!(sh.default_row_height, Some(14.25));
        // What the file says is not touched
        let mut sh = Sheet { default_row_height: Some(15.0), ..Default::default() };
        fit_rows(&mut sh, Some(&("ＭＳ Ｐゴシック".to_string(), 11.0)), &ColBasis::default());
        assert_eq!(sh.default_row_height, Some(15.0));
    }

    /// Twenty full-width characters in a column of 10 digits (80 pixels) take
    /// four lines of 11pt, and seven lines of 14pt (Excel: 75pt and 168pt)
    #[test]
    fn full_width_text_breaks_where_excel_breaks_it() {
        let t = "あいうえおかきくけこさしすせそたちつてと";
        // The em is a whole number of pixels: 15 for 11pt, 19 for 14pt
        assert_eq!(lines_of(t, 75.0, 15.0), 4);
        assert_eq!(lines_of(t, 75.0, 19.0), 7);
        assert_eq!(lines_of("a\nb\nc", 75.0, 14.67), 3);
        // Latin letters are set by their average width, so a text of words
        // breaks about where Excel does (it took 5 lines)
        let words = lines_of("abc def ghi jkl mno pqr stu vwx yz abc def", 75.0, 15.0);
        assert!((4..=6).contains(&words), "{words} lines");
    }
}

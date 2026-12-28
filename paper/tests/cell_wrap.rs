//! A wrapped cell is broken by `book::cell_wrap`, which the drawing and the row
//! fit share: no line begins with a prohibited character, and the row is as
//! tall as the lines that are drawn.

use book::{Cell, CellFormat, ColBasis, Pos, Sheet, Value};
use paper::grid::{sheet_leaves_fonts, PrintSetup};
use paper::Paper;

const NAMES: [&str; 3] = [
    "（長い名前の確かめ）防火用の両開きの扉、鍵と読み取り部と閉める金具と付属の部品の一式 型番AB-CD",
    "見本の品物の名前、とても長いので何行かになります、読点が行の頭に来ないか。確かめます）",
    "第一の部品（取付金具）と第二の部品（調整用の板）、および第三の部品（予備）の一式です。",
];

/// The sheet of one wrapped cell in a column `width` characters wide
fn sheet(text: &str, width: f32) -> Sheet {
    let basis = ColBasis::default();
    let mut sh = Sheet::default();
    sh.set_col_xlsx(0, width, &basis);
    let fmt = CellFormat { wrap: true, ..Default::default() };
    sh.set(Pos::new(0, 0), Cell { formula: None, value: Value::Text(text.into()), fmt });
    let std = ("游ゴシック".to_string(), 11.0f32);
    book::row_fit::fit_rows(&mut sh, Some(&std), &basis);
    sh
}

/// The lines as drawn: the pieces of the first row, by their height on the page
fn drawn(sh: &Sheet) -> Vec<String> {
    let setup = PrintSetup::default();
    let leaves = sheet_leaves_fonts(sh, Paper::default(), &setup, &[String::new()]).unwrap();
    let mut pieces: Vec<(i32, f32, String)> = leaves[0]
        .pieces
        .iter()
        .map(|p| ((p.y_mm * 100.0).round() as i32, p.x_mm, p.text.clone()))
        .collect();
    pieces.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.partial_cmp(&b.1).unwrap()));
    let mut lines: Vec<(i32, String)> = Vec::new();
    for (y, _, t) in pieces {
        match lines.last_mut() {
            Some((ly, s)) if *ly == y => s.push_str(&t),
            _ => lines.push((y, t)),
        }
    }
    lines.into_iter().map(|l| l.1).collect()
}

fn setup() {
    paper::grid::install_cell_measure();
}

/// No wrapped line begins with a character that may not begin a line
#[test]
fn no_wrapped_line_begins_with_a_prohibited_character() {
    setup();
    for text in NAMES {
        for w in [14.0, 16.0, 17.5, 19.0, 21.0, 23.0, 26.0, 30.0, 34.0] {
            let lines = drawn(&sheet(text, w));
            assert!(lines.len() >= 2, "{w}: {lines:?}");
            // Excel leaves a run of such characters as it falls, so a line may
            // begin with one when the character before it is one too.
            for k in 1..lines.len() {
                let c = lines[k].chars().next().unwrap();
                let prev = lines[k - 1].trim_end().chars().last().unwrap();
                let run = book::kinsoku::EXCEL_CELL_NO_START.contains(prev);
                assert!(run || !book::kinsoku::EXCEL_CELL_NO_START.contains(c), "width {w}: {lines:?}");
            }
            for l in &lines[..lines.len() - 1] {
                let c = l.trim_end().chars().last().unwrap();
                assert!(!book::kinsoku::EXCEL_CELL_NO_END.contains(c), "width {w}: {lines:?}");
            }
            assert_eq!(lines.concat().replace(' ', ""), text.replace(' ', ""));
        }
    }
}

/// The row is as tall as the lines that are drawn, for several widths and texts
#[test]
fn the_fitted_row_has_the_lines_that_are_drawn() {
    setup();
    let basis = ColBasis::default();
    let std = ("游ゴシック".to_string(), 11.0f32);
    for text in NAMES {
        for w in [14.0, 16.0, 17.5, 19.0, 21.0, 23.0, 26.0, 30.0, 34.0, 40.0] {
            let sh = sheet(text, w);
            let lines = drawn(&sh).len();
            let one = {
                let s1 = sheet("あ", w);
                s1.row_height.get(&0).copied().unwrap_or(s1.default_row_height.unwrap())
            };
            let line_pt = book::row_fit::line_px("游ゴシック", 11.0).unwrap() * 0.75;
            let want = if lines == 1 { one } else { (lines as f32 * line_pt / 0.75).round() * 0.75 };
            let got = sh.row_height.get(&0).copied().unwrap_or(sh.default_row_height.unwrap());
            assert!((got - want).abs() < 0.8, "width {w}, {lines} lines drawn: row {got}pt, wanted {want}pt");
            let _ = &basis;
            let _ = &std;
        }
    }
}

/// The quote form of the report: a 34 character column, 9pt, a long item name
/// with "、" in it. Set `KINSOKU_PNG_DIR` to write the page as a picture
#[cfg(feature = "raster")]
#[test]
fn the_quote_form_row_draws_as_it_is_fitted() {
    setup();
    let basis = ColBasis::default();
    let mut sh = Sheet::default();
    sh.set_col_xlsx(0, 5.0, &basis);
    sh.set_col_xlsx(1, 34.0, &basis);
    let name = "（長い品名の確かめ）防火戸用の両開きの鋼製扉、電気錠と読み取り部とドアクローザーと付属の金物の一式 サンプルラインズAB AB-CDE";
    let fmt = CellFormat { wrap: true, font: Some("Noto Sans CJK JP".into()), size_c: Some(900), ..Default::default() };
    for r in 0..3u32 {
        sh.set(Pos::new(r, 0), Cell { formula: None, value: Value::Text(format!("{}", r + 1)), fmt: fmt.clone() });
        let t = if r == 2 { "短い品名" } else { name };
        sh.set(Pos::new(r, 1), Cell { formula: None, value: Value::Text(t.into()), fmt: fmt.clone() });
    }
    let std = ("Noto Sans CJK JP".to_string(), 9.0f32);
    book::row_fit::fit_rows(&mut sh, Some(&std), &basis);
    let setup = PrintSetup::default();
    let fonts = vec!["Noto Sans CJK JP".to_string()];
    let leaves = sheet_leaves_fonts(&sh, Paper::default(), &setup, &fonts).unwrap();
    let mut lines: Vec<(i32, String)> = Vec::new();
    let mut ps: Vec<_> = leaves[0].pieces.iter().filter(|p| p.x_mm > 20.0).collect();
    ps.sort_by(|a, b| ((b.y_mm * 100.0) as i32).cmp(&((a.y_mm * 100.0) as i32)).then(a.x_mm.partial_cmp(&b.x_mm).unwrap()));
    for p in ps {
        let y = (p.y_mm * 100.0).round() as i32;
        match lines.last_mut() {
            Some((ly, s)) if *ly == y => s.push_str(&p.text),
            _ => lines.push((y, p.text.clone())),
        }
    }
    for l in &lines[1..] {
        assert!(!l.1.starts_with('、'), "{lines:?}");
    }
    let h0 = sh.row_height.get(&0).copied().unwrap();
    // Two rows of the long name and one of the short name: the lines drawn fill the rows
    let n_long = lines.iter().filter(|l| !l.1.starts_with("短い")).count() / 2;
    assert!(n_long >= 2);
    assert!(h0 < 20.0 * n_long as f32, "{h0}pt for {n_long} lines: {lines:?}");
    if let Ok(dir) = std::env::var("KINSOKU_PNG_DIR") {
        let (w, h) = (210.0, 297.0);
        let e = paper::raster::egaku_with(&leaves[0], w, h, 3.0, Some(&typeset::font::load(typeset::font::for_document(Some("Noto Sans CJK JP")).unwrap().0).unwrap()));
        std::fs::write(format!("{dir}/quote_row_after.png"), e.png().unwrap()).unwrap();
    }
}

/// The path of a real form: a template xlsx with a mark in a wrapped cell (34
/// characters wide, Noto Sans CJK JP 9pt, top aligned), filled, written, read
/// again and drawn. The row is as tall as the lines the page draws in it.
#[test]
fn a_filled_form_row_is_as_tall_as_its_drawn_lines() {
    setup();
    let basis = ColBasis::default();
    let font = "Noto Sans CJK JP";
    let mut form = book::Book::new();
    form.sheets.clear();
    let mut sh = Sheet::new("見積書");
    sh.set_col_xlsx(0, 34.0, &basis);
    let fmt = CellFormat {
        wrap: true,
        font: Some(font.into()),
        size_c: Some(900),
        valign: book::VAlign::Top,
        ..Default::default()
    };
    sh.set(Pos::new(0, 0), Cell { formula: None, value: Value::Text("{品名}".into()), fmt: fmt.clone() });
    form.sheets.push(sh);
    let mut data = book::Book::new();
    data.sheets.clear();
    let mut kihon = Sheet::new("基本");
    kihon.set(Pos::new(0, 0), Cell::input("品名"));
    kihon.set(Pos::new(0, 1), Cell { value: Value::Text(NAMES[0].into()), ..Default::default() });
    data.sheets.push(kihon);
    let mut bytes = std::io::Cursor::new(Vec::new());
    sheet::xlsx::write(&form, &mut bytes).unwrap();
    let (template, _) = sheet::xlsx::read(std::io::Cursor::new(bytes.into_inner())).unwrap();
    let filled = book::form::fill(&template, &data);
    let mut out = std::io::Cursor::new(Vec::new());
    sheet::xlsx::write(&filled, &mut out).unwrap();
    let (back, _) = sheet::xlsx::read(std::io::Cursor::new(out.into_inner())).unwrap();
    for b in [&filled, &back] {
        let s = &b.sheets[0];
        let leaves = sheet_leaves_fonts(s, Paper::default(), &PrintSetup::default(), &[font.to_string()]).unwrap();
        let ys: std::collections::BTreeSet<i32> =
            leaves[0].pieces.iter().map(|p| (p.y_mm * 100.0).round() as i32).collect();
        let n = ys.len();
        assert!(n >= 3, "{n} lines");
        let (last, step) = book::cell_wrap::line_pitch(font, 9.0, true).unwrap();
        let want = (n - 1) as f32 * step + last;
        let got = s.row_height.get(&0).copied().unwrap();
        assert!(got >= want && got <= want + 3.0, "{n} lines drawn: row {got}pt, lines take {want}pt");
    }
}

/// A number that wraps is not broken over lines: where it does not fit it is shown as `#`
#[test]
fn a_number_in_a_wrapping_cell_is_not_broken() {
    let wrapped = |format: &str, width: f32| {
        let mut sh = sheet("", width);
        let fmt = CellFormat { wrap: true, number_format: Some(format.into()), ..Default::default() };
        sh.set(Pos::new(0, 0), Cell { formula: None, value: Value::Number(46_384.0), fmt });
        drawn(&sh).concat()
    };
    assert_eq!(wrapped("yyyy\"年\"m\"月\"", 20.0), "2026年12月");
    let narrow = wrapped("yyyy\"年\"m\"月\"", 5.0);
    assert!(!narrow.is_empty() && narrow.chars().all(|c| c == '#'), "{narrow}");
}

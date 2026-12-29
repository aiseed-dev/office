//! 帳票(表計算)を紙へ写す。
//!
//! writer と同じ約束: **画面に見えているもの(値・書式・罫線・塗り・文字色)を
//! 写すだけ。** 計算はやり直さない。条件付き書式も画面と同じ規則で効く。
//!
//! まだやらないこと(黙らずに書いておく):
//!   - 横に紙からはみ出す列は**次の紙に送らず、切れる**。
//!     切れた列の数を返すので、呼ぶ側は画面に出すこと(黙って落とさない)

use std::io::Write;

use book::{format_value, HAlign, Value};
use book::Sheet as Grid;

use crate::pdfw;
use crate::Paper;

mod letters;
mod row;
mod shape;
mod sheet;
use letters::{shape_letters, turn_pieces};
use row::Row;
use shape::draw_shape;
use sheet::draw_sheet;

const ROW_MM: f32 = 7.0;

/// A length in points as the platform's Excel lays it on paper, in mm
/// ([`book::ColBasis::device_pt`]): whole points on the Mac, the value
/// itself on Windows.
fn floor_mm(pt: f32, basis: &book::ColBasis) -> f32 {
    basis.device_pt(pt) * 25.4 / 72.0
}

/// 行の高さ(mm)。**シートの既定を使います**(2026-08-30)。
///
/// 高さを言っていない行は、シートの `defaultRowHeight`(pt)に従います。
/// 前は 7.0mm の決め打ちに落ちていて、国税庁の酒税の表(13.2pt = 4.7mm)
/// では**5割高く**なり、1枚に入る行が減って紙が倍に増えていました。
///
/// The height goes through [`floor_mm`]: whole points when the workbook
/// was read the Mac way, the value itself when read the Windows way.
fn row_print_mm(grid: &Grid, r: u32, basis: &book::ColBasis, scale: f32) -> f32 {
    grid.row_height
        .get(&r)
        .copied()
        .or(grid.default_row_height)
        // As Windows Excel prints the row (`ColBasis::print_row_pt_at`)
        .map(|pt| if basis.dpi == 72.0 { floor_mm(basis.print_row_pt(pt), basis) * scale } else { basis.print_row_pt_at(pt, scale) * 25.4 / 72.0 })
        .unwrap_or(ROW_MM * scale)
}
/// **書体が読めないときの行送り**(1em あたり)。
///
/// 書体が `hhea` を持っていれば、そちらを使います([`Advances::line_em`])。
const LINE_EM_DEFAULT: f32 = 1.2;

/// **セルの中で、行と行の間隔が字の大きさより最低どれだけ広いか(点)。**
///
/// Excel はセルの中で行を折り返すときも、縦書き(`textRotation="255"`)で
/// 字を縦に並べるときも、書体の行の高さより広く取ります。集めた xlsx の
/// Excel の PDF で測った間隔です(倍率の掛かっている物は等倍に戻した値)。
///
/// [cols="1,1,1,1"]
/// |===
/// |書体 |大きさ |Excel |書体の高さ
///
/// |ＭＳ Ｐ明朝 |6pt |10pt |7.8pt
/// |ＭＳ Ｐ明朝 |8pt |12pt |10.3pt
/// |ＭＳ 明朝 |9pt |13pt |11.6pt
/// |ＭＳ Ｐ明朝 |10pt |14pt |12.9pt
/// |ＭＳ Ｐゴシック |11pt |14pt |14.2pt
/// |メイリオ |12pt |20pt |18.0pt
/// |===
///
/// 差は大きさによらず 4 点前後です。書体の高さの方が高ければそちらを
/// 使います(メイリオのように行の高さが 1.5em ある書体)。
///
/// **まだ合っていません** — 11pt のＭＳ Ｐゴシックは Excel が 14 点、
/// この式だと 15 点になります。メイリオ 12pt も 18 点で、Excel の 20 点に
/// 2 点足りません。Excel の本当の決め方は分かっていません(2026-09-09)。
const CELL_LINE_GAP_PT: f32 = 4.0;

/// **セルの中の、行と行の間隔(mm)。** 書体の行の高さ(`line_step_mm`)と
/// 「字の大きさ + [`CELL_LINE_GAP_PT`]」の、広い方です。
///
/// **Windows Excel** steps the lines of the ＭＳ fonts (box height 1.292 em or
/// less) by the size plus 10 dots of 600 dpi (1.2pt), whatever the font's own
/// height is: 6pt gives 7.2pt, 9pt 10.2pt, 10pt 11.16pt, 11pt 12.24pt
/// (Windows Excel, Microsoft 365, Windows 11 VM, 2026-12-16, measured on the
/// MHLW and Hino PDFs of the corpus). A taller font keeps its own height.
pub fn cell_line_step_mm(line_step_mm: f32, pt: f32, windows: bool, scale: f32) -> f32 {
    if windows && line_step_mm <= 1.3 * pt * 25.4 / 72.0 {
        // The step is made at 100% and then scaled (9pt at 79%: 10.2 * 0.79)
        return (((pt / scale) * 600.0 / 72.0).round() + 10.0) * 25.4 / 600.0 * scale;
    }
    line_step_mm.max((pt + CELL_LINE_GAP_PT) * 25.4 / 72.0)
}

/// **A column's printed width (mm) at `scale`**, counted in whole dots of 600 dpi as Windows
/// Excel does: a digit of the standard font is a whole number of dots (MS PGothic 11pt:
/// 46, Yu Gothic 11pt: 51), a column is its width in screen pixels times that over the
/// screen's digit, rounded to a dot at 100%, then scaled and rounded to a dot again.
///
/// Windows Excel, Microsoft 365, Windows 11 VM, 2026-12-16, vertical rules of the
/// MHLW, Hino and Yachiyo PDFs: widths 2.125, 3.125, 3.375, 3.75, 7 and 12.5 print 98, 144, 155,
/// 173, 322 and 575 dots at 100% (17, 25, 27, 30, 56, 100 pixels times 46/8), and width 2.625
/// (21 pixels, 121 dots) prints 96 dots at 79% and width 3.125 prints 114 (002767160,
/// 000821202); scaling the unrounded 120.75 gives 95, so the dot comes first. A book that is
/// not counted in 96 dpi pixels prints its width times the scale.
pub fn col_print_mm(basis: &book::ColBasis, mm: f32, scale: f32) -> f32 {
    if basis.col_print == 1.0 || basis.dpi != 96.0 {
        return basis.print_col_mm(mm) * scale;
    }
    let digit_dots = (basis.col_print * basis.mdw * 600.0 / 96.0).round();
    let px = (mm * 96.0 / 25.4).round();
    let full = (px * digit_dots / basis.mdw).round();
    let dots = (full * scale).round();
    dots * 25.4 / 600.0
}

/// **書体が読めないときの下がり**(1em あたり)。
const DESCENT_EM_DEFAULT: f32 = 0.12;

/// **セルの内側の余白(片側 mm)。**
///
/// Excel は字をセルの縁から 2 画素あけます(96dpi で 0.53mm)。列幅に入って
/// いる 5 画素の内訳が「左右2画素ずつ + 罫線1画素」なので、字が使えるのは
/// 幅から 4 画素を引いた分です。
///
/// 前は片側 1.5mm(合わせて 3.0mm)を引いていました。総務省の給与所得の
/// 表では、8桁の数が入るはずのセルで 3mm 足りず `#####` になっていました
/// (2026-08-31)。
const CELL_PAD_MM: f32 = 2.0 * 25.4 / 96.0;
/// The grid line takes a pixel of the width a wrapped text gets, beside the
/// padding (Excel keeps 5 pixels out of a column: `book::row_fit`)
const WRAP_GRID_MM: f32 = 25.4 / 96.0;

/// **半角の書体の名前に付ける印**(2026-08-31 発注者)。
///
/// ＭＳ Ｐ明朝のように、漢字と半角で設計の違う書体があります。書体の並びに
/// 「漢字の分」と「半角の分」の2本を入れ、後者の名前の末尾にこの印を
/// 付けて見分けます。名前に出てこない字を選んであります。
pub const HALF_WIDTH_MARK: char = '\u{1}';

/// The name, in the list of fonts, of the face that sets the letters of a shape that the face of
/// their run lacks. Without it they take the first face
pub const SHAPE_FACE: char = '\u{2}';

/// **書体の変わり目で、続きを切り分けます。**
///
/// 返るのは (書体の番号, その続き) の並びです。ＭＳ Ｐ明朝のように漢字と
/// 半角で書体が変わるとき、1回の描きに混ぜられないので分けます
/// (2026-08-31 発注者)。
fn split_by_face(t: &str, fno: impl Fn(char) -> u8) -> Vec<(u8, String)> {
    let mut out: Vec<(u8, String)> = Vec::new();
    for ch in t.chars() {
        let f = fno(ch);
        match out.last_mut() {
            Some((g, s)) if *g == f => s.push(ch),
            _ => out.push((f, ch.to_string())),
        }
    }
    out
}

/// `RRGGBB` を 0..1 の RGB にする。読めなければ None(黙って黒にしない)。
/// 紙の1枚の置き場(頁と層)。printpdf の組で持ち回ります。
/// 余白(左・右・上・下。mm)。
type Margins = (f32, f32, f32, f32);

pub(crate) fn hex_rgb(s: &str) -> Option<(f32, f32, f32)> {
    // Colours arrive written three ways: xlsx writes `FFDCE6F1` (the first
    // two digits are the alpha), the theme table `DCE6F1`, and a person
    // writing a `.sheet.adoc` `#DCE6F1`. They are the same colour, so they
    // are made alike here (a missed one was found in a real PDF, 2026-08-27)
    let t = s.trim().trim_start_matches('#');
    let t = if t.len() == 8 { &t[2..] } else { t };
    if t.len() != 6 {
        return None;
    }
    let g = |i: usize| {
        t.get(i * 2..i * 2 + 2)
            .and_then(|h| u8::from_str_radix(h, 16).ok())
            .map(|v| v as f32 / 255.0)
    };
    Some((g(0)?, g(1)?, g(2)?))
}

#[cfg(test)]
mod colour_tests {
    use super::hex_rgb;

    #[test]
    fn the_three_ways_of_writing_a_colour_all_mean_the_same() {
        let want = hex_rgb("DCE6F1").expect("6桁");
        assert_eq!(hex_rgb("#DCE6F1"), Some(want), "adoc の書き方");
        assert_eq!(hex_rgb("FFDCE6F1"), Some(want), "xlsx の書き方");
        assert_eq!(hex_rgb(" DCE6F1 "), Some(want), "前後の空白");
    }

    #[test]
    fn a_colour_that_is_not_a_colour_is_not_drawn() {
        assert_eq!(hex_rgb("あか"), None);
        assert_eq!(hex_rgb("#FFF"), None, "3桁の略記はまだ受けません");
        assert_eq!(hex_rgb(""), None);
    }
}

/// 印刷の指定(帳票が持っているもの)。Paper(紙の大きさ)とは別 —
/// こちらは「どこを・どんな余白で」。
#[derive(Debug, Clone, Default)]
pub struct PrintSetup {
    /// 印刷範囲(左上, 右下)。空なら使われている全域。
    /// **複数持てる。各域は新しい紙から刷る**(Excel と同じ)
    pub areas: Vec<(book::Pos, book::Pos)>,
    /// 余白 mm(左, 右, 上, 下)。None なら paper.margin_mm を四辺に
    pub margins_mm: Option<(f32, f32, f32, f32)>,
    /// 1904 起点のブックか(日付の描きが起点を替える)
    pub date1904: bool,
    /// **The workbook's conversion between xlsx column widths and
    /// millimetres** (`Book::col_basis`). The sheet keeps its widths in
    /// millimetres; this gives the width of a column that states none, and
    /// it is what the widths were made with (Windows's 96 dpi pixels unless
    /// the workbook was read the Mac's way, decided 2026-09-23)
    pub col_basis: book::ColBasis,
    /// **大きさを言っていないセルの字の大きさ(pt)。** ブックの標準の書体の
    /// 大きさです(styles.xml の1本目の書体)。Excel はこれで描くので、
    /// 決め打ちだと Excel の紙と行の高さや折り返しが合わない(2026-09-08)。
    /// 0 なら `book::DEFAULT_CELL_PT`
    pub default_pt: f32,
    /// The workbook's theme colours (`Book::theme`; empty: the default), for
    /// the colours of a built-in table style (`book::table_style`)
    pub theme: Vec<String>,
    /// The cell styles (`Book::cell_style_list`), to tell what a cell in a table has from its style
    pub cell_styles: Vec<(String, book::CellFormat)>,
    /// The conditional formats made ready with their workbook (`Book::cond_ready`). `None`: with
    /// the sheet alone
    pub cond: Option<Vec<(book::CondRule, book::CondAux)>>,
    /// The sparklines of an Excel file (`Book::sparklines`)
    pub sparklines: Vec<book::sparkline::Sparkline>,
    /// The name of the workbook's default font (empty: it names none), for
    /// what Excel would set a cell without a font in
    pub default_font: String,
    /// The sheet is printed by LibreOffice's rules where they differ from
    /// Excel's (`Book::print_as_libreoffice`): the printed area follows text
    /// that runs over empty cells, and a number that does not fit is `###`
    pub as_libreoffice: bool,
}

/// **Manual page breaks under "Fit to".** Excel ignores the manual breaks
/// of a direction whose "fit to N pages" is on (the 2026-12-15 Excel PDF of
/// MHLW 001823803: fitToPage with a rowBreak and a colBreak prints one
/// page). ECMA-376 18.3.1.65 and 18.3.1.74 do not say. A direction left
/// automatic (fitToHeight="0") keeps its breaks.
fn row_break(grid: &Grid, r: u32) -> bool {
    grid.fit_to_h.is_none() && grid.row_breaks.contains(&r)
}

fn col_break(grid: &Grid, c: u32) -> bool {
    grid.fit_to_w.is_none() && grid.col_breaks.contains(&c)
}

/// **紙 N 枚に収めるための縮尺。** `fit_to_w`/`fit_to_h` のどちらかが
/// 立っているときだけ Some。
///
/// 中身の総幅・総高を等倍で測り、指定した枚数に入る倍率を出す。両方
/// 指定なら小さい方(=きつい方)を採る。**縮めるだけで拡大はしない** —
/// Excel と同じ。小さな表が紙いっぱいに膨らむと帳票が別物になる。
///
/// **倍率は 1% きざみに切り捨てます。** Excel の「拡大縮小」の欄は整数の
/// パーセントで、紙に収める倍率もそこに入る整数です。北海道の請負代金
/// 内訳書(fitToPage、A4 横)は使える高さ 489 点に対して中身が 496 点で、
/// ちょうどの倍率 0.9859 を 98% に切り捨てた大きさで刷られていました
/// (2026-09-09、Excel の PDF の罫線で測りました)。
///
/// 切り捨てるので、行の高さの端数で最後の1行が押し出されることもありません
/// (前は「いちばん高い行のぶんだけ余分に縮める」という当て推量で避けて
/// いました。これは Excel より 4 点ほど余計に縮めていて、同じ内訳書で
/// 94% になっていました)。
fn fit_scale(
    grid: &Grid,
    paper: Paper,
    setup: &PrintSetup,
    (r0, r1, c0, c1): (u32, u32, u32, u32),
    (ml, mr, mt, mb): (f32, f32, f32, f32),
) -> Option<f32> {
    let (nw, nh) = (grid.fit_to_w, grid.fit_to_h);
    if nw.is_none() && nh.is_none() {
        return None;
    }
    let _ = setup;
    let total_w: f32 = (c0..c1)
        .filter(|c| !grid.col_hidden.contains(c))
        .map(|c| {
            col_print_mm(&setup.col_basis, grid.col_width_mm(c, &setup.col_basis), 1.0)
        })
        .sum();
    let total_h: f32 = (r0..r1)
        .filter(|r| !grid.row_hidden.contains(r))
        .map(|r| row_print_mm(grid, r, &setup.col_basis, 1.0))
        .sum();
    let usable_w = (paper.width_mm - ml - mr).max(1.0);
    let usable_h = (paper.height_mm - mt - mb).max(1.0);
    let mut k = 1.0f32;
    if let Some(n) = nw.filter(|n| *n > 0) {
        if total_w > 0.0 {
            k = k.min(usable_w * n as f32 / total_w);
        }
    }
    if let Some(n) = nh.filter(|n| *n > 0) {
        if total_h > 0.0 {
            k = k.min(usable_h * n as f32 / total_h);
        }
    }
    // 1% きざみに切り捨てます。ちょうどの倍率だと行の高さの端数で最後の
    // 1行が押し出されますが、切り捨てた倍率なら隙間ができます
    let mut k = ((k * 100.0).floor() / 100.0).clamp(0.1, 1.0);
    // Columns are counted in whole dots rounded to whole dots ([`col_print_mm`]), so the width at the
    // scale found may be a dot or two per column over the pages; Excel takes the next
    // lower whole percent then (the yachiyo forms, 13 pages in Excel)
    if let Some(n) = nw.filter(|n| *n > 0) {
        let width_at = |k: f32| -> f32 {
            (c0..c1)
                .filter(|c| !grid.col_hidden.contains(c))
                .map(|c| col_print_mm(&setup.col_basis, grid.col_width_mm(c, &setup.col_basis), k))
                .sum()
        };
        while k > 0.1 && width_at(k) > usable_w * n as f32 + 0.01 {
            k = ((k * 100.0).round() - 1.0) / 100.0;
        }
    }
    Some(k)
}

/// A print area as (first row, end row, first column, end column). One of whole columns or whole
/// rows ends where the content of the sheet ends, as in Excel and LibreOffice
fn area_within((a, b): &(book::Pos, book::Pos), ext_rows: u32, ext_cols: u32) -> (u32, u32, u32, u32) {
    let end = |first: u32, last: u32, of_sheet: u32, ext: u32| if last >= of_sheet { ext.max(first + 1) } else { last + 1 };
    (a.row, end(a.row, b.row, 1_048_575, ext_rows), a.col, end(a.col, b.col, 16_383, ext_cols))
}

/// **紙の切れ目**(この行/この列から新しい紙になる、の一覧)。
///
/// 画面に破線で見せるために外へ出す。刷る側([`sheet_to_pdf`])と
/// **同じ規則で数える** — 別々に書くと画面と紙がずれる。試験
/// 「画面の切れ目と紙の枚数が合う」で縛ってある。
///
/// 返すのは (行の切れ目, 列の切れ目)。どちらも「その手前で紙が変わる」
/// 位置で、先頭(範囲の頭)は入れない。
pub fn page_starts(grid: &Grid, paper: Paper, setup: &PrintSetup) -> (Vec<u32>, Vec<u32>) {
    let (ext_rows, ext_cols) = sheet::with_objects(grid, setup, grid.print_extent());
    let (r0, r1, c0, c1) = match setup.areas.first() {
        Some(ab) if setup.areas.len() == 1 => area_within(ab, ext_rows, ext_cols),
        // 域が複数あるときは域ごとに紙が変わる — 画面の線は引かない
        // (どの域の切れ目か画面では言い分けられないため。嘘の線より無い方がよい)
        Some(_) => return (Vec::new(), Vec::new()),
        None => (0, ext_rows, 0, ext_cols),
    };
    // Margins go through the same rounding as rows (whole points on the Mac)
    let (ml, mr, mt, mb) = {
        let (l, r, t, b) = setup.margins_mm.unwrap_or((
            paper.margin_mm, paper.margin_mm, paper.margin_mm, paper.margin_mm));
        let pt = |mm: f32| floor_mm(mm * 72.0 / 25.4, &setup.col_basis);
        (pt(l), pt(r), pt(t), pt(b))
    };
    let scale = fit_scale(grid, paper, setup, (r0, r1, c0, c1), (ml, mr, mt, mb))
        .unwrap_or_else(|| grid.print_scale.unwrap_or(100).clamp(10, 400) as f32 / 100.0);

    let usable_w = (paper.width_mm - ml - mr).max(1.0);
    let mut cols = Vec::new();
    let mut w = 0.0f32;
    for c in c0..c1 {
        if grid.col_hidden.contains(&c) {
            continue;
        }
        let cw = col_print_mm(&setup.col_basis, grid.col_width_mm(c, &setup.col_basis), scale);
        if w > 0.0 && (col_break(grid, c) || w + cw > usable_w + 0.1) {
            cols.push(c);
            w = 0.0;
        }
        w += cw;
    }

    let usable_h = (paper.height_mm - mt - mb).max(1.0);
    let mut rows = Vec::new();
    let mut h = 0.0f32;
    for r in r0..r1 {
        if grid.row_hidden.contains(&r) {
            continue;
        }
        let rh = row_print_mm(grid, r, &setup.col_basis, scale);
        if h > 0.0 && (row_break(grid, r) || h + rh > usable_h) {
            rows.push(r);
            h = 0.0;
        }
        h += rh;
    }
    (rows, cols)
}


/// **Tell the book how wide the characters of an installed font are**, so
/// that a row fitted after a form fill ([`book::row_fit`]) counts its lines
/// with the same widths this page is drawn with. Call it once, before filling
pub fn install_cell_measure() {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex, OnceLock};
    type Faces = HashMap<String, Option<Arc<Vec<u8>>>>;
    static FACES: OnceLock<Mutex<Faces>> = OnceLock::new();
    static WIDTHS: OnceLock<Mutex<HashMap<(String, char), Option<f32>>>> = OnceLock::new();
    fn em(font: &str, c: char) -> Option<f32> {
        // The kana of an absent proportional font take `palt`, so they have their own entry
        let palt = typeset::font::is_kana(c) && typeset::font::kana_palt_wanted(font);
        let key = (if palt { typeset::font::mark_kana_palt(font).into_owned() } else { font.to_string() }, c);
        let widths = WIDTHS.get_or_init(Default::default);
        if let Some(v) = widths.lock().ok()?.get(&key) {
            return *v;
        }
        let data = {
            let mut faces = FACES.get_or_init(Default::default).lock().ok()?;
            faces
                .entry(font.to_string())
                .or_insert_with(|| {
                    let wanted = if font.is_empty() { None } else { Some(font) };
                    let (fam, _) = typeset::font::for_document(wanted).ok()?;
                    typeset::font::load_arc(fam).ok()
                })
                .clone()
        };
        let v = data.and_then(|d| {
            let face = ttf_parser::Face::parse(&d, 0).ok()?;
            let upem = face.units_per_em() as f32;
            let a = face.glyph_hor_advance(face.glyph_index(c)?)?;
            let change = palt.then(|| typeset::font::KanaPalt::from_data(&d, 0)).flatten().map_or(0, |p| p.adjustment(c).1);
            (upem > 0.0).then_some((i32::from(a) + change) as f32 / upem)
        });
        widths.lock().ok()?.insert(key, v);
        v
    }
    book::cell_wrap::set_measure(em);
    // The step of the lines of a font that Excel's row heights were not measured for
    book::cell_wrap::set_line_pitch(|font, pt, windows| {
        let name = if font.is_empty() { None } else { Some(font) };
        let line_ems = line_em_of(name).unwrap_or(LINE_EM_DEFAULT) * pt * 25.4 / 72.0;
        let step = cell_line_step_mm(line_ems, pt, windows, 1.0);
        Some((line_ems * 72.0 / 25.4, step * 72.0 / 25.4))
    });
}

/// A stretch of a header or footer section in one look
#[derive(Debug, Clone, PartialEq)]
struct HfRun {
    text: String,
    /// The size set by `&nn`; None is the book's default size
    pt: Option<f32>,
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
}

/// **A header or footer section read into runs** (ECMA-376 Part 1,
/// 18.3.1.46). `&P` is this page's number (counted through the book), `&N`
/// the number of pages and `&A` the sheet's name; `&nn` sets the size, `&B`
/// `&I` `&U` `&S` switch bold, italic, underline and strike-through, and `&&`
/// is a plain `&`. The font name (`&"name,style"`), the colour (`&Krrggbb`)
/// and the codes for date, time and file name are left out, so nothing is
/// shown wrong: the digits of `&16` were drawn as "6" before (2026-10-17,
/// the footer of an ods that sets its page number in 16pt)
fn hf_runs(raw: &str, page_no: usize, total: usize, sheet: &str) -> Vec<HfRun> {
    let mut out: Vec<HfRun> = Vec::new();
    let (mut pt, mut bold, mut italic, mut underline, mut strike) = (None, false, false, false, false);
    let mut cur = String::new();
    let flush = |cur: &mut String, out: &mut Vec<HfRun>, pt: Option<f32>, b: bool, i: bool, u: bool, k: bool| {
        if !cur.is_empty() {
            out.push(HfRun { text: std::mem::take(cur), pt, bold: b, italic: i, underline: u, strike: k });
        }
    };
    let mut it = raw.chars().peekable();
    while let Some(ch) = it.next() {
        if ch != '&' {
            cur.push(ch);
            continue;
        }
        let Some(&c2) = it.peek() else { continue };
        match c2 {
            '&' => {
                it.next();
                cur.push('&');
            }
            'P' => {
                it.next();
                cur.push_str(&page_no.to_string());
            }
            'N' => {
                it.next();
                cur.push_str(&total.to_string());
            }
            'A' => {
                it.next();
                cur.push_str(sheet);
            }
            // The font's name: left out with its name
            '"' => {
                it.next();
                for c3 in it.by_ref() {
                    if c3 == '"' {
                        break;
                    }
                }
            }
            'B' | 'I' | 'U' | 'E' | 'S' => {
                it.next();
                flush(&mut cur, &mut out, pt, bold, italic, underline, strike);
                match c2 {
                    'B' => bold = !bold,
                    'I' => italic = !italic,
                    'S' => strike = !strike,
                    _ => underline = !underline,
                }
            }
            'K' => {
                it.next();
                for _ in 0..6 {
                    if it.peek().is_some_and(|c| c.is_ascii_hexdigit()) {
                        it.next();
                    }
                }
            }
            d if d.is_ascii_digit() => {
                let mut n = String::new();
                while let Some(&d) = it.peek() {
                    if d.is_ascii_digit() && n.len() < 3 {
                        n.push(d);
                        it.next();
                    } else {
                        break;
                    }
                }
                flush(&mut cur, &mut out, pt, bold, italic, underline, strike);
                pt = n.parse::<f32>().ok().filter(|v| *v > 0.0);
            }
            // Other codes (date, time, file name, picture) are left out
            c3 if c3.is_ascii_alphabetic() => {
                it.next();
            }
            _ => {}
        }
    }
    flush(&mut cur, &mut out, pt, bold, italic, underline, strike);
    out
}

/// ヘッダー/フッターの1区分を、頁番号を入れた字にする(大きさや太字の
/// 指定は落とす)。**純粋な関数にしてある** — 頁番号の規則はここだけで
/// 決まるので、試験でそのまま縛れる(2026-08-13、Book.to_pdf の頁の数え方
/// のため)。
pub fn hf_subst(raw: &str, page_no: usize, total: usize) -> String {
    hf_runs(raw, page_no, total, "").into_iter().map(|r| r.text).collect()
}

/// 印刷のヘッダー/フッターを、渡された頁の並びに描く。
///
/// **頁番号はブック通しで数える** — `offset` はこのシートの最初の頁が
/// ブックの何頁目か(0 起点)、`total` はブック全体の頁数。1枚だけの
/// PDF なら offset=0・total=そのシートの頁数で、今までと同じ答えになる
/// (2026-08-13、Book.to_pdf のために sheet_to_pdf から切り出した)。
#[allow(clippy::too_many_arguments)]
fn draw_header_footer(
    board: &mut Board,
    grid: &Grid,
    paper: Paper,
    hf_pages: std::ops::Range<usize>,
    (ml, mr, _mt, _mb): (f32, f32, f32, f32),
    offset: usize,
    total: usize,
    default_pt: f32,
) {
    // 印刷のヘッダー/フッター(&L/&C/&R の区分。&P=頁 &N=総頁。
    // 他の &コード(&"書体" など)は落とす — 黙って化けさせない)
    let all = [&grid.header, &grid.footer, &grid.header_first, &grid.footer_first, &grid.header_even, &grid.footer_even];
    if all.iter().all(|t| t.is_none()) {
        return;
    }
    {
        // **The book's default font size, in black** (ECMA-376 Part 1,
        // 18.3.1.46 has `&size` codes but no size for text without one, so
        // Excel's is taken: Excel 16.0.20430 on Windows 11 set an xlsx's
        // header and footer in its 11pt default font, 2026-10-13)
        let pt = if default_pt > 0.0 { default_pt } else { book::DEFAULT_CELL_PT };
        // They are printed at the scale of the sheet, unless the sheet says otherwise
        // (`scaleWithDoc`, 18.3.1.46: Excel's PDFs of 14 workbooks at 54 to 95%)
        let zoom = board.scales.iter().rev().find(|(p, _)| *p <= hf_pages.start).map_or(1.0, |s| s.1);
        let zoom = if grid.hf_fixed { 1.0 } else { zoom };
        let pt = pt * zoom;
        let em = pt * 25.4 / 72.0;
        let advances = board.advances.clone();
        // The face of a run: the bold or italic one when it has all its letters
        let face = |r: &HfRun| -> u8 {
            let mut found = r.text.chars().map(|c| advances.styled(0, c, (r.bold, r.italic)));
            found.next().filter(|f| found.all(|g| g == *f)).unwrap_or(0)
        };
        let est = |r: &HfRun, pt: f32| advances.mm(face(r) as usize, &r.text, pt);
        const HF_INK: (f32, f32, f32) = (0.0, 0.0, 0.0);
        // The header's and footer's distance from the paper's edge
        // (`pageMargins@header` / `@footer`, Excel's 0.3in when none). Excel
        // put the header's baseline 1.236em below it and the footer's 0.61em
        // above it (13.6pt and 6.7pt at 11pt, measured in its PDFs)
        let (hm, fm) = grid.hf_margins_mm.unwrap_or((7.62, 7.62));
        for (i, page) in hf_pages.enumerate() {
            let ink = &mut board.ink(page);
            let runs_of = |raw: &str| -> Vec<HfRun> { hf_runs(raw, offset + i + 1, total, &grid.name) };
            // One section's runs, set from x one after another
            let width = |runs: &[HfRun]| -> f32 { runs.iter().map(|r| est(r, r.pt.map_or(pt, |p| p * zoom))).sum() };
            let draw = |ink: &mut Ink<'_>, runs: &[HfRun], mut x: f32, y: f32| {
                for r in runs {
                    let size = r.pt.map_or(pt, |p| p * zoom);
                    let w = est(r, size);
                    ink.text_styled(&r.text, size, x, y, HF_INK, r.bold, face(r), w, r.underline, r.strike, 0.0, r.italic);
                    x += w;
                }
            };
            let put3 = |ink: &mut Ink<'_>, raw: &str, y: f32| {
                let (lf, cn, rt) = book::hf_split(raw);
                let (lf, cn, rt) = (runs_of(&lf), runs_of(&cn), runs_of(&rt));
                if !lf.is_empty() {
                    draw(ink, &lf, ml, y);
                }
                if !cn.is_empty() {
                    let x = (paper.width_mm - width(&cn)) / 2.0;
                    draw(ink, &cn, x.max(ml), y);
                }
                if !rt.is_empty() {
                    let x = paper.width_mm - mr - width(&rt);
                    draw(ink, &rt, x.max(ml), y);
                }
            };
            // The first page and the even pages may have their own, or none (ECMA-376 18.3.1.46).
            // The first page is that of the whole print, not of each sheet: Excel 16 prints the
            // usual footer on the first page of the second sheet (its PDFs of 7 workbooks)
            let no = offset + i + 1;
            let (header, footer) = if grid.hf_diff_first && no == 1 {
                (&grid.header_first, &grid.footer_first)
            } else if grid.hf_diff_odd_even && no % 2 == 0 {
                (&grid.header_even, &grid.footer_even)
            } else {
                (&grid.header, &grid.footer)
            };
            if let Some(h) = header {
                put3(ink, h, paper.height_mm - hm - 1.236 * em);
            }
            if let Some(f) = footer {
                put3(ink, f, fm + 0.61 * em);
            }
        }
    }
}

/// 印刷の枠線の色(薄い灰)
const GRID_GREY: (f32, f32, f32) = (0.85, 0.87, 0.89);
/// 行番号と列番号の色
const HEAD_GREY: (f32, f32, f32) = (0.4, 0.44, 0.48);

/// **描く先。** 紙1枚を受け持ちます。
///
/// 表計算は紙面(`typeset::Sheet`)を通らず、その場で描いています。
/// 描く所はそのままにして、置く先だけをここに集めました
/// (2026-08-27 発注者「行番号と列番号もセルと同じ」)。
/// How many of each drawn thing a page holds, so that what is drawn after
/// can be cut to a part of the page ([`LeafCounts::cut_after`])
struct LeafCounts {
    fills: usize,
    polys: usize,
    paths: usize,
    rules: usize,
    pieces: usize,
    images: usize,
}

impl LeafCounts {
    fn of(l: &pdfw::Leaf) -> Self {
        LeafCounts {
            fills: l.fills.len(),
            polys: l.polys.len(),
            paths: l.paths.len(),
            rules: l.rules.len(),
            pieces: l.pieces.len(),
            images: l.images.len(),
        }
    }

    /// Cut what was drawn after these counts to `rect` ([x, y, w, h] from
    /// the page's bottom left). Pieces and lines are cut to it; curves,
    /// pictures and text that reaches past it clip to it, and text wholly
    /// outside it is dropped
    fn cut_after(&self, l: &mut pdfw::Leaf, rect: [f32; 4]) {
        let [x0, y0, w, h] = rect;
        let (x1, y1) = (x0 + w, y0 + h);
        for f in l.fills.iter_mut().skip(self.fills) {
            let (a, b) = (f.x_mm.max(x0), f.y_mm.max(y0));
            let (c, d) = ((f.x_mm + f.w_mm).min(x1), (f.y_mm + f.h_mm).min(y1));
            (f.x_mm, f.y_mm, f.w_mm, f.h_mm) = (a, b, (c - a).max(0.0), (d - b).max(0.0));
        }
        for p in l.polys.iter_mut().skip(self.polys) {
            p.points = cut_polygon(&p.points, [x0, y0, x1, y1]);
        }
        for m in l.paths.iter_mut().skip(self.paths) {
            m.cut_to(rect);
        }
        let keep: Vec<pdfw::Rule> = l.rules.drain(self.rules..).filter_map(|mut r| {
            let (a, b) = cut_segment((r.x1_mm, r.y1_mm), (r.x2_mm, r.y2_mm), [x0, y0, x1, y1])?;
            (r.x1_mm, r.y1_mm, r.x2_mm, r.y2_mm) = (a.0, a.1, b.0, b.1);
            Some(r)
        }).collect();
        l.rules.extend(keep);
        let keep: Vec<pdfw::Piece> = l
            .pieces
            .drain(self.pieces..)
            .filter(|p| p.x_mm < x1 && p.x_mm + p.w_mm > x0 && p.y_mm >= y0 && p.y_mm <= y1)
            .map(|mut p| {
                if p.x_mm < x0 - 0.01 || p.x_mm + p.w_mm > x1 + 0.01 {
                    p.clip = Some(rect);
                }
                p
            })
            .collect();
        l.pieces.extend(keep);
        for im in l.images.iter_mut().skip(self.images) {
            im.clip = Some(match im.clip {
                Some([a, b, c, d]) => {
                    let (ax, ay) = (a.max(x0), b.max(y0));
                    [ax, ay, ((a + c).min(x1) - ax).max(0.0), ((b + d).min(y1) - ay).max(0.0)]
                }
                None => rect,
            });
        }
    }
}

/// A polygon cut to a box [x0, y0, x1, y1] (Sutherland–Hodgman)
fn cut_polygon(pts: &[(f32, f32)], b: [f32; 4]) -> Vec<(f32, f32)> {
    let mut out = pts.to_vec();
    // (inside, where a segment crosses the edge)
    let edges: [(Box<dyn Fn((f32, f32)) -> bool>, Box<dyn Fn((f32, f32), (f32, f32)) -> (f32, f32)>); 4] = [
        (Box::new(move |p| p.0 >= b[0]), Box::new(move |p, q| (b[0], p.1 + (q.1 - p.1) * (b[0] - p.0) / (q.0 - p.0)))),
        (Box::new(move |p| p.0 <= b[2]), Box::new(move |p, q| (b[2], p.1 + (q.1 - p.1) * (b[2] - p.0) / (q.0 - p.0)))),
        (Box::new(move |p| p.1 >= b[1]), Box::new(move |p, q| (p.0 + (q.0 - p.0) * (b[1] - p.1) / (q.1 - p.1), b[1]))),
        (Box::new(move |p| p.1 <= b[3]), Box::new(move |p, q| (p.0 + (q.0 - p.0) * (b[3] - p.1) / (q.1 - p.1), b[3]))),
    ];
    for (inside, cross) in &edges {
        let src = std::mem::take(&mut out);
        for (i, &q) in src.iter().enumerate() {
            let p = src[(i + src.len() - 1) % src.len()];
            match (inside(p), inside(q)) {
                (true, true) => out.push(q),
                (true, false) => out.push(cross(p, q)),
                (false, true) => {
                    out.push(cross(p, q));
                    out.push(q);
                }
                (false, false) => {}
            }
        }
    }
    out
}

/// A line segment cut to a box [x0, y0, x1, y1] (Liang–Barsky); `None`
/// when none of it is inside
fn cut_segment(a: (f32, f32), b: (f32, f32), bx: [f32; 4]) -> Option<((f32, f32), (f32, f32))> {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let (mut t0, mut t1) = (0.0f32, 1.0f32);
    for (p, q) in [(-dx, a.0 - bx[0]), (dx, bx[2] - a.0), (-dy, a.1 - bx[1]), (dy, bx[3] - a.1)] {
        if p == 0.0 {
            if q < 0.0 {
                return None;
            }
        } else {
            let t = q / p;
            if p < 0.0 {
                t0 = t0.max(t);
            } else {
                t1 = t1.min(t);
            }
        }
    }
    (t0 <= t1).then_some(((a.0 + t0 * dx, a.1 + t0 * dy), (a.0 + t1 * dx, a.1 + t1 * dy)))
}

struct Ink<'a> {
    leaf: &'a mut pdfw::Leaf,
    /// Where what this pen draws sits in the draw order. 0 is the body;
    /// a group's children count from 1 in file order (see [`pdfw::Leaf`])
    z: i32,
    /// The part of the page this pen's text may show in (mm from the bottom
    /// left: x, y, width, height), or all of it
    clip: Option<[f32; 4]>,
}

impl Ink<'_> {
    fn text(&mut self, t: &str, pt: f32, x: f32, y: f32, rgb: (f32, f32, f32), bold: bool) {
        self.text_font(t, pt, x, y, rgb, bold, 0);
    }

    /// **書体を選んで描く。** 番号は `sheet_to_pdf` に渡した書体の並びの
    /// 何番目か(2026-08-31。セルが名指しする明朝・ゴシック・欧文の刷り分け)
    fn text_font(&mut self, t: &str, pt: f32, x: f32, y: f32, rgb: (f32, f32, f32),
                 bold: bool, font: u8) {
        let w = t.chars().map(|c| if c.is_ascii() { 0.55 } else { 1.0 }).sum::<f32>()
            * pt * 25.4 / 72.0;
        self.text_styled(t, pt, x, y, rgb, bold, font, w, false, false, 0.0, false);
    }

    /// **飾りつき。** 下線と取り消し線は書き手が持っているのに、表計算から
    /// は渡していませんでした(2026-08-31 発注者)。幅は下線を引く長さに
    /// 使うので、**描く書体で測った値**を渡します。
    /// `rotation` は傾き(度。左回り)で、0 は水平です
    #[allow(clippy::too_many_arguments)]
    fn text_styled(&mut self, t: &str, pt: f32, x: f32, y: f32, rgb: (f32, f32, f32),
                   bold: bool, font: u8, w_mm: f32, underline: bool, strike: bool,
                   rotation: f32, italic: bool) {
        self.leaf.pieces.push(pdfw::Piece {
            rotation,
            italic,
            font,
            x_mm: x,
            // 表計算も新しい書き手も、左下からの y で描きます
            y_mm: y,
            size_pt: pt,
            text: t.to_string(),
            w_mm,
            bold,
            underline,
            strike,
            color: Some(pdfw::to_hex(rgb)),
            z: self.z,
            // Only a piece that runs out of the part is cut; the rest is
            // written as before
            // or that runs out of it above or below: a line of text is about
            // 0.8em over its baseline and 0.25em under it
            clip: self.clip.filter(|c| {
                let em = pt * 25.4 / 72.0;
                x < c[0] - 0.01
                    || x + w_mm > c[0] + c[2] + 0.01
                    || y - 0.25 * em < c[1] - 0.01
                    || y + 0.8 * em > c[1] + c[3] + 0.01
            }),
            ..Default::default()
        });
    }

    fn line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, w: f32, rgb: (f32, f32, f32)) {
        self.line_a(x1, y1, x2, y2, w, rgb, 1.0);
    }

    /// 破線。刻みは (線, 間) mm。図形の輪郭が使います
    fn line_dash(
        &mut self, x1: f32, y1: f32, x2: f32, y2: f32, w: f32, rgb: (f32, f32, f32),
        a: f32, dash: Option<Vec<f32>>,
    ) {
        self.leaf.rules.push(pdfw::Rule {
            z: self.z, x1_mm: x1, y1_mm: y1, x2_mm: x2, y2_mm: y2, w_mm: w, rgb, a, dash,
        });
    }

    /// 透明度つきの線。図形の影と `SheetShape::alpha` が使います
    fn line_a(
        &mut self, x1: f32, y1: f32, x2: f32, y2: f32, w: f32, rgb: (f32, f32, f32), a: f32,
    ) {
        self.leaf.rules.push(pdfw::Rule {
            z: self.z, x1_mm: x1, y1_mm: y1, x2_mm: x2, y2_mm: y2, w_mm: w, rgb, a, dash: None,
        });
    }

    fn fill(&mut self, x: f32, y: f32, w: f32, h: f32, rgb: (f32, f32, f32)) {
        self.leaf.fills.push(pdfw::Fill {
            x_mm: x, y_mm: y, w_mm: w, h_mm: h, rgb, z: self.z, ..Default::default()
        });
    }

    /// 透明度つきの塗り
    fn poly_a(&mut self, points: Vec<(f32, f32)>, rgb: (f32, f32, f32), a: f32) {
        if points.len() >= 3 {
            self.leaf.polys.push(pdfw::Poly { points, rgb, a, z: self.z, grad: None });
        }
    }

    /// A path (outlines that may curve or have holes), in this layer
    fn add_path(&mut self, mut m: pdfw::InkPath) {
        if !m.steps.is_empty() {
            m.z = self.z;
            self.leaf.paths.push(m);
        }
    }

    /// A piece filled with a linear gradient. `rgb` is kept for anything that
    /// draws one colour
    fn poly_grad(
        &mut self, points: Vec<(f32, f32)>, rgb: (f32, f32, f32), a: f32, grad: pdfw::Grad,
    ) {
        if points.len() >= 3 {
            self.leaf.polys.push(pdfw::Poly { points, rgb, a, z: self.z, grad: Some(grad) });
        }
    }
}

/// **紙を足していく先。** 頁を足す所を1本にしておくと、頁割りに手を
/// 入れずに書き手を替えられます(2026-08-27)。
struct Board {
    leaves: Vec<pdfw::Leaf>,
    /// **埋める書体の名前の並び。** セルが名指しした名前をここで引いて
    /// `Piece::font` の番号にします(2026-08-31)。空なら1本だけです
    fonts: Vec<String>,
    /// 書体ごとの字の幅([`Advances`])。`fonts` と同じ番号で並びます
    advances: Advances,
    /// The first page of each sheet drawn, and the scale of the sheet
    scales: Vec<(usize, f32)>,
    /// Cells of the sheet being drawn whose place the caller wants, with
    /// the key to file it under ([`pdfw::Spot`])
    want_cells: std::collections::HashMap<book::Pos, String>,
    /// Shapes (index in `shapes` then `shapes_new`) whose place is wanted
    want_shapes: std::collections::HashMap<usize, String>,
    /// Stretches of a cell's text whose place is wanted (a chosen option to
    /// circle): key, first char and count, without line breaks
    want_text: WantText,
}

/// Cell → the stretches of its text whose place is wanted
pub type WantText = std::collections::HashMap<book::Pos, Vec<(String, usize, usize)>>;

/// **ＭＳ の書体で、縦の寸法が同じ仲間の名前。**
///
/// ＭＳ Ｐ明朝とＭＳ 明朝は同じファイル(`msmincho.ttc`)に入っていて、
/// 縦の寸法はそっくり同じです(1em = 256、上 220、下 36)。ＭＳ Ｐゴシック・
/// ＭＳ UI ゴシックとＭＳ ゴシックも同じ(`msgothic.ttc`)です。「Ｐ」は
/// 字の幅が字ごとに変わるという意味で、行の高さには関わりません。
const MS_SAME_HEIGHT: &[(&str, &str)] = &[
    ("ＭＳ Ｐ明朝", "ＭＳ 明朝"),
    ("MS PMincho", "MS Mincho"),
    ("ＭＳ Ｐゴシック", "ＭＳ ゴシック"),
    ("MS PGothic", "MS Gothic"),
    ("ＭＳ UI ゴシック", "ＭＳ ゴシック"),
    ("MS UI Gothic", "MS Gothic"),
];

/// **書体の名前から、1行の高さ(em)を引きます。**
///
/// [`typeset::font::line_em`] を呼びますが、ＭＳ の「Ｐ」つきの名前は
/// [`MS_SAME_HEIGHT`] で「Ｐ」の無い名前に読み替えてから渡します。
/// 組版が持っている表には「Ｐ」の無い名前しか無く、「Ｐ」つきの名前は
/// 表を外れて、この機械の置き替え先(梅明朝など)の寸法 1.0em に
/// 落ちていました。集めた xlsx の 43 枚がＭＳ ＰゴシックかＭＳ Ｐ明朝
/// なので、セルの中の行の間隔がそのぶん詰まっていました(2026-09-09)。
fn line_em_of(the_name: Option<&str>) -> Option<f32> {
    let the_name = the_name?;
    let compact = the_name.split_whitespace().collect::<String>();
    let same_as = MS_SAME_HEIGHT
        .iter()
        .find(|(p, _)| p.split_whitespace().collect::<String>() == compact)
        .map(|(_, m)| *m);
    typeset::font::line_em(Some(same_as.unwrap_or(the_name)))
}

/// The line step of a cell font in em (its ascent plus descent), the value the paper
/// steps the lines of a cell by; the screen uses the same value.
pub fn font_line_em(name: Option<&str>) -> f32 {
    line_em_of(name).unwrap_or(LINE_EM_DEFAULT)
}

/// **書体ごとの、1字の幅(em)。**
///
/// 前は書体に関わらず「半角 0.55em・全角 1.0em」で見積もっていました
/// (2026-08-31 に直した)。実際は書体で違います — ＭＳ 明朝の数字は
/// 0.500em、IPAex明朝は 0.618em、Century は 0.556em で、カンマは
/// 0.203em から 0.305em まで開きます。
///
/// 描く書体と違う幅で組むと、右揃えの位置・折り返す所・セルに入るかの
/// 判定が全部ずれます。総務省の給与所得の第1表では、数が隣の欄へ
/// はみ出していました。
#[derive(Default, Clone)]
struct Advances {
    /// 書体ごとの (字 → 1em あたりの幅)。表に無い字は見積りに落ちます
    tables: Vec<std::collections::HashMap<char, f32>>,
    /// **書体ごとの行送り(1em あたり)。** `hhea` の `ascender - descender`
    /// です(2026-08-31)。
    ///
    /// 前は書体に関わらず 1.2 倍の決め打ちでした。根拠がありません。
    /// LibreOffice は1行の中の run をなめて ascent と descent の最大を取り、
    /// その和を行の高さにします(`editeng` の `FormatterFontMetric`:
    /// `GetHeight() { return nMaxAscent + nMaxDescent; }`)。倍率は
    /// 行間の指定があるときだけ掛けます。同じやり方にしました。
    ///
    /// ＭＳ 明朝もＭＳ Ｐ明朝も 1.000em、Century は 1.202em です(元の PDF に
    /// 埋め込まれていた本物を測りました)。1.2 の決め打ちは、日本語の書体で
    /// 2割ひらきすぎ、Century でほぼ合う、という当たり外れでした
    line_ems: Vec<f32>,
    /// **書体ごとの下がり(1em あたり)。** `hhea` の `-descender` です。
    ///
    /// 下揃えのセルで、字の足がセルの底に着く量です。前は書体に関わらず
    /// 2.0mm の決め打ちでした(2026-08-31)。8pt の字なら本当は 0.34mm
    /// ほどなので、6倍ちかく浮いていました
    descent: Vec<f32>,
    /// The bold, the italic and the bold italic face of each face, as places in the list
    /// (`typeset::font::weight_name`). A face the book does not have is `None`
    weights: Vec<[Option<u8>; 3]>,
    /// Whether the kana of each face take `palt` ([`typeset::font::kana_palt_wanted`])
    palt: Vec<bool>,
    /// Whether this book may take `palt` widths at all: not an ods
    palt_allowed: bool,
}

impl Advances {
    /// 書体の中身と、その表に出てくる字から作ります
    /// `the_name` は**原本の書体の名前**の並び(`data` と同じ順)。行送りは
    /// この名前で引きます — 置き替え先の寸法とは違うためです
    fn new(data: &[Vec<u8>], the_name: &[String], letter: &std::collections::BTreeSet<char>) -> Self {
        let tables = data
            .iter()
            .map(|d| {
                let mut m = std::collections::HashMap::new();
                if let Ok(face) = ttf_parser::Face::parse(d, 0) {
                    let em = face.units_per_em() as f32;
                    if em > 0.0 {
                        for &c in letter {
                            let a = face.glyph_index(c).and_then(|g| face.glyph_hor_advance(g));
                            if let Some(a) = a {
                                m.insert(c, a as f32 / em);
                            }
                        }
                    }
                }
                m
            })
            .collect();
        // **行送りは原本の書体の名前で引きます**(2026-09-01 発注者)。
        // docx の道([`typeset::font::line_em`])と同じ1本にします。
        // 表に無ければ、この機械にある置き替え先そのものから出します
        // (LibreOffice も実物の書体から取ります — `editeng` の
        // `FormatterFontMetric`)
        let line_ems = data
            .iter()
            .enumerate()
            .map(|(i, d)| {
                if let Some(em) = line_em_of(the_name.get(i).map(|s| s.as_str())) {
                    return em;
                }
                ttf_parser::Face::parse(d, 0)
                    .ok()
                    .filter(|f| f.units_per_em() > 0)
                    .map(|f| {
                        let em = f.units_per_em() as f32;
                        (f32::from(f.ascender()) - f32::from(f.descender())) / em
                    })
                    .filter(|v| *v > 0.1)
                    .unwrap_or(LINE_EM_DEFAULT)
            })
            .collect();
        let descent = data
            .iter()
            .map(|d| {
                ttf_parser::Face::parse(d, 0)
                    .ok()
                    .filter(|f| f.units_per_em() > 0)
                    .map(|f| -f32::from(f.descender()) / f.units_per_em() as f32)
                    .filter(|v| *v >= 0.0 && *v < 0.5)
                    .unwrap_or(DESCENT_EM_DEFAULT)
            })
            .collect();
        let place = |n: &str, b: bool, i: bool| {
            let n = typeset::font::weight_name(n, b, i);
            the_name.iter().position(|x| *x == n).and_then(|k| u8::try_from(k).ok())
        };
        let weights = the_name.iter().map(|n| [place(n, true, false), place(n, false, true), place(n, true, true)]).collect();
        Advances { tables, line_ems, descent, weights, palt: vec![false; data.len()], palt_allowed: false }
    }

    /// **Kana of an absent proportional font take the `palt` widths** of the face that stands
    /// for it. `names` are the names of the faces, in the order of `data`; a face without a
    /// family name (the first one) stands for the book's default font
    fn take_kana_palt(&mut self, data: &[Vec<u8>], names: &[String], default_font: &str, letters: &std::collections::BTreeSet<char>) {
        self.palt_allowed = true;
        for (k, (d, name)) in data.iter().zip(names).enumerate() {
            let family = typeset::font::plain_name(name);
            let family = if family.is_empty() { default_font } else { family };
            if family.is_empty() || !typeset::font::kana_palt_wanted(family) {
                continue;
            }
            let Ok(face) = ttf_parser::Face::parse(d, 0) else { continue };
            let Some(palt) = typeset::font::KanaPalt::from_data(d, 0) else { continue };
            let em = f32::from(face.units_per_em());
            for &c in letters.iter().filter(|c| typeset::font::is_kana(**c)) {
                if let Some(a) = face.glyph_index(c).and_then(|g| face.glyph_hor_advance(g)) {
                    self.tables[k].insert(c, (i32::from(a) + palt.adjustment(c).1) as f32 / em);
                }
            }
            self.palt[k] = true;
        }
    }

    /// Marks the pieces drawn in a face whose kana take `palt`
    fn mark_kana_palt(&self, leaves: &mut [pdfw::Leaf]) {
        for p in leaves.iter_mut().flat_map(|l| l.pieces.iter_mut()) {
            p.kana_palt = self.palt.get(usize::from(p.font)).copied().unwrap_or(false);
        }
    }

    /// **その書体の下がり(mm)。** 読めない書体は [`DESCENT_EM_DEFAULT`]
    fn descent_mm(&self, fno: usize, pt: f32) -> f32 {
        self.descent.get(fno).copied().unwrap_or(DESCENT_EM_DEFAULT) * pt * 25.4 / 72.0
    }

    /// **その書体の行送り(1em あたり)。** 読めない書体は [`LINE_EM_DEFAULT`]
    fn line_em(&self, fno: usize) -> f32 {
        self.line_ems.get(fno).copied().unwrap_or(LINE_EM_DEFAULT)
    }

    /// 1行ぶんの送り(mm)。**その行に出てくる書体の、いちばん大きいもの**
    fn line_step_mm(&self, fno: usize, pt: f32) -> f32 {
        self.line_em(fno) * pt * 25.4 / 72.0
    }

    /// Whether the face has a glyph for the letter (among those the book uses)
    fn has(&self, fno: usize, ch: char) -> bool {
        self.tables.get(fno).is_some_and(|m| m.contains_key(&ch))
    }

    /// The face for a letter of the face `fno` in bold and italic, or `fno` itself: the page
    /// then thickens and slants its letters
    fn styled(&self, fno: u8, ch: char, (bold, italic): (bool, bool)) -> u8 {
        if !bold && !italic {
            return fno;
        }
        let which = if bold && italic { 2 } else { usize::from(italic) };
        let face = self.weights.get(fno as usize).and_then(|w| w[which]);
        face.filter(|k| self.has(*k as usize, ch)).unwrap_or(fno)
    }

    /// Width of one letter (mm). Without a table entry: 0.55 em for ASCII, 1 em for the others
    fn letter_mm(&self, fno: usize, ch: char, pt: f32) -> f32 {
        let em = self
            .tables
            .get(fno)
            .and_then(|m| m.get(&ch).copied())
            .unwrap_or(if ch.is_ascii() { 0.55 } else { 1.0 });
        em * pt * 25.4 / 72.0
    }

    /// 続きの幅(mm)
    fn mm(&self, fno: usize, t: &str, pt: f32) -> f32 {
        t.chars().map(|c| self.letter_mm(fno, c, pt)).sum()
    }
}

impl Board {
    /// 1枚目の紙を敷いた紙束を作ります
    fn new(paper: Paper) -> Self {
        Board {
            leaves: vec![leaf(paper)],
            fonts: Vec::new(),
            advances: Advances::default(),
            want_cells: Default::default(),
            want_shapes: Default::default(),
            want_text: Default::default(),
            scales: Vec::new(),
        }
    }


    /// 紙を1枚足して、その番号を返します
    fn add_page(&mut self, paper: Paper) -> usize {
        self.leaves.push(leaf(paper));
        self.leaves.len() - 1
    }

    fn len(&self) -> usize {
        self.leaves.len()
    }

    /// Leaves out the pages from `first` on that have nothing on them. An empty sheet keeps one page.
    /// With `leading` the pages before the first one with something on it stay: Excel prints them
    /// (4 templates have a narrow empty column and then one as wide as the page; Excel 16)
    fn drop_blank_pages(&mut self, first: usize, leading: bool) {
        let has_content = |l: &pdfw::Leaf| {
            !l.pieces.is_empty()
                || !l.rules.is_empty()
                || !l.rules_top.is_empty()
                || !l.fills.is_empty()
                || !l.polys.is_empty()
                || !l.paths.is_empty()
                || !l.images.is_empty()
                || l.bg.is_some()
                || l.watermark.is_some()
        };
        let remain = self.leaves[first..].iter().filter(|l| has_content(l)).count();
        if remain == 0 {
            self.leaves.truncate(first + 1);
            return;
        }
        let mut i = first;
        if leading {
            i += self.leaves[first..].iter().take_while(|l| !has_content(l)).count();
        }
        while i < self.leaves.len() {
            if has_content(&self.leaves[i]) {
                i += 1;
            } else {
                self.leaves.remove(i);
            }
        }
    }

    /// `i` 枚目に描く筆を借ります
    fn ink(&mut self, i: usize) -> Ink<'_> {
        Ink { leaf: &mut self.leaves[i], z: 0, clip: None }
    }

    fn save<W: Write>(self, paper: Paper, font_data: &[u8], out: W) -> Result<(), String> {
        pdfw::write_pages(&self.leaves, paper.width_mm, paper.height_mm, font_data, out)
    }

    /// 書体を何本か埋めて書き出します(`fonts` の並びが `Piece::font` の番号)
    fn save_fonts<W: Write>(self, paper: Paper, fonts: &[&[u8]], out: W) -> Result<(), String> {
        pdfw::write_pages_fonts(&self.leaves, paper.width_mm, paper.height_mm, fonts, out)
    }
}

/// **図形だけの紙面を組む。** シートを通しません。
///
/// 図形を1つずつ、`(図形, 左からの mm, 下からの mm)` で渡します。返るのは
/// 紙面なので、[`crate::raster`] で絵にできます。
///
/// 用意したのは、**同じ図形を紙と画面のどちらでも描いて比べる**ためです
/// (2026-08-29 発注者「gpui を使うか vello を使うかはテストをして決めて
/// いけばいい」)。形を作るのは表を刷るときと同じ [`draw_shape`] なので、
/// ここで見た形は紙に出る形と同じです。
/// **ページに貼り付く図形を、組み上がった紙面へ足す。**
///
/// `y_mm` は紙の**上から**の mm(文書の図形はそう持ちます)。紙面は下からの
/// mm なので、ここで裏返します。
pub(crate) fn doc_shapes(leaf: &mut pdfw::Leaf, shapes: &[typeset::DocShape], h_mm: f32, fonts: &[String]) {
    let mut l1 = Ink { leaf, z: 0, clip: None };
    for sp in shapes {
        l1.z = sp.z;
        // `draw_shape` は図形自身のずらしを足すので、写しで 0 にしてから渡します
        let mut look = sp.look.clone();
        look.dx_px = 0.0;
        look.dy_px = 0.0;
        look.width_px = sp.w_mm * 96.0 / 25.4;
        look.height_px = sp.h_mm * 96.0 / 25.4;
        // (the names of a document's shapes are resolved and carry the `palt` mark already)
        draw_shape(&mut l1, &look, sp.x_mm, h_mm - sp.y_mm, 1.0, (fonts, false));
    }
}

pub fn shapes_leaf(shapes: &[(book::SheetShape, f32, f32)], paper: Paper) -> pdfw::Leaf {
    let mut board = Board::new(paper);
    {
        let mut l1 = board.ink(0);
        for (sp, x_mm, y_mm) in shapes {
            draw_shape(&mut l1, sp, *x_mm, *y_mm, 1.0, (&[], false));
        }
    }
    board.leaves.remove(0)
}

/// The text of one shape alone, as the paper draws it (turned with the shape, or running down),
/// on a square page with the middle of the shape in its middle: the page and its side in mm.
/// `fonts` are the names of the faces the page is drawn with. `palt_default` is the book's
/// default font (empty: none) when the kana of absent proportional fonts may take `palt`, and
/// `None` for an ods
pub fn shape_text_leaf(sp: &book::SheetShape, fonts: &[String], palt_default: Option<&str>) -> (pdfw::Leaf, f32) {
    let mm = 25.4 / 96.0;
    let (w, h) = (sp.width_px * mm, sp.height_px * mm);
    let side = (w * w + h * h).sqrt() + 2.0;
    let mut board = Board::new(Paper { width_mm: side, height_mm: side, ..Paper::default() });
    {
        let mut l1 = board.ink(0);
        let (x, y_top) = ((side - w) / 2.0, (side + h) / 2.0);
        shape_letters(&mut l1, sp, (x, y_top), (w, h), 1.0, (fonts, palt_default.is_some()));
        turn_pieces(&mut l1, 0, (side / 2.0, side / 2.0), sp.rot);
    }
    if let Some(default) = palt_default {
        for p in board.leaves.iter_mut().flat_map(|l| l.pieces.iter_mut()) {
            let name = fonts.get(usize::from(p.font)).map_or("", |n| typeset::font::plain_name(n));
            let name = if name.is_empty() { default } else { name };
            p.kana_palt = !name.is_empty() && typeset::font::kana_palt_wanted(name);
        }
    }
    (board.leaves.remove(0), side)
}

fn leaf(paper: Paper) -> pdfw::Leaf {
    // A spreadsheet's page: its drawings go over the cells' text
    pdfw::Leaf { size_mm: Some((paper.width_mm, paper.height_mm)), over_text: true, ..Default::default() }
}

/// **紙面を1枚だけ取り出す。** 絵にする道([`crate::raster`])の入り口です。
///
/// PDF を作るのと**同じ組み方**を通すので、絵と紙が食い違いません。
/// 返るのは1枚目です(何枚あるかは [`sheet_leaves`] で全部取れます)。
pub fn sheet_leaf(
    grid: &Grid,
    paper: Paper,
    setup: &PrintSetup,
) -> Result<pdfw::Leaf, String> {
    sheet_leaves(grid, paper, setup)?
        .into_iter()
        .next()
        .ok_or_else(|| "刷る物がありません".to_string())
}

/// 紙面を全部取り出す。**PDF を書かずに**組むだけです
pub fn sheet_leaves(
    grid: &Grid,
    paper: Paper,
    setup: &PrintSetup,
) -> Result<Vec<pdfw::Leaf>, String> {
    sheet_leaves_fonts(grid, paper, setup, &[])
}

/// 書体の名前の並びつき。`Piece::font` がその並びの番号になります
pub fn sheet_leaves_fonts(
    grid: &Grid,
    paper: Paper,
    setup: &PrintSetup,
    fonts: &[String],
) -> Result<Vec<pdfw::Leaf>, String> {
    // **名前しか渡されないので、幅を測るために中身を読みます**
    // (2026-08-31)。読めない書体は見積りに落ちるだけで、止まりません
    let data: Vec<Vec<u8>> = fonts
        .iter()
        .map(|n| {
            typeset::font::for_document(Some(n))
                .ok()
                .and_then(|(fam, _)| typeset::font::load(fam).ok())
                .unwrap_or_default()
        })
        .collect();
    sheet_leaves_in(grid, paper, setup, fonts, &data)
}

/// 書体の中身つき。幅を測るのに使います
fn sheet_leaves_in(
    grid: &Grid,
    paper: Paper,
    setup: &PrintSetup,
    fonts: &[String],
    data: &[Vec<u8>],
) -> Result<Vec<pdfw::Leaf>, String> {
    // A large-table sheet is drawn as ordinary cells
    if grid.data.is_some() {
        return sheet_leaves_in(&grid.expanded(), paper, setup, fonts, data);
    }
    let mut board = Board::new(paper);
    board.fonts = fonts.to_vec();
    let letters = letters_shown(grid);
    board.advances = Advances::new(data, fonts, &letters);
    if !setup.as_libreoffice {
        board.advances.take_kana_palt(data, fonts, &setup.default_font, &letters);
    }
    let (pages, _clipped, margins) = draw_sheet(&mut board, grid, paper, setup, true);
    let total = pages.len();
    draw_header_footer(&mut board, grid, paper, pages, margins, 0, total, setup.default_pt);
    board.advances.mark_kana_palt(&mut board.leaves);
    Ok(board.leaves)
}

/// **その表に出てくる字を全部集めます。** 字送りの表を作る材料です。
///
/// セルの値・数式の結果・ヘッダーとフッターの文言まで見ます。ここに
/// 漏れた字は 0.55em の見積りに落ちるだけなので、静かに間違えます
fn letters_shown(grid: &Grid) -> std::collections::BTreeSet<char> {
    let mut letter: std::collections::BTreeSet<char> = std::collections::BTreeSet::new();
    for c in grid.cells.values() {
        letter.extend(c.value.display().chars());
        // What a number format makes of the value: the colons of a time, the
        // slash of a date or a fraction, the letters of an exponent. These
        // fell to the 0.55em estimate, and a time that fits its column
        // (12:59:02 in 17mm) was shown as ### (2026-10-17)
        if let Some(code) = &c.fmt.number_format {
            letter.extend(book::format_value(&c.value, Some(code), false).chars());
        }
        if let Some(f) = &c.formula {
            letter.extend(f.chars());
        }
    }
    for rs in grid.rich_runs.values() {
        for r in rs {
            letter.extend(r.text.chars());
        }
    }
    let hf = [&grid.header, &grid.footer, &grid.header_even, &grid.footer_even,
              &grid.header_first, &grid.footer_first];
    for s in hf.into_iter().flatten() {
        letter.extend(s.chars());
    }
    // 書式が作る字(桁区切り・記号・`#`)は値に出ないので足しておきます
    letter.extend(grid.name.chars());
    letter.extend("0123456789.,-+#()%¥$△▲ ".chars());
    letter
}

/// **セルの柄の色**(xlsx の `patternFill@patternType`。2026-08-31)。
///
/// 前は柄を見ておらず、どの柄も前景色のべた塗りになっていました。網掛けで
/// 「記入しない欄」を示す帳票が、真っ黒に潰れます。
///
/// 柄そのものの点の並びは仕様書に書かれていません(Excel は 8×8 の点で
/// 持っています)。**LibreOffice は線を引かず、前景色と地の色を濃さの比で
/// 混ぜて1色にします。** その比をそのまま使います
/// (`sc/source/filter/oox/stylesbuffer.cxx` の `Fill::finalizeImport`。
/// 0x80 が前景 100%)。18種類すべてに値があります。
///
/// 知らない名前は前景色のままにします。
fn pattern_colour(the_name: &str, before_mm: (f32, f32, f32), letter: (f32, f32, f32)) -> (f32, f32, f32) {
    let darkness = match the_name {
        "solid" => 0x80,
        "darkGray" | "darkTrellis" => 0x60,
        "darkDown" | "darkGrid" | "darkHorizontal" | "darkUp" | "darkVertical"
        | "mediumGray" => 0x40,
        "lightGrid" => 0x38,
        "lightTrellis" => 0x30,
        "lightDown" | "lightGray" | "lightHorizontal" | "lightUp" | "lightVertical" => 0x20,
        "gray125" => 0x10,
        "gray0625" => 0x08,
        _ => return before_mm,
    };
    let k = darkness as f32 / 128.0;
    (
        letter.0 + (before_mm.0 - letter.0) * k,
        letter.1 + (before_mm.1 - letter.1) * k,
        letter.2 + (before_mm.2 - letter.2) * k,
    )
}

/// **グラデーションの色**(xlsx の `gradientFill`。2026-08-31)。
///
/// **階調そのものは描きません。** LibreOffice に合わせて、最初の2つの
/// 止めを半分ずつ混ぜた1色にします
/// (`sc/source/filter/oox/stylesbuffer.cxx` の `Fill::finalizeImport`。
/// `lclGetMixedColor(..., 0x40)`)。止めが1つなら、その色です。
///
/// あちらも角度と `type="path"`(放射)は見ておらず、止めも先の2つしか
/// 使いません。**円形の塗りを横縞にしないため**、こちらも同じにします
/// (`book::Gradient` の注記が案じているのがその形です)。
fn gradient_colour(g: &book::Gradient) -> Option<(f32, f32, f32)> {
    let mut stop_colours = g.stops.iter().filter_map(|(_, c)| hex_rgb(c));
    let a = stop_colours.next()?;
    match stop_colours.next() {
        Some(b) => Some(((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0, (a.2 + b.2) / 2.0)),
        None => Some(a),
    }
}

/// **A cell left of this page whose text goes on into it.** Excel prints
/// such text on both pages, each part cut at its page's edge (Excel
/// 16.0.20430, 2026-10-16: the invoice of Excel's gallery shows "請" at the
/// right edge of one page and "求書" at the left of the next). Two kinds of
/// cell do so: the top-left cell of a merge that goes on into this page,
/// and a text cell whose text runs right over empty cells into it (not a
/// number, wrapped text, right-aligned text or a merge). Returns the cell's
/// slot (column, left edge, width, true) and the part of the page its text
/// may show in, which starts at the page's first column after any repeated
/// title columns. Running text stops at the first cell with something in
/// it
fn run_on_cell(
    grid: &Grid, r: u32, cols: &[u32], col_x: &[f32], ml: f32, scale: f32, basis: &book::ColBasis,
) -> Option<((u32, f32, f32, bool), [f32; 4])> {
    let n = cols.len();
    if n == 0 {
        return None;
    }
    // The page's own columns: the run at the end of `cols` (repeated title
    // columns sit before it)
    let mut k = n - 1;
    while k > 0 && cols[k - 1] + 1 == cols[k] {
        k -= 1;
    }
    let c0 = cols[k];
    if c0 == 0 {
        return None;
    }
    let width = |c: u32| {
        if grid.col_hidden.contains(&c) { 0.0 } else { col_print_mm(basis, grid.col_width_mm(c, basis), scale) }
    };
    // A merge that begins left of this page and goes on into it: Excel
    // prints its text on both pages, each cut at the page's edge. The
    // invoice's title is the right-aligned merge D2:H2 over a break after F
    // (Excel 16.0.20430, 2026-10-16). Its top row draws it, as on the page
    // where it begins
    if let Some((a, _)) = grid.merges.iter().find(|(a, b)| a.row == r && a.col < c0 && (a.col..=b.col).contains(&c0)) {
        let off: f32 = (a.col..c0).map(width).sum();
        return Some(((a.col, ml + col_x[k] - off, width(a.col), true), [ml + col_x[k], -1000.0, col_x[n] - col_x[k], 3000.0]));
    }
    let mut stop = col_x[n];
    for (j, &c) in cols.iter().enumerate().skip(k) {
        if grid.cells.get(&book::Pos::new(r, c)).is_some_and(|x| !x.value.is_empty()) {
            stop = col_x[j];
            break;
        }
    }
    if stop <= col_x[k] {
        return None;
    }
    let mut off = 0.0f32;
    for c in (0..c0).rev() {
        if grid.col_hidden.contains(&c) {
            continue;
        }
        let w = width(c);
        off += w;
        if off > 1000.0 {
            return None;
        }
        let Some(cell) = grid.cells.get(&book::Pos::new(r, c)) else { continue };
        if cell.value.is_empty() {
            continue;
        }
        let runs = matches!(cell.value, Value::Text(_))
            && !cell.fmt.wrap
            && matches!(cell.fmt.align, HAlign::General | HAlign::Left | HAlign::Center | HAlign::CenterContinuous)
            && !grid.merges.iter().any(|(a, b)| (a.row..=b.row).contains(&r) && (a.col..=b.col).contains(&c));
        if !runs {
            return None;
        }
        return Some(((c, ml + col_x[k] - off, w, true), [ml + col_x[k], -1000.0, stop - col_x[k], 3000.0]));
    }
    None
}

/// How the colour of a gradient that follows the shape goes out from its start point
#[derive(Debug, Clone, Copy, PartialEq)]
enum PathKind {
    /// In ellipses with the semi-axes `(rx, ry)` (mm)
    Round(f32, f32),
    /// In rectangles with the half sides `(hx, hy)`
    Rect(f32, f32),
}

/// The extent of a gradient that follows the shape, for a box of `w` by `h` mm. The kinds follow
/// how LibreOffice draws its gradient styles (checked against its PDFs): `circle` an ellipse
/// that reaches the corners (ODF `ellipsoid`), `radial` a circle through the corners (half the
/// diagonal), `rect` the box (ODF `rectangular`), `square` a square of the longer side; `shape`
/// (the gradient follows the outline) is taken as `rect`
fn path_kind_of(path: &str, w: f32, h: f32) -> PathKind {
    match path {
        "circle" => PathKind::Round(w * std::f32::consts::FRAC_1_SQRT_2, h * std::f32::consts::FRAC_1_SQRT_2),
        "radial" => {
            let r = w.hypot(h) / 2.0;
            PathKind::Round(r, r)
        }
        "square" => {
            let s = w.max(h) / 2.0;
            PathKind::Rect(s, s)
        }
        _ => PathKind::Rect(w / 2.0, h / 2.0),
    }
}

/// The pieces that paint a gradient that follows the shape inside the outline `pts`, with the
/// gradient of each. `centre` is where it starts and `ex`, `ey` the unit vectors of the shape's
/// own axes (they turn with the shape).
///
/// An elliptical one is one piece with a radial gradient. A rectangular one is cut into four
/// wedges, each with a linear gradient towards its side of the box, which is exactly what a
/// rectangular gradient is: its colour is the larger of the distances along the two axes. As
/// LibreOffice does for a box that is not square, the rings are rectangles of the same distance
/// from a segment as long as the difference of the two half sides, so the colour starts to change
/// at the ends of that segment
fn path_gradient(
    pts: &[(f32, f32)],
    kind: PathKind,
    centre: (f32, f32),
    ex: (f32, f32),
    ey: (f32, f32),
    stops: &[(f32, (f32, f32, f32))],
    alphas: &[f32],
) -> Vec<(Vec<(f32, f32)>, pdfw::Grad)> {
    let add = |a: (f32, f32), b: (f32, f32), k: f32| (a.0 + b.0 * k, a.1 + b.1 * k);
    match kind {
        PathKind::Round(rx, ry) => {
            let grad = pdfw::Grad {
                from: centre,
                to: centre,
                stops: stops.to_vec(),
                alphas: alphas.to_vec(),
                shape: pdfw::GradShape::Radial { ax: (ex.0 * rx, ex.1 * rx), ay: (ey.0 * ry, ey.1 * ry) },
            };
            vec![(pts.to_vec(), grad)]
        }
        PathKind::Rect(hx, hy) => {
            // The longer half side is the axis the core lies on
            let (um, un, m, n) = if hx >= hy { (ex, ey, hx, hy) } else { (ey, ex, hy, hx) };
            let core = m - n;
            let (a, b) = (add(centre, um, -core), add(centre, um, core));
            let far = 4.0 * (hx + hy).max(1.0);
            // Opaque wedges overlap by a hair along their edges, where the colours are the same
            // within a fraction of a percent, so that no seam of the paper shows between them
            let e = if alphas.is_empty() { 0.15 } else { 0.0 };
            let dir = |s: f32, t: f32| ((um.0 * s + un.0 * t) * far, (um.1 * s + un.1 * t) * far);
            let at = |p: (f32, f32), v: (f32, f32)| (p.0 + v.0, p.1 + v.1);
            let (bs, as_) = (add(b, um, -e * std::f32::consts::SQRT_2), add(a, um, e * std::f32::consts::SQRT_2));
            let (a_up, b_up) = (add(a, un, -e), add(b, un, -e));
            let (a_dn, b_dn) = (add(a, un, e), add(b, un, e));
            let wedges: [(Vec<(f32, f32)>, (f32, f32), (f32, f32)); 4] = [
                (vec![bs, at(bs, dir(1.0, 1.0)), at(bs, dir(1.0, -1.0))], b, add(b, um, n)),
                (vec![as_, at(as_, dir(-1.0, 1.0)), at(as_, dir(-1.0, -1.0))], a, add(a, um, -n)),
                (vec![a_up, b_up, at(b_up, dir(1.0, 1.0)), at(a_up, dir(-1.0, 1.0))], centre, add(centre, un, n)),
                (vec![a_dn, b_dn, at(b_dn, dir(1.0, -1.0)), at(a_dn, dir(-1.0, -1.0))], centre, add(centre, un, -n)),
            ];
            wedges
                .into_iter()
                .filter_map(|(wedge, from, to)| {
                    let piece = clip_convex(pts, &wedge);
                    (piece.len() >= 3).then(|| {
                        (piece, pdfw::Grad { from, to, stops: stops.to_vec(), alphas: alphas.to_vec(), shape: pdfw::GradShape::Linear })
                    })
                })
                .collect()
        }
    }
}

/// The part of the polygon `subject` that lies inside the convex polygon `clip`
/// (Sutherland-Hodgman). The outline of a shape may be concave: the result may then hold
/// edges that run along the clip's, which a fill does not show
fn clip_convex(subject: &[(f32, f32)], clip: &[(f32, f32)]) -> Vec<(f32, f32)> {
    let area: f32 = (0..clip.len()).map(|i| {
        let (p, q) = (clip[i], clip[(i + 1) % clip.len()]);
        p.0 * q.1 - q.0 * p.1
    }).sum();
    let sign = if area >= 0.0 { 1.0 } else { -1.0 };
    let mut out = subject.to_vec();
    for i in 0..clip.len() {
        let (p, q) = (clip[i], clip[(i + 1) % clip.len()]);
        // Positive: on the inside of the edge p -> q
        let side = |r: (f32, f32)| sign * ((q.0 - p.0) * (r.1 - p.1) - (q.1 - p.1) * (r.0 - p.0));
        let input = std::mem::take(&mut out);
        for j in 0..input.len() {
            let (cur, prev) = (input[j], input[(j + input.len() - 1) % input.len()]);
            let (sc, sp) = (side(cur), side(prev));
            if sc >= 0.0 {
                if sp < 0.0 {
                    let t = sp / (sp - sc);
                    out.push((prev.0 + (cur.0 - prev.0) * t, prev.1 + (cur.1 - prev.1) * t));
                }
                out.push(cur);
            } else if sp >= 0.0 {
                let t = sp / (sp - sc);
                out.push((prev.0 + (cur.0 - prev.0) * t, prev.1 + (cur.1 - prev.1) * t));
            }
        }
        if out.is_empty() {
            break;
        }
    }
    out
}

/// **A cell's gradient fill** (ECMA-376 Part 1, 18.8.24 gradientFill), over
/// the cell or its merged area. A linear one runs along its `degree` (0 is
/// left to right, 90 top to bottom) through every stop. A `path` one goes out
/// in rectangles from its focus, the point `left`/`top` of the cell (the middle
/// of the cell is 0.5 and the top left corner 0, as `Gradient::center` holds
/// them), to the farthest edges
fn fill_gradient(ink: &mut Ink<'_>, x: f32, y: f32, w: f32, h: f32, g: &book::Gradient) {
    let stops: Vec<(f32, (f32, f32, f32))> = g
        .stops
        .iter()
        .filter_map(|(at, c)| hex_rgb(c).map(|rgb| (*at as f32 / 1000.0, rgb)))
        .collect();
    if stops.len() < 2 {
        if let Some(c) = gradient_colour(g) {
            ink.fill(x, y, w, h, c);
        }
        return;
    }
    let outline = vec![(x, y), (x + w, y), (x + w, y + h), (x, y + h)];
    if g.path.is_some() {
        // The paper's y grows upward, the focus is counted from the top
        let (fx, fy) = g.center.map_or((0.0, 0.0), |(a, b)| (a as f32 / 1000.0, b as f32 / 1000.0));
        let c = (x + w * fx, y + h * (1.0 - fy));
        // The rings are rectangles in the proportion of the half sides, which reach the farthest
        // edges: the colour at a point is the larger of its distances along the two axes, each
        // in the share of its half side. So the cell is cut into four wedges from the focus along
        // the diagonals of that rectangle, and in each the colour runs along one axis
        let (hx, hy) = (w * fx.max(1.0 - fx), h * fy.max(1.0 - fy));
        let far = 4.0;
        // (A hair wider than the diagonal, so that no seam of the paper shows between the wedges)
        let ray = |sx: f32, sy: f32| (c.0 + sx * hx * far, c.1 + sy * hy * far * 1.02);
        let ray2 = |sx: f32, sy: f32| (c.0 + sx * hx * far * 1.02, c.1 + sy * hy * far);
        let first = stops[0].1;
        let wedges: [(Vec<(f32, f32)>, (f32, f32)); 4] = [
            (vec![c, ray(1.0, 1.0), ray(1.0, -1.0)], (c.0 + hx, c.1)),
            (vec![c, ray(-1.0, 1.0), ray(-1.0, -1.0)], (c.0 - hx, c.1)),
            (vec![c, ray2(1.0, 1.0), ray2(-1.0, 1.0)], (c.0, c.1 + hy)),
            (vec![c, ray2(1.0, -1.0), ray2(-1.0, -1.0)], (c.0, c.1 - hy)),
        ];
        for (wedge, to) in wedges {
            let piece = clip_convex(&outline, &wedge);
            if piece.len() >= 3 {
                let grad = pdfw::Grad { from: c, to, stops: stops.clone(), alphas: Vec::new(), shape: pdfw::GradShape::Linear };
                ink.poly_grad(piece, first, 1.0, grad);
            }
        }
        return;
    }
    let th = (g.degree_c as f32 / 100.0).to_radians();
    // The paper's y grows upward, so the direction's y turns over
    let (dx, dy) = (th.cos(), -th.sin());
    let half = (w * dx.abs() + h * dy.abs()) / 2.0;
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    let first = stops[0].1;
    ink.poly_grad(
        outline,
        first,
        1.0,
        pdfw::Grad { from: (cx - dx * half, cy - dy * half), to: (cx + dx * half, cy + dy * half), stops, alphas: Vec::new(), shape: pdfw::GradShape::Linear },
    );
}

/// The gradient of a cell as the page it is painted on: a sheet of `w_mm` by `h_mm` with the
/// cell's gradient filling all of it (the paper's y grows upward). The screen draws it with
/// [`crate::raster::render_leaf`], the same wedges the PDF has, because gpui has only a linear brush
pub fn cell_gradient_leaf(w_mm: f32, h_mm: f32, g: &book::Gradient) -> pdfw::Leaf {
    let mut leaf = pdfw::Leaf::default();
    let mut ink = Ink { leaf: &mut leaf, z: 0, clip: None };
    fill_gradient(&mut ink, 0.0, 0.0, w_mm, h_mm, g);
    leaf
}

/// 1つの表を PDF にする。行が紙に収まらなければ次のページへ。
/// 返すのは**右にはみ出して切れた列の数**(0 なら全部紙に入っている)。
pub fn sheet_to_pdf<W: Write>(
    grid: &Grid,
    font_data: &[u8],
    paper: Paper,
    setup: &PrintSetup,
    out: W,
) -> Result<u32, String> {
    sheet_to_pdf_pages(grid, font_data, paper, setup, None, out)
}

/// [`sheet_to_pdf`] that keeps only the pages `pages_range` (first and last, 0 based, both included).
/// The page numbers in the header and footer stay those of the whole sheet.
pub fn sheet_to_pdf_pages<W: Write>(
    grid: &Grid,
    font_data: &[u8],
    paper: Paper,
    setup: &PrintSetup,
    pages_range: Option<(usize, usize)>,
    out: W,
) -> Result<u32, String> {
    // A large-table sheet is drawn as ordinary cells
    if grid.data.is_some() {
        return sheet_to_pdf_pages(&grid.expanded(), font_data, paper, setup, pages_range, out);
    }
    let mut board = Board::new(paper);
    // この口は書体を1つだけ受けます。名前は分からないので、置き替え先の
    // 寸法から出します(名前つきの口は [`sheet_leaves_fonts`])
    board.advances = Advances::new(std::slice::from_ref(&font_data.to_vec()), &[], &letters_shown(grid));
    let (pages, clipped, margins) = draw_sheet(&mut board, grid, paper, setup, true);
    let range = pages_range;
    // 1枚だけの PDF は、そのシートの頁数がそのまま総頁
    let total = pages.len();
    draw_header_footer(&mut board, grid, paper, pages, margins, 0, total, setup.default_pt);
    keep_pages(&mut board.leaves, range);
    board.save(paper, font_data, out)?;
    Ok(clipped)
}

/// The pages of [`sheet_to_pdf`] as they are drawn, without writing the PDF: the same board, the
/// same fonts, the same header and footer, so that a page drawn from a leaf (the print preview)
/// is the page the PDF has. Returns the leaves and the number of columns that were cut.
pub fn sheet_leaves_font(
    grid: &Grid,
    font_data: &[u8],
    paper: Paper,
    setup: &PrintSetup,
) -> (Vec<pdfw::Leaf>, u32) {
    // A large-table sheet is drawn as ordinary cells
    if grid.data.is_some() {
        return sheet_leaves_font(&grid.expanded(), font_data, paper, setup);
    }
    let mut board = Board::new(paper);
    board.advances = Advances::new(std::slice::from_ref(&font_data.to_vec()), &[], &letters_shown(grid));
    let (pages, clipped, margins) = draw_sheet(&mut board, grid, paper, setup, true);
    let total = pages.len();
    draw_header_footer(&mut board, grid, paper, pages, margins, 0, total, setup.default_pt);
    (board.leaves, clipped)
}

/// **ブックを1つの PDF にする。** シートを順に、同じ文書へ足していく。
///
/// 頁番号(&P)と総頁(&N)は**ブック通し** — Excel がブック全体を刷る
/// ときと同じで、「1つの PDF」に人が期待する数え方(2026-08-13 発注者
/// 「Book.to_pdf をつくりましょう」)。ヘッダー/フッターの文言は
/// シートごとの物がそのシートの頁に載る。
///
/// 紙の大きさ・向き・余白・印刷範囲は**シートごと**に効く(1冊の中で
/// A4 縦と A4 横が混ざってよい)。返りは切れた列の数の合計。
/// 見えないシート(hidden)は刷らない — 画面と同じ。
pub fn book_to_pdf<W: Write>(
    sheets: &[(&Grid, Paper, PrintSetup)],
    font_data: &[u8],
    out: W,
) -> Result<u32, String> {
    book_to_pdf_fonts(sheets, &[("".to_string(), font_data.to_vec())], out)
}

/// **書体を名前つきで何本か渡す形。** セルが名指しした書体で刷り分けます
/// (2026-08-31。Fable の指摘2 — 明朝のセルがゴシックで出ていました)。
///
/// 1本目が既定です。名指しの無いセルと、知らない名前はそちらで描きます。
pub fn book_to_pdf_fonts<W: Write>(
    sheets: &[(&Grid, Paper, PrintSetup)],
    fonts: &[(String, Vec<u8>)],
    out: W,
) -> Result<u32, String> {
    book_to_pdf_pages(sheets, fonts, None, out)
}

/// [`book_to_pdf_fonts`] that keeps only the pages `pages_range` (first and last, 0 based, both
/// included) of the whole book.
pub fn book_to_pdf_pages<W: Write>(
    sheets: &[(&Grid, Paper, PrintSetup)],
    fonts: &[(String, Vec<u8>)],
    pages_range: Option<(usize, usize)>,
    out: W,
) -> Result<u32, String> {
    let (mut board, clipped) = book_board(sheets, fonts, &[])?;
    keep_pages(&mut board.leaves, pages_range);
    let paper1 = sheets[0].1;
    let data: Vec<&[u8]> = fonts.iter().map(|(_, d)| d.as_slice()).collect();
    board.save_fonts(paper1, &data, out)?;
    Ok(clipped)
}

/// Drops the leaves outside `range` (first and last, 0 based, both included).
fn keep_pages(leaves: &mut Vec<pdfw::Leaf>, range: Option<(usize, usize)>) {
    if let Some((a, b)) = range {
        let b = b.min(leaves.len().saturating_sub(1));
        if a <= b && a < leaves.len() {
            *leaves = leaves.drain(a..=b).collect();
        }
    }
}

/// The cells and shapes of one sheet whose places on the pages are wanted,
/// each with the key its [`pdfw::Spot`]s are filed under.
#[derive(Debug, Clone, Default)]
pub struct Wanted {
    pub cells: std::collections::HashMap<book::Pos, String>,
    /// Index in `shapes` then `shapes_new`
    pub shapes: std::collections::HashMap<usize, String>,
    /// Stretches of a cell's text (first char and count, line breaks not
    /// counted): the spot is the box the text of those chars is set in
    pub text: WantText,
}

/// **The pages of a book without writing a PDF**: the same layout as
/// [`book_to_pdf_fonts`], returned as the draw list. `wanted` (one per
/// sheet, or empty) asks where cells and shapes land.
pub fn book_leaves_fonts(
    sheets: &[(&Grid, Paper, PrintSetup)],
    fonts: &[(String, Vec<u8>)],
    wanted: &[Wanted],
) -> Result<Vec<pdfw::Leaf>, String> {
    Ok(book_board(sheets, fonts, wanted)?.0.leaves)
}

fn book_board(
    sheets: &[(&Grid, Paper, PrintSetup)],
    fonts: &[(String, Vec<u8>)],
    wanted: &[Wanted],
) -> Result<(Board, u32), String> {
    let first = sheets.first().ok_or("シートがありません")?;
    // A large-table sheet is drawn as ordinary cells
    if sheets.iter().any(|(g, _, _)| g.data.is_some()) {
        let own: Vec<Grid> = sheets.iter().map(|(g, _, _)| g.expanded().into_owned()).collect();
        let again: Vec<(&Grid, Paper, PrintSetup)> =
            own.iter().zip(sheets).map(|(g, (_, p, s))| (g, *p, s.clone())).collect();
        return book_board(&again, fonts, wanted);
    }
    let paper1 = first.1;
    let mut clipped = 0u32;
    let mut board = Board::new(paper1);
    board.fonts = fonts.iter().map(|(n, _)| n.clone()).collect();
    // **字送りの表は1冊ぶんまとめて。** 紙束は1つで、どのシートの
    // セルも同じ番号で書体を引くためです
    let mut letter = std::collections::BTreeSet::new();
    for (grid, _, _) in sheets {
        letter.extend(letters_shown(grid));
    }
    let data0: Vec<Vec<u8>> = fonts.iter().map(|(_, d)| d.clone()).collect();
    let face_names: Vec<String> = fonts.iter().map(|(n, _)| n.clone()).collect();
    board.advances = Advances::new(&data0, &face_names, &letter);
    if !first.2.as_libreoffice {
        board.advances.take_kana_palt(&data0, &face_names, &first.2.default_font, &letter);
    }
    // 版組を先に全部済ませる — **総頁が決まってからでないと &N が書けない**
    let mut laid: Vec<(usize, std::ops::Range<usize>, Margins)> = Vec::new();
    let mut carry = true;
    // Excel prints nothing for a sheet with no cells, shapes or pictures (the
    // 2026-12-15 Excel PDF of MHLW 001823803 has no page for its empty
    // sheet). A book of only such sheets still gets its one blank page.
    let blank = |g: &Grid| {
        g.print_extent() == (0, 0)
            && g.shapes.is_empty()
            && g.shapes_new.is_empty()
            && g.images.is_empty()
            && g.images_new.is_empty()
    };
    let all_blank = sheets.iter().all(|(g, _, _)| blank(g));
    for (i, (grid, paper, setup)) in sheets.iter().enumerate() {
        if !all_blank && blank(grid) {
            laid.push((i, 0..0, Margins::default()));
            continue;
        }
        if let Some(w) = wanted.get(i) {
            board.want_cells = w.cells.clone();
            board.want_shapes = w.shapes.clone();
            board.want_text = w.text.clone();
        }
        let (pages, cl, margins) = draw_sheet(&mut board, grid, *paper, setup, carry);
        board.want_cells.clear();
        board.want_shapes.clear();
        board.want_text.clear();
        carry = false;
        clipped += cl;
        laid.push((i, pages, margins));
    }
    let total: usize = laid.iter().map(|(_, p, _)| p.len()).sum();
    let mut offset = 0usize;
    for (i, pages, margins) in laid {
        let (grid, paper, setup) = &sheets[i];
        let n = pages.len();
        draw_header_footer(&mut board, grid, *paper, pages, margins, offset, total, setup.default_pt);
        offset += n;
    }
    board.advances.mark_kana_palt(&mut board.leaves);
    Ok((board, clipped))
}

/// 1枚のシートを、**渡された文書へ**描く(頁を足していく)。
/// `first` は「もう作ってある最初の頁」— 文書の1枚目はここへ入れる。
/// 返りは (このシートの頁, 切れた列の数, 余白)。
/// ヘッダー/フッターは総頁が決まってから別に描く([`draw_header_footer`])。
/// **1枚の紙に左から出す列の並び**。`start` から `n` 本の束の前に、
/// 繰り返すタイトル列を置く — ただし**束より左にあるものだけ**。
/// 束の中や右のタイトル列は、その紙に現に出るか後の紙で出るので繰り返さない
/// (繰り返すと同じ列が1枚に二度出る)。`n` が 0 なら繰り返す分だけ返る。
pub fn band_cols(title_cols: &[u32], start: u32, n: u32) -> Vec<u32> {
    title_cols.iter().copied().filter(|t| *t < start).chain(start..start + n).collect()
}

/// What a run inside a cell sets itself: colour, bold, italic, underline and
/// strike-through; None follows the cell's format
type RunLook = (Option<(f32, f32, f32)>, Option<bool>, Option<bool>, Option<bool>, Option<bool>);

/// **The last printed column, widened for text that runs over empty
/// cells** (LibreOffice, `ScTable::ExtendPrintArea` and `MaybeAddExtraColumn`,
/// 2026-10-17). For each text cell of the printed rows whose right neighbour
/// is empty, the text's width beyond its own column goes on to the right over
/// empty columns until it has room; text centred in its cell needs half of it,
/// right-aligned text none (it runs to the left), and wrapped text none. The
/// first cell with something in it stops the run. Returns the new column
/// count; it never shrinks.
fn overflow_cols(
    grid: &Grid, setup: &PrintSetup, fonts: &[String], advances: &Advances, rows: u32, cols: u32,
) -> u32 {
    let width = |c: u32| -> f32 {
        if grid.col_hidden.contains(&c) {
            return 0.0;
        }
        col_print_mm(&setup.col_basis, grid.col_width_mm(c, &setup.col_basis), 1.0)
    };
    let filled = |r: u32, c: u32| {
        grid.cells.get(&book::Pos::new(r, c)).is_some_and(|x| !x.value.is_empty() || x.formula.is_some())
    };
    let default_pt = if setup.default_pt > 0.0 { setup.default_pt } else { book::DEFAULT_CELL_PT };
    let mut end = cols;
    for (p, cell) in &grid.cells {
        if !matches!(cell.value, Value::Text(_)) {
            continue;
        }
        let t = format_value(&cell.value, cell.fmt.number_format.as_deref(), setup.date1904);
        if p.row >= rows || p.col >= cols || cell.fmt.wrap || matches!(cell.fmt.align, HAlign::Justify | HAlign::Distribute) || t.is_empty() || t.contains('\n') {
            continue;
        }
        if grid.row_hidden.contains(&p.row) || grid.col_hidden.contains(&p.col) || filled(p.row, p.col + 1) {
            continue;
        }
        let fno = fonts.iter().position(|x| Some(x.as_str()) == cell.fmt.font.as_deref()).unwrap_or(0);
        let han = fonts.iter().position(|x| *x == format!("{}{HALF_WIDTH_MARK}", fonts[fno])).unwrap_or(fno);
        let pt = cell.fmt.size_c.map_or(default_pt, |c| c as f32 / 100.0);
        let need: f32 = t
            .chars()
            .map(|ch| advances.letter_mm(if ch.is_ascii() { han } else { fno }, ch, pt))
            .sum::<f32>()
            + 2.0 * CELL_PAD_MM;
        let mut missing = need - width(p.col);
        match cell.fmt.align {
            HAlign::Right => missing = 0.0,
            HAlign::Center | HAlign::CenterContinuous => missing /= 2.0,
            _ => {}
        }
        let mut c = p.col;
        while missing > 0.0 && c < 16383 && !filled(p.row, c + 1) {
            c += 1;
            missing -= width(c);
        }
        end = end.max(c + 1);
    }
    end
}

/// **図形を1つ紙面に描く。**
///
/// `x` と `y_top` は図形を留めるセルの左上(紙の左からと下からの mm)、
/// `scale` は拡大縮小印刷の倍率です。図形自身のずらし(`dx_px`・`dy_px`)は
/// この中で足します。
///
/// **切り出したのは、同じ図形を別の描き手にも渡せるようにするため**です
/// (2026-08-29 発注者「gpui を使うか vello を使うかはテストをして
/// 決めていけばいい」)。形を作る所を1本にしておかないと、紙と画面で
/// 図形の形が食い違います — 角丸が紙だけ四角だったのがその例です。
/// A piece of a line that has one look (a run, or the part of it on this line)
#[derive(Debug, Clone, PartialEq)]
pub struct ShapeTextSeg {
    /// Where the piece starts in the text of the shape (bytes) and its text
    pub byte0: usize,
    pub text: String,
    /// Left edge from the left edge of the shape, and the width the layout counted
    pub x_mm: f32,
    pub w_mm: f32,
    pub look: book::RunLook,
}

/// One line of the text of a shape, as the paper sets it (`draw_shape`). Positions are in mm from
/// the top left corner of the shape.
#[derive(Debug, Clone, PartialEq)]
pub struct ShapeTextLine {
    /// Where the line starts in the text of the shape (bytes) and its text; a line that was
    /// wrapped keeps the space it ends with
    pub byte0: usize,
    pub text: String,
    /// Left edge of the first letter, and the baseline (down from the top of the shape)
    pub x_mm: f32,
    pub base_mm: f32,
    pub w_mm: f32,
    /// The top of the line (down from the top of the shape) and its height
    pub top_mm: f32,
    pub h_mm: f32,
    /// The pieces with one look each, left to right
    pub segs: Vec<ShapeTextSeg>,
}

/// The lines of the text of a shape, for drawing it and for the caret and the pointer of
/// the editor. The drawing uses the same lines, so they cannot differ. The width of a letter
/// that [`Self::caret`], [`Self::x_in`] and [`Self::byte_at`] take is `w(look, char)` in mm: the
/// layout itself counts [`Self::approx`], the caret may use the advances of the face
#[derive(Debug, Clone, PartialEq)]
pub struct ShapeTextLayout {
    pub lines: Vec<ShapeTextLine>,
    /// The height of a line of the shape's own size, and that size (pt)
    pub line_mm: f32,
    pub pt: f32,
}

/// The width of a letter in mm
pub type Adv<'a> = &'a dyn Fn(&book::RunLook, char) -> f32;

/// The width in mm of a letter set in `look` (at the size of the look), as the face the run is
/// drawn in gives it (`typeset::font::letter_advance_em`: regular, bold or italic face of the
/// family, the face that has the letter when that one lacks it). `base` is the face of the
/// whole shape, for a run that names none. A line break has no width
pub fn face_advance(base: Option<&str>) -> impl Fn(&book::RunLook, char) -> f32 + '_ {
    face_advance_in(base, None)
}

/// [`face_advance`] for a page whose list of faces is `fonts` (the names the PDF embeds). The
/// print draws a run in the bold or italic face only when the list holds it
/// (`typeset::font::weight_name`); otherwise it draws the regular face (made bold by a stroke,
/// slanted by a shear), and the widths are those of the regular face
pub fn face_advance_in<'a>(base: Option<&'a str>, fonts: Option<&'a [String]>) -> impl Fn(&book::RunLook, char) -> f32 + 'a {
    face_advance_palt(base, fonts, false)
}

/// [`face_advance`] for the screen of a book that is not an ods: the kana of an absent
/// proportional font take `palt`, as on paper
pub fn face_advance_with_palt(base: Option<&str>) -> impl Fn(&book::RunLook, char) -> f32 + '_ {
    face_advance_palt(base, None, true)
}

/// [`face_advance_in`]; with `by_name` a name of an absent proportional font measures its kana
/// with `palt` (a resolved name carries [`typeset::font::PALT_MARK`] already)
fn face_advance_palt<'a>(base: Option<&'a str>, fonts: Option<&'a [String]>, by_name: bool) -> impl Fn(&book::RunLook, char) -> f32 + 'a {
    move |l: &book::RunLook, c: char| {
        if c == book::LINE_BREAK {
            return 0.0;
        }
        let name = l.font.as_deref().or(base);
        let (b, i) = match (fonts, name) {
            (Some(f), Some(n)) if (l.bold || l.italic) && !f.iter().any(|x| x == &typeset::font::weight_name(n, l.bold, l.italic)) => (false, false),
            (Some(_), None) if l.bold || l.italic => (false, false),
            _ => (l.bold, l.italic),
        };
        let marked = name.filter(|_| by_name && typeset::font::is_kana(c)).map(typeset::font::mark_kana_palt);
        let em = typeset::font::letter_advance_em(marked.as_deref().or(name), b, i, c)
            .unwrap_or(if c.is_ascii() { 0.55 } else { 1.0 });
        em * l.drawn().0 * 25.4 / 72.0
    }
}

impl ShapeTextLayout {
    /// The widths the paper wraps and aligns with (half-width 0.55 em, full-width 1 em)
    pub fn approx(&self) -> impl Fn(&book::RunLook, char) -> f32 {
        move |l: &book::RunLook, c: char| {
            if c == book::LINE_BREAK {
                return 0.0;
            }
            (if c.is_ascii() { 0.55 } else { 1.0 }) * l.drawn().0 * 25.4 / 72.0
        }
    }

    /// The line the byte `at` is on (a position at a wrap belongs to the line after it, as in the body
    /// text), and the distance from the left edge of the shape to it
    pub fn caret(&self, at: usize, w: Adv) -> Option<(usize, f32)> {
        let k = self.lines.iter().rposition(|l| l.byte0 <= at)?;
        let l = &self.lines[k];
        // A position at the end of a wrapped line belongs to the line after it, unless it is the last
        let end = l.byte0 + l.text.len();
        let k = if at > end && k + 1 < self.lines.len() { k + 1 } else { k };
        Some((k, self.x_in(k, at, w)))
    }

    /// The distance from the left edge of the shape to the byte `at` of line `k` (a byte
    /// outside the line is taken to its nearest end)
    pub fn x_in(&self, k: usize, at: usize, w: Adv) -> f32 {
        let Some(l) = self.lines.get(k) else { return 0.0 };
        let mut x = l.x_mm;
        for sg in &l.segs {
            x = sg.x_mm;
            if at <= sg.byte0 {
                return x;
            }
            let n = (at - sg.byte0).min(sg.text.len());
            if n < sg.text.len() {
                return x + sg.text.get(..n).unwrap_or("").chars().map(|c| w(&sg.look, c)).sum::<f32>();
            }
            x += sg.text.chars().map(|c| w(&sg.look, c)).sum::<f32>();
        }
        x
    }

    /// The byte of the text that stands at `x_mm` (from the left edge of the shape) on line `k`
    pub fn byte_at(&self, k: usize, x_mm: f32, w: Adv) -> usize {
        let Some(l) = self.lines.get(k) else { return 0 };
        for sg in &l.segs {
            let mut x = sg.x_mm;
            for (i, c) in sg.text.char_indices() {
                let cw = w(&sg.look, c);
                if x_mm < x + cw / 2.0 {
                    return sg.byte0 + i;
                }
                x += cw;
            }
        }
        // The end of a wrapped line is in front of the space it keeps, so that the caret does not
        // jump to the next line
        let end = l.byte0 + l.text.len();
        if k + 1 < self.lines.len() && self.lines[k + 1].byte0 == end {
            end.saturating_sub(l.text.chars().last().filter(|c| *c == ' ' || *c == book::LINE_BREAK).map_or(0, |c| c.len_utf8()))
        } else {
            end
        }
    }

    /// The line that stands at `y_mm` (from the top of the shape); the nearest one outside
    pub fn line_at(&self, y_mm: f32) -> usize {
        for (k, l) in self.lines.iter().enumerate() {
            if y_mm < l.top_mm + l.h_mm {
                return k;
            }
        }
        self.lines.len().saturating_sub(1)
    }

    /// The line at the point (`x_mm`, `y_mm`) from the top left corner of the shape: of the lines
    /// that stand side by side at that height (the cells of a table) the one whose width
    /// holds `x_mm`, or the nearest one
    pub fn line_at_point(&self, x_mm: f32, y_mm: f32) -> usize {
        let k = self.line_at(y_mm);
        let Some(first) = self.lines.get(k) else { return k };
        let mut best = (k, f32::MAX);
        for (j, l) in self.lines.iter().enumerate() {
            // the same row: the lines whose top is about where the top of the line found is
            if (l.top_mm - first.top_mm).abs() < first.h_mm / 2.0 {
                let (a, b) = (l.x_mm, l.x_mm + l.w_mm);
                let d = if x_mm < a { a - x_mm } else if x_mm > b { x_mm - b } else { 0.0 };
                if d < best.1 {
                    best = (j, d);
                }
            }
        }
        best.0
    }

    /// The rectangles (x, y, width, height, from the top left corner of the shape) of the bytes
    /// `from..to`, one for each line they touch: the selection
    pub fn range_rects(&self, from: usize, to: usize, w: Adv) -> Vec<[f32; 4]> {
        let mut out = Vec::new();
        for (k, l) in self.lines.iter().enumerate() {
            let (a, b) = (from.max(l.byte0), to.min(l.byte0 + l.text.len()));
            if a < b {
                let (x0, x1) = (self.x_in(k, a, w), self.x_in(k, b, w));
                out.push([x0, l.top_mm, (x1 - x0).max(0.8), l.h_mm]);
            }
        }
        out
    }
}

/// How the horizontal text of a shape is set: wrapped at the box, in lines of the height the box
/// or the face says, placed by the vertical anchor and the alignment of each paragraph
/// (ECMA-376 20.1.2.1.1 a:bodyPr, 21.1.2.2.7 a:pPr). The paragraphs with runs the shape holds
/// (`SheetShape::paras`) are laid out when they spell `t`, each run with its own size, face and
/// look; otherwise `t` is set in the look of the whole shape. `w` and `h` are the size of the
/// box in mm and `scale` the size of the letters
pub fn shape_text_layout(sp: &book::SheetShape, t: &str, w: f32, h: f32, scale: f32) -> ShapeTextLayout {
    let adv = face_advance(sp.text_fmt.font.as_deref());
    shape_text_layout_with(sp, t, w, h, scale, &adv)
}

/// [`shape_text_layout`] with the widths of the letters counted by `adv` (mm at the size of
/// the look, before `scale`). The paper and the editors pass [`face_advance`] and use the
/// same function for the caret, the selection and the hit test; [`ShapeTextLayout::approx`]
/// gives the estimate of half a width of 0.55 em that needs no font
pub fn shape_text_layout_with(sp: &book::SheetShape, t: &str, w: f32, h: f32, scale: f32, adv: Adv) -> ShapeTextLayout {
    let tf = &sp.text_fmt;
    let pt = tf.size_pt.unwrap_or(11.0) * scale;
    let (il, ir, it, ib) = sp.text_ins_mm(w, h);
    let inner = (w - il - ir).max(pt * 25.4 / 72.0);
    let paras = match sp.rich() {
        Some(p) if book::paras_text(p) == t => p.to_vec(),
        _ => book::plain_paras(t),
    };
    let em = typeset::font::line_em(tf.font.as_deref()).unwrap_or(1.25);
    let ascent = typeset::font::line_ascent_em(tf.font.as_deref()).filter(|e| *e > 0.0 && *e <= em).unwrap_or(0.9);
    let mm = |pt: f32| pt * 25.4 / 72.0;
    let single = |l: &book::RunLook, c: char| adv(l, c) * scale;
    struct Ch {
        c: char,
        run: usize,
        byte: usize,
        w: f32,
    }
    let mut lines: Vec<ShapeTextLine> = Vec::new();
    let mut at = 0usize;
    for para in &paras {
        let mut looks: Vec<book::RunLook> = para.runs.iter().map(|r| book::RunLook::of(tf, r)).collect();
        if looks.is_empty() {
            looks.push(book::RunLook::of(tf, &book::RichRun::default()));
        }
        let mut chars: Vec<Ch> = Vec::new();
        let mut byte = at;
        for (ri, r) in para.runs.iter().enumerate() {
            for c in r.text.chars() {
                chars.push(Ch { c, run: ri, byte, w: single(&looks[ri], c) });
                byte += c.len_utf8();
            }
        }
        // The break rule of a cell (`typeset::cellalign::break_lines`): a Latin word that does not
        // fit moves down whole, a space that does not fit stays at the end of its line
        let mut parts: Vec<Vec<usize>> = Vec::new();
        let (mut cur, mut x): (Vec<usize>, f32) = (Vec::new(), 0.0);
        let plain = |c: char| c.is_ascii() && !c.is_whitespace();
        for i in 0..chars.len() {
            let (c, cw) = (chars[i].c, chars[i].w);
            // A line break inside the paragraph (a:br) ends the line it stands on
            if c == book::LINE_BREAK {
                cur.push(i);
                parts.push(std::mem::take(&mut cur));
                x = 0.0;
                continue;
            }
            if c == ' ' && x + cw > inner {
                cur.push(i);
                x += cw;
                continue;
            }
            if !cur.is_empty() && x + cw > inner {
                let mut tail: Vec<usize> = Vec::new();
                if plain(c) && cur.last().is_some_and(|&j| plain(chars[j].c)) {
                    let start = cur.iter().rposition(|&j| !(plain(chars[j].c) && chars[j].c != '-')).map_or(0, |i| i + 1);
                    if start > 0 {
                        tail = cur.split_off(start);
                    }
                }
                parts.push(std::mem::take(&mut cur));
                x = tail.iter().map(|&j| chars[j].w).sum();
                cur = tail;
            }
            cur.push(i);
            x += cw;
        }
        parts.push(cur);
        let (align, _) = sp.para_look(para);
        let mut first = true;
        for part in parts {
            let byte0 = part.first().map_or(at, |&i| chars[i].byte);
            let text: String = part.iter().map(|&i| chars[i].c).collect();
            let part_w: f32 = part.iter().map(|&i| chars[i].w).sum();
            let x0 = match align {
                book::HAlign::Center => il + (w - il - ir - part_w) / 2.0,
                book::HAlign::Right => w - ir - part_w,
                _ => il,
            };
            let _ = &mut first;
            // pieces of one run
            let mut segs: Vec<ShapeTextSeg> = Vec::new();
            let mut x = x0;
            let mut j = 0;
            // The break character stands in the text of the line but is not drawn
            let part: Vec<usize> = part.iter().copied().filter(|&i| chars[i].c != book::LINE_BREAK).collect();
            while j < part.len() {
                let run = chars[part[j]].run;
                let mut k = j;
                while k < part.len() && chars[part[k]].run == run {
                    k += 1;
                }
                let st: String = part[j..k].iter().map(|&i| chars[i].c).collect();
                let sw: f32 = part[j..k].iter().map(|&i| chars[i].w).sum();
                segs.push(ShapeTextSeg { byte0: chars[part[j]].byte, text: st, x_mm: x, w_mm: sw, look: looks[run].clone() });
                x += sw;
                j = k;
            }
            let big = part.iter().map(|&i| looks[chars[i].run].size_pt).fold(0.0f32, f32::max);
            let big = if part.is_empty() { looks[0].size_pt } else { big } * scale;
            let h_line = match tf.line_pt {
                Some(v) => v * scale * 25.4 / 72.0,
                None => mm(big) * em,
            };
            lines.push(ShapeTextLine {
                byte0,
                text,
                x_mm: x0,
                base_mm: mm(big) * ascent,
                w_mm: part_w,
                top_mm: 0.0,
                h_mm: h_line,
                segs,
            });
        }
        at += para.text().len() + 1;
    }
    let block: f32 = lines.iter().map(|l| l.h_mm).sum();
    let room = (h - it - ib - block).max(0.0);
    let top_gap = match tf.anchor {
        book::TextAnchor::Top => 0.0,
        book::TextAnchor::Middle => room / 2.0,
        book::TextAnchor::Bottom => room,
    };
    let mut y = it + top_gap;
    for l in &mut lines {
        l.top_mm = y;
        l.base_mm += y;
        y += l.h_mm;
    }
    ShapeTextLayout { line_mm: mm(pt) * em, lines, pt }
}

#[cfg(test)]
mod tests {
    /// The print preview draws the leaves of `sheet_leaves_font`: they are the pages of the PDF.
    #[test]
    fn the_preview_leaves_are_the_pages_of_the_pdf() {
        let mut g = Grid { name: "見本".into(), ..Default::default() };
        for r in 0..120u32 {
            g.set(Pos::new(r, 0), Cell { formula: None, value: Value::Text(format!("行{r}")), fmt: Default::default() });
        }
        g.header = Some("&Cヘッダー".into());
        let (fam, _) = typeset::font::for_document(None).unwrap();
        let data = typeset::font::load(fam).unwrap();
        let setup = PrintSetup::default();
        let (leaves, _) = sheet_leaves_font(&g, &data, Paper::default(), &setup);
        let mut pdf = Vec::new();
        sheet_to_pdf(&g, &data, Paper::default(), &setup, &mut pdf).unwrap();
        let text = String::from_utf8_lossy(&pdf);
        let pages = text.matches("/Type /Page\n").count() + text.matches("/Type /Page ").count() + text.matches("/Type/Page/").count();
        assert!(leaves.len() >= 2, "{}", leaves.len());
        assert!(pages == 0 || pages == leaves.len(), "{pages} pages in the PDF, {} leaves", leaves.len());
        // The header is on every leaf
        assert!(leaves.iter().all(|l| l.pieces.iter().any(|p| p.text.contains("ヘッダー"))));
    }

    /// A large-table sheet is printed as the same sheet made of cells: the same pages and the
    /// same pieces of text in the same places, on the one-sheet and the book routes.
    #[test]
    fn a_large_table_sheet_prints_like_the_same_sheet_of_cells() {
        use book::datatable::DataTable;
        let t = |s: &str| Value::Text(s.into());
        let mut rows: Vec<Vec<Value>> = Vec::new();
        for r in 0..120u32 {
            rows.push(vec![
                t(&format!("品{}", r % 7)),
                if r % 11 == 0 { Value::Empty } else { Value::Number(r as f64 * 10.5) },
                Value::Number(46000.0 + r as f64),
                if r % 5 == 0 { Value::Empty } else { Value::Bool(r % 2 == 0) },
            ]);
        }
        let date = CellFormat { number_format: Some("yyyy/m/d".into()), ..Default::default() };
        let mut table = DataTable::from_rows(["品名", "金額", "日付", "済"], &rows).unwrap();
        table.set_format(2, date.clone()).unwrap();
        let mut big = Grid { name: "売上".into(), ..Default::default() };
        big.set_data(table);
        let mut cells = Grid { name: "売上".into(), ..Default::default() };
        for (c, n) in ["品名", "金額", "日付", "済"].iter().enumerate() {
            cells.set(Pos::new(0, c as u32), Cell { formula: None, value: t(n), fmt: Default::default() });
        }
        for (r, row) in rows.iter().enumerate() {
            for (c, v) in row.iter().enumerate() {
                let fmt = if c == 2 { date.clone() } else { CellFormat::default() };
                if v.is_empty() && fmt.is_plain() {
                    continue;
                }
                cells.set(Pos::new(r as u32 + 1, c as u32), Cell { formula: None, value: v.clone(), fmt });
            }
        }
        let (fam, _) = typeset::font::for_document(None).unwrap();
        let data = typeset::font::load(fam).unwrap();
        let setup = PrintSetup::default();
        let pieces = |ls: &[pdfw::Leaf]| -> Vec<Vec<(String, i32, i32)>> {
            ls.iter()
                .map(|l| l.pieces.iter().map(|p| (p.text.clone(), (p.x_mm * 100.0) as i32, (p.y_mm * 100.0) as i32)).collect())
                .collect()
        };
        let (a, _) = sheet_leaves_font(&big, &data, Paper::default(), &setup);
        let (b, _) = sheet_leaves_font(&cells, &data, Paper::default(), &setup);
        assert!(a.len() >= 2, "{}", a.len());
        assert_eq!(a.len(), b.len());
        assert_eq!(pieces(&a), pieces(&b));
        assert!(a[0].pieces.iter().any(|p| p.text.contains("品名")));
        assert!(a[0].pieces.iter().any(|p| p.text == "10.5"));
        // The same through the one-sheet PDF and the book routes
        let mut pa = Vec::new();
        let mut pb = Vec::new();
        sheet_to_pdf(&big, &data, Paper::default(), &setup, &mut pa).unwrap();
        sheet_to_pdf(&cells, &data, Paper::default(), &setup, &mut pb).unwrap();
        let pages = |pdf: &[u8]| {
            let s = String::from_utf8_lossy(pdf);
            s.matches("/Type /Page\n").count() + s.matches("/Type /Page ").count() + s.matches("/Type/Page/").count()
        };
        assert_eq!(pages(&pa), pages(&pb));
        let fonts = vec![(String::new(), data.clone())];
        let la = book_leaves_fonts(&[(&big, Paper::default(), PrintSetup::default())], &fonts, &[]).unwrap();
        let lb = book_leaves_fonts(&[(&cells, Paper::default(), PrintSetup::default())], &fonts, &[]).unwrap();
        assert_eq!(pieces(&la), pieces(&lb));
        let mut oa = Vec::new();
        let mut ob = Vec::new();
        book_to_pdf(&[(&big, Paper::default(), PrintSetup::default())], &data, &mut oa).unwrap();
        book_to_pdf(&[(&cells, Paper::default(), PrintSetup::default())], &data, &mut ob).unwrap();
        assert_eq!(pages(&oa), pages(&ob));
    }

    /// **セルが名指しした書体で刷り分ける。**
    ///
    /// 2026-08-31、国税庁の酒税の表(Fable の指摘2)。PDF に埋める書体が
    /// 1本だけで、明朝のセルもゴシックのセルも同じ字で出ていました。
    #[test]
    fn a_cell_prints_in_the_font_it_names() {
        let mut g = Grid { name: "見本".into(), ..Default::default() };
        for (c, the_name) in [(0u32, None), (1, Some("明朝")), (2, Some("ゴシック"))] {
            g.set(Pos::new(0, c), Cell {
                formula: None,
                value: Value::Text("あ".into()),
                fmt: CellFormat { font: the_name.map(str::to_string), ..Default::default() },
            });
        }
        // 書体の名前だけを渡します(実体はどれも同じで構いません)
        let d = typeset::font::load(typeset::font::for_text(None, "あ".chars()).unwrap().0).unwrap();
        let fonts: Vec<(String, Vec<u8>)> = ["", "明朝", "ゴシック"]
            .iter().map(|n| (n.to_string(), d.clone())).collect();
        let setup = PrintSetup::default();
        let mut out = Vec::new();
        book_to_pdf_fonts(&[(&g, Paper::default(), setup)], &fonts, &mut out).unwrap();
        // 置いたかけらの書体の番号が 0・1・2 に分かれていること
        let mut board = Board::new(Paper::default());
        board.fonts = fonts.iter().map(|(n, _)| n.clone()).collect();
        let leaves = {
            let s2 = PrintSetup::default();
            sheet_leaves_fonts(&g, Paper::default(), &s2, &board.fonts).unwrap()
        };
        let mut ban: Vec<u8> = leaves.iter().flat_map(|l| l.pieces.iter().map(|p| p.font)).collect();
        ban.sort_unstable();
        ban.dedup();
        assert_eq!(ban, vec![0, 1, 2], "書体が1本に落ちている: {ban:?}");
    }

    /// Only the letters a cell's font lacks are drawn in the first face; the others stay in it
    #[test]
    fn a_latin_font_keeps_its_letters_beside_japanese() {
        use typeset::font;
        let Some(latin) = font::list().iter().find(|f| f.regular && f.latin && !f.han && font::letters_of(&f.name).is_some_and(|l| l.has('A') && !l.has('漢'))) else { return };
        let mut g = Grid { name: "Sheet".into(), ..Default::default() };
        let fmt = CellFormat { font: Some(latin.name.clone()), ..Default::default() };
        g.set(Pos::new(0, 0), Cell { formula: None, value: Value::Text("漢字AB".into()), fmt });
        let ja = font::load(font::for_text(None, "漢字".chars()).unwrap().0).unwrap();
        let fonts = vec![(String::new(), ja), (latin.name.clone(), font::load(latin).unwrap())];
        let leaves = book_leaves_fonts(&[(&g, Paper::default(), PrintSetup::default())], &fonts, &[]).unwrap();
        let got: Vec<(&str, u8)> = leaves[0].pieces.iter().map(|p| (p.text.as_str(), p.font)).collect();
        assert_eq!(got, [("漢字", 0), ("AB", 1)]);
    }

    /// **均等割付は字をセルの幅いっぱいに配る。**
    ///
    /// 2026-08-31、国税庁の酒税の表(Fable の指摘5)。区分の列は
    /// 「清 酒」のように割り付きます。前は左に詰めていました。
    #[test]
    fn a_distributed_cell_spreads_its_characters() {
        let draw_with = |align| -> Vec<f32> {
            let mut g = Grid { name: "見本".into(), ..Default::default() };
            g.set_col_xlsx(0, 20.0, &book::ColBasis::default());
            g.set(Pos::new(0, 0), Cell {
                formula: None,
                value: Value::Text("清酒".into()),
                fmt: CellFormat { align, ..Default::default() },
            });
            let leaves = sheet_leaves(&g, Paper::default(), &PrintSetup::default()).unwrap();
            leaves.iter().flat_map(|l| l.pieces.iter().map(|p| p.x_mm)).collect()
        };
        let left_xs = draw_with(book::HAlign::Left);
        let spread = draw_with(book::HAlign::Distribute);
        assert_eq!(spread.len(), 2, "字を1つずつ置いていない: {spread:?}");
        let left_w = left_xs.iter().cloned().fold(0.0f32, f32::max)
            - left_xs.iter().cloned().fold(f32::MAX, f32::min);
        let spread_w = spread.iter().cloned().fold(0.0f32, f32::max)
            - spread.iter().cloned().fold(f32::MAX, f32::min);
        assert!(spread_w > left_w * 2.0, "広がっていない: 左詰め {left_w} / 割付 {spread_w}");
    }

    /// The phonetic guide of a cell is printed small, above the text, inside the cell.
    #[test]
    fn a_phonetic_guide_is_printed_above_the_text() {
        use book::Pos;
        let mut g = Grid { name: "見本".into(), ..Default::default() };
        g.set_col_xlsx(0, 20.0, &book::ColBasis::default());
        let p = Pos::new(0, 0);
        g.set(p, Cell { formula: None, value: Value::Text("斎藤".into()),
                        fmt: CellFormat { size_c: Some(1000), ..Default::default() } });
        g.row_height.insert(0, book::row_height_with_guide(12.0, 10.0));
        let pieces = |g: &Grid| {
            let ls = sheet_leaves(g, Paper::default(), &PrintSetup::default()).unwrap();
            ls.iter().flat_map(|l| l.pieces.iter().map(|x| (x.text.clone(), x.size_pt, x.y_mm))).collect::<Vec<_>>()
        };
        assert_eq!(pieces(&g).len(), 1);
        g.phonetics.insert(p, "サイトウ".into());
        g.phonetic_show.insert(p);
        let v = pieces(&g);
        let text = v.iter().find(|x| x.0.contains("斎")).expect("the text");
        let guide = v.iter().find(|x| x.0.contains("サイトウ")).expect("the guide is not printed");
        assert!((guide.1 - 6.0).abs() < 0.01, "size {}", guide.1);
        assert!(guide.2 > text.2 + 1.0, "the guide is not above the text: {} {}", guide.2, text.2);
    }

    /// The phonetic settings of a cell decide the characters and the size of the printed guide
    #[test]
    fn the_printed_guide_follows_the_phonetic_settings() {
        use book::{GuideAlign, GuideFont, PhoneticLook, PhoneticType, Pos};
        let mut g = Grid { name: "見本".into(), ..Default::default() };
        g.set_col_xlsx(0, 20.0, &book::ColBasis::default());
        let p = Pos::new(0, 0);
        g.set(p, Cell { formula: None, value: Value::Text("斎藤".into()),
                        fmt: CellFormat { size_c: Some(1000), ..Default::default() } });
        g.row_height.insert(0, book::row_height_with_guide(12.0, 10.0));
        g.phonetics.insert(p, "サイトウ".into());
        g.phonetic_show.insert(p);
        g.phonetic_look.insert(p, PhoneticLook {
            kind: PhoneticType::Hiragana,
            align: GuideAlign::Center,
            font: Some(GuideFont { size_pt: Some(8.0), ..Default::default() }),
            font_id: None,
        });
        let ls = sheet_leaves(&g, Paper::default(), &PrintSetup::default()).unwrap();
        let pieces: Vec<_> = ls.iter().flat_map(|l| l.pieces.iter()).collect();
        let guide = pieces.iter().find(|x| x.text.contains("さいとう")).expect("the guide is printed in hiragana");
        assert!((guide.size_pt - 8.0).abs() < 0.01, "size {}", guide.size_pt);
        assert!(!pieces.iter().any(|x| x.text.contains("サイトウ")));
    }

    /// **セルの中で飾りが変わっても、その大きさで描く。**
    ///
    /// 2026-08-31 発注者「セルのサイズは8ポイントで英字だけ6ポイントに
    /// 設定しています」。セル1つに大きさ1つだと、6pt の英文が 8pt で出て、
    /// 折り返しの位置もずれます。
    #[test]
    fn a_run_inside_a_cell_keeps_its_own_size() {
        use book::{Pos, RichRun};
        let mut g = Grid { name: "見本".into(), ..Default::default() };
        g.set_col_xlsx(0, 12.0, &book::ColBasis::default());
        let p = Pos::new(0, 0);
        g.set(p, Cell {
            formula: None,
            value: Value::Text("販売場数\nNumber of licensed sites".into()),
            fmt: CellFormat { wrap: true, size_c: Some(800), ..Default::default() },
        });
        g.rich_runs.insert(p, vec![
            RichRun { text: "販売場数\n".into(), ..Default::default() },
            RichRun { text: "Number of licensed sites".into(), size_pt: Some(6.0),
                      font: Some("Century".into()), ..Default::default() },
        ]);
        // **PDF の中身ではなく、置いた字を見ます**(流れは圧縮されます)
        let leaves = sheet_leaves(&g, Paper::default(), &PrintSetup::default()).unwrap();
        let mut sizes: Vec<f32> = leaves.iter()
            .flat_map(|l| l.pieces.iter().map(|x| x.size_pt))
            .collect();
        sizes.sort_by(|a, b| a.partial_cmp(b).unwrap());
        sizes.dedup_by(|a, b| (*a - *b).abs() < 0.01);
        assert!(sizes.iter().any(|v| (v - 6.0).abs() < 0.01),
                "6pt の run が 6pt で置かれていない: {sizes:?}");
        assert!(sizes.iter().any(|v| (v - 8.0).abs() < 0.01),
                "セルの 8pt が出ていない: {sizes:?}");
        // 日本語と英語が別の行に折れていること
        let text_lines: std::collections::BTreeSet<i32> = leaves.iter()
            .flat_map(|l| l.pieces.iter().map(|x| (x.y_mm * 10.0) as i32))
            .collect();
        assert!(text_lines.len() >= 2, "セルの中の改行で行が分かれていない");
    }

    /// **列の幅は Excel の式で出す。**
    ///
    /// 2026-08-30 に「1文字 = 2.0mm」の掛け算をやめました。2026-08-31、
    /// その置き換え先も違っていたことが分かりました。文字数から画素を出す
    /// 式を、保存された幅に当てていたためです。2026-09-09 に、数える単位を
    /// 96dpi の画素から紙の点(pt)へ替えました。
    ///
    /// 下の値は、官公庁が公開している xlsx を Excel(macOS)が出した PDF から
    /// 罫線の間隔を測った物です。どれも標準の書体が ＭＳ Ｐゴシック 11pt で、
    /// 数字1文字は 6pt です。倍率も「紙に合わせる」も掛かっていないシートを
    /// 選んであるので、測った値がそのまま列の幅です。
    ///
    /// * 幅 2.125 → 13pt(岐阜労働局 000785764.xlsx)
    /// * 幅 3.125 → 19pt、幅 5.75 → 34pt(同 002668148.xlsx)
    /// * 幅 7 → 42pt、幅 12.5 → 75pt(日野市 r6daicho_itaku.xlsx)
    #[test]
    fn a_column_is_as_wide_as_excel_makes_it() {
        // Measured from the rules of PDFs Excel for Mac printed of public
        // xlsx files, every one in MS P Gothic 11pt (a 6pt digit on a Mac),
        // on sheets with no scaling (2026-09-09). They hold for a workbook
        // read the Mac's way; Windows counts 96 dpi pixels instead
        let mac = book::ColBasis::new(book::Platform::Mac, 5.5);
        for (col_w, pt) in [(2.125, 13.0), (3.125, 19.0), (5.75, 34.0), (7.0, 42.0), (12.5, 75.0)] {
            let came = mac.chars_to_mm(col_w);
            let mm = pt * 25.4 / 72.0;
            assert!((came - mm).abs() < 0.05, "幅 {col_w} は Mac で {pt}pt のはずが {came}mm");
        }
        // A column with no width is 8 digits and 5 points on a Mac: 53pt
        // (column A of Hino City's labour ledger, matching Excel's PDF)
        let default_w = mac.default_mm(8.0);
        assert!((default_w - 53.0 * 25.4 / 72.0).abs() < 0.05, "既定の列幅が 53pt でない: {default_w}mm");
    }

    /// **Read the Mac way, a row is cut down to whole points.**
    ///
    /// Measured on the horizontal rules of Mac Excel's PDFs (2026-09-09): an
    /// 18.75pt row advances 18pt, 22.5 → 22, 37.5 → 37, 16.5 → 16. Without
    /// it 20 rows drift by 15pt (Gifu Labour Bureau 002668148.xlsx, Hino City
    /// r6daicho_itaku.xlsx). Read the Windows way (the default), the height
    /// is the value in the file, as ECMA-376 18.3.1.73 gives it (2026-09-24).
    #[test]
    fn a_row_is_as_tall_as_the_platforms_excel_makes_it() {
        let mac = book::ColBasis::new(book::Platform::Mac, 5.5);
        let win = book::ColBasis::new(book::Platform::Windows, 5.5);
        for (pt, expected) in [(18.75, 18.0), (22.5, 22.0), (37.5, 37.0), (16.5, 16.0), (13.5, 13.0)] {
            let mm = |p: f32| p * 25.4 / 72.0;
            assert!((super::floor_mm(pt, &mac) - mm(expected)).abs() < 0.02, "Mac: {pt}pt should be {expected}pt");
            assert!((super::floor_mm(pt, &win) - mm(pt)).abs() < 0.02, "Windows: {pt}pt should stay");
        }
        let mut g = Grid { name: "行".into(), ..Default::default() };
        g.default_row_height = Some(18.75);
        assert!((super::row_print_mm(&g, 0, &mac, 1.0) - 18.0 * 25.4 / 72.0).abs() < 0.02);
        assert!((super::row_print_mm(&g, 0, &win, 1.0) - 18.75 * 25.4 / 72.0).abs() < 0.02);
    }

    use book::{Borders, Cell, CellFormat, Pos, Value};

    use super::*;

    fn grid() -> Grid {
        let mut s = Grid { name: "見積".into(), ..Default::default() };
        for (a1, v) in [("A1", "品名"), ("B1", "金額")] {
            s.set(Pos::parse(a1).unwrap(), Cell {
                formula: None,
                value: Value::Text(v.into()),
                fmt: CellFormat { borders: Borders::ALL, bold: true, ..Default::default() },
            });
        }
        s.set(Pos::parse("B2").unwrap(), Cell {
            formula: None,
            value: Value::Number(1200.0),
            fmt: CellFormat {
                borders: Borders::ALL,
                number_format: Some("#,##0".into()),
                ..Default::default()
            },
        });
        s
    }

    /// LibreOffice widens the printed area for text that runs over empty
    /// cells (`ScTable::ExtendPrintArea`): a long text in A1 needs column B,
    /// right-aligned text runs to the left and needs nothing, and a cell
    /// with something in it stops the run
    #[test]
    fn text_running_over_empty_cells_widens_the_printed_area() {
        let at = |a1: &str, v: &str, align: HAlign| {
            (Pos::parse(a1).unwrap(), Cell {
                formula: None,
                value: Value::Text(v.into()),
                fmt: CellFormat { align, ..Default::default() },
            })
        };
        let long = "あ".repeat(12);
        let widen = |cells: Vec<(Pos, Cell)>| {
            let mut g = Grid { name: "S".into(), ..Default::default() };
            for (p, c) in cells {
                g.set(p, c);
            }
            for c in 0..4 {
                g.col_mm.insert(c, 20.0);
            }
            let setup = PrintSetup { default_pt: 11.0, as_libreoffice: true, ..Default::default() };
            overflow_cols(&g, &setup, &[String::new()], &Advances::default(), 1, g.print_extent().1)
        };
        // 12 wide letters at 11pt are 46.6mm: A, B and C hold them
        assert_eq!(widen(vec![at("A1", &long, HAlign::General)]), 3);
        // Centred, half of the missing width goes to the right
        assert_eq!(widen(vec![at("A1", &long, HAlign::Center)]), 2);
        assert_eq!(widen(vec![at("A1", &long, HAlign::Right)]), 1);
        // Something in B stops the run
        assert_eq!(widen(vec![at("A1", &long, HAlign::General), at("B1", "x", HAlign::General)]), 2);
    }

    #[test]
    fn form_becomes_pdf() {
        let (fam, _) = typeset::font::for_document(None).unwrap();
        let data = typeset::font::load(fam).unwrap();
        let mut buf = Vec::new();
        sheet_to_pdf(&grid(), &data, Paper::default(), &PrintSetup::default(), &mut buf).unwrap();
        assert_eq!(&buf[..5], b"%PDF-");
        assert!(buf.len() > 1000);
    }

    #[test]
    fn many_rows_span_pages() {
        let (fam, _) = typeset::font::for_document(None).unwrap();
        let data = typeset::font::load(fam).unwrap();
        let mut s = Grid { name: "長い".into(), ..Default::default() };
        for r in 0..80 {
            s.set(Pos::new(r, 0), Cell {
                formula: None, value: Value::Number(r as f64), fmt: Default::default() });
        }
        let mut buf = Vec::new();
        sheet_to_pdf(&s, &data, Paper::default(), &PrintSetup::default(), &mut buf).unwrap();
        let hay = String::from_utf8_lossy(&buf).to_string();
        let i = hay.find("/Count ").unwrap() + 7;
        let n: usize = hay[i..].chars().take_while(|c| c.is_ascii_digit())
            .collect::<String>().parse().unwrap();
        assert!(n >= 2, "80行が {n} ページ(下へはみ出している)");
    }

    #[test]
    fn fill_and_font_color_reach_paper() {
        let (fam, _) = typeset::font::for_document(None).unwrap();
        let data = typeset::font::load(fam).unwrap();
        let mut s = grid();
        // 塗りが無ければ長方形(re)は1つも描かれない
        let mut plain = Vec::new();
        sheet_to_pdf(&s, &data, Paper::default(), &PrintSetup::default(), &mut plain).unwrap();
        assert!(!crate::pdfw::unpack(&plain).contains(" re\n"), "塗りが無いのに長方形がある");
        s.set(Pos::parse("A2").unwrap(), Cell {
            formula: None,
            value: Value::Text("塗り".into()),
            fmt: CellFormat {
                fill: Some("FFF2CC".into()),
                color: Some("C00000".into()),
                ..Default::default()
            },
        });
        let mut buf = Vec::new();
        sheet_to_pdf(&s, &data, Paper::default(), &PrintSetup::default(), &mut buf).unwrap();
        let hay = crate::pdfw::unpack(&buf);
        assert!(hay.contains(" re\n"), "塗りの長方形が無い");
        assert!(hay.contains(" rg\n"), "色の指定が無い");
    }

    /// The look of a whole column reaches paper in the rows that have no cell of their own
    #[test]
    fn the_look_of_a_column_reaches_paper_in_the_empty_rows() {
        let (fam, _) = typeset::font::for_document(None).unwrap();
        let data = typeset::font::load(fam).unwrap();
        let mut s = Grid { name: "line".into(), ..Default::default() };
        // Only the text of B4 puts the rows on paper; column A has a fill and no cell
        s.set(Pos::new(3, 1), Cell { formula: None, value: Value::Text("x".into()), fmt: Default::default() });
        let mut plain = Vec::new();
        sheet_to_pdf(&s, &data, Paper::default(), &PrintSetup::default(), &mut plain).unwrap();
        assert!(!crate::pdfw::unpack(&plain).contains(" re\n"));
        s.col_fmt.insert(0, CellFormat { fill: Some("FFF2CC".into()), ..Default::default() });
        let mut buf = Vec::new();
        sheet_to_pdf(&s, &data, Paper::default(), &PrintSetup::default(), &mut buf).unwrap();
        let hay = crate::pdfw::unpack(&buf);
        // One rectangle for each of the four rows of the column
        assert_eq!(hay.matches(" re\n").count(), 4, "{hay}");
    }

    #[test]
    fn conditional_format_reaches_paper() {
        let (fam, _) = typeset::font::for_document(None).unwrap();
        let data = typeset::font::load(fam).unwrap();
        let mut s = grid(); // B2 = 1200(塗りの指定なし)
        s.cond.push(book::CondRule {
            range: (Pos::parse("B2").unwrap(), Pos::parse("B2").unwrap()),
            kind: book::CondKind::Cmp(book::CondOp::Gt, 1000.0),
            look: book::CondLook {
                fill: Some("E2EFDA".into()),
                ..Default::default()
            },
        });
        let mut buf = Vec::new();
        sheet_to_pdf(&s, &data, Paper::default(), &PrintSetup::default(), &mut buf).unwrap();
        assert!(
            crate::pdfw::unpack(&buf).contains(" re\n"),
            "条件に合う値の塗りが紙に出ない"
        );
    }

    /// A sheet that does not show zeros prints none either
    #[test]
    fn a_hidden_zero_is_not_printed() {
        let (fam, _) = typeset::font::for_document(None).unwrap();
        let data = typeset::font::load(fam).unwrap();
        let mut s = Grid { name: "zeros".into(), ..Default::default() };
        for (r, v) in [0.0, 7.0].into_iter().enumerate() {
            s.set(Pos::new(r as u32, 0), Cell { formula: None, value: Value::Number(v), fmt: Default::default() });
        }
        let texts = |s: &Grid| -> String {
            let (leaves, _) = sheet_leaves_font(s, &data, Paper::default(), &PrintSetup::default());
            leaves[0].pieces.iter().map(|p| p.text.as_str()).filter(|t| matches!(*t, "0" | "7")).collect()
        };
        assert_eq!(texts(&s), "07");
        s.view_extra.push(("showZeros".into(), "0".into()));
        assert_eq!(texts(&s), "7");
    }

    /// The colour a number format names is stronger than that of the cell (ECMA-376 18.8.31)
    #[test]
    fn a_number_is_printed_in_the_colour_of_its_format() {
        let (fam, _) = typeset::font::for_document(None).unwrap();
        let data = typeset::font::load(fam).unwrap();
        let mut s = Grid { name: "colours".into(), ..Default::default() };
        let fmt = CellFormat { number_format: Some("0;[赤]0".into()), color: Some("0000FF".into()), ..Default::default() };
        for (r, v) in [7.0, -7.0].into_iter().enumerate() {
            s.set(Pos::new(r as u32, 0), Cell { formula: None, value: Value::Number(v), fmt: fmt.clone() });
        }
        let (leaves, _) = sheet_leaves_font(&s, &data, Paper::default(), &PrintSetup::default());
        let colours: Vec<_> = leaves[0].pieces.iter().filter(|p| p.text == "7").map(|p| p.color.as_deref()).collect();
        assert_eq!(colours, [Some("0000FF"), Some("FF0000")]);
    }

    /// `differentFirst` and `differentOddEven` (ECMA-376 18.3.1.46): the first page and the even
    /// pages have the texts of their own, or none
    #[test]
    fn the_first_page_and_the_even_pages_have_their_own_footers() {
        let (fam, _) = typeset::font::for_document(None).unwrap();
        let data = typeset::font::load(fam).unwrap();
        let mut s = Grid { name: "pages".into(), ..Default::default() };
        for r in 0..200 {
            s.set(Pos::new(r, 0), Cell { formula: None, value: Value::Number(1.0), fmt: Default::default() });
        }
        s.footer = Some("&Codd&P".into());
        s.footer_even = Some("&Ceven&P".into());
        s.footer_first = None;
        let footers = |s: &Grid| -> Vec<String> {
            let (leaves, _) = sheet_leaves_font(s, &data, Paper::default(), &PrintSetup::default());
            let of = |t: &str| t.starts_with("odd") || t.starts_with("even");
            leaves.iter().take(3).map(|l| l.pieces.iter().find(|p| of(&p.text)).map_or(String::new(), |p| p.text.clone())).collect()
        };
        assert_eq!(footers(&s), ["odd1", "odd2", "odd3"]);
        s.hf_diff_first = true;
        assert_eq!(footers(&s), ["", "odd2", "odd3"]);
        s.hf_diff_odd_even = true;
        assert_eq!(footers(&s), ["", "even2", "odd3"]);
    }

    /// The footer is printed at the scale of the sheet, unless the sheet says that it keeps its size
    #[test]
    fn a_footer_is_scaled_with_its_sheet() {
        let size = |fixed: bool| {
            let mut s = Grid { name: "s".into(), print_scale: Some(50), hf_fixed: fixed, footer: Some("foot".into()), ..Default::default() };
            s.set(book::Pos::new(0, 0), book::Cell::input("a"));
            let leaves = sheet_leaves(&s, Paper::default(), &PrintSetup::default()).unwrap();
            let foot = leaves[0].pieces.iter().find(|p| p.text.contains("foot")).unwrap().size_pt;
            foot
        };
        assert!((size(false) * 2.0 - size(true)).abs() < 0.01, "{} {}", size(false), size(true));
    }

    /// A conditional format gives the text its strike-through and italic too, and an icon that
    /// hides the value stands where the text of the cell would
    #[test]
    fn a_rule_strikes_the_text_and_a_lone_icon_is_centred() {
        let (fam, _) = typeset::font::for_document(None).unwrap();
        let data = typeset::font::load(fam).unwrap();
        let mut s = Grid { name: "looks".into(), ..Default::default() };
        let centred = CellFormat { align: HAlign::Center, ..Default::default() };
        s.set(Pos::new(0, 0), Cell { formula: None, value: Value::Number(7.0), fmt: centred });
        let at = (Pos::new(0, 0), Pos::new(0, 0));
        let look = book::CondLook { strike: Some(true), italic: Some(true), ..Default::default() };
        s.cond.push(book::CondRule { range: at, kind: book::CondKind::Cmp(book::CondOp::Gt, 1.0), look });
        let leaves = |s: &Grid| sheet_leaves_font(s, &data, Paper::default(), &PrintSetup::default()).0;
        let l = leaves(&s);
        let p = l[0].pieces.iter().find(|p| p.text == "7").unwrap();
        assert!(p.strike && p.italic);
        let left = |hide_value: bool| {
            let mut s = s.clone();
            let look = book::CondLook { opts: book::CondOpts { hide_value, ..Default::default() }, ..Default::default() };
            s.cond.push(book::CondRule { range: at, kind: book::CondKind::Icons("3Arrows".into()), look });
            leaves(&s)[0].polys.iter().flat_map(|g| g.points.iter().map(|p| p.0)).fold(f32::MAX, f32::min)
        };
        assert!(left(true) > left(false) + 3.0, "{} {}", left(true), left(false));
    }

    /// One step of indentation is three spaces of the standard font, at any scale and in any size of
    /// the cell, and it is at the right of right-aligned text
    #[test]
    fn the_indentation_keeps_its_width_at_every_scale() {
        let (fam, _) = typeset::font::for_document(None).unwrap();
        let data = typeset::font::load(fam).unwrap();
        let ends = |indent: u8, scale: u32| {
            let mut s = Grid { name: "indent".into(), print_scale: Some(scale), ..Default::default() };
            for (r, align) in [HAlign::Left, HAlign::Right].into_iter().enumerate() {
                let fmt = CellFormat { align, indent, size_c: Some(2000), ..Default::default() };
                s.set(Pos::new(r as u32, 0), Cell { formula: None, value: Value::Text("i".into()), fmt });
            }
            let setup = PrintSetup { default_font: "Meiryo UI".into(), default_pt: 11.0, ..Default::default() };
            let l = &sheet_leaves_font(&s, &data, Paper::default(), &setup).0[0];
            (l.pieces[0].x_mm, l.pieces[1].x_mm)
        };
        let step = 3.0 * 0.34 * 11.0 * 25.4 / 72.0;
        for scale in [100, 50] {
            let (plain, two) = (ends(0, scale), ends(2, scale));
            assert!((two.0 - plain.0 - 2.0 * step).abs() < 0.01, "{scale}: {plain:?} {two:?}");
            assert!((plain.1 - two.1 - 2.0 * step).abs() < 0.01, "{scale}: {plain:?} {two:?}");
        }
    }

    /// An accounting format sets the currency sign at the left edge of the cell and the digits at its
    /// right, one blank from the edge
    #[test]
    fn an_accounting_format_fills_the_cell() {
        let (fam, _) = typeset::font::for_document(None).unwrap();
        let data = typeset::font::load(fam).unwrap();
        let mut s = Grid { name: "yen".into(), ..Default::default() };
        for (c, code) in [(0, "\"¥\"* 0_ "), (1, "0")] {
            let fmt = CellFormat { number_format: Some(code.into()), size_c: Some(1000), ..Default::default() };
            s.set(Pos::new(0, c), Cell { formula: None, value: Value::Number(7.0), fmt });
        }
        let l = &sheet_leaves_font(&s, &data, Paper::default(), &PrintSetup::default()).0[0];
        let x = |t: &str| l.pieces.iter().filter(|p| p.text == t).map(|p| p.x_mm).collect::<Vec<_>>();
        let (yen, seven) = (x("¥"), x("7"));
        let col = s.col_width_mm(0, &book::ColBasis::default());
        assert!((yen[0] - 20.0).abs() < 1.5, "{yen:?}");
        assert!(seven[1] - seven[0] - col > 0.3, "{seven:?} {col}");
    }

    /// The rows under a shape are counted by their heights: a tall row holds it alone
    #[test]
    fn a_shape_in_a_tall_row_does_not_lengthen_the_print() {
        let mut g = Grid { name: "tall".into(), ..Default::default() };
        g.row_height.insert(0, 200.0);
        g.shapes_new.push(book::SheetShape { kind: "rect".into(), width_px: 40.0, height_px: 200.0, ..Default::default() });
        assert_eq!(super::sheet::with_objects(&g, &PrintSetup::default(), (0, 0)).0, 1);
    }

    /// A rule fills a place that has no cell of its own, and gives a number its format
    #[test]
    fn a_rule_reaches_empty_places_and_changes_the_format() {
        let (fam, _) = typeset::font::for_document(None).unwrap();
        let data = typeset::font::load(fam).unwrap();
        let mut s = Grid { name: "empty".into(), ..Default::default() };
        for c in [0, 2] {
            s.set(Pos::new(0, c), Cell { formula: None, value: Value::Number(7.0), fmt: Default::default() });
        }
        let look = book::CondLook { fill: Some("FF0000".into()), number_format: Some("0.0".into()), ..Default::default() };
        s.cond.push(book::CondRule { range: (Pos::new(0, 0), Pos::new(0, 2)), kind: book::CondKind::Formula("TRUE".into()), look });
        let l = &sheet_leaves_font(&s, &data, Paper::default(), &PrintSetup::default()).0[0];
        assert_eq!(l.fills.iter().filter(|f| f.rgb == (1.0, 0.0, 0.0)).count(), 3);
        assert_eq!(l.pieces.iter().filter(|p| p.text == "7.0").count(), 2);
    }

    /// An icon set prints its icons: one polygon group per cell, in the colour of its level,
    /// inside the cell; with showValue="0" the number is not printed but the icon is.
    #[test]
    fn an_icon_set_prints_its_icons() {
        let (fam, _) = typeset::font::for_document(None).unwrap();
        let data = typeset::font::load(fam).unwrap();
        let mut s = Grid { name: "icons".into(), ..Default::default() };
        for r in 0..3u32 {
            s.set(Pos::new(r, 0), Cell { formula: None, value: Value::Number((r * 50) as f64), fmt: Default::default() });
        }
        let rule = |hide: bool| book::CondRule {
            range: (Pos::new(0, 0), Pos::new(2, 0)),
            kind: book::CondKind::Icons("3Arrows".into()),
            look: book::CondLook { opts: book::CondOpts { hide_value: hide, ..Default::default() }, ..Default::default() },
        };
        let polys = |s: &Grid| {
            let (leaves, _) = sheet_leaves_font(s, &data, Paper::default(), &PrintSetup::default());
            let l = &leaves[0];
            (l.polys.len(), l.polys.iter().map(|g| format!("{:?}", g.rgb)).collect::<std::collections::HashSet<_>>().len(),
             l.pieces.iter().filter(|p| p.text.trim().chars().all(|c| c.is_ascii_digit()) && !p.text.trim().is_empty()).count())
        };
        let (none, _, _) = polys(&s);
        s.cond.push(rule(false));
        if let Ok(dir) = std::env::var("ICON_PDF_DIR") {
            // Optional: keep a PDF of every set to look at it
            let mut t = s.clone();
            t.cond.clear();
            for (k, name) in ["3Arrows", "5Arrows", "3TrafficLights1", "3Symbols", "3Stars", "5Quarters", "5Boxes", "4Rating"].iter().enumerate() {
                for r in 0..5u32 {
                    t.set(Pos::new(r, k as u32), Cell { formula: None, value: Value::Number((r * 25) as f64), fmt: Default::default() });
                }
                t.cond.push(book::CondRule {
                    range: (Pos::new(0, k as u32), Pos::new(4, k as u32)),
                    kind: book::CondKind::Icons((*name).into()),
                    look: Default::default(),
                });
            }
            for (k, kind) in [book::CondKind::Bar("638EC6".into()), book::CondKind::Scale("F8696B".into(), Some("FFEB84".into()), "63BE7B".into())].into_iter().enumerate() {
                let c = 9 + k as u32;
                for r in 0..5u32 {
                    t.set(Pos::new(r, c), Cell { formula: None, value: Value::Number((r * 25) as f64), fmt: Default::default() });
                }
                t.cond.push(book::CondRule { range: (Pos::new(0, c), Pos::new(4, c)), kind, look: Default::default() });
            }
            let mut buf = Vec::new();
            sheet_to_pdf(&t, &data, Paper::default(), &PrintSetup::default(), &mut buf).unwrap();
            std::fs::write(format!("{dir}/icons.pdf"), &buf).unwrap();
        }
        let (with, colours, numbers) = polys(&s);
        // Each arrow is one polygon; three levels, three colours
        assert_eq!(with - none, 3, "three icons expected");
        assert_eq!(colours, 3);
        assert_eq!(numbers, 3, "the numbers stay");
        s.cond[0] = rule(true);
        let (hidden, _, numbers) = polys(&s);
        assert_eq!(hidden, with);
        assert_eq!(numbers, 0, "showValue=0 prints no number");
    }

    #[test]
    fn wide_table_pages_sideways() {
        let (fam, _) = typeset::font::for_document(None).unwrap();
        let data = typeset::font::load(fam).unwrap();
        let mut s = Grid { name: "広い".into(), ..Default::default() };
        // 40mm × 10列 = 400mm は A4 縦(使える幅 170mm)に入り切らない
        for c in 0..10 {
            s.set(Pos::new(0, c), Cell {
                formula: None, value: Value::Number(c as f64), fmt: Default::default() });
            s.set_col_xlsx(c, 20.0, &book::ColBasis::default()); // 20字 ≒ 40mm
        }
        let mut buf = Vec::new();
        let clipped = sheet_to_pdf(&s, &data, Paper::default(), &PrintSetup::default(), &mut buf).unwrap();
        // 割れる幅なので切れる列は無く、横へ束が送られる(1行しか無いので
        // 縦の送りは起きない = 頁数がそのまま束の数)
        assert_eq!(clipped, 0, "割れるのに切れたことになっている");
        let hay = String::from_utf8_lossy(&buf).to_string();
        let i = hay.find("/Count ").unwrap() + 7;
        let pages: usize =
            hay[i..].chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().unwrap();
        assert!(pages >= 3, "横のページ送りが起きていない(頁数 {pages})");
    }

    #[test]
    fn screen_breaks_match_sheet_count() {
        // **画面の破線と紙の割りつけを別々に書かない**ための縛り。
        // 切れ目の数から出した枚数が、実際に刷った枚数と一致すること
        let (fam, _) = typeset::font::for_document(None).unwrap();
        let data = typeset::font::load(fam).unwrap();
        let mut s = Grid { name: "枚数".into(), ..Default::default() };
        for r in 0..120u32 {
            for c in 0..8u32 {
                s.set(Pos::new(r, c), Cell {
                    formula: None, value: Value::Number((r * 10 + c) as f64),
                    fmt: Default::default() });
            }
            s.set_col_xlsx(r.min(7), 18.0, &book::ColBasis::default());
        }
        s.row_breaks = vec![50];
        s.col_breaks = vec![4];
        let setup = PrintSetup::default();
        let (rows, cols) = page_starts(&s, Paper::default(), &setup);
        let want = (rows.len() + 1) * (cols.len() + 1);
        let mut buf = Vec::new();
        sheet_to_pdf(&s, &data, Paper::default(), &setup, &mut buf).unwrap();
        let hay = String::from_utf8_lossy(&buf).to_string();
        let i = hay.find("/Count ").unwrap() + 7;
        let got: usize = hay[i..].chars().take_while(|c| c.is_ascii_digit())
            .collect::<String>().parse().unwrap();
        assert_eq!(got, want, "画面の切れ目({}行×{}列)から出した {want} 枚と、実際の {got} 枚が違う",
            rows.len(), cols.len());
    }

    /// **上下の中央に置く指定(`verticalCentered`)が紙に効く。**
    ///
    /// 読むだけで使っていなかったので、行の少ない申請書が紙の上に寄って
    /// いました(2026-09-09、集めた xlsx の 11 シートがこの指定つき)。
    /// 字の置き場(Tm の6番目 = y)が、中身の高さの余りの半分だけ下がります。
    #[test]
    fn a_short_sheet_sits_in_the_middle_of_the_paper() {
        let (fam, _) = typeset::font::for_document(None).unwrap();
        let data = typeset::font::load(fam).unwrap();
        let mut s = Grid { name: "中央".into(), ..Default::default() };
        for r in 0..3u32 {
            s.set(Pos::new(r, 0), Cell {
                formula: None, value: Value::Number(r as f64), fmt: Default::default() });
        }
        let top_gap = |v: bool| -> f32 {
            let mut g = s.clone();
            g.v_centered = v;
            let mut buf = Vec::new();
            sheet_to_pdf(&g, &data, Paper::default(), &PrintSetup::default(), &mut buf).unwrap();
            crate::pdfw::unpack(&buf)
                .lines()
                .filter(|l| l.ends_with(" Tm"))
                .filter_map(|l| l.split_whitespace().nth(5).and_then(|v| v.parse::<f32>().ok()))
                .fold(f32::MIN, f32::max)
        };
        let (ue0, ue1) = (top_gap(false), top_gap(true));
        // A4(297mm)の余白 20mm、3行で 15pt ずつなら余りは 200mm 以上。
        // その半分(100mm 以上 = 280pt 以上)下がるはずです
        assert!(ue0 - ue1 > 280.0, "上下の中央に置いていない: 上 {ue0:.0}pt → {ue1:.0}pt");
    }

    #[test]
    fn each_print_area_on_its_own_paper() {
        let (fam, _) = typeset::font::for_document(None).unwrap();
        let data = typeset::font::load(fam).unwrap();
        let mut s = Grid { name: "2域".into(), ..Default::default() };
        for r in 0..10 {
            s.set(Pos::new(r, 0), Cell {
                formula: None, value: Value::Number(r as f64), fmt: Default::default() });
        }
        let pages = |setup: &PrintSetup| {
            let mut buf = Vec::new();
            sheet_to_pdf(&s, &data, Paper::default(), setup, &mut buf).unwrap();
            let hay = String::from_utf8_lossy(&buf).to_string();
            let i = hay.find("/Count ").unwrap() + 7;
            hay[i..].chars().take_while(|c| c.is_ascii_digit())
                .collect::<String>().parse::<usize>().unwrap()
        };
        let one = pages(&PrintSetup {
            areas: vec![(Pos::new(0, 0), Pos::new(2, 0))],
            margins_mm: None,
            date1904: false, col_basis: book::ColBasis::default(), default_pt: 11.0,
            theme: Vec::new(), cell_styles: Vec::new(), sparklines: Vec::new(), cond: None,
            default_font: String::new(),
            as_libreoffice: false,
        });
        // 同じ大きさの域を2つ = 紙も2枚(**繋げて1枚に詰めない**)
        let two = pages(&PrintSetup {
            areas: vec![
                (Pos::new(0, 0), Pos::new(2, 0)),
                (Pos::new(5, 0), Pos::new(7, 0)),
            ],
            margins_mm: None,
            date1904: false, col_basis: book::ColBasis::default(), default_pt: 11.0,
            theme: Vec::new(), cell_styles: Vec::new(), sparklines: Vec::new(), cond: None,
            default_font: String::new(),
            as_libreoffice: false,
        });
        assert_eq!(one, 1, "1域なのに {one} 枚になった");
        assert_eq!(two, 2, "2域が {two} 枚 — 域ごとに紙を変えていない");
    }

    #[test]
    fn fit_to_paper_leaves_no_cut_columns() {
        let (fam, _) = typeset::font::for_document(None).unwrap();
        let data = typeset::font::load(fam).unwrap();
        let mut s = Grid { name: "広い".into(), ..Default::default() };
        // 1列 200mm × 3列 — A4 縦(使える幅 170mm)には割っても入らない
        for c in 0..3 {
            s.set(Pos::new(0, c), Cell {
                formula: None, value: Value::Number(c as f64), fmt: Default::default() });
            s.set_col_xlsx(c, 100.0, &book::ColBasis::default());
        }
        let mut buf = Vec::new();
        let before =
            sheet_to_pdf(&s, &data, Paper::default(), &PrintSetup::default(), &mut buf).unwrap();
        assert!(before > 0, "そもそも切れていない — 試験の前提が崩れている");
        // 「すべての列を1ページに」= 収まるまで縮める
        s.fit_to_w = Some(1);
        let mut buf2 = Vec::new();
        let after =
            sheet_to_pdf(&s, &data, Paper::default(), &PrintSetup::default(), &mut buf2).unwrap();
        assert_eq!(after, 0, "1ページに収めても {after} 列が切れた");
    }

    #[test]
    fn fit_to_paper_shrinks_only() {
        let (fam, _) = typeset::font::for_document(None).unwrap();
        let data = typeset::font::load(fam).unwrap();
        let mk = |fit: bool| {
            let mut s = Grid { name: "小さい".into(), ..Default::default() };
            s.set(Pos::new(0, 0), Cell {
                formula: None, value: Value::Text("あ".into()), fmt: Default::default() });
            if fit {
                s.fit_to_w = Some(1);
                s.fit_to_h = Some(1);
            }
            let mut buf = Vec::new();
            sheet_to_pdf(&s, &data, Paper::default(), &PrintSetup::default(), &mut buf).unwrap();
            buf.len()
        };
        // 紙いっぱいに膨らませない = 出来上がりが変わらない
        assert_eq!(mk(true), mk(false), "小さな表が紙いっぱいに膨らんだ");
    }

    #[test]
    fn vertical_page_break_splits_the_band() {
        let (fam, _) = typeset::font::for_document(None).unwrap();
        let data = typeset::font::load(fam).unwrap();
        let mut s = Grid { name: "区切り".into(), ..Default::default() };
        // 3列。ぜんぶ紙に入る幅なので、放っておけば1枚
        for c in 0..3 {
            s.set(Pos::new(0, c), Cell {
                formula: None, value: Value::Number(c as f64), fmt: Default::default() });
            s.set_col_xlsx(c, 10.0, &book::ColBasis::default());
        }
        let pages = |s: &Grid| {
            let mut buf = Vec::new();
            sheet_to_pdf(s, &data, Paper::default(), &PrintSetup::default(), &mut buf).unwrap();
            let hay = String::from_utf8_lossy(&buf).to_string();
            let i = hay.find("/Count ").unwrap() + 7;
            hay[i..].chars().take_while(|c| c.is_ascii_digit())
                .collect::<String>().parse::<usize>().unwrap()
        };
        let one = pages(&s);
        s.col_breaks = vec![1]; // B 列から新しい紙
        let two = pages(&s);
        assert!(two > one, "縦の改ページが効いていない({one} → {two} 頁)");
    }

    #[test]
    fn column_wider_than_paper_is_reported_cut() {
        let (fam, _) = typeset::font::for_document(None).unwrap();
        let data = typeset::font::load(fam).unwrap();
        let mut s = Grid { name: "極太".into(), ..Default::default() };
        // 1列で 200mm — A4 縦の使える幅(170mm)より広く、割りようが無い
        s.set(Pos::new(0, 0), Cell {
            formula: None, value: Value::Number(1.0), fmt: Default::default() });
        s.set_col_xlsx(0, 100.0, &book::ColBasis::default());
        let mut buf = Vec::new();
        let clipped = sheet_to_pdf(&s, &data, Paper::default(), &PrintSetup::default(), &mut buf).unwrap();
        assert_eq!(clipped, 1, "割れない列を黙って切っている");
        let mut buf = Vec::new();
        assert_eq!(sheet_to_pdf(&grid(), &data, Paper::default(), &PrintSetup::default(), &mut buf).unwrap(), 0,
                   "入り切っているのに切れたと言った");
    }

    #[test]
    fn an_empty_sheet_does_not_panic() {
        let (fam, _) = typeset::font::for_document(None).unwrap();
        let data = typeset::font::load(fam).unwrap();
        let mut buf = Vec::new();
        sheet_to_pdf(&Grid { name: "空".into(), ..Default::default() },
                     &data, Paper::default(), &PrintSetup::default(), &mut buf).unwrap();
        assert_eq!(&buf[..5], b"%PDF-");
    }
}

#[cfg(test)]
mod print_setup_tests {
    use book::{Cell, Pos, Value};

    use super::*;

    fn long_sheet() -> Grid {
        let mut s = Grid { name: "長い".into(), ..Default::default() };
        for r in 0..80 {
            s.set(Pos::new(r, 0), Cell {
                formula: None, value: Value::Number(r as f64), fmt: Default::default() });
        }
        s
    }

    fn pages(buf: &[u8]) -> usize {
        let hay = String::from_utf8_lossy(buf).to_string();
        let i = hay.find("/Count ").unwrap() + 7;
        hay[i..].chars().take_while(|c| c.is_ascii_digit())
            .collect::<String>().parse().unwrap()
    }

    #[test]
    fn only_the_print_area_is_printed() {
        let (fam, _) = typeset::font::for_document(None).unwrap();
        let data = typeset::font::load(fam).unwrap();
        let s = long_sheet();
        // 全域は複数ページ、先頭5行の印刷範囲なら1ページ
        let mut all = Vec::new();
        sheet_to_pdf(&s, &data, Paper::default(), &PrintSetup::default(), &mut all).unwrap();
        assert!(pages(&all) >= 2);
        let setup = PrintSetup {
            areas: vec![(Pos::new(0, 0), Pos::new(4, 0))],
            margins_mm: None,
            date1904: false, col_basis: book::ColBasis::default(), default_pt: 11.0,
            theme: Vec::new(), cell_styles: Vec::new(), sparklines: Vec::new(), cond: None,
            default_font: String::new(),
            as_libreoffice: false,
        };
        let mut part = Vec::new();
        sheet_to_pdf(&s, &data, Paper::default(), &setup, &mut part).unwrap();
        assert_eq!(pages(&part), 1, "印刷範囲が効いていない");
    }

    #[test]
    fn wider_margins_need_more_paper() {
        let (fam, _) = typeset::font::for_document(None).unwrap();
        let data = typeset::font::load(fam).unwrap();
        let s = long_sheet();
        let mut narrow = Vec::new();
        sheet_to_pdf(&s, &data, Paper::default(),
            &PrintSetup { areas: Vec::new(), margins_mm: Some((10.0, 10.0, 10.0, 10.0)) , date1904: false, col_basis: book::ColBasis::default(), default_pt: 11.0, theme: Vec::new(), cell_styles: Vec::new(), sparklines: Vec::new(), cond: None, default_font: String::new(), as_libreoffice: false },
            &mut narrow).unwrap();
        let mut wide = Vec::new();
        sheet_to_pdf(&s, &data, Paper::default(),
            &PrintSetup { areas: Vec::new(), margins_mm: Some((10.0, 10.0, 100.0, 100.0)) , date1904: false, col_basis: book::ColBasis::default(), default_pt: 11.0, theme: Vec::new(), cell_styles: Vec::new(), sparklines: Vec::new(), cond: None, default_font: String::new(), as_libreoffice: false },
            &mut wide).unwrap();
        assert!(pages(&wide) > pages(&narrow), "余白が紙の枚数に効いていない");
    }
}

#[cfg(test)]
mod print_extras_tests {
    use book::{Cell, Pos, Value};

    use super::*;

    fn long_sheet() -> Grid {
        let mut s = Grid { name: "長い".into(), ..Default::default() };
        for r in 0..30 {
            s.set(Pos::new(r, 0), Cell {
                formula: None, value: Value::Number(r as f64), fmt: Default::default() });
        }
        s
    }

    fn pages(buf: &[u8]) -> usize {
        let hay = String::from_utf8_lossy(buf).to_string();
        let i = hay.find("/Count ").unwrap() + 7;
        hay[i..].chars().take_while(|c| c.is_ascii_digit())
            .collect::<String>().parse().unwrap()
    }

    #[test]
    fn page_break_splits_paper() {
        let (fam, _) = typeset::font::for_document(None).unwrap();
        let data = typeset::font::load(fam).unwrap();
        let mut s = long_sheet(); // 30行 = 既定では1ページに収まる
        let mut one = Vec::new();
        sheet_to_pdf(&s, &data, Paper::default(), &PrintSetup::default(), &mut one).unwrap();
        assert_eq!(pages(&one), 1);
        s.row_breaks = vec![10, 20];
        let mut broken = Vec::new();
        sheet_to_pdf(&s, &data, Paper::default(), &PrintSetup::default(), &mut broken).unwrap();
        assert_eq!(pages(&broken), 3, "改ページが効いていない");
    }

    /// Excel ignores the manual breaks of a direction that is fitted to N
    /// pages (MHLW 001823803, Excel 2026-12-15: one page)
    #[test]
    fn fit_to_pages_ignores_manual_breaks() {
        let (fam, _) = typeset::font::for_document(None).unwrap();
        let data = typeset::font::load(fam).unwrap();
        let mut s = long_sheet();
        s.row_breaks = vec![10, 20];
        s.fit_to_w = Some(1);
        s.fit_to_h = Some(1);
        let mut fitted = Vec::new();
        sheet_to_pdf(&s, &data, Paper::default(), &PrintSetup::default(), &mut fitted).unwrap();
        assert_eq!(pages(&fitted), 1, "a fitted sheet was cut at its manual break");
        // the height is left automatic: its row breaks still count
        s.fit_to_h = None;
        let mut auto = Vec::new();
        sheet_to_pdf(&s, &data, Paper::default(), &PrintSetup::default(), &mut auto).unwrap();
        assert_eq!(pages(&auto), 3);
    }

    /// A sheet with nothing on it has no page when another sheet has
    #[test]
    fn an_empty_sheet_has_no_page_in_a_book() {
        let (fam, _) = typeset::font::for_document(None).unwrap();
        let data = typeset::font::load(fam).unwrap();
        let full = long_sheet();
        let empty = Grid { name: "empty".into(), ..Default::default() };
        let p = Paper::default();
        let st = PrintSetup::default();
        let mut one = Vec::new();
        book_to_pdf(&[(&full, p, st.clone())], &data, &mut one).unwrap();
        let mut two = Vec::new();
        book_to_pdf(&[(&full, p, st.clone()), (&empty, p, st.clone())], &data, &mut two).unwrap();
        assert_eq!(pages(&two), pages(&one));
        let mut blank = Vec::new();
        book_to_pdf(&[(&empty, p, st)], &data, &mut blank).unwrap();
        assert_eq!(pages(&blank), 1, "a book of empty sheets keeps one page");
    }

    #[test]
    fn scaling_changes_rows_per_page() {
        let (fam, _) = typeset::font::for_document(None).unwrap();
        let data = typeset::font::load(fam).unwrap();
        let mut s = Grid { name: "s".into(), ..Default::default() };
        for r in 0..80 {
            s.set(Pos::new(r, 0), Cell {
                formula: None, value: Value::Number(r as f64), fmt: Default::default() });
        }
        let mut full = Vec::new();
        sheet_to_pdf(&s, &data, Paper::default(), &PrintSetup::default(), &mut full).unwrap();
        s.print_scale = Some(50);
        let mut half = Vec::new();
        sheet_to_pdf(&s, &data, Paper::default(), &PrintSetup::default(), &mut half).unwrap();
        assert!(pages(&half) < pages(&full), "縮小しても紙が減らない");
    }

    /// **何も描かれない紙は出しません。**
    ///
    /// 列で割った右側の紙に、下の方の行が1つも掛からないことがあります。
    /// 国税庁の消費税の表は、注記の行が左端の列にしか無いので、右側の紙が
    /// まっさらのまま1枚出ていました(2026-09-01)。
    #[test]
    fn a_page_with_nothing_on_it_is_not_printed() {
        let (fam, _) = typeset::font::for_document(None).unwrap();
        let data = typeset::font::load(fam).unwrap();
        let mut s = Grid { name: "s".into(), ..Default::default() };
        // 横に広く(紙2枚ぶん)、縦にも長く(紙2枚ぶん)。ただし
        // **下の方の行は左の列にしか字が無い**
        let put = |s: &mut Grid, r: u32, c: u32| {
            s.set(Pos::new(r, c), Cell {
                formula: None, value: Value::Number(1.0), fmt: Default::default() });
        };
        for r in 0..10 {
            for c in 0..40 {
                put(&mut s, r, c);
            }
        }
        // ここで紙を変えます。**この下は左端の列にしか字がありません**
        // (注記の行)。列で割った右側の紙には、何も掛かりません
        s.row_breaks = vec![10];
        for r in 10..15 {
            put(&mut s, r, 0);
        }
        let mut buf = Vec::new();
        sheet_to_pdf(&s, &data, Paper::default(), &PrintSetup::default(), &mut buf).unwrap();
        let n = pages(&buf);
        // 紙ごとの中身を見て、字も線も無い紙が無いことを確かめます
        let leaves = sheet_leaves(&s, Paper::default(), &PrintSetup::default()).unwrap();
        let kara = leaves
            .iter()
            .filter(|l| {
                l.pieces.is_empty()
                    && l.rules.is_empty()
                    && l.rules_top.is_empty()
                    && l.fills.is_empty()
                    && l.polys.is_empty()
                    && l.paths.is_empty()
                    && l.images.is_empty()
            })
            .count();
        assert_eq!(kara, 0, "まっさらな紙が {kara} 枚ある(全 {n} 枚)");
    }

    #[test]
    fn title_rows_appear_on_page_two() {
        let (fam, _) = typeset::font::for_document(None).unwrap();
        let data = typeset::font::load(fam).unwrap();
        let mut s = long_sheet();
        s.print_title_rows = Some((0, 0));
        s.row_breaks = vec![15];
        // 描画対象の行数で確かめる: タイトル繰り返しの分、テキスト描画が1つ増える
        let mut with_t = Vec::new();
        sheet_to_pdf(&s, &data, Paper::default(), &PrintSetup::default(), &mut with_t).unwrap();
        s.print_title_rows = None;
        let mut without = Vec::new();
        sheet_to_pdf(&s, &data, Paper::default(), &PrintSetup::default(), &mut without).unwrap();
        assert!(with_t.len() > without.len(), "タイトル行の繰り返しが出ていない");
    }

    /// **画像が紙に出る。**
    ///
    /// 模型には在るのに紙に出ていませんでした(2026-09-03)。xlsx の数式は
    /// テキストボックスの中の OMML で、読むときに組んで画像として置くので、
    /// ここを通らないと数式も出ません。
    #[test]
    fn a_picture_on_the_sheet_is_printed() {
        let mut s = book::Sheet::default();
        s.set(book::Pos::new(0, 0), book::Cell {
            value: book::Value::Text("表".into()), ..Default::default() });
        // 1x1 の PNG(中身は読めれば何でもよい)
        let png = {
            let mut v = Vec::new();
            let im = image::RgbImage::from_pixel(4, 4, image::Rgb([0, 0, 0]));
            image::DynamicImage::ImageRgb8(im)
                .write_to(&mut std::io::Cursor::new(&mut v), image::ImageFormat::Png)
                .unwrap();
            v
        };
        s.images.push(book::SheetImage {
            file: String::new(),
            look: Default::default(),
            at: book::Pos::new(2, 1),
            dx_px: 0.0,
            dy_px: 0.0,
            width_px: 96.0,
            height_px: 48.0,
            data: png,
            z: 0,
        });
        let leaves = sheet_leaves(&s, Paper::default(), &PrintSetup::default()).unwrap();
        let n: usize = leaves.iter().map(|l| l.images.len()).sum();
        assert_eq!(n, 1, "画像が紙に出ていない");
        let im = leaves.iter().flat_map(|l| l.images.iter()).next().unwrap();
        // 96px = 1インチ = 25.4mm、48px はその半分
        assert!((im.w_mm - 25.4).abs() < 0.5, "幅が合わない: {}", im.w_mm);
        assert!((im.h_mm - 12.7).abs() < 0.5, "高さが合わない: {}", im.h_mm);
        // 左上のセルではないので、左の余白より右に出る
        assert!(im.x_mm > Paper::default().margin_mm, "左端に寄っている");
        // A picture that stands on the screen alone is not printed, and takes no page
        s.images[0].look.no_print = true;
        s.images[0].at = book::Pos::new(200, 1);
        let leaves = sheet_leaves(&s, Paper::default(), &PrintSetup::default()).unwrap();
        assert_eq!((leaves.len(), leaves.iter().map(|l| l.images.len()).sum::<usize>()), (1, 0));
    }

    /// タイトル列を差し込む規則そのもの。**同じ列を1枚に二度出さない**のが肝で、
    /// PDF の字は埋め込み書体の符号なので外から読めない — 規則はここで縛る
    #[test]
    fn title_columns_repeat_for_each_band() {
        // A 列がタイトル。A を含む束(先頭)では繰り返さない = 二度出ない
        assert_eq!(band_cols(&[0], 0, 3), vec![0, 1, 2]);
        // 右の束では左端に A を差し込む
        assert_eq!(band_cols(&[0], 3, 3), vec![0, 3, 4, 5]);
        // A:B の2列でも同じ。束の中にいるものは差し込まない
        assert_eq!(band_cols(&[0, 1], 1, 2), vec![0, 1, 2]);
        assert_eq!(band_cols(&[0, 1], 4, 2), vec![0, 1, 4, 5]);
        // 束より右にあるタイトル列は、その紙ではまだ出さない(後の紙で出る)
        assert_eq!(band_cols(&[7], 0, 3), vec![0, 1, 2]);
        // 指定が無ければ束そのまま
        assert_eq!(band_cols(&[], 2, 2), vec![2, 3]);
        // 本数 0 は「繰り返す分だけ」(幅の割り付けに使う)
        assert_eq!(band_cols(&[0], 3, 0), vec![0]);
    }

    /// 繰り返す列は**幅の割り付けにも効く** — その分だけ本体が狭くなり、
    /// 同じ表でも紙が増える。差し込みが描画だけの飾りになっていないこと
    #[test]
    fn title_columns_narrow_the_body() {
        let (fam, _) = typeset::font::for_document(None).unwrap();
        let data = typeset::font::load(fam).unwrap();
        let mut s = Grid { name: "広い".into(), ..Default::default() };
        // 40mm × 12列。A4 縦の使える幅 170mm には4列ずつ = 3枚
        for c in 0..12u32 {
            s.set(Pos::new(0, c), Cell {
                formula: None, value: Value::Number(c as f64), fmt: Default::default() });
            s.set_col_xlsx(c, 20.0, &book::ColBasis::default()); // 20字 ≒ 40mm
        }
        let mut plain = Vec::new();
        sheet_to_pdf(&s, &data, Paper::default(), &PrintSetup::default(), &mut plain).unwrap();
        assert_eq!(pages(&plain), 3);
        // A 列を毎ページ繰り返すと、2枚目からは本体に 130mm = 3列ずつ。
        // A:D / A+E:G / A+H:J / A+K:L で4枚になる
        s.print_title_cols = Some((0, 0));
        let mut with_t = Vec::new();
        sheet_to_pdf(&s, &data, Paper::default(), &PrintSetup::default(), &mut with_t).unwrap();
        assert_eq!(pages(&with_t), 4, "タイトル列が幅の割り付けに効いていない");
    }

    /// 頁番号の規則そのもの(&P はブック通し・&N は総頁)。
    /// PDF の字は埋め込み書体の符号なので外から読めない — **規則は
    /// ここで縛る**(2026-08-13、Book.to_pdf の数え方)
    /// The codes of a header or footer section (ECMA-376 18.3.1.46): `&16`
    /// is a size, not the digits "16" after an `&`; `&A` is the sheet's name
    /// A wrapped line keeps its Latin word whole when it can break before it
    #[test]
    fn a_line_breaks_before_its_last_latin_word() {
        assert_eq!(book::cell_wrap::word_break_str("Holdings by Gen"), Some(12));
        assert_eq!(book::cell_wrap::word_break_str("Government"), None, "one word is cut at a letter");
        assert_eq!(book::cell_wrap::word_break_str("non-prof"), Some(4));
        assert_eq!(book::cell_wrap::word_break_str("日本語Eng"), Some(9));
        assert_eq!(book::cell_wrap::word_break_str("a  bc"), Some(3));
    }

    #[test]
    fn header_codes_set_size_style_and_sheet_name() {
        let r = hf_runs("&\"ＭＳ 明朝,Regular\"&16- &A -", 2, 9, "1");
        assert_eq!(r.len(), 1);
        assert_eq!((r[0].text.as_str(), r[0].pt), ("- 1 -", Some(16.0)));
        let r = hf_runs("&B社外秘&B 済 &I&U斜&P", 4, 9, "S");
        let look = |i: usize| (r[i].text.as_str(), r[i].bold, r[i].italic, r[i].underline);
        assert_eq!(look(0), ("社外秘", true, false, false));
        assert_eq!(look(1), (" 済 ", false, false, false));
        assert_eq!(look(2), ("斜4", false, true, true));
        // A colour and the date are left out
        assert_eq!(hf_subst("&KFF0000赤&D", 1, 1), "赤");
    }

    #[test]
    fn page_number_text_is_book_wide() {
        // 1冊 5 頁のうち、2枚目のシートの最初の頁が 3 頁目のとき
        assert_eq!(hf_subst("&C&P / &N", 3, 5), "3 / 5");
        // 1枚だけの PDF は今までどおり(offset 0・総頁はそのシートの頁数)
        assert_eq!(hf_subst("&P / &N", 1, 1), "1 / 1");
        // 知らない &コードは落とす(黙って化けさせない)。&"書体" ごと落ちる
        assert_eq!(hf_subst("&\"MS明朝\"&B社外秘&P", 2, 4), "社外秘2");
        assert_eq!(hf_subst("値引き&&割引", 1, 1), "値引き&割引", "&& は素の &");
    }

    /// **ブックを1つの PDF に。** 頁はブック通しで数える(2026-08-13)
    #[test]
    fn book_pdf_bundles_every_sheet() {
        let (fam, _) = typeset::font::for_document(None).unwrap();
        let data = typeset::font::load(fam).unwrap();
        let a = long_sheet();
        let mut b = Grid { name: "短い".into(), ..Default::default() };
        b.set(Pos::new(0, 0), Cell {
            formula: None, value: Value::Number(1.0), fmt: Default::default() });

        let mut one = Vec::new();
        sheet_to_pdf(&a, &data, Paper::default(), &PrintSetup::default(), &mut one).unwrap();
        let mut two = Vec::new();
        sheet_to_pdf(&b, &data, Paper::default(), &PrintSetup::default(), &mut two).unwrap();

        let mut book = Vec::new();
        book_to_pdf(
            &[(&a, Paper::default(), PrintSetup::default()),
              (&b, Paper::default(), PrintSetup::default())],
            &data,
            &mut book,
        )
        .unwrap();
        assert_eq!(
            pages(&book),
            pages(&one) + pages(&two),
            "束ねた頁数が、シートごとの合計と合わない"
        );
    }

    #[test]
    fn book_page_numbers_are_continuous() {
        let (fam, _) = typeset::font::for_document(None).unwrap();
        let data = typeset::font::load(fam).unwrap();
        // 2枚目のフッターに「&P / &N」— ブック通しなら 2枚目は 1 ではない
        let a = long_sheet();
        let mut b = Grid { name: "後".into(), ..Default::default() };
        b.set(Pos::new(0, 0), Cell {
            formula: None, value: Value::Number(1.0), fmt: Default::default() });
        b.footer = Some("&C&P / &N".into());
        let mut book = Vec::new();
        book_to_pdf(
            &[(&a, Paper::default(), PrintSetup::default()),
              (&b, Paper::default(), PrintSetup::default())],
            &data,
            &mut book,
        )
        .unwrap();
        let total = pages(&book);
        // 束ねた PDF の頁数と、最後の頁の番号が一致する(=通しで振っている)
        let mut alone = Vec::new();
        sheet_to_pdf(&b, &data, Paper::default(), &PrintSetup::default(), &mut alone).unwrap();
        assert!(total > pages(&alone), "束ねた頁数が1枚ぶんしかない");
        // 1枚だけなら「1 / 1」、束ねたら「total / total」になる
        assert!(String::from_utf8_lossy(&book).len() > String::from_utf8_lossy(&alone).len());
    }

}

#[cfg(test)]
mod draw_shape_tests {
    use super::*;

    fn box_page(kind: &str) -> book::SheetShape {
        book::SheetShape {
            at: book::Pos::new(0, 0),
            width_px: 120.0,
            height_px: 80.0,
            kind: kind.into(),
            fill: Some("DDE7F0".into()),
            line: Some("2E5A87".into()),
            line_w: 1.5,
            alpha: 1.0,
            ..Default::default()
        }
    }

    /// The dashes of a curve go on through its pieces, and the inner outline of a preset is a hole
    #[test]
    fn a_ring_has_a_hole_and_dashes_that_go_on() {
        let mut sp = box_page("donut");
        sp.dash = Some("dash".into());
        let leaf = shapes_leaf(&[(sp, 20.0, 200.0)], Paper::default());
        assert!(leaf.polys.is_empty() && leaf.rules.is_empty());
        let fill = leaf.paths.iter().find(|p| p.fill.is_some()).expect("a fill");
        assert_eq!(fill.steps.iter().filter(|s| matches!(s, pdfw::PathStep::MoveTo(..))).count(), 2);
        assert_eq!(leaf.paths.iter().filter(|p| p.stroke.is_some() && p.dash.len() == 2 && p.steps.len() > 20).count(), 2);
        // The sides of a cube are darker and lighter than its front
        let cube = shapes_leaf(&[(box_page("cube"), 20.0, 200.0)], Paper::default());
        let mut fills: Vec<_> = cube.polys.iter().map(|p| (p.rgb.0 * 255.0).round() as i32).collect();
        fills.sort();
        assert_eq!(fills, [177, 221, 228]);
    }

    /// The dashes around a photo go on over the corners: sides shorter than a dash do not make a
    /// solid line
    #[test]
    fn dashes_go_on_from_side_to_side() {
        let mut run = shape::DashRun::new(&[1.0, 1.0]);
        let mut on = 0.0;
        for i in 0..40 {
            for [p, q] in run.side((i as f32 * 0.25, 0.0), ((i + 1) as f32 * 0.25, 0.0)) {
                assert!(((p.0 + 0.01).floor() as u32).is_multiple_of(2), "{p:?}");
                on += q.0 - p.0;
            }
        }
        assert!((on - 5.0).abs() < 0.01, "{on}");
        assert_eq!(shape::DashRun::new(&[0.0, 0.0]).side((0.0, 0.0), (1.0, 0.0)).len(), 1);
    }

    /// **図形だけの紙面が組める。** シートを通しません
    #[test]
    fn shapes_alone_make_a_page() {
        let leaf = shapes_leaf(&[(box_page("rect"), 20.0, 200.0)], Paper::default());
        assert_eq!(leaf.size_mm, Some((210.0, 297.0)));
        assert!(!leaf.polys.is_empty(), "塗りが出ていない");
        assert!(leaf.paths.iter().any(|p| p.stroke.is_some()), "no outline");
    }

    /// A gradient from top to bottom (90 degrees) runs from the top edge of
    /// the box to its bottom edge
    #[test]
    fn a_linear_gradient_runs_across_the_box() {
        let mut sp = box_page("rect");
        sp.fill_grad = Some(book::Gradient { center: None, alphas: Vec::new(),
            degree_c: 9000,
            stops: vec![(0, "FF0000".into()), (1000, "0000FF".into())],
            path: None,
        });
        let leaf = shapes_leaf(&[(sp.clone(), 20.0, 200.0)], Paper::default());
        let g = leaf.polys[0].grad.as_ref().expect("no gradient on paper");
        let (w, h) = (120.0 * 25.4 / 96.0, 80.0 * 25.4 / 96.0);
        let near = |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).abs() < 1e-3 && (a.1 - b.1).abs() < 1e-3;
        assert!(near(g.from, (20.0 + w / 2.0, 200.0)), "{g:?}");
        assert!(near(g.to, (20.0 + w / 2.0, 200.0 - h)), "{g:?}");
        assert_eq!(g.stops, vec![(0.0, (1.0, 0.0, 0.0)), (1.0, (0.0, 0.0, 1.0))]);
        // One that follows the shape is one piece with a radial gradient: an ellipse through the
        // corners, centred on the middle of the box
        sp.fill_grad.as_mut().unwrap().path = Some("circle".into());
        let leaf = shapes_leaf(&[(sp.clone(), 20.0, 200.0)], Paper::default());
        assert_eq!(leaf.polys.len(), 1);
        let g = leaf.polys[0].grad.as_ref().expect("no gradient on paper");
        assert!(near(g.from, (20.0 + w / 2.0, 200.0 - h / 2.0)), "{g:?}");
        let pdfw::GradShape::Radial { ax, ay } = g.shape else { panic!("not radial: {g:?}") };
        assert!(near(ax, (w * std::f32::consts::FRAC_1_SQRT_2, 0.0)) && near(ay, (0.0, h * std::f32::consts::FRAC_1_SQRT_2)), "{ax:?} {ay:?}");
        // A rectangular one is four wedges, each with a linear gradient towards its side. The
        // box is wider than high, so the colour starts to change along the horizontal core
        sp.fill_grad.as_mut().unwrap().path = Some("rect".into());
        let leaf = shapes_leaf(&[(sp.clone(), 20.0, 200.0)], Paper::default());
        assert_eq!(leaf.polys.len(), 4, "{:?}", leaf.polys.len());
        for q in &leaf.polys {
            let g = q.grad.as_ref().expect("a wedge without a gradient");
            assert_eq!(g.shape, pdfw::GradShape::Linear);
            // The wedges stay inside the box
            assert!(q.points.iter().all(|p| p.0 >= 20.0 - 1e-3 && p.0 <= 20.0 + w + 1e-3 && p.1 <= 200.0 + 1e-3 && p.1 >= 200.0 - h - 1e-3), "{:?}", q.points);
        }
        let top = leaf.polys.iter().filter_map(|q| q.grad.as_ref()).find(|g| g.to.1 > g.from.1 && (g.to.0 - g.from.0).abs() < 1e-3).expect("no upward wedge");
        assert!(near(top.from, (20.0 + w / 2.0, 200.0 - h / 2.0)) && (top.to.1 - top.from.1 - h / 2.0).abs() < 1e-3, "{top:?}");
        // The centre can be off the middle (`a:fillToRect`)
        sp.fill_grad.as_mut().unwrap().path = Some("radial".into());
        sp.fill_grad.as_mut().unwrap().center = Some((250, 750));
        let leaf = shapes_leaf(&[(sp, 20.0, 200.0)], Paper::default());
        let g = leaf.polys[0].grad.as_ref().expect("no gradient on paper");
        assert!(near(g.from, (20.0 + w / 4.0, 200.0 - h * 0.75)), "{g:?}");
        let pdfw::GradShape::Radial { ax, .. } = g.shape else { panic!("not radial") };
        assert!((ax.0 - w.hypot(h) / 2.0).abs() < 1e-3, "{ax:?}");
    }

    /// A polygon is cut by a convex one: the part inside stays
    #[test]
    fn a_polygon_is_cut_by_a_convex_one() {
        let square = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)];
        // A triangle that covers the lower right half
        let tri = [(0.0, 0.0), (20.0, 0.0), (20.0, 20.0)];
        let cut = clip_convex(&square, &tri);
        let area: f32 = (0..cut.len()).map(|i| { let (p, q) = (cut[i], cut[(i + 1) % cut.len()]); p.0 * q.1 - q.0 * p.1 }).sum::<f32>() / 2.0;
        assert!((area.abs() - 50.0).abs() < 1e-3, "{cut:?} {area}");
        // The same with the triangle the other way round
        let tri2 = [(0.0, 0.0), (20.0, 20.0), (20.0, 0.0)];
        let cut2 = clip_convex(&square, &tri2);
        assert_eq!(cut2.len(), cut.len());
    }

    /// Two outlines of one free-form shape are filled together as one path
    /// of two outlines, not joined by a line from the end of the first to
    /// the start of the second
    #[test]
    fn each_outline_of_a_path_is_its_own_piece() {
        let mut sp = box_page("path");
        sp.points = vec![
            book::PathPoint::at(0.0, 0.0),
            book::PathPoint::at(0.4, 0.0),
            book::PathPoint::at(0.0, 0.4),
            book::PathPoint::start_at(0.6, 0.6),
            book::PathPoint::at(1.0, 0.6),
            book::PathPoint::at(0.6, 1.0),
        ];
        let leaf = shapes_leaf(&[(sp, 20.0, 200.0)], Paper::default());
        assert!(leaf.polys.is_empty(), "outlines filled one by one");
        // (the fill and the line of each outline)
        assert_eq!(leaf.paths.iter().map(|p| (p.fill.is_some(), p.stroke.is_some())).collect::<Vec<_>>(), [(true, false), (false, true), (false, true)]);
        let starts = leaf.paths[0].steps.iter().filter(|s| matches!(s, pdfw::PathStep::MoveTo(..))).count();
        assert_eq!(starts, 2, "outlines joined: {:?}", leaf.paths[0].steps);
        assert!(!leaf.paths[0].even_odd, "a hole comes from the winding (nonzero)");
    }

    /// **下揃えの下駄は、下揃えのときだけ。**
    ///
    /// 字の足がセルの底に着かないよう 2.0mm 上げていましたが、真ん中や上に
    /// 寄せるときにも足していました。セルが低いと字の頭がセルの上へ突き抜け、
    /// 上の罫線に乗ります。国税庁の消費税の表の「件」「百万円」がこれで、
    /// 11.25pt(3.97mm)のセルに 8pt の字を真ん中で置いて 0.58mm はみ出して
    /// いました(2026-08-31 発注者)。
    #[test]
    fn only_bottom_alignment_lifts_the_text() {
        let try_height = |ht: f32| -> Vec<f32> {
            let mut g = Grid::default();
            g.row_height.insert(0, ht);
            for (c, v) in [(0u32, book::VAlign::Bottom), (1, book::VAlign::Middle),
                           (2, book::VAlign::Top)] {
                let mut f = book::CellFormat { valign: v, ..Default::default() };
                f.size_c = Some(800);
                g.set(book::Pos::new(0, c), book::Cell {
                    formula: None, value: book::Value::Text("あ".into()), fmt: f });
            }
            let setup = PrintSetup { date1904: false, col_basis: book::ColBasis::default(), ..Default::default() };
            let leaf = &sheet_leaves(&g, Paper::default(), &setup).expect("組めない")[0];
            let mut y: Vec<f32> = leaf.pieces.iter().filter(|p| p.text == "あ")
                .map(|p| p.y_mm).collect();
            y.sort_by(f32::total_cmp);
            y
        };
        // 余裕のあるセル(30pt)。下・中・上で位置が変わり、空きを等分する
        let y = try_height(30.0);
        assert_eq!(y.len(), 3, "3つとも描けていない");
        assert!(y[0] < y[1] && y[1] < y[2], "揃えで高さが変わっていない: {y:?}");
        assert!((y[1] - y[0] - (y[2] - y[1])).abs() < 0.05,
                "空きを等分していない: {y:?}");
        // 詰まったセル(11.25pt)でも、字がセルの上へ出ない
        let ht = 11.25f32;
        let cell_mm = ht * 25.4 / 72.0;
        let y = try_height(ht);
        let bottom_y = 297.0 - 20.0 - cell_mm; // 上余白 20mm の紙の1行目
        for v in &y {
            // 足の位置から字の頭まで(8pt の 0.9em ぶん)を見ます
            let head = v - bottom_y + 8.0 * 0.9 * 25.4 / 72.0;
            assert!(head <= cell_mm + 0.05,
                    "字がセルの上へ出た: 頭{head:.2}mm セル{cell_mm:.2}mm");
        }
    }

    /// **結合した範囲の内側には罫線を引かない。**
    ///
    /// Excel は結合を1つのセルとして扱い、外周だけを引きます。セルごとに4辺を
    /// 引いていたので、内側のセルに罫線が残っているファイルではそれが出て
    /// いました。国税庁の消費税の表の「熊 本」(A63:A67 の5行結合)を
    /// 4本が横切っていました。同じ表の「高 松」は内側に罫線が無く、線も
    /// 出ていなかったので、**同じ形の見出しで見え方が食い違って**いました
    /// (2026-08-31 発注者)。
    /// A right-aligned cell leaves the full-width spaces at the end of its
    /// text out of the width it is placed by, and keeps those at the start
    #[test]
    fn a_right_aligned_cell_leaves_out_its_trailing_full_width_spaces() {
        let mut g = Grid::default();
        for (r, t) in [(0u32, "年"), (1, "年\u{3000}\u{3000}"), (2, "\u{3000}年")] {
            let f = book::CellFormat { align: book::HAlign::Right, ..Default::default() };
            g.set(book::Pos::new(r, 0), book::Cell { formula: None, value: book::Value::Text(t.into()), fmt: f });
        }
        let setup = PrintSetup { date1904: false, col_basis: book::ColBasis::default(), ..Default::default() };
        let leaf = &sheet_leaves(&g, Paper::default(), &setup).expect("not laid out")[0];
        let piece = |t: &str| leaf.pieces.iter().find(|p| p.text == t).unwrap_or_else(|| panic!("no {t:?}"));
        let (plain, trailing, leading) = (piece("年"), piece("年\u{3000}\u{3000}"), piece("\u{3000}年"));
        assert!((trailing.x_mm - plain.x_mm).abs() < 0.01, "trailing spaces moved it: {} {}", trailing.x_mm, plain.x_mm);
        assert!((leading.x_mm + leading.w_mm - plain.x_mm - plain.w_mm).abs() < 0.01, "a leading space was dropped");
        assert!(leading.x_mm < plain.x_mm - 1.0, "the leading space has no width");
    }

    /// A shape held by a cell of the second band of columns (a column break)
    /// is drawn on that band's page, not off the edge of the first
    #[test]
    fn a_shape_in_a_later_band_of_columns_is_on_its_page() {
        let mut g = Grid::default();
        g.set(book::Pos::new(0, 0), book::Cell::input("左"));
        g.set(book::Pos::new(0, 2), book::Cell::input("右"));
        g.col_breaks.push(2);
        g.shapes_new.push(book::SheetShape {
            at: book::Pos::new(1, 2), width_px: 60.0, height_px: 30.0, kind: "rect".into(),
            line: Some("000000".into()), ..Default::default()
        });
        let setup = PrintSetup { date1904: false, col_basis: book::ColBasis::default(), ..Default::default() };
        let leaves = sheet_leaves(&g, Paper::default(), &setup).expect("組めない");
        assert_eq!(leaves.len(), 2);
        let lines = |l: &pdfw::Leaf| l.rules.len() + l.paths.len() + l.polys.len();
        assert_eq!(lines(&leaves[0]), 0, "the shape went on the first page");
        assert!(lines(&leaves[1]) > 0, "the shape is not on the second page");
        let x = leaves[1].paths.iter().flat_map(|p| &p.steps).filter_map(|s| match s { pdfw::PathStep::MoveTo(x, _) => Some(*x), _ => None }).fold(f32::MAX, f32::min);
        assert!(x < 60.0, "the shape is not at the left of the second page: {x}");
    }

    /// A shape that runs over a column break is drawn on both pages, each
    /// part cut to its page's columns
    #[test]
    fn a_shape_over_a_column_break_is_cut_between_the_pages() {
        let mut g = Grid::default();
        g.set(book::Pos::new(0, 0), book::Cell::input("左"));
        g.set(book::Pos::new(0, 2), book::Cell::input("右"));
        g.col_breaks.push(2);
        let colw = g.col_width_mm(0, &book::ColBasis::default());
        // From column B, three columns wide: over the break into C and D
        g.shapes_new.push(book::SheetShape {
            at: book::Pos::new(1, 1), width_px: 3.0 * colw / (25.4 / 96.0), height_px: 30.0,
            kind: "rect".into(), line: Some("000000".into()), fill: Some("FF0000".into()),
            ..Default::default()
        });
        let setup = PrintSetup { date1904: false, col_basis: book::ColBasis::default(), ..Default::default() };
        let leaves = sheet_leaves(&g, Paper::default(), &setup).expect("not laid out");
        assert_eq!(leaves.len(), 2);
        let red = |l: &pdfw::Leaf| -> Vec<(f32, f32)> {
            l.polys.iter().filter(|p| p.rgb == (1.0, 0.0, 0.0)).flat_map(|p| p.points.clone()).collect()
        };
        let (a, b) = (red(&leaves[0]), red(&leaves[1]));
        assert!(!a.is_empty() && !b.is_empty(), "not on both pages: {} {}", a.len(), b.len());
        // The first part ends where the first band of columns ends; the
        // second starts at the second page's left margin and is two columns
        // wide: the columns the shape covers (C and D) are printed, though D holds nothing
        let right_a = a.iter().map(|p| p.0).fold(f32::MIN, f32::max);
        let (left_b, right_b) = (b.iter().map(|p| p.0).fold(f32::MAX, f32::min), b.iter().map(|p| p.0).fold(f32::MIN, f32::max));
        let ml = left_b;
        assert!((right_a - (ml + 2.0 * colw)).abs() < 0.1, "first part runs past its columns: {right_a}");
        assert!((right_b - left_b - 2.0 * colw).abs() < 0.1, "second part is {}mm", right_b - left_b);
        let rules_a = leaves[0].rules.iter().map(|r| r.x1_mm.max(r.x2_mm)).fold(f32::MIN, f32::max);
        assert!(rules_a <= right_a + 0.01, "an outline runs past the first part: {rules_a}");
    }

    /// A shape that runs past the last column with a cell, over a page width, gets the next
    /// page of columns (Excel prints the area that holds objects), instead of being cut off
    /// by the paper's edge
    #[test]
    fn a_shape_past_the_last_column_is_paged_like_cells() {
        let mut g = Grid::default();
        g.set(book::Pos::new(0, 0), book::Cell::input("a"));
        let colw = g.col_width_mm(0, &book::ColBasis::default());
        // About 300mm wide from the first column: wider than an A4 page's printable width
        g.shapes_new.push(book::SheetShape {
            at: book::Pos::new(1, 0), width_px: 300.0 / (25.4 / 96.0), height_px: 30.0,
            kind: "rect".into(), fill: Some("FF0000".into()), ..Default::default()
        });
        let setup = PrintSetup { date1904: false, col_basis: book::ColBasis::default(), ..Default::default() };
        let leaves = sheet_leaves(&g, Paper::default(), &setup).expect("not laid out");
        assert!(leaves.len() >= 2, "the shape's columns got no next page ({colw}mm columns)");
        let red = |l: &pdfw::Leaf| -> f32 {
            l.polys.iter().filter(|p| p.rgb == (1.0, 0.0, 0.0)).flat_map(|p| p.points.iter().map(|q| q.0)).fold(f32::MIN, f32::max)
        };
        let page_w = Paper::default().width_mm;
        for l in &leaves {
            assert!(red(l) <= page_w + 0.01, "a part of the shape runs past the paper's edge: {}", red(l));
        }
        assert!(leaves.iter().skip(1).any(|l| red(l) > 0.0), "the rest of the shape is on no later page");
    }

    /// The text of a shape over a column break is drawn on both pages, cut
    /// to each page's columns
    #[test]
    fn the_text_of_a_shape_over_a_column_break_is_cut_too() {
        let mut g = Grid::default();
        g.set(book::Pos::new(0, 0), book::Cell::input("左"));
        g.set(book::Pos::new(0, 3), book::Cell::input("右"));
        g.col_breaks.push(2);
        let colw = g.col_width_mm(0, &book::ColBasis::default());
        g.shapes_new.push(book::SheetShape {
            at: book::Pos::new(1, 1), width_px: 2.0 * colw / (25.4 / 96.0), height_px: 60.0,
            kind: "rect".into(), text: Some("写真をはる位置写真をはる位置".into()),
            ..Default::default()
        });
        let setup = PrintSetup { date1904: false, col_basis: book::ColBasis::default(), ..Default::default() };
        let leaves = sheet_leaves(&g, Paper::default(), &setup).expect("not laid out");
        let texts = |l: &pdfw::Leaf| -> Vec<pdfw::Piece> {
            l.pieces.iter().filter(|p| p.text.contains("写")).cloned().collect()
        };
        let (a, b) = (texts(&leaves[0]), texts(&leaves[1]));
        assert!(!a.is_empty() && !b.is_empty(), "the text is not on both pages: {} {}", a.len(), b.len());
        assert!(a.iter().chain(b.iter()).all(|p| p.clip.is_some()), "text over the break is not cut");
    }

    /// Text that runs past the last column of a page is cut at that column's
    /// right edge, and the rest is printed from the next page's left edge,
    /// as Excel prints it (the invoice title of Excel's gallery)
    #[test]
    fn text_over_a_column_break_is_cut_and_runs_on() {
        let mut g = Grid::default();
        g.set(book::Pos::new(0, 1), book::Cell::input("請求書請求書請求書請求書請求書"));
        g.set(book::Pos::new(0, 4), book::Cell::input("右"));
        g.col_breaks.push(2);
        let basis = book::ColBasis::default();
        let colw = g.col_width_mm(0, &basis);
        let setup = PrintSetup { date1904: false, col_basis: basis, ..Default::default() };
        let leaves = sheet_leaves(&g, Paper::default(), &setup).expect("not laid out");
        assert_eq!(leaves.len(), 2);
        let texts = |l: &pdfw::Leaf| -> Vec<pdfw::Piece> {
            l.pieces.iter().filter(|p| p.text.contains("求")).cloned().collect()
        };
        let (a, b) = (texts(&leaves[0]), texts(&leaves[1]));
        assert!(!a.is_empty(), "the text is not on the first page");
        let ml = a[0].x_mm - colw - CELL_PAD_MM;
        for p in &a {
            let [x, _, w, _] = p.clip.expect("the text is not cut at the page's columns");
            assert!((x - ml).abs() < 0.1 && (x + w - (ml + 2.0 * colw)).abs() < 0.1, "cut at {x}..{}", x + w);
        }
        // On the second page it starts left of the margin, by columns A and B
        // less the text's padding, and shows from the margin up to E
        assert!(!b.is_empty(), "the rest of the text is not on the second page");
        let start = b.iter().map(|p| p.x_mm).fold(f32::MAX, f32::min);
        assert!((start - (ml - colw + CELL_PAD_MM)).abs() < 0.1, "the rest starts at {start}");
        let [x, _, w, _] = b[0].clip.expect("the rest is not cut");
        assert!((x - ml).abs() < 0.1 && (w - 2.0 * colw).abs() < 0.1, "the rest shows in {x}..{}", x + w);
    }

    /// A cell left of a page's first column draws on that page only if its
    /// text reaches the page. A short text beside a long one that runs over
    /// the break was drawn too, off the paper (2026-11-04, Excel 16.0.20527:
    /// the quotation's page two has the one address that runs over, and our
    /// PDF had every text of column E)
    #[test]
    fn a_short_text_before_the_break_is_not_drawn_on_the_next_page() {
        let mut g = Grid::default();
        g.set(book::Pos::new(0, 1), book::Cell::input("短い"));
        g.set(book::Pos::new(1, 1), book::Cell::input("請求書請求書請求書請求書請求書請求書請求書請求書"));
        g.set(book::Pos::new(0, 4), book::Cell::input("右"));
        g.set(book::Pos::new(1, 4), book::Cell::input("右"));
        g.col_breaks.push(2);
        let basis = book::ColBasis::default();
        let setup = PrintSetup { date1904: false, col_basis: basis, ..Default::default() };
        let leaves = sheet_leaves(&g, Paper::default(), &setup).expect("not laid out");
        assert_eq!(leaves.len(), 2);
        let on_two = |t: &str| leaves[1].pieces.iter().any(|p| p.text.contains(t));
        assert!(!on_two("短"), "the short text is on the second page");
        assert!(on_two("請"), "the long text does not run on to the second page");
    }

    /// Text is cut at the first filled cell to its right, as Excel prints it;
    /// with an empty neighbour it runs on over it
    #[test]
    fn text_is_cut_at_a_filled_right_neighbour() {
        let long = "とても長い品名がここに入ります長い長い長い長い";
        let run = |neighbour: bool| -> ([f32; 4], f32) {
            let mut g = Grid::default();
            g.set(book::Pos::new(0, 0), book::Cell::input(long));
            if neighbour {
                g.set(book::Pos::new(0, 1), book::Cell::input("123"));
            }
            g.set(book::Pos::new(0, 3), book::Cell::input("x"));
            let basis = book::ColBasis::default();
            let colw = g.col_width_mm(0, &basis);
            let setup = PrintSetup { date1904: false, col_basis: basis, ..Default::default() };
            let leaves = sheet_leaves(&g, Paper::default(), &setup).expect("not laid out");
            let p = leaves[0].pieces.iter().find(|p| p.text.contains("長")).expect("no text");
            (p.clip.expect("not cut"), colw)
        };
        let (clip, colw) = run(true);
        assert!((clip[2] - colw).abs() < 0.1, "cut {}mm wide, a column is {colw}mm", clip[2]);
        let (clip, colw) = run(false);
        assert!(clip[2] > 2.5 * colw, "runs on only {}mm", clip[2]);
    }

    /// A merge over a column break shows its text and fill on both pages,
    /// each cut at the page's columns, as Excel prints the invoice title of
    /// its gallery (the right-aligned merge D2:H2, a break after F)
    #[test]
    fn a_merge_over_a_column_break_is_drawn_on_both_pages() {
        let mut g = Grid::default();
        let mut c = book::Cell::input("請求書");
        c.fmt.align = HAlign::Right;
        c.fmt.fill = Some("FF0000".into());
        g.set(book::Pos::new(0, 1), c);
        g.merges.push((book::Pos::new(0, 1), book::Pos::new(0, 3)));
        g.set(book::Pos::new(0, 4), book::Cell::input("右"));
        g.col_breaks.push(3);
        let basis = book::ColBasis::default();
        let colw = g.col_width_mm(0, &basis);
        let setup = PrintSetup { date1904: false, col_basis: basis, ..Default::default() };
        let leaves = sheet_leaves(&g, Paper::default(), &setup).expect("not laid out");
        assert_eq!(leaves.len(), 2);
        let texts = |l: &pdfw::Leaf| -> Vec<pdfw::Piece> {
            l.pieces.iter().filter(|p| p.text.contains("求")).cloned().collect()
        };
        let red = |l: &pdfw::Leaf| -> Vec<(f32, f32)> {
            l.fills.iter().filter(|f| f.rgb == (1.0, 0.0, 0.0)).map(|f| (f.x_mm, f.w_mm)).collect()
        };
        let (fa, fb) = (red(&leaves[0]), red(&leaves[1]));
        assert_eq!((fa.len(), fb.len()), (1, 1), "the fill is not on both pages");
        // Page one prints A to C: the fill covers B and C, not D past the edge
        let ml = fa[0].0 - colw;
        assert!((fa[0].1 - 2.0 * colw).abs() < 0.1, "page one's fill is {}mm", fa[0].1);
        // Page two prints D and E: the fill and the right end of the text are in D
        assert!((fb[0].0 - ml).abs() < 0.1 && (fb[0].1 - colw).abs() < 0.1, "page two's fill is {:?}", fb[0]);
        let b = texts(&leaves[1]);
        assert!(!b.is_empty(), "the merge's text is not on the second page");
        let end = b.iter().map(|p| p.x_mm + p.w_mm).fold(f32::MIN, f32::max);
        assert!(end > ml && end <= ml + colw, "the text ends at {end}, not inside D");
        // On page one the text lies past the page's right edge, and is cut
        assert!(texts(&leaves[0]).iter().all(|p| p.clip.is_some()), "page one's text is not cut");
    }

    /// The box a stretch of a cell's text is set in is reported where the
    /// chars went, next to the cell's own box
    #[test]
    fn a_wanted_stretch_of_text_is_found_where_it_is_set() {
        let mut g = Grid::default();
        g.set(book::Pos::new(0, 0), book::Cell::input("男・女"));
        let setup = PrintSetup { date1904: false, col_basis: book::ColBasis::default(), ..Default::default() };
        let mut w = Wanted::default();
        w.cells.insert(book::Pos::new(0, 0), "cell".into());
        w.text.insert(book::Pos::new(0, 0), vec![("女".into(), 2, 1)]);
        let leaves = book_leaves_fonts(&[(&g, Paper::default(), setup)], &[], &[w]).expect("組めない");
        let find = |k: &str| leaves[0].spots.iter().find(|s| s.key == k).cloned().expect(k);
        let (cell, t) = (find("cell"), find("女"));
        // two chars in: past the cell's left edge, inside its height
        assert!(t.x_mm > cell.x_mm + 2.0 * t.h_mm * 0.5, "{t:?} {cell:?}");
        assert!(t.y_mm >= cell.y_mm && t.y_mm + t.h_mm <= cell.y_mm + cell.h_mm + 0.01, "{t:?} {cell:?}");
        assert!(t.w_mm > 0.0);
    }

    #[test]
    fn a_merge_draws_only_its_outline() {
        let mut g = Grid::default();
        let mut f = book::CellFormat::default();
        f.borders.top = book::Edge::THIN;
        f.borders.bottom = book::Edge::THIN;
        f.borders.left = book::Edge::THIN;
        f.borders.right = book::Edge::THIN;
        // 3行を結合し、**中のセルにも4辺の罫線を持たせます**
        for r in 0..3u32 {
            g.set(book::Pos::new(r, 0), book::Cell {
                formula: None, value: book::Value::Text("あ".into()), fmt: f.clone() });
        }
        g.merges.push((book::Pos::new(0, 0), book::Pos::new(2, 0)));
        let setup = PrintSetup { date1904: false, col_basis: book::ColBasis::default(), ..Default::default() };
        let leaf = &sheet_leaves(&g, Paper::default(), &setup).expect("組めない")[0];
        // 横線は上端と下端の2本だけ(内側の2本は出さない)
        let mut horizontal: Vec<f32> = leaf
            .rules
            .iter()
            .filter(|r| (r.y1_mm - r.y2_mm).abs() < 0.01)
            .map(|r| r.y1_mm)
            .collect();
        horizontal.sort_by(f32::total_cmp);
        horizontal.dedup_by(|a, b| (*a - *b).abs() < 0.01);
        assert_eq!(horizontal.len(), 2, "結合の中に横線が出た: {horizontal:?}");
    }

    /// **テキストボックスの余白は文書が決める。**
    ///
    /// 左 1.5mm の決め打ちで、縦はどの箱も真ん中に寄せていました。
    /// DrawingML の既定は左右 0.1インチ(2.54mm)・上下 0.05インチ(1.27mm)、
    /// 縦の寄せは上です。内閣府の調査票の担当欄の字が、箱の縁に寄って
    /// 上下の真ん中に浮いていました(2026-08-31 発注者)。
    #[test]
    fn a_text_box_keeps_the_inset_the_file_asks_for() {
        let plain = box_page("rect");
        let box_page = |ins: (f32, f32, f32, f32), anchor: book::TextAnchor| {
            let mut sp = box_page("rect");
            sp.text = Some("あ".into());
            sp.text_fmt.ins_mm = ins;
            sp.text_fmt.anchor = anchor;
            let leaf = shapes_leaf(&[(sp, 20.0, 200.0)], Paper::default());
            let p = leaf.pieces.first().expect("字が無い").clone();
            (p.x_mm, p.y_mm)
        };
        let default_w = book::TextFmt::default().ins_mm;
        assert!((default_w.0 - 2.54).abs() < 0.01, "左の既定が {} mm", default_w.0);
        assert!((default_w.2 - 1.27).abs() < 0.01, "上の既定が {} mm", default_w.2);
        // 左の余白を広げたら、字も右へ動く
        let (x0, _) = box_page(default_w, book::TextAnchor::Top);
        let (x1, _) = box_page((10.0, 2.54, 1.27, 1.27), book::TextAnchor::Top);
        assert!((x1 - x0 - (10.0 - 2.54)).abs() < 0.05, "左の余白が効いていない");
        // In a circle the text starts inside the round of it
        let mut round = book::SheetShape { kind: "ellipse".into(), ..plain.clone() };
        round.text = Some("あ".into());
        let (w, h) = (round.width_px * 25.4 / 96.0, round.height_px * 25.4 / 96.0);
        let at = shapes_leaf(&[(round, 20.0, 200.0)], Paper::default()).pieces.first().expect("no letters").x_mm;
        assert!((at - x0 - book::spec_text_ins("ellipse", w, h, &[]).0).abs() < 0.05, "{at} {x0}");
        // 上・中・下で高さが変わる
        let (_, yt) = box_page(default_w, book::TextAnchor::Top);
        let (_, ym) = box_page(default_w, book::TextAnchor::Middle);
        let (_, yb) = box_page(default_w, book::TextAnchor::Bottom);
        assert!(yt > ym && ym > yb, "縦の寄せが効いていない: {yt} {ym} {yb}");
    }

    /// **斜めの罫線を引く。**
    ///
    /// 日本の帳票は、表の左上のセルを斜めに割って「区分」と「項目」の2つの
    /// 見出しを入れます。模型が斜めを持っておらず、書き出しでも空の
    /// `<diagonal/>` を出すだけでした。国税庁の消費税の都道府県別の表が
    /// この形です(2026-08-31 発注者)。
    #[test]
    fn a_diagonal_border_crosses_the_merge() {
        let mut g = Grid::default();
        let mut f = book::CellFormat::default();
        f.borders.diag = book::Edge::THIN;
        f.borders.diag_down = true;
        // 2行2列の結合。斜めは結合ぜんぶを渡ります
        g.set(book::Pos::new(0, 0), book::Cell {
            formula: None, value: book::Value::Text("区分".into()), fmt: f });
        g.merges.push((book::Pos::new(0, 0), book::Pos::new(1, 1)));
        let setup = PrintSetup { date1904: false, col_basis: book::ColBasis::default(), ..Default::default() };
        let leaf = &sheet_leaves(&g, Paper::default(), &setup).expect("組めない")[0];
        let diagonals: Vec<&pdfw::Rule> = leaf
            .rules
            .iter()
            .filter(|r| (r.x1_mm - r.x2_mm).abs() > 0.5 && (r.y1_mm - r.y2_mm).abs() > 0.5)
            .collect();
        assert_eq!(diagonals.len(), 1, "斜めの線が {} 本", diagonals.len());
        // 左上から右下へ(x が増えるほど y が減る)
        let r = diagonals[0];
        assert!((r.x2_mm - r.x1_mm) * (r.y2_mm - r.y1_mm) < 0.0, "向きが逆");
        // 結合の2列2行ぶんを渡っていること
        let cw = g.col_width_mm(0, &setup.col_basis);
        assert!((r.x2_mm - r.x1_mm).abs() > cw * 1.5,
                "1列ぶんしか引いていない: {:.1}mm", (r.x2_mm - r.x1_mm).abs());
    }

    /// A merged area takes its top-left cell's gradient fill across the
    /// whole merge, as a gradient from the first colour to the last (the
    /// application form's B2:G2 banner, 2026-10-15)
    #[test]
    fn a_merged_gradient_fills_the_whole_merge() {
        let mut g = Grid::default();
        let mut f = book::CellFormat::default();
        f.fill_grad = Some(book::Gradient { center: None, alphas: Vec::new(),
            degree_c: 0,
            stops: vec![(0, "1B6E3C".into()), (1000, "63BE7B".into())],
            path: None,
        });
        g.set(book::Pos::new(0, 0), book::Cell {
            formula: None, value: book::Value::Text("会員申込書".into()), fmt: f });
        g.merges.push((book::Pos::new(0, 0), book::Pos::new(0, 3)));
        let setup = PrintSetup { date1904: false, col_basis: book::ColBasis::default(), ..Default::default() };
        let leaf = &sheet_leaves(&g, Paper::default(), &setup).expect("組めない")[0];
        let grads: Vec<&pdfw::Poly> = leaf.polys.iter().filter(|q| q.grad.is_some()).collect();
        assert_eq!(grads.len(), 1, "グラデーションが {} 枚", grads.len());
        let xs: Vec<f32> = grads[0].points.iter().map(|p| p.0).collect();
        let w = xs.iter().cloned().fold(f32::MIN, f32::max) - xs.iter().cloned().fold(f32::MAX, f32::min);
        let cw = col_print_mm(&setup.col_basis, g.col_width_mm(0, &setup.col_basis), 1.0);
        assert!(w > cw * 3.5, "結合の幅を塗っていない: {w:.1}mm(1列 {cw:.1}mm)");
        let gr = grads[0].grad.as_ref().unwrap();
        assert!(gr.to.0 > gr.from.0, "0 度が左から右でない");
        assert_eq!(gr.stops.len(), 2);
    }

    /// A `path` gradient of a cell goes out in rectangles from its focus: it is painted as
    /// four wedges that start at the focus, and no longer as one flat colour
    #[test]
    fn a_path_gradient_of_a_cell_goes_out_from_its_focus() {
        let mut g = Grid::default();
        let mut f = book::CellFormat::default();
        f.fill_grad = Some(book::Gradient { center: Some((500, 500)), alphas: Vec::new(),
            degree_c: 0,
            stops: vec![(0, "FF0000".into()), (1000, "0000FF".into())],
            path: Some("path".into()),
        });
        g.set(book::Pos::new(0, 0), book::Cell { formula: None, value: book::Value::Text("x".into()), fmt: f.clone() });
        let setup = PrintSetup { date1904: false, col_basis: book::ColBasis::default(), ..Default::default() };
        let leaf = &sheet_leaves(&g, Paper::default(), &setup).expect("not laid out")[0];
        let grads: Vec<&pdfw::Poly> = leaf.polys.iter().filter(|q| q.grad.is_some()).collect();
        assert!(grads.len() >= 3, "{} wedges", grads.len());
        let cw = col_print_mm(&setup.col_basis, g.col_width_mm(0, &setup.col_basis), 1.0);
        // Every wedge starts at the middle of the cell (or at a point on its axis) and ends at a side
        let xs: Vec<f32> = grads.iter().flat_map(|q| q.points.iter().map(|p| p.0)).collect();
        let (x0, x1) = (xs.iter().cloned().fold(f32::MAX, f32::min), xs.iter().cloned().fold(f32::MIN, f32::max));
        assert!((x1 - x0 - cw).abs() < 0.5, "the wedges cover the cell: {} for {cw}", x1 - x0);
        assert!(grads.iter().any(|q| {
            let gr = q.grad.as_ref().unwrap();
            (gr.to.0 - x1).abs() < 0.5 && gr.to.0 > gr.from.0 + 1.0
        }), "no wedge goes from the middle to the right side");
        // From the top left corner, the farthest edges are the right and the bottom
        f.fill_grad.as_mut().unwrap().center = Some((0, 0));
        g.set(book::Pos::new(0, 0), book::Cell { formula: None, value: book::Value::Text("x".into()), fmt: f });
        let leaf = &sheet_leaves(&g, Paper::default(), &setup).expect("not laid out")[0];
        let corner = leaf.polys.iter().filter(|q| q.grad.is_some()).filter_map(|q| q.grad.as_ref()).any(|gr| gr.to.0 > gr.from.0 + cw * 0.9);
        assert!(corner, "no wedge goes across the whole cell");
    }

    /// **行末の空白で折り返さない。**
    ///
    /// 段落の末尾がちょうど幅を超えた所に空白があると、その空白1つのために
    /// 行を替えていました。その行は空白だけになり、紙の上では空の行に
    /// 見えます。国税庁の消費税の表の注記(41行目)は、7段落のうち1つが
    /// これに当たって途中に空白の行が出ていました(2026-08-31 発注者)。
    #[test]
    fn a_trailing_space_does_not_start_a_line() {
        let mut g = Grid::default();
        g.row_height.insert(0, 90.0);
        g.set_col_xlsx(0, 8.0, &book::ColBasis::default());
        let mut f = book::CellFormat { wrap: true, ..Default::default() };
        f.size_c = Some(700);
        // **セルの幅をちょうど超えた所に空白がある**形です。8字ごとに空白を
        // 入れた 20 字の後ろに、さらに空白を1つ置きます
        let t: String = (0..20).map(|i| if i % 8 == 7 { ' ' } else { 'n' }).collect();
        g.set(book::Pos::new(0, 0), book::Cell {
            formula: None, value: book::Value::Text(format!("{t} ")), fmt: f });
        let setup = PrintSetup { date1904: false, col_basis: book::ColBasis::default(), ..Default::default() };
        let leaf = &sheet_leaves(&g, Paper::default(), &setup).expect("組めない")[0];
        for p in &leaf.pieces {
            assert!(p.text.is_empty() || !p.text.trim().is_empty(),
                    "空白だけの行を描いた: {:?}", p.text);
        }
    }

    /// **行送りと足の下がりは、書体が決める。**
    ///
    /// 前はどちらも決め打ちでした — 行送りは字の 1.2 倍、下がりは 2.0mm。
    /// 根拠がありません。LibreOffice は1行の中の run をなめて ascent と
    /// descent の最大を取り、その和を行の高さにします(`editeng` の
    /// `FormatterFontMetric::GetHeight()`)。同じやり方にしました。
    ///
    /// ＭＳ 明朝もＭＳ Ｐ明朝も 1.000em、Century は 1.202em です(元の PDF に
    /// 埋め込まれていた本物を測った値)。1.2 の決め打ちは日本語の書体で
    /// 2割ひらきすぎでした。
    #[test]
    fn the_line_advance_comes_from_the_font() {
        let d = typeset::font::for_document(None)
            .ok()
            .and_then(|(f, _)| typeset::font::load(f).ok())
            .expect("書体が無い");
        let letter: std::collections::BTreeSet<char> = "あ".chars().collect();
        let h = Advances::new(std::slice::from_ref(&d), &[], &letter);
        let face = ttf_parser::Face::parse(&d, 0).expect("解けない");
        let em = face.units_per_em() as f32;
        let plausible = (f32::from(face.ascender()) - f32::from(face.descender())) / em;
        assert!((h.line_em(0) - plausible).abs() < 0.001,
                "行送りが書体の値でない: {} 対 {plausible}", h.line_em(0));
        // 決め打ちの 1.2 ではないこと。
        //
        // 前は「1.15 から 1.25 の間に入らない」で見ていました。梅明朝を
        // この機械に入れたら 1.165em で、書体から取っているのに落ちます
        // (2026-09-09)。上の行で書体の値と突き合わせているので、ここは
        // 1.2 ちょうどでないことだけ見ます
        assert!((h.line_em(0) - 1.2).abs() > 1e-4,
                "1.2 の決め打ちのまま: {}", h.line_em(0));
        // 下がりは descent。8pt なら 1mm を大きく下回ります
        let s = h.descent_mm(0, 8.0);
        assert!(s > 0.0 && s < 1.0, "下がりが {s}mm(前は 2.0mm の決め打ち)");
    }

    /// **紙 N 枚に収めるとき、行の端数を見込む。**
    ///
    /// 「全体の高さ ÷ 使える高さ」ちょうどの倍率だと、行の途中では切れない
    /// ので最後の1行が押し出され、紙が1枚増えます。総務省の給与所得の表は
    /// 縦横1枚の指定で2枚になっていました(2026-08-31)。
    #[test]
    fn fitting_to_a_page_allows_for_the_last_row() {
        let mut g = Grid::default();
        // 25mm の行を 12 本 = 300mm。使える高さは 100mm なので、ちょうどの
        // 倍率は 1/3 で、行の高さは 8.333mm。12 本で 100.0mm ぴったりに
        // なりますが、端数の丸めで最後の1本が押し出されます
        for r in 0..12u32 {
            g.row_height.insert(r, 25.0 * 72.0 / 25.4);
            g.set(book::Pos::new(r, 0), book::Cell::input("あ"));
        }
        g.fit_to_h = Some(1);
        let paper = Paper::uniform(210.0, 140.0, 20.0);
        let setup = PrintSetup { date1904: false, col_basis: book::ColBasis::default(), ..Default::default() };
        let leaves = sheet_leaves(&g, paper, &setup).expect("組めない");
        assert_eq!(leaves.len(), 1, "1枚に収まっていない: {} 枚", leaves.len());
    }

    /// **「Ｐ」つきのＭＳ の書体は、「Ｐ」の無い方と同じ行の高さ。**
    ///
    /// ＭＳ Ｐ明朝は表を外れて、置き替え先(梅明朝)の 1.0em に落ちて
    /// いました。Excel は 10pt のＭＳ Ｐ明朝で 14 点の間隔を取ります
    /// (2026-09-09、岐阜労働局 000785764.xlsx の縦書きのセルで測った)。
    #[test]
    fn the_p_faces_of_ms_have_the_same_line_height() {
        let p = line_em_of(Some("ＭＳ Ｐ明朝")).expect("ＭＳ Ｐ明朝 の行の高さが引けない");
        let without_it = line_em_of(Some("ＭＳ 明朝")).expect("ＭＳ 明朝 の行の高さが引けない");
        assert!((p - without_it).abs() < 1e-6, "ＭＳ Ｐ明朝 {p} と ＭＳ 明朝 {without_it} で違う");
        assert!(p > 1.0, "置き替え先の 1.0em に落ちたまま: {p}");
        let g = line_em_of(Some("ＭＳ Ｐゴシック")).expect("ＭＳ Ｐゴシック の行の高さが引けない");
        assert!((g - line_em_of(Some("ＭＳ ゴシック")).unwrap()).abs() < 1e-6, "ゴシックで違う: {g}");
    }

    /// **セルの中の行と行の間隔は、字の大きさより 4 点以上広い。**
    ///
    /// Excel はＭＳ Ｐ明朝 10pt のセルで 14 点の間隔を取ります(縦書きの
    /// セルで測りました)。書体そのものの高さは 12.9 点です。1行だけの
    /// セルには効かせません。
    #[test]
    fn lines_in_a_cell_stand_at_least_four_points_apart() {
        let mm = |pt: f32| pt * 25.4 / 72.0;
        // ＭＳ Ｐ明朝 10pt。書体の高さは 12.92 点だが、Excel は 14 点あける
        assert!((cell_line_step_mm(mm(12.92), 10.0, false, 1.0) - mm(14.0)).abs() < 1e-4,
                "10pt の間隔が {}mm(14 点 = {}mm のはず)",
                cell_line_step_mm(mm(12.92), 10.0, false, 1.0), mm(14.0));
        // メイリオ 12pt。書体の高さ 18 点の方が広いので、そちらを使う
        assert!((cell_line_step_mm(mm(18.0), 12.0, false, 1.0) - mm(18.0)).abs() < 1e-4,
                "12pt の間隔が {}mm(18 点のはず)", cell_line_step_mm(mm(18.0), 12.0, false, 1.0));
    }

    /// **Windows Excel steps the lines of a cell by the size + 1.2pt** for the
    /// ＭＳ fonts (2026-12-16, Windows Excel PDFs of the corpus).
    #[test]
    fn windows_excel_steps_cell_lines_by_size_plus_1_2pt() {
        let mm = |pt: f32| pt * 25.4 / 72.0;
        for (size, step) in [(6.0, 7.2), (9.0, 10.2), (10.0, 11.16), (11.0, 12.24)] {
            let h = cell_line_step_mm(mm(size * 1.292), size, true, 1.0);
            let h79 = cell_line_step_mm(mm(size * 0.79 * 1.292), size * 0.79, true, 0.79);
            assert!((h79 - mm(step * 0.79)).abs() < 1e-3, "{size}pt at 79%");
            assert!((h - mm(step)).abs() < 1e-3, "{size}pt: {} pt, want {step}", h * 72.0 / 25.4);
        }
        // A tall font (Meiryo, 1.5 em) keeps its own height
        assert!((cell_line_step_mm(mm(18.0), 12.0, true, 1.0) - mm(18.0)).abs() < 1e-4);
    }

    /// **紙に収める倍率は、1% きざみの整数。**
    ///
    /// Excel の「拡大縮小」の欄は整数のパーセントです。北海道の請負代金
    /// 内訳書は、使える高さ 489 点に中身 496 点を収める指定で、98% の
    /// 大きさで刷られていました(2026-09-09、Excel の PDF の罫線で測った)。
    /// こちらは端数まで使ったうえに「いちばん高い行のぶんだけ余分に縮める」
    /// を掛けていて、94% になっていました。
    #[test]
    fn the_scale_that_fits_a_page_is_a_whole_percent() {
        let mut g = Grid::default();
        // 25 点の行を 20 本 = 500 点(176.4mm)。使える高さは 173.5mm なので、
        // ちょうどの倍率は 0.9836 — Excel と同じく 98% に切り捨てます
        for r in 0..20u32 {
            g.row_height.insert(r, 25.0);
            g.set(book::Pos::new(r, 0), book::Cell::input("あ"));
        }
        g.fit_to_h = Some(1);
        let setup = PrintSetup { date1904: false, col_basis: book::ColBasis::default(), ..Default::default() };
        let paper = Paper::uniform(210.0, 213.5, 20.0);
        let k = fit_scale(&g, paper, &setup, (0, 20, 0, 1), (20.0, 20.0, 20.0, 20.0))
            .expect("収める指定なのに倍率が出ない");
        assert!((k - 0.98).abs() < 1e-6, "倍率が {k} — 98% に切り捨てていない");
        // 20 本ぶんが使える高さに収まる = 紙は1枚
        let leaves = sheet_leaves(&g, paper, &setup).expect("組めない");
        assert_eq!(leaves.len(), 1, "1枚に収まっていない: {} 枚", leaves.len());
    }

    /// **セルの内側の余白は、Excel と同じ 2 画素。**
    ///
    /// 片側 1.5mm(合わせて 3.0mm)を引いていました。列幅に入っている
    /// 5 画素の内訳は「左右2画素ずつ + 罫線1画素」なので、字が使えるのは
    /// 幅から 4 画素(1.06mm)を引いた分です。総務省の給与所得の表では
    /// 3mm 足りず、8桁の数が 35 か所で `#####` になっていました
    /// (2026-08-31)。
    #[test]
    fn a_cell_keeps_only_excels_own_padding() {
        // 96dpi の 2 画素 = 0.529mm
        assert!((CELL_PAD_MM - 0.529).abs() < 0.002, "{CELL_PAD_MM}");
        // 15.65mm のセルに、8.12pt の「10,893,085」(4.609em = 13.20mm)が入る
        let needed = 13.20;
        assert!(15.65 - 2.0 * CELL_PAD_MM > needed, "8桁の数が入らない");
        // 前の 3.0mm では入りませんでした
        assert!(15.65 - 3.0 < needed, "前の余白でも入ってしまう(試験が効かない)");
    }

    /// **狭い列の数は、桁を減らして入れる。** `###` はその後です。
    ///
    /// LibreOffice も Excel も、書式の無いセルの数が列に入らないときは
    /// 桁を落として入る形にします(実測: 1.2cm の列で `=1/3` は `0.3333`、
    /// `=1/3*10000000` は `3E+06`)。うちは両方 `###` にしていました
    /// (2026-09-03 発注者「LibreOffice に合わせて。PDF の表示を合わせるのに
    /// 必要です」)。
    #[test]
    fn a_narrow_column_drops_digits_before_it_gives_up() {
        let draw_with = |n: f64, col_w: f32| -> String {
            let mut g = Grid { name: "見本".into(), ..Default::default() };
            g.set_col_xlsx(0, col_w, &book::ColBasis::default());
            g.set(book::Pos::new(0, 0), book::Cell {
                formula: None, value: Value::Number(n), fmt: Default::default() });
            // この試験の幅と桁の対応は 9.5pt の字で決めてある(標準は 11pt に変えた。
            // 2026-09-08)。字の大きさを固定して、桁を落とす仕組みだけを見る
            let setup = PrintSetup { default_pt: 9.5, ..Default::default() };
            let leaves = sheet_leaves(&g, Paper::default(), &setup).unwrap();
            leaves.iter().flat_map(|l| l.pieces.iter()).map(|p| p.text.clone()).collect()
        };
        // 幅があれば有効数字15桁のまま
        assert_eq!(draw_with(1.0 / 3.0, 22.0), "0.333333333333333");
        // 狭くなったら桁を落とす。`#` にはしない
        for col_w in [6.0f32, 8.0, 10.0, 13.0] {
            let s = draw_with(1.0 / 3.0, col_w);
            assert!(s.starts_with("0.3"), "桁を落としていない({col_w}): {s}");
            assert!(!s.contains('#'), "桁を落とせるのに # にした({col_w}): {s}");
        }
        // 整数の側が入らなければ指数の形へ
        assert_eq!(draw_with(1.0 / 3.0 * 10000000.0, 6.0), "3E+06");
        assert_eq!(draw_with(123456789012345.0, 6.0), "1E+14");
        // **0 でない数を 0 と見せない。** 有効数字は1桁は残す
        let s = draw_with(0.000012345, 6.0);
        assert_ne!(s, "0", "0 でない数を 0 と出した");
        assert_eq!(s, "1E-05");
        // いちばん短い形でも入らなければ、入らないと知らせる
        assert!(draw_with(123456789012345.0, 3.0).contains('#'), "入らないのに数を出した");
    }

    /// **A bold `#` is wider than a regular one**, so fewer fit: the bold
    /// 14pt `¥640,200` of the sample estimate is 6 `#` in a column of 10
    /// digits (Excel 16.0.20527, 2026-11-04); at the regular width it was 7
    /// in the sample file
    #[test]
    fn a_bold_hash_is_wider_than_a_regular_one() {
        let hashes = |bold: bool| -> usize {
            let basis = book::ColBasis::new(book::Platform::Windows, 0.5562 * 11.0).excel_print("游ゴシック", 0.5562 * 11.0);
            let mut g = Grid { name: "見本".into(), ..Default::default() };
            g.set_col_xlsx(0, 10.0, &basis);
            let mut fmt = book::CellFormat::default();
            fmt.font = Some("游ゴシック".into());
            fmt.bold = bold;
            fmt.size_c = Some(1400);
            fmt.number_format = Some("¥#,##0".into());
            g.set(book::Pos::new(0, 0), book::Cell { formula: None, value: Value::Number(640200.0), fmt });
            let leaves = sheet_leaves(&g, Paper::default(), &PrintSetup::default()).unwrap();
            let t: String = leaves.iter().flat_map(|l| l.pieces.iter()).map(|p| p.text.clone()).collect();
            assert!(t.chars().all(|c| c == '#'), "{t}");
            t.chars().count()
        };
        assert_eq!(hashes(true), 6);
        assert!(hashes(false) >= hashes(true));
    }

    /// **テキストボックスの字は、箱の幅で折り返す。**
    ///
    /// 改行でしか切っていなかったので、長い段落が1行のまま伸び、本文の上に
    /// 重なっていました。内閣府の告知書は1ページぶんの本文が1つの箱に
    /// 入っていて、1187字のうち紙に出ていたのは 47字だけでした
    /// (2026-08-31)。
    #[test]
    fn a_text_box_wraps_at_its_own_width() {
        let mut sp = box_page("rect");
        // 改行を持たない長い段落。箱は 120px なので、1行には少ししか入りません
        sp.text = Some("あ".repeat(200));
        let leaf = shapes_leaf(&[(sp, 20.0, 200.0)], Paper::default());
        let letter: usize = leaf.pieces.iter().map(|p| p.text.chars().count()).sum();
        assert_eq!(letter, 200, "字が落ちている");
        assert!(leaf.pieces.len() > 10, "1行のまま描いている: {} 行", leaf.pieces.len());
        // どの行も箱の幅に収まっていること
        let left_xs = leaf.pieces.iter().map(|p| p.x_mm).fold(f32::MAX, f32::min);
        let right_xs = leaf.pieces.iter().map(|p| p.x_mm + p.w_mm).fold(f32::MIN, f32::max);
        assert!(right_xs - left_xs < 34.0, "箱からはみ出した: {:.1}mm", right_xs - left_xs);
    }

    /// **角丸は四角より点が多い。** 紙だけ四角に落ちていたのを直した所です
    /// (2026-08-29)。同じ大きさで点の数が同じなら、また四角に戻っています
    #[test]
    fn a_round_rect_is_not_a_plain_rect() {
        let corner_at = shapes_leaf(&[(box_page("roundRect"), 20.0, 200.0)], Paper::default());
        let square_leaf = shapes_leaf(&[(box_page("rect"), 20.0, 200.0)], Paper::default());
        let ten = |l: &pdfw::Leaf| l.polys.first().map(|p| p.points.len()).unwrap_or(0);
        assert!(ten(&square_leaf) > 0 && ten(&corner_at) > ten(&square_leaf),
            "角丸が四角のまま: 角丸 {} 点 / 四角 {} 点", ten(&corner_at), ten(&square_leaf));
    }

    /// The text of a turned shape turns with it, about the middle of the shape
    #[test]
    fn the_text_of_a_turned_shape_turns_with_it() {
        let sp = book::SheetShape { kind: "rect".into(), text: Some("ab".into()), width_px: 300.0, height_px: 40.0, ..Default::default() };
        let at = |rot: f32| {
            let leaf = shapes_leaf(&[(book::SheetShape { rot, ..sp.clone() }, 0.0, 200.0)], Paper::default());
            let p = &leaf.pieces[0];
            (p.x_mm, p.y_mm, p.rotation)
        };
        let mm = 25.4 / 96.0;
        let (cx, cy) = (150.0 * mm, 200.0 - 20.0 * mm);
        let (flat, up) = (at(0.0), at(270.0));
        // The start of the text, left of the middle, is below the middle after three quarters
        assert!((up.0 - (cx - (flat.1 - cy))).abs() < 0.01 && (up.1 - (cy + (flat.0 - cx))).abs() < 0.01, "{flat:?} {up:?}");
        assert_eq!((flat.2, up.2.rem_euclid(360.0)), (0.0, 90.0));
    }

    /// A line shape is printed exactly between its end points, level and upright ones
    /// included, and a flip turns it about the centre of its box
    #[test]
    fn a_line_shape_is_printed_between_its_end_points() {
        let ends = |w: f32, h: f32, fh: bool, fv: bool| -> Vec<(f32, f32)> {
            let mut sp = box_page("line");
            sp.width_px = w;
            sp.height_px = h;
            sp.flip_h = fh;
            sp.flip_v = fv;
            let leaf = shapes_leaf(&[(sp, 20.0, 200.0)], Paper::default());
            let mut v: Vec<(f32, f32)> = leaf.rules.iter().flat_map(|r| [(r.x1_mm, r.y1_mm), (r.x2_mm, r.y2_mm)]).collect();
            v.extend(leaf.polys.iter().flat_map(|p| p.points.iter().copied()));
            v
        };
        let mm = 25.4 / 96.0;
        let level = ends(330.0, 0.0, false, false);
        let (lo, hi) = (level.iter().map(|p| p.0).fold(f32::MAX, f32::min), level.iter().map(|p| p.0).fold(f32::MIN, f32::max));
        assert!(level.iter().all(|p| (p.1 - level[0].1).abs() < 1e-4), "{level:?}");
        assert!((hi - lo - 330.0 * mm).abs() < 1e-3, "{level:?}");
        let upright = ends(0.0, 100.0, false, false);
        assert!(upright.iter().all(|p| (p.0 - upright[0].0).abs() < 1e-4), "{upright:?}");
        // A flip exchanges the corners the line joins
        let (a, b) = (ends(80.0, 40.0, false, false), ends(80.0, 40.0, false, true));
        let (ay, by) = (a.iter().map(|p| p.1).collect::<Vec<_>>(), b.iter().map(|p| p.1).collect::<Vec<_>>());
        assert!((ay[0] - by[1]).abs() < 1e-3 && (ay[1] - by[0]).abs() < 1e-3, "{a:?} {b:?}");
    }

    /// **画面と紙が同じ図形を知っている。** 片方だけが描ける種類があると、
    /// 見比べたときに食い違います(角丸がそれでした)
    #[test]
    fn the_screen_and_the_paper_know_the_same_shapes() {
        for kind in ["rect", "roundRect", "ellipse", "rightArrow", "diamond", "line"] {
            let leaf = shapes_leaf(&[(box_page(kind), 20.0, 200.0)], Paper::default());
            assert!(
                !leaf.polys.is_empty() || !leaf.rules.is_empty(),
                "紙が {kind} を描けていない"
            );
            assert!(!box_page(kind).to_svg().is_empty(), "画面が {kind} を描けていない");
        }
    }
}

#[cfg(test)]
mod shape_text_tests {
    use super::*;

    fn boxed(text: &str) -> (book::SheetShape, ShapeTextLayout) {
        let sp = book::SheetShape { kind: "rect".into(), ..Default::default() };
        let lay = shape_text_layout(&sp, text, 30.0, 25.0, 1.0);
        (sp, lay)
    }

    /// A long text wraps inside the box at words, each line knows where it starts in the text, and
    /// a position in the text and a point on the page find each other
    #[test]
    fn the_text_of_a_shape_wraps_at_words_and_positions_map_both_ways() {
        let text = "alpha beta gamma delta\nsecond";
        let (_, lay) = boxed(text);
        assert!(lay.lines.len() >= 3, "{:?}", lay.lines);
        assert!(lay.lines.iter().all(|l| !l.text.starts_with(char::is_alphabetic) || !l.text.starts_with(' ')));
        let joined: String = lay.lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join("");
        assert_eq!(joined.replace('\n', ""), text.replace('\n', ""));
        // every line starts where its text is in the whole text
        for l in &lay.lines {
            assert!(text[l.byte0..].starts_with(&l.text), "{l:?}");
        }
        let w = face_advance(None);
        for at in [0, 3, 6, text.len() - 2, text.len()] {
            let (k, x) = lay.caret(at, &w).unwrap();
            let back = lay.byte_at(k, x + 0.01, &w);
            assert_eq!(back, at, "{at} {k} {x}");
        }
        // lines go down by one line height
        assert!((lay.lines[1].base_mm - lay.lines[0].base_mm - lay.line_mm).abs() < 1e-3);
        assert_eq!(lay.line_at(lay.lines[1].base_mm - 1.0), 1);
    }

    /// Centred and right-aligned lines start where the paper starts them
    #[test]
    fn centred_and_right_aligned_lines_of_a_shape_start_in_place() {
        let mut sp = book::SheetShape { kind: "rect".into(), ..Default::default() };
        sp.text_fmt.align = book::HAlign::Center;
        let c = shape_text_layout(&sp, "ab", 30.0, 25.0, 1.0);
        sp.text_fmt.align = book::HAlign::Right;
        let r = shape_text_layout(&sp, "ab", 30.0, 25.0, 1.0);
        let l = shape_text_layout(&book::SheetShape::default(), "ab", 30.0, 25.0, 1.0);
        assert!(l.lines[0].x_mm < c.lines[0].x_mm && c.lines[0].x_mm < r.lines[0].x_mm);
        let (il, ir) = (2.54, 2.54);
        assert!((c.lines[0].x_mm - (il + (30.0 - il - ir - c.lines[0].w_mm) / 2.0)).abs() < 1e-3);
    }

    /// A line break inside a paragraph ends the line it stands on; the break is not drawn and
    /// has no width, and the caret stays in front of it at the end of the line
    #[test]
    fn a_line_break_inside_a_paragraph_ends_the_line() {
        let mut sp = book::SheetShape { kind: "rect".into(), ..Default::default() };
        let run = |t: &str| book::RichRun { text: t.into(), ..Default::default() };
        sp.set_paras(vec![book::ShapePara { runs: vec![run("ab\u{b}cd")], ..Default::default() }]);
        let text = sp.text.clone().unwrap();
        let lay = shape_text_layout(&sp, &text, 60.0, 40.0, 1.0);
        assert_eq!(lay.lines.len(), 2);
        assert_eq!(lay.lines[0].segs.iter().map(|s| s.text.as_str()).collect::<String>(), "ab");
        assert_eq!(lay.lines[1].byte0, 3);
        let w = face_advance(None);
        assert_eq!(lay.byte_at(0, 50.0, &w), 2, "a click past the end stays in front of the break");
        assert_eq!(lay.caret(2, &w).map(|c| c.0), Some(0));
        assert_eq!(lay.caret(3, &w).map(|c| c.0), Some(1));
    }

    /// Runs and paragraphs are laid out each in its own look: a larger run makes a taller line,
    /// a paragraph has its own alignment, and the caret places, the selection rectangles and the
    /// hit test follow the runs
    #[test]
    fn runs_and_paragraphs_of_a_shape_are_laid_out_each_in_its_own_look() {
        let mut sp = book::SheetShape { kind: "rect".into(), ..Default::default() };
        let run = |t: &str, pt: Option<f32>, bold: Option<bool>| book::RichRun { text: t.into(), size_pt: pt, bold, ..Default::default() };
        sp.set_paras(vec![
            book::ShapePara { runs: vec![run("ab", None, None), run("CD", Some(24.0), Some(true))], ..Default::default() },
            book::ShapePara { runs: vec![run("xy", None, None)], align: Some(book::HAlign::Right), ..Default::default() },
        ]);
        let text = sp.text.clone().unwrap();
        let lay = shape_text_layout(&sp, &text, 60.0, 40.0, 1.0);
        assert_eq!(lay.lines.len(), 2);
        let l0 = &lay.lines[0];
        assert_eq!(l0.segs.len(), 2);
        assert!(!l0.segs[0].look.bold && l0.segs[1].look.bold && l0.segs[1].look.size_pt == 24.0);
        assert_eq!(l0.segs[1].byte0, 2);
        let plain = shape_text_layout(&book::SheetShape::default(), "ab\nxy", 60.0, 40.0, 1.0);
        assert!(l0.h_mm > plain.lines[0].h_mm, "the larger run makes the line taller");
        // the second paragraph is right-aligned, the first is not
        assert!(lay.lines[1].x_mm > l0.x_mm + 10.0);
        // caret places and hit test over the runs
        let w = face_advance(None);
        for at in 0..=text.len() {
            let (k, x) = lay.caret(at, &w).unwrap();
            assert_eq!(lay.byte_at(k, x + 0.01, &w), at, "at {at}");
        }
        // the selection of "bC" is one rectangle that starts inside the first run and ends in the second
        let r = lay.range_rects(1, 3, &w);
        assert_eq!(r.len(), 1);
        assert!(r[0][0] > l0.segs[0].x_mm && r[0][0] + r[0][2] > l0.segs[1].x_mm);
        assert_eq!(lay.line_at(lay.lines[1].top_mm + 0.1), 1);
    }

    /// The pieces of a line stand where the advances of the faces they are drawn in put them:
    /// each piece starts where the one before it ends, a bold run is as wide as the bold face
    /// says, and the wrap, the caret and the hit test count the same numbers
    #[test]
    fn the_text_of_a_shape_is_measured_in_the_face_of_each_run() {
        let mut sp = book::SheetShape { kind: "rect".into(), ..Default::default() };
        let run = |t: &str, bold: Option<bool>| book::RichRun { text: t.into(), bold, ..Default::default() };
        sp.set_paras(vec![book::ShapePara { runs: vec![run("one ", None), run("two", Some(true)), run(" three", None)], ..Default::default() }]);
        let text = sp.text.clone().unwrap();
        let lay = shape_text_layout(&sp, &text, 100.0, 40.0, 1.0);
        let adv = face_advance(None);
        let l0 = &lay.lines[0];
        assert_eq!(l0.segs.len(), 3);
        for sg in &l0.segs {
            let w: f32 = sg.text.chars().map(|c| adv(&sg.look, c)).sum();
            assert!((sg.w_mm - w).abs() < 1e-3, "{sg:?} {w}");
        }
        for k in 1..3 {
            assert!((l0.segs[k].x_mm - (l0.segs[k - 1].x_mm + l0.segs[k - 1].w_mm)).abs() < 1e-3);
        }
        // Not the estimate of 0.55 em: the letters "i" and "w" differ in the face
        let est = shape_text_layout_with(&sp, &text, 100.0, 40.0, 1.0, &lay.approx());
        assert!((est.lines[0].w_mm - l0.w_mm).abs() > 0.05, "{} {}", est.lines[0].w_mm, l0.w_mm);
        // Caret and hit test follow the same numbers
        for at in 0..=text.len() {
            let (k, x) = lay.caret(at, &adv).unwrap();
            assert_eq!(lay.byte_at(k, x + 0.01, &adv), at, "at {at}");
        }
        // A wide face wraps earlier than a narrow one counted by the estimate would
        let long = "iiiiiiiiiiiiiiiiiiiiiiiiiiiiiiii iiiiiiiiiiiiiiiiiiiiiiiiiiiiiiii";
        let lay = shape_text_layout(&book::SheetShape::default(), long, 40.0, 40.0, 1.0);
        let est = shape_text_layout_with(&book::SheetShape::default(), long, 40.0, 40.0, 1.0, &lay.approx());
        assert!(lay.lines.len() < est.lines.len(), "{} {}", lay.lines.len(), est.lines.len());
    }

    /// The print draws a bold or italic run in the regular face when the list of faces holds no
    /// bold or italic one, so the run is measured in the regular face and the next run does not
    /// start inside it
    #[test]
    fn a_run_is_measured_in_the_face_the_print_draws_it_in() {
        let l = |bold: bool, italic: bool| book::RunLook { bold, italic, size_pt: 11.0, font: Some("Noto Serif CJK JP".into()), ..book::RunLook::of(&Default::default(), &Default::default()) };
        let fonts: Vec<String> = vec!["Noto Serif CJK JP".into()];
        let adv = face_advance_in(None, Some(&fonts));
        for c in "italic plain 下線".chars() {
            assert_eq!(adv(&l(false, true), c), adv(&l(false, false), c), "{c}");
            assert_eq!(adv(&l(true, false), c), adv(&l(false, false), c), "{c}");
        }
    }
}

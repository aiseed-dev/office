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

const ROW_MM: f32 = 7.0;

/// A length in points as the platform's Excel lays it on paper, in mm
/// ([`book::ColBasis::device_pt`]): whole points on the Mac, the value
/// itself on Windows.
fn kirisute_mm(pt: f32, basis: &book::ColBasis) -> f32 {
    basis.device_pt(pt) * 25.4 / 72.0
}

/// 行の高さ(mm)。**シートの既定を使います**(2026-08-30)。
///
/// 高さを言っていない行は、シートの `defaultRowHeight`(pt)に従います。
/// 前は 7.0mm の決め打ちに落ちていて、国税庁の酒税の表(13.2pt = 4.7mm)
/// では**5割高く**なり、1枚に入る行が減って紙が倍に増えていました。
///
/// The height goes through [`kirisute_mm`]: whole points when the workbook
/// was read the Mac way, the value itself when read the Windows way.
fn gyou_mm(grid: &Grid, r: u32, basis: &book::ColBasis) -> f32 {
    grid.row_height
        .get(&r)
        .copied()
        .or(grid.default_row_height)
        // As Windows Excel prints the row (`ColBasis::print_row_pt`)
        .map(|pt| kirisute_mm(basis.print_row_pt(pt), basis))
        .unwrap_or(ROW_MM)
}
/// **書体が読めないときの行送り**(1em あたり)。
///
/// 書体が `hhea` を持っていれば、そちらを使います([`Habakei::okuri_em`])。
const OKURI_KITEI: f32 = 1.2;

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
const MASU_OKURI_SITAJI_PT: f32 = 4.0;

/// **セルの中の、行と行の間隔(mm)。** 書体の行の高さ(`okuri_mm`)と
/// 「字の大きさ + [`MASU_OKURI_SITAJI_PT`]」の、広い方です。
///
/// **Windows Excel** steps the lines of the ＭＳ fonts (box height 1.292 em or
/// less) by the size plus 10 dots of 600 dpi (1.2pt), whatever the font's own
/// height is: 6pt gives 7.2pt, 9pt 10.2pt, 10pt 11.16pt, 11pt 12.24pt
/// (Windows Excel, Microsoft 365, Windows 11 VM, 2026-12-16, measured on the
/// MHLW and Hino PDFs of the corpus). A taller font keeps its own height.
pub fn masu_hiraki_mm(okuri_mm: f32, pt: f32, windows: bool, scale: f32) -> f32 {
    if windows && okuri_mm <= 1.3 * pt * 25.4 / 72.0 {
        // The step is made at 100% and then scaled (9pt at 79%: 10.2 * 0.79)
        return (((pt / scale) * 600.0 / 72.0).round() + 10.0) * 25.4 / 600.0 * scale;
    }
    okuri_mm.max((pt + MASU_OKURI_SITAJI_PT) * 25.4 / 72.0)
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
const SAGARI_KITEI: f32 = 0.12;

/// **セルの内側の余白(片側 mm)。**
///
/// Excel は字をセルの縁から 2 画素あけます(96dpi で 0.53mm)。列幅に入って
/// いる 5 画素の内訳が「左右2画素ずつ + 罫線1画素」なので、字が使えるのは
/// 幅から 4 画素を引いた分です。
///
/// 前は片側 1.5mm(合わせて 3.0mm)を引いていました。総務省の給与所得の
/// 表では、8桁の数が入るはずのセルで 3mm 足りず `#####` になっていました
/// (2026-08-31)。
const MASU_PAD_MM: f32 = 2.0 * 25.4 / 96.0;
/// The grid line takes a pixel of the width a wrapped text gets, beside the
/// padding (Excel keeps 5 pixels out of a column: `book::row_fit`)
const WRAP_GRID_MM: f32 = 25.4 / 96.0;

/// **半角の書体の名前に付ける印**(2026-08-31 発注者)。
///
/// ＭＳ Ｐ明朝のように、漢字と半角で設計の違う書体があります。書体の並びに
/// 「漢字の分」と「半角の分」の2本を入れ、後者の名前の末尾にこの印を
/// 付けて見分けます。名前に出てこない字を選んであります。
pub const HANKAKU_SIRUSI: char = '\u{1}';

/// The name, in the list of fonts, of the face that sets the letters of a shape that the face of
/// their run lacks. Without it they take the first face
pub const SHAPE_FACE: char = '\u{2}';

/// **書体の変わり目で、続きを切り分けます。**
///
/// 返るのは (書体の番号, その続き) の並びです。ＭＳ Ｐ明朝のように漢字と
/// 半角で書体が変わるとき、1回の描きに混ぜられないので分けます
/// (2026-08-31 発注者)。
fn wakeru(t: &str, fno: impl Fn(char) -> u8) -> Vec<(u8, String)> {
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
            col_print_mm(&setup.col_basis, grid.col_haba_mm(c, &setup.col_basis), 1.0)
        })
        .sum();
    let total_h: f32 = (r0..r1)
        .filter(|r| !grid.row_hidden.contains(r))
        .map(|r| gyou_mm(grid, r, &setup.col_basis))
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
                .map(|c| col_print_mm(&setup.col_basis, grid.col_haba_mm(c, &setup.col_basis), k))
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
    let (ext_rows, ext_cols) = grid.print_extent();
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
        let pt = |mm: f32| kirisute_mm(mm * 72.0 / 25.4, &setup.col_basis);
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
        let cw = col_print_mm(&setup.col_basis, grid.col_haba_mm(c, &setup.col_basis), scale);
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
        let rh = gyou_mm(grid, r, &setup.col_basis) * scale;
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
        let key = (font.to_string(), c);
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
            (upem > 0.0).then_some(a as f32 / upem)
        });
        widths.lock().ok()?.insert(key, v);
        v
    }
    book::cell_wrap::set_measure(em);
    // The step of the lines of a font that Excel's row heights were not measured for
    book::cell_wrap::set_line_pitch(|font, pt, windows| {
        let name = if font.is_empty() { None } else { Some(font) };
        let okuri = okuri_em_na(name).unwrap_or(OKURI_KITEI) * pt * 25.4 / 72.0;
        let step = masu_hiraki_mm(okuri, pt, windows, 1.0);
        Some((okuri * 72.0 / 25.4, step * 72.0 / 25.4))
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
    if grid.header.is_none() && grid.footer.is_none() {
        return;
    }
    {
        // **The book's default font size, in black** (ECMA-376 Part 1,
        // 18.3.1.46 has `&size` codes but no size for text without one, so
        // Excel's is taken: Excel 16.0.20430 on Windows 11 set an xlsx's
        // header and footer in its 11pt default font, 2026-10-13)
        let pt = if default_pt > 0.0 { default_pt } else { book::DEFAULT_CELL_PT };
        let em = pt * 25.4 / 72.0;
        // The width of a text, full-width letters 1em and others 0.5em
        let est = |s: &str, pt: f32| -> f32 {
            s.chars()
                .map(|c| if (c as u32) < 0x2E80 { 0.5 } else { 1.0 })
                .sum::<f32>() * pt * 25.4 / 72.0
        };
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
            let width = |runs: &[HfRun]| -> f32 { runs.iter().map(|r| est(&r.text, r.pt.unwrap_or(pt))).sum() };
            let draw = |ink: &mut Ink<'_>, runs: &[HfRun], mut x: f32, y: f32| {
                for r in runs {
                    let size = r.pt.unwrap_or(pt);
                    let w = est(&r.text, size);
                    ink.text_kazari(&r.text, size, x, y, HF_INK, r.bold, 0, w, r.underline, r.strike, 0.0, r.italic);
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
            if let Some(h) = &grid.header {
                put3(ink, h, paper.height_mm - hm - 1.236 * em);
            }
            if let Some(f) = &grid.footer {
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
        self.text_kazari(t, pt, x, y, rgb, bold, font, w, false, false, 0.0, false);
    }

    /// **飾りつき。** 下線と取り消し線は書き手が持っているのに、表計算から
    /// は渡していませんでした(2026-08-31 発注者)。幅は下線を引く長さに
    /// 使うので、**描く書体で測った値**を渡します。
    /// `rotation` は傾き(度。左回り)で、0 は水平です
    #[allow(clippy::too_many_arguments)]
    fn text_kazari(&mut self, t: &str, pt: f32, x: f32, y: f32, rgb: (f32, f32, f32),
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
    fn michi(&mut self, mut m: pdfw::Michi) {
        if !m.suji.is_empty() {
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
    /// 書体ごとの字の幅([`Habakei`])。`fonts` と同じ番号で並びます
    haba: Habakei,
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
const MS_ONAJI_TAKASA: &[(&str, &str)] = &[
    ("ＭＳ Ｐ明朝", "ＭＳ 明朝"),
    ("MS PMincho", "MS Mincho"),
    ("ＭＳ Ｐゴシック", "ＭＳ ゴシック"),
    ("MS PGothic", "MS Gothic"),
    ("ＭＳ UI ゴシック", "ＭＳ ゴシック"),
    ("MS UI Gothic", "MS Gothic"),
];

/// **書体の名前から、1行の高さ(em)を引きます。**
///
/// [`typeset::font::okuri_em`] を呼びますが、ＭＳ の「Ｐ」つきの名前は
/// [`MS_ONAJI_TAKASA`] で「Ｐ」の無い名前に読み替えてから渡します。
/// 組版が持っている表には「Ｐ」の無い名前しか無く、「Ｐ」つきの名前は
/// 表を外れて、この機械の置き替え先(梅明朝など)の寸法 1.0em に
/// 落ちていました。集めた xlsx の 43 枚がＭＳ ＰゴシックかＭＳ Ｐ明朝
/// なので、セルの中の行の間隔がそのぶん詰まっていました(2026-09-09)。
fn okuri_em_na(na: Option<&str>) -> Option<f32> {
    let na = na?;
    let tsumeta = na.split_whitespace().collect::<String>();
    let yomikae = MS_ONAJI_TAKASA
        .iter()
        .find(|(p, _)| p.split_whitespace().collect::<String>() == tsumeta)
        .map(|(_, m)| *m);
    typeset::font::okuri_em(Some(yomikae.unwrap_or(na)))
}

/// The line step of a cell font in em (its ascent plus descent), the value the paper
/// steps the lines of a cell by; the screen uses the same value.
pub fn font_okuri_em(name: Option<&str>) -> f32 {
    okuri_em_na(name).unwrap_or(OKURI_KITEI)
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
struct Habakei {
    /// 書体ごとの (字 → 1em あたりの幅)。表に無い字は見積りに落ちます
    hyou: Vec<std::collections::HashMap<char, f32>>,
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
    okuri: Vec<f32>,
    /// **書体ごとの下がり(1em あたり)。** `hhea` の `-descender` です。
    ///
    /// 下揃えのセルで、字の足がセルの底に着く量です。前は書体に関わらず
    /// 2.0mm の決め打ちでした(2026-08-31)。8pt の字なら本当は 0.34mm
    /// ほどなので、6倍ちかく浮いていました
    sagari: Vec<f32>,
}

impl Habakei {
    /// 書体の中身と、その表に出てくる字から作ります
    /// `na` は**原本の書体の名前**の並び(`data` と同じ順)。行送りは
    /// この名前で引きます — 置き替え先の寸法とは違うためです
    fn new(data: &[Vec<u8>], na: &[String], ji: &std::collections::BTreeSet<char>) -> Self {
        let hyou = data
            .iter()
            .map(|d| {
                let mut m = std::collections::HashMap::new();
                if let Ok(face) = ttf_parser::Face::parse(d, 0) {
                    let em = face.units_per_em() as f32;
                    if em > 0.0 {
                        for &c in ji {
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
        // docx の道([`typeset::font::okuri_em`])と同じ1本にします。
        // 表に無ければ、この機械にある置き替え先そのものから出します
        // (LibreOffice も実物の書体から取ります — `editeng` の
        // `FormatterFontMetric`)
        let okuri = data
            .iter()
            .enumerate()
            .map(|(i, d)| {
                if let Some(em) = okuri_em_na(na.get(i).map(|s| s.as_str())) {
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
                    .unwrap_or(OKURI_KITEI)
            })
            .collect();
        let sagari = data
            .iter()
            .map(|d| {
                ttf_parser::Face::parse(d, 0)
                    .ok()
                    .filter(|f| f.units_per_em() > 0)
                    .map(|f| -f32::from(f.descender()) / f.units_per_em() as f32)
                    .filter(|v| *v >= 0.0 && *v < 0.5)
                    .unwrap_or(SAGARI_KITEI)
            })
            .collect();
        Habakei { hyou, okuri, sagari }
    }

    /// **その書体の下がり(mm)。** 読めない書体は [`SAGARI_KITEI`]
    fn sagari_mm(&self, fno: usize, pt: f32) -> f32 {
        self.sagari.get(fno).copied().unwrap_or(SAGARI_KITEI) * pt * 25.4 / 72.0
    }

    /// **その書体の行送り(1em あたり)。** 読めない書体は [`OKURI_KITEI`]
    fn okuri_em(&self, fno: usize) -> f32 {
        self.okuri.get(fno).copied().unwrap_or(OKURI_KITEI)
    }

    /// 1行ぶんの送り(mm)。**その行に出てくる書体の、いちばん大きいもの**
    fn okuri_mm(&self, fno: usize, pt: f32) -> f32 {
        self.okuri_em(fno) * pt * 25.4 / 72.0
    }

    /// Whether the face has a glyph for the letter (among those the book uses)
    fn has(&self, fno: usize, ch: char) -> bool {
        self.hyou.get(fno).is_some_and(|m| m.contains_key(&ch))
    }

    /// Width of one letter (mm). Without a table entry: 0.55 em for ASCII, 1 em for the others
    fn ji_mm(&self, fno: usize, ch: char, pt: f32) -> f32 {
        let em = self
            .hyou
            .get(fno)
            .and_then(|m| m.get(&ch).copied())
            .unwrap_or(if ch.is_ascii() { 0.55 } else { 1.0 });
        em * pt * 25.4 / 72.0
    }

    /// 続きの幅(mm)
    fn mm(&self, fno: usize, t: &str, pt: f32) -> f32 {
        t.chars().map(|c| self.ji_mm(fno, c, pt)).sum()
    }
}

impl Board {
    /// 1枚目の紙を敷いた紙束を作ります
    fn new(paper: Paper) -> Self {
        Board {
            leaves: vec![leaf(paper)],
            fonts: Vec::new(),
            haba: Habakei::default(),
            want_cells: Default::default(),
            want_shapes: Default::default(),
            want_text: Default::default(),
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

    /// `first` 枚目から後ろで、**何も描かれていない紙**を捨てます。
    /// 1枚も残らないときは1枚だけ残します(シートが空でも紙は1枚出す)。
    fn shirogami_wo_nozoku(&mut self, first: usize) {
        let nakami = |l: &pdfw::Leaf| {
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
        let nokoru = self.leaves[first..].iter().filter(|l| nakami(l)).count();
        if nokoru == 0 {
            self.leaves.truncate(first + 1);
            return;
        }
        let mut i = first;
        while i < self.leaves.len() {
            if nakami(&self.leaves[i]) {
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
/// いけばいい」)。形を作るのは表を刷るときと同じ [`zukei`] なので、
/// ここで見た形は紙に出る形と同じです。
/// **ページに貼り付く図形を、組み上がった紙面へ足す。**
///
/// `y_mm` は紙の**上から**の mm(文書の図形はそう持ちます)。紙面は下からの
/// mm なので、ここで裏返します。
pub(crate) fn doc_shapes(leaf: &mut pdfw::Leaf, shapes: &[typeset::DocShape], h_mm: f32, fonts: &[String]) {
    let mut l1 = Ink { leaf, z: 0, clip: None };
    for sp in shapes {
        l1.z = sp.z;
        // `zukei` は図形自身のずらしを足すので、写しで 0 にしてから渡します
        let mut look = sp.look.clone();
        look.dx_px = 0.0;
        look.dy_px = 0.0;
        look.width_px = sp.w_mm * 96.0 / 25.4;
        look.height_px = sp.h_mm * 96.0 / 25.4;
        zukei(&mut l1, &look, sp.x_mm, h_mm - sp.y_mm, 1.0, fonts);
    }
}

pub fn shapes_leaf(shapes: &[(book::SheetShape, f32, f32)], paper: Paper) -> pdfw::Leaf {
    let mut board = Board::new(paper);
    {
        let mut l1 = board.ink(0);
        for (sp, x_mm, y_mm) in shapes {
            zukei(&mut l1, sp, *x_mm, *y_mm, 1.0, &[]);
        }
    }
    board.leaves.remove(0)
}

/// The text of one shape alone, as the paper draws it (turned with the shape, or running down),
/// on a square page with the middle of the shape in its middle: the page and its side in mm.
/// `fonts` are the names of the faces the page is drawn with
pub fn shape_text_leaf(sp: &book::SheetShape, fonts: &[String]) -> (pdfw::Leaf, f32) {
    let mm = 25.4 / 96.0;
    let (w, h) = (sp.width_px * mm, sp.height_px * mm);
    let side = (w * w + h * h).sqrt() + 2.0;
    let mut board = Board::new(Paper { width_mm: side, height_mm: side, ..Paper::default() });
    {
        let mut l1 = board.ink(0);
        let (x, y_top) = ((side - w) / 2.0, (side + h) / 2.0);
        shape_letters(&mut l1, sp, (x, y_top), (w, h), 1.0, fonts);
        turn_pieces(&mut l1, 0, (side / 2.0, side / 2.0), sp.rot);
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
    sheet_leaves_haba(grid, paper, setup, fonts, &data)
}

/// 書体の中身つき。幅を測るのに使います
fn sheet_leaves_haba(
    grid: &Grid,
    paper: Paper,
    setup: &PrintSetup,
    fonts: &[String],
    data: &[Vec<u8>],
) -> Result<Vec<pdfw::Leaf>, String> {
    // A large-table sheet is drawn as ordinary cells
    if grid.data.is_some() {
        return sheet_leaves_haba(&grid.expanded(), paper, setup, fonts, data);
    }
    let mut board = Board::new(paper);
    board.fonts = fonts.to_vec();
    board.haba = Habakei::new(data, fonts, &deru_ji(grid));
    let (pages, _clipped, margins) = draw_sheet(&mut board, grid, paper, setup, true);
    let total = pages.len();
    draw_header_footer(&mut board, grid, paper, pages, margins, 0, total, setup.default_pt);
    Ok(board.leaves)
}

/// **その表に出てくる字を全部集めます。** 字送りの表を作る材料です。
///
/// セルの値・数式の結果・ヘッダーとフッターの文言まで見ます。ここに
/// 漏れた字は 0.55em の見積りに落ちるだけなので、静かに間違えます
fn deru_ji(grid: &Grid) -> std::collections::BTreeSet<char> {
    let mut ji: std::collections::BTreeSet<char> = std::collections::BTreeSet::new();
    for c in grid.cells.values() {
        ji.extend(c.value.display().chars());
        // What a number format makes of the value: the colons of a time, the
        // slash of a date or a fraction, the letters of an exponent. These
        // fell to the 0.55em estimate, and a time that fits its column
        // (12:59:02 in 17mm) was shown as ### (2026-10-17)
        if let Some(code) = &c.fmt.number_format {
            ji.extend(book::format_value(&c.value, Some(code), false).chars());
        }
        if let Some(f) = &c.formula {
            ji.extend(f.chars());
        }
    }
    for rs in grid.rich_runs.values() {
        for r in rs {
            ji.extend(r.text.chars());
        }
    }
    let hf = [&grid.header, &grid.footer, &grid.header_even, &grid.footer_even,
              &grid.header_first, &grid.footer_first];
    for s in hf.into_iter().flatten() {
        ji.extend(s.chars());
    }
    // 書式が作る字(桁区切り・記号・`#`)は値に出ないので足しておきます
    ji.extend("0123456789.,-+#()%¥$△▲ ".chars());
    ji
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
fn gara_iro(na: &str, mae: (f32, f32, f32), ji: (f32, f32, f32)) -> (f32, f32, f32) {
    let koki = match na {
        "solid" => 0x80,
        "darkGray" | "darkTrellis" => 0x60,
        "darkDown" | "darkGrid" | "darkHorizontal" | "darkUp" | "darkVertical"
        | "mediumGray" => 0x40,
        "lightGrid" => 0x38,
        "lightTrellis" => 0x30,
        "lightDown" | "lightGray" | "lightHorizontal" | "lightUp" | "lightVertical" => 0x20,
        "gray125" => 0x10,
        "gray0625" => 0x08,
        _ => return mae,
    };
    let k = koki as f32 / 128.0;
    (
        ji.0 + (mae.0 - ji.0) * k,
        ji.1 + (mae.1 - ji.1) * k,
        ji.2 + (mae.2 - ji.2) * k,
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
fn gradation_iro(g: &book::Gradient) -> Option<(f32, f32, f32)> {
    let mut tome = g.stops.iter().filter_map(|(_, c)| hex_rgb(c));
    let a = tome.next()?;
    match tome.next() {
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
        if grid.col_hidden.contains(&c) { 0.0 } else { col_print_mm(basis, grid.col_haba_mm(c, basis), scale) }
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
        if let Some(c) = gradation_iro(g) {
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
/// [`crate::raster::egaku`], the same wedges the PDF has, because gpui has only a linear brush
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
    board.haba = Habakei::new(std::slice::from_ref(&font_data.to_vec()), &[], &deru_ji(grid));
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
    board.haba = Habakei::new(std::slice::from_ref(&font_data.to_vec()), &[], &deru_ji(grid));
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
    let mut ji = std::collections::BTreeSet::new();
    for (grid, _, _) in sheets {
        ji.extend(deru_ji(grid));
    }
    let data0: Vec<Vec<u8>> = fonts.iter().map(|(_, d)| d.clone()).collect();
    let na0: Vec<String> = fonts.iter().map(|(n, _)| n.clone()).collect();
    board.haba = Habakei::new(&data0, &na0, &ji);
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
    grid: &Grid, setup: &PrintSetup, fonts: &[String], haba: &Habakei, rows: u32, cols: u32,
) -> u32 {
    let width = |c: u32| -> f32 {
        if grid.col_hidden.contains(&c) {
            return 0.0;
        }
        col_print_mm(&setup.col_basis, grid.col_haba_mm(c, &setup.col_basis), 1.0)
    };
    let filled = |r: u32, c: u32| {
        grid.cells.get(&book::Pos::new(r, c)).is_some_and(|x| !x.value.is_empty() || x.formula.is_some())
    };
    let default_pt = if setup.default_pt > 0.0 { setup.default_pt } else { book::DEFAULT_CELL_PT };
    let mut end = cols;
    for (p, cell) in &grid.cells {
        let Value::Text(t) = &cell.value else { continue };
        if p.row >= rows || p.col >= cols || cell.fmt.wrap || matches!(cell.fmt.align, HAlign::Justify | HAlign::Distribute) || t.is_empty() || t.contains('\n') {
            continue;
        }
        if grid.row_hidden.contains(&p.row) || grid.col_hidden.contains(&p.col) || filled(p.row, p.col + 1) {
            continue;
        }
        let fno = fonts.iter().position(|x| Some(x.as_str()) == cell.fmt.font.as_deref()).unwrap_or(0);
        let han = fonts.iter().position(|x| *x == format!("{}{HANKAKU_SIRUSI}", fonts[fno])).unwrap_or(fno);
        let pt = cell.fmt.size_c.map_or(default_pt, |c| c as f32 / 100.0);
        let need: f32 = t
            .chars()
            .map(|ch| haba.ji_mm(if ch.is_ascii() { han } else { fno }, ch, pt))
            .sum::<f32>()
            + 2.0 * MASU_PAD_MM;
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

fn draw_sheet(
    board: &mut Board,
    grid: &Grid,
    paper: Paper,
    setup: &PrintSetup,
    carry: bool,
) -> (std::ops::Range<usize>, u32, Margins) {
    // 埋める書体の名前の並び。セルの名指しをこれで番号に直します
    let fonts = board.fonts.clone();
    let board_haba = board.haba.clone();
    let want_text = board.want_text.clone();
    let (mut ext_rows, mut ext_cols) = grid.print_extent();
    if setup.as_libreoffice {
        ext_cols = overflow_cols(grid, setup, &fonts, &board_haba, ext_rows, ext_cols);
    }
    // **図形の置き場まで紙を伸ばします。** 中身のあるセルより下に置いた図は、
    // 伸ばさないと最後の行の所へ寄ってしまい、図が全部重なります
    // (2026-08-27 に図を紙で見て気づきました)
    //
    // **The columns a shape covers are printed too**, as for a picture below
    // (Excel prints the area that holds objects): a shape that runs past the last
    // column with a cell goes on to the next page of columns instead of being cut off
    // by the paper's edge
    let cols_under = |at_col: u32, from_mm: f32, width_mm: f32| -> u32 {
        let mut right = from_mm + width_mm;
        let mut c = at_col;
        loop {
            let w = if grid.col_hidden.contains(&c) {
                0.0
            } else {
                grid.col_haba_mm(c, &setup.col_basis) * setup.col_basis.col_print
            };
            right -= w;
            if right <= 0.01 || c >= 16383 {
                break;
            }
            c += 1;
        }
        c + 1
    };
    for sp in grid.shapes.iter().chain(grid.shapes_new.iter()) {
        let mm = 25.4 / 96.0;
        let shita = sp.at.row + ((sp.dy_px + sp.height_px) * mm / ROW_MM).ceil() as u32 + 1;
        ext_rows = ext_rows.max(shita);
        ext_cols = ext_cols.max(cols_under(sp.at.col, sp.dx_px * mm, sp.width_px * mm));
    }
    // **So does a picture, and over the columns it covers** (Excel 16.0.20527,
    // 2026-11-04): the page of a photo ledger holds a picture 480pt wide from
    // column A, and Excel prints the columns under it, so that the part in
    // the column that does not fit the page goes on a page of its own.
    // Rows are counted as for a shape above
    for im in grid.images.iter().chain(grid.images_new.iter()) {
        let mm = 25.4 / 96.0;
        let shita = im.at.row + ((im.dy_px + im.height_px) * mm / ROW_MM).ceil() as u32 + 1;
        ext_rows = ext_rows.max(shita);
        ext_cols = ext_cols.max(cols_under(im.at.col, im.dx_px * mm, im.width_px * mm));
    }
    // 印刷範囲があればそこだけ(行も列も)。**複数あれば域ごとに刷る**
    let areas: Vec<(u32, u32, u32, u32)> = if setup.areas.is_empty() {
        vec![(0, ext_rows, 0, ext_cols)]
    } else {
        setup.areas.iter().map(|ab| area_within(ab, ext_rows, ext_cols)).collect()
    };
    // 縮尺は**シートに1つ**(Excel も同じ)。域ごとに変えると同じ表が
    // 域によって違う大きさで刷られて帳票にならない。全部の域を覆う枠で測る
    let (r0, r1, c0, c1) = (
        areas.iter().map(|a| a.0).min().unwrap_or(0),
        areas.iter().map(|a| a.1).max().unwrap_or(ext_rows),
        areas.iter().map(|a| a.2).min().unwrap_or(0),
        areas.iter().map(|a| a.3).max().unwrap_or(ext_cols),
    );
    // Margins go through the same rounding as rows (whole points on the Mac)
    let (ml, mr, mt, mb) = {
        let (l, r, t, b) = setup.margins_mm.unwrap_or((
            paper.margin_mm, paper.margin_mm, paper.margin_mm, paper.margin_mm));
        let pt = |mm: f32| kirisute_mm(mm * 72.0 / 25.4, &setup.col_basis);
        (pt(l), pt(r), pt(t), pt(b))
    };
    // 拡大縮小印刷(pageSetup scale)。列幅・行高・文字を同じ倍で。
    // **紙 N 枚に収める指定があれば、そちらが勝つ**(Excel と同じ)
    let scale = fit_scale(grid, paper, setup, (r0, r1, c0, c1), (ml, mr, mt, mb))
        .unwrap_or_else(|| grid.print_scale.unwrap_or(100).clamp(10, 400) as f32 / 100.0);
    // 文書の1枚目(もう作ってあればそれを使い、無ければ足す)
    let first = if carry {
        board.len() - 1
    } else {
        board.add_page(paper)
    };
    // いま描いている紙(ヘッダー/フッターは総頁が決まってから描く)
    let mut cur = first;

    // 列の幅と左端(文書の指定に従う)。印刷範囲の左端が原点。
    // グループ化で畳んだ列は幅ゼロ(画面と同じく出さない)
    let ncols = (c1 - c0).max(1);
    let col_mm: Vec<f32> = (c0..c0 + ncols)
        .map(|c| {
            if grid.col_hidden.contains(&c) {
                return 0.0;
            }
            col_print_mm(&setup.col_basis, grid.col_haba_mm(c, &setup.col_basis), scale)
        })
        .collect();
    let mut col_x = vec![0.0f32];
    for w in &col_mm {
        col_x.push(col_x.last().unwrap() + w);
    }
    // 横方向のページ送り: 紙の幅に入る所で列を束に割る(Excel の既定と同じ
    // 「縦 → 横」の順で刷る = 束ごとに全行を出してから次の束へ)。
    // 1列が紙より広いときは、その1列だけで束にする(割りようが無い)
    let usable_w = paper.width_mm - ml - mr;
    // 各ページの左で繰り返すタイトル列。行と違い、**列は幅の割り付けにも効く** —
    // 繰り返す列のぶんだけ本体に使える幅が減る(Excel と同じ)。
    // col_mm は c0 起点で並べてあるので、範囲の外の列は添字が無い = 繰り返さない
    let title_cols: Vec<u32> = grid
        .print_title_cols
        .map(|(a, b)| (a..=b).filter(|c| *c >= c0 && *c < c1).collect())
        .unwrap_or_default();
    // 本数 0 で呼ぶと「繰り返す分だけ」が返る = その幅が本体から減る
    let repeat_w = |start: u32| -> f32 {
        band_cols(&title_cols, start, 0).iter().map(|t| col_mm[(t - c0) as usize]).sum()
    };
    // **刷る単位の一覧**: (行の始まり, 行の終わり, 束の左端の列, 本数)。
    // 域ごとに列を束へ割る = 域が変わっても束が変わっても新しい紙になる
    let mut bands: Vec<(u32, u32, u32, u32)> = Vec::new();
    for &(ar0, ar1, ac0, ac1) in &areas {
        let mut start = ac0;
        let mut w = 0.0f32;
        for c in ac0..ac1 {
            let cw = col_mm[(c - c0) as usize];
            // 繰り返すタイトル列のぶんだけ、本体に使える幅は狭い
            let avail = usable_w - repeat_w(start);
            // 縦の改ページ(colBreaks: この列から新しい紙)でも束を割る
            if w > 0.0 && (col_break(grid, c) || w + cw > avail + 0.1) {
                bands.push((ar0, ar1, start, c - start));
                start = c;
                w = 0.0;
            }
            w += cw;
        }
        bands.push((ar0, ar1, start, ac1 - start));
    }
    // **1列だけで紙をはみ出す列**は割れないので、そこだけは切れる。
    // 呼ぶ側へはその本数を返す(0 なら全部が紙に載った)
    let clipped = (0..ncols)
        .filter(|i| col_mm[*i as usize] > usable_w + 0.1)
        .count() as u32;

    // 行の高さ(pt → mm)。指定のない行は既定。畳んだ行は高さゼロ=出さない
    let row_mm = |r: u32| -> f32 {
        if grid.row_hidden.contains(&r) {
            return 0.0;
        }
        gyou_mm(grid, r, &setup.col_basis) * scale
    };
    let usable = paper.height_mm - mt - mb;

    // 条件付き書式の下ごしらえ(重複・上位N・平均は範囲の統計が要る)
    let cond_prep: Vec<(book::CondRule, book::CondAux)> =
        grid.cond.iter().map(|r| (r.clone(), r.aux(grid))).collect();

    // 各ページの頭で繰り返すタイトル行(自分のいる範囲の外は繰り返さない)
    let title_rows: Vec<u32> = grid
        .print_title_rows
        .map(|(a, b)| (a..=b).filter(|r| *r < r1).collect())
        .unwrap_or_default();

    // 1行を紙に描く(セルの塗り・罫線・値、印刷の枠線・行番号)。
    // **列は連続とは限らない** — `cols` はこの紙に左から出す列の並びで、
    // タイトル列を繰り返す紙では左端に飛び地(A 列など)が入る。
    // col_x / col_mm はその並びに揃えて渡すこと(col_x は本数+1)
    #[allow(clippy::too_many_arguments)]
    fn draw_row(
        grid: &Grid,
        ink: &mut Ink<'_>,
        r: u32,
        y_top: f32,
        rh: f32,
        ml: f32,
        cols: &[u32],
        col_x: &[f32],
        col_mm: &[f32],
        scale: f32,
        cond_prep: &[(book::CondRule, book::CondAux)],
        date1904: bool,
        // 埋める書体の名前の並び。セルの名指しを番号に直します(2026-08-31)
        fonts: &[String],
        // 書体ごとの字の幅。**描く書体で測ります**(2026-08-31)
        haba: &Habakei,
        // 数字1文字の幅(画素)。列幅をミリに直すのに要ります
        col_basis: book::ColBasis,
        // 大きさを言っていないセルの字の大きさ(pt)
        default_pt: f32,
        // Stretches of text whose place is wanted ([`WantText`])
        want_text: &WantText,
        // The theme colours, for the tables' styles
        theme: &[String],
        // The workbook's default font's name ("" when it names none)
        default_font: &str,
        // LibreOffice's rules where they differ from Excel's
        as_libreoffice: bool,
    ) {
        // A cell of a table may hold nothing and still take the table's look
        let empty = book::Cell::default();
        let ncols = cols.len();
        // 印刷の枠線(printOptions gridLines)。薄い灰で先に敷く
        if grid.print_gridlines {
            let w_total = col_x[ncols];
            // LibreOffice prints them black, a 0.1pt hairline
            // (`ScPrintFunc`: `aGridColor( COL_BLACK )`)
            let (gw, gc) = if as_libreoffice { (0.1 * 25.4 / 72.0, (0.0, 0.0, 0.0)) } else { (0.1, GRID_GREY) };
            for (x1, y1, x2, y2) in [
                (ml, y_top, ml + w_total, y_top),
                (ml, y_top - rh, ml + w_total, y_top - rh),
            ] {
                ink.line(x1, y1, x2, y2, gw, gc);
            }
            for &x in col_x.iter().take(ncols + 1) {
                ink.line(ml + x, y_top, ml + x, y_top - rh, gw, gc);
            }
        }
        // 行番号(printOptions headings)。左の余白に小さく
        // **行番号もセルと同じ字**です(2026-08-27 発注者)。置き場が余白と
        // いうだけで、特別扱いはしません
        if grid.print_headings {
            ink.text(&(r + 1).to_string(), 6.5, ml - 7.0, y_top - rh + 2.0, HEAD_GREY, false);
        }
        // (column, left edge, width, text running on from the page before).
        // A cell left of this page whose text runs into it comes first: Excel
        // prints the rest of such text from the page's left edge
        let mut slots: Vec<(u32, f32, f32, bool)> = Vec::new();
        let run_on = run_on_cell(grid, r, cols, col_x, ml, scale, &col_basis);
        if let Some((slot, _)) = run_on {
            slots.push(slot);
        }
        slots.extend(cols.iter().enumerate().map(|(i, &c)| (c, ml + col_x[i], col_mm[i], false)));
        // Text is cut at the right edge of the columns this page prints, as
        // Excel cuts it; it was drawn off the paper (2026-10-16, the invoice
        // title of Excel's gallery)
        let page_clip = [ml, -1000.0, col_x[ncols], 3000.0];
        for &(c, x, cw, ghost) in &slots {
            let p = book::Pos::new(r, c);
            ink.clip = Some(match (ghost, run_on) {
                (true, Some((_, cut))) => cut,
                _ => page_clip,
            });
            if cw <= 0.0 {
                continue; // 畳んだ列(幅ゼロ)は中身も描かない
            }
            // **A table's built-in style** (`book::table_style`): under the
            // cell's own fill, font colour and borders, and under conditional
            // formatting, as Excel lays them
            let tl = book::table_style::look_at(&grid.tables, theme, p);
            // A place with no cell has the look of its row or column, if they have one
            let line_cell;
            let cell = match grid.cells.get(&p) {
                Some(c) => c,
                None => match grid.line_fmt(p) {
                    Some(f) => {
                        line_cell = book::Cell { fmt: f.clone(), ..Default::default() };
                        &line_cell
                    }
                    None if tl.is_some() => &empty,
                    None => continue,
                },
            };
            let mut tfmt = cell.fmt.clone();
            if let Some(tl) = &tl {
                tl.apply(&mut tfmt);
            }

            // 塗りと文字色。**条件付き書式の当てはめは typeset::look の1本** —
            // 画面(calc/src/view.rs)も同じ関数を通るので、答えは必ず揃う。
            // ここは決まった答えを紙の形に写すだけ
            let ck = typeset::look::resolve_cond(cond_prep, p, &cell.value);
            let fill = ck.fill.clone().or_else(|| tfmt.fill.clone());
            let colour = ck.color.clone().or_else(|| tfmt.color.clone());
            // **None は「触らない」**(セル自身の書式のまま)
            let bold = ck.bold.unwrap_or(tfmt.bold);
            //
            // **カラースケールは 2026-08-14 から紙にも出る。** `ck.fill` が
            // スケールの色も返すので、塗りとして自然に乗った(前は当てはめが
            // 紙と画面の2箇所に分かれていて、紙は物差しの側を丸ごと捨てていた)。
            // 紙は元から塗りを描けるので、足したのは判断だけで仕掛けは要らない
            //
            // **紙に出ないもの**(画面には出る。ここが残る差):
            // - Icons (`ck.icon`) and data bars (`ck.bar`) are drawn, below
            // - 斜体・下線・取り消し線(`ck.italic`/`underline`/`strike`)=
            //   **セル自身のそれらも描いていない**ので、条件付き書式のぶんだけ
            //   描くと食い違いがかえって増える
            // 塗りは罫線より先に敷く(線を塗り潰さない)。
            //
            // **柄とグラデーションも描きます**(2026-08-31 発注者)。前は
            // `fill`(べた塗りの色)しか見ておらず、柄のセルは前景色の
            // べた塗りに、グラデーションのセルは無地になっていました。
            //
            // 柄は前景色と地の色を混ぜた1色にします([`gara_iro`])。
            // 地の色が無ければ白を地とします(Excel の既定)
            // The size of the cell, or of its merged area when it is a merge's
            // top-left cell. Excel fills a merged area with that cell's fill
            // and ignores the fills of the other cells in it (Excel
            // 16.0.20430, 2026-10-15: the application form's B2:G2 banner)
            let mut ma_w = cw;
            let mut ma_h = rh;
            if let Some((tl, br)) = grid.merges.iter().find(|(tl, _)| *tl == p) {
                ma_w = (tl.col..=br.col)
                    .filter(|c| !grid.col_hidden.contains(c))
                    .map(|c| {
                        col_print_mm(&col_basis, grid.col_haba_mm(c, &col_basis), scale)
                    })
                    .sum();
                ma_h = (tl.row..=br.row)
                    .filter(|r| !grid.row_hidden.contains(r))
                    .map(|r| gyou_mm(grid, r, &col_basis) * scale)
                    .sum();
            }
            let in_merge = grid.merges.iter().any(|(a, b)| {
                *a != p && (a.row..=b.row).contains(&p.row) && (a.col..=b.col).contains(&p.col)
            });
            let gara = cell.fmt.fill_pattern.as_deref();
            // A merged area is filled only over this page's columns: it may
            // run past the page's right edge, or begin on the page before
            let merge_tl = grid.merges.iter().any(|(tl, _)| *tl == p);
            let (fx0, fx1) = (x.max(page_clip[0]), (x + ma_w).min(page_clip[0] + page_clip[2]));
            let (fx, fw) = if merge_tl { (fx0, (fx1 - fx0).max(0.0)) } else { (x, ma_w) };
            if in_merge || (ghost && !merge_tl) || fw <= 0.0 {
                // Filled by the merge's top-left cell; a cell running on from
                // the page before shows only its text
            } else if let Some(g) = cell.fmt.fill_grad.as_ref() {
                fill_gradient(ink, fx, y_top - ma_h, fw, ma_h, g);
            } else if let (Some(na), Some(mae)) = (gara, fill.as_deref().and_then(hex_rgb)) {
                let ji = cell.fmt.fill_bg.as_deref().and_then(hex_rgb).unwrap_or((1.0, 1.0, 1.0));
                ink.fill(fx, y_top - ma_h, fw, ma_h, gara_iro(na, mae, ji));
            } else if let Some(c) = fill.as_deref().and_then(hex_rgb) {
                ink.fill(fx, y_top - ma_h, fw, ma_h, c);
            }
            // **A data bar** (ECMA-376 18.3.1.28: "a gradated data bar", its
            // length `typeset::look::bar_share` of the cell's width), under the
            // borders and the text. Excel draws it `typeset::look::BAR_INSET_PT`
            // in from the cell's left edge, top and bottom, and from its colour
            // on the left to white on the right (Excel 16.0.20430, 2026-10-13)
            if let (false, Some((t, c))) = (ghost, ck.bar.as_ref()) {
                if let Some(rgb) = hex_rgb(c) {
                    let inset = (typeset::look::BAR_INSET_PT * 25.4 / 72.0) as f32;
                    let len = (cw * typeset::look::bar_share_in(*t, ck.bar_lens) as f32 - inset).max(0.0);
                    let (x0, x1) = (x + inset, x + inset + len);
                    let (yb, yt) = (y_top - rh + inset, y_top - inset);
                    if len > 0.0 && yt > yb {
                        ink.poly_grad(
                            vec![(x0, yb), (x1, yb), (x1, yt), (x0, yt)],
                            rgb,
                            1.0,
                            pdfw::Grad { from: (x0, yb), to: (x1, yb), stops: vec![(0.0, rgb), (1.0, if ck.bar_solid { rgb } else { (1.0, 1.0, 1.0) })], alphas: Vec::new(), shape: pdfw::GradShape::Linear },
                        );
                    }
                }
            }

            // **An icon of an icon set**: the polygons of `typeset::look::icon_polys`, the
            // same the screen paints, in a square as high as the cell's text at the left
            // edge of the cell. The text keeps clear of it (`icon_mm`, used below).
            let icon_mm = if ck.icon.is_some() && !ghost {
                let d0 = if default_pt > 0.0 { default_pt } else { book::DEFAULT_CELL_PT };
                cell.fmt.size_c.map_or(d0, |c| c as f32 / 100.0) * scale * 25.4 / 72.0 * 0.95
            } else {
                0.0
            };
            if let (false, Some((glyph, c))) = (ghost, ck.icon) {
                if let Some(rgb) = hex_rgb(c) {
                    let (ix, iy) = (x + MASU_PAD_MM, y_top - (rh + icon_mm) / 2.0);
                    for poly in typeset::look::icon_polys(glyph) {
                        // The paper's y runs up, the polygons' y runs down
                        let pts = poly.iter().map(|&(u, v)| (ix + u * icon_mm, iy + (1.0 - v) * icon_mm)).collect();
                        ink.poly_a(pts, rgb, 1.0);
                    }
                }
            }

            // 罫線。引いてある辺だけ — 線種の太さと色まで写す
            // (破線の刻みは紙では実線に落とす。太さと色が形を保つ)
            //
            // **結合した範囲の内側には引きません**(2026-08-31 発注者)。
            // Excel は結合を1つのセルとして扱い、外周だけを引きます。セルごとに
            // 4辺を引いていたので、国税庁の消費税の表の「熊 本」(A63:A67 の
            // 5行結合)を罫線が4本横切っていました
            let uti = grid.merges.iter().find(|(a, b)| {
                (a.row..=b.row).contains(&p.row) && (a.col..=b.col).contains(&p.col)
            });
            let b = if ghost { book::Borders::NONE } else { tfmt.borders };
            // **斜めの罫線**(2026-08-31 発注者)。日本の帳票は表の左上のセルを
            // 斜めに割り、上と下に別の見出しを入れます。結合のセルでは、結合
            // ぜんぶを1つのセルとして引きます
            if b.diag.on {
                let (dx, dy) = uti
                    .map(|(a, z)| {
                        let w: f32 = (a.col..=z.col)
                            .filter(|c| !grid.col_hidden.contains(c))
                            .map(|c| {
                                col_print_mm(&col_basis, grid.col_haba_mm(c, &col_basis), scale)
                            })
                            .sum();
                        let h: f32 = (a.row..=z.row)
                            .filter(|r| !grid.row_hidden.contains(r))
                            .map(|r| gyou_mm(grid, r, &col_basis) * scale)
                            .sum();
                        (w, h)
                    })
                    .unwrap_or((cw, rh));
                // 結合の左上に来たときだけ引きます(呑まれたセルでは引かない)
                if uti.is_none_or(|(a, _)| *a == p) {
                    let c = match b.diag.color {
                        Some(v) => (
                            ((v >> 16) & 255) as f32 / 255.0,
                            ((v >> 8) & 255) as f32 / 255.0,
                            (v & 255) as f32 / 255.0,
                        ),
                        None => (0.0, 0.0, 0.0),
                    };
                    let futo = b.diag.style.print_pt(scale) * 25.4 / 72.0;
                    if b.diag_down {
                        ink.line(x, y_top, x + dx, y_top - dy, futo, c);
                    }
                    if b.diag_up {
                        ink.line(x, y_top - dy, x + dx, y_top, futo, c);
                    }
                }
            }
            for (e, (x1, y1, x2, y2), fuchi) in [
                (b.top, (x, y_top, x + cw, y_top), uti.is_none_or(|(a, _)| p.row == a.row)),
                (b.bottom, (x, y_top - rh, x + cw, y_top - rh),
                 uti.is_none_or(|(_, z)| p.row == z.row)),
                (b.left, (x, y_top, x, y_top - rh), uti.is_none_or(|(a, _)| p.col == a.col)),
                (b.right, (x + cw, y_top, x + cw, y_top - rh),
                 uti.is_none_or(|(_, z)| p.col == z.col)),
            ] {
                if e.on && fuchi {
                    let c = match e.color {
                        Some(v) => (
                            ((v >> 16) & 255) as f32 / 255.0,
                            ((v >> 8) & 255) as f32 / 255.0,
                            (v & 255) as f32 / 255.0,
                        ),
                        None => (0.0, 0.0, 0.0),
                    };
                    // The printed width (BStyle::print_pt) in mm. A double line
                    // has no room to open into two lines, so it is one
                    // thicker line
                    ink.line(x1, y1, x2, y2, e.style.print_pt(scale) * 25.4 / 72.0, c);
                }
            }

            // 値。結合に呑まれた位置は左上にだけ出る(画面と同じ)
            if grid.covered_by_merge(p) {
                continue;
            }
            // Single-line text is cut at the first filled cell beside it, as
            // Excel does: on the right for left-aligned text, on the left for
            // right-aligned text, on both sides for centred text. Only the
            // x-range of the clip changes; later code narrows its y-range.
            let single_line = matches!(&cell.value, Value::Text(t) if !t.is_empty() && !t.contains('\n'))
                && !cell.fmt.wrap
                && !matches!(cell.fmt.align, HAlign::Justify | HAlign::Distribute)
                && cell.fmt.rotation.is_none_or(|v| v == 0)
                && !grid.merges.iter().any(|(a, b)| (a.row..=b.row).contains(&r) && (a.col..=b.col).contains(&c));
            let at = cols.iter().position(|&x| x == c);
            if let (false, true, Some(i), Some(mut clip)) = (ghost, single_line, at, ink.clip) {
                let stops = |c2: u32| {
                    grid.cells.get(&book::Pos::new(r, c2)).is_some_and(|x| !x.value.is_empty() || x.formula.is_some())
                        || grid.merges.iter().any(|(a, b)| (a.row..=b.row).contains(&r) && (a.col..=b.col).contains(&c2))
                };
                let (left, right) = match cell.fmt.align {
                    HAlign::Right => (true, false),
                    HAlign::Center | HAlign::CenterContinuous => (true, true),
                    _ => (false, true),
                };
                let (mut x0, mut x1) = (clip[0], clip[0] + clip[2]);
                if right {
                    for j in i + 1..ncols {
                        if cols[j] == cols[j - 1] + 1 && col_x[j + 1] > col_x[j] && stops(cols[j]) {
                            x1 = x1.min(ml + col_x[j]);
                            break;
                        }
                        if cols[j] != cols[j - 1] + 1 {
                            break;
                        }
                    }
                }
                if left {
                    for j in (0..i).rev() {
                        if cols[j] + 1 != cols[j + 1] {
                            break;
                        }
                        if col_x[j + 1] > col_x[j] && stops(cols[j]) {
                            x0 = x0.max(ml + col_x[j + 1]);
                            break;
                        }
                    }
                }
                clip[0] = x0;
                clip[2] = (x1 - x0).max(0.0);
                ink.clip = Some(clip);
            }
            // Bool はチェックボックスとして紙にも出す(画面と一致)。
            // ☑/☐ の字は日本語フォントに無い(Noto CJK 実測)ので、
            // 文字ではなく線で描く — 豆腐を刷らない
            if let Value::Bool(b) = &cell.value {
                let s = (rh - 1.6).min(3.2); // 箱の一辺 mm
                let bx = x + 1.5;
                let by = y_top - rh / 2.0 - s / 2.0; // 箱の下辺
                const TICK_INK: (f32, f32, f32) = (0.1, 0.1, 0.1);
                // 折れ線は辺ごとに引きます(書き手が持つのは直線だけ)
                for (x1, y1, x2, y2) in [
                    (bx, by, bx + s, by),
                    (bx + s, by, bx + s, by + s),
                    (bx + s, by + s, bx, by + s),
                    (bx, by + s, bx, by),
                ] {
                    ink.line(x1, y1, x2, y2, 0.2, TICK_INK);
                }
                if *b {
                    for (x1, y1, x2, y2) in [
                        (bx + s * 0.2, by + s * 0.5, bx + s * 0.45, by + s * 0.2),
                        (bx + s * 0.45, by + s * 0.2, bx + s * 0.85, by + s * 0.85),
                    ] {
                        ink.line(x1, y1, x2, y2, 0.3, TICK_INK);
                    }
                }
                continue;
            }
            let mut shown = format_value(&cell.value, cell.fmt.number_format.as_deref(), date1904);
            // A bar or an icon set with showValue="0" prints no text
            if shown.is_empty() || ck.hide_value {
                continue;
            }
            // 数は右、文字は左(指定があればそちら)
            let right = match cell.fmt.align {
                HAlign::Right => true,
                // 中央・両端・均等割付は右ではない。**ここは左か右かしか
                // 見ていない**ので、中央揃えも今は左に出る — 均等割付
                // (字を幅いっぱいに散らす)も同じで、印刷側は据え置き
                HAlign::Left
                | HAlign::Center
                | HAlign::Justify
                | HAlign::CenterContinuous
                | HAlign::Distribute => false,
                HAlign::General => matches!(cell.value, Value::Number(_) | Value::Zoned { .. }),
            };
            // **セルが言う大きさで描きます**(2026-08-31 発注者)。前は
            // 9.5pt の決め打ちで、6pt に設定した英文が大きく出ていました
            // (国税庁の酒税の表の I7「Number of licensed sites to sell
            // liquors」)。折り返しの位置もそのぶんずれます
            // 0 は「言っていない」(PrintSetup を Default で作った所)。9.5 に落とす
            let default_pt = if default_pt > 0.0 { default_pt } else { book::DEFAULT_CELL_PT };
            let pt = cell.fmt.size_c.map_or(default_pt, |c| c as f32 / 100.0) * scale;
            // **セルの中で折り返す**(2026-08-31 発注者。xlsx の `wrapText`)。
            //
            // 前は折り返しを見ておらず、長い見出しが右のセルへ流れて、
            // 紙からもはみ出していました(国税庁の酒税の表の I7
            // 「販 売 場 数 / Number of licensed sites to sell liquors」)。
            //
            // **結合していれば、結合したぶんの幅で折ります。** 元のセルの
            // 幅で折ると、何列にも渡る注記が1列の幅で縦に積まれます
            //
            // **高さも同じです**(2026-08-31 発注者)。上下に結合したセルの
            // 字を1行目の高さだけで置いていたので、結合の1行目の下端に
            // 出ていました。見た目は上揃えです — 国税庁の酒税の表の
            // 「区 分」がこれでした
            // (`ma_w` and `ma_h`, the merged size, are counted before the fill)
            // **セルが名指しした書体で描きます**(2026-08-31。Fable の指摘2)。
            // run が自分で名乗っていればそちらが勝ちます。
            // **幅もこの書体で測ります** — 書体で1字の幅が違うためです
            let fno_cell = fonts
                .iter()
                .position(|x| Some(x.as_str()) == cell.fmt.font.as_deref())
                .unwrap_or(0) as u8;
            let fno_of = |rf: &Option<String>| -> u8 {
                rf.as_deref()
                    .and_then(|n| fonts.iter().position(|x| x == n))
                    .map(|k| k as u8)
                    .unwrap_or(fno_cell)
            };
            // **半角だけ別の書体で組む書体**(ＭＳ Ｐ明朝・ＭＳ Ｐゴシック)
            // は、半角の番号がもう1つ並んでいます(2026-08-31 発注者)。
            // 無ければ元の番号のままです
            let han_of = |fno: u8| -> u8 {
                fonts
                    .get(fno as usize)
                    .and_then(|n| {
                        let sagasu = format!("{n}{HANKAKU_SIRUSI}");
                        fonts.iter().position(|x| *x == sagasu)
                    })
                    .map(|k| k as u8)
                    .unwrap_or(fno)
            };
            // その字を描く書体の番号。半角は上の相手へ振り分けます
            let ji_fno = |fno: u8, ch: char| -> u8 {
                if ch.is_ascii() { han_of(fno) } else { fno }
            };
            // The face a letter is drawn in: a letter the named face lacks (Japanese in a cell in
            // Calibri) is drawn in the first one, and the letters it has stay in it. The whole
            // stretch went to the first face, and was measured in the named one (2026-12-26)
            let draw_fno = |fno: u8, ch: char| -> u8 {
                let f = ji_fno(fno, ch);
                if f != 0 && !haba.has(f as usize, ch) && haba.has(0, ch) { 0 } else { f }
            };
            // **字下げ。1段は空白3つぶん**です(ISO/IEC 29500 の `indent`:
            // 「an increment of 1 represents 3 spaces … 3 space widths
            // (of the normal style font)」)。2026-08-31 に測って直しました。
            //
            // 空白の幅はその書体から取ります。前は「1段 = 全角1字」で
            // 数えていたので、ＭＳ 明朝なら 3分の2 しかありませんでした。
            //
            // **効くのは左・右・均等割付だけ**です(同じ規定。
            // 「Only left, right, and distributed … are supported」)。
            //
            // 入る幅からも引きます。前は描くときだけ左を空けていたので、
            // 字下げした行は右へはみ出していました
            let ind = if matches!(
                cell.fmt.align,
                HAlign::Left | HAlign::Right | HAlign::Distribute | HAlign::General
            ) {
                f32::from(cell.fmt.indent) * 3.0 * haba.ji_mm(draw_fno(fno_cell, ' ') as usize, ' ', pt)
            } else {
                0.0
            };
            // Upright text (90 degrees) runs along the height of the cell, and a slanted one has
            // no edge to stop at
            let turned = book::turned::angle(cell.fmt.rotation);
            let naka = match turned {
                Some(d) if d.abs() > 89.9 => ma_h - 2.0 * MASU_PAD_MM,
                Some(_) => f32::INFINITY,
                None => ma_w - 2.0 * MASU_PAD_MM - ind - icon_mm,
            }
            .max(pt * 25.4 / 72.0);
            // セルの書体で、字ごとに測ります(半角は相手の書体で)
            let haba_cell = |t: &str, p: f32| -> f32 {
                t.chars().map(|c| haba.ji_mm(draw_fno(fno_cell, c) as usize, c, p)).sum()
            };
            // **数がセルに入らないときは `#` で埋めます**(2026-08-31 発注者)。
            //
            // Excel と同じ決まりです。文字は右隣が空いていればはみ出して
            // よいのですが、**数は絶対にはみ出しません** — 桁が読めない数を
            // 見せるより、入らないと知らせるほうが安全だからです。
            // 前は数もそのまま描いていたので、狭い列では隣の数と重なって
            // 読めなくなっていました(総務省の給与所得の第1表)。
            //
            // **縮小して全体を表示**(xlsx の `shrinkToFit`)が先です。
            // 字を縮めて入れるので、下の `#####` にはなりません。
            //
            // **何行にもなるセルには効きません**(ISO/IEC 29500:
            // 「Not applicable when a cell contains multiple lines of
            // text」)。折り返しの指定と、セルの中の改行の両方を見ます。
            //
            // 縮め方の刻みは規定にありません。ここは入る大きさまで
            // そのまま縮めます(下限 1pt)
            let mut pt = pt;
            // Excel wraps a justified or distributed cell even without wrapText
            // (checked 2026-12-15, Microsoft 365)
            let wrap_on = cell.fmt.wrap || matches!(cell.fmt.align, HAlign::Justify | HAlign::Distribute);
            let nangyou = wrap_on || shown.contains('\n');
            if cell.fmt.shrink && !nangyou {
                let iru = haba_cell(&shown, pt);
                if iru > naka && iru > 0.0 {
                    pt = (pt * naka / iru).max(1.0);
                }
            }
            // 折り返しの指定があるセルは、下の折り返しに任せます
            if matches!(cell.value, Value::Number(_)) && !cell.fmt.wrap && !cell.fmt.shrink {
                // **書式の無い数は、桁を減らして入れます**(2026-09-03)。
                // LibreOffice も Excel も、標準の書式では桁を落として入る形に
                // します。1.2cm の列で `=1/3` は `0.3333`、`=1/3*10000000` は
                // `3E+06` と出ます。うちは両方 `###` にしていました。
                // 書式を指定したセルは指定どおりに出すので、ここは通しません
                if haba_cell(&shown, pt) > naka && cell.fmt.number_format.is_none() {
                    if let Value::Number(n) = cell.value {
                        if let Some(mijikai) = book::hyoujun_no_kouho(n)
                            .into_iter()
                            .find(|s| haba_cell(s, pt) <= naka)
                        {
                            shown = mijikai;
                        }
                    }
                }
                // いちばん短い形でも入らなければ、入らないと知らせます
                // The `#` is as wide as in Excel's face when it is known
                // (`typeset::font::hash_em_named`); a cell without a font is
                // in the book's, and a book without one is set by Excel in
                // its default (Yu Gothic in Japanese)
                let na = cell.fmt.font.as_deref().unwrap_or(default_font);
                let na = if na.is_empty() && book::unnamed_digit_em() > 0.55 { "游ゴシック" } else { na };
                let hitotsu = typeset::font::hash_em_face(na, bold)
                    .map(|em| em * pt * 25.4 / 72.0)
                    .unwrap_or_else(|| haba.ji_mm(draw_fno(fno_cell, '#') as usize, '#', pt));
                if haba_cell(&shown, pt) > naka && hitotsu > 0.0 {
                    let kazu = if as_libreoffice { 3 } else { (naka / hitotsu).floor().max(1.0) as usize };
                    shown = "#".repeat(kazu);
                }
            }
            // **下付き**(xlsx の `vertAlign="subscript"`)。上付きは模型が
            // まだ持っていません。
            //
            // 大きさと下げ幅は仕様書にありません。LibreOffice の既定
            // (大きさ 58%・下げ 8%)に合わせます
            // (help「Font Position」と tdf#80194 の直し)
            // **Superscript** (`vertAlign="superscript"`, ECMA-376 18.4.14) has the same size
            // and is raised by 33% of the full size (`DFLT_ESC_SUPER`, include/editeng/
            // escapementitem.hxx), as the runs of a cell are on the screen
            // (`RunPosition::size_and_rise`)
            let sagaru = if cell.fmt.subscript {
                pt *= 0.58;
                pt * 25.4 / 72.0 * 0.08
            } else if cell.fmt.superscript {
                let rise = pt * 25.4 / 72.0 * 0.33;
                pt *= 0.58;
                -rise
            } else {
                0.0
            };
            // **縦書き**(xlsx の `textRotation="255"`)。2026-08-31 発注者。
            //
            // 255 は仕様書の範囲(0〜180)の外で、Excel の独自の値です。
            // 角度ではなく「字を1つずつ下へ積む」という指定で、役所の帳票は
            // 狭い列の見出しをこれで縦にします。前は横に出ていたので、隣の
            // 列まで伸びていました。
            //
            // 1字ずつ改行を入れて、いまの複数行の仕組みに乗せます
            if cell.fmt.rotation == Some(255) {
                // The shared layout (`typeset::cellalign::tate_layout`) gives each
                // character's place; the screen draws from the same routine
                use typeset::cellalign::{Side, tate_layout};
                let k = 25.4 / 72.0; // mm per point
                let h_side = match cell.fmt.align {
                    HAlign::Left => Side::Start,
                    HAlign::Right => Side::End,
                    _ => Side::Center,
                };
                let v_side = match cell.fmt.valign {
                    book::VAlign::Top => Side::Start,
                    book::VAlign::Middle => Side::Center,
                    book::VAlign::Bottom => Side::End,
                    book::VAlign::Distribute => Side::Spread,
                };
                let glyphs = tate_layout(&shown, pt, ma_w / k, ma_h / k, h_side, v_side, cell.fmt.wrap);
                let c = colour.as_deref().and_then(hex_rgb).unwrap_or((0.0, 0.0, 0.0));
                let em_mm = pt * k;
                let agari = typeset::cellalign::EM_ASCENT;
                let c0 = ink.clip.unwrap_or(page_clip);
                ink.clip = Some([c0[0], y_top - ma_h, c0[2], ma_h]);
                for g in glyphs {
                    if g.turn {
                        // A bracket is turned 90 degrees clockwise: the text then runs
                        // down from the origin and the glyph's top is on the right
                        let cx = x + g.x * k + em_mm / 2.0;
                        // Centre the glyph's advance in its slot; a full-width face has
                        // the ink of an opening bracket in the half that runs on
                        // (after turning, the lower one), so that is moved up a quarter em
                        let wb = haba.ji_mm(fno_cell as usize, g.raw, pt);
                        let open = "（［〔｛【〈《(".contains(g.raw);
                        let shift = if wb > 0.75 * em_mm { (if open { 0.25 } else { -0.25 }) * em_mm } else { 0.0 };
                        let oy = y_top - g.y * k - em_mm / 2.0 + wb / 2.0 + shift;
                        ink.text_kazari(&g.raw.to_string(), pt, cx - (agari - 0.5) * em_mm, oy, c, bold,
                                        fno_cell, em_mm, false, false, -90.0, cell.fmt.italic);
                        continue;
                    }
                    ink.text_kazari(&g.ch.to_string(), pt, x + g.x * k, y_top - g.y * k - em_mm * agari, c, bold,
                                    fno_cell, em_mm, cell.fmt.underline, cell.fmt.strike, 0.0, cell.fmt.italic);
                }
                continue;
            }
            // **セルの中で飾りが変わる所は、run ごとに描きます**
            // (2026-08-31 発注者。`Sheet::rich_runs`)。国税庁の酒税の表は
            // 8pt のセルの中で英文だけ 6pt・Century です。セル1つに大きさ
            // 1つだと、その英文が 8pt で出て折り返しの位置もずれます。
            //
            // 飾りの無いセルは、セルの書式の run が1つあるのと同じです
            //
            // A raised or lowered run (superscript, subscript) is drawn
            // smaller and moved by part of its font size; the last field is
            // that move in mm, up being positive
            let kire: Vec<(String, f32, Option<String>, f32, RunLook)> = match grid.rich_runs.get(&p).filter(|rs| rs.iter().map(|r| r.text.as_str()).collect::<String>().replace('\r', "") == shown.replace('\r', "")) {
                Some(rs) if !rs.is_empty() => rs
                    .iter()
                    .map(|r| {
                        let size = r.size_pt.map_or(pt, |v| v * scale);
                        let (k, rise) = r.vert.map_or((1.0, 0.0), |v| v.size_and_rise());
                        (r.text.replace('\r', ""),
                         size * k,
                         r.font.clone().or_else(|| cell.fmt.font.clone()),
                         rise * size * 25.4 / 72.0,
                         (r.color.as_deref().and_then(hex_rgb), r.bold, r.italic, r.underline, r.strike))
                    })
                    .collect(),
                // LibreOffice prints a cell's hyperlink in the link colour
                // (#000080, ColorConfig's unvisited link) and underlined
                _ if as_libreoffice && grid.links.contains_key(&p) => vec![(
                    shown.clone(), pt, cell.fmt.font.clone(), 0.0,
                    (Some((0.0, 0.0, 128.0 / 255.0)), None, None, Some(true), None),
                )],
                _ => vec![(shown.clone(), pt, cell.fmt.font.clone(), 0.0, RunLook::default())],
            };
            // 1つの run の一部(同じ飾りの一続き)
            type Kata = (String, f32, Option<String>, f32, RunLook);
            // 行の列。1行は run のかけら(字, 大きさ, 書体)の並び
            let mut gyou: Vec<Vec<Kata>> = vec![Vec::new()];
            // **その行を、空でも残すか。** セルの中の改行(Alt+Enter)で
            // 作った行は、字が無くても1行ぶんの高さを取ります。折り返しで
            // できた行は、空なら出しません
            let mut mamoru: Vec<bool> = vec![true];
            // **The lines come from `book::cell_wrap::line_ranges`**, the routine the
            // row fit counts with too: a Latin word is not split, a space at the end
            // of a line stays there, and a line neither begins with "、" or "）" nor
            // ends with "（" (the character before goes down). The text of all runs is
            // taken together, so that a line may carry more than one run
            let wrap_w = if wrap_on { (naka - WRAP_GRID_MM).max(pt * 25.4 / 72.0) } else { f32::INFINITY };
            let mut para: Vec<(char, f32, usize)> = Vec::new();
            let mut paras: Vec<Vec<(char, f32, usize)>> = Vec::new();
            for (ri, (t, rp, rf, _, _)) in kire.iter().enumerate() {
                for ch in t.chars() {
                    if ch == '\n' {
                        paras.push(std::mem::take(&mut para));
                    } else {
                        para.push((ch, haba.ji_mm(draw_fno(fno_of(rf), ch) as usize, ch, *rp), ri));
                    }
                }
            }
            paras.push(para);
            for (pi, para) in paras.iter().enumerate() {
                if pi > 0 {
                    // A newline inside the cell (Alt+Enter)
                    gyou.push(Vec::new());
                    mamoru.push(true);
                }
                let cs: Vec<(char, f32)> = para.iter().map(|p| (p.0, p.1)).collect();
                for (li, r) in book::cell_wrap::line_ranges(&cs, wrap_w).into_iter().enumerate() {
                    if li > 0 {
                        gyou.push(Vec::new());
                        mamoru.push(false);
                    }
                    let mut k = r.start;
                    while k < r.end {
                        let ri = para[k].2;
                        let mut e = k;
                        let mut ima = String::new();
                        while e < r.end && para[e].2 == ri {
                            ima.push(para[e].0);
                            e += 1;
                        }
                        let (_, rp, rf, rz, lk) = &kire[ri];
                        gyou.last_mut().expect("行").push((ima, *rp, rf.clone(), *rz, *lk));
                        k = e;
                    }
                }
            }
            // **折り返しでできた空の行だけを落とします**(2026-09-01 発注者)。
            // 前は空の行を全部落としていたので、国税庁の酒税の斜め罫線の
            // 見出しで、真ん中の空行2つが消えて「国税局・都道府県」が
            // 上に詰まっていました。改行で作った行は字が無くても残します
            let mut k = 0usize;
            // whether each kept line starts a paragraph (the line before it is a last line)
            let mut starts: Vec<bool> = Vec::new();
            gyou.retain(|g| {
                let nokosu = mamoru.get(k).copied().unwrap_or(true)
                    || g.iter().any(|(t, _, _, _, _)| !t.trim().is_empty());
                if nokosu {
                    starts.push(mamoru.get(k).copied().unwrap_or(true));
                }
                k += 1;
                nokosu
            });
            // 末尾の空の行は出しません(高さだけ取って見えないため)
            while gyou.len() > 1 && gyou.last().is_some_and(|g| {
                g.iter().all(|(t, _, _, _, _)| t.trim().is_empty())
            }) {
                gyou.pop();
                starts.pop();
            }
            if gyou.is_empty() {
                continue;
            }
            // 1行ぶんの幅(mm)。かけらごとの大きさで測ります
            let gyou_haba = |g: &[Kata]| -> f32 {
                g.iter()
                    .map(|(t, rp, rf, _, _)| {
                        let f = fno_of(rf);
                        t.chars().map(|c| haba.ji_mm(draw_fno(f, c) as usize, c, *rp)).sum::<f32>()
                    })
                    .sum()
            };
            // **The width a right-aligned line is placed by** leaves out the
            // full-width spaces at its end; those at its start stay (decided
            // 2026-09-29). Mac Excel sets the birth-date line of MHLW's
            // resume form, "…歳）" and two U+3000, with "）" at the cell's
            // right edge, where we drew it 21pt to the left
            let migi_haba = |g: &[Kata]| -> f32 {
                let mut ato = 0.0f32;
                'owari: for (t, rp, rf, _, _) in g.iter().rev() {
                    let f = fno_of(rf);
                    for c in t.chars().rev() {
                        if c != '\u{3000}' {
                            break 'owari;
                        }
                        ato += haba.ji_mm(draw_fno(f, c) as usize, c, *rp);
                    }
                }
                gyou_haba(g) - ato
            };
            // 字下げ(indent)。1段 = 全角約1字ぶん空ける — 日本の帳票は
            // 項目の階層を字下げで見せます。**右揃えなら右から空けます**
            // (2026-08-31 発注者。前は右揃えのとき字下げを捨てていました)
            // **右揃えは結合した幅の右端に着けます**(2026-09-01 発注者)。
            // 前は自分の列の幅(`cw`)で右端を出していたので、B列とC列を
            // 結合したセルの数が B列の右端に寄り、左隣の数とぶつかって
            // いました。国税庁の酒税の総括表の「1,071」がこれです。
            // 中央揃えと折り返しは前から `ma_w` を見ています
            let tx = if right {
                let w = gyou.first().map(|g| migi_haba(g)).unwrap_or(0.0);
                x + ma_w - MASU_PAD_MM - ind - w
            } else {
                x + MASU_PAD_MM + ind + icon_mm
            };
            // 文字は塗り色で描かれる(PDF の作法)ので、色付きの字は前後で入れ替える
            let c = colour.as_deref().and_then(hex_rgb).unwrap_or((0.0, 0.0, 0.0));
            // 行送りはその行のいちばん大きい字で決めます
            // **行送りは、その行に出てくる書体の実物から出します**
            // (2026-08-31。LibreOffice と同じで ascent + descent)
            let okuri_of = |g: &[Kata]| -> f32 {
                // **字の無い行も1行ぶんの高さを取ります**(2026-09-01 発注者)。
                // 0 を返していたので、セルの中の空行が高さを持たず、
                // 国税庁の酒税の斜め罫線の見出しで「国税局・都道府県」が
                // 上に詰まっていました
                if g.is_empty() {
                    return haba.okuri_mm(ji_fno(fno_of(&cell.fmt.font), 'あ') as usize, pt);
                }
                g.iter()
                    .map(|(_, rp, rf, _, _)| haba.okuri_mm(ji_fno(fno_of(rf), 'あ') as usize, *rp))
                    .fold(0.0f32, f32::max)
            };
            // **行と行の間隔**は、書体の高さと「字の大きさ + 4 点」の高い方です
            // ([`MASU_OKURI_SITAJI_PT`])。行が1つだけのセルには効きません —
            // 測ったのは Excel の行と行の間隔で、行の箱そのものの高さでは
            // ないためです
            let windows = col_basis.dpi == 96.0;
            let hiraki_of = |g: &[Kata]| -> f32 {
                if g.is_empty() {
                    return masu_hiraki_mm(okuri_of(g), pt, windows, scale);
                }
                g.iter()
                    .map(|(_, rp, rf, _, _)| {
                        let o = haba.okuri_mm(ji_fno(fno_of(rf), 'あ') as usize, *rp);
                        masu_hiraki_mm(o, *rp, windows, scale)
                    })
                    .fold(0.0f32, f32::max)
            };
            // 最後の行だけは箱の高さ、その手前は行と行の間隔で積みます
            let takasa: f32 = gyou[..gyou.len() - 1].iter().map(|g| hiraki_of(g)).sum::<f32>()
                + okuri_of(&gyou[gyou.len() - 1]);
            // **縦の揃え**(2026-08-31 発注者)。前はどのセルも下から積んで
            // いて、`valign` を一度も見ていませんでした。上下に結合した
            // 見出しが結合の1行目の下端に出ていたのはこれと結合の高さの
            // 両方が原因です(国税庁の酒税の表の「区 分」)。
            //
            // 上下いっぱいに散らす(`Distribute`)は行の間隔を割り出す所が
            // まだなので、模型の注記どおり上揃えで描きます
            //
            // **下揃えの 2.0mm は下揃えのときだけ**です(2026-08-31)。字の
            // 足がセルの底に着かないようにする下駄で、真ん中や上に寄せるときは
            // 要りません。足していたので、字がセルの上の罫線に乗っていました
            // (国税庁の消費税の表の「件」「百万円」)
            let soko = y_top - ma_h; // 結合したぶんの下端
            // The room left over may be negative: a text taller than its cell
            // stays on the cell's top when it is top-aligned and on the middle
            // when it is centred, and the cell cuts what runs out (as
            // `ScOutputData::DrawEditStandard` places it). It was clamped to
            // 0, which put every such text on the cell's bottom
            let aki = ma_h - takasa;
            let ue = match cell.fmt.valign {
                book::VAlign::Bottom => 0.0,
                book::VAlign::Middle => aki / 2.0,
                book::VAlign::Top | book::VAlign::Distribute => aki,
            };
            // **足の下がりは書体から**(2026-08-31)。前は 2.0mm の決め打ちで、
            // 8pt の字なら本当の 0.34mm に対して6倍ちかく浮いていました
            let sagari = gyou
                .last()
                .map(|g: &Vec<Kata>| {
                    g.iter()
                        .map(|(_, rp, rf, _, _)| haba.sagari_mm(ji_fno(fno_of(rf), 'あ') as usize, *rp))
                        .fold(0.0f32, f32::max)
                })
                .unwrap_or(0.0);
            // 下付きはここで下げます(行送りは変えません)
            let mut ty = soko + ue + sagari + takasa - okuri_of(&gyou[gyou.len() - 1]) - sagaru;
            // Wanted stretches of this cell's text: (key, first, count, box so far)
            let mut nobi: Vec<(String, usize, usize, Option<(f32, f32, f32, f32)>)> = want_text
                .get(&p)
                .map(|v| v.iter().map(|(k, a, n)| (k.clone(), *a, *n, None)).collect())
                .unwrap_or_default();
            // chars set so far, and the box of one char (x, width, baseline, size)
            let mut ci = 0usize;
            let mut hakaru = |x: f32, w: f32, base: f32, rp: f32, ci: usize| {
                let h = rp * 25.4 / 72.0;
                for (_, a, n, bx) in nobi.iter_mut() {
                    if (*a..*a + *n).contains(&ci) {
                        // The em box: from 0.12em under the baseline to 0.88em over it
                        let (x0, y0, x1, y1) = (x, base - h * 0.12, x + w, base + h * 0.88);
                        *bx = Some(match *bx {
                            Some((a0, b0, a1, b1)) => (a0.min(x0), b0.min(y0), a1.max(x1), b1.max(y1)),
                            None => (x0, y0, x1, y1),
                        });
                    }
                }
            };
            // The phonetic guide (furigana) of the cell: in the band at the top of the cell, 0.6 of
            // the size of the text, left, centred or spread over the text's width
            // (`phoneticPr alignment`), in the kind of characters and the font of the settings; the same
            // numbers as the screen (`book::phonetic_guide`)
            if let Some(gd) = book::phonetic_guide(grid, p) {
                let gpt = gd.size_pt(pt);
                // The guide's own font (name, weight, colour) when the settings have one
                let gfont = gd.font;
                let gno = gfont
                    .and_then(|f| f.name.as_deref())
                    .and_then(|n| fonts.iter().position(|x| x == n))
                    .map_or(fno_cell, |k| k as u8);
                let gbold = gfont.map_or(bold, |f| f.bold || bold);
                let gitalic = gfont.is_some_and(|f| f.italic);
                let gc = gfont.and_then(|f| f.color.as_deref()).and_then(hex_rgb).unwrap_or(c);
                let gw = haba.mm(gno as usize, &gd.text, gpt);
                let top_gap = 0.25;
                let base_y = y_top - top_gap - haba.okuri_mm(gno as usize, gpt) + haba.sagari_mm(gno as usize, gpt);
                let c0 = ink.clip.unwrap_or(page_clip);
                let saved = ink.clip;
                ink.clip = Some([c0[0], soko, c0[2], ma_h]);
                match gd.align {
                    book::GuideAlign::Distributed if gd.clusters().len() > 1 => {
                        let parts = gd.clusters();
                        let n = parts.len();
                        let room = (ma_w - 2.0 * MASU_PAD_MM).max(gw);
                        let widths: Vec<f32> = parts.iter().map(|t| haba.mm(gno as usize, t, gpt)).collect();
                        let used: f32 = widths.iter().sum();
                        let gap = (room - used) / (n as f32 - 1.0);
                        let mut gx0 = x + MASU_PAD_MM;
                        for (t, w1) in parts.into_iter().zip(widths) {
                            ink.text_kazari(t, gpt, gx0, base_y, gc, gbold, gno, w1, false, false, 0.0, gitalic);
                            gx0 += w1 + gap;
                        }
                    }
                    other => {
                        let gx0 = if other == book::GuideAlign::Center { x + (ma_w - gw) / 2.0 } else { x + MASU_PAD_MM };
                        ink.text_kazari(&gd.text, gpt, gx0, base_y, gc, gbold, gno, gw, false, false, 0.0, gitalic);
                    }
                }
                ink.clip = saved;
            }
            // **Lines of one cell are cut at the cell's top and bottom**: a
            // wrapped text that is taller than its row does not run into the
            // rows under it (LibreOffice and Excel both cut it)
            if gyou.len() > 1 {
                let c0 = ink.clip.unwrap_or(page_clip);
                ink.clip = Some([c0[0], soko, c0[2], ma_h]);
            }
            // A turned text is one block, aligned in the cell as a whole
            if let Some(deg) = turned {
                let (sa, ca) = deg.to_radians().sin_cos();
                let descent = |g: &[Kata]| g.iter().map(|(_, rp, rf, _, _)| haba.sagari_mm(ji_fno(fno_of(rf), 'あ') as usize, *rp)).fold(0.0f32, f32::max);
                let mut top = 0.0f32;
                let lines: Vec<(f32, f32)> = gyou
                    .iter()
                    .map(|g| {
                        let base = top + okuri_of(g) - descent(g);
                        top += hiraki_of(g);
                        (gyou_haba(g), base)
                    })
                    .collect();
                let place = book::turned::Cell { x, y: soko, w: ma_w, h: ma_h, pad: MASU_PAD_MM, align: if right { HAlign::Right } else { cell.fmt.align }, valign: cell.fmt.valign };
                for (g, (x0, y0)) in gyou.iter().zip(book::turned::places(place, deg, &lines, takasa)) {
                    let mut d = 0.0f32;
                    for (t, rp, rf, rz, lk) in g {
                        for (f1, part) in wakeru(t, |ch| draw_fno(fno_of(rf), ch)) {
                            let w1 = haba.mm(f1 as usize, &part, *rp);
                            // A raised letter moves away from its own, turned, baseline
                            let (px, py) = (x0 + d * ca - *rz * sa, y0 + d * sa + *rz * ca);
                            ink.text_kazari(&part, *rp, px, py, lk.0.unwrap_or(c), lk.1.unwrap_or(bold), f1, w1,
                                            lk.3.unwrap_or(cell.fmt.underline), lk.4.unwrap_or(cell.fmt.strike), deg,
                                            lk.2.unwrap_or(cell.fmt.italic));
                            d += w1;
                        }
                    }
                }
                gyou.clear();
            }
            for (gi_line, g) in gyou.iter().enumerate() {
                let w = gyou_haba(g);
                let mut gx = match cell.fmt.align {
                    // **中央揃え**(2026-08-31)。前は左に出ていました。
                    // 幅は結合したぶん(`ma_w`)で見ます — 結合の1列目の
                    // 幅で中央を出すと、題が紙の左へはみ出します
                    HAlign::Center | HAlign::CenterContinuous => x + (ma_w - w) / 2.0,
                    _ if right => x + ma_w - MASU_PAD_MM - migi_haba(g),
                    _ => tx,
                };
                // The text of a cell left of this page is drawn here only
                // when it reaches the page; Excel's page two of the quotation
                // has the one address that runs over the break, not the short
                // lines of the cells beside it, which were drawn off the paper
                // and cut away (2026-11-04)
                if ghost && gx + w <= ink.clip.map_or(f32::MIN, |c| c[0]) + 0.01 {
                    ty -= hiraki_of(g);
                    continue;
                }
                // **均等割付は字をセルの幅いっぱいに配ります**(2026-08-31。
                // Fable の指摘5)。役所の表は「清 酒」「合成清酒」のように
                // 区分の列を割り付けます。前は左に詰めていました
                let last = gi_line + 1 >= gyou.len() || starts.get(gi_line + 1).copied().unwrap_or(true);
                let how = typeset::cellalign::spread_for(
                    matches!(cell.fmt.align, HAlign::Distribute),
                    matches!(cell.fmt.align, HAlign::Justify),
                    last,
                );
                if how != typeset::cellalign::Spread::None {
                    // Justified and distributed lines: the shared routine gives each
                    // character's place (the same one the screen uses)
                    let mut flat: Vec<(char, u8, f32, f32, RunLook)> = Vec::new();
                    for (t, rp, rf, rz, lk) in g {
                        let fno = fno_of(rf);
                        for ch in t.chars() {
                            flat.push((ch, draw_fno(fno, ch), *rp, *rz, *lk));
                        }
                    }
                    let chars: Vec<char> = flat.iter().map(|f| f.0).collect();
                    let widths: Vec<f32> =
                        flat.iter().map(|f| haba.ji_mm(f.1 as usize, f.0, f.2)).collect();
                    let xs = typeset::cellalign::spread_line(&chars, &widths, naka, how);
                    for (i, (ch, f1, rp, rz, lk)) in flat.iter().enumerate() {
                        let wx = tx + xs[i];
                        hakaru(wx, widths[i], ty + *rz, *rp, ci);
                        ci += 1;
                        ink.text_kazari(&ch.to_string(), *rp, wx, ty + *rz, lk.0.unwrap_or(c), lk.1.unwrap_or(bold), *f1, widths[i],
                                        lk.3.unwrap_or(cell.fmt.underline), lk.4.unwrap_or(cell.fmt.strike), 0.0,
                                        lk.2.unwrap_or(cell.fmt.italic));
                    }
                } else {
                    for (t, rp, rf, rz, lk) in g {
                        let fno = fno_of(rf);
                        // **半角と全角で書体が変わるなら、そこで切ります**
                        // (2026-08-31 発注者。ＭＳ Ｐ明朝など)
                        for (f1, kata) in wakeru(t, |ch| draw_fno(fno, ch)) {
                            let w1 = haba.mm(f1 as usize, &kata, *rp);
                            let mut cx = gx;
                            for ch in kata.chars() {
                                let wc = haba.ji_mm(f1 as usize, ch, *rp);
                                hakaru(cx, wc, ty + *rz, *rp, ci);
                                cx += wc;
                                ci += 1;
                            }
                            ink.text_kazari(&kata, *rp, gx, ty + *rz, lk.0.unwrap_or(c), lk.1.unwrap_or(bold), f1, w1,
                                            lk.3.unwrap_or(cell.fmt.underline), lk.4.unwrap_or(cell.fmt.strike), 0.0,
                                            lk.2.unwrap_or(cell.fmt.italic));
                            gx += w1;
                        }
                    }
                }
                ty -= hiraki_of(g);
            }
            for (key, _, _, bx) in nobi {
                if let Some((x0, y0, x1, y1)) = bx {
                    ink.leaf.spots.push(pdfw::Spot { key, x_mm: x0, y_mm: y0, w_mm: x1 - x0, h_mm: y1 - y0 });
                }
            }
        }
        ink.clip = None;
    }

    // 列名の見出し(printOptions headings)。各ページの上の余白に
    let draw_col_heads = |ink: &mut Ink<'_>, cols: &[u32], cx: &[f32], cm: &[f32]| {
        if !grid.print_headings {
            return;
        }
        for (i, &c) in cols.iter().enumerate() {
            let x = ml + cx[i] + cm[i] / 2.0 - 1.0;
            let name = book::Pos::new(0, c).a1();
            let name = name.trim_end_matches('1');
            ink.text(name, 6.5, x, paper.height_mm - mt + 1.5, HEAD_GREY, false);
        }
    };

    // 行 → (紙の番号, 上端の mm)。図形をその紙へ置くために使います
    let mut row_place: std::collections::BTreeMap<u32, (usize, f32)> =
        std::collections::BTreeMap::new();
    // Each band of columns: its columns, their left edges, its left margin
    // and where its rows went, so a shape held by a cell in a later band
    // goes on that band's page
    let mut band_place: Vec<(Vec<u32>, Vec<f32>, f32, std::collections::BTreeMap<u32, (usize, f32)>)> =
        Vec::new();
    let mut y_used = 0.0f32; // このページで使った高さ
    // 束(横のページ)ごとに全行を出す。束が変わるたび新しい紙へ
    for (bi, &(r0, r1, bc0, bn)) in bands.iter().enumerate() {
    let cols = band_cols(&title_cols, bc0, bn);
    let col_mm: Vec<f32> = cols.iter().map(|c| col_mm[(c - c0) as usize]).collect();
    let mut col_x = vec![0.0f32];
    for w in &col_mm {
        col_x.push(col_x.last().unwrap() + w);
    }
    // **紙の中で中央に置く**(xlsx の `printOptions@horizontalCentered`)。
    // 読まないと左の余白に寄ります。国税庁の酒税の都道府県別の表は
    // これが立っていて、元より 18pt 左に出ていました(2026-09-01)
    let ml = if grid.h_centered {
        ml + ((paper.width_mm - ml - mr - col_x[col_x.len() - 1]) / 2.0).max(0.0)
    } else {
        ml
    };
    // **紙の中で上下にも中央に置く**(xlsx の `printOptions@verticalCentered`)。
    // 読むだけで使っていなかったので、行の少ない申請書の表が紙の上に
    // 寄っていました(2026-09-09)。どの行がどの紙に載るかを先に数えて、
    // 紙ごとの中身の高さを出し、余りの半分だけ下げます
    let page_h: Vec<f32> = if grid.v_centered {
        let mut out = Vec::new();
        let mut h = 0.0f32;
        for r in r0..r1.max(r0 + 1) {
            if grid.row_hidden.contains(&r) {
                continue;
            }
            let rh = row_mm(r);
            if (h > 0.0 && row_break(grid, r)) || (h + rh > usable && h > 0.0) {
                out.push(h);
                h = if title_rows.contains(&r) {
                    0.0
                } else {
                    title_rows.iter().map(|tr| row_mm(*tr)).sum()
                };
            }
            h += rh;
        }
        out.push(h);
        out
    } else {
        Vec::new()
    };
    let mut pi = 0usize;
    // その紙で中身を下げる量(中央に置かないときは 0)
    let sageru = |pi: usize| -> f32 {
        page_h.get(pi).map(|h| ((usable - h) / 2.0).max(0.0)).unwrap_or(0.0)
    };
    if bi > 0 {
        y_used = 0.0;
        cur = board.add_page(paper);
    }
    draw_col_heads(&mut board.ink(cur), &cols, &col_x, &col_mm);
    for r in r0..r1.max(r0 + 1) {
        // 畳んだ行は紙にも出さない(画面と同じ)
        if grid.row_hidden.contains(&r) {
            continue;
        }
        let rh = row_mm(r);
        // 改ページ(rowBreaks: この行から新しい紙)か、紙が尽きたら次のページ
        let break_here = y_used > 0.0 && row_break(grid, r);
        if break_here || (y_used + rh > usable && y_used > 0.0) {
            y_used = 0.0;
            pi += 1;
            cur = board.add_page(paper);
            draw_col_heads(&mut board.ink(cur), &cols, &col_x, &col_mm);
            // タイトル行を頭で繰り返す(いま描く行が自分自身なら繰り返さない)
            if !title_rows.contains(&r) {
                for tr in &title_rows {
                    let th = row_mm(*tr);
                    let y_top = paper.height_mm - mt - sageru(pi) - y_used;
                    draw_row(grid, &mut board.ink(cur), *tr, y_top, th, ml, &cols, &col_x, &col_mm, scale, &cond_prep, setup.date1904, &fonts, &board_haba, setup.col_basis, setup.default_pt, &want_text, &setup.theme, &setup.default_font, setup.as_libreoffice);
                    y_used += th;
                }
            }
        }
        let y_top = paper.height_mm - mt - sageru(pi) - y_used;
        // **その行がどの紙のどこに出たか**を控えます。図形の置き場はここから
        // 引きます(2026-08-27 まで図は1枚目にしか出ませんでした)
        if bi == 0 {
            row_place.entry(r).or_insert((cur, y_top));
        }
        if band_place.len() <= bi {
            band_place.push((cols.clone(), col_x.clone(), ml, Default::default()));
        }
        band_place[bi].3.entry(r).or_insert((cur, y_top));
        y_used += rh;
        // Where the wanted cells of this row landed
        if !board.want_cells.is_empty() && rh > 0.0 {
            for (i, &c) in cols.iter().enumerate() {
                if let Some(key) = board.want_cells.get(&book::Pos::new(r, c)) {
                    if col_mm[i] > 0.0 {
                        let spot = pdfw::Spot {
                            key: key.clone(), x_mm: ml + col_x[i], y_mm: y_top - rh,
                            w_mm: col_mm[i], h_mm: rh,
                        };
                        board.leaves[cur].spots.push(spot);
                    }
                }
            }
        }
        draw_row(grid, &mut board.ink(cur), r, y_top, rh, ml, &cols, &col_x, &col_mm, scale, &cond_prep, setup.date1904, &fonts, &board_haba, setup.col_basis, setup.default_pt, &want_text, &setup.theme, &setup.default_font, setup.as_libreoffice);
    }
    }
    // 図形(挿した分も読んだ分も)。塗りと輪郭を紙に出します
    {
        // **中央揃えの分も足します**(xlsx の `printOptions@horizontalCentered`)。
        //
        // 罫線と字は紙の帯ごとに中央へ寄せていますが、その `ml` は帯の輪の
        // 中だけのものです。図形はこの外にあるので、寄せる前の左余白のまま
        // 置いていました。国税庁の酒税関係総括表(08)は、販売場数の欄の
        // 斜めの線が 44.5pt 左へずれ、ちょうど1列ぶんに近いので、隣の列の
        // 数字の上を横切っていました(2026-09-03 発注者)
        let ml = if grid.h_centered {
            let haba: f32 = col_mm.iter().sum();
            ml + ((paper.width_mm - ml - mr - haba) / 2.0).max(0.0)
        } else {
            ml
        };
        // セル → (紙の番号, 左からの mm, 上端の mm)。
        // **行の控えから引く**ので、改ページの後ろに置いた図もその紙に出ます
        let cell_at = |at: book::Pos| -> (usize, f32, f32) {
            // A cell in a later band of columns is on that band's page
            if let Some((cols, cx, bml, rows)) = band_place
                .iter()
                .skip(1)
                .find(|(cols, _, _, _)| cols.contains(&at.col) && !title_cols.contains(&at.col))
            {
                let i = cols.iter().position(|c| *c == at.col).expect("in the band");
                if let Some((r, (p, y))) = rows.range(..=at.row).next_back() {
                    return (*p, bml + cx[i], *y - (*r..at.row).map(row_mm).sum::<f32>());
                }
            }
            let x: f32 = (c0..at.col)
                .map(|c| {
                    col_mm
                        .get((c - c0) as usize)
                        .copied()
                        .unwrap_or(col_print_mm(&setup.col_basis, setup.col_basis.default_mm(8.0), scale))
                })
                .sum();
            // 控えに無い行(隠した行など)は、手前のいちばん近い行から数えます
            let (page, y_top) = match row_place.range(..=at.row).next_back() {
                Some((r, (p, y))) => (*p, *y - (*r..at.row).map(row_mm).sum::<f32>()),
                None => (first, paper.height_mm - mt),
            };
            (page, ml + x, y_top)
        };
        // Stacking order of the floating objects, above the body (z 0): the
        // ones read from the file by their place in it (the first at the
        // bottom, ECMA-376 Part 1 §20.5.2.35, §19.3.1.45), then the ones made
        // in the app, shapes under pictures, the order the xlsx writer uses
        let n_read_shapes = grid.shapes.len();
        let z_new = 1 + grid
            .shapes
            .iter()
            .map(|s| s.z)
            .chain(grid.images.iter().map(|im| im.z))
            .max()
            .map_or(0, |z| z as i32 + 1);
        let mm_px = 25.4 / 96.0;
        let colw = |c: u32| -> f32 {
            c.checked_sub(c0)
                .and_then(|i| col_mm.get(i as usize).copied())
                .unwrap_or(col_print_mm(&setup.col_basis, setup.col_basis.default_mm(8.0), scale))
        };
        // twoCellAnchor はセルと一緒に伸び縮みする — 幅と高さを
        // 右下のセル(to)から出す。列幅の換算が原本の Excel と
        // 少し違っても、図形は同じセルの縁に貼り付く
        let sized: Vec<(usize, book::SheetShape)> = grid
            .shapes
            .iter()
            .chain(grid.shapes_new.iter())
            .enumerate()
            .map(|(k, sp)| {
                let mut s2 = sp.clone();
                if let Some((to, tdx, tdy)) = sp.to {
                    if to.col >= sp.at.col && to.row >= sp.at.row {
                        let w_mm: f32 = (sp.at.col..to.col).map(colw).sum();
                        let h_mm: f32 = (sp.at.row..to.row).map(row_mm).sum();
                        s2.width_px = (w_mm / (mm_px * scale) - sp.dx_px + tdx).max(1.0);
                        s2.height_px = (h_mm / (mm_px * scale) - sp.dy_px + tdy).max(1.0);
                    }
                }
                (k, s2)
            })
            .collect();
        // **A shape that runs over a page break is drawn on each page it
        // reaches, cut to that page's part of the sheet.** A printed page
        // is a window on the sheet, and Excel prints the photo frame of
        // MHLW's resume form, which runs over the manual column break, half
        // on the first page and half on the page of the next band of
        // columns. It was drawn whole on the first page, out into the
        // margin (2026-09-29). Returns (page, left, top, the part to cut to
        // as [x, y, w, h] from the page's bottom left); a shape on one page
        // is not cut
        let places = |sp: &book::SheetShape| -> Vec<(usize, f32, f32, Option<[f32; 4]>)> {
            let (page, x, y_top) = cell_at(sp.at);
            let right = (sp.dx_px + sp.width_px) * mm_px * scale;
            let down = (sp.dy_px + sp.height_px) * mm_px * scale;
            // The last column and row the box reaches
            let (mut c_end, mut acc) = (sp.at.col, colw(sp.at.col));
            while acc < right - 0.01 && ((c_end + 1).saturating_sub(c0) as usize) < col_mm.len() {
                c_end += 1;
                acc += colw(c_end);
            }
            let (mut r_end, mut acc) = (sp.at.row, row_mm(sp.at.row));
            let mut n = 0;
            while acc < down - 0.01 && n < 100_000 {
                r_end += 1;
                acc += row_mm(r_end);
                n += 1;
            }
            // A cell of the box on each page, and the band of columns it is in
            let mut firsts: std::collections::BTreeMap<usize, (u32, u32, usize)> = Default::default();
            for (bi, (cols, _, _, rows)) in band_place.iter().enumerate() {
                for &c in cols
                    .iter()
                    .filter(|c| (sp.at.col..=c_end).contains(*c) && !(bi > 0 && title_cols.contains(*c)))
                {
                    for (&r, &(p, _)) in rows.range(sp.at.row..=r_end) {
                        firsts.entry(p).or_insert((c, r, bi));
                    }
                }
            }
            if firsts.len() <= 1 {
                return vec![(page, x, y_top, None)];
            }
            firsts
                .into_iter()
                .map(|(p, (c, r, bi))| {
                    let (cols, cx, bml, rows) = &band_place[bi];
                    let i = cols.iter().position(|x| *x == c).expect("in the band");
                    let x = bml + cx[i] - (sp.at.col..c).map(colw).sum::<f32>();
                    let y = rows[&r].1 + (sp.at.row..r).map(row_mm).sum::<f32>();
                    (p, x, y, Some([*bml, mb, cx[cx.len() - 1], paper.height_mm - mt - mb]))
                })
                .collect()
        };
        // 同じ紙の図をまとめて描きます(筆を借り直す回数を減らします)
        let mut kumi: Vec<(usize, usize, &book::SheetShape, f32, f32, Option<[f32; 4]>, bool)> =
            Vec::new();
        for (k, sp) in &sized {
            for (n, (page, x, y_top, clip)) in places(sp).into_iter().enumerate() {
                kumi.push((page, *k, sp, x, y_top, clip, n == 0));
            }
        }
        kumi.sort_by_key(|(p, ..)| *p);
        let want_shapes = std::mem::take(&mut board.want_shapes);
        let mut spots: Vec<(usize, pdfw::Spot)> = Vec::new();
        let mut ima = usize::MAX;
        let mut ink_box: Option<Ink<'_>> = None;
        for (page, k, sp, x, y_top, clip, first_place) in kumi {
            if page != ima {
                ima = page;
                ink_box = Some(board.ink(page));
            }
            let l1 = ink_box.as_mut().expect("筆");
            if first_place {
                if let Some(key) = want_shapes.get(&k) {
                    let (w, h) = (sp.width_px * mm_px * scale, sp.height_px * mm_px * scale);
                    spots.push((page, pdfw::Spot {
                        key: key.clone(),
                        x_mm: x + sp.dx_px * mm_px * scale,
                        y_mm: y_top - sp.dy_px * mm_px * scale - h,
                        w_mm: w,
                        h_mm: h,
                    }));
                }
            }
            let before = LeafCounts::of(l1.leaf);
            l1.z = if k < n_read_shapes { 1 + sp.z as i32 } else { z_new };
            zukei(l1, sp, x, y_top, scale, &fonts);
            l1.z = 0;
            if let Some(rect) = clip {
                before.cut_after(l1.leaf, rect);
            }
        }
        for (page, spot) in spots {
            board.leaves[page].spots.push(spot);
        }

        // **画像も紙に出します**(2026-09-03)。模型には在るのに紙に
        // 出ていませんでした。xlsx の数式はテキストボックスの中の OMML
        // なので、読むときに組んで画像として置いてあります — ここを
        // 通らないと数式も出ません
        let mm = 25.4 / 96.0;
        let n_read_images = grid.images.len();
        // **A picture that runs over a page break is drawn on each page it
        // reaches, cut to that page's part of the sheet**, as a shape is
        // (`places`): the box of a picture is the shape's
        let mut e_kumi: Vec<(usize, i32, &book::SheetImage, f32, f32, Option<[f32; 4]>)> = Vec::new();
        for (k, im) in grid.images.iter().chain(grid.images_new.iter()).enumerate() {
            let z = if k < n_read_images { 1 + im.z as i32 } else { z_new };
            let boxed = book::SheetShape {
                at: im.at,
                dx_px: im.dx_px,
                dy_px: im.dy_px,
                width_px: im.width_px,
                height_px: im.height_px,
                ..Default::default()
            };
            // Its file could not be read: the place stays, nothing is drawn
            if im.data.is_empty() {
                continue;
            }
            for (page, x, y_top, clip) in places(&boxed) {
                e_kumi.push((page, z, im, x, y_top, clip));
            }
        }
        e_kumi.sort_by_key(|(p, ..)| *p);
        for (page, z, im, x, y_top, clip) in e_kumi {
            if page >= board.leaves.len() {
                continue;
            }
            let (w, h) = (im.width_px * mm * scale, im.height_px * mm * scale);
            // 紙面は上端の y。PDF は左下からなので、高さのぶん下げます
            board.ink(page).leaf.images.push(pdfw::Image {
                within: None,
                x_mm: x + im.dx_px * mm * scale,
                y_mm: y_top - im.dy_px * mm * scale - h,
                w_mm: w,
                h_mm: h,
                // An SVG picture is drawn as a png at the size it is shown
                data: std::sync::Arc::new(if book::image_format::is_svg(&im.data) {
                    crate::svg::png_of(&im.data, w, h).unwrap_or_else(|| im.data.clone())
                } else {
                    im.data.clone()
                }),
                z,
                clip,
                turn: Default::default(),
            });
        }
    }

    // **何も描かれなかった紙は出しません**(2026-09-01)。
    //
    // 列で割った右側の紙に、下の方の行が1つも掛からないことがあります。
    // 国税庁の消費税の表は、注記の行が左端の列にしか無いので、右側の紙が
    // まっさらのまま1枚出ていました。Excel は中身の無い紙を刷りません。
    //
    // ここで消せるのは、ヘッダーとフッターを載せる前だからです。載せた後は
    // どの紙にも字があるので、まっさらかどうかが分からなくなります。
    board.shirogami_wo_nozoku(first);
    (first..board.len(), clipped, (ml, mr, mt, mb))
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

/// One line of the text of a shape, as the paper sets it (`zukei`). Positions are in mm from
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
        let em = typeset::font::letter_advance_em(name, b, i, c)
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
    let naka = (w - il - ir).max(pt * 25.4 / 72.0);
    let paras = match sp.rich() {
        Some(p) if book::paras_text(p) == t => p.to_vec(),
        _ => book::plain_paras(t),
    };
    let em = typeset::font::okuri_em(tf.font.as_deref()).unwrap_or(1.25);
    let agari = typeset::font::agari_em(tf.font.as_deref()).filter(|e| *e > 0.0 && *e <= em).unwrap_or(0.9);
    let mm = |pt: f32| pt * 25.4 / 72.0;
    let hitotsu = |l: &book::RunLook, c: char| adv(l, c) * scale;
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
                chars.push(Ch { c, run: ri, byte, w: hitotsu(&looks[ri], c) });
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
            if c == ' ' && x + cw > naka {
                cur.push(i);
                x += cw;
                continue;
            }
            if !cur.is_empty() && x + cw > naka {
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
            let haba: f32 = part.iter().map(|&i| chars[i].w).sum();
            let x0 = match align {
                book::HAlign::Center => il + (w - il - ir - haba) / 2.0,
                book::HAlign::Right => w - ir - haba,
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
                base_mm: mm(big) * agari,
                w_mm: haba,
                top_mm: 0.0,
                h_mm: h_line,
                segs,
            });
        }
        at += para.text().len() + 1;
    }
    let block: f32 = lines.iter().map(|l| l.h_mm).sum();
    let aki = (h - it - ib - block).max(0.0);
    let ue = match tf.anchor {
        book::TextAnchor::Top => 0.0,
        book::TextAnchor::Middle => aki / 2.0,
        book::TextAnchor::Bottom => aki,
    };
    let mut y = it + ue;
    for l in &mut lines {
        l.top_mm = y;
        l.base_mm += y;
        y += l.h_mm;
    }
    ShapeTextLayout { line_mm: mm(pt) * em, lines, pt }
}

fn zukei(l1: &mut Ink, sp: &book::SheetShape, x: f32, y_top: f32, scale: f32, fonts: &[String]) {
        let mm = 25.4 / 96.0; // px → mm
        // アンカーのセルからの px のずらしも紙に写す
        let (x, y_top) =
            (x + sp.dx_px * mm * scale, y_top - sp.dy_px * mm * scale);
        let (w, h) = (sp.width_px * mm * scale, sp.height_px * mm * scale);
        // **線の指定が無ければ引きません**(模型の決め)。前は黒に
        // 落としていたので、字を置くだけの箱にも枠が出ていました
        // (2026-08-27 に図を紙で見て気づきました)
        let pen = sp.line.as_deref().and_then(hex_rgb);
        let pen_w = sp.line_w.max(0.1) * scale * 25.4 / 72.0;
        // **線の種類**(`<a:prstDash>`)。刻みは**線の太さそのもの**の
        // 倍数です(ECMA-376 20.1.10.49 ST_PresetLineDashVal。`dash` は
        // 4 引いて 3 空ける)。前は 0.2mm を下限にしていたので、Word の
        // 入場券の型紙の切り取り線(`<a:ln w="6350">` = 0.5pt、
        // `<a:prstDash val="dash"/>`)が 2.27pt / 1.70pt になり、
        // Word の 2.0pt / 1.5pt と合いませんでした(2026-09-20)
        let kizami: Option<Vec<f32>> = sp.dash.as_deref().and_then(book::dash_units).map(|u| {
            let w = pen_w.max(0.01);
            u.iter().map(|x| x * w).collect()
        });
        // Where a new outline begins in `pts` (a `start` point of a path)
        let mut breaks: Vec<usize> = Vec::new();
        let pts: Vec<(f32, f32)> = match sp.kind.as_str() {
            // **角丸。** 画面(`SheetShape::to_svg`)と Excel は丸めるのに、
            // 紙だけ四角のままでした(2026-08-29 に図形を絵にして
            // 気づきました)。丸めの大きさは画面と同じ短辺の 15%
            "roundRect" => {
                let px = 25.4 / 96.0 * scale; // 4px を mm に
                // **角の丸みは `avLst` の adj が決めます**(ECMA-376 20.1.9.18)。
                // 短辺の adj/100000 で、Word の既定は 16667 です。言っていない
                // 図形は画面と同じ 15% のまま。Word の入場券の枠は 5867 で、
                // 読まないと丸みが3倍になっていました(2026-09-20)
                let mijika = w.min(h);
                let r = match sp.adj.iter().find(|(n, _)| n == "adj") {
                    Some((_, v)) => (mijika * (v / 100_000.0)).clamp(0.0, mijika / 2.0),
                    None => (mijika * 0.15).max(4.0 * px).min(mijika / 2.0),
                };
                // 角ごとに4分の1円を6辺で近づけます
                let kado = |cx: f32, cy: f32, kara: f32| {
                    (0..=6).map(move |i| {
                        let t = kara + i as f32 / 6.0 * std::f32::consts::FRAC_PI_2;
                        (cx + r * t.cos(), cy + r * t.sin())
                    })
                };
                let (l, rr, tp, bt) = (x, x + w, y_top, y_top - h);
                kado(rr - r, tp - r, 0.0) // 右上
                    .chain(kado(l + r, tp - r, std::f32::consts::FRAC_PI_2)) // 左上
                    .chain(kado(l + r, bt + r, std::f32::consts::PI)) // 左下
                    .chain(kado(rr - r, bt + r, std::f32::consts::PI * 1.5)) // 右下
                    .collect()
            }
            "ellipse" => (0..=96)
                .map(|i| {
                    let t = i as f32 / 96.0 * std::f32::consts::TAU;
                    (x + w / 2.0 + w / 2.0 * t.cos(), y_top - h / 2.0 + h / 2.0 * t.sin())
                })
                .collect(),
            "rightArrow" => {
                let (ty, by, bx, my) =
                    (h * 0.25, h * 0.75, w - (w * 0.35).min(h), h / 2.0);
                vec![
                    (x, y_top - ty),
                    (x + bx, y_top - ty),
                    (x + bx, y_top),
                    (x + w, y_top - my),
                    (x + bx, y_top - h),
                    (x + bx, y_top - by),
                    (x, y_top - by),
                ]
            }
            "diamond" => vec![
                (x + w / 2.0, y_top),
                (x + w, y_top - h / 2.0),
                (x + w / 2.0, y_top - h),
                (x, y_top - h / 2.0),
            ],
            "line" => vec![(x, y_top), (x + w, y_top - h)],
            // 縦棒・勝ち負け: 棒ごとに閉じた長方形を落とす(紙も棒で)
            "spark-col" | "spark-wl" => {
                let n = sp.points.len().max(1) as f32;
                let bw = (w / n * 0.7).max(0.5);
                let base_y = y_top - sp.base * h;
                for pp in &sp.points {
                    let (cx_, ty) = pp.at;
                    let (l, r) = (x + cx_ * w - bw / 2.0, x + cx_ * w + bw / 2.0);
                    let t = y_top - ty * h;
                    if let Some(pen) = pen {
                        for (x1, y1, x2, y2) in [
                            (l, t, r, t),
                            (r, t, r, base_y),
                            (r, base_y, l, base_y),
                            (l, base_y, l, t),
                        ] {
                            l1.line(x1, y1, x2, y2, pen_w, pen);
                        }
                    }
                }
                return;
            }
            // **曲線は紙では折れ線に割る。** printpdf の Line は直線の列
            // しか持たない — 曲がっているものを直線1本にすると形が変わる
            // ので、区間ごとに 12 に刻む(見た目で区別が付かない細かさ)
            "spark" | "ink" | "marker" | "path" => {
                let ex = |p: (f32, f32)| (x + p.0 * w, y_top - p.1 * h);
                let mut out: Vec<(f32, f32)> = Vec::new();
                for (i, pp) in sp.points.iter().enumerate() {
                    if i == 0 {
                        out.push(ex(pp.at));
                        continue;
                    }
                    // A new outline is not joined to the one before it
                    if pp.start {
                        breaks.push(out.len());
                        out.push(ex(pp.at));
                        continue;
                    }
                    let prev = &sp.points[i - 1];
                    match (prev.c_out, pp.c_in) {
                        (None, None) => out.push(ex(pp.at)),
                        (co, ci) => {
                            let p0 = ex(prev.at);
                            let c1 = ex(co.unwrap_or(prev.at));
                            let c2 = ex(ci.unwrap_or(pp.at));
                            let p3 = ex(pp.at);
                            for k in 1..=12 {
                                let t = k as f32 / 12.0;
                                let u = 1.0 - t;
                                let bx = u * u * u * p0.0
                                    + 3.0 * u * u * t * c1.0
                                    + 3.0 * u * t * t * c2.0
                                    + t * t * t * p3.0;
                                let by = u * u * u * p0.1
                                    + 3.0 * u * u * t * c1.1
                                    + 3.0 * u * t * t * c2.1
                                    + t * t * t * p3.1;
                                out.push((bx, by));
                            }
                        }
                    }
                }
                out
            }
            // 知らない名前はここでは作らない — 下で作図の表から起こす
            _ => Vec::new(),
        };
        // 手で持つ形の他は、**画面と同じ作図の表**(book::preset_svg)
        // から点の列で起こす。表を2つ持つと「画面では星、紙では四角」に
        // 割れるので、紙は表を持たない。表にも無い名前だけ四角に落とす
        // (描けない図形として、開いたときの報告が数える側)
        let closed = match sp.kind.as_str() {
            // 閉じるかどうか。**`path` は塗りがあるときだけ閉じます** —
            // 塗らない折れ線を閉じると、終点から始点へ1本余計に引かれます
            // (2026-08-27 に折れ線の図を紙で見て気づきました)
            "line" | "spark" | "ink" | "marker" => false,
            "path" => sp.fill.is_some() || sp.photo.is_some(),
            _ => true,
        };
        let mut subs: Vec<book::Poly> = if pts.is_empty()
            && !matches!(sp.kind.as_str(), "spark" | "ink" | "marker" | "path")
        {
            book::preset_pts_adj(&sp.kind, 0.0, 0.0, w, h, &sp.adj)
                .map(|polys| {
                    polys
                        .into_iter()
                        .map(|mut p| {
                            for pt in &mut p.pts {
                                *pt = (x + pt.0, y_top - pt.1);
                            }
                            p
                        })
                        .collect()
                })
                .unwrap_or_else(|| {
                    vec![book::Poly {
                        pts: vec![
                            (x, y_top),
                            (x + w, y_top),
                            (x + w, y_top - h),
                            (x, y_top - h),
                        ],
                        closed: true,
                        fill: true,
                        shade: 0.0,
                        stroke: true,
                        joined: false,
                    }]
                })
        } else {
            let mut subs = Vec::new();
            let mut from = 0;
            for end in breaks.into_iter().chain(std::iter::once(pts.len())) {
                subs.push(book::Poly { pts: pts[from..end].to_vec(), closed, fill: closed, shade: 0.0, stroke: true, joined: from > 0 });
                from = end;
            }
            subs
        };
        // The outline a picture that fills the shape is cut to; the picture turns with it
        let outline_of = |subs: &[book::Poly]| {
            let mut outline = Vec::new();
            for p in subs.iter().filter(|p| p.fill && p.pts.len() >= 3) {
                outline.push(pdfw::Suji::Ugoku(p.pts[0].0, p.pts[0].1));
                outline.extend(p.pts[1..].iter().map(|q| pdfw::Suji::Hiku(q.0, q.1)));
                outline.push(pdfw::Suji::Tojiru);
            }
            pdfw::Within { outline, centre: (x + w / 2.0, y_top - h / 2.0) }
        };
        let within = sp.photo.as_ref().map(|_| outline_of(&subs));
        // The turn and the flips, as on the screen (`SheetShape::to_svg`): sparklines and ink have
        // none, a free form has. The paper's y runs up, so the offsets are taken downwards first
        // and turned clockwise
        let rot = sp.rot.rem_euclid(360.0);
        let poly = matches!(sp.kind.as_str(), "spark" | "spark-col" | "spark-wl" | "ink" | "marker");
        // **A linear gradient runs across the shape's box** at its angle,
        // clockwise from left to right (ECMA-376 20.1.8.41). The two ends
        // sit where the box's corners fall on that line, so the first and
        // the last colour just touch the corners. They turn with the shape
        let mut grad_ends: Vec<(f32, f32)> = Vec::new();
        let (grad_stops, mut grad_alphas): (Vec<(f32, (f32, f32, f32))>, Vec<f32>) = match &sp.fill_grad {
            Some(g) => g
                .stops
                .iter()
                .enumerate()
                .filter_map(|(k, (p, c))| {
                    let a = g.alphas.get(k).map_or(1.0, |a| *a as f32 / 100_000.0);
                    Some(((*p as f32 / 1000.0, hex_rgb(c)?), a))
                })
                .unzip(),
            None => (Vec::new(), Vec::new()),
        };
        if grad_alphas.iter().all(|a| *a >= 1.0) {
            grad_alphas.clear();
        }
        // **A gradient that follows the shape** (`a:path`, ECMA-376 20.1.8.46) starts at a point
        // and goes out to the box's edge: the point, and the way the colour goes out
        // (ellipses, or rectangles), as [`path_gradient`] works them out. It turns with the shape
        let path_kind: Option<PathKind> = match &sp.fill_grad {
            Some(g) if !grad_stops.is_empty() => g.path.as_deref().map(|p| path_kind_of(p, w, h)),
            _ => None,
        };
        let path_c = {
            let (fx, fy) = sp.fill_grad.as_ref().and_then(|g| g.center).unwrap_or((500, 500));
            (x + w * fx as f32 / 1000.0, y_top - h * fy as f32 / 1000.0)
        };
        let mut path_frame: [(f32, f32); 3] = [path_c, (path_c.0 + 1.0, path_c.1), (path_c.0, path_c.1 + 1.0)];
        if !grad_stops.is_empty() && path_kind.is_none() {
            let th = (sp.fill_grad.as_ref().map(|g| g.degree_c).unwrap_or(0) as f32 / 100.0)
                .to_radians();
            // Down the page is down in the file and up on paper
            let (dx, dy) = (th.cos(), -th.sin());
            let half = (w * th.cos().abs() + h * th.sin().abs()) / 2.0;
            let (ccx, ccy) = (x + w / 2.0, y_top - h / 2.0);
            grad_ends = vec![(ccx - dx * half, ccy - dy * half), (ccx + dx * half, ccy + dy * half)];
        }
        if (rot != 0.0 || sp.flip_h || sp.flip_v) && !poly {
            let (ccx, ccy) = (x + w / 2.0, y_top - h / 2.0);
            let (s, c) = (rot.to_radians().sin(), rot.to_radians().cos());
            for p in subs.iter_mut().flat_map(|p| p.pts.iter_mut()).chain(grad_ends.iter_mut()).chain(path_frame.iter_mut()) {
                let mut dx = p.0 - ccx;
                let mut dy = ccy - p.1; // 下向き正
                if sp.flip_h {
                    dx = -dx;
                }
                if sp.flip_v {
                    dy = -dy;
                }
                let (rx, ry) = (dx * c - dy * s, dx * s + dy * c);
                p.0 = ccx + rx;
                p.1 = ccy - ry;
            }
        }
        // **影は本体の下。** 同じ形を灰色で右下へずらして先に描きます。
        // 画面(`SheetShape::to_svg`)と同じ 4px・#9E9E9E・濃さ 0.35 です。
        //
        // 2026-08-29 発注者「紙にも影を出すようにして」。それまでは
        // 「紙は輪郭だけ」の決めで、影は画面と xlsx だけでした
        let usu = sp.alpha.clamp(0.0, 1.0);
        if sp.shadow {
            let zure = 4.0 * 25.4 / 96.0 * scale;
            let hai = (0.62, 0.62, 0.62);
            for p in &subs {
                if p.pts.is_empty() {
                    continue;
                }
                let kage: Vec<(f32, f32)> =
                    p.pts.iter().map(|(x, y)| (x + zure, y - zure)).collect();
                if p.fill && sp.fill.is_some() {
                    l1.poly_a(kage.clone(), hai, 0.35);
                }
                if pen.is_some() && p.stroke {
                    let ends =
                        if p.closed { kage.len() } else { kage.len().saturating_sub(1) };
                    for i in 0..ends {
                        let (x1, y1) = kage[i];
                        let (x2, y2) = kage[(i + 1) % kage.len()];
                        l1.line_a(x1, y1, x2, y2, pen_w, hai, 0.35);
                    }
                }
            }
        }
        // **塗ってから輪郭。** 2026-08-27 まで紙は輪郭だけでした。
        // 図をこちらで描く(発注者「チャートは python による独自描画」)
        // には、棒も扇も中が塗れないと形になりません
        // **Several outlines of one free-form shape are filled together**
        // with the nonzero rule, so an inner outline that runs the other
        // way is a hole (ECMA-376 20.1.9.15 path). Filled one by one, the
        // envelope icon of Word's letterhead came out a solid block
        // (2026-09-29)
        let plain = grad_ends.is_empty() && path_kind.is_none();
        let fill = sp.fill.as_deref().and_then(hex_rgb);
        let shade = |c: (f32, f32, f32), by: f32| (book::shaded(c.0, by), book::shaded(c.1, by), book::shaded(c.2, by));
        let together = |i: usize| plain && (subs[i].joined || subs.get(i + 1).is_some_and(|p| p.joined));
        for path in subs.chunk_by(|_, b| b.joined).filter(|c| plain && c.len() > 1 && c[0].fill) {
            if let Some(c) = fill {
                let mut suji = Vec::new();
                for p in path.iter().filter(|p| p.pts.len() >= 3) {
                    suji.push(pdfw::Suji::Ugoku(p.pts[0].0, p.pts[0].1));
                    suji.extend(p.pts[1..].iter().map(|q| pdfw::Suji::Hiku(q.0, q.1)));
                    suji.push(pdfw::Suji::Tojiru);
                }
                l1.michi(pdfw::Michi { suji, fill: Some(shade(c, path[0].shade)), a: usu, ..Default::default() });
            }
        }
        if let (Some(photo), Some(within)) = (&sp.photo, within.filter(|o| !o.outline.is_empty())) {
            // A picture that stays upright is stretched to the box around the turned shape, and cut
            // to the turned outline
            let (s, c) = if photo.upright { rot.to_radians().sin_cos() } else { (0.0, 1.0) };
            let (bw, bh) = (w * c.abs() + h * s.abs(), w * s.abs() + h * c.abs());
            let (bx, by) = (x + (w - bw) / 2.0, y_top - (h - bh) / 2.0);
            let at = |[fx, fy, fw, fh]: [f32; 4]| [bx + fx * bw, by - (fy + fh) * bh, fw * bw, fh * bh];
            let (within, turn) = if photo.upright {
                (outline_of(&subs), typeset::Turn::default())
            } else {
                (within, typeset::Turn { deg: rot, flip_h: sp.flip_h, flip_v: sp.flip_v })
            };
            let [x_mm, y_mm, w_mm, h_mm] = at(photo.at);
            if crate::wmf::wmf_ka(&photo.bytes) {
                for mut m in crate::wmf::michi_ni(&photo.bytes, x_mm, y_mm, w_mm, h_mm).map(|r| r.0).unwrap_or_default() {
                    if let Some(c) = photo.clip {
                        m.cut_to(at(c));
                    }
                    l1.michi(m);
                }
            } else {
                l1.leaf.images.push(pdfw::Image {
                    x_mm, y_mm, w_mm, h_mm, data: photo.bytes.clone(), z: l1.z, clip: photo.clip.map(at), turn, within: Some(within),
                });
            }
        }
        for (i, p) in subs.iter().enumerate() {
            if p.fill && !together(i) {
                if let Some(c) = fill.map(|c| shade(c, p.shade)) {
                    if let [from, to] = grad_ends[..] {
                        let grad = pdfw::Grad { from, to, stops: grad_stops.clone(), alphas: grad_alphas.clone(), shape: pdfw::GradShape::Linear };
                        l1.poly_grad(p.pts.clone(), c, usu, grad);
                    } else if let Some(kind) = path_kind {
                        let centre = path_frame[0];
                        let ex = (path_frame[1].0 - centre.0, path_frame[1].1 - centre.1);
                        let ey = (path_frame[2].0 - centre.0, path_frame[2].1 - centre.1);
                        for (pts, grad) in path_gradient(&p.pts, kind, centre, ex, ey, &grad_stops, &grad_alphas) {
                            l1.poly_grad(pts, c, usu, grad);
                        }
                    } else {
                        l1.poly_a(p.pts.clone(), c, usu);
                    }
                }
            }
            // 折れ線は辺ごとに引きます。閉じる形なら最後の点から先頭へ1本
            if let Some(pen) = pen {
                if !p.stroke {
                    continue;
                }
                let alpha = sp.line_alpha.unwrap_or(usu).clamp(0.0, 1.0);
                // An open line has its arrow heads (`a:headEnd`, `a:tailEnd`)
                let mut line = std::borrow::Cow::Borrowed(&p.pts);
                if !p.closed && sp.ends.iter().any(Option::is_some) {
                    let (pts, heads) = book::ends::dress(&p.pts, &sp.ends, pen_w, book::ends::THINNEST_MM * scale);
                    line = std::borrow::Cow::Owned(pts);
                    for h in heads {
                        l1.poly_a(h, pen, alpha);
                    }
                }
                let ends = if p.closed { line.len() } else { line.len().saturating_sub(1) };
                // An outline is one path: its corners are closed and its dashes run on from side to
                // side. (Paths lie under pictures, so the outline around a photo is lines)
                if ends > 1 && sp.photo.is_none() {
                    let mut suji = vec![pdfw::Suji::Ugoku(line[0].0, line[0].1)];
                    suji.extend(line[1..].iter().map(|q| pdfw::Suji::Hiku(q.0, q.1)));
                    if p.closed {
                        suji.push(pdfw::Suji::Tojiru);
                    }
                    let dash = kizami.clone().unwrap_or_default();
                    l1.michi(pdfw::Michi { suji, stroke: Some(pen), w_mm: pen_w, dash, a: alpha, ..Default::default() });
                    continue;
                }
                // (Around a photo the dashes run on over the corners too)
                let mut run = kizami.as_deref().map(DashRun::new);
                for i in 0..ends {
                    let (a, b) = (line[i], line[(i + 1) % line.len()]);
                    match run.as_mut().filter(|_| ends > 1) {
                        Some(run) => {
                            for [p, q] in run.side(a, b) {
                                l1.line_dash(p.0, p.1, q.0, q.1, pen_w, pen, alpha, None);
                            }
                        }
                        None => l1.line_dash(a.0, a.1, b.0, b.1, pen_w, pen, alpha, kizami.clone()),
                    }
                }
            }
        }
        // The text turns with the shape, about its middle (`a:xfrm@rot`, ECMA-376 20.1.7.6)
        let from = l1.leaf.pieces.len();
        shape_letters(l1, sp, (x, y_top), (w, h), scale, fonts);
        if rot.abs() > 0.01 && !poly {
            turn_pieces(l1, from, (x + w / 2.0, y_top - h / 2.0), rot);
        }
}

/// Dashes that run on from side to side of an outline drawn as separate lines
struct DashRun<'a> {
    pattern: &'a [f32],
    /// The part of the pattern the last side ended in, and what is left of it
    at: usize,
    left: f32,
}

impl<'a> DashRun<'a> {
    fn new(pattern: &'a [f32]) -> Self {
        // (A pattern without length would never get to the end of a side)
        let pattern = if pattern.iter().sum::<f32>() > 0.001 { pattern } else { &[] };
        DashRun { pattern, at: 0, left: pattern.first().copied().unwrap_or(0.0) }
    }

    /// The drawn parts of the side from `a` to `b`
    fn side(&mut self, a: (f32, f32), b: (f32, f32)) -> Vec<[(f32, f32); 2]> {
        if self.pattern.is_empty() {
            return vec![[a, b]];
        }
        let len = (b.0 - a.0).hypot(b.1 - a.1);
        let on = |t: f32| (a.0 + (b.0 - a.0) * t / len, a.1 + (b.1 - a.1) * t / len);
        let mut out = Vec::new();
        let mut t = 0.0;
        while t < len {
            let step = self.left.min(len - t);
            if self.at.is_multiple_of(2) && step > 0.0 {
                out.push([on(t), on(t + step)]);
            }
            t += step;
            self.left -= step;
            if self.left > 1e-5 {
                break;
            }
            self.at = (self.at + 1) % (2 * self.pattern.len());
            self.left = self.pattern[self.at % self.pattern.len()];
        }
        out
    }
}

/// Turns the pieces of text from number `from` on clockwise by `rot` degrees about a point
fn turn_pieces(l1: &mut Ink, from: usize, (cx, cy): (f32, f32), rot: f32) {
    let (s, c) = rot.to_radians().sin_cos();
    for p in &mut l1.leaf.pieces[from..] {
        let (dx, dy) = (p.x_mm - cx, p.y_mm - cy);
        (p.x_mm, p.y_mm) = (cx + dx * c + dy * s, cy - dx * s + dy * c);
        p.rotation -= rot;
    }
}

/// The text of a shape whose box, not turned, has its top left corner at (x, y_top)
fn shape_letters(l1: &mut Ink, sp: &book::SheetShape, (x, y_top): (f32, f32), (w, h): (f32, f32), scale: f32, fonts: &[String]) {
        // 図形の中の文字(テキストボックス)。揃えの指定があれば従います
        if let Some(t) = &sp.text {
            // **字の大きさは箱が言います。** 言っていなければ文書の既定の
            // 11pt です。前は 9pt の決め打ちで、内閣府の調査票の担当欄が
            // 元より2段階小さく出ていました(2026-09-01 発注者)
            let pt = sp.text_fmt.size_pt.unwrap_or(11.0) * scale;
            // The face of the shape's text in the list, and the one for the letters it lacks
            let other = fonts.iter().position(|x| x.chars().eq([SHAPE_FACE])).map_or(0, |k| k as u8);
            let fno = sp.text_fmt.font.as_deref().and_then(|n| fonts.iter().position(|x| x == n)).map_or(0, |k| k as u8);
            let fno_for = |ch: char| match sp.text_fmt.font.as_deref() {
                Some(n) if !typeset::font::family_has(n, ch) => other,
                None if !ch.is_ascii() => other,
                _ => fno,
            };
            // `vert="eaVert"` (ECMA-376 20.1.10.83): East Asian characters stay upright and
            // run down in columns from right to left; other characters are turned 90 degrees.
            if sp.text_fmt.upright {
                let em_mm = pt * 25.4 / 72.0;
                // the advance of one character: its size plus the character spacing
                let adv = em_mm + sp.text_fmt.char_pt * scale * 25.4 / 72.0;
                let (il, ir, it, ib) = sp.text_ins_mm(w, h);
                let len = (h - it - ib).max(adv);
                let per_col = ((len / adv + 1e-3).floor() as usize).max(1);
                let em = typeset::font::okuri_em(sp.text_fmt.font.as_deref()).unwrap_or(1.25);
                let pitch = match sp.text_fmt.line_pt {
                    Some(v) => v * scale * 25.4 / 72.0,
                    None => em_mm * em,
                };
                let iro = sp.text_fmt.color.as_deref().and_then(hex_rgb).unwrap_or((0.0, 0.0, 0.0));
                // An upright character stands in a square cell of one em, not in a line box: its
                // baseline is 0.12 em above the cell's lower edge. The line box's `agari_em`
                // (1.17 em for MS Mincho) put the column 0.27 em low (Word 365, 2026-12-16,
                // wpst0000: 8.5 pt at 32 pt)
                let agari = 1.0 - SAGARI_KITEI;
                // The colour and the weight of each letter, from its run
                let looks: Vec<((f32, f32, f32), bool)> = match sp.rich() {
                    Some(paras) if book::paras_text(paras) == *t => paras
                        .iter()
                        .flat_map(|p| {
                            p.runs
                                .iter()
                                .flat_map(|r| {
                                    let l = book::RunLook::of(&sp.text_fmt, r);
                                    let c = l.color.as_deref().and_then(hex_rgb).unwrap_or(iro);
                                    r.text.chars().map(move |_| (c, l.bold)).collect::<Vec<_>>()
                                })
                                .chain(std::iter::once((iro, false)))
                        })
                        .collect(),
                    _ => Vec::new(),
                };
                let look = |k: usize| looks.get(k).copied().unwrap_or((iro, sp.text_fmt.bold));
                let mut at = 0usize;
                let mut col = 0usize;
                for danraku in t.split('\n') {
                    let cs: Vec<char> = danraku.chars().collect();
                    let chunks: Vec<&[char]> =
                        if cs.is_empty() { vec![&cs[..]] } else { cs.chunks(per_col).collect() };
                    for chunk in chunks {
                        let cx = x + w - ir - pitch * (col as f32 + 0.5);
                        col += 1;
                        let n = chunk.len() as f32;
                        let (start, step) = match sp.text_fmt.align {
                            book::HAlign::Center => ((len - n * adv) / 2.0, adv),
                            book::HAlign::Right => (len - n * adv, adv),
                            book::HAlign::Distribute if chunk.len() > 1 => {
                                (0.0, ((len - adv) / (n - 1.0)).max(adv))
                            }
                            _ => (0.0, adv),
                        };
                        let mut i = 0;
                        while i < chunk.len() {
                            // A run of ASCII letters and digits is turned as one piece
                            // (in one look), its middle on the middle of the column
                            let j = (i..chunk.len())
                                .find(|&k| !(chunk[k].is_ascii() && chunk[k] != ' ') || look(at + k) != look(at + i))
                                .unwrap_or(chunk.len());
                            let (c_of, bold) = look(at + i);
                            if j > i {
                                let run: String = chunk[i..j].iter().collect();
                                let haba: f32 = run.chars().map(|_| 0.55 * em_mm).sum();
                                let ty = y_top - it - start - step * i as f32;
                                l1.text_kazari(&run, pt, cx - em_mm * (0.5 - SAGARI_KITEI), ty, c_of,
                                               bold, fno, haba, false, false, -90.0, false);
                                i = j;
                                continue;
                            }
                            let c = typeset::vertical_form(chunk[i]);
                            if c != ' ' && c != '\u{3000}' {
                                let ty = y_top - it - start - step * i as f32 - em_mm * agari;
                                l1.text_font(&c.to_string(), pt, cx - em_mm / 2.0, ty, c_of,
                                             bold, fno_for(c));
                            }
                            i += 1;
                        }
                        at += chunk.len();
                    }
                    // (the end of the paragraph)
                    at += 1;
                }
                let _ = il;
                return;
            }
            // **Text turned with its box** (`<a:bodyPr vert="vert">`, ECMA-376 20.1.10.83): it is set
            // in a box as wide as the shape is high, and turned clockwise with it; the top of the
            // lines is at the right of the shape
            if sp.text_fmt.vertical {
                let mut flat = sp.clone();
                flat.text_fmt.vertical = false;
                let (l, r, tp, b) = sp.text_ins_mm(w, h);
                flat.text_fmt.ins_mm = (tp, b, r, l);
                // (the text rectangle of the form is in the insets now)
                flat.kind = "rect".into();
                let (cx, cy) = (x + w / 2.0, y_top - h / 2.0);
                let from = l1.leaf.pieces.len();
                shape_letters(l1, &flat, (cx - h / 2.0, cy + w / 2.0), (h, w), scale, fonts);
                turn_pieces(l1, from, (cx, cy), 90.0);
                return;
            }
            // **改行で折ります**(2026-08-30)。Word のテキストボックスは
            // 何行も持ちます。1行に繋げて描いていたので、内閣府の告知書の
            // 窓口の欄が横一列になって隣の枠まではみ出していました。
            //
            // **箱の幅でも折ります**(2026-08-31)。改行だけで切っていたので、
            // 長い段落が1行のまま伸び、本文の上に重なっていました。内閣府の
            // 告知書は1ページぶんの本文が1つの箱に入っていて、1187字のうち
            // 紙に出ていたのは 47字だけでした。
            // **箱の内側の余白は文書が決めます**(2026-08-31 発注者)。
            // DrawingML の `<a:bodyPr lIns rIns tIns bIns>` で、既定は
            // 左右 0.1インチ・上下 0.05インチです。前は左 1.5mm の決め打ちで、
            // 内閣府の調査票の担当欄の字が箱の縁に寄っていました
            let adv = face_advance_in(sp.text_fmt.font.as_deref(), Some(fonts));
            let lay = shape_text_layout_with(sp, t, w, h, scale, &adv);
            // **字の色は箱が言います**(`w:color`、または名乗った段落
            // スタイルの色)。言っていなければ黒です
            let iro = sp.text_fmt.color.as_deref().and_then(hex_rgb).unwrap_or((0.0, 0.0, 0.0));
            for g in &lay.lines {
                for sg in &g.segs {
                    let (rpt, rise) = sg.look.drawn();
                    let (rpt, rise, c) = (rpt * scale, rise * scale * 25.4 / 72.0, sg.look.color.as_deref().and_then(hex_rgb).unwrap_or(iro));
                    let name = sg.look.font.as_deref().or(sp.text_fmt.font.as_deref());
                    // The bold or italic face when the list holds it, as `face_advance_in` measures
                    let f = name
                        .and_then(|n| {
                            let w = typeset::font::weight_name(n, sg.look.bold, sg.look.italic);
                            fonts.iter().position(|x| *x == w).or_else(|| fonts.iter().position(|x| x == n))
                        })
                        .map(|k| k as u8)
                        .unwrap_or(fno);
                    if sg.text.trim_end_matches(' ').is_empty() && !sg.look.underline {
                        continue;
                    }
                    // Letters the face lacks (Japanese in a Latin face) are pieces of their own in
                    // the face for them (`SHAPE_FACE`): a piece is drawn in one face
                    let has = |ch: char| name.map_or(ch.is_ascii() || other == 0, |n| typeset::font::family_has(n, ch));
                    let chars: Vec<char> = sg.text.chars().collect();
                    let mut px = x + sg.x_mm;
                    for part in chars.chunk_by(|a, b| has(*a) == has(*b)) {
                        let pw: f32 = part.iter().map(|ch| adv(&sg.look, *ch) * scale).sum();
                        l1.text_kazari(&part.iter().collect::<String>(), rpt, px, y_top - g.base_mm + rise, c, sg.look.bold,
                                       if has(part[0]) { f } else { other }, pw,
                                       sg.look.underline, sg.look.strike, 0.0, sg.look.italic);
                        px += pw;
                    }
                }
            }
        }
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
        for (c, na) in [(0u32, None), (1, Some("明朝")), (2, Some("ゴシック"))] {
            g.set(Pos::new(0, c), Cell {
                formula: None,
                value: Value::Text("あ".into()),
                fmt: CellFormat { font: na.map(str::to_string), ..Default::default() },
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
        let hiku = |align| -> Vec<f32> {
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
        let hidari = hiku(book::HAlign::Left);
        let waru = hiku(book::HAlign::Distribute);
        assert_eq!(waru.len(), 2, "字を1つずつ置いていない: {waru:?}");
        let haba_h = hidari.iter().cloned().fold(0.0f32, f32::max)
            - hidari.iter().cloned().fold(f32::MAX, f32::min);
        let haba_w = waru.iter().cloned().fold(0.0f32, f32::max)
            - waru.iter().cloned().fold(f32::MAX, f32::min);
        assert!(haba_w > haba_h * 2.0, "広がっていない: 左詰め {haba_h} / 割付 {haba_w}");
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
        let mut ookisa: Vec<f32> = leaves.iter()
            .flat_map(|l| l.pieces.iter().map(|x| x.size_pt))
            .collect();
        ookisa.sort_by(|a, b| a.partial_cmp(b).unwrap());
        ookisa.dedup_by(|a, b| (*a - *b).abs() < 0.01);
        assert!(ookisa.iter().any(|v| (v - 6.0).abs() < 0.01),
                "6pt の run が 6pt で置かれていない: {ookisa:?}");
        assert!(ookisa.iter().any(|v| (v - 8.0).abs() < 0.01),
                "セルの 8pt が出ていない: {ookisa:?}");
        // 日本語と英語が別の行に折れていること
        let gyou: std::collections::BTreeSet<i32> = leaves.iter()
            .flat_map(|l| l.pieces.iter().map(|x| (x.y_mm * 10.0) as i32))
            .collect();
        assert!(gyou.len() >= 2, "セルの中の改行で行が分かれていない");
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
        for (haba, pt) in [(2.125, 13.0), (3.125, 19.0), (5.75, 34.0), (7.0, 42.0), (12.5, 75.0)] {
            let deta = mac.chars_to_mm(haba);
            let mm = pt * 25.4 / 72.0;
            assert!((deta - mm).abs() < 0.05, "幅 {haba} は Mac で {pt}pt のはずが {deta}mm");
        }
        // A column with no width is 8 digits and 5 points on a Mac: 53pt
        // (column A of Hino City's labour ledger, matching Excel's PDF)
        let kitei = mac.default_mm(8.0);
        assert!((kitei - 53.0 * 25.4 / 72.0).abs() < 0.05, "既定の列幅が 53pt でない: {kitei}mm");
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
        for (pt, machi) in [(18.75, 18.0), (22.5, 22.0), (37.5, 37.0), (16.5, 16.0), (13.5, 13.0)] {
            let mm = |p: f32| p * 25.4 / 72.0;
            assert!((super::kirisute_mm(pt, &mac) - mm(machi)).abs() < 0.02, "Mac: {pt}pt should be {machi}pt");
            assert!((super::kirisute_mm(pt, &win) - mm(pt)).abs() < 0.02, "Windows: {pt}pt should stay");
        }
        let mut g = Grid { name: "行".into(), ..Default::default() };
        g.default_row_height = Some(18.75);
        assert!((super::gyou_mm(&g, 0, &mac) - 18.0 * 25.4 / 72.0).abs() < 0.02);
        assert!((super::gyou_mm(&g, 0, &win) - 18.75 * 25.4 / 72.0).abs() < 0.02);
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
            overflow_cols(&g, &setup, &[String::new()], &Habakei::default(), 1, g.print_extent().1)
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
        let ue = |v: bool| -> f32 {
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
        let (ue0, ue1) = (ue(false), ue(true));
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
            theme: Vec::new(),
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
            theme: Vec::new(),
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
            theme: Vec::new(),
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
            &PrintSetup { areas: Vec::new(), margins_mm: Some((10.0, 10.0, 10.0, 10.0)) , date1904: false, col_basis: book::ColBasis::default(), default_pt: 11.0, theme: Vec::new(), default_font: String::new(), as_libreoffice: false },
            &mut narrow).unwrap();
        let mut wide = Vec::new();
        sheet_to_pdf(&s, &data, Paper::default(),
            &PrintSetup { areas: Vec::new(), margins_mm: Some((10.0, 10.0, 100.0, 100.0)) , date1904: false, col_basis: book::ColBasis::default(), default_pt: 11.0, theme: Vec::new(), default_font: String::new(), as_libreoffice: false },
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
        let oku = |s: &mut Grid, r: u32, c: u32| {
            s.set(Pos::new(r, c), Cell {
                formula: None, value: Value::Number(1.0), fmt: Default::default() });
        };
        for r in 0..10 {
            for c in 0..40 {
                oku(&mut s, r, c);
            }
        }
        // ここで紙を変えます。**この下は左端の列にしか字がありません**
        // (注記の行)。列で割った右側の紙には、何も掛かりません
        s.row_breaks = vec![10];
        for r in 10..15 {
            oku(&mut s, r, 0);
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
mod zukei_tests {
    use super::*;

    fn hako(kind: &str) -> book::SheetShape {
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
        let mut sp = hako("donut");
        sp.dash = Some("dash".into());
        let leaf = shapes_leaf(&[(sp, 20.0, 200.0)], Paper::default());
        assert!(leaf.polys.is_empty() && leaf.rules.is_empty());
        let fill = leaf.paths.iter().find(|p| p.fill.is_some()).expect("a fill");
        assert_eq!(fill.suji.iter().filter(|s| matches!(s, pdfw::Suji::Ugoku(..))).count(), 2);
        assert_eq!(leaf.paths.iter().filter(|p| p.stroke.is_some() && p.dash.len() == 2 && p.suji.len() > 20).count(), 2);
        // The sides of a cube are darker and lighter than its front
        let cube = shapes_leaf(&[(hako("cube"), 20.0, 200.0)], Paper::default());
        let mut fills: Vec<_> = cube.polys.iter().map(|p| (p.rgb.0 * 255.0).round() as i32).collect();
        fills.sort();
        assert_eq!(fills, [177, 221, 228]);
    }

    /// The dashes around a photo go on over the corners: sides shorter than a dash do not make a
    /// solid line
    #[test]
    fn dashes_go_on_from_side_to_side() {
        let mut run = DashRun::new(&[1.0, 1.0]);
        let mut on = 0.0;
        for i in 0..40 {
            for [p, q] in run.side((i as f32 * 0.25, 0.0), ((i + 1) as f32 * 0.25, 0.0)) {
                assert!(((p.0 + 0.01).floor() as u32).is_multiple_of(2), "{p:?}");
                on += q.0 - p.0;
            }
        }
        assert!((on - 5.0).abs() < 0.01, "{on}");
        assert_eq!(DashRun::new(&[0.0, 0.0]).side((0.0, 0.0), (1.0, 0.0)).len(), 1);
    }

    /// **図形だけの紙面が組める。** シートを通しません
    #[test]
    fn shapes_alone_make_a_page() {
        let leaf = shapes_leaf(&[(hako("rect"), 20.0, 200.0)], Paper::default());
        assert_eq!(leaf.size_mm, Some((210.0, 297.0)));
        assert!(!leaf.polys.is_empty(), "塗りが出ていない");
        assert!(leaf.paths.iter().any(|p| p.stroke.is_some()), "no outline");
    }

    /// A gradient from top to bottom (90 degrees) runs from the top edge of
    /// the box to its bottom edge
    #[test]
    fn a_linear_gradient_runs_across_the_box() {
        let mut sp = hako("rect");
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
        let mut sp = hako("path");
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
        let starts = leaf.paths[0].suji.iter().filter(|s| matches!(s, pdfw::Suji::Ugoku(..))).count();
        assert_eq!(starts, 2, "outlines joined: {:?}", leaf.paths[0].suji);
        assert!(!leaf.paths[0].fill_gusuu, "a hole comes from the winding (nonzero)");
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
        let tameshi = |ht: f32| -> Vec<f32> {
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
        let y = tameshi(30.0);
        assert_eq!(y.len(), 3, "3つとも描けていない");
        assert!(y[0] < y[1] && y[1] < y[2], "揃えで高さが変わっていない: {y:?}");
        assert!((y[1] - y[0] - (y[2] - y[1])).abs() < 0.05,
                "空きを等分していない: {y:?}");
        // 詰まったセル(11.25pt)でも、字がセルの上へ出ない
        let ht = 11.25f32;
        let masu = ht * 25.4 / 72.0;
        let y = tameshi(ht);
        let soko = 297.0 - 20.0 - masu; // 上余白 20mm の紙の1行目
        for v in &y {
            // 足の位置から字の頭まで(8pt の 0.9em ぶん)を見ます
            let atama = v - soko + 8.0 * 0.9 * 25.4 / 72.0;
            assert!(atama <= masu + 0.05,
                    "字がセルの上へ出た: 頭{atama:.2}mm セル{masu:.2}mm");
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
        let x = leaves[1].paths.iter().flat_map(|p| &p.suji).filter_map(|s| match s { pdfw::Suji::Ugoku(x, _) => Some(*x), _ => None }).fold(f32::MAX, f32::min);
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
        let colw = g.col_haba_mm(0, &book::ColBasis::default());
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
        let colw = g.col_haba_mm(0, &book::ColBasis::default());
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
        let colw = g.col_haba_mm(0, &book::ColBasis::default());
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
        let colw = g.col_haba_mm(0, &basis);
        let setup = PrintSetup { date1904: false, col_basis: basis, ..Default::default() };
        let leaves = sheet_leaves(&g, Paper::default(), &setup).expect("not laid out");
        assert_eq!(leaves.len(), 2);
        let texts = |l: &pdfw::Leaf| -> Vec<pdfw::Piece> {
            l.pieces.iter().filter(|p| p.text.contains("求")).cloned().collect()
        };
        let (a, b) = (texts(&leaves[0]), texts(&leaves[1]));
        assert!(!a.is_empty(), "the text is not on the first page");
        let ml = a[0].x_mm - colw - MASU_PAD_MM;
        for p in &a {
            let [x, _, w, _] = p.clip.expect("the text is not cut at the page's columns");
            assert!((x - ml).abs() < 0.1 && (x + w - (ml + 2.0 * colw)).abs() < 0.1, "cut at {x}..{}", x + w);
        }
        // On the second page it starts left of the margin, by columns A and B
        // less the text's padding, and shows from the margin up to E
        assert!(!b.is_empty(), "the rest of the text is not on the second page");
        let start = b.iter().map(|p| p.x_mm).fold(f32::MAX, f32::min);
        assert!((start - (ml - colw + MASU_PAD_MM)).abs() < 0.1, "the rest starts at {start}");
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
            let colw = g.col_haba_mm(0, &basis);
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
        let colw = g.col_haba_mm(0, &basis);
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
        let mut yoko: Vec<f32> = leaf
            .rules
            .iter()
            .filter(|r| (r.y1_mm - r.y2_mm).abs() < 0.01)
            .map(|r| r.y1_mm)
            .collect();
        yoko.sort_by(f32::total_cmp);
        yoko.dedup_by(|a, b| (*a - *b).abs() < 0.01);
        assert_eq!(yoko.len(), 2, "結合の中に横線が出た: {yoko:?}");
    }

    /// **テキストボックスの余白は文書が決める。**
    ///
    /// 左 1.5mm の決め打ちで、縦はどの箱も真ん中に寄せていました。
    /// DrawingML の既定は左右 0.1インチ(2.54mm)・上下 0.05インチ(1.27mm)、
    /// 縦の寄せは上です。内閣府の調査票の担当欄の字が、箱の縁に寄って
    /// 上下の真ん中に浮いていました(2026-08-31 発注者)。
    #[test]
    fn a_text_box_keeps_the_inset_the_file_asks_for() {
        let plain = hako("rect");
        let hako = |ins: (f32, f32, f32, f32), anchor: book::TextAnchor| {
            let mut sp = hako("rect");
            sp.text = Some("あ".into());
            sp.text_fmt.ins_mm = ins;
            sp.text_fmt.anchor = anchor;
            let leaf = shapes_leaf(&[(sp, 20.0, 200.0)], Paper::default());
            let p = leaf.pieces.first().expect("字が無い").clone();
            (p.x_mm, p.y_mm)
        };
        let kitei = book::TextFmt::default().ins_mm;
        assert!((kitei.0 - 2.54).abs() < 0.01, "左の既定が {} mm", kitei.0);
        assert!((kitei.2 - 1.27).abs() < 0.01, "上の既定が {} mm", kitei.2);
        // 左の余白を広げたら、字も右へ動く
        let (x0, _) = hako(kitei, book::TextAnchor::Top);
        let (x1, _) = hako((10.0, 2.54, 1.27, 1.27), book::TextAnchor::Top);
        assert!((x1 - x0 - (10.0 - 2.54)).abs() < 0.05, "左の余白が効いていない");
        // In a circle the text starts inside the round of it
        let mut round = book::SheetShape { kind: "ellipse".into(), ..plain.clone() };
        round.text = Some("あ".into());
        let (w, h) = (round.width_px * 25.4 / 96.0, round.height_px * 25.4 / 96.0);
        let at = shapes_leaf(&[(round, 20.0, 200.0)], Paper::default()).pieces.first().expect("no letters").x_mm;
        assert!((at - x0 - book::spec_text_ins("ellipse", w, h, &[]).0).abs() < 0.05, "{at} {x0}");
        // 上・中・下で高さが変わる
        let (_, yt) = hako(kitei, book::TextAnchor::Top);
        let (_, ym) = hako(kitei, book::TextAnchor::Middle);
        let (_, yb) = hako(kitei, book::TextAnchor::Bottom);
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
        let naname: Vec<&pdfw::Rule> = leaf
            .rules
            .iter()
            .filter(|r| (r.x1_mm - r.x2_mm).abs() > 0.5 && (r.y1_mm - r.y2_mm).abs() > 0.5)
            .collect();
        assert_eq!(naname.len(), 1, "斜めの線が {} 本", naname.len());
        // 左上から右下へ(x が増えるほど y が減る)
        let r = naname[0];
        assert!((r.x2_mm - r.x1_mm) * (r.y2_mm - r.y1_mm) < 0.0, "向きが逆");
        // 結合の2列2行ぶんを渡っていること
        let cw = g.col_haba_mm(0, &setup.col_basis);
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
        let cw = col_print_mm(&setup.col_basis, g.col_haba_mm(0, &setup.col_basis), 1.0);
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
        let cw = col_print_mm(&setup.col_basis, g.col_haba_mm(0, &setup.col_basis), 1.0);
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
        let ji: std::collections::BTreeSet<char> = "あ".chars().collect();
        let h = Habakei::new(std::slice::from_ref(&d), &[], &ji);
        let face = ttf_parser::Face::parse(&d, 0).expect("解けない");
        let em = face.units_per_em() as f32;
        let matomo = (f32::from(face.ascender()) - f32::from(face.descender())) / em;
        assert!((h.okuri_em(0) - matomo).abs() < 0.001,
                "行送りが書体の値でない: {} 対 {matomo}", h.okuri_em(0));
        // 決め打ちの 1.2 ではないこと。
        //
        // 前は「1.15 から 1.25 の間に入らない」で見ていました。梅明朝を
        // この機械に入れたら 1.165em で、書体から取っているのに落ちます
        // (2026-09-09)。上の行で書体の値と突き合わせているので、ここは
        // 1.2 ちょうどでないことだけ見ます
        assert!((h.okuri_em(0) - 1.2).abs() > 1e-4,
                "1.2 の決め打ちのまま: {}", h.okuri_em(0));
        // 下がりは descent。8pt なら 1mm を大きく下回ります
        let s = h.sagari_mm(0, 8.0);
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
        let paper = Paper::hitoshii(210.0, 140.0, 20.0);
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
        let p = okuri_em_na(Some("ＭＳ Ｐ明朝")).expect("ＭＳ Ｐ明朝 の行の高さが引けない");
        let nashi = okuri_em_na(Some("ＭＳ 明朝")).expect("ＭＳ 明朝 の行の高さが引けない");
        assert!((p - nashi).abs() < 1e-6, "ＭＳ Ｐ明朝 {p} と ＭＳ 明朝 {nashi} で違う");
        assert!(p > 1.0, "置き替え先の 1.0em に落ちたまま: {p}");
        let g = okuri_em_na(Some("ＭＳ Ｐゴシック")).expect("ＭＳ Ｐゴシック の行の高さが引けない");
        assert!((g - okuri_em_na(Some("ＭＳ ゴシック")).unwrap()).abs() < 1e-6, "ゴシックで違う: {g}");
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
        assert!((masu_hiraki_mm(mm(12.92), 10.0, false, 1.0) - mm(14.0)).abs() < 1e-4,
                "10pt の間隔が {}mm(14 点 = {}mm のはず)",
                masu_hiraki_mm(mm(12.92), 10.0, false, 1.0), mm(14.0));
        // メイリオ 12pt。書体の高さ 18 点の方が広いので、そちらを使う
        assert!((masu_hiraki_mm(mm(18.0), 12.0, false, 1.0) - mm(18.0)).abs() < 1e-4,
                "12pt の間隔が {}mm(18 点のはず)", masu_hiraki_mm(mm(18.0), 12.0, false, 1.0));
    }

    /// **Windows Excel steps the lines of a cell by the size + 1.2pt** for the
    /// ＭＳ fonts (2026-12-16, Windows Excel PDFs of the corpus).
    #[test]
    fn windows_excel_steps_cell_lines_by_size_plus_1_2pt() {
        let mm = |pt: f32| pt * 25.4 / 72.0;
        for (size, step) in [(6.0, 7.2), (9.0, 10.2), (10.0, 11.16), (11.0, 12.24)] {
            let h = masu_hiraki_mm(mm(size * 1.292), size, true, 1.0);
            let h79 = masu_hiraki_mm(mm(size * 0.79 * 1.292), size * 0.79, true, 0.79);
            assert!((h79 - mm(step * 0.79)).abs() < 1e-3, "{size}pt at 79%");
            assert!((h - mm(step)).abs() < 1e-3, "{size}pt: {} pt, want {step}", h * 72.0 / 25.4);
        }
        // A tall font (Meiryo, 1.5 em) keeps its own height
        assert!((masu_hiraki_mm(mm(18.0), 12.0, true, 1.0) - mm(18.0)).abs() < 1e-4);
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
        let paper = Paper::hitoshii(210.0, 213.5, 20.0);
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
        assert!((MASU_PAD_MM - 0.529).abs() < 0.002, "{MASU_PAD_MM}");
        // 15.65mm のセルに、8.12pt の「10,893,085」(4.609em = 13.20mm)が入る
        let iru = 13.20;
        assert!(15.65 - 2.0 * MASU_PAD_MM > iru, "8桁の数が入らない");
        // 前の 3.0mm では入りませんでした
        assert!(15.65 - 3.0 < iru, "前の余白でも入ってしまう(試験が効かない)");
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
        let hiku = |n: f64, haba: f32| -> String {
            let mut g = Grid { name: "見本".into(), ..Default::default() };
            g.set_col_xlsx(0, haba, &book::ColBasis::default());
            g.set(book::Pos::new(0, 0), book::Cell {
                formula: None, value: Value::Number(n), fmt: Default::default() });
            // この試験の幅と桁の対応は 9.5pt の字で決めてある(標準は 11pt に変えた。
            // 2026-09-08)。字の大きさを固定して、桁を落とす仕組みだけを見る
            let setup = PrintSetup { default_pt: 9.5, ..Default::default() };
            let leaves = sheet_leaves(&g, Paper::default(), &setup).unwrap();
            leaves.iter().flat_map(|l| l.pieces.iter()).map(|p| p.text.clone()).collect()
        };
        // 幅があれば有効数字15桁のまま
        assert_eq!(hiku(1.0 / 3.0, 22.0), "0.333333333333333");
        // 狭くなったら桁を落とす。`#` にはしない
        for haba in [6.0f32, 8.0, 10.0, 13.0] {
            let s = hiku(1.0 / 3.0, haba);
            assert!(s.starts_with("0.3"), "桁を落としていない({haba}): {s}");
            assert!(!s.contains('#'), "桁を落とせるのに # にした({haba}): {s}");
        }
        // 整数の側が入らなければ指数の形へ
        assert_eq!(hiku(1.0 / 3.0 * 10000000.0, 6.0), "3E+06");
        assert_eq!(hiku(123456789012345.0, 6.0), "1E+14");
        // **0 でない数を 0 と見せない。** 有効数字は1桁は残す
        let s = hiku(0.000012345, 6.0);
        assert_ne!(s, "0", "0 でない数を 0 と出した");
        assert_eq!(s, "1E-05");
        // いちばん短い形でも入らなければ、入らないと知らせる
        assert!(hiku(123456789012345.0, 3.0).contains('#'), "入らないのに数を出した");
    }

    /// **A bold `#` is wider than a regular one**, so fewer fit: the bold
    /// 14pt `¥640,200` of the sample estimate is 6 `#` in a column of 10
    /// digits (Excel 16.0.20527, 2026-11-04); at the regular width it was 7
    /// in the sample file
    #[test]
    fn a_bold_hash_is_wider_than_a_regular_one() {
        let hashes = |bold: bool| -> usize {
            let basis = book::ColBasis::default().excel_print("游ゴシック", 0.5562 * 11.0);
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
        let mut sp = hako("rect");
        // 改行を持たない長い段落。箱は 120px なので、1行には少ししか入りません
        sp.text = Some("あ".repeat(200));
        let leaf = shapes_leaf(&[(sp, 20.0, 200.0)], Paper::default());
        let ji: usize = leaf.pieces.iter().map(|p| p.text.chars().count()).sum();
        assert_eq!(ji, 200, "字が落ちている");
        assert!(leaf.pieces.len() > 10, "1行のまま描いている: {} 行", leaf.pieces.len());
        // どの行も箱の幅に収まっていること
        let hidari = leaf.pieces.iter().map(|p| p.x_mm).fold(f32::MAX, f32::min);
        let migi = leaf.pieces.iter().map(|p| p.x_mm + p.w_mm).fold(f32::MIN, f32::max);
        assert!(migi - hidari < 34.0, "箱からはみ出した: {:.1}mm", migi - hidari);
    }

    /// **角丸は四角より点が多い。** 紙だけ四角に落ちていたのを直した所です
    /// (2026-08-29)。同じ大きさで点の数が同じなら、また四角に戻っています
    #[test]
    fn a_round_rect_is_not_a_plain_rect() {
        let kado = shapes_leaf(&[(hako("roundRect"), 20.0, 200.0)], Paper::default());
        let shikaku = shapes_leaf(&[(hako("rect"), 20.0, 200.0)], Paper::default());
        let ten = |l: &pdfw::Leaf| l.polys.first().map(|p| p.points.len()).unwrap_or(0);
        assert!(ten(&shikaku) > 0 && ten(&kado) > ten(&shikaku),
            "角丸が四角のまま: 角丸 {} 点 / 四角 {} 点", ten(&kado), ten(&shikaku));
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
            let mut sp = hako("line");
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
            let leaf = shapes_leaf(&[(hako(kind), 20.0, 200.0)], Paper::default());
            assert!(
                !leaf.polys.is_empty() || !leaf.rules.is_empty(),
                "紙が {kind} を描けていない"
            );
            assert!(!hako(kind).to_svg().is_empty(), "画面が {kind} を描けていない");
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

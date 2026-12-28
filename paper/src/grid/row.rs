//! One row of a sheet on the paper

use super::*;
use book::BStyle;

/// One row of one paper, and what it is drawn with. **The columns need not follow one another**:
/// `cols` lists the columns of this paper from the left, and a paper that repeats title columns
/// begins with columns from elsewhere. `col_x` and `col_mm` go with that list (`col_x` has one
/// more)
#[derive(Clone, Copy)]
pub(super) struct Row<'a> {
    pub grid: &'a Grid,
    pub r: u32,
    pub y_top: f32,
    pub rh: f32,
    pub ml: f32,
    pub cols: &'a [u32],
    pub col_x: &'a [f32],
    pub col_mm: &'a [f32],
    pub scale: f32,
    pub cond_prep: &'a [(book::CondRule, book::CondAux)],
    pub date1904: bool,
    /// The names of the faces to embed: the face a cell names becomes a number
    pub fonts: &'a [String],
    /// The widths of the letters in each face: text is measured in the face it is drawn in
    pub advances: &'a Advances,
    /// The width of a digit (pixels), which turns a column width into mm
    pub col_basis: book::ColBasis,
    /// The size of the letters of a cell that names none (pt)
    pub default_pt: f32,
    /// Stretches of text whose place is wanted ([`WantText`])
    pub want_text: &'a WantText,
    /// The theme colours, for the tables' styles
    pub theme: &'a [String],
    pub cell_styles: &'a [(String, book::CellFormat)],
    pub sparklines: &'a [book::sparkline::Sparkline],
    /// The workbook's default font's name ("" when it names none)
    pub default_font: &'a str,
    /// LibreOffice's rules where they differ from Excel's
    pub as_libreoffice: bool,
}

/// One cell of the row, with the look that holds for it
#[derive(Clone, Copy)]
struct Slot<'a> {
    row: Row<'a>,
    p: book::Pos,
    c: u32,
    /// Its left edge and its width
    x: f32,
    cw: f32,
    /// Its text runs on from the page before
    ghost: bool,
    cell: &'a book::Cell,
    /// The format it is drawn with: the cell's own over the style of its table
    fmt: &'a book::CellFormat,
    borders: book::Borders,
    /// What the conditional formats give
    ck: &'a typeset::look::CondResolved,
    fill: Option<&'a str>,
    colour: Option<&'a str>,
    bold: bool,
    /// The size of the cell, or of its merged area when it is the area's first cell
    ma_w: f32,
    ma_h: f32,
    /// The width of its icon of an icon set
    icon_mm: f32,
    page_clip: [f32; 4],
}

/// 1つの run の一部(同じ飾りの一続き)
type LinePiece = (String, f32, Option<String>, f32, RunLook);

/// One line of a border, from corner to corner (mm)
fn border(ink: &mut Ink<'_>, (x1, y1, x2, y2): (f32, f32, f32, f32), style: BStyle, scale: f32, as_libreoffice: bool, c: (f32, f32, f32)) {
    let w = style.print_pt(scale) * 25.4 / 72.0;
    if style == BStyle::Double {
        // Two lines with a gap of one line between them
        let len = (x2 - x1).hypot(y2 - y1).max(1e-6);
        let (nx, ny) = ((y1 - y2) / len * w, (x2 - x1) / len * w);
        ink.line(x1 + nx, y1 + ny, x2 + nx, y2 + ny, w, c);
        ink.line(x1 - nx, y1 - ny, x2 - nx, y2 - ny, w, c);
        return;
    }
    let dash = if as_libreoffice {
        let kind = match style {
            BStyle::Dotted => 1,
            BStyle::Dashed | BStyle::MediumDashed => 2,
            BStyle::DashDot | BStyle::MediumDashDot | BStyle::SlantDashDot => 3,
            BStyle::DashDotDot | BStyle::MediumDashDotDot => 4,
            _ => 0,
        };
        crate::dash_pattern(typeset::ODF_DASH + kind, w).filter(|_| kind > 0)
    } else {
        let d = style.print_dashes();
        (!d.is_empty()).then(|| d.iter().map(|k| k * w).collect())
    };
    ink.line_dash(x1, y1, x2, y2, w, c, 1.0, dash);
}

/// The faces the text of a cell is drawn in, and the heights and widths in them
struct Faces<'a> {
    fonts: &'a [String],
    advances: &'a Advances,
    /// The face the cell names
    font: Option<String>,
    fno_cell: u8,
    /// The cell's text is bold, italic
    look: (bool, bool),
    /// The size of the cell's letters
    pt: f32,
    windows: bool,
    scale: f32,
}

impl Faces<'_> {
    fn fno_of(&self, rf: &Option<String>) -> u8 {
        rf.as_deref()
            .and_then(|n| self.fonts.iter().position(|x| x == n))
            .map(|k| k as u8)
            .unwrap_or(self.fno_cell)
    }

    /// **半角だけ別の書体で組む書体**(ＭＳ Ｐ明朝・ＭＳ Ｐゴシック)
    /// は、半角の番号がもう1つ並んでいます(2026-08-31 発注者)。
    /// 無ければ元の番号のままです
    fn cjk_face_of(&self, fno: u8) -> u8 {
        self.fonts
            .get(fno as usize)
            .and_then(|n| {
                let wanted_name = format!("{n}{HALF_WIDTH_MARK}");
                self.fonts.iter().position(|x| *x == wanted_name)
            })
            .map(|k| k as u8)
            .unwrap_or(fno)
    }

    /// その字を描く書体の番号。半角は上の相手へ振り分けます
    fn letter_face(&self, fno: u8, ch: char) -> u8 {
        if ch.is_ascii() { self.cjk_face_of(fno) } else { fno }
    }

    /// The face a letter is drawn in: a letter the named face lacks (Japanese in a cell in
    /// Calibri) is drawn in the first one, and the letters it has stay in it. The whole
    /// stretch went to the first face, and was measured in the named one (2026-12-26). Bold and
    /// italic letters are in the bold and italic face of the family when the book has it
    fn draw_fno(&self, fno: u8, ch: char, look: (bool, bool)) -> u8 {
        let f = self.letter_face(fno, ch);
        let f = if f != 0 && !self.advances.has(f as usize, ch) && self.advances.has(0, ch) { 0 } else { f };
        self.advances.styled(f, ch, look)
    }

    /// Whether the letters of a run are bold and italic
    fn look_of(&self, l: &RunLook) -> (bool, bool) {
        (l.1.unwrap_or(self.look.0), l.2.unwrap_or(self.look.1))
    }

    /// セルの書体で、字ごとに測ります(半角は相手の書体で)
    fn cell_width(&self, t: &str, p: f32) -> f32 {
        t.chars().map(|c| self.advances.letter_mm(self.draw_fno(self.fno_cell, c, self.look) as usize, c, p)).sum()
    }

    /// 1行ぶんの幅(mm)。かけらごとの大きさで測ります
    fn line_width(&self, g: &[LinePiece]) -> f32 {
        g.iter()
            .map(|(t, rp, rf, _, l)| {
                let (f, look) = (self.fno_of(rf), self.look_of(l));
                t.chars().map(|c| self.advances.letter_mm(self.draw_fno(f, c, look) as usize, c, *rp)).sum::<f32>()
            })
            .sum()
    }

    /// **The width a right-aligned line is placed by** leaves out the
    /// full-width spaces at its end; those at its start stay (decided
    /// 2026-09-29). Mac Excel sets the birth-date line of MHLW's
    /// resume form, "…歳）" and two U+3000, with "）" at the cell's
    /// right edge, where we drew it 21pt to the left
    fn right_width(&self, g: &[LinePiece]) -> f32 {
        let mut trailing = 0.0f32;
        'ends_with: for (t, rp, rf, _, l) in g.iter().rev() {
            let (f, look) = (self.fno_of(rf), self.look_of(l));
            for c in t.chars().rev() {
                if c != '\u{3000}' {
                    break 'ends_with;
                }
                trailing += self.advances.letter_mm(self.draw_fno(f, c, look) as usize, c, *rp);
            }
        }
        self.line_width(g) - trailing
    }

    /// 行送りはその行のいちばん大きい字で決めます
    /// **行送りは、その行に出てくる書体の実物から出します**
    /// (2026-08-31。LibreOffice と同じで ascent + descent)
    fn line_height_of(&self, g: &[LinePiece]) -> f32 {
        // **字の無い行も1行ぶんの高さを取ります**(2026-09-01 発注者)。
        // 0 を返していたので、セルの中の空行が高さを持たず、
        // 国税庁の酒税の斜め罫線の見出しで「国税局・都道府県」が
        // 上に詰まっていました
        if g.is_empty() {
            return self.advances.line_step_mm(self.letter_face(self.fno_of(&self.font), 'あ') as usize, self.pt);
        }
        g.iter()
            .map(|(_, rp, rf, _, _)| self.advances.line_step_mm(self.letter_face(self.fno_of(rf), 'あ') as usize, *rp))
            .fold(0.0f32, f32::max)
    }

    /// **行と行の間隔**は、書体の高さと「字の大きさ + 4 点」の高い方です
    /// ([`CELL_LINE_GAP_PT`])。行が1つだけのセルには効きません —
    /// 測ったのは Excel の行と行の間隔で、行の箱そのものの高さでは
    /// ないためです
    fn line_step_of(&self, g: &[LinePiece]) -> f32 {
        if g.is_empty() {
            return cell_line_step_mm(self.line_height_of(g), self.pt, self.windows, self.scale);
        }
        g.iter()
            .map(|(_, rp, rf, _, _)| {
                let o = self.advances.line_step_mm(self.letter_face(self.fno_of(rf), 'あ') as usize, *rp);
                cell_line_step_mm(o, *rp, self.windows, self.scale)
            })
            .fold(0.0f32, f32::max)
    }

    /// How far the letters of the line go under the baseline
    fn descent_of(&self, g: &[LinePiece]) -> f32 {
        g.iter()
            .map(|(_, rp, rf, _, _)| self.advances.descent_mm(self.letter_face(self.fno_of(rf), 'あ') as usize, *rp))
            .fold(0.0f32, f32::max)
    }

    /// The runs of a cell on their lines, and whether each line starts a paragraph (the line
    /// before it is a last line)
    fn lines(&self, runs_of: &[LinePiece], wrap_w: f32) -> (Vec<Vec<LinePiece>>, Vec<bool>) {
        // 行の列。1行は run のかけら(字, 大きさ, 書体)の並び
        let mut rows: Vec<Vec<LinePiece>> = vec![Vec::new()];
        // **その行を、空でも残すか。** セルの中の改行(Alt+Enter)で
        // 作った行は、字が無くても1行ぶんの高さを取ります。折り返しで
        // できた行は、空なら出しません
        let mut kept_spaces: Vec<bool> = vec![true];
        // **The lines come from `book::cell_wrap::line_ranges`**, the routine the
        // row fit counts with too: a Latin word is not split, a space at the end
        // of a line stays there, and a line neither begins with "、" or "）" nor
        // ends with "（" (the character before goes down). The text of all runs is
        // taken together, so that a line may carry more than one run
        let mut para: Vec<(char, f32, usize)> = Vec::new();
        let mut paras: Vec<Vec<(char, f32, usize)>> = Vec::new();
        for (ri, (t, rp, rf, _, l)) in runs_of.iter().enumerate() {
            for ch in t.chars() {
                if ch == '\n' {
                    paras.push(std::mem::take(&mut para));
                } else {
                    para.push((ch, self.advances.letter_mm(self.draw_fno(self.fno_of(rf), ch, self.look_of(l)) as usize, ch, *rp), ri));
                }
            }
        }
        paras.push(para);
        for (pi, para) in paras.iter().enumerate() {
            if pi > 0 {
                // A newline inside the cell (Alt+Enter)
                rows.push(Vec::new());
                kept_spaces.push(true);
            }
            let cs: Vec<(char, f32)> = para.iter().map(|p| (p.0, p.1)).collect();
            for (li, r) in book::cell_wrap::line_ranges(&cs, wrap_w).into_iter().enumerate() {
                if li > 0 {
                    rows.push(Vec::new());
                    kept_spaces.push(false);
                }
                let mut k = r.start;
                while k < r.end {
                    let ri = para[k].2;
                    let mut e = k;
                    let mut now = String::new();
                    while e < r.end && para[e].2 == ri {
                        now.push(para[e].0);
                        e += 1;
                    }
                    let (_, rp, rf, rz, lk) = &runs_of[ri];
                    rows.last_mut().expect("行").push((now, *rp, rf.clone(), *rz, *lk));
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
        rows.retain(|g| {
            let keep = kept_spaces.get(k).copied().unwrap_or(true)
                || g.iter().any(|(t, _, _, _, _)| !t.trim().is_empty());
            if keep {
                starts.push(kept_spaces.get(k).copied().unwrap_or(true));
            }
            k += 1;
            keep
        });
        // 末尾の空の行は出しません(高さだけ取って見えないため)
        while rows.len() > 1 && rows.last().is_some_and(|g| {
            g.iter().all(|(t, _, _, _, _)| t.trim().is_empty())
        }) {
            rows.pop();
            starts.pop();
        }
        (rows, starts)
    }
}

impl<'a> Row<'a> {
    /// Draws the fill, the borders and the values of the cells, the printed gridlines and the row
    /// number
    pub fn draw(&self, ink: &mut Ink<'_>) {
        let Row { grid, r, rh, ml, cols, col_x, col_mm, scale, cond_prep, col_basis, default_pt, theme, cell_styles, .. } = *self;
        self.gridlines(ink);
        // A cell of a table may hold nothing and still take the table's look
        let empty = book::Cell::default();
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
        let page_clip = [ml, -1000.0, col_x[cols.len()], 3000.0];
        for &(c, x, cw, ghost) in &slots {
            let p = book::Pos::new(r, c);
            ink.clip = Some(match (ghost, run_on) {
                (true, Some((_, cut))) => cut,
                _ => page_clip,
            });
            if cw <= 0.0 {
                continue; // 畳んだ列(幅ゼロ)は中身も描かない
            }
            // A place with no cell has the look of its row or column, if they have one
            let line_cell;
            let cell = match grid.cells.get(&p) {
                Some(c) => c,
                None => match grid.line_fmt(p) {
                    Some(f) => {
                        line_cell = book::Cell { fmt: f.clone(), ..Default::default() };
                        &line_cell
                    }
                    None if grid.tables.iter().any(|t| t.contains(p)) => &empty,
                    // A conditional format fills places that hold nothing too
                    None if cond_prep.iter().any(|(rule, _)| rule.contains(p)) => &empty,
                    None => continue,
                },
            };
            let mut tfmt = cell.fmt.clone();
            // The style of a table lies under the cell's own fill, font colour and borders, and
            // under conditional formatting, as Excel lays them
            let style_of = |n: Option<&str>| cell_styles.iter().find(|(s, _)| s == n.unwrap_or("")).map(|(_, f)| f);
            book::table_style::dress(grid, theme, &style_of, p, &mut tfmt);

            // 塗りと文字色。**条件付き書式の当てはめは typeset::look の1本** —
            // 画面(calc/src/view.rs)も同じ関数を通るので、答えは必ず揃う。
            // ここは決まった答えを紙の形に写すだけ
            let ck = typeset::look::resolve_cond(cond_prep, p, &cell.value);
            ck.dress(&mut tfmt);
            let value = |q| grid.cells.get(&q).map_or(Value::Empty, |c| c.value.clone());
            ck.dress_shared(cond_prep, p, value, &mut tfmt.borders);
            let fill = tfmt.fill.clone();
            let of_number = book::format_color(&cell.value, tfmt.number_format.as_deref()).map(String::from);
            let colour = of_number.or_else(|| tfmt.color.clone());
            let bold = tfmt.bold;
            //
            // **カラースケールは 2026-08-14 から紙にも出る。** `ck.fill` が
            // スケールの色も返すので、塗りとして自然に乗った(前は当てはめが
            // 紙と画面の2箇所に分かれていて、紙は物差しの側を丸ごと捨てていた)。
            // 紙は元から塗りを描けるので、足したのは判断だけで仕掛けは要らない
            //
            // **紙に出ないもの**(画面には出る。ここが残る差):
            // - Icons (`ck.icon`) and data bars (`ck.bar`) are drawn, below
            // 塗りは罫線より先に敷く(線を塗り潰さない)。
            //
            // **柄とグラデーションも描きます**(2026-08-31 発注者)。前は
            // `fill`(べた塗りの色)しか見ておらず、柄のセルは前景色の
            // べた塗りに、グラデーションのセルは無地になっていました。
            //
            // 柄は前景色と地の色を混ぜた1色にします([`pattern_colour`])。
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
                        col_print_mm(&col_basis, grid.col_width_mm(c, &col_basis), scale)
                    })
                    .sum();
                ma_h = (tl.row..=br.row)
                    .filter(|r| !grid.row_hidden.contains(r))
                    .map(|r| row_print_mm(grid, r, &col_basis, scale))
                    .sum();
            }
            let icon_mm = if ck.icon.is_some() && !ghost {
                let d0 = if default_pt > 0.0 { default_pt } else { book::DEFAULT_CELL_PT };
                cell.fmt.size_c.map_or(d0, |c| c as f32 / 100.0) * scale * 25.4 / 72.0 * 0.95
            } else {
                0.0
            };
            let slot = Slot {
                row: *self,
                p,
                c,
                x,
                cw,
                ghost,
                cell,
                fmt: &tfmt,
                borders: tfmt.borders,
                ck: &ck,
                fill: fill.as_deref(),
                colour: colour.as_deref(),
                bold,
                ma_w,
                ma_h,
                icon_mm,
                page_clip,
            };
            slot.fill(ink);
            slot.bar(ink);
            slot.icon(ink);
            slot.sparkline(ink);
            slot.edges(ink);
            // 値。結合に呑まれた位置は左上にだけ出る(画面と同じ)
            if grid.covered_by_merge(p) {
                continue;
            }
            slot.clip(ink);
            match &cell.value {
                Value::Bool(b) => slot.tick(ink, *b),
                _ => slot.value(ink),
            }
        }
        ink.clip = None;
    }

    /// The printed gridlines and the row number
    fn gridlines(&self, ink: &mut Ink<'_>) {
        let Row { grid, r, y_top, rh, ml, cols, col_x, as_libreoffice, .. } = *self;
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
    }
}

impl Slot<'_> {
    /// The fill of the cell
    fn fill(&self, ink: &mut Ink<'_>) {
        let Slot { row: Row { grid, y_top, .. }, p, x, ghost, fmt, fill, ma_w, ma_h, page_clip, .. } = *self;
        let in_merge = grid.merges.iter().any(|(a, b)| {
            *a != p && (a.row..=b.row).contains(&p.row) && (a.col..=b.col).contains(&p.col)
        });
        let pattern = fmt.fill_pattern.as_deref();
        // A merged area is filled only over this page's columns: it may
        // run past the page's right edge, or begin on the page before
        let merge_tl = grid.merges.iter().any(|(tl, _)| *tl == p);
        let (fx0, fx1) = (x.max(page_clip[0]), (x + ma_w).min(page_clip[0] + page_clip[2]));
        let (fx, fw) = if merge_tl { (fx0, (fx1 - fx0).max(0.0)) } else { (x, ma_w) };
        if in_merge || (ghost && !merge_tl) || fw <= 0.0 {
            // Filled by the merge's top-left cell; a cell running on from
            // the page before shows only its text
        } else if let Some(g) = fmt.fill_grad.as_ref() {
            fill_gradient(ink, fx, y_top - ma_h, fw, ma_h, g);
        } else if let Some(the_name) = pattern {
            // A pattern without a colour is black (`fgColor`, ECMA-376 18.8.19: automatic)
            let before_mm = fill.and_then(hex_rgb).unwrap_or((0.0, 0.0, 0.0));
            let letters = fmt.fill_bg.as_deref().and_then(hex_rgb).unwrap_or((1.0, 1.0, 1.0));
            ink.fill(fx, y_top - ma_h, fw, ma_h, pattern_colour(the_name, before_mm, letters));
        } else if let Some(c) = fill.and_then(hex_rgb) {
            ink.fill(fx, y_top - ma_h, fw, ma_h, c);
        }
    }

    /// **A data bar** (ECMA-376 18.3.1.28: "a gradated data bar", its
    /// length `typeset::look::bar_share` of the cell's width), under the
    /// borders and the text. Excel draws it `typeset::look::BAR_INSET_PT`
    /// in from the cell's left edge, top and bottom, and from its colour
    /// on the left to white on the right (Excel 16.0.20430, 2026-10-13)
    fn bar(&self, ink: &mut Ink<'_>) {
        let Slot { row: Row { y_top, rh, .. }, x, cw, ghost, ck, .. } = *self;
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
    }

    /// The sparkline of an Excel file in the cell, or in the merged area it begins
    fn sparkline(&self, ink: &mut Ink<'_>) {
        use book::sparkline::Piece;
        let Slot { row: Row { y_top, scale, sparklines, .. }, p, x, ghost, ma_w, ma_h, .. } = *self;
        let Some(s) = sparklines.iter().find(|s| s.at == p && !ghost) else { return };
        // Points of the cell at full size to mm on the paper, whose y runs up
        let k = scale * 25.4 / 72.0;
        let on = |(u, v): (f32, f32)| (x + u * k, y_top - v * k);
        for piece in s.pieces(ma_w / k, ma_h / k) {
            match piece {
                Piece::Line { points, width, colour } => {
                    let steps = points.iter().enumerate().map(|(i, q)| {
                        let (x, y) = on(*q);
                        if i == 0 { pdfw::PathStep::MoveTo(x, y) } else { pdfw::PathStep::LineTo(x, y) }
                    });
                    ink.add_path(pdfw::InkPath { steps: steps.collect(), stroke: hex_rgb(&colour), w_mm: width * k, a: 1.0, ..Default::default() });
                }
                Piece::Dot { at, radius, colour } => {
                    let (x, y) = on(at);
                    let ring = (0..16).map(|i| (i as f32 * std::f32::consts::TAU / 16.0).sin_cos());
                    ink.poly_a(ring.map(|(s, c)| (x + c * radius * k, y + s * radius * k)).collect(), hex_rgb(&colour).unwrap_or_default(), 1.0);
                }
                Piece::Bar { at, size: (w, h), colour } => {
                    let (x, y) = on((at.0, at.1 + h));
                    ink.fill(x, y, w * k, h * k, hex_rgb(&colour).unwrap_or_default());
                }
            }
        }
    }

    /// **An icon of an icon set**: the polygons of `typeset::look::icon_polys`, the
    /// same the screen paints, in a square as high as the cell's text at the left
    /// edge of the cell. The text keeps clear of it (`icon_mm`, used below). An icon
    /// that stands alone is aligned as the text of the cell would be.
    fn icon(&self, ink: &mut Ink<'_>) {
        let Slot { row: Row { y_top, rh, .. }, x, cw, ghost, ck, fmt, icon_mm, .. } = *self;
        if let (false, Some((glyph, c))) = (ghost, ck.icon) {
            if let Some(rgb) = hex_rgb(c) {
                let room = cw - icon_mm - 2.0 * CELL_PAD_MM;
                let (ix, iy) = (x + CELL_PAD_MM + room.max(0.0) * typeset::look::icon_place(ck, fmt.align), y_top - (rh + icon_mm) / 2.0);
                for poly in typeset::look::icon_polys(glyph) {
                    // The paper's y runs up, the polygons' y runs down
                    let pts = poly.iter().map(|&(u, v)| (ix + u * icon_mm, iy + (1.0 - v) * icon_mm)).collect();
                    ink.poly_a(pts, rgb, 1.0);
                }
            }
        }
    }

    /// The borders of the cell, in the width, colour and dashes of their style
    ///
    /// **結合した範囲の内側には引きません**(2026-08-31 発注者)。
    /// Excel は結合を1つのセルとして扱い、外周だけを引きます。セルごとに
    /// 4辺を引いていたので、国税庁の消費税の表の「熊 本」(A63:A67 の
    /// 5行結合)を罫線が4本横切っていました
    fn edges(&self, ink: &mut Ink<'_>) {
        let Slot { row: Row { grid, y_top, rh, scale, as_libreoffice, .. }, p, x, cw, ghost, borders, .. } = *self;
        let inner_w = grid.merges.iter().find(|(a, b)| {
            (a.row..=b.row).contains(&p.row) && (a.col..=b.col).contains(&p.col)
        });
        let b = if ghost { book::Borders::NONE } else { borders };
        self.diagonal(ink, b, inner_w);
        for (e, (x1, y1, x2, y2), at_border) in [
            (b.top, (x, y_top, x + cw, y_top), inner_w.is_none_or(|(a, _)| p.row == a.row)),
            (b.bottom, (x, y_top - rh, x + cw, y_top - rh),
             inner_w.is_none_or(|(_, z)| p.row == z.row)),
            (b.left, (x, y_top, x, y_top - rh), inner_w.is_none_or(|(a, _)| p.col == a.col)),
            (b.right, (x + cw, y_top, x + cw, y_top - rh),
             inner_w.is_none_or(|(_, z)| p.col == z.col)),
        ] {
            if e.on && at_border {
                let c = match e.color {
                    Some(v) => (
                        ((v >> 16) & 255) as f32 / 255.0,
                        ((v >> 8) & 255) as f32 / 255.0,
                        (v & 255) as f32 / 255.0,
                    ),
                    None => (0.0, 0.0, 0.0),
                };
                border(ink, (x1, y1, x2, y2), e.style, scale, as_libreoffice, c);
            }
        }
    }

    /// **斜めの罫線**(2026-08-31 発注者)。日本の帳票は表の左上のセルを
    /// 斜めに割り、上と下に別の見出しを入れます。結合のセルでは、結合
    /// ぜんぶを1つのセルとして引きます
    fn diagonal(&self, ink: &mut Ink<'_>, b: book::Borders, inner_w: Option<&(book::Pos, book::Pos)>) {
        let Slot { row: Row { grid, y_top, rh, scale, col_basis, as_libreoffice, .. }, p, x, cw, .. } = *self;
        if b.diag.on {
            let (dx, dy) = inner_w
                .map(|(a, z)| {
                    let w: f32 = (a.col..=z.col)
                        .filter(|c| !grid.col_hidden.contains(c))
                        .map(|c| {
                            col_print_mm(&col_basis, grid.col_width_mm(c, &col_basis), scale)
                        })
                        .sum();
                    let h: f32 = (a.row..=z.row)
                        .filter(|r| !grid.row_hidden.contains(r))
                        .map(|r| row_print_mm(grid, r, &col_basis, scale))
                        .sum();
                    (w, h)
                })
                .unwrap_or((cw, rh));
            // 結合の左上に来たときだけ引きます(呑まれたセルでは引かない)
            if inner_w.is_none_or(|(a, _)| *a == p) {
                let c = match b.diag.color {
                    Some(v) => (
                        ((v >> 16) & 255) as f32 / 255.0,
                        ((v >> 8) & 255) as f32 / 255.0,
                        (v & 255) as f32 / 255.0,
                    ),
                    None => (0.0, 0.0, 0.0),
                };
                if b.diag_down {
                    border(ink, (x, y_top, x + dx, y_top - dy), b.diag.style, scale, as_libreoffice, c);
                }
                if b.diag_up {
                    border(ink, (x, y_top - dy, x + dx, y_top), b.diag.style, scale, as_libreoffice, c);
                }
            }
        }
    }

    /// Single-line text is cut at the first filled cell beside it, as
    /// Excel does: on the right for left-aligned text, on the left for
    /// right-aligned text, on both sides for centred text. Only the
    /// x-range of the clip changes; later code narrows its y-range.
    fn clip(&self, ink: &mut Ink<'_>) {
        let Slot { row: Row { grid, r, ml, cols, col_x, .. }, c, ghost, cell, .. } = *self;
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
                for j in i + 1..cols.len() {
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
    }

    /// Bool はチェックボックスとして紙にも出す(画面と一致)。
    /// ☑/☐ の字は日本語フォントに無い(Noto CJK 実測)ので、
    /// 文字ではなく線で描く — 豆腐を刷らない
    fn tick(&self, ink: &mut Ink<'_>, b: bool) {
        let Slot { row: Row { y_top, rh, .. }, x, .. } = *self;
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
        if b {
            for (x1, y1, x2, y2) in [
                (bx + s * 0.2, by + s * 0.5, bx + s * 0.45, by + s * 0.2),
                (bx + s * 0.45, by + s * 0.2, bx + s * 0.85, by + s * 0.85),
            ] {
                ink.line(x1, y1, x2, y2, 0.3, TICK_INK);
            }
        }
    }

    /// The value of the cell as text: how large, in which faces and on which lines, then the lines
    fn value(&self, ink: &mut Ink<'_>) {
        let Slot { row: Row { grid, date1904, .. }, cell, fmt, ck, .. } = *self;
        let shown = format_value(&cell.value, fmt.number_format.as_deref(), date1904);
        // A bar or an icon set with showValue="0" prints no text
        if shown.is_empty() || ck.hide_value || grid.hides_zero(&cell.value) {
            return;
        }
        let spaced = book::format_spaced(&cell.value, fmt.number_format.as_deref(), date1904);
        self.text(ink, shown, spaced.as_ref());
    }

    /// A text of the cell; `spaced`: the gaps and the filling of its number format
    fn text(&self, ink: &mut Ink<'_>, mut shown: String, spaced: Option<&book::Spaced>) {
        let Slot { row: Row { y_top, scale, fonts, advances, col_basis, default_pt, default_font, as_libreoffice, .. }, x, cell, colour, ma_w, ma_h, icon_mm, page_clip, .. } = *self;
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
        let mut faces = Faces { fonts, advances, font: cell.fmt.font.clone(), fno_cell, look: (self.bold, self.fmt.italic), pt, windows: col_basis.dpi == 96.0, scale };
        // One step of indentation is three spaces of the standard font (`book::row_fit::indent_pt`);
        // LibreOffice scales it with the page. Only left, right and distributed text has it (ECMA-376
        // 18.8.1), and it leaves less room for the text
        let ind = if matches!(
            cell.fmt.align,
            HAlign::Left | HAlign::Right | HAlign::Distribute | HAlign::General
        ) {
            let step = book::row_fit::indent_pt(default_font, default_pt) * 25.4 / 72.0;
            f32::from(cell.fmt.indent) * if as_libreoffice { step * scale } else { step }
        } else {
            0.0
        };
        // Upright text (90 degrees) runs along the height of the cell, and a slanted one has
        // no edge to stop at
        let turned = book::turned::angle(cell.fmt.rotation);
        let inner = match turned {
            Some(d) if d.abs() > 89.9 => ma_h - 2.0 * CELL_PAD_MM,
            Some(_) => f32::INFINITY,
            None => ma_w - 2.0 * CELL_PAD_MM - ind - icon_mm,
        }
        .max(pt * 25.4 / 72.0);
        // Excel wraps a justified or distributed cell even without wrapText
        // (checked 2026-12-15, Microsoft 365)
        let wrap_on = cell.fmt.wrap || matches!(cell.fmt.align, HAlign::Justify | HAlign::Distribute);
        let mut pt = pt;
        self.fit(&faces, &mut shown, &mut pt, inner, wrap_on);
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
        let lowered = if cell.fmt.subscript {
            pt *= 0.58;
            pt * 25.4 / 72.0 * 0.08
        } else if cell.fmt.superscript {
            let rise = pt * 25.4 / 72.0 * 0.33;
            pt *= 0.58;
            -rise
        } else {
            0.0
        };
        faces.pt = pt;
        if cell.fmt.rotation == Some(255) {
            self.stacked(ink, &faces, &shown);
            return;
        }
        // (a number that does not fit is `###`, without gaps)
        let spaced = spaced.filter(|s| s.joined() == shown && turned.is_none());
        if let Some(book::Spaced { before, after, left: Some((l, sign)), text }) = spaced {
            // The two ends of a filled cell are set each to its side
            let mut l = l.clone();
            let room = inner - [before, &l, text, after].iter().map(|t| faces.cell_width(t, pt)).sum::<f32>();
            let one = advances.letter_mm(faces.draw_fno(fno_cell, *sign, faces.look) as usize, *sign, pt);
            if *sign != ' ' && one > 0.0 {
                l.extend(std::iter::repeat_n(*sign, (room / one).max(0.0) as usize));
            }
            for (t, align, gaps) in [
                (l, HAlign::Left, book::Spaced { before: before.clone(), ..Default::default() }),
                (text.clone(), HAlign::Right, book::Spaced { after: after.clone(), ..Default::default() }),
            ] {
                if !t.is_empty() {
                    let mut cell = cell.clone();
                    cell.fmt.align = align;
                    Slot { cell: &cell, ..*self }.text(ink, t.clone(), Some(&book::Spaced { text: t, ..gaps }));
                }
            }
            return;
        }
        let gap = spaced.map_or(0.0, |s| faces.cell_width(if right { &s.after } else { &s.before }, pt));
        let ind = ind + gap;
        let runs_of = self.runs(&shown, pt);
        let wrap_w = if wrap_on { (inner - WRAP_GRID_MM).max(pt * 25.4 / 72.0) } else { f32::INFINITY };
        let (rows, starts) = faces.lines(&runs_of, wrap_w);
        if rows.is_empty() {
            return;
        }
        // The indentation of right-aligned text is at its right
        // **右揃えは結合した幅の右端に着けます**(2026-09-01 発注者)。
        // 前は自分の列の幅(`cw`)で右端を出していたので、B列とC列を
        // 結合したセルの数が B列の右端に寄り、左隣の数とぶつかって
        // いました。国税庁の酒税の総括表の「1,071」がこれです。
        // 中央揃えと折り返しは前から `ma_w` を見ています
        let tx = if right {
            let w = rows.first().map(|g| faces.right_width(g)).unwrap_or(0.0);
            x + ma_w - CELL_PAD_MM - ind - w
        } else {
            x + CELL_PAD_MM + ind + icon_mm
        };
        // 文字は塗り色で描かれる(PDF の作法)ので、色付きの字は前後で入れ替える
        let c = colour.and_then(hex_rgb).unwrap_or((0.0, 0.0, 0.0));
        // 最後の行だけは箱の高さ、その手前は行と行の間隔で積みます
        let height: f32 = rows[..rows.len() - 1].iter().map(|g| faces.line_step_of(g)).sum::<f32>()
            + faces.line_height_of(&rows[rows.len() - 1]);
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
        let bottom_y = y_top - ma_h; // 結合したぶんの下端
        // The room left over may be negative: a text taller than its cell
        // stays on the cell's top when it is top-aligned and on the middle
        // when it is centred, and the cell cuts what runs out (as
        // `ScOutputData::DrawEditStandard` places it). It was clamped to
        // 0, which put every such text on the cell's bottom
        let free = ma_h - height;
        let above = match cell.fmt.valign {
            book::VAlign::Bottom => 0.0,
            book::VAlign::Middle => free / 2.0,
            book::VAlign::Top | book::VAlign::Distribute => free,
        };
        // **足の下がりは書体から**(2026-08-31)。前は 2.0mm の決め打ちで、
        // 8pt の字なら本当の 0.34mm に対して6倍ちかく浮いていました
        let descent = rows
            .last()
            .map(|g| faces.descent_of(g))
            .unwrap_or(0.0);
        // 下付きはここで下げます(行送りは変えません)
        let ty = bottom_y + above + descent + height - faces.line_height_of(&rows[rows.len() - 1]) - lowered;
        self.guide(ink, &faces, c, bottom_y);
        // **Lines of one cell are cut at the cell's top and bottom**: a
        // wrapped text that is taller than its row does not run into the
        // rows under it (LibreOffice and Excel both cut it)
        if rows.len() > 1 {
            let c0 = ink.clip.unwrap_or(page_clip);
            ink.clip = Some([c0[0], bottom_y, c0[2], ma_h]);
        }
        if let Some(deg) = turned {
            self.turned(ink, &faces, &rows, deg, (right, height), c);
            return;
        }
        self.set_lines(ink, &faces, (&rows, &starts), (tx, ty, inner, ind), right, c);
    }

    /// The lines of a cell that is not turned: aligned or spread over its width, with the places of
    /// the wanted stretches
    fn set_lines(&self, ink: &mut Ink<'_>, faces: &Faces<'_>, (rows, starts): (&[Vec<LinePiece>], &[bool]), (tx, mut ty, inner, ind): (f32, f32, f32, f32), right: bool, c: (f32, f32, f32)) {
        let Slot { row: Row { advances, want_text, .. }, p, x, ghost, cell, fmt, bold, ma_w, .. } = *self;
        // Wanted stretches of this cell's text: (key, first, count, box so far)
        let mut spans: Vec<(String, usize, usize, Option<(f32, f32, f32, f32)>)> = want_text
            .get(&p)
            .map(|v| v.iter().map(|(k, a, n)| (k.clone(), *a, *n, None)).collect())
            .unwrap_or_default();
        // chars set so far, and the box of one char (x, width, baseline, size)
        let mut ci = 0usize;
        let mut measure = |x: f32, w: f32, base: f32, rp: f32, ci: usize| {
            let h = rp * 25.4 / 72.0;
            for (_, a, n, bx) in spans.iter_mut() {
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
        for (group_line, g) in rows.iter().enumerate() {
            let w = faces.line_width(g);
            let mut gx = match cell.fmt.align {
                // **中央揃え**(2026-08-31)。前は左に出ていました。
                // 幅は結合したぶん(`ma_w`)で見ます — 結合の1列目の
                // 幅で中央を出すと、題が紙の左へはみ出します
                HAlign::Center | HAlign::CenterContinuous => x + (ma_w - w) / 2.0,
                _ if right => x + ma_w - CELL_PAD_MM - ind - faces.right_width(g),
                _ => tx,
            };
            // The text of a cell left of this page is drawn here only
            // when it reaches the page; Excel's page two of the quotation
            // has the one address that runs over the break, not the short
            // lines of the cells beside it, which were drawn off the paper
            // and cut away (2026-11-04)
            if ghost && gx + w <= ink.clip.map_or(f32::MIN, |c| c[0]) + 0.01 {
                ty -= faces.line_step_of(g);
                continue;
            }
            // **均等割付は字をセルの幅いっぱいに配ります**(2026-08-31。
            // Fable の指摘5)。役所の表は「清 酒」「合成清酒」のように
            // 区分の列を割り付けます。前は左に詰めていました
            let last = group_line + 1 >= rows.len() || starts.get(group_line + 1).copied().unwrap_or(true);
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
                    let fno = faces.fno_of(rf);
                    for ch in t.chars() {
                        flat.push((ch, faces.draw_fno(fno, ch, faces.look_of(lk)), *rp, *rz, *lk));
                    }
                }
                let chars: Vec<char> = flat.iter().map(|f| f.0).collect();
                let widths: Vec<f32> =
                    flat.iter().map(|f| advances.letter_mm(f.1 as usize, f.0, f.2)).collect();
                let xs = typeset::cellalign::spread_line(&chars, &widths, inner, how);
                for (i, (ch, f1, rp, rz, lk)) in flat.iter().enumerate() {
                    let wx = tx + xs[i];
                    measure(wx, widths[i], ty + *rz, *rp, ci);
                    ci += 1;
                    ink.text_styled(&ch.to_string(), *rp, wx, ty + *rz, lk.0.unwrap_or(c), lk.1.unwrap_or(bold), *f1, widths[i],
                                    lk.3.unwrap_or(fmt.underline), lk.4.unwrap_or(fmt.strike), 0.0,
                                    lk.2.unwrap_or(fmt.italic));
                }
            } else {
                for (t, rp, rf, rz, lk) in g {
                    let fno = faces.fno_of(rf);
                    // **半角と全角で書体が変わるなら、そこで切ります**
                    // (2026-08-31 発注者。ＭＳ Ｐ明朝など)
                    for (f1, kata) in split_by_face(t, |ch| faces.draw_fno(fno, ch, faces.look_of(lk))) {
                        let w1 = advances.mm(f1 as usize, &kata, *rp);
                        let mut cx = gx;
                        for ch in kata.chars() {
                            let wc = advances.letter_mm(f1 as usize, ch, *rp);
                            measure(cx, wc, ty + *rz, *rp, ci);
                            cx += wc;
                            ci += 1;
                        }
                        ink.text_styled(&kata, *rp, gx, ty + *rz, lk.0.unwrap_or(c), lk.1.unwrap_or(bold), f1, w1,
                                        lk.3.unwrap_or(fmt.underline), lk.4.unwrap_or(fmt.strike), 0.0,
                                        lk.2.unwrap_or(fmt.italic));
                        gx += w1;
                    }
                }
            }
            ty -= faces.line_step_of(g);
        }
        for (key, _, _, bx) in spans {
            if let Some((x0, y0, x1, y1)) = bx {
                ink.leaf.spots.push(pdfw::Spot { key, x_mm: x0, y_mm: y0, w_mm: x1 - x0, h_mm: y1 - y0 });
            }
        }
    }

    /// **数がセルに入らないときは `#` で埋めます**(2026-08-31 発注者)。
    ///
    /// Excel と同じ決まりです。文字は右隣が空いていればはみ出して
    /// よいのですが、**数は絶対にはみ出しません** — 桁が読めない数を
    /// 見せるより、入らないと知らせるほうが安全だからです。
    /// 前は数もそのまま描いていたので、狭い列では隣の数と重なって
    /// 読めなくなっていました(総務省の給与所得の第1表)。
    ///
    /// **縮小して全体を表示**(xlsx の `shrinkToFit`)が先です。
    /// 字を縮めて入れるので、下の `#####` にはなりません。
    ///
    /// **何行にもなるセルには効きません**(ISO/IEC 29500:
    /// 「Not applicable when a cell contains multiple lines of
    /// text」)。折り返しの指定と、セルの中の改行の両方を見ます。
    ///
    /// 縮め方の刻みは規定にありません。ここは入る大きさまで
    /// そのまま縮めます(下限 1pt)
    fn fit(&self, faces: &Faces<'_>, shown: &mut String, pt: &mut f32, inner: f32, wrap_on: bool) {
        let Slot { row: Row { advances, default_font, as_libreoffice, .. }, cell, bold, .. } = *self;
        let fno_cell = faces.fno_cell;
        let many_lines = wrap_on || shown.contains('\n');
        if cell.fmt.shrink && !many_lines {
            let needed = faces.cell_width(shown, *pt);
            if needed > inner && needed > 0.0 {
                *pt = (*pt * inner / needed).max(1.0);
            }
        }
        // A number is never broken over lines, also in a cell that wraps: Excel shows `#` there
        // (its PDF of the template eb47068d, Excel 16, 2026-12-28). A line break written into
        // the number format makes the lines
        if matches!(cell.value, Value::Number(_)) && !(cell.fmt.wrap && shown.contains('\n')) && !cell.fmt.shrink {
            // **書式の無い数は、桁を減らして入れます**(2026-09-03)。
            // LibreOffice も Excel も、標準の書式では桁を落として入る形に
            // します。1.2cm の列で `=1/3` は `0.3333`、`=1/3*10000000` は
            // `3E+06` と出ます。うちは両方 `###` にしていました。
            // 書式を指定したセルは指定どおりに出すので、ここは通しません
            if faces.cell_width(shown, *pt) > inner && cell.fmt.number_format.is_none() {
                if let Value::Number(n) = cell.value {
                    if let Some(shorter) = book::general_candidates(n)
                        .into_iter()
                        .find(|s| faces.cell_width(s, *pt) <= inner)
                    {
                        *shown = shorter;
                    }
                }
            }
            // いちばん短い形でも入らなければ、入らないと知らせます
            // The `#` is as wide as in Excel's face when it is known
            // (`typeset::font::hash_em_named`); a cell without a font is
            // in the book's, and a book without one is set by Excel in
            // its default (Yu Gothic in Japanese)
            let the_name = cell.fmt.font.as_deref().unwrap_or(default_font);
            let the_name = if the_name.is_empty() && book::unnamed_digit_em() > 0.55 { "游ゴシック" } else { the_name };
            let single = typeset::font::hash_em_face(the_name, bold)
                .map(|em| em * *pt * 25.4 / 72.0)
                .unwrap_or_else(|| advances.letter_mm(faces.draw_fno(fno_cell, '#', faces.look) as usize, '#', *pt));
            if faces.cell_width(shown, *pt) > inner && single > 0.0 {
                let count = if as_libreoffice { 3 } else { (inner / single).floor().max(1.0) as usize };
                *shown = "#".repeat(count);
            }
        }
    }

    /// **縦書き**(xlsx の `textRotation="255"`)。2026-08-31 発注者。
    ///
    /// 255 は仕様書の範囲(0〜180)の外で、Excel の独自の値です。
    /// 角度ではなく「字を1つずつ下へ積む」という指定で、役所の帳票は
    /// 狭い列の見出しをこれで縦にします。前は横に出ていたので、隣の
    /// 列まで伸びていました。
    ///
    /// 1字ずつ改行を入れて、いまの複数行の仕組みに乗せます
    fn stacked(&self, ink: &mut Ink<'_>, faces: &Faces<'_>, shown: &str) {
        let Slot { row: Row { y_top, advances, .. }, x, cell, fmt, colour, bold, ma_w, ma_h, page_clip, .. } = *self;
        let Faces { pt, fno_cell, .. } = *faces;
        // The shared layout (`typeset::cellalign::vertical_layout`) gives each
        // character's place; the screen draws from the same routine
        use typeset::cellalign::{Side, vertical_layout};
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
        let glyphs = vertical_layout(shown, pt, ma_w / k, ma_h / k, h_side, v_side, cell.fmt.wrap);
        let c = colour.and_then(hex_rgb).unwrap_or((0.0, 0.0, 0.0));
        let em_mm = pt * k;
        let ascent = typeset::cellalign::EM_ASCENT;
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
                let fno = advances.styled(fno_cell, g.raw, faces.look);
                let wb = advances.letter_mm(fno as usize, g.raw, pt);
                let open = "（［〔｛【〈《(".contains(g.raw);
                let shift = if wb > 0.75 * em_mm { (if open { 0.25 } else { -0.25 }) * em_mm } else { 0.0 };
                let oy = y_top - g.y * k - em_mm / 2.0 + wb / 2.0 + shift;
                ink.text_styled(&g.raw.to_string(), pt, cx - (ascent - 0.5) * em_mm, oy, c, bold,
                                fno, em_mm, false, false, -90.0, fmt.italic);
                continue;
            }
            ink.text_styled(&g.ch.to_string(), pt, x + g.x * k, y_top - g.y * k - em_mm * ascent, c, bold,
                            advances.styled(fno_cell, g.ch, faces.look), em_mm, fmt.underline, fmt.strike, 0.0, fmt.italic);
        }
    }

    /// **セルの中で飾りが変わる所は、run ごとに描きます**
    /// (2026-08-31 発注者。`Sheet::rich_runs`)。国税庁の酒税の表は
    /// 8pt のセルの中で英文だけ 6pt・Century です。セル1つに大きさ
    /// 1つだと、その英文が 8pt で出て折り返しの位置もずれます。
    ///
    /// 飾りの無いセルは、セルの書式の run が1つあるのと同じです
    ///
    /// A raised or lowered run (superscript, subscript) is drawn
    /// smaller and moved by part of its font size; the last field is
    /// that move in mm, up being positive
    fn runs(&self, shown: &str, pt: f32) -> Vec<LinePiece> {
        let Slot { row: Row { grid, scale, as_libreoffice, .. }, p, cell, .. } = *self;
        match grid.rich_runs.get(&p).filter(|rs| rs.iter().map(|r| r.text.as_str()).collect::<String>().replace('\r', "") == shown.replace('\r', "")) {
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
                shown.to_string(), pt, cell.fmt.font.clone(), 0.0,
                (Some((0.0, 0.0, 128.0 / 255.0)), None, None, Some(true), None),
            )],
            _ => vec![(shown.to_string(), pt, cell.fmt.font.clone(), 0.0, RunLook::default())],
        }
    }

    /// The phonetic guide (furigana) of the cell: in the band at the top of the cell, 0.6 of
    /// the size of the text, left, centred or spread over the text's width
    /// (`phoneticPr alignment`), in the kind of characters and the font of the settings; the same
    /// numbers as the screen (`book::phonetic_guide`)
    fn guide(&self, ink: &mut Ink<'_>, faces: &Faces<'_>, c: (f32, f32, f32), bottom_y: f32) {
        let Slot { row: Row { grid, y_top, fonts, advances, .. }, p, x, bold, ma_w, ma_h, page_clip, .. } = *self;
        let Faces { pt, fno_cell, .. } = *faces;
        let Some(gd) = book::phonetic_guide(grid, p) else { return };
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
        let gw = advances.mm(gno as usize, &gd.text, gpt);
        let top_gap = 0.25;
        let base_y = y_top - top_gap - advances.line_step_mm(gno as usize, gpt) + advances.descent_mm(gno as usize, gpt);
        let c0 = ink.clip.unwrap_or(page_clip);
        let saved = ink.clip;
        ink.clip = Some([c0[0], bottom_y, c0[2], ma_h]);
        match gd.align {
            book::GuideAlign::Distributed if gd.clusters().len() > 1 => {
                let parts = gd.clusters();
                let n = parts.len();
                let room = (ma_w - 2.0 * CELL_PAD_MM).max(gw);
                let widths: Vec<f32> = parts.iter().map(|t| advances.mm(gno as usize, t, gpt)).collect();
                let used: f32 = widths.iter().sum();
                let gap = (room - used) / (n as f32 - 1.0);
                let mut gx0 = x + CELL_PAD_MM;
                for (t, w1) in parts.into_iter().zip(widths) {
                    ink.text_styled(t, gpt, gx0, base_y, gc, gbold, gno, w1, false, false, 0.0, gitalic);
                    gx0 += w1 + gap;
                }
            }
            other => {
                let gx0 = if other == book::GuideAlign::Center { x + (ma_w - gw) / 2.0 } else { x + CELL_PAD_MM };
                ink.text_styled(&gd.text, gpt, gx0, base_y, gc, gbold, gno, gw, false, false, 0.0, gitalic);
            }
        }
        ink.clip = saved;
    }

    /// A turned text is one block, aligned in the cell as a whole
    fn turned(&self, ink: &mut Ink<'_>, faces: &Faces<'_>, rows: &[Vec<LinePiece>], deg: f32, (right, height): (bool, f32), c: (f32, f32, f32)) {
        let Slot { row: Row { y_top, advances, .. }, x, cell, fmt, bold, ma_w, ma_h, .. } = *self;
        let bottom_y = y_top - ma_h;
        let (sa, ca) = deg.to_radians().sin_cos();
        let mut top = 0.0f32;
        let lines: Vec<(f32, f32)> = rows
            .iter()
            .map(|g| {
                let base = top + faces.line_height_of(g) - faces.descent_of(g);
                top += faces.line_step_of(g);
                (faces.line_width(g), base)
            })
            .collect();
        let place = book::turned::Cell { x, y: bottom_y, w: ma_w, h: ma_h, pad: CELL_PAD_MM, align: if right { HAlign::Right } else { cell.fmt.align }, valign: cell.fmt.valign };
        for (g, (x0, y0)) in rows.iter().zip(book::turned::places(place, deg, &lines, height)) {
            let mut d = 0.0f32;
            for (t, rp, rf, rz, lk) in g {
                for (f1, part) in split_by_face(t, |ch| faces.draw_fno(faces.fno_of(rf), ch, faces.look_of(lk))) {
                    let w1 = advances.mm(f1 as usize, &part, *rp);
                    // A raised letter moves away from its own, turned, baseline
                    let (px, py) = (x0 + d * ca - *rz * sa, y0 + d * sa + *rz * ca);
                    ink.text_styled(&part, *rp, px, py, lk.0.unwrap_or(c), lk.1.unwrap_or(bold), f1, w1,
                                    lk.3.unwrap_or(fmt.underline), lk.4.unwrap_or(fmt.strike), deg,
                                    lk.2.unwrap_or(fmt.italic));
                    d += w1;
                }
            }
        }
    }
}

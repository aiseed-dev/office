//! The layout of a table: its columns, its cells and their rows, and its rules

use super::*;

/// What a table is laid out with
#[derive(Clone, Copy)]
struct Tab<'a> {
    table: &'a Table,
    m: &'a Metrics<'a>,
    frame: &'a Frame,
    y_in: f32,
    table_no: usize,
    hyphenate: bool,
    base: f32,
    doc: &'a Document,
    pitch: f32,
    squeeze: bool,
    text_of: f32,
}

/// What is counted from cell to cell: the tables inside the cells, the notes and the list items
struct Counts<'a> {
    nested: usize,
    notes: &'a mut NoteCount,
    list_counts: &'a mut CellCounts,
}

/// Where a cell is in the first pass
struct CellAt<'a> {
    ri_now: usize,
    ci: usize,
    gc: usize,
    xs: &'a [f32],
    ncols: usize,
    /// The stated height of the row (mm)
    iu_row: f32,
    row_top: f32,
}

/// What the pictures of a paragraph in a cell have to know of it
struct InCell<'a> {
    pbase: f32,
    pfont: Option<&'a str>,
    /// The height of a line
    plh: f32,
    right_cell: f32,
    left_cell: f32,
    /// Its first line in the cell, and where its text begins
    first_row: usize,
    para0: usize,
}

type LaidLine = (Vec<Cell>, usize, f32, (Align, f32), f32, f32, (Option<bool>, f32, f32, f32), usize, usize, bool);

type CellImage = (usize, InlineImage, f32, f32, bool, Option<(usize, f32)>);

/// A cell after the first pass
///
/// 行はセルの文章(段落を \n で繋いだもの)の中のバイト位置を持つ
struct Laid {
    ci: usize,     // 行の中の何番目のセルか(編集はこの番号で結ぶ)
    gc: usize,     // 占める格子の左端
    span: usize,
    v: VMerge,
    /// 行の字と、セルの中でのバイト位置と、行の高さ(mm)と、横の揃えと、
    /// 字の大きさ(pt)と、1行目の字下げ(mm)と、字を箱の底に置くか
    /// 最後の 2 つは「セルの中で何段落目か」と `w:keepNext` です。
    /// 頁の割り方(1 行だけ残さない・次と離さない)に要ります
    // (cells, byte, height, (alignment, right indent mm), size, left
    // indent mm, (rule, drop, before, after), marker length, paragraph,
    // keep with next)
    lines: Vec<LaidLine>,
    x: f32,
    w: f32,
    /// **The cell's own fill** (docx `w:tcPr/w:shd`, or a band of the
    /// table style). A paragraph's own `w:shd` is not this: it paints
    /// only the paragraph, and rides in `line_shade`
    shade: Option<String>,
    /// The band each line of `lines` sits on (docx `w:pPr/w:shd`,
    /// ECMA-376 17.3.1.31), one entry per line
    line_shade: Vec<Option<String>>,
    /// On the line grid of an odt: the baseline of each line below the top of the line (mm)
    /// Whether the line stands on the grid of an odt, and how far below the top of the line
    /// the baseline of an odt's line is
    on_grid: Vec<(bool, Option<(f32, f32, bool)>)>,
    /// セルの中の縦の揃え(docx の `w:tcPr/w:vAlign`)
    valign: book::VAlign,
    /// The cell's text runs top to bottom in columns (`w:textDirection`
    /// tbRl / tbRlV): each entry of `lines` is a column whose height
    /// field is the column's width
    is_vertical: bool,
    /// **このセルの余白**([上, 右, 下, 左] mm)。セル自身の `w:tcMar`、
    /// 無ければ表の `w:tblCellMar`、それも無ければ既定です
    pad: [f32; 4],
    /// 斜線(docx の `w:tcBorders/w:tl2br` と `w:tr2bl`)
    diag: (bool, bool),
    /// **セルの中の表**([`Paragraph::nested`])。(何行目の前に置くか、
    /// セルの幅で組んだ物、高さ mm)。第1走で組んで高さだけ使い、
    /// 第2走で位置をずらして写す
    inner_tables: Vec<(usize, Sheet, f32)>,
    /// Images: (line index, image, w, h, at the head of that line)
    images: Vec<CellImage>,
    /// Floating drawings: (line index of their paragraph, anchor XML)
    anchors: Vec<(usize, String)>,
}

/// The cells of the table by the columns of its grid
struct Grid<'a> {
    table: &'a Table,
    /// (first column, columns, merge) of each cell of each row
    cells: Vec<Vec<(usize, usize, VMerge)>>,
}

impl<'a> Grid<'a> {
    /// row 行で格子 g を覆うセル
    fn cover(&self, row: usize, g: usize) -> Option<(usize, usize, VMerge)> {
        self.cells.get(row)?.iter().find(|(gc, span, _)| *gc <= g && g < gc + span).copied()
    }

    /// 格子の位置から**セルそのもの**を引く。`grid[row]` の並びは
    /// `table.rows[row]` の並びと同じなので、位置がそのまま添字です
    fn cell_at(&self, row: usize, g: usize) -> Option<&'a Cellbox> {
        let i = self.cells.get(row)?.iter().position(|(gc, span, _)| *gc <= g && g < gc + span)?;
        self.table.rows.get(row)?.get(i)
    }

    /// (ri, gc) から始まる縦結合の高さ: 同じ格子位置で Continue が続く間
    fn merged_h(&self, row_hs: &[f32], ri: usize, gc: usize) -> f32 {
        let mut h = row_hs[ri];
        // `row_hs` は行と同じ数(上の走査で1行ごとに1つ積む)
        for (r, rh) in row_hs.iter().enumerate().skip(ri + 1) {
            match self.cover(r, gc) {
                Some((g0, _, VMerge::Continue)) if g0 == gc => h += rh,
                _ => break,
            }
        }
        h
    }
}

pub(super) fn layout_table(table: &Table, m: &Metrics, frame: &Frame, y_in: f32, sheet: &mut Sheet,
                table_no: usize, hyphenate: bool, notes: &mut NoteCount, base: f32,
                doc: &Document, pitch: f32, squeeze: bool, text_of: f32,
                list_counts: &mut CellCounts) -> f32 {
    // An odt can say that the lines of its tables do not stand on the line grid
    let off_grid = |c: &Vec<(String, String, String)>| c.iter().any(|(n, _, v)| n == "AdjustTableLineHeightsToGridHeight" && v == "false");
    let pitch = if !crate::font::odf_grid_squared() && doc.odf_compat.as_ref().is_some_and(off_grid) { 0.0 } else { pitch };
    // 列数は「セルの数」ではなく「セルが占める格子の数」
    let ncols = table
        .rows
        .iter()
        .map(|r| r.iter().map(|c| c.span()).sum::<usize>())
        .max()
        .unwrap_or(1)
        .max(1);
    // **表の左のインデント**(docx の `w:tblInd`)。使える幅はその分減ります
    let ind = table.indent_mm.max(-frame.measure_mm * 0.5);
    let width = (frame.measure_mm - ind).max(10.0);
    let tab = Tab { table, m, frame, y_in, table_no, hyphenate, base, doc, pitch, squeeze, text_of };
    let t = &tab;
    let widths = column_widths(t, *notes, ncols, width);
    // Table alignment (`w:tblPr/w:jc`): a table narrower than the text
    // width is placed at the centre or the right edge. Word's nursing
    // resume template is a 91.76% table centred on the page; its text
    // started 24pt too far left until this was read (2026-09-19)
    //
    // The remainder may be negative, for a table wider than the text
    // area. Word centres that one too, so it hangs over both margins by
    // the same amount (2026-09-21, the business plan template)
    let surplus = width - widths.iter().sum::<f32>();
    let ind = ind + match table.align {
        Some(Align::Center) => surplus / 2.0,
        Some(Align::Right) => surplus,
        _ => 0.0,
    };
    // 列の左端(累積)。**インデントの分だけ右から始めます**
    let mut xs = vec![ind];
    for w in &widths {
        xs.push(xs.last().unwrap() + w);
    }

    // The table starts where the next line's box would start. A line's box
    // begins BASE_UP_MM above its baseline (that is how paper splits pages),
    // and `y_in` is the baseline the next line would take, so the table's
    // top is `y_in - BASE_UP_MM`: at the top of a page that is the margin
    // itself. Until 2026-09-19 it was `y_in - 0.55 lh`, which put the Nagoya
    // loan form's first rule 1.5pt below Word's
    let mut table_top = y_in - BASE_UP_MM;
    // On a line grid in squared mode the table starts on the grid too (MEASURED on LibreOffice
    // 26.8.3.1, 2026-12-26). `grid_top`: where the grid of this page begins. A table in a cell and
    // one laid on its own have no place on the page yet
    let grid_top = (pitch > 0.0 && crate::font::odf_grid_squared() && frame.y0_mm > 0.0)
        .then(|| sheet.breaks.last().copied().unwrap_or(frame.y0_mm) - BASE_UP_MM);
    if let Some(top) = grid_top {
        table_top = top + odf_grid_start(table_top - top, pitch);
    }

    let mut n = Counts { nested: 0, notes, list_counts };
    let (rows_laid, mut row_hs) = lay_rows(t, &xs, ncols, (table_top, grid_top), sheet, &mut n);
    stretch_merged(t, &rows_laid, &mut row_hs);

    // 行の上端(累積)
    let mut tops = vec![table_top];
    for h in &row_hs {
        tops.push(tops.last().unwrap() + h);
    }
    let bottom_w = bottom_rule_mm(t);
    let table_bottom = *tops.last().unwrap() + bottom_w;

    // 格子の地図(第2走が中身を消費した後も結合の形を見られるように)
    let cells = rows_laid.iter().map(|r| r.iter().map(|l| (l.gc, l.span, l.v)).collect()).collect();
    let grid = Grid { table, cells };

    // **見出しの行を持つ表**を覚えます。紙が頁をまたぐとき繰り返します
    if table.header_row && !sheet.header_tables.contains(&table_no) {
        sheet.header_tables.push(table_no);
    }
    // **頁の境で割らない行**(`w:cantSplit`)。頁割りが丸ごと次の紙へ送る
    for (ri, keep) in table.row_keep.iter().enumerate() {
        if *keep {
            sheet.keep_rows.push((table_no, ri));
        }
    }
    let first_line = sheet.lines.len();
    // 第2走: 中身と当たり判定(from_body=false。本文の位置合わせに入れない)
    for (ri, laid) in rows_laid.into_iter().enumerate() {
        let row_top = tops[ri];
        for l in laid {
            if l.v == VMerge::Continue {
                continue;
            }
            place_cell(t, &grid, &row_hs, ri, row_top, l, sheet);
        }
    }

    row_page_breaks(t, first_line, sheet);
    level_rules(t, &grid, &xs, &tops, bottom_w, sheet);
    upright_rules(t, &grid, &xs, &tops, sheet);
    // The next line's baseline: its box starts at the table's bottom, so the
    // baseline is BASE_UP_MM below it (2026-09-19; `+ lh` before, which
    // left a full line's pitch between the last rule and the next text, 9pt
    // more than Word on the Yokohama 0908 form)
    table_bottom + BASE_UP_MM
}

/// The widths of the columns (mm), `width` being the room for the table
fn column_widths(t: &Tab, notes: NoteCount, ncols: usize, width: f32) -> Vec<f32> {
    let Tab { table, m, base, doc, squeeze, text_of, .. } = *t;
    // 列幅。指定があればそれを使い、行長に収まらなければ**比例で縮める**
    // (右へ黙ってはみ出すより、比率を守って縮む方が様式の見た目が保たれる)
    // The grid counts as given when it has one entry per column and is not
    // all zero. Word's grids often carry hairline columns (6 to 54 twips)
    // left behind by merges; the Nagoya loan form has four of them. They
    // used to disqualify the whole grid, so every column fell back to an
    // equal share and narrow cells wrapped (2 pages instead of 1)
    let mut widths: Vec<f32> = if table.col_mm.len() == ncols
        && table.col_mm.iter().sum::<f32>() > 0.5
    {
        let total: f32 = table.col_mm.iter().sum();
        // **列幅を固定した表(`w:tblLayout w:type="fixed"`)は縮めません**
        // (2026-09-09、Word の PDF で測った)。Word はその幅のまま右の余白へ
        // はみ出させる。縮めると狭い列で字が折れ、行が増える(横浜市の道路
        // 廃止通知は「※１」の列が 1 字ずつ折れて 1 頁が 3 頁になっていた)
        // **A table that states its own width is not shrunk either**
        // (`w:tblW w:type="dxa"`, ECMA-376 17.4.63). The grid alone is a
        // ratio, but a stated width is what the author asked for, and
        // Word draws it past the margins. The first table of Word's
        // business plan template is 630pt wide on a 504pt text area, and
        // shrinking it broke the title into three lines (2026-09-21)
        if total > width && !table.fixed_layout && table.width_mm.is_none() {
            let k = width / total;
            table.col_mm.iter().map(|w| w * k).collect()
        } else {
            table.col_mm.clone()
        }
    } else if table.col_mm.len() == ncols
        && !table.fixed_layout
        && table.width_mm.is_none()
        && table.width_pct.is_none()
    {
        // A grid of zero-width columns only (every `w:gridCol` without `w`)
        // of an autofit table: every column takes its content's width below,
        // as Word sets the circular's name table (2026-10-15). An equal
        // share spread it over the page
        vec![0.0; ncols]
    } else {
        vec![width / ncols as f32; ncols]
    };
    // **Zero-width grid columns of an autofit table take their content's
    // width.** ECMA-376 Part 1, 17.4.16: a `w:gridCol` without a width has a
    // width of zero, and the grid only gives the initial widths; 17.18.87
    // (AutoFit): a cell may then grow up to its content's maximum width, and
    // the table up to the page width. officework itself writes
    // `<w:gridCol w:w="0"/>` for a column whose width was not set. Word sets
    // such columns as wide as their text; here they stayed at zero and the
    // text stood one letter to a line (the test minutes, 2026-10-12).
    // Only exact zeros are widened: the hairline columns Word leaves behind
    // merges (6 to 54 twips) are real widths and stay as they are
    if !table.fixed_layout
        && table.width_mm.is_none()
        && table.width_pct.is_none()
        && widths.iter().any(|w| *w < 0.01)
    {
        let zero: Vec<bool> = widths.iter().map(|w| *w < 0.01).collect();
        // (first grid column, span, content width) of each cell that has content
        let mut needs: Vec<(usize, usize, f32)> = Vec::new();
        for row in &table.rows {
            let mut gc = 0usize;
            for cell in row {
                let span = cell.span().min(ncols.saturating_sub(gc)).max(1);
                if cell.v_merge != VMerge::Continue {
                    let need = cell_content_mm(cell, table, m, doc, base, notes, squeeze, text_of);
                    needs.push((gc, span, need));
                }
                gc += span;
            }
        }
        let room = (width - widths.iter().sum::<f32>()).max(0.0);
        // Single-span cells first: a zero column takes its widest cell
        let mut want = vec![0.0f32; ncols];
        for &(gc, span, need) in &needs {
            if span == 1 && gc < ncols && zero[gc] {
                want[gc] = want[gc].max(need);
            }
        }
        // Then cells spanning several columns: what they still lack is shared
        // by the zero columns they span
        for &(gc, span, need) in &needs {
            let end = (gc + span).min(ncols);
            let z: Vec<usize> = (gc..end).filter(|&j| zero[j]).collect();
            if span < 2 || z.is_empty() {
                continue;
            }
            let have: f32 = (gc..end).map(|j| if zero[j] { want[j] } else { widths[j] }).sum();
            if need > have {
                let add = (need - have) / z.len() as f32;
                for j in z {
                    want[j] += add;
                }
            }
        }
        // Within the page width: shrink the wanted widths in proportion
        let total: f32 = want.iter().sum();
        let k = if total > room && total > 0.0 { room / total } else { 1.0 };
        for j in 0..ncols {
            if zero[j] {
                widths[j] = want[j] * k;
            }
        }
    }
    // **幅を割合で言う表**(docx の `w:tblW w:type="pct"`)。
    //
    // `w:tblGrid` は LibreOffice が言うとおり比でしかありません
    // (`DomainMapperTableManager`: "the grid is having no units... it is
    // containing only relative values")。割合があれば、比を保ったまま
    // その割合の幅へ伸ばします。python-docx が書く表は grid の合計が
    // 本文の幅より 3% 狭く、読まないとその分だけ細く出ます
    if let Some(pct) = table.width_pct {
        let total: f32 = widths.iter().sum();
        if total > 0.5 {
            // No upper limit: `pct` may pass 100% (ECMA-376 17.18.107), as a
            // `dxa` width may pass the text area. The business plan e22e6b47
            // states 100.28%, and its grid adds up to the same width
            // (2026-09-23)
            let k = (width * pct / 100.0) / total;
            for w in &mut widths {
                *w *= k;
            }
        }
    }
    widths
}

/// The first pass of a cell: its text broken into lines, its tables and pictures, and the height of
/// all of it. `row_top` is where the row begins
fn lay_cell(t: &Tab, at: &CellAt, cell: &Cellbox, covers: &mut crate::wrap::Covers, n: &mut Counts) -> (Laid, f32) {
    let Tab { table, m, frame, table_no, hyphenate, base, doc, pitch, squeeze, text_of, .. } = *t;
    let CellAt { ri_now, ci, gc, xs, ncols, iu_row, row_top } = *at;
    let span = cell.span().min(ncols.saturating_sub(gc)).max(1);
    let x = xs[gc.min(ncols)];
    let w = xs[(gc + span).min(ncols)] - x;
    // **セルの中の余白**。セル自身の `w:tcMar` が最優先で、次が表の
    // `w:tblCellMar`、どちらも無ければ既定です(2026-09-03)
    // side by side: the cell's own value, else the table's, else the
    // default (a `w:tcMar` names only the sides it changes)
    let old_one = table.cell_mar_mm.unwrap_or([CELL_PAD_V, CELL_PAD, CELL_PAD_V, CELL_PAD]);
    let pad: [f32; 4] = match cell.mar_mm {
        Some(m) => [0, 1, 2, 3].map(|i| if m[i] == crate::doc::MARGIN_UNSTATED { old_one[i] } else { m[i] }),
        None => old_one,
    };
    // A cell whose text runs in vertical columns (ECMA-376 17.18.93
    // `tbRl` / `tbRlV`). Its measure is the column length, the row
    // height less the cell margins, and a line of the break is a column
    let cell_vertical = cell.text_dir.is_some_and(|d| d.runs_vertical());
    // The head of a vertical merge is as long as the rows it covers:
    // the stated heights of the rows below that continue it are added
    let mut span_len = iu_row;
    if cell.v_merge == VMerge::Start {
        for (rj, r) in table.rows.iter().enumerate().skip(ri_now + 1) {
            let mut g = 0usize;
            let below = r.iter().find(|c| {
                let at = g;
                g += c.span();
                at == gc
            });
            if !below.is_some_and(|c| c.v_merge == VMerge::Continue) {
                break;
            }
            span_len += table.row_mm.get(rj).copied().unwrap_or(0.0);
        }
    }
    // Only an `exact` row bounds the columns. An `atLeast` row grows to
    // its longest column (Word's PDF of the Nagoya emergency contact
    // form, 2026-12-15: a five-character label in a row with a small
    // trHeight stays one column)
    let col_len = if span_len > 0.0 && table.row_exact.get(ri_now).copied().unwrap_or(false) {
        (span_len - pad[0] - pad[2]).max(2.0)
    } else {
        400.0
    };
    // **The cell's own fill only.** A band the table style paints
    // lands in `cell.shade`. A paragraph's `w:shd` used to be taken
    // from the first paragraph and painted over the whole cell, which
    // Word does not do: it paints the paragraph's own line box
    // (ECMA-376 17.3.1.31). The booklet template's `Heading 1` inside
    // a merged cell showed it, 167pt of green where Word paints 20pt
    // (2026-09-21)
    let mut whole = Laid { ci, gc, span, v: cell.v_merge, lines: Vec::new(), line_shade: Vec::new(), on_grid: Vec::new(), x, w,
                           shade: cell.shade.clone(), valign: cell.valign, is_vertical: cell_vertical, pad,
                           diag: (cell.borders.diag_down, cell.borders.diag_up),
                           inner_tables: Vec::new(), images: Vec::new(), anchors: Vec::new() };
    if cell.v_merge == VMerge::Continue {
        // 縦結合の続きは上のセルに呑まれている。中身は組まない
        return (whole, 0.0);
    }
    let laid = &mut whole;
    let Counts { nested, notes, list_counts } = n;
    let (pad_l, pad_r) = (pad[3], pad[1]);
    let inner = (w - pad_l - pad_r).max(2.0);
    let mut para0 = 0usize;
    // **セルの中でも箇条書きの印を出します**(2026-08-31)。前は
    // `None` を渡していたので、内閣府の調査票の `○` が8か所
    // 消えていました。番号はセルごとに数え直します
    let mut count = 0usize;
    // The space after the paragraph above (mm). Inside a cell
    // the two spaces overlap just as they do in the body
    // ([`space_between_mm`])
    let mut prev_after = 0.0f32;
    let collapses = doc.odf_collapses_cell_ends();
    for (k_para, para) in cell.paragraphs.iter().enumerate() {
        // **セルの中の表**(2026-09-09)。セルの内側の幅で組み、高さを
        // セルの高さに足す。位置は第2走で決まるので、ここでは
        // 0 を上端にして組んでおき、後でずらす
        if let Some(inner_xml) = para.nested.as_deref() {
            // **中の表はセルに合わせて縮めません。** Word は中の表を
            // 自分の幅(`w:tblW` / `w:tblGrid`)で組み、外側のセルより
            // 広ければはみ出させる。縮めると列が狭くなって字が折れ、
            // 行が増える(厚労省の研究報告の ＣＯＩ の表。2026-09-09)
            let own: f32 = inner_xml.col_mm.iter().sum::<f32>() + inner_xml.indent_mm.max(0.0);
            let fr = Frame {
                measure_mm: inner.max(own),
                line_height_mm: frame.line_height_mm,
                y0_mm: 0.0,
            };
            let mut tmp = Sheet::default();
            *nested += 1;
            let no = nested_table_no(table_no, *nested);
            let end_at = layout_table(inner_xml, m, &fr, BASE_UP_MM, &mut tmp, no, hyphenate, notes,
                                     base, doc, pitch, squeeze, text_of, list_counts);
            laid.inner_tables.push((laid.lines.len(), tmp, (end_at - BASE_UP_MM).max(0.0)));
            para0 += 1;
            continue;
        }
        let pbase = doc.style_pt(para.style_id.as_deref()).unwrap_or(base);
        let pfont =
            doc.style_font(para.style_id.as_deref()).or_else(|| doc.font.clone());
        // **The end-of-cell mark is left out of the row height**
        // (`w:hideMark`, ECMA-376 17.4.21): only the printing
        // characters of the cell decide it, so a paragraph with
        // nothing in it takes no height, and neither does the
        // space round it
        //
        // Nor does the empty paragraph between a table or a section and the end of its cell in an
        // odt with `CollapseEmptyCellPara`, unless it has a number, a mark or a drawing
        // (sw/source/core/layout/calcmove.cxx, SwTextNode::IsCollapse; measured on
        // LibreOffice 26.8.3.1, 2026-12-26: neither its height nor its spacing counts; on a line grid it takes a
        // step)
        let shut = collapses
            && k_para > 0
            && k_para + 1 == cell.paragraphs.len()
            && (cell.paragraphs[k_para - 1].nested.is_some() || para.odf_after_section)
            && para.list == ListKind::None
            && para.bookmarks.is_empty()
            && para.odf_empty_span.is_none();
        let hide_mark = (cell.hide_mark || shut) && !paragraph_prints(para);
        let covered = (odf_bare(para) && !cell_vertical)
            .then(|| {
                let top = row_top + pad[0] + laid.lines.iter().map(|l| l.2).sum::<f32>();
                [x + pad_l, x + pad_l + inner, top, top + lh_of(para, frame, pbase, pfont.as_deref(), pitch)]
            })
            .filter(|at| covers.over(*at))
            .map(|_| odf_formatted(para));
        let para = covered.as_ref().unwrap_or(para);
        // **縦書きのセル**は 1 字ずつ字の幅で積む(行送りではなく)
        let is_vertical = cell_vertical;
        // The section's line grid belongs to its own text direction: a
        // column of a vertical cell is not snapped to it (Word's PDF of
        // the Yokohama pile report, 2026-12-15: 3.2mm columns for 9pt)
        let plh = if shut && hide_mark && !is_vertical && on_odf_grid(para, pitch) {
            pitch * PT_TO_MM
        } else if hide_mark {
            0.0
        } else {
            lh_of(para, frame, pbase, pfont.as_deref(), if is_vertical { 0.0 } else { pitch })
        };
        let mk = cell_mark(doc, para, list_counts, &mut count);
        // **セルの中でも段落の前後の空きを数えます**(2026-09-03)。
        // 前は行送りの合計だけで、`w:spacing` を落としていました。
        // 内閣府の面談の記録は記入欄が表で、既定のスタイルの
        // 「段落前 4pt」が行の高さに入らず、元より低い行に
        // なっていました。空きは最初の行と最後の行に足します
        let space_above = space_between_mm(std::mem::take(&mut prev_after), space_before_mm(para, pbase), !doc.no_html_auto_space);
        let after = space_after_mm(para, pbase);
        prev_after = after;
        let (space_above, after) = if hide_mark { (0.0, 0.0) } else { (space_above, after) };
        // **段落のインデント**(`w:ind`)。セルの中でも本文と同じに
        // 扱います(2026-09-03)。左のインデントは全部の行に、
        // 1行目の字下げは1行目だけに効きます。
        //
        // **2つで1組です。** ぶら下げ(`w:hanging`)は1行目だけを
        // 左へ戻す書き方で、左のインデントと必ず一緒に書かれます。
        // 片方だけ効かせると、1行目がセルの外へ出ます
        let left_cell = left_mm(para, pbase * PT_TO_MM);
        let descent = first_line_mm(para, pbase);
        let right_cell = (para.right_twips as f32) * 25.4 / 1440.0;
        // A vertical cell breaks at the column length; the left indent
        // is the offset from the top and the right one from the bottom
        let inner = if is_vertical { (col_len - left_cell - right_cell).max(2.0) } else { (inner - left_cell - right_cell).max(2.0) };
        let mk_len = marker_cells(para, m, mk.as_deref(), pbase);
        let first_row = laid.lines.len();
        // LibreOffice 25.2.3.2 hangs no punctuation past the end of a line in a
        // table cell (an odt made by script: 14 full-width letters and a 。 in a
        // 14.2-letter cell break before the last letter, as the same text does
        // not in a body paragraph with a right margin, 2026-11-11)
        let no_hang;
        let para_br = if doc.odf_source && para.flags.overflow_on() {
            no_hang = Paragraph { flags: ParaFlags { overflow_punct: Some(false), ..para.flags }, ..para.clone() };
            &no_hang
        } else {
            para
        };
        let vbold = is_vertical.then(|| vertical_bold(para_br, pfont.as_deref(), pbase)).flatten();
        let para_br = vbold.as_ref().unwrap_or(para_br);
        let mut these_lines = break_para(para_br, m, inner, mk.as_deref(), hyphenate, notes, pbase, squeeze, text_of,
                                  doc.wrap_trail_spaces, &doc.kinsoku_rules);
        // The pictures that stand in the lines of the text
        let mids = mid_images_by_line(para, &these_lines);
        let mut mid_placed = vec![false; para.images.len() + para.images_new.len()];
        for &(k, _) in mids.iter().flatten() {
            mid_placed[k] = true;
        }
        let last_index = these_lines.len().saturating_sub(1);
        let mut line_extra = None;
        for (k, cs) in these_lines.drain(..).enumerate() {
            let b0 = para0 + cs.iter().map(|c| c.off).min().unwrap_or(if k > 0 { para.text_len() } else { 0 });
            let whole = para;
            let alone = line_alone(doc, whole, &cs, k);
            let para = alone.as_ref().unwrap_or(whole);
            let plh = if alone.is_some() && !hide_mark {
                lh_of(para, frame, pbase, pfont.as_deref(), if is_vertical { 0.0 } else { pitch })
            } else {
                plh
            };
            if !is_vertical && !hide_mark {
                let extra = odf_extra_mm(doc, para, frame, pbase, pfont.as_deref(), pitch);
                if let (Some(before), Some(l)) = (line_extra.replace(extra), laid.lines.last_mut()) {
                    l.2 += extra - before;
                }
            }
            let pt = cs.first().map(|c: &Cell| c.size_pt).unwrap_or(pbase);
            let less = if k == last_index && !is_vertical && !hide_mark {
                let end = cell.paragraphs.last().is_some_and(|p| std::ptr::eq(p, whole));
                odf_last_line_less(para, frame, pbase, pfont.as_deref(), pitch, end)
            } else {
                0.0
            };
            let h = plh - less
                + if k == 0 { space_above } else { 0.0 }
                + if k == last_index { after } else { 0.0 };
            // **セルの幅いっぱいに字を配る**(`w:tcFitText`)。
            // 帳票の項目名で使う書き方です(2026-09-03)
            let aligned = if cell.fit_text { Align::Distribute } else { para.align };
            // 行の高さを段落が言っている(`atLeast` / `exact`)なら、
            // 字は箱の底に置きます(下の第2走を見てください)。
            // 行グリッドの倍率の段落は、切り上げた分の半分だけ下げます
            // Some(true) = `w:lineRule="exact"`, Some(false) =
            // `atLeast`, None = the line height is the font's
            let bottom_y = para.line_pt.map(|(_, is_exact)| is_exact);
            let natural_h = face_line_height_mm(para, pbase, pfont.as_deref())
                .unwrap_or(frame.line_height_mm * para_scale(para));
            let pushed_down = if pitch > 0.0 && para.snaps_to_grid() && bottom_y.is_none() {
                (grid_up(natural_h, pitch) - natural_h) / 2.0
            } else {
                0.0
            };
            laid.line_shade.push(para.shade.clone());
            let grid = !is_vertical && !hide_mark && on_odf_grid(para, pitch);
            let pushed_down = if grid { 0.0 } else { pushed_down };
            // (the same rule as for a line of the body)
            laid.on_grid.push((grid, (doc.odf_source && !is_vertical && !hide_mark).then(|| {
                let (size, face) = tallest_face(para, &cs, &pfont)
                    .unwrap_or_else(|| (pt, cs.first().and_then(|c: &Cell| c.font.clone()).or_else(|| pfont.clone())));
                // (with it the space LibreOffice keeps above the paragraph wherever it
                // begins or goes on at the head of a page inside a cell, and whether
                // the line is as high as stated, whatever its letters)
                let head = if doc.space_at_page_start() { space_before_mm(para, pbase) } else { 0.0 };
                let stated = para.line_pt.is_some_and(|l| l.1) || para.line_pt.is_none() && para.spacing() < 1.0;
                (dip_of(para, frame, pbase, face.as_deref(), size, pitch) + BASE_UP_MM, head, stated)
            })));
            laid.lines.push((cs, b0, h, (aligned, right_cell), pt, left_cell + if k == 0 { descent } else { 0.0 },
                     (bottom_y, pushed_down, if k == 0 { space_above } else { 0.0 }, if k == last_index { after } else { 0.0 }),
                     if k == 0 { mk_len } else { 0 }, para0, para.keep_next == Some(true)));
        }
        cell_pictures(t, para, &mids, &mid_placed, &InCell { pbase, pfont: pfont.as_deref(), plh, right_cell, left_cell, first_row, para0 }, laid);
        for a in &para.anchors {
            laid.anchors.push((first_row, a.clone()));
        }
        let plen: usize = para.runs.iter().map(|r| r.text.len()).sum();
        para0 += plen + 1;
    }
    // **上下の余白もそのセルの高さ**です。セルごとに `w:tcMar` が
    // 違えば、行の高さはいちばん高いセルで決まります
    // A vertical cell is as tall as its longest column and its indents
    let inner_xml: f32 = if cell_vertical {
        laid.lines.iter()
            .map(|(cs, _, _, (_, right_cell), _, descent, ..)| cs.iter().map(|c| c.w_mm).sum::<f32>() + descent + right_cell)
            .fold(0.0f32, f32::max)
    } else {
        laid.lines.iter().map(|(_, _, h, _, _, _, _, _, _, _)| *h).sum::<f32>()
            + laid.inner_tables.iter().map(|(_, _, h)| *h).sum::<f32>()
    };
    (whole, inner_xml)
}

/// The mark of the list item a paragraph of a cell is
///
/// **docx の番号(`numId`)は表の中でも文書全体で続きます**(2026-09-09、
/// Word と並べて見つけた)。前はセルごとに 1 から数え直していたので、
/// 別のセルの「２ 事業内容」「３ 従業員数」が全部「１」になり、逆に
/// 別の numId が同じセルに並ぶ法務局の様式は 1,2,3 と続いていた。
/// AsciiDoc の箇条書き(`list_id` なし)は今までどおりセルごと
fn cell_mark(doc: &Document, para: &Paragraph, list_counts: &mut CellCounts, count: &mut usize) -> Option<String> {
    match para.list {
        ListKind::None => None,
        _ => {
            let n = match para.list_id {
                Some(id) => {
                    let c = list_counts.cells.entry(id).or_insert(0);
                    *c += 1;
                    *c - 1
                }
                None => {
                    *count += 1;
                    *count - 1
                }
            };
            match (para.list_preset(), list_def(doc, para)) {
                (Some((preset, lv)), _) => {
                    let mut c = vec![0; lv + 1];
                    c[lv] = n + 1;
                    preset.mark(&c, lv)
                }
                (_, Some((id, def))) => docx_mark(list_counts, para, id, def),
                _ => para.marker(n),
            }
        }
    }
}

/// The pictures of a paragraph of a cell: each line grows to those that stand in it
fn cell_pictures(t: &Tab, para: &Paragraph, mids: &[Vec<(usize, usize)>], mid_placed: &[bool], at: &InCell, laid: &mut Laid) {
    let Tab { frame, doc, .. } = *t;
    let InCell { pbase, pfont, plh, right_cell, left_cell, first_row, para0 } = *at;
    // Images of the paragraph, as in the body: one at the
    // head sits in the first line with its bottom on the
    // baseline and the line grows to it; the others follow
    // the last line in a line of their own. Cells used to
    // drop them (2026-09-19, the photo of Word's resume)
    for (ik, im) in para.images.iter().chain(para.images_new.iter()).enumerate() {
        if im.off == usize::MAX || mid_placed[ik] {
            continue; // floating: placed by the paper side; or standing in a line
        }
        // At its own size, wider than the cell or not:
        // Word does not shrink it. The ring photo of Word's
        // engagement card is 98.2mm wide in a cell 94.6mm
        // wide inside, and Word draws it at 98.2mm, over the
        // cell's right edge (2026-10-16). We shrank it to fit
        let (iw, ih) = (im.w_mm, room_of(im));
        if im.off == 0 {
            if let Some(l) = laid.lines.get_mut(first_row) {
                // The image stands on the baseline: the line's
                // ascent is the taller of the text's and the
                // image's, its descent stays the text's
                // (Word's PDF of the resume: a 0-high connector
                // leaves the line at the text's height)
                let pt = l.4;
                let text_ascent = crate::font::line_ascent_em(pfont)
                    .map(|e| e * pt * PT_TO_MM)
                    .unwrap_or(l.2 * 0.8);
                let above = (ih - text_ascent).max(0.0);
                if doc.odf_source && l.0.is_empty() && ih > 0.0 && matches!(im.valign, ImgVAlign::Baseline | ImgVAlign::Margins { .. }) {
                    // A line of a picture alone is the picture's height and no
                    // more: LibreOffice 25.2.3.2 puts the next paragraph of the
                    // cell right under a 16.5cm picture, where the line also had
                    // the descent of its 45pt face (2026-11-11)
                    let sp = if para.line_pt.is_none() { para.spacing() } else { 1.0 };
                    let natural = face_line_height_mm(para, pbase, pfont)
                        .unwrap_or(frame.line_height_mm * para_scale(para));
                    let high = ih.max(odf_object_floor(doc, natural));
                    l.2 = odf_picture_line_mm(high, odf_spacing_mm(para, pbase, plh), sp) + l.6.2 + l.6.3;
                    // (the object stands at the top of a line that is higher)
                    l.6 = (None, high - ih, l.6.2, l.6.3);
                } else {
                    l.2 += above;
                    l.6 = (None, l.6.1 + above, l.6.2, l.6.3);
                }
            }
            laid.images.push((first_row, im.clone(), iw, ih, true, None));
        } else {
            laid.images.push((laid.lines.len(), im.clone(), iw, ih, false, None));
            laid.line_shade.push(para.shade.clone());
            laid.on_grid.push((false, None));
            laid.lines.push((Vec::new(), para0, ih, (para.align, right_cell), pbase, left_cell, (None, 0.0, 0.0, 0.0), 0, para0, para.keep_next == Some(true)));
        }
    }
    // The pictures in the lines: each line grows to the tallest, the
    // bottom of a picture on the baseline, as for a head picture
    // (the head picture's growth is already in the line)
    let all_im: Vec<&InlineImage> = para.images.iter().chain(para.images_new.iter()).collect();
    for (k, line_mids) in mids.iter().enumerate() {
        if line_mids.is_empty() {
            continue;
        }
        let head_h = if k == 0 { leading_pictures_height(para) } else { 0.0 };
        let mut tops = vec![0.0f32; line_mids.len()];
        if let Some(l) = laid.lines.get_mut(first_row + k) {
            let pt = l.4;
            let text_ascent = crate::font::line_ascent_em(pfont)
                .map(|e| e * pt * PT_TO_MM)
                .unwrap_or(l.2 * 0.8);
            let text_foot = crate::font::line_foot_em(pfont)
                .map(|e| e * pt * PT_TO_MM)
                .unwrap_or(pt * 0.2 * PT_TO_MM);
            let (tall, down) = mid_extent(&all_im, line_mids, text_ascent, text_foot);
            for (t, &(i, _)) in tops.iter_mut().zip(line_mids) {
                *t = all_im[i].valign.top_mm(all_im[i].h_mm, text_ascent, text_foot);
            }
            let above = (tall - text_ascent).max(0.0) - (head_h - text_ascent).max(0.0);
            if above > 0.0 {
                l.2 += above;
                l.6 = (None, l.6.1 + above, l.6.2, l.6.3);
            }
            // A picture that hangs below the baseline lengthens the line
            l.2 += (down - text_foot).max(0.0);
        }
        for (&(i, ci), top) in line_mids.iter().zip(tops) {
            laid.images.push((first_row + k, all_im[i].clone(), all_im[i].w_mm, all_im[i].h_mm, false, Some((ci, top))));
        }
    }
}

/// The first pass: the cells of each row, and the height of each row
fn lay_rows(t: &Tab, xs: &[f32], ncols: usize, top: (f32, Option<f32>), sheet: &mut Sheet, n: &mut Counts) -> (Vec<Vec<Laid>>, Vec<f32>) {
    let Tab { table, y_in, table_no, doc, pitch, .. } = *t;
    let (table_top, grid_top) = top;
    let mut rows_laid: Vec<Vec<Laid>> = Vec::new();
    let mut row_hs: Vec<f32> = Vec::new();
    for (ri_now, row) in table.rows.iter().enumerate() {
        let mut gc = 0usize;
        // **セルごとに高さを足します。** セルの中の段落が別の大きさなら、
        // 行の高さも別です。行の高さはいちばん高いセルで決まります
        // 空の行でも1行ぶんは開けます。表が言う上下の余白はその外側です
        let (pad_t0, pad_b0) = match table.cell_mar_mm {
            Some(m) => (m[0], m[2]),
            None => (CELL_PAD_V, CELL_PAD_V),
        };
        // **床は置きません**(2026-09-09)。前は `frame.line_height_mm`(18pt)を最低の
        // 高さにしていたので、10.5pt の字を 14.6pt のグリッドで組む行(trHeight
        // 16pt)が 19pt になっていた(岐阜労働局の照会書)。空のセルも段落 1 つ分の
        // 高さを持つので、床が無くても行は潰れない
        let mut height = pad_t0 + pad_b0;
        // `w:trHeight` (atLeast) is a floor for the cell's content, and the
        // cell margins come on top of it. Measured in Word's PDFs
        // (2026-09-19): the resume's first row, trHeight 165.6pt with
        // 161.5pt of text and 14.4pt margins top and bottom, is 194.3pt
        // (165.6 + 28.8), and the memo's "Re:" row, trHeight 65.25pt with a
        // 28.8pt bottom margin, is 96pt. Before, the floor was compared
        // with content plus margins and both rows came out short
        let iu_row = table.row_mm.get(ri_now).copied().unwrap_or(0.0);
        let mut inner_max = 0.0f32;
        let mut laid: Vec<Laid> = Vec::new();
        for (ci, cell) in row.iter().enumerate() {
            let row_top = y_in - BASE_UP_MM + row_hs.iter().sum::<f32>();
            let at = CellAt { ri_now, ci, gc, xs, ncols, iu_row, row_top };
            let (cell_laid, inner_xml) = lay_cell(t, &at, cell, &mut sheet.covers, n);
            // **縦に結合したセルの中身は、結合した行の全体に配ります**(2026-09-09、
            // Opus Mac が厚労省の研究費様式で切り分けた)。前は先頭の行に全部
            // 載せていたので、36 段落のセルが先頭の行を 1 頁ぶん高くしていた。
            // 足りない分は下の `stretch` が最後の行に足す
            if cell.v_merge == VMerge::None {
                // (The height an odt states is counted below, [`odf_stated_row`].) A docx's `w:trHeight` is a floor for the content alone
                height = height.max(if doc.odf_source { inner_xml + cell_laid.pad[0] + cell_laid.pad[2] } else { inner_xml.max(iu_row) + cell_laid.pad[0] + cell_laid.pad[2] });
                inner_max = inner_max.max(inner_xml);
            }
            gc += cell_laid.span;
            laid.push(cell_laid);
        }
        // In squared mode the paragraphs of a cell start on the grid of the page, so the row is
        // higher by the steps to it
        if let Some(top) = grid_top {
            let row_top = table_top + row_hs.iter().sum::<f32>();
            for l in laid.iter_mut().filter(|l| l.v != VMerge::Continue && !l.is_vertical && l.inner_tables.is_empty()) {
                let mut y = row_top + l.pad[0] + odf_row_rule(table, ri_now) - top;
                let mut last = usize::MAX;
                for (line, grid) in l.lines.iter_mut().zip(&l.on_grid) {
                    if grid.0 && line.8 != last {
                        let more = odf_grid_start(y + line.6.2, pitch) - (y + line.6.2);
                        line.6.2 += more;
                        line.2 += more;
                    }
                    last = line.8;
                    y += line.2;
                }
                if l.v == VMerge::None {
                    let high = l.lines.iter().map(|t| t.2).sum::<f32>();
                    height = height.max(high + l.pad[0] + l.pad[2]);
                    inner_max = inner_max.max(high);
                }
            }
        }
        rows_laid.push(laid);
        // **`w:trHeight` は行の高さの下限です**(2026-09-01 発注者
        // 「表の高さが異なる」)。模型は読んでいたのに、組む所で
        // 中身の高さしか見ていませんでした
        let iu = table.row_mm.get(ri_now).copied().unwrap_or(0.0);
        // **罫線の太さも行の高さに入ります**(2026-09-09、Word の PDF で測った)。
        // Word は行の高さ(指定か中身の高い方)に横の罫線の太さを足して送る。
        // 岐阜労働局の様式で、474 twip(23.7pt)の行の送りは 24.2pt、中身だけ
        // (18pt のグリッド)の行は 18.5pt だった。罫線の太さはまだ持って
        // いないので、Word の既定(sz=4 = 0.5pt)を当てる。横の罫線を引かない
        // 表は足さない
        // The width is the rule actually drawn at the top of this row: the
        // widest `w:tcBorders/w:top` among its cells when the cells say so,
        // the default 0.5pt when the table itself draws the rule, nothing
        // otherwise (2026-09-19, the Nagoya loan form: every border is on the
        // cells, none on the table, and each row was taller than its
        // `w:trHeight` by its top border, 19pt over 31 rows)
        // The edge belongs to two rows: this row's `w:top` and the row
        // above's `w:bottom` both describe it. When they differ, Word draws
        // the heavier one (ECMA-376 17.4.38: the border with the larger
        // width, then the more visible style, wins), so the wider counts
        let cells = &table.rows[ri_now];
        let width = |side: Option<bool>, pt: f32| -> f32 {
            if side == Some(true) { if pt > 0.0 { pt } else { BORDER_PT } } else { 0.0 }
        };
        let own = cells
            .iter()
            .map(|c| width(c.borders.top, c.borders.top_pt))
            .chain(ri_now.checked_sub(1).into_iter().flat_map(|r| table.rows[r].iter())
                .map(|c| width(c.borders.bottom, c.borders.bottom_pt)))
            .fold(0.0f32, f32::max);
        let table_block = if ri_now == 0 { table.borders.top } else { table.borders.inside_h };
        // The table's own width for that edge (`w:tblBorders`), else 0.5pt
        let table_pt = table.borders.pt[if ri_now == 0 { 0 } else { 4 }];
        let border_w = if doc.odf_source {
            odf_row_rule(table, ri_now)
        } else if own > 0.0 {
            own * PT_TO_MM
        } else if table_block && cells.iter().any(|c| c.borders.top.is_none()) {
            (if table_pt > 0.0 { table_pt } else { BORDER_PT }) * PT_TO_MM
        } else {
            0.0
        };
        // **`hRule="exact"` の行は固定**です(中身が多くても伸びない。Word は切る)
        let exact = table.row_exact.get(ri_now).copied().unwrap_or(false) && iu > 0.0;
        // **`w:trHeight` belongs to the row, not to a cell** (ECMA-376
        // 17.4.80). The loop above reads it through the cells, and a cell
        // that starts or continues a vertical merge is skipped there, so a
        // row whose cells all belong to one collapsed to nothing. Rows 1 and
        // 2 of the first table of Word's booklet template 22568a97 are like
        // that, `w:trHeight` 754 and 3780 twips, and everything below them
        // sat 155pt too high (2026-09-21)
        let height = if doc.odf_source { height } else { height.max(iu) };
        // A row with an exact height is that high with its rule: in Word's PDF of the template
        // c7ca83d5 rows of 374 twips (18.7pt) with a 0.5pt rule are 18.69pt apart
        row_hs.push(match exact {
            true if doc.odf_source => odf_stated_row(table, ri_now),
            true => iu,
            false if doc.odf_source && iu > 0.0 => (height + border_w).max(odf_stated_row(table, ri_now)),
            false => height + border_w,
        });
        // **高さの指定で決まる行は、頁の境で割らない**(2026-09-09、Word の PDF で
        // 見た)。省力化の事業計画書の「２.」の行(`w:trHeight` 8637 twip、中身は
        // それより低い)を、Word は前の頁に 400pt 余っていても割らずに次の頁へ
        // 送った。中身の方が高い行(指定は下限でしかない)は割る。cantSplit と
        // 同じ印を付けて、頁割りに任せる
        if !exact && iu > 0.0 && inner_max <= iu {
            if doc.odf_source { &mut sheet.roomy_rows } else { &mut sheet.keep_rows }.push((table_no, ri_now));
        }
        // A row of an odt with a fixed height (`style:row-height`) is never split: LibreOffice
        // (sw/source/core/layout/tabfrm.cxx, SwRowFrame::IsRowSplitAllowed: "Fixed size rows are
        // never allowed to split") sends it whole to the next page, and splits it only when it
        // is taller than the page's print area (SwTabFrame::Split, SetForceRowSplitAllowed)
        if doc.odf_source && (exact || odf_row_keeps(doc, table, table_no, ri_now)) {
            sheet.keep_rows.push((table_no, ri_now));
        }
    }
    (rows_laid, row_hs)
}

/// The rows a merged cell covers grow to what it holds
///
/// **縦に結合したセルの中身が、結合した行の合計より高ければ、最後の行を伸ばす**
/// (固定の行は伸ばさない)。Word と同じ配り方です
fn stretch_merged(t: &Tab, rows_laid: &[Vec<Laid>], row_hs: &mut [f32]) {
    let Tab { table, doc, .. } = *t;
    let mut stretch: Vec<(usize, usize, f32)> = Vec::new();
    for (ri, laid) in rows_laid.iter().enumerate() {
        for l in laid.iter().filter(|l| l.v == VMerge::Start) {
            let mut k = ri;
            while let Some(next) = rows_laid.get(k + 1) {
                let continues = next
                    .iter()
                    .any(|x| x.gc <= l.gc && l.gc < x.gc + x.span && x.v == VMerge::Continue);
                if !continues {
                    break;
                }
                k += 1;
            }
            let need: f32 = l.lines.iter().map(|(_, _, h, _, _, _, _, _, _, _)| *h).sum::<f32>()
                + l.inner_tables.iter().map(|(_, _, h)| *h).sum::<f32>()
                + l.pad[0]
                + l.pad[2];
            if doc.odf_source {
                // (here the height the rows have to reach)
                stretch.push((ri, k, need + odf_row_rule(table, ri)));
                continue;
            }
            let have: f32 = row_hs[ri..=k].iter().sum();
            stretch.push((ri, k, (need - have).max(0.0)));
        }
    }
    // In an odt the last row of the merged cell takes all that is missing, and none does when
    // the height of that row is fixed (MEASURED on LibreOffice 26.8.3.1, 2026-12-26)
    if doc.odf_source {
        stretch.sort_by_key(|n| n.1);
        for (ri, k, need) in stretch.drain(..) {
            if !table.row_exact.get(k).copied().unwrap_or(false) {
                row_hs[k] += (need - row_hs[ri..=k].iter().sum::<f32>()).max(0.0);
            }
        }
    }
    // Two merged cells over the same rows both ask for the same room:
    // the larger request is the one to satisfy, not their sum (the
    // Yokohama 0848 form had two such cells over rows 1-2, and the 11pt
    // they needed was added twice). Word spreads the extra evenly over
    // the rows the cell covers, not onto the last row only: in that
    // form both rows came out 18.2pt, from 12.5pt of their own content
    // and a 3-line merged cell of 36.5pt (2026-09-19, Word's PDF)
    let mut old_one = row_hs.to_vec();
    for (ri, k, lack) in stretch {
        if lack <= 0.0 {
            continue;
        }
        let loose: Vec<usize> = (ri..=k)
            .filter(|r| !table.row_exact.get(*r).copied().unwrap_or(false))
            .collect();
        if loose.is_empty() {
            continue;
        }
        // What this cell still lacks after earlier stretches of the
        // same rows, spread over the rows that may grow
        let now_at: f32 = row_hs[ri..=k].iter().sum();
        let source_sum: f32 = old_one[ri..=k].iter().sum();
        let left_over = (lack - (now_at - source_sum)).max(0.0);
        let ratio = left_over / loose.len() as f32;
        for r in loose {
            row_hs[r] += ratio;
        }
    }
    old_one.clear();
}

/// The width of the rule under the last row (mm)
///
/// **The bottom edge of the table takes its own width too.** Each row
/// above holds the edge over it; the edge under the last row belongs to
/// no row, so the table grows by it and the rule is drawn in that space,
/// right under the content. Word's letterhead ends its header table with
/// a 4.5pt coloured bottom border (`w:tcBorders/w:bottom w:sz="36"`):
/// Word draws it from the end of the row down and starts the next
/// paragraph under it, where we drew it across the edge and started
/// 4.3pt higher (2026-09-29)
fn bottom_rule_mm(t: &Tab) -> f32 {
    let Tab { table, doc, .. } = *t;
    let width = |side: Option<bool>, pt: f32| -> f32 {
        if side == Some(true) { if pt > 0.0 { pt } else { BORDER_PT } } else { 0.0 }
    };
    let last = table.rows.last().map(|r| r.as_slice()).unwrap_or(&[]);
    let own = last.iter().map(|c| width(c.borders.bottom, c.borders.bottom_pt)).fold(0.0f32, f32::max);
    if doc.odf_source {
        odf_row_rule(table, table.rows.len())
    } else if own > 0.0 {
        own * PT_TO_MM
    } else if table.borders.bottom && last.iter().any(|c| c.borders.bottom.is_none()) {
        (if table.borders.pt[2] > 0.0 { table.borders.pt[2] } else { BORDER_PT }) * PT_TO_MM
    } else {
        0.0
    }
}

/// The second pass of a cell: its fill, its lines, tables and pictures at their places. `row_top` is
/// the top of its row, `ri`
fn place_cell(t: &Tab, grid: &Grid, row_hs: &[f32], ri: usize, row_top: f32, mut l: Laid, sheet: &mut Sheet) {
    let Tab { table, table_no, doc, squeeze, .. } = *t;
    let h = if l.v == VMerge::Start { grid.merged_h(row_hs, ri, l.gc) } else { row_hs[ri] };
    let x0 = l.x + l.pad[3];
    // **縦の揃え**(docx の `w:tcPr/w:vAlign`)。既定は上です。
    // 前はどのセルも上に置いていたので、「□認められる」の行が
    // セルの頭に張り付いていました(2026-09-01 発注者)
    let pfont2 = doc.font.clone();
    let inner_xml: f32 = l.lines.iter().map(|(_, _, h, _, _, _, _, _, _, _)| *h).sum::<f32>()
        + l.inner_tables.iter().map(|(_, _, h)| *h).sum::<f32>();
    // An ODF cell (LibreOffice) holds its text below the line above its row and its padding.
    // A docx cell keeps its text at the row's top
    let top_rule = if doc.odf_source { odf_row_rule(table, ri) } else { 0.0 };
    let free_w = (h - l.pad[0] - l.pad[2] - inner_xml - top_rule).max(0.0);
    // In a vertical cell the vertical alignment acts across the columns
    let above = match l.valign {
        _ if l.is_vertical => 0.0,
        book::VAlign::Middle => free_w / 2.0,
        book::VAlign::Bottom => free_w,
        _ => 0.0,
    };
    // **セルの塗り**(2026-08-27)。段落の背景色は模型に在り、画面は
    // 塗っていたのに、**組む所で落としていた**ので紙と PDF に出て
    // いませんでした。註記の帯も見出しの背景も印刷で消えます。
    // 罫線より先に敷くよう、`fills` は `rules` と別に持ちます。
    // The cell goes down before the paragraph bands inside it, so a
    // band stays on top of it
    if let Some(c) = l.shade.as_deref() {
        sheet.fills.push(([l.x, row_top, l.w, h], c.to_string()));
    }
    let mut yy = row_top + l.pad[0] + above + top_rule;
    let id = Some((table_no, ri, l.ci));
    let inner_w = (l.w - l.pad[1] - l.pad[3]).max(0.0);
    let cell_right = l.x + l.w;
    let n_lines = l.lines.len();
    if l.is_vertical {
        let at = [x0, row_top + l.pad[0] + top_rule, inner_w, h - l.pad[0] - l.pad[2] - top_rule];
        place_columns(&mut l, id, at, squeeze, sheet);
    }
    // セルの中の表を、何行目の前に置くかの順に写す
    let mut table_iter = l.inner_tables.into_iter().peekable();
    let picture_list = l.images;
    let anchors_of = l.anchors;
    // **The band of a paragraph inside a cell** (docx `w:pPr/w:shd`,
    // ECMA-376 17.3.1.31). It covers that paragraph's line boxes, not
    // the cell, so the lines that share a colour are collected and
    // laid down as one rectangle
    let line_shade = l.line_shade;
    let on_grid = l.on_grid;
    let mut band: Option<(String, f32, f32)> = None;
    // (The last line of each paragraph: it is not spread over the width)
    let lasts: Vec<bool> = (0..l.lines.len()).map(|j| l.lines.get(j + 1).is_none_or(|n| n.8 != l.lines[j].8)).collect();
    // **LibreOffice has no widow and orphan control, and no "keep with next", inside the rows
    // of a table that may break** (MEASURED on 26.8.3.1, 2026-12-26); see `odf_row_keeps`.
    // A frame that breaks between pages has the control and does not keep rows
    // (sw/source/core/text/widorp.cxx, WidowsAndOrphans::WidowsAndOrphans)
    let row_keeps = doc.odf_source && odf_row_keeps(doc, table, table_no, ri);
    for (j, (cells, b0, plh, (aligned, right_cell), pt, descent, (bottom_y, pushed_down, space_above, after), head, para_h_mm, next_keeps)) in l.lines.into_iter().enumerate() {
        let next_keeps = if doc.odf_source { row_keeps } else { next_keeps };
        while table_iter.peek().is_some_and(|(at, _, _)| *at <= j) {
            let (_, tmp, th) = table_iter.next().unwrap();
            copy_onto(tmp, x0, yy, sheet);
            yy += th;
        }
        // The band covers the line boxes and not the space before or
        // after the paragraph: Word paints 19.68pt behind the 16pt
        // `Heading 1` of its booklet template, whose style asks for
        // 12pt on each side (2026-09-21)
        let this_shade = line_shade.get(j).cloned().flatten();
        let (band_top, band_bottom) = (yy + space_above, yy + plh - after);
        match (&mut band, &this_shade) {
            (Some((c, _, lower)), Some(k)) if c == k => *lower = band_bottom,
            _ => {
                if let Some((c, above, lower)) = band.take() {
                    sheet.fills.push(([x0, above, inner_w, lower - above], c));
                }
                band = this_shade.clone().map(|c| (c, band_top, band_bottom));
            }
        }
        let glyph = cells.first().and_then(|c| c.font.clone()).or_else(|| pfont2.clone());
        let alone = doc.odf_source && cells.is_empty() && picture_list.iter().any(|g| g.0 == j && g.4);
        let under = bottom_y.is_none() && on_grid.get(j).and_then(|g| g.1).is_some_and(|d| d.2);
        let up = on_grid.get(j).and_then(|g| g.1).map(|d| d.0);
        let (ascent, dip) = baseline_in_cell([plh, space_above, after, pt, pushed_down], bottom_y, up, glyph.as_deref(), (alone, under));
        let box_top = yy;
        yy += ascent;
        for (_, a) in anchors_of.iter().filter(|g| g.0 == j) {
            sheet.anchors_at.push((a.clone(), x0 + descent, box_top + BASE_UP_MM));
        }
        // Images of this line: a head image ends on the baseline,
        // an image in its own line fills the box from its top
        // (`first_line_mm` already counted the head images as the
        // first line's indent, so they start that much to the left)
        let leading_w: f32 = picture_list.iter().filter(|g| g.0 == j && g.4).map(|g| g.2).sum();
        // The paragraph's alignment places the line (Word's cells
        // follow it too; before 2026-09-01 everything in a cell sat
        // on the left). The head images and the text are aligned as
        // one block, as in the body. The images were placed before
        // the alignment, so the icon of Word's letterhead, alone in a
        // centred cell, sat at the cell's left edge (2026-09-29)
        let width: f32 = cells.iter().map(|c| c.w_mm).sum::<f32>() + leading_w;
        // The line is aligned between its indents: the left one
        // (`descent`, which holds the head images too) and the right
        // one (`w:ind w:right`). The right indent was left out, so a
        // right-aligned line in a cell ran up to the cell's edge;
        // the contact lines of Word's letterhead say `w:right="96"`
        // and sat 4.8pt right of Word's (2026-09-29)
        // (LibreOffice leaves out the spaces that end a line when it places it)
        let ends: f32 = cells.iter().rev().take_while(|c| doc.odf_source && c.ch == ' ').map(|c| c.w_mm).sum();
        let free_w = inner_w - (descent - leading_w) - right_cell - (width - ends);
        let offset = match aligned {
            Align::Center => (free_w / 2.0).max(0.0),
            Align::Right => free_w.max(0.0),
            _ => 0.0,
        };
        let mut ix = x0 + offset + descent - leading_w;
        for (_, im, iw, ih, head_at, _) in picture_list.iter().filter(|g| g.0 == j && g.5.is_none()) {
            let top = if *head_at { yy - ih } else { yy - ascent };
            put_in_cell(sheet, im, [ix, top + im.valign.margins_mm().0, *iw, im.h_mm], cell_right);
            ix += iw;
        }
        // **均等割り付け**(段落の `distribute` と `w:tcFitText`)。
        // 余りを字と字の間に配ります。本文の段落と同じ配り方です
        // (The indents of the paragraph are not part of the room; they were until
        // 2026-12-26, and the last letter ran over the cell's edge)
        let free_w = if aligned == Align::Distribute && cells.len() >= 2 {
            free_w.max(0.0) / (cells.len() - 1) as f32
        } else {
            0.0
        };
        let mut cells = cells;
        squeeze_line(&mut cells, inner_w, squeeze);
        let avail = inner_w - descent - right_cell;
        let whole = lasts[j] || cells.last().is_some_and(|c| c.ch == '\n');
        let blank: f32 = cells.iter().rev().take_while(|c| matches!(c.ch, ' ' | '\u{3000}' | '\n')).map(|c| c.w_mm).sum();
        let too_long = aligned == Align::Justify && crate::font::odf_shrinks() && width - leading_w - blank > avail + FIT_EPS_MM;
        if doc.odf_source && (aligned == Align::Distribute || aligned == Align::Justify && !whole || too_long) {
            odf_spread(&mut cells, x0 + offset + descent, avail, too_long, &doc.kinsoku_rules);
        } else {
            line_up(&mut cells, x0 + offset + descent, free_w);
        }
        pictures_in_line(sheet, picture_list.iter().filter(|g| g.0 == j), &cells, yy + dip, cell_right);
        // A line of an odt without a picture keeps its place as a line of the body does: `y_mm`
        // stands `BASE_UP_MM` below its top, whatever its letters
        let (page_head, stated) = on_grid.get(j).and_then(|g| g.1).map_or((0.0, false), |d| (d.1, d.2));
        let (line_y, dip, foot) = if doc.odf_source && picture_list.iter().all(|g| g.0 != j) {
            let y = box_top + space_above + BASE_UP_MM;
            (y, yy + dip - y, (stated || cells.is_empty()).then(|| match j {
                // The first line of a cell has to fit whole for the row to break
                _ if j == 0 || !cells.is_empty() => box_top + plh - after - y,
                _ => yy + dip - y + crate::empty_foot_mm(true),
            }))
        } else {
            (yy, dip, (alone && under).then(|| box_top + plh - after + l.pad[2] - yy))
        };
        sheet.lines.push(Line { cells: cells.into(), y_mm: line_y, from_body: false,
                                x0_mm: x0 + offset + descent, byte0: b0, cell: id,
                                // **セルの中の段落も、頁の割り方の決めに乗ります**
                                // (`w:keepNext`、`w:widowControl`)。同じ番号でも
                                // セルが違えば別の段落なので、見る側は `cell` も
                                // 突き合わせます
                                para0: para_h_mm, keep_next: next_keeps, keep_lines: false, widow: !doc.odf_source || table.float_y_mm.is_some(),
                                dip_mm: dip, foot_mm: foot, before_mm: page_head, head });
        yy += plh - ascent;
    }
    if let Some((c, above, lower)) = band.take() {
        sheet.fills.push(([x0, above, inner_w, lower - above], c));
    }
    // 最後の段落より後に置く表
    while table_iter.peek().is_some_and(|(at, _, _)| *at >= n_lines) {
        let (_, tmp, th) = table_iter.next().unwrap();
        copy_onto(tmp, x0, yy, sheet);
        yy += th;
    }
    // **セルの斜線**(docx の `w:tcBorders/w:tl2br` と `w:tr2bl`)。
    //
    // 記入しない欄に斜線を引く様式は事務でよく使います。結合の
    // セルでは結合ぜんぶを1つのセルとして引きます(表計算側の
    // `paper::grid` と同じ引き方)。2026-09-03
    if l.diag.0 {
        sheet.rules.push(Rule::new([l.x, row_top, l.x + l.w, row_top + h]));
    }
    if l.diag.1 {
        sheet.rules.push(Rule::new([l.x, row_top + h, l.x + l.w, row_top]));
    }
    // クリックの当たり判定(結合したセルは結合後の大きさで当てる)
    sheet.cell_boxes.push(CellBox {
        table: table_no,
        row: ri,
        col: l.ci,
        x_mm: l.x,
        top_mm: row_top,
        w_mm: l.w,
        h_mm: h,
        // The padding below the text, and the rule at the cell's bottom edge, which
        // takes room inside the cell as well (a cell of an odt is 1mm of padding and
        // 0.5pt of rule below its last line)
        pad_below_mm: l.pad[2]
            + if doc.odf_source {
                odf_row_edge(table, ri, true)
            } else {
                table.rows.get(ri).and_then(|r| r.get(l.ci)).map_or(0.0, |c| {
                    if c.borders.bottom == Some(true) {
                        (if c.borders.bottom_pt > 0.0 { c.borders.bottom_pt } else { BORDER_PT }) * PT_TO_MM
                    } else {
                        0.0
                    }
                })
            },
        pad_above_mm: l.pad[0] + top_rule,
    });
}

/// The lines of a cell whose text runs in columns. `at`: the left edge and the top of the text, and
/// the width and the height it has
///
/// **Vertical text** (`w:textDirection` tbRl / tbRlV): each line is a
/// column, the columns run from the right edge to the left, and each
/// character stands in a line of its own, centred across its column,
/// at its place along the column (measured in Word's PDFs of the
/// certificate templates, 2026-12-15: the paragraph's `w:ind w:left`
/// is the offset from the top, `w:spacing` before and after the gaps
/// at the right and the left, `w:vAlign` moves the whole block across)
fn place_columns(l: &mut Laid, id: Option<(usize, usize, usize)>, at: [f32; 4], squeeze: bool, sheet: &mut Sheet) {
    let [x0, top, inner_w, high] = at;
    let sum_w: f32 = l.lines.iter().map(|t| t.2).sum();
    let free = (inner_w - sum_w).max(0.0);
    let shift = match l.valign {
        book::VAlign::Middle => free / 2.0,
        book::VAlign::Bottom => free,
        _ => 0.0,
    };
    let mut right = x0 + inner_w - shift;
    let col_len = high.max(0.0);
    for (mut cells, b0, plh, (aligned, right_cell), _pt, descent, (bottom_y, _, space_above, after), _head, para_h_mm, next_keeps) in std::mem::take(&mut l.lines) {
        let left = right - plh;
        let (box_r, box_l) = (right - space_above, left + after);
        right = left;
        if cells.is_empty() || box_l < l.x - 0.01 {
            continue; // beyond the left edge of the cell: cut
        }
        let width: f32 = cells.iter().map(|c| c.w_mm).sum();
        let free_w = col_len - descent - right_cell - width;
        let offset = match aligned {
            Align::Center => (free_w / 2.0).max(0.0),
            Align::Right => free_w.max(0.0),
            _ => 0.0,
        };
        let gap = if aligned == Align::Distribute && cells.len() >= 2 {
            free_w.max(0.0) / (cells.len() - 1) as f32
        } else {
            0.0
        };
        squeeze_line(&mut cells, col_len - descent - right_cell, squeeze);
        line_up(&mut cells, top + offset + descent, gap);
        let off0 = cells.iter().map(|c| c.off).min().unwrap_or(0);
        // **Where a glyph stands across its column.** Centred in the column of a
        // line of its own height. In a column of an exact height the centre of the
        // glyph is `0.773 * height - 0.325 * size` from the right edge. This is
        // MEASURED, not derived: fitted on Word for Microsoft 365's PDF of
        // template-free.jp hyoshojo_tate_a4.docx (2026-12-15; Yu Mincho 17, 22, 28
        // and 54pt in exact lines of 37.4, 44, 46.2, 64.4 and 99.9pt; all within
        // 0.3pt). No rule from the font's ascent and descent or from the line box
        // of `lh_of` was found that fits all five (see docs/design/writer.ja.adoc)
        let size_mm = cells.first().map_or(0.0, |c| c.size_pt * PT_TO_MM);
        let mid = if bottom_y == Some(true) {
            box_r - (0.773 * (box_r - box_l) - 0.325 * size_mm)
        } else {
            (box_r + box_l) / 2.0
        };
        for mut c in cells {
            c.ch = vertical_form(c.ch);
            let em = c.size_pt * PT_TO_MM;
            let along = c.x_mm;
            c.x_mm = mid - em / 2.0;
            let byte0 = b0 + c.off - off0;
            sheet.lines.push(Line { cells: vec![c].into(), y_mm: along + em * 0.85, from_body: false,
                                    x0_mm: mid - em / 2.0, byte0, cell: id,
                                    para0: para_h_mm, keep_next: next_keeps, keep_lines: false, widow: true,
                                    dip_mm: 0.0, foot_mm: None, before_mm: 0.0, head: 0 });
        }
    }
}

/// How far below the top of its line the baseline of a line in a cell is, and how far below that its
/// letters stand. `alone`: the line is a picture alone in an ODF cell, and its height was stated
///
/// **ベースラインは書体の上がりの所**です。LibreOffice と
/// 同じで、行の箱が字より高いぶんは全部ベースラインより上に
/// 置き、下に残るのは書体の足の深さだけです
/// (`sw/source/core/txtnode/fntcache.cxx` の
/// `GetFontAscent = ascent + leading`)。前は箱の高さの
/// 0.8 という割合の決め打ちで、字と下の罫線の間が元の
/// 2.5pt に対して 1.2pt でした(2026-09-01 発注者)。
///
/// 書体が引けないときと、箱に収まらないときは 0.8 のままです。
///
/// **段落が行の高さを言っている(`atLeast` / `exact`)なら、字は
/// 箱の底に置きます**(2026-09-09)。OOXML の仕様(ECMA-376
/// §17.3.1.33)の決めで、本文の [`dip_of`] と同じ置き方です。
/// 議事録の表(行 18.15pt、11pt の字)で、Word のベースラインは
/// うちより 5.5pt 下にありました
/// The box of a first line holds the space before the
/// paragraph above the text, and a last line the space after
/// below it; the baseline is measured from the text's own
/// box. Until 2026-09-19 the space before was left below the
/// text, so a title with 24pt before sat 24pt too high
/// **`w:lineRule="exact"` の行は、箱の 4/5 の所に腰が来ます**
/// (本文の [`dip_of`] と同じ。2026-09-20 に Word の PDF で
/// 測りました)。`atLeast` は今までどおり箱の底からです。
///
/// **箱は動かしません。** 行の高さは固定なので、頁を割る所が
/// 見る `y_mm` はそのままにして、字の下がり(`dip_mm`)だけで
/// 動かします。本文の段落も同じ形です
fn baseline_in_cell(line: [f32; 5], bottom_y: Option<bool>, up: Option<f32>, glyph: Option<&str>, alone: (bool, bool)) -> (f32, f32) {
    let [plh, space_above, after, pt, pushed_down] = line;
    let (alone, under) = alone;
    let mut dip = 0.0f32;
    let ascent = if let Some(up) = up {
        // (`pushed_down`: how much the pictures of the line pushed the text down)
        space_above + up + pushed_down
    } else if bottom_y.is_some() {
        let lower = (plh - after - pt * 0.28 * PT_TO_MM).max(0.0);
        if bottom_y == Some(true) {
            dip = ((plh - after) * 0.8).max(0.0) - lower;
        }
        lower
    } else {
        // **The baseline sits at the font's ascent scaled with
        // the line**, the same rule the body follows (see
        // [`dip_of`]). A multiple (`w:lineRule="auto"`) scales
        // the whole em box, so the ascent keeps its share of the
        // line's height. The share is the font's own, and the
        // line box here is the paragraph's height less the space
        // it keeps above and below. Until 2026-09-22 the cell
        // took the plain ascent, so a 1.1 line of Word's
        // business plan e22e6b47 sat 0.9pt high
        let box_h = (plh - space_above - after).max(0.0);
        // The share of the line the ascent takes. A line taller
        // than the text keeps the text at the top, so the share
        // never grows past the font's own (see [`dip_of`])
        let ratio = match (crate::font::line_ascent_em(glyph),
                          crate::font::line_em(glyph)) {
            (Some(a), Some(z)) if z > 0.0 => {
                let natural_h = pt * z * PT_TO_MM;
                Some(if box_h > natural_h && natural_h > 0.0 { a * pt * PT_TO_MM / box_h } else { a / z })
            }
            _ => None,
        };
        let above = match ratio {
            Some(w) if box_h > 0.0 => box_h * w,
            // 書体が引けない行は今までどおり箱の 8 割
            _ => (plh - space_above) * 0.8,
        };
        above + pushed_down + space_above
    };
    // A line of a picture alone in an ODF cell: the picture stands on the baseline and
    // the line has its height (see the first pass), so the baseline is the line's bottom
    // (less the space after) and the picture's top is the line's top. Without this the
    // baseline took the picture's height on top of the font's ascent, which put the
    // picture 20mm below its line in a cell of 30mm of picture
    let ascent = if alone && under {
        // (a spacing under 100%, [`odf_picture_shift_mm`])
        space_above + (plh - space_above - after) * 0.8
    } else if alone {
        plh - after - pushed_down
    } else {
        ascent
    };
    (ascent, dip)
}

/// The pictures in this line stand at the right edge of the cell
/// they follow, on the baseline
fn pictures_in_line<'a>(sheet: &mut Sheet, pictures: impl Iterator<Item = &'a CellImage>, cells: &[Cell], base_y: f32, cell_right: f32) {
    let mut groups: Vec<(usize, Vec<(&InlineImage, f32)>)> = Vec::new();
    for (_, im, _, _, _, ci) in pictures.filter(|g| g.5.is_some()) {
        let (ci, top) = ci.unwrap();
        match groups.iter_mut().find(|g| g.0 == ci) {
            Some(g) => g.1.push((im, top)),
            None => groups.push((ci, vec![(im, top)])),
        }
    }
    for (ci, ims) in groups {
        let Some(c) = cells.get(ci) else { continue };
        let total: f32 = ims.iter().map(|(im, _)| im.w_mm).sum();
        let end = c.x_mm + c.w_mm;
        let mut ix = if c.w_mm >= total - 0.01 { end - total } else { end };
        for (im, top) in ims {
            put_in_cell(sheet, im, [ix, base_y + top, im.w_mm, im.h_mm], cell_right);
            ix += im.w_mm;
        }
    }
}

/// The rows that begin a new page
fn row_page_breaks(t: &Tab, first_line: usize, sheet: &mut Sheet) {
    let Tab { table, table_no, doc, .. } = *t;
    // A paragraph with a page break before it starts its row on a new page (`w:pageBreakBefore`,
    // ECMA-376 17.3.1.23). A break that stands alone in the paragraph before the table
    // (`w:br w:type="page"`) is read as one before the first paragraph of the table. A table inside
    // a cell makes no page, and LibreOffice does not break a page in a table of an odt
    if table_no < usize::MAX / 2 && !doc.odf_source && table.float_y_mm.unwrap_or(0.0) >= 0.0 {
        for (ri, row) in table.rows.iter().enumerate() {
            if (ri == 0 && first_line == 0) || !row.iter().any(|c| c.v_merge != VMerge::Continue && c.paragraphs.iter().any(|p| p.page_break_before)) {
                continue;
            }
            // The highest line of the row takes the break
            let at = sheet.lines[first_line..].iter().filter(|l| matches!(l.cell, Some((t, r, _)) if t == table_no && r == ri)).map(|l| l.y_mm).fold(f32::MAX, f32::min);
            if at < f32::MAX && sheet.breaks.last().is_none_or(|b| *b < at - 0.01) {
                sheet.breaks.push(at);
            }
        }
    }
}

/// The level rules of the table
fn level_rules(t: &Tab, grid: &Grid, xs: &[f32], tops: &[f32], bottom_w: f32, sheet: &mut Sheet) {
    let Tab { table, .. } = *t;
    let ncols = xs.len() - 1;
    // 罫線・横: 行の境ごとに、格子を歩いて「引ける区間」を繋いで引く。
    // 縦結合の中を横切る線は引かない
    // `tops` は行より1つ多い(上端に加えて最後の下端を持つ)ので、
    // そのまま歩けば行の境を全部通る
    for (b, &y) in tops.iter().enumerate() {
        // The bottom edge is drawn in the width the table gave it
        let y = if b >= grid.cells.len() { y + bottom_w / 2.0 } else { y };
        // **その辺を引く決まりか**(2026-08-30)。docx の `w:tblBorders` に
        // 挙がっていない辺は引きません。前は必ず四方に引いていたので、
        // 下線だけの様式が枠だらけになっていました
        let draws_across = if b == 0 {
            table.borders.top
        } else if b >= grid.cells.len() {
            table.borders.bottom
        } else {
            table.borders.inside_h
        };
        // **桁ごとに決めてから繋ぎます。** セルごとに指定が違う様式
        // (記入欄だけ下線)があるので、先に区間をまとめてしまうと
        // 先頭のセルの指定で塗り潰されます
        let draws_at = |g: usize| -> bool {
            // 境の下の行が Continue なら、この格子の上に線は引かない
            if b > 0 && b < grid.cells.len()
                && matches!(grid.cover(b, g), Some((_, _, VMerge::Continue)))
            {
                return false;
            }
            // A cell's word wins over the table's. When the bottom of the cell above and the top
            // of the cell below differ and one of them is no border, the other is drawn
            // (ECMA-376 17.4.66, rules 5 and 6), as for the upright lines below
            let above = b.checked_sub(1).and_then(|r| grid.cell_at(r, g)).and_then(|c| c.borders.bottom);
            let cell_below = grid.cell_at(b, g).and_then(|c| c.borders.top);
            match (above, cell_below) {
                (Some(true), _) | (_, Some(true)) => true,
                (None, None) => draws_across,
                _ => false,
            }
        };
        // **How wide that edge is drawn** (`w:sz`, ECMA-376 17.3.4, in pt).
        // The cell that names the edge names the width too; 0 leaves the
        // 0.5pt an ordinary edge is drawn with. Word's invoice template
        // 0644da1f gives the bottom of its last row `w:sz="18"` (2.25pt)
        // through the `lastRow` band of its table style (2026-09-21)
        let thickness = |g: usize| -> (f32, u8, Option<[u8; 3]>, u8) {
            let dash_of = |c: &Cellbox, side: usize| c.borders.pens[side].filter(|p| !p.is_none()).map_or(0, |p| p.dash());
            let above = b
                .checked_sub(1)
                .and_then(|r| grid.cell_at(r, g))
                .filter(|c| c.borders.bottom == Some(true))
                .map(|c| (c.borders.bottom_pt, c.borders.bottom_lines, c.borders.bottom_rgb, dash_of(c, 2)));
            let cell_below = grid.cell_at(b, g)
                .filter(|c| c.borders.top == Some(true))
                .map(|c| (c.borders.top_pt, c.borders.top_lines, c.borders.top_rgb, dash_of(c, 0)));
            // An edge no cell names takes the table's (`w:tblBorders`)
            let edge = if b == 0 { 0 } else if b >= grid.cells.len() { 2 } else { 4 };
            above.or(cell_below).unwrap_or((table.borders.pt[edge], table.borders.lines_of(edge), table.borders.rgb[edge], table.borders.dash_of(edge)))
        };
        let mut g = 0usize;
        while g < ncols {
            if !draws_at(g) {
                g += 1;
                continue;
            }
            let start = g;
            let (pt, n_strokes, rgb, dash) = thickness(g);
            while g < ncols
                && draws_at(g)
                && (thickness(g).0 - pt).abs() < 0.001
                && thickness(g).2 == rgb
                && thickness(g).3 == dash
            {
                g += 1;
            }
            // **`double` と `triple` は細い線の並びです**(ECMA-376
            // 17.18.2)。`pt` はその全部が占める幅で、1 本ずつに開きます
            sheet
                .rules
                .extend(Rule { at: [xs[start], y, xs[g], y], pt, rgb, dash }.expand(n_strokes));
        }
    }
}

/// The upright rules of the table
fn upright_rules(t: &Tab, grid: &Grid, xs: &[f32], tops: &[f32], sheet: &mut Sheet) {
    let Tab { table, .. } = *t;
    let ncols = xs.len() - 1;
    // 罫線・縦: 行ごとに、結合後のセルの縁に引く(結合の中には引かない)。
    // A cell's own `w:tcBorders` (left / right) wins over the table's rule for
    // that edge, the same way the horizontal rules above take the cell's top
    // and bottom. Until 2026-09-19 only the table's rule was consulted, so a
    // form whose borders are all on the cells (no `w:tblBorders`, as Word
    // writes for many public forms) had no vertical rules at all
    for (ri, row) in grid.cells.iter().enumerate() {
        let (top, bottom) = (tops[ri], tops[ri + 1]);
        // (x, what the cells on either side say about this edge: on or off,
        // colour, width in pt with all the lines, number of lines)
        type Edge = (f32, Option<bool>, Option<[u8; 3]>, f32, u8, u8);
        let mut edges: Vec<Edge> = Vec::new();
        for (gc, span, _) in row {
            let c = grid.cell_at(ri, *gc);
            let b = c.map(|c| c.borders);
            edges.push((
                xs[*gc],
                b.and_then(|b| b.left),
                b.and_then(|b| b.left_rgb),
                b.map_or(0.0, |b| b.left_pt),
                b.map_or(1, |b| b.left_lines),
                b.and_then(|b| b.pens[1]).filter(|p| !p.is_none()).map_or(0, |p| p.dash()),
            ));
            edges.push((
                xs[(gc + span).min(ncols)],
                b.and_then(|b| b.right),
                b.and_then(|b| b.right_rgb),
                b.map_or(0.0, |b| b.right_pt),
                b.map_or(1, |b| b.right_lines),
                b.and_then(|b| b.pens[3]).filter(|p| !p.is_none()).map_or(0, |p| p.dash()),
            ));
        }
        if row.is_empty() {
            edges.push((xs[0], None, None, 0.0, 1, 0));
            edges.push((xs[ncols], None, None, 0.0, 1, 0));
        }
        edges.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        // Two cells share an edge: a line is drawn when either of them asks
        // for one (Word draws the more visible of two conflicting borders)
        let mut merged: Vec<Edge> = Vec::new();
        for (x, say, rgb, pt, lines, dash) in edges {
            match merged.last_mut() {
                Some((lx, lsay, lrgb, lpt, llines, ldash)) if (*lx - x).abs() < 0.01 => {
                    *lsay = match (*lsay, say) {
                        (Some(true), _) | (_, Some(true)) => Some(true),
                        (Some(false), _) | (_, Some(false)) => Some(false),
                        _ => None,
                    };
                    *lrgb = lrgb.or(rgb);
                    // The wider of the two is the more visible
                    if pt > *lpt {
                        *lpt = pt;
                        *llines = lines;
                        *ldash = dash;
                    }
                }
                _ => merged.push((x, say, rgb, pt, lines, dash)),
            }
        }
        for (x, say, rgb, wpt, lines, dash) in merged {
            // 左端・右端・その間で、引く決まりが違います
            let edge = if (x - xs[0]).abs() < 0.01 {
                1
            } else if (x - xs[ncols]).abs() < 0.01 {
                3
            } else {
                5
            };
            let draws_table = [table.borders.left, table.borders.right, table.borders.inside_v][(edge - 1) / 2];
            if say.unwrap_or(draws_table) {
                // A side no cell names takes the table's width and colour; a
                // side a cell names takes the cell's (`w:sz` of `w:left` and
                // `w:right`, ECMA-376 17.4.67), 0 being the ordinary width
                let (pt, rgb, lines, dash) = if say.is_none() {
                    (table.borders.pt[edge], rgb.or(table.borders.rgb[edge]), table.borders.lines_of(edge), table.borders.dash_of(edge))
                } else {
                    (wpt, rgb, lines, dash)
                };
                // `double` and `triple` are a row of thin lines side by side
                sheet.rules.extend(Rule { at: [x, top, x, bottom], pt, rgb, dash }.expand(lines));
            }
        }
    }
}

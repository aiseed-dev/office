//! Lays a sheet out on pages: which columns and rows each page takes, where the rows stand, and
//! where the shapes and the pictures go.
//!
//! The columns are divided into bands that fit the width of the paper, and every band is printed
//! with all its rows before the next one (Excel's "down, then over"). The shapes and the pictures
//! hang on cells, so they come after the rows, from where the rows went.
use super::*;
use std::collections::BTreeMap;

const MM_PX: f32 = 25.4 / 96.0;

/// A part of the sheet to print: the first row and the one after the last, then the columns
type Area = (u32, u32, u32, u32);

/// The measures that hold for the whole sheet
struct Lay<'a> {
    grid: &'a Grid,
    paper: Paper,
    setup: &'a PrintSetup,
    /// Of the print setup, or what makes the sheet fit the pages (1.0 is 100%)
    scale: f32,
    /// Left, right, top, bottom
    margins: Margins,
    /// The first column that is printed, and the widths from there on. A hidden column has none
    c0: u32,
    col_mm: Vec<f32>,
    /// The rows and the columns repeated on each page
    title_rows: Vec<u32>,
    title_cols: Vec<u32>,
}

/// Columns that fit beside each other on a page, with the rows to print of them
struct Band {
    rows: std::ops::Range<u32>,
    /// The columns, the repeated ones first. `col_x` has their left edges and one more
    cols: Vec<u32>,
    col_x: Vec<f32>,
    col_mm: Vec<f32>,
    /// The left margin, with what centres the band on the page
    ml: f32,
    /// Where each row went: its page and its top. The shapes find their place from it
    placed: BTreeMap<u32, (usize, f32)>,
}

/// Where a box that hangs on a cell stands on one page
struct Place {
    page: usize,
    /// The left and the top of its cell, in mm from the left and the bottom of the page
    x: f32,
    y_top: f32,
    /// The part of the page it is cut to ([x, y, w, h] from the bottom left), when it goes on
    /// on another page
    clip: Option<[f32; 4]>,
}

/// Draws the sheet. Returns its pages, how many columns are wider than the paper, and the margins.
/// With `carry` it begins on the last page there is
pub(super) fn draw_sheet(
    board: &mut Board,
    grid: &Grid,
    paper: Paper,
    setup: &PrintSetup,
    carry: bool,
) -> (std::ops::Range<usize>, u32, Margins) {
    let (rows, cols) = printed_extent(board, grid, setup);
    // The print areas, or the whole sheet. **Several areas are printed one after the other**
    let areas: Vec<Area> = if setup.areas.is_empty() {
        vec![(0, rows, 0, cols)]
    } else {
        setup.areas.iter().map(|ab| area_within(ab, rows, cols)).collect()
    };
    let lay = Lay::new(grid, paper, setup, &areas);
    let first = if carry { board.len() - 1 } else { board.add_page(paper) };
    if !setup.as_libreoffice {
        board.scales.push((first, lay.scale));
    }
    // The page that is being drawn (the header and the footer wait for the number of pages)
    let mut cur = first;
    let mut bands = lay.bands(&areas);
    let look = Look {
        // The names of the faces to embed: the face a cell names becomes a number
        fonts: board.fonts.clone(),
        advances: board.advances.clone(),
        want_text: board.want_text.clone(),
        // Duplicates, top N and averages need the figures of their whole range
        cond: setup.cond.clone().unwrap_or_else(|| grid.cond.iter().map(|r| (r.clone(), r.aux(grid))).collect()),
    };
    for (i, band) in bands.iter_mut().enumerate() {
        if i > 0 {
            cur = board.add_page(paper);
        }
        lay.draw_band(board, band, &look, &mut cur);
    }
    let floating = Floating { lay: &lay, bands: &bands, first };
    floating.draw_shapes(board, &look.fonts);
    floating.draw_images(board);
    // **A page with nothing on it is left out**, as in Excel: a page right of the first one may
    // have no row that reaches it. Excel prints those before the first text (see there). It can only be seen here, before the headers and the footers
    // put text on every page
    board.drop_blank_pages(first, !setup.as_libreoffice);
    // A column wider than the paper cannot be divided: it is cut there
    let usable = lay.usable_w();
    let clipped = lay.col_mm.iter().filter(|w| **w > usable + 0.1).count() as u32;
    (first..board.len(), clipped, lay.margins)
}

/// How many rows and columns are printed: those with something in them, and those of [`with_objects`]
fn printed_extent(board: &Board, grid: &Grid, setup: &PrintSetup) -> (u32, u32) {
    let (rows, mut cols) = grid.print_extent();
    if setup.as_libreoffice {
        cols = overflow_cols(grid, setup, &board.fonts, &board.advances, rows, cols);
    }
    with_objects(grid, setup, (rows, cols))
}

/// The rows and columns to print together with **those a shape or a picture covers** (Excel prints
/// the area that holds objects; checked on Excel 16.0.20527, 2026-11-04). The page of a photo
/// ledger holds a picture 480pt wide from column A, and Excel prints the columns under it, so the
/// part that does not fit the page goes on a page of its own
pub(super) fn with_objects(grid: &Grid, setup: &PrintSetup, (mut rows, mut cols): (u32, u32)) -> (u32, u32) {
    // The last row or column that a length reaches, from the one it begins in
    let reach = |first: u32, last: u32, length: f32, size: &dyn Fn(u32) -> f32| {
        let mut left = length;
        let mut i = first;
        loop {
            left -= size(i);
            if left <= 0.01 || i >= last {
                return i;
            }
            i += 1;
        }
    };
    let row_mm = |r: u32| if grid.row_hidden.contains(&r) { 0.0 } else { row_print_mm(grid, r, &setup.col_basis, 1.0) };
    let col_mm = |c: u32| {
        if grid.col_hidden.contains(&c) { 0.0 } else { grid.col_width_mm(c, &setup.col_basis) * setup.col_basis.col_print }
    };
    let mut cover = |at: book::Pos, (dx, dy): (f32, f32), (w, h): (f32, f32)| {
        rows = rows.max(reach(at.row, 1_048_575, (dy + h) * MM_PX, &row_mm) + 1);
        cols = cols.max(reach(at.col, 16_383, (dx + w) * MM_PX, &col_mm) + 1);
    };
    for sp in grid.shapes.iter().chain(grid.shapes_new.iter()).filter(|sp| !sp.no_print) {
        cover(sp.at, (sp.dx_px, sp.dy_px), (sp.width_px, sp.height_px));
    }
    for im in grid.images.iter().chain(grid.images_new.iter()).filter(|im| !im.look.no_print) {
        cover(im.at, (im.dx_px, im.dy_px), (im.width_px, im.height_px));
    }
    for s in &setup.sparklines {
        rows = rows.max(s.at.row + 1);
        cols = cols.max(s.at.col + 1);
    }
    (rows, cols)
}

/// The left edges of columns that stand side by side, and the right edge of the last
fn edges(widths: &[f32]) -> Vec<f32> {
    let mut x = vec![0.0f32];
    for w in widths {
        x.push(x[x.len() - 1] + w);
    }
    x
}

/// What the rows are drawn with
struct Look {
    fonts: Vec<String>,
    advances: Advances,
    want_text: WantText,
    cond: Vec<(book::CondRule, book::CondAux)>,
}

impl<'a> Lay<'a> {
    fn new(grid: &'a Grid, paper: Paper, setup: &'a PrintSetup, areas: &[Area]) -> Lay<'a> {
        // There is **one scale for the sheet** (as in Excel), measured on what covers all its
        // areas: with one for each, a table would be printed in several sizes
        let all = (
            areas.iter().map(|a| a.0).min().unwrap_or(0),
            areas.iter().map(|a| a.1).max().unwrap_or(0),
            areas.iter().map(|a| a.2).min().unwrap_or(0),
            areas.iter().map(|a| a.3).max().unwrap_or(0),
        );
        let (_, r1, c0, c1) = all;
        // Margins go through the same rounding as rows (whole points on the Mac)
        let (l, r, t, b) = setup.margins_mm.unwrap_or((paper.margin_mm, paper.margin_mm, paper.margin_mm, paper.margin_mm));
        let pt = |mm: f32| floor_mm(mm * 72.0 / 25.4, &setup.col_basis);
        let margins = (pt(l), pt(r), pt(t), pt(b));
        // The scale of the print setup, for columns, rows and text alike. **"Fit to N pages" goes
        // before it** (as in Excel)
        let scale = fit_scale(grid, paper, setup, all, margins)
            .unwrap_or_else(|| grid.print_scale.unwrap_or(100).clamp(10, 400) as f32 / 100.0);
        // The hidden rows and columns, those of a closed group too, are not printed
        let col_mm = (c0..c0 + (c1 - c0).max(1))
            .map(|c| {
                if grid.col_hidden.contains(&c) { 0.0 } else { col_print_mm(&setup.col_basis, grid.col_width_mm(c, &setup.col_basis), scale) }
            })
            .collect();
        // Titles outside of what is printed are not repeated
        let title_rows = grid.print_title_rows.map(|(a, b)| (a..=b).filter(|r| *r < r1).collect()).unwrap_or_default();
        let title_cols = grid.print_title_cols.map(|(a, b)| (a..=b).filter(|c| *c >= c0 && *c < c1).collect()).unwrap_or_default();
        Lay { grid, paper, setup, scale, margins, c0, col_mm, title_rows, title_cols }
    }

    fn usable_w(&self) -> f32 {
        self.paper.width_mm - self.margins.0 - self.margins.1
    }

    fn usable_h(&self) -> f32 {
        self.paper.height_mm - self.margins.2 - self.margins.3
    }

    /// Excel on Windows begins the print 4 dots of 600 dpi (0.48pt) right of the left margin and
    /// under the top one, at every scale and with every standard font (measured on 2026-12-28 in
    /// PDFs of Excel 16: 46 templates and 20 forms). A direction that is centred has it not
    fn start_mm(&self) -> f32 {
        if self.setup.as_libreoffice || self.setup.col_basis.dpi != 96.0 { 0.0 } else { 0.48 * 25.4 / 72.0 }
    }

    /// The top of the first row on a page
    fn top(&self) -> f32 {
        self.paper.height_mm - self.margins.2 - if self.grid.v_centered { 0.0 } else { self.start_mm() }
    }

    fn row_mm(&self, r: u32) -> f32 {
        if self.grid.row_hidden.contains(&r) {
            return 0.0;
        }
        row_print_mm(self.grid, r, &self.setup.col_basis, self.scale)
    }

    /// The width of a column, also of one that is not printed
    fn col_w(&self, c: u32) -> f32 {
        c.checked_sub(self.c0).and_then(|i| self.col_mm.get(i as usize).copied()).unwrap_or_else(|| {
            let basis = &self.setup.col_basis;
            col_print_mm(basis, basis.default_mm(8.0), self.scale)
        })
    }

    /// The left margin, with what centres `width` on the page (`printOptions@horizontalCentered`)
    fn left(&self, width: f32) -> f32 {
        let (ml, mr, ..) = self.margins;
        if self.grid.h_centered { ml + ((self.paper.width_mm - ml - mr - width) / 2.0).max(0.0) } else { ml + self.start_mm() }
    }

    /// The bands of each area: a new area and a new band each begin a page
    fn bands(&self, areas: &[Area]) -> Vec<Band> {
        let usable = self.usable_w();
        // The repeated columns take their width from the others
        let repeated = |start: u32| -> f32 { band_cols(&self.title_cols, start, 0).iter().map(|t| self.col_w(*t)).sum() };
        let mut out = Vec::new();
        for &(r0, r1, c0, c1) in areas {
            let mut start = c0;
            let mut w = 0.0f32;
            for c in c0..c1 {
                let cw = self.col_w(c);
                // (a page break of the sheet begins a band too)
                if w > 0.0 && (col_break(self.grid, c) || w + cw > usable - repeated(start) + 0.1) {
                    out.push(self.band(r0..r1, start, c - start));
                    start = c;
                    w = 0.0;
                }
                w += cw;
            }
            out.push(self.band(r0..r1, start, c1 - start));
        }
        out
    }

    fn band(&self, rows: std::ops::Range<u32>, start: u32, n: u32) -> Band {
        let cols = band_cols(&self.title_cols, start, n);
        let col_mm: Vec<f32> = cols.iter().map(|c| self.col_w(*c)).collect();
        let col_x = edges(&col_mm);
        let ml = self.left(col_x[col_x.len() - 1]);
        Band { rows: rows.start..rows.end.max(rows.start + 1), cols, col_x, col_mm, ml, placed: BTreeMap::new() }
    }

    /// Does row `r` begin a page, with `used` mm of rows above it?
    fn begins_page(&self, r: u32, rh: f32, used: f32) -> bool {
        used > 0.0 && (row_break(self.grid, r) || used + rh > self.usable_h())
    }

    /// How far the rows of each page of a band stand down to be in the middle of it
    /// (`printOptions@verticalCentered`). Empty when they stand at the top
    fn centring(&self, rows: std::ops::Range<u32>) -> Vec<f32> {
        if !self.grid.v_centered {
            return Vec::new();
        }
        let mut used = Vec::new();
        let mut h = 0.0f32;
        for r in rows.filter(|r| !self.grid.row_hidden.contains(r)) {
            let rh = self.row_mm(r);
            if self.begins_page(r, rh, h) {
                used.push(h);
                h = if self.title_rows.contains(&r) { 0.0 } else { self.title_rows.iter().map(|t| self.row_mm(*t)).sum() };
            }
            h += rh;
        }
        used.push(h);
        used.into_iter().map(|h| ((self.usable_h() - h) / 2.0).max(0.0)).collect()
    }

    /// The names of the columns above the rows (`printOptions@headings`)
    fn draw_col_heads(&self, ink: &mut Ink<'_>, band: &Band) {
        if !self.grid.print_headings {
            return;
        }
        for (i, &c) in band.cols.iter().enumerate() {
            let x = self.margins.0 + band.col_x[i] + band.col_mm[i] / 2.0 - 1.0;
            let name = book::Pos::new(0, c).a1();
            ink.text(name.trim_end_matches('1'), 6.5, x, self.top() + 1.5, HEAD_GREY, false);
        }
    }

    /// Draws the rows of a band from the top of page `cur` on, and remembers where they went
    fn draw_band(&self, board: &mut Board, band: &mut Band, look: &Look, cur: &mut usize) {
        let mut placed = std::mem::take(&mut band.placed);
        let down = self.centring(band.rows.clone());
        // Which page of the band this is, and the height of the rows on it so far
        let mut page = 0usize;
        let mut used = 0.0f32;
        let y_top = |page: usize, used: f32| self.top() - down.get(page).copied().unwrap_or(0.0) - used;
        self.draw_col_heads(&mut board.ink(*cur), band);
        // Only which row it is, its top and its height change
        let row = Row {
            grid: self.grid,
            r: band.rows.start,
            y_top: 0.0,
            rh: 0.0,
            ml: band.ml,
            cols: &band.cols,
            col_x: &band.col_x,
            col_mm: &band.col_mm,
            scale: self.scale,
            cond_prep: &look.cond,
            date1904: self.setup.date1904,
            fonts: &look.fonts,
            advances: &look.advances,
            col_basis: self.setup.col_basis,
            default_pt: self.setup.default_pt,
            want_text: &look.want_text,
            theme: &self.setup.theme,
            cell_styles: &self.setup.cell_styles,
            sparklines: &self.setup.sparklines,
            default_font: &self.setup.default_font,
            as_libreoffice: self.setup.as_libreoffice,
        };
        for r in band.rows.clone().filter(|r| !self.grid.row_hidden.contains(r)) {
            let rh = self.row_mm(r);
            if self.begins_page(r, rh, used) {
                used = 0.0;
                page += 1;
                *cur = board.add_page(self.paper);
                self.draw_col_heads(&mut board.ink(*cur), band);
                // The title rows, unless this row is one of them
                if !self.title_rows.contains(&r) {
                    for &t in &self.title_rows {
                        let th = self.row_mm(t);
                        Row { r: t, y_top: y_top(page, used), rh: th, ..row }.draw(&mut board.ink(*cur));
                        used += th;
                    }
                }
            }
            let row = Row { r, y_top: y_top(page, used), rh, ..row };
            placed.entry(r).or_insert((*cur, row.y_top));
            used += rh;
            wanted_cells(board, *cur, &row);
            row.draw(&mut board.ink(*cur));
        }
        band.placed = placed;
    }
}

/// Where the wanted cells of this row landed ([`Board::want_cells`])
fn wanted_cells(board: &mut Board, page: usize, row: &Row<'_>) {
    if board.want_cells.is_empty() || row.rh <= 0.0 {
        return;
    }
    for (i, &c) in row.cols.iter().enumerate().filter(|(i, _)| row.col_mm[*i] > 0.0) {
        if let Some(key) = board.want_cells.get(&book::Pos::new(row.r, c)) {
            board.leaves[page].spots.push(pdfw::Spot {
                key: key.clone(),
                x_mm: row.ml + row.col_x[i],
                y_mm: row.y_top - row.rh,
                w_mm: row.col_mm[i],
                h_mm: row.rh,
            });
        }
    }
}

/// The shapes and the pictures, on the pages where the rows went
struct Floating<'a> {
    lay: &'a Lay<'a>,
    bands: &'a [Band],
    /// The first page of the sheet
    first: usize,
}

impl Floating<'_> {
    /// Page, left and top of a cell
    fn cell_at(&self, at: book::Pos) -> (usize, f32, f32) {
        let lay = self.lay;
        // The place of a row that is not printed (a hidden one, say) counts from the row above it
        let above = |band: &Band| {
            band.placed.range(..=at.row).next_back().map(|(r, (p, y))| (*p, *y - (*r..at.row).map(|r| lay.row_mm(r)).sum::<f32>()))
        };
        // A cell in a later band of columns is on that band's page
        let later = self.bands.iter().skip(1).filter(|b| !b.placed.is_empty());
        if let Some(band) = later.into_iter().find(|b| b.cols.contains(&at.col) && !lay.title_cols.contains(&at.col)) {
            if let Some((page, y)) = above(band) {
                return (page, band.x_of(at.col), y);
            }
        }
        let x: f32 = (lay.c0..at.col).map(|c| lay.col_w(c)).sum();
        let (page, y) = self.bands.first().and_then(above).unwrap_or((self.first, lay.top()));
        // (all columns together are centred here, as the rows of the only band are)
        (page, lay.left(lay.col_mm.iter().sum()) + x, y)
    }

    /// **A shape that runs over a page break is drawn on each page it
    /// reaches, cut to that page's part of the sheet.** A printed page
    /// is a window on the sheet, and Excel prints the photo frame of
    /// MHLW's resume form, which runs over the manual column break, half
    /// on the first page and half on the page of the next band of
    /// columns. It was drawn whole on the first page, out into the
    /// margin (2026-09-29). A shape on one page is not cut
    fn places(&self, at: book::Pos, right_px: f32, down_px: f32) -> Vec<Place> {
        let lay = self.lay;
        let right = right_px * MM_PX * lay.scale;
        let down = down_px * MM_PX * lay.scale;
        // The last column and row the box reaches
        let (mut c_end, mut acc) = (at.col, lay.col_w(at.col));
        while acc < right - 0.01 && ((c_end + 1).saturating_sub(lay.c0) as usize) < lay.col_mm.len() {
            c_end += 1;
            acc += lay.col_w(c_end);
        }
        let (mut r_end, mut acc) = (at.row, lay.row_mm(at.row));
        let mut n = 0;
        while acc < down - 0.01 && n < 100_000 {
            r_end += 1;
            acc += lay.row_mm(r_end);
            n += 1;
        }
        // A cell of the box on each page, and the band of columns it is in
        let mut cells: BTreeMap<usize, (u32, u32, &Band)> = Default::default();
        for (i, band) in self.bands.iter().enumerate() {
            for &c in band.cols.iter().filter(|c| (at.col..=c_end).contains(*c) && !(i > 0 && lay.title_cols.contains(*c))) {
                for (&r, &(page, _)) in band.placed.range(at.row..=r_end) {
                    cells.entry(page).or_insert((c, r, band));
                }
            }
        }
        if cells.len() <= 1 {
            let (page, x, y_top) = self.cell_at(at);
            return vec![Place { page, x, y_top, clip: None }];
        }
        cells
            .into_iter()
            .map(|(page, (c, r, band))| Place {
                page,
                x: band.x_of(c) - (at.col..c).map(|c| lay.col_w(c)).sum::<f32>(),
                y_top: band.placed[&r].1 + (at.row..r).map(|r| lay.row_mm(r)).sum::<f32>(),
                clip: Some([band.ml, lay.top() - lay.usable_h(), band.col_x[band.col_x.len() - 1], lay.usable_h()]),
            })
            .collect()
    }

    /// Stacking order of the floating objects, above the body (z 0): the
    /// ones read from the file by their place in it (the first at the
    /// bottom, ECMA-376 Part 1 §20.5.2.35, §19.3.1.45), then the ones made
    /// in the app, shapes under pictures, the order the xlsx writer uses.
    /// This is the place of the ones made in the app
    fn z_new(&self) -> i32 {
        let grid = self.lay.grid;
        1 + grid.shapes.iter().map(|s| s.z).chain(grid.images.iter().map(|im| im.z)).max().map_or(0, |z| z as i32 + 1)
    }

    /// A shape that stretches with its cells (twoCellAnchor) takes its size from the cell of its
    /// lower right corner. So it keeps to the edge of that cell, also where our widths of the
    /// columns differ a little from Excel's
    fn sized(&self, sp: &book::SheetShape) -> book::SheetShape {
        let lay = self.lay;
        let mut out = sp.clone();
        if let Some((to, dx, dy)) = sp.to.filter(|(to, ..)| to.col >= sp.at.col && to.row >= sp.at.row) {
            let w: f32 = (sp.at.col..to.col).map(|c| lay.col_w(c)).sum();
            let h: f32 = (sp.at.row..to.row).map(|r| lay.row_mm(r)).sum();
            out.width_px = (w / (MM_PX * lay.scale) - sp.dx_px + dx).max(1.0);
            out.height_px = (h / (MM_PX * lay.scale) - sp.dy_px + dy).max(1.0);
        }
        out
    }

    fn draw_shapes(&self, board: &mut Board, fonts: &[String]) {
        let grid = self.lay.grid;
        let scale = self.lay.scale;
        let z_new = self.z_new();
        let shapes: Vec<book::SheetShape> = grid.shapes.iter().chain(grid.shapes_new.iter()).map(|sp| self.sized(sp)).collect();
        // In the order of the pages
        let mut placed: Vec<(usize, Place, bool)> = Vec::new();
        for (k, sp) in shapes.iter().enumerate().filter(|(_, sp)| !sp.no_print) {
            let places = self.places(sp.at, sp.dx_px + sp.width_px, sp.dy_px + sp.height_px);
            placed.extend(places.into_iter().enumerate().map(|(n, p)| (k, p, n == 0)));
        }
        placed.sort_by_key(|(_, p, _)| p.page);
        let wanted = std::mem::take(&mut board.want_shapes);
        for (k, Place { page, x, y_top, clip }, first) in placed {
            let sp = &shapes[k];
            if let Some(key) = wanted.get(&k).filter(|_| first) {
                let (w, h) = (sp.width_px * MM_PX * scale, sp.height_px * MM_PX * scale);
                board.leaves[page].spots.push(pdfw::Spot {
                    key: key.clone(),
                    x_mm: x + sp.dx_px * MM_PX * scale,
                    y_mm: y_top - sp.dy_px * MM_PX * scale - h,
                    w_mm: w,
                    h_mm: h,
                });
            }
            let kana_palt = board.advances.palt_allowed;
            let ink = &mut board.ink(page);
            let before = LeafCounts::of(ink.leaf);
            ink.z = if k < grid.shapes.len() { 1 + sp.z as i32 } else { z_new };
            draw_shape(ink, sp, x, y_top, scale, (fonts, kana_palt));
            if let Some(rect) = clip {
                before.cut_after(ink.leaf, rect);
            }
        }
    }

    /// (The formulas of a workbook are pictures too: they are set when the file is read)
    fn draw_images(&self, board: &mut Board) {
        let grid = self.lay.grid;
        let scale = self.lay.scale;
        let z_new = self.z_new();
        let mut placed: Vec<(i32, &book::SheetImage, Place)> = Vec::new();
        for (k, im) in grid.images.iter().chain(grid.images_new.iter()).enumerate() {
            // Its file could not be read: the place stays, nothing is drawn
            // (or it stands on the screen alone)
            if im.data.is_empty() || im.look.no_print {
                continue;
            }
            let z = if k < grid.images.len() { 1 + im.z as i32 } else { z_new };
            let places = self.places(im.at, im.dx_px + im.width_px, im.dy_px + im.height_px);
            placed.extend(places.into_iter().map(|p| (z, im, p)));
        }
        placed.sort_by_key(|(_, _, p)| p.page);
        for (z, im, Place { page, x, y_top, clip }) in placed {
            let Some(leaf) = board.leaves.get_mut(page) else { continue };
            let shown = (im.dx_px * MM_PX * scale, im.dy_px * MM_PX * scale, im.width_px * MM_PX * scale, im.height_px * MM_PX * scale);
            // The whole picture, and the outline of the part that is shown
            let (dx, dy, w, h) = im.look.whole_box(shown);
            let within = (im.look.crop != [0.0; 4]).then(|| {
                let (l, r) = (x + shown.0, x + shown.0 + shown.2);
                let (t, b) = (y_top - shown.1, y_top - shown.1 - shown.3);
                pdfw::Within {
                    outline: vec![pdfw::PathStep::MoveTo(l, b), pdfw::PathStep::LineTo(r, b), pdfw::PathStep::LineTo(r, t), pdfw::PathStep::LineTo(l, t), pdfw::PathStep::Close],
                    centre: ((l + r) / 2.0, (t + b) / 2.0),
                }
            });
            leaf.images.push(pdfw::Image {
                within,
                x_mm: x + dx,
                y_mm: y_top - dy - h,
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
                turn: typeset::Turn { deg: im.look.rot, flip_h: im.look.flip_h, flip_v: im.look.flip_v },
            });
        }
    }
}

impl Band {
    /// The left edge of a column of the band
    fn x_of(&self, c: u32) -> f32 {
        let i = self.cols.iter().position(|x| *x == c).expect("in the band");
        self.ml + self.col_x[i]
    }
}

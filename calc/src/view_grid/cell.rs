//! One cell of the grid. The look of a form is decided here: background, letters, lines, marks and
//! text, in the order in which they lie over each other.
use super::spaced_text;
use crate::view::*;
use crate::*;
use typeset::look::CondResolved;
use ui::theme::Chrome;

type CellBox = gpui::Stateful<gpui::Div>;

/// What the cells of one frame share
pub(super) struct Cells<'a> {
    pub(super) calc: &'a Calc,
    pub(super) chrome: &'a Chrome,
    pub(super) us: f32,
    pub(super) dark: bool,
    pub(super) columns: Vec<u32>,
    pub(super) rows: Vec<u32>,
    /// The cells the open search panel found: they are filled yellow, as in Euro-Office
    pub(super) found: std::collections::HashSet<(u32, u32)>,
    /// The conditional formats with what they need to know of their ranges (duplicates, the top
    /// values, the average), so that no cell walks through a range
    pub(super) cond: Vec<(book::CondRule, book::CondAux)>,
    pub(super) sparklines: Vec<book::sparkline::Sparkline>,
    /// The cells whose text runs over their neighbours: it is drawn over the grid, not here
    pub(super) spilling: std::collections::HashSet<Pos>,
    pub(super) selection: (Pos, Pos),
    /// A shape, picture or chart is selected: the cells show no selection (Euro-Office)
    pub(super) object_selected: bool,
}

struct Cell<'a> {
    all: &'a Cells<'a>,
    p: Pos,
    w: f32,
    h: f32,
    /// A cell that a merged area covers is drawn empty: the value is that of the top left one
    value: Value,
    /// The number format of a conditional format, or that of the cell
    code: Option<String>,
    cond: CondResolved,
    f: CellFormat,
    /// The size of the letters the cell itself names
    own_size: Option<u32>,
    merge: Option<(Pos, Pos)>,
    /// The grid lines at the right and at the bottom. In a merged area only its outer edge has one
    right_line: bool,
    lower_line: bool,
    /// The borders and the fill of the cells at the right and below, when they are in view: for the
    /// line between the two cells
    right: (book::Borders, Option<String>),
    lower: (book::Borders, Option<String>),
    /// The cell with the cursor
    current: bool,
    in_range: bool,
    /// The cell whose text is being typed. The cursor alone does not change how a cell looks
    /// (partial formats and `###` stay, as in Excel and Euro-Office)
    typing: bool,
}

impl Cells<'_> {
    pub(super) fn cell(&self, p: Pos, h: f32, window: &mut Window, cx: &mut Context<Calc>) -> CellBox {
        let calc = self.calc;
        let held = calc.shown_cell(p);
        let cell = held.as_deref();
        let covered = calc.sheet().covered_by_merge(p);
        let value = cell.filter(|_| !covered).map_or(Value::Empty, |c| c.value.clone());
        let cond = typeset::look::resolve_cond(&self.cond, p, &value);
        let mut f = cell.map(|c| c.fmt.clone()).unwrap_or_default();
        let code = cond.number_format.clone().or_else(|| f.number_format.clone());
        let own_size = f.size_c;
        // A table's built-in style lies under the cell's own format, as on paper
        // (`book::table_style`)
        book::table_style::dress(calc.sheet(), &calc.book.theme, &|n| calc.book.cell_style(n), p, &mut f);
        cond.dress(&mut f);
        cond.dress_shared(&self.cond, p, |q| calc.shown_value(q), &mut f.borders);
        let holds = |(a, b): (Pos, Pos)| (a.row..=b.row).contains(&p.row) && (a.col..=b.col).contains(&p.col);
        let merge = calc.sheet().merges.iter().copied().find(|m| holds(*m));
        let current = p == calc.cursor && !self.object_selected;
        let right_line = merge.is_none_or(|(_, b)| p.col == b.col);
        let lower_line = merge.is_none_or(|(_, b)| p.row == b.row);
        let neighbour = |shown: bool, at: Pos| if shown { calc.edge_look(at, &self.cond) } else { Default::default() };
        Cell {
            all: self,
            p,
            w: calc.col_px(p.col),
            h,
            value,
            code,
            cond,
            f,
            own_size,
            merge,
            right_line,
            lower_line,
            right: neighbour(right_line && self.columns.contains(&(p.col + 1)), Pos::new(p.row, p.col + 1)),
            lower: neighbour(lower_line && self.rows.contains(&(p.row + 1)), Pos::new(p.row + 1, p.col)),
            current,
            in_range: calc.anchor.is_some() && !self.object_selected && holds(self.selection),
            typing: current && (calc.editing() || calc.edit_armed),
        }
        .draw(cell.and_then(|c| c.formula.as_deref()), window, cx)
    }
}

impl Cell<'_> {
    fn draw(&self, formula: Option<&str>, window: &mut Window, cx: &mut Context<Calc>) -> CellBox {
        let shown = self.value_text(formula);
        let d = self.empty();
        let d = self.background(d);
        let d = self.selection_tint(d);
        let d = self.letters(d);
        let d = self.borders(d);
        let d = self.selection_frame(d);
        let (d, indent) = self.placed(d, &shown, window);
        let d = self.text_colour(d);
        let d = self.marks(d, cx);
        let shown = self.text_to_draw(shown, window);
        self.with_text(d, shown, indent, window)
    }

    fn zoom(&self) -> f32 {
        self.all.calc.zoom
    }

    fn font_px(&self) -> f32 {
        cell_font_px(self.f.size_c, self.zoom())
    }

    /// A moment with a zone is a date and time: right-aligned like a number, and never read as
    /// Markdown (Los_Angeles has a `_`)
    fn is_number(&self) -> bool {
        matches!(self.value, Value::Number(_) | Value::Zoned { .. })
    }

    fn italic(&self) -> bool {
        self.cond.italic.unwrap_or(self.f.italic)
    }

    fn font(&self) -> Option<String> {
        self.all.calc.eff_font(&self.f)
    }

    fn shows_row(&self, r: u32) -> bool {
        self.all.rows.contains(&r)
    }

    fn shows_column(&self, c: u32) -> bool {
        self.all.columns.contains(&c)
    }

    /// The value in its number format, or the formula when formulas are shown
    fn value_text(&self, formula: Option<&str>) -> String {
        let calc = self.all.calc;
        if !calc.show_zeros && matches!(self.value, Value::Number(0.0)) {
            return String::new();
        }
        match (formula, &self.value) {
            (Some(f), _) if calc.show_formulas && calc.book.r1c1 => format!("={}", book::formula_to_r1c1(f, self.p)),
            (Some(f), _) if calc.show_formulas => format!("={f}"),
            // A logical value is a check box (the space key switches it)
            (_, Value::Bool(on)) if !calc.show_formulas => if *on { "☑" } else { "☐" }.to_string(),
            _ => book::format_value(&self.value, self.code.as_deref(), calc.book.date1904),
        }
    }

    /// The mouse is taken by `InputSink` for the whole window: the id only tells the cells apart
    /// while they are drawn
    fn empty(&self) -> CellBox {
        let calc = self.all.calc;
        div()
            .id(SharedString::from(self.p.a1()))
            .flex_none()
            .w(px(self.w))
            .h(px(self.h))
            .when(self.right_line, |d| d.border_r_1())
            .when(self.lower_line, |d| d.border_b_1())
            // The grid lines are drawn as children below, not as the border colour: GPUI clips the
            // children of an element to its padding box when the border has a colour, and the cell
            // borders must reach the grid line
            .border_color(gpui::transparent_black())
            .bg(rgb(0xFFFFFF))
            .flex()
            .items_center()
            // 2 px each side as on paper (paper::grid::CELL_PAD_MM) and in Excel
            .px(px(2.0 * calc.zoom))
            .text_size(px(cell_font_px(self.own_size, calc.zoom)))
            .font_family(calc.font_name.clone())
            .overflow_hidden()
            .whitespace_nowrap()
            // The cross of Excel: a hand would look like something to press
            .cursor(gpui::CursorStyle::Crosshair)
    }

    /// The fill of the cell before a pattern or a gradient
    fn base(&self) -> gpui::Rgba {
        if self.all.found.contains(&(self.p.row, self.p.col)) {
            return rgb(0xFFEE80);
        }
        self.f.fill.as_deref().map_or(rgb(0xFFFFFF), hex)
    }

    /// Everything under the text: fill, grid lines, gradient, pattern, data bar, sparkline
    fn background(&self, d: CellBox) -> CellBox {
        let calc = self.all.calc;
        let (fill, pattern) = cell_background(&self.f, self.base());
        let mut d = d.bg(fill);
        // A filled cell covers the grid line itself: its fill shows in the border area
        if calc.gridlines && self.f.fill.is_none() {
            d = d.relative().children(self.grid_lines());
        }
        // A gradient that follows the cell is a picture under the text: the linear background
        // above stands for it where the picture cannot be made
        if let Some(g) = self.f.fill_grad.as_ref().filter(|g| g.path.is_some() && g.stops.len() >= 2) {
            d = d.relative().child(self.gradient(g));
        }
        if let Some(p) = pattern {
            d = d.relative().child(div().absolute().inset_0().bg(p));
        }
        if let Some((share, colour)) = &self.cond.bar {
            d = d.relative().child(self.data_bar(*share, hex(colour)));
        }
        // The sparkline of an Excel file. In a merged area it is drawn with the area
        // (`view_merge_overlays`)
        if let Some(s) = self.all.sparklines.iter().find(|s| s.at == self.p) {
            if !calc.sheet().merges.iter().any(|(a, _)| *a == self.p) {
                d = d.relative().child(calc.sparkline(s, self.w, self.h));
            }
        }
        d
    }

    /// The grid lines at the right and bottom edge. A filled neighbour hides the line (Excel): it
    /// takes the neighbour's fill
    fn grid_lines(&self) -> Vec<gpui::Div> {
        let line = |fill: &Option<String>| {
            let colour = fill.as_deref().map_or_else(|| rgb(sheet_gridline(self.all.dark)), hex);
            div().absolute().bg(colour).bottom(px(-1.0)).right(px(-1.0))
        };
        let right = self.right_line.then(|| line(&self.right.1).top(px(0.0)).w(px(1.0)));
        let lower = self.lower_line.then(|| line(&self.lower.1).left(px(0.0)).h(px(1.0)));
        right.into_iter().chain(lower).collect()
    }

    fn gradient(&self, g: &book::Gradient) -> gpui::Img {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        format!("{g:?}").hash(&mut h);
        (self.w.round() as i32, self.h.round() as i32).hash(&mut h);
        let mut cache = self.all.calc.img_cache.borrow_mut();
        let src = cache.entry(h.finish() as usize).or_insert_with(|| {
            let png = cell_gradient_png(self.w, self.h, g).unwrap_or_default();
            std::sync::Arc::new(gpui::Image::from_bytes(gpui::ImageFormat::Png, png))
        });
        gpui::img(src.clone()).absolute().left(px(0.0)).top(px(0.0)).w(px(self.w)).h(px(self.h))
    }

    /// A data bar is drawn as on paper: in from the cell's left edge, top and bottom by
    /// `typeset::look::BAR_INSET_PT`, and from its colour on the left to white on the right
    fn data_bar(&self, share: f64, colour: gpui::Rgba) -> gpui::Div {
        let inset = typeset::look::BAR_INSET_PT as f32 * 96.0 / 72.0 * self.zoom();
        let share = typeset::look::bar_share_in(share as f32 as f64, self.cond.bar_lens) as f32;
        let end = if self.cond.bar_solid { colour } else { rgb(0xFFFFFF) };
        // GPUI's 90 degrees runs from left to right
        let fill =
            gpui::linear_gradient(90.0, gpui::linear_color_stop(colour, 0.0), gpui::linear_color_stop(end, 1.0));
        let at = div().absolute().left(px(inset)).top(px(inset)).bottom(px(inset));
        at.w(px((self.w * share - inset).max(0.0))).bg(fill)
    }

    /// A selected range is mixed with green, the fill shows through. The cell the selection began
    /// at stays clear: dragging moves the other corner (Excel). The cells of a trace are tinted
    /// blue-green (precedents) or orange (dependents)
    fn selection_tint(&self, mut d: CellBox) -> CellBox {
        let calc = self.all.calc;
        let base = self.base();
        if self.in_range && self.p != calc.active_cell() {
            d = d.bg(tint(base, 0.20));
        }
        if let Some((_, precedent)) = calc.trace.iter().find(|(p, _)| *p == self.p) {
            let (r, g, b) = if *precedent { (0.10, 0.38, 0.38) } else { (0.43, 0.30, 0.08) };
            d = d.bg(gpui::Rgba { r: base.r * 0.55 + r, g: base.g * 0.55 + g, b: base.b * 0.55 + b, a: 1.0 });
        }
        d
    }

    /// The look of the letters. What a conditional format leaves open (`None`) stays as the cell
    /// has it
    fn letters(&self, mut d: CellBox) -> CellBox {
        let (f, ck) = (&self.f, &self.cond);
        if ck.bold.unwrap_or(f.bold) {
            d = d.font_weight(gpui::FontWeight::BOLD);
        }
        if self.italic() {
            d = d.italic();
        }
        if ck.underline.unwrap_or(f.underline) {
            d = d.underline();
        }
        if ck.strike.unwrap_or(f.strike) {
            d = d.line_through();
        }
        // The size and the rise are those of the selected letters while editing
        // (`RunPosition::size_and_rise`), also in print and in PDF
        if f.subscript || f.superscript {
            let pos = if f.superscript { book::RunPosition::Superscript } else { book::RunPosition::Subscript };
            let (k, rise) = pos.size_and_rise();
            let full = self.font_px();
            d = d.text_size(px(full * k));
            d = if rise > 0.0 { d.pb(px(rise * full)) } else { d.pt(px(-rise * full)) };
        }
        if f.rotation.is_some_and(|r| r != 0 && r != 255) {
            d = d.flex().flex_col().items_center();
        }
        if let Some(c) = &f.color {
            d = d.text_color(hex(c));
        }
        // A font that is not installed is replaced by one of its kind (Mincho by Mincho)
        if let Some(name) = self.font() {
            d = self.all.calc.in_face(d, &name);
        }
        d
    }

    /// The borders of the cell, each a line of its own over the cell: `border_color` colours every
    /// edge of an element, and the grey grid lines would turn black with it.
    ///
    /// A border shared by two cells is one line on the cell edge, the pixel of the grid line: each
    /// cell draws its bottom and right edges there, taking the heavier of its own edge and the
    /// neighbour's facing edge, and draws its top and left edges only where no cell lies above or
    /// to the left
    fn borders(&self, mut d: CellBox) -> CellBox {
        let (Pos { row: r, col: c, .. }, mut b) = (self.p, self.f.borders);
        let (right, lower) = (self.right.0, self.lower.0);
        if self.merge.is_none() {
            b.bottom = heavier_edge(b.bottom, lower.top);
            b.right = heavier_edge(b.right, right.left);
            if r > 0 && self.shows_row(r - 1) {
                b.top = book::Edge::OFF;
            }
            if c > 0 && self.shows_column(c - 1) {
                b.left = book::Edge::OFF;
            }
        }
        // The top left corner of a box that begins at the cell below and to the right lies on the
        // grid lines of this cell
        let both_lines = self.right_line && self.lower_line && !b.right.on && !b.bottom.on;
        if both_lines && self.shows_column(c + 1) && self.shows_row(r + 1) {
            let (beyond, _) = self.all.calc.edge_look(Pos::new(r + 1, c + 1), &self.all.cond);
            let (across, down) = (heavier_edge(right.bottom, beyond.top), heavier_edge(lower.right, beyond.left));
            if across.on && down.on {
                let colour = across.color.map_or(rgb(0x1B1B1B), rgb);
                let dot = div().absolute().right(px(-1.0)).bottom(px(-1.0)).w(px(1.0)).h(px(1.0)).bg(colour);
                d = d.relative().child(dot);
            }
        }
        if !b.any() || self.merge.is_some() {
            return d;
        }
        // The bottom and right lines move out to cover the grid line. A line runs over the grid
        // line at its end, so that the lines of neighbours touch
        let (out_right, out_down) = self.over_grid_line();
        let across = |e: book::Edge| edge_line(e, true).w_auto().left(px(0.0)).right(px(out_right));
        let down = |e: book::Edge| edge_line(e, false).h_auto().top(px(0.0)).bottom(px(out_down));
        d.relative()
            .children(b.top.on.then(|| across(b.top).top(px(0.0))))
            .children(b.bottom.on.then(|| across(b.bottom).bottom(px(out_down))))
            .children(b.left.on.then(|| down(b.left).left(px(0.0))))
            .children(b.right.on.then(|| down(b.right).right(px(out_right))))
    }

    /// How far a line at the right and at the bottom is moved to lie on the grid line
    fn over_grid_line(&self) -> (f32, f32) {
        (if self.right_line { -1.0 } else { 0.0 }, if self.lower_line { -1.0 } else { 0.0 })
    }

    /// The thick frame goes around the selected range, as in Excel, or around the cell with the
    /// cursor. It lies over the cell: a real border would move the text about 3 px up, away from
    /// the baseline of the neighbours, and its colour would reach the grid lines
    fn selection_frame(&self, d: CellBox) -> CellBox {
        let accent = self.all.chrome.accent;
        if self.all.calc.anchor.is_none() {
            if !self.current {
                return d;
            }
            let (right, down) = self.over_grid_line();
            let frame = div().absolute().left(px(0.0)).top(px(0.0)).right(px(right)).bottom(px(down));
            return d.relative().child(frame.border_2().border_color(accent));
        }
        let ((a, b), p) = (self.all.selection, self.p);
        if !self.in_range || !(p.row == a.row || p.row == b.row || p.col == a.col || p.col == b.col) {
            return d;
        }
        let across = || div().absolute().bg(accent).left(px(0.0)).w_full().h(px(2.0));
        let down = || div().absolute().bg(accent).top(px(0.0)).h_full().w(px(2.0));
        d.relative()
            .children((p.row == a.row).then(|| across().top(px(0.0))))
            .children((p.row == b.row).then(|| across().bottom(px(0.0))))
            .children((p.col == a.col).then(|| down().left(px(0.0))))
            .children((p.col == b.col).then(|| down().right(px(0.0))))
    }

    /// Where the text stands in the cell, and the width of the indentation
    fn placed(&self, d: CellBox, shown: &str, window: &Window) -> (CellBox, f32) {
        let (calc, f, zoom) = (self.all.calc, &self.f, self.zoom());
        // A line of the cell is as high as on paper. With the taller line of the window the text
        // stood 3 to 4 px too high in a low row, and Japanese touched the upper edge
        let d = d.line_height(px(calc.row_line_px(f, self.h)));
        let mut d = match f.valign {
            book::VAlign::Top | book::VAlign::Distribute => d.items_start(),
            book::VAlign::Middle => d.items_center(),
            // (superscript keeps its rise)
            book::VAlign::Bottom if f.superscript => d.items_end(),
            book::VAlign::Bottom => d.items_end().pb(px(zoom)),
        };
        if f.wrap {
            d = d.whitespace_normal().overflow_hidden();
        }
        // Shrink to fit (not together with wrapping): smaller letters until the text fits
        if f.shrink && !f.wrap {
            let need = calc.text_width(window, f, shown) + 14.0;
            if need > self.w && !shown.is_empty() {
                d = d.text_size(px((self.font_px() * self.w / need).max(6.0)));
            }
        }
        // Numbers stand at the right and text at the left when the cell names no alignment
        let right_number = self.is_number() && f.align == HAlign::General;
        d = match f.align {
            HAlign::Left => d.justify_start(),
            // (centre across a selection: the width it goes over is not counted, so the text
            // stands in the middle of its own cell)
            HAlign::Center | HAlign::CenterContinuous => d.justify_center(),
            HAlign::Right => d.justify_end(),
            HAlign::Justify | HAlign::Distribute => d.justify_between(),
            HAlign::General if right_number => d.justify_end(),
            HAlign::General => d,
        };
        if f.indent == 0 || right_number {
            return (d, 0.0);
        }
        // The indentation, as on paper: at the right of right-aligned text, on both sides of
        // distributed text (Euro-Office's `_getCellTextMetrics` too). It never takes more than the
        // column has: a padding wider than the box widens the box
        let step = f32::from(calc.indent_px(f)).min((self.w - 1.0 - 4.0 * zoom).max(0.0));
        let d = match f.align {
            HAlign::Right => d.pr(px(step)),
            HAlign::Distribute => d.px(px(step)),
            HAlign::Left | HAlign::General => d.pl(px(step)),
            _ => d,
        };
        (d, step)
    }

    /// The order of the text colour: error, number format, condition, the colour of the cell, the
    /// default. A cell with a hyperlink keeps the font the file gives it, as in Euro-Office
    fn text_colour(&self, d: CellBox) -> CellBox {
        let of_number = book::format_color(&self.value, self.f.number_format.as_deref());
        if matches!(self.value, Value::Error(_)) {
            d.text_color(rgb(0xB3261E))
        } else if let Some(c) = of_number.or(self.cond.color.as_deref()) {
            d.text_color(hex(c))
        } else if self.f.color.is_none() {
            d.text_color(AUTO_CELL_TEXT)
        } else {
            d
        }
    }

    /// The signs in the corners and around the cell
    fn marks(&self, mut d: CellBox, cx: &mut Context<Calc>) -> CellBox {
        let calc = self.all.calc;
        // A cell with a comment has a triangle in its top right corner: orange, grey when the
        // comment is solved (CCellCommentator.drawCommentCells); not shown when the comments are
        // hidden
        if let Some(comment) = calc.sheet().comments.get(&self.p).filter(|_| calc.show_comments) {
            let at = div().absolute().top(px(1.0)).right(px(1.0)).w(px(6.0)).h(px(6.0));
            d = d.relative().child(at.child(comment_mark(comment.done)));
        }
        // A red frame around the cells that break their validation rule, while they are marked
        if calc.dv_marks.iter().any(|(s, q)| *s == calc.active && *q == self.p) {
            let frame = div().absolute().inset_0().border_2().border_color(rgb(0xC7433F)).rounded_sm();
            d = d.relative().child(frame);
        }
        // The selected cell of a list has an arrow, which opens the list
        let has_list = |v: &book::Validation| !v.hide_arrow && v.kind == "list";
        if self.current && calc.sheet().validation_at(self.p).is_some_and(has_list) {
            let press = cx.listener(|this: &mut Calc, _: &gpui::MouseDownEvent, _, cx| {
                cx.stop_propagation();
                this.open_pick_list();
                cx.notify();
            });
            let arrow = div().id("dv-arrow").absolute().bottom(px(-1.0)).right(px(1.0));
            let arrow = arrow.text_size(px(self.all.us * 8.5)).text_color(self.all.chrome.accent).cursor_pointer();
            d = d.relative().child(arrow.child("▾").on_mouse_down(gpui::MouseButton::Left, press));
        }
        d
    }

    fn text_to_draw(&self, shown: String, window: &Window) -> String {
        let (calc, f) = (self.all.calc, &self.f);
        let spills = self.all.spilling.contains(&self.p);
        // A number that does not fit its column is shown as `#`, as in Excel and in print
        // (`paper::grid`); it never runs out of the cell, where the box would cut off its left end
        // (the `¥` of `¥640,200`)
        let shown = match self.value {
            Value::Number(n)
                if !(self.typing || calc.show_formulas || f.shrink || spills || shown.is_empty())
                    && !(f.wrap && shown.contains('\n'))
                    && f.rotation.is_none_or(|r| r == 0) =>
            {
                calc.fit_number(window, f, n, shown, self.w)
            }
            _ => shown,
        };
        // While the cell is edited it shows what is typed; otherwise the formatted value stays (the
        // formula bar shows the raw input, as in Euro-Office)
        let shown = cell_text_for_selected(self.typing, calc.input.text(), shown);
        // A bar or an icon set can hide the value; the cell being edited shows its text
        if spills || (self.cond.hide_value && !self.typing) {
            return String::new();
        }
        // Without wrapping a line break is a blank
        if f.wrap { shown } else { shown.replace('\n', " ") }
    }

    fn with_text(&self, d: CellBox, shown: String, indent: f32, window: &mut Window) -> CellBox {
        let (calc, f, zoom) = (self.all.calc, &self.f, self.zoom());
        let (italic, is_num) = (self.italic(), self.is_number());
        let right_number = is_num && f.align == HAlign::General;
        let inner = self.w - 4.0 * zoom;
        if f.rotation == Some(255) {
            return d.relative().children(calc.vertical_block(f, &shown, inner, self.h));
        }
        if let Some(deg) = book::turned::angle(f.rotation) {
            let picture = (!shown.is_empty()).then(|| calc.rot_image(window, f, &shown, self.w, self.h, deg, right_number));
            let kids = match picture.flatten() {
                Some(img) => vec![img],
                None => calc.rot_block(window, f, &shown, self.h, deg),
            };
            return d.relative().children(kids);
        }
        if f.rtl_text {
            // Japanese written from right to left, as on old signs: one sign after the other from
            // the right
            return d.justify_end().child(SharedString::from(shown.chars().rev().collect::<String>()));
        }
        if let Some((glyph, colour)) = &self.cond.icon {
            // The icon stands at the left edge of the cell, as on paper (`paper::grid`); left and
            // centred text keeps clear of it
            let size = self.font_px() * 0.95;
            let room = (self.w - size - zoom * 4.0).max(0.0);
            let left = zoom * 2.0 + room * typeset::look::icon_place(&self.cond, f.align);
            let icon = cond_icon_element(glyph, hex(colour), size).absolute().left(px(left)).top(px((self.h - size) / 2.0));
            let clear = !(f.align == HAlign::Right || right_number || f.align == HAlign::Center);
            let d = d.relative().child(icon).when(clear, |d| d.pl(px(size + 6.0 + 2.0)));
            return d.child(crate::slant::text(shown, italic, calc.draw_face(self.font().as_deref()).as_deref()));
        }
        if matches!(f.align, HAlign::Distribute | HAlign::Justify) && !shown.is_empty() {
            // Each line is spread over the cell's width
            return d.justify_start().child(calc.spread_block(window, f, italic, &shown, inner, self.h));
        }
        // The width a wrapped text has
        let wrap_w = inner - if f.align == HAlign::Center { 0.0 } else { indent };
        // Rich text: each run in its own look on top of the cell's
        let plain = self.typing || is_num || matches!(self.value, Value::Error(_));
        let same = |rs: &&Vec<book::RichRun>| rs.iter().map(|r| r.text.as_str()).collect::<String>() == shown;
        let runs = calc.sheet().rich_runs.get(&self.p).filter(|_| !plain && (f.wrap || !shown.contains('\n'))).filter(same);
        if f.wrap && (runs.is_some() || !shown.is_empty()) {
            // Wrapped text: broken and stepped as on paper
            let runs = runs.map_or(&[][..], |rs| rs);
            return d.justify_start().child(calc.wrap_block(window, f, italic, &shown, runs, wrap_w, is_num));
        }
        if let Some(rs) = runs {
            return d.child(calc.rich_body(rs, italic, self.font().as_deref()));
        }
        let spaced = book::format_spaced(&self.value, self.code.as_deref(), calc.book.date1904);
        match spaced.filter(|s| !calc.show_formulas && s.joined() == shown) {
            Some(s) => d.child(spaced_text(&s, italic, calc.draw_face(self.font().as_deref()).as_deref())),
            None => d.child(crate::slant::text(shown, italic, calc.draw_face(self.font().as_deref()).as_deref())),
        }
    }
}

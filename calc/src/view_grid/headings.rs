//! The column letters above the grid, the row numbers at its left, and the box where they meet.
use crate::*;
use ui::theme::Chrome;

/// What the headings of one frame share
pub(super) struct Headings<'a> {
    calc: &'a Calc,
    chrome: &'a Chrome,
    us: f32,
    dark: bool,
    /// The headings that light up: the selection, grown to take in the merged cells it touches (a
    /// merged A1:D1 lights A to D, as in Euro-Office)
    lit: (Pos, Pos),
    /// The whole sheet is selected
    all_selected: bool,
    /// The outline (grouping) of the rows, when the sheet has one
    row_groups: Option<Vec<Vec<(u32, u32)>>>,
}

/// Euro-Office's 2 px green line on the side of a lit heading that faces the grid
fn lit_line() -> gpui::Div {
    div().absolute().bg(rgb(0x48795C))
}

/// The narrow strip at the edge of a heading that changes the size of the column or row. It gives
/// the pointer its shape only: the press is found by `size_grip_at`
fn grip() -> Option<gpui::Div> {
    std::env::var_os("JO_NO_STRIPS").is_none().then(|| div().absolute())
}

impl<'a> Headings<'a> {
    pub(super) fn new(calc: &'a Calc, chrome: &'a Chrome, us: f32, dark: bool) -> Headings<'a> {
        let (sel_a, sel_b) = calc.sel_rect();
        let (mut a, mut b) = (sel_a, sel_b);
        for (ma, mb) in calc.sheet().merges.iter().copied() {
            if ma.row <= sel_b.row && mb.row >= sel_a.row && ma.col <= sel_b.col && mb.col >= sel_a.col {
                a = Pos::new(a.row.min(ma.row), a.col.min(ma.col));
                b = Pos::new(b.row.max(mb.row), b.col.max(mb.col));
            }
        }
        // With a shape, picture or chart selected the cells show no selection (Euro-Office)
        let selecting = calc.anchor.is_some() && !calc.object_selected();
        let last = Pos::new(crate::util::LAST_ROW, crate::util::LAST_COL);
        Headings {
            calc,
            chrome,
            us,
            dark,
            lit: (a, b),
            all_selected: selecting && (sel_a, sel_b) == (Pos::new(0, 0), last),
            row_groups: (calc.og_w() > 0.0).then(|| calc.row_groups()),
        }
    }

    fn outline_line(&self) -> gpui::Rgba {
        rgb(if self.dark { 0xFFFFFF } else { 0x000000 })
    }

    fn background(&self, lit: bool) -> gpui::Rgba {
        match (lit, self.dark) {
            (false, _) => self.chrome.cell_title_bg,
            (true, true) => rgb(0x585858),
            (true, false) => rgb(0xCFCFCF),
        }
    }

    /// A heading without its text
    fn heading(&self, lit: bool, w: f32, h: f32) -> gpui::Div {
        div()
            .flex_none()
            .w(px(w))
            .h(px(h))
            .bg(self.background(lit))
            .border_r_1()
            .border_b_1()
            .border_color(self.chrome.cell_title_border)
            .flex()
    }

    fn text(&self, d: gpui::Div, text: String, colour: gpui::Rgba) -> gpui::Div {
        let size = self.us * 11.5 * self.calc.zoom;
        d.items_center().justify_center().text_size(px(size)).text_color(colour).child(SharedString::from(text)).relative()
    }

    /// The box at the top left, which selects every cell (the press is found by `mouse_down_at`).
    /// The small triangle shows that it can be pressed
    fn corner(&self) -> gpui::Div {
        let calc = self.calc;
        self.heading(self.all_selected, calc.head_w_full(), calc.head_row_h())
            .cursor_pointer()
            .items_end()
            .justify_end()
            .pb_0p5()
            .pr_0p5()
            .text_size(px(self.us * 10.0 * calc.zoom))
            .text_color(if self.dark { self.chrome.cell_title_fg } else { rgb(0x999999) })
            .child("◢")
    }

    fn column(&self, c: u32) -> gpui::Div {
        let calc = self.calc;
        let lit = (self.lit.0.col..=self.lit.1.col).contains(&c) || c == calc.cursor.col;
        let name = if calc.book.r1c1 { (c + 1).to_string() } else { col_name(c) };
        let colour = if lit && !self.dark { self.chrome.text } else { self.chrome.cell_title_fg };
        self.text(self.heading(lit, calc.col_px(c), calc.head_row_h()), name, colour)
            .children(grip().map(|d| d.top(px(0.0)).right(px(-GRIP)).w(px(GRIP * 2.0)).h_full().cursor_col_resize()))
            .children(lit.then(|| lit_line().left(px(0.0)).bottom(px(0.0)).w_full().h(px(2.0))))
    }

    /// The rows above the grid: the outline of the columns, when there is one, and the letters.
    /// With the headings hidden (View > Headings, or the Flet control's `show_headers=False`)
    /// nothing is drawn, and the grid starts at the top left of its pane
    pub(super) fn above(&self, columns: &[u32], cx: &mut Context<Calc>) -> Vec<gpui::AnyElement> {
        let (calc, chrome, line) = (self.calc, self.chrome, self.outline_line());
        if !calc.show_headers {
            return Vec::new();
        }
        let (bg, border) = (chrome.cell_title_bg, chrome.cell_title_border);
        let menu = self.row_groups.is_some().then(|| calc.outline_row_menu(bg, border, line, self.us, cx));
        let outline = (calc.og_h() > 0.0).then(|| calc.outline_top(columns, bg, border, line, line, self.us, cx));
        let letters = div().flex().flex_row().flex_none().children(menu).child(self.corner());
        let letters = letters.children(columns.iter().map(|c| self.column(*c))).into_any_element();
        outline.into_iter().chain([letters]).collect()
    }

    /// What stands at the left of the cells of a row: the outline and the number
    pub(super) fn before(&self, r: u32, h: f32, cx: &mut Context<Calc>) -> Vec<gpui::AnyElement> {
        let (calc, chrome) = (self.calc, self.chrome);
        let (bg, border) = (chrome.cell_title_bg, chrome.cell_title_border);
        let groups = self.row_groups.as_ref();
        let outline = groups.map(|g| calc.outline_row_cell(r, h, g, bg, border, self.outline_line(), cx));
        let number = calc.show_headers.then(|| self.row_number(r, h).into_any_element());
        outline.into_iter().chain(number).collect()
    }

    fn row_number(&self, r: u32, h: f32) -> gpui::Div {
        let (calc, chrome) = (self.calc, self.chrome);
        let lit = (self.lit.0.row..=self.lit.1.row).contains(&r) || r == calc.cursor.row;
        // The numbers of the rows a filter left are blue, as in Excel
        let filtered = calc
            .filters()
            .any(|f| (!f.hide.is_empty() || !f.conds.is_empty()) && r > f.range.0.row && r <= f.range.1.row);
        let colour = if lit && !self.dark {
            chrome.text
        } else if filtered {
            chrome.primary
        } else {
            chrome.cell_title_fg
        };
        self.text(self.heading(lit, calc.head_w_full(), h), (r + 1).to_string(), colour)
            .children(lit.then(|| lit_line().right(px(0.0)).top(px(0.0)).h_full().w(px(2.0))))
            .children(grip().map(|d| d.left(px(0.0)).bottom(px(-GRIP)).w_full().h(px(GRIP * 2.0)).cursor_row_resize()))
    }
}

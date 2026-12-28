//! **The look a built-in table style gives a cell** (fill, font colour, bold
//! and the four edges).
//!
//! The styles are ECMA-376's presetTableStyles.xml, written by
//! `tools/gen_table_styles.py` as `table_styles.txt`. A table read from an
//! xlsx names its style (`<tableStyleInfo name="TableStyleMedium9"/>`) and
//! keeps no colours of its own, so without this the paper and the screen drew
//! the table plain while Excel drew its header and stripes (2026-10-13).
//!
//! The elements are laid on in the order of ECMA-376 Part 1, 18.8.40
//! (tableStyleElement): whole table, column stripes, row stripes, last
//! column, first column, header row, total row, then the corner cells; a
//! later one wins. A side of an element's border applies to the outer edge
//! of the element's area, `vertical` and `horizontal` to the lines inside it.

use std::collections::HashMap;
use std::sync::OnceLock;

use crate::{BStyle, CellFormat, Edge, Pos, TableDef};

const DATA: &str = include_str!("table_styles.txt");

/// A colour of a style
#[derive(Debug, Clone, PartialEq)]
pub enum Colour {
    /// The number of the theme colour, and the tint
    Theme(u8, f32),
    /// RRGGBB
    Rgb(String),
}

impl Colour {
    fn on(&self, theme: &[String]) -> String {
        match self {
            Colour::Theme(i, tint) => crate::theme::resolve(theme, *i, *tint),
            Colour::Rgb(c) => c.clone(),
        }
    }
}

/// A line of a border; without a colour it is drawn in the automatic one
pub type Side = (BStyle, Option<Colour>);

/// A gradient fill: the angle (degrees × 100), the kind when it is not linear, and the colours with
/// their places in thousandths
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Shade {
    pub degree_c: i32,
    pub path: Option<String>,
    pub center: Option<(u32, u32)>,
    pub stops: Vec<(u32, Colour)>,
}

/// What a style says of one part of a table (`tableStyleElement`)
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Element {
    /// The rows or columns of a stripe
    pub size: u32,
    pub fill: Option<Colour>,
    pub shade: Option<Shade>,
    pub font: Option<Colour>,
    pub bold: Option<bool>,
    /// top, bottom, left, right, vertical, horizontal
    pub sides: [Option<Side>; 6],
}

/// A style that the workbook defines itself: the parts of a table by their name in the file
/// (`headerRow`, …)
#[derive(Debug, Clone, PartialEq)]
pub struct OwnStyle {
    pub name: String,
    pub elements: Vec<(String, Element)>,
}

/// The lines of one table, over those of its style (`tableBorderDxfId`, `headerRowBorderDxfId` and
/// `totalsRowBorderDxfId`, ECMA-376 18.5.1.2). In the order of [`Element::sides`]
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Frame {
    pub table: [Option<Side>; 6],
    pub header: [Option<Side>; 6],
    pub total: [Option<Side>; 6],
}

fn tc(s: &str) -> Option<Colour> {
    if s == "-" {
        return None;
    }
    let mut it = s.split(':');
    let i = it.next()?.parse().ok()?;
    let t = it.next().and_then(|v| v.parse().ok()).unwrap_or(0.0);
    Some(Colour::Theme(i, t))
}

fn presets() -> &'static HashMap<String, Vec<(String, Element)>> {
    static P: OnceLock<HashMap<String, Vec<(String, Element)>>> = OnceLock::new();
    P.get_or_init(|| {
        let mut m: HashMap<String, Vec<(String, Element)>> = HashMap::new();
        for line in DATA.lines().filter(|l| !l.starts_with('#') && !l.is_empty()) {
            let f: Vec<&str> = line.split(' ').collect();
            if f.len() != 12 {
                continue;
            }
            let side = |s: &str| -> Option<Side> {
                let (st, c) = s.split_once(':')?;
                Some((BStyle::from_xlsx(st), Some(tc(c)?)))
            };
            let el = Element {
                size: f[2].parse().unwrap_or(1).max(1),
                fill: tc(f[3]),
                shade: None,
                font: tc(f[4]),
                bold: (f[5] == "b").then_some(true),
                sides: [side(f[6]), side(f[7]), side(f[8]), side(f[9]), side(f[10]), side(f[11])],
            };
            m.entry(f[0].to_string()).or_default().push((f[1].to_string(), el));
        }
        m
    })
}

/// What a table style gives one cell. None: the style says nothing of it
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TableLook {
    pub fill: Option<String>,
    pub shade: Option<crate::Gradient>,
    pub color: Option<String>,
    pub bold: Option<bool>,
    pub top: Option<Edge>,
    pub bottom: Option<Edge>,
    pub left: Option<Edge>,
    pub right: Option<Edge>,
}

/// The format of a cell style by its name (`None`: Normal)
pub type StyleOf<'a> = &'a dyn Fn(Option<&str>) -> Option<&'a CellFormat>;

impl TableLook {
    /// **Lay the table's look under a cell's own format**: what the cell states itself (its fill,
    /// its font colour, a drawn edge) stays, and the rest takes the table's. A fill or colour that is
    /// only that of the cell style Normal is weaker than the table's, as in Excel
    pub fn apply(&self, f: &mut CellFormat, normal: &CellFormat) {
        let paint = |f: &CellFormat| (f.fill.clone(), f.fill_pattern.clone(), f.fill_bg.clone(), f.fill_grad.clone());
        let plain = (f.fill.is_none() && f.fill_grad.is_none()) || (f.style.is_none() && paint(f) == paint(normal));
        if plain && (self.fill.is_some() || self.shade.is_some()) {
            (f.fill, f.fill_pattern, f.fill_bg, f.fill_grad) = (self.fill.clone(), None, None, self.shade.clone());
        }
        if self.color.is_some() && (f.color.is_none() || f.color == normal.color) {
            f.color = self.color.clone();
        }
        if self.bold == Some(true) {
            f.bold = true;
        }
        for (own, from) in [(&mut f.borders.top, self.top), (&mut f.borders.bottom, self.bottom),
                            (&mut f.borders.left, self.left), (&mut f.borders.right, self.right)] {
            if let (Some(e), false) = (from, own.on) {
                *own = e;
            }
        }
    }
}

/// The order of ECMA-376 18.8.40, earliest first
const ORDER: [&str; 13] = [
    "wholeTable", "firstColumnStripe", "secondColumnStripe", "firstRowStripe", "secondRowStripe",
    "lastColumn", "firstColumn", "headerRow", "totalRow", "firstHeaderCell", "lastHeaderCell",
    "firstTotalCell", "lastTotalCell",
];

/// **The look of cell `p` in table `t`** with the book's theme colours
/// (`Book::theme`; empty means the default). None when `p` is outside the
/// table, or its style is neither the workbook's own nor a built-in one
pub fn table_look(t: &TableDef, theme: &[String], p: Pos) -> Option<TableLook> {
    if p.row < t.a.row || p.row > t.b.row || p.col < t.a.col || p.col > t.b.col {
        return None;
    }
    // An empty name: the file gives the table no style
    let name = t.style.as_deref().unwrap_or("TableStyleMedium2");
    let els = match t.own_style.as_deref() {
        Some(own) if own.name == name => Some(&own.elements),
        _ => presets().get(name),
    };
    if els.is_none() && t.frame.is_none() {
        return None;
    }
    let els = els.map_or(&[][..], |e| &e[..]);
    let (r0, r1, c0, c1) = (t.a.row, t.b.row, t.a.col, t.b.col);
    // The data rows: without the header and the total row
    let d0 = if t.header { r0 + 1 } else { r0 };
    let d1 = if t.totals && r1 > d0 { r1 - 1 } else { r1 };
    let in_data = p.row >= d0 && p.row <= d1;
    let mut out = TableLook::default();
    for kind in ORDER {
        let Some((_, el)) = els.iter().find(|(k, _)| k == kind) else { continue };
        // The area this element covers around `p` (rows, columns), if any
        let area: Option<(u32, u32, u32, u32)> = match kind {
            "wholeTable" => Some((r0, r1, c0, c1)),
            "firstColumnStripe" | "secondColumnStripe" if t.banded_cols && in_data => {
                let n = (p.col - c0) / el.size;
                let first = n.is_multiple_of(2);
                (first == (kind == "firstColumnStripe")).then(|| {
                    let s = c0 + n * el.size;
                    (d0, d1, s, (s + el.size - 1).min(c1))
                })
            }
            "firstRowStripe" | "secondRowStripe" if t.banded_rows && in_data => {
                let n = (p.row - d0) / el.size;
                let first = n.is_multiple_of(2);
                (first == (kind == "firstRowStripe")).then(|| {
                    let s = d0 + n * el.size;
                    (s, (s + el.size - 1).min(d1), c0, c1)
                })
            }
            "lastColumn" if t.last_col && p.col == c1 => Some((r0, r1, c1, c1)),
            "firstColumn" if t.first_col && p.col == c0 => Some((r0, r1, c0, c0)),
            "headerRow" if t.header && p.row == r0 => Some((r0, r0, c0, c1)),
            "totalRow" if t.totals && p.row == r1 => Some((r1, r1, c0, c1)),
            "firstHeaderCell" if t.header && t.first_col && p.row == r0 && p.col == c0 => Some((r0, r0, c0, c0)),
            "lastHeaderCell" if t.header && t.last_col && p.row == r0 && p.col == c1 => Some((r0, r0, c1, c1)),
            "firstTotalCell" if t.totals && t.first_col && p.row == r1 && p.col == c0 => Some((r1, r1, c0, c0)),
            "lastTotalCell" if t.totals && t.last_col && p.row == r1 && p.col == c1 => Some((r1, r1, c1, c1)),
            _ => None,
        };
        let Some((ar0, ar1, ac0, ac1)) = area else { continue };
        if let Some(c) = &el.fill {
            (out.fill, out.shade) = (Some(c.on(theme)), None);
        }
        if let Some(g) = &el.shade {
            let stops = g.stops.iter().map(|(at, c)| (*at, c.on(theme))).collect();
            let shade = crate::Gradient { degree_c: g.degree_c, stops, path: g.path.clone(), alphas: Vec::new(), center: g.center };
            (out.fill, out.shade) = (None, Some(shade));
        }
        if let Some(c) = &el.font {
            out.color = Some(c.on(theme));
        }
        if el.bold.is_some() {
            out.bold = el.bold;
        }
        out.lines(&el.sides, theme, p, (ar0, ar1, ac0, ac1));
    }
    if let Some(f) = t.frame.as_deref() {
        out.lines(&f.table, theme, p, (r0, r1, c0, c1));
        if t.header && p.row == r0 {
            out.lines(&f.header, theme, p, (r0, r0, c0, c1));
        }
        if t.totals && p.row == r1 {
            out.lines(&f.total, theme, p, (r1, r1, c0, c1));
        }
    }
    Some(out)
}

impl TableLook {
    /// Lays the lines of an area (first and last row, first and last column) over those the cell has
    fn lines(&mut self, sides: &[Option<Side>; 6], theme: &[String], p: Pos, (r0, r1, c0, c1): (u32, u32, u32, u32)) {
        let edge = |s: &Option<Side>| -> Option<Edge> {
            let (st, c) = s.as_ref()?;
            Some(Edge::line(*st, c.as_ref().and_then(|c| u32::from_str_radix(&c.on(theme), 16).ok())))
        };
        let [top, bottom, left, right, vertical, horizontal] = sides;
        for (to, outer, side, inner) in [
            (&mut self.top, p.row == r0, top, horizontal),
            (&mut self.bottom, p.row == r1, bottom, horizontal),
            (&mut self.left, p.col == c0, left, vertical),
            (&mut self.right, p.col == c1, right, vertical),
        ] {
            if let Some(e) = edge(if outer { side } else { inner }) {
                *to = Some(e);
            }
        }
    }
}

/// [`table_look`] for the first table of `tables` that holds `p`
pub fn look_at(tables: &[TableDef], theme: &[String], p: Pos) -> Option<TableLook> {
    tables.iter().find_map(|t| table_look(t, theme, p))
}

/// **The format `f` of the cell `p` as it is drawn**, with the style of the table it lies in; false
/// when no table says anything of it. The paper and the screen both draw with this.
///
/// A line that the cell beside it draws itself is stronger than the table's line on the same edge,
/// and there are no lines inside merged cells. (ECMA-376 does not say how the formats meet. Seen in
/// the PDFs that Excel 16 made of its own templates, 2026-12-28)
pub fn dress(s: &crate::Sheet, theme: &[String], style_of: StyleOf, p: Pos, f: &mut CellFormat) -> bool {
    let Some(mut look) = look_at(&s.tables, theme, p) else { return false };
    let normal = CellFormat::default();
    let style = |f: &CellFormat| style_of(f.style.as_deref()).unwrap_or(&normal);
    let merge = s.merges.iter().find(|(a, b)| (a.row..=b.row).contains(&p.row) && (a.col..=b.col).contains(&p.col));
    let (a, b) = merge.copied().unwrap_or((p, p));
    // The line that the cell beside draws, when it is not the table's to draw
    let beside = |r: Option<u32>, c: Option<u32>, side: fn(&crate::Borders) -> Edge| -> Option<Edge> {
        let q = Pos::new(r?, c?);
        let f = &s.cells.get(&q)?.fmt;
        let own = f.borders != style(f).borders || !s.tables.iter().any(|t| t.contains(q));
        Some(side(&f.borders)).filter(|e| own && e.on)
    };
    let (r, c) = (Some(p.row), Some(p.col));
    let wins = |line: &Option<Edge>, other: Option<Edge>| other.is_some() && other != *line;
    if p.row > a.row || wins(&look.top, beside(p.row.checked_sub(1), c, |b| b.bottom)) {
        look.top = None;
    }
    if p.row < b.row || wins(&look.bottom, beside(p.row.checked_add(1), c, |b| b.top)) {
        look.bottom = None;
    }
    if p.col > a.col || wins(&look.left, beside(r, p.col.checked_sub(1), |b| b.right)) {
        look.left = None;
    }
    if p.col < b.col || wins(&look.right, beside(r, p.col.checked_add(1), |b| b.left)) {
        look.right = None;
    }
    // Where the header or the total row meets the data, the wider of the two lines is seen
    if let Some(t) = s.tables.iter().find(|t| t.contains(p)) {
        let line = |r: u32, side: fn(&TableLook) -> Option<Edge>| side(&table_look(t, theme, Pos::new(r, p.col))?);
        let wider = |a: Option<Edge>, b: Option<Edge>| a.is_some_and(|a| b.is_some_and(|b| a.style.px() > b.style.px()));
        if t.header && p.row == t.a.row + 1 && wider(line(p.row - 1, |l| l.bottom), look.top) {
            look.top = None;
        }
        if t.totals && p.row + 1 == t.b.row && wider(line(p.row + 1, |l| l.top), look.bottom) {
            look.bottom = None;
        }
    }
    look.apply(f, style_of(None).unwrap_or(&normal));
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn medium9() -> TableDef {
        TableDef {
            name: "Sales".into(),
            style: Some("TableStyleMedium9".into()),
            a: Pos::new(2, 0),
            b: Pos::new(6, 4),
            header: true,
            totals: false,
            banded_rows: true,
            banded_cols: false,
            first_col: false,
            last_col: false,
            filter: true,
            total_keep: Vec::new(),
            col_names: Vec::new(),
            own_style: None,
            frame: None,
        }
    }

    /// TableStyleMedium9 in Excel's 2023 theme: the header is bold white on
    /// accent 1, and the data rows stripe 60% and 80% lighter accent 1
    /// (Excel 16.0.20430's PDF: #156082, #83CCEB, #C0E6F5)
    #[test]
    fn medium9_gives_the_header_and_the_stripes() {
        let theme: Vec<String> = crate::theme::OFFICE.iter().map(|s| s.to_string()).collect();
        let t = medium9();
        let h = table_look(&t, &theme, Pos::new(2, 1)).unwrap();
        assert_eq!(h.fill.as_deref(), Some(crate::theme::OFFICE[4]));
        assert_eq!(h.color.as_deref(), Some(crate::theme::OFFICE[0]));
        assert_eq!(h.bold, Some(true));
        let first = table_look(&t, &theme, Pos::new(3, 1)).unwrap();
        let second = table_look(&t, &theme, Pos::new(4, 1)).unwrap();
        assert_eq!(first.fill.as_deref(), Some(crate::theme::resolve(&theme, 4, 0.599994).as_str()));
        assert_eq!(second.fill.as_deref(), Some(crate::theme::resolve(&theme, 4, 0.799982).as_str()));
        assert!(table_look(&t, &theme, Pos::new(7, 1)).is_none());
    }

    /// The thick line under a header is not cut by the thin one over the first row
    #[test]
    fn the_wider_line_is_seen_where_the_header_meets_the_data() {
        let line = |w| [(); 6].map(|_| Some((w, None)));
        let thin = Element { size: 1, sides: line(BStyle::Thin), ..Default::default() };
        let thick = Element { size: 1, sides: line(BStyle::Thick), ..Default::default() };
        let own = OwnStyle { name: "Mine".into(), elements: vec![("wholeTable".into(), thin), ("headerRow".into(), thick)] };
        let mut s = crate::Sheet::new("a");
        s.tables.push(TableDef { style: Some("Mine".into()), own_style: Some(std::sync::Arc::new(own)), ..medium9() });
        let tops = [2, 3, 4].map(|r| {
            let mut f = CellFormat::default();
            dress(&s, &[], &|_| None, Pos::new(r, 1), &mut f);
            (f.borders.top.on, f.borders.top.style)
        });
        assert_eq!(tops, [(true, BStyle::Thick), (false, BStyle::Thin), (true, BStyle::Thin)]);
    }

    /// Formats of a cell and direct lines of the cells beside it are stronger than the table's style;
    /// what a cell has from the style Normal is weaker
    #[test]
    fn a_cells_own_format_is_stronger_than_the_style_of_the_table() {
        let red = Edge::line(BStyle::Thin, Some(0xFF0000));
        let element = Element {
            size: 1,
            fill: Some(Colour::Rgb("112233".into())),
            font: Some(Colour::Rgb("445566".into())),
            sides: [(); 6].map(|_| Some((BStyle::Thin, Some(Colour::Rgb("FF0000".into()))))),
            ..Default::default()
        };
        let own = OwnStyle { name: "Mine".into(), elements: vec![("wholeTable".into(), element)] };
        let mut s = crate::Sheet::new("a");
        s.tables.push(TableDef { style: Some("Mine".into()), own_style: Some(std::sync::Arc::new(own)), ..medium9() });
        let mut input = CellFormat { fill: Some("FFFFCC".into()), color: Some("000001".into()), style: Some("Input".into()), ..Default::default() };
        input.borders.right = Edge::THIN;
        let normal = CellFormat { fill: Some("EEEEEE".into()), color: Some("111111".into()), ..Default::default() };
        let style_of = |n: Option<&str>| Some(if n == Some("Input") { &input } else { &normal });
        let at = |s: &crate::Sheet, r, c| {
            let p = Pos::new(r, c);
            let mut f = s.cells.get(&p).map(|c| c.fmt.clone()).unwrap_or_default();
            assert!(dress(s, &[], &style_of, p, &mut f));
            f
        };
        // Only the look of Normal: everything is the table's
        s.set(Pos::new(4, 1), crate::Cell { fmt: normal.clone(), ..Default::default() });
        let f = at(&s, 4, 1);
        assert_eq!((f.fill.as_deref(), f.color.as_deref(), f.borders.right), (Some("112233"), Some("445566"), red));
        // From another cell style: it stays, but the edge of the cell beside is the table's
        s.set(Pos::new(4, 1), crate::Cell { fmt: input.clone(), ..Default::default() });
        let f = at(&s, 4, 1);
        assert_eq!((f.fill, f.color, f.borders.right), (input.fill.clone(), input.color.clone(), Edge::THIN));
        assert_eq!(at(&s, 4, 2).borders.left, red);
        // Set on the cell itself: it stays, and the cell beside leaves the edge to it
        let mut direct = CellFormat { fill: Some("FFFFFF".into()), color: Some("0000FF".into()), ..input.clone() };
        direct.borders.bottom = Edge::THIN;
        s.set(Pos::new(4, 1), crate::Cell { fmt: direct.clone(), ..Default::default() });
        let f = at(&s, 4, 1);
        assert_eq!((f.fill, f.color, f.borders.right, f.borders.top), (direct.fill, direct.color, Edge::THIN, red));
        assert!(!at(&s, 4, 2).borders.left.on && !at(&s, 5, 1).borders.top.on);
        // Nothing inside merged cells
        s.merges.push((Pos::new(5, 2), Pos::new(6, 3)));
        let b = at(&s, 5, 2).borders;
        assert_eq!([b.top.on, b.bottom.on, b.left.on, b.right.on], [true, false, true, false]);
        let mut f = CellFormat::default();
        assert!(!dress(&s, &[], &style_of, Pos::new(0, 0), &mut f) && f == CellFormat::default());
    }
}

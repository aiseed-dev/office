//! The built-in cell styles of Euro-Office's list (ECMA-376 18.8.7). The definitions come from
//! the `presetCellStyles.xml` of the standard, written as `cell_styles.txt` by
//! `tools/gen_cell_styles.py`. A colour that the standard gives as a theme colour is kept as
//! one (number and tint), and is worked out against the theme of the book.

use crate::{BStyle, Borders, CellFormat, Edge};
use std::sync::OnceLock;

const DATA: &str = include_str!("cell_styles.txt");

/// One built-in style
#[derive(Debug, Clone)]
pub struct Builtin {
    /// The key of its name on the screen (`cs_heading_1`)
    pub key: &'static str,
    /// The `builtinId` of ECMA-376 18.8.7
    pub id: u32,
    /// The name in the file (English)
    pub name: &'static str,
    /// The group of Euro-Office's list: 0 Good, Bad and Neutral, 1 Data and Model, 2 Titles and
    /// Headings, 3 Themed Cell Styles, 4 Number Format
    pub group: u8,
    /// The format, worked out against the standard theme
    pub fmt: CellFormat,
}

/// The built-in styles in the order of the list
pub fn all() -> &'static [Builtin] {
    static ALL: OnceLock<Vec<Builtin>> = OnceLock::new();
    ALL.get_or_init(|| DATA.lines().filter(|l| !l.starts_with('#') && !l.is_empty()).filter_map(parse_line).collect())
}

/// The built-in style with this name in the file
pub fn by_name(name: &str) -> Option<&'static Builtin> {
    all().iter().find(|b| b.name == name)
}

/// The built-in style with this `builtinId`; ids that Euro-Office's list does not have (the
/// hyperlinks, the levels) give `None`
pub fn by_id(id: u32) -> Option<&'static Builtin> {
    all().iter().find(|b| b.id == id)
}

/// A colour of the file: `t<theme>[:tint]` or `r<RRGGBB>`
fn colour(s: &str) -> Option<(String, Option<(u8, i32)>)> {
    if s == "-" {
        return None;
    }
    if let Some(t) = s.strip_prefix('t') {
        let (i, tint) = t.split_once(':').map_or((t, "0"), |(a, b)| (a, b));
        let (i, tint): (u8, f32) = (i.parse().ok()?, tint.parse().ok()?);
        let rgb = crate::theme::resolve(&crate::theme::OFFICE.map(String::from), i, tint);
        return Some((rgb, Some((i, (tint * 1000.0).round() as i32))));
    }
    Some((s.strip_prefix('r')?.to_string(), None))
}

fn edge(s: &str) -> Option<(Edge, Option<(u8, i32)>)> {
    let (style, c) = s.split_once(':')?;
    let (rgb, theme) = colour(c)?;
    Some((Edge::line(BStyle::from_xlsx(style), u32::from_str_radix(&rgb, 16).ok()), theme))
}

fn parse_line(l: &'static str) -> Option<Builtin> {
    let f: Vec<&'static str> = l.split('\t').collect();
    if f.len() < 13 {
        return None;
    }
    let mut c = CellFormat::default();
    if f[5].contains('b') {
        c.bold = true;
    }
    if f[5].contains('i') {
        c.italic = true;
    }
    if f[5].contains('u') {
        c.underline = true;
    }
    c.size_c = f[6].parse::<f32>().ok().map(|pt| (pt * 100.0).round() as u32);
    // Text 1 is the colour of the text of a cell that says nothing, so it is not a colour of the style
    if let Some((rgb, th)) = colour(f[7]).filter(|(_, th)| *th != Some((1, 0))) {
        c.color = Some(rgb);
        c.color_theme = th;
    }
    if let Some((rgb, th)) = colour(f[8]) {
        c.fill = Some(rgb);
        c.fill_theme = th;
    }
    if f[4] != "-" {
        c.number_format = Some(f[4].to_string());
    }
    let mut b = Borders::NONE;
    for (k, s) in f[9..13].iter().enumerate() {
        if let Some((e, th)) = edge(s) {
            // top, bottom, left, right
            match k {
                0 => b.top = e,
                1 => b.bottom = e,
                2 => b.left = e,
                _ => b.right = e,
            }
            b.themes[k] = th;
        }
    }
    c.borders = b;
    let id: u32 = f[1].parse().ok()?;
    if id != 0 {
        c.style = Some(f[2].to_string());
    }
    Some(Builtin { key: f[0], id, name: f[2], group: f[3].parse().ok()?, fmt: c })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_has_the_47_styles_of_euro_office() {
        let all = all();
        assert_eq!(all.len(), 47);
        let groups: Vec<usize> = (0..5).map(|g| all.iter().filter(|b| b.group == g).count()).collect();
        assert_eq!(groups, [4, 8, 6, 24, 5]);
        assert_eq!(all[0].name, "Normal");
        assert_eq!(all[1].name, "Neutral");
    }

    #[test]
    fn a_style_keeps_its_theme_colours() {
        let h1 = by_name("Heading 1").unwrap();
        assert_eq!(h1.id, 16);
        assert!(h1.fmt.bold);
        assert_eq!(h1.fmt.size_c, Some(1500));
        assert_eq!(h1.fmt.color_theme, Some((3, 0)));
        assert_eq!(h1.fmt.borders.themes[1], Some((4, 0)));
        assert_eq!(h1.fmt.style.as_deref(), Some("Heading 1"));
        let a = by_name("20% - Accent1").unwrap();
        assert_eq!(a.id, 30);
        assert_eq!(a.fmt.fill_theme, Some((4, 800)));
        // Accent 1 of the standard theme with a tint of 0.8 is the light blue of the style
        assert_eq!(a.fmt.fill.as_deref(), Some(crate::theme::resolve(&crate::theme::OFFICE.map(String::from), 4, 0.8).as_str()));
        let c = by_name("Comma [0]").unwrap();
        // The code Euro-Office writes for the style (the preset file has the one of the US)
        assert_eq!(c.fmt.number_format.as_deref(), Some(r#"_-* #,##0_-;\-* #,##0_-;_-* "-"_-;_-@_-"#));
        assert_eq!(by_name("Percent").unwrap().fmt.number_format.as_deref(), Some("0%"));
        assert_eq!(by_id(37).unwrap().name, "Accent3");
        assert!(by_name("Normal").unwrap().fmt.is_plain());
    }
}

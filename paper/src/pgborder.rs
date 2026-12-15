//! **Page borders** (docx `w:pgBorders`, ECMA-376 17.6.10) as lines on a [`Leaf`].
//!
//! One routine for the PDF and the screen: both draw a [`Leaf`], so the lines are put on the
//! leaf and neither writer knows about borders.
//!
//! * `offsetFrom="page"`: `space` is the distance in points from the page edge to the outer
//!   edge of the line. `offsetFrom="text"`: from the text margin out to the inner edge.
//! * Art borders (`w:val` is a picture name such as `apples`, `w:sz` the band's width in
//!   points) are drawn, until the patterns are, as two thin lines (0.75pt) at the inner and
//!   the outer edge of the band in the given colour; the band itself is not filled, as
//!   Word's frames are light.
//! * `frame` and `shadow` are read but not drawn.

use crate::pdfw::{Leaf, Rule};
use kumihan::{BorderDisplay, BorderKind, PageBorder, PageBorders, PageSetup};

const MM: f32 = 25.4 / 72.0;

/// Whether the border shows on this page (`w:display`)
fn shown(b: &PageBorders, first_of_section: bool) -> bool {
    match b.display {
        BorderDisplay::AllPages => true,
        BorderDisplay::FirstPage => first_of_section,
        BorderDisplay::NotFirstPage => !first_of_section,
    }
}

/// The dash pattern (mm) of a line of width `w` (mm); empty is solid
fn dash_of(kind: BorderKind, w: f32) -> Option<Vec<f32>> {
    match kind {
        BorderKind::Solid | BorderKind::Double => None,
        BorderKind::Dotted => Some(vec![w, 2.0 * w]),
        BorderKind::Dashed => Some(vec![4.0 * w, 3.0 * w]),
        BorderKind::DashSmall => Some(vec![4.0 * w, 1.5 * w]),
        BorderKind::DotDash => Some(vec![4.0 * w, 2.0 * w, w, 2.0 * w]),
        BorderKind::DotDotDash => Some(vec![4.0 * w, 2.0 * w, w, 2.0 * w, w, 2.0 * w]),
    }
}

/// The lines of the page border of `pg` for a page of `w_mm` x `h_mm`, in mm from the
/// bottom left. `first_of_section` is whether the page is the first one of its section.
/// The margins of `pg` give the text area for `offsetFrom="text"`.
pub fn rules(pg: &PageSetup, w_mm: f32, h_mm: f32, first_of_section: bool) -> Vec<Rule> {
    let Some(b) = pg.borders.as_ref().filter(|b| shown(b, first_of_section)) else {
        return Vec::new();
    };
    let [top, left, bottom, right] = &b.sides;
    // The outer edge of each side's line (mm; x from the left, y from the bottom), and the
    // direction the line grows inwards
    let edge = |s: &PageBorder, margin_mm: f32| -> f32 {
        // distance of the line's outer edge from the page edge
        if b.from_text {
            (margin_mm - (s.space_pt + total_w(&s)) * MM).max(0.0)
        } else {
            s.space_pt * MM
        }
    };
    let ex = |s: &Option<PageBorder>, margin_mm: f32| s.map(|s| (s, edge(&s, margin_mm)));
    let (t, l, bo, r) = (
        ex(top, pg.top_mm),
        ex(left, pg.left_mm),
        ex(bottom, pg.bottom_mm),
        ex(right, pg.right_mm),
    );
    // The centre line of each side
    let ty = t.map(|(s, e)| h_mm - e - total_w(&s) * MM / 2.0);
    let by = bo.map(|(s, e)| e + total_w(&s) * MM / 2.0);
    let lx = l.map(|(s, e)| e + total_w(&s) * MM / 2.0);
    let rx = r.map(|(s, e)| w_mm - e - total_w(&s) * MM / 2.0);
    // The ends of the lines, reaching the corner lines so that the corners close. A side
    // without a neighbour ends at the page edge's inset of the other axis
    let x0 = lx.unwrap_or(0.0) - l.map_or(0.0, |(s, _)| total_w(&s) * MM / 2.0);
    let x1 = rx.unwrap_or(w_mm) + r.map_or(0.0, |(s, _)| total_w(&s) * MM / 2.0);
    let y0 = by.unwrap_or(0.0) - bo.map_or(0.0, |(s, _)| total_w(&s) * MM / 2.0);
    let y1 = ty.unwrap_or(h_mm) + t.map_or(0.0, |(s, _)| total_w(&s) * MM / 2.0);
    let mut out = Vec::new();
    let mut side = |s: &PageBorder, c: f32, horizontal: bool, a: f32, z: f32| {
        let _ = z;
        let rgb = s.rgb.map_or((0.0, 0.0, 0.0), |(r, g, b)| (r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0));
        let w = s.width_pt * MM;
        // Two lines of a width each with a gap of one width between them
        let (w, offs): (f32, Vec<f32>) = if s.art {
            // Two hairlines on the edges of the band; a band under two hairlines is one line
            let hair = 0.75 * MM;
            if w > 2.0 * hair { (hair, vec![-(w - hair) / 2.0, (w - hair) / 2.0]) } else { (w, vec![0.0]) }
        } else if s.kind == BorderKind::Double {
            (w, vec![-w, w])
        } else {
            (w, vec![0.0])
        };
        for o in offs {
            let (x1_mm, y1_mm, x2_mm, y2_mm) = if horizontal {
                (a, c + o, z, c + o)
            } else {
                (c + o, a, c + o, z)
            };
            out.push(Rule {
                x1_mm,
                y1_mm,
                x2_mm,
                y2_mm,
                w_mm: w,
                rgb,
                dash: if s.art { None } else { dash_of(s.kind, w) },
                ..Default::default()
            });
        }
    };
    if let (Some((s, _)), Some(c)) = (t, ty) {
        side(&s, c, true, x0, x1);
    }
    if let (Some((s, _)), Some(c)) = (bo, by) {
        side(&s, c, true, x0, x1);
    }
    if let (Some((s, _)), Some(c)) = (l, lx) {
        side(&s, c, false, y0, y1);
    }
    if let (Some((s, _)), Some(c)) = (r, rx) {
        side(&s, c, false, y0, y1);
    }
    out
}

/// The width a border takes across (a double line is three widths)
fn total_w(s: &PageBorder) -> f32 {
    if s.kind == BorderKind::Double && !s.art { s.width_pt * 3.0 } else { s.width_pt }
}

/// Put the page border of `pg` on `leaf`: behind the text with `zOrder="back"`, else over it
pub fn put(leaf: &mut Leaf, pg: &PageSetup, w_mm: f32, h_mm: f32, first_of_section: bool) {
    let lines = rules(pg, w_mm, h_mm, first_of_section);
    if pg.borders.is_some_and(|b| b.back) {
        leaf.rules.extend(lines);
    } else {
        leaf.rules_top.extend(lines);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn side(kind: BorderKind, w: f32, space: f32) -> Option<PageBorder> {
        Some(PageBorder { kind, art: false, width_pt: w, space_pt: space, rgb: None, shadow: false, frame: false })
    }
    fn page(b: PageBorders) -> PageSetup {
        PageSetup { borders: Some(b), ..Default::default() }
    }

    #[test]
    fn a_page_offset_border_sits_space_in_from_the_page_edge() {
        let s = side(BorderKind::Solid, 1.0, 24.0);
        let pg = page(PageBorders { sides: [s, s, s, s], ..Default::default() });
        let r = rules(&pg, 210.0, 297.0, true);
        assert_eq!(r.len(), 4);
        let left = r.iter().find(|r| r.x1_mm == r.x2_mm && r.x1_mm < 100.0).unwrap();
        // outer edge 24pt in, centre half a width further
        assert!((left.x1_mm - (24.5 * MM)).abs() < 1e-3, "{}", left.x1_mm);
    }

    #[test]
    fn a_text_offset_border_sits_outside_the_margin() {
        let s = side(BorderKind::Solid, 1.0, 4.0);
        let pg = PageSetup { borders: Some(PageBorders { sides: [s, s, s, s], from_text: true, ..Default::default() }), ..Default::default() };
        let r = rules(&pg, 210.0, 297.0, true);
        let left = r.iter().find(|r| r.x1_mm == r.x2_mm && r.x1_mm < 100.0).unwrap();
        // the inner edge is 4pt outside the 20mm margin, so the centre is 4.5pt
        assert!((left.x1_mm - (20.0 - 4.5 * MM)).abs() < 1e-3, "{}", left.x1_mm);
    }

    #[test]
    fn an_art_border_is_two_hairlines_on_the_edges_of_its_band() {
        let a = Some(PageBorder { kind: BorderKind::Solid, art: true, width_pt: 24.0, space_pt: 24.0, rgb: Some((176, 138, 46)), shadow: false, frame: false });
        let pg = page(PageBorders { sides: [None, a, None, None], ..Default::default() });
        let r = rules(&pg, 210.0, 297.0, true);
        assert_eq!(r.len(), 2);
        assert!(r.iter().all(|l| (l.w_mm - 0.75 * MM).abs() < 1e-4 && l.rgb.0 > 0.6));
        let mut xs: Vec<f32> = r.iter().map(|l| l.x1_mm).collect();
        xs.sort_by(f32::total_cmp);
        // the band runs from 24pt to 48pt from the page edge; the hairlines lie inside its edges
        assert!((xs[0] - (24.0 + 0.375) * MM).abs() < 1e-3 && (xs[1] - (48.0 - 0.375) * MM).abs() < 1e-3, "{xs:?}");
    }

    #[test]
    fn display_and_kinds() {
        let s = side(BorderKind::Double, 0.5, 10.0);
        let mut b = PageBorders { sides: [s, None, None, None], display: BorderDisplay::FirstPage, ..Default::default() };
        assert_eq!(rules(&page(b), 210.0, 297.0, true).len(), 2, "a double line is two rules");
        assert!(rules(&page(b), 210.0, 297.0, false).is_empty());
        b.display = BorderDisplay::NotFirstPage;
        assert!(rules(&page(b), 210.0, 297.0, true).is_empty());
        b.sides[0] = side(BorderKind::Dashed, 1.0, 10.0);
        b.display = BorderDisplay::AllPages;
        assert!(rules(&page(b), 210.0, 297.0, true)[0].dash.is_some());
    }
}

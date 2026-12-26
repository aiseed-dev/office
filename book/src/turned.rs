//! **Where the lines of a turned cell stand** (`textRotation` 1–180, ECMA-376 18.8.1:
//! 1–90 are degrees above the horizon, 91–180 are 90 − value). The page (`paper::grid`) and
//! the screen (`calc`) place the text with this one routine.
//!
//! The standard gives the angle and not the place. The whole text is turned as one block, and
//! the upright rectangle around the turned block is aligned in the cell by the cell's
//! horizontal and vertical alignment (compared with LibreOffice 26.8.3.1, 2026-12-26).

use crate::{HAlign, VAlign};

/// The angle in degrees above the horizon (negative: below), None for a text that is not
/// turned and for stacked vertical text (255)
pub fn angle(rotation: Option<i32>) -> Option<f32> {
    match rotation {
        Some(v) if (1..=90).contains(&v) => Some(v as f32),
        Some(v) if (91..=180).contains(&v) => Some(90.0 - v as f32),
        _ => None,
    }
}

/// The cell: its left and bottom edge, its size, and the room kept free at its edges. The
/// unit is the caller's; `y` grows upwards.
#[derive(Clone, Copy, Debug)]
pub struct Cell {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub pad: f32,
    pub align: HAlign,
    pub valign: VAlign,
}

/// The start of the baseline of each line. `lines` are (width of the line, how far its baseline
/// is under the top of the block), `height` is the height of the block before it is turned.
pub fn places(cell: Cell, deg: f32, lines: &[(f32, f32)], height: f32) -> Vec<(f32, f32)> {
    let (s, c) = deg.to_radians().sin_cos();
    let width = lines.iter().map(|l| l.0).fold(0.0f32, f32::max);
    let (bw, bh) = (width * c.abs() + height * s.abs(), width * s.abs() + height * c.abs());
    let cx = match cell.align {
        HAlign::Center | HAlign::CenterContinuous | HAlign::Distribute | HAlign::Justify => cell.x + cell.w / 2.0,
        HAlign::Right => cell.x + cell.w - cell.pad - bw / 2.0,
        _ => cell.x + cell.pad + bw / 2.0,
    };
    let cy = match cell.valign {
        VAlign::Top => cell.y + cell.h - bh / 2.0,
        VAlign::Middle | VAlign::Distribute => cell.y + cell.h / 2.0,
        VAlign::Bottom => cell.y + bh / 2.0,
    };
    // How a line shorter than the block stands in it: 0 at its start, 1 at its end. Upright
    // text runs along the height of the cell, so the vertical alignment decides
    let lead = if deg.abs() > 89.9 {
        match cell.valign {
            VAlign::Middle | VAlign::Distribute => 0.5,
            VAlign::Bottom => if deg > 0.0 { 0.0 } else { 1.0 },
            VAlign::Top => if deg > 0.0 { 1.0 } else { 0.0 },
        }
    } else {
        match cell.align {
            HAlign::Center | HAlign::CenterContinuous | HAlign::Distribute | HAlign::Justify => 0.5,
            HAlign::Right => 1.0,
            _ => 0.0,
        }
    };
    lines
        .iter()
        .map(|(w, base)| {
            let (u, v) = ((width - w) * lead - width / 2.0, height / 2.0 - base);
            (cx + u * c - v * s, cy + u * s + v * c)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// All corners of the turned block lie in the cell and touch the edge it is aligned to
    #[test]
    fn a_turned_text_stands_in_its_cell() {
        for deg in [90.0f32, 45.0, 30.0, -30.0, -45.0, -90.0] {
            for align in [HAlign::General, HAlign::Left, HAlign::Center, HAlign::Right] {
                for valign in [VAlign::Top, VAlign::Middle, VAlign::Bottom] {
                    let cell = Cell { x: 10.0, y: 20.0, w: 40.0, h: 50.0, pad: 0.5, align, valign };
                    let (w, h) = (20.0f32, 4.0f32);
                    let p = places(cell, deg, &[(w, 3.0)], h)[0];
                    let (s, c) = deg.to_radians().sin_cos();
                    let at = |u: f32, v: f32| (p.0 + u * c - v * s, p.1 + u * s + v * c);
                    let four = [at(0.0, 3.0), at(w, 3.0), at(0.0, -1.0), at(w, -1.0)];
                    let min = |f: fn(&(f32, f32)) -> f32| four.iter().map(f).fold(f32::MAX, f32::min);
                    let max = |f: fn(&(f32, f32)) -> f32| four.iter().map(f).fold(f32::MIN, f32::max);
                    let (x0, x1, y0, y1) = (min(|p| p.0), max(|p| p.0), min(|p| p.1), max(|p| p.1));
                    let why = format!("{deg} {align:?} {valign:?}: {x0} {x1} {y0} {y1}");
                    assert!(x0 > 10.4 && x1 < 49.6 && y0 > 19.9 && y1 < 70.1, "{why}");
                    match align {
                        HAlign::Right => assert!((x1 - 49.5).abs() < 0.01, "{why}"),
                        HAlign::Center => assert!((x0 + x1 - 60.0).abs() < 0.01, "{why}"),
                        _ => assert!((x0 - 10.5).abs() < 0.01, "{why}"),
                    }
                    match valign {
                        VAlign::Top => assert!((y1 - 70.0).abs() < 0.01, "{why}"),
                        VAlign::Middle => assert!((y0 + y1 - 90.0).abs() < 0.01, "{why}"),
                        _ => assert!((y0 - 20.0).abs() < 0.01, "{why}"),
                    }
                }
            }
        }
    }

    /// Two lines of upright text stand side by side, the first one on the left when the text
    /// goes up and on the right when it goes down
    #[test]
    fn lines_of_an_upright_text_stand_side_by_side() {
        let cell = Cell { x: 0.0, y: 0.0, w: 20.0, h: 40.0, pad: 0.5, align: HAlign::Center, valign: VAlign::Middle };
        let up = places(cell, 90.0, &[(20.0, 3.0), (10.0, 7.0)], 8.0);
        assert!((up[1].0 - up[0].0 - 4.0).abs() < 0.01 && (up[1].1 - up[0].1 - 5.0).abs() < 0.01, "{up:?}");
        let down = places(cell, -90.0, &[(20.0, 3.0), (10.0, 7.0)], 8.0);
        assert!((down[0].0 - down[1].0 - 4.0).abs() < 0.01 && (down[0].1 - down[1].1 - 5.0).abs() < 0.01, "{down:?}");
    }
}

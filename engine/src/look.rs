//! **表のセルの見えを決める1本。** DESIGN「層は6つ」の表で、
//! 「見え」の層は紙面側が `typeset::layout`、**格子側は無い**と書いてあった
//! 穴がここ。画面(`calc/src/view.rs`)と紙(`paper/src/grid.rs`)は
//! どちらもこの関数を通し、**同じ規則で同じ答え**を得る。
//!
//! 2026-08-14 まで、条件付き書式の当てはめは画面と紙の2箇所に写して
//! 書かれていた。写しは揃わない — 実際、画面は 39 行あってデータバーも
//! カラースケールもアイコンも描くのに、紙は 11 行で塗り・文字色・太字だけ
//! だった。**同じブックが画面と紙で違って見えていた**(DESIGN の
//! 「builder と無関係に壊れている物」がこれ)。
//!
//! ここは**何を描くかを決めるだけ**で、描きはしない。GPUI の div も
//! printpdf の Rect もここには出てこない — だから画面と紙の両方から呼べる。

use book::{CondAux, CondKind, CondRule, Value};
use book::Pos;

/// 条件付き書式が、あるセル1つについて決めたこと。
///
/// 飾りが `Option<bool>` なのは [`typeset::book::CondLook`] と同じ三択だから —
/// **`None` は「触らない」**(セル自身の書式のまま)で、`Some(false)` だけが外す。
/// `bool` に潰すと、元から太字のセルが規則に当たった途端に細くなる。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CondResolved {
    /// 塗り RRGGBB。**カラースケールの色もここに入る** — 描く側から見れば
    /// どちらも「このセルの塗り」で、区別する必要が無い
    pub fill: Option<String>,
    /// 文字色 RRGGBB
    pub color: Option<String>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<bool>,
    pub strike: Option<bool>,
    /// The borders at the top, bottom, left and right
    pub edges: [Option<book::Edge>; 4],
    pub number_format: Option<String>,
    /// The pattern over `fill` and its colour
    pub hatch: Option<(String, String)>,
    /// データバー(0〜1 の長さ, 棒の色 RRGGBB)。文字の下に敷く
    pub bar: Option<(f64, String)>,
    /// アイコン(出す字, 色 RRGGBB)
    pub icon: Option<(&'static str, &'static str)>,
    /// The bar's lengths at its lowest and highest point, as shares of the cell's width
    /// (`minLength` and `maxLength`); `None` is Excel's 10% and 90%
    pub bar_lens: Option<(f64, f64)>,
    /// A bar of one colour, not fading to white (`gradient="0"` of the Excel 2010 extension)
    pub bar_solid: bool,
    /// A bar or an icon set that shows no value (`showValue="0"`): the cell's text is not drawn
    pub hide_value: bool,
}

impl CondResolved {
    /// Lays the fill and the look of the text over the format of a cell
    pub fn dress(&self, f: &mut book::CellFormat) {
        if let Some((pattern, colour)) = &self.hatch {
            (f.fill_pattern, f.fill, f.fill_bg, f.fill_grad) = (Some(pattern.clone()), Some(colour.clone()), self.fill.clone(), None);
        } else if self.fill.is_some() {
            (f.fill_pattern, f.fill, f.fill_bg, f.fill_grad) = (None, self.fill.clone(), None, None);
        }
        self.dress_edges(&mut f.borders);
        if self.number_format.is_some() {
            f.number_format = self.number_format.clone();
        }
        if self.color.is_some() {
            f.color = self.color.clone();
        }
        for (to, from) in [(&mut f.bold, self.bold), (&mut f.italic, self.italic), (&mut f.underline, self.underline), (&mut f.strike, self.strike)] {
            *to = from.unwrap_or(*to);
        }
    }

    /// The edges a cell shares with the cells beside it: a rule of either cell comes before the
    /// lines both have themselves, also when it takes the line away (Excel 16, 2026-12-28); of two
    /// rules the one with a line. `value` gives the value of a cell
    pub fn dress_shared(&self, cond: &[(CondRule, CondAux)], p: Pos, value: impl Fn(Pos) -> Value, b: &mut book::Borders) {
        if !cond.iter().any(|(r, _)| r.look.edges.iter().any(|e| e.is_some())) {
            return;
        }
        let beside = [
            p.row.checked_sub(1).map(|r| Pos::new(r, p.col)),
            Some(Pos::new(p.row + 1, p.col)),
            p.col.checked_sub(1).map(|c| Pos::new(p.row, c)),
            Some(Pos::new(p.row, p.col + 1)),
        ];
        for (k, q) in beside.into_iter().enumerate() {
            let Some(q) = q.filter(|q| cond.iter().any(|(r, _)| r.contains(*q))) else { continue };
            // The facing side: the bottom of the cell above, and so on
            let Some(theirs) = resolve_cond(cond, q, &value(q)).edges[k ^ 1] else { continue };
            if self.edges[k].is_none_or(|own| !own.on) {
                *[&mut b.top, &mut b.bottom, &mut b.left, &mut b.right][k] = theirs;
            }
        }
    }

    pub fn dress_edges(&self, b: &mut book::Borders) {
        for (to, from) in [&mut b.top, &mut b.bottom, &mut b.left, &mut b.right].into_iter().zip(self.edges) {
            *to = from.unwrap_or(*to);
        }
    }
}

const ICON_RED: &str = "C62828";
const ICON_ORANGE: &str = "EF8A17";
const ICON_YELLOW: &str = "E6A700";
const ICON_LIME: &str = "8DB92E";
const ICON_GREEN: &str = "2E7D32";
const ICON_GREY: &str = "7F7F7F";
const ICON_DARK: &str = "404040";

/// The share of the range (0 to 1) as one of the levels of an icon set, when the rule has no
/// points of its own. ECMA-376 18.18.42 gives an icon set as many levels as it has icons
/// (3, 4 or 5, the digit its name starts with); Excel's points divide the range evenly
/// (0, 33, 67 per cent for three icons, 0, 25, 50, 75 for four, 0, 20, 40, 60, 80 for five).
pub fn icon_level_of(set: &str, t: f64) -> usize {
    let k = book::CondKind::icon_count(set) as i64;
    (1..k).filter(|i| t * 100.0 >= ((i * 100 + k / 2) / k) as f64 - 1e-9).count()
}

/// The glyph and the colour of one level (0 is the lowest) of an icon set. The number of
/// levels is the digit of the name. Only what a glyph can show is drawn: the arrows and the
/// signal bars of the sets keep their look, a set of pictures (flags, stars, symbols, boxes)
/// is drawn with the nearest glyph. The screen and the paper both draw with this.
pub fn icon_level(set: &str, level: usize) -> (&'static str, &'static str) {
    let k = book::CondKind::icon_count(set).clamp(2, 5) as usize;
    let l = level.min(k - 1);
    let pick = |glyphs: &[&'static str], colours: &[&'static str]| -> (&'static str, &'static str) {
        (glyphs[l.min(glyphs.len() - 1)], colours[l.min(colours.len() - 1)])
    };
    if set.contains("Arrow") {
        let grey = set.contains("Gray");
        let (g, c): (&[&'static str], &[&'static str]) = match k {
            3 => (&["↓", "→", "↑"], &[ICON_RED, ICON_YELLOW, ICON_GREEN]),
            4 => (&["↓", "↘", "↗", "↑"], &[ICON_RED, ICON_YELLOW, ICON_YELLOW, ICON_GREEN]),
            _ => (&["↓", "↘", "→", "↗", "↑"], &[ICON_RED, ICON_ORANGE, ICON_YELLOW, ICON_LIME, ICON_GREEN]),
        };
        let (g, c) = pick(g, c);
        return (g, if grey { ICON_GREY } else { c });
    }
    match set {
        "4TrafficLights" => pick(&["●"], &["000000", ICON_RED, ICON_YELLOW, ICON_GREEN]),
        "4RedToBlack" => pick(&["●"], &["000000", "7A3B3B", "D26B6B", "E32020"]),
        "3Signs" => pick(&["◆", "▲", "●"], &[ICON_RED, ICON_YELLOW, ICON_GREEN]),
        "3Symbols" | "3Symbols2" => pick(&["✖", "!", "✔"], &[ICON_RED, ICON_YELLOW, ICON_GREEN]),
        "3Flags" => pick(&["⚑"], &[ICON_RED, ICON_YELLOW, ICON_GREEN]),
        "3Stars" => pick(&["☆", "★", "★"], &[ICON_GREY, "F2C46D", ICON_YELLOW]),
        "3Triangles" => pick(&["▼", "▬", "▲"], &[ICON_RED, ICON_YELLOW, ICON_GREEN]),
        "4Rating" => pick(&["▂", "▃", "▅", "▇"], &[ICON_DARK]),
        "5Rating" => pick(&["▁", "▂", "▄", "▆", "█"], &[ICON_DARK]),
        "5Quarters" => pick(&["○", "◔", "◑", "◕", "●"], &[ICON_DARK]),
        "5Boxes" => pick(&["□", "◰", "◧", "◪", "■"], &[ICON_DARK]),
        _ => pick(&["●"], if k == 3 { &[ICON_RED, ICON_YELLOW, ICON_GREEN] } else { &[ICON_RED, ICON_ORANGE, ICON_YELLOW, ICON_LIME, ICON_GREEN] }),
    }
}

/// The icon of a share of the range (0 to 1) when the rule has no points of its own.
pub fn icon_of(set: &str, t: f64) -> (&'static str, &'static str) {
    icon_level(set, icon_level_of(set, t))
}

/// Where the icon of a cell stands in its room, 0 at the left edge and 1 at the right. Beside a
/// value it is at the left; an icon that hides the value follows the alignment of the cell
pub fn icon_place(ck: &CondResolved, align: book::HAlign) -> f32 {
    match align {
        book::HAlign::Center if ck.hide_value => 0.5,
        book::HAlign::Right if ck.hide_value => 1.0,
        _ => 0.0,
    }
}

/// Pieces of an icon, each a polygon in a unit square (x to the right, y down, 0 to 1).
/// The screen paints them with paths and the paper puts them in the PDF, so a cell shows
/// the same icon in both. A glyph name is one of the glyphs `icon_level` returns.
pub fn icon_polys(glyph: &str) -> Vec<Vec<(f32, f32)>> {
    use std::f32::consts::PI;
    // A pie slice or disc of radius r around the centre, from angle a0 to a1 (turns, 0 at the top)
    let arc = |r0: f32, r1: f32, a0: f32, a1: f32| -> Vec<Vec<(f32, f32)>> {
        let n = (((a1 - a0).abs() * 48.0).ceil() as usize).max(2);
        (0..n)
            .map(|i| {
                let (s, e) = (a0 + (a1 - a0) * i as f32 / n as f32, a0 + (a1 - a0) * (i + 1) as f32 / n as f32);
                let p = |a: f32, r: f32| (0.5 + r * (2.0 * PI * a).sin(), 0.5 - r * (2.0 * PI * a).cos());
                if r0 <= 0.0 { vec![(0.5, 0.5), p(s, r1), p(e, r1)] } else { vec![p(s, r0), p(s, r1), p(e, r1), p(e, r0)] }
            })
            .collect()
    };
    let rect = |x0: f32, y0: f32, x1: f32, y1: f32| vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1)];
    // An arrow pointing in the direction of an angle (turns clockwise, 0 at the top)
    let arrow = |a: f32| -> Vec<Vec<(f32, f32)>> {
        let (s, c) = ((2.0 * PI * a).sin(), (2.0 * PI * a).cos());
        let up = [(0.5, 0.04), (0.88, 0.5), (0.64, 0.5), (0.64, 0.96), (0.36, 0.96), (0.36, 0.5), (0.12, 0.5)];
        vec![up.iter().map(|&(x, y)| {
            let (u, v) = (x - 0.5, y - 0.5);
            (0.5 + u * c - v * s, 0.5 + u * s + v * c)
        }).collect()]
    };
    match glyph {
        "↑" => arrow(0.0),
        "↗" => arrow(0.125),
        "→" => arrow(0.25),
        "↘" => arrow(0.375),
        "↓" => arrow(0.5),
        "●" => arc(0.0, 0.45, 0.0, 1.0),
        "○" => arc(0.33, 0.45, 0.0, 1.0),
        "◔" => [arc(0.33, 0.45, 0.0, 1.0), arc(0.0, 0.45, 0.0, 0.25)].concat(),
        "◑" => [arc(0.33, 0.45, 0.0, 1.0), arc(0.0, 0.45, 0.0, 0.5)].concat(),
        "◕" => [arc(0.33, 0.45, 0.0, 1.0), arc(0.0, 0.45, 0.0, 0.75)].concat(),
        "◆" => vec![vec![(0.5, 0.05), (0.95, 0.5), (0.5, 0.95), (0.05, 0.5)]],
        "▲" => vec![vec![(0.5, 0.1), (0.95, 0.88), (0.05, 0.88)]],
        "▼" => vec![vec![(0.05, 0.12), (0.95, 0.12), (0.5, 0.9)]],
        "▬" => vec![rect(0.05, 0.38, 0.95, 0.62)],
        "■" => vec![rect(0.1, 0.1, 0.9, 0.9)],
        "□" => vec![rect(0.1, 0.1, 0.9, 0.2), rect(0.1, 0.8, 0.9, 0.9), rect(0.1, 0.2, 0.2, 0.8), rect(0.8, 0.2, 0.9, 0.8)],
        "◰" => vec![rect(0.1, 0.1, 0.9, 0.2), rect(0.1, 0.8, 0.9, 0.9), rect(0.1, 0.2, 0.2, 0.8), rect(0.8, 0.2, 0.9, 0.8), rect(0.2, 0.2, 0.5, 0.5)],
        "◧" => vec![rect(0.1, 0.1, 0.9, 0.2), rect(0.1, 0.8, 0.9, 0.9), rect(0.1, 0.2, 0.2, 0.8), rect(0.8, 0.2, 0.9, 0.8), rect(0.2, 0.2, 0.5, 0.8)],
        "◪" => vec![rect(0.1, 0.1, 0.9, 0.2), rect(0.1, 0.8, 0.9, 0.9), rect(0.1, 0.2, 0.2, 0.8), rect(0.8, 0.2, 0.9, 0.8), rect(0.2, 0.2, 0.8, 0.5)],
        // Signal bars as Excel draws the rating sets: four bars of rising height, the first
        // `n` filled. A bar that is not filled shrinks to a stub (one colour per icon only).
        // 5Rating shows 0 to 4 bars, 4Rating 1 to 4.
        "▁" | "▂" | "▃" | "▄" | "▅" | "▆" | "▇" | "█" => {
            let n = match glyph { "▁" => 0, "▂" => 1, "▃" | "▄" => 2, "▅" | "▆" => 3, _ => 4 };
            let tops = [0.62, 0.45, 0.28, 0.08];
            (0..4)
                .map(|i| {
                    let x = 0.1 + 0.2 * i as f32;
                    rect(x, if i < n { tops[i] } else { 0.88 }, x + 0.15, 0.95)
                })
                .collect()
        }
        "✔" => vec![vec![(0.1, 0.55), (0.25, 0.4), (0.42, 0.6), (0.78, 0.15), (0.92, 0.3), (0.42, 0.88)]],
        "✖" => vec![
            vec![(0.15, 0.28), (0.28, 0.15), (0.85, 0.72), (0.72, 0.85)],
            vec![(0.72, 0.15), (0.85, 0.28), (0.28, 0.85), (0.15, 0.72)],
        ],
        "!" => vec![rect(0.42, 0.1, 0.58, 0.62), rect(0.42, 0.74, 0.58, 0.9)],
        "⚑" => vec![rect(0.2, 0.08, 0.28, 0.95), vec![(0.28, 0.1), (0.85, 0.3), (0.28, 0.55)]],
        "★" | "☆" => {
            let star: Vec<(f32, f32)> = (0..10)
                .map(|i| {
                    let r = if i % 2 == 0 { 0.48 } else { 0.2 };
                    let a = 2.0 * PI * i as f32 / 10.0;
                    (0.5 + r * a.sin(), 0.53 - r * a.cos())
                })
                .collect();
            if glyph == "★" {
                // a fan of triangles around the centre
                (0..10).map(|i| vec![(0.5, 0.53), star[i], star[(i + 1) % 10]]).collect()
            } else {
                // the outline as thin quads along each edge
                (0..10)
                    .map(|i| {
                        let (a, b) = (star[i], star[(i + 1) % 10]);
                        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                        let l = (dx * dx + dy * dy).sqrt().max(1e-6);
                        let (nx, ny) = (-dy / l * 0.03, dx / l * 0.03);
                        vec![(a.0 + nx, a.1 + ny), (b.0 + nx, b.1 + ny), (b.0 - nx, b.1 - ny), (a.0 - nx, a.1 - ny)]
                    })
                    .collect()
            }
        }
        _ => arc(0.0, 0.45, 0.0, 1.0),
    }
}

/// **The length of a data bar, as a share of the cell's width**, from its
/// place in the range (0 to 1). ECMA-376 Part 1, 18.3.1.28: minLength +
/// place × (maxLength − minLength), by default 10% and 90%. The screen and
/// the paper both draw with this
pub fn bar_share(t: f64) -> f64 {
    bar_share_in(t, None)
}

/// [`bar_share`] with the lengths of the rule (`minLength`, `maxLength`) when it has its own
pub fn bar_share_in(t: f64, lens: Option<(f64, f64)>) -> f64 {
    let (lo, hi) = lens.unwrap_or((0.1, 0.9));
    lo + (hi - lo) * t.clamp(0.0, 1.0)
}

/// How far in from the cell's left edge, top and bottom a data bar is
/// drawn, in points. ECMA-376 gives no measure, so this is Excel's
/// (16.0.20430, 2026-10-13). The screen and the paper both draw with this
pub const BAR_INSET_PT: f64 = 1.9;

/// Decides what conditional formatting does to this cell.
///
/// `prep` is the list of (rule, preparation) pairs made once before drawing.
/// [`CondRule::aux`] takes statistics over the range, so it is not made
/// again for each cell.
///
/// **The earlier rule wins** (`Sheet::cond` has the highest priority first): a later one gives only
/// what no earlier one has given, and nothing after a rule with `stopIfTrue` (ECMA-376 18.3.1.10).
/// A cell has one data bar and one icon at the most
pub fn resolve_cond(prep: &[(CondRule, CondAux)], p: Pos, v: &Value) -> CondResolved {
    let mut out = CondResolved::default();
    for (rule, aux) in prep {
        if rule.hits(p, v, aux) {
            let lk = &rule.look;
            if out.fill.is_none() && out.hatch.is_none() {
                (out.fill, out.hatch) = (lk.fill.clone(), lk.hatch.clone());
            }
            out.color = out.color.or_else(|| lk.color.clone());
            out.bold = out.bold.or(lk.bold);
            out.italic = out.italic.or(lk.italic);
            out.underline = out.underline.or(lk.underline);
            out.strike = out.strike.or(lk.strike);
            out.edges = std::array::from_fn(|i| out.edges[i].or(lk.edges[i]));
            out.number_format = out.number_format.or_else(|| lk.number_format.clone());
            if lk.opts.stop {
                break;
            }
        }
        // Bars, scales and icons measure the value: `hits` is false for them
        if let Some(t) = rule.scalar(p, v, aux) {
            match rule.kind.visual().unwrap_or(&rule.kind) {
                CondKind::Bar(_) if out.bar.is_some() => {}
                CondKind::Bar(c) => {
                    out.bar = Some((t, c.clone()));
                    let o = &rule.look.opts;
                    out.bar_lens = (o.min_len.is_some() || o.max_len.is_some()).then(|| o.bar_lens());
                    out.hide_value |= o.hide_value;
                    out.bar_solid = o.bar.as_ref().is_some_and(|b| b.solid);
                }
                CondKind::Scale(..) if out.hatch.is_none() => out.fill = out.fill.or_else(|| rule.scale_color(t)),
                CondKind::Scale(..) => {}
                CondKind::Icons(_) if out.icon.is_some() => {}
                CondKind::Icons(name) => {
                    // A reversed set puts the icons in the opposite order (reverse="1").
                    // A rule with points of its own hands on the level as a place between 0
                    // and 1 (level / (levels - 1)); one without them hands on the share
                    let o = &rule.look.opts;
                    let k = match &rule.kind {
                        CondKind::Graded(_, vos) => vos.len().max(2),
                        _ => CondKind::icon_count(name) as usize,
                    };
                    let level = match &rule.kind {
                        CondKind::Graded(..) => (t * (k - 1) as f64).round() as usize,
                        _ => icon_level_of(name, t),
                    };
                    let last = CondKind::icon_count(name) as usize - 1;
                    let level = level.min(last);
                    // An icon of one's own, or none, for each level
                    out.icon = match o.icons.get(level) {
                        Some((set, _)) if set == "NoIcons" => None,
                        Some((set, i)) => Some(icon_level(set, *i as usize)),
                        None => Some(icon_level(name, if o.reverse { last - level } else { level })),
                    };
                    out.hide_value |= o.hide_value;
                }
                _ => {}
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use book::{Cell, CondLook, CondOp, Sheet};

    fn sheet_with(vals: &[(u32, f64)]) -> Sheet {
        let mut s = Sheet::default();
        for (r, x) in vals {
            s.set(Pos::new(*r, 0), Cell { value: Value::Number(*x), ..Default::default() });
        }
        s
    }

    fn prep(s: &Sheet, rules: Vec<CondRule>) -> Vec<(CondRule, CondAux)> {
        rules.into_iter().map(|r| { let a = r.aux(s); (r, a) }).collect()
    }

    fn rule(kind: CondKind, look: CondLook) -> CondRule {
        CondRule { range: (Pos::new(0, 0), Pos::new(5, 0)), kind, look }
    }

    #[test]
    fn fill_and_font_colour_apply() {
        let s = sheet_with(&[(0, 5.0), (1, 50.0)]);
        let p = prep(&s, vec![rule(
            CondKind::Cmp(CondOp::Gt, 10.0),
            CondLook { fill: Some("FF0000".into()), color: Some("FFFFFF".into()), ..Default::default() },
        )]);
        assert_eq!(resolve_cond(&p, Pos::new(0, 0), &Value::Number(5.0)).fill, None, "当たらない値に塗りが付いた");
        let hit = resolve_cond(&p, Pos::new(1, 0), &Value::Number(50.0));
        assert_eq!(hit.fill.as_deref(), Some("FF0000"));
        assert_eq!(hit.color.as_deref(), Some("FFFFFF"));
    }

    #[test]
    fn untouched_decoration_stays_as_it_was() {
        // look が bold を持たない規則に当たっても、bold は None のまま。
        // ここが Some(false) になると、元から太字のセルが細くなる
        let s = sheet_with(&[(0, 50.0)]);
        let p = prep(&s, vec![rule(
            CondKind::Cmp(CondOp::Gt, 10.0),
            CondLook { fill: Some("FF0000".into()), ..Default::default() },
        )]);
        assert_eq!(resolve_cond(&p, Pos::new(0, 0), &Value::Number(50.0)).bold, None);
    }

    /// The line of a rule comes before that of the cell beside it, also when the rule takes it away
    #[test]
    fn the_edges_of_a_rule_reach_the_cells_beside_it() {
        use book::{BStyle, Borders, Edge};
        let red = Edge::line(BStyle::Thin, Some(0xC00000));
        let grey = Edge::line(BStyle::Thin, Some(0x808080));
        for (rule, want) in [(red, red), (Edge::OFF, Edge::OFF)] {
            let look = CondLook { edges: [None, None, Some(rule), Some(rule)], ..Default::default() };
            let cond = [(CondRule { range: (Pos::new(0, 1), Pos::new(0, 1)), kind: CondKind::Cmp(CondOp::Gt, 0.0), look }, CondAux::default())];
            let value = |_| Value::Number(1.0);
            for (col, k) in [(0, 3), (2, 2)] {
                let p = Pos::new(0, col);
                let mut b = Borders { left: grey, right: grey, top: grey, bottom: grey, ..Borders::NONE };
                let ck = resolve_cond(&cond, p, &value(p));
                ck.dress_shared(&cond, p, value, &mut b);
                let got = [b.top, b.bottom, b.left, b.right];
                for (i, e) in got.into_iter().enumerate() {
                    assert_eq!(e, if i == k { want } else { grey }, "{col} {i}");
                }
            }
        }
    }

    #[test]
    fn the_earlier_rule_wins_and_can_stop_the_others() {
        let s = sheet_with(&[(0, 50.0)]);
        let look = |fill: &str, stop| CondLook { fill: Some(fill.into()), opts: book::CondOpts { stop, ..Default::default() }, ..Default::default() };
        let bold = CondLook { bold: Some(true), fill: Some("00FF00".into()), ..Default::default() };
        for stop in [false, true] {
            let p = prep(&s, vec![
                rule(CondKind::Cmp(CondOp::Gt, 10.0), look("FF0000", stop)),
                rule(CondKind::Cmp(CondOp::Gt, 20.0), bold.clone()),
            ]);
            let got = resolve_cond(&p, Pos::new(0, 0), &Value::Number(50.0));
            assert_eq!((got.fill.as_deref(), got.bold), (Some("FF0000"), (!stop).then_some(true)));
        }
    }

    #[test]
    fn a_rule_that_misses_does_not_clear_the_earlier_answer() {
        let s = sheet_with(&[(0, 15.0)]);
        let p = prep(&s, vec![
            rule(CondKind::Cmp(CondOp::Gt, 10.0), CondLook { fill: Some("FF0000".into()), ..Default::default() }),
            rule(CondKind::Cmp(CondOp::Gt, 20.0), CondLook { fill: Some("00FF00".into()), ..Default::default() }),
        ]);
        assert_eq!(resolve_cond(&p, Pos::new(0, 0), &Value::Number(15.0)).fill.as_deref(), Some("FF0000"));
    }

    #[test]
    fn a_data_bar_is_the_position_within_the_range() {
        let s = sheet_with(&[(0, 0.0), (1, 5.0), (2, 10.0)]);
        let p = prep(&s, vec![rule(CondKind::Bar("638EC6".into()), CondLook::default())]);
        let (t, c) = resolve_cond(&p, Pos::new(1, 0), &Value::Number(5.0)).bar.expect("棒が出ない");
        assert!((t - 0.5).abs() < 1e-9, "真ん中の値が {t}");
        assert_eq!(c, "638EC6");
        assert_eq!(resolve_cond(&p, Pos::new(2, 0), &Value::Number(10.0)).bar.unwrap().0, 1.0);
    }

    #[test]
    fn a_colour_scale_comes_back_as_a_fill() {
        // 描く側から見れば「このセルの塗り」— バーと違って別の欄にしない
        let s = sheet_with(&[(0, 0.0), (1, 10.0)]);
        let p = prep(&s, vec![rule(
            CondKind::Scale("FF0000".into(), None, "00FF00".into()),
            CondLook::default(),
        )]);
        assert!(resolve_cond(&p, Pos::new(0, 0), &Value::Number(0.0)).fill.is_some());
        assert!(resolve_cond(&p, Pos::new(0, 0), &Value::Number(0.0)).bar.is_none());
    }

    #[test]
    fn an_icon_set_with_its_own_points_picks_the_icon_by_them() {
        use book::{CondVo, CondVoKind as K};
        let s = sheet_with(&[(0, 0.0), (1, 40.0), (2, 60.0), (3, 100.0)]);
        // The middle icon from 50, the top icon from 90
        let k = CondKind::Icons("3Arrows".into())
            .with_vos(vec![CondVo::new(K::Num, "0"), CondVo::new(K::Num, "50"), CondVo::new(K::Num, "90")]);
        let p = prep(&s, vec![rule(k, CondLook::default())]);
        let at = |r: u32, x: f64| resolve_cond(&p, Pos::new(r, 0), &Value::Number(x)).icon.unwrap().0;
        assert_eq!(at(0, 0.0), "↓");
        assert_eq!(at(1, 40.0), "↓");
        assert_eq!(at(2, 60.0), "→");
        assert_eq!(at(3, 100.0), "↑");
        // A point with gte="0" needs a greater value
        let mut strict = CondVo::new(K::Num, "60");
        strict.gte = false;
        let k = CondKind::Icons("3Arrows".into()).with_vos(vec![CondVo::new(K::Num, "0"), strict, CondVo::new(K::Num, "90")]);
        let p = prep(&s, vec![rule(k, CondLook::default())]);
        assert_eq!(resolve_cond(&p, Pos::new(2, 0), &Value::Number(60.0)).icon.unwrap().0, "↓");
    }

    #[test]
    fn a_reversed_icon_set_and_the_options_of_a_bar_change_what_is_drawn() {
        let s = sheet_with(&[(0, 0.0), (1, 5.0), (2, 10.0)]);
        let opts = book::CondOpts { reverse: true, hide_value: true, ..Default::default() };
        let look = CondLook { opts, ..Default::default() };
        let p = prep(&s, vec![rule(CondKind::Icons("3Arrows".into()), look)]);
        let low = resolve_cond(&p, Pos::new(0, 0), &Value::Number(0.0));
        let high = resolve_cond(&p, Pos::new(2, 0), &Value::Number(10.0));
        assert_eq!((low.icon.unwrap().0, high.icon.unwrap().0), ("↑", "↓"));
        assert!(low.hide_value);
        // A bar with its own lengths hands them on; the plain one has none
        let opts = book::CondOpts { min_len: Some(0), max_len: Some(100), ..Default::default() };
        let p = prep(&s, vec![rule(CondKind::Bar("638EC6".into()), CondLook { opts, ..Default::default() })]);
        let r = resolve_cond(&p, Pos::new(0, 0), &Value::Number(0.0));
        assert_eq!(bar_share_in(0.0, r.bar_lens), 0.0);
        assert_eq!(bar_share_in(1.0, r.bar_lens), 1.0);
        let p = prep(&s, vec![rule(CondKind::Bar("638EC6".into()), CondLook::default())]);
        let r = resolve_cond(&p, Pos::new(0, 0), &Value::Number(0.0));
        assert!(r.bar_lens.is_none() && !r.hide_value);
    }

    #[test]
    fn icon_sets_have_as_many_levels_as_icons() {
        let s = sheet_with(&[(0, 0.0), (1, 25.0), (2, 45.0), (3, 65.0), (4, 85.0), (5, 100.0)]);
        // 5Arrows: the points are 0, 20, 40, 60, 80 per cent of the range 0 to 100
        let p = prep(&s, vec![rule(CondKind::Icons("5Arrows".into()), CondLook::default())]);
        let at = |r: u32, x: f64| resolve_cond(&p, Pos::new(r, 0), &Value::Number(x)).icon.unwrap();
        let glyphs: Vec<&str> = [(0, 0.0), (1, 25.0), (2, 45.0), (3, 65.0), (4, 85.0)].iter().map(|(r, x)| at(*r, *x).0).collect();
        assert_eq!(glyphs, vec!["↓", "↘", "→", "↗", "↑"]);
        assert_eq!(at(5, 100.0).0, "↑");
        // Every level has a colour of its own
        let colours: std::collections::HashSet<&str> = (0..5).map(|l| icon_level("5Arrows", l).1).collect();
        assert_eq!(colours.len(), 5);
        // 4 icons divide the range into quarters: 0, 25, 50, 75
        assert_eq!(icon_level_of("4Arrows", 0.24), 0);
        assert_eq!(icon_level_of("4Arrows", 0.25), 1);
        assert_eq!(icon_level_of("4Arrows", 0.75), 3);
        // 3 icons keep Excel's 33 and 67
        assert_eq!((icon_level_of("3Arrows", 0.329), icon_level_of("3Arrows", 0.33), icon_level_of("3Arrows", 0.67)), (0, 1, 2));
        // 5 quarters grow from empty to full
        assert_eq!((icon_level("5Quarters", 0).0, icon_level("5Quarters", 4).0), ("○", "●"));
        // The traffic lights of 4 icons start with black
        assert_eq!(icon_level("4TrafficLights", 0).1, "000000");
    }

    #[test]
    fn five_icons_with_points_of_their_own_and_reversed() {
        use book::{CondVo, CondVoKind as K};
        let s = sheet_with(&[(0, 0.0), (1, 15.0), (2, 45.0), (3, 70.0), (4, 100.0)]);
        let vos = ["0", "10", "40", "70", "90"].iter().map(|v| CondVo::new(K::Num, v)).collect::<Vec<_>>();
        let k = CondKind::Icons("5Arrows".into()).with_vos(vos);
        let p = prep(&s, vec![rule(k.clone(), CondLook::default())]);
        let g: Vec<&str> = [0.0, 15.0, 45.0, 70.0, 100.0].iter().enumerate()
            .map(|(r, x)| resolve_cond(&p, Pos::new(r as u32, 0), &Value::Number(*x)).icon.unwrap().0).collect();
        assert_eq!(g, vec!["↓", "↘", "→", "↗", "↑"]);
        let opts = book::CondOpts { reverse: true, ..Default::default() };
        let p = prep(&s, vec![rule(k, CondLook { opts, ..Default::default() })]);
        assert_eq!(resolve_cond(&p, Pos::new(0, 0), &Value::Number(0.0)).icon.unwrap().0, "↑");
        assert_eq!(resolve_cond(&p, Pos::new(4, 0), &Value::Number(100.0)).icon.unwrap().0, "↓");
    }

    #[test]
    fn icon_sets_have_three_levels() {
        let s = sheet_with(&[(0, 0.0), (1, 5.0), (2, 10.0)]);
        let p = prep(&s, vec![rule(CondKind::Icons("3Arrows".into()), CondLook::default())]);
        assert_eq!(resolve_cond(&p, Pos::new(0, 0), &Value::Number(0.0)).icon.unwrap().0, "↓");
        assert_eq!(resolve_cond(&p, Pos::new(1, 0), &Value::Number(5.0)).icon.unwrap().0, "→");
        assert_eq!(resolve_cond(&p, Pos::new(2, 0), &Value::Number(10.0)).icon.unwrap().0, "↑");
        // 矢印でないセットは信号の丸。**色は3段で違う**
        let p2 = prep(&s, vec![rule(CondKind::Icons("3TrafficLights1".into()), CondLook::default())]);
        let lo = resolve_cond(&p2, Pos::new(0, 0), &Value::Number(0.0)).icon.unwrap();
        let hi = resolve_cond(&p2, Pos::new(2, 0), &Value::Number(10.0)).icon.unwrap();
        assert_eq!((lo.0, hi.0), ("●", "●"));
        assert_ne!(lo.1, hi.1);
    }

    #[test]
    fn outside_the_range_returns_nothing() {
        let s = sheet_with(&[(0, 50.0)]);
        let p = prep(&s, vec![rule(
            CondKind::Cmp(CondOp::Gt, 10.0),
            CondLook { fill: Some("FF0000".into()), ..Default::default() },
        )]);
        // 規則の範囲は A1:A4 — B1 は外
        assert_eq!(resolve_cond(&p, Pos::new(0, 1), &Value::Number(50.0)), CondResolved::default());
    }

    #[test]
    fn a_bar_with_its_own_points_measures_from_them() {
        use book::{CondVo, CondVoKind as K};
        let s = sheet_with(&[(0, 0.0), (1, 50.0), (2, 100.0), (3, 200.0)]);
        // From the number 0 to 50 percent of the way between the lowest and highest value (100)
        let k = CondKind::Bar("638EC6".into()).with_vos(vec![CondVo::new(K::Num, "0"), CondVo::new(K::Percent, "50")]);
        let p = prep(&s, vec![rule(k, CondLook::default())]);
        let t = |r: u32, v: f64| resolve_cond(&p, Pos::new(r, 0), &Value::Number(v)).bar.map(|b| b.0).unwrap();
        assert!((t(0, 0.0) - 0.0).abs() < 1e-9);
        assert!((t(1, 50.0) - 0.5).abs() < 1e-9);
        assert!((t(3, 200.0) - 1.0).abs() < 1e-9, "past the last point the bar is full");
    }
}

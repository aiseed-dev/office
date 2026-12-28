//! The axes: their scale, grid lines, tick marks, labels and titles.
use super::cartesian::{PairScale, Plot};
use super::layout::{style, Style, MID_TO_BASE};
use super::*;

/// The colour and width (pt) of a line of an axis or a grid when the file gives none.
/// Measured in the PDFs of Excel (Excel 16, 2026-12-28)
pub(super) const AXIS_COLOR: &str = "868686";
pub(super) const AXIS_W: f32 = 0.75;

/// Length of a tick mark in pt, measured in the PDFs of Excel (Excel 16, 2026-12-28)
const TICK: f32 = 3.5;

/// The room between a value label and the plot area, as a share of the size of its text
pub(super) const VALUE_GAP: f32 = 0.93;

/// The style of the labels of an axis
pub(super) fn axis_style(p: &Parsed, a: &Axis) -> Style {
    style(p, &a.look, layout::TEXT_PT)
}

/// The number format to use for `code`. A chart writes the short date of the system (the
/// built-in format 14, ECMA-376 18.8.30) as `m/d/yyyy`. Excel in Japanese shows it as
/// year/month/day (Excel 16, 2026-12-28)
pub(super) fn local_code(code: Option<String>) -> Option<String> {
    code.map(|c| if c == "m/d/yyyy" { "yyyy/m/d".into() } else { c })
}

/// The least and greatest value of an axis and the distance between its major ticks.
///
/// ECMA-376 leaves the automatic scale to the program. These rules give the numbers of the
/// axes in the PDFs of Excel (Excel 16, 2026-12-28): an end that is not fixed leaves 5% of the
/// range free beyond the data, the step is 1, 2 or 5 times a power of ten, there are at
/// most ten steps, and a step is at least `gap` long on an axis of length `len`.
pub(super) fn scale(lo: f64, hi: f64, a: &Axis, len: f32, gap: f32) -> (f64, f64, f64) {
    let span = if hi > lo { hi - lo } else { 1.0 };
    let top = a.max.unwrap_or(if hi > lo { hi + if hi > 0.0 { 0.05 * span } else { 0.0 } } else { lo + 1.0 });
    let bottom = a.min.unwrap_or(if lo < 0.0 { lo - 0.05 * span } else { lo });
    let top = if top > bottom { top } else { bottom + 1.0 };
    let most = ((len / gap.max(1.0)).floor() as i64).clamp(1, 10);
    let steps = |s: f64| (top / s - 1e-9).ceil() as i64 - (bottom / s + 1e-9).floor() as i64;
    let step = a.major_unit.filter(|u| *u > 0.0 && (top - bottom) / *u <= 1000.0).unwrap_or_else(|| {
        let mag = 10f64.powf(((top - bottom) / 10.0).log10().floor());
        [1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0]
            .iter()
            .map(|m| m * mag)
            .find(|s| steps(*s) <= most)
            .unwrap_or(mag * 100.0)
    });
    let d0 = a.min.unwrap_or((bottom / step + 1e-9).floor() * step);
    let d1 = a.max.unwrap_or((top / step - 1e-9).ceil() * step);
    (d0, if d1 > d0 { d1 } else { d0 + 1.0 }, step)
}

/// How the labels of the categories stand
#[derive(Clone, Copy, Debug)]
pub(super) struct LabelRun {
    /// Degrees clockwise
    pub(super) rot: f32,
    /// Every `every`-th label is shown
    pub(super) every: usize,
}

/// The turn and the skip of category labels in slots of `slot` px along a horizontal axis.
/// The file gives both (`a:bodyPr@rot`, `c:tickLblSkip` 21.2.2.208). When it gives none,
/// labels that do not fit side by side are turned by -45 degrees, and labels that still do not
/// fit are left out
pub(super) fn label_run(a: &Axis, st: &Style, widest: f32, slot: f32) -> LabelRun {
    let fits = widest + 4.0 <= slot * a.tick_lbl_skip.unwrap_or(1) as f32;
    let rot = a.rot.unwrap_or(if fits { 0.0 } else { -45.0 });
    let need = if rot.abs() < 1.0 { widest + 4.0 } else { st.line() * 1.1 / rot.abs().to_radians().sin() };
    let every = a.tick_lbl_skip.unwrap_or_else(|| (need / slot.max(0.1)).ceil() as usize).max(1);
    LabelRun { rot, every }
}

/// The height that labels of a horizontal axis take below it, in px
pub(super) fn label_height(st: &Style, widest: f32, rot: f32) -> f32 {
    if rot.abs() < 1.0 {
        // The baseline is 8 pt and 1.1 times the size below the axis
        8.0 * PX_PER_PT + 1.3 * st.px()
    } else {
        let a = rot.abs().to_radians();
        4.0 * PX_PER_PT + widest * a.sin() + st.px() * a.cos()
    }
}

/// A label below a horizontal axis at `y`, for the tick or the category at `x`
pub(super) fn label_below(out: &mut Vec<SheetShape>, st: &Style, t: &str, x: f32, y: f32, rot: f32) {
    if rot.abs() < 1.0 {
        let base = y + 8.0 * PX_PER_PT + 1.1 * st.px();
        out.push(st.label(t, x, base, book::HAlign::Center));
        return;
    }
    // The end of the text that is near the axis stays under the tick
    let (w, a) = (st.width(t) * 1.05 + st.px() * 0.4, rot.to_radians());
    let near = (x, y + 4.0 * PX_PER_PT + 0.5 * st.px());
    let (dir, align) = if rot < 0.0 { (-1.0, book::HAlign::Right) } else { (1.0, book::HAlign::Left) };
    let (cx, cy) = (near.0 + dir * a.cos() * w / 2.0, near.1 + dir * a.sin() * w / 2.0);
    out.push(st.turned(t, cx, cy, rot, align));
}

/// The tick mark at `at` across a line that runs along x (`level`) or along y. `out_sign` is
/// the direction away from the plot area (`c:majorTickMark`, 21.2.3.48)
fn tick(out: &mut Vec<SheetShape>, a: &Axis, kind: Option<&str>, at: (f32, f32), level: bool, out_sign: f32, len: f32) {
    let len = len * PX_PER_PT;
    let (from, to) = match kind {
        Some("out") => (0.0, out_sign * len),
        Some("in") => (0.0, -out_sign * len),
        Some("cross") => (-len, len),
        _ => return,
    };
    let (color, w) = a.line_look();
    out.push(if level {
        seg(at.0, at.1 + from, at.0, at.1 + to, color, w)
    } else {
        seg(at.0 + from, at.1, at.0 + to, at.1, color, w)
    });
}

impl Axis {
    /// The colour and width of the line of the axis
    pub(super) fn line_look(&self) -> (&str, f32) {
        (self.line_color.as_deref().unwrap_or(AXIS_COLOR), self.line_w.unwrap_or(AXIS_W))
    }

    /// A major grid line from (`x0`, `y0`) to (`x1`, `y1`), if the file asks for one
    pub(super) fn grid_line(&self, out: &mut Vec<SheetShape>, x0: f32, y0: f32, x1: f32, y1: f32) {
        if !self.grid {
            return;
        }
        let color = self.grid_color.as_deref().unwrap_or(AXIS_COLOR);
        let mut s = seg(x0, y0, x1, y1, color, self.grid_w.unwrap_or(AXIS_W));
        s.alpha = self.grid_alpha.unwrap_or(1.0);
        if s.alpha > 0.0 {
            out.push(s);
        }
    }
}

impl Plot<'_> {
    /// The grid lines, the line, the tick marks and the labels of a value axis
    pub(super) fn value_axis(&self, q: usize, out: &mut Vec<SheetShape>) {
        let (va, s) = (self.p.val_axis(q), &self.sc[q]);
        let (r, far) = (self.rect, self.far[q]);
        let st = axis_style(self.p, va);
        for v in &s.ticks {
            let c = self.at_value(q, *v);
            if self.horiz {
                va.grid_line(out, c, r.t, c, r.b);
            } else {
                va.grid_line(out, r.l, c, r.r, c);
            }
        }
        if va.deleted {
            return;
        }
        // The side of the axis, and the direction away from the plot
        let (side, sign) = match (self.horiz, far) {
            (false, false) => (r.l, -1.0),
            (false, true) => (r.r, 1.0),
            (true, false) => (r.b, 1.0),
            (true, true) => (r.t, -1.0),
        };
        if va.line {
            let (color, w) = va.line_look();
            out.push(if self.horiz { seg(r.l, side, r.r, side, color, w) } else { seg(side, r.t, side, r.b, color, w) });
        }
        let minor = s.step / 5.0;
        let count = if va.minor_tick.as_deref().is_some_and(|t| t != "none") { ((s.d1 - s.d0) / minor + 1e-6).clamp(0.0, 1000.0) as usize + 1 } else { 0 };
        for i in 0..count {
            let v = s.d0 + i as f64 * minor;
            let c = self.at_value(q, v);
            let at = if self.horiz { (c, side) } else { (side, c) };
            tick(out, va, va.minor_tick.as_deref(), at, self.horiz, sign, TICK * 0.6);
        }
        for (v, txt) in s.ticks.iter().zip(&s.tick_text) {
            let c = self.at_value(q, *v);
            let at = if self.horiz { (c, side) } else { (side, c) };
            tick(out, va, va.major_tick.as_deref(), at, self.horiz, sign, TICK);
            if va.tick_lbl_pos.as_deref() == Some("none") {
                continue;
            }
            let (gap, base) = (VALUE_GAP * st.px(), c + MID_TO_BASE * st.px());
            out.push(match (self.horiz, far) {
                (false, false) => st.label(txt, r.l - gap, base, book::HAlign::Right),
                (false, true) => st.label(txt, r.r + gap, base, book::HAlign::Left),
                (true, false) => st.label(txt, c, r.b + 1.75 * st.px(), book::HAlign::Center),
                (true, true) => st.label(txt, c, r.t - 0.8 * st.px(), book::HAlign::Center),
            });
        }
    }

    /// The line of the category axis stands where the value is zero
    fn cross_at(&self, q: usize) -> f32 {
        self.at_value(q, self.sc[q].base())
    }

    /// The boundaries of the category slots, or the points when the categories stand on the
    /// tick marks, as shares of the length
    fn cat_marks(&self, q: usize) -> Vec<f32> {
        let s = &self.sc[q];
        let n = if s.between { s.n } else { s.n.saturating_sub(1) };
        (0..=n).map(|i| if n == 0 { 0.5 } else { i as f32 / n as f32 }).collect()
    }

    /// The grid lines, the line and the tick marks of the category axis
    pub(super) fn category_line(&self, q: usize, out: &mut Vec<SheetShape>) {
        let (ca, s, r) = (self.p.cat_axis(q), &self.sc[q], self.rect);
        let marks: Vec<f32> = if s.dates { self.date_marks(s, ca.major_unit, &ca.major_time) } else { self.cat_marks(q) };
        for t in &marks {
            if self.horiz {
                let y = r.b - t * r.h();
                ca.grid_line(out, r.l, y, r.r, y);
            } else {
                let x = r.l + t * r.w();
                ca.grid_line(out, x, r.t, x, r.b);
            }
        }
        if ca.deleted {
            return;
        }
        let at = self.cross_at(q);
        if ca.line {
            let (color, w) = ca.line_look();
            out.push(if self.horiz { seg(at, r.t, at, r.b, color, w) } else { seg(r.l, at, r.r, at, color, w) });
        }
        let minor: Vec<f32> = if s.dates && ca.minor_unit.is_some() {
            self.date_marks(s, ca.minor_unit, &ca.minor_time)
        } else {
            Vec::new()
        };
        for (list, kind, len) in [(&minor, ca.minor_tick.as_deref(), TICK * 0.6), (&marks, ca.major_tick.as_deref(), TICK)] {
            for t in list {
                if self.horiz {
                    tick(out, ca, kind, (at, r.b - t * r.h()), false, -1.0, len);
                } else {
                    tick(out, ca, kind, (r.l + t * r.w(), at), true, 1.0, len);
                }
            }
        }
    }

    /// Where the labels of the category axis start: next to the axis, or at the low or high
    /// side of the plot area (`c:tickLblPos`, 21.2.3.47)
    fn label_edge(&self, q: usize) -> f32 {
        match self.p.cat_axis(q).tick_lbl_pos.as_deref() {
            Some("low") => if self.horiz { self.rect.l } else { self.rect.b },
            Some("high") => if self.horiz { self.rect.r } else { self.rect.t },
            _ => self.cross_at(q),
        }
    }

    pub(super) fn category_labels(&self, q: usize, out: &mut Vec<SheetShape>) {
        let (ca, s) = (self.p.cat_axis(q), &self.sc[q]);
        if ca.deleted || ca.tick_lbl_pos.as_deref() == Some("none") {
            return;
        }
        let st = axis_style(self.p, ca);
        let edge = self.label_edge(q);
        if !self.horiz && s.dates {
            return self.date_labels(q, edge, &st, out);
        }
        let wide = s.cat_labels.iter().map(|t| st.width(t)).fold(0.0, f32::max);
        if self.horiz {
            let slot = self.rect.h() / s.n as f32;
            let every = ca.tick_lbl_skip.unwrap_or_else(|| (st.line() * 0.8 / slot).ceil() as usize).max(1);
            for (i, t) in s.cat_labels.iter().enumerate().step_by(every) {
                let y = self.at_slot(q, i as f32 + 0.5) + MID_TO_BASE * st.px();
                out.push(st.label(t, edge - 0.95 * st.px(), y, book::HAlign::Right));
            }
            return;
        }
        let slot = self.rect.w() / if s.between { s.n } else { s.n.saturating_sub(1).max(1) } as f32;
        let run = label_run(ca, &st, wide, slot);
        for (i, t) in s.cat_labels.iter().enumerate().step_by(run.every) {
            label_below(out, &st, t, self.x_of(q, i), edge, run.rot);
        }
    }

    /// The dates of the labels or tick marks of a date axis, every `unit` days, months or
    /// years (`c:majorUnit`, `c:majorTimeUnit` 21.2.2.102). Without a unit: about six labels
    fn date_values(&self, s: &PairScale, unit: Option<f64>, time: &Option<String>) -> Vec<f64> {
        let unit = match unit.filter(|u| (1.0..1e6).contains(u)) {
            Some(u) => u,
            None => {
                let want = (s.c1 - s.c0) / 6.0;
                [1.0, 7.0, 14.0, 30.0, 61.0, 91.0, 182.0, 365.0, 730.0, 1826.0, 3652.0]
                    .iter().copied().find(|u| *u >= want).unwrap_or(3652.0)
            }
        };
        let months = match time.as_deref() {
            Some("months") => unit as i64,
            Some("years") => unit as i64 * 12,
            _ => 0,
        };
        let (y, m, d) = book::series::ymd_of(s.c0 as i64, false);
        let mut out = Vec::new();
        for k in 0..400 {
            let v = if months > 0 {
                let at = y * 12 + m - 1 + k * months;
                book::series::serial_of(at.div_euclid(12), at.rem_euclid(12) + 1, d, false) as f64
            } else {
                s.c0 + k as f64 * unit
            };
            if v > s.c1 + 1e-9 {
                break;
            }
            out.push(v);
        }
        out
    }

    /// The places of the tick marks of a date axis, as shares of the length
    fn date_marks(&self, s: &PairScale, unit: Option<f64>, time: &Option<String>) -> Vec<f32> {
        let days = (s.c1 - s.c0).max(1.0) + if s.between { 1.0 } else { 0.0 };
        self.date_values(s, unit, time).iter().map(|v| ((v - s.c0) / days) as f32).collect()
    }

    fn date_labels(&self, q: usize, edge: f32, st: &Style, out: &mut Vec<SheetShape>) {
        let (ca, s) = (self.p.cat_axis(q), &self.sc[q]);
        let values = self.date_values(s, ca.major_unit, &ca.major_time);
        let texts: Vec<String> = values.iter().map(|v| fmt_num(*v, s.cat_code.as_deref())).collect();
        let wide = texts.iter().map(|t| st.width(t)).fold(0.0, f32::max);
        let run = label_run(ca, st, wide, self.rect.w() / values.len().max(1) as f32);
        for (v, t) in values.iter().zip(&texts).step_by(run.every) {
            label_below(out, st, t, self.x_of_date(s, *v), edge, run.rot);
        }
    }
}

//! Draws line, area and bar charts: a category axis and a value axis, and a second pair of
//! axes when some groups sit on the secondary value axis.
use super::*;

pub(super) fn draw_cartesian(p: &Parsed, out: &mut Vec<SheetShape>, w: f32, h: f32) {
    let Some((plot, legend)) = Plot::new(p, w, h) else { return };
    draw_title(p, out, w);
    for q in 0..p.pairs.len() {
        plot.value_axis(q, out);
    }
    if let Some(q) = plot.cat_q {
        plot.category_line(q, out);
        plot.category_labels(q, out);
    }
    for kind in [Kind::Area, Kind::Bar, Kind::Line] {
        for k in (0..p.series.len()).filter(|&k| p.group_of(k).kind == kind) {
            match kind {
                Kind::Area => plot.area(k, out),
                Kind::Bar => plot.bars(k, out),
                _ => plot.line(k, out),
            }
            if kind != Kind::Area {
                plot.error_bars(k, out);
            }
        }
    }
    for k in 0..p.series.len() {
        plot.data_labels(k, out);
    }
    draw_legend(out, p, &legend.names, &legend.colors, &legend.layout, w, h, (plot.top + plot.bottom) / 2.0);
}

impl Parsed {
    fn group_of(&self, k: usize) -> &Group {
        &self.groups[self.series[k].group]
    }

    /// The category axis and the value axis of pair `q`
    fn cat_axis(&self, q: usize) -> &Axis {
        &self.axes[self.pairs[q].cat]
    }

    fn val_axis(&self, q: usize) -> &Axis {
        &self.axes[self.pairs[q].val]
    }
}

fn axis_pt(a: &Axis) -> f32 {
    a.pt.unwrap_or(9.0)
}

fn line_height(pt: f32) -> f32 {
    pt * PX_PER_PT * 1.4
}

fn widest(texts: &[String], pt: f32) -> f32 {
    texts.iter().map(|s| text_w(s, pt)).fold(0.0, f32::max)
}

/// The values of the series, and where they stand when they are stacked
struct Values {
    /// The number of categories of each pair of axes
    n: Vec<usize>,
    vals: Vec<Vec<Option<f64>>>,
    /// (lower, upper) of each series at each category
    bands: Vec<Vec<(f64, f64)>>,
}

impl Values {
    fn new(p: &Parsed) -> Option<Values> {
        let pair_of = |k: usize| p.group_of(k).pair;
        let n: Vec<usize> = (0..p.pairs.len())
            .map(|q| (0..p.series.len()).filter(|&k| pair_of(k) == q).map(|k| p.series[k].val.num().len()).max().unwrap_or(0))
            .collect();
        if n.iter().all(|&n| n == 0) {
            return None;
        }
        let n: Vec<usize> = n.into_iter().map(|n| n.max(1)).collect();
        let vals: Vec<Vec<Option<f64>>> = p
            .series
            .iter()
            .enumerate()
            .map(|(k, s)| {
                let mut v = s.val.num();
                v.resize(n[pair_of(k)], None);
                v
            })
            .collect();
        let bands = vals.iter().map(|v| v.iter().map(|x| (0.0, x.unwrap_or(0.0))).collect()).collect();
        let mut v = Values { n, vals, bands };
        for (gi, g) in p.groups.iter().enumerate().filter(|(_, g)| g.stacked()) {
            let ks: Vec<usize> = (0..p.series.len()).filter(|&k| p.series[k].group == gi).collect();
            v.stack(g, &ks);
        }
        Some(v)
    }

    /// Stacks the series `ks` of a group
    fn stack(&mut self, g: &Group, ks: &[usize]) {
        for i in 0..ks.first().map_or(0, |&k| self.vals[k].len()) {
            let total: f64 = ks.iter().map(|&k| self.vals[k][i].unwrap_or(0.0).abs()).sum();
            let (mut up, mut down) = (0.0, 0.0);
            for &k in ks {
                let mut x = self.vals[k][i].unwrap_or(0.0);
                if g.percent() {
                    x = if total > 0.0 { x / total } else { 0.0 };
                }
                if g.kind == Kind::Bar && x < 0.0 {
                    // Negative values of a bar stack downwards from the axis
                    self.bands[k][i] = (down + x, down);
                    down += x;
                    continue;
                }
                if g.kind != Kind::Bar && g.percent() {
                    x = x.abs();
                }
                self.bands[k][i] = (up, up + x);
                up += x;
            }
        }
    }

    /// The least and the greatest value of the series `ks`
    fn range(&self, p: &Parsed, ks: &[usize]) -> (f64, f64) {
        let (mut lo, mut hi) = (f64::MAX, f64::MIN);
        for &k in ks {
            let stacked = p.group_of(k).stacked();
            for (v, x) in self.vals[k].iter().zip(&self.bands[k]) {
                if v.is_some() || stacked {
                    lo = lo.min(x.1).min(x.0);
                    hi = hi.max(x.1).max(x.0);
                }
            }
        }
        if lo > hi { (0.0, 1.0) } else { (lo, hi) }
    }
}

/// What one pair of axes needs to place the points of its series
struct PairScale {
    /// Number of categories
    n: usize,
    d0: f64,
    d1: f64,
    ticks: Vec<f64>,
    tick_text: Vec<String>,
    /// The widest tick label of the value axis, in px
    tick_w: f32,
    /// The number format of the value axis
    code: Option<String>,
    dates: bool,
    c0: f64,
    c1: f64,
    cat_num: Vec<Option<f64>>,
    cat_code: Option<String>,
    cat_labels: Vec<String>,
    /// The points sit between the tick marks (bars, or `c:crossBetween` between)
    between: bool,
    has_bar: bool,
}

impl PairScale {
    fn new(p: &Parsed, v: &Values, q: usize) -> PairScale {
        let n = v.n[q];
        let (cax, vax) = (p.cat_axis(q), p.val_axis(q));
        let ks: Vec<usize> = (0..p.series.len()).filter(|&k| p.group_of(k).pair == q).collect();
        let has = |kind: Kind| ks.iter().any(|&k| p.group_of(k).kind == kind);
        let (has_bar, has_area) = (has(Kind::Bar), has(Kind::Area));
        let percent = p.groups.iter().any(|g| g.pair == q && g.percent());
        let (lo, hi) = v.range(p, &ks);
        // The axis starts at 0 unless a value is below it
        let lo = if has_area || has_bar || lo > 0.0 { lo.min(0.0) } else { lo };
        let hi = if has_area || has_bar { hi.max(0.0) } else { hi };
        let (d0, d1, step) = if percent { (0.0, 1.0, 0.2) } else { nice(lo, hi, 5) };
        let d0 = vax.min.unwrap_or(d0);
        let d1 = vax.max.unwrap_or(d1);
        let d1 = if d1 <= d0 { d0 + 1.0 } else { d1 };
        let code = if percent {
            // A percent stacked chart counts in percent whatever the cells hold
            vax.fmt.clone().filter(|c| c.contains('%')).or_else(|| Some("0%".into()))
        } else if vax.linked || vax.fmt.is_none() {
            ks.first().and_then(|&k| p.series[k].val.fmt.clone())
        } else {
            vax.fmt.clone()
        };
        let ticks = ticks_of(d0, d1, step);
        let tick_text: Vec<String> = ticks.iter().map(|v| fmt_num(*v, code.as_deref())).collect();
        // The categories: dates on a date axis, else texts
        let cats = ks.iter().map(|&k| &p.series[k].cat).find(|c| !c.pts.is_empty()).cloned().unwrap_or_default();
        let cat_num = if cats.pts.is_empty() { Vec::new() } else { cats.num() };
        let days = || cat_num.iter().flatten().copied();
        // A date axis places a point at its date; a point with no date (a blank cell at the
        // end of the range) has no place and no value
        let dates = p.pairs[q].date && !has_bar && cat_num.len() == n && days().count() >= 2;
        let (c0, c1) = if dates { (days().fold(f64::MAX, f64::min), days().fold(f64::MIN, f64::max)) } else { (0.0, 0.0) };
        let cat_code = if cax.linked || cax.fmt.is_none() { cats.fmt.clone() } else { cax.fmt.clone() };
        PairScale {
            n, d0, d1, dates, c0, c1, has_bar,
            tick_w: widest(&tick_text, axis_pt(vax)),
            between: !dates && (has_bar || (!p.pairs[q].mid_cat && !has_area)),
            cat_labels: cat_texts(&cats, cat_code.as_deref(), n),
            ticks, tick_text, code, cat_num, cat_code,
        }
    }

    /// The value the bars and the category axis stand on
    fn base(&self) -> f64 {
        0.0_f64.clamp(self.d0, self.d1)
    }
}

struct LegendText {
    names: Vec<String>,
    colors: Vec<String>,
    layout: Legend,
}

impl LegendText {
    fn new(p: &Parsed, first: &PairScale, w: f32) -> LegendText {
        // (a chart of one series whose colours vary has a legend of its categories)
        let (names, colors): (Vec<String>, Vec<String>) = if single_series_by_point(p) {
            (first.cat_labels.clone(), (0..first.n).map(|i| point_color(p, 0, i)).collect())
        } else {
            (0..p.series.len()).map(|k| (series_name(p, k), series_color(p, k))).unzip()
        };
        LegendText { layout: legend_layout(&names, w), names, colors }
    }
}

fn series_name(p: &Parsed, k: usize) -> String {
    let s = &p.series[k];
    if s.name.is_empty() { format!("Series{}", k + 1) } else { s.name.clone() }
}

/// Which value axes stand on the far side: the right, or the top of horizontal bars.
///
/// The value axis of a second pair is on the right (it crosses at the maximum,
/// 21.2.2.33; `c:crossesAt` and no `c:crosses` leave it to `c:axPos`, 21.2.2.10).
/// Two value axes on the same side would overlap, so the second one goes across.
fn far_sides(p: &Parsed, horiz: bool) -> Vec<bool> {
    if p.pairs.len() != 2 {
        return vec![false; p.pairs.len()];
    }
    let side = |a: &Axis| match a.crosses.as_deref() {
        Some("max") => true,
        Some("at") | None => a.pos == if horiz { "t" } else { "r" },
        _ => false,
    };
    let first = side(p.val_axis(0));
    vec![first, !first]
}

/// The room in which the values are drawn, with its axes
struct Plot<'a> {
    p: &'a Parsed,
    v: Values,
    sc: Vec<PairScale>,
    /// Horizontal bars: the value axis runs along x
    horiz: bool,
    far: Vec<bool>,
    /// The pair whose category axis is shown: the first one that is not deleted (the secondary
    /// category axis is deleted in the files of Excel)
    cat_q: Option<usize>,
    text_color: &'a str,
    /// The width of the whole chart
    w: f32,
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}

impl<'a> Plot<'a> {
    fn new(p: &'a Parsed, w: f32, h: f32) -> Option<(Plot<'a>, LegendText)> {
        let v = Values::new(p)?;
        let np = p.pairs.len();
        let sc: Vec<PairScale> = (0..np).map(|q| PairScale::new(p, &v, q)).collect();
        let horiz = p.groups.iter().any(|g| g.kind == Kind::Bar && g.horiz);
        let far = far_sides(p, horiz);
        let cat_q = (0..np).find(|&q| !p.cat_axis(q).deleted);
        let legend = LegendText::new(p, &sc[0], w);
        // The room the labels take
        let shown = |on_far: bool| (0..np).filter(|&q| far[q] == on_far && !p.val_axis(q).deleted).collect::<Vec<usize>>();
        let val_line = line_height(axis_pt(p.val_axis(0)));
        let mut top = if p.title.is_some() { 30.0 } else { 12.0 };
        let (left, right, bottom);
        if horiz {
            let cax = p.cat_axis(0);
            left = 10.0 + if cax.deleted { 0.0 } else { (widest(&sc[0].cat_labels, axis_pt(cax)) + 4.0).min(w * 0.3) };
            right = 14.0;
            bottom = 10.0 + if shown(false).is_empty() { 0.0 } else { val_line };
            // A value axis on the far side (the secondary one) has its labels at the top
            if !shown(true).is_empty() {
                top += 4.0 + val_line;
            }
        } else {
            left = 10.0 + shown(false).iter().map(|&q| sc[q].tick_w + 4.0).fold(0.0, f32::max);
            // The labels of a value axis on the right: 6 px from the plot, then the text
            right = shown(true).iter().map(|&q| sc[q].tick_w + 4.0 + 6.0 + 8.0).fold(14.0, f32::max);
            bottom = 10.0 + cat_q.map_or(0.0, |q| line_height(axis_pt(p.cat_axis(q))));
        }
        let (ls, lt, lr, lb) = legend_space(p, &legend.layout);
        let (left, top, right, bottom) = (left + ls, top + lt, w - (right + lr), h - (bottom + lb));
        if right - left < 20.0 || bottom - top < 20.0 {
            return None;
        }
        Some((Plot { p, v, sc, horiz, far, cat_q, text_color: ink(p), w, left, top, right, bottom }, legend))
    }

    /// The value axis maps to y (columns, lines) or x (bars)
    fn at_value(&self, q: usize, v: f64) -> f32 {
        let s = &self.sc[q];
        let t = ((v - s.d0) / (s.d1 - s.d0)) as f32;
        if self.horiz { self.left + t * (self.right - self.left) } else { self.bottom - t * (self.bottom - self.top) }
    }

    /// A category slot `u..u+1` maps to x or y the other way round
    fn at_slot(&self, q: usize, u: f32) -> f32 {
        let t = u / self.sc[q].n as f32;
        let t = if self.p.cat_axis(q).reversed { 1.0 - t } else { t };
        if self.horiz { self.bottom - t * (self.bottom - self.top) } else { self.left + t * (self.right - self.left) }
    }

    /// The x of category `i` of a line, an area or a label below the axis
    fn x_of(&self, q: usize, i: usize) -> f32 {
        let s = &self.sc[q];
        if s.dates {
            let v = s.cat_num[i].unwrap_or(s.c0);
            let t = if s.c1 > s.c0 { ((v - s.c0) / (s.c1 - s.c0)) as f32 } else { 0.5 };
            self.left + t * (self.right - self.left)
        } else if s.between {
            self.at_slot(q, i as f32 + 0.5)
        } else if s.n > 1 {
            let j = if self.p.cat_axis(q).reversed { s.n - 1 - i } else { i };
            self.left + j as f32 / (s.n - 1) as f32 * (self.right - self.left)
        } else {
            (self.left + self.right) / 2.0
        }
    }

    /// The middle of the bar, or the point, of series `k` along the category axis
    fn middle_of(&self, k: usize, i: usize) -> f32 {
        let g = self.p.group_of(k);
        if g.kind != Kind::Bar {
            return self.x_of(g.pair, i);
        }
        let (u0, u1) = bar_span(self.p, k, i);
        self.at_slot(g.pair, (u0 + u1) / 2.0)
    }

    // ── axes ─────────────────────────────────────────────────────────

    /// The grid lines and the labels of a value axis
    fn value_axis(&self, q: usize, out: &mut Vec<SheetShape>) {
        let (va, s) = (self.p.val_axis(q), &self.sc[q]);
        let pt = axis_pt(va);
        let ink = va.color.as_deref().unwrap_or(self.text_color);
        let lh = line_height(pt);
        for (v, txt) in s.ticks.iter().zip(&s.tick_text) {
            let c = self.at_value(q, *v);
            if va.grid {
                let (x0, y0, x1, y1) = if self.horiz { (c, self.top, c, self.bottom) } else { (self.left, c, self.right, c) };
                out.push(seg(x0, y0, x1, y1, grid_col(va), 0.5));
            }
            if va.deleted {
                continue;
            }
            let y = c - pt * PX_PER_PT * 0.7;
            out.push(if self.horiz {
                let bw = text_w(txt, pt) + 10.0;
                let y = if self.far[q] { self.top - 4.0 - lh } else { self.bottom + 4.0 };
                label(txt, c - bw / 2.0, y, bw, lh, book::HAlign::Center, pt, ink)
            } else if self.far[q] {
                label(txt, self.right + 6.0, y, s.tick_w + 4.0, lh, book::HAlign::Left, pt, ink)
            } else {
                label(txt, 0.0, y, self.left - 6.0, lh, book::HAlign::Right, pt, ink)
            });
        }
    }

    fn category_line(&self, q: usize, out: &mut Vec<SheetShape>) {
        if !self.p.cat_axis(q).line {
            return;
        }
        let s = &self.sc[q];
        out.push(if self.horiz {
            let x = self.at_value(q, s.base());
            seg(x, self.top, x, self.bottom, "D9D9D9", 0.8)
        } else {
            let y = if s.has_bar { self.at_value(q, s.base()) } else { self.bottom };
            seg(self.left, y, self.right, y, "D9D9D9", 0.8)
        });
    }

    fn category_labels(&self, q: usize, out: &mut Vec<SheetShape>) {
        let s = &self.sc[q];
        let pt = axis_pt(self.p.cat_axis(q));
        let ink = self.p.cat_axis(q).color.as_deref().unwrap_or(self.text_color);
        let lh = line_height(pt);
        if !self.horiz && s.dates {
            return self.date_labels(s, pt, ink, out);
        }
        let wide = widest(&s.cat_labels, pt) + 8.0;
        // Labels that would overlap are left out
        let (length, need) = if self.horiz { (self.bottom - self.top, lh) } else { (self.right - self.left, wide) };
        let every = ((need / (length / s.n as f32)).ceil() as usize).max(1);
        for (i, t) in s.cat_labels.iter().enumerate().step_by(every) {
            out.push(if self.horiz {
                let y = self.at_slot(q, i as f32 + 0.5);
                label(t, 0.0, y - lh / 2.0, self.left - 6.0, lh, book::HAlign::Right, pt, ink)
            } else {
                label(t, self.x_of(q, i) - wide / 2.0, self.bottom + 4.0, wide, lh, book::HAlign::Center, pt, ink)
            });
        }
    }

    /// Whole days: a step of 1, 7, 14, 30, 61, 91, 182 or 365 days (times 2 or 5)
    /// that leaves about six labels
    fn date_labels(&self, s: &PairScale, pt: f32, ink: &str, out: &mut Vec<SheetShape>) {
        let want = (s.c1 - s.c0) / 6.0;
        let unit = [1.0, 7.0, 14.0, 30.0, 61.0, 91.0, 182.0, 365.0, 730.0, 1826.0, 3652.0]
            .iter().copied().find(|u| *u >= want).unwrap_or(3652.0);
        let mut v = s.c0;
        while v <= s.c1 + 1e-9 {
            let x = self.left + ((v - s.c0) / (s.c1 - s.c0).max(1.0)) as f32 * (self.right - self.left);
            let txt = fmt_num(v, s.cat_code.as_deref());
            let bw = text_w(&txt, pt) + 10.0;
            let (bx, al) = if x - bw / 2.0 < 0.0 {
                (0.0, book::HAlign::Left)
            } else if x + bw / 2.0 > self.w {
                (self.w - bw, book::HAlign::Right)
            } else {
                (x - bw / 2.0, book::HAlign::Center)
            };
            out.push(label(&txt, bx, self.bottom + 4.0, bw, line_height(pt), al, pt, ink));
            v += unit;
        }
    }

    // ── series ───────────────────────────────────────────────────────

    /// The point of series `k` at category `i`, at the lower or the upper end of its band
    fn point(&self, k: usize, i: usize, upper: bool) -> (f32, f32) {
        let q = self.p.group_of(k).pair;
        let (lo, hi) = self.v.bands[k][i];
        (self.x_of(q, i), self.at_value(q, if upper { hi } else { lo }))
    }

    /// The width of the line of series `k`, in pt as in a shape
    fn line_w(&self, k: usize) -> f32 {
        self.p.series[k].line_w_pt.map(|w| w * 96.0 / 72.0).unwrap_or(1.8) * 72.0 / 96.0
    }

    fn area(&self, k: usize, out: &mut Vec<SheetShape>) {
        let (s, g) = (&self.p.series[k], self.p.group_of(k));
        let n = self.sc[g.pair].n;
        let color = series_color(self.p, k);
        let upper: Vec<(f32, f32)> = (0..n).map(|i| self.point(k, i, true)).collect();
        let mut poly = upper.clone();
        if g.stacked() {
            poly.extend((0..n).rev().map(|i| self.point(k, i, false)));
        } else {
            let y = self.at_value(g.pair, 0.0_f64.max(self.sc[g.pair].d0));
            poly.push((self.x_of(g.pair, n - 1), y));
            poly.push((self.x_of(g.pair, 0), y));
        }
        if !s.no_fill {
            out.extend(path(&poly, None, Some(&color), 0.0));
        }
        if !s.no_line && s.line_w_pt.is_some() {
            out.extend(path(&upper, Some(&color), None, self.line_w(k)));
        }
    }

    fn bars(&self, k: usize, out: &mut Vec<SheetShape>) {
        let (p, s) = (self.p, &self.p.series[k]);
        let q = p.group_of(k).pair;
        let sc = &self.sc[q];
        let alone = self.alone(k);
        for i in (0..sc.n).filter(|&i| self.v.vals[k][i].is_some()) {
            let (b0, b1) = self.v.bands[k][i];
            let (u0, u1) = bar_span(p, k, i);
            let (a0, a1) = (self.at_slot(q, u0), self.at_slot(q, u1));
            let (c_lo, c_hi) = (a0.min(a1).round(), a0.max(a1).round().max(a0.min(a1).round() + 1.0));
            // Whole pixels: a box whose top and height are rounded separately by the drawing
            // would otherwise end a pixel off
            let end = |v: f64| self.at_value(q, v.clamp(sc.d0, sc.d1)).round();
            let (e_lo, e_hi) = (end(b0).min(end(b1)), end(b0).max(end(b1)));
            let (x, y, bw, bh) = if self.horiz {
                (e_lo, c_lo, e_hi - e_lo, c_hi - c_lo)
            } else {
                (c_lo, e_lo, c_hi - c_lo, e_hi - e_lo)
            };
            let mut r = shape("rect", x, y, bw.max(0.5), bh.max(0.5));
            // A bar with `a:noFill` is only its outline, if it has one (a data point with its own
            // colour is still filled)
            let filled = !s.no_fill || s.dpts.iter().any(|d| d.0 == i);
            r.fill = filled.then(|| bar_color(p, k, i, alone));
            if let (Some(l), Some(w), false) = (&s.line_color, s.line_w_pt, s.no_line) {
                r.line = Some(l.clone());
                r.line_w = w;
            }
            if r.fill.is_some() || r.line.is_some() {
                out.push(r);
            }
        }
    }

    /// Whether series `k` is the only one of its group
    fn alone(&self, k: usize) -> bool {
        self.p.series.iter().filter(|r| r.group == self.p.series[k].group).count() == 1
    }

    fn line(&self, k: usize, out: &mut Vec<SheetShape>) {
        if self.horiz {
            return;
        }
        let (s, g) = (&self.p.series[k], self.p.group_of(k));
        let color = series_color(self.p, k);
        let vals = &self.v.vals[k];
        // A line with `a:ln` `a:noFill` is not drawn (its markers may be)
        if !s.no_line {
            let smooth = s.smooth.or(g.smooth).unwrap_or(false);
            let at: Vec<usize> = (0..vals.len()).collect();
            // A gap in the values breaks the line (`c:dispBlanksAs` gap, the default)
            for run in at.split(|&i| vals[i].is_none()) {
                let run: Vec<(f32, f32)> = run.iter().map(|&i| self.point(k, i, true)).collect();
                let pts = if smooth { smooth_run(&run) } else { run };
                out.extend(path(&pts, Some(&color), None, self.line_w(k)));
            }
        }
        // Markers that the series names (a series without `c:marker` has none here)
        if let Some(sym) = s.symbol.as_deref().filter(|y| *y != "none") {
            let sym = if sym == "auto" { AUTO_SYMBOLS[k % AUTO_SYMBOLS.len()] } else { sym };
            let size = s.marker_size.unwrap_or(5.0) * PX_PER_PT;
            let fill = s.marker_fill.as_ref().unwrap_or(&color);
            for i in (0..vals.len()).filter(|&i| vals[i].is_some()) {
                let (x, y) = self.point(k, i, true);
                marker(out, sym, x, y, size, fill);
            }
        }
    }

    /// Error bars along the value axis: the part of the value they run over is
    /// a share of the value itself (percentage) or a fixed amount
    fn error_bars(&self, k: usize, out: &mut Vec<SheetShape>) {
        let Some(er) = self.p.series[k].err.as_ref().filter(|er| !self.horiz && !er.along_x) else { return };
        let percent = er.val_type == "percentage";
        if !percent && er.val_type != "fixedVal" {
            return;
        }
        let q = self.p.group_of(k).pair;
        let ec = er.color.as_deref().unwrap_or("595959");
        let lw = er.w_pt.max(0.5);
        for (i, v) in self.v.vals[k].iter().enumerate() {
            let Some(v) = *v else { continue };
            let far = if percent { (v * er.val / 100.0).abs() * v.signum() } else { er.val.abs() };
            let cx = self.middle_of(k, i);
            let y0 = self.at_value(q, v);
            for (e, left_out) in [(v + far, "minus"), (v - far, "plus")] {
                if er.kind == left_out {
                    continue;
                }
                let y1 = self.at_value(q, e);
                out.push(seg(cx, y0, cx, y1, ec, lw));
                if !er.no_cap {
                    out.push(seg(cx - 3.0, y1, cx + 3.0, y1, ec, lw));
                }
            }
        }
    }

    // ── data labels ──────────────────────────────────────────────────

    fn data_labels(&self, k: usize, out: &mut Vec<SheetShape>) {
        let p = self.p;
        let Some(dl) = eff_dl(p, k) else { return };
        let (s, g) = (&p.series[k], p.group_of(k));
        let sc = &self.sc[g.pair];
        let code = dl.fmt.as_ref().or(s.val.fmt.as_ref()).or(sc.code.as_ref()).map(|c| c.as_str());
        let ser = series_name(p, k);
        let pt = 9.0;
        for i in 0..sc.n {
            let Some(v) = self.v.vals[k][i] else { continue };
            let (b0, b1) = self.v.bands[k][i];
            let share = g.percent().then_some(b1 - b0);
            let of = LblPt { ser: &ser, cat: &sc.cat_labels[i], v, share, range: range_text(s, i), size: None };
            let Some(txt) = dl_text(dl, &of, code) else { continue };
            let bw = text_w(&txt, pt) + 8.0;
            let (along, inside) = self.label_place(dl, k, i, v, if self.horiz { bw } else { line_height(pt) } / 2.0);
            let c = self.middle_of(k, i);
            let (cx, cy) = if self.horiz { (along, c) } else { (c, along) };
            let col = if let Some(f) = &dl.fill {
                contrast(f)
            } else if !inside {
                self.text_color
            } else if g.kind == Kind::Bar {
                contrast(&bar_color(p, k, i, self.alone(k)))
            } else {
                contrast("FFFFFF")
            };
            let mut l = centred_label(&txt, cx, cy, pt, col);
            l.fill = dl.fill.clone();
            l.width_px = bw;
            l.dx_px = cx - bw / 2.0;
            out.push(l);
        }
    }

    /// The centre of a label in value direction, and whether it stands inside the bar. Bars: outside
    /// the end for a clustered bar, inside for a stacked one; others sit above the point.
    /// `half` is half the size of the label in that direction
    fn label_place(&self, dl: &DLbls, k: usize, i: usize, v: f64, half: f32) -> (f32, bool) {
        let g = self.p.group_of(k);
        let pos = dl.pos.as_deref().unwrap_or(if g.kind != Kind::Bar { "t" } else if g.stacked() { "ctr" } else { "outEnd" });
        // The end of the bar is the side away from the axis: a clustered bar below it
        // is (0, value), a stacked one (value below, the stack above)
        let (b0, b1) = self.v.bands[k][i];
        let (lo, hi) = (b0.min(b1), b0.max(b1));
        let (end, base) = if v < 0.0 { (lo, hi) } else { (hi, lo) };
        let (end, base) = (self.at_value(g.pair, end), self.at_value(g.pair, base));
        // (y grows downwards)
        let dir = if self.horiz == (v < 0.0) { -1.0 } else { 1.0 };
        match pos {
            "ctr" => ((end + base) / 2.0, true),
            "inEnd" => (end - dir * (half + 2.0), true),
            "inBase" => (base + dir * (half + 2.0), true),
            "b" => (end + (half + 3.0), false),
            _ => (end + dir * (half + 3.0), false),
        }
    }
}

/// A bar chart of one series whose colours vary by point (`c:varyColors`)
fn single_series_by_point(p: &Parsed) -> bool {
    p.series.len() == 1 && p.groups.len() == 1 && p.groups[0].kind == Kind::Bar && p.groups[0].vary == Some(true)
}

/// The span of bar `i` of series `k` along the category axis, in category units.
/// Bars of one group sit side by side (one when stacked); the cluster is `n` bars with
/// `overlap` between them, and `gapWidth` of a bar's width is left around it
/// (21.2.2.13, 21.2.2.96).
fn bar_span(p: &Parsed, k: usize, i: usize) -> (f32, f32) {
    let s = &p.series[k];
    let g = &p.groups[s.group];
    let ks: Vec<usize> = (0..p.series.len()).filter(|&q| p.series[q].group == s.group).collect();
    let j = ks.iter().position(|&q| q == k).unwrap_or(0) as f64;
    let (n, ov) = if g.stacked() { (1.0, 1.0) } else { (ks.len() as f64, (g.overlap / 100.0).clamp(-1.0, 1.0)) };
    let bw = 1.0 / (n - (n - 1.0) * ov + g.gap / 100.0);
    let cluster = bw * (n - (n - 1.0) * ov);
    let off = if g.stacked() { 0.0 } else { j * bw * (1.0 - ov) };
    let u0 = i as f64 + (1.0 - cluster) / 2.0 + off;
    (u0 as f32, (u0 + bw) as f32)
}

/// The fill of bar `i` of series `k`: its `c:dPt`, else a colour for each point when the
/// colours vary and the series is alone, else the colour of the series
fn bar_color(p: &Parsed, k: usize, i: usize, alone: bool) -> String {
    let s = &p.series[k];
    if let Some((_, c)) = s.dpts.iter().find(|d| d.0 == i) {
        return c.clone();
    }
    if alone && p.groups[s.group].vary == Some(true) {
        return accent(p, i);
    }
    series_color(p, k)
}

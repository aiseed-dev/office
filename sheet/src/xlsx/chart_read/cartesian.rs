//! Draws line, area and bar charts: a category axis and a value axis, and a second pair of
//! axes when some groups sit on the secondary value axis.
use super::layout::style;
use super::*;

pub(super) fn draw_cartesian(p: &Parsed, out: &mut Vec<SheetShape>, w: f32, h: f32) {
    let title_bottom = draw_title(p, out, w, h);
    let Some((plot, legend)) = Plot::new(p, title_bottom, w, h) else { return };
    for q in 0..p.pairs.len() {
        plot.value_axis(q, out);
    }
    if let Some(q) = plot.cat_q {
        plot.category_line(q, out);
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
    // The labels of the categories stand over the series
    if let Some(q) = plot.cat_q {
        plot.category_labels(q, out);
    }
    for k in 0..p.series.len() {
        plot.data_labels(k, out);
    }
    plot.axis_titles(out, h);
    legend.draw(p, out, (w, h), title_bottom, plot.rect);
}

impl Parsed {
    fn group_of(&self, k: usize) -> &Group {
        &self.groups[self.series[k].group]
    }

    /// The category axis and the value axis of pair `q`
    pub(super) fn cat_axis(&self, q: usize) -> &Axis {
        &self.axes[self.pairs[q].cat]
    }

    pub(super) fn val_axis(&self, q: usize) -> &Axis {
        &self.axes[self.pairs[q].val]
    }
}

fn widest(texts: &[String], st: &layout::Style) -> f32 {
    texts.iter().map(|s| st.width(s)).fold(0.0, f32::max)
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
pub(super) struct PairScale {
    /// Number of categories
    pub(super) n: usize,
    pub(super) d0: f64,
    pub(super) d1: f64,
    pub(super) step: f64,
    pub(super) ticks: Vec<f64>,
    pub(super) tick_text: Vec<String>,
    /// The widest tick label of the value axis, in px
    tick_w: f32,
    /// The number format of the value axis
    code: Option<String>,
    pub(super) dates: bool,
    pub(super) c0: f64,
    pub(super) c1: f64,
    cat_num: Vec<Option<f64>>,
    pub(super) cat_code: Option<String>,
    pub(super) cat_labels: Vec<String>,
    /// The points sit between the tick marks (bars, or `c:crossBetween` between)
    pub(super) between: bool,
}

impl PairScale {
    /// `len` is the length of the value axis in px, `level` says that it runs along x
    fn new(p: &Parsed, v: &Values, q: usize, len: f32, level: bool) -> PairScale {
        let n = v.n[q];
        let (cax, vax) = (p.cat_axis(q), p.val_axis(q));
        let ks: Vec<usize> = (0..p.series.len()).filter(|&k| p.group_of(k).pair == q).collect();
        let has = |kind: Kind| ks.iter().any(|&k| p.group_of(k).kind == kind);
        let (has_bar, has_area) = (has(Kind::Bar), has(Kind::Area));
        let percent = p.groups.iter().any(|g| g.pair == q && g.percent());
        // When both value axes are deleted, the two pairs share one scale (measured in
        // Excel 16, 2026-12-28)
        let shared = p.pairs.len() == 2 && (0..2).all(|q| p.val_axis(q).deleted);
        let ranged = if shared { (0..p.series.len()).collect() } else { ks.clone() };
        let has_bar_or_area = ranged.iter().any(|&k| matches!(p.group_of(k).kind, Kind::Bar | Kind::Area));
        let (lo, hi) = v.range(p, &ranged);
        // The axis starts at 0 unless a value is below it
        let lo = if has_bar_or_area || lo > 0.0 { lo.min(0.0) } else { lo };
        let hi = if has_bar_or_area { hi.max(0.0) } else { hi };
        // A percent stacked chart runs from 0 to 100% with no room beyond
        let mut scaled = vax.clone();
        let (lo, hi) = if percent {
            scaled.min = scaled.min.or(Some(0.0));
            scaled.max = scaled.max.or(Some(1.0));
            (0.0, 1.0)
        } else {
            (lo, hi)
        };
        let code = if percent {
            // A percent stacked chart counts in percent whatever the cells hold
            vax.fmt.clone().filter(|c| c.contains('%')).or_else(|| Some("0%".into()))
        } else if vax.linked || vax.fmt.is_none() {
            ks.first().and_then(|&k| p.series[k].val.fmt.clone())
        } else {
            vax.fmt.clone()
        };
        let code = axis::local_code(code);
        let st = axis::axis_style(p, vax);
        let text_of = |d: (f64, f64, f64)| -> (Vec<f64>, Vec<String>) {
            let ticks = ticks_of(d.0, d.1, d.2);
            let text = ticks.iter().map(|v| fmt_num(*v, code.as_deref())).collect();
            (ticks, text)
        };
        let mut d = axis::scale(lo, hi, &scaled, len, 2.0 * st.px());
        if level {
            // Labels side by side need more room than labels one above the other
            d = axis::scale(lo, hi, &scaled, len, 1.15 * widest(&text_of(d).1, &st));
        }
        let (d0, d1, step) = d;
        let (ticks, tick_text) = text_of(d);
        // The categories: dates on a date axis, else texts
        let cats = ks.iter().map(|&k| &p.series[k].cat).find(|c| !c.pts.is_empty()).cloned().unwrap_or_default();
        let cat_num = if cats.pts.is_empty() { Vec::new() } else { cats.num() };
        let days = || cat_num.iter().flatten().copied();
        // A date axis places a point at its date; a point with no date (a blank cell at the
        // end of the range) has no place and no value
        let dates = p.pairs[q].date && !has_bar && cat_num.len() == n && days().count() >= 2;
        let (c0, c1) = if dates { (days().fold(f64::MAX, f64::min), days().fold(f64::MIN, f64::max)) } else { (0.0, 0.0) };
        let cat_code = axis::local_code(if cax.linked || cax.fmt.is_none() { cats.fmt.clone() } else { cax.fmt.clone() });
        PairScale {
            n, d0, d1, step, dates, c0, c1,
            tick_w: widest(&tick_text, &st),
            // On a date axis "between" gives every day its own slot
            between: if dates { !p.pairs[q].mid_cat } else { has_bar || (!p.pairs[q].mid_cat && !has_area) },
            cat_labels: cat_texts(&cats, cat_code.as_deref(), n),
            ticks, tick_text, code, cat_num, cat_code,
        }
    }

    /// The value the bars and the category axis stand on
    pub(super) fn base(&self) -> f64 {
        0.0_f64.clamp(self.d0, self.d1)
    }
}

/// A pair whose category axis is deleted stands on the date axis of the other pair: its
/// bars are one day wide and stand at the dates of that axis (measured in Excel 16,
/// 2026-12-28)
fn share_dates(p: &Parsed, sc: &mut [PairScale]) {
    if sc.len() != 2 {
        return;
    }
    for (q, o) in [(0, 1), (1, 0)] {
        if p.cat_axis(q).deleted && !p.cat_axis(o).deleted && sc[o].dates {
            let (c0, c1, between, nums) = (sc[o].c0, sc[o].c1, sc[o].between, sc[o].cat_num.clone());
            let s = &mut sc[q];
            (s.dates, s.c0, s.c1, s.between, s.cat_num) = (true, c0, c1, between, nums);
        }
    }
}

/// The entries of the legend: the series, or the points of a single series whose colours
/// vary by point
fn legend_of(p: &Parsed, v: &Values) -> Legend {
    let entries: Vec<Entry> = if single_series_by_point(p) {
        let cats = p.series[0].cat.clone();
        let names = cat_texts(&cats, cats.fmt.as_deref(), v.n[0]);
        names.into_iter().enumerate().map(|(i, t)| Entry::square(t, point_color(p, 0, i))).collect()
    } else {
        (0..p.series.len())
            .map(|k| {
                let mut e = Entry::square(series_name(p, k), series_color(p, k));
                // Bars and areas without a fill have no sample
                e.hidden = p.series[k].no_fill;
                if p.group_of(k).kind == Kind::Line {
                    let s = &p.series[k];
                    let color = (!s.no_line).then(|| e.color.clone());
                    e.line = Some((color, s.line_w_pt.unwrap_or(1.8 * 72.0 / 96.0)));
                    e.marker = series_marker(p, k, false);
                }
                e
            })
            .collect()
    };
    Legend::new(p, entries)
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
pub(super) struct Plot<'a> {
    pub(super) p: &'a Parsed,
    v: Values,
    pub(super) sc: Vec<PairScale>,
    /// Horizontal bars: the value axis runs along x
    pub(super) horiz: bool,
    pub(super) far: Vec<bool>,
    /// The pair whose category axis is shown: the first one that is not deleted (the secondary
    /// category axis is deleted in the files of Excel)
    cat_q: Option<usize>,
    /// The width of the whole chart
    w: f32,
    pub(super) rect: Rect,
}

/// The room the labels and titles of the axes take at each side of the plot area
struct Insets {
    l: f32,
    t: f32,
    r: f32,
    b: f32,
}

impl<'a> Plot<'a> {
    fn new(p: &'a Parsed, title_bottom: f32, w: f32, h: f32) -> Option<(Plot<'a>, Legend)> {
        let v = Values::new(p)?;
        let np = p.pairs.len();
        let horiz = p.groups.iter().any(|g| g.kind == Kind::Bar && g.horiz);
        let legend = legend_of(p, &v);
        let outer = legend.leave(p, room(title_bottom, w, h), w);
        // The length of the value axis, before its labels are known
        let guess = plot_rect(p, outer, w, h);
        let len = if horiz { guess.w() * if p.plot_layout.is_some() { 1.0 } else { 0.85 } } else { guess.h() };
        let mut sc: Vec<PairScale> = (0..np).map(|q| PairScale::new(p, &v, q, len, horiz)).collect();
        share_dates(p, &mut sc);
        let far = far_sides(p, horiz);
        let cat_q = (0..np).find(|&q| !p.cat_axis(q).deleted);
        let mut plot = Plot { p, v, sc, horiz, far, cat_q, w, rect: outer };
        let ins = plot.insets(outer);
        let auto = Rect { l: outer.l + ins.l, t: outer.t + ins.t, r: outer.r - ins.r, b: outer.b - ins.b };
        plot.rect = match p.plot_layout {
            // The layout of the inner plot area leaves the labels outside it
            Some(m) if m.inner => m.rect(auto, w, h),
            Some(m) => {
                let o = m.rect(outer, w, h);
                Rect { l: o.l + ins.l, t: o.t + ins.t, r: o.r - ins.r, b: o.b - ins.b }
            }
            None => auto,
        };
        if plot.rect.w() < 20.0 || plot.rect.h() < 20.0 {
            return None;
        }
        Some((plot, legend))
    }

    /// The room for the labels and the titles of the axes. The margin of the chart is
    /// already left out of `outer`
    fn insets(&self, outer: Rect) -> Insets {
        let p = self.p;
        let shown = |on_far: bool| {
            (0..p.pairs.len())
                .filter(|&q| self.far[q] == on_far && !p.val_axis(q).deleted)
                .filter(|&q| p.val_axis(q).tick_lbl_pos.as_deref() != Some("none"))
                .collect::<Vec<usize>>()
        };
        let val_st = |q: usize| axis::axis_style(p, p.val_axis(q));
        let cat = self.cat_q.map(|q| (p.cat_axis(q), axis::axis_style(p, p.cat_axis(q)), &self.sc[q]));
        let cat = cat.filter(|c| c.0.tick_lbl_pos.as_deref() != Some("none"));
        let margin = MARGIN * PX_PER_PT;
        let mut ins = Insets { l: 0.0, t: 0.0, r: 0.0, b: 0.0 };
        // Below a horizontal axis the chart keeps less than its full margin
        let below = |height: f32| (height - (margin - 6.0 * PX_PER_PT)).max(0.0);
        if self.horiz {
            if let Some((_, st, s)) = &cat {
                ins.l = (widest(&s.cat_labels, st) + 0.95 * st.px()).min(outer.w() * 0.4);
            }
            for q in shown(false) {
                ins.b = ins.b.max(below(1.9 * val_st(q).px() + margin - 5.0 * PX_PER_PT));
            }
            // A value axis on the far side (the secondary one) has its labels at the top
            for q in shown(true) {
                ins.t = ins.t.max(1.9 * val_st(q).px());
            }
        } else {
            let value_w = |q: usize| self.sc[q].tick_w + axis::VALUE_GAP * val_st(q).px();
            ins.l = shown(false).into_iter().map(value_w).fold(0.0, f32::max);
            ins.r = shown(true).into_iter().map(value_w).fold(0.0, f32::max);
            if let Some((a, st, s)) = &cat {
                let wide = widest(&s.cat_labels, st);
                let slot = (outer.w() - ins.l - ins.r) / s.n.max(1) as f32;
                let rot = if s.dates { a.rot.unwrap_or(0.0) } else { axis::label_run(a, st, wide, slot).rot };
                ins.b = below(axis::label_height(st, wide, rot));
            }
        }
        self.title_insets(&mut ins);
        ins
    }

    /// Titles of the axes without a layout take room of their own
    fn title_insets(&self, ins: &mut Insets) {
        for (a, upright, far) in self.titled_axes() {
            let Some(t) = a.title.as_ref().filter(|t| t.layout.is_none()) else { continue };
            let size = layout::title_height(self.p, t) + 4.0 * PX_PER_PT;
            match (upright, far) {
                (true, false) => ins.l += size,
                (true, true) => ins.r += size,
                _ => ins.b += size,
            }
        }
    }

    /// The axes that may show a title: (axis, it runs along y, it stands on the right)
    fn titled_axes(&self) -> Vec<(&'a Axis, bool, bool)> {
        let p: &'a Parsed = self.p;
        let mut v: Vec<(&'a Axis, bool, bool)> = Vec::new();
        if let Some(q) = self.cat_q {
            v.push((p.cat_axis(q), self.horiz, false));
        }
        for q in 0..p.pairs.len() {
            v.push((p.val_axis(q), !self.horiz, !self.horiz && self.far[q]));
        }
        v.retain(|a| !a.0.deleted);
        v
    }

    fn axis_titles(&self, out: &mut Vec<SheetShape>, h: f32) {
        for (a, upright, far) in self.titled_axes() {
            if let Some(t) = &a.title {
                draw_axis_title(self.p, t, out, self.rect, (self.w, h), upright, far);
            }
        }
    }

    /// The value axis maps to y (columns, lines) or x (bars)
    pub(super) fn at_value(&self, q: usize, v: f64) -> f32 {
        let (s, r) = (&self.sc[q], self.rect);
        let t = ((v - s.d0) / (s.d1 - s.d0)) as f32;
        if self.horiz { r.l + t * r.w() } else { r.b - t * r.h() }
    }

    /// A category slot `u..u+1` maps to x or y the other way round
    pub(super) fn at_slot(&self, q: usize, u: f32) -> f32 {
        let r = self.rect;
        let t = u / self.sc[q].n as f32;
        let t = if self.p.cat_axis(q).reversed { 1.0 - t } else { t };
        if self.horiz { r.b - t * r.h() } else { r.l + t * r.w() }
    }

    /// The x of a date on a date axis
    pub(super) fn x_of_date(&self, s: &PairScale, v: f64) -> f32 {
        let (days, half) = if s.between { (s.c1 - s.c0 + 1.0, 0.5) } else { (s.c1 - s.c0, 0.0) };
        let t = if days > 0.0 { ((v - s.c0 + half) / days) as f32 } else { 0.5 };
        self.rect.l + t * self.rect.w()
    }

    /// The x of category `i` of a line, an area or a label below the axis
    pub(super) fn x_of(&self, q: usize, i: usize) -> f32 {
        let (s, r) = (&self.sc[q], self.rect);
        if s.dates {
            self.x_of_date(s, s.cat_num.get(i).copied().flatten().unwrap_or(s.c0))
        } else if s.between {
            self.at_slot(q, i as f32 + 0.5)
        } else if s.n > 1 {
            let j = if self.p.cat_axis(q).reversed { s.n - 1 - i } else { i };
            r.l + j as f32 / (s.n - 1) as f32 * r.w()
        } else {
            r.mid_x()
        }
    }

    /// The middle of the bar, or the point, of series `k` along the category axis
    fn middle_of(&self, k: usize, i: usize) -> f32 {
        let g = self.p.group_of(k);
        if g.kind != Kind::Bar {
            return self.x_of(g.pair, i);
        }
        let (a0, a1) = self.bar_ends(k, i);
        (a0 + a1) / 2.0
    }

    /// Where bar `i` of series `k` begins and ends along the category axis
    fn bar_ends(&self, k: usize, i: usize) -> (f32, f32) {
        let q = self.p.group_of(k).pair;
        let (u0, u1) = bar_span(self.p, k, i);
        let s = &self.sc[q];
        if !s.dates || self.horiz {
            return (self.at_slot(q, u0), self.at_slot(q, u1));
        }
        // On a date axis the slot of a bar is one day
        let day = self.rect.w() / (s.c1 - s.c0 + if s.between { 1.0 } else { 0.0 }).max(1.0) as f32;
        let x = self.x_of(q, i);
        (x + (u0 - i as f32 - 0.5) * day, x + (u1 - i as f32 - 0.5) * day)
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
            let (a0, a1) = self.bar_ends(k, i);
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
            r.shadow = s.shadow;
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
        if let Some(m) = series_marker(self.p, k, false) {
            for i in (0..vals.len()).filter(|&i| vals[i].is_some()) {
                let (x, y) = self.point(k, i, true);
                m.draw(out, x, y);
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
        let st = style(p, &dl.look, TEXT_PT);
        let rot = dl.rot.unwrap_or(0.0);
        let turned = rot.abs() > 45.0;
        for i in 0..sc.n {
            let Some(v) = self.v.vals[k][i] else { continue };
            let (b0, b1) = self.v.bands[k][i];
            let share = g.percent().then_some(b1 - b0);
            let of = LblPt { ser: &ser, cat: &sc.cat_labels[i], v, share, range: range_text(s, i), size: None };
            let Some(txt) = dl_text(dl, &of, code) else { continue };
            let bw = st.width(&txt) + 8.0;
            // The size of the label along the value axis
            let along_size = if self.horiz != turned { bw } else { st.line() };
            let (along, inside) = self.label_place(dl, k, i, v, along_size / 2.0);
            let c = self.middle_of(k, i);
            let (cx, cy) = if self.horiz { (along, c) } else { (c, along) };
            let col = if let Some(color) = &dl.look.color {
                color.as_str()
            } else if let Some(f) = &dl.fill {
                contrast(f)
            } else if !inside {
                st.color.as_str()
            } else if g.kind == Kind::Bar {
                contrast(&bar_color(p, k, i, self.alone(k)))
            } else {
                contrast("FFFFFF")
            };
            let mut l = centred_label(&txt, cx, cy, st.pt, col);
            l.text_fmt.bold = st.bold;
            l.text_fmt.font = st.font.clone();
            l.fill = dl.fill.clone();
            l.width_px = bw;
            l.dx_px = cx - bw / 2.0;
            l.rot = rot.rem_euclid(360.0);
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
/// (21.2.2.75, 21.2.2.131).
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

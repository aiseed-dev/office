//! Draws radar charts: a web with a spoke for each category and the value axis up the
//! first spoke.
use super::*;

/// The web of a radar chart: its middle, its radius, and the value axis along a spoke
struct Wheel {
    cx: f32,
    cy: f32,
    r: f32,
    /// The number of categories, one spoke each
    n: usize,
    d0: f64,
    d1: f64,
}

impl Wheel {
    /// The direction of spoke `i`, clockwise from the top
    fn dir(&self, i: usize) -> (f32, f32) {
        let a = i as f32 / self.n as f32 * std::f32::consts::TAU;
        (a.sin(), -a.cos())
    }

    fn radius(&self, v: f64) -> f32 {
        (((v - self.d0) / (self.d1 - self.d0)) as f32).clamp(0.0, 1.0) * self.r
    }
}

/// What the labels of a radar chart show
struct RadarText {
    code: Option<String>,
    ticks: Vec<f64>,
    cats: Vec<String>,
    names: Vec<String>,
    vals: Vec<Vec<Option<f64>>>,
    cat_st: layout::Style,
    val_st: layout::Style,
}

/// Radar charts: the categories are spokes from the centre, clockwise from the top, and a
/// value is its distance from the centre (21.2.2.153 `radarChart`, 21.2.2.154 `radarStyle`)
pub(super) fn draw_radar(p: &Parsed, out: &mut Vec<SheetShape>, w: f32, h: f32) {
    let g = &p.groups[0];
    let (va, ca) = (&p.val_ax, &p.cat_ax);
    let n = p.series.iter().map(|s| s.val.num().len()).max().unwrap_or(0);
    if n < 3 {
        return;
    }
    let vals: Vec<Vec<Option<f64>>> = p
        .series
        .iter()
        .map(|s| {
            let mut v = s.val.num();
            v.resize(n, None);
            v
        })
        .collect();
    let (mut lo, mut hi) = (f64::MAX, f64::MIN);
    for v in vals.iter().flatten().flatten() {
        lo = lo.min(*v);
        hi = hi.max(*v);
    }
    if lo > hi {
        return;
    }
    // The value axis starts at 0 unless a value is below it
    let (mut d0, mut d1, step) = nice(lo.min(0.0), hi.max(0.0), 5);
    if let Some(m) = va.min {
        d0 = m;
    }
    if let Some(m) = va.max {
        d1 = m;
    }
    if d1 <= d0 {
        d1 = d0 + 1.0;
    }
    let first_fmt = p.series.first().and_then(|s| s.val.fmt.clone());
    let code = if va.linked || va.fmt.is_none() { first_fmt } else { va.fmt.clone() };
    let ticks = ticks_of(d0, d1, step);
    let cats = p.series.iter().find(|s| !s.cat.pts.is_empty()).map(|s| s.cat.clone()).unwrap_or_default();
    let cat_code = if ca.linked || ca.fmt.is_none() { cats.fmt.clone() } else { ca.fmt.clone() };
    let cat_labels = cat_texts(&cats, cat_code.as_deref(), n);
    let (cat_st, val_st) = (axis::axis_style(p, ca), axis::axis_style(p, va));
    let cat_pt = cat_st.pt;
    let names: Vec<String> = p.series.iter().enumerate().map(|(i, s)| if s.name.is_empty() { format!("Series{}", i + 1) } else { s.name.clone() }).collect();
    let colors: Vec<String> = (0..p.series.len()).map(|i| series_color(p, i)).collect();
    let entries = (0..p.series.len())
        .map(|k| {
            let mut e = Entry::square(names[k].clone(), colors[k].clone());
            if g.style != "filled" {
                let s = &p.series[k];
                e.line = Some(((!s.no_line).then(|| colors[k].clone()), s.line_w_pt.unwrap_or(1.8 * 72.0 / 96.0)));
                e.marker = series_marker(p, k, g.style == "marker");
            }
            e
        })
        .collect();
    let legend = Legend::new(p, entries);
    let title_bottom = draw_title(p, out, w, h);
    let plot = plot_rect(p, legend.leave(p, room(title_bottom, w, h), w), w, h);
    let (pl, pt_, pr, pb) = (plot.l, plot.t, plot.r, plot.b);
    if pr - pl < 20.0 || pb - pt_ < 20.0 {
        return;
    }
    // Room for the category labels around the web
    let lh = cat_pt * PX_PER_PT * 1.4;
    let widest = if ca.deleted { 0.0 } else { cat_labels.iter().map(|s| text_w(s, cat_pt)).fold(0.0, f32::max).min((pr - pl) * 0.25) + 8.0 };
    let (mx, my) = if ca.deleted { (6.0, 6.0) } else { (widest + 6.0, lh + 6.0) };
    let (cx, cy) = ((pl + pr) / 2.0, (pt_ + pb) / 2.0);
    let r = ((pr - pl) / 2.0 - mx).min((pb - pt_) / 2.0 - my);
    if r < 10.0 {
        return;
    }
    let wheel = Wheel { cx, cy, r, n, d0, d1 };
    let dir = |i: usize| wheel.dir(i);
    let radius = |v: f64| wheel.radius(v);
    let web = |rr: f32| -> Vec<(f32, f32)> {
        let mut pts: Vec<(f32, f32)> = (0..n).map(|i| (cx + rr * dir(i).0, cy + rr * dir(i).1)).collect();
        pts.push(pts[0]);
        pts
    };
    // Grid: one polygon for each tick of the value axis, and a spoke for each category
    let web_color = va.grid_color.as_deref().unwrap_or(axis::AXIS_COLOR);
    if va.grid {
        for t in ticks.iter().filter(|t| **t > d0) {
            if let Some(sp) = path(&web(radius(*t)), Some(web_color), None, va.grid_w.unwrap_or(0.5)) {
                out.push(sp);
            }
        }
    }
    if ca.line {
        for i in 0..n {
            out.push(seg(cx, cy, cx + r * dir(i).0, cy + r * dir(i).1, web_color, 0.5));
        }
    }
    for k in 0..p.series.len() {
        radar_series(p, out, &wheel, k, &vals[k], &colors[k]);
    }
    let text = RadarText { code, ticks, cats: cat_labels, names, vals, cat_st, val_st };
    radar_labels(p, out, &wheel, &text);
    legend.draw(p, out, (w, h), title_bottom, plot);
}

/// The series of a radar chart: a filled one fills the polygon, the others draw its outline
fn radar_series(p: &Parsed, out: &mut Vec<SheetShape>, wheel: &Wheel, k: usize, vals: &[Option<f64>], color: &str) {
    let (g, s) = (&p.groups[0], &p.series[k]);
    let Wheel { cx, cy, n, d0, d1, .. } = *wheel;
    let pts: Vec<(f32, f32)> = (0..n)
        .map(|i| {
            let rr = wheel.radius(vals[i].unwrap_or(0.0_f64.clamp(d0, d1)));
            (cx + rr * wheel.dir(i).0, cy + rr * wheel.dir(i).1)
        })
        .collect();
    let mut closed = pts.clone();
    closed.push(pts[0]);
    let lw = s.line_w_pt.unwrap_or(1.8 * 72.0 / 96.0);
    if g.style == "filled" {
        if let (false, Some(mut sp)) = (s.no_fill, path(&closed, None, Some(color), 0.0)) {
            sp.alpha = s.alpha.unwrap_or(1.0);
            out.push(sp);
        }
        if let (false, Some(l)) = (s.no_line, s.line_color.as_deref()) {
            if let Some(sp) = path(&closed, Some(l), None, lw) {
                out.push(sp);
            }
        }
    } else if !s.no_line {
        if let Some(sp) = path(&closed, Some(color), None, lw) {
            out.push(sp);
        }
    }
    if let Some(m) = series_marker(p, k, g.style == "marker") {
        for (i, (x, y)) in pts.iter().enumerate() {
            if vals[i].is_some() {
                m.draw(out, *x, *y);
            }
        }
    }
}

/// The value labels, the category labels and the data labels of a radar chart
fn radar_labels(p: &Parsed, out: &mut Vec<SheetShape>, wheel: &Wheel, text: &RadarText) {
    let (va, ca) = (&p.val_ax, &p.cat_ax);
    let Wheel { cx, cy, r, n, .. } = *wheel;
    let RadarText { code, ticks, cats: cat_labels, names, vals, cat_st, val_st } = text;
    let (cat_pt, val_pt) = (cat_st.pt, val_st.pt);
    let lh = cat_pt * PX_PER_PT * 1.4;
    let dir = |i: usize| wheel.dir(i);
    let radius = |v: f64| wheel.radius(v);
    // The value axis runs up the first spoke, with its labels on the left of it
    if !va.deleted {
        for t in ticks {
            let txt = fmt_num(*t, code.as_deref());
            let y = cy - radius(*t);
            let bw = text_w(&txt, val_pt) + 8.0;
            let ink_v = val_st.color.as_str();
            out.push(label(&txt, cx - 4.0 - bw, y - val_pt * PX_PER_PT * 0.7, bw, val_pt * PX_PER_PT * 1.4, book::HAlign::Right, val_pt, ink_v));
        }
    }
    // Category labels outside the web
    if !ca.deleted {
        let ink_c = cat_st.color.as_str();
        for (i, t) in cat_labels.iter().enumerate().take(n) {
            let (dx, dy) = dir(i);
            let (px, py) = (cx + (r + 6.0) * dx, cy + (r + 6.0) * dy);
            let bw = text_w(t, cat_pt) + 8.0;
            let (bx, al) = if dx > 0.3 {
                (px, book::HAlign::Left)
            } else if dx < -0.3 {
                (px - bw, book::HAlign::Right)
            } else {
                (px - bw / 2.0, book::HAlign::Center)
            };
            // Above the top spoke, below the bottom ones, level with the side ones
            let by = if dy < -0.3 { py - lh } else if dy > 0.3 { py } else { py - lh / 2.0 };
            out.push(label(t, bx, by, bw, lh, al, cat_pt, ink_c));
        }
    }
    // Data labels at the points
    for (k, s) in p.series.iter().enumerate() {
        let Some(dl) = eff_dl(p, k) else { continue };
        let lcode = dl.fmt.clone().or_else(|| s.val.fmt.clone()).or_else(|| code.clone());
        for i in 0..n {
            let Some(v) = vals[k][i] else { continue };
            let pt = LblPt { ser: &names[k], cat: &cat_labels[i], v, share: None, range: range_text(s, i), size: None };
            let Some(txt) = dl_text(dl, &pt, lcode.as_deref()) else { continue };
            let rr = radius(v) + 10.0;
            let st = layout::style(p, &dl.look, TEXT_PT);
            let mut l = centred_label(&txt, cx + rr * dir(i).0, cy + rr * dir(i).1, st.pt, &st.color);
            l.fill = dl.fill.clone();
            l.text_fmt.bold = st.bold;
            out.push(l);
        }
    }
}

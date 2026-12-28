//! Draws scatter and bubble charts: two value axes.
use super::layout::MID_TO_BASE;
use super::*;

/// A point of a scatter or bubble series; `None` where a cell is blank
type XyPoint = (Option<f64>, Option<f64>);

/// The ranges of the two value axes and the plot area they span
#[derive(Clone, Copy)]
struct Xy {
    x0: f64,
    x1: f64,
    y0: f64,
    y1: f64,
    plot: Rect,
}

impl Xy {
    fn x(&self, v: f64) -> f32 {
        self.plot.l + ((v - self.x0) / (self.x1 - self.x0)) as f32 * self.plot.w()
    }

    fn y(&self, v: f64) -> f32 {
        self.plot.b - ((v - self.y0) / (self.y1 - self.y0)) as f32 * self.plot.h()
    }
}

/// What the labels of the points show
struct XyText {
    x_code: Option<String>,
    y_code: Option<String>,
    names: Vec<String>,
}

/// Scatter charts: two value axes, lines and markers
pub(super) fn draw_scatter(p: &Parsed, out: &mut Vec<SheetShape>, w: f32, h: f32) {
    let g = &p.groups[0];
    // The x axis is the value axis at the bottom (or top); the first one when unsure
    let swap = matches!(p.val_ax.pos.as_str(), "l" | "r") && matches!(p.val_ax2.pos.as_str(), "b" | "t");
    let (xa, ya) = if swap { (&p.val_ax2, &p.val_ax) } else { (&p.val_ax, &p.val_ax2) };
    let ya = if p.n_val_ax < 2 { &p.val_ax } else { ya };
    // Points of every series: x from c:xVal (1, 2, 3 ... when it is not numeric)
    let data: Vec<Vec<(Option<f64>, Option<f64>)>> = p
        .series
        .iter()
        .map(|s| {
            let y = s.val.num();
            let x = s.x.num();
            let numeric = !s.x.pts.is_empty() && x.iter().all(|v| v.is_some());
            (0..y.len())
                .map(|i| (if numeric { x[i] } else { Some((i + 1) as f64) }, y[i]))
                .collect()
        })
        .collect();
    let (mut xlo, mut xhi, mut ylo, mut yhi) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
    for (px, py) in data.iter().flatten() {
        if let (Some(x), Some(y)) = (px, py) {
            xlo = xlo.min(*x);
            xhi = xhi.max(*x);
            ylo = ylo.min(*y);
            yhi = yhi.max(*y);
        }
    }
    if xlo > xhi {
        return;
    }
    let (mut x0, mut x1, xstep) = scatter_range(xlo, xhi);
    let (mut y0, mut y1, ystep) = scatter_range(ylo, yhi);
    if let Some(m) = xa.min { x0 = m }
    if let Some(m) = xa.max { x1 = m }
    if let Some(m) = ya.min { y0 = m }
    if let Some(m) = ya.max { y1 = m }
    if x1 <= x0 { x1 = x0 + 1.0 }
    if y1 <= y0 { y1 = y0 + 1.0 }
    let x_code = if xa.linked || xa.fmt.is_none() { p.series.first().and_then(|s| s.x.fmt.clone()) } else { xa.fmt.clone() };
    let y_code = if ya.linked || ya.fmt.is_none() { p.series.first().and_then(|s| s.val.fmt.clone()) } else { ya.fmt.clone() };
    let xt = ticks_of(x0, x1, xstep);
    let yt = ticks_of(y0, y1, ystep);
    let xt_text: Vec<String> = xt.iter().map(|v| fmt_num(*v, x_code.as_deref())).collect();
    let yt_text: Vec<String> = yt.iter().map(|v| fmt_num(*v, y_code.as_deref())).collect();
    let (x_st, y_st) = (axis::axis_style(p, xa), axis::axis_style(p, ya));
    let names: Vec<String> = p.series.iter().enumerate().map(|(i, s)| if s.name.is_empty() { format!("Series{}", i + 1) } else { s.name.clone() }).collect();
    let colors: Vec<String> = (0..p.series.len()).map(|i| series_color(p, i)).collect();
    let entries = (0..p.series.len())
        .map(|k| {
            let mut e = Entry::square(names[k].clone(), colors[k].clone());
            if g.kind != Kind::Bubble {
                let s = &p.series[k];
                let lined = !s.no_line && g.style != "marker" && g.style != "none";
                e.line = Some((lined.then(|| colors[k].clone()), s.line_w_pt.unwrap_or(1.8 * 72.0 / 96.0)));
                e.marker = series_marker(p, k, !matches!(g.style.as_str(), "line" | "smooth" | "none"));
            }
            e
        })
        .collect();
    let legend = Legend::new(p, entries);
    let title_bottom = draw_title(p, out, w, h);
    let outer = legend.leave(p, room(title_bottom, w, h), w);
    let y_wide = yt_text.iter().map(|s| y_st.width(s)).fold(0.0, f32::max);
    let auto = Rect {
        l: outer.l + if ya.deleted { 0.0 } else { y_wide + axis::VALUE_GAP * y_st.px() },
        b: outer.b - if xa.deleted { 0.0 } else { (1.9 * x_st.px() - 5.0 * PX_PER_PT).max(0.0) },
        ..outer
    };
    let plot = plot_rect(p, auto, w, h);
    let (pl, pt_, pr, pb) = (plot.l, plot.t, plot.r, plot.b);
    if pr - pl < 20.0 || pb - pt_ < 20.0 {
        return;
    }
    let xy = Xy { x0, x1, y0, y1, plot };
    scatter_axes(p, out, &xy, (xa, ya), (&xt, &xt_text), (&yt, &yt_text), (w, h));
    let text = XyText { x_code, y_code, names };
    let max_size = largest_bubble(p, &data);
    let d_max = 0.25 * (pr - pl).min(pb - pt_) * (g.bubble_scale / 100.0) as f32;
    for k in 0..p.series.len() {
        if g.kind != Kind::Bubble {
            scatter_series(p, out, &xy, &text, k, &data[k], &colors[k]);
        } else if max_size > 0.0 {
            bubbles(p, out, &xy, &text, k, &data[k], &colors[k], (max_size, d_max));
        }
    }
    legend.draw(p, out, (w, h), title_bottom, plot);
}

/// The grid, the labels, the titles and the lines of the two value axes
fn scatter_axes(
    p: &Parsed,
    out: &mut Vec<SheetShape>,
    xy: &Xy,
    (xa, ya): (&Axis, &Axis),
    (xt, xt_text): (&[f64], &[String]),
    (yt, yt_text): (&[f64], &[String]),
    (w, h): (f32, f32),
) {
    let Xy { x0, x1, y0, y1, plot } = *xy;
    let (pl, pt_, pr, pb) = (plot.l, plot.t, plot.r, plot.b);
    let (x_st, y_st) = (axis::axis_style(p, xa), axis::axis_style(p, ya));
    let xm = |v: f64| xy.x(v);
    let ym = |v: f64| xy.y(v);
    for (v, txt) in yt.iter().zip(yt_text) {
        let y = ym(*v);
        ya.grid_line(out, pl, y, pr, y);
        if !ya.deleted {
            let base = y + MID_TO_BASE * y_st.px();
            out.push(y_st.label(txt, pl - axis::VALUE_GAP * y_st.px(), base, book::HAlign::Right));
        }
    }
    for (v, txt) in xt.iter().zip(xt_text) {
        let x = xm(*v);
        xa.grid_line(out, x, pt_, x, pb);
        if !xa.deleted {
            out.push(x_st.label(txt, x, pb + 1.75 * x_st.px(), book::HAlign::Center));
        }
    }
    for (a, upright) in [(xa, false), (ya, true)] {
        if let Some(t) = a.title.as_ref().filter(|_| !a.deleted) {
            draw_axis_title(p, t, out, plot, (w, h), upright, false);
        }
    }
    // The axes cross at zero when the range holds it
    if !xa.deleted && xa.line {
        let y = ym(0.0_f64.clamp(y0, y1));
        let (color, width) = xa.line_look();
        out.push(seg(pl, y, pr, y, color, width));
    }
    if !ya.deleted && ya.line {
        let x = xm(0.0_f64.clamp(x0, x1));
        let (color, width) = ya.line_look();
        out.push(seg(x, pt_, x, pb, color, width));
    }
}

/// The size of point `i`: 1 for a series without sizes
fn bubble_size(s: &Series, i: usize) -> Option<f64> {
    if s.size.pts.is_empty() {
        return Some(1.0);
    }
    s.size.num().get(i).copied().flatten()
}

/// The largest size of all bubbles (0 for a chart without bubbles)
fn largest_bubble(p: &Parsed, data: &[Vec<XyPoint>]) -> f64 {
    let g = &p.groups[0];
    if g.kind != Kind::Bubble {
        return 0.0;
    }
    let mut m = 0.0_f64;
    for (k, s) in p.series.iter().enumerate() {
        for i in 0..data[k].len() {
            if let Some(z) = bubble_size(s, i).filter(|z| *z > 0.0 || (g.show_neg && *z != 0.0)) {
                m = m.max(z.abs());
            }
        }
    }
    m
}

/// The bubbles of series `k`, with their labels. The largest one is a quarter of the shorter
/// side of the plot at a scale of 100% (not given by ECMA-376, which only names the scale;
/// 21.2.2.21)
#[allow(clippy::too_many_arguments)]
fn bubbles(p: &Parsed, out: &mut Vec<SheetShape>, xy: &Xy, text: &XyText, k: usize, points: &[XyPoint], color: &str, (max_size, d_max): (f64, f32)) {
    let (g, s) = (&p.groups[0], &p.series[k]);
    let XyText { x_code, y_code, names } = text;
    let text_color = ink(p);
    let xm = |v: f64| xy.x(v);
    let ym = |v: f64| xy.y(v);
    for (i, (px, py)) in points.iter().enumerate() {
        let (Some(x), Some(y)) = (px, py) else { continue };
        let Some(z) = bubble_size(s, i).filter(|z| *z != 0.0 && (*z > 0.0 || g.show_neg)) else { continue };
        let rel = z.abs() / max_size;
        let d = d_max * (if g.size_is_width { rel } else { rel.sqrt() }) as f32;
        let (cx, cy) = (xm(*x), ym(*y));
        let mut sp = shape("ellipse", cx - d / 2.0, cy - d / 2.0, d, d);
        // A negative bubble is white with the outline of the series
        sp.fill = Some(if z < 0.0 { "FFFFFF".into() } else { color.to_string() });
        sp.alpha = if z < 0.0 { 1.0 } else { s.alpha.unwrap_or(1.0) };
        let ln = if z < 0.0 { Some(color.to_string()) } else if s.no_line { None } else { s.line_color.clone() };
        if let Some(l) = ln {
            sp.line = Some(l);
            sp.line_w = s.line_w_pt.unwrap_or(0.75);
            sp.line_alpha = Some(1.0);
        }
        out.push(sp);
        if let Some(dl) = eff_dl(p, k) {
            let code = dl.fmt.clone().or_else(|| y_code.clone());
            let xt = fmt_num(*x, x_code.as_deref());
            let pt = LblPt { ser: &names[k], cat: &xt, v: *y, share: None, range: range_text(s, i), size: Some(z) };
            if let Some(txt) = dl_text(dl, &pt, code.as_deref()) {
                let (lw_, lh_) = (text_w(&txt, 9.0) + 8.0, 9.0 * PX_PER_PT * 1.4);
                // The default position of a bubble label is to the right
                let (lx, ly) = match dl.pos.as_deref().unwrap_or("r") {
                    "ctr" => (cx, cy),
                    "l" => (cx - d / 2.0 - lw_ / 2.0, cy),
                    "t" => (cx, cy - d / 2.0 - lh_ / 2.0),
                    "b" => (cx, cy + d / 2.0 + lh_ / 2.0),
                    _ => (cx + d / 2.0 + lw_ / 2.0, cy),
                };
                let col = if dl.pos.as_deref() == Some("ctr") { contrast(color) } else { text_color };
                let mut l = centred_label(&txt, lx, ly, 9.0, col);
                l.fill = dl.fill.clone();
                out.push(l);
            }
        }
    }
}

/// The line, the markers and the labels of series `k` of a scatter chart
fn scatter_series(p: &Parsed, out: &mut Vec<SheetShape>, xy: &Xy, text: &XyText, k: usize, points: &[XyPoint], color: &str) {
    let (g, s) = (&p.groups[0], &p.series[k]);
    let XyText { x_code, y_code, names } = text;
    let text_color = ink(p);
    let xm = |v: f64| xy.x(v);
    let ym = |v: f64| xy.y(v);
    let lw = s.line_w_pt.unwrap_or(1.8 * 72.0 / 96.0);
    // `c:scatterStyle` is a hint: the series' own line and marker settings win
    let line_on = !s.no_line && !matches!(g.style.as_str(), "marker" | "none") || (s.line_w_pt.is_some() && !s.no_line);
    let sym = match s.symbol.as_deref() {
        Some("none") => None,
        Some("auto") | None => {
            if s.symbol.is_none() && matches!(g.style.as_str(), "line" | "smooth" | "none") {
                None
            } else {
                Some(AUTO_SYMBOLS[k % AUTO_SYMBOLS.len()])
            }
        }
        Some(o) => Some(o),
    };
    if line_on {
        // The series' own `c:smooth` wins; without one the style `smooth` asks for it
        let smooth = s.smooth.unwrap_or(matches!(g.style.as_str(), "smooth" | "smoothMarker"));
        let emit = |run: &[(f32, f32)], out: &mut Vec<SheetShape>| {
            let pts = if smooth { smooth_run(run) } else { run.to_vec() };
            if let Some(sp) = path(&pts, Some(color), None, lw) {
                out.push(sp);
            }
        };
        let mut run: Vec<(f32, f32)> = Vec::new();
        for (px, py) in points {
            match (px, py) {
                (Some(x), Some(y)) => run.push((xm(*x), ym(*y))),
                _ => {
                    emit(&run, out);
                    run.clear();
                }
            }
        }
        emit(&run, out);
    }
    if let Some(sym) = sym {
        let size = s.marker_size.unwrap_or(5.0) * PX_PER_PT;
        let mc = s.marker_fill.clone().unwrap_or_else(|| color.to_string());
        for (px, py) in points {
            if let (Some(x), Some(y)) = (px, py) {
                marker(out, sym, xm(*x), ym(*y), size, &mc);
            }
        }
    }
    if let Some(dl) = eff_dl(p, k) {
        let code = dl.fmt.clone().or_else(|| y_code.clone());
        for (i, (px, py)) in points.iter().enumerate() {
            let (Some(x), Some(y)) = (px, py) else { continue };
            // The category name of a scatter label is the X value
            let xt = fmt_num(*x, x_code.as_deref());
            let pt = LblPt { ser: &names[k], cat: &xt, v: *y, share: None, range: range_text(s, i), size: None };
            if let Some(txt) = dl_text(dl, &pt, code.as_deref()) {
                let mut l = centred_label(&txt, xm(*x), ym(*y) - 10.0, 9.0, text_color);
                l.fill = dl.fill.clone();
                out.push(l);
            }
        }
    }
}

//! Reading a chart part (`xl/charts/chartN.xml`, ECMA-376 21.2) into the shapes
//! that the app and the PDF already draw.
//!
//! The shapes are display copies, as for SmartArt: the original drawing and chart
//! parts are carried over by a save, so the chart in the saved file is the original.
//! Line charts and area charts (`c:lineChart`, `c:areaChart`; grouping standard,
//! stacked and percentStacked) are drawn. Other chart types return `None`, and the
//! caller reports the chart as not shown.
//!
//! The values come from the caches of the series (`c:numCache`, `c:strCache`,
//! 21.2.2.122, 21.2.2.200), which hold the values the chart was saved with.
//!
//! The layout is the one of `officework.chart` (axes, grid lines, ticks), so a chart
//! made in the app and a chart read from a file look alike.

use book::{PathPoint, SheetShape, Value};
use quick_xml::events::Event;
use quick_xml::Reader;

use super::read::{attr, local};

/// Default series colours when a series names none (Office accent order)
/// Pixels (96 dpi) in a point; label boxes are sized from the text in px
const PX_PER_PT: f32 = 96.0 / 72.0;

const PALETTE: [&str; 6] = ["4472C4", "ED7D31", "A5A5A5", "FFC000", "5B9BD5", "70AD47"];

#[derive(Default, Clone)]
struct Pts {
    /// (index, text)
    pts: Vec<(usize, String)>,
    count: usize,
    fmt: Option<String>,
}

impl Pts {
    fn num(&self) -> Vec<Option<f64>> {
        let mut v = vec![None; self.count.max(self.pts.iter().map(|p| p.0 + 1).max().unwrap_or(0))];
        for (i, t) in &self.pts {
            v[*i] = t.trim().parse::<f64>().ok();
        }
        v
    }
}

#[derive(Default)]
struct Series {
    name: String,
    color: Option<String>,
    line_w_pt: Option<f32>,
    no_line: bool,
    cat: Pts,
    val: Pts,
}

#[derive(Default)]
struct Axis {
    deleted: bool,
    fmt: Option<String>,
    linked: bool,
    grid: bool,
    min: Option<f64>,
    max: Option<f64>,
    line: bool,
    pt: Option<f32>,
}

#[derive(Default)]
pub(super) struct Parsed {
    area: bool,
    grouping: String,
    title: Option<String>,
    series: Vec<Series>,
    date_ax: bool,
    mid_cat: bool,
    cat_ax: Axis,
    val_ax: Axis,
    legend: Option<String>,
    frame_fill: Option<String>,
    frame_line: Option<String>,
    supported: bool,
    other_type: bool,
}

fn parse(xml: &str, theme: &[String]) -> Parsed {
    let mut p = Parsed { supported: false, ..Default::default() };
    p.cat_ax.line = true;
    p.val_ax.line = true;
    let mut r = Reader::from_str(xml);
    r.config_mut().trim_text(false);
    let mut path: Vec<Vec<u8>> = Vec::new();
    let mut cur: Option<Series> = None;
    let mut in_pt = false;
    let mut pt_idx = 0usize;
    let mut text = String::new();
    // Which axis the current element belongs to: 0 none, 1 category, 2 value
    let mut ax = 0u8;
    let mut title_text = String::new();
    loop {
        match r.read_event() {
            Ok(Event::Eof) | Err(_) => break,
            Ok(ev @ (Event::Start(_) | Event::Empty(_))) => {
                let is_empty = matches!(ev, Event::Empty(_));
                let (Event::Start(e) | Event::Empty(e)) = ev else { continue };
                let name = local(e.name().as_ref()).to_vec();
                let n = name.as_slice();
                let in_ser = cur.is_some();
                let parent = path.last().map(|v| v.as_slice()).unwrap_or(b"");
                match n {
                    b"lineChart" | b"areaChart" => {
                        p.supported = true;
                        p.area = n == b"areaChart";
                    }
                    b"barChart" | b"bar3DChart" | b"pieChart" | b"pie3DChart" | b"doughnutChart"
                    | b"scatterChart" | b"bubbleChart" | b"radarChart" | b"stockChart"
                    | b"surfaceChart" | b"surface3DChart" | b"line3DChart" | b"area3DChart"
                    | b"ofPieChart" => p.other_type = true,
                    b"grouping" if !in_ser => p.grouping = attr(&e, "val").unwrap_or_default(),
                    b"ser" => cur = Some(Series::default()),
                    b"dateAx" => {
                        ax = 1;
                        p.date_ax = true;
                    }
                    b"catAx" => ax = 1,
                    b"valAx" => ax = 2,
                    b"delete" if ax != 0 => {
                        let d = attr(&e, "val").map(|v| v != "0" && v != "false").unwrap_or(true);
                        if ax == 1 { p.cat_ax.deleted = d } else { p.val_ax.deleted = d }
                    }
                    b"numFmt" if ax != 0 => {
                        let a = if ax == 1 { &mut p.cat_ax } else { &mut p.val_ax };
                        a.fmt = attr(&e, "formatCode");
                        a.linked = attr(&e, "sourceLinked").is_some_and(|v| v == "1" || v == "true");
                    }
                    b"majorGridlines" if ax == 2 => p.val_ax.grid = true,
                    b"majorGridlines" if ax == 1 => p.cat_ax.grid = true,
                    b"min" if ax != 0 && path.iter().any(|x| x == b"scaling") => {
                        let v = attr(&e, "val").and_then(|v| v.parse().ok());
                        if ax == 1 { p.cat_ax.min = v } else { p.val_ax.min = v }
                    }
                    b"max" if ax != 0 && path.iter().any(|x| x == b"scaling") => {
                        let v = attr(&e, "val").and_then(|v| v.parse().ok());
                        if ax == 1 { p.cat_ax.max = v } else { p.val_ax.max = v }
                    }
                    b"noFill" if ax != 0 && parent == b"ln" && path.iter().rev().nth(1).is_some_and(|x| x == b"spPr") => {
                        if ax == 1 { p.cat_ax.line = false } else { p.val_ax.line = false }
                    }
                    b"defRPr" if ax != 0 => {
                        let sz = attr(&e, "sz").and_then(|v| v.parse::<f32>().ok()).map(|v| v / 100.0);
                        if ax == 1 { p.cat_ax.pt = sz } else { p.val_ax.pt = sz }
                    }
                    b"crossBetween" => p.mid_cat = attr(&e, "val").as_deref() == Some("midCat"),
                    b"legendPos" => p.legend = Some(attr(&e, "val").unwrap_or_else(|| "r".into())),
                    b"legend" if p.legend.is_none() => p.legend = Some("r".into()),
                    b"pt" => {
                        in_pt = true;
                        pt_idx = attr(&e, "idx").and_then(|v| v.parse().ok()).unwrap_or(0);
                        text.clear();
                    }
                    b"ptCount" => {
                        let c = attr(&e, "val").and_then(|v| v.parse().ok()).unwrap_or(0);
                        if let Some(s) = cur.as_mut() {
                            match (path.iter().any(|x| x == b"val"), path.iter().any(|x| x == b"cat")) {
                                (true, _) => s.val.count = c,
                                (_, true) => s.cat.count = c,
                                _ => {}
                            }
                        }
                    }
                    b"srgbClr" | b"schemeClr" | b"sysClr" => {
                        let c = match n {
                            b"srgbClr" => attr(&e, "val").map(|v| v.to_uppercase()),
                            b"sysClr" => attr(&e, "lastClr").map(|v| v.to_uppercase()),
                            _ => attr(&e, "val").and_then(|v| scheme_index(&v)).and_then(|i| theme.get(i).cloned()),
                        };
                        let in_sppr = path.iter().any(|x| x == b"spPr");
                        let in_ln = path.iter().any(|x| x == b"ln");
                        let in_tx = path.iter().any(|x| x == b"tx");
                        let in_ax = ax != 0;
                        let in_legend = path.iter().any(|x| x == b"legend");
                        if let Some(c) = c {
                            if let Some(s) = cur.as_mut() {
                                if in_sppr && !in_tx && path.iter().any(|x| x == b"solidFill") {
                                    // The area is filled by `a:solidFill`, the line by `a:ln`;
                                    // the other one is only a fallback
                                    if p.area != in_ln || s.color.is_none() {
                                        s.color = Some(c);
                                    }
                                }
                            } else if !in_ax && !in_legend && in_sppr && path.iter().any(|x| x == b"solidFill")
                                && path.get(1).is_some_and(|x| x == b"chartSpace")
                                && !path.iter().any(|x| x == b"chart")
                            {
                                if in_ln { p.frame_line = Some(c) } else { p.frame_fill = Some(c) }
                            }
                        }
                    }
                    b"ln" if in_ser => {
                        if let (Some(s), Some(w)) = (cur.as_mut(), attr(&e, "w").and_then(|v| v.parse::<f32>().ok())) {
                            s.line_w_pt = Some(w / 12700.0);
                        }
                    }
                    b"title" if !in_ser && ax == 0 => title_text.clear(),
                    _ => {}
                }
                if n == b"noFill" && cur.is_some() && parent == b"ln" {
                    if let Some(s) = cur.as_mut() { s.no_line = true }
                }
                // A self-closing element has no end event to pop the path
                if !is_empty {
                    path.push(name);
                }
            }
            Ok(Event::Text(t)) => {
                let s = t.unescape().map(|c| c.to_string()).unwrap_or_default();
                if in_pt {
                    text.push_str(&s);
                } else if ax == 0 && path.last().is_some_and(|x| x == b"t") && path.iter().any(|x| x == b"title") {
                    title_text.push_str(&s);
                } else if path.last().is_some_and(|x| x == b"formatCode") {
                    if let Some(c) = cur.as_mut() {
                        if path.iter().any(|x| x == b"cat") {
                            c.cat.fmt = Some(s);
                        } else if path.iter().any(|x| x == b"val") {
                            c.val.fmt = Some(s);
                        }
                    }
                }
            }
            Ok(Event::End(e)) => {
                let name = local(e.name().as_ref()).to_vec();
                path.pop();
                match name.as_slice() {
                    b"pt" if in_pt => {
                        in_pt = false;
                        if let Some(s) = cur.as_mut() {
                            let in_tx = path.iter().any(|x| x == b"tx");
                            let in_cat = path.iter().any(|x| x == b"cat");
                            let in_val = path.iter().any(|x| x == b"val");
                            let t = std::mem::take(&mut text);
                            if in_tx {
                                s.name = t;
                            } else if in_cat {
                                s.cat.pts.push((pt_idx, t));
                            } else if in_val {
                                s.val.pts.push((pt_idx, t));
                            }
                        }
                    }
                    b"ser" => {
                        if let Some(s) = cur.take() {
                            p.series.push(s);
                        }
                    }
                    b"dateAx" | b"catAx" | b"valAx" => ax = 0,
                    b"title" if cur.is_none() && ax == 0 && p.title.is_none() && !title_text.is_empty() => {
                        p.title = Some(std::mem::take(&mut title_text));
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    p
}

fn scheme_index(n: &str) -> Option<usize> {
    Some(match n {
        "bg1" | "lt1" => 0,
        "tx1" | "dk1" => 1,
        "bg2" | "lt2" => 2,
        "tx2" | "dk2" => 3,
        "accent1" => 4,
        "accent2" => 5,
        "accent3" => 6,
        "accent4" => 7,
        "accent5" => 8,
        "accent6" => 9,
        "hlink" => 10,
        "folHlink" => 11,
        _ => return None,
    })
}

/// The tick values of an axis between `lo` and `hi`: steps of 1, 2, 2.5, 5 times a
/// power of ten, about `n` of them. The ends move out to a multiple of the step.
fn nice(lo: f64, hi: f64, n: usize) -> (f64, f64, f64) {
    let (lo, hi) = if hi > lo { (lo, hi) } else { (lo, lo + 1.0) };
    let rough = (hi - lo) / n.max(1) as f64;
    let mag = 10f64.powf(rough.log10().floor());
    let step = [1.0, 2.0, 2.5, 5.0, 10.0]
        .iter()
        .map(|m| m * mag)
        .find(|s| rough <= *s * (1.0 + 1e-9))
        .unwrap_or(mag * 10.0);
    ((lo / step).floor() * step, (hi / step).ceil() * step, step)
}

fn shape(kind: &str, x: f32, y: f32, w: f32, h: f32) -> SheetShape {
    SheetShape {
        kind: kind.into(),
        dx_px: x,
        dy_px: y,
        width_px: w,
        height_px: h,
        line_w: 0.0,
        ..Default::default()
    }
}

fn label(text: &str, x: f32, y: f32, w: f32, h: f32, align: book::HAlign, pt: f32, color: &str) -> SheetShape {
    let mut s = shape("rect", x, y, w, h);
    s.text = Some(text.to_string());
    s.text_fmt.align = align;
    s.text_fmt.size_pt = Some(pt);
    s.text_fmt.ins_mm = (0.0, 0.0, 0.0, 0.0);
    s.text_fmt.color = Some(color.to_string());
    s
}

fn seg(x1: f32, y1: f32, x2: f32, y2: f32, color: &str, w: f32) -> SheetShape {
    let mut s = shape("line", x1.min(x2), y1.min(y2), (x2 - x1).abs().max(0.001), (y2 - y1).abs().max(0.001));
    s.line = Some(color.into());
    s.line_w = w;
    // `line` runs from the top left to the bottom right unless flipped
    s.flip_v = (y2 < y1) != (x2 < x1);
    s
}

/// A path through `pts` (px inside the chart). Points are held as 0..1 of the box.
fn path(pts: &[(f32, f32)], line: Option<&str>, fill: Option<&str>, line_w: f32) -> Option<SheetShape> {
    if pts.len() < 2 {
        return None;
    }
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for p in pts {
        x0 = x0.min(p.0);
        y0 = y0.min(p.1);
        x1 = x1.max(p.0);
        y1 = y1.max(p.1);
    }
    let (w, h) = ((x1 - x0).max(0.001), (y1 - y0).max(0.001));
    let mut s = shape("path", x0, y0, w, h);
    s.points = pts
        .iter()
        .map(|p| PathPoint { at: ((p.0 - x0) / w, (p.1 - y0) / h), ..Default::default() })
        .collect();
    s.line = line.map(String::from);
    s.fill = fill.map(String::from);
    s.line_w = if line.is_some() { line_w } else { 0.0 };
    Some(s)
}

/// Date serial → text with the axis code. `Value::Number` through the shared formatter.
fn fmt_num(v: f64, code: Option<&str>) -> String {
    book::format_value(&Value::Number(v), code, false)
}

/// The chart in `xml`, or `None` for a chart type that is not drawn (only line and
/// area charts are)
pub(super) fn read_chart(xml: &str, theme: &[String]) -> Option<Parsed> {
    let p = parse(xml, theme);
    (p.supported && !p.other_type && !p.series.is_empty()).then_some(p)
}

/// The shapes of a chart, relative to the top left of its frame. `w` and `h` are the
/// size of the frame (px).
pub(super) fn draw_parsed(p: &Parsed, w: f32, h: f32) -> Vec<SheetShape> {
    if w < 40.0 || h < 40.0 {
        return Vec::new();
    }
    let mut out: Vec<SheetShape> = Vec::new();
    let text_color = "595959";
    let mut frame = shape("rect", 0.0, 0.0, w, h);
    frame.fill = Some(p.frame_fill.clone().unwrap_or_else(|| "FFFFFF".into()));
    frame.line = Some(p.frame_line.clone().unwrap_or_else(|| "D0D0D0".into()));
    frame.line_w = 0.8;
    out.push(frame);

    let n_cat = p.series.iter().map(|s| s.val.num().len()).max().unwrap_or(0);
    if n_cat == 0 {
        return out;
    }
    // ── values by series, stacked as the grouping asks ────────────────
    let stacked = p.grouping == "stacked" || p.grouping == "percentStacked";
    let percent = p.grouping == "percentStacked";
    let vals: Vec<Vec<Option<f64>>> = p
        .series
        .iter()
        .map(|s| {
            let mut v = s.val.num();
            v.resize(n_cat, None);
            v
        })
        .collect();
    // (lower, upper) of each series at each category
    let mut bands: Vec<Vec<(f64, f64)>> = vec![vec![(0.0, 0.0); n_cat]; vals.len()];
    if stacked {
        for i in 0..n_cat {
            let total: f64 = vals.iter().map(|v| v[i].unwrap_or(0.0).abs()).sum();
            let mut acc = 0.0;
            for (k, v) in vals.iter().enumerate() {
                let mut x = v[i].unwrap_or(0.0);
                if percent {
                    x = if total > 0.0 { x.abs() / total } else { 0.0 };
                }
                bands[k][i] = (acc, acc + x);
                acc += x;
            }
        }
    } else {
        for (k, v) in vals.iter().enumerate() {
            for i in 0..n_cat {
                bands[k][i] = (0.0, v[i].unwrap_or(0.0));
            }
        }
    }
    let (mut lo, mut hi) = (f64::MAX, f64::MIN);
    for (k, b) in bands.iter().enumerate() {
        for (i, x) in b.iter().enumerate() {
            if vals[k][i].is_some() || stacked {
                lo = lo.min(x.1).min(x.0);
                hi = hi.max(x.1).max(x.0);
            }
        }
    }
    if lo > hi {
        lo = 0.0;
        hi = 1.0;
    }
    // The axis starts at 0 unless a value is below it
    let lo = if p.area || lo > 0.0 { lo.min(0.0) } else { lo };
    let (mut d0, mut d1, step) = if percent {
        (0.0, 1.0, 0.2)
    } else {
        nice(lo, hi, 5)
    };
    if let Some(m) = p.val_ax.min {
        d0 = m;
    }
    if let Some(m) = p.val_ax.max {
        d1 = m;
    }
    if d1 <= d0 {
        d1 = d0 + 1.0;
    }
    // ── labels and the room they take ─────────────────────────────────
    let val_code = if p.val_ax.linked || p.val_ax.fmt.is_none() {
        p.series.first().and_then(|s| s.val.fmt.clone())
    } else {
        p.val_ax.fmt.clone()
    };
    let mut ticks: Vec<f64> = Vec::new();
    let mut t = (d0 / step).ceil() * step;
    while t <= d1 + step * 1e-9 && ticks.len() < 60 {
        ticks.push((t * 1e9).round() / 1e9);
        t += step;
    }
    let val_pt = p.val_ax.pt.unwrap_or(9.0);
    let cat_pt = p.cat_ax.pt.unwrap_or(9.0);
    let tick_text: Vec<String> = ticks.iter().map(|v| fmt_num(*v, val_code.as_deref())).collect();
    let widest = tick_text.iter().map(|s| s.chars().count()).max().unwrap_or(1) as f32;
    let left = if p.val_ax.deleted { 10.0 } else { 10.0 + widest * val_pt * PX_PER_PT * 0.6 };
    let mut top = if p.title.is_some() { 30.0 } else { 12.0 };
    let mut bottom = if p.cat_ax.deleted { 10.0 } else { 10.0 + cat_pt * PX_PER_PT * 1.4 };
    let mut right = 14.0;
    let legend_pt = 9.0;
    let names: Vec<String> = p.series.iter().enumerate()
        .map(|(i, s)| if s.name.is_empty() { format!("Series{}", i + 1) } else { s.name.clone() })
        .collect();
    let colors: Vec<String> = p.series.iter().enumerate()
        .map(|(i, s)| s.color.clone().unwrap_or_else(|| PALETTE[i % PALETTE.len()].to_string()))
        .collect();
    let legend_w = names.iter().map(|s| s.chars().count()).max().unwrap_or(1) as f32 * legend_pt * PX_PER_PT * 0.6 + 26.0;
    // Rows of a legend above or below the plot: the entries wrap at the chart's width
    let rows: Vec<Vec<usize>> = {
        let item = |s: &String| s.chars().count() as f32 * legend_pt * PX_PER_PT * 0.6 + 24.0;
        let mut rows: Vec<Vec<usize>> = vec![Vec::new()];
        let mut used = 0.0;
        for (i, nm) in names.iter().enumerate() {
            let wi = item(nm);
            if used + wi > w - 8.0 && !rows.last().is_some_and(|r| r.is_empty()) {
                rows.push(Vec::new());
                used = 0.0;
            }
            used += wi;
            rows.last_mut().expect("a row").push(i);
        }
        rows
    };
    let legend_h = 6.0 + rows.len() as f32 * 18.0;
    match p.legend.as_deref() {
        Some("b") => bottom += legend_h,
        Some("t") => top += legend_h,
        Some("l") => {}
        Some(_) => right += legend_w,
        None => {}
    }
    let left = if p.legend.as_deref() == Some("l") { left + legend_w } else { left };
    let (pl, pt_, pr, pb) = (left, top, w - right, h - bottom);
    if pr - pl < 20.0 || pb - pt_ < 20.0 {
        return out;
    }
    let y_of = |v: f64| -> f32 { pb - ((v - d0) / (d1 - d0)) as f32 * (pb - pt_) };

    // ── title ────────────────────────────────────────────────────────
    if let Some(t) = &p.title {
        out.push(label(t, 0.0, 4.0, w, 26.0, book::HAlign::Center, 14.0, text_color));
    }
    // ── grid, value axis ─────────────────────────────────────────────
    for (v, txt) in ticks.iter().zip(&tick_text) {
        let y = y_of(*v);
        if p.val_ax.grid {
            out.push(seg(pl, y, pr, y, "D9D9D9", 0.5));
        }
        if !p.val_ax.deleted {
            out.push(label(txt, 0.0, y - val_pt * PX_PER_PT * 0.7, pl - 6.0, val_pt * PX_PER_PT * 1.4, book::HAlign::Right, val_pt, text_color));
        }
    }
    if !p.cat_ax.deleted && p.cat_ax.line {
        out.push(seg(pl, pb, pr, pb, "D9D9D9", 0.8));
    }
    // ── category positions ───────────────────────────────────────────
    let cats = p.series.iter().find(|s| !s.cat.pts.is_empty()).map(|s| s.cat.clone()).unwrap_or_default();
    let cat_num: Vec<Option<f64>> = if cats.pts.is_empty() { Vec::new() } else { cats.num() };
    let dates = p.date_ax && cat_num.len() == n_cat && cat_num.iter().all(|c| c.is_some());
    let (c0, c1) = if dates {
        let v: Vec<f64> = cat_num.iter().flatten().copied().collect();
        (v.iter().cloned().fold(f64::MAX, f64::min), v.iter().cloned().fold(f64::MIN, f64::max))
    } else {
        (0.0, 0.0)
    };
    let between = !dates && !p.mid_cat && !p.area;
    let x_of = |i: usize| -> f32 {
        if dates {
            let v = cat_num[i].unwrap_or(c0);
            let t = if c1 > c0 { ((v - c0) / (c1 - c0)) as f32 } else { 0.5 };
            pl + t * (pr - pl)
        } else if between {
            pl + (i as f32 + 0.5) / n_cat as f32 * (pr - pl)
        } else if n_cat > 1 {
            pl + i as f32 / (n_cat - 1) as f32 * (pr - pl)
        } else {
            (pl + pr) / 2.0
        }
    };
    // ── category axis labels ─────────────────────────────────────────
    if !p.cat_ax.deleted {
        let code = if p.cat_ax.linked || p.cat_ax.fmt.is_none() { cats.fmt.clone() } else { p.cat_ax.fmt.clone() };
        let ly = pb + 4.0;
        let lh = cat_pt * PX_PER_PT * 1.4;
        if dates {
            // Whole days: a step of 1, 7, 14, 30, 61, 91, 182 or 365 days (times 2 or 5)
            // that leaves about six labels
            let span = c1 - c0;
            let want = span / 6.0;
            let unit = [1.0, 7.0, 14.0, 30.0, 61.0, 91.0, 182.0, 365.0, 730.0, 1826.0, 3652.0]
                .iter().copied().find(|u| *u >= want).unwrap_or(3652.0);
            let mut v = c0;
            while v <= c1 + 1e-9 {
                let x = pl + ((v - c0) / (c1 - c0).max(1.0)) as f32 * (pr - pl);
                let txt = fmt_num(v, code.as_deref());
                let bw = txt.chars().count() as f32 * cat_pt * PX_PER_PT * 0.6 + 10.0;
                let (bx, al) = if x - bw / 2.0 < 0.0 { (0.0, book::HAlign::Left) }
                    else if x + bw / 2.0 > w { (w - bw, book::HAlign::Right) }
                    else { (x - bw / 2.0, book::HAlign::Center) };
                out.push(label(&txt, bx, ly, bw, lh, al, cat_pt, text_color));
                v += unit;
            }
        } else {
            let labels: Vec<String> = (0..n_cat)
                .map(|i| match cats.pts.iter().find(|q| q.0 == i) {
                    Some((_, t)) => match t.parse::<f64>() {
                        Ok(n) if code.is_some() => fmt_num(n, code.as_deref()),
                        _ => t.clone(),
                    },
                    None => (i + 1).to_string(),
                })
                .collect();
            let widest = labels.iter().map(|s| s.chars().count()).max().unwrap_or(1) as f32 * cat_pt * PX_PER_PT * 0.6 + 8.0;
            let room = (pr - pl) / n_cat as f32;
            let every = ((widest / room).ceil() as usize).max(1);
            for (i, t) in labels.iter().enumerate().step_by(every) {
                let x = x_of(i);
                out.push(label(t, x - widest / 2.0, ly, widest, lh, book::HAlign::Center, cat_pt, text_color));
            }
        }
    }
    // ── the series ───────────────────────────────────────────────────
    for (k, s) in p.series.iter().enumerate() {
        let color = colors[k].as_str();
        let lw = s.line_w_pt.map(|w| w * 96.0 / 72.0).unwrap_or(1.8);
        // `line_w` of a shape is in pt
        let lw = lw * 72.0 / 96.0;
        if p.area {
            let upper: Vec<(f32, f32)> = (0..n_cat).map(|i| (x_of(i), y_of(bands[k][i].1))).collect();
            let mut poly = upper.clone();
            if stacked {
                poly.extend((0..n_cat).rev().map(|i| (x_of(i), y_of(bands[k][i].0))));
            } else {
                poly.push((x_of(n_cat - 1), y_of(0.0_f64.max(d0))));
                poly.push((x_of(0), y_of(0.0_f64.max(d0))));
            }
            if let Some(sp) = path(&poly, None, Some(color), 0.0) {
                out.push(sp);
            }
            if !s.no_line && s.line_w_pt.is_some() {
                if let Some(sp) = path(&upper, Some(color), None, lw) {
                    out.push(sp);
                }
            }
        } else {
            // A gap in the values breaks the line (`c:dispBlanksAs` gap, the default)
            let mut run: Vec<(f32, f32)> = Vec::new();
            for i in 0..n_cat {
                match vals[k][i] {
                    Some(_) => run.push((x_of(i), y_of(bands[k][i].1))),
                    None => {
                        if let Some(sp) = path(&run, Some(color), None, lw) {
                            out.push(sp);
                        }
                        run.clear();
                    }
                }
            }
            if let Some(sp) = path(&run, Some(color), None, lw) {
                out.push(sp);
            }
        }
    }
    // ── legend ───────────────────────────────────────────────────────
    if let Some(pos) = p.legend.as_deref() {
        let item_w: Vec<f32> = names.iter().map(|s| s.chars().count() as f32 * legend_pt * PX_PER_PT * 0.6 + 24.0).collect();
        match pos {
            "b" | "t" => {
                for (r, row) in rows.iter().enumerate() {
                    let y = if pos == "b" { h - legend_h + 3.0 + r as f32 * 18.0 } else { 28.0 + r as f32 * 18.0 };
                    let total: f32 = row.iter().map(|&i| item_w[i]).sum();
                    let mut x = ((w - total) / 2.0).max(4.0);
                    for &i in row {
                        let mut sw = shape("rect", x, y + 4.0, 8.0, 8.0);
                        sw.fill = Some(colors[i].clone());
                        out.push(sw);
                        out.push(label(&names[i], x + 12.0, y, item_w[i] - 12.0, 16.0, book::HAlign::Left, legend_pt, text_color));
                        x += item_w[i];
                    }
                }
            }
            _ => {
                let x = if pos == "l" { 6.0 } else { w - legend_w };
                let mut y = (pt_ + pb) / 2.0 - names.len() as f32 * 9.0;
                for (i, nm) in names.iter().enumerate() {
                    let mut sw = shape("rect", x, y + 4.0, 8.0, 8.0);
                    sw.fill = Some(colors[i].clone());
                    out.push(sw);
                    out.push(label(nm, x + 12.0, y, legend_w - 14.0, 16.0, book::HAlign::Left, legend_pt, text_color));
                    y += 18.0;
                }
            }
        }
    }
    out
}

#[cfg(test)]
fn draw(xml: &str, w: f32, h: f32, theme: &[String]) -> Option<Vec<SheetShape>> {
    read_chart(xml, theme).map(|p| draw_parsed(&p, w, h))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chart(kind: &str, grouping: &str, n: usize) -> String {
        let cats: String = (0..n).map(|i| format!("<c:pt idx=\"{i}\"><c:v>{}</c:v></c:pt>", 43831 + i)).collect();
        let v = |m: usize| -> String {
            (0..n).map(|i| format!("<c:pt idx=\"{i}\"><c:v>{}</c:v></c:pt>", (i + 1) * m)).collect()
        };
        let ser = |i: usize, c: &str| format!(
            "<c:ser><c:idx val=\"{i}\"/><c:order val=\"{i}\"/><c:tx><c:strRef><c:f>S!$A$1</c:f><c:strCache><c:ptCount val=\"1\"/><c:pt idx=\"0\"><c:v>S{i}</c:v></c:pt></c:strCache></c:strRef></c:tx>\
             <c:spPr><a:solidFill><a:srgbClr val=\"{c}\"/></a:solidFill></c:spPr>\
             <c:cat><c:numRef><c:f>S!$A$2:$A$9</c:f><c:numCache><c:formatCode>yyyy\\-mm\\-dd</c:formatCode><c:ptCount val=\"{n}\"/>{cats}</c:numCache></c:numRef></c:cat>\
             <c:val><c:numRef><c:f>S!$B$2:$B$9</c:f><c:numCache><c:formatCode>General</c:formatCode><c:ptCount val=\"{n}\"/>{}</c:numCache></c:numRef></c:val></c:ser>",
            v(i + 1));
        format!(
            "<c:chartSpace xmlns:c=\"c\" xmlns:a=\"a\"><c:chart><c:title><c:tx><c:rich><a:p><a:r><a:t>Sales</a:t></a:r></a:p></c:rich></c:tx></c:title>\
             <c:plotArea><c:{kind}><c:grouping val=\"{grouping}\"/>{}{}</c:{kind}>\
             <c:dateAx><c:axId val=\"10\"/><c:delete val=\"0\"/><c:numFmt formatCode=\"yyyy\\-mm\\-dd\" sourceLinked=\"1\"/></c:dateAx>\
             <c:valAx><c:axId val=\"20\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling><c:delete val=\"0\"/><c:majorGridlines/><c:numFmt formatCode=\"#,##0\" sourceLinked=\"0\"/></c:valAx>\
             </c:plotArea><c:legend><c:legendPos val=\"b\"/></c:legend></c:chart></c:chartSpace>",
            ser(0, "4472C4"), ser(1, "ED7D31"))
    }

    #[test]
    fn a_line_chart_is_drawn_with_title_axes_and_lines() {
        let shapes = draw(&chart("lineChart", "standard", 12), 480.0, 300.0, &[]).expect("drawn");
        assert_eq!(shapes[0].kind, "rect");
        assert!(shapes.iter().any(|s| s.text.as_deref() == Some("Sales")));
        let lines: Vec<_> = shapes.iter().filter(|s| s.kind == "path").collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].points.len(), 12);
        assert_eq!(lines[0].line.as_deref(), Some("4472C4"));
        // A date on the category axis, a number on the value axis, a legend entry
        assert!(shapes.iter().any(|s| s.text.as_deref() == Some("2020-01-01")));
        assert!(shapes.iter().any(|s| s.text.as_deref() == Some("S1")));
        // The value axis uses its own number format
        assert!(shapes.iter().any(|s| s.text.as_deref() == Some("10")), "{:?}", shapes.iter().filter_map(|s| s.text.clone()).collect::<Vec<_>>());
    }

    #[test]
    fn a_percent_stacked_area_chart_fills_between_the_series() {
        let x = chart("areaChart", "percentStacked", 6).replace("#,##0", "0%");
        let shapes = draw(&x, 480.0, 300.0, &[]).expect("drawn");
        let areas: Vec<_> = shapes.iter().filter(|s| s.kind == "path" && s.fill.is_some()).collect();
        assert_eq!(areas.len(), 2);
        // Upper edge and the lower edge back: 6 + 6 points
        assert_eq!(areas[0].points.len(), 12);
        // The axis runs 0%..100%
        assert!(shapes.iter().any(|s| s.text.as_deref() == Some("100%")));
        assert!(shapes.iter().any(|s| s.text.as_deref() == Some("0%")));
        // The first series is at the bottom: its upper edge is below the second one's
        let first_top = areas[0].dy_px;
        let second_top = areas[1].dy_px;
        assert!(second_top <= first_top);
    }

    /// A label box is as wide as its text (the size is in points, the box in px), so a
    /// value such as 300,000 is not cut or wrapped
    #[test]
    fn a_value_label_box_holds_its_text() {
        let x = chart("lineChart", "standard", 5);
        let big = x.replace("<c:v>10</c:v>", "<c:v>300000</c:v>");
        let shapes = draw(&big, 480.0, 300.0, &[]).expect("drawn");
        let l = shapes.iter().find(|s| s.text.as_deref().is_some_and(|t| t.contains(',') && t.len() >= 7)).expect("a label with a thousands separator");
        // 7 characters at 9pt (12px): at least 7 * 12 * 0.5
        assert!(l.width_px >= 42.0, "{}", l.width_px);
    }

    #[test]
    fn other_chart_types_are_not_drawn() {
        let x = chart("lineChart", "standard", 3).replace("lineChart", "barChart");
        assert!(draw(&x, 480.0, 300.0, &[]).is_none());
    }
}

//! FORECAST.ETS, FORECAST.ETS.CONFINT, FORECAST.ETS.SEASONALITY and FORECAST.ETS.STAT.
//!
//! Excel documents these as the AAA version of exponential triple smoothing (additive error,
//! additive trend, additive seasonality; Hyndman et al., "Forecasting with Exponential
//! Smoothing", the state-space form below). The code is written from that published method and
//! from Microsoft's help pages. Excel's own optimizer is not public, so the fitted parameters
//! can differ slightly from Excel's.
//!
//! State-space form, with `e_t = y_t - (l_{t-1} + b_{t-1} + s_{t-m})`:
//! `l_t = l_{t-1} + b_{t-1} + alpha e_t`, `b_t = b_{t-1} + beta e_t`, `s_t = s_{t-m} + gamma e_t`.

use super::{civil_from_serial, date_serial_at, excel_epoch, probit, Arg};
use crate::Value;

fn err(e: &str) -> Value {
    Value::Error(e.into())
}

/// Distance between two points of the timeline.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    /// A fixed number of days (or of any unit the timeline counts in)
    Days(f64),
    /// A number of calendar months (a timeline of dates on the same day of the month)
    Months(i64),
}

/// The series after the timeline check, the aggregation of duplicates and the data completion.
struct Series {
    y: Vec<f64>,
    /// Timeline value of the last point (a serial date for [`Step::Months`])
    last: f64,
    step: Step,
}

/// Parameters and result of fitting one model.
struct Fit {
    m: usize,
    alpha: f64,
    beta: f64,
    gamma: f64,
    /// Final level, trend and seasonal states (`s[i]` belongs to position `i` modulo `m`)
    level: f64,
    trend: f64,
    seasonal: Vec<f64>,
    /// One-step-ahead errors
    errors: Vec<f64>,
    /// One-step-ahead forecasts
    fitted: Vec<f64>,
    /// Level plus seasonal state after the update of each point (what Excel returns for a target
    /// that lies inside the history)
    smoothed: Vec<f64>,
}

/// Runs the recursion. `s0[i]` is the seasonal state of the position `i` modulo `m`.
fn run(y: &[f64], m: usize, p: [f64; 3], l0: f64, b0: f64, s0: &[f64]) -> Fit {
    let [al, be, ga] = p;
    let (mut l, mut b) = (l0, b0);
    let mut s = s0.to_vec();
    let mut errors = Vec::with_capacity(y.len());
    let mut fitted = Vec::with_capacity(y.len());
    let mut smoothed = Vec::with_capacity(y.len());
    for (t, &yt) in y.iter().enumerate() {
        let st = if m > 1 { s[t % m] } else { 0.0 };
        let f = l + b + st;
        let e = yt - f;
        fitted.push(f);
        errors.push(e);
        l += b + al * e;
        b += be * e;
        if m > 1 {
            s[t % m] = st + ga * e;
        }
        smoothed.push(l + if m > 1 { s[t % m] } else { 0.0 });
    }
    Fit { m, alpha: al, beta: be, gamma: ga, level: l, trend: b, seasonal: s, errors, fitted, smoothed }
}

/// Starting states from the first seasons: the trend from the change of the season means, the
/// level before the first point, and the seasonal shape as the mean deviation from that line.
fn initial_states(y: &[f64], m: usize) -> (f64, f64, Vec<f64>) {
    let n = y.len();
    if m <= 1 {
        let k = n.min(4);
        let b0 = if k > 1 { (y[k - 1] - y[0]) / (k - 1) as f64 } else { 0.0 };
        return (y[0] - b0, b0, vec![0.0]);
    }
    let k = (n / m).clamp(1, 3);
    let means: Vec<f64> = (0..k).map(|j| y[j * m..(j + 1) * m].iter().sum::<f64>() / m as f64).collect();
    let b0 = if k >= 2 { (means[k - 1] - means[0]) / ((k - 1) * m) as f64 } else { 0.0 };
    let l0 = means[0] - b0 * (m + 1) as f64 / 2.0;
    let mut s = vec![0.0; m];
    for j in 0..k {
        for (i, si) in s.iter_mut().enumerate() {
            *si += y[j * m + i] - (l0 + b0 * (j * m + i + 1) as f64);
        }
    }
    for si in s.iter_mut() {
        *si /= k as f64;
    }
    let mu = s.iter().sum::<f64>() / m as f64;
    for si in s.iter_mut() {
        *si -= mu;
    }
    (l0, b0, s)
}

fn sse(y: &[f64], m: usize, p: [f64; 3], init: &(f64, f64, Vec<f64>)) -> f64 {
    let f = run(y, m, p, init.0, init.1, &init.2);
    let s: f64 = f.errors.iter().map(|e| e * e).sum();
    if s.is_finite() { s } else { f64::MAX }
}

/// Smallest and largest smoothing parameter (Excel reports 0.001 for a parameter at its lower bound).
const P_MIN: f64 = 0.001;
const P_MAX: f64 = 0.999;

/// Nelder-Mead on the unit cube (points are clamped into [P_MIN, P_MAX]).
fn nelder_mead(f: &dyn Fn(&[f64]) -> f64, start: &[f64]) -> (Vec<f64>, f64) {
    let n = start.len();
    let clamp = |x: Vec<f64>| -> Vec<f64> { x.into_iter().map(|v| v.clamp(P_MIN, P_MAX)).collect() };
    let mut pts: Vec<Vec<f64>> = vec![clamp(start.to_vec())];
    for i in 0..n {
        let mut x = start.to_vec();
        x[i] += 0.1;
        if x[i] > P_MAX {
            x[i] = start[i] - 0.1;
        }
        pts.push(clamp(x));
    }
    let mut vals: Vec<f64> = pts.iter().map(|p| f(p)).collect();
    for _ in 0..300 {
        let mut idx: Vec<usize> = (0..=n).collect();
        idx.sort_by(|&a, &b| vals[a].partial_cmp(&vals[b]).unwrap_or(std::cmp::Ordering::Equal));
        pts = idx.iter().map(|&i| pts[i].clone()).collect();
        vals = idx.iter().map(|&i| vals[i]).collect();
        let c: Vec<f64> = (0..n).map(|j| pts[..n].iter().map(|p| p[j]).sum::<f64>() / n as f64).collect();
        let towards = |k: f64| clamp((0..n).map(|j| c[j] + k * (c[j] - pts[n][j])).collect());
        let xr = towards(1.0);
        let fr = f(&xr);
        if fr < vals[0] {
            let xe = towards(2.0);
            let fe = f(&xe);
            if fe < fr {
                pts[n] = xe;
                vals[n] = fe;
            } else {
                pts[n] = xr;
                vals[n] = fr;
            }
        } else if fr < vals[n - 1] {
            pts[n] = xr;
            vals[n] = fr;
        } else {
            let xc = towards(-0.5);
            let fc = f(&xc);
            if fc < vals[n] {
                pts[n] = xc;
                vals[n] = fc;
            } else {
                for i in 1..=n {
                    let p0 = pts[0].clone();
                    pts[i] = clamp((0..n).map(|j| p0[j] + 0.5 * (pts[i][j] - p0[j])).collect());
                    vals[i] = f(&pts[i]);
                }
            }
        }
        if (vals[n] - vals[0]).abs() < 1e-14 * (1.0 + vals[0].abs()) {
            break;
        }
    }
    let i = (0..=n).min_by(|&a, &b| vals[a].partial_cmp(&vals[b]).unwrap_or(std::cmp::Ordering::Equal)).unwrap_or(0);
    (pts[i].clone(), vals[i])
}

/// Fits alpha, beta and gamma (the last one only for a seasonal model) by least squares of the
/// one-step errors, then returns the model run with them.
fn fit(y: &[f64], m: usize) -> Fit {
    let init = initial_states(y, m);
    let np = if m > 1 { 3 } else { 2 };
    let mut best: Option<(Vec<f64>, f64)> = None;
    let starts: [&[f64]; 4] = [&[0.3, 0.3, 0.3], &[0.1, 0.1, 0.1], &[0.6, 0.1, 0.5], &[0.9, 0.1, 0.1]];
    for st in starts {
        let obj = |x: &[f64]| sse(y, m, [x[0], x[1], if np == 3 { x[2] } else { 0.0 }], &init);
        let r = nelder_mead(&obj, &st[..np]);
        if best.as_ref().is_none_or(|b| r.1 < b.1) {
            best = Some(r);
        }
    }
    let p = best.map(|b| b.0).unwrap_or_else(|| vec![0.3; np]);
    run(y, m, [p[0], p[1], if np == 3 { p[2] } else { 0.0 }], init.0, init.1, &init.2)
}

/// Finds the length of the season. The series without its linear trend is split into its
/// Fourier components (periods `n / k`); the strongest one is the season when it carries at
/// least 40% of the total power (checked against Excel 16.0 build 20625: seasons of 12, 6 and 3
/// are found, noisy trends give none). Returns 1 (no season) otherwise.
fn detect_seasonality(y: &[f64]) -> usize {
    let n = y.len();
    if n < 6 {
        return 1;
    }
    let nf = n as f64;
    let mt = (nf - 1.0) / 2.0;
    let my = y.iter().sum::<f64>() / nf;
    let sxy: f64 = y.iter().enumerate().map(|(i, v)| (i as f64 - mt) * (v - my)).sum();
    let sxx: f64 = (0..n).map(|i| (i as f64 - mt).powi(2)).sum();
    let slope = sxy / sxx;
    let r: Vec<f64> = y.iter().enumerate().map(|(i, v)| v - my - slope * (i as f64 - mt)).collect();
    if r.iter().map(|v| v * v).sum::<f64>() <= 1e-12 * (1.0 + my * my) * nf {
        return 1;
    }
    let mut total = 0.0;
    let mut best = (0usize, 0.0f64);
    for k in 1..=n / 2 {
        let w = 2.0 * std::f64::consts::PI * k as f64 / nf;
        let (c, s) = r.iter().enumerate().fold((0.0, 0.0), |(c, s), (i, v)| (c + v * (w * i as f64).cos(), s + v * (w * i as f64).sin()));
        let power = c * c + s * s;
        total += power;
        if power > best.1 {
            best = (k, power);
        }
    }
    if total <= 0.0 || best.1 < 0.4 * total {
        return 1;
    }
    let period = (nf / best.0 as f64).round() as usize;
    if period >= 2 { period } else { 1 }
}

fn aggregate(vals: &mut [f64], how: i64, counted: usize) -> f64 {
    match how {
        1 => vals.iter().sum::<f64>() / vals.len() as f64,
        2 | 3 => counted as f64,
        4 => vals.iter().cloned().fold(f64::MIN, f64::max),
        5 => {
            vals.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            let n = vals.len();
            if n % 2 == 1 { vals[n / 2] } else { (vals[n / 2 - 1] + vals[n / 2]) / 2.0 }
        }
        6 => vals.iter().cloned().fold(f64::MAX, f64::min),
        _ => vals.iter().sum(),
    }
}

/// Timeline check, aggregation of equal timeline values and data completion.
fn prepare(values: &[Value], timeline: &[Value], completion: i64, how: i64, ep: i64) -> Result<Series, Value> {
    if values.len() != timeline.len() {
        return Err(err("#N/A"));
    }
    let mut pts: Vec<(f64, Option<f64>, bool)> = Vec::new();
    for (v, t) in values.iter().zip(timeline) {
        let Value::Number(t) = t else { return Err(err("#VALUE!")) };
        let (val, nonblank) = match v {
            Value::Number(x) => (Some(*x), true),
            Value::Empty => (None, false),
            Value::Error(e) => return Err(Value::Error(e.clone())),
            _ => return Err(err("#VALUE!")),
        };
        pts.push((*t, val, nonblank));
    }
    pts.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    // Equal timeline values are aggregated
    let mut uniq: Vec<(f64, Option<f64>)> = Vec::new();
    let mut i = 0;
    while i < pts.len() {
        let mut j = i;
        let mut vals = Vec::new();
        let mut counted = 0;
        while j < pts.len() && pts[j].0 == pts[i].0 {
            if let Some(x) = pts[j].1 {
                vals.push(x);
                counted += 1;
            }
            j += 1;
        }
        let v = if vals.is_empty() { None } else { Some(aggregate(&mut vals, how, counted)) };
        uniq.push((pts[i].0, v));
        i = j;
    }
    // Drop missing values at the ends
    while uniq.first().is_some_and(|p| p.1.is_none()) {
        uniq.remove(0);
    }
    while uniq.last().is_some_and(|p| p.1.is_none()) {
        uniq.pop();
    }
    if uniq.len() < 3 {
        return Err(err("#VALUE!"));
    }
    let times: Vec<f64> = uniq.iter().map(|p| p.0).collect();
    let step = find_step(&times, ep).ok_or_else(|| err("#NUM!"))?;
    // Position of each point on the regular grid
    let pos_of = |t: f64| -> i64 {
        match step {
            Step::Days(s) => ((t - times[0]) / s).round() as i64,
            Step::Months(s) => (month_index(t, ep) - month_index(times[0], ep)) / s,
        }
    };
    let len = pos_of(*times.last().unwrap_or(&0.0)) as usize + 1;
    if len > 100_000 {
        return Err(err("#NUM!"));
    }
    let mut grid: Vec<Option<f64>> = vec![None; len];
    for (t, v) in &uniq {
        grid[pos_of(*t) as usize] = *v;
    }
    let mut y = vec![0.0; len];
    let mut k = 0;
    while k < len {
        if let Some(v) = grid[k] {
            y[k] = v;
            k += 1;
            continue;
        }
        let mut e = k;
        while grid[e].is_none() {
            e += 1;
        }
        let (a, b) = (grid[k - 1].unwrap_or(0.0), grid[e].unwrap_or(0.0));
        for (q, slot) in y.iter_mut().enumerate().take(e).skip(k) {
            *slot = if completion == 0 { 0.0 } else { a + (b - a) * (q + 1 - k) as f64 / (e - k + 1) as f64 };
        }
        k = e;
    }
    Ok(Series { y, last: *times.last().unwrap_or(&0.0), step })
}

fn month_index(serial: f64, ep: i64) -> i64 {
    let (y, m, _) = civil_from_serial(serial.floor() as i64, ep);
    y * 12 + m - 1
}

/// The constant distance of the timeline, or `None` when there is none.
fn find_step(times: &[f64], ep: i64) -> Option<Step> {
    let diffs: Vec<f64> = times.windows(2).map(|w| w[1] - w[0]).collect();
    let min = diffs.iter().cloned().fold(f64::MAX, f64::min);
    if min <= 0.0 {
        return None;
    }
    let tol = 1e-9 * min.max(1.0);
    if diffs.iter().all(|d| ((d / min).round() * min - d).abs() <= tol * (d / min).round().max(1.0)) {
        return Some(Step::Days(min));
    }
    // Dates one or more months apart, on the same day of the month or all on month ends
    let dates: Vec<(i64, i64, i64)> = times.iter().map(|t| civil_from_serial(t.floor() as i64, ep)).collect();
    if times.iter().any(|t| t.fract() != 0.0) {
        return None;
    }
    let is_end = |&(y, m, d): &(i64, i64, i64)| date_serial_at(y, m, d + 1, ep) == date_serial_at(y, m + 1, 1, ep);
    let same_day = dates.iter().all(|d| d.2 == dates[0].2);
    let month_ends = dates.iter().all(is_end);
    if !(same_day || month_ends) {
        return None;
    }
    let months: Vec<i64> = times.iter().map(|t| month_index(*t, ep)).collect();
    let md: Vec<i64> = months.windows(2).map(|w| w[1] - w[0]).collect();
    let mmin = *md.iter().min()?;
    if mmin <= 0 || !md.iter().all(|d| d % mmin == 0) {
        return None;
    }
    Some(Step::Months(mmin))
}

impl Series {
    /// How many steps the target is after the last point (negative: inside the history)
    fn horizon(&self, target: f64, ep: i64) -> Option<f64> {
        match self.step {
            Step::Days(s) => Some((target - self.last) / s),
            Step::Months(s) => {
                if target.fract() != 0.0 {
                    return None;
                }
                Some(((month_index(target, ep) - month_index(self.last, ep)) as f64) / s as f64)
            }
        }
    }
}

/// The model value `j` steps after the last point (`j >= 1`: forecast) or inside the history
/// (`j <= 0`: the smoothed state of that point). `None` when the point is before the first one.
fn value_at(f: &Fit, n: usize, j: i64) -> Option<f64> {
    if j <= 0 {
        let k = n as i64 + j;
        return (k >= 1).then(|| f.smoothed[(k - 1) as usize]);
    }
    let h = j as usize;
    let s = if f.m > 1 { f.seasonal[(n + h - 1) % f.m] } else { 0.0 };
    Some(f.level + h as f64 * f.trend + s)
}

/// Excel gives the value of a whole step, and a fractional target is on the line between the two
/// neighbouring steps (checked in Excel 16.0 build 20625).
fn point_forecast(f: &Fit, n: usize, h: f64) -> Option<f64> {
    let (lo, hi) = (h.floor(), h.ceil());
    let a = value_at(f, n, lo as i64)?;
    if lo == hi {
        return Some(a);
    }
    let b = value_at(f, n, hi as i64)?;
    Some(a + (b - a) * (h - lo))
}

fn num_arg(args: &[Arg], i: usize, default: f64) -> Option<f64> {
    match args.get(i) {
        None => Some(default),
        Some(a) => match a.first() {
            Value::Number(x) => Some(x),
            Value::Bool(b) => Some(f64::from(u8::from(b))),
            Value::Empty => Some(default),
            _ => None,
        },
    }
}

/// The season length to use: 0 means none, 1 detects it, larger numbers are used as given.
fn choose_season(requested: f64, y: &[f64]) -> Result<usize, Value> {
    if requested.fract() != 0.0 || requested < 0.0 {
        return Err(err("#NUM!"));
    }
    let r = requested as usize;
    Ok(match r {
        0 => 1,
        1 => detect_seasonality(y),
        m if m > y.len() / 2 => return Err(err("#NUM!")),
        m => m,
    })
}

/// Reads seasonality (when the function has it), data completion and aggregation, starting at `first`.
fn options(args: &[Arg], first: usize, has_seasonality: bool) -> Result<(f64, i64, i64), Value> {
    let at = first + usize::from(has_seasonality);
    let seas = if has_seasonality { num_arg(args, first, 1.0).ok_or_else(|| err("#VALUE!"))? } else { 1.0 };
    let comp = num_arg(args, at, 1.0).ok_or_else(|| err("#VALUE!"))?;
    let agg = num_arg(args, at + 1, 1.0).ok_or_else(|| err("#VALUE!"))?;
    if comp != 0.0 && comp != 1.0 || !(1.0..=7.0).contains(&agg) || agg.fract() != 0.0 {
        return Err(err("#NUM!"));
    }
    Ok((seas, comp as i64, agg as i64))
}

/// Entry point for the four functions; `None` when the name is not one of them.
pub(super) fn eval(name: &str, args: &[Arg], date1904: bool) -> Option<Value> {
    if !matches!(name, "FORECAST.ETS" | "FORECAST.ETS.CONFINT" | "FORECAST.ETS.SEASONALITY" | "FORECAST.ETS.STAT") {
        return None;
    }
    Some(eval_inner(name, args, date1904).unwrap_or_else(|e| e))
}

fn eval_inner(name: &str, args: &[Arg], date1904: bool) -> Result<Value, Value> {
    let ep = excel_epoch(date1904);
    // Argument positions of values and timeline, and where the options start
    let (vi, opt, min_args, max_args) = match name {
        "FORECAST.ETS" => (1, 3, 3, 6),
        "FORECAST.ETS.CONFINT" => (1, 4, 3, 7),
        "FORECAST.ETS.SEASONALITY" => (0, 2, 2, 4),
        _ => (0, 3, 3, 6),
    };
    if args.len() < min_args || args.len() > max_args {
        return Err(err("#VALUE!"));
    }
    let (seas, comp, agg) = match name {
        "FORECAST.ETS.CONFINT" => options(args, 4, true)?,
        "FORECAST.ETS.SEASONALITY" => options(args, 2, false)?,
        _ => options(args, opt, true)?,
    };
    let series = prepare(args[vi].values(), args[vi + 1].values(), comp, agg, ep)?;
    let y = &series.y;
    if name == "FORECAST.ETS.SEASONALITY" {
        let m = detect_seasonality(y);
        return Ok(Value::Number(if m == 1 { 0.0 } else { m as f64 }));
    }
    let m = choose_season(seas, y)?;
    let f = fit(y, m);
    let n = y.len();
    match name {
        "FORECAST.ETS.STAT" => {
            let t = num_arg(args, 2, 0.0).ok_or_else(|| err("#VALUE!"))?;
            let kf = n as f64;
            let abs_e: f64 = f.errors.iter().map(|e| e.abs()).sum();
            Ok(Value::Number(match t as i64 {
                1 => f.alpha,
                2 => f.beta,
                // Without a season Excel reports the machine epsilon
                3 if m <= 1 => f64::EPSILON,
                3 => f.gamma,
                4 => {
                    let lag = m.max(1);
                    let naive: f64 = (lag..n).map(|i| (y[i] - y[i - lag]).abs()).sum::<f64>() / (n - lag) as f64;
                    if naive == 0.0 { return Err(err("#DIV/0!")) }
                    abs_e / kf / naive
                }
                5 => f.errors.iter().zip(&f.fitted).zip(y).map(|((e, fv), yv)| 2.0 * e.abs() / (yv.abs() + fv.abs())).sum::<f64>() / kf,
                6 => abs_e / kf,
                7 => (f.errors.iter().map(|e| e * e).sum::<f64>() / kf).sqrt(),
                8 => match series.step {
                    Step::Days(s) => s,
                    // A step of one month is reported as 31 (Excel 16.0 build 20625)
                    Step::Months(s) => 31.0 * s as f64,
                },
                _ => return Err(err("#NUM!")),
            }))
        }
        _ => {
            let target = num_arg(args, 0, 0.0).ok_or_else(|| err("#VALUE!"))?;
            let h = series.horizon(target, ep).ok_or_else(|| err("#NUM!"))?;
            if name == "FORECAST.ETS" {
                return point_forecast(&f, n, h).map(Value::Number).ok_or_else(|| err("#NUM!"));
            }
            if h <= 0.0 {
                return Err(err("#NUM!"));
            }
            let conf = num_arg(args, 3, 0.95).ok_or_else(|| err("#VALUE!"))?;
            if !(0.0..1.0).contains(&conf) {
                return Err(err("#NUM!"));
            }
            if conf == 0.0 {
                return Ok(Value::Number(0.0));
            }
            let z = probit(1.0 - (1.0 - conf) / 2.0).ok_or_else(|| err("#NUM!"))?;
            let nparams = if m > 1 { 3.0 } else { 2.0 };
            let sigma2 = f.errors.iter().map(|e| e * e).sum::<f64>() / (n as f64 - nparams).max(1.0);
            let hi = h.ceil().max(1.0) as usize;
            let mut acc = 1.0;
            for j in 1..hi {
                let c = f.alpha + j as f64 * f.beta + if m > 1 && j % m == 0 { f.gamma } else { 0.0 };
                acc += c * c;
            }
            Ok(Value::Number(z * (sigma2 * acc).sqrt()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(v: &[f64]) -> Arg {
        Arg::Rect(1, v.iter().map(|x| Value::Number(*x)).collect::<Vec<_>>().into())
    }
    fn one(x: f64) -> Arg {
        Arg::One(Value::Number(x))
    }
    fn num(name: &str, args: &[Arg]) -> f64 {
        match eval(name, args, false) {
            Some(Value::Number(x)) => x,
            v => panic!("{name}: {v:?}"),
        }
    }
    fn error(name: &str, args: &[Arg]) -> String {
        match eval(name, args, false) {
            Some(Value::Error(e)) => e,
            v => panic!("{name}: {v:?}"),
        }
    }

    fn seasonal(n: usize) -> (Vec<f64>, Vec<f64>) {
        let pat = [10.0, 5.0, -3.0, -8.0, -12.0, -6.0, 2.0, 9.0, 15.0, 12.0, 4.0, -8.0];
        let y = (0..n).map(|t| 100.0 + 1.5 * t as f64 + pat[t % 12]).collect();
        (y, (1..=n).map(|t| t as f64).collect())
    }

    #[test]
    fn a_noise_free_seasonal_series_is_continued_exactly() {
        let (y, t) = seasonal(36);
        let args = [one(37.0), rect(&y), rect(&t)];
        // 100 + 1.5 * 36 + 10
        assert!((num("FORECAST.ETS", &args) - 164.0).abs() < 1e-3);
        assert_eq!(num("FORECAST.ETS.SEASONALITY", &[rect(&y), rect(&t)]), 12.0);
        let a2 = [one(42.0), rect(&y), rect(&t)];
        assert!((num("FORECAST.ETS", &a2) - (100.0 + 1.5 * 41.0 - 6.0)).abs() < 1e-3);
    }

    #[test]
    fn without_a_season_a_straight_line_is_continued() {
        let y: Vec<f64> = (1..=12).map(|t| 2.0 * t as f64 + 1.0).collect();
        let t: Vec<f64> = (1..=12).map(f64::from).collect();
        let args = [one(15.0), rect(&y), rect(&t), one(0.0)];
        assert!((num("FORECAST.ETS", &args) - 31.0).abs() < 1e-6);
        assert_eq!(num("FORECAST.ETS.SEASONALITY", &[rect(&y), rect(&t)]), 0.0);
        assert_eq!(num("FORECAST.ETS.STAT", &[rect(&y), rect(&t), one(8.0)]), 1.0);
        assert!(num("FORECAST.ETS.STAT", &[rect(&y), rect(&t), one(7.0)]) < 1e-6);
    }

    #[test]
    fn a_missing_point_is_interpolated_or_zero() {
        // y = 2t on 1..=10 without t = 5
        let t: Vec<f64> = (1..=10).filter(|t| *t != 5).map(f64::from).collect();
        let y: Vec<f64> = t.iter().map(|t| 2.0 * t).collect();
        let a = [one(11.0), rect(&y), rect(&t), one(0.0)];
        assert!((num("FORECAST.ETS", &a) - 22.0).abs() < 1e-6);
        // With zeros for the missing point the series is a different one, so the forecast moves
        let noisy: Vec<f64> = t.iter().map(|t| 10.0 + 3.0 * t + if (*t as i64) % 2 == 0 { 3.0 } else { -3.0 }).collect();
        let interp = [one(11.0), rect(&noisy), rect(&t), one(0.0)];
        let zeros = [one(11.0), rect(&noisy), rect(&t), one(0.0), one(0.0)];
        assert!((num("FORECAST.ETS", &interp) - num("FORECAST.ETS", &zeros)).abs() > 0.1);
    }

    #[test]
    fn duplicates_are_aggregated() {
        let t = [1.0, 2.0, 3.0, 4.0, 5.0, 5.0];
        let y = [2.0, 4.0, 6.0, 8.0, 9.0, 11.0];
        let avg = [one(6.0), rect(&y), rect(&t), one(0.0)];
        assert!((num("FORECAST.ETS", &avg) - 12.0).abs() < 1e-6);
        // SUM (7) makes the last point 20, so the line breaks
        let sum = [one(6.0), rect(&y), rect(&t), one(0.0), one(1.0), one(7.0)];
        assert!((num("FORECAST.ETS", &sum) - num("FORECAST.ETS", &avg)).abs() > 0.1);
    }

    #[test]
    fn bad_timelines_and_arguments_are_errors() {
        let y = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
        assert_eq!(error("FORECAST.ETS", &[one(8.0), rect(&y), rect(&[1.0, 2.0, 3.0, 4.0, 5.3, 6.0])]), "#NUM!");
        assert_eq!(error("FORECAST.ETS", &[one(8.0), rect(&y), rect(&[1.0, 2.0, 3.0])]), "#N/A");
        assert_eq!(error("FORECAST.ETS.STAT", &[rect(&y), rect(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]), one(9.0), one(0.0)]), "#NUM!");
        assert_eq!(error("FORECAST.ETS", &[one(8.0), rect(&y), rect(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]), one(-1.0)]), "#NUM!");
    }

    #[test]
    fn the_interval_grows_with_the_distance_and_the_level() {
        let t: Vec<f64> = (1..=20).map(f64::from).collect();
        let y: Vec<f64> = t.iter().map(|t| 50.0 + 0.8 * t + if (*t as i64) % 2 == 0 { 2.0 } else { -2.0 }).collect();
        let c = |target: f64, level: f64| num("FORECAST.ETS.CONFINT", &[one(target), rect(&y), rect(&t), one(level), one(0.0)]);
        assert!(c(21.0, 0.95) > 0.0);
        assert!(c(26.0, 0.95) > c(21.0, 0.95));
        assert!(c(21.0, 0.99) > c(21.0, 0.8));
    }

    #[test]
    fn excel_rules_for_targets_inside_the_history_fractions_and_confidence_levels() {
        // Checked in Excel 16.0 build 20625 (2026-11-26) with other data; the rules are structural
        let t: Vec<f64> = (1..=20).map(f64::from).collect();
        let y: Vec<f64> = t.iter().map(|t| 50.0 + 0.8 * t + if (*t as i64) % 2 == 0 { 2.0 } else { -2.0 }).collect();
        let f = |target: f64| num("FORECAST.ETS", &[one(target), rect(&y), rect(&t), one(0.0)]);
        // Inside the history there is a value (no error), and a fraction is on the line between two steps
        assert!(f(10.0).is_finite() && f(20.0).is_finite());
        assert!((f(20.5) - (f(20.0) + f(21.0)) / 2.0).abs() < 1e-9);
        assert_eq!(error("FORECAST.ETS", &[one(0.0), rect(&y), rect(&t), one(0.0)]), "#NUM!");
        let c = |level: f64| [one(21.0), rect(&y), rect(&t), one(level), one(0.0)];
        assert_eq!(num("FORECAST.ETS.CONFINT", &c(0.0)), 0.0);
        assert_eq!(error("FORECAST.ETS.CONFINT", &c(1.0)), "#NUM!");
        // Without a season gamma is reported as the machine epsilon
        assert_eq!(num("FORECAST.ETS.STAT", &[rect(&y), rect(&t), one(3.0), one(0.0)]), f64::EPSILON);
    }
}

//! The numbers of Euro-Office's Series window (Home > Fill > Series): the values a line of
//! cells gets for a linear, a growth and a date series, with a step and a stop value, and for a
//! trend. It follows `CSerial` of sdkjs (cell/model/Workbook.js: `promoteCells`,
//! `promoteCellsWithTrend`, `_calculateDate`); the cells and the window are in the calc crate.

/// The type of the series (`Asc.c_oAscSeriesType`)
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SeriesKind {
    Linear,
    Growth,
    Date,
    AutoFill,
}

/// The date unit (`Asc.c_oAscDateUnitType`)
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DateUnit {
    Day,
    Weekday,
    Month,
    Year,
}

/// `_smartRound`: a result is rounded to as many decimals as the step has
pub fn smart_round(v: f64, step: f64) -> f64 {
    if step.fract() == 0.0 {
        return v;
    }
    let s = format!("{step}");
    let n = s.split('.').nth(1).map(|d| d.len()).unwrap_or(0);
    let k = 10f64.powi(n as i32);
    (v * k).round() / k
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn days_in_month(y: i64, m: i64) -> i64 {
    days_from_civil(if m == 12 { y + 1 } else { y }, if m == 12 { 1 } else { m + 1 }, 1) - days_from_civil(y, m, 1)
}

/// The year, month and day of a whole serial date. In the 1900 system serial 60 is the day
/// that Excel counts and that never was (29 February 1900)
pub fn ymd_of(serial: i64, date1904: bool) -> (i64, i64, i64) {
    if date1904 {
        return civil_from_days(days_from_civil(1904, 1, 1) + serial);
    }
    match serial {
        60 => (1900, 2, 29),
        s if s < 60 => civil_from_days(days_from_civil(1899, 12, 31) + s),
        s => civil_from_days(days_from_civil(1899, 12, 30) + s),
    }
}

/// The serial of a date (the day is limited to the month)
pub fn serial_of(y: i64, m: i64, d: i64, date1904: bool) -> i64 {
    let d = d.min(days_in_month(y, m)).max(1);
    let days = days_from_civil(y, m, d);
    if date1904 {
        return days - days_from_civil(1904, 1, 1);
    }
    let s = days - days_from_civil(1899, 12, 30);
    if (y, m) < (1900, 3) { s - 1 } else { s }
}

/// 0 is Sunday. Excel's 1900 calendar has serial 1 on a Sunday
fn weekday_of(serial: i64, date1904: bool) -> i64 {
    if date1904 { (serial + 5).rem_euclid(7) } else { (serial - 1).rem_euclid(7) }
}

fn add_months(serial: i64, months: i64, expected_day: i64, date1904: bool) -> i64 {
    let (y, m, _) = ymd_of(serial, date1904);
    let t = y * 12 + (m - 1) + months;
    serial_of(t.div_euclid(12), t.rem_euclid(12) + 1, expected_day, date1904)
}

/// The value after `prev` in a date series (`_calculateDate`). `base` is the whole date the
/// month and year steps count from and `day` the day of the month the first cell had; NaN
/// when a month or year step goes back (`not numeric`, as the window gives it)
fn next_date(prev: f64, step: f64, unit: DateUnit, base: &mut f64, day: i64, date1904: bool) -> f64 {
    match unit {
        DateUnit::Weekday => {
            let n = step.trunc() as i64;
            let sign = n.signum();
            let mut cur = prev.floor() as i64;
            for _ in 0..n.abs() {
                loop {
                    cur += sign;
                    if (1..=5).contains(&weekday_of(cur, date1904)) {
                        break;
                    }
                }
            }
            cur as f64
        }
        DateUnit::Day => smart_round(prev + step, step),
        DateUnit::Month | DateUnit::Year => {
            if step < 0.0 {
                return f64::NAN;
            }
            let n = step.trunc() as i64;
            let months = if unit == DateUnit::Year { n * 12 } else { n };
            let cur = add_months(*base as i64, months, day, date1904) as f64;
            *base = cur;
            cur
        }
    }
}

/// What a line of `count` cells after the first one gets (`promoteCells`): `first` is the
/// number of the first cell. With a stop value the line ends before the first value past it
/// (and a line of one cell goes on until the stop value, to at most `limit` cells). An empty
/// result: nothing is written (a stop value the step never reaches)
#[allow(clippy::too_many_arguments)]
pub fn series_line(
    first: f64,
    kind: SeriesKind,
    unit: DateUnit,
    step: f64,
    stop: Option<f64>,
    count: usize,
    limit: usize,
    date1904: bool,
) -> Vec<f64> {
    if let Some(stop) = stop {
        let bad = if kind == SeriesKind::Growth { step <= 0.0 || step == 1.0 || stop <= 0.0 } else if step < 0.0 { first <= stop } else { first >= stop };
        if bad {
            return Vec::new();
        }
    }
    let open = stop.is_some() && count == 1;
    let n = if open { limit } else { count };
    let mut out = Vec::new();
    let mut prev = first;
    let mut base = first.floor();
    let day = ymd_of(first.floor() as i64, date1904).2;
    for _ in 0..n {
        let cur = match kind {
            SeriesKind::Growth => prev * step,
            SeriesKind::Date => next_date(prev, step, unit, &mut base, day, date1904),
            _ => smart_round(prev + step, step),
        };
        prev = cur;
        if let Some(stop) = stop {
            let past = if cur.is_nan() {
                true
            } else if kind == SeriesKind::Growth {
                if step.fract() == 0.0 { cur > stop } else { cur < stop }
            } else if step > 0.0 {
                cur > stop
            } else {
                cur < stop
            };
            if past {
                break;
            }
        }
        out.push(cur);
    }
    out
}

/// The values of a trend (`promoteCellsWithTrend`): a line `y = a + b x` through the numbers
/// `known` (cell index, value), or for growth the line through their logarithms, at the cell
/// indexes `at`. Empty when the line cannot be fitted
pub fn trend_line(known: &[(f64, f64)], at: &[f64], growth: bool) -> Vec<f64> {
    let pts: Vec<(f64, f64)> = known.iter().map(|&(x, y)| (x, if growth { y.ln() } else { y })).collect();
    if pts.is_empty() {
        return Vec::new();
    }
    let n = pts.len() as f64;
    let xa = pts.iter().map(|p| p.0).sum::<f64>() / n;
    let ya = pts.iter().map(|p| p.1).sum::<f64>() / n;
    let slope = if pts.len() > 1 {
        let num: f64 = pts.iter().map(|p| (p.0 - xa) * (p.1 - ya)).sum();
        let den: f64 = pts.iter().map(|p| (p.0 - xa).powi(2)).sum();
        num / den
    } else if growth {
        0.0
    } else {
        1.0
    };
    let icpt = ya - slope * xa;
    if slope.is_nan() || icpt.is_nan() {
        return Vec::new();
    }
    at.iter().map(|&x| if growth { (icpt + slope * x).exp() } else { icpt + slope * x }).collect()
}

/// `_roundResult`: a number such as 0.500000001 is cut where five zeros follow
pub fn round_result(v: f64) -> f64 {
    if v.fract() != 0.0 {
        let s = format!("{v}");
        if let Some(frac) = s.split('.').nth(1) {
            if let Some(i) = frac.find("00000") {
                if !s.contains(".00000") {
                    let k = 10f64.powi(i as i32);
                    return (v * k).round() / k;
                }
            }
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lin(first: f64, step: f64, n: usize) -> Vec<f64> {
        series_line(first, SeriesKind::Linear, DateUnit::Day, step, None, n, 1000, false)
    }

    #[test]
    fn linear_and_growth() {
        assert_eq!(lin(1.0, 2.0, 3), vec![3.0, 5.0, 7.0]);
        assert_eq!(lin(0.0, 0.1, 3), vec![0.1, 0.2, 0.3]);
        assert_eq!(series_line(2.0, SeriesKind::Growth, DateUnit::Day, 3.0, None, 3, 1000, false), vec![6.0, 18.0, 54.0]);
    }

    #[test]
    fn stop_value() {
        // One cell to fill goes on until the stop value
        assert_eq!(series_line(1.0, SeriesKind::Linear, DateUnit::Day, 2.0, Some(9.0), 1, 1000, false), vec![3.0, 5.0, 7.0, 9.0]);
        // A line of more cells ends at the stop value or at its own end
        assert_eq!(series_line(1.0, SeriesKind::Linear, DateUnit::Day, 1.0, Some(3.0), 5, 1000, false), vec![2.0, 3.0]);
        // A stop value the step never reaches writes nothing
        assert!(series_line(5.0, SeriesKind::Linear, DateUnit::Day, 1.0, Some(3.0), 5, 1000, false).is_empty());
    }

    #[test]
    fn dates() {
        let d = |y, m, dd| serial_of(y, m, dd, false) as f64;
        assert_eq!(serial_of(2026, 1, 1, false), 46023);
        assert_eq!(ymd_of(46023, false), (2026, 1, 1));
        let m = series_line(d(2026, 1, 31), SeriesKind::Date, DateUnit::Month, 1.0, None, 3, 100, false);
        assert_eq!(m, vec![d(2026, 2, 28), d(2026, 3, 31), d(2026, 4, 30)]);
        let y = series_line(d(2024, 2, 29), SeriesKind::Date, DateUnit::Year, 1.0, None, 2, 100, false);
        assert_eq!(y, vec![d(2025, 2, 28), d(2026, 2, 28)]);
        // Weekdays skip Saturday and Sunday: 2026-01-02 is a Friday
        let w = series_line(d(2026, 1, 2), SeriesKind::Date, DateUnit::Weekday, 1.0, None, 3, 100, false);
        assert_eq!(w, vec![d(2026, 1, 5), d(2026, 1, 6), d(2026, 1, 7)]);
        let days = series_line(d(2026, 1, 1), SeriesKind::Date, DateUnit::Day, 7.0, None, 2, 100, false);
        assert_eq!(days, vec![d(2026, 1, 8), d(2026, 1, 15)]);
        // 1900 system: serial 1 is 1900-01-01 and 61 is 1900-03-01
        assert_eq!(serial_of(1900, 1, 1, false), 1);
        assert_eq!(serial_of(1900, 3, 1, false), 61);
    }

    #[test]
    fn trends() {
        let t = trend_line(&[(0.0, 1.0), (1.0, 3.0), (2.0, 5.0)], &[3.0, 4.0], false);
        assert!(t.iter().zip([7.0, 9.0]).all(|(a, b)| (a - b).abs() < 1e-9));
        let g = trend_line(&[(0.0, 2.0), (1.0, 4.0), (2.0, 8.0)], &[3.0], true);
        assert!((g[0] - 16.0).abs() < 1e-9);
        // One number: linear counts up by one, growth stays
        assert_eq!(trend_line(&[(0.0, 5.0)], &[1.0], false), vec![6.0]);
        assert!((trend_line(&[(0.0, 5.0)], &[1.0], true)[0] - 5.0).abs() < 1e-9);
    }
}

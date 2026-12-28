//! Functions of dates and times. A date is the number of its day, counted from 1899-12-30

use super::*;

/// Saturday and Sunday, counted from Sunday as [`weekday0`] does
const WEEKEND: [bool; 7] = [true, false, false, false, false, false, true];

fn num_error() -> Value {
    Value::Error("#NUM!".into())
}

fn value_error() -> Value {
    Value::Error("#VALUE!".into())
}

/// A name that is not of this family goes on to the next one
pub(super) fn call(name: &str, given: &Given) -> Result<Value, String> {
    let ep = excel_epoch(given.date1904);
    let d = Dates { a: given.a, ep, date1904: given.date1904 };
    Ok(match name {
        "TODAY" => Value::Number(today_serial(ep).0),
        "NOW" => {
            let (day, part) = today_serial(ep);
            Value::Number(day + part)
        }
        "DATE" => d.date(),
        "YEAR" | "MONTH" | "DAY" => d.date_part(name),
        "WEEKDAY" => d.weekday(),
        "TIME" => d.time(),
        "HOUR" | "MINUTE" | "SECOND" => d.time_part(name),
        "DATEVALUE" => d.date_of_text(),
        "TIMEVALUE" => d.time_of_text(),
        "EDATE" | "EOMONTH" => d.months_on(name),
        "DATEDIF" => d.datedif(),
        "WORKDAY" => d.workday(WEEKEND, d.holidays(2)),
        "NETWORKDAYS" => d.networkdays(WEEKEND, d.holidays(2)),
        "WORKDAY.INTL" | "NETWORKDAYS.INTL" => d.with_weekend(name),
        "DAYS" => Value::Number(d.num(0, 0.0) - d.num(1, 0.0)),
        // DAYS360(start, end, [European way])
        "DAYS360" => Value::Number(days360(d.whole(0, 0.0), d.whole(1, 0.0), ep, d.num(2, 0.0) != 0.0) as f64),
        "YEARFRAC" => d.yearfrac(),
        "WEEKNUM" => d.weeknum(),
        "ISOWEEKNUM" => Value::Number(iso_weeknum(d.whole(0, 0.0), ep) as f64),
        _ => return maths::call(name, given),
    })
}

/// The arguments of a function of dates
struct Dates<'a> {
    a: &'a [Value],
    /// The day the numbers are counted from
    ep: i64,
    date1904: bool,
}

impl Dates<'_> {
    /// Argument `i` as a number; `other` when it is left out
    fn num(&self, i: usize, other: f64) -> f64 {
        self.a.get(i).map(|v| v.as_number()).unwrap_or(other)
    }

    /// Argument `i` as a whole number (a day, a count, a kind)
    fn whole(&self, i: usize, other: f64) -> i64 {
        self.num(i, other) as i64
    }

    fn text(&self, i: usize) -> String {
        self.a.get(i).map(|v| v.display()).unwrap_or_default()
    }

    /// The holidays, from argument `from` on
    fn holidays(&self, from: usize) -> HashSet<i64> {
        self.a.get(from..).unwrap_or(&[]).iter().map(|v| v.as_number() as i64).collect()
    }

    /// DATE(year, month, day): months and days past the end carry over
    fn date(&self) -> Value {
        let ep = self.ep;
        let g = |i: usize| self.whole(i, 0.0);
        // A year from 0 to 1899 is counted from 1900 (ECMA-376 18.17.7.74 DATE)
        let y = g(0);
        if !(0..10000).contains(&y) {
            return num_error();
        }
        let y = if y < 1900 { y + 1900 } else { y };
        date_value(y, g(1), g(2), ep)
    }

    /// YEAR, MONTH and DAY of a date
    fn date_part(&self, name: &str) -> Value {
        let ep = self.ep;
        let serial = self.whole(0, 0.0);
        let (y, m, d) = civil_from_serial(serial, ep);
        Value::Number(match name {
            "YEAR" => y,
            "MONTH" => m,
            _ => d,
        } as f64)
    }

    /// WEEKDAY(date, [kind])
    fn weekday(&self) -> Value {
        let ep = self.ep;
        // Kind 1 (without one): Sunday is 1. Kind 2: Monday is 1. Kind 3: Monday is 0.
        // Kinds 11 to 17: Monday to Sunday is 1 (as in Excel)
        let serial = self.whole(0, 0.0);
        let kind = self.whole(1, 1.0);
        let Some(start) = week_start(kind) else {
            return num_error();
        };
        let n = (weekday0(serial, ep) - start).rem_euclid(7);
        Value::Number(if kind == 3 { n } else { n + 1 } as f64)
    }

    /// TIME(hours, minutes, seconds)
    fn time(&self) -> Value {
        // Each part is truncated to an integer up to 32767, and more than a day wraps round
        // (ECMA-376 18.17.7.323). Minutes or seconds below zero count back
        let g = |i: usize| self.num(i, 0.0).trunc();
        let secs = g(0) * 3600.0 + g(1) * 60.0 + g(2);
        if (0..3).any(|i| g(i) > 32767.0) || secs < 0.0 {
            return num_error();
        }
        Value::Number((secs % 86400.0) / 86400.0)
    }

    /// HOUR, MINUTE and SECOND of a time
    fn time_part(&self, name: &str) -> Value {
        let serial = self.num(0, 0.0);
        let total = (serial.rem_euclid(1.0) * 86400.0).round() as i64;
        Value::Number(match name {
            "HOUR" => total / 3600 % 24,
            "MINUTE" => total / 60 % 60,
            _ => total % 60,
        } as f64)
    }

    /// DATEVALUE(text)
    fn date_of_text(&self) -> Value {
        let ep = self.ep;
        // "2026/8/5", "2026-8-5" and "2026年8月5日" become the number of the day
        let s = self.text(0);
        if let Some(t) = super::super::typed::interpret(&s, self.date1904) {
            return Value::Number(t.value.floor());
        }
        let t = s.trim().replace(['年', '月'], "/");
        let t = t.trim_end_matches('日');
        let parts: Vec<i64> =
            t.split(['/', '-']).filter_map(|p| p.trim().parse().ok()).collect();
        match parts.as_slice() {
            // Text names a date of the calendar; nothing carries over here
            [y, m, d] if civil_from_serial(date_serial_at(*y, *m, *d, ep), ep) == (*y, *m, *d) => {
                Value::Number(date_serial_at(*y, *m, *d, ep) as f64)
            }
            _ => Value::Error("#VALUE!".into()),
        }
    }

    /// TIMEVALUE(text)
    fn time_of_text(&self) -> Value {
        // "13:30" and "13:30:00" become a part of a day. What goes past 24 hours is dropped
        // (as in Excel)
        let s = self.text(0);
        if let Some(t) = super::super::typed::interpret(s.trim(), self.date1904) {
            return Value::Number(t.value.rem_euclid(1.0));
        }
        let parts: Vec<f64> =
            s.trim().split(':').map(|p| p.trim().parse()).collect::<Result<_, _>>().unwrap_or_default();
        match parts.as_slice() {
            [h, m] => Value::Number(((h * 3600.0 + m * 60.0) / 86400.0).rem_euclid(1.0)),
            [h, m, sec] => {
                Value::Number(((h * 3600.0 + m * 60.0 + sec) / 86400.0).rem_euclid(1.0))
            }
            _ => Value::Error("#VALUE!".into()),
        }
    }

    /// EDATE and EOMONTH(date, months)
    fn months_on(&self, name: &str) -> Value {
        let ep = self.ep;
        // EDATE gives the same day of the month, or its last day when there is none; EOMONTH
        // gives the last day
        let serial = self.whole(0, 0.0);
        let months = self.whole(1, 0.0);
        if serial < 0 || months.unsigned_abs() > 1_000_000 {
            return num_error();
        }
        let (y, m, d) = civil_from_serial(serial, ep);
        let month_end = date_serial_at(y, m + months + 1, 1, ep) - 1;
        match date_value(y, m + months, d, ep) {
            _ if name == "EOMONTH" => date_value(y, m + months + 1, 0, ep),
            Value::Number(n) => Value::Number(n.min(month_end as f64)),
            e => e,
        }
    }

    /// DATEDIF(start, end, unit)
    fn datedif(&self) -> Value {
        let ep = self.ep;
        let s = self.whole(0, 0.0);
        let e = self.whole(1, 0.0);
        let unit = self.text(2).to_uppercase();
        if e < s {
            return num_error();
        }
        let (sy, sm, sd) = civil_from_serial(s, ep);
        let (ey, em, ed) = civil_from_serial(e, ep);
        let borrow = (em, ed) < (sm, sd);
        let months = ey * 12 + em - (sy * 12 + sm) - i64::from(ed < sd);
        Value::Number(match unit.as_str() {
            "Y" => ey - sy - i64::from(borrow),
            "M" => months,
            "D" => e - s,
            "YM" => months.rem_euclid(12),
            "YD" => {
                // Days without the years: from the last such day before the end
                let anchor = date_serial_at(ey - i64::from(borrow), sm, sd, ep);
                e - anchor
            }
            "MD" => {
                // Days without the months: from that day in the month of the end, or in the
                // month before it
                let (ay, am) = if ed >= sd {
                    (ey, em)
                } else if em == 1 {
                    (ey - 1, 12)
                } else {
                    (ey, em - 1)
                };
                e - date_serial_at(ay, am, sd, ep)
            }
            _ => return value_error(),
        } as f64)
    }

    /// WORKDAY(start, days, [holidays]) and WORKDAY.INTL(start, days, [weekend], [holidays]):
    /// the working day that many working days on
    fn workday(&self, weekend: [bool; 7], holidays: HashSet<i64>) -> Value {
        let mut cur = self.whole(0, 0.0);
        let days = self.whole(1, 0.0);
        if days.abs() > 1_000_000 {
            return num_error();
        }
        let step = if days < 0 { -1 } else { 1 };
        let mut left = days.abs();
        while left > 0 {
            cur += step;
            if !weekend[weekday0(cur, self.ep) as usize] && !holidays.contains(&cur) {
                left -= 1;
            }
        }
        Value::Number(cur as f64)
    }

    /// NETWORKDAYS(start, end, [holidays]) and NETWORKDAYS.INTL(start, end, [weekend],
    /// [holidays]): the working days between two days, with both
    fn networkdays(&self, weekend: [bool; 7], holidays: HashSet<i64>) -> Value {
        let (s, e) = (self.whole(0, 0.0), self.whole(1, 0.0));
        let (lo, hi) = (s.min(e), s.max(e));
        if hi - lo > 10_000_000 {
            return num_error();
        }
        let n = (lo..=hi)
            .filter(|d| !weekend[weekday0(*d, self.ep) as usize] && !holidays.contains(d))
            .count() as i64;
        Value::Number(if e < s { -n } else { n } as f64)
    }

    /// The .INTL forms, whose third argument says which days are the weekend
    fn with_weekend(&self, name: &str) -> Value {
        let given = self.a.get(2);
        let text = matches!(given, Some(Value::Text(_)));
        if matches!(given, Some(Value::Text(t)) if t.len() != 7 || !t.chars().all(|c| matches!(c, '0' | '1'))) {
            return value_error();
        }
        match (weekend_days(given), name) {
            (Some(weekend), "WORKDAY.INTL") => self.workday(weekend, self.holidays(3)),
            (Some(weekend), _) => self.networkdays(weekend, self.holidays(3)),
            // A week without a working day has none; a number that is no weekend is an error
            (None, "WORKDAY.INTL") if text => value_error(),
            (None, _) if text => Value::Number(0.0),
            (None, _) => num_error(),
        }
    }

    /// YEARFRAC(start, end, [basis])
    fn yearfrac(&self) -> Value {
        let ep = self.ep;
        // Basis 0 (without one): 30/360 US. 1: actual days by the days of the year. 2: by 360.
        // 3: by 365. 4: 30/360 European. The order of the two days does not matter (as in Excel)
        let s0 = self.whole(0, 0.0);
        let e0 = self.whole(1, 0.0);
        let (s, e) = (s0.min(e0), s0.max(e0));
        let basis = self.whole(2, 0.0);
        if !(0..=4).contains(&basis) {
            return num_error();
        }
        let days = (e - s) as f64;
        let (sy, sm, sd) = civil_from_serial(s, ep);
        let (ey, em, ed) = civil_from_serial(e, ep);
        let year_len = |y: i64| if is_leap(y) { 366.0 } else { 365.0 };
        Value::Number(match basis {
            1 => {
                // In one year: the days of that year. Up to a year apart: 366 with a
                // 29 February between them, else 365. More: the mean of the years (as in Excel)
                let within_a_year =
                    ey == sy + 1 && (em < sm || (em == sm && ed <= sd));
                let denom = if sy == ey {
                    year_len(sy)
                } else if within_a_year {
                    let leap_day = (is_leap(sy) && sm <= 2)
                        || (is_leap(ey) && (em > 2 || (em == 2 && ed == 29)));
                    if leap_day { 366.0 } else { 365.0 }
                } else {
                    (sy..=ey).map(year_len).sum::<f64>() / (ey - sy + 1) as f64
                };
                days / denom
            }
            2 => days / 360.0,
            3 => days / 365.0,
            4 => days360(s, e, ep, true) as f64 / 360.0,
            _ => {
                // The US (NASD) way. A start on the last day of February counts as the 30th,
                // and so does an end on it then. The 31st is the 30th (for the end only when
                // the start is the 30th)
                let (mut sd, mut ed) = (sd, ed);
                if is_feb_end(sy, sm, sd) {
                    sd = 30;
                    if is_feb_end(ey, em, ed) {
                        ed = 30;
                    }
                }
                if sd == 31 {
                    sd = 30;
                }
                if ed == 31 && sd == 30 {
                    ed = 30;
                }
                ((ey - sy) * 360 + (em - sm) * 30 + (ed - sd)) as f64 / 360.0
            }
        })
    }

    /// WEEKNUM(date, [kind])
    fn weeknum(&self) -> Value {
        let ep = self.ep;
        // The week with 1 January is the first. Kind 1 (without one): weeks start on Sunday.
        // 2: on Monday. 11 to 17: on Monday to Sunday. 21: ISO 8601 (as in Excel)
        let serial = self.whole(0, 0.0);
        let kind = self.whole(1, 1.0);
        if kind == 21 {
            return Value::Number(iso_weeknum(serial, ep) as f64);
        }
        let Some(start) = week_start(kind).filter(|_| kind != 3) else {
            return num_error();
        };
        let (y, _, _) = civil_from_serial(serial, ep);
        let jan1 = date_serial_at(y, 1, 1, ep);
        let head = (weekday0(jan1, ep) - start).rem_euclid(7);
        // Floor division: serial 0 (the fictitious 1900-01-00) is week 0, as in Excel
        Value::Number(((serial - jan1 + head).div_euclid(7) + 1) as f64)
    }
}

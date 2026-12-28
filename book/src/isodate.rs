//! Dates and times as text that people and programs read without the number format:
//! `2026-01-31`, `2026-01-31 13:05:00`, `13:05:07`, and `38:30:00` for a span of time.
//!
//! A `.sheet.adoc` holds its dates in this form (2026-12-28), and the data of a form
//! ([`crate::form`]) gives them in it.

use crate::calc::{civil_from_days, date_serial_at, excel_epoch};
use crate::round15::digits15;
use crate::{date_time_parts, Cell, CellFormat, Value};

/// The number formats of the dates and times that are read
const DAY: &str = "yyyy/m/d";
const DAY_MINUTE: &str = "yyyy/m/d h:mm";
const DAY_SECOND: &str = "yyyy/m/d h:mm:ss";
const MINUTE: &str = "h:mm";
const SECOND: &str = "h:mm:ss";
const SPAN_MINUTE: &str = "[h]:mm";
const SPAN_SECOND: &str = "[h]:mm:ss";

/// 9999-12-31, the last day of a workbook
const LAST_DAY: i64 = 2_958_465;
/// 1900-03-01. The days before it are counted with the 1900-02-29 that never was
const FIRST_DAY: i64 = 61;
const MS_A_DAY: i64 = 86_400_000;

/// `v` milliseconds as `13:05:07`, with the milliseconds only where there are any
fn clock(ms: i64) -> String {
    let (s, ms) = (ms / 1000, ms % 1000);
    let text = format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60);
    if ms == 0 { text } else { format!("{text}.{ms:03}") }
}

/// A number shown with a date or time format, as text that [`read`] takes for the same number.
/// None when the format shows neither, or when the text would not say the number (the days
/// before 1900-03-01, parts of a millisecond)
pub fn text(n: f64, code: &str, date1904: bool) -> Option<String> {
    if !n.is_finite() || n < 0.0 || n >= (LAST_DAY + 1) as f64 {
        return None;
    }
    let (has_date, has_time) = date_time_parts(code)?;
    let mut day = n.trunc() as i64;
    let mut ms = (n.fract() * MS_A_DAY as f64).round() as i64;
    if ms == MS_A_DAY {
        (day, ms) = (day + 1, 0);
    }
    let lower = code.to_ascii_lowercase();
    let span = !has_date && ["[h", "[m", "[s"].iter().any(|x| lower.contains(x));
    let out = if span || (!has_date && day == 0) {
        clock(day * MS_A_DAY + ms)
    } else {
        if day < if date1904 { 1 } else { FIRST_DAY } || day > LAST_DAY {
            return None;
        }
        let (y, m, d) = civil_from_days(day - excel_epoch(date1904));
        let date = format!("{y:04}-{m:02}-{d:02}");
        if has_time || ms != 0 { format!("{date} {}", clock(ms)) } else { date }
    };
    // The digits a spreadsheet works with have to come back
    let back = read(&out, date1904)?.0;
    (digits15(back) == digits15(n)).then_some(out)
}

/// Exactly `len` digits as a number
fn digits(s: &str, len: usize) -> Option<i64> {
    (s.len() == len && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse().ok())?
}

/// `13:05:07`, `13:05:07.250` as milliseconds. The hours of a span go on past 23; without
/// `seconds` a time may end at the minutes
fn read_clock(s: &str, seconds: bool) -> Option<i64> {
    let (s, ms) = match s.split_once('.') {
        Some((s, f)) if (1..=3).contains(&f.len()) => (s, digits(&format!("{f:0<3}"), 3)?),
        Some(_) => return None,
        None => (s, 0),
    };
    let parts: Vec<&str> = s.split(':').collect();
    let (h, m, sec) = match parts.as_slice() {
        [h, m, s] => (*h, *m, *s),
        [h, m] if !seconds && ms == 0 => (*h, *m, "00"),
        _ => return None,
    };
    let hours = digits(h, 2).or_else(|| digits(h, h.len().clamp(3, 6)).filter(|_| !h.starts_with('0')))?;
    let (m, sec) = (digits(m, 2).filter(|m| *m < 60)?, digits(sec, 2).filter(|s| *s < 60)?);
    Some(((hours * 60 + m) * 60 + sec) * 1000 + ms)
}

/// The number of a date or a time written in this form, with the number format a cell takes that
/// has none. None for any other text, also for a day that does not exist
pub fn read(s: &str, date1904: bool) -> Option<(f64, &'static str)> {
    let s = s.trim();
    if !s.is_ascii() {
        return None;
    }
    if s.as_bytes().get(4) != Some(&b'-') {
        let ms = read_clock(s, true)?;
        let whole = ms % 60_000 == 0;
        let code = match (ms < MS_A_DAY, whole) {
            (true, true) => MINUTE,
            (true, false) => SECOND,
            (false, true) => SPAN_MINUTE,
            (false, false) => SPAN_SECOND,
        };
        return Some((ms as f64 / MS_A_DAY as f64, code));
    }
    let (date, time) = match s.split_once([' ', 'T']) {
        Some((d, t)) => (d, Some(read_clock(t, false).filter(|ms| *ms < MS_A_DAY)?)),
        None => (s, None),
    };
    let mut p = date.split('-');
    let (y, m, d) = (digits(p.next()?, 4)?, digits(p.next()?, 2)?, digits(p.next()?, 2)?);
    if p.next().is_some() || !(1..=12).contains(&m) || d < 1 {
        return None;
    }
    let day = date_serial_at(y, m, d, excel_epoch(date1904));
    let first = if date1904 { 1 } else { FIRST_DAY };
    if !(first..=LAST_DAY).contains(&day) || civil_from_days(day - excel_epoch(date1904)) != (y, m, d) {
        return None;
    }
    Some(match time {
        None => (day as f64, DAY),
        Some(ms) => (
            day as f64 + ms as f64 / MS_A_DAY as f64,
            if ms % 60_000 == 0 { DAY_MINUTE } else { DAY_SECOND },
        ),
    })
}

/// The cell of a date or a time in this form
pub fn cell(s: &str, date1904: bool) -> Option<Cell> {
    let (n, code) = read(s, date1904)?;
    let fmt = CellFormat { number_format: Some(code.to_string()), ..Default::default() };
    Some(Cell { formula: None, value: Value::Number(n), fmt })
}

/// The number format of a cell that has only one that [`cell`] gives
pub fn read_format(fmt: &CellFormat) -> Option<&'static str> {
    let code = fmt.number_format.as_deref()?;
    let own = [DAY, DAY_MINUTE, DAY_SECOND, MINUTE, SECOND, SPAN_MINUTE, SPAN_SECOND].into_iter().find(|c| *c == code)?;
    CellFormat { number_format: None, ..fmt.clone() }.is_plain().then_some(own)
}

/// What a cell holds, as text: a date and a time in this form, the rest as [`Value::exact`]
pub fn cell_text(c: &Cell, date1904: bool) -> String {
    match (&c.value, c.fmt.number_format.as_deref()) {
        (Value::Number(n), Some(code)) => text(*n, code, date1904).unwrap_or_else(|| c.value.exact()),
        _ => c.value.exact(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_and_times_come_back() {
        for (n, code, want) in [
            (46053.0, "yyyy/m/d", "2026-01-31"),
            (46053.0, "[$-411]ggge\"年\"m\"月\"d\"日\";@", "2026-01-31"),
            (46053.0, "yyyy/m/d h:mm", "2026-01-31 00:00:00"),
            (46180.479166666664, "m/d", "2026-06-07 11:30:00"),
            (46180.4791666667, "h:mm", "2026-06-07 11:30:00"),
            (0.5451041666666667, "h:mm", "13:04:57"),
            (0.0, "h:mm", "00:00:00"),
            (0.999999999999, "h:mm", ""),
            (38.5 / 24.0, "[h]:mm", "38:30:00"),
            (0.25, "[h]:mm", "06:00:00"),
            (46053.5000029, "yyyy/m/d h:mm", ""),
            (2_958_465.0, "yyyy/m/d", "9999-12-31"),
            (60.0, "yyyy/m/d", ""),
            (0.5, "yyyy/m/d", ""),
            (-1.0, "yyyy/m/d", ""),
            (46053.0, "#,##0", ""),
            (46053.0, "@", ""),
        ] {
            let got = text(n, code, false);
            assert_eq!(got.as_deref().unwrap_or(""), want, "{n} {code}");
            if let Some(t) = got {
                assert_eq!(digits15(read(&t, false).unwrap().0), digits15(n), "{t}");
            }
        }
        assert_eq!(text(44591.0, "yyyy/m/d", true).as_deref(), Some("2026-01-31"));
        assert_eq!(read("2026-01-31", true), Some((44591.0, DAY)));
        // Every day has a text of its own
        for n in (61..=2_958_465).step_by(397) {
            let t = text(n as f64, DAY, false).unwrap();
            assert_eq!(read(&t, false), Some((n as f64, DAY)));
        }
        for s in 0..86_400 {
            let n = 46053.0 + s as f64 / 86_400.0;
            assert_eq!(read(&text(n, DAY_SECOND, false).unwrap(), false).unwrap().0, n);
        }
    }

    #[test]
    fn other_texts_are_not_dates() {
        for t in [
            "2026-02-30", "2026-13-01", "2026-1-31", "2026-01", "1900-01-31", "2026/01/31", "2026-01-31x",
            "2026-01-31 25:00:00", "2026-01-31 13", "13:05", "1:05:07", "13:65:07", "013:05:07", "3-1-2", "090-1234-5678",
            "2026-01-31-02", "10:30:15:20", "13:05:07.1234", "",
        ] {
            assert_eq!(read(t, false), None, "{t}");
        }
        assert_eq!(read("2026-01-31T13:05", false).unwrap().1, DAY_MINUTE);
        assert_eq!(read("2026-01-31 13:05:07.5", false).unwrap().1, DAY_SECOND);
    }
}

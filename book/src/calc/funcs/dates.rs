//! Functions of dates and times

use super::*;

/// A name that is not of this family goes on to the next one
pub(super) fn call(name: &str, given: &Given) -> Result<Value, String> {
    let Given { a, date1904, .. } = *given;
    let ep = excel_epoch(date1904);
    Ok(match name {
        // ---- 日付と時刻(値は Excel の通し番号 1899-12-30 起点)----
        "TODAY" => Value::Number(today_serial(ep).0),
        "NOW" => {
            let (d, f) = today_serial(ep);
            Value::Number(d + f)
        }
        "DATE" => {
            let g = |i: usize| a.get(i).map(|v| v.as_number() as i64).unwrap_or(0);
            // A year from 0 to 1899 is counted from 1900 (ECMA-376 18.17.7.74 DATE)
            let y = g(0);
            if !(0..10000).contains(&y) {
                return Ok(Value::Error("#NUM!".into()));
            }
            let y = if y < 1900 { y + 1900 } else { y };
            date_value(y, g(1), g(2), ep)
        }
        "YEAR" | "MONTH" | "DAY" => {
            let serial = a.first().map(|v| v.as_number()).unwrap_or(0.0) as i64;
            let (y, m, d) = civil_from_serial(serial, ep);
            Value::Number(match name {
                "YEAR" => y,
                "MONTH" => m,
                _ => d,
            } as f64)
        }
        "WEEKDAY" => {
            // WEEKDAY(日付, [種類])。種類 1(既定)は日曜が 1、2 は月曜が 1、
            // 3 は月曜が 0。11〜17 は月曜〜日曜を 1 にします(Excel と同じ)
            let serial = a.first().map(|v| v.as_number()).unwrap_or(0.0) as i64;
            let kind = a.get(1).map(|v| v.as_number()).unwrap_or(1.0) as i64;
            let Some(start) = week_start(kind) else {
                return Ok(Value::Error("#NUM!".into()));
            };
            let n = (weekday0(serial, ep) - start).rem_euclid(7);
            Value::Number(if kind == 3 { n } else { n + 1 } as f64)
        }
        "TIME" => {
            // Each part is truncated to an integer up to 32767, and more than a day wraps round
            // (ECMA-376 18.17.7.323). Minutes or seconds below zero count back
            let g = |i: usize| a.get(i).map(|v| v.as_number()).unwrap_or(0.0).trunc();
            let secs = g(0) * 3600.0 + g(1) * 60.0 + g(2);
            if (0..3).any(|i| g(i) > 32767.0) || secs < 0.0 {
                return Ok(Value::Error("#NUM!".into()));
            }
            Value::Number((secs % 86400.0) / 86400.0)
        }
        "HOUR" | "MINUTE" | "SECOND" => {
            let serial = a.first().map(|v| v.as_number()).unwrap_or(0.0);
            let total = (serial.rem_euclid(1.0) * 86400.0).round() as i64;
            Value::Number(match name {
                "HOUR" => total / 3600 % 24,
                "MINUTE" => total / 60 % 60,
                _ => total % 60,
            } as f64)
        }
        "DATEVALUE" => {
            // "2026/8/5"・"2026-8-5"・"2026年8月5日" を通し番号に
            let s = a.first().map(|v| v.display()).unwrap_or_default();
            if let Some(t) = super::super::typed::interpret(&s, date1904) {
                return Ok(Value::Number(t.value.floor()));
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
        "TIMEVALUE" => {
            // "13:30"・"13:30:00" を日の割合に。24時を超えた分は日に
            // 繰り上がるので、割合だけを残す(Excel と同じ)
            let s = a.first().map(|v| v.display()).unwrap_or_default();
            if let Some(t) = super::super::typed::interpret(s.trim(), date1904) {
                return Ok(Value::Number(t.value.rem_euclid(1.0)));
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
        "EDATE" | "EOMONTH" => {
            // n ヶ月あと(前)。EDATE は同じ日(無ければ月末)、EOMONTH はその月末
            let serial = a.first().map(|v| v.as_number()).unwrap_or(0.0) as i64;
            let months = a.get(1).map(|v| v.as_number()).unwrap_or(0.0) as i64;
            if serial < 0 || months.unsigned_abs() > 1_000_000 {
                return Ok(Value::Error("#NUM!".into()));
            }
            let (y, m, d) = civil_from_serial(serial, ep);
            let month_end = date_serial_at(y, m + months + 1, 1, ep) - 1;
            match date_value(y, m + months, d, ep) {
                _ if name == "EOMONTH" => date_value(y, m + months + 1, 0, ep),
                Value::Number(n) => Value::Number(n.min(month_end as f64)),
                e => e,
            }
        }
        "DATEDIF" => {
            // DATEDIF(始, 終, 単位) — 単位は Y/M/D/YM/MD/YD
            let s = a.first().map(|v| v.as_number()).unwrap_or(0.0) as i64;
            let e = a.get(1).map(|v| v.as_number()).unwrap_or(0.0) as i64;
            let unit = a.get(2).map(|v| v.display().to_uppercase()).unwrap_or_default();
            if e < s {
                return Ok(Value::Error("#NUM!".into()));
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
                    // 年を無視した日数: 始の年を終の直前まで進めて引く
                    let anchor = date_serial_at(ey - i64::from(borrow), sm, sd, ep);
                    e - anchor
                }
                "MD" => {
                    // 月を無視した日数: 始の「日」を終の月(足りなければ前月)に置いて引く
                    let (ay, am) = if ed >= sd {
                        (ey, em)
                    } else if em == 1 {
                        (ey - 1, 12)
                    } else {
                        (ey, em - 1)
                    };
                    e - date_serial_at(ay, am, sd, ep)
                }
                _ => return Ok(Value::Error("#VALUE!".into())),
            } as f64)
        }
        "WORKDAY" => {
            // WORKDAY(始, 日数, [休みの日…]) — 土日と休みを飛ばして数える
            let mut cur = a.first().map(|v| v.as_number()).unwrap_or(0.0) as i64;
            let days = a.get(1).map(|v| v.as_number()).unwrap_or(0.0) as i64;
            let holidays: HashSet<i64> =
                a.get(2..).unwrap_or(&[]).iter().map(|v| v.as_number() as i64).collect();
            if days.abs() > 1_000_000 {
                return Ok(Value::Error("#NUM!".into()));
            }
            let step = if days < 0 { -1 } else { 1 };
            let mut left = days.abs();
            while left > 0 {
                cur += step;
                let w = weekday0(cur, ep);
                if w != 0 && w != 6 && !holidays.contains(&cur) {
                    left -= 1;
                }
            }
            Value::Number(cur as f64)
        }
        "NETWORKDAYS" => {
            // NETWORKDAYS(始, 終, [休みの日…]) — 両端を含む平日の数
            let s = a.first().map(|v| v.as_number()).unwrap_or(0.0) as i64;
            let e = a.get(1).map(|v| v.as_number()).unwrap_or(0.0) as i64;
            let holidays: HashSet<i64> =
                a.get(2..).unwrap_or(&[]).iter().map(|v| v.as_number() as i64).collect();
            let (lo, hi) = (s.min(e), s.max(e));
            if hi - lo > 10_000_000 {
                return Ok(Value::Error("#NUM!".into()));
            }
            let n = (lo..=hi)
                .filter(|d| {
                    let w = weekday0(*d, ep);
                    w != 0 && w != 6 && !holidays.contains(d)
                })
                .count() as i64;
            Value::Number(if e < s { -n } else { n } as f64)
        }
        "WORKDAY.INTL" => {
            // WORKDAY.INTL(始, 日数, [週末], [休みの日…]) — 週末を選べる形
            let mut cur = a.first().map(|v| v.as_number()).unwrap_or(0.0) as i64;
            let days = a.get(1).map(|v| v.as_number()).unwrap_or(0.0) as i64;
            if matches!(a.get(2), Some(Value::Text(t)) if t.len() != 7 || !t.chars().all(|c| matches!(c, '0' | '1'))) {
                return Ok(Value::Error("#VALUE!".into()));
            }
            let Some(wk) = weekend_days(a.get(2)) else {
                // A number that is no weekend, or a week without a working day
                return Ok(Value::Error(if matches!(a.get(2), Some(Value::Text(_))) { "#VALUE!" } else { "#NUM!" }.into()));
            };
            let holidays: HashSet<i64> =
                a.get(3..).unwrap_or(&[]).iter().map(|v| v.as_number() as i64).collect();
            if days.abs() > 1_000_000 {
                return Ok(Value::Error("#NUM!".into()));
            }
            let step = if days < 0 { -1 } else { 1 };
            let mut left = days.abs();
            while left > 0 {
                cur += step;
                if !wk[weekday0(cur, ep) as usize] && !holidays.contains(&cur) {
                    left -= 1;
                }
            }
            Value::Number(cur as f64)
        }
        "NETWORKDAYS.INTL" => {
            // NETWORKDAYS.INTL(始, 終, [週末], [休みの日…]) — 両端を含む仕事日の数
            let s = a.first().map(|v| v.as_number()).unwrap_or(0.0) as i64;
            let e = a.get(1).map(|v| v.as_number()).unwrap_or(0.0) as i64;
            if matches!(a.get(2), Some(Value::Text(t)) if t.len() != 7 || !t.chars().all(|c| matches!(c, '0' | '1'))) {
                return Ok(Value::Error("#VALUE!".into()));
            }
            let Some(wk) = weekend_days(a.get(2)) else {
                // A week without a working day has none; a number that is no weekend is an error
                return Ok(if matches!(a.get(2), Some(Value::Text(_))) { Value::Number(0.0) } else { Value::Error("#NUM!".into()) });
            };
            let holidays: HashSet<i64> =
                a.get(3..).unwrap_or(&[]).iter().map(|v| v.as_number() as i64).collect();
            let (lo, hi) = (s.min(e), s.max(e));
            if hi - lo > 10_000_000 {
                return Ok(Value::Error("#NUM!".into()));
            }
            let n = (lo..=hi)
                .filter(|d| !wk[weekday0(*d, ep) as usize] && !holidays.contains(d))
                .count() as i64;
            Value::Number(if e < s { -n } else { n } as f64)
        }
        "DAYS" => {
            let end = a.first().map(|v| v.as_number()).unwrap_or(0.0);
            let start = a.get(1).map(|v| v.as_number()).unwrap_or(0.0);
            Value::Number(end - start)
        }
        "DAYS360" => {
            // DAYS360(開始日, 終了日, [方式])。方式 FALSE(既定)= 米国方式、
            // TRUE = ヨーロッパ方式
            let s = a.first().map(|v| v.as_number()).unwrap_or(0.0) as i64;
            let e = a.get(1).map(|v| v.as_number()).unwrap_or(0.0) as i64;
            let european = a.get(2).map(|v| v.as_number() != 0.0).unwrap_or(false);
            Value::Number(days360(s, e, ep, european) as f64)
        }
        "YEARFRAC" => {
            // 基準 0=30/360 米国(既定) 1=実際の日数/実際の年の日数 2=/360
            // 3=/365 4=30/360 ヨーロッパ。開始日と終了日が逆でも正の値(Excel と同じ)
            let s0 = a.first().map(|v| v.as_number()).unwrap_or(0.0) as i64;
            let e0 = a.get(1).map(|v| v.as_number()).unwrap_or(0.0) as i64;
            let (s, e) = (s0.min(e0), s0.max(e0));
            let basis = a.get(2).map(|v| v.as_number()).unwrap_or(0.0) as i64;
            if !(0..=4).contains(&basis) {
                return Ok(Value::Error("#NUM!".into()));
            }
            let days = (e - s) as f64;
            let (sy, sm, sd) = civil_from_serial(s, ep);
            let (ey, em, ed) = civil_from_serial(e, ep);
            let year_len = |y: i64| if is_leap(y) { 366.0 } else { 365.0 };
            Value::Number(match basis {
                1 => {
                    // 同じ年ならその年の日数。1年以内なら、間に 2月29日 が
                    // あるとき 366、無ければ 365。1年を超えるなら、またぐ
                    // 年の日数の平均(Excel と同じ)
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
                    // 米国(NASD)方式。開始日が 2月の最終日なら 30 日、
                    // 終了日も 2月の最終日ならそれも 30 日。31 日は 30 日に
                    // (終了日は開始日が 30 日のときだけ)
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
        "WEEKNUM" => {
            // WEEKNUM(日付, [基準])。基準 1(既定)は日曜始まり、2 は月曜始まり、
            // 11〜17 は月曜〜日曜始まり、21 は ISO 8601(月曜始まりで、木曜を
            // 含む週が第1週)。1 月 1 日を含む週が第1週です(Excel と同じ)
            let serial = a.first().map(|v| v.as_number()).unwrap_or(0.0) as i64;
            let kind = a.get(1).map(|v| v.as_number()).unwrap_or(1.0) as i64;
            if kind == 21 {
                return Ok(Value::Number(iso_weeknum(serial, ep) as f64));
            }
            let Some(start) = week_start(kind).filter(|_| kind != 3) else {
                return Ok(Value::Error("#NUM!".into()));
            };
            let (y, _, _) = civil_from_serial(serial, ep);
            let jan1 = date_serial_at(y, 1, 1, ep);
            let head = (weekday0(jan1, ep) - start).rem_euclid(7);
            // Floor division: serial 0 (the fictitious 1900-01-00) is week 0, as in Excel
            Value::Number(((serial - jan1 + head).div_euclid(7) + 1) as f64)
        }
        "ISOWEEKNUM" => {
            // ISO 8601: 木曜を含む週がその年の第1週
            let serial = a.first().map(|v| v.as_number()).unwrap_or(0.0) as i64;
            Value::Number(iso_weeknum(serial, ep) as f64)
        }
        _ => return maths::call(name, given),
    })
}

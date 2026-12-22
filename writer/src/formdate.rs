//! Dates of a date picker content control (`w:date`, ECMA-376 17.5.2.6): the calendar days, the text
//! in the format of the file (`w:dateFormat`, 17.5.2.4) and the stored value (`w:fullDate`)

/// Days since 1970-01-01 of a civil date (proleptic Gregorian calendar)
pub(crate) fn days_from_civil(y: i32, m: u32, d: u32) -> i64 {
    let y = i64::from(y) - i64::from(m <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (i64::from(m) + 9) % 12;
    let doy = (153 * mp + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// The civil date of a number of days since 1970-01-01
pub(crate) fn civil_from_days(z: i64) -> (i32, u32, u32) {
    let z = z + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    ((y + i64::from(m <= 2)) as i32, m, d)
}

/// 0 for Monday … 6 for Sunday
pub(crate) fn weekday(y: i32, m: u32, d: u32) -> u32 {
    (days_from_civil(y, m, d) + 3).rem_euclid(7) as u32
}

pub(crate) fn days_in_month(y: i32, m: u32) -> u32 {
    let next = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
    (days_from_civil(next.0, next.1, 1) - days_from_civil(y, m, 1)) as u32
}

/// Today in the local time zone (the `date` program; the UTC date when it is not there)
pub(crate) fn today() -> (i32, u32, u32) {
    let from_cmd = std::process::Command::new("date")
        .arg("+%Y-%m-%d")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| parse_date(String::from_utf8_lossy(&o.stdout).trim()));
    from_cmd.unwrap_or_else(|| {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        civil_from_days(secs.div_euclid(86400))
    })
}

/// The date in `2026-12-25` or `2026-12-25T00:00:00Z` (the value of `w:fullDate`)
pub(crate) fn parse_date(s: &str) -> Option<(i32, u32, u32)> {
    let head = s.get(..10)?;
    let mut it = head.split('-');
    let y: i32 = it.next()?.parse().ok()?;
    let m: u32 = it.next()?.parse().ok()?;
    let d: u32 = it.next()?.parse().ok()?;
    ((1..=12).contains(&m) && d >= 1 && d <= days_in_month(y, m) && it.next().is_none()).then_some((y, m, d))
}

/// `w:fullDate` of a date: midnight, as Word writes it
pub(crate) fn full_date(y: i32, m: u32, d: u32) -> String {
    format!("{y:04}-{m:02}-{d:02}T00:00:00Z")
}

/// The era of a date (Japanese calendar): the name and the year in it
fn era(y: i32, m: u32, d: u32) -> Option<(&'static str, &'static str, i32)> {
    let key = (y, m, d);
    [
        ((2019, 5, 1), "令和", "R", 2018),
        ((1989, 1, 8), "平成", "H", 1988),
        ((1926, 12, 25), "昭和", "S", 1925),
        ((1912, 7, 30), "大正", "T", 1911),
        ((1868, 10, 23), "明治", "M", 1867),
    ]
    .into_iter()
    .find(|(from, ..)| key >= *from)
    .map(|(_, name, short, base)| (name, short, y - base))
}

const JA_WEEK: [&str; 7] = ["月", "火", "水", "木", "金", "土", "日"];
const EN_WEEK: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
const EN_MONTH: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November",
    "December",
];

pub(crate) fn is_japanese(lid: &str) -> bool {
    lid.to_ascii_lowercase().starts_with("ja")
}

/// The name of a month as the calendar of the language shows it ("12月", "December")
pub(crate) fn month_name(m: u32, lid: &str) -> String {
    if is_japanese(lid) { format!("{m}月") } else { EN_MONTH[(m as usize - 1) % 12].to_string() }
}

/// The short names of the weekdays, Monday first
pub(crate) fn week_heads(lid: &str) -> [String; 7] {
    std::array::from_fn(|i| {
        if is_japanese(lid) { JA_WEEK[i].to_string() } else { EN_WEEK[i].chars().take(2).collect() }
    })
}

/// The text of a date in a date format of Word (`yyyy/MM/dd`, `yyyy"年"M"月"d"日"`, `ggge年M月d日`,
/// `dddd, MMMM d, yyyy`): `y`, `M`, `d` and `g`, `e` of the Japanese eras; text in quotes and any
/// other letter stand as they are
pub(crate) fn format_date(fmt: &str, lid: &str, y: i32, m: u32, d: u32) -> String {
    let ja = is_japanese(lid);
    let wd = weekday(y, m, d) as usize;
    let c: Vec<char> = fmt.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < c.len() {
        let ch = c[i];
        let mut n = 1;
        while i + n < c.len() && c[i + n] == ch {
            n += 1;
        }
        match ch {
            '"' | '\'' => {
                // text in quotes
                let mut j = i + 1;
                while j < c.len() && c[j] != ch {
                    out.push(c[j]);
                    j += 1;
                }
                i = j + 1;
                continue;
            }
            '\\' if i + 1 < c.len() => {
                out.push(c[i + 1]);
                i += 2;
                continue;
            }
            'y' => out.push_str(&if n <= 2 { format!("{:02}", y.rem_euclid(100)) } else { format!("{y:04}") }),
            'M' => out.push_str(&match n {
                1 => m.to_string(),
                2 => format!("{m:02}"),
                _ if ja => format!("{m}月"),
                3 => month_name(m, lid).chars().take(3).collect(),
                _ => month_name(m, lid),
            }),
            'd' => out.push_str(&match n {
                1 => d.to_string(),
                2 => format!("{d:02}"),
                3 if ja => JA_WEEK[wd].to_string(),
                3 => EN_WEEK[wd].chars().take(3).collect(),
                _ if ja => format!("{}曜日", JA_WEEK[wd]),
                _ => EN_WEEK[wd].to_string(),
            }),
            'g' => match era(y, m, d) {
                Some((name, short, _)) => out.push_str(match n {
                    1 => short,
                    2 => &name[..name.char_indices().nth(1).map_or(name.len(), |(k, _)| k)],
                    _ => name,
                }),
                None => out.push_str(&y.to_string()),
            },
            'e' => match era(y, m, d) {
                Some((_, _, ey)) => out.push_str(&if n >= 2 { format!("{ey:02}") } else { ey.to_string() }),
                None => out.push_str(&y.to_string()),
            },
            _ => out.extend(std::iter::repeat(ch).take(n)),
        }
        i += n;
    }
    out
}

/// The 42 days a month page of the calendar shows, Monday first: the date and whether it belongs to
/// the month
pub(crate) fn month_page(y: i32, m: u32) -> Vec<((i32, u32, u32), bool)> {
    let first = days_from_civil(y, m, 1);
    let start = first - i64::from(weekday(y, m, 1));
    (0..42)
        .map(|k| {
            let dt = civil_from_days(start + k);
            (dt, dt.0 == y && dt.1 == m)
        })
        .collect()
}

/// The date of `(y, m, d)` moved by `days`
pub(crate) fn add_days(y: i32, m: u32, d: u32, days: i64) -> (i32, u32, u32) {
    civil_from_days(days_from_civil(y, m, d) + days)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_calendar_knows_the_weekday_and_the_month_page() {
        // 2026-12-23 is a Wednesday (the day of the pictures of this feature)
        assert_eq!(weekday(2026, 12, 23), 2);
        assert_eq!(days_in_month(2026, 2), 28);
        assert_eq!(days_in_month(2028, 2), 29);
        let page = month_page(2026, 12);
        assert_eq!(page.len(), 42);
        assert_eq!(page[0].0, (2026, 11, 30), "December 2026 starts on a Tuesday: Monday is Nov 30");
        assert!(!page[0].1 && page[1].1);
        assert_eq!(parse_date("2026-12-18T20:19:18Z"), Some((2026, 12, 18)));
        assert_eq!(parse_date("2026-02-30"), None);
        assert_eq!(full_date(2026, 3, 4), "2026-03-04T00:00:00Z");
    }

    #[test]
    fn the_text_follows_the_date_format_of_the_file() {
        assert_eq!(format_date("yyyy/MM/dd", "ja-JP", 2026, 12, 5), "2026/12/05");
        assert_eq!(format_date("yyyy\"年\"M\"月\"d\"日\"", "ja-JP", 2026, 1, 5), "2026年1月5日");
        assert_eq!(format_date("yyyy年M月d日", "ja-JP", 2026, 1, 5), "2026年1月5日");
        assert_eq!(format_date("ggge年M月d日", "ja-JP", 2026, 12, 23), "令和8年12月23日");
        assert_eq!(format_date("ggge年M月d日", "ja-JP", 2019, 4, 30), "平成31年4月30日");
        assert_eq!(format_date("dddd, MMMM d, yyyy", "en-US", 2026, 12, 23), "Wednesday, December 23, 2026");
        assert_eq!(format_date("d MMM yy", "en-US", 2026, 12, 23), "23 Dec 26");
        assert_eq!(format_date("yyyy年M月d日(ddd)", "ja-JP", 2026, 12, 23), "2026年12月23日(水)");
    }
}

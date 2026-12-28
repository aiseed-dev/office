//! What a string typed into a cell becomes: a number, a date, a time, a percentage, a currency
//! amount, or text.
//!
//! The rules follow Excel for Microsoft 365 with the Japanese locale (Euro-Office behaves the
//! same where it is the same). The screen editor and any other caller that wants "what a person
//! typing this would get" share this one routine. The Python API does not use it: assigning a
//! Python string to a cell keeps the string as text.
//!
//! Rules (the chosen ones are recorded in `docs/design/calc.ja.adoc`, "セルに打った字の読み方"):
//!
//! - A leading apostrophe makes text; the apostrophe is not kept.
//! - A string that starts with a space (ASCII or ideographic) is text.
//! - Full-width digits, signs, separators and letters are read as their ASCII forms
//!   (`２０２６／９／５` is the same as `2026/9/5`). The text typed is kept when it is text.
//! - Numbers: sign, thousands separators (groups of three), decimal point, exponent, percent,
//!   `¥` currency, accounting parentheses, mixed fractions (`1 1/2`). Leading zeros are dropped
//!   (`007` is 7), as in Excel. `inf`, `nan` and similar words are text.
//! - Dates: `2026/9/5`, `2026-9-5`, `2026.9.5`, `9/5` (this year), `2026/9` (the 1st),
//!   `2026年9月5日`, `9月5日`, `2026年9月`, and with an era, `令和8年9月5日`, `R8.9.5`,
//!   `R8/9/5`, `令和元年5月1日`; before 1900 stays text.
//! - Times: `10:30`, `10:30:15`, `10:30 PM`, `10時30分`, `10時30分15秒`; and a date and a
//!   time with a space between.

use super::gc::core::date::{days_in_month_in, DateSystem};
use super::gc::core::parse::{current_year, parse_typed_number};
use super::{date_serial_at, excel_epoch};

/// A typed number with the number format Excel applies when the cell is General
#[derive(Debug, Clone, PartialEq)]
pub struct Typed {
    pub value: f64,
    /// None for a plain number
    pub format: Option<String>,
}

/// The era formats Excel gives a typed Japanese era date
const FMT_ERA_YMD: &str = "[$-411]ggge\"年\"m\"月\"d\"日\"";
const FMT_ERA_YM: &str = "[$-411]ggge\"年\"m\"月\"";
const FMT_YMD: &str = "yyyy/m/d";
const FMT_YM: &str = "yyyy\"年\"m\"月\"";
const FMT_MD: &str = "m\"月\"d\"日\"";
const FMT_YMD_KANJI: &str = "yyyy\"年\"m\"月\"d\"日\"";
const FMT_JA_HOUR_MINUTE: &str = "h\"時\"mm\"分\"";
const FMT_JA_TIME: &str = "h\"時\"mm\"分\"ss\"秒\"";

/// Reads what was typed. None means the string stays text (or is empty, a formula or a
/// boolean, which the caller handles).
pub fn interpret(s: &str, date1904: bool) -> Option<Typed> {
    interpret_in(s, date1904, current_year())
}

/// As [`interpret`] with the year used for dates typed without one
pub fn interpret_in(s: &str, date1904: bool, this_year: i64) -> Option<Typed> {
    if s.is_empty() || s.starts_with('\'') || s.starts_with(char::is_whitespace) {
        return None;
    }
    let sys = if date1904 { DateSystem::D1904 } else { DateSystem::D1900 };
    let t = narrow(s.trim());
    if t.is_empty() || t.starts_with('=') {
        return None;
    }
    // Era and kanji dates and times first: gc does not know them
    if let Some((n, f)) = ja_date_time(&t, sys, this_year) {
        return Some(Typed { value: n, format: Some(f) });
    }
    // Currency: ¥ is read as the sign gc knows
    let (t2, yen) = yen_to_dollar(&t);
    let (n, f) = parse_typed_number(&t2, sys)?;
    let mut format = f.map(str::to_string);
    if yen {
        format = format.map(|f| f.replace("\"$\"", "\"¥\""));
    }
    // Excel keeps the decimals typed in a percentage (12.5% shows 12.5%)
    if let (Some(f), Some(body)) = (format.as_deref(), t.strip_suffix('%')) {
        if f.ends_with('%') {
            let dec = body.split_once('.').map_or(0, |(_, d)| d.chars().filter(char::is_ascii_digit).count());
            format = Some(if dec == 0 { "0%".to_string() } else { format!("0.{}%", "0".repeat(dec)) });
        }
    }
    // Japanese Excel shows dates in the locale's own forms
    let format = format.map(|f| match f.as_str() {
        "yyyy-mm-dd" | "m/d/yyyy" => FMT_YMD.to_string(),
        "d-mmm" if !t.chars().any(|c| c.is_ascii_alphabetic()) => FMT_MD.to_string(),
        "mmm-yy" if !t.chars().any(|c| c.is_ascii_alphabetic()) => FMT_YM.to_string(),
        "m/d/yyyy h:mm" => "yyyy/m/d h:mm".to_string(),
        _ => f,
    });
    if !n.is_finite() {
        return None;
    }
    Some(Typed { value: n, format })
}

/// Full-width ASCII and the ideographic space to their ASCII forms
fn narrow(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
            '\u{3000}' => ' ',
            '\u{FFE5}' => '¥',
            '\u{2212}' => '-',
            _ => c,
        })
        .collect()
}

/// `¥1,000` and `-¥1,000` as `$1,000`
fn yen_to_dollar(t: &str) -> (String, bool) {
    if t.contains('¥') && !t.contains('$') {
        (t.replace('¥', "$"), true)
    } else {
        (t.to_string(), false)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Tok {
    Num(i64, usize),
    Sep(char),
    Era(i64),
    FirstYear,
}

/// Splits into numbers, separators and an era. None when something else is in it
fn tokens(t: &str) -> Option<Vec<Tok>> {
    let cs: Vec<char> = t.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < cs.len() {
        let c = cs[i];
        if c.is_ascii_digit() {
            let st = i;
            while i < cs.len() && cs[i].is_ascii_digit() {
                i += 1;
            }
            let txt: String = cs[st..i].iter().collect();
            out.push(Tok::Num(txt.parse().ok()?, txt.len()));
            continue;
        }
        let two: String = cs[i..(i + 2).min(cs.len())].iter().collect();
        // The era's first year in the Gregorian calendar, minus one
        let era = match two.as_str() {
            "令和" => Some(2018),
            "平成" => Some(1988),
            "昭和" => Some(1925),
            "大正" => Some(1911),
            "明治" => Some(1867),
            _ => None,
        };
        if let Some(b) = era {
            out.push(Tok::Era(b));
            i += 2;
            continue;
        }
        match c {
            // A letter era only starts the string and has a digit after it
            'R' | 'r' | 'H' | 'h' | 'S' | 's' | 'T' | 't' | 'M' | 'm' if out.is_empty()
                && cs.get(i + 1).is_some_and(|d| d.is_ascii_digit() || *d == '元') => {
                out.push(Tok::Era(match c.to_ascii_uppercase() {
                    'R' => 2018,
                    'H' => 1988,
                    'S' => 1925,
                    'T' => 1911,
                    _ => 1867,
                }));
            }
            '元' => out.push(Tok::FirstYear),
            '/' | '-' | '.' | '年' | '月' | '日' => out.push(Tok::Sep(c)),
            _ => return None,
        }
        i += 1;
    }
    Some(out)
}

fn ymd_serial(sys: DateSystem, y: i64, m: i64, d: i64) -> Option<f64> {
    if !(1..=12).contains(&m) || d < 1 || !(1900..=9999).contains(&y) {
        return None;
    }
    if d > days_in_month_in(sys, y as i32, m as u32) as i64 {
        return None;
    }
    let s = date_serial_at(y, m, d, excel_epoch(sys == DateSystem::D1904)) as f64;
    let min = if sys == DateSystem::D1904 { 0.0 } else { 1.0 };
    (s >= min).then_some(s)
}

/// Dates with an era or kanji separators, and times with kanji
fn ja_date_time(t: &str, sys: DateSystem, this_year: i64) -> Option<(f64, String)> {
    if let Some(r) = ja_time(t) {
        return Some(r);
    }
    // A date, a space, a time
    if let Some((a, b)) = t.split_once(' ') {
        let b = b.trim();
        if !b.is_empty() && (b.contains(':') || b.contains('時')) {
            let date = ja_date(a.trim(), sys, this_year).or_else(|| {
                let (n, f) = parse_typed_number(a.trim(), sys)?;
                Some((n, f?.to_string()))
            })?;
            let time = ja_time(b).map(|(n, _)| n).or_else(|| {
                let (n, f) = parse_typed_number(b, sys)?;
                f.filter(|f| f.starts_with('h') || f.starts_with("[h")).map(|_| n)
            })?;
            if time >= 1.0 {
                return None;
            }
            let f = if date.1.starts_with("[$-411]") || date.1.contains('年') { date.1.clone() } else { FMT_YMD.to_string() };
            return Some((date.0 + time, format!("{f} h:mm")));
        }
    }
    ja_date(t, sys, this_year)
}

fn ja_date(t: &str, sys: DateSystem, this_year: i64) -> Option<(f64, String)> {
    let tk = tokens(t)?;
    use Tok::*;
    let (era, rest): (Option<i64>, &[Tok]) = match tk.first() {
        Some(Era(b)) => (Some(*b), &tk[1..]),
        _ => (None, &tk[..]),
    };
    if let Some(base) = era {
        // year (number or 元) sep month sep day [日]
        let y = match rest.first()? {
            Num(n, _) => *n,
            FirstYear => 1,
            _ => return None,
        };
        let year = base + y;
        let (s1, m, s2, d, tail) = match rest.get(1..)? {
            [Sep(s1), Num(m, _), Sep(s2), Num(d, _), tail @ ..] => (*s1, *m, *s2, Some(*d), tail),
            [Sep(s1), Num(m, _), Sep(s2), tail @ ..] if *s2 == '月' => (*s1, *m, *s2, None, tail),
            _ => return None,
        };
        if !same_pair(s1, s2) {
            return None;
        }
        return match (d, tail) {
            (Some(d), []) => ymd_serial(sys, year, m, d).map(|n| (n, FMT_ERA_YMD.to_string())),
            (Some(d), [Sep('日')]) if s2 == '月' => {
                ymd_serial(sys, year, m, d).map(|n| (n, FMT_ERA_YMD.to_string()))
            }
            (None, []) => ymd_serial(sys, year, m, 1).map(|n| (n, FMT_ERA_YM.to_string())),
            _ => None,
        };
    }
    match &tk[..] {
        [Num(y, 4), Sep('年'), Num(m, _), Sep('月'), Num(d, _), Sep('日')]
        | [Num(y, 4), Sep('年'), Num(m, _), Sep('月'), Num(d, _)] => {
            ymd_serial(sys, *y, *m, *d).map(|n| (n, FMT_YMD_KANJI.to_string()))
        }
        [Num(y, 4), Sep('年'), Num(m, _), Sep('月')] => {
            ymd_serial(sys, *y, *m, 1).map(|n| (n, FMT_YM.to_string()))
        }
        [Num(m, _), Sep('月'), Num(d, _), Sep('日')] | [Num(m, _), Sep('月'), Num(d, _)] => {
            ymd_serial(sys, this_year, *m, *d).map(|n| (n, FMT_MD.to_string()))
        }
        // 2026/9 is the first of September 2026
        [Num(y, 4), Sep('/' | '-' | '.'), Num(m, _)] => {
            ymd_serial(sys, *y, *m, 1).map(|n| (n, FMT_YM.to_string()))
        }
        // y/m/d with a four-digit year, any of / - .
        [Num(y, 4), Sep(a), Num(m, _), Sep(b), Num(d, _)] if a == b && matches!(a, '/' | '-' | '.') => {
            ymd_serial(sys, *y, *m, *d).map(|n| (n, FMT_YMD.to_string()))
        }
        _ => None,
    }
}

/// The separators of one date match: 年…月 or the same mark twice
fn same_pair(a: char, b: char) -> bool {
    (a == '年' && b == '月') || (a == b && matches!(a, '/' | '-' | '.'))
}

/// `10時30分` and `10時30分15秒`
fn ja_time(t: &str) -> Option<(f64, String)> {
    let (h, rest) = t.split_once('時')?;
    let h: f64 = h.parse().ok().filter(|v: &f64| (0.0..10000.0).contains(v))?;
    let (m, rest) = rest.split_once('分')?;
    let m: f64 = m.parse().ok().filter(|v: &f64| (0.0..60.0).contains(v))?;
    if rest.is_empty() {
        return Some(((h * 3600.0 + m * 60.0) / 86400.0, FMT_JA_HOUR_MINUTE.to_string()));
    }
    let sec = rest.strip_suffix('秒')?;
    let s: f64 = sec.parse().ok().filter(|v: &f64| (0.0..60.0).contains(v))?;
    Some(((h * 3600.0 + m * 60.0 + s) / 86400.0, FMT_JA_TIME.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> Option<(f64, Option<String>)> {
        interpret_in(s, false, 2026).map(|x| (x.value, x.format))
    }
    fn serial(y: i64, m: i64, d: i64) -> f64 {
        date_serial_at(y, m, d, excel_epoch(false)) as f64
    }

    #[test]
    fn plain_numbers_and_zero_padding() {
        assert_eq!(t("123"), Some((123.0, None)));
        assert_eq!(t("007"), Some((7.0, None)));
        assert_eq!(t("-1.5"), Some((-1.5, None)));
        assert_eq!(t("１２３"), Some((123.0, None)));
        assert_eq!(t("1,000"), Some((1000.0, Some("#,##0".into()))));
        assert_eq!(t("１，２３４．５"), Some((1234.5, Some("#,##0.00".into()))));
        assert_eq!(t("(100)").map(|x| x.0), Some(-100.0));
    }

    #[test]
    fn words_that_rust_reads_as_numbers_stay_text() {
        for w in ["inf", "Infinity", "nan", "NaN", "1_000", "0x10", "e5"] {
            assert_eq!(t(w), None, "{w}");
        }
    }

    #[test]
    fn text_forms() {
        assert_eq!(t("'0123"), None);
        assert_eq!(t("　2020"), None);
        assert_eq!(t(" 5"), None);
        assert_eq!(t("abc"), None);
        assert_eq!(t("=1+2"), None);
        assert_eq!(t(""), None);
        assert_eq!(t("2026/13/5"), None);
        assert_eq!(t("2026/2/30"), None);
        assert_eq!(t("1899/12/31"), None);
    }

    #[test]
    fn percent_keeps_the_decimals_typed() {
        assert_eq!(t("50%"), Some((0.5, Some("0%".into()))));
        assert_eq!(t("12.5%"), Some((0.125, Some("0.0%".into()))));
        assert_eq!(t("５０％"), Some((0.5, Some("0%".into()))));
    }

    #[test]
    fn yen_currency() {
        assert_eq!(t("¥1,000"), Some((1000.0, Some("\"¥\"#,##0".into()))));
        assert_eq!(t("￥1,000"), Some((1000.0, Some("\"¥\"#,##0".into()))));
        assert_eq!(t("-¥1,000.5").map(|x| x.0), Some(-1000.5));
    }

    #[test]
    fn western_dates() {
        let f = Some("yyyy/m/d".to_string());
        assert_eq!(t("2026/9/5"), Some((serial(2026, 9, 5), f.clone())));
        assert_eq!(t("2026-9-5"), Some((serial(2026, 9, 5), f.clone())));
        assert_eq!(t("2026.9.5"), Some((serial(2026, 9, 5), f.clone())));
        assert_eq!(t("２０２６／９／５"), Some((serial(2026, 9, 5), f)));
        assert_eq!(t("9/5"), Some((serial(2026, 9, 5), Some(FMT_MD.into()))));
        assert_eq!(t("2026/9"), Some((serial(2026, 9, 1), Some(FMT_YM.into()))));
    }

    #[test]
    fn kanji_dates() {
        assert_eq!(t("2026年9月5日"), Some((serial(2026, 9, 5), Some(FMT_YMD_KANJI.into()))));
        assert_eq!(t("9月5日"), Some((serial(2026, 9, 5), Some(FMT_MD.into()))));
        assert_eq!(t("2026年9月"), Some((serial(2026, 9, 1), Some(FMT_YM.into()))));
    }

    #[test]
    fn era_dates() {
        let want = Some((serial(2026, 9, 5), Some(FMT_ERA_YMD.to_string())));
        assert_eq!(t("令和8年9月5日"), want);
        assert_eq!(t("R8.9.5"), want);
        assert_eq!(t("r8/9/5"), want);
        assert_eq!(t("令和８年９月５日"), want);
        assert_eq!(t("令和元年5月1日").map(|x| x.0), Some(serial(2019, 5, 1)));
        assert_eq!(t("H31.4.30").map(|x| x.0), Some(serial(2019, 4, 30)));
        assert_eq!(t("S64.1.7").map(|x| x.0), Some(serial(1989, 1, 7)));
        assert_eq!(t("令和8年9月").map(|x| x.0), Some(serial(2026, 9, 1)));
        assert_eq!(t("R8.9"), None);
        assert_eq!(t("M1.1.1"), None, "before 1900 stays text");
        // A word that starts with an era letter is text
        assert_eq!(t("H2O"), None);
        assert_eq!(t("Mar"), None);
    }

    #[test]
    fn times() {
        let h = |x: f64| x / 24.0;
        assert_eq!(t("10:30"), Some((h(10.5), Some("h:mm".into()))));
        assert_eq!(t("10時30分"), Some((h(10.5), Some(FMT_JA_HOUR_MINUTE.into()))));
        assert_eq!(t("１０：３０"), Some((h(10.5), Some("h:mm".into()))));
        let (n, f) = t("10時30分15秒").unwrap();
        assert!((n - (10.0 * 3600.0 + 30.0 * 60.0 + 15.0) / 86400.0).abs() < 1e-12);
        assert_eq!(f.as_deref(), Some(FMT_JA_TIME));
        assert_eq!(t("25:00").map(|x| x.1), Some(Some("[h]:mm:ss".into())));
    }

    #[test]
    fn date_and_time() {
        let (n, f) = t("2026/9/5 10:30").unwrap();
        assert!((n - (serial(2026, 9, 5) + 10.5 / 24.0)).abs() < 1e-9);
        assert_eq!(f.as_deref(), Some("yyyy/m/d h:mm"));
        let (n, _) = t("令和8年9月5日 10:30").unwrap();
        assert!((n - (serial(2026, 9, 5) + 10.5 / 24.0)).abs() < 1e-9);
    }

    #[test]
    fn fractions() {
        assert_eq!(t("1 1/2"), Some((1.5, Some("# ?/?".into()))));
    }

    #[test]
    fn the_1904_system() {
        let x = interpret_in("1904/1/2", true, 2026).unwrap();
        assert_eq!(x.value, 1.0);
    }
}

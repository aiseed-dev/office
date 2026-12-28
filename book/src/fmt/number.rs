//! **A value by its number format** (`numFmt@formatCode`, ECMA-376 18.8.31): which of the sections
//! of the code speaks for the value, its colour, and the digits in their places.
use super::{affix, format_date, format_fraction, split_sections, structural, take_brackets};
use crate::types::Value;

/// One of the parts of a code between the semicolons
struct Section {
    /// Without the brackets of the colour and the condition
    code: String,
    color: Option<&'static str>,
    cond: Option<(Is, f64)>,
}

#[derive(Clone, Copy, PartialEq)]
enum Is {
    Less,
    LessOrEqual,
    More,
    MoreOrEqual,
    Equal,
    Not,
}

impl Section {
    fn read(part: &str) -> Section {
        let mut s = Section { code: String::new(), color: None, cond: None };
        let mut quoted = false;
        let mut it = part.char_indices();
        while let Some((i, c)) = it.next() {
            match c {
                '"' => quoted = !quoted,
                '\\' if !quoted => {
                    s.code.push(c);
                    s.code.extend(it.next().map(|(_, q)| q));
                    continue;
                }
                '[' if !quoted => {
                    let Some(end) = part[i..].find(']') else { break };
                    let inner = &part[i + 1..i + end];
                    let (color, cond) = (color_named(inner), condition(inner));
                    if color.is_some() || cond.is_some() {
                        s.color = color.or(s.color);
                        s.cond = cond.or(s.cond);
                    } else {
                        s.code.push_str(&part[i..=i + end]);
                    }
                    it.by_ref().find(|(at, _)| *at == i + end);
                    continue;
                }
                _ => {}
            }
            s.code.push(c);
        }
        s
    }

    fn is_for_text(&self) -> bool {
        structural(&self.code).contains('@')
    }

    fn takes(&self, n: f64) -> bool {
        self.cond.is_some_and(|(is, x)| match is {
            Is::Less => n < x,
            Is::LessOrEqual => n <= x,
            Is::More => n > x,
            Is::MoreOrEqual => n >= x,
            Is::Equal => n == x,
            Is::Not => n != x,
        })
    }

    /// The section is only for numbers below zero, so that it draws the sign itself
    fn only_negative(&self) -> bool {
        matches!(self.cond, Some((Is::Less, x)) if x <= 0.0) || matches!(self.cond, Some((Is::LessOrEqual | Is::Equal, x)) if x < 0.0)
    }
}

/// `[Red]`, `[赤]`, `[Color3]`: the names of Excel, English and Japanese, and the numbers of the
/// palette of 18.8.27 from its place 8 on
fn color_named(s: &str) -> Option<&'static str> {
    let s = s.trim().to_lowercase();
    let n = s.strip_prefix("color").or_else(|| s.strip_prefix('色')).and_then(|n| n.trim().parse::<usize>().ok());
    Some(match (s.as_str(), n) {
        (_, Some(n @ 1..=56)) => crate::theme::INDEXED[n + 7],
        ("black" | "黒", _) => "000000",
        ("blue" | "青", _) => "0000FF",
        ("cyan" | "水", _) => "00FFFF",
        ("green" | "緑", _) => "00FF00",
        ("magenta" | "紫", _) => "FF00FF",
        ("red" | "赤", _) => "FF0000",
        ("white" | "白", _) => "FFFFFF",
        ("yellow" | "黄", _) => "FFFF00",
        _ => return None,
    })
}

fn condition(s: &str) -> Option<(Is, f64)> {
    let ops = [("<=", Is::LessOrEqual), (">=", Is::MoreOrEqual), ("<>", Is::Not), ("<", Is::Less), (">", Is::More), ("=", Is::Equal)];
    let s = s.trim();
    ops.iter().find_map(|(op, is)| s.strip_prefix(op)?.trim().parse().ok().map(|x| (*is, x)))
}

/// The sections of a code: those for numbers, and the one for text when there is one
fn sections(code: &str) -> (Vec<Section>, Option<Section>) {
    let mut all: Vec<Section> = split_sections(code).iter().map(|p| Section::read(p)).collect();
    let text = (all.len() > 3 || all.last().is_some_and(Section::is_for_text)).then(|| all.pop()).flatten();
    all.truncate(3);
    (all, text)
}

/// The section for a number, and whether the sign of a negative one is still to be written.
/// `None`: the number meets none of the conditions
fn section_for(n: f64, all: &[Section]) -> Option<(&Section, bool)> {
    let (first, second) = (all.first()?, all.get(1));
    let Some(second) = second else {
        return (first.cond.is_none() || first.takes(n)).then_some((first, true));
    };
    if first.cond.is_none() && second.cond.is_none() {
        return Some(match all.get(2) {
            _ if n < 0.0 => (second, false),
            Some(zero) if n == 0.0 => (zero, true),
            _ => (first, true),
        });
    }
    let third = all.get(2);
    let firsts = if first.cond.is_some() { first.takes(n) } else { n > 0.0 || (n == 0.0 && third.is_none()) };
    // A second section without a condition is for what is left, or for negative numbers when a
    // third one is there for the rest
    let seconds = if second.cond.is_some() { second.takes(n) } else { third.is_none() || n < 0.0 };
    let s = if firsts { first } else if seconds { second } else { third? };
    Some((s, !s.only_negative()))
}

/// **The colour a number format gives the value**, `RRGGBB`. It is stronger than the colour of the
/// cell and of a conditional format, as in Euro-Office (`Cell.prototype._getValue2Result`)
pub fn format_color(v: &Value, code: Option<&str>) -> Option<&'static str> {
    let code = code.filter(|c| c.contains('['))?;
    let (numbers, text) = sections(code);
    match v {
        Value::Number(n) => section_for(*n, &numbers)?.0.color,
        Value::Text(_) => text?.color,
        _ => None,
    }
}

/// A text by the code: in the place of `@` of the section for text; without such a section it is
/// shown as it is
pub(super) fn text(t: &str, code: &str) -> Option<String> {
    let s = sections(code).1?;
    let mut out = String::new();
    for k in tokens(&s.code) {
        match k {
            Tok::At => out.push_str(t),
            Tok::Text(x) => out.push_str(&x),
            Tok::Place(c) => out.push(c),
            _ => {}
        }
    }
    Some(out)
}

/// A number by the code; `ep` is the day the workbook counts from
pub(super) fn number(n: f64, code: &str, ep: i64) -> String {
    let general = |x: f64| Value::Number(x).display();
    let (numbers, _) = sections(code);
    if numbers.is_empty() {
        return general(n);
    }
    let Some((s, sign)) = section_for(n, &numbers) else { return "########".into() };
    let (mut code, _, elapsed, mut lcid, _) = take_brackets(&s.code);
    // `[$-F800]` and `[$-F400]` are the long date and the time of the system: what stands after
    // them is only for a program that does not know them
    match lcid {
        Some(0xF800) => {
            let names = crate::datetime_names::names(&crate::locale_fmt::system_language());
            (code, lcid) = (names.long_date.to_string(), Some(names.lcid));
        }
        Some(0xF400) => code = "h:mm:ss".into(),
        _ => {}
    }
    if code.trim().is_empty() {
        return if numbers.len() > 1 { String::new() } else { general(n) };
    }
    let toks = tokens(&code);
    let sign = if n < 0.0 && sign { "-" } else { "" };
    if toks.iter().any(|t| matches!(t, Tok::General)) {
        let words = toks.iter().map(|t| match t {
            Tok::General => general(n.abs()),
            Tok::Text(x) => x.clone(),
            _ => String::new(),
        });
        return format!("{sign}{}", words.collect::<String>());
    }
    if let Some(s) = format_date(n, &code, elapsed, lcid, ep) {
        return s;
    }
    if !toks.iter().any(|t| matches!(t, Tok::Place(_))) {
        return format!("{sign}{}", affix(&code));
    }
    if let Some(f) = format_fraction(n, &code, !sign.is_empty()) {
        return f;
    }
    format!("{sign}{}", digits(n.abs(), &toks))
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Text(String),
    /// `0`, `#` or `?`
    Place(char),
    Point,
    Comma,
    Percent,
    /// `E+` (true) or `E-`
    Exp(bool),
    General,
    At,
}

fn tokens(code: &str) -> Vec<Tok> {
    let mut out: Vec<Tok> = Vec::new();
    let mut put = |t: Tok| match (out.last_mut(), t) {
        (Some(Tok::Text(a)), Tok::Text(b)) => a.push_str(&b),
        (_, t) => out.push(t),
    };
    let mut it = code.chars();
    loop {
        let rest = it.as_str();
        let Some(c) = it.next() else { break };
        let word = ["general", "g/標準"].into_iter().find(|w| {
            let mut a = rest.chars().flat_map(char::to_lowercase);
            w.chars().all(|x| a.next() == Some(x))
        });
        if let Some(w) = word {
            it.nth(w.chars().count() - 2);
            put(Tok::General);
            continue;
        }
        put(match c {
            '"' => Tok::Text(it.by_ref().take_while(|q| *q != '"').collect()),
            '\\' => Tok::Text(it.next().map(String::from).unwrap_or_default()),
            // The width of a sign, and a sign that fills the cell: nothing to write
            '_' | '*' => {
                it.next();
                continue;
            }
            '0' | '#' | '?' => Tok::Place(c),
            '.' => Tok::Point,
            ',' => Tok::Comma,
            '%' => Tok::Percent,
            '@' => Tok::At,
            'E' | 'e' if it.as_str().starts_with(['+', '-']) => Tok::Exp(it.next() == Some('+')),
            _ => Tok::Text(c.to_string()),
        });
    }
    out
}

/// The digits of `n` (not negative) in the places of a section
fn digits(n: f64, toks: &[Tok]) -> String {
    let is_place = |t: &Tok| matches!(t, Tok::Place(_));
    let count = |t: &[Tok]| t.iter().filter(|t| is_place(t)).count();
    let exp = toks.iter().position(|t| matches!(t, Tok::Exp(_))).filter(|i| count(&toks[..*i]) > 0);
    let (mantissa, power) = toks.split_at(exp.unwrap_or(toks.len()));
    let point = mantissa.iter().position(|t| *t == Tok::Point).unwrap_or(mantissa.len());
    let (whole, part) = mantissa.split_at(point);
    let decimals = count(part);
    // A comma between two places groups the digits; one after the last place divides by 1000
    let last_whole = whole.iter().rposition(is_place);
    let commas = |t: &[Tok]| t.iter().filter(|t| **t == Tok::Comma).count() as i32;
    let grouped = last_whole.is_some_and(|z| whole[..z].iter().skip_while(|t| !is_place(t)).any(|t| *t == Tok::Comma));
    let thousands = commas(&whole[last_whole.map_or(whole.len(), |z| z + 1)..]) + commas(part);
    let percent = toks.iter().filter(|t| **t == Tok::Percent).count() as i32;
    let mut n = n * 100f64.powi(percent) / 1000f64.powi(thousands);

    let mut e = 0;
    if exp.is_some() {
        // The exponent goes in steps of as many places as stand before the point
        let step = count(whole).max(1) as i32;
        let full = n;
        if n != 0.0 {
            e = super::juu_no_shisuu(n).div_euclid(step) * step;
            n = full / 10f64.powi(e);
            let shown: f64 = crate::round15::fixed(n, decimals).parse().unwrap_or(n);
            if shown >= 10f64.powi(step) {
                e += step;
                n = full / 10f64.powi(e);
            }
        }
    }
    let shown = crate::round15::fixed(n, decimals);
    let (int, frac) = shown.split_once('.').unwrap_or((&shown, ""));
    let mut out = whole_part(int.trim_start_matches('0'), whole, grouped);
    fraction_part(frac, part, &mut out);
    if let [Tok::Exp(plus), rest @ ..] = power {
        out.push('E');
        out.push_str(if e < 0 { "-" } else if *plus { "+" } else { "" });
        out.push_str(&whole_part(&e.abs().to_string(), rest, false));
    }
    out
}

/// The digits in the places before the point, from the right; what is left over stands at the first
/// place, and an empty place is a `0`, a blank (`?`) or nothing (`#`)
fn whole_part(int: &str, toks: &[Tok], grouped: bool) -> String {
    let first = toks.iter().position(|t| matches!(t, Tok::Place(_)));
    let mut left = int.chars().rev();
    let mut back: Vec<char> = Vec::new();
    let mut n = 0;
    let mut put = |d: char, back: &mut Vec<char>| {
        if grouped && n > 0 && n % 3 == 0 {
            back.push(',');
        }
        back.push(d);
        n += 1;
    };
    for (i, t) in toks.iter().enumerate().rev() {
        match t {
            Tok::Place(p) => {
                match (left.next(), p) {
                    (Some(d), _) => put(d, &mut back),
                    (None, '0') => put('0', &mut back),
                    (None, '?') => back.push(' '),
                    _ => {}
                }
                if Some(i) == first {
                    left.by_ref().for_each(|d| put(d, &mut back));
                }
            }
            Tok::Percent => back.push('%'),
            Tok::Text(s) => back.extend(s.chars().rev()),
            _ => {}
        }
    }
    // A code with no place before the point (`.00`) still shows the whole number
    left.for_each(|d| put(d, &mut back));
    back.iter().rev().collect()
}

/// The digits in the places after the point. Zeros at the end are left out at a `#` and are blanks
/// at a `?`
fn fraction_part(frac: &str, toks: &[Tok], out: &mut String) {
    let places: Vec<char> = toks.iter().filter_map(|t| if let Tok::Place(p) = t { Some(*p) } else { None }).collect();
    let mut k = 0;
    for t in toks {
        match t {
            Tok::Place(p) => {
                let needed = frac[k.min(frac.len())..].contains(|c| c != '0') || places[k..].contains(&'0');
                match (needed, p) {
                    (true, _) => out.push(frac[k..].chars().next().unwrap_or('0')),
                    (false, '?') => out.push(' '),
                    _ => {}
                }
                k += 1;
            }
            Tok::Point if k == 0 => out.push('.'),
            Tok::Percent => out.push('%'),
            Tok::Text(s) => out.push_str(s),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(v: f64, code: &str) -> String {
        crate::fmt::format_value_plain(&Value::Number(v), Some(code), false)
    }

    /// The examples of ECMA-376 18.8.31
    #[test]
    fn the_examples_of_the_standard() {
        for (v, code, want) in [
            (1234.59, "####.#", "1234.6"),
            (8.9, "#.000", "8.900"),
            (0.631, "0.#", "0.6"),
            (12.0, "#.0#", "12.0"),
            (1234.568, "#.0#", "1234.57"),
            (44.398, "???.???", " 44.398"),
            (102.65, "???.???", "102.65 "),
            (2.8, "???.???", "  2.8  "),
            (5.25, "# ???/???", "5 1/4"),
            (12000.0, "#,###", "12,000"),
            (12000.0, "#,", "12"),
            (12200000.0, "0.0,,", "12.2"),
        ] {
            assert_eq!(shown(v, code), want, "{v} {code}");
        }
        let both = "[Red][<=100];[Blue][>100]";
        let color = |v, code| format_color(&Value::Number(v), Some(code));
        assert_eq!((color(100.0, both), color(101.0, both)), (Some("FF0000"), Some("0000FF")));
        let t = |t: &str, code| crate::fmt::format_value_plain(&Value::Text(t.into()), Some(code), false);
        assert_eq!(t("June", "\"gross receipts for \"@"), "gross receipts for June");
        assert_eq!((t("a", "0;-0;0;\"b\""), t("a", "0;-0"), t("a", ";;;")), ("b".into(), "a".into(), String::new()));
    }

    #[test]
    fn literals_stand_between_the_places() {
        let phone = "[<=99999999]####\\-####;\\(00\\)\\ ####\\-####";
        assert_eq!(shown(12345678.0, phone), "1234-5678");
        assert_eq!(shown(312345678.0, phone), "(03) 1234-5678");
        assert_eq!(shown(1010001.0, "000\\-0000"), "101-0001");
        assert_eq!(shown(1234567.0, "#,##0\"円\""), "1,234,567円");
        assert_eq!(shown(1234567.0, "#,##0,\"千円\""), "1,235千円");
    }

    #[test]
    fn general_inside_a_code() {
        for (v, code, want) in [
            (261.0, "\"昨年 \"\\ General", "昨年  261"),
            (1.5, "G/標準\"個\"", "1.5個"),
            (-3.0, "General\"円\"", "-3円"),
            (-3.0, "General;\"△\"General", "△3"),
        ] {
            assert_eq!(shown(v, code), want, "{v} {code}");
        }
    }

    #[test]
    fn exponents_and_empty_places() {
        for (v, code, want) in [
            (12345.0, "0.00E+00", "1.23E+04"),
            (12345.0, "##0.0E+0", "12.3E+3"),
            (0.00012, "0.0E-0", "1.2E-4"),
            (12000.0, "0.0E-0", "1.2E4"),
            (999999.0, "0.00E+00", "1.00E+06"),
            (0.0, "0.00E+00", "0.00E+00"),
            (0.0, "#,###", ""),
            (0.0, "_ \"¥\"* \"-\"??_ ", "¥-  "),
            (0.5, "0%", "50%"),
            (12.5, ".00", "12.50"),
            (0.5, ".00", ".50"),
        ] {
            assert_eq!(shown(v, code), want, "{v} {code}");
        }
    }

    #[test]
    fn the_section_and_its_colour_follow_the_value() {
        let code = "#,##0;[赤]\"△ \"#,##0;[Color10]\"-\"";
        let of = |v| (shown(v, code), format_color(&Value::Number(v), Some(code)));
        assert_eq!(of(1500.0), ("1,500".into(), None));
        assert_eq!(of(-1500.0), ("△ 1,500".into(), Some("FF0000")));
        assert_eq!(of(0.0), ("-".into(), Some("008000")));
        assert_eq!(shown(-5.0, "[<100]0;0.0"), "-5");
        assert_eq!(shown(-5.0, "[>0]0;[<0]\"(\"0\")\";\"-\""), "(5)");
        assert_eq!(shown(5.0, "[=1]\"yes\";[=0]\"no\""), "########");
        assert_eq!(shown(1.0, "[=1]\"yes\";[=0]\"no\""), "yes");
    }
}

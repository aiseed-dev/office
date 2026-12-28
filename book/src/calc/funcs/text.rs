//! Functions of text: parts of a text, search, conversion, full and half width
//!
//! The functions that count bytes (LENB, LEFTB, …) count a full-width letter as 2 and a half-width
//! one (ASCII, half-width kana) as 1, as Excel does in Japanese.

use super::args::Args;
use super::*;

/// A name that is not of this family goes on to the next one
pub(super) fn call(name: &str, given: &Given) -> Result<Value, String> {
    let (a, date1904) = (Args(given.a), given.date1904);
    let answer = match name {
        "LEFT" | "RIGHT" | "MID" => part(name, a),
        "LEFTB" | "RIGHTB" | "MIDB" => part_of_bytes(name, a),
        "FIND" | "SEARCH" => find(name, a),
        "FINDB" | "SEARCHB" => find_byte(name, a),
        "REPLACE" => replace(a),
        "REPLACEB" => replace_bytes(a),
        "SUBSTITUTE" => substitute(a),
        "REPT" => repeat(a),
        "VALUE" => value(a, date1904),
        "NUMBERVALUE" => number_value(a),
        "CHAR" | "UNICHAR" => char::from_u32(a.num(0) as u32).filter(|c| *c != '\0').map(|c| Value::Text(c.into())),
        "CODE" | "UNICODE" => a.text(0).chars().next().map(|c| Value::Number(f64::from(c as u32))),
        "TEXTBEFORE" | "TEXTAFTER" => return Ok(before_or_after(name == "TEXTBEFORE", given.args)),
        "TEXTJOIN" => Some(Value::Text(join(given.args))),
        "LEN" => Some(Value::Number(a.text(0).chars().count() as f64)),
        "LENB" => Some(Value::Number(bytes(&a.chars(0)) as f64)),
        "EXACT" => Some(Value::Bool(a.0.first().map(|v| v.display()) == a.0.get(1).map(|v| v.display()))),
        "T" => Some(match a.0.first() {
            Some(v @ (Value::Text(_) | Value::Error(_))) => v.clone(),
            _ => Value::Text(String::new()),
        }),
        _ => match to_text(name, a, date1904) {
            Some(t) => Some(Value::Text(t)),
            None => return dates::call(name, given),
        },
    };
    Ok(answer.unwrap_or_else(wrong))
}

/// The functions that change a value into a text and have no argument that is not allowed
fn to_text(name: &str, a: Args, date1904: bool) -> Option<String> {
    Some(match name {
        // The spaces (U+0020) at both ends go, and one stays between words
        "TRIM" => a.text(0).split(' ').filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" "),
        "UPPER" => a.text(0).to_uppercase(),
        "LOWER" => a.text(0).to_lowercase(),
        "PROPER" => proper(&a.text(0)),
        "CLEAN" => a.text(0).chars().filter(|c| !c.is_control()).collect(),
        "CONCATENATE" | "CONCAT" => a.0.iter().map(|v| v.display()).collect(),
        "TEXT" => {
            let code = a.text(1);
            // An empty cell is the number 0 (`TEXT(A1,"0")` is "0")
            let v = match a.value(0) {
                v if v.is_empty() && !code.is_empty() && code != "@" => Value::Number(0.0),
                v => v,
            };
            format_value(&v, Some(&code), date1904)
        }
        "VALUETOTEXT" => match a.value(0) {
            Value::Bool(b) => if b { "TRUE" } else { "FALSE" }.into(),
            // The strict form puts a text into quotation marks
            Value::Text(t) if a.flag(1, false) => format!("\"{}\"", t.replace('"', "\"\"")),
            v => v.display(),
        },
        "FIXED" | "YEN" | "DOLLAR" => fixed(name, a, date1904),
        "ASC" => to_half_width(&a.text(0)),
        "JIS" | "DBCS" => to_full_width(&a.text(0)),
        // A date in the Japanese calendar; in the Western one before Meiji
        "DATESTRING" => wareki(a.num(0) as i64, excel_epoch(date1904)),
        _ => return None,
    })
}

fn wrong() -> Value {
    Value::Error("#VALUE!".into())
}

fn text(chars: &[char]) -> Option<Value> {
    Some(Value::Text(chars.iter().collect()))
}

/// LEFT, RIGHT, MID. One letter when LEFT and RIGHT are given no number. MID counts from 1
/// (ECMA-376 18.17.7.210)
fn part(name: &str, a: Args) -> Option<Value> {
    let ch = a.chars(0);
    let n = a.or(if name == "MID" { 2 } else { 1 }, if name == "MID" { 0.0 } else { 1.0 });
    if n < 0.0 || (name == "MID" && a.num(1) < 1.0) {
        return None;
    }
    let n = (n as usize).min(ch.len());
    text(match name {
        "LEFT" => &ch[..n],
        "RIGHT" => &ch[ch.len() - n..],
        _ => {
            let from = (a.num(1) as usize - 1).min(ch.len());
            &ch[from..(from + n).min(ch.len())]
        }
    })
}

fn bytes(ch: &[char]) -> usize {
    ch.iter().map(|c| jchar_width(*c)).sum()
}

/// How many letters from the start have room in `room` bytes
fn letters_within(ch: &[char], room: usize) -> usize {
    let mut used = 0;
    ch.iter().take_while(|c| {
        used += jchar_width(**c);
        used <= room
    })
    .count()
}

/// How many letters begin before byte `at` (from 0)
fn letters_before(ch: &[char], at: usize) -> usize {
    let mut used = 0;
    ch.iter().take_while(|c| {
        let before = used < at;
        used += jchar_width(**c);
        before
    })
    .count()
}

/// LEFTB, RIGHTB, MIDB. A letter that is cut in the middle is left out
fn part_of_bytes(name: &str, a: Args) -> Option<Value> {
    let ch = a.chars(0);
    let n = a.or(if name == "MIDB" { 2 } else { 1 }, if name == "MIDB" { 0.0 } else { 1.0 });
    if n < 0.0 || (name == "MIDB" && a.num(1) < 1.0) {
        return None;
    }
    let n = n as usize;
    text(match name {
        "LEFTB" => &ch[..letters_within(&ch, n)],
        "RIGHTB" => &ch[letters_before(&ch, bytes(&ch).saturating_sub(n))..],
        _ => {
            let rest = &ch[letters_before(&ch, a.num(1) as usize - 1)..];
            &rest[..letters_within(rest, n)]
        }
    })
}

/// One letter without regard to case
fn folded(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

/// The first place at `from` or after it where `needle` is found. SEARCH pays no regard to case
/// and knows wildcards
fn place(name: &str, needle: &[char], hay: &[char], from: usize) -> Option<usize> {
    if !name.starts_with("SEARCH") {
        return (from..=hay.len().checked_sub(needle.len())?).find(|i| hay[*i..].starts_with(needle));
    }
    let pattern: String = needle.iter().collect();
    if has_wildcard(&pattern) {
        return (from..=hay.len()).find(|i| wild_match(&pattern, &hay[*i..].iter().collect::<String>(), false));
    }
    let same = |i: usize| needle.iter().zip(&hay[i..]).all(|(n, h)| folded(*n) == folded(*h));
    (from..=hay.len().checked_sub(needle.len())?).find(|i| same(*i))
}

/// FIND and SEARCH: the number of the letter, from 1. A start outside the text is `#VALUE!`
/// (ECMA-376 18.17.7.119, 18.17.7.285)
fn find(name: &str, a: Args) -> Option<Value> {
    let (needle, hay, start) = (a.chars(0), a.chars(1), a.or(2, 1.0));
    if start < 1.0 || start as usize > hay.len() + 1 {
        return None;
    }
    place(name, &needle, &hay, start as usize - 1).map(|i| Value::Number(i as f64 + 1.0))
}

/// FINDB and SEARCHB: the number of the byte
fn find_byte(name: &str, a: Args) -> Option<Value> {
    let (needle, hay, start) = (a.chars(0), a.chars(1), a.or(2, 1.0));
    if start < 1.0 || start as usize > bytes(&hay) + 1 {
        return None;
    }
    let from = letters_before(&hay, start as usize - 1);
    place(name, &needle, &hay, from).map(|i| Value::Number(bytes(&hay[..i]) as f64 + 1.0))
}

/// REPLACE(text, start, number, new). The letters are counted, not the bytes
fn replace(a: Args) -> Option<Value> {
    let (ch, start, n) = (a.chars(0), a.or(1, 1.0), a.num(2));
    if start < 1.0 || n < 0.0 {
        return None;
    }
    let from = (start as usize - 1).min(ch.len());
    let to = from.saturating_add(n as usize).min(ch.len());
    exchanged(&ch, from, to, &a.text(3))
}

/// REPLACEB. A letter that is touched goes as a whole
fn replace_bytes(a: Args) -> Option<Value> {
    let (ch, start, n) = (a.chars(0), a.or(1, 1.0), a.num(2));
    if start < 1.0 || n < 0.0 {
        return None;
    }
    let (at, n) = (start as usize - 1, n as usize);
    let from = letters_within(&ch, at);
    let to = if n == 0 { from } else { letters_before(&ch, at.saturating_add(n)).max(from) };
    exchanged(&ch, from, to, &a.text(3))
}

fn exchanged(ch: &[char], from: usize, to: usize, new: &str) -> Option<Value> {
    Some(Value::Text(ch[..from].iter().copied().chain(new.chars()).chain(ch[to..].iter().copied()).collect()))
}

/// SUBSTITUTE(text, old, new, [occurrence]). An occurrence below 1 is `#VALUE!`
/// (ECMA-376 18.17.7.304)
fn substitute(a: Args) -> Option<Value> {
    let (mut s, old, new) = (a.text(0), a.text(1), a.text(2));
    if a.has(3) && a.num(3) < 1.0 {
        return None;
    }
    if old.is_empty() {
        return Some(Value::Text(s));
    }
    if !a.has(3) {
        return Some(Value::Text(s.replace(&old, &new)));
    }
    let nth = a.num(3) as usize;
    let at = s.match_indices(&old).nth(nth - 1).map(|(i, _)| i);
    if let Some(i) = at {
        s.replace_range(i..i + old.len(), &new);
    }
    Some(Value::Text(s))
}

/// A cell holds 32,767 letters at most
fn repeat(a: Args) -> Option<Value> {
    let (s, n) = (a.text(0), a.num(1));
    if n < 0.0 || s.chars().count() as f64 * n > 32767.0 {
        return None;
    }
    Some(Value::Text(s.repeat(n as usize)))
}

/// VALUE: a number, a date or a time as they are typed, also with a yen sign and separators
fn value(a: Args, date1904: bool) -> Option<Value> {
    if matches!(a.0.first(), Some(Value::Empty)) {
        return Some(Value::Number(0.0));
    }
    let s = a.text(0);
    if let Some(t) = super::super::typed::interpret(&s, date1904) {
        return Some(Value::Number(t.value));
    }
    let t: String = s.trim().chars().filter(|c| !matches!(c, ',' | '¥' | '\u{a0}' | ' ')).collect();
    let n = t.trim_end_matches('%').parse::<f64>().ok()?;
    Some(Value::Number(if t.ends_with('%') { n / 100.0 } else { n }))
}

/// NUMBERVALUE(text, [decimal separator], [group separator]). Nothing at all is 0, and every
/// percent sign at the end divides by 100
fn number_value(a: Args) -> Option<Value> {
    let (point, group) = (a.text_or(1, "."), a.text_or(2, ","));
    let t: String = a.text(0).chars()
        .filter(|c| !group.contains(*c) && !c.is_whitespace())
        .map(|c| if point.contains(c) { '.' } else { c })
        .collect();
    if t.is_empty() {
        return Some(Value::Number(0.0));
    }
    let bare = t.trim_end_matches('%');
    let percents = (t.len() - bare.len()) as i32;
    bare.parse::<f64>().ok().map(|n| Value::Number(n / 100f64.powi(percents)))
}

/// TEXTJOIN(separator, leave out what is empty, values…). The separators of an array or a range
/// are used in turn. An empty text counts as empty
fn join(args: &[Arg]) -> String {
    let separators: Vec<String> = args.first().map(|g| g.values().iter().map(|v| v.display()).collect()).unwrap_or_default();
    let leave_out = args.get(1).is_none_or(|g| g.first().as_number() != 0.0);
    let parts = args.iter().skip(2).flat_map(|g| g.values()).map(|v| v.display()).filter(|s| !(leave_out && s.is_empty()));
    let mut out = String::new();
    for (i, p) in parts.enumerate() {
        if i > 0 && !separators.is_empty() {
            out.push_str(&separators[(i - 1) % separators.len()]);
        }
        out.push_str(&p);
    }
    out
}

/// The delimiters of TEXTBEFORE, TEXTAFTER and TEXTSPLIT: one text, or an array of them
pub(super) struct Delimiters {
    any: Vec<Vec<char>>,
    /// Upper and lower case are the same
    fold: bool,
}

impl Delimiters {
    pub(super) fn of(arg: Option<&Arg>, fold: bool) -> Delimiters {
        let any = arg.map(|g| g.values().iter().map(|v| v.display().chars().collect()).collect());
        Delimiters { any: any.unwrap_or_default(), fold }
    }

    /// Whether there is nothing to look for
    pub(super) fn is_empty(&self) -> bool {
        self.any.iter().all(|d| d.is_empty())
    }

    /// Where they stand in the text, one after the other: start and end
    pub(super) fn places(&self, s: &[char]) -> Vec<(usize, usize)> {
        let same = |a: char, b: char| a == b || self.fold && folded(a) == folded(b);
        let here = |i: usize| {
            self.any.iter().filter(|d| !d.is_empty()).find(|d| {
                s.len() - i >= d.len() && d.iter().zip(&s[i..]).all(|(a, b)| same(*a, *b))
            })
        };
        let (mut out, mut i) = (Vec::new(), 0);
        while i < s.len() {
            match here(i) {
                Some(d) => {
                    out.push((i, i + d.len()));
                    i += d.len();
                }
                None => i += 1,
            }
        }
        out
    }
}

/// TEXTBEFORE and TEXTAFTER (text, delimiter, [instance], [match mode], [match end],
/// [if not found]). A negative instance counts from the end. With "match end" the end of the text
/// counts as a delimiter too, and its start when it is counted from the end
fn before_or_after(before: bool, args: &[Arg]) -> Value {
    let num = |i: usize, left_out: f64| args.get(i).filter(|g| !g.left_out()).map_or(left_out, |g| g.first().as_number());
    let s: Vec<char> = args.first().map(|g| g.first().display().chars().collect()).unwrap_or_default();
    let nth = num(2, 1.0) as i64;
    if nth == 0 || nth.unsigned_abs() as usize > s.len().max(1) {
        return wrong();
    }
    let part = |ch: &[char]| Value::Text(ch.iter().collect());
    if s.is_empty() {
        return part(&s);
    }
    let delimiters = Delimiters::of(args.get(1), num(3, 0.0) != 0.0);
    if delimiters.is_empty() {
        // Nothing is found at once: at the start, or at the end when it is counted from there
        return part(if before == (nth > 0) { &[] } else { &s });
    }
    let mut places = delimiters.places(&s);
    if num(4, 0.0) != 0.0 {
        if nth > 0 { places.push((s.len(), s.len())) } else { places.insert(0, (0, 0)) }
    }
    let at = if nth > 0 { Some(nth as usize - 1) } else { places.len().checked_sub(nth.unsigned_abs() as usize) };
    match at.and_then(|i| places.get(i)) {
        Some((start, end)) => part(if before { &s[..*start] } else { &s[*end..] }),
        None => args.get(5).filter(|g| !g.left_out()).map_or_else(|| Value::Error("#N/A".into()), |g| g.first()),
    }
}

/// The first letter of every word in upper case, the others in lower case
fn proper(s: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for c in s.chars() {
        match (c.is_alphabetic(), inside) {
            (true, false) => out.extend(c.to_uppercase()),
            (true, true) => out.extend(c.to_lowercase()),
            _ => out.push(c),
        }
        inside = c.is_alphabetic();
    }
    out
}

/// FIXED(number, [decimals], [no commas]), YEN and DOLLAR. Decimals below 0 round to the left of
/// the point. DOLLAR puts a negative number into parentheses (ECMA-376 18.17.7.94)
fn fixed(name: &str, a: Args, date1904: bool) -> String {
    let (x, decimals) = (a.num(0), a.or(1, 2.0) as i32);
    let point = if decimals > 0 { format!(".{}", "0".repeat(decimals as usize)) } else { String::new() };
    let code = match name {
        "YEN" => format!("¥#,##0{point}"),
        "DOLLAR" => format!("$#,##0{point};($#,##0{point})"),
        _ if a.flag(2, false) => format!("0{point}"),
        _ => format!("#,##0{point}"),
    };
    let x = if decimals < 0 { crate::round15::round_at(x, decimals) } else { x };
    format_value(&Value::Number(x), Some(&code), date1904)
}

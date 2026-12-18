//! Date and time formats: ODF's `number:date-style` and `number:time-style`
//! on one side, the picture of a `DATE` or `TIME` field (ECMA-376 17.16.4.1,
//! the form [`typeset::date_picture`] works out) on the other.
//!
//! A format that has no picture here (a quarter, an era, a format that
//! depends on the language) gives `None`; the field is then not kept as a
//! field, only its shown text.

use crate::xml::Node;

/// The picture of a `number:date-style` or `number:time-style`
pub fn picture_of(style: &Node) -> Option<String> {
    let am_pm = style.nodes().any(|n| n.name == "number:am-pm");
    let mut out = String::new();
    for n in style.nodes() {
        let long = n.attr("number:style") == Some("long");
        match n.name.as_str() {
            "number:day" => out.push_str(if long { "dd" } else { "d" }),
            "number:month" => {
                if n.attr("number:textual") == Some("true") {
                    out.push_str(if long { "MMMM" } else { "MMM" });
                } else {
                    out.push_str(if long { "MM" } else { "M" });
                }
            }
            "number:year" => out.push_str(if long { "yyyy" } else { "yy" }),
            "number:day-of-week" => out.push_str(if long { "dddd" } else { "ddd" }),
            "number:hours" => out.push_str(match (am_pm, long) {
                (true, true) => "hh",
                (true, false) => "h",
                (false, true) => "HH",
                (false, false) => "H",
            }),
            "number:minutes" => out.push_str(if long { "mm" } else { "m" }),
            "number:seconds" => out.push_str(if long { "ss" } else { "s" }),
            "number:am-pm" => out.push_str("am/pm"),
            "number:text" => {
                let t: String = n.kids.iter().filter_map(|k| if let crate::xml::Kid::Text(t) = k { Some(t.as_str()) } else { None }).collect();
                // Letters would be read as items of the picture
                if t.chars().any(|c| c.is_alphabetic() || c == '\'') {
                    out.push('\'');
                    out.push_str(&t.replace('\'', ""));
                    out.push('\'');
                } else {
                    out.push_str(&t);
                }
            }
            // The quarter, the week, the era and the like have no picture
            _ => return None,
        }
    }
    (!out.is_empty()).then_some(out)
}

/// The `number:date-style` (or `number:time-style` when `time`) that writes a
/// picture; `None` when the picture has an item ODF's styles do not have
pub fn style_of(name: &str, picture: &str, time: bool) -> Option<String> {
    let cs: Vec<char> = picture.chars().collect();
    let mut body = String::new();
    let mut i = 0;
    let mut am_pm = false;
    let mut text = String::new();
    let flush = |body: &mut String, text: &mut String| {
        if !text.is_empty() {
            body.push_str(&format!("<number:text>{}</number:text>", crate::write::esc(text)));
            text.clear();
        }
    };
    while i < cs.len() {
        let c = cs[i];
        let run = cs[i..].iter().take_while(|x| **x == c).count();
        let long = run >= 2;
        let st = if long { r#" number:style="long""# } else { "" };
        let item = match c {
            'd' | 'D' if run >= 3 => Some(format!(r#"<number:day-of-week{}/>"#, if run >= 4 { r#" number:style="long""# } else { "" })),
            'd' | 'D' => Some(format!("<number:day{st}/>")),
            'M' if run >= 3 => Some(format!(r#"<number:month{} number:textual="true"/>"#, if run >= 4 { r#" number:style="long""# } else { "" })),
            'M' => Some(format!("<number:month{st}/>")),
            'y' | 'Y' => Some(format!(r#"<number:year{}/>"#, if run >= 3 { r#" number:style="long""# } else { "" })),
            'H' | 'h' => Some(format!("<number:hours{st}/>")),
            'm' => Some(format!("<number:minutes{st}/>")),
            's' => Some(format!("<number:seconds{st}/>")),
            _ => None,
        };
        if let Some(x) = item {
            flush(&mut body, &mut text);
            body.push_str(&x);
            i += run;
            continue;
        }
        if c == 'a' && cs[i..].starts_with(&['a', 'm', '/', 'p', 'm']) || cs[i..].starts_with(&['A', 'M', '/', 'P', 'M']) {
            flush(&mut body, &mut text);
            body.push_str("<number:am-pm/>");
            am_pm = true;
            i += 5;
            continue;
        }
        if c == '\'' {
            let end = cs[i + 1..].iter().position(|x| *x == '\'').map(|p| i + 1 + p).unwrap_or(cs.len());
            text.extend(&cs[i + 1..end]);
            i = (end + 1).min(cs.len());
            continue;
        }
        if c.is_alphabetic() {
            // An item ODF has no counterpart of (`aaa`, `ggg`, `e`)
            return None;
        }
        text.push(c);
        i += 1;
    }
    flush(&mut body, &mut text);
    let _ = am_pm;
    let tag = if time { "time" } else { "date" };
    Some(format!(r#"<number:{tag}-style style:name="{name}" number:automatic-order="true">{body}</number:{tag}-style>"#))
}

/// The date `yyyy-mm-dd` that `text` shows when it was made by `picture`.
/// Only a picture with a numeric year, a month (a number or an English name)
/// and a day can be taken back
pub fn iso_of(picture: &str, text: &str) -> Option<String> {
    let pc: Vec<char> = picture.chars().collect();
    let tc: Vec<char> = text.chars().collect();
    let (mut y, mut m, mut d) = (None::<i32>, None::<u32>, None::<u32>);
    let (mut i, mut j) = (0, 0);
    let num = |j: &mut usize, max: usize| -> Option<u32> {
        let s = *j;
        while *j < tc.len() && *j - s < max && tc[*j].is_ascii_digit() {
            *j += 1;
        }
        (*j > s).then(|| tc[s..*j].iter().collect::<String>().parse().ok()).flatten()
    };
    while i < pc.len() {
        let c = pc[i];
        let run = pc[i..].iter().take_while(|x| **x == c).count();
        match c {
            'y' | 'Y' => {
                let v = num(&mut j, if run >= 3 { 4 } else { 2 })? as i32;
                y = Some(if run >= 3 { v } else if v < 70 { 2000 + v } else { 1900 + v });
            }
            'M' if run <= 2 => m = Some(num(&mut j, 2)?),
            'M' => {
                let rest: String = tc[j..].iter().collect();
                let names = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
                let (k, len) = names.iter().enumerate().find_map(|(k, n)| {
                    let n = if run == 3 { &n[..3] } else { n };
                    rest.starts_with(n).then_some((k, n.chars().count()))
                })?;
                m = Some(k as u32 + 1);
                j += len;
            }
            'd' | 'D' if run <= 2 => d = Some(num(&mut j, 2)?),
            _ => return None,
        }
        i += run;
        // The literal characters up to the next item
        while i < pc.len() && !matches!(pc[i], 'y' | 'Y' | 'M' | 'd' | 'D') {
            if pc[i] == '\'' {
                return None;
            }
            if tc.get(j) != Some(&pc[i]) {
                return None;
            }
            i += 1;
            j += 1;
        }
    }
    Some(format!("{:04}-{:02}-{:02}", y?, m?, d?))
}

/// The time `hh:mm:ss` that `text` shows when it was made by `picture`
pub fn time_of(picture: &str, text: &str) -> Option<String> {
    let pc: Vec<char> = picture.chars().collect();
    let tc: Vec<char> = text.chars().collect();
    let (mut h, mut m, mut s) = (None::<u32>, 0u32, 0u32);
    let mut pm = None::<bool>;
    let (mut i, mut j) = (0, 0);
    let num = |j: &mut usize| -> Option<u32> {
        let st = *j;
        while *j < tc.len() && *j - st < 2 && tc[*j].is_ascii_digit() {
            *j += 1;
        }
        (*j > st).then(|| tc[st..*j].iter().collect::<String>().parse().ok()).flatten()
    };
    while i < pc.len() {
        let c = pc[i];
        let run = pc[i..].iter().take_while(|x| **x == c).count();
        match c {
            'H' | 'h' => h = Some(num(&mut j)?),
            'm' => m = num(&mut j)?,
            's' => s = num(&mut j)?,
            'a' | 'A' if pc[i..].len() >= 5 => {
                let t: String = tc.get(j..j + 2)?.iter().collect();
                pm = Some(t.eq_ignore_ascii_case("pm"));
                i += 5;
                j += 2;
                continue;
            }
            '\'' => return None,
            _ => {
                if tc.get(j) != Some(&c) {
                    return None;
                }
                i += 1;
                j += 1;
                continue;
            }
        }
        i += run;
    }
    let mut h = h?;
    if let Some(pm) = pm {
        h = h % 12 + if pm { 12 } else { 0 };
    }
    (h < 24 && m < 60 && s < 60).then(|| format!("{h:02}:{m:02}:{s:02}"))
}

/// A date or time value of a file (`2016-10-05T00:00:00.0Z`, `2016-10-05`, `PT13H05M`) as a moment.
/// A time takes today's date, as it does where it is shown
pub fn time_of_iso(v: &str) -> Option<typeset::FieldTime> {
    let v = v.trim();
    if let Some(rest) = v.strip_prefix("PT") {
        let (mut h, mut m, mut s, mut num) = (0u32, 0u32, 0u32, String::new());
        for c in rest.chars() {
            match c {
                '0'..='9' | '.' => num.push(c),
                'H' => h = num.split('.').next()?.parse().ok()?,
                'M' => m = num.split('.').next()?.parse().ok()?,
                'S' => s = num.split('.').next()?.parse().ok()?,
                _ => return None,
            }
            if c.is_alphabetic() {
                num.clear();
            }
        }
        let mut t = typeset::FieldTime::now();
        (t.hour, t.minute, t.second) = (h, m, s);
        return Some(t);
    }
    let (date, time) = v.split_once('T').unwrap_or((v, ""));
    let mut d = date.split('-');
    let (y, mo, da): (i64, i64, i64) = (d.next()?.parse().ok()?, d.next()?.parse().ok()?, d.next()?.parse().ok()?);
    let mut tm = time.trim_end_matches('Z').split(':');
    let hh: i64 = tm.next().and_then(|x| x.parse().ok()).unwrap_or(0);
    let mi: i64 = tm.next().and_then(|x| x.parse().ok()).unwrap_or(0);
    let ss: i64 = tm.next().and_then(|x| x.split('.').next()?.parse().ok()).unwrap_or(0);
    // Days from the civil date (Howard Hinnant's algorithm)
    let y2 = if mo <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * (if mo > 2 { mo - 3 } else { mo + 9 }) + 2) / 5 + da - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    Some(typeset::FieldTime::from_local_secs(days * 86400 + hh * 3600 + mi * 60 + ss))
}

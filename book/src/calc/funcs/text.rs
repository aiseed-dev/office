//! Functions of text: parts of a text, search, conversion, full and half width

use super::*;

/// A name that is not of this family goes on to the next one
pub(super) fn call(name: &str, given: &Given) -> Result<Value, String> {
    let Given { args, a, date1904, .. } = *given;
    let ep = excel_epoch(date1904);
    Ok(match name {
        "LEFT" | "RIGHT" | "MID" => {
            let s = a.first().map(|v| v.display()).unwrap_or_default();
            let ch: Vec<char> = s.chars().collect();
            // 負の文字数は #VALUE!(Excel と同じ)
            if a.iter().skip(1).any(|v| v.as_number() < 0.0) {
                return Ok(Value::Error("#VALUE!".into()));
            }
            // 文字数を省いたら 1 文字(Excel と同じ)。MID の開始と文字数は省けない
            let n = |i: usize, d: usize| a.get(i).map(|v| v.as_number() as usize).unwrap_or(d);
            Value::Text(match name {
                "LEFT" => ch.iter().take(n(1, 1).min(ch.len())).collect(),
                "RIGHT" => ch.iter().skip(ch.len().saturating_sub(n(1, 1))).collect(),
                // MID は1始まり(表計算の約束)
                _ => ch.iter().skip(n(1, 0).saturating_sub(1)).take(n(2, 0)).collect(),
            })
        }
        // TRIM takes the spaces (U+0020) off both ends and leaves one between words
        "TRIM" => Value::Text(
            a.first().map(|v| v.display()).unwrap_or_default().split(' ').filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" "),
        ),
        "UPPER" => Value::Text(a.first().map(|v| v.display()).unwrap_or_default().to_uppercase()),
        "LOWER" => Value::Text(a.first().map(|v| v.display()).unwrap_or_default().to_lowercase()),
        "CONCATENATE" | "CONCAT" => Value::Text(a.iter().map(|v| v.display()).collect()),
        "LEN" => Value::Number(a.first().map(|v| v.display().chars().count())
            .unwrap_or(0) as f64),
        // ---- 文字列 ----
        "TEXT" => {
            // TEXT(値, 表示形式) — セルの表示と同じ描き方で文字列にする
            let v = a.first().cloned().unwrap_or(Value::Empty);
            let code = a.get(1).map(|v| v.display()).unwrap_or_default();
            // An empty cell is the number 0 (`TEXT(A1,"0")` is "0")
            let v = if v.is_empty() && !code.is_empty() && code != "@" { Value::Number(0.0) } else { v };
            Value::Text(format_value(&v, Some(&code), date1904))
        }
        "REPLACE" => {
            // REPLACE(文字列, 開始位置, 文字数, 置く文字)。**位置は1から**、
            // 数え方は文字(バイトではない) — 日本語で崩れないように
            let src: Vec<char> = a.first().map(|v| v.display()).unwrap_or_default().chars().collect();
            let start = a.get(1).map(|v| v.as_number()).unwrap_or(1.0);
            let n = a.get(2).map(|v| v.as_number()).unwrap_or(0.0);
            let new = a.get(3).map(|v| v.display()).unwrap_or_default();
            if start < 1.0 || n < 0.0 {
                return Ok(Value::Error("#VALUE!".into()));
            }
            let i = ((start as usize) - 1).min(src.len());
            let j = (i + n as usize).min(src.len());
            let mut out: String = src[..i].iter().collect();
            out.push_str(&new);
            out.extend(&src[j..]);
            Value::Text(out)
        }
        "SUBSTITUTE" => {
            // SUBSTITUTE(文字列, 探す, 置く, [何個目だけ])
            let s = a.first().map(|v| v.display()).unwrap_or_default();
            let old = a.get(1).map(|v| v.display()).unwrap_or_default();
            let new = a.get(2).map(|v| v.display()).unwrap_or_default();
            if old.is_empty() {
                return Ok(Value::Text(s));
            }
            match a.get(3) {
                None => Value::Text(s.replace(&old, &new)),
                Some(nth) => {
                    let n = nth.as_number() as usize;
                    match s.match_indices(&old).nth(n.saturating_sub(1)) {
                        Some((i, _)) if n >= 1 => {
                            let mut t = s.clone();
                            t.replace_range(i..i + old.len(), &new);
                            Value::Text(t)
                        }
                        _ => Value::Text(s),
                    }
                }
            }
        }
        "FIND" | "SEARCH" => {
            // FIND(探す, 文字列, [開始]) — 1起点の文字番号。SEARCH は大文字小文字を見ない
            let (mut needle, mut hay) = (
                a.first().map(|v| v.display()).unwrap_or_default(),
                a.get(1).map(|v| v.display()).unwrap_or_default(),
            );
            if name == "SEARCH" {
                needle = needle.to_lowercase();
                hay = hay.to_lowercase();
            }
            let start = (a.get(2).map(|v| v.as_number()).unwrap_or(1.0) as usize).max(1);
            let ch: Vec<char> = hay.chars().collect();
            // SEARCH はワイルドカード(* ? と ~ の逃がし)を受ける。FIND は受けない
            if name == "SEARCH" && has_wildcard(&needle) {
                let rest: Vec<char> = ch.iter().skip(start - 1).cloned().collect();
                let hit = (0..=rest.len()).find(|i| {
                    let tail: String = rest[*i..].iter().collect();
                    wild_match(&needle, &tail, false)
                });
                return Ok(match hit {
                    Some(i) if start <= ch.len() => Value::Number((start + i) as f64),
                    _ => Value::Error("#VALUE!".into()),
                });
            }
            let from: String = ch.iter().skip(start - 1).collect();
            match from.find(&needle) {
                Some(b) => {
                    // バイト位置 → 文字番号(1起点、開始位置ぶんを足し戻す)
                    let chars_before = from[..b].chars().count();
                    Value::Number((start + chars_before) as f64)
                }
                None => Value::Error("#VALUE!".into()),
            }
        }
        "VALUE" => {
            // 「¥1,234」のような表示も数に戻す(記号と桁区切りを外して読む)
            if matches!(a.first(), Some(Value::Empty)) {
                return Ok(Value::Number(0.0));
            }
            let s = a.first().map(|v| v.display()).unwrap_or_default();
            if let Some(t) = super::super::typed::interpret(&s, date1904) {
                return Ok(Value::Number(t.value));
            }
            let t: String =
                s.trim().chars().filter(|c| !matches!(c, ',' | '¥' | '\u{a0}' | ' ')).collect();
            match t.trim_end_matches('%').parse::<f64>() {
                Ok(n) if t.ends_with('%') => Value::Number(n / 100.0),
                Ok(n) => Value::Number(n),
                Err(_) => Value::Error("#VALUE!".into()),
            }
        }
        "TEXTJOIN" => {
            // TEXTJOIN(区切り, 空を飛ばすか, 値…)
            // The separators of an array or a range are used in turn
            let delims: Vec<String> = args.first().map(|g| g.values().iter().map(|v| v.display()).collect()).unwrap_or_default();
            let skip_empty = args.get(1).map(|g| g.first().as_number() != 0.0).unwrap_or(true);
            let parts: Vec<String> = args
                .get(2..)
                .unwrap_or(&[])
                .iter()
                .flat_map(|g| g.values())
                .map(|v| v.display())
                .filter(|s| !(skip_empty && s.is_empty())) // 空文字も「空」と見る
                .collect();
            let mut out = String::new();
            for (i, p) in parts.iter().enumerate() {
                if i > 0 && !delims.is_empty() {
                    out.push_str(&delims[(i - 1) % delims.len()]);
                }
                out.push_str(p);
            }
            Value::Text(out)
        }
        "TEXTBEFORE" | "TEXTAFTER" => {
            // TEXTBEFORE(文字, 区切り, [何番目], [見つからない時の値])
            // 何番目が負なら**後ろから**数える(Excel と同じ)。
            // 見つからなければ #N/A(4つ目を渡していればその値)
            let s = a.first().map(|v| v.display()).unwrap_or_default();
            let d = a.get(1).map(|v| v.display()).unwrap_or_default();
            let nth = a.get(2).map(|v| v.as_number() as i64).unwrap_or(1);
            let not_found = a.get(3).cloned();
            if d.is_empty() || nth == 0 {
                return Ok(Value::Error("#VALUE!".into()));
            }
            let hits: Vec<usize> = s.match_indices(d.as_str()).map(|(i, _)| i).collect();
            let idx = if nth > 0 {
                hits.get(nth as usize - 1).copied()
            } else {
                hits.iter().rev().nth((-nth) as usize - 1).copied()
            };
            match idx {
                Some(i) => Value::Text(if name == "TEXTBEFORE" {
                    s[..i].to_string()
                } else {
                    s[i + d.len()..].to_string()
                }),
                None => not_found.unwrap_or(Value::Error("#N/A".into())),
            }
        }
        "REPT" => {
            let s = a.first().map(|v| v.display()).unwrap_or_default();
            let n = a.get(1).map(|v| v.as_number()).unwrap_or(0.0);
            if n < 0.0 || s.chars().count() as f64 * n > 32767.0 {
                Value::Error("#VALUE!".into())
            } else {
                Value::Text(s.repeat(n as usize))
            }
        }
        "CHAR" | "UNICHAR" => {
            let n = a.first().map(|v| v.as_number()).unwrap_or(0.0) as u32;
            match char::from_u32(n) {
                Some(c) if n > 0 => Value::Text(c.to_string()),
                _ => Value::Error("#VALUE!".into()),
            }
        }
        "CODE" | "UNICODE" => {
            match a.first().map(|v| v.display()).unwrap_or_default().chars().next() {
                Some(c) => Value::Number(c as u32 as f64),
                None => Value::Error("#VALUE!".into()),
            }
        }
        "VALUETOTEXT" => {
            // VALUETOTEXT(値, [形式]) — 0=簡潔・1=厳密(文字を引用符で囲む)
            let v = a.first().cloned().unwrap_or(Value::Empty);
            let strict = a.get(1).map(|v| v.as_number() != 0.0).unwrap_or(false);
            Value::Text(match &v {
                Value::Bool(b) => if *b { "TRUE" } else { "FALSE" }.into(),
                Value::Text(t) if strict => format!("\"{}\"", t.replace('"', "\"\"")),
                other => other.display(),
            })
        }
        "T" => match a.first() {
            Some(Value::Text(s)) => Value::Text(s.clone()),
            Some(e @ Value::Error(_)) => e.clone(),
            _ => Value::Text(String::new()),
        },
        "PROPER" => {
            let s = a.first().map(|v| v.display()).unwrap_or_default();
            let mut out = String::new();
            let mut head = true;
            for c in s.chars() {
                if c.is_alphabetic() {
                    out.extend(if head { c.to_uppercase().collect::<Vec<_>>() }
                               else { c.to_lowercase().collect() });
                    head = false;
                } else {
                    out.push(c);
                    head = true;
                }
            }
            Value::Text(out)
        }
        "EXACT" => Value::Bool(
            a.first().map(|v| v.display()) == a.get(1).map(|v| v.display())),
        "CLEAN" => Value::Text(
            a.first().map(|v| v.display()).unwrap_or_default()
                .chars().filter(|c| !c.is_control()).collect()),
        "FIXED" | "YEN" | "DOLLAR" => {
            // 数を文字にする(桁区切りつき)。YEN は ¥、DOLLAR は $ を頭に
            let x = a.first().map(|v| v.as_number()).unwrap_or(0.0);
            let dec = a.get(1).map(|v| v.as_number()).unwrap_or(2.0) as i32;
            let no_comma = name == "FIXED"
                && a.get(2).map(|v| v.as_number() != 0.0).unwrap_or(false);
            let code = match (name, no_comma) {
                (_, true) => format!("0.{}", "0".repeat(dec.max(0) as usize)),
                ("YEN", _) => format!("¥#,##0{}", if dec > 0 {
                    format!(".{}", "0".repeat(dec as usize)) } else { String::new() }),
                ("DOLLAR", _) => format!("$#,##0.{}", "0".repeat(dec.max(0) as usize)),
                _ => format!("#,##0{}", if dec > 0 {
                    format!(".{}", "0".repeat(dec as usize)) } else { String::new() }),
            };
            // 桁数が負なら、その桁で丸める(FIXED(-2) は百の位)
            let x = if dec < 0 {
                crate::round15::round_at(x, dec)
            } else {
                x
            };
            Value::Text(format_value(&Value::Number(x), Some(&code), date1904))
        }
        "NUMBERVALUE" => {
            // NUMBERVALUE(文字列, [小数点], [桁区切り])
            let s = a.first().map(|v| v.display()).unwrap_or_default();
            let dec = a.get(1).map(|v| v.display()).unwrap_or_else(|| ".".into());
            let grp = a.get(2).map(|v| v.display()).unwrap_or_else(|| ",".into());
            let t: String = s
                .trim()
                .chars()
                .filter(|c| !grp.contains(*c) && !c.is_whitespace())
                .map(|c| if dec.contains(c) { '.' } else { c })
                .collect();
            // Nothing at all is 0, and every percent sign at the end divides by 100 (18.17.7.224)
            let bare = t.trim_end_matches('%');
            match bare.parse::<f64>() {
                _ if t.is_empty() => Value::Number(0.0),
                Ok(n) => Value::Number(n / 100f64.powi((t.len() - bare.len()) as i32)),
                Err(_) => Value::Error("#VALUE!".into()),
            }
        }
        // バイト数の一族。**日本の古い帳票の定番** — 全角は2、半角(ASCII と
        // 半角カナ)は1と数える(Excel の日本語ロケールと同じ数え方)
        "LENB" => Value::Number(
            a.first().map(|v| v.display()).unwrap_or_default()
                .chars().map(jchar_width).sum::<usize>() as f64),
        "LEFTB" | "RIGHTB" | "MIDB" => {
            let s = a.first().map(|v| v.display()).unwrap_or_default();
            let ch: Vec<char> = s.chars().collect();
            // LEFTB and RIGHTB take one byte when no number is given
            let n = |i: usize| a.get(i).map(|v| v.as_number() as usize).unwrap_or(usize::from(name != "MIDB"));
            let take_bytes = |it: &mut dyn Iterator<Item = &char>, budget: usize| -> String {
                let mut used = 0;
                let mut out = String::new();
                for c in it {
                    let w = jchar_width(*c);
                    if used + w > budget {
                        break;
                    }
                    used += w;
                    out.push(*c);
                }
                out
            };
            Value::Text(match name {
                "LEFTB" => take_bytes(&mut ch.iter(), n(1)),
                "RIGHTB" => {
                    // 後ろから測って、前から出す
                    let total: usize = ch.iter().map(|c| jchar_width(*c)).sum();
                    let skip = total.saturating_sub(n(1));
                    let mut used = 0;
                    ch.iter()
                        .skip_while(|c| {
                            used += jchar_width(**c);
                            used <= skip
                        })
                        .collect()
                }
                _ => {
                    // MIDB(文字列, 始まり, 数)。始まりは1起点のバイト位置
                    let start = n(1).saturating_sub(1);
                    let mut used = 0;
                    let rest: Vec<&char> = ch
                        .iter()
                        .skip_while(|c| {
                            if used < start {
                                used += jchar_width(**c);
                                true
                            } else {
                                false
                            }
                        })
                        .collect();
                    take_bytes(&mut rest.into_iter(), n(2))
                }
            })
        }
        "FINDB" | "SEARCHB" => {
            // FIND/SEARCH のバイト版 — 答えは1起点のバイト位置。
            // SEARCHB は大文字小文字を見ない(SEARCH と同じ)
            let (mut needle, mut hay) = (
                a.first().map(|v| v.display()).unwrap_or_default(),
                a.get(1).map(|v| v.display()).unwrap_or_default(),
            );
            if name == "SEARCHB" {
                needle = needle.to_lowercase();
                hay = hay.to_lowercase();
            }
            let start = (a.get(2).map(|v| v.as_number()).unwrap_or(1.0) as usize).max(1);
            let ch: Vec<char> = hay.chars().collect();
            let nch: Vec<char> = needle.chars().collect();
            if nch.is_empty() {
                return Ok(Value::Number(start as f64));
            }
            // 開始位置(バイト)まで進めてから、1文字ずつ照らす
            let mut byte_pos = 1usize;
            let mut i = 0usize;
            while i < ch.len() && byte_pos < start {
                byte_pos += jchar_width(ch[i]);
                i += 1;
            }
            let mut ans = None;
            while i + nch.len() <= ch.len() {
                if ch[i..i + nch.len()] == nch[..] {
                    ans = Some(byte_pos);
                    break;
                }
                byte_pos += jchar_width(ch[i]);
                i += 1;
            }
            match ans {
                Some(b) => Value::Number(b as f64),
                None => Value::Error("#VALUE!".into()),
            }
        }
        "REPLACEB" => {
            // REPLACE のバイト版 — 開始位置と数え方がバイト。
            // 文字の途中に掛かる指定は、その文字ごと置き換える
            let src: Vec<char> = a.first().map(|v| v.display()).unwrap_or_default().chars().collect();
            let start = a.get(1).map(|v| v.as_number()).unwrap_or(1.0);
            let n = a.get(2).map(|v| v.as_number()).unwrap_or(0.0);
            let new = a.get(3).map(|v| v.display()).unwrap_or_default();
            if start < 1.0 || n < 0.0 {
                return Ok(Value::Error("#VALUE!".into()));
            }
            let (start, n) = (start as usize, n as usize);
            let mut out = String::new();
            let mut used = 0usize;
            let mut i = 0usize;
            // 開始バイトより前に収まる文字は残す
            while i < src.len() && used + jchar_width(src[i]) < start {
                out.push(src[i]);
                used += jchar_width(src[i]);
                i += 1;
            }
            out.push_str(&new);
            // 置き換えるバイト数ぶんの文字を飛ばす
            let end = start - 1 + n;
            while i < src.len() && used < end {
                used += jchar_width(src[i]);
                i += 1;
            }
            out.extend(&src[i..]);
            Value::Text(out)
        }
        // 全角と半角(日本語一級の道具)
        "ASC" => Value::Text(asc_hankaku(&a.first().map(|v| v.display()).unwrap_or_default())),
        "JIS" | "DBCS" => {
            Value::Text(jis_zenkaku(&a.first().map(|v| v.display()).unwrap_or_default()))
        }
        "DATESTRING" => {
            // 通し番号 → 和暦の文字(令和08年08月05日)。明治より前は西暦で
            let serial = a.first().map(|v| v.as_number()).unwrap_or(0.0) as i64;
            Value::Text(wareki(serial, ep))
        }
        _ => return dates::call(name, given),
    })
}

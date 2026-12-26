//! The functions used most: sums and counts, rounding, conditions, and what a value is

use super::*;

/// A name that is not of this family goes on to the next one
pub(super) fn call(name: &str, given: &Given) -> Result<Value, String> {
    let Given { args, a, date1904, .. } = *given;
    let nums = |a: &[Value]| given.nums(a);
    Ok(match name {
        "SUM" => Value::Number(nums(a).iter().sum()),
        "AVERAGE" => {
            let n = nums(a);
            if n.is_empty() {
                Value::Error("#DIV/0!".into())
            } else {
                Value::Number(n.iter().sum::<f64>() / n.len() as f64)
            }
        }
        // In a reference only numbers count; a logical value or text that reads as a number counts
        // when it is written in the formula (18.17.7.50)
        "COUNT" => Value::Number(
            args.iter()
                .flat_map(|g| {
                    let written = matches!(g, Arg::One(_));
                    g.values().iter().filter(move |v| match v {
                        Value::Number(_) | Value::Zoned { .. } => true,
                        // `COUNT(1,,2)`: an argument left empty is 0
                        Value::Bool(_) | Value::Empty => written,
                        Value::Text(t) => written && super::super::parse::typed_number(t, date1904).is_some(),
                        _ => false,
                    })
                })
                .count() as f64),
        "COUNTA" => Value::Number(
            args.iter()
                .map(|g| match g {
                    Arg::One(_) => 1,
                    g => g.values().iter().filter(|v| !v.is_empty()).count(),
                })
                .sum::<usize>() as f64),
        "MIN" => nums(a).into_iter().reduce(f64::min).map(Value::Number)
            .unwrap_or(Value::Number(0.0)),
        "MAX" => nums(a).into_iter().reduce(f64::max).map(Value::Number)
            .unwrap_or(Value::Number(0.0)),
        // 事務でよく使うもの。無いと「関数が違う」で止まる
        "ROUNDDOWN" | "TRUNC" => {
            let n = nums(a);
            let (v, d) = (n.first().copied().unwrap_or(0.0), n.get(1).copied().unwrap_or(0.0));
            Value::Number(crate::round15::down_at(v, d as i32))
        }
        "ROUNDUP" => {
            let n = nums(a);
            let (v, d) = (n.first().copied().unwrap_or(0.0), n.get(1).copied().unwrap_or(0.0));
            Value::Number(crate::round15::up_at(v, d as i32))
        }
        "COUNTIF" => {
            // The criterion is the second argument as such; flattening all
            // arguments would take the last value of a criteria range
            let cond = args.get(1).map(|g| g.first()).unwrap_or(Value::Empty);
            let rng = args.first().map(|g| g.values()).unwrap_or(&[]);
            let cond_m = Cond::new(&cond, date1904);
            let n = rng.iter().filter(|v| cond_m.matches(v)).count();
            Value::Number(n as f64)
        }
        "PRODUCT" => {
            let n = nums(a);
            Value::Number(if n.is_empty() { 0.0 } else { n.iter().product() })
        }
        "MOD" => {
            let n = nums(a);
            let (x, y) = (n.first().copied().unwrap_or(0.0), n.get(1).copied().unwrap_or(0.0));
            if y == 0.0 {
                // 0 で割った答えは無い。黙って 0 を返さない
                Value::Error("#DIV/0!".into())
            } else {
                Value::Number(x - y * (x / y).floor())
            }
        }
        "POWER" => {
            let n = nums(a);
            Value::Number(n.first().copied().unwrap_or(0.0)
                .powf(n.get(1).copied().unwrap_or(0.0)))
        }
        "SQRT" => {
            let v = nums(a).first().copied().unwrap_or(0.0);
            if v < 0.0 { Value::Error("#NUM!".into()) } else { Value::Number(v.sqrt()) }
        }
        "ISBLANK" => Value::Bool(a.first().map(|v| v.is_empty()).unwrap_or(true)),
        "ISERROR" => Value::Bool(matches!(a.first(), Some(Value::Error(_)))),
        "IFERROR" => {
            // 第1引数がエラーなら第2引数(無ければ空)に落とす
            match a.first() {
                Some(Value::Error(_)) => a.get(1).cloned().unwrap_or(Value::Empty),
                v => v.cloned().unwrap_or(Value::Empty),
            }
        }
        "ABS" => Value::Number(a.first().map(|v| v.as_number().abs()).unwrap_or(0.0)),
        "ROUND" => {
            let x = a.first().map(|v| v.as_number()).unwrap_or(0.0);
            let d = a.get(1).map(|v| v.as_number()).unwrap_or(0.0) as i32;
            Value::Number(crate::round15::round_at(x, d))
        }
        "INT" => Value::Number(a.first().map(|v| crate::round15::digits15(v.as_number()).floor()).unwrap_or(0.0)),
        "IF" => {
            // 条件のエラーは伝える。選ばなかった側のエラーは踏まない
            // (引数は先に評価済みなので、値の段階で無視するのが遅延評価の代わり)
            if let Some(e @ Value::Error(_)) = a.first() {
                return Ok(e.clone());
            }
            let c = match a.first() {
                Some(Value::Text(t)) => match logical_text(t) {
                    Some(b) => b,
                    None => return Ok(Value::Error("#VALUE!".into())),
                },
                v => v.map(|v| v.as_number() != 0.0).unwrap_or(false),
            };
            if c {
                a.get(1).cloned().unwrap_or(Value::Bool(true))
            } else {
                a.get(2).cloned().unwrap_or(Value::Bool(false))
            }
        }
        "NOT" if a.first().is_none_or(|v| v.is_empty()) => Value::Bool(true),
        "AND" | "OR" | "XOR" | "NOT" => match logicals(args) {
            Err(e) => e,
            Ok(l) => Value::Bool(match name {
                "AND" => l.iter().all(|b| *b),
                "OR" => l.iter().any(|b| *b),
                "XOR" => l.iter().filter(|b| **b).count() % 2 == 1,
                _ => !l[0],
            }),
        },
        // 引数つきの TRUE()/FALSE() も本物の Excel ファイルには出てくる
        "TRUE" => Value::Bool(true),
        "FALSE" => Value::Bool(false),
        // ---- 選ぶ関数(選ばなかった枝のエラーは踏まない — IF と同じ考え)----
        "IFS" => {
            // IFS(条件1, 値1, 条件2, 値2, …) — 最初に真になった対の値
            let mut out = Value::Error("#N/A".into());
            let mut i = 0;
            while let Some(c) = a.get(i) {
                if let Value::Error(_) = c {
                    out = c.clone();
                    break;
                }
                if c.as_number() != 0.0 {
                    out = a.get(i + 1).cloned().unwrap_or(Value::Empty);
                    break;
                }
                i += 2;
            }
            out
        }
        "SWITCH" => {
            // SWITCH(式, 候補1, 値1, …, [どれでもないとき])
            let key = a.first().cloned().unwrap_or(Value::Empty);
            if let Value::Error(_) = key {
                return Ok(key);
            }
            let rest = a.get(1..).unwrap_or(&[]);
            // Text is compared as `=` does it, without capitals
            let wanted = key.display().to_lowercase();
            let mut out = if rest.len() % 2 == 1 {
                rest.last().cloned().unwrap_or(Value::Empty)
            } else {
                Value::Error("#N/A".into())
            };
            let mut i = 0;
            while i + 1 < rest.len() {
                if !matches!(rest[i], Value::Error(_)) && rest[i].display().to_lowercase() == wanted {
                    out = rest[i + 1].clone();
                    break;
                }
                i += 2;
            }
            out
        }
        "CHOOSE" => {
            // CHOOSE(番号, 値1, 値2, …) — 番号は1起点
            let idx = a.first().cloned().unwrap_or(Value::Empty);
            if let Value::Error(_) = idx {
                return Ok(idx);
            }
            let i = idx.as_number() as usize;
            if i == 0 || i >= a.len() {
                Value::Error("#VALUE!".into())
            } else {
                a[i].clone()
            }
        }
        // ---- 情報(第2段)----
        "ISNUMBER" => Value::Bool(matches!(a.first(), Some(Value::Number(_)))),
        "ISTEXT" => Value::Bool(matches!(a.first(), Some(Value::Text(_)))),
        "ISEVEN" | "ISODD" => {
            let x = a.first().map(|v| v.as_number()).unwrap_or(0.0).abs().floor() as i64;
            Value::Bool((x % 2 == 0) == (name == "ISEVEN"))
        }
        // ---- Excel 互換の穴埋め(第4段 2026-08-05)----
        "IFNA" => match a.first() {
            Some(Value::Error(e)) if e == "#N/A" => a.get(1).cloned().unwrap_or(Value::Empty),
            v => v.cloned().unwrap_or(Value::Empty),
        },
        "NA" => Value::Error("#N/A".into()),
        "ISNA" => Value::Bool(matches!(a.first(), Some(Value::Error(e)) if e == "#N/A")),
        "ISERR" => Value::Bool(matches!(a.first(), Some(Value::Error(e)) if e != "#N/A")),
        "ISLOGICAL" => Value::Bool(matches!(a.first(), Some(Value::Bool(_)))),
        "ISNONTEXT" => Value::Bool(!matches!(a.first(), Some(Value::Text(_)))),
        "N" => match a.first() {
            Some(Value::Number(n)) => Value::Number(*n),
            Some(Value::Bool(b)) => Value::Number(*b as i32 as f64),
            Some(e @ Value::Error(_)) => e.clone(),
            _ => Value::Number(0.0),
        },
        "TYPE" => Value::Number(match a.first() {
            _ if matches!(args.first(), Some(Arg::Rect(..))) => 64.0,
            Some(Value::Text(_)) => 2.0,
            Some(Value::Bool(_)) => 4.0,
            Some(Value::Error(_)) => 16.0,
            _ => 1.0,
        }),
        // エラーの種類を数で答える。エラーでない値には #N/A(Excel と同じ)
        "ERROR.TYPE" => match a.first() {
            Some(Value::Error(e)) => match e.as_str() {
                "#NULL!" => Value::Number(1.0),
                "#DIV/0!" => Value::Number(2.0),
                "#VALUE!" => Value::Number(3.0),
                "#REF!" => Value::Number(4.0),
                "#NAME?" => Value::Number(5.0),
                "#NUM!" => Value::Number(6.0),
                "#N/A" => Value::Number(7.0),
                "#SPILL!" => Value::Number(9.0),
                _ => Value::Error("#N/A".into()),
            },
            _ => Value::Error("#N/A".into()),
        },
        "ADDRESS" => {
            // ADDRESS(行, 列, [参照の種類], [参照形式], [シート名])。
            // 参照の種類: 1 = 行も列も絶対(既定)、2 = 行だけ絶対、
            // 3 = 列だけ絶対、4 = 相対。参照形式: TRUE(既定)= A1、FALSE = R1C1
            let r = a.first().map(|v| v.as_number()).unwrap_or(0.0) as i64;
            let c = a.get(1).map(|v| v.as_number()).unwrap_or(0.0) as i64;
            let abs = match a.get(2) {
                None | Some(Value::Empty) => 1,
                Some(v) => v.as_number() as i64,
            };
            let a1 = match a.get(3) {
                None | Some(Value::Empty) => true,
                Some(v) => v.as_number() != 0.0,
            };
            if r < 1 || c < 1 || !(1..=4).contains(&abs) {
                return Ok(Value::Error("#VALUE!".into()));
            }
            let (row_abs, col_abs) = (abs == 1 || abs == 2, abs == 1 || abs == 3);
            let cell = if a1 {
                let cell = Pos::new(r as u32 - 1, c as u32 - 1).a1();
                let split = cell.find(|ch: char| ch.is_ascii_digit()).unwrap_or(0);
                format!(
                    "{}{}{}{}",
                    if col_abs { "$" } else { "" },
                    &cell[..split],
                    if row_abs { "$" } else { "" },
                    &cell[split..]
                )
            } else {
                format!(
                    "{}{}",
                    if row_abs { format!("R{r}") } else { format!("R[{r}]") },
                    if col_abs { format!("C{c}") } else { format!("C[{c}]") }
                )
            };
            Value::Text(match a.get(4).map(|v| v.display()) {
                Some(s) if !s.is_empty() => format!("{}!{cell}", quote_sheet_name(&s)),
                _ => cell,
            })
        }
        "HYPERLINK" => {
            // 表示は文字だけ(飛ぶ仕掛けはセルのリンクの仕事)
            a.get(1).or(a.first()).cloned().unwrap_or(Value::Empty)
        }
        _ => return text::call(name, given),
    })
}

//! Functions of mathematics: trigonometry, rounding to a multiple, number systems, combinations

use super::*;

/// A name that is not of this family goes on to the next one
pub(super) fn call(name: &str, given: &Given) -> Result<Value, String> {
    let Given { a, .. } = *given;
    let nums = |a: &[Value]| given.nums(a);
    Ok(match name {
        // ---- 数学(第2段)----
        "FACT" => {
            let n = a.first().map(|v| v.as_number()).unwrap_or(0.0);
            if !(0.0..=170.0).contains(&n) {
                Value::Error("#NUM!".into())
            } else {
                Value::Number((1..=n as i64).map(|i| i as f64).product())
            }
        }
        "COMBIN" | "PERMUT" => {
            let n = a.first().map(|v| v.as_number()).unwrap_or(0.0).floor();
            let k = a.get(1).map(|v| v.as_number()).unwrap_or(0.0).floor();
            if n < 0.0 || k < 0.0 || k > n || n > 1e15 {
                Value::Error("#NUM!".into())
            } else {
                let mut r = 1.0f64;
                for i in 0..k as i64 {
                    r *= n - i as f64;
                    if name == "COMBIN" {
                        r /= (i + 1) as f64;
                    }
                    if !r.is_finite() {
                        return Ok(Value::Error("#NUM!".into()));
                    }
                }
                Value::Number(r.round())
            }
        }
        "GCD" | "LCM" => {
            let ns: Vec<i64> = nums(a).iter().map(|x| x.abs().floor() as i64).collect();
            if ns.is_empty() {
                return Ok(Value::Error("#VALUE!".into()));
            }
            fn gcd(a: i64, b: i64) -> i64 {
                if b == 0 { a } else { gcd(b, a % b) }
            }
            let mut acc: i64 = if name == "GCD" { 0 } else { 1 };
            for x in ns {
                if name == "GCD" {
                    acc = gcd(acc, x);
                } else {
                    let g = gcd(acc, x);
                    if g == 0 {
                        acc = 0;
                        continue;
                    }
                    match (acc / g).checked_mul(x) {
                        Some(v) => acc = v,
                        None => return Ok(Value::Error("#NUM!".into())),
                    }
                }
            }
            Value::Number(acc as f64)
        }
        "PI" => Value::Number(std::f64::consts::PI),
        "SIN" | "COS" | "TAN" | "SINH" | "COSH" | "TANH" | "EXP" | "DEGREES" | "RADIANS" => {
            let x = a.first().map(|v| v.as_number()).unwrap_or(0.0);
            Value::Number(match name {
                "SIN" => x.sin(),
                "COS" => x.cos(),
                "TAN" => x.tan(),
                "SINH" => x.sinh(),
                "COSH" => x.cosh(),
                "TANH" => x.tanh(),
                "EXP" => x.exp(),
                "DEGREES" => x.to_degrees(),
                _ => x.to_radians(),
            })
        }
        "ASIN" | "ACOS" => {
            let x = a.first().map(|v| v.as_number()).unwrap_or(0.0);
            if !(-1.0..=1.0).contains(&x) {
                Value::Error("#NUM!".into())
            } else {
                Value::Number(if name == "ASIN" { x.asin() } else { x.acos() })
            }
        }
        "ATAN" => Value::Number(a.first().map(|v| v.as_number()).unwrap_or(0.0).atan()),
        // 逆双曲線と、正割・余割・余接の一族
        "ACOSH" | "ASINH" | "ATANH" | "ACOT" | "ACOTH" | "COT" | "COTH" | "CSC" | "CSCH"
        | "SEC" | "SECH" => {
            let x = a.first().map(|v| v.as_number()).unwrap_or(0.0);
            let div = |d: f64| {
                if d == 0.0 {
                    Value::Error("#DIV/0!".into())
                } else {
                    Value::Number(1.0 / d)
                }
            };
            match name {
                "ACOSH" if x < 1.0 => Value::Error("#NUM!".into()),
                "ACOSH" => Value::Number(x.acosh()),
                "ASINH" => Value::Number(x.asinh()),
                "ATANH" if x.abs() >= 1.0 => Value::Error("#NUM!".into()),
                "ATANH" => Value::Number(x.atanh()),
                // Excel の ACOT の答えは 0〜π(atan の逆数版とは範囲が違う)
                "ACOT" => Value::Number(std::f64::consts::FRAC_PI_2 - x.atan()),
                "ACOTH" if x.abs() <= 1.0 => Value::Error("#NUM!".into()),
                "ACOTH" => Value::Number((1.0 / x).atanh()),
                "COT" => div(x.tan()),
                "COTH" => div(x.tanh()),
                "CSC" => div(x.sin()),
                "CSCH" => div(x.sinh()),
                "SEC" => div(x.cos()),
                _ => div(x.cosh()),
            }
        }
        "BASE" => {
            // BASE(数値, 基数, [最小の桁数]) — 基数 2〜36 の文字列にする
            let n = a.first().map(|v| v.as_number()).unwrap_or(0.0);
            let r = a.get(1).map(|v| v.as_number()).unwrap_or(0.0) as i64;
            let min_len = a.get(2).map(|v| v.as_number()).unwrap_or(0.0) as usize;
            if n < 0.0 || n > 9.007_199_254_740_992e15 || !(2..=36).contains(&r) || min_len > 255
            {
                return Ok(Value::Error("#NUM!".into()));
            }
            let digits = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ";
            let (mut v, r) = (n as u64, r as u64);
            let mut s = Vec::new();
            loop {
                s.push(digits[(v % r) as usize]);
                v /= r;
                if v == 0 {
                    break;
                }
            }
            while s.len() < min_len {
                s.push(b'0');
            }
            s.reverse();
            Value::Text(String::from_utf8(s).expect("ASCII の桁だけ"))
        }
        "DECIMAL" => {
            // DECIMAL(文字列, 基数) — 基数 2〜36 の文字列を数に戻す
            let s = a.first().map(|v| v.display()).unwrap_or_default();
            let r = a.get(1).map(|v| v.as_number()).unwrap_or(0.0) as u32;
            if !(2..=36).contains(&r) {
                return Ok(Value::Error("#NUM!".into()));
            }
            let mut acc = 0.0f64;
            for c in s.trim().to_ascii_uppercase().chars() {
                match c.to_digit(36) {
                    Some(d) if d < r => acc = acc * r as f64 + d as f64,
                    _ => return Ok(Value::Error("#NUM!".into())),
                }
            }
            Value::Number(acc)
        }
        "COMBINA" => {
            // 重複を許す組み合わせ = COMBIN(n+k-1, k)
            let n = a.first().map(|v| v.as_number()).unwrap_or(0.0).floor();
            let k = a.get(1).map(|v| v.as_number()).unwrap_or(0.0).floor();
            if n < 0.0 || k < 0.0 || (n == 0.0 && k > 0.0) || n > 1e15 {
                return Ok(Value::Error("#NUM!".into()));
            }
            let m = n + k - 1.0;
            let mut r = 1.0f64;
            for i in 0..k as i64 {
                r *= (m - i as f64) / (i + 1) as f64;
                if !r.is_finite() {
                    return Ok(Value::Error("#NUM!".into()));
                }
            }
            Value::Number(r.round())
        }
        "FACTDOUBLE" => {
            // 二重階乗 n!! — 1つ飛ばしに掛ける
            let n = a.first().map(|v| v.as_number()).unwrap_or(0.0).floor();
            if !(0.0..=300.0).contains(&n) {
                return Ok(Value::Error("#NUM!".into()));
            }
            let mut r = 1.0f64;
            let mut i = n as i64;
            while i > 1 {
                r *= i as f64;
                i -= 2;
            }
            Value::Number(r)
        }
        "MULTINOMIAL" => {
            // (Σn)! / Π(n!) — 大きな階乗を経ずに、組み合わせの積で出す
            let ns = nums(a);
            if ns.iter().any(|x| *x < 0.0) {
                return Ok(Value::Error("#NUM!".into()));
            }
            let mut r = 1.0f64;
            let mut t: i64 = 0;
            for k in ns.iter().map(|x| x.floor() as i64) {
                for i in 1..=k {
                    t += 1;
                    r *= t as f64 / i as f64;
                }
            }
            if !r.is_finite() {
                return Ok(Value::Error("#NUM!".into()));
            }
            Value::Number(r.round())
        }
        "SQRTPI" => {
            let x = a.first().map(|v| v.as_number()).unwrap_or(0.0);
            if x < 0.0 {
                Value::Error("#NUM!".into())
            } else {
                Value::Number((x * std::f64::consts::PI).sqrt())
            }
        }
        "CEILING.PRECISE" | "ISO.CEILING" | "FLOOR.PRECISE" => {
            // 符号に関わらず、切り上げは大きい方へ・切り下げは小さい方へ
            // (CEILING/FLOOR と違い、負の数でも向きが変わらない)
            let x = a.first().map(|v| v.as_number()).unwrap_or(0.0);
            let s = a.get(1).map(|v| v.as_number()).unwrap_or(1.0).abs();
            if s == 0.0 {
                Value::Number(0.0)
            } else {
                let op = if name == "FLOOR.PRECISE" { f64::floor } else { f64::ceil };
                Value::Number(crate::round15::to_multiple(x, s, op))
            }
        }
        "ROMAN" => {
            // ROMAN(数値, [書式])。書式 0(既定・TRUE)は正式な形、1〜3 は
            // 段階的に短い形、4(FALSE)はいちばん短い形(Excel と同じ)。
            // 例: 499 → CDXCIX / LDVLIV / XDIX / VDIV / ID
            let n = a.first().map(|v| v.as_number()).unwrap_or(0.0);
            let mode = match a.get(1) {
                None | Some(Value::Empty) | Some(Value::Bool(true)) => 0,
                Some(Value::Bool(false)) => 4,
                Some(v) => v.as_number() as i64,
            };
            if !(0.0..=3999.0).contains(&n) || !(0..=4).contains(&mode) {
                return Ok(Value::Error("#VALUE!".into()));
            }
            Value::Text(roman(n as i64, mode as usize))
        }
        "ARABIC" => {
            // ローマ数字 → 数。小さい字が大きい字の前に来たら引く
            let s = a.first().map(|v| v.display()).unwrap_or_default();
            let t = s.trim().to_ascii_uppercase();
            let (neg, t) = match t.strip_prefix('-') {
                Some(rest) => (true, rest),
                None => (false, t.as_str()),
            };
            let val = |c: char| -> Option<i64> {
                Some(match c {
                    'I' => 1, 'V' => 5, 'X' => 10, 'L' => 50,
                    'C' => 100, 'D' => 500, 'M' => 1000,
                    _ => return None,
                })
            };
            let ch: Vec<char> = t.chars().collect();
            let mut sum: i64 = 0;
            for (i, c) in ch.iter().enumerate() {
                let Some(v) = val(*c) else {
                    return Ok(Value::Error("#VALUE!".into()));
                };
                let next = ch.get(i + 1).and_then(|c| val(*c)).unwrap_or(0);
                sum += if v < next { -v } else { v };
            }
            Value::Number(if neg { -sum } else { sum } as f64)
        }
        "SERIESSUM" => {
            // SERIESSUM(x, n, m, 係数…) — Σ 係数i × x^(n + (i-1)m)
            let g = |i: usize| a.get(i).map(|v| v.as_number()).unwrap_or(0.0);
            let (x, n0, m) = (g(0), g(1), g(2));
            let mut s = 0.0;
            for (i, c) in a.get(3..).unwrap_or(&[]).iter().enumerate() {
                s += c.as_number() * x.powf(n0 + m * i as f64);
            }
            if s.is_finite() { Value::Number(s) } else { Value::Error("#NUM!".into()) }
        }
        "ATAN2" => {
            // Excel の約束: ATAN2(x, y)(数学の atan2(y, x) と引数が逆順)
            let x = a.first().map(|v| v.as_number()).unwrap_or(0.0);
            let y = a.get(1).map(|v| v.as_number()).unwrap_or(0.0);
            if x == 0.0 && y == 0.0 {
                Value::Error("#DIV/0!".into())
            } else {
                Value::Number(y.atan2(x))
            }
        }
        "LN" | "LOG10" => {
            let x = a.first().map(|v| v.as_number()).unwrap_or(0.0);
            if x <= 0.0 {
                Value::Error("#NUM!".into())
            } else {
                Value::Number(if name == "LN" { x.ln() } else { x.log10() })
            }
        }
        "LOG" => {
            // LOG(数, [底]) — 底の既定は 10
            let x = a.first().map(|v| v.as_number()).unwrap_or(0.0);
            let b = a.get(1).map(|v| v.as_number()).unwrap_or(10.0);
            if x <= 0.0 || b <= 0.0 || b == 1.0 {
                Value::Error("#NUM!".into())
            } else {
                Value::Number(x.log(b))
            }
        }
        "CEILING" | "FLOOR" => {
            // 基準値の倍数へ。符号が食い違う組は #NUM!(Excel の約束)
            let x = a.first().map(|v| v.as_number()).unwrap_or(0.0);
            let s = a.get(1).map(|v| v.as_number()).unwrap_or(1.0);
            if x > 0.0 && s < 0.0 {
                Value::Error("#NUM!".into())
            } else if s == 0.0 {
                if name == "CEILING" { Value::Number(0.0) } else { Value::Error("#DIV/0!".into()) }
            } else {
                let op = if name == "CEILING" { f64::ceil } else { f64::floor };
                Value::Number(crate::round15::to_multiple(x, s, op))
            }
        }
        "MROUND" => {
            let x = a.first().map(|v| v.as_number()).unwrap_or(0.0);
            let m = a.get(1).map(|v| v.as_number()).unwrap_or(0.0);
            if m == 0.0 {
                Value::Number(0.0)
            } else if x.signum() * m.signum() < 0.0 {
                Value::Error("#NUM!".into())
            } else {
                Value::Number(crate::round15::to_multiple(x, m, f64::round))
            }
        }
        "EVEN" | "ODD" => {
            let x = a.first().map(|v| v.as_number()).unwrap_or(0.0);
            let sign = if x < 0.0 { -1.0 } else { 1.0 };
            let m = crate::round15::digits15(x.abs()).ceil();
            let r = if name == "EVEN" {
                if m % 2.0 == 0.0 { m } else { m + 1.0 }
            } else if m % 2.0 == 1.0 {
                m
            } else {
                m + 1.0
            };
            Value::Number(sign * r)
        }
        "SIGN" => {
            let x = a.first().map(|v| v.as_number()).unwrap_or(0.0);
            Value::Number(if x == 0.0 { 0.0 } else { x.signum() })
        }
        "RAND" => Value::Number(rand01()),
        "RANDBETWEEN" => {
            let lo = a.first().map(|v| v.as_number()).unwrap_or(0.0).ceil();
            let hi = a.get(1).map(|v| v.as_number()).unwrap_or(0.0).floor();
            if hi < lo {
                Value::Error("#NUM!".into())
            } else {
                Value::Number(lo + (rand01() * (hi - lo + 1.0)).floor().min(hi - lo))
            }
        }
        "QUOTIENT" => {
            let x = a.first().map(|v| v.as_number()).unwrap_or(0.0);
            let y = a.get(1).map(|v| v.as_number()).unwrap_or(0.0);
            if y == 0.0 {
                Value::Error("#DIV/0!".into())
            } else {
                Value::Number(crate::round15::digits15(x / y).trunc())
            }
        }
        "CEILING.MATH" | "FLOOR.MATH" => {
            // 新しい既定の丸め。基準は絶対値で見る(符号の縛りが無い)。
            // 第3引数のモード: 0(既定)なら負の数は 0 に近い方へ、
            // 0 以外なら 0 から遠い方(CEILING.MATH)・0 に近い方(FLOOR.MATH)
            // へ丸める(Excel と同じ)
            let x = a.first().map(|v| v.as_number()).unwrap_or(0.0);
            // Left out, also as in `CEILING.MATH(A1,,1)`: 1
            let s = a.get(1).filter(|v| !v.is_empty()).map(|v| v.as_number().abs()).unwrap_or(1.0);
            let mode = a.get(2).map(|v| v.as_number() != 0.0).unwrap_or(false);
            if s == 0.0 {
                Value::Number(0.0)
            } else {
                let up = name == "CEILING.MATH";
                // 負の数でモードが立っていれば向きを入れ替える
                let up = if x < 0.0 && mode { !up } else { up };
                Value::Number(crate::round15::to_multiple(x, s, if up { f64::ceil } else { f64::floor }))
            }
        }
        _ => return stats::call(name, given),
    })
}

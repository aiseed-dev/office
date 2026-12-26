//! Functions of statistics of a range

use super::*;

/// A name that is not of this family goes on to the next one
pub(super) fn call(name: &str, given: &Given) -> Result<Value, String> {
    let Given { args, a, date1904, .. } = *given;
    let nums = |a: &[Value]| given.nums(a);
    Ok(match name {
        // ---- 統計(第2段 2026-08-05)----
        "MEDIAN" => {
            let mut ns = nums(a);
            if ns.is_empty() {
                Value::Error("#NUM!".into())
            } else {
                ns.sort_by(|x, y| x.partial_cmp(y).unwrap_or(std::cmp::Ordering::Equal));
                let m = ns.len() / 2;
                Value::Number(if ns.len() % 2 == 1 { ns[m] } else { (ns[m - 1] + ns[m]) / 2.0 })
            }
        }
        "MODE" | "MODE.SNGL" => {
            // 最も多く現れる数。1度ずつしか現れないなら #N/A(Excel と同じ)
            let ns = nums(a);
            let mut best: Option<(f64, usize)> = None;
            for (i, x) in ns.iter().enumerate() {
                let c = ns.iter().filter(|y| (*y - x).abs() < 1e-12).count();
                // 同数なら先に現れた方(Excel の MODE.SNGL の癖)
                let earlier = ns[..i].iter().any(|y| (y - x).abs() < 1e-12);
                if c > 1 && !earlier && best.map(|(_, bc)| c > bc).unwrap_or(true) {
                    best = Some((*x, c));
                }
            }
            best.map(|(x, _)| Value::Number(x)).unwrap_or(Value::Error("#N/A".into()))
        }
        "STDEV" | "STDEV.S" | "STDEVP" | "STDEV.P" | "VAR" | "VAR.S" | "VARP" | "VAR.P" => {
            let ns = nums(a);
            let sample = matches!(name, "STDEV" | "STDEV.S" | "VAR" | "VAR.S");
            let need = if sample { 2 } else { 1 };
            if ns.len() < need {
                Value::Error("#DIV/0!".into())
            } else {
                let n = ns.len() as f64;
                let mean = mean_of(&ns);
                let ss: f64 = ns.iter().map(|x| (x - mean) * (x - mean)).sum();
                let var = ss / if sample { n - 1.0 } else { n };
                Value::Number(if name.starts_with("STDEV") { var.sqrt() } else { var })
            }
        }
        "STDEVA" | "STDEVPA" | "VARA" | "VARPA" => {
            // A の一族 — 文字は 0、TRUE/FALSE は 1/0 として数に入れる
            let ns: Vec<f64> = a
                .iter()
                .filter(|v| !v.is_empty())
                .map(|v| match v {
                    Value::Number(n) => *n,
                    Value::Bool(b) => *b as i32 as f64,
                    _ => 0.0,
                })
                .collect();
            let sample = matches!(name, "STDEVA" | "VARA");
            if ns.len() < if sample { 2 } else { 1 } {
                Value::Error("#DIV/0!".into())
            } else {
                let n = ns.len() as f64;
                let mean = mean_of(&ns);
                let ss: f64 = ns.iter().map(|x| (x - mean) * (x - mean)).sum();
                let var = ss / if sample { n - 1.0 } else { n };
                Value::Number(if name.starts_with("STDEV") { var.sqrt() } else { var })
            }
        }
        "AVEDEV" | "DEVSQ" | "GEOMEAN" | "HARMEAN" | "KURT" | "SKEW" | "SKEW.P" => {
            let ns = nums(a);
            let n = ns.len() as f64;
            if ns.is_empty() {
                return Ok(Value::Error("#NUM!".into()));
            }
            let mean = ns.iter().sum::<f64>() / n;
            match name {
                "AVEDEV" => Value::Number(ns.iter().map(|x| (x - mean).abs()).sum::<f64>() / n),
                "DEVSQ" => {
                    Value::Number(ns.iter().map(|x| (x - mean) * (x - mean)).sum::<f64>())
                }
                "GEOMEAN" => {
                    if ns.iter().any(|x| *x <= 0.0) {
                        Value::Error("#NUM!".into())
                    } else {
                        // 対数の平均で出す(積は大きな並びであふれる)
                        Value::Number((ns.iter().map(|x| x.ln()).sum::<f64>() / n).exp())
                    }
                }
                "HARMEAN" => {
                    if ns.iter().any(|x| *x <= 0.0) {
                        Value::Error("#NUM!".into())
                    } else {
                        Value::Number(n / ns.iter().map(|x| 1.0 / x).sum::<f64>())
                    }
                }
                "SKEW.P" => {
                    let m2 = ns.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / n;
                    let m3 = ns.iter().map(|x| (x - mean).powi(3)).sum::<f64>() / n;
                    if m2 == 0.0 {
                        Value::Error("#DIV/0!".into())
                    } else {
                        Value::Number(m3 / m2.powf(1.5))
                    }
                }
                "SKEW" => {
                    let s = (ns.iter().map(|x| (x - mean).powi(2)).sum::<f64>()
                        / (n - 1.0))
                        .sqrt();
                    if ns.len() < 3 || s == 0.0 {
                        Value::Error("#DIV/0!".into())
                    } else {
                        let t = ns.iter().map(|x| ((x - mean) / s).powi(3)).sum::<f64>();
                        Value::Number(n / ((n - 1.0) * (n - 2.0)) * t)
                    }
                }
                _ => {
                    // KURT(尖度) — 標本の式(Excel と同じ)
                    let s = (ns.iter().map(|x| (x - mean).powi(2)).sum::<f64>()
                        / (n - 1.0))
                        .sqrt();
                    if ns.len() < 4 || s == 0.0 {
                        Value::Error("#DIV/0!".into())
                    } else {
                        let t = ns.iter().map(|x| ((x - mean) / s).powi(4)).sum::<f64>();
                        Value::Number(
                            n * (n + 1.0) / ((n - 1.0) * (n - 2.0) * (n - 3.0)) * t
                                - 3.0 * (n - 1.0) * (n - 1.0)
                                    / ((n - 2.0) * (n - 3.0)),
                        )
                    }
                }
            }
        }
        "FISHER" => {
            let x = a.first().map(|v| v.as_number()).unwrap_or(0.0);
            if x.abs() >= 1.0 {
                Value::Error("#NUM!".into())
            } else {
                Value::Number(0.5 * ((1.0 + x) / (1.0 - x)).ln())
            }
        }
        "FISHERINV" => {
            let y = a.first().map(|v| v.as_number()).unwrap_or(0.0);
            let e = (2.0 * y).exp();
            Value::Number((e - 1.0) / (e + 1.0))
        }
        "GAUSS" => {
            // Φ(z) - 0.5(0 から z までの確率)
            let z = a.first().map(|v| v.as_number()).unwrap_or(0.0);
            Value::Number(norm_cdf(z) - 0.5)
        }
        "PHI" => {
            // 標準正規分布の密度
            let x = a.first().map(|v| v.as_number()).unwrap_or(0.0);
            Value::Number((-x * x / 2.0).exp() / (2.0 * std::f64::consts::PI).sqrt())
        }
        "GAMMALN" | "GAMMALN.PRECISE" => {
            let x = a.first().map(|v| v.as_number()).unwrap_or(0.0);
            if x <= 0.0 {
                Value::Error("#NUM!".into())
            } else {
                Value::Number(ln_gamma(x))
            }
        }
        "PERMUTATIONA" => {
            // 重複を許す順列 = n^k
            let n = a.first().map(|v| v.as_number()).unwrap_or(0.0).floor();
            let k = a.get(1).map(|v| v.as_number()).unwrap_or(0.0).floor();
            if n < 0.0 || k < 0.0 {
                Value::Error("#NUM!".into())
            } else {
                let r = n.powf(k);
                if r.is_finite() { Value::Number(r) } else { Value::Error("#NUM!".into()) }
            }
        }
        "STANDARDIZE" => {
            let x = a.first().map(|v| v.as_number()).unwrap_or(0.0);
            let m = a.get(1).map(|v| v.as_number()).unwrap_or(0.0);
            let s = a.get(2).map(|v| v.as_number()).unwrap_or(0.0);
            if s <= 0.0 {
                Value::Error("#NUM!".into())
            } else {
                Value::Number((x - m) / s)
            }
        }
        // ---- 分布 ----
        "GAMMA" => {
            let x = a.first().map(|v| v.as_number()).unwrap_or(0.0);
            if x <= 0.0 && x.fract() == 0.0 {
                Value::Error("#NUM!".into())
            } else if x > 0.0 {
                Value::Number(ln_gamma(x).exp())
            } else {
                // 負の非整数は反射律 Γ(x) = π / (sin(πx) Γ(1−x))
                let s = (std::f64::consts::PI * x).sin();
                Value::Number(std::f64::consts::PI / (s * ln_gamma(1.0 - x).exp()))
            }
        }
        // The empty text that a formula answers counts too (18.17.7.52)
        "COUNTBLANK" => Value::Number(
            a.iter().filter(|v| v.is_empty() || matches!(v, Value::Text(t) if t.is_empty())).count() as f64),
        "SUMSQ" => Value::Number(nums(a).iter().map(|x| x * x).sum()),
        "AVERAGEA" | "MAXA" | "MINA" => {
            // A 付き: 文字は0、TRUE は1 と数える(Excel の約束)
            let ns: Vec<f64> = a
                .iter()
                .filter(|v| !v.is_empty())
                .map(|v| match v {
                    Value::Number(n) => *n,
                    Value::Bool(b) => *b as i32 as f64,
                    _ => 0.0,
                })
                .collect();
            if ns.is_empty() {
                if name == "AVERAGEA" {
                    Value::Error("#DIV/0!".into())
                } else {
                    Value::Number(0.0)
                }
            } else {
                Value::Number(match name {
                    "AVERAGEA" => ns.iter().sum::<f64>() / ns.len() as f64,
                    "MAXA" => ns.iter().cloned().reduce(f64::max).unwrap(),
                    _ => ns.iter().cloned().reduce(f64::min).unwrap(),
                })
            }
        }
        "FORECAST.ETS" | "FORECAST.ETS.CONFINT" | "FORECAST.ETS.SEASONALITY" | "FORECAST.ETS.STAT" => {
            ets::eval(name, args, date1904).unwrap_or_else(|| Value::Error("#NAME?".into()))
        }
        _ => return money::call(name, given),
    })
}

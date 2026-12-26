//! Functions of money: loans, depreciation, interest

use super::*;

/// A name that is not of this family goes on to the next one
pub(super) fn call(name: &str, given: &Given) -> Result<Value, String> {
    let Given { a, .. } = *given;
    Ok(match name {
        "IPMT" | "PPMT" => {
            // IPMT(利率, 期, 期間, 現在価値, [将来価値], [支払期日])
            let g = |i: usize| a.get(i).map(|v| v.as_number()).unwrap_or(0.0);
            let (rate, per, nper, pv) = (g(0), g(1), g(2), g(3));
            let (fv, typ) = (g(4), g(5));
            match (ipmt_of(rate, per, nper, pv, fv, typ), pmt_of(rate, nper, pv, fv, typ)) {
                (Some(ip), Some(pmt)) => {
                    Value::Number(if name == "IPMT" { ip } else { pmt - ip })
                }
                _ => Value::Error("#NUM!".into()),
            }
        }
        "CUMIPMT" | "CUMPRINC" => {
            // 期の範囲での利息(元金)の累計。将来価値は 0 で固定(Excel と同じ)
            let g = |i: usize| a.get(i).map(|v| v.as_number()).unwrap_or(0.0);
            let (rate, nper, pv) = (g(0), g(1), g(2));
            let (s, e, typ) = (g(3), g(4), g(5));
            if rate <= 0.0 || nper <= 0.0 || pv <= 0.0 || s < 1.0 || e < s || e > nper
                || !(typ == 0.0 || typ == 1.0)
            {
                return Ok(Value::Error("#NUM!".into()));
            }
            let Some(pmt) = pmt_of(rate, nper, pv, 0.0, typ) else {
                return Ok(Value::Error("#NUM!".into()));
            };
            let mut sum = 0.0;
            for per in s as i64..=e as i64 {
                let Some(ip) = ipmt_of(rate, per as f64, nper, pv, 0.0, typ) else {
                    return Ok(Value::Error("#NUM!".into()));
                };
                sum += if name == "CUMIPMT" { ip } else { pmt - ip };
            }
            Value::Number(sum)
        }
        "ISPMT" => {
            // 元金均等のときの利息(期をまたいで直線で減る)
            let g = |i: usize| a.get(i).map(|v| v.as_number()).unwrap_or(0.0);
            let (rate, per, nper, pv) = (g(0), g(1), g(2), g(3));
            if nper == 0.0 {
                Value::Error("#DIV/0!".into())
            } else {
                Value::Number(pv * rate * (per / nper - 1.0))
            }
        }
        "SLN" => {
            let g = |i: usize| a.get(i).map(|v| v.as_number()).unwrap_or(0.0);
            let (cost, salvage, life) = (g(0), g(1), g(2));
            if life == 0.0 {
                Value::Error("#DIV/0!".into())
            } else {
                Value::Number((cost - salvage) / life)
            }
        }
        "SYD" => {
            let g = |i: usize| a.get(i).map(|v| v.as_number()).unwrap_or(0.0);
            let (cost, salvage, life, per) = (g(0), g(1), g(2), g(3));
            if life <= 0.0 || per < 1.0 || per > life {
                Value::Error("#NUM!".into())
            } else {
                Value::Number(
                    (cost - salvage) * (life - per + 1.0) * 2.0 / (life * (life + 1.0)),
                )
            }
        }
        "DB" => {
            // 定率法(率は3桁に丸める — Excel の約束)。第5引数は初年の月数
            let g = |i: usize| a.get(i).map(|v| v.as_number()).unwrap_or(0.0);
            let (cost, salvage, life, period) = (g(0), g(1), g(2), g(3));
            let month = a.get(4).map(|v| v.as_number()).unwrap_or(12.0);
            if cost <= 0.0 || salvage < 0.0 || life <= 0.0 || period < 1.0
                || !(1.0..=12.0).contains(&month)
                || period > life + 1.0
            {
                return Ok(Value::Error("#NUM!".into()));
            }
            let rate = ((1.0 - (salvage / cost).powf(1.0 / life)) * 1000.0).round() / 1000.0;
            let mut total = 0.0;
            let mut dep = 0.0;
            let last = period as i64;
            for k in 1..=last {
                dep = if k == 1 {
                    cost * rate * month / 12.0
                } else if k as f64 == life + 1.0 {
                    (cost - total) * rate * (12.0 - month) / 12.0
                } else {
                    (cost - total) * rate
                };
                total += dep;
            }
            Value::Number(dep)
        }
        "DDB" => {
            // 倍額定率法。残存価額を割り込まない
            let g = |i: usize| a.get(i).map(|v| v.as_number()).unwrap_or(0.0);
            let (cost, salvage, life, period) = (g(0), g(1), g(2), g(3));
            let factor = a.get(4).map(|v| v.as_number()).unwrap_or(2.0);
            if cost < 0.0 || salvage < 0.0 || life <= 0.0 || period < 1.0 || period > life
                || factor <= 0.0
            {
                return Ok(Value::Error("#NUM!".into()));
            }
            let mut book = cost;
            let mut dep = 0.0;
            for _ in 1..=period as i64 {
                dep = (book * factor / life).min(book - salvage).max(0.0);
                book -= dep;
            }
            Value::Number(dep)
        }
        "VDB" => {
            // 倍額定率法(期間指定・端数の期も可)。定額法の方が大きく
            // なった期からは定額法に切り替える(第7引数で止められる)
            let g = |i: usize| a.get(i).map(|v| v.as_number()).unwrap_or(0.0);
            let (cost, salvage, life, start, end) = (g(0), g(1), g(2), g(3), g(4));
            let factor = a.get(5).map(|v| v.as_number()).unwrap_or(2.0);
            let no_switch = a.get(6).map(|v| v.as_number() != 0.0).unwrap_or(false);
            if cost < 0.0 || salvage < 0.0 || life <= 0.0 || start < 0.0 || end < start
                || end > life || factor <= 0.0
            {
                return Ok(Value::Error("#NUM!".into()));
            }
            let mut book = cost;
            let mut sum = 0.0;
            for k in 0..end.ceil() as i64 {
                let left = life - k as f64;
                let ddb = book * factor / life;
                let sl = if left > 0.0 { (book - salvage) / left } else { 0.0 };
                let dep = if !no_switch && sl > ddb { sl } else { ddb }
                    .min(book - salvage)
                    .max(0.0);
                // この期のうち [start, end] に掛かる割合だけ数える
                let part = (end.min((k + 1) as f64) - start.max(k as f64)).max(0.0);
                sum += dep * part;
                book -= dep;
            }
            Value::Number(sum)
        }
        "EFFECT" | "NOMINAL" => {
            // 実効年利と名目年利の行き来
            let r = a.first().map(|v| v.as_number()).unwrap_or(0.0);
            let npery = a.get(1).map(|v| v.as_number()).unwrap_or(0.0).floor();
            if r <= 0.0 || npery < 1.0 {
                Value::Error("#NUM!".into())
            } else if name == "EFFECT" {
                Value::Number((1.0 + r / npery).powf(npery) - 1.0)
            } else {
                Value::Number(((1.0 + r).powf(1.0 / npery) - 1.0) * npery)
            }
        }
        "PDURATION" => {
            // 目標額に届くまでの期間
            let g = |i: usize| a.get(i).map(|v| v.as_number()).unwrap_or(0.0);
            let (rate, pv, fv) = (g(0), g(1), g(2));
            if rate <= 0.0 || pv <= 0.0 || fv <= 0.0 {
                Value::Error("#NUM!".into())
            } else {
                Value::Number((fv.ln() - pv.ln()) / (1.0 + rate).ln())
            }
        }
        "RRI" => {
            // 元利から逆算した1期あたりの利率
            let g = |i: usize| a.get(i).map(|v| v.as_number()).unwrap_or(0.0);
            let (nper, pv, fv) = (g(0), g(1), g(2));
            if nper <= 0.0 || pv == 0.0 || fv / pv < 0.0 {
                Value::Error("#NUM!".into())
            } else {
                Value::Number((fv / pv).powf(1.0 / nper) - 1.0)
            }
        }
        "FVSCHEDULE" => {
            // 元本に利率の並びを順に掛ける
            let p = a.first().map(|v| v.as_number()).unwrap_or(0.0);
            let mut acc = p;
            for v in a.get(1..).unwrap_or(&[]) {
                match v {
                    Value::Number(r) => acc *= 1.0 + r,
                    Value::Empty => {}
                    _ => return Ok(Value::Error("#VALUE!".into())),
                }
            }
            Value::Number(acc)
        }
        "DOLLARDE" | "DOLLARFR" => {
            // 分数表記のドル価格(1.02 = 1 と 2/16)と小数の行き来
            let x = a.first().map(|v| v.as_number()).unwrap_or(0.0);
            let f = a.get(1).map(|v| v.as_number()).unwrap_or(0.0).floor();
            if f < 0.0 {
                return Ok(Value::Error("#NUM!".into()));
            }
            if f == 0.0 {
                return Ok(Value::Error("#DIV/0!".into()));
            }
            let digits = 10f64.powi(f.log10().ceil() as i32);
            let p = x.trunc();
            let frac = x - p;
            Value::Number(if name == "DOLLARDE" {
                p + frac * digits / f
            } else {
                p + frac * f / digits
            })
        }
        // ---- 財務(閉じた式で解けるもの。RATE は反復解)----
        "PMT" | "PV" | "FV" | "NPER" => {
            // 第5引数の支払期日: 0(既定)= 期末払い、1 = 期首払い。
            // 期首払いは定額の支払いが (1+利率) 倍だけ早く効きます(Excel と同じ)
            let g = |i: usize| a.get(i).map(|v| v.as_number()).unwrap_or(0.0);
            let rate = g(0);
            let t = if g(4) != 0.0 { 1.0 } else { 0.0 };
            let early = 1.0 + rate * t;
            match name {
                "PMT" => {
                    let (nper, pv, fv) = (g(1), g(2), g(3));
                    if nper == 0.0 {
                        Value::Error("#DIV/0!".into())
                    } else if rate == 0.0 {
                        Value::Number(-(pv + fv) / nper)
                    } else {
                        let k = (1.0 + rate).powf(nper);
                        Value::Number(-(pv * k + fv) * rate / (early * (k - 1.0)))
                    }
                }
                "PV" => {
                    let (nper, pmt, fv) = (g(1), g(2), g(3));
                    if rate == 0.0 {
                        Value::Number(-(pmt * nper + fv))
                    } else {
                        let k = (1.0 + rate).powf(nper);
                        Value::Number(-(pmt * early * (k - 1.0) / rate + fv) / k)
                    }
                }
                "FV" => {
                    let (nper, pmt, pv) = (g(1), g(2), g(3));
                    if rate == 0.0 {
                        Value::Number(-(pv + pmt * nper))
                    } else {
                        let k = (1.0 + rate).powf(nper);
                        Value::Number(-(pv * k + pmt * early * (k - 1.0) / rate))
                    }
                }
                _ => {
                    // NPER(利率, 定額, 現在価値, [将来価値], [支払期日])
                    let (pmt, pv, fv) = (g(1), g(2), g(3));
                    if rate == 0.0 {
                        if pmt == 0.0 {
                            Value::Error("#DIV/0!".into())
                        } else {
                            Value::Number(-(pv + fv) / pmt)
                        }
                    } else {
                        let x = (pmt * early / rate - fv) / (pv + pmt * early / rate);
                        if x <= 0.0 {
                            Value::Error("#NUM!".into())
                        } else {
                            Value::Number(x.ln() / (1.0 + rate).ln())
                        }
                    }
                }
            }
        }
        "NPV" => {
            // NPV(利率, 額…) — 1期目の終わりから割り引く(Excel と同じ)
            let r = a.first().map(|v| v.as_number()).unwrap_or(0.0);
            if r <= -1.0 {
                Value::Error("#NUM!".into())
            } else {
                Value::Number(
                    a.get(1..)
                        .unwrap_or(&[])
                        .iter()
                        .filter(|v| !v.is_empty())
                        .enumerate()
                        .map(|(i, v)| v.as_number() / (1.0 + r).powi(i as i32 + 1))
                        .sum(),
                )
            }
        }
        "RATE" => {
            // RATE(回数, 定額, 現在価値, [将来価値], [支払期日], [推定値]) — 反復解。
            // 推定値(既定 10%)から始めるニュートン法で解き、収まらなければ
            // 区間を狭める方法に切り替える
            let g = |i: usize| a.get(i).map(|v| v.as_number()).unwrap_or(0.0);
            let (nper, pmt, pv, fv) = (g(0), g(1), g(2), g(3));
            let t = if g(4) != 0.0 { 1.0 } else { 0.0 };
            let guess = a.get(5).map(|v| v.as_number()).unwrap_or(0.1);
            let f = |r: f64| -> f64 {
                if r.abs() < 1e-12 {
                    pv + pmt * nper + fv
                } else {
                    let k = (1.0 + r).powf(nper);
                    pv * k + pmt * (1.0 + r * t) * (k - 1.0) / r + fv
                }
            };
            let mut r = guess;
            let mut found = None;
            for _ in 0..100 {
                let y = f(r);
                let h = 1e-6 * r.abs().max(1e-3);
                let d = (f(r + h) - f(r - h)) / (2.0 * h);
                if d == 0.0 || !d.is_finite() {
                    break;
                }
                let next = r - y / d;
                if !next.is_finite() || next <= -1.0 {
                    break;
                }
                if (next - r).abs() <= 1e-10 * r.abs().max(1.0) {
                    found = Some(next);
                    break;
                }
                r = next;
            }
            match found.or_else(|| bisect(&f, -0.9999, 10.0)) {
                Some(r) => Value::Number(r),
                None => Value::Error("#NUM!".into()),
            }
        }
        _ => return dists::call(name, given),
    })
}

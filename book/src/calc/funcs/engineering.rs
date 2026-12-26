//! Functions of engineering: number systems, bits, complex numbers, units

use super::*;

/// A name that is not of this family goes on to the next one
pub(super) fn call(name: &str, given: &Given) -> Result<Value, String> {
    let Given { a, .. } = *given;
    Ok(match name {
        // ---- エンジニアリング ----
        "BIN2DEC" | "BIN2HEX" | "BIN2OCT" | "OCT2BIN" | "OCT2DEC" | "OCT2HEX" | "HEX2BIN"
        | "HEX2DEC" | "HEX2OCT" => {
            let (from, to) = match &name[..3] {
                "BIN" => (2, &name[4..]),
                "OCT" => (8, &name[4..]),
                _ => (16, &name[4..]),
            };
            let s = a.first().map(|v| v.display()).unwrap_or_default();
            let Some(v) = radix_parse(&s, from) else {
                return Ok(Value::Error("#NUM!".into()));
            };
            if to == "DEC" {
                return Ok(Value::Number(v as f64));
            }
            let to = if to == "BIN" { 2 } else if to == "OCT" { 8 } else { 16 };
            let places = a.get(1).map(|v| v.as_number());
            if let Some(p) = places {
                if p < 0.0 {
                    return Ok(Value::Error("#NUM!".into()));
                }
            }
            match radix_show(v, to, places) {
                Some(s) => Value::Text(s),
                None => Value::Error("#NUM!".into()),
            }
        }
        "DEC2BIN" | "DEC2OCT" | "DEC2HEX" => {
            let v = a.first().map(|v| v.as_number()).unwrap_or(0.0).trunc();
            let to = if name == "DEC2BIN" { 2 } else if name == "DEC2OCT" { 8 } else { 16 };
            let places = a.get(1).map(|v| v.as_number());
            if let Some(p) = places {
                if p < 0.0 {
                    return Ok(Value::Error("#NUM!".into()));
                }
            }
            match radix_show(v as i64, to, places) {
                Some(s) => Value::Text(s),
                None => Value::Error("#NUM!".into()),
            }
        }
        "BITAND" | "BITOR" | "BITXOR" => {
            let x = a.first().map(|v| v.as_number()).unwrap_or(0.0);
            let y = a.get(1).map(|v| v.as_number()).unwrap_or(0.0);
            let lim = 2f64.powi(48);
            if x < 0.0 || y < 0.0 || x.fract() != 0.0 || y.fract() != 0.0 || x >= lim || y >= lim
            {
                return Ok(Value::Error("#NUM!".into()));
            }
            let (x, y) = (x as u64, y as u64);
            Value::Number(match name {
                "BITAND" => x & y,
                "BITOR" => x | y,
                _ => x ^ y,
            } as f64)
        }
        "BITLSHIFT" | "BITRSHIFT" => {
            let x = a.first().map(|v| v.as_number()).unwrap_or(0.0);
            let mut s = a.get(1).map(|v| v.as_number()).unwrap_or(0.0).trunc();
            if name == "BITRSHIFT" {
                s = -s;
            }
            let lim = 2f64.powi(48);
            if x < 0.0 || x.fract() != 0.0 || x >= lim || s.abs() > 53.0 {
                return Ok(Value::Error("#NUM!".into()));
            }
            let r = if s >= 0.0 { x * 2f64.powi(s as i32) } else { (x / 2f64.powi(-s as i32)).floor() };
            if r >= lim {
                Value::Error("#NUM!".into())
            } else {
                Value::Number(r)
            }
        }
        "DELTA" => {
            let x = a.first().map(|v| v.as_number()).unwrap_or(0.0);
            let y = a.get(1).map(|v| v.as_number()).unwrap_or(0.0);
            Value::Number(if x == y { 1.0 } else { 0.0 })
        }
        "GESTEP" => {
            let x = a.first().map(|v| v.as_number()).unwrap_or(0.0);
            let step = a.get(1).map(|v| v.as_number()).unwrap_or(0.0);
            Value::Number(if x >= step { 1.0 } else { 0.0 })
        }
        "ERF" | "ERF.PRECISE" | "ERFC" | "ERFC.PRECISE" => {
            let x = a.first().map(|v| v.as_number()).unwrap_or(0.0);
            Value::Number(match name {
                // ERF(下限, [上限]) — 上限があれば区間の積分
                "ERF" => match a.get(1) {
                    Some(hi) => erf(hi.as_number()) - erf(x),
                    None => erf(x),
                },
                "ERF.PRECISE" => erf(x),
                _ => 1.0 - erf(x),
            })
        }
        "COMPLEX" => {
            let re = a.first().map(|v| v.as_number()).unwrap_or(0.0);
            let im = a.get(1).map(|v| v.as_number()).unwrap_or(0.0);
            let unit = a.get(2).map(|v| v.display()).unwrap_or_else(|| "i".into());
            let Some(u) = (match unit.as_str() {
                "i" | "" => Some('i'),
                "j" => Some('j'),
                _ => None,
            }) else {
                return Ok(Value::Error("#VALUE!".into()));
            };
            Value::Text(cplx_show(re, im, u))
        }
        "IMABS" | "IMREAL" | "IMAGINARY" | "IMCONJUGATE" => {
            let s = a.first().map(|v| v.display()).unwrap_or_default();
            let Some((re, im, u)) = cplx_parse(&s) else {
                return Ok(Value::Error("#NUM!".into()));
            };
            match name {
                "IMABS" => Value::Number((re * re + im * im).sqrt()),
                "IMREAL" => Value::Number(re),
                "IMAGINARY" => Value::Number(im),
                _ => Value::Text(cplx_show(re, -im, u)),
            }
        }
        "IMSUM" | "IMPRODUCT" | "IMDIV" | "IMSUB" => {
            let mut it = a.iter().filter(|v| !v.is_empty());
            let Some(first) = it.next().map(|v| v.display()) else {
                return Ok(Value::Error("#VALUE!".into()));
            };
            let Some((mut re, mut im, u)) = cplx_parse(&first) else {
                return Ok(Value::Error("#NUM!".into()));
            };
            for v in it {
                let Some((r2, i2, _)) = cplx_parse(&v.display()) else {
                    return Ok(Value::Error("#NUM!".into()));
                };
                match name {
                    "IMSUM" => {
                        re += r2;
                        im += i2;
                    }
                    "IMSUB" => {
                        re -= r2;
                        im -= i2;
                    }
                    "IMPRODUCT" => {
                        let nr = re * r2 - im * i2;
                        im = re * i2 + im * r2;
                        re = nr;
                    }
                    _ => {
                        let d = r2 * r2 + i2 * i2;
                        if d == 0.0 {
                            return Ok(Value::Error("#NUM!".into()));
                        }
                        let nr = (re * r2 + im * i2) / d;
                        im = (im * r2 - re * i2) / d;
                        re = nr;
                    }
                }
            }
            Value::Text(cplx_show(re, im, u))
        }
        "CONVERT" => {
            // CONVERT(数値, 変換前の単位, 変換後の単位)。温度だけは足し引きが要る
            let x = a.first().map(|v| v.as_number()).unwrap_or(0.0);
            let from = a.get(1).map(|v| v.display()).unwrap_or_default();
            let to = a.get(2).map(|v| v.display()).unwrap_or_default();
            let temp = |u: &str| matches!(u, "C" | "cel" | "F" | "fah" | "K" | "kel" | "Rank" | "Reau");
            if temp(&from) && temp(&to) {
                let k = match from.as_str() {
                    "C" | "cel" => x + 273.15,
                    "F" | "fah" => (x - 32.0) / 1.8 + 273.15,
                    "Rank" => x / 1.8,
                    "Reau" => x * 1.25 + 273.15,
                    _ => x,
                };
                return Ok(Value::Number(match to.as_str() {
                    "C" | "cel" => k - 273.15,
                    "F" | "fah" => (k - 273.15) * 1.8 + 32.0,
                    "Rank" => k * 1.8,
                    "Reau" => (k - 273.15) / 1.25,
                    _ => k,
                }));
            }
            match (convert_unit(&from), convert_unit(&to)) {
                (Some((c1, f1)), Some((c2, f2))) if c1 == c2 => {
                    Value::Number(x * f1 / f2)
                }
                _ => Value::Error("#N/A".into()),
            }
        }
        _ => return other(name, given),
    })
}

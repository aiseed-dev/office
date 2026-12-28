//! Functions of mathematics: trigonometry, rounding to a multiple, number systems, combinations

use super::args::Args;
use super::*;
use crate::round15::{digits15, to_multiple};
use std::f64::consts::{FRAC_PI_2, PI};

/// A name that is not of this family goes on to the next one
pub(super) fn call(name: &str, given: &Given) -> Result<Value, String> {
    let a = Args(given.a);
    let error = |e: &str| Ok(Value::Error(e.into()));
    let number = match name {
        "BASE" => return Ok(base(a).map_or_else(|| Value::Error("#NUM!".into()), Value::Text)),
        "ROMAN" => return Ok(to_roman(a).map_or_else(|| Value::Error("#VALUE!".into()), Value::Text)),
        "ARABIC" => match arabic(&a.text(0)) {
            Some(n) => Some(n),
            None => return error("#VALUE!"),
        },
        "GCD" | "LCM" => match given.nums(a.0) {
            ns if ns.is_empty() => return error("#VALUE!"),
            ns => common(name == "GCD", &ns),
        },
        "COT" | "COTH" | "CSC" | "CSCH" | "SEC" | "SECH" => match reciprocal(name, a.num(0)) {
            0.0 => return error("#DIV/0!"),
            d => Some(1.0 / d),
        },
        "ATAN2" if a.num(0) == 0.0 && a.num(1) == 0.0 => return error("#DIV/0!"),
        // The arguments are x and y, in this order
        "ATAN2" => Some(a.num(1).atan2(a.num(0))),
        "QUOTIENT" if a.num(1) == 0.0 => return error("#DIV/0!"),
        "QUOTIENT" => Some(digits15(a.num(0) / a.num(1)).trunc()),
        "FLOOR" if a.or(1, 1.0) == 0.0 => return error("#DIV/0!"),
        "CEILING" | "FLOOR" => ceiling(name == "CEILING", a),
        "CEILING.PRECISE" | "ISO.CEILING" => ceiling_away(true, a),
        "FLOOR.PRECISE" => ceiling_away(false, a),
        "CEILING.MATH" | "FLOOR.MATH" => ceiling_math(name == "CEILING.MATH", a),
        "MROUND" => nearest_multiple(a.num(0), a.num(1)),
        "EVEN" => Some(even_or_odd(a.num(0), 0.0)),
        "ODD" => Some(even_or_odd(a.num(0), 1.0)),
        "FACT" => factorial(a.num(0)),
        "FACTDOUBLE" => double_factorial(a.num(0)),
        "COMBIN" => choices(a, true),
        "PERMUT" => choices(a, false),
        "COMBINA" => choices_with_repetition(a),
        "MULTINOMIAL" => multinomial(&given.nums(a.0)),
        "SERIESSUM" => Some(power_series(a)),
        "DECIMAL" => decimal(a),
        "RAND" => Some(rand01()),
        "RANDBETWEEN" => random_between(a.num(0).ceil(), a.num(1).floor()),
        "LOG" => logarithm(a.num(0), a.or(1, 10.0)),
        "PI" => Some(PI),
        _ => match of_one_number(name, a.num(0)) {
            Some(n) => n,
            None => return stats::call(name, given),
        },
    };
    Ok(number.map_or_else(|| Value::Error("#NUM!".into()), finite))
}

/// The functions of one number: the outer `None` for a name that is not among them, the inner one
/// for a number outside their domain
fn of_one_number(name: &str, x: f64) -> Option<Option<f64>> {
    let within = |ok: bool, y: f64| ok.then_some(y);
    Some(match name {
        "SIN" => Some(x.sin()),
        "COS" => Some(x.cos()),
        "TAN" => Some(x.tan()),
        "SINH" => Some(x.sinh()),
        "COSH" => Some(x.cosh()),
        "TANH" => Some(x.tanh()),
        "ASIN" => within(x.abs() <= 1.0, x.asin()),
        "ACOS" => within(x.abs() <= 1.0, x.acos()),
        "ATAN" => Some(x.atan()),
        "ASINH" => Some(x.asinh()),
        "ACOSH" => within(x >= 1.0, x.acosh()),
        "ATANH" => within(x.abs() < 1.0, x.atanh()),
        // Between 0 and π
        "ACOT" => Some(FRAC_PI_2 - x.atan()),
        "ACOTH" => within(x.abs() > 1.0, (1.0 / x).atanh()),
        "EXP" => Some(x.exp()),
        "LN" => within(x > 0.0, x.ln()),
        "LOG10" => within(x > 0.0, x.log10()),
        "SQRTPI" => within(x >= 0.0, (x * PI).sqrt()),
        "DEGREES" => Some(x.to_degrees()),
        "RADIANS" => Some(x.to_radians()),
        "SIGN" => Some(if x == 0.0 { 0.0 } else { x.signum() }),
        _ => return None,
    })
}

/// What COT, CSC, SEC and their hyperbolic forms divide 1 by
fn reciprocal(name: &str, x: f64) -> f64 {
    match name {
        "COT" => x.tan(),
        "COTH" => x.tanh(),
        "CSC" => x.sin(),
        "CSCH" => x.sinh(),
        "SEC" => x.cos(),
        _ => x.cosh(),
    }
}

fn logarithm(x: f64, base: f64) -> Option<f64> {
    (x > 0.0 && base > 0.0 && base != 1.0).then(|| x.log(base))
}

fn factorial(n: f64) -> Option<f64> {
    (0.0..=170.0).contains(&n).then(|| (1..=n as i64).map(|i| i as f64).product())
}

/// n·(n-2)·(n-4)…
fn double_factorial(n: f64) -> Option<f64> {
    let n = n.floor();
    (0.0..=300.0).contains(&n).then(|| (1..=n as i64).rev().step_by(2).map(|i| i as f64).product())
}

/// COMBIN, and PERMUT where the order counts
fn choices(a: Args, any_order: bool) -> Option<f64> {
    let (n, k) = (a.num(0).floor(), a.num(1).floor());
    if n < 0.0 || k < 0.0 || k > n || n > 1e15 {
        return None;
    }
    let mut r = 1.0f64;
    for i in 0..k as i64 {
        r *= n - i as f64;
        if any_order {
            r /= (i + 1) as f64;
        }
        if !r.is_finite() {
            return None;
        }
    }
    Some(r.round())
}

/// COMBINA(n, k) is COMBIN(n + k - 1, k)
fn choices_with_repetition(a: Args) -> Option<f64> {
    let (n, k) = (a.num(0).floor(), a.num(1).floor());
    if n < 0.0 || k < 0.0 || (n == 0.0 && k > 0.0) || n > 1e15 {
        return None;
    }
    let most = n + k - 1.0;
    let mut r = 1.0f64;
    for i in 0..k as i64 {
        r *= (most - i as f64) / (i + 1) as f64;
        if !r.is_finite() {
            return None;
        }
    }
    Some(r.round())
}

/// (Σn)! / Π(n!), as a product of combinations: the factorials themselves could be too large
fn multinomial(ns: &[f64]) -> Option<f64> {
    if ns.iter().any(|x| *x < 0.0) {
        return None;
    }
    let mut r = 1.0f64;
    let mut total: i64 = 0;
    for k in ns.iter().map(|x| x.floor() as i64) {
        for i in 1..=k {
            total += 1;
            r *= total as f64 / i as f64;
        }
    }
    Some(r.round())
}

/// GCD or LCM
fn common(divisor: bool, ns: &[f64]) -> Option<f64> {
    fn gcd(a: i64, b: i64) -> i64 {
        if b == 0 { a } else { gcd(b, a % b) }
    }
    let mut acc: i64 = if divisor { 0 } else { 1 };
    for x in ns.iter().map(|x| x.abs().floor() as i64) {
        acc = match gcd(acc, x) {
            g if divisor => g,
            0 => 0,
            g => (acc / g).checked_mul(x)?,
        };
    }
    Some(acc as f64)
}

/// SERIESSUM(x, n, m, coefficients…): the sum of coefficient i times x^(n + i·m)
fn power_series(a: Args) -> f64 {
    let (x, n, m) = (a.num(0), a.num(1), a.num(2));
    let coefficients = a.0.get(3..).unwrap_or(&[]).iter().enumerate();
    coefficients.map(|(i, c)| c.as_number() * x.powf(n + m * i as f64)).sum()
}

/// CEILING and FLOOR: a positive number has no negative multiple
fn ceiling(up: bool, a: Args) -> Option<f64> {
    let (x, step) = (a.num(0), a.or(1, 1.0));
    if x > 0.0 && step < 0.0 {
        return None;
    }
    Some(rounded(x, step, up))
}

/// CEILING.PRECISE and FLOOR.PRECISE: up is towards the larger number, whatever the signs are
fn ceiling_away(up: bool, a: Args) -> Option<f64> {
    Some(rounded(a.num(0), a.or(1, 1.0).abs(), up))
}

/// CEILING.MATH and FLOOR.MATH(number, [step], [mode]). A mode other than 0 turns the direction
/// round for a negative number
fn ceiling_math(up: bool, a: Args) -> Option<f64> {
    // Left out, also as in `CEILING.MATH(A1,,1)`: 1
    let step = a.0.get(1).filter(|v| !v.is_empty()).map_or(1.0, |v| v.as_number().abs());
    let x = a.num(0);
    let turned = x < 0.0 && a.flag(2, false);
    Some(rounded(x, step, up != turned))
}

/// The multiple of `step` above or below `x`; 0 for the step 0
fn rounded(x: f64, step: f64, up: bool) -> f64 {
    if step == 0.0 {
        return 0.0;
    }
    to_multiple(x, step, if up { f64::ceil } else { f64::floor })
}

/// MROUND
fn nearest_multiple(x: f64, step: f64) -> Option<f64> {
    if step == 0.0 {
        return Some(0.0);
    }
    (x.signum() * step.signum() >= 0.0).then(|| to_multiple(x, step, f64::round))
}

/// Away from 0 to the next whole number that leaves `rest` when it is divided by 2
fn even_or_odd(x: f64, rest: f64) -> f64 {
    let m = digits15(x.abs()).ceil();
    let r = if m % 2.0 == rest { m } else { m + 1.0 };
    if x < 0.0 { -r } else { r }
}

fn random_between(low: f64, high: f64) -> Option<f64> {
    (high >= low).then(|| low + (rand01() * (high - low + 1.0)).floor().min(high - low))
}

/// BASE(number, radix, [least length])
fn base(a: Args) -> Option<String> {
    let n = a.num(0);
    let radix = a.num(1) as i64;
    let least = a.num(2) as usize;
    if !(0.0..=9.007_199_254_740_992e15).contains(&n) || !(2..=36).contains(&radix) || least > 255 {
        return None;
    }
    let (mut v, radix) = (n as u64, radix as u64);
    let mut digits = Vec::new();
    loop {
        let d = char::from_digit((v % radix) as u32, 36).unwrap_or('0');
        digits.push(d.to_ascii_uppercase());
        v /= radix;
        if v == 0 {
            break;
        }
    }
    while digits.len() < least {
        digits.push('0');
    }
    Some(digits.into_iter().rev().collect())
}

/// DECIMAL(text, radix): what BASE wrote as a number again
fn decimal(a: Args) -> Option<f64> {
    let radix = a.num(1) as u32;
    if !(2..=36).contains(&radix) {
        return None;
    }
    a.text(0).trim().chars().try_fold(0.0, |acc, c| {
        let d = c.to_digit(36).filter(|d| *d < radix)?;
        Some(acc * f64::from(radix) + f64::from(d))
    })
}

/// ROMAN(number, [form]): the form 0 (TRUE) is the classic one, 1 to 3 are shorter step by step,
/// 4 (FALSE) is the shortest: 499 is CDXCIX, LDVLIV, XDIX, VDIV, ID
fn to_roman(a: Args) -> Option<String> {
    let n = a.num(0);
    let form = match a.0.get(1) {
        None | Some(Value::Empty | Value::Bool(true)) => 0,
        Some(Value::Bool(false)) => 4,
        Some(v) => v.as_number() as i64,
    };
    ((0.0..=3999.0).contains(&n) && (0..=4).contains(&form)).then(|| roman(n as i64, form as usize))
}

/// ARABIC: a letter before a larger one is taken away
fn arabic(text: &str) -> Option<f64> {
    let t = text.trim().to_ascii_uppercase();
    let (sign, t) = match t.strip_prefix('-') {
        Some(rest) => (-1, rest),
        None => (1, t.as_str()),
    };
    let values = t.chars().map(|c| {
        Some(match c {
            'I' => 1i64,
            'V' => 5,
            'X' => 10,
            'L' => 50,
            'C' => 100,
            'D' => 500,
            'M' => 1000,
            _ => return None,
        })
    });
    let values = values.collect::<Option<Vec<i64>>>()?;
    let sum: i64 = values.iter().enumerate().map(|(i, v)| if values.get(i + 1).is_some_and(|next| next > v) { -v } else { *v }).sum();
    Some((sign * sum) as f64)
}

//! Rounding by the 15 significant digits a spreadsheet works with. A product such as `4.35*100`
//! is held as 434.99999999999994; Excel and LibreOffice take it for the 435 it stands for, and
//! round halves away from zero (0.5 is 1, 2.5 is 3). Rust's `{:.2}` rounds the binary value and
//! takes a half to the even neighbour, so it must not be used for what a cell shows.

/// From here on a number has no digits after the point within 15 digits
const WHOLE: f64 = 1e15;

/// `x` as its 15 significant digits say
pub fn digits15(x: f64) -> f64 {
    if x == 0.0 || !x.is_finite() || x.fract() == 0.0 || x.abs() >= WHOLE {
        return x;
    }
    format!("{x:.14e}").parse().unwrap_or(x)
}

/// `op` on the digit `places` after the point (before it when negative)
fn at(x: f64, places: i32, op: fn(f64) -> f64) -> f64 {
    if !x.is_finite() {
        return x;
    }
    if places >= 0 {
        let f = 10f64.powi(places.min(300));
        let y = x * f;
        // No digit is left to round
        if !y.is_finite() || y.abs() >= WHOLE {
            return x;
        }
        op(digits15(y)) / f
    } else {
        let f = 10f64.powi((-places).min(300));
        op(digits15(x / f)) * f
    }
}

/// ROUND: half away from zero
pub fn round_at(x: f64, places: i32) -> f64 {
    at(x, places, f64::round)
}
/// ROUNDDOWN: toward zero
pub fn down_at(x: f64, places: i32) -> f64 {
    at(x, places, f64::trunc)
}
/// ROUNDUP: away from zero
pub fn up_at(x: f64, places: i32) -> f64 {
    at(x, places, |v| if v < 0.0 { v.floor() } else { v.ceil() })
}

/// The multiple of `step` that `op` picks for `x`
pub fn to_multiple(x: f64, step: f64, op: fn(f64) -> f64) -> f64 {
    digits15(op(digits15(x / step)) * step)
}

/// `x` with `places` digits after the point, the way a cell shows it
pub fn fixed(x: f64, places: usize) -> String {
    if !x.is_finite() || x.abs() >= WHOLE {
        return format!("{x:.places$}");
    }
    // The 15 digits and the power of ten of the first one
    let e = format!("{:.14e}", x.abs());
    let (mant, exp) = e.split_once('e').unwrap_or((&e, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let mut d: Vec<u8> = mant.bytes().filter(u8::is_ascii_digit).map(|b| b - b'0').collect();
    // Zeros in front, so that at least one digit stands before the point
    let mut int = exp + 1;
    if int < 1 {
        let n = (1 - int) as usize;
        if n > places + 1 {
            d = vec![0];
        } else {
            d.splice(0..0, std::iter::repeat_n(0, n));
        }
        int = 1;
    }
    let keep = int as usize + places;
    let up = d.get(keep).is_some_and(|v| *v >= 5);
    d.resize(keep, 0);
    if up {
        let mut i = keep;
        loop {
            if i == 0 {
                d.insert(0, 1);
                int += 1;
                break;
            }
            i -= 1;
            if d[i] == 9 {
                d[i] = 0;
            } else {
                d[i] += 1;
                break;
            }
        }
    }
    let mut s = String::with_capacity(d.len() + 2);
    if x < 0.0 {
        s.push('-');
    }
    for (i, v) in d.iter().enumerate() {
        if i == int as usize {
            s.push('.');
        }
        s.push((b'0' + v) as char);
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_half_goes_away_from_zero_by_the_shown_digits() {
        for (x, p, want) in [
            (0.5, 0, "1"), (1.5, 0, "2"), (2.5, 0, "3"), (-2.5, 0, "-3"), (1.005, 2, "1.01"), (2.675, 2, "2.68"),
            (0.285, 2, "0.29"), (99999.995, 2, "100000.00"), (0.0, 2, "0.00"), (0.04, 1, "0.0"), (0.05, 1, "0.1"),
            (0.004, 1, "0.0"), (0.0004999, 3, "0.000"), (1234.0, 3, "1234.000"), (9.99, 1, "10.0"), (0.999, 2, "1.00"),
            (123456789012345.0, 0, "123456789012345"), (1e-20, 2, "0.00"), (0.1 + 0.2, 1, "0.3"), (1e10 + 0.5, 0, "10000000001"),
        ] {
            assert_eq!(fixed(x, p), want, "{x} {p}");
        }
    }

    #[test]
    fn what_is_no_tie_is_shown_as_before() {
        let mut x = 0.000_123_7;
        // (up to where the 15 digits still hold every shown one)
        while x < 1e10 {
            for p in 0..5 {
                assert_eq!(fixed(x, p), format!("{x:.p$}"), "{x} {p}");
            }
            x *= 3.717;
        }
    }

    #[test]
    fn products_are_taken_for_what_they_stand_for() {
        assert_eq!(down_at(4.35, 2), 4.35);
        assert_eq!(down_at(8.2 * 100.0, 0), 820.0);
        assert_eq!(up_at(1.1 * 1.1, 2), 1.21);
        assert_eq!(round_at(-1.005, 2), -1.01);
        assert_eq!(round_at(1250.0, -2), 1300.0);
        assert_eq!(down_at(-1299.0, -2), -1200.0);
        assert_eq!(round_at(1.5, 400), 1.5);
        assert_eq!(to_multiple(1.45, 0.05, f64::floor), 1.45);
        // A real remainder stays one
        assert_eq!(down_at(4.3499999999, 2), 4.34);
    }
}

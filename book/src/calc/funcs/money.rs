//! Functions of money: loans, depreciation, interest

use super::args::Args;
use super::*;

/// A number, or the name of an error
type Answer = Result<f64, &'static str>;
const NUM: &str = "#NUM!";
const DIV: &str = "#DIV/0!";

/// A name that is not of this family goes on to the next one
pub(super) fn call(name: &str, given: &Given) -> Result<Value, String> {
    let a = Args(given.a);
    let answer = match name {
        "PMT" => payment(&Loan::of(a), a.num(1), a.num(2), a.num(3)),
        "PV" => Ok(present_value(&Loan::of(a), a.num(1), a.num(2), a.num(3))),
        "FV" => Ok(future_value(&Loan::of(a), a.num(1), a.num(2), a.num(3))),
        "NPER" => periods(&Loan::of(a), a.num(1), a.num(2), a.num(3)),
        "RATE" => rate(a),
        "IPMT" => part_of_payment(a, true),
        "PPMT" => part_of_payment(a, false),
        "CUMIPMT" => sum_of_parts(a, true),
        "CUMPRINC" => sum_of_parts(a, false),
        "ISPMT" => interest_of_equal_principal(a),
        "NPV" => net_present_value(a),
        "SLN" => over(a.num(0) - a.num(1), a.num(2)),
        "SYD" => sum_of_years(a),
        "DB" => fixed_declining(a),
        "DDB" => double_declining(a),
        "VDB" => variable_declining(a),
        "EFFECT" => yearly_rate(a, |r, n| (1.0 + r / n).powf(n) - 1.0),
        "NOMINAL" => yearly_rate(a, |r, n| ((1.0 + r).powf(1.0 / n) - 1.0) * n),
        "PDURATION" => time_to_reach(a),
        "RRI" => rate_of_growth(a),
        "FVSCHEDULE" => with_rates(a),
        "DOLLARDE" => fraction_price(a, |part, digits, f| part * digits / f),
        "DOLLARFR" => fraction_price(a, |part, digits, f| part * f / digits),
        _ => return dists::call(name, given),
    };
    Ok(answer.map_or_else(|e| Value::Error(e.into()), Value::Number))
}

fn over(a: f64, b: f64) -> Answer {
    if b == 0.0 { Err(DIV) } else { Ok(a / b) }
}

/// The rate of a period, and whether the payments are due at its beginning (argument 5 not 0)
struct Loan {
    rate: f64,
    /// A payment at the beginning of a period counts this much more
    early: f64,
}

impl Loan {
    fn of(a: Args) -> Loan {
        let rate = a.num(0);
        Loan { rate, early: if a.num(4) != 0.0 { 1.0 + rate } else { 1.0 } }
    }

    fn growth(&self, nper: f64) -> f64 {
        (1.0 + self.rate).powf(nper)
    }
}

fn payment(l: &Loan, nper: f64, pv: f64, fv: f64) -> Answer {
    if nper == 0.0 {
        return Err(DIV);
    }
    if l.rate == 0.0 {
        return Ok(-(pv + fv) / nper);
    }
    let k = l.growth(nper);
    Ok(-(pv * k + fv) * l.rate / (l.early * (k - 1.0)))
}

fn present_value(l: &Loan, nper: f64, pmt: f64, fv: f64) -> f64 {
    if l.rate == 0.0 {
        return -(pmt * nper + fv);
    }
    let k = l.growth(nper);
    -(pmt * l.early * (k - 1.0) / l.rate + fv) / k
}

fn future_value(l: &Loan, nper: f64, pmt: f64, pv: f64) -> f64 {
    if l.rate == 0.0 {
        return -(pv + pmt * nper);
    }
    let k = l.growth(nper);
    -(pv * k + pmt * l.early * (k - 1.0) / l.rate)
}

fn periods(l: &Loan, pmt: f64, pv: f64, fv: f64) -> Answer {
    if l.rate == 0.0 {
        return over(-(pv + fv), pmt);
    }
    let due = pmt * l.early / l.rate;
    let x = (due - fv) / (pv + due);
    if x <= 0.0 { Err(NUM) } else { Ok(x.ln() / (1.0 + l.rate).ln()) }
}

/// RATE(nper, payment, present value, [future value], [due], [guess]): Newton's method from the
/// guess (10%), and halving an interval when it does not settle
fn rate(a: Args) -> Answer {
    let (nper, pmt, pv, fv) = (a.num(0), a.num(1), a.num(2), a.num(3));
    let t = if a.num(4) != 0.0 { 1.0 } else { 0.0 };
    let f = |r: f64| -> f64 {
        if r.abs() < 1e-12 {
            return pv + pmt * nper + fv;
        }
        let k = (1.0 + r).powf(nper);
        pv * k + pmt * (1.0 + r * t) * (k - 1.0) / r + fv
    };
    newton(&f, a.or(5, 0.1)).or_else(|| bisect(&f, -0.9999, 10.0)).ok_or(NUM)
}

/// A root of `f` above -1 near `guess`
fn newton(f: &impl Fn(f64) -> f64, guess: f64) -> Option<f64> {
    let mut r = guess;
    for _ in 0..100 {
        let y = f(r);
        let h = 1e-6 * r.abs().max(1e-3);
        let d = (f(r + h) - f(r - h)) / (2.0 * h);
        if d == 0.0 || !d.is_finite() {
            return None;
        }
        let next = r - y / d;
        if !next.is_finite() || next <= -1.0 {
            return None;
        }
        if (next - r).abs() <= 1e-10 * r.abs().max(1.0) {
            return Some(next);
        }
        r = next;
    }
    None
}

/// IPMT and PPMT(rate, period, nper, present value, [future value], [due])
fn part_of_payment(a: Args, interest: bool) -> Answer {
    let (rate, per, nper, pv, fv, due) = (a.num(0), a.num(1), a.num(2), a.num(3), a.num(4), a.num(5));
    let ip = ipmt_of(rate, per, nper, pv, fv, due).ok_or(NUM)?;
    let whole = pmt_of(rate, nper, pv, fv, due).ok_or(NUM)?;
    Ok(if interest { ip } else { whole - ip })
}

/// CUMIPMT and CUMPRINC(rate, nper, present value, first period, last period, due)
fn sum_of_parts(a: Args, interest: bool) -> Answer {
    let (rate, nper, pv) = (a.num(0), a.num(1), a.num(2));
    let (first, last, due) = (a.num(3), a.num(4), a.num(5));
    if rate <= 0.0 || nper <= 0.0 || pv <= 0.0 || first < 1.0 || last < first || last > nper || !(due == 0.0 || due == 1.0) {
        return Err(NUM);
    }
    let whole = pmt_of(rate, nper, pv, 0.0, due).ok_or(NUM)?;
    let mut sum = 0.0;
    for per in first as i64..=last as i64 {
        let ip = ipmt_of(rate, per as f64, nper, pv, 0.0, due).ok_or(NUM)?;
        sum += if interest { ip } else { whole - ip };
    }
    Ok(sum)
}

/// ISPMT(rate, period, nper, present value): the interest when the principal is paid back in
/// equal parts
fn interest_of_equal_principal(a: Args) -> Answer {
    Ok(a.num(3) * a.num(0) * (over(a.num(1), a.num(2))? - 1.0))
}

/// NPV(rate, amounts…): the first amount is paid at the end of the first period
fn net_present_value(a: Args) -> Answer {
    let r = a.num(0);
    if r <= -1.0 {
        return Err(NUM);
    }
    let amounts = a.0.get(1..).unwrap_or(&[]).iter().filter(|v| !v.is_empty());
    Ok(amounts.enumerate().map(|(i, v)| v.as_number() / (1.0 + r).powi(i as i32 + 1)).sum())
}

fn sum_of_years(a: Args) -> Answer {
    let (cost, salvage, life, per) = (a.num(0), a.num(1), a.num(2), a.num(3));
    if life <= 0.0 || per < 1.0 || per > life {
        return Err(NUM);
    }
    Ok((cost - salvage) * (life - per + 1.0) * 2.0 / (life * (life + 1.0)))
}

/// DB(cost, salvage, life, period, [months of the first year]). The rate has 3 decimals, as in
/// Excel
fn fixed_declining(a: Args) -> Answer {
    let (cost, salvage, life, period) = (a.num(0), a.num(1), a.num(2), a.num(3));
    let month = a.or(4, 12.0);
    if cost <= 0.0 || salvage < 0.0 || life <= 0.0 || period < 1.0 || !(1.0..=12.0).contains(&month) || period > life + 1.0 {
        return Err(NUM);
    }
    let rate = ((1.0 - (salvage / cost).powf(1.0 / life)) * 1000.0).round() / 1000.0;
    let mut total = 0.0;
    let mut now = 0.0;
    for k in 1..=period as i64 {
        now = if k == 1 {
            cost * rate * month / 12.0
        } else if k as f64 == life + 1.0 {
            (cost - total) * rate * (12.0 - month) / 12.0
        } else {
            (cost - total) * rate
        };
        total += now;
    }
    Ok(now)
}

/// DDB(cost, salvage, life, period, [factor]). The book value never falls below the salvage
fn double_declining(a: Args) -> Answer {
    let (cost, salvage, life, period) = (a.num(0), a.num(1), a.num(2), a.num(3));
    let factor = a.or(4, 2.0);
    if cost < 0.0 || salvage < 0.0 || life <= 0.0 || period < 1.0 || period > life || factor <= 0.0 {
        return Err(NUM);
    }
    let mut book = cost;
    let mut now = 0.0;
    for _ in 1..=period as i64 {
        now = (book * factor / life).min(book - salvage).max(0.0);
        book -= now;
    }
    Ok(now)
}

/// VDB(cost, salvage, life, start, end, [factor], [no switch]). It goes over to equal parts in
/// the period where they are larger, unless the last argument stops that
fn variable_declining(a: Args) -> Answer {
    let (cost, salvage, life, start, end) = (a.num(0), a.num(1), a.num(2), a.num(3), a.num(4));
    let factor = a.or(5, 2.0);
    let no_switch = a.flag(6, false);
    if cost < 0.0 || salvage < 0.0 || life <= 0.0 || start < 0.0 || end < start || end > life || factor <= 0.0 {
        return Err(NUM);
    }
    let mut book = cost;
    let mut sum = 0.0;
    for k in 0..end.ceil() as i64 {
        let left = life - k as f64;
        let declining = book * factor / life;
        let equal = if left > 0.0 { (book - salvage) / left } else { 0.0 };
        let now = if !no_switch && equal > declining { equal } else { declining };
        let now = now.min(book - salvage).max(0.0);
        // The share of this period that lies between start and end
        let part = (end.min((k + 1) as f64) - start.max(k as f64)).max(0.0);
        sum += now * part;
        book -= now;
    }
    Ok(sum)
}

/// EFFECT and NOMINAL(rate, periods of a year)
fn yearly_rate(a: Args, of: fn(f64, f64) -> f64) -> Answer {
    let (r, n) = (a.num(0), a.num(1).floor());
    if r <= 0.0 || n < 1.0 { Err(NUM) } else { Ok(of(r, n)) }
}

/// PDURATION(rate, present value, future value)
fn time_to_reach(a: Args) -> Answer {
    let (rate, pv, fv) = (a.num(0), a.num(1), a.num(2));
    if rate <= 0.0 || pv <= 0.0 || fv <= 0.0 {
        return Err(NUM);
    }
    Ok((fv.ln() - pv.ln()) / (1.0 + rate).ln())
}

/// RRI(nper, present value, future value)
fn rate_of_growth(a: Args) -> Answer {
    let (nper, pv, fv) = (a.num(0), a.num(1), a.num(2));
    if nper <= 0.0 || pv == 0.0 || fv / pv < 0.0 {
        return Err(NUM);
    }
    Ok((fv / pv).powf(1.0 / nper) - 1.0)
}

/// FVSCHEDULE(principal, rates)
fn with_rates(a: Args) -> Answer {
    a.0.get(1..).unwrap_or(&[]).iter().try_fold(a.num(0), |sum, v| match v {
        Value::Number(r) => Ok(sum * (1.0 + r)),
        Value::Empty => Ok(sum),
        _ => Err("#VALUE!"),
    })
}

/// DOLLARDE and DOLLARFR: a price such as 1.02, which is 1 and 2/16
fn fraction_price(a: Args, of: fn(f64, f64, f64) -> f64) -> Answer {
    let (x, f) = (a.num(0), a.num(1).floor());
    if f < 0.0 {
        return Err(NUM);
    }
    if f == 0.0 {
        return Err(DIV);
    }
    let digits = 10f64.powi(f.log10().ceil() as i32);
    let p = x.trunc();
    Ok(p + of(x - p, digits, f))
}

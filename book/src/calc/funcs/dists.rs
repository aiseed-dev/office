//! Functions of probability distributions and their inverses.
//!
//! Every distribution has a function that gives its answer, or `None` for an argument that is not
//! allowed (`#NUM!`). A lower tail is asked for with the plain name; `.RT`, `.2T` and the names of
//! old Excel versions differ as described beside them.

use super::args::Args;
use super::*;

/// A name that is not of this family goes on to the next one
pub(super) fn call(name: &str, given: &Given) -> Result<Value, String> {
    let a = Args(given.a);
    let answer = match name {
        "NORM.DIST" | "NORM.S.DIST" | "NORMDIST" | "NORMSDIST" => norm_dist(name, a),
        "NORM.INV" | "NORM.S.INV" | "NORMINV" | "NORMSINV" => norm_inv(name, a),
        "LOGNORM.DIST" => lognorm_dist(a),
        "LOGNORM.INV" => lognorm_inv(a),
        "EXPON.DIST" => expon_dist(a),
        "WEIBULL.DIST" | "WEIBULL" => weibull_dist(a),
        "GAMMA.DIST" | "GAMMADIST" => gamma_dist(a),
        "GAMMA.INV" | "GAMMAINV" => gamma_inv(a),
        "CHISQ.DIST" | "CHISQ.DIST.RT" | "CHIDIST" => chisq_dist(name, a),
        "CHISQ.INV" | "CHISQ.INV.RT" | "CHIINV" => chisq_inv(name, a),
        "POISSON.DIST" | "POISSON" => poisson_dist(a),
        "BINOM.DIST" | "BINOMDIST" => binom_dist(a),
        "BINOM.INV" | "CRITBINOM" => binom_inv(a),
        "BINOM.DIST.RANGE" => binom_dist_range(a),
        "NEGBINOM.DIST" | "NEGBINOMDIST" => negbinom_dist(a),
        "HYPGEOM.DIST" | "HYPGEOMDIST" => hypgeom_dist(a),
        "T.DIST" | "T.DIST.RT" | "T.DIST.2T" | "TDIST" => t_dist(name, a),
        "T.INV" | "T.INV.2T" | "TINV" => t_inv(name, a),
        "F.DIST" | "F.DIST.RT" | "FDIST" => f_dist(name, a),
        "F.INV" | "F.INV.RT" | "FINV" => f_inv(name, a),
        "BETA.DIST" | "BETADIST" => beta_dist(name, a),
        "BETA.INV" | "BETAINV" => beta_inv(a),
        "CONFIDENCE.NORM" | "CONFIDENCE" => confidence_norm(a),
        "CONFIDENCE.T" => return Ok(confidence_t(a)),
        _ => return engineering::call(name, given),
    };
    Ok(number(answer))
}

fn number(answer: Option<f64>) -> Value {
    answer.map_or_else(|| Value::Error("#NUM!".into()), Value::Number)
}

/// A probability of which an inverse exists: 0 and 1 are the ends of the distribution
fn inside(p: f64) -> bool {
    p > 0.0 && p < 1.0
}

/// The density at 0 of a distribution that rises like x^(shape - 1): there is none below 1
fn density_at_zero(shape: f64, at_one: f64) -> Option<f64> {
    if shape < 1.0 {
        None
    } else {
        Some(if shape == 1.0 { at_one } else { 0.0 })
    }
}

fn norm_dist(name: &str, a: Args) -> Option<f64> {
    let standard = name.contains("S.") || name == "NORMSDIST";
    let (mean, sd, cumulative) = if standard { (0.0, 1.0, a.cumulative(1)) } else { (a.num(1), a.num(2), a.cumulative(3)) };
    if sd <= 0.0 {
        return None;
    }
    let z = (a.num(0) - mean) / sd;
    Some(if cumulative { norm_cdf(z) } else { bell(z) / (sd * (2.0 * std::f64::consts::PI).sqrt()) })
}

fn bell(z: f64) -> f64 {
    (-z * z / 2.0).exp()
}

fn norm_inv(name: &str, a: Args) -> Option<f64> {
    let standard = name.contains("S.") || name == "NORMSINV";
    let (p, (mean, sd)) = (a.num(0), if standard { (0.0, 1.0) } else { (a.num(1), a.num(2)) });
    if !inside(p) || sd <= 0.0 {
        return None;
    }
    probit(p).map(|z| mean + sd * z)
}

fn lognorm_dist(a: Args) -> Option<f64> {
    let (x, mean, sd) = (a.num(0), a.num(1), a.num(2));
    if sd <= 0.0 || x <= 0.0 {
        return None;
    }
    let z = (x.ln() - mean) / sd;
    Some(if a.cumulative(3) { norm_cdf(z) } else { bell(z) / (x * sd * (2.0 * std::f64::consts::PI).sqrt()) })
}

fn lognorm_inv(a: Args) -> Option<f64> {
    let (p, mean, sd) = (a.num(0), a.num(1), a.num(2));
    if sd <= 0.0 || !inside(p) {
        return None;
    }
    probit(p).map(|z| (mean + sd * z).exp())
}

fn expon_dist(a: Args) -> Option<f64> {
    let (x, lambda) = (a.num(0), a.num(1));
    if x < 0.0 || lambda <= 0.0 {
        return None;
    }
    let left = (-lambda * x).exp();
    Some(if a.cumulative(2) { 1.0 - left } else { lambda * left })
}

fn weibull_dist(a: Args) -> Option<f64> {
    let (x, alpha, beta) = (a.num(0), a.num(1), a.num(2));
    if x < 0.0 || alpha <= 0.0 || beta <= 0.0 {
        return None;
    }
    let left = (-(x / beta).powf(alpha)).exp();
    Some(if a.cumulative(3) { 1.0 - left } else { alpha / beta * (x / beta).powf(alpha - 1.0) * left })
}

fn gamma_dist(a: Args) -> Option<f64> {
    let (x, alpha, beta) = (a.num(0), a.num(1), a.num(2));
    if x < 0.0 || alpha <= 0.0 || beta <= 0.0 {
        return None;
    }
    if a.cumulative(3) {
        return Some(gamma_p(alpha, x / beta));
    }
    if x == 0.0 {
        return density_at_zero(alpha, 1.0 / beta);
    }
    Some(((alpha - 1.0) * x.ln() - x / beta - ln_gamma(alpha) - alpha * beta.ln()).exp())
}

fn gamma_inv(a: Args) -> Option<f64> {
    let (p, alpha, beta) = (a.num(0), a.num(1), a.num(2));
    if !(0.0..1.0).contains(&p) || alpha <= 0.0 || beta <= 0.0 {
        return None;
    }
    invert_cdf_pos(&|x| gamma_p(alpha, x / beta), p)
}

/// CHISQ.DIST.RT and CHIDIST give the upper tail
fn chisq_dist(name: &str, a: Args) -> Option<f64> {
    let (x, df) = (a.num(0), a.num(1).floor());
    if x < 0.0 || df < 1.0 {
        return None;
    }
    let p = gamma_p(df / 2.0, x / 2.0);
    if name != "CHISQ.DIST" {
        return Some(1.0 - p);
    }
    if a.cumulative(2) {
        return Some(p);
    }
    if x == 0.0 {
        return density_at_zero(df / 2.0, 0.5);
    }
    Some(((df / 2.0 - 1.0) * x.ln() - x / 2.0 - ln_gamma(df / 2.0) - (df / 2.0) * 2f64.ln()).exp())
}

fn chisq_inv(name: &str, a: Args) -> Option<f64> {
    let (p, df) = (a.num(0), a.num(1).floor());
    let p = if name == "CHISQ.INV" { p } else { 1.0 - p };
    if !(0.0..1.0).contains(&p) || df < 1.0 {
        return None;
    }
    invert_cdf_pos(&|x| gamma_p(df / 2.0, x / 2.0), p)
}

fn poisson_dist(a: Args) -> Option<f64> {
    let (x, mean) = (a.num(0).floor(), a.num(1));
    if x < 0.0 || mean < 0.0 {
        return None;
    }
    Some(if a.cumulative(2) {
        1.0 - gamma_p(x + 1.0, mean)
    } else if mean == 0.0 {
        if x == 0.0 { 1.0 } else { 0.0 }
    } else {
        (x * mean.ln() - mean - ln_gamma(x + 1.0)).exp()
    })
}

/// The logarithm of the number of ways to choose `k` of `n`
fn ln_choose(n: f64, k: f64) -> f64 {
    ln_gamma(n + 1.0) - ln_gamma(k + 1.0) - ln_gamma(n - k + 1.0)
}

/// The probability of exactly `k` successes in `n` trials
fn binom_exactly(n: f64, k: f64, p: f64) -> f64 {
    let sure = |yes: bool| if yes { 1.0 } else { 0.0 };
    if p == 0.0 {
        return sure(k == 0.0);
    }
    if p == 1.0 {
        return sure(k == n);
    }
    (ln_choose(n, k) + k * p.ln() + (n - k) * (1.0 - p).ln()).exp()
}

fn binom_dist(a: Args) -> Option<f64> {
    let (k, n, p) = (a.num(0).floor(), a.num(1).floor(), a.num(2));
    if k < 0.0 || k > n || !(0.0..=1.0).contains(&p) {
        return None;
    }
    Some(if !a.cumulative(3) {
        binom_exactly(n, k, p)
    } else if k >= n {
        1.0
    } else {
        // P(X <= k) = I_{1-p}(n-k, k+1)
        beta_i(n - k, k + 1.0, 1.0 - p)
    })
}

/// The smallest number of successes whose cumulative probability reaches `alpha`
fn binom_inv(a: Args) -> Option<f64> {
    let (n, p, alpha) = (a.num(0).floor(), a.num(1), a.num(2));
    if n < 0.0 || !(0.0..=1.0).contains(&p) || !(0.0..=1.0).contains(&alpha) {
        return None;
    }
    let mut sum = 0.0;
    let reached = (0..=n as i64).map(|k| k as f64).find(|k| {
        sum += binom_exactly(n, *k, p);
        sum >= alpha
    });
    Some(reached.unwrap_or(n))
}

/// The probability of `s` to `s2` successes; exactly `s` without `s2`
fn binom_dist_range(a: Args) -> Option<f64> {
    let (n, p, s) = (a.num(0).floor(), a.num(1), a.num(2).floor());
    let s2 = a.or(3, s).floor();
    if n < 0.0 || !(0.0..=1.0).contains(&p) || s < 0.0 || s2 < s || s2 > n {
        return None;
    }
    Some(sum_over(s, s2, |k| binom_exactly(n, k, p)))
}

fn sum_over(from: f64, to: f64, term: impl Fn(f64) -> f64) -> f64 {
    let mut sum = 0.0;
    let mut k = from;
    while k <= to {
        sum += term(k);
        k += 1.0;
    }
    sum
}

/// The probability of `f` failures before success number `s`
fn negbinom_dist(a: Args) -> Option<f64> {
    let (f, s, p) = (a.num(0).floor(), a.num(1).floor(), a.num(2));
    if f < 0.0 || s < 1.0 || !(0.0..=1.0).contains(&p) {
        return None;
    }
    Some(if a.flag(3, false) {
        beta_i(s, f + 1.0, p)
    } else {
        (ln_gamma(f + s) - ln_gamma(f + 1.0) - ln_gamma(s) + s * p.ln() + f * (1.0 - p).ln()).exp()
    })
}

/// The probability of `k` hits in a sample of `n`, from a population of `all` with `hits` hits
fn hypgeom_dist(a: Args) -> Option<f64> {
    let (k, n, hits, all) = (a.num(0).floor(), a.num(1).floor(), a.num(2).floor(), a.num(3).floor());
    let fewest = (n + hits - all).max(0.0);
    if k < fewest || k > n.min(hits) || n < 0.0 || hits < 0.0 || all < 1.0 || n > all || hits > all {
        return None;
    }
    let exactly = |k: f64| (ln_choose(hits, k) + ln_choose(all - hits, n - k) - ln_choose(all, n)).exp();
    Some(if a.flag(4, false) { sum_over(fewest, k, exactly) } else { exactly(k) })
}

/// T.DIST.2T and TDIST take no negative x, as in Excel. TDIST has the number of tails, 1 or 2,
/// as its third argument
fn t_dist(name: &str, a: Args) -> Option<f64> {
    let (x, df) = (a.num(0), a.num(1).floor());
    if df < 1.0 {
        return None;
    }
    let upper = || 1.0 - t_cdf(x, df);
    let tails = match name {
        "T.DIST" if a.cumulative(2) => return Some(t_cdf(x, df)),
        "T.DIST" => {
            return Some(
                (ln_gamma((df + 1.0) / 2.0) - ln_gamma(df / 2.0)).exp() / (df * std::f64::consts::PI).sqrt()
                    * (1.0 + x * x / df).powf(-(df + 1.0) / 2.0),
            )
        }
        "T.DIST.RT" => return Some(upper()),
        "TDIST" => a.num(2).trunc(),
        _ => 2.0,
    };
    (x >= 0.0 && (tails == 1.0 || tails == 2.0)).then(|| tails * upper())
}

/// T.INV.2T and TINV give the point whose upper tail is half of the probability
fn t_inv(name: &str, a: Args) -> Option<f64> {
    let (p, df) = (a.num(0), a.num(1).floor());
    if !(0.0..=1.0).contains(&p) || p == 0.0 || df < 1.0 {
        return None;
    }
    let target = if name == "T.INV" { p } else { 1.0 - p / 2.0 };
    let hi = doubled_until(|hi| t_cdf(hi, df) >= target && t_cdf(-hi, df) <= target);
    bisect(&|x| t_cdf(x, df) - target, -hi, hi)
}

/// 1, 2, 4, … up to the first number that is large enough
fn doubled_until(enough: impl Fn(f64) -> bool) -> f64 {
    let mut hi = 1.0;
    for _ in 0..2000 {
        if enough(hi) {
            break;
        }
        hi *= 2.0;
    }
    hi
}

/// The lower tail of the F distribution
fn f_cdf(x: f64, d1: f64, d2: f64) -> f64 {
    beta_i(d1 / 2.0, d2 / 2.0, d1 * x / (d1 * x + d2))
}

/// F.DIST.RT and FDIST give the upper tail
fn f_dist(name: &str, a: Args) -> Option<f64> {
    let (x, d1, d2) = (a.num(0), a.num(1).floor(), a.num(2).floor());
    if x < 0.0 || d1 < 1.0 || d2 < 1.0 {
        return None;
    }
    if name != "F.DIST" {
        return Some(1.0 - f_cdf(x, d1, d2));
    }
    if a.cumulative(3) {
        return Some(f_cdf(x, d1, d2));
    }
    if x == 0.0 {
        return density_at_zero(d1 / 2.0, 1.0);
    }
    let ln_beta = ln_gamma(d1 / 2.0) + ln_gamma(d2 / 2.0) - ln_gamma((d1 + d2) / 2.0);
    Some(
        ((d1 / 2.0) * d1.ln() + (d2 / 2.0) * d2.ln() + (d1 / 2.0 - 1.0) * x.ln() - ((d1 + d2) / 2.0) * (d2 + d1 * x).ln() - ln_beta)
            .exp(),
    )
}

fn f_inv(name: &str, a: Args) -> Option<f64> {
    let (p, d1, d2) = (a.num(0), a.num(1).floor(), a.num(2).floor());
    let p = if name == "F.INV" { p } else { 1.0 - p };
    if !(0.0..1.0).contains(&p) || d1 < 1.0 || d2 < 1.0 {
        return None;
    }
    invert_cdf_pos(&|x| f_cdf(x, d1, d2), p)
}

/// BETA.DIST(x, alpha, beta, cumulative, [from], [to]). BETADIST has no "cumulative": its limits
/// come right after alpha and beta (an ods may have it as the sixth argument)
fn beta_dist(name: &str, a: Args) -> Option<f64> {
    let (x, alpha, beta) = (a.num(0), a.num(1), a.num(2));
    let (cumulative, from, to) = if name == "BETADIST" { (5, 3, 4) } else { (3, 4, 5) };
    let (from, to) = (a.or(from, 0.0), a.or(to, 1.0));
    if alpha <= 0.0 || beta <= 0.0 || to <= from || x < from || x > to {
        return None;
    }
    let t = (x - from) / (to - from);
    Some(if a.cumulative(cumulative) {
        beta_i(alpha, beta, t)
    } else {
        ((alpha - 1.0) * t.ln() + (beta - 1.0) * (1.0 - t).ln() - (ln_gamma(alpha) + ln_gamma(beta) - ln_gamma(alpha + beta))).exp()
            / (to - from)
    })
}

fn beta_inv(a: Args) -> Option<f64> {
    let (p, alpha, beta) = (a.num(0), a.num(1), a.num(2));
    let (from, to) = (a.or(3, 0.0), a.or(4, 1.0));
    if !(0.0..=1.0).contains(&p) || p == 0.0 || alpha <= 0.0 || beta <= 0.0 || to <= from {
        return None;
    }
    if p == 1.0 {
        return Some(to);
    }
    bisect(&|t| beta_i(alpha, beta, t) - p, 0.0, 1.0).map(|t| from + t * (to - from))
}

/// The arguments of the two functions for half the width of a confidence interval: alpha, the
/// standard deviation and the size of the sample
fn confidence_args(a: Args) -> Option<(f64, f64, f64)> {
    let (alpha, sd, n) = (a.num(0), a.num(1), a.num(2).floor());
    (inside(alpha) && sd > 0.0 && n >= 1.0).then_some((alpha, sd, n))
}

fn confidence_norm(a: Args) -> Option<f64> {
    let (alpha, sd, n) = confidence_args(a)?;
    probit(1.0 - alpha / 2.0).map(|z| z * sd / n.sqrt())
}

/// With one value there is no degree of freedom: #DIV/0!
fn confidence_t(a: Args) -> Value {
    let Some((alpha, sd, n)) = confidence_args(a) else { return number(None) };
    if n < 2.0 {
        return Value::Error("#DIV/0!".into());
    }
    let (df, target) = (n - 1.0, 1.0 - alpha / 2.0);
    let hi = doubled_until(|hi| t_cdf(hi, df) >= target);
    number(bisect(&|x| t_cdf(x, df) - target, 0.0, hi).map(|t| t * sd / n.sqrt()))
}

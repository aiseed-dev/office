//! **関数の library。** `SUM` から動的配列まで、名前で引いて答える。
//!
//! 日付・文字・全角半角の道具もここに置く — 使うのが関数だけだから。

use std::collections::HashSet;

use crate::{format_value, Pos, Value};

mod dates;
mod dists;
mod engineering;
mod ets;
mod everyday;
mod maths;
mod money;
mod ranges;
mod stats;
mod text;

use super::parse::*;
use super::run::*;

/// 配列数式の途中の値 — 1つの値か、2次元の並び。
pub(super) enum AVal {
    One(Value),
    Arr(Vec<Vec<Value>>),
    /// 参照の和 `(A1:B2,C3:D4)`。領域ごとの2次元の並び。
    /// 四則には使えず(要素を取ると #VALUE!)、関数の引数にだけ渡せる
    Union(Vec<Vec<Vec<Value>>>),
}

impl AVal {
    pub(super) fn dims(&self) -> (usize, usize) {
        match self {
            AVal::One(_) | AVal::Union(_) => (1, 1),
            AVal::Arr(r) => (r.len(), r.iter().map(|x| x.len()).max().unwrap_or(0)),
        }
    }
    /// 要素を取る。1行・1列の側は引き伸ばす(Excel のブロードキャストと同じ)。
    /// 引き伸ばせない外側は #N/A(Excel の配列数式と同じ答え)
    pub(super) fn at(&self, r: usize, c: usize) -> Value {
        match self {
            AVal::One(v) => v.clone(),
            // 参照の和は1つの値にも並びにもならない(Excel も #VALUE!)
            AVal::Union(_) => Value::Error("#VALUE!".into()),
            AVal::Arr(rows) => {
                let (h, w) = self.dims();
                let rr = if h == 1 { 0 } else { r };
                let cc = if w == 1 { 0 } else { c };
                if rr >= h || cc >= w {
                    Value::Error("#N/A".into())
                } else {
                    rows[rr].get(cc).cloned().unwrap_or(Value::Empty)
                }
            }
        }
    }
}

/// A number too large for a cell is #NUM!, not an infinity
pub(super) fn finite(n: f64) -> Value {
    if n.is_finite() { Value::Number(n) } else { Value::Error("#NUM!".into()) }
}

/// 要素ごとの2項演算。両方が1つの値なら普通の計算、
/// 並びが混ざれば大きい方の形に広げて1要素ずつ
pub(super) fn zip_aval(a: &AVal, b: &AVal, f: impl Fn(&Value, &Value) -> Value) -> AVal {
    if let (AVal::One(x), AVal::One(y)) = (a, b) {
        // An error on either side is the answer (`IF(A1>5, …)` with #N/A in A1)
        return AVal::One(match (x, y) {
            (e @ Value::Error(_), _) | (_, e @ Value::Error(_)) => e.clone(),
            _ => f(x, y),
        });
    }
    let (ha, wa) = a.dims();
    let (hb, wb) = b.dims();
    let (h, w) = (ha.max(hb), wa.max(wb));
    AVal::Arr(
        (0..h)
            .map(|r| {
                (0..w)
                    .map(|c| {
                        // エラーは伝播する(表計算の作法)
                        let x = a.at(r, c);
                        if let Value::Error(_) = x {
                            return x;
                        }
                        let y = b.at(r, c);
                        if let Value::Error(_) = y {
                            return y;
                        }
                        f(&x, &y)
                    })
                    .collect()
            })
            .collect(),
    )
}

/// 配列数式の評価器。文法は P と同じで、**演算が要素ごとに働く**。
/// =SEQUENCE(3)+1 のように、あふれる関数を四則・比較・& と組み合わせた
/// 式はこちらを通る(範囲もここでは並びとして扱う)
pub(super) struct AP<'a, 'b> {
    pub(super) p: &'b mut P<'a>,
}

impl AP<'_, '_> {
    pub(super) fn expr(&mut self) -> Result<AVal, String> {
        let _depth = DepthGuard::enter()?;
        let mut v = self.concat()?;
        while let Some(Tok::Cmp(op)) = self.p.peek().cloned() {
            self.p.next();
            let rhs = self.concat()?;
            v = zip_aval(&v, &rhs, |x, y| Value::Bool(cmp_values(&op, x, y)));
        }
        Ok(v)
    }

    pub(super) fn concat(&mut self) -> Result<AVal, String> {
        let mut v = self.add()?;
        while let Some(Tok::Op('&')) = self.p.peek() {
            self.p.next();
            let r = self.add()?;
            v = zip_aval(&v, &r, |x, y| Value::Text(format!("{}{}", x.display(), y.display())));
        }
        Ok(v)
    }

    pub(super) fn add(&mut self) -> Result<AVal, String> {
        let mut v = self.mul()?;
        while let Some(Tok::Op(o @ ('+' | '-'))) = self.p.peek().cloned() {
            self.p.next();
            let r = self.mul()?;
            v = zip_aval(&v, &r, |x, y| match super::parse::arith2(x, y) {
                Err(e) => e,
                Ok((x, y)) if o == '+' => Value::Number(chikai_tashizan(x, y)),
                Ok((x, y)) => Value::Number(chikai_hikizan(x, y)),
            });
        }
        Ok(v)
    }

    pub(super) fn mul(&mut self) -> Result<AVal, String> {
        let mut v = self.pow()?;
        while let Some(Tok::Op(o @ ('*' | '/'))) = self.p.peek().cloned() {
            self.p.next();
            let r = self.pow()?;
            v = zip_aval(&v, &r, |x, y| match super::parse::arith2(x, y) {
                Err(e) => e,
                Ok((_, y)) if o == '/' && y == 0.0 => Value::Error("#DIV/0!".into()),
                Ok((x, y)) => finite(if o == '*' { x * y } else { x / y }),
            });
        }
        Ok(v)
    }

    pub(super) fn pow(&mut self) -> Result<AVal, String> {
        let mut v = self.percent()?;
        while let Some(Tok::Op('^')) = self.p.peek() {
            self.p.next();
            let _depth = DepthGuard::enter()?;
            let r = self.percent()?;
            v = zip_aval(&v, &r, |x, y| match super::parse::arith2(x, y) {
                Err(e) => e,
                Ok((x, y)) => match x.powf(y) {
                    n if n.is_finite() => Value::Number(n),
                    _ => Value::Error("#NUM!".into()),
                },
            });
        }
        Ok(v)
    }

    pub(super) fn percent(&mut self) -> Result<AVal, String> {
        let mut v = self.unary()?;
        while let Some(Tok::Op('%')) = self.p.peek() {
            self.p.next();
            v = zip_aval(&v, &AVal::One(Value::Number(100.0)), |x, _| match super::parse::arith(x) {
                Err(e) => e,
                Ok(x) => Value::Number(x / 100.0),
            });
        }
        Ok(v)
    }

    pub(super) fn unary(&mut self) -> Result<AVal, String> {
        match self.p.peek().cloned() {
            Some(Tok::Op('-')) => {
                self.p.next();
                let _depth = DepthGuard::enter()?;
                let v = self.unary()?;
                Ok(zip_aval(&v, &AVal::One(Value::Number(0.0)), |x, _| match x {
                    e @ Value::Error(_) => e.clone(),
                    v => match super::parse::arith(v) {
                        Err(e) => e,
                        Ok(x) => Value::Number(-x),
                    },
                }))
            }
            Some(Tok::Op('+')) => {
                self.p.next();
                let _depth = DepthGuard::enter()?;
                self.unary()
            }
            _ => self.atom(),
        }
    }

    pub(super) fn atom(&mut self) -> Result<AVal, String> {
        if self.p.at_range() || self.p.at_whole_index() {
            return Ok(match self.p.place_values()? {
                Ok((cols, vals)) => AVal::Arr(vals.chunks(cols.max(1)).map(|r| r.to_vec()).collect()),
                Err(e) => AVal::One(e),
            });
        }
        match self.p.peek().cloned() {
            // 配列数式の中では、範囲は並びそのもの
            Some(Tok::Range(a, z)) => {
                self.p.next();
                let cols = (a.col.abs_diff(z.col) + 1) as usize;
                let vals = self.p.range_values(a, z);
                Ok(AVal::Arr(vals.chunks(cols.max(1)).map(|r| r.to_vec()).collect()))
            }
            // 串刺し集計も並びで渡す(=SUM(Sheet1:Sheet3!A1) が効く)
            Some(Tok::Sheet3(from, to, a, z)) => {
                self.p.next();
                Ok(match self.p.sheet3_ans(&from, &to, a, z) {
                    RefAns::Rect(cols, vals) => AVal::Arr(
                        vals.chunks((cols as usize).max(1)).map(|r| r.to_vec()).collect(),
                    ),
                    RefAns::Bad(v) => AVal::One(v),
                    RefAns::At(a, z) => {
                        let cols = (a.col.abs_diff(z.col) + 1) as usize;
                        let vals = self.p.range_values(a, z);
                        AVal::Arr(vals.chunks(cols.max(1)).map(|r| r.to_vec()).collect())
                    }
                })
            }
            // 構造化参照も並びで渡す(=SUM(Table1[金額]) が効く)
            Some(Tok::Table(tbl, col, this_row)) => {
                self.p.next();
                Ok(match self.p.table_values(tbl.as_deref(), &col, this_row) {
                    Some((cols, vals)) => {
                        AVal::Arr(vals.chunks(cols.max(1)).map(|r| r.to_vec()).collect())
                    }
                    None => AVal::One(Value::Error("#REF!".into())),
                })
            }
            Some(Tok::TableX(tbl, rows, first, last)) => {
                self.p.next();
                Ok(match self.p.table_area_values(tbl.as_deref(), rows, first.as_deref(), last.as_deref()) {
                    Some((cols, vals)) => {
                        AVal::Arr(vals.chunks(cols.max(1)).map(|r| r.to_vec()).collect())
                    }
                    None => AVal::One(Value::Error("#REF!".into())),
                })
            }
            // 別シートの範囲も並びで渡す(=SUM(Sheet2!A1:A5) が効く)
            Some(Tok::Sheet(name, a, z)) => {
                self.p.next();
                Ok(match self.p.sheet_ans(&name, a, z) {
                    RefAns::At(a, z) => {
                        let cols = (a.col.abs_diff(z.col) + 1) as usize;
                        let vals = self.p.range_values(a, z);
                        AVal::Arr(vals.chunks(cols.max(1)).map(|r| r.to_vec()).collect())
                    }
                    RefAns::Rect(cols, vals) => AVal::Arr(
                        vals.chunks((cols as usize).max(1)).map(|r| r.to_vec()).collect(),
                    ),
                    RefAns::Bad(v) => AVal::One(v),
                })
            }
            Some(Tok::LParen) => {
                self.p.next();
                let v = self.expr()?;
                match self.p.next() {
                    Some(Tok::RParen) => Ok(v),
                    // `(A1:B2,C3:D4)` — 括弧の中で `,` が続けば参照の和。
                    // 領域はどれも範囲でなければならない(`(1,2)` は式の誤り)
                    Some(Tok::Comma) => {
                        let mut areas = Vec::new();
                        let mut push = |v: AVal| -> Result<(), String> {
                            match v {
                                AVal::Arr(rows) => areas.push(rows),
                                AVal::Union(more) => areas.extend(more),
                                AVal::One(_) => {
                                    return Err("参照の和には範囲だけを書けます".into())
                                }
                            }
                            Ok(())
                        };
                        push(v)?;
                        loop {
                            push(self.expr()?)?;
                            match self.p.next() {
                                Some(Tok::Comma) => continue,
                                Some(Tok::RParen) => break,
                                _ => return Err("括弧が閉じていません".into()),
                            }
                        }
                        Ok(AVal::Union(areas))
                    }
                    _ => Err("括弧が閉じていません".into()),
                }
            }
            // 配列定数はそのまま並びになる(=SUM({1,2,3}) が効く)
            Some(Tok::LBrace) => {
                self.p.next();
                Ok(AVal::Arr(self.p.array_const()?))
            }
            Some(Tok::Name(n)) if self.p.t.get(self.p.i + 1) == Some(&Tok::LParen) => {
                if ARRAY_FNS.contains(&n.as_str()) {
                    // あふれる関数の呼び出し — 並びのまま持つ
                    self.p.next();
                    self.p.next();
                    let args = self.p.args()?;
                    Ok(match array_call(&n, args) {
                        Ok(rows) => AVal::Arr(rows),
                        Err(e) => AVal::One(e),
                    })
                } else if crit_arg_indices(&n, usize::MAX).is_some() {
                    // COUNTIF-family call: an array of criteria answers one value
                    // per criterion (Excel 365), so the call stays an array here
                    self.p.next();
                    self.p.next();
                    let args = self.p.args()?;
                    Ok(crit_broadcast(&n, args, self.p.date1904))
                } else if matches!(n.as_str(), "OFFSET" | "INDIRECT") {
                    self.p.next();
                    self.p.next();
                    Ok(match self.p.ref_call(&n)? {
                        RefAns::At(a, z) => {
                            let cols = (a.col.abs_diff(z.col) + 1) as usize;
                            let vals = self.p.range_values(a, z);
                            AVal::Arr(
                                vals.chunks(cols.max(1)).map(|r| r.to_vec()).collect())
                        }
                        RefAns::Rect(cols, vals) => AVal::Arr(
                            vals.chunks((cols as usize).max(1)).map(|r| r.to_vec()).collect()),
                        RefAns::Bad(v) => AVal::One(v),
                    })
                } else if let Some(which) = one_value_args(&n) {
                    // `N(A1:A3)` and `T(A1:A3)` read the first cell of a reference; an array
                    // that was calculated gives one answer per element
                    let bare = matches!(n.as_str(), "N" | "T")
                        && matches!(self.p.t.get(self.p.i + 2), Some(Tok::Range(..) | Tok::Sheet(..)))
                        && self.p.t.get(self.p.i + 3) == Some(&Tok::RParen);
                    self.p.next();
                    self.p.next();
                    let args = self.p.args()?;
                    if bare {
                        return Ok(AVal::One(call(&n, args, self.p.date1904)?));
                    }
                    call_each(&n, which, args, self.p.date1904)
                } else if matches!(n.as_str(), "ROW" | "COLUMN") {
                    self.p.next();
                    self.p.next();
                    self.p.row_numbers(&n)
                } else if n == "INDEX" {
                    self.p.next();
                    self.p.next();
                    if let Some(v) = self.p.index_one()? {
                        return Ok(AVal::One(v));
                    }
                    let args = self.p.args()?;
                    match whole_of_array(&args) {
                        Some(v) => Ok(v),
                        None => call_each(&n, &[1, 2], args, self.p.date1904),
                    }
                } else {
                    // The other functions take a range or an array as a whole and give one value
                    Ok(AVal::One(self.p.atom()?))
                }
            }
            _ => Ok(AVal::One(self.p.atom()?)),
        }
    }
}

/// 比較の中身。文字同士は文字として、それ以外は数として比べる
/// (式の比較と、範囲の要素ごとの比較が同じ規則を通る)
/// **数の比べ方。6つの記号がみな、この1本で比べます**(2026-08-22)。
///
/// 二進の小数には刻みがあり、`0.1+0.2` は `0.3` にぴたりと一致しません
/// (差は 5.55e-17)。そこを甘く見ないと、事務の式が思ったとおりに
/// 動きません。
///
/// **前は `=` と `<>` だけが甘く、`<` `>` `<=` `>=` は厳密でした。**
/// そのため `=0.1+0.2=0.3` も `=(0.1+0.2)>0.3` も真という、同時には
/// 成り立たないはずの答えが出ていました。数を比べる道を1本にして
/// 揃えます。
///
/// **甘さは相対です。** 前は `f64::EPSILON`(約 2.2e-16)を差にそのまま
/// 当てていました。これは 1 のあたりでしか意味を持たず、
///
/// * 小さい数では甘すぎる — `1e-18` と `9e-18` が等しいと答えていました
///   (9倍違います)
/// * 大きい数では厳しすぎる — `1e10` のあたりでは刻みが 2e-6 もあるのに、
///   2.2e-16 しか許しません
///
/// 大きい方に合わせて 1 刻みぶんだけ許します。両方 0 なら差も 0 なので、
/// そのまま等しくなります。
pub(super) fn cmp_num(a: f64, b: f64) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    if a.is_nan() || b.is_nan() {
        return Ordering::Equal; // 比べようがない。呼ぶ側が先に弾く
    }
    let allowance = f64::EPSILON * a.abs().max(b.abs());
    if (a - b).abs() <= allowance {
        return Ordering::Equal;
    }
    if a < b { Ordering::Less } else { Ordering::Greater }
}

/// 記号と並び順から真偽を出す。`cmp_num` と組で使います。
pub(super) fn ord_holds(op: &str, o: std::cmp::Ordering) -> bool {
    use std::cmp::Ordering::*;
    match op {
        "=" => o == Equal,
        "<>" => o != Equal,
        "<" => o == Less,
        ">" => o == Greater,
        "<=" => o != Greater,
        ">=" => o != Less,
        _ => false,
    }
}

/// How two values are ordered in a comparison (ECMA-376 18.17.2.4): numbers come before text and
/// text before logical values; text is compared without regard to case; an empty cell is 0
/// against a number, the empty text against text, FALSE against a logical value.
pub(super) fn compare_values(lhs: &Value, rhs: &Value) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    fn rank(v: &Value) -> u8 {
        match v {
            Value::Text(_) => 1,
            Value::Bool(_) => 2,
            _ => 0,
        }
    }
    fn lower(s: &str) -> impl Iterator<Item = char> + '_ {
        s.chars().flat_map(char::to_lowercase)
    }
    match (lhs, rhs) {
        (Value::Text(a), Value::Text(b)) => lower(a).cmp(lower(b)),
        (Value::Empty, Value::Text(b)) => "".cmp(b.as_str()),
        (Value::Text(a), Value::Empty) => a.as_str().cmp(""),
        (Value::Bool(a), Value::Bool(b)) => a.cmp(b),
        (Value::Empty, Value::Bool(b)) => false.cmp(b),
        (Value::Bool(a), Value::Empty) => a.cmp(&false),
        _ => match rank(lhs).cmp(&rank(rhs)) {
            Ordering::Equal => cmp_num(lhs.as_number(), rhs.as_number()),
            o => o,
        },
    }
}

pub(super) fn cmp_values(op: &str, lhs: &Value, rhs: &Value) -> bool {
    ord_holds(op, compare_values(lhs, rhs))
}

/// ワイルドカードの照合。`*` は何文字でも、`?` は1文字、`~` の次の1字は
/// そのままの字として見ます。大文字と小文字は区別しません(Excel と同じ)。
/// `whole` が true なら文字列全体が合うか、false なら先頭の一部が合えば
/// よい(SEARCH が使います)。
pub(super) fn wild_match(pat: &str, text: &str, whole: bool) -> bool {
    // No wildcard and a whole-text match: a case-insensitive comparison without allocating
    // (the criteria functions call this once per cell of a range)
    if whole && !has_wildcard(pat) {
        return pat.chars().flat_map(char::to_lowercase).eq(text.chars().flat_map(char::to_lowercase));
    }
    let p: Vec<char> = pat.to_lowercase().chars().collect();
    let t: Vec<char> = text.to_lowercase().chars().collect();
    fn go(p: &[char], t: &[char], whole: bool) -> bool {
        match p.first() {
            None => !whole || t.is_empty(),
            Some('*') => (0..=t.len()).any(|k| go(&p[1..], &t[k..], whole)),
            Some('?') => !t.is_empty() && go(&p[1..], &t[1..], whole),
            Some('~') => match p.get(1) {
                Some(c) => t.first() == Some(c) && go(&p[2..], &t[1..], whole),
                None => t.is_empty() || !whole,
            },
            Some(c) => t.first() == Some(c) && go(&p[1..], &t[1..], whole),
        }
    }
    go(&p, &t, whole)
}

/// ワイルドカードの記号(`*` `?` `~`)を含むか。
pub(super) fn has_wildcard(s: &str) -> bool {
    s.contains(['*', '?', '~'])
}

/// Ranges shorter than this are scanned; longer ones get an index for equality criteria
const RANGE_INDEX_MIN: usize = 256;

/// What is known about one shared range of cells, built on the first equality criterion
struct RangeIndex {
    /// Keeps the range alive while it is indexed, so its address stays its identity
    _keep: std::rc::Rc<Vec<Value>>,
    /// (number, row) of the cells that read as a number, ordered by number
    numbers: Option<Vec<(f64, u32)>>,
    /// Rows of the cells that read as `NaN` (they equal every number under `cmp_num`)
    nans: Vec<u32>,
    /// Rows by the lower-cased text a cell shows
    texts: Option<std::collections::HashMap<String, Vec<u32>>>,
}

thread_local! {
    static RANGE_INDEXES: std::cell::RefCell<std::collections::HashMap<usize, RangeIndex>> = Default::default();
}

/// Drops the indexes of the shared ranges (a recalculation of one sheet is over)
pub(super) fn clear_range_indexes() {
    RANGE_INDEXES.with(|m| m.borrow_mut().clear());
}

fn lower_key(s: &str) -> String {
    s.chars().flat_map(char::to_lowercase).collect()
}

/// The rows (ascending) that can match an equality criterion, from the index of `rc`; every row
/// that matches is among them, but the caller still tests each one. `None` when the criterion is
/// not a plain equality (operators, wildcards, logical values), so the whole range is scanned.
fn range_index_rows(rc: &std::rc::Rc<Vec<Value>>, cond: &Cond) -> Option<Vec<usize>> {
    enum Key {
        Num(f64),
        Text(String),
    }
    let key = match cond {
        Cond::Number(n) if n.is_finite() => Key::Num(*n),
        Cond::Text { op: "=", rest, num: None, flag: None } if !has_wildcard(rest) => Key::Text(lower_key(rest)),
        _ => return None,
    };
    let addr = std::rc::Rc::as_ptr(rc) as usize;
    RANGE_INDEXES.with(|m| {
        let mut m = m.borrow_mut();
        let ix = m.entry(addr).or_insert_with(|| RangeIndex { _keep: rc.clone(), numbers: None, nans: Vec::new(), texts: None });
        match key {
            Key::Num(n) => {
                if ix.numbers.is_none() {
                    let mut v: Vec<(f64, u32)> = Vec::new();
                    for (i, c) in rc.iter().enumerate() {
                        let x = match c {
                            Value::Number(x) => Some(*x),
                            Value::Zoned { serial, .. } => Some(*serial),
                            Value::Text(t) => t.trim().parse::<f64>().ok(),
                            _ => None,
                        };
                        match x {
                            Some(x) if x.is_nan() => ix.nans.push(i as u32),
                            Some(x) => v.push((x, i as u32)),
                            None => {}
                        }
                    }
                    v.sort_by(|a, b| a.0.total_cmp(&b.0));
                    ix.numbers = Some(v);
                }
                let v = ix.numbers.as_ref().expect("built above");
                // `cmp_num` allows a difference of one `f64::EPSILON` of the larger magnitude
                let w = 4.0 * f64::EPSILON * n.abs();
                let (lo, hi) = (n - w, n + w);
                let a = v.partition_point(|e| e.0 < lo);
                let b = v.partition_point(|e| e.0 <= hi);
                let mut rows: Vec<usize> = v[a..b].iter().map(|e| e.1 as usize).chain(ix.nans.iter().map(|r| *r as usize)).collect();
                rows.sort_unstable();
                Some(rows)
            }
            Key::Text(t) => {
                if ix.texts.is_none() {
                    let mut h: std::collections::HashMap<String, Vec<u32>> = Default::default();
                    for (i, c) in rc.iter().enumerate() {
                        let k = match c {
                            Value::Text(t) => lower_key(t),
                            other => lower_key(&other.display()),
                        };
                        h.entry(k).or_default().push(i as u32);
                    }
                    ix.texts = Some(h);
                }
                let h = ix.texts.as_ref().expect("built above");
                Some(h.get(&t).map(|r| r.iter().map(|x| *x as usize).collect()).unwrap_or_default())
            }
        }
    })
}

/// The mean, with what the rounding of the sum left out put back: the deviations of equal
/// numbers are 0, also when the numbers are large
fn mean_of(ns: &[f64]) -> f64 {
    let n = ns.len() as f64;
    let mean = ns.iter().sum::<f64>() / n;
    let missed = ns.iter().map(|x| x - mean).sum::<f64>() / n;
    if missed.is_finite() { mean + missed } else { mean }
}

/// The numbers among the cells `at` of `vals`. Text and empty cells are left out; an error in one
/// of them is the answer of the function
fn numbers_picked(vals: &[Value], at: impl Iterator<Item = usize>) -> Result<Vec<f64>, Value> {
    let mut out = Vec::new();
    for i in at {
        match &vals[i] {
            Value::Number(n) => out.push(*n),
            Value::Zoned { serial, .. } => out.push(*serial),
            e @ Value::Error(_) => return Err(e.clone()),
            _ => {}
        }
    }
    Ok(out)
}

/// A criterion of SUMIF and COUNTIF read once, so that testing the cells of a range does not
/// read it again for every cell 
pub(super) enum Cond {
    Number(f64),
    Bool(bool),
    /// The cells that hold this error
    Error(String),
    /// A criterion of text: the operator, what follows it, and what that is as a number or a
    /// logical value when it reads as one
    Text { op: &'static str, rest: String, num: Option<f64>, flag: Option<bool> },
}

impl Cond {
    pub(super) fn new(cond: &Value, date1904: bool) -> Cond {
        match cond {
            Value::Number(n) => Cond::Number(*n),
            Value::Zoned { serial, .. } => Cond::Number(*serial),
            Value::Bool(b) => Cond::Bool(*b),
            // An empty cell as the criterion is the number 0, as in Excel
            Value::Empty => Cond::Number(0.0),
            Value::Error(e) => Cond::Error(e.clone()),
            Value::Text(s) => {
                let t = s.trim();
                // **記号の長い順に見る**(">=" を ">" と読み違えない)
                let (op, rest) = [">=", "<=", "<>", ">", "<", "="]
                    .iter()
                    .find_map(|op| t.strip_prefix(op).map(|r| (*op, r.trim())))
                    .unwrap_or(("=", t));
                let flag = if rest.eq_ignore_ascii_case("true") {
                    Some(true)
                } else if rest.eq_ignore_ascii_case("false") {
                    Some(false)
                } else {
                    None
                };
                // What follows the operator is read as if it was typed into a cell: a date, a
                // percent, an amount (`">=2025/1/1"`, `"10%"`, `"1,000"`)
                let num = rest.parse::<f64>().ok().or_else(|| super::typed::interpret(rest, date1904).map(|t| t.value));
                Cond::Text { op, rest: rest.to_string(), num, flag }
            }
        }
    }

    /// A condition of DSUM and the other database functions: text without an operator matches
    /// every text that begins with it, `=text` only the text itself (ECMA-376 Part 1, 18.17.7.77)
    fn of_database(cond: &Value, date1904: bool) -> Cond {
        let mut c = Cond::new(cond, date1904);
        if let (Cond::Text { op: "=", rest, num: None, flag: None }, Value::Text(t)) = (&mut c, cond) {
            if !t.trim_start().starts_with('=') {
                rest.push('*');
            }
        }
        c
    }

    pub(super) fn matches(&self, v: &Value) -> bool {
        // セルの数。数のセルと、数として読める文字のセルだけが数です
        let cell_num = |v: &Value| -> Option<f64> {
            match v {
                Value::Number(n) => Some(*n),
                Value::Zoned { serial, .. } => Some(*serial),
                Value::Text(t) => t.trim().parse::<f64>().ok(),
                _ => None,
            }
        };
        match self {
            Cond::Number(n) => cell_num(v).is_some_and(|x| cmp_num(x, *n) == std::cmp::Ordering::Equal),
            Cond::Bool(b) => matches!(v, Value::Bool(x) if x == b),
            Cond::Error(e) => matches!(v, Value::Error(x) if x == e),
            Cond::Text { op, rest, num, flag } => {
                let op = *op;
                if let Some(n) = num {
                    // 数との比較。比べ方は式の中と同じ1本(cmp_num)。
                    // `<>` は数でないセル(文字・空)も「違う」ので数えます
                    // A text cell written like the criterion (`1-2`, `10%`) is equal to it too
                    // Text is never larger or smaller than a number (`">2"` passes over "5")
                    return match (cell_num(v), v) {
                        (_, Value::Text(_)) if matches!(op, ">" | "<" | ">=" | "<=") => false,
                        (Some(x), _) => ord_holds(op, cmp_num(x, *n)),
                        (None, Value::Text(t)) if t.eq_ignore_ascii_case(rest) => op == "=",
                        (None, _) => op == "<>",
                    };
                }
                if let Some(want) = flag {
                    let is = matches!(v, Value::Bool(x) if x == want);
                    return if op == "<>" { !is } else { is };
                }
                // A text cell is read in place (`display` would copy it for every cell of a range)
                let shown;
                let text: &str = match v {
                    Value::Text(t) => t,
                    _ => {
                        shown = v.display();
                        &shown
                    }
                };
                match op {
                    // `"="` だけ・空の条件は空のセルに合う。`"<>"` だけは空でないセル
                    "=" => wild_match(rest, text, true),
                    "<>" => !wild_match(rest, text, true),
                    // 文字の大小は文字のセルだけを見る(Excel と同じ)
                    _ => matches!(v, Value::Text(_))
                        && ord_holds(op, text.to_lowercase().cmp(&rest.to_lowercase())),
                }
            }
        }
    }
}

/// 検索の関数(VLOOKUP・MATCH・XLOOKUP)の「同じ値か」。数は数として、
/// 文字は大文字と小文字を区別せずに比べます。文字の探す値に
/// ワイルドカードがあれば、その照合をします。
pub(super) fn lookup_same(v: &Value, key: &Value, wild: bool) -> bool {
    match (v, key) {
        (Value::Number(x), Value::Number(y)) => cmp_num(*x, *y) == std::cmp::Ordering::Equal,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Text(x), Value::Text(y)) => {
            if wild && has_wildcard(y) {
                wild_match(y, x, true)
            } else {
                x.to_lowercase() == y.to_lowercase()
            }
        }
        (Value::Empty, Value::Empty) => true,
        _ => false,
    }
}

/// 検索の関数の並び順の比較。数と数、文字と文字だけを比べ、種類が違えば
/// None(近似一致では飛ばします)。文字は大文字と小文字を区別しません。
pub(super) fn lookup_cmp(v: &Value, key: &Value) -> Option<std::cmp::Ordering> {
    match (v, key) {
        (Value::Number(x), Value::Number(y)) => Some(cmp_num(*x, *y)),
        (Value::Text(x), Value::Text(y)) => Some(x.to_lowercase().cmp(&y.to_lowercase())),
        (Value::Bool(x), Value::Bool(y)) => Some(x.cmp(y)),
        _ => None,
    }
}

/// The approximate match of VLOOKUP, HLOOKUP, MATCH and LOOKUP: the position of the largest value
/// not above `key` in ascending values (`largest_le`), or of the smallest not below it in
/// descending values (MATCH with -1). Values of another type and errors are passed over.
///
/// Ascending values are halved as Excel does it: of several equal values the last is taken, and
/// a key above every value finds the last value (`MATCH(9E9,A:A)`, `LOOKUP(2,1/(A1:A9<>""),…)`).
pub(super) fn lookup_approx(hay: &[Value], key: &Value, largest_le: bool) -> Option<usize> {
    use std::cmp::Ordering::*;
    let same_type: Vec<(usize, std::cmp::Ordering)> =
        hay.iter().enumerate().filter_map(|(i, v)| lookup_cmp(v, key).map(|o| (i, o))).collect();
    // The order of Japanese text in Excel is not the order of the character codes here, so text
    // is not halved: the value itself is looked for first, then the largest one below it
    if largest_le && matches!(key, Value::Text(_)) {
        if let Some(k) = same_type.iter().position(|(_, o)| *o == Equal) {
            let run = same_type[k..].iter().take_while(|(_, o)| *o == Equal).count();
            return Some(same_type[k + run - 1].0);
        }
        let below = same_type.iter().filter(|(_, o)| *o == Less).map(|(i, _)| *i);
        return below.reduce(|b, i| if lookup_cmp(&hay[i], &hay[b]) == Some(Less) { b } else { i });
    }
    if largest_le {
        let k = same_type.partition_point(|(_, o)| *o != Greater);
        return k.checked_sub(1).map(|k| same_type[k].0);
    }
    if let Some((i, _)) = same_type.iter().find(|(_, o)| *o == Equal) {
        return Some(*i);
    }
    let k = same_type.partition_point(|(_, o)| *o != Less);
    k.checked_sub(1).map(|k| same_type[k].0)
}

/// XLOOKUP / XMATCH の探し方。一致モードは 0 = 完全一致、-1 = 完全一致か
/// 次に小さい値、1 = 完全一致か次に大きい値、2 = ワイルドカード。
/// 検索モードは 1 = 先頭から、-1 = 末尾から、2 = 二分探索(昇順に並んだ
/// 範囲)、-2 = 二分探索(降順に並んだ範囲)。
///
/// 二分探索は [`xlookup_bisect`] が受け持ちます。並びが崩れている範囲に
/// 二分探索を掛けると、Excel と同じく答えは保証されません。
pub(super) fn xlookup_find(hay: &[Value], key: &Value, mode: f64, dir: f64) -> Option<usize> {
    use std::cmp::Ordering::*;
    if dir == 2.0 || dir == -2.0 {
        return xlookup_bisect(hay, key, mode, dir > 0.0);
    }
    let back = dir < 0.0;
    let wild = mode == 2.0;
    let exact = if back {
        hay.iter().rposition(|v| lookup_same(v, key, wild))
    } else {
        hay.iter().position(|v| lookup_same(v, key, wild))
    };
    if exact.is_some() || mode == 0.0 || wild {
        return exact;
    }
    // 近似。-1 なら探す値より小さい中で最大、1 なら大きい中で最小
    let want = if mode < 0.0 { Less } else { Greater };
    let mut best: Option<usize> = None;
    let order: Vec<usize> =
        if back { (0..hay.len()).rev().collect() } else { (0..hay.len()).collect() };
    for i in order {
        if lookup_cmp(&hay[i], key) != Some(want) {
            continue;
        }
        match best {
            None => best = Some(i),
            Some(b) => {
                // 探す値に近い方(-1 なら大きい方、1 なら小さい方)を取る
                if lookup_cmp(&hay[i], &hay[b]) == Some(want.reverse()) {
                    best = Some(i);
                }
            }
        }
    }
    best
}

/// XLOOKUP / XMATCH の一致モードと検索モードの組が受けられるか。
/// 一致モードは 0・-1・1・2、検索モードは 1・-1・2・-2 だけです。
/// ワイルドカード(2)と二分探索(2・-2)は組み合わせられません
/// (Excel はこの組を #VALUE! にします)。
pub(super) fn xlookup_modes_ok(mode: f64, dir: f64) -> bool {
    let mode_ok = (-1..=2).contains(&(mode as i64)) && mode.fract() == 0.0;
    let dir_ok = matches!(dir as i64, 1 | -1 | 2 | -2) && dir.fract() == 0.0;
    mode_ok && dir_ok && !(mode == 2.0 && dir.abs() == 2.0)
}

/// 二分探索のための並び順。種類が同じなら [`lookup_cmp`] の答え、
/// 種類が違えば数 < 文字 < 論理値 < 空白 の順(Excel の並べ替えの順)。
/// 二分探索は毎回どちらへ進むかを決めなければならないので、
/// 「比べられない」を残せません。
fn bisect_cmp(v: &Value, key: &Value) -> std::cmp::Ordering {
    if let Some(o) = lookup_cmp(v, key) {
        return o;
    }
    let rank = |x: &Value| match x {
        Value::Number(_) => 0,
        Value::Text(_) => 1,
        Value::Bool(_) => 2,
        _ => 3,
    };
    rank(v).cmp(&rank(key))
}

/// XLOOKUP / XMATCH の二分探索(検索モード 2 と -2)。
/// `ascending` が true なら昇順の並び、false なら降順の並びを前提にします。
///
/// 探す値以上(降順なら以下)になる最初の位置を二分探索で求め、そこに
/// 探す値そのものがあれば完全一致です。無ければ一致モードに従って
/// 隣を答えます。**並びが崩れていれば、探す値が範囲にあっても見つから
/// ないことがあります。** これは Excel と同じで、二分探索の性質です。
pub(super) fn xlookup_bisect(hay: &[Value], key: &Value, mode: f64, ascending: bool) -> Option<usize> {
    use std::cmp::Ordering::*;
    // 並びの向きに合わせて「探す値より前にある」を決める
    let before = |v: &Value| {
        let o = bisect_cmp(v, key);
        if ascending { o == Less } else { o == Greater }
    };
    let (mut lo, mut hi) = (0usize, hay.len());
    while lo < hi {
        let mid = (lo + hi) / 2;
        if before(&hay[mid]) {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    // lo は「探す値より前」でない最初の位置
    if lo < hay.len() && lookup_cmp(&hay[lo], key) == Some(Equal) {
        return Some(lo);
    }
    if mode == 0.0 {
        return None;
    }
    // 近似。lo の1つ前は探す値より前の側、lo は探す値より後の側
    let smaller = if ascending { lo.checked_sub(1) } else { Some(lo).filter(|i| *i < hay.len()) };
    let larger = if ascending { Some(lo).filter(|i| *i < hay.len()) } else { lo.checked_sub(1) };
    let pick = if mode < 0.0 { smaller } else { larger };
    // 種類の違う値(数を探して文字に当たった等)は近似の答えにしない
    pick.filter(|i| lookup_cmp(&hay[*i], key).is_some())
}

/// 暦(y,m,d)→ 1970-01-01 からの日数(Howard Hinnant の civil_from_days の逆)。
pub(super) fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// 1970-01-01 からの日数 → 暦(y,m,d)。
pub fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Excel の日付の通し番号(1899-12-30 起点)と 1970 起点の橋。
pub(crate) const EXCEL_EPOCH_DAYS: i64 = 25569;

/// 暦の日付 → Excel の通し番号。DATE 関数と pysheet(datetime の受け口)が
/// **同じ規約を通るための一本道** — 別々に持つと必ずずれる。
pub fn date_serial(y: i64, m: i64, d: i64) -> i64 {
    days_from_civil(y, m, d) + EXCEL_EPOCH_DAYS
}

/// 起点。1904 のブック(workbookPr の date1904)は 1904-01-01 が通し番号 0 —
/// 1899-12-30 との差は 1462 日(2026-08-13、起点の解釈をエンジンに)
pub fn excel_epoch(date1904: bool) -> i64 {
    if date1904 { EXCEL_EPOCH_DAYS - 1462 } else { EXCEL_EPOCH_DAYS }
}

/// 暦の日付 → 通し番号(起点つき)。1904 のブックの境目はこちらを通す
///
/// A month or a day out of range carries over (ECMA-376 18.17.7.74): month 13 is January of the
/// next year, month 0 December of the year before, day 0 the last day of the month before
pub fn date_serial_at(y: i64, m: i64, d: i64, ep: i64) -> i64 {
    let (y, m) = (y + (m - 1).div_euclid(12), (m - 1).rem_euclid(12) + 1);
    let mut first = days_from_civil(y, m, 1) + ep;
    // The 1900 system has the fictitious 1900-02-29 (serial 60): Excel's DATE(1900,2,28) is 59 and
    // DATE(1900,2,29) is 60, while from 1900-03-01 on the serial is the plain day count (checked
    // against Excel 16.0 build 20625 on 2026-11-25). The days are counted from the first of the
    // month, so they pass through it
    if ep == EXCEL_EPOCH_DAYS && first <= 60 {
        first -= 1;
    }
    first + d - 1
}

/// [`date_serial_at`] as a value: `#NUM!` outside the dates a workbook holds
/// (serial 0 to 9999-12-31, ECMA-376 18.17.4)
fn date_value(y: i64, m: i64, d: i64, ep: i64) -> Value {
    // Far past every date, so that the count does not overflow
    if m.unsigned_abs() > 1_000_000_000 || d.unsigned_abs() > 1_000_000_000 {
        return Value::Error("#NUM!".into());
    }
    let serial = date_serial_at(y, m, d, ep);
    if serial < 0 || serial > date_serial_at(9999, 12, 31, ep) {
        return Value::Error("#NUM!".into());
    }
    Value::Number(serial as f64)
}

/// Serial number → (year, month, day), the inverse of [`date_serial_at`], with the fictitious 1900-02-29.
pub(crate) fn civil_from_serial(serial: i64, ep: i64) -> (i64, i64, i64) {
    // Excel shows serial 0 as 1900-01-00
    if ep == EXCEL_EPOCH_DAYS && serial == 0 {
        return (1900, 1, 0);
    }
    if ep == EXCEL_EPOCH_DAYS && (1..=60).contains(&serial) {
        return if serial == 60 { (1900, 2, 29) } else { civil_from_days(serial + 1 - ep) };
    }
    civil_from_days(serial - ep)
}

/// Serial number -> weekday (0 = Sunday). Serial 1 is a Sunday, as in Excel (the fictitious 1900-02-29
/// shifts the weekdays before 1900-03-01 by one day from the real calendar, so the plain count is right).
pub(crate) fn weekday0(serial: i64, ep: i64) -> i64 {
    // 1970-01-01(木)起点に直して数える
    ((serial - ep).rem_euclid(7) + 4).rem_euclid(7)
}

/// ln Γ(x)(Lanczos の近似、g=7)。統計の関数の土台 — 相対誤差は
/// 1e-13 程度で、突き合わせの基準(1e-10)に足りる
pub(super) fn ln_gamma(x: f64) -> f64 {
    const C: [f64; 9] = [
        0.999_999_999_999_809_9,
        676.520_368_121_885_1,
        -1_259.139_216_722_402_8,
        771.323_428_777_653_1,
        -176.615_029_162_140_6,
        12.507_343_278_686_905,
        -0.138_571_095_265_720_12,
        9.984_369_578_019_572e-6,
        1.505_632_735_149_311_6e-7,
    ];
    if x < 0.5 {
        // 反射律: Γ(x)Γ(1-x) = π / sin(πx)
        return (std::f64::consts::PI / (std::f64::consts::PI * x).sin()).ln()
            - ln_gamma(1.0 - x);
    }
    let x = x - 1.0;
    let mut a = C[0];
    let t = x + 7.5;
    for (i, c) in C.iter().enumerate().skip(1) {
        a += c / (x + i as f64);
    }
    0.5 * (2.0 * std::f64::consts::PI).ln() + (x + 0.5) * t.ln() - t + a.ln()
}

/// 正則化不完全ガンマ P(a, x)。x < a+1 は級数、それ以外は連分数で解く
/// (どちらも収束が速い側を使う)。カイ二乗・ポアソン・erf の土台
pub(super) fn gamma_p(a: f64, x: f64) -> f64 {
    if x <= 0.0 || a <= 0.0 {
        return if x <= 0.0 { 0.0 } else { 1.0 };
    }
    let lg = ln_gamma(a);
    if x < a + 1.0 {
        // 級数
        let mut term = 1.0 / a;
        let mut sum = term;
        let mut n = a;
        for _ in 0..500 {
            n += 1.0;
            term *= x / n;
            sum += term;
            if term.abs() < sum.abs() * 1e-16 {
                break;
            }
        }
        sum * (-x + a * x.ln() - lg).exp()
    } else {
        // 連分数(Lentz 法)で Q を出して 1 - Q
        let tiny = 1e-300;
        let mut b = x + 1.0 - a;
        let mut c = 1.0 / tiny;
        let mut d = 1.0 / b;
        let mut h = d;
        for i in 1..500 {
            let an = -(i as f64) * (i as f64 - a);
            b += 2.0;
            d = an * d + b;
            if d.abs() < tiny {
                d = tiny;
            }
            c = b + an / c;
            if c.abs() < tiny {
                c = tiny;
            }
            d = 1.0 / d;
            let del = d * c;
            h *= del;
            if (del - 1.0).abs() < 1e-16 {
                break;
            }
        }
        1.0 - (-x + a * x.ln() - lg).exp() * h
    }
}

/// 誤差関数 erf(x) = P(1/2, x²)。奇関数なので負は符号で返す
pub(super) fn erf(x: f64) -> f64 {
    let p = gamma_p(0.5, x * x);
    if x < 0.0 { -p } else { p }
}

/// 標準正規分布の下側確率 Φ(z)
pub(super) fn norm_cdf(z: f64) -> f64 {
    0.5 * (1.0 + erf(z / std::f64::consts::SQRT_2))
}

/// 正則化不完全ベータ I_x(a, b)(Lentz 法の連分数)。
/// 二項・t・F・ベータ分布の土台
pub(super) fn beta_i(a: f64, b: f64, x: f64) -> f64 {
    if x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    let bt = (ln_gamma(a + b) - ln_gamma(a) - ln_gamma(b) + a * x.ln() + b * (1.0 - x).ln())
        .exp();
    let cf = |a: f64, b: f64, x: f64| -> f64 {
        let tiny = 1e-300;
        let (qab, qap, qam) = (a + b, a + 1.0, a - 1.0);
        let mut c = 1.0;
        let mut d = 1.0 - qab * x / qap;
        if d.abs() < tiny {
            d = tiny;
        }
        d = 1.0 / d;
        let mut h = d;
        for m in 1..300 {
            let m = m as f64;
            let m2 = 2.0 * m;
            let aa = m * (b - m) * x / ((qam + m2) * (a + m2));
            d = 1.0 + aa * d;
            if d.abs() < tiny {
                d = tiny;
            }
            c = 1.0 + aa / c;
            if c.abs() < tiny {
                c = tiny;
            }
            d = 1.0 / d;
            h *= d * c;
            let aa = -(a + m) * (qab + m) * x / ((a + m2) * (qap + m2));
            d = 1.0 + aa * d;
            if d.abs() < tiny {
                d = tiny;
            }
            c = 1.0 + aa / c;
            if c.abs() < tiny {
                c = tiny;
            }
            d = 1.0 / d;
            let del = d * c;
            h *= del;
            if (del - 1.0).abs() < 1e-16 {
                break;
            }
        }
        h
    };
    if x < (a + 1.0) / (a + b + 2.0) {
        bt * cf(a, b, x) / a
    } else {
        1.0 - bt * cf(b, a, 1.0 - x) / b
    }
}

/// 累積分布の逆(分布は単調なので挟み撃ちで解ける)。
/// 上限は cdf が p を超えるまで倍々に広げる
pub(super) fn invert_cdf_pos(cdf: &dyn Fn(f64) -> f64, p: f64) -> Option<f64> {
    let mut hi = 1.0;
    for _ in 0..600 {
        if cdf(hi) >= p {
            break;
        }
        hi *= 2.0;
    }
    bisect(&|x| cdf(x) - p, 0.0, hi)
}

/// 標準正規分布の逆(確率 → z)。0 < p < 1 で呼ぶこと
pub(super) fn probit(p: f64) -> Option<f64> {
    bisect(&|z| norm_cdf(z) - p, -40.0, 40.0)
}

/// t 分布の下側確率
pub(super) fn t_cdf(x: f64, df: f64) -> f64 {
    let tail = 0.5 * beta_i(df / 2.0, 0.5, df / (df + x * x));
    if x >= 0.0 { 1.0 - tail } else { tail }
}

/// NETWORKDAYS.INTL / WORKDAY.INTL の「週末」の引数 → 曜日の表
/// (0=日曜 … 6=土曜、true = 休む日)。数(1〜7 は2日続き・11〜17 は
/// 1日だけ)と "0000011" の7文字(月曜始まり)を受ける。読めなければ None。
/// 7日全部が休みの形は受けない — 仕事日が無く、日数を数え終われない
pub(super) fn weekend_days(v: Option<&Value>) -> Option<[bool; 7]> {
    let mut w = [false; 7];
    match v {
        // Left out (also `WORKDAY.INTL(a,b,,holidays)`): 1, Saturday and Sunday
        None | Some(Value::Empty) => {
            w[0] = true;
            w[6] = true;
        }
        Some(Value::Text(s)) if s.len() == 7 && s.chars().all(|c| c == '0' || c == '1') => {
            if s.chars().all(|c| c == '1') {
                return None;
            }
            for (i, c) in s.chars().enumerate() {
                if c == '1' {
                    // 7文字は月曜始まり。表は日曜始まりなので1つずらす
                    w[(i + 1) % 7] = true;
                }
            }
        }
        Some(v) => match v.as_number() as i64 {
            // 1=土日, 2=日月, 3=月火 … 7=金土
            n @ 1..=7 => {
                let first = (n as usize + 5) % 7;
                w[first] = true;
                w[(first + 1) % 7] = true;
            }
            // 11=日曜だけ, 12=月曜だけ … 17=土曜だけ
            n @ 11..=17 => w[n as usize - 11] = true,
            _ => return None,
        },
    }
    Some(w)
}

/// RAND 用の乱数(0.0 以上 1.0 未満)。暗号用ではない(表計算の RAND も同じ)。
/// 依存を増やさず xorshift64* を自前で持つ。種は最初の呼び出し時刻
pub(super) fn rand01() -> f64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEED: AtomicU64 = AtomicU64::new(0);
    let mut x = SEED.load(Ordering::Relaxed);
    if x == 0 {
        x = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| u64::from(d.subsec_nanos()) ^ d.as_secs())
            .unwrap_or(0x9E37_79B9_7F4A_7C15)
            | 1;
    }
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    SEED.store(x, Ordering::Relaxed);
    (x >> 11) as f64 / (1u64 << 53) as f64
}

/// The serial number of today and the time of day (as a fraction of a day)
/// in the calculation's time zone ([`crate::tz::calc_zone`]: the
/// workbook's zone, or the computer's). `JO_TZ_OFF_HOURS` still overrides
/// the offset when it is set, for tests.
pub(super) fn today_serial(ep: i64) -> (f64, f64) {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let off = std::env::var("JO_TZ_OFF_HOURS")
        .ok()
        .and_then(|v| v.parse::<i64>().ok())
        .map(|h| h * 3600)
        .unwrap_or_else(|| crate::tz::offset_secs(&crate::tz::calc_zone(), secs));
    let local = secs + off;
    let days = local.div_euclid(86400);
    let frac = local.rem_euclid(86400) as f64 / 86400.0;
    ((days + ep) as f64, frac)
}

/// LENB 系の1文字の「バイト」数。全角=2、半角(ASCII と半角カナ)=1
/// (Excel の日本語ロケールと同じ数え方。実際の UTF-8 の長さではない)
pub(super) fn jchar_width(c: char) -> usize {
    if c.is_ascii() || ('\u{FF61}'..='\u{FF9F}').contains(&c) {
        1
    } else {
        2
    }
}

/// 全角カタカナ ↔ 半角カナの対応表(並びを揃えてある)
pub(super) const KANA_Z: &str = "ァィゥェォャュョッーアイウエオカキクケコサシスセソタチツテト\
                      ナニヌネノハヒフヘホマミムメモヤユヨラリルレロワヲン。「」、・";
pub(super) const KANA_H: &str = "ｧｨｩｪｫｬｭｮｯｰｱｲｳｴｵｶｷｸｹｺｻｼｽｾｿﾀﾁﾂﾃﾄﾅﾆﾇﾈﾉﾊﾋﾌﾍﾎﾏﾐﾑﾒﾓﾔﾕﾖﾗﾘﾙﾚﾛﾜｦﾝ｡｢｣､･";
/// 濁点つき(→ 半角では2文字になる)
pub(super) const DAKU_Z: &str = "ガギグゲゴザジズゼゾダヂヅデドバビブベボヴ";
pub(super) const DAKU_H: &str = "ｶｷｸｹｺｻｼｽｾｿﾀﾁﾂﾃﾄﾊﾋﾌﾍﾎｳ";
pub(super) const HANDAKU_Z: &str = "パピプペポ";
pub(super) const HANDAKU_H: &str = "ﾊﾋﾌﾍﾎ";

/// ASC — 全角を半角へ(英数記号・空白・カタカナ)
pub(super) fn asc_hankaku(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        // 全角英数記号(!〜~)は 0xFEE0 ずらすと半角
        if ('\u{FF01}'..='\u{FF5E}').contains(&c) {
            out.push(char::from_u32(c as u32 - 0xFEE0).unwrap_or(c));
        } else if c == '\u{3000}' {
            out.push(' ');
        } else if let Some(i) = DAKU_Z.chars().position(|z| z == c) {
            out.push(DAKU_H.chars().nth(i).unwrap());
            out.push('ﾞ');
        } else if let Some(i) = HANDAKU_Z.chars().position(|z| z == c) {
            out.push(HANDAKU_H.chars().nth(i).unwrap());
            out.push('ﾟ');
        } else if let Some(i) = KANA_Z.chars().position(|z| z == c) {
            out.push(KANA_H.chars().nth(i).unwrap());
        } else {
            out.push(c);
        }
    }
    out
}

/// JIS — 半角を全角へ(濁点は1文字に組む)
pub(super) fn jis_zenkaku(s: &str) -> String {
    let ch: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < ch.len() {
        let c = ch[i];
        let next = ch.get(i + 1).copied();
        // 濁点・半濁点は前の字と組んで1文字へ
        if next == Some('ﾞ') {
            if let Some(k) = DAKU_H.chars().position(|h| h == c) {
                out.push(DAKU_Z.chars().nth(k).unwrap());
                i += 2;
                continue;
            }
        }
        if next == Some('ﾟ') {
            if let Some(k) = HANDAKU_H.chars().position(|h| h == c) {
                out.push(HANDAKU_Z.chars().nth(k).unwrap());
                i += 2;
                continue;
            }
        }
        if c.is_ascii_graphic() {
            out.push(char::from_u32(c as u32 + 0xFEE0).unwrap_or(c));
        } else if c == ' ' {
            out.push('\u{3000}');
        } else if let Some(k) = KANA_H.chars().position(|h| h == c) {
            out.push(KANA_Z.chars().nth(k).unwrap());
        } else {
            out.push(c);
        }
        i += 1;
    }
    out
}

/// 元号。通し番号 → (名前, ローマ字の頭文字, 和暦の年)。明治より前は None。
/// DATESTRING と表示形式(g・e)が**同じ表**を使う
pub(crate) fn era_of(serial: i64, ep: i64) -> Option<(&'static str, &'static str, i64)> {
    let (y, _, _) = civil_from_serial(serial, ep);
    let eras: [(i64, &'static str, &'static str, i64); 5] = [
        (date_serial_at(2019, 5, 1, ep), "令和", "R", 2019),
        (date_serial_at(1989, 1, 8, ep), "平成", "H", 1989),
        (date_serial_at(1926, 12, 25, ep), "昭和", "S", 1926),
        (date_serial_at(1912, 7, 30, ep), "大正", "T", 1912),
        (date_serial_at(1868, 10, 23, ep), "明治", "M", 1868),
    ];
    for (start, name, initial, base) in eras {
        if serial >= start {
            return Some((name, initial, y - base + 1));
        }
    }
    None
}

/// 通し番号 → 和暦の文字(DATESTRING)。明治より前は西暦のまま
pub(super) fn wareki(serial: i64, ep: i64) -> String {
    let (y, m, d) = civil_from_serial(serial, ep);
    match era_of(serial, ep) {
        Some((name, _, ey)) => format!("{name}{ey:02}年{m:02}月{d:02}日"),
        None => format!("{y}年{m:02}月{d:02}日"),
    }
}

/// 閏年か。
pub(super) fn is_leap(y: i64) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

/// 2月の最終日か。
fn is_feb_end(y: i64, m: i64, d: i64) -> bool {
    m == 2 && d == if is_leap(y) { 29 } else { 28 }
}

/// 30/360 の日数。DAYS360 が使う。
///
/// 米国方式(`european` が false): 開始日が月末(2月の最終日も)なら 30 日
/// とし、終了日が 31 日なら、開始日が 30 日でないときは翌月の 1 日、
/// 30 日のときは 30 日にします。ヨーロッパ方式: 31 日はどちらも 30 日に
/// します(Excel と同じ)
pub(super) fn days360(s: i64, e: i64, ep: i64, european: bool) -> i64 {
    let (sy, sm, mut sd) = civil_from_serial(s, ep);
    let (ey, mut em, mut ed) = civil_from_serial(e, ep);
    if sd == 31 || (!european && is_feb_end(sy, sm, sd)) {
        sd = 30;
    }
    if ed == 31 {
        if !european && sd != 30 {
            ed = 1;
            em += 1;
        } else {
            ed = 30;
        }
    }
    (ey - sy) * 360 + (em - sm) * 30 + (ed - sd)
}

/// 年の何週目か(ISO 8601)。木曜を含む週がその年の第1週。
/// ISOWEEKNUM と WEEKNUM の基準 21 が使う
pub(super) fn iso_weeknum(serial: i64, ep: i64) -> i64 {
    // その週の木曜へ動かして年内通算で数える
    let dow = (weekday0(serial, ep) + 6) % 7; // 0=月曜
    let thu = serial - dow + 3;
    let (y, _, _) = civil_from_serial(thu, ep);
    (thu - date_serial_at(y, 1, 1, ep)) / 7 + 1
}

/// WEEKDAY / WEEKNUM の種類 → 週の始まりの曜日(0=日曜)。
/// 1 と 17 は日曜、2・3・11 は月曜、12〜16 は火曜〜土曜。それ以外は None
pub(super) fn week_start(kind: i64) -> Option<i64> {
    match kind {
        1 | 17 => Some(0),
        2 | 3 | 11 => Some(1),
        12..=16 => Some(kind - 10),
        _ => None,
    }
}

/// ローマ数字。`mode` は 0(正式)〜4(いちばん短い形)。Excel と同じ
/// 段階で短くします(499 → CDXCIX, LDVLIV, XDIX, VDIV, ID)
pub(super) fn roman(n: i64, mode: usize) -> String {
    const CHARS: [char; 7] = ['M', 'D', 'C', 'L', 'X', 'V', 'I'];
    const VALUES: [i64; 7] = [1000, 500, 100, 50, 10, 5, 1];
    let mut n = n;
    let mut out = String::new();
    for i in 0..=3 {
        let mut idx = 2 * i;
        let digit = n / VALUES[idx];
        if digit % 5 == 4 {
            // 4 や 9 は「小さい字を前に置く」形。短い書式ほど、前に置く字を
            // 大きい位から借りる
            let idx2 = if digit == 4 { idx - 1 } else { idx - 2 };
            let mut steps = 0;
            while steps < mode && idx < 6 {
                steps += 1;
                if VALUES[idx2] - VALUES[idx + 1] <= n {
                    idx += 1;
                } else {
                    steps = mode;
                }
            }
            out.push(CHARS[idx]);
            out.push(CHARS[idx2]);
            n = n + VALUES[idx] - VALUES[idx2];
        } else {
            if digit > 4 {
                out.push(CHARS[idx - 1]);
            }
            for _ in 0..(digit % 5) {
                out.push(CHARS[idx]);
            }
            n %= VALUES[idx];
        }
    }
    out
}

/// シート名を参照に書くときの形。英数字と `_` だけならそのまま、
/// 空白などが混じれば `'` で囲む(`'` 自体は2つ重ねる)
pub(super) fn quote_sheet_name(s: &str) -> String {
    let plain = s.chars().all(|c| c.is_alphanumeric() || c == '_')
        && !s.chars().next().is_some_and(|c| c.is_ascii_digit());
    if plain { s.to_string() } else { format!("'{}'", s.replace('\'', "''")) }
}

/// 符号の変わる区間を粗く探して挟み撃ち(IRR・RATE の反復解)。
/// 見つからなければ None(#NUM! — 黙って0を返さない)
pub(super) fn bisect(f: &dyn Fn(f64) -> f64, lo: f64, hi: f64) -> Option<f64> {
    let steps = 400;
    let mut px = lo;
    let mut py = f(lo);
    for i in 1..=steps {
        let x = lo + (hi - lo) * f64::from(i) / f64::from(steps);
        let y = f(x);
        if px.is_finite() && py.is_finite() && y.is_finite() && py * y <= 0.0 {
            let (mut a, mut b, mut fa) = (px, x, py);
            for _ in 0..200 {
                let m = (a + b) / 2.0;
                let fm = f(m);
                if fa * fm <= 0.0 {
                    b = m;
                } else {
                    a = m;
                    fa = fm;
                }
            }
            return Some((a + b) / 2.0);
        }
        px = x;
        py = y;
    }
    None
}

/// BIN2DEC 系の読み。10桁までの2の補数(最上位が立っていれば負)
pub(super) fn radix_parse(s: &str, base: i64) -> Option<i64> {
    let t = s.trim();
    if t.is_empty() {
        return Some(0);
    }
    if t.len() > 10 {
        return None;
    }
    let mut v: i64 = 0;
    for c in t.chars() {
        let d = c.to_digit(36)? as i64;
        if d >= base {
            return None;
        }
        v = v * base + d;
    }
    let full = base.pow(10);
    Some(if v >= full / 2 { v - full } else { v })
}

/// BIN2DEC 系の書き。負は10桁の2の補数(桁数の指定は無視 — Excel と同じ)。
/// 正で桁数を指定したら 0 で埋める。収まらなければ None(#NUM!)
pub(super) fn radix_show(v: i64, base: i64, places: Option<f64>) -> Option<String> {
    let full = base.pow(10);
    if v < -full / 2 || v >= full / 2 {
        return None;
    }
    let digits = b"0123456789ABCDEF";
    let mut u = if v < 0 { v + full } else { v };
    let mut s = Vec::new();
    loop {
        s.push(digits[(u % base) as usize]);
        u /= base;
        if u == 0 {
            break;
        }
    }
    if v >= 0 {
        if let Some(p) = places {
            let p = p as usize;
            if p > 10 || s.len() > p {
                return None;
            }
            while s.len() < p {
                s.push(b'0');
            }
        }
    }
    s.reverse();
    Some(String::from_utf8(s).expect("ASCII の桁だけ"))
}

/// 複素数の文字列 "3+4i" を (実部, 虚部, 記号) に読む。
/// "i"・"-i"・"4i"・"3" の形も受ける。読めなければ None(#NUM!)
pub(super) fn cplx_parse(s: &str) -> Option<(f64, f64, char)> {
    let t = s.trim();
    if t.is_empty() {
        return Some((0.0, 0.0, 'i'));
    }
    let last = t.chars().last()?;
    if last != 'i' && last != 'j' {
        return t.parse::<f64>().ok().map(|re| (re, 0.0, 'i'));
    }
    let body = &t[..t.len() - 1];
    // 実部と虚部の切れ目 = 先頭以外の +/-(指数の e の直後は除く)
    let ch: Vec<char> = body.chars().collect();
    let mut split = None;
    for k in (1..ch.len()).rev() {
        if (ch[k] == '+' || ch[k] == '-') && !matches!(ch[k - 1], 'e' | 'E') {
            split = Some(k);
            break;
        }
    }
    let (re_s, im_s) = match split {
        Some(k) => (ch[..k].iter().collect::<String>(), ch[k..].iter().collect::<String>()),
        None => (String::new(), body.to_string()),
    };
    let im = match im_s.as_str() {
        "" | "+" => 1.0,
        "-" => -1.0,
        x => x.parse::<f64>().ok()?,
    };
    let re = if re_s.is_empty() { 0.0 } else { re_s.parse::<f64>().ok()? };
    Some((re, im, last))
}

/// 複素数を "3+4i" の形の文字列にする(虚部 ±1 は "+i"・"-i")
pub(super) fn cplx_show(re: f64, im: f64, unit: char) -> String {
    let num = |x: f64| Value::Number(x).display();
    if im == 0.0 {
        return num(re);
    }
    let im_part = if im == 1.0 {
        format!("+{unit}")
    } else if im == -1.0 {
        format!("-{unit}")
    } else if im > 0.0 {
        format!("+{}{unit}", num(im))
    } else {
        format!("{}{unit}", num(im))
    };
    if re == 0.0 {
        im_part.trim_start_matches('+').to_string()
    } else {
        format!("{}{}", num(re), im_part)
    }
}

/// CONVERT の単位表: (単位の記号, 分類, 基準単位への倍率, 接頭辞を受けるか)。
/// 倍率は LibreOffice(ODFF)の定数に合わせる — 答えの正が本家の計算値のため
pub(super) const CONVERT_UNITS: &[(&str, &str, f64, bool)] = &[
    // 質量(基準 g)
    ("g", "mass", 1.0, true),
    ("sg", "mass", 14593.9029372064, false),
    // 1 lbm = 453.59237 g(国際ポンドの定義値)。Excel もこの値を返す
    // (2026-09-08、Excel に打たせて 0.45359237 kg。前の値は 8 桁目から違っていた)
    ("lbm", "mass", 453.59237, false),
    ("u", "mass", 1.6605402e-24, true),
    ("ozm", "mass", 28.349515207973, false),
    ("grain", "mass", 0.06479891, false),
    ("cwt", "mass", 45359.230974881148, false),
    ("shweight", "mass", 45359.230974881148, false),
    ("uk_cwt", "mass", 50802.34544, false),
    ("lcwt", "mass", 50802.34544, false),
    ("hweight", "mass", 50802.34544, false),
    ("uk_ton", "mass", 1016046.9088, false),
    ("LTON", "mass", 1016046.9088, false),
    ("stone", "mass", 6350.29233648336, false),
    ("ton", "mass", 907184.619497623, false),
    ("brton", "mass", 1016046.9088, false),
    // 長さ(基準 m)
    ("m", "length", 1.0, true),
    ("mi", "length", 1609.344, false),
    ("Nmi", "length", 1852.0, false),
    ("in", "length", 0.0254, false),
    ("ft", "length", 0.3048, false),
    ("yd", "length", 0.9144, false),
    ("ang", "length", 1e-10, true),
    ("Pica", "length", 0.00035277777777778, false),
    ("Picapt", "length", 0.0254 / 72.0, false),
    ("picapt", "length", 0.0254 / 72.0, false),
    ("pica", "length", 0.0254 / 6.0, false),
    ("survey_mi", "length", 6336.0 / 3.937, false),
    ("pc", "length", 3.0856775814671915e16, true),
    ("ly", "length", 9.46073047258080e15, true),
    ("ell", "length", 1.143, false),
    ("parsec", "length", 3.0856775814671915e16, true),
    ("lightyear", "length", 9.46073047258080e15, true),
    // 時間(基準 sec)
    ("sec", "time", 1.0, true),
    ("s", "time", 1.0, true),
    ("mn", "time", 60.0, false),
    ("min", "time", 60.0, false),
    ("hr", "time", 3600.0, false),
    ("day", "time", 86400.0, false),
    ("d", "time", 86400.0, false),
    ("yr", "time", 31557600.0, false),
    // 圧力(基準 Pa)
    ("Pa", "pressure", 1.0, true),
    ("p", "pressure", 1.0, true),
    ("atm", "pressure", 101325.0, true),
    ("at", "pressure", 101325.0, true),
    ("mmHg", "pressure", 133.322, true),
    ("Torr", "pressure", 133.32236842105263, false),
    ("psi", "pressure", 6894.757293168362, false),
    // 力(基準 N)
    ("N", "force", 1.0, true),
    ("dyn", "force", 1e-5, true),
    ("dy", "force", 1e-5, true),
    ("lbf", "force", 4.4482216152605, false),
    ("pond", "force", 0.00980665, true),
    // エネルギー(基準 J)
    ("J", "energy", 1.0, true),
    ("e", "energy", 1e-7, true),
    ("c", "energy", 4.184, true),
    ("cal", "energy", 4.1868, true),
    ("eV", "energy", 1.60217733e-19, true),
    ("ev", "energy", 1.60217733e-19, true),
    ("HPh", "energy", 2684519.5368856, false),
    ("hh", "energy", 2684519.5368856, false),
    ("Wh", "energy", 3600.0, true),
    ("wh", "energy", 3600.0, true),
    ("flb", "energy", 1.3558179483314004, false),
    ("BTU", "energy", 1055.05585262, false),
    ("btu", "energy", 1055.05585262, false),
    // 仕事率(基準 W)
    ("W", "power", 1.0, true),
    ("w", "power", 1.0, true),
    ("HP", "power", 745.6998715822702, false),
    ("h", "power", 745.6998715822702, false),
    ("PS", "power", 735.49875, false),
    // Speed (base m/s)
    ("m/s", "speed", 1.0, true),
    ("m/sec", "speed", 1.0, true),
    ("m/h", "speed", 1.0 / 3600.0, true),
    ("m/hr", "speed", 1.0 / 3600.0, true),
    ("mph", "speed", 0.44704, false),
    ("kn", "speed", 1852.0 / 3600.0, false),
    ("admkn", "speed", 1853.184 / 3600.0, false),
    // Information (base bit)
    ("bit", "information", 1.0, true),
    ("byte", "information", 8.0, true),
    // 磁力(基準 T)
    ("T", "magnetism", 1.0, true),
    ("ga", "magnetism", 1e-4, true),
    // 体積(基準 l)
    ("l", "volume", 1.0, true),
    ("L", "volume", 1.0, true),
    ("lt", "volume", 1.0, true),
    ("tsp", "volume", 0.004928921593750, false),
    ("tbs", "volume", 0.014786764781250, false),
    ("oz", "volume", 0.029573529562500, false),
    ("cup", "volume", 0.236588236500, false),
    ("pt", "volume", 0.473176473000, false),
    ("us_pt", "volume", 0.473176473000, false),
    ("uk_pt", "volume", 0.568261250, false),
    ("qt", "volume", 0.946352946000, false),
    ("gal", "volume", 3.785411784000, false),
    ("us_gal", "volume", 3.785411784000, false),
    ("uk_qt", "volume", 1.1365225, false),
    ("uk_gal", "volume", 4.54609, false),
    ("tspm", "volume", 0.005, false),
    ("barrel", "volume", 158.987294928, false),
    ("bushel", "volume", 35.23907016688, false),
    ("regton", "volume", 2831.6846592, false),
    ("GRT", "volume", 2831.6846592, false),
    ("MTON", "volume", 1132.67386368, false),
    // Area (base m2)
    ("ha", "area", 10_000.0, false),
    ("ar", "area", 100.0, true),
    ("uk_acre", "area", 4046.8564224, false),
    ("us_acre", "area", 4046.0 + 13_525_426.0 / 15_499_969.0, false),
    ("Morgen", "area", 2500.0, false),
];

/// Units of length that also make an area and a volume (`ft2` or `ft^2`, `ft3` or `ft^3`)
const POWER_UNITS: &[(&str, f64)] = &[
    ("m", 1.0),
    ("mi", 1609.344),
    ("Nmi", 1852.0),
    ("in", 0.0254),
    ("ft", 0.3048),
    ("yd", 0.9144),
    ("ang", 1e-10),
    ("Pica", 0.0254 / 72.0),
    ("Picapt", 0.0254 / 72.0),
    ("picapt", 0.0254 / 72.0),
    ("pica", 0.0254 / 6.0),
    ("ly", 9.460_730_472_580_8e15),
];

/// CONVERT の接頭辞(記号, 倍率)
pub(super) const CONVERT_PREFIXES: &[(&str, f64)] = &[
    ("Y", 1e24), ("Z", 1e21), ("E", 1e18), ("P", 1e15), ("T", 1e12),
    ("G", 1e9), ("M", 1e6), ("k", 1e3), ("h", 1e2), ("e", 1e1),
    ("d", 1e-1), ("c", 1e-2), ("m", 1e-3), ("u", 1e-6), ("n", 1e-9),
    ("p", 1e-12), ("f", 1e-15), ("a", 1e-18), ("z", 1e-21), ("y", 1e-24),
];

/// 単位の記号 → (分類, 基準への倍率)。そのままの名前を先に引き、
/// 無ければ接頭辞つき(k+m など)を試す
pub(super) fn convert_unit(u: &str) -> Option<(&'static str, f64)> {
    if let Some((_, cat, f, _)) = CONVERT_UNITS.iter().find(|(n, _, _, _)| *n == u) {
        return Some((cat, *f));
    }
    // m2, ft^3: the unit of length to that power. A prefix counts as many times (km2 = 1e6 m2)
    let (base, power) = match (u.strip_suffix('2'), u.strip_suffix('3')) {
        (Some(b), _) => (b, 2),
        (_, Some(b)) => (b, 3),
        _ => ("", 0),
    };
    let base = base.strip_suffix('^').unwrap_or(base);
    if !base.is_empty() {
        let known = |b: &str| POWER_UNITS.iter().find(|(n, _)| *n == b).map(|(_, f)| *f);
        let len = known(base).or_else(|| {
            CONVERT_PREFIXES.iter().find_map(|(p, pf)| {
                let rest = base.strip_prefix(p).filter(|r| matches!(*r, "m" | "ang"))?;
                Some(pf * known(rest)?)
            })
        });
        // A volume is counted in litres here, 1000 to the cubic metre
        return len.map(|l| if power == 2 { ("area", l * l) } else { ("volume", l * l * l * 1000.0) });
    }
    // Bits and bytes also have the prefixes of 1024
    for (k, p) in ["ki", "Mi", "Gi", "Ti", "Pi", "Ei", "Zi", "Yi"].iter().enumerate() {
        match u.strip_prefix(p) {
            Some("bit") => return Some(("information", 1024f64.powi(k as i32 + 1))),
            Some("byte") => return Some(("information", 8.0 * 1024f64.powi(k as i32 + 1))),
            _ => {}
        }
    }
    for (p, pf) in CONVERT_PREFIXES {
        if let Some(rest) = u.strip_prefix(p) {
            if let Some((_, cat, f, pre)) =
                CONVERT_UNITS.iter().find(|(n, _, _, _)| *n == rest)
            {
                if *pre {
                    return Some((cat, pf * f));
                }
            }
        }
    }
    None
}

/// 定期支払額(PMT の中身)。type は 0=期末払い・1=期首払い。
/// IPMT・PPMT・CUMIPMT・CUMPRINC が同じ式を通るための一本道
pub(super) fn pmt_of(rate: f64, nper: f64, pv: f64, fv: f64, typ: f64) -> Option<f64> {
    if nper == 0.0 {
        return None;
    }
    Some(if rate == 0.0 {
        -(pv + fv) / nper
    } else {
        let k = (1.0 + rate).powf(nper);
        -(pv * k + fv) * rate / ((k - 1.0) * (1.0 + rate * typ))
    })
}

/// 支払いのうち利息の分(IPMT の中身)。期首払いの1回目は利息 0
pub(super) fn ipmt_of(rate: f64, per: f64, nper: f64, pv: f64, fv: f64, typ: f64) -> Option<f64> {
    if per < 1.0 || per > nper {
        return None;
    }
    if typ == 1.0 && per == 1.0 {
        return Some(0.0);
    }
    let pmt = pmt_of(rate, nper, pv, fv, typ)?;
    if rate == 0.0 {
        return Some(0.0);
    }
    let g = (1.0 + rate).powf(per - 1.0);
    // per-1 回払ったあとの残高に、その期の利率を掛ける
    let bal = pv * g + pmt * (1.0 + rate * typ) * (g - 1.0) / rate;
    let i = -bal * rate;
    Some(if typ == 1.0 { i / (1.0 + rate) } else { i })
}

/// 関数の引数。ほとんどの関数は平らな値で足りるが、表を引く関数
/// (VLOOKUP・INDEX 等)は範囲の**形**(列数)が要る。
#[derive(Debug, Clone)]
pub(super) enum Arg {
    One(Value),
    /// A single cell as a whole argument (`A1`): a reference, so the text and logical values in
    /// it are not numbers to a function that adds up (ECMA-376 18.17.7.* SUM: "only numbers in
    /// an array or reference are counted"), unlike the same value written in the formula
    Cell(Value),
    /// (列数, 行優先の値)
    Rect(u32, Cells),
    /// 参照の和 `(A1:B2,C3:D4)`。領域ごとの (列数, 値の数) と、
    /// 全領域の値を続けて並べたもの。集計(SUM 等)は `values()` で
    /// 全領域を数え、INDEX は領域番号で1つを選ぶ。単一の範囲が要る
    /// 関数(VLOOKUP 等)には渡せない(#VALUE!)
    Union(Vec<(u32, usize)>, Vec<Value>),
}

/// The values of a range argument. A range of another sheet that many formulas read is kept
/// once and shared, so that passing it to a function does not copy every value.
#[derive(Debug, Clone)]
pub(super) enum Cells {
    Own(Vec<Value>),
    Shared(std::rc::Rc<Vec<Value>>),
}

impl std::ops::Deref for Cells {
    type Target = [Value];
    fn deref(&self) -> &[Value] {
        match self {
            Cells::Own(v) => v,
            Cells::Shared(v) => v,
        }
    }
}

impl From<Vec<Value>> for Cells {
    fn from(v: Vec<Value>) -> Cells {
        Cells::Own(v)
    }
}

impl Cells {
    pub(super) fn into_vec(self) -> Vec<Value> {
        match self {
            Cells::Own(v) => v,
            Cells::Shared(v) => (*v).clone(),
        }
    }
}

impl Arg {
    pub(super) fn values(&self) -> &[Value] {
        match self {
            Arg::One(v) | Arg::Cell(v) => std::slice::from_ref(v),
            Arg::Rect(_, vs) => vs,
            Arg::Union(_, vs) => vs,
        }
    }
    pub(super) fn first(&self) -> Value {
        self.values().first().cloned().unwrap_or(Value::Empty)
    }
    /// 参照の和から領域を1つ取り出す(番号は 1 から)。和でない引数は
    /// 番号 1 のときだけ自分自身。範囲でも和でもなければ None
    pub(super) fn area(&self, n: usize) -> Option<(u32, &[Value])> {
        match self {
            Arg::Rect(cols, vs) if n == 1 => Some((*cols, vs)),
            Arg::Union(shape, vs) => {
                let (cols, len) = *shape.get(n.checked_sub(1)?)?;
                let start: usize = shape[..n - 1].iter().map(|(_, l)| l).sum();
                Some((cols, &vs[start..start + len]))
            }
            _ => None,
        }
    }
}

/// Positions of the criteria arguments of the COUNTIF family, for a call with
/// `n` arguments (`usize::MAX` = unknown, only asks whether `name` is in the
/// family). COUNTIF/SUMIF/AVERAGEIF take one, the *IFS functions every
/// second argument (COUNTIFS from the second, the others from the third).
pub(super) fn crit_arg_indices(name: &str, n: usize) -> Option<Vec<usize>> {
    let first = match name {
        "COUNTIF" | "SUMIF" | "AVERAGEIF" => return Some(vec![1]),
        "COUNTIFS" => 1,
        "SUMIFS" | "AVERAGEIFS" | "MINIFS" | "MAXIFS" => 2,
        _ => return None,
    };
    let n = if n == usize::MAX { 0 } else { n };
    Some((first..n).step_by(2).collect())
}

/// Calls a COUNTIF-family function. When a criteria argument is a range or an
/// array (more than one value), the call is made once per element and the
/// answers keep the shape of that argument, as Excel 365 does.
fn crit_broadcast(name: &str, mut args: Vec<Arg>, date1904: bool) -> AVal {
    let idx = crit_arg_indices(name, args.len()).unwrap_or_default();
    let arrays: Vec<usize> = idx
        .into_iter()
        .filter(|&i| matches!(args.get(i), Some(Arg::Rect(..)) if args[i].values().len() > 1))
        .collect();
    let one = |v: Result<Value, String>| v.unwrap_or_else(|_| Value::Error("#VALUE!".into()));
    let Some(&lead) = arrays.first() else {
        return AVal::One(one(call(name, args, date1904)));
    };
    share(&mut args);
    let Arg::Rect(w, vals) = &args[lead] else { unreachable!() };
    let (w, n) = (*w as usize, vals.len());
    // Arrays of different sizes are not broadcast against each other
    if arrays.iter().any(|&i| args[i].values().len() != n) {
        return AVal::One(Value::Error("#VALUE!".into()));
    }
    let answers: Vec<Value> = (0..n)
        .map(|k| {
            let mut a = args.clone();
            for &i in &arrays {
                a[i] = Arg::One(args[i].values()[k].clone());
            }
            one(call(name, a, date1904))
        })
        .collect();
    AVal::Arr(answers.chunks(w.max(1)).map(|r| r.to_vec()).collect())
}

/// The arguments of a function that take one value each. An array there gives one answer per
/// element when the formula calculates with arrays: inside another function
/// (`SUMPRODUCT((MONTH(A1:A9)=5)*B1:B9)`), in an array formula and in a formula that spills.
/// An empty list means every argument; None: the function takes arrays as a whole.
pub(super) fn one_value_args(name: &str) -> Option<&'static [usize]> {
    if let Some(at) = number_args(name) {
        // The holidays of these are a list; the other functions with a list of number
        // arguments take one text beside them
        return Some(match name {
            "WORKDAY" | "NETWORKDAYS" => at,
            "WORKDAY.INTL" | "NETWORKDAYS.INTL" => &[0, 1, 2],
            _ => &[],
        });
    }
    Some(match name {
        "IF" | "IFERROR" | "IFNA" | "IFS" | "SWITCH" | "CHOOSE" | "NOT" | "ISNUMBER" | "ISTEXT" | "ISBLANK"
        | "ISERROR" | "ISERR" | "ISNA" | "ISLOGICAL" | "ISNONTEXT" | "ERROR.TYPE" | "N" | "T" | "LEN" | "LENB"
        | "UPPER" | "LOWER" | "PROPER" | "TRIM" | "CLEAN" | "VALUE" | "NUMBERVALUE" | "TEXT" | "CODE" | "UNICODE"
        | "EXACT" | "ASC" | "JIS" | "DBCS" | "CONCATENATE" | "DATEVALUE" | "TIMEVALUE" | "ADDRESS" | "BASE"
        | "DECIMAL" | "TEXTBEFORE" | "TEXTAFTER" | "BIN2DEC" | "BIN2HEX" | "BIN2OCT" | "DEC2BIN" | "DEC2HEX"
        | "DEC2OCT" | "HEX2BIN" | "HEX2DEC" | "HEX2OCT" | "OCT2BIN" | "OCT2DEC" | "OCT2HEX" | "COMPLEX" | "IMABS"
        | "IMREAL" | "IMAGINARY" | "IMARGUMENT" | "IMCONJUGATE" | "CONVERT" | "ERF" | "ERFC" | "ERF.PRECISE"
        | "ERFC.PRECISE" | "GAMMA" | "GAMMALN" | "GAMMALN.PRECISE" | "GAUSS" | "PHI" | "FISHER" | "FISHERINV"
        | "STANDARDIZE" | "NORMSDIST" | "NORM.S.DIST" | "NORMSINV" | "NORM.S.INV" | "NORMDIST" | "NORM.DIST"
        | "NORMINV" | "NORM.INV" | "LOGNORMDIST" | "LOGNORM.DIST" | "LOGINV" | "LOGNORM.INV" | "EXPONDIST"
        | "EXPON.DIST" | "WEIBULL" | "WEIBULL.DIST" | "POISSON" | "POISSON.DIST" | "BINOMDIST" | "BINOM.DIST"
        | "BINOM.DIST.RANGE" | "CRITBINOM" | "BINOM.INV" | "NEGBINOMDIST" | "NEGBINOM.DIST" | "HYPGEOMDIST"
        | "HYPGEOM.DIST" | "BETADIST" | "BETA.DIST" | "BETAINV" | "BETA.INV" | "GAMMADIST" | "GAMMA.DIST"
        | "GAMMAINV" | "GAMMA.INV" | "CHIDIST" | "CHISQ.DIST" | "CHISQ.DIST.RT" | "CHIINV" | "CHISQ.INV"
        | "CHISQ.INV.RT" | "FDIST" | "F.DIST" | "F.DIST.RT" | "FINV" | "F.INV" | "F.INV.RT" | "TDIST" | "T.DIST"
        | "T.DIST.RT" | "T.DIST.2T" | "TINV" | "T.INV" | "T.INV.2T" | "CONFIDENCE" | "CONFIDENCE.NORM"
        | "CONFIDENCE.T" => &[],
        "VLOOKUP" | "HLOOKUP" => &[0, 2, 3],
        "MATCH" | "XMATCH" | "LOOKUP" | "RANK" | "RANK.EQ" | "RANK.AVG" => &[0],
        "LARGE" | "SMALL" | "PERCENTILE" | "PERCENTILE.INC" | "PERCENTILE.EXC" | "QUARTILE" | "QUARTILE.INC"
        | "QUARTILE.EXC" | "PERCENTRANK" | "PERCENTRANK.INC" | "PERCENTRANK.EXC" => &[1],
        _ => return None,
    })
}

/// The values of the ranges become shared, so that a call per element does not copy them
fn share(args: &mut [Arg]) {
    for g in args.iter_mut() {
        if let Arg::Rect(_, v @ Cells::Own(_)) = g {
            let own = std::mem::replace(v, Cells::Own(Vec::new())).into_vec();
            *v = Cells::Shared(std::rc::Rc::new(own));
        }
    }
}

/// Calls a function once for each element of the arrays among its one-value arguments
/// ([`one_value_args`]). Rows and columns are stretched as between the sides of an operator.
fn call_each(name: &str, which: &[usize], mut args: Vec<Arg>, date1904: bool) -> Result<AVal, String> {
    let one = |i: usize| which.is_empty() || which.contains(&i);
    let size = |g: &Arg| match g {
        Arg::Rect(w, v) if v.len() > 1 => {
            let w = (*w as usize).max(1);
            Some((v.len().div_ceil(w), w))
        }
        _ => None,
    };
    // One condition or number chooses a whole argument, whose size it keeps
    let whole = match name {
        "IF" if size(args.first().unwrap_or(&Arg::One(Value::Empty))).is_none() => match args.first().map(|g| g.first()) {
            Some(Value::Error(_) | Value::Text(_)) | None => None,
            Some(v) if v.as_number() != 0.0 => Some(1),
            Some(_) => Some(2),
        },
        "CHOOSE" if args.first().is_some_and(|g| size(g).is_none()) => match args[0].first() {
            Value::Number(n) if n >= 1.0 => Some(n as usize),
            _ => None,
        },
        _ => None,
    };
    if let Some(k) = whole.filter(|&k| args.get(k).is_some_and(|g| size(g).is_some())) {
        let Arg::Rect(w, v) = args.swap_remove(k) else { unreachable!("size() saw a Rect") };
        return Ok(AVal::Arr(v.chunks((w as usize).max(1)).map(|r| r.to_vec()).collect()));
    }
    let (mut h, mut w) = (1, 1);
    for (i, g) in args.iter().enumerate() {
        if let Some((gh, gw)) = size(g).filter(|_| one(i)) {
            h = h.max(gh);
            w = w.max(gw);
        }
    }
    if h * w == 1 {
        return Ok(AVal::One(call(name, args, date1904)?));
    }
    share(&mut args);
    let mut rows = Vec::with_capacity(h);
    for r in 0..h {
        let mut row = Vec::with_capacity(w);
        for c in 0..w {
            let a = args.iter().enumerate().map(|(i, g)| match (g, size(g)) {
                (Arg::Rect(_, v), Some((gh, gw))) if one(i) => {
                    let (rr, cc) = (if gh == 1 { 0 } else { r }, if gw == 1 { 0 } else { c });
                    let x = if rr < gh && cc < gw { v.get(rr * gw + cc).cloned() } else { Some(Value::Error("#N/A".into())) };
                    Arg::Cell(x.unwrap_or(Value::Empty))
                }
                _ => g.clone(),
            });
            let v = call(name, a.collect(), date1904)?;
            // An empty cell that IF or CHOOSE takes is 0 in an array
            row.push(if v.is_empty() { Value::Number(0.0) } else { v });
        }
        rows.push(row);
    }
    Ok(AVal::Arr(rows))
}

/// `INDEX(array, 0, 2)`: a row or column number of 0 takes the whole column or row
fn whole_of_array(args: &[Arg]) -> Option<AVal> {
    let (Some(first), true) = (args.first(), args.len() >= 2) else { return None };
    if args[1..].iter().any(|g| matches!(g, Arg::Rect(_, v) if v.len() > 1)) {
        return None;
    }
    let num = |i: usize| args.get(i).map(|g| g.first());
    if num(1).iter().chain(num(2).iter()).any(|v| matches!(v, Value::Error(_) | Value::Text(_))) {
        return None;
    }
    let (w, vals) = first.area(num(3).map_or(1, |v| v.as_number() as usize))?;
    let w = (w as usize).max(1);
    let h = vals.len() / w;
    let (r, c) = (num(1)?.as_number() as usize, num(2).map(|v| v.as_number() as usize));
    let grid = |rows: std::ops::Range<usize>, cols: std::ops::Range<usize>| {
        AVal::Arr(rows.map(|r| cols.clone().map(|c| vals[r * w + c].clone()).collect()).collect())
    };
    match (r, c) {
        (0, Some(0)) => Some(grid(0..h, 0..w)),
        (0, Some(c)) if c <= w && h > 1 => Some(grid(0..h, c - 1..c)),
        (r, Some(0)) if r >= 1 && r <= h && w > 1 => Some(grid(r - 1..r, 0..w)),
        (r, None) if r >= 1 && r <= h && h > 1 && w > 1 => Some(grid(r - 1..r, 0..w)),
        _ => None,
    }
}

/// The numbers a function that adds up takes from its arguments. A range, an array and a cell
/// give their numbers and nothing else; a value written in the formula gives a number, TRUE or
/// FALSE (1 or 0) or text that reads as a number, and any other text is `#VALUE!`.
fn agg_numbers(args: &[Arg]) -> Result<Vec<f64>, Value> {
    let mut out = Vec::new();
    for g in args {
        match g {
            Arg::One(v) => match v {
                Value::Empty => {}
                Value::Number(n) => out.push(*n),
                Value::Bool(b) => out.push(*b as i32 as f64),
                Value::Zoned { serial, .. } => out.push(*serial),
                Value::Text(t) => match t.trim().parse::<f64>() {
                    Ok(n) => out.push(n),
                    Err(_) => return Err(Value::Error("#VALUE!".into())),
                },
                Value::Error(_) => {}
            },
            g => out.extend(g.values().iter().filter_map(|v| match v {
                Value::Number(n) => Some(*n),
                Value::Zoned { serial, .. } => Some(*serial),
                _ => None,
            })),
        }
    }
    Ok(out)
}

/// Which arguments of a function are one number each. None: the function is not in the table.
/// An empty list means every argument.
fn number_args(name: &str) -> Option<&'static [usize]> {
    Some(match name {
        "ABS" | "INT" | "SIGN" | "ROUND" | "ROUNDUP" | "ROUNDDOWN" | "TRUNC" | "MROUND" | "EVEN" | "ODD" | "MOD"
        | "QUOTIENT" | "POWER" | "SQRT" | "SQRTPI" | "EXP" | "LN" | "LOG" | "LOG10" | "CEILING" | "FLOOR"
        | "CEILING.MATH" | "FLOOR.MATH" | "CEILING.PRECISE" | "FLOOR.PRECISE" | "ISO.CEILING" | "FACT"
        | "FACTDOUBLE" | "COMBIN" | "COMBINA" | "PERMUT" | "PERMUTATIONA" | "RANDBETWEEN" | "ISEVEN" | "ISODD"
        | "SIN" | "COS" | "TAN" | "ASIN" | "ACOS" | "ATAN" | "ATAN2" | "SINH" | "COSH" | "TANH" | "ASINH"
        | "ACOSH" | "ATANH" | "COT" | "COTH" | "ACOT" | "ACOTH" | "SEC" | "SECH" | "CSC" | "CSCH" | "DEGREES"
        | "RADIANS" | "DATE" | "TIME" | "YEAR" | "MONTH" | "DAY" | "HOUR" | "MINUTE" | "SECOND" | "WEEKDAY"
        | "WEEKNUM" | "ISOWEEKNUM" | "EDATE" | "EOMONTH" | "DAYS" | "YEARFRAC" | "DATESTRING" | "SLN" | "SYD"
        | "DB" | "DDB" | "VDB" | "EFFECT" | "NOMINAL" | "PDURATION" | "RRI" | "PMT" | "PV" | "FV" | "NPER"
        | "RATE" | "IPMT" | "PPMT" | "CUMIPMT" | "CUMPRINC" | "ISPMT" | "DOLLARDE" | "DOLLARFR" | "CHAR"
        | "UNICHAR" | "BITAND" | "BITOR" | "BITXOR" | "BITLSHIFT" | "BITRSHIFT" | "DELTA" | "GESTEP" | "ROMAN" => &[],
        "DATEDIF" | "DAYS360" | "WORKDAY" | "WORKDAY.INTL" | "NETWORKDAYS" | "NETWORKDAYS.INTL" | "FIXED" | "YEN"
        | "DOLLAR" => &[0, 1],
        "LEFT" | "RIGHT" | "LEFTB" | "RIGHTB" | "REPT" => &[1],
        "MID" | "MIDB" | "REPLACE" | "REPLACEB" => &[1, 2],
        "FIND" | "SEARCH" | "FINDB" | "SEARCHB" => &[2],
        "SUBSTITUTE" => &[3],
        _ => return None,
    })
}

/// Text given where a function wants a number is read as a person would type it (`"2026/1/5"`,
/// `"13:30"`, `"1,234"`), and text that is no number is `#VALUE!`; it must not count as 0. An
/// empty cell is the number 0: dropped from the list, it would move the arguments behind it.
fn read_number_args(name: &str, args: &mut [Arg], date1904: bool) -> Result<(), Value> {
    let Some(at) = number_args(name) else { return Ok(()) };
    for (i, g) in args.iter_mut().enumerate() {
        if !at.is_empty() && !at.contains(&i) {
            continue;
        }
        let from_cell = matches!(g, Arg::Cell(_));
        let (Arg::One(v) | Arg::Cell(v)) = g else { continue };
        match v {
            Value::Empty if i == 0 || from_cell => *v = Value::Number(0.0),
            Value::Text(t) => match super::parse::typed_number(t, date1904) {
                Some(n) => *v = Value::Number(n),
                None => return Err(Value::Error("#VALUE!".into())),
            },
            _ => {}
        }
    }
    Ok(())
}

/// The logical values AND, OR, XOR and NOT take. Text and empty cells in a reference are left
/// out; text written in the formula must be TRUE or FALSE. No logical value at all is `#VALUE!`.
fn logicals(args: &[Arg]) -> Result<Vec<bool>, Value> {
    let bad = || Value::Error("#VALUE!".into());
    let mut out = Vec::new();
    for g in args {
        let written = matches!(g, Arg::One(_));
        for v in g.values() {
            match v {
                Value::Bool(b) => out.push(*b),
                Value::Text(t) if written => out.push(logical_text(t).ok_or_else(bad)?),
                Value::Empty if written => out.push(false),
                Value::Text(_) | Value::Empty => {}
                Value::Error(_) => return Err(v.clone()),
                v => out.push(v.as_number() != 0.0),
            }
        }
    }
    if out.is_empty() { Err(bad()) } else { Ok(out) }
}

fn logical_text(t: &str) -> Option<bool> {
    match t.trim() {
        t if t.eq_ignore_ascii_case("TRUE") => Some(true),
        t if t.eq_ignore_ascii_case("FALSE") => Some(false),
        _ => None,
    }
}

pub(super) fn call(name: &str, args: Vec<Arg>, date1904: bool) -> Result<Value, String> {
    Ok(match call_function(name, args, date1904)? {
        Value::Number(n) => finite(n),
        v => v,
    })
}

fn call_function(name: &str, mut args: Vec<Arg>, date1904: bool) -> Result<Value, String> {
    if let Some(e) = args.iter().filter(|g| !matches!(g, Arg::Rect(..) | Arg::Union(..))).map(|g| g.first()).find(|v| matches!(v, Value::Error(_))) {
        if number_args(name).is_some() {
            return Ok(e);
        }
    }
    if let Err(e) = read_number_args(name, &mut args, date1904) {
        return Ok(e);
    }
    // 表を引く関数は形が要るので、平らにする前に受ける
    match name {
        "VLOOKUP" | "HLOOKUP" => return ranges::vlookup(name, &args),
        "INDEX" => return ranges::index(&args),
        "MATCH" => return ranges::match_in(&args),
        "XMATCH" => return ranges::xmatch(&args),
        // データベース関数(D 系)。DSUM(表, 列, 条件表)。
        // **条件表は「見出し + 条件の行」**という Excel の作法そのまま
        "DSUM" | "DAVERAGE" | "DCOUNT" | "DMAX" | "DMIN" | "DGET" | "DCOUNTA" | "DPRODUCT"
        | "DSTDEV" | "DSTDEVP" | "DVAR" | "DVARP" => return ranges::dsum(name, &args, date1904),
        "XLOOKUP" => return ranges::xlookup(&args),
        "COUNTIFS" | "SUMIFS" | "AVERAGEIFS" | "MINIFS" | "MAXIFS" => return ranges::countifs(name, &args, date1904),
        "SUMIF" | "AVERAGEIF" => return ranges::sumif(name, &args, date1904),
        "SUMPRODUCT" => return ranges::sumproduct(&args),
        "LARGE" | "SMALL" => return ranges::large(name, &args),
        "PERCENTILE" | "PERCENTILE.INC" | "QUARTILE" | "QUARTILE.INC" => return ranges::percentile(name, &args),
        "PERCENTILE.EXC" | "QUARTILE.EXC" => return ranges::percentile_exc(name, &args),
        "PERCENTRANK" | "PERCENTRANK.INC" | "PERCENTRANK.EXC" => return ranges::percentrank(name, &args),
        "TRIMMEAN" => return ranges::trimmean(&args),
        "CORREL" | "PEARSON" | "RSQ" | "STEYX" | "COVARIANCE.P" | "COVARIANCE.S"
        | "SLOPE" | "INTERCEPT" | "FORECAST" | "FORECAST.LINEAR" => return ranges::correl(name, &args),
        "RANK" | "RANK.EQ" | "RANK.AVG" => return ranges::rank(name, &args),
        "IRR" => return ranges::irr(&args),
        "LOOKUP" => return ranges::lookup(&args),
        "SUBTOTAL" | "AGGREGATE" => return ranges::subtotal(name, &mut args, date1904),
        "ARRAYTOTEXT" => return ranges::arraytotext(&args),
        "MIRR" => return ranges::mirr(&args),
        "XNPV" | "XIRR" => return ranges::xnpv(name, &args),
        "SUMX2MY2" | "SUMX2PY2" | "SUMXMY2" => return ranges::sumx2my2(name, &args),
        "MDETERM" => return ranges::mdeterm(&args),
        _ => {}
    }
    let mut a: Vec<Value> = args.iter().flat_map(|g| g.values().iter().cloned()).collect();
    // Functions that read the clock read a moment with a zone in that zone's
    // clock time (docs/design/time-zone.ja.adoc)
    if matches!(
        name,
        "YEAR" | "MONTH" | "DAY" | "WEEKDAY" | "WEEKNUM" | "ISOWEEKNUM" | "HOUR" | "MINUTE"
            | "SECOND" | "TEXT" | "INT" | "TRUNC"
    ) {
        for v in a.iter_mut() {
            if matches!(v, Value::Zoned { .. }) {
                *v = Value::Number(v.local_serial());
            }
        }
    }
    // 引数にエラーがあればそれを返す(黙って0として数えない)。
    // ただしエラーを受けて働く関数(IFERROR・ISERROR・ISBLANK・IF)と、
    // 選ばなかった枝のエラーを踏んではいけない関数(IFS・SWITCH・CHOOSE)は素通しする
    if !matches!(
        name,
        "IFERROR" | "ISERROR" | "ISBLANK" | "IF" | "IFS" | "SWITCH" | "CHOOSE"
            | "ISNUMBER" | "ISTEXT" // エラーは数でも文字でもない → FALSE と答える
            | "IFNA" | "ISNA" | "ISERR" | "ISLOGICAL" | "ISNONTEXT" | "TYPE" | "N" | "T"
            | "ERROR.TYPE" // エラーの種類を数で答える関数 — エラーが材料
            | "COUNT" | "COUNTA" | "COUNTBLANK" | "COUNTIF" | "AREAS" // an error is one more cell
    ) {
        if let Some(e) = a.iter().find(|v| matches!(v, Value::Error(_))) {
            return Ok(e.clone());
        }
    }
    // The functions that add up or take statistics of what they are given count numbers only
    // in a range or an array (text and logical values there are left out), and a value written
    // in the formula as a number, a logical value or text that reads as a number
    let is_agg = matches!(
        name,
        "SUM" | "AVERAGE" | "MIN" | "MAX" | "PRODUCT" | "MEDIAN" | "MODE" | "MODE.SNGL" | "STDEV" | "STDEV.S"
            | "STDEVP" | "STDEV.P" | "VAR" | "VAR.S" | "VARP" | "VAR.P" | "SUMSQ" | "AVEDEV" | "DEVSQ"
            | "GEOMEAN" | "HARMEAN" | "KURT" | "SKEW" | "SKEW.P"
    );
    let agg: Vec<f64> = if is_agg {
        match agg_numbers(&args) {
            Ok(v) => v,
            Err(e) => return Ok(e),
        }
    } else {
        Vec::new()
    };
    everyday::call(name, &Given { args: &args, a: &a, agg: is_agg.then_some(&agg[..]), date1904 })
}

/// What a function is given: the arguments, and the same as one list of values
struct Given<'a> {
    args: &'a [Arg],
    a: &'a [Value],
    /// The numbers of a function that adds up or takes statistics
    agg: Option<&'a [f64]>,
    date1904: bool,
}

impl Given<'_> {
    fn nums(&self, a: &[Value]) -> Vec<f64> {
        if let Some(agg) = self.agg {
            return agg.to_vec();
        }
        a.iter().filter(|v| !v.is_empty()).map(|v| v.as_number()).collect()
    }
}

/// A name that no family has
fn other(name: &str, given: &Given) -> Result<Value, String> {
    let Given { args, a, date1904, .. } = *given;
    Ok(match name {
        "PY" => Value::Error("#PY単独".into()), // =PY(…) はセル単独でだけ使える
        // Not a built-in function: a custom function written in Rust or
        // registered from Python, if one has that name (built-ins come first
        // and cannot be replaced)
        _ => match super::gc::eval(name, args, date1904) {
            // Taken from GridCraft (calc/gc): a grid answer gives its top-left element here
            Some(super::gc::Answer::Scalar(v)) => v,
            Some(super::gc::Answer::Grid(g)) => {
                g.into_iter().next().and_then(|r| r.into_iter().next()).unwrap_or(Value::Empty)
            }
            None => match super::custom::find(name) {
                Some(f) => f.call(a, &super::custom::Ctx { date1904 }),
                None => Value::Error("#NAME?".into()),
            },
        },
    })
}

/// 行と列を入れ替える(SORT・UNIQUE の列方向が使う)
fn transpose(rows: Vec<Vec<Value>>) -> Vec<Vec<Value>> {
    let w = rows.iter().map(|r| r.len()).max().unwrap_or(0);
    (0..w)
        .map(|c| rows.iter().map(|r| r.get(c).cloned().unwrap_or(Value::Empty)).collect())
        .collect()
}

pub(super) fn array_call(name: &str, args: Vec<Arg>) -> Result<Vec<Vec<Value>>, Value> {
    let err = |s: &str| Value::Error(s.into());
    // 範囲を行ごとに割る
    let rows_of = |a: &Arg| -> Vec<Vec<Value>> {
        match a {
            Arg::One(v) | Arg::Cell(v) => vec![vec![v.clone()]],
            Arg::Rect(w, vals) => {
                let w = (*w).max(1) as usize;
                vals.chunks(w).map(|r| r.to_vec()).collect()
            }
            // 参照の和は1つの並びにならない(Excel も #VALUE!)
            Arg::Union(..) => vec![vec![Value::Error("#VALUE!".into())]],
        }
    };
    match name {
        "SEQUENCE" => {
            // SEQUENCE(行, [列], [始まり], [間隔])
            let g = |i: usize| args.get(i).map(|a| a.first().as_number());
            let rows = g(0).unwrap_or(f64::NAN);
            let cols = g(1).unwrap_or(1.0);
            let start = g(2).unwrap_or(1.0);
            let step = g(3).unwrap_or(1.0);
            if !(1.0..=200_000.0).contains(&rows)
                || !(1.0..=200_000.0).contains(&cols)
                || rows * cols > 200_000.0
            {
                return Err(err("#NUM!"));
            }
            let (rows, cols) = (rows as usize, cols as usize);
            Ok((0..rows)
                .map(|r| {
                    (0..cols)
                        .map(|c| Value::Number(start + step * (r * cols + c) as f64))
                        .collect()
                })
                .collect())
        }
        "MODE.MULT" => {
            // 最頻値を全部、縦の並びで(出た順)。どの数も1回だけなら #N/A
            let mut counts: Vec<(f64, usize)> = Vec::new();
            for v in args.iter().flat_map(|g| g.values().iter()) {
                if let Value::Number(n) = v {
                    match counts.iter_mut().find(|(x, _)| x == n) {
                        Some((_, c)) => *c += 1,
                        None => counts.push((*n, 1)),
                    }
                }
            }
            let best = counts.iter().map(|(_, c)| *c).max().unwrap_or(0);
            if best < 2 {
                return Err(err("#N/A"));
            }
            Ok(counts
                .into_iter()
                .filter(|(_, c)| *c == best)
                .map(|(n, _)| vec![Value::Number(n)])
                .collect())
        }
        "UNIQUE" => {
            // UNIQUE(範囲, [列の比較], [回数指定])。列の比較が TRUE なら列どうしを
            // 比べる。回数指定が TRUE なら 1 回だけ出る物だけを返す。
            // 文字の大小は区別しない(Excel と同じ)
            let mut rows = rows_of(args.first().ok_or(err("#VALUE!"))?);
            let by_col = args.get(1).map(|a| a.first().as_number() != 0.0).unwrap_or(false);
            let once = args.get(2).map(|a| a.first().as_number() != 0.0).unwrap_or(false);
            if by_col {
                rows = transpose(rows);
            }
            let key_of = |row: &Vec<Value>| -> String {
                row.iter().map(|v| v.display().to_lowercase()).collect::<Vec<_>>().join("\u{1}")
            };
            let mut count: std::collections::HashMap<String, usize> = Default::default();
            for row in &rows {
                *count.entry(key_of(row)).or_insert(0) += 1;
            }
            let mut seen = HashSet::new();
            let mut out = Vec::new();
            for row in rows {
                let key = key_of(&row);
                if once && count[&key] != 1 {
                    continue;
                }
                if seen.insert(key) {
                    out.push(row);
                }
            }
            if out.is_empty() {
                return Err(err("#CALC!"));
            }
            Ok(if by_col { transpose(out) } else { out })
        }
        "SORT" => {
            // SORT(範囲, [並べ替え基準の番号], [順序 1/-1], [列方向])。
            // 列方向が TRUE なら、番号は行の番号で、列を並べ替える
            let mut rows = rows_of(args.first().ok_or(err("#VALUE!"))?);
            let by_col = args.get(3).map(|a| a.first().as_number() != 0.0).unwrap_or(false);
            if by_col {
                rows = transpose(rows);
            }
            let w = rows.first().map(|r| r.len()).unwrap_or(0);
            let idx = args.get(1).map(|a| a.first().as_number() as usize).unwrap_or(1);
            let desc = args.get(2).map(|a| a.first().as_number() < 0.0).unwrap_or(false);
            if idx == 0 || idx > w {
                return Err(err("#VALUE!"));
            }
            rows.sort_by(|x, y| {
                let (a, b) = (&x[idx - 1], &y[idx - 1]);
                let o = match (a, b) {
                    (Value::Number(p), Value::Number(q)) => {
                        p.partial_cmp(q).unwrap_or(std::cmp::Ordering::Equal)
                    }
                    _ => a.display().to_lowercase().cmp(&b.display().to_lowercase()),
                };
                if desc { o.reverse() } else { o }
            });
            Ok(if by_col { transpose(rows) } else { rows })
        }
        "TEXTSPLIT" => {
            // TEXTSPLIT(文字, 列の区切り, [行の区切り], [空を飛ばす])
            // 区切りが空なら #VALUE!(黙って1個の塊を返さない)
            let s = args.first().ok_or(err("#VALUE!"))?.first().display();
            let col_d = args.get(1).map(|a| a.first().display()).unwrap_or_default();
            let row_d = args.get(2).map(|a| a.first().display()).unwrap_or_default();
            let skip_empty = args.get(3).is_some_and(|a| a.first().as_number() != 0.0);
            if col_d.is_empty() && row_d.is_empty() {
                return Err(err("#VALUE!"));
            }
            let lines: Vec<&str> = if row_d.is_empty() {
                vec![s.as_str()]
            } else {
                s.split(row_d.as_str()).collect()
            };
            let mut out: Vec<Vec<Value>> = Vec::new();
            for line in lines {
                let cells: Vec<&str> = if col_d.is_empty() {
                    vec![line]
                } else {
                    line.split(col_d.as_str()).collect()
                };
                let row: Vec<Value> = cells
                    .into_iter()
                    .filter(|c| !(skip_empty && c.is_empty()))
                    .map(|c| Value::Text(c.to_string()))
                    .collect();
                if !(skip_empty && row.is_empty()) {
                    out.push(row);
                }
            }
            if out.is_empty() {
                out.push(vec![Value::Text(String::new())]);
            }
            Ok(out)
        }
        // 拡張スピル。**縦横の向きを取り違えない**ことに注意して書く
        "SORTBY" => {
            // SORTBY(並べる範囲, 鍵の範囲, [1 昇順 / -1 降順])
            let rows = rows_of(args.first().ok_or(err("#VALUE!"))?);
            let keys: Vec<Value> = rows_of(args.get(1).ok_or(err("#VALUE!"))?)
                .into_iter()
                .map(|r| r.into_iter().next().unwrap_or(Value::Empty))
                .collect();
            if keys.len() != rows.len() {
                return Err(err("#VALUE!"));
            }
            let desc = args
                .get(2)
                .map(|g| g.first().as_number() < 0.0)
                .unwrap_or(false);
            let mut idx: Vec<usize> = (0..rows.len()).collect();
            idx.sort_by(|x, y| {
                let (p, q) = (&keys[*x], &keys[*y]);
                let o = match (p, q) {
                    (Value::Number(m), Value::Number(n)) => {
                        m.partial_cmp(n).unwrap_or(std::cmp::Ordering::Equal)
                    }
                    _ => p.display().cmp(&q.display()),
                };
                if desc { o.reverse() } else { o }
            });
            Ok(idx.into_iter().map(|i| rows[i].clone()).collect())
        }
        "RANDARRAY" => {
            // RANDARRAY([行], [列], [最小], [最大], [整数か])
            let n = |i: usize, d: f64| args.get(i).map(|g| g.first().as_number()).unwrap_or(d);
            let (h, w) = (n(0, 1.0) as i64, n(1, 1.0) as i64);
            if h < 1 || w < 1 || h * w > 200_000 {
                return Err(err("#NUM!"));
            }
            let (lo, hi) = (n(2, 0.0), n(3, 1.0));
            let whole = args.get(4).map(|g| g.first().as_number() != 0.0).unwrap_or(false);
            let mut out = Vec::new();
            for _r in 0..h {
                let mut row = Vec::new();
                for _c in 0..w {
                    let v = lo + (hi - lo) * rand01();
                    row.push(Value::Number(if whole { v.round() } else { v }));
                }
                out.push(row);
            }
            Ok(out)
        }
        "VSTACK" | "HSTACK" => {
            // 縦(VSTACK)か横(HSTACK)に積む。足りない所は空
            let mut parts: Vec<Vec<Vec<Value>>> = Vec::new();
            for g in &args {
                parts.push(rows_of(g));
            }
            if name == "VSTACK" {
                let w = parts.iter().flatten().map(|r| r.len()).max().unwrap_or(0);
                let mut out = Vec::new();
                for p in parts {
                    for mut r in p {
                        r.resize(w, Value::Empty);
                        out.push(r);
                    }
                }
                Ok(out)
            } else {
                let h = parts.iter().map(|p| p.len()).max().unwrap_or(0);
                let mut out = vec![Vec::new(); h];
                for p in parts {
                    let w = p.iter().map(|r| r.len()).max().unwrap_or(0);
                    for (i, o) in out.iter_mut().enumerate() {
                        let mut r = p.get(i).cloned().unwrap_or_default();
                        r.resize(w, Value::Empty);
                        o.extend(r);
                    }
                }
                Ok(out)
            }
        }
        "TAKE" | "DROP" => {
            // TAKE(範囲, 行数, [列数]) / DROP(同じ)。負なら後ろから
            let rows = rows_of(args.first().ok_or(err("#VALUE!"))?);
            let nr = args.get(1).map(|g| g.first().as_number() as i64).unwrap_or(0);
            let nc = args.get(2).map(|g| g.first().as_number() as i64);
            let cut = |len: usize, n: i64, take: bool| -> (usize, usize) {
                let len = len as i64;
                let n = n.clamp(-len, len);
                match (take, n >= 0) {
                    (true, true) => (0, n as usize),
                    (true, false) => ((len + n) as usize, len as usize),
                    (false, true) => (n as usize, len as usize),
                    (false, false) => (0, (len + n) as usize),
                }
            };
            let take = name == "TAKE";
            let (a0, a1) = cut(rows.len(), nr, take);
            let mut out: Vec<Vec<Value>> = rows[a0.min(rows.len())..a1.min(rows.len())].to_vec();
            if let Some(nc) = nc {
                let w = out.iter().map(|r| r.len()).max().unwrap_or(0);
                let (b0, b1) = cut(w, nc, take);
                for r in out.iter_mut() {
                    r.resize(w, Value::Empty);
                    *r = r[b0.min(w)..b1.min(w)].to_vec();
                }
            }
            if out.is_empty() {
                return Err(err("#CALC!"));
            }
            Ok(out)
        }
        "TOCOL" | "TOROW" => {
            // 並びを1列(1行)に均す。**空は飛ばす**(Excel の既定は残すが、
            // 帳票では空の行が並ぶ方が困る…ので既定は残し、2つ目の引数で飛ばす)
            let rows = rows_of(args.first().ok_or(err("#VALUE!"))?);
            let skip_empty = args.get(1).map(|g| g.first().as_number() != 0.0).unwrap_or(false);
            let flat: Vec<Value> = rows
                .into_iter()
                .flatten()
                .filter(|v| !(skip_empty && v.is_empty()))
                .collect();
            if flat.is_empty() {
                return Err(err("#CALC!"));
            }
            Ok(if name == "TOCOL" {
                flat.into_iter().map(|v| vec![v]).collect()
            } else {
                vec![flat]
            })
        }
        "TRANSPOSE" => {
            let rows = rows_of(args.first().ok_or(err("#VALUE!"))?);
            let h = rows.len();
            let w = rows.iter().map(|r| r.len()).max().unwrap_or(0);
            Ok((0..w)
                .map(|c| {
                    (0..h)
                        .map(|r| rows[r].get(c).cloned().unwrap_or(Value::Empty))
                        .collect()
                })
                .collect())
        }
        "FILTER" => {
            // FILTER(範囲, 条件の範囲, [空のとき])
            let rows = rows_of(args.first().ok_or(err("#VALUE!"))?);
            let inc: Vec<Value> =
                args.get(1).map(|a| a.values().to_vec()).unwrap_or_default();
            if inc.len() != rows.len() {
                return Err(err("#VALUE!"));
            }
            let out: Vec<Vec<Value>> = rows
                .into_iter()
                .zip(&inc)
                .filter(|(_, i)| i.as_number() != 0.0)
                .map(|(r, _)| r)
                .collect();
            if out.is_empty() {
                // 1件も無いときは第3引数(無ければ #CALC! — Excel と同じ)
                match args.get(2) {
                    Some(d) => Ok(vec![vec![d.first()]]),
                    None => Err(err("#CALC!")),
                }
            } else {
                Ok(out)
            }
        }
        // Functions taken from GridCraft (regression, MMULT ...) that answer a grid
        _ => match super::gc::eval(name, &args, false) {
            Some(super::gc::Answer::Grid(g)) => Ok(g),
            Some(super::gc::Answer::Scalar(Value::Error(e))) => Err(Value::Error(e)),
            Some(super::gc::Answer::Scalar(v)) => Ok(vec![vec![v]]),
            None => Err(err("#NAME?")),
        },
    }
}

/// **足して、打ち消し合ったら 0 にします。**
///
/// LibreOffice の `rtl::math::approxAdd` と同じです(2026-09-03 発注者
/// 「独自の判断でなくて、LibreOffice に合わせて」)。符号が違っていて、
/// 絶対値が [`chikai`] の意味で等しければ、足さずに 0 を返します。
pub(super) fn chikai_tashizan(a: f64, b: f64) -> f64 {
    if ((a < 0.0 && b > 0.0) || (b < 0.0 && a > 0.0)) && chikai(a, -b) {
        return 0.0;
    }
    a + b
}

/// **引いて、打ち消し合ったら 0 にします。**
///
/// LibreOffice の `rtl::math::approxSub` と同じです。符号が同じで、
/// [`chikai`] の意味で等しければ 0 を返します。
///
/// `=1-0.9-0.1` はこれが無いと -2.78e-17 が残ります。LibreOffice も Excel も
/// 0 を返し、`=(1-0.9-0.1)=0` は TRUE になります。
pub(super) fn chikai_hikizan(a: f64, b: f64) -> f64 {
    if ((a < 0.0 && b < 0.0) || (a > 0.0 && b > 0.0)) && chikai(a, b) {
        return 0.0;
    }
    a - b
}

/// **2つの数が、倍精度の刻みの範囲で同じか。**
///
/// LibreOffice の `rtl_math_approxEqual` を写しました。許す幅は2つあり、
/// 大きい方を使います。
///
/// * 小さい方の絶対値の 2^-48 倍(仮数の下4桁ぶん)
/// * 小さい方の10の指数での、有効数字15桁目の半分(5e-15)
///
/// **片方が 0 なら、決して等しくなりません。** 符号が違うときも同じです。
/// 整数どうしで、倍精度がどちらも正確に表せるときも等しくしません
/// (1 と 2 を近いと言わないためです)。
pub(super) fn chikai(a: f64, b: f64) -> bool {
    // 仮数の下4桁
    const E48: f64 = 1.0 / 281_474_976_710_656.0; // 2^-48
    // 有効数字15桁目の半分
    const HAN15: f64 = 5e-15;
    // 倍精度が整数を1つ残らず表せる範囲
    const SEIGO: f64 = 9_007_199_254_740_992.0; // 2^53

    if a == b {
        return true;
    }
    if a == 0.0 || b == 0.0 || a.is_sign_negative() != b.is_sign_negative() {
        return false;
    }
    let d = (a - b).abs();
    if !d.is_finite() {
        return false;
    }
    let (a, b) = (a.abs(), b.abs());
    let chiisai = a.min(b);
    let haba1 = chiisai * E48;
    let haba2 = 10f64.powi(chiisai.log10().floor() as i32) * HAN15;
    if d >= haba1.max(haba2) {
        return false;
    }
    // 正確に表せる整数どうしは、近くても別の数です
    let seisuu = |v: f64| v.fract() == 0.0 && v < SEIGO;
    !(seisuu(a) && seisuu(b))
}

//! **関数の library。** `SUM` から動的配列まで、名前で引いて答える。
//!
//! 日付・文字・全角半角の道具もここに置く — 使うのが関数だけだから。

use std::collections::HashSet;

use crate::{format_value, Pos, Value};

mod ets;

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
    // 起点(1899-12-30 か 1904-01-01)。日付の境目は全部これを通す
    let ep = excel_epoch(date1904);
    // 表を引く関数は形が要るので、平らにする前に受ける
    match name {
        "VLOOKUP" | "HLOOKUP" => {
            let key = args.first().map(|g| g.first()).unwrap_or(Value::Empty);
            let Some(Arg::Rect(cols, vals)) = args.get(1) else {
                return Ok(Value::Error("#VALUE!".into()));
            };
            let idx = args.get(2).map(|g| g.first().as_number()).unwrap_or(0.0) as usize;
            let (cols, vals) = (*cols as usize, vals);
            if cols == 0 || idx == 0 {
                return Ok(Value::Error("#VALUE!".into()));
            }
            let rows = vals.len() / cols;
            // 第4引数(検索方法)。省略か TRUE なら近似一致(昇順の並びで、
            // 探す値を超えない最大)。FALSE なら完全一致(Excel と同じ)
            let approx = args.get(3).map(|g| g.first().as_number() != 0.0).unwrap_or(true);
            // 探す並び: VLOOKUP は1列目、HLOOKUP は1行目
            let heads: Vec<Value> = if name == "VLOOKUP" {
                (0..rows).map(|r| vals[r * cols].clone()).collect()
            } else {
                vals[..cols].to_vec()
            };
            let found = if approx {
                lookup_approx(&heads, &key, true)
            } else {
                heads.iter().position(|v| lookup_same(v, &key, true))
            };
            let hit = found.and_then(|i| {
                if name == "VLOOKUP" {
                    vals.get(i * cols + (idx - 1))
                } else {
                    vals.get((idx - 1) * cols + i)
                }
            });
            // 番号が表の外なら #REF!(見つからなければ #N/A)
            return Ok(match (found, hit) {
                (_, Some(v)) if idx <= if name == "VLOOKUP" { cols } else { rows } => v.clone(),
                (Some(_), _) => Value::Error("#REF!".into()),
                _ => Value::Error("#N/A".into()),
            });
        }
        "INDEX" => {
            // INDEX(範囲, 行, [列], [領域番号])。範囲は参照の和
            // `(A1:B2,C3:D4)` でもよく、領域番号でその1つを選ぶ。
            // 番号が領域の数を超えれば #REF!(Excel と同じ答え)
            let Some(first) = args.first() else {
                return Ok(Value::Error("#VALUE!".into()));
            };
            if !matches!(first, Arg::Rect(..) | Arg::Union(..)) {
                return Ok(Value::Error("#VALUE!".into()));
            }
            let area = args.get(3).map(|g| g.first().as_number()).unwrap_or(1.0) as usize;
            let Some((cols, vals)) = first.area(area) else {
                return Ok(Value::Error("#REF!".into()));
            };
            let cols = cols as usize;
            let rows = vals.len().checked_div(cols).unwrap_or(0);
            let mut r = args.get(1).map(|g| g.first().as_number()).unwrap_or(0.0) as usize;
            let mut c = args.get(2).map(|g| g.first().as_number()).unwrap_or(1.0) as usize;
            // 1行だけの範囲で番号を1つだけ渡したら、それは列の番号(Excel と同じ)
            if rows == 1 && args.get(2).is_none() {
                c = r;
                r = 1;
            }
            // 0 or nothing takes the whole row or column, which is one cell where there is one
            if r == 0 && rows == 1 {
                r = 1;
            }
            if c == 0 && cols == 1 {
                c = 1;
            }
            if r == 0 || c == 0 {
                return Ok(Value::Error("#VALUE!".into()));
            }
            if r > rows || c > cols {
                return Ok(Value::Error("#REF!".into()));
            }
            return Ok(vals
                .get((r - 1) * cols + (c - 1))
                .cloned()
                .unwrap_or(Value::Error("#REF!".into())));
        }
        "MATCH" => {
            let key = args.first().map(|g| g.first()).unwrap_or(Value::Empty);
            let hay = args.get(1).map(|g| g.values()).unwrap_or(&[]);
            // 照合の種類。1(省略時)= 昇順の並びで探す値以下の最大、
            // 0 = 完全一致(ワイルドカードも可)、-1 = 降順の並びで探す値以上の最小
            let kind = args.get(2).map(|g| g.first().as_number()).unwrap_or(1.0);
            let hit = if kind == 0.0 {
                hay.iter().position(|v| lookup_same(v, &key, true))
            } else {
                lookup_approx(hay, &key, kind > 0.0)
            };
            return Ok(hit
                .map(|i| Value::Number((i + 1) as f64))
                .unwrap_or(Value::Error("#N/A".into())));
        }
        "XMATCH" => {
            // XMATCH(探す値, 探す範囲, [一致モード], [検索モード])
            let key = args.first().map(|g| g.first()).unwrap_or(Value::Empty);
            let hay = args.get(1).map(|g| g.values()).unwrap_or(&[]);
            let mode = args.get(2).map(|g| g.first().as_number()).unwrap_or(0.0);
            let dir = args.get(3).map(|g| g.first().as_number()).unwrap_or(1.0);
            if !xlookup_modes_ok(mode, dir) {
                return Ok(Value::Error("#VALUE!".into()));
            }
            return Ok(xlookup_find(hay, &key, mode, dir)
                .map(|i| Value::Number((i + 1) as f64))
                .unwrap_or(Value::Error("#N/A".into())));
        }
        // データベース関数(D 系)。DSUM(表, 列, 条件表)。
        // **条件表は「見出し + 条件の行」**という Excel の作法そのまま
        "DSUM" | "DAVERAGE" | "DCOUNT" | "DMAX" | "DMIN" | "DGET" | "DCOUNTA" | "DPRODUCT"
        | "DSTDEV" | "DSTDEVP" | "DVAR" | "DVARP" => {
            let Some(Arg::Rect(w, vals)) = args.first() else {
                return Ok(Value::Error("#VALUE!".into()));
            };
            let (w, vals) = (*w as usize, vals.clone());
            if w == 0 || vals.len() < w {
                return Ok(Value::Error("#VALUE!".into()));
            }
            let heads: Vec<String> = vals[..w].iter().map(|v| v.display()).collect();
            // 取り出す列: 見出しの名前でも、左から何本目でも
            let field = args.get(1).map(|g| g.first()).unwrap_or(Value::Empty);
            let label = |list: &[String], want: &str| {
                let want = want.trim().to_lowercase();
                list.iter().position(|h| h.trim().to_lowercase() == want)
            };
            // DCOUNT and DCOUNTA without a field count the records
            let records = field.is_empty() && matches!(name, "DCOUNT" | "DCOUNTA");
            let fi = match &field {
                _ if records => Some(0),
                Value::Number(n) => (*n as usize).checked_sub(1),
                v => label(&heads, &v.display()),
            };
            let Some(fi) = fi.filter(|i| *i < w) else {
                return Ok(Value::Error("#VALUE!".into()));
            };
            // 条件表: 1行目が見出し、2行目以降が条件(同じ行は AND、行どうしは OR)
            let Some(Arg::Rect(cw, cvals)) = args.get(2) else {
                return Ok(Value::Error("#VALUE!".into()));
            };
            let (cw, cvals) = (*cw as usize, cvals.clone());
            if cw == 0 || cvals.len() < cw * 2 {
                return Ok(Value::Error("#VALUE!".into()));
            }
            let cheads: Vec<String> = cvals[..cw].iter().map(|v| v.display()).collect();
            let mut hits: Vec<Value> = Vec::new();
            for row in vals[w..].chunks(w) {
                let mut any = false;
                for crow in cvals[cw..].chunks(cw) {
                    // A line without a condition takes every record (ECMA-376 Part 1, 18.17.7.77)
                    let mut all = true;
                    for (k, cond) in crow.iter().enumerate() {
                        if cond.display().trim().is_empty() {
                            continue;
                        }
                        let Some(ci) = cheads.get(k).and_then(|h| label(&heads, h)) else {
                            all = false;
                            break;
                        };
                        let cell = row.get(ci).cloned().unwrap_or(Value::Empty);
                        if !Cond::of_database(cond, date1904).matches(&cell) {
                            all = false;
                            break;
                        }
                    }
                    if all {
                        any = true;
                        break;
                    }
                }
                if any {
                    hits.push(row.get(fi).cloned().unwrap_or(Value::Empty));
                }
            }
            if records {
                return Ok(Value::Number(hits.len() as f64));
            }
            if !matches!(name, "DCOUNT" | "DCOUNTA" | "DGET") {
                if let Some(e) = hits.iter().find(|v| matches!(v, Value::Error(_))) {
                    return Ok(e.clone());
                }
            }
            let nums: Vec<f64> = hits.iter().filter(|v| matches!(v, Value::Number(_) | Value::Zoned { .. })).map(|v| v.as_number()).collect();
            return Ok(match name {
                "DSUM" => Value::Number(nums.iter().sum()),
                "DAVERAGE" => {
                    if nums.is_empty() {
                        Value::Error("#DIV/0!".into())
                    } else {
                        Value::Number(nums.iter().sum::<f64>() / nums.len() as f64)
                    }
                }
                "DCOUNT" => Value::Number(nums.len() as f64),
                "DCOUNTA" => {
                    Value::Number(hits.iter().filter(|v| !v.is_empty()).count() as f64)
                }
                "DPRODUCT" if nums.is_empty() => Value::Number(0.0),
                "DPRODUCT" => Value::Number(nums.iter().product()),
                "DSTDEV" | "DSTDEVP" | "DVAR" | "DVARP" => {
                    let n = nums.len() as f64;
                    let sample = matches!(name, "DSTDEV" | "DVAR");
                    if nums.len() < if sample { 2 } else { 1 } {
                        Value::Error("#DIV/0!".into())
                    } else {
                        let mean = nums.iter().sum::<f64>() / n;
                        let ss: f64 = nums.iter().map(|x| (x - mean) * (x - mean)).sum();
                        let var = ss / if sample { n - 1.0 } else { n };
                        Value::Number(if name.starts_with("DSTDEV") { var.sqrt() } else { var })
                    }
                }
                "DMAX" => nums.iter().cloned().fold(None::<f64>, |m, v| Some(m.map_or(v, |x: f64| x.max(v))))
                    .map(Value::Number).unwrap_or(Value::Number(0.0)),
                "DMIN" => nums.iter().cloned().fold(None::<f64>, |m, v| Some(m.map_or(v, |x: f64| x.min(v))))
                    .map(Value::Number).unwrap_or(Value::Number(0.0)),
                // DGET は**1件でなければ黙って返さない**(Excel と同じ)
                _ => match hits.len() {
                    0 => Value::Error("#VALUE!".into()),
                    1 => hits[0].clone(),
                    _ => Value::Error("#NUM!".into()),
                },
            });
        }
        "XLOOKUP" => {
            // XLOOKUP(探す値, 探す範囲, 返す範囲, [見つからないとき],
            //         [一致モード], [検索モード])
            let key = args.first().map(|g| g.first()).unwrap_or(Value::Empty);
            let hay = args.get(1).map(|g| g.values()).unwrap_or(&[]);
            let ret = args.get(2).map(|g| g.values()).unwrap_or(&[]);
            if hay.is_empty() || hay.len() != ret.len() {
                return Ok(Value::Error("#VALUE!".into()));
            }
            let mode = args.get(4).map(|g| g.first().as_number()).unwrap_or(0.0);
            let dir = args.get(5).map(|g| g.first().as_number()).unwrap_or(1.0);
            if !xlookup_modes_ok(mode, dir) {
                return Ok(Value::Error("#VALUE!".into()));
            }
            return Ok(match xlookup_find(hay, &key, mode, dir) {
                Some(i) => ret[i].clone(),
                None => args
                    .get(3)
                    .map(|g| g.first())
                    .filter(|v| !v.is_empty())
                    .unwrap_or(Value::Error("#N/A".into())),
            });
        }
        "COUNTIFS" | "SUMIFS" | "AVERAGEIFS" | "MINIFS" | "MAXIFS" => {
            // SUMIFS(合計範囲, 条件範囲1, 条件1, …) / COUNTIFS(条件範囲1, 条件1, …)
            // 条件は**行ごとに全部**合ったものだけ数える(範囲は同じ大きさ)
            let (vals, pairs) = if name == "COUNTIFS" {
                (None, &args[..])
            } else {
                (args.first(), args.get(1..).unwrap_or(&[]))
            };
            if pairs.is_empty() || pairs.len() % 2 != 0 {
                return Ok(Value::Error("#VALUE!".into()));
            }
            let n = pairs[0].values().len();
            if pairs.chunks(2).any(|c| c[0].values().len() != n)
                || vals.map(|v| v.values().len() != n).unwrap_or(false)
            {
                return Ok(Value::Error("#VALUE!".into()));
            }
            let conds: Vec<Cond> = pairs.chunks(2).map(|c| Cond::new(&c[1].first(), date1904)).collect();
            let hit = |i: usize| {
                pairs.chunks(2).zip(&conds).all(|(c, cond)| cond.matches(&c[0].values()[i]))
            };
            // A criteria range shared by many calls (a range of another sheet) is indexed once; the
            // rows it picks out are then checked against every criterion as before, in row order
            let candidates = (n >= RANGE_INDEX_MIN).then(|| {
                pairs.chunks(2).zip(&conds).find_map(|(c, cond)| match &c[0] {
                    Arg::Rect(_, Cells::Shared(rc)) => range_index_rows(rc, cond),
                    _ => None,
                })
            });
            let rows: Vec<usize> = match candidates.flatten() {
                Some(rows) => rows.into_iter().filter(|i| hit(*i)).collect(),
                None => (0..n).filter(|i| hit(*i)).collect(),
            };
            let Some(vals) = vals else { return Ok(Value::Number(rows.len() as f64)) };
            let picked = match numbers_picked(vals.values(), rows.into_iter()) {
                Ok(p) => p,
                Err(e) => return Ok(e),
            };
            return Ok(match name {
                "SUMIFS" => Value::Number(picked.iter().sum()),
                "AVERAGEIFS" => {
                    if picked.is_empty() {
                        Value::Error("#DIV/0!".into())
                    } else {
                        Value::Number(picked.iter().sum::<f64>() / picked.len() as f64)
                    }
                }
                // Excel の約束: 1件も合わなければ 0
                "MINIFS" => Value::Number(picked.iter().cloned().reduce(f64::min).unwrap_or(0.0)),
                _ => Value::Number(picked.iter().cloned().reduce(f64::max).unwrap_or(0.0)),
            });
        }
        "SUMIF" | "AVERAGEIF" => {
            // SUMIF(条件を見る範囲, 条件, [足す範囲])
            // AVERAGEIF(条件を見る範囲, 条件, [平均する範囲])
            // 3つ目を省いたら、条件を見た範囲そのものを足す(平均する)
            let rng = args.first().map(|g| g.values()).unwrap_or(&[]);
            let cond = args.get(1).map(|g| g.first()).unwrap_or(Value::Empty);
            let tgt = args.get(2).map(|g| g.values()).unwrap_or(rng);
            if tgt.len() != rng.len() {
                return Ok(Value::Error("#VALUE!".into()));
            }
            let cond_m = Cond::new(&cond, date1904);
            let picked = match numbers_picked(tgt, (0..rng.len()).filter(|i| cond_m.matches(&rng[*i]))) {
                Ok(p) => p,
                Err(e) => return Ok(e),
            };
            return Ok(if name == "SUMIF" {
                Value::Number(picked.iter().sum())
            } else if picked.is_empty() {
                Value::Error("#DIV/0!".into())
            } else {
                Value::Number(picked.iter().sum::<f64>() / picked.len() as f64)
            });
        }
        "SUMPRODUCT" => {
            // 同じ大きさの範囲を要素ごとに掛けて、全部足す
            let n = args.first().map(|g| g.values().len()).unwrap_or(0);
            if n == 0 || args.iter().any(|g| g.values().len() != n) {
                return Ok(Value::Error("#VALUE!".into()));
            }
            if let Some(e) = args.iter().flat_map(|g| g.values()).find(|v| matches!(v, Value::Error(_))) {
                return Ok(e.clone());
            }
            let mut total = 0.0;
            for i in 0..n {
                total += args.iter().map(|g| if let Value::Number(n) = &g.values()[i] { *n } else { 0.0 }).product::<f64>();
            }
            return Ok(Value::Number(total));
        }
        "LARGE" | "SMALL" => {
            // 大きい方(小さい方)から k 番目。数だけを見る
            let mut ns: Vec<f64> = args
                .first()
                .map(|g| {
                    g.values()
                        .iter()
                        .filter(|v| matches!(v, Value::Number(_)))
                        .map(|v| v.as_number())
                        .collect()
                })
                .unwrap_or_default();
            let k = args.get(1).map(|g| g.first().as_number()).unwrap_or(0.0) as usize;
            if k == 0 || k > ns.len() {
                return Ok(Value::Error("#NUM!".into()));
            }
            ns.sort_by(|x, y| x.partial_cmp(y).unwrap_or(std::cmp::Ordering::Equal));
            return Ok(Value::Number(if name == "LARGE" { ns[ns.len() - k] } else { ns[k - 1] }));
        }
        "PERCENTILE" | "PERCENTILE.INC" | "QUARTILE" | "QUARTILE.INC" => {
            // 百分位(直線補間 — Excel の PERCENTILE.INC と同じ)
            let mut ns: Vec<f64> = args
                .first()
                .map(|g| {
                    g.values()
                        .iter()
                        .filter(|v| matches!(v, Value::Number(_)))
                        .map(|v| v.as_number())
                        .collect()
                })
                .unwrap_or_default();
            let k = args.get(1).map(|g| g.first().as_number()).unwrap_or(f64::NAN);
            // The number of the quartile is cut to a whole number
            let k = if name.starts_with("QUARTILE") { k.trunc() / 4.0 } else { k };
            if ns.is_empty() || !(0.0..=1.0).contains(&k) {
                return Ok(Value::Error("#NUM!".into()));
            }
            ns.sort_by(|x, y| x.partial_cmp(y).unwrap_or(std::cmp::Ordering::Equal));
            let pos = k * (ns.len() - 1) as f64;
            let (lo, frac) = (pos.floor() as usize, pos.fract());
            let hi = (lo + 1).min(ns.len() - 1);
            return Ok(Value::Number(ns[lo] + (ns[hi] - ns[lo]) * frac));
        }
        "PERCENTILE.EXC" | "QUARTILE.EXC" => {
            // 排他的な百分位 — 順位を k(n+1) で取る。範囲の外は #NUM!
            let mut ns: Vec<f64> = args
                .first()
                .map(|g| {
                    g.values()
                        .iter()
                        .filter(|v| matches!(v, Value::Number(_)))
                        .map(|v| v.as_number())
                        .collect()
                })
                .unwrap_or_default();
            let k = args.get(1).map(|g| g.first().as_number()).unwrap_or(f64::NAN);
            // The number of the quartile is cut to a whole number
            let k = if name.starts_with("QUARTILE") { k.trunc() / 4.0 } else { k };
            let n = ns.len();
            if n == 0 || !k.is_finite() {
                return Ok(Value::Error("#NUM!".into()));
            }
            ns.sort_by(|x, y| x.partial_cmp(y).unwrap_or(std::cmp::Ordering::Equal));
            let rank = k * (n + 1) as f64;
            if rank < 1.0 || rank > n as f64 {
                return Ok(Value::Error("#NUM!".into()));
            }
            let lo = rank.floor() as usize - 1;
            let hi = (lo + 1).min(n - 1);
            return Ok(Value::Number(ns[lo] + (ns[hi] - ns[lo]) * rank.fract()));
        }
        "PERCENTRANK" | "PERCENTRANK.INC" | "PERCENTRANK.EXC" => {
            // 値の百分順位。INC は 0〜1 の内側、EXC は (n+1) 割り。
            // 有効桁(既定 3)は四捨五入でなく切り捨て(Excel と同じ)
            let mut ns: Vec<f64> = args
                .first()
                .map(|g| {
                    g.values()
                        .iter()
                        .filter(|v| matches!(v, Value::Number(_)))
                        .map(|v| v.as_number())
                        .collect()
                })
                .unwrap_or_default();
            let x = args.get(1).map(|g| g.first().as_number()).unwrap_or(f64::NAN);
            let sig = args.get(2).map(|g| g.first().as_number()).unwrap_or(3.0) as i32;
            let n = ns.len();
            if n == 0 || sig < 1 {
                return Ok(Value::Error("#NUM!".into()));
            }
            ns.sort_by(|p, q| p.partial_cmp(q).unwrap_or(std::cmp::Ordering::Equal));
            if x < ns[0] || x > ns[n - 1] {
                return Ok(Value::Error("#N/A".into()));
            }
            // 0起点の位置(同値なら先頭、間なら直線補間)
            let pos = match ns.iter().position(|v| *v >= x) {
                Some(i) if ns[i] == x => i as f64,
                Some(i) => {
                    let (lo, hi) = (ns[i - 1], ns[i]);
                    (i - 1) as f64 + (x - lo) / (hi - lo)
                }
                None => (n - 1) as f64,
            };
            let r = if name == "PERCENTRANK.EXC" {
                (pos + 1.0) / (n + 1) as f64
            } else {
                if n == 1 {
                    return Ok(Value::Number(1.0));
                }
                pos / (n - 1) as f64
            };
            let f = 10f64.powi(sig);
            return Ok(Value::Number((r * f).floor() / f));
        }
        "TRIMMEAN" => {
            // 上下から floor(n×割合/2) 個ずつ外して平均する
            let mut ns: Vec<f64> = args
                .first()
                .map(|g| {
                    g.values()
                        .iter()
                        .filter(|v| matches!(v, Value::Number(_)))
                        .map(|v| v.as_number())
                        .collect()
                })
                .unwrap_or_default();
            let p = args.get(1).map(|g| g.first().as_number()).unwrap_or(f64::NAN);
            if ns.is_empty() || !(0.0..1.0).contains(&p) {
                return Ok(Value::Error("#NUM!".into()));
            }
            ns.sort_by(|x, y| x.partial_cmp(y).unwrap_or(std::cmp::Ordering::Equal));
            let cut = (ns.len() as f64 * p / 2.0).floor() as usize;
            let rest = &ns[cut..ns.len() - cut];
            if rest.is_empty() {
                return Ok(Value::Error("#NUM!".into()));
            }
            return Ok(Value::Number(rest.iter().sum::<f64>() / rest.len() as f64));
        }
        "CORREL" | "PEARSON" | "RSQ" | "STEYX" | "COVARIANCE.P" | "COVARIANCE.S"
        | "SLOPE" | "INTERCEPT" | "FORECAST" | "FORECAST.LINEAR" => {
            // 対で見る統計。両方が数の行だけを使う(Excel と同じ)
            let fc = name.starts_with("FORECAST");
            let (ys, xs) = if fc {
                (args.get(1), args.get(2))
            } else {
                (args.first(), args.get(1))
            };
            let (ys, xs) = (
                ys.map(|g| g.values()).unwrap_or(&[]),
                xs.map(|g| g.values()).unwrap_or(&[]),
            );
            if ys.len() != xs.len() {
                return Ok(Value::Error("#N/A".into()));
            }
            let pairs: Vec<(f64, f64)> = ys
                .iter()
                .zip(xs)
                .filter(|(y, x)| {
                    matches!(y, Value::Number(_)) && matches!(x, Value::Number(_))
                })
                .map(|(y, x)| (y.as_number(), x.as_number()))
                .collect();
            let n = pairs.len() as f64;
            if pairs.is_empty() {
                return Ok(Value::Error("#DIV/0!".into()));
            }
            let (my, mx) = (
                pairs.iter().map(|p| p.0).sum::<f64>() / n,
                pairs.iter().map(|p| p.1).sum::<f64>() / n,
            );
            let sxy: f64 = pairs.iter().map(|(y, x)| (x - mx) * (y - my)).sum();
            let sxx: f64 = pairs.iter().map(|(_, x)| (x - mx) * (x - mx)).sum();
            let syy: f64 = pairs.iter().map(|(y, _)| (y - my) * (y - my)).sum();
            return Ok(match name {
                "CORREL" | "PEARSON" => {
                    if sxx == 0.0 || syy == 0.0 {
                        Value::Error("#DIV/0!".into())
                    } else {
                        Value::Number(sxy / (sxx * syy).sqrt())
                    }
                }
                "RSQ" => {
                    if sxx == 0.0 || syy == 0.0 {
                        Value::Error("#DIV/0!".into())
                    } else {
                        Value::Number(sxy * sxy / (sxx * syy))
                    }
                }
                "COVARIANCE.P" => Value::Number(sxy / n),
                "COVARIANCE.S" => {
                    if pairs.len() < 2 {
                        Value::Error("#DIV/0!".into())
                    } else {
                        Value::Number(sxy / (n - 1.0))
                    }
                }
                "STEYX" => {
                    // 回帰の標準誤差 √((Syy − Sxy²/Sxx) / (n−2))
                    if pairs.len() < 3 || sxx == 0.0 {
                        Value::Error("#DIV/0!".into())
                    } else {
                        Value::Number(((syy - sxy * sxy / sxx) / (n - 2.0)).sqrt())
                    }
                }
                _ => {
                    if sxx == 0.0 {
                        Value::Error("#DIV/0!".into())
                    } else {
                        let slope = sxy / sxx;
                        match name {
                            "SLOPE" => Value::Number(slope),
                            "INTERCEPT" => Value::Number(my - slope * mx),
                            _ => {
                                let x = args.first().map(|g| g.first().as_number())
                                    .unwrap_or(0.0);
                                Value::Number(my - slope * mx + slope * x)
                            }
                        }
                    }
                }
            });
        }
        "RANK" | "RANK.EQ" | "RANK.AVG" => {
            // RANK(値, 範囲, [順序]) — 省略は大きい方が1位。
            // .EQ は同値同順位、.AVG は同値の順位の平均
            let x = args.first().map(|g| g.first().as_number()).unwrap_or(0.0);
            let ns: Vec<f64> = args
                .get(1)
                .map(|g| {
                    g.values()
                        .iter()
                        .filter(|v| matches!(v, Value::Number(_)))
                        .map(|v| v.as_number())
                        .collect()
                })
                .unwrap_or_default();
            let asc = args.get(2).map(|g| g.first().as_number() != 0.0).unwrap_or(false);
            let ties = ns.iter().filter(|v| (*v - x).abs() < 1e-9).count();
            if ties == 0 {
                return Ok(Value::Error("#N/A".into()));
            }
            let better =
                ns.iter().filter(|v| if asc { **v < x - 1e-9 } else { **v > x + 1e-9 }).count();
            return Ok(Value::Number(if name == "RANK.AVG" {
                // 同値が k 個なら (r + r+1 + … + r+k-1) / k
                (better + 1) as f64 + (ties - 1) as f64 / 2.0
            } else {
                (better + 1) as f64
            }));
        }
        "IRR" => {
            // IRR(額の並び, [推定値]) — 符号の変わる区間を探して挟み撃ち(反復解)
            let vals: Vec<f64> = args
                .first()
                .map(|g| {
                    g.values()
                        .iter()
                        .filter(|v| matches!(v, Value::Number(_)))
                        .map(|v| v.as_number())
                        .collect()
                })
                .unwrap_or_default();
            let f = |r: f64| -> f64 {
                vals.iter().enumerate().map(|(i, v)| v / (1.0 + r).powi(i as i32)).sum()
            };
            return Ok(match bisect(&f, -0.9999, 10.0) {
                Some(r) => Value::Number(r),
                None => Value::Error("#NUM!".into()),
            });
        }
        "LOOKUP" => {
            // LOOKUP(value, vector, [result vector]) or LOOKUP(value, array): in an array wider
            // than high the first row is searched and the last row answers, otherwise the first
            // and the last column (18.17.7.196)
            let key = args.first().map(|g| g.first()).unwrap_or(Value::Empty);
            if matches!(key, Value::Error(_)) {
                return Ok(key);
            }
            let key = if key.is_empty() { Value::Number(0.0) } else { key };
            let none = Value::Error("#N/A".into());
            let hay = args.get(1).map(|g| g.values()).unwrap_or(&[]);
            if let Some(g) = args.get(2) {
                let hit = lookup_approx(hay, &key, true);
                return Ok(hit.and_then(|i| g.values().get(i).cloned()).unwrap_or(none));
            }
            let w = match args.get(1) {
                Some(Arg::Rect(w, _)) => (*w as usize).max(1),
                _ => 1,
            };
            let h = hay.len() / w;
            if h == 0 {
                return Ok(none);
            }
            let hit = if w > h {
                lookup_approx(&hay[..w], &key, true).map(|c| (h - 1) * w + c)
            } else {
                let first: Vec<Value> = hay.iter().step_by(w).cloned().collect();
                lookup_approx(&first, &key, true).map(|r| r * w + w - 1)
            };
            return Ok(hit.and_then(|i| hay.get(i).cloned()).unwrap_or(none));
        }
        "SUBTOTAL" | "AGGREGATE" => {
            // SUBTOTAL(集計番号, 範囲…) — オートフィルターと「小計」が
            // 自動で埋め込む、実物のファイル頻出の関数。
            // **隠れた行は呼ぶ側で範囲から抜いてある**(P::atom の二度読み。
            // ここへ来る値は既に飛ばした後)。絞り込みで隠れた行は 1〜11 でも
            // 飛ばし、101〜111 は手で隠した行も飛ばす(Excel と同じ)
            // The work itself is that of the function the number stands for
            let f = args.first().map(|g| g.first().as_number()).unwrap_or(0.0) as i64;
            let aggregate = name == "AGGREGATE";
            let f = if !aggregate && f > 100 { f - 100 } else { f };
            let bad = Value::Error("#VALUE!".into());
            let of = match f {
                1 => "AVERAGE",
                2 => "COUNT",
                3 => "COUNTA",
                4 => "MAX",
                5 => "MIN",
                6 => "PRODUCT",
                7 => "STDEV.S",
                8 => "STDEV.P",
                9 => "SUM",
                10 => "VAR.S",
                11 => "VAR.P",
                12 if aggregate => "MEDIAN",
                13 if aggregate => "MODE.SNGL",
                14 if aggregate => "LARGE",
                15 if aggregate => "SMALL",
                16 if aggregate => "PERCENTILE.INC",
                17 if aggregate => "QUARTILE.INC",
                18 if aggregate => "PERCENTILE.EXC",
                19 if aggregate => "QUARTILE.EXC",
                _ => return Ok(bad),
            };
            let mut args = args;
            // The second argument of AGGREGATE says what is left out; 2, 3, 6 and 7: errors
            let option = if aggregate { args.get(1).map(|g| g.first().as_number()).unwrap_or(0.0) as i64 } else { 0 };
            let mut rest = args.split_off(args.len().min(if aggregate { 2 } else { 1 }));
            if !(0..=7).contains(&option) || rest.is_empty() || (f >= 14 && rest.len() != 2) {
                return Ok(bad);
            }
            if matches!(option, 2 | 3 | 6 | 7) {
                let data = if f >= 14 { 1 } else { rest.len() };
                for g in &mut rest[..data] {
                    let kept: Vec<Value> = g.values().iter().filter(|v| !matches!(v, Value::Error(_))).cloned().collect();
                    *g = Arg::Rect(1, Cells::Own(kept));
                }
            }
            return call(of, rest, date1904);
        }
        "ARRAYTOTEXT" => {
            // ARRAYTOTEXT(配列, [形式]) — 0=簡潔(区切りだけ)・1=厳密({} つき、
            // 文字は引用符で囲む)。LibreOffice に無いので答えの正は Excel の仕様
            let rows: Vec<Vec<Value>> = match args.first() {
                Some(Arg::Rect(w, vals)) => {
                    let w = (*w).max(1) as usize;
                    vals.chunks(w).map(|r| r.to_vec()).collect()
                }
                Some(Arg::One(v) | Arg::Cell(v)) => vec![vec![v.clone()]],
                Some(Arg::Union(..)) | None => return Ok(Value::Error("#VALUE!".into())),
            };
            let strict = args.get(1).map(|g| g.first().as_number() != 0.0).unwrap_or(false);
            let cell = |v: &Value| -> String {
                match v {
                    Value::Bool(b) => if *b { "TRUE" } else { "FALSE" }.into(),
                    Value::Text(t) if strict => format!("\"{}\"", t.replace('"', "\"\"")),
                    other => other.display(),
                }
            };
            // **簡潔な形は行の区切りも ", "。** Mac の Excel(16.112)に打たせると
            // `{1,2;3,4}` は "1, 2, 3, 4" になった(2026-09-08、test/function_oracle.py --excel)。
            // 前は "; " で行を区切っていた。厳密な形は "{1,2;3,4}" のまま
            let (col_sep, row_sep) = if strict { (",", ";") } else { (", ", ", ") };
            let body = rows
                .iter()
                .map(|r| r.iter().map(&cell).collect::<Vec<_>>().join(col_sep))
                .collect::<Vec<_>>()
                .join(row_sep);
            return Ok(Value::Text(if strict { format!("{{{body}}}") } else { body }));
        }
        "MIRR" => {
            // MIRR(並び, 借入の利率, 再投資の利率)
            let vals: Vec<f64> = args
                .first()
                .map(|g| {
                    g.values()
                        .iter()
                        .filter(|v| matches!(v, Value::Number(_)))
                        .map(|v| v.as_number())
                        .collect()
                })
                .unwrap_or_default();
            let fr = args.get(1).map(|g| g.first().as_number()).unwrap_or(0.0);
            let rr = args.get(2).map(|g| g.first().as_number()).unwrap_or(0.0);
            let n = vals.len();
            if n < 2
                || !vals.iter().any(|v| *v > 0.0)
                || !vals.iter().any(|v| *v < 0.0)
            {
                return Ok(Value::Error("#DIV/0!".into()));
            }
            let fv: f64 = vals
                .iter()
                .enumerate()
                .filter(|(_, v)| **v > 0.0)
                .map(|(i, v)| v * (1.0 + rr).powf((n - 1 - i) as f64))
                .sum();
            let pv: f64 = vals
                .iter()
                .enumerate()
                .filter(|(_, v)| **v < 0.0)
                .map(|(i, v)| v / (1.0 + fr).powf(i as f64))
                .sum();
            return Ok(Value::Number((fv / -pv).powf(1.0 / (n as f64 - 1.0)) - 1.0));
        }
        "XNPV" | "XIRR" => {
            // 日付つきの正味現在価値と内部利益率。日数は 365 で割る(Excel と同じ)
            let (vi, di) = if name == "XNPV" { (1, 2) } else { (0, 1) };
            let take = |i: usize| -> Vec<f64> {
                args.get(i)
                    .map(|g| {
                        g.values()
                            .iter()
                            .filter(|v| matches!(v, Value::Number(_)))
                            .map(|v| v.as_number())
                            .collect()
                    })
                    .unwrap_or_default()
            };
            let (vals, dates) = (take(vi), take(di));
            if vals.is_empty() || vals.len() != dates.len() {
                return Ok(Value::Error("#NUM!".into()));
            }
            let d0 = dates[0];
            let npv = move |r: f64| -> f64 {
                vals.iter()
                    .zip(&dates)
                    .map(|(v, d)| v / (1.0 + r).powf((d - d0) / 365.0))
                    .sum()
            };
            if name == "XNPV" {
                let r = args.first().map(|g| g.first().as_number()).unwrap_or(0.0);
                if r <= -1.0 {
                    return Ok(Value::Error("#NUM!".into()));
                }
                return Ok(Value::Number(npv(r)));
            }
            return Ok(match bisect(&npv, -0.999_999, 10.0) {
                Some(r) => Value::Number(r),
                None => Value::Error("#NUM!".into()),
            });
        }
        "SUMX2MY2" | "SUMX2PY2" | "SUMXMY2" => {
            // 2つの並びを対で読む集計。長さが違えば #N/A(Excel と同じ)
            let (Some(x), Some(y)) = (args.first(), args.get(1)) else {
                return Ok(Value::Error("#VALUE!".into()));
            };
            let (xs, ys) = (x.values(), y.values());
            if xs.len() != ys.len() {
                return Ok(Value::Error("#N/A".into()));
            }
            if let Some(e) = xs.iter().chain(ys).find(|v| matches!(v, Value::Error(_))) {
                return Ok(e.clone());
            }
            let mut s = 0.0;
            for (vx, vy) in xs.iter().zip(ys) {
                // どちらかが数でない組は飛ばす(対の集計の作法)
                let (Value::Number(px), Value::Number(py)) = (vx, vy) else { continue };
                s += match name {
                    "SUMX2MY2" => px * px - py * py,
                    "SUMX2PY2" => px * px + py * py,
                    _ => (px - py) * (px - py),
                };
            }
            return Ok(Value::Number(s));
        }
        "MDETERM" => {
            // 行列式。正方形でなければ #VALUE!
            let Some(Arg::Rect(cols, vals)) = args.first() else {
                return Ok(Value::Error("#VALUE!".into()));
            };
            let n = *cols as usize;
            if n == 0 || vals.len() != n * n {
                return Ok(Value::Error("#VALUE!".into()));
            }
            if let Some(e) = vals.iter().find(|v| matches!(v, Value::Error(_))) {
                return Ok(e.clone());
            }
            if vals.iter().any(|v| !matches!(v, Value::Number(_))) {
                return Ok(Value::Error("#VALUE!".into()));
            }
            let mut m: Vec<f64> = vals.iter().map(|v| v.as_number()).collect();
            let mut det = 1.0f64;
            for i in 0..n {
                // 絶対値が最大の行を軸に取る(数値の安定のため)
                let p = (i..n)
                    .max_by(|&r, &s| {
                        m[r * n + i]
                            .abs()
                            .partial_cmp(&m[s * n + i].abs())
                            .unwrap_or(std::cmp::Ordering::Equal)
                    })
                    .expect("i..n は空でない");
                if m[p * n + i] == 0.0 {
                    return Ok(Value::Number(0.0));
                }
                if p != i {
                    for c in 0..n {
                        m.swap(i * n + c, p * n + c);
                    }
                    det = -det;
                }
                det *= m[i * n + i];
                for r in i + 1..n {
                    let f = m[r * n + i] / m[i * n + i];
                    for c in i..n {
                        m[r * n + c] -= f * m[i * n + c];
                    }
                }
            }
            return Ok(Value::Number(det));
        }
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
    let nums = |a: &[Value]| -> Vec<f64> {
        if is_agg {
            return agg.clone();
        }
        a.iter().filter(|v| !v.is_empty()).map(|v| v.as_number()).collect()
    };
    Ok(match name {
        "SUM" => Value::Number(nums(&a).iter().sum()),
        "AVERAGE" => {
            let n = nums(&a);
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
                        Value::Text(t) => written && super::parse::typed_number(t, date1904).is_some(),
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
        "MIN" => nums(&a).into_iter().reduce(f64::min).map(Value::Number)
            .unwrap_or(Value::Number(0.0)),
        "MAX" => nums(&a).into_iter().reduce(f64::max).map(Value::Number)
            .unwrap_or(Value::Number(0.0)),
        // 事務でよく使うもの。無いと「関数が違う」で止まる
        "ROUNDDOWN" | "TRUNC" => {
            let n = nums(&a);
            let (v, d) = (n.first().copied().unwrap_or(0.0), n.get(1).copied().unwrap_or(0.0));
            Value::Number(crate::round15::down_at(v, d as i32))
        }
        "ROUNDUP" => {
            let n = nums(&a);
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
            let n = nums(&a);
            Value::Number(if n.is_empty() { 0.0 } else { n.iter().product() })
        }
        "MOD" => {
            let n = nums(&a);
            let (x, y) = (n.first().copied().unwrap_or(0.0), n.get(1).copied().unwrap_or(0.0));
            if y == 0.0 {
                // 0 で割った答えは無い。黙って 0 を返さない
                Value::Error("#DIV/0!".into())
            } else {
                Value::Number(x - y * (x / y).floor())
            }
        }
        "POWER" => {
            let n = nums(&a);
            Value::Number(n.first().copied().unwrap_or(0.0)
                .powf(n.get(1).copied().unwrap_or(0.0)))
        }
        "SQRT" => {
            let v = nums(&a).first().copied().unwrap_or(0.0);
            if v < 0.0 { Value::Error("#NUM!".into()) } else { Value::Number(v.sqrt()) }
        }
        "LEFT" | "RIGHT" | "MID" => {
            let s = a.first().map(|v| v.display()).unwrap_or_default();
            let ch: Vec<char> = s.chars().collect();
            // 負の文字数は #VALUE!(Excel と同じ)
            if a.iter().skip(1).any(|v| v.as_number() < 0.0) {
                return Ok(Value::Error("#VALUE!".into()));
            }
            // 文字数を省いたら 1 文字(Excel と同じ)。MID の開始と文字数は省けない
            let n = |i: usize, d: usize| a.get(i).map(|v| v.as_number() as usize).unwrap_or(d);
            Value::Text(match name {
                "LEFT" => ch.iter().take(n(1, 1).min(ch.len())).collect(),
                "RIGHT" => ch.iter().skip(ch.len().saturating_sub(n(1, 1))).collect(),
                // MID は1始まり(表計算の約束)
                _ => ch.iter().skip(n(1, 0).saturating_sub(1)).take(n(2, 0)).collect(),
            })
        }
        // TRIM takes the spaces (U+0020) off both ends and leaves one between words
        "TRIM" => Value::Text(
            a.first().map(|v| v.display()).unwrap_or_default().split(' ').filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" "),
        ),
        "UPPER" => Value::Text(a.first().map(|v| v.display()).unwrap_or_default().to_uppercase()),
        "LOWER" => Value::Text(a.first().map(|v| v.display()).unwrap_or_default().to_lowercase()),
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
        "AND" | "OR" | "XOR" | "NOT" => match logicals(&args) {
            Err(e) => e,
            Ok(l) => Value::Bool(match name {
                "AND" => l.iter().all(|b| *b),
                "OR" => l.iter().any(|b| *b),
                "XOR" => l.iter().filter(|b| **b).count() % 2 == 1,
                _ => !l[0],
            }),
        },
        "CONCATENATE" | "CONCAT" => Value::Text(a.iter().map(|v| v.display()).collect()),
        // 引数つきの TRUE()/FALSE() も本物の Excel ファイルには出てくる
        "TRUE" => Value::Bool(true),
        "FALSE" => Value::Bool(false),
        // ---- 日付と時刻(値は Excel の通し番号 1899-12-30 起点)----
        "TODAY" => Value::Number(today_serial(ep).0),
        "NOW" => {
            let (d, f) = today_serial(ep);
            Value::Number(d + f)
        }
        "DATE" => {
            let g = |i: usize| a.get(i).map(|v| v.as_number() as i64).unwrap_or(0);
            // A year from 0 to 1899 is counted from 1900 (ECMA-376 18.17.7.74 DATE)
            let y = g(0);
            if !(0..10000).contains(&y) {
                return Ok(Value::Error("#NUM!".into()));
            }
            let y = if y < 1900 { y + 1900 } else { y };
            date_value(y, g(1), g(2), ep)
        }
        "YEAR" | "MONTH" | "DAY" => {
            let serial = a.first().map(|v| v.as_number()).unwrap_or(0.0) as i64;
            let (y, m, d) = civil_from_serial(serial, ep);
            Value::Number(match name {
                "YEAR" => y,
                "MONTH" => m,
                _ => d,
            } as f64)
        }
        "WEEKDAY" => {
            // WEEKDAY(日付, [種類])。種類 1(既定)は日曜が 1、2 は月曜が 1、
            // 3 は月曜が 0。11〜17 は月曜〜日曜を 1 にします(Excel と同じ)
            let serial = a.first().map(|v| v.as_number()).unwrap_or(0.0) as i64;
            let kind = a.get(1).map(|v| v.as_number()).unwrap_or(1.0) as i64;
            let Some(start) = week_start(kind) else {
                return Ok(Value::Error("#NUM!".into()));
            };
            let n = (weekday0(serial, ep) - start).rem_euclid(7);
            Value::Number(if kind == 3 { n } else { n + 1 } as f64)
        }
        "TIME" => {
            // Each part is truncated to an integer up to 32767, and more than a day wraps round
            // (ECMA-376 18.17.7.323). Minutes or seconds below zero count back
            let g = |i: usize| a.get(i).map(|v| v.as_number()).unwrap_or(0.0).trunc();
            let secs = g(0) * 3600.0 + g(1) * 60.0 + g(2);
            if (0..3).any(|i| g(i) > 32767.0) || secs < 0.0 {
                return Ok(Value::Error("#NUM!".into()));
            }
            Value::Number((secs % 86400.0) / 86400.0)
        }
        "HOUR" | "MINUTE" | "SECOND" => {
            let serial = a.first().map(|v| v.as_number()).unwrap_or(0.0);
            let total = (serial.rem_euclid(1.0) * 86400.0).round() as i64;
            Value::Number(match name {
                "HOUR" => total / 3600 % 24,
                "MINUTE" => total / 60 % 60,
                _ => total % 60,
            } as f64)
        }
        "DATEVALUE" => {
            // "2026/8/5"・"2026-8-5"・"2026年8月5日" を通し番号に
            let s = a.first().map(|v| v.display()).unwrap_or_default();
            if let Some(t) = super::typed::interpret(&s, date1904) {
                return Ok(Value::Number(t.value.floor()));
            }
            let t = s.trim().replace(['年', '月'], "/");
            let t = t.trim_end_matches('日');
            let parts: Vec<i64> =
                t.split(['/', '-']).filter_map(|p| p.trim().parse().ok()).collect();
            match parts.as_slice() {
                // Text names a date of the calendar; nothing carries over here
                [y, m, d] if civil_from_serial(date_serial_at(*y, *m, *d, ep), ep) == (*y, *m, *d) => {
                    Value::Number(date_serial_at(*y, *m, *d, ep) as f64)
                }
                _ => Value::Error("#VALUE!".into()),
            }
        }
        "TIMEVALUE" => {
            // "13:30"・"13:30:00" を日の割合に。24時を超えた分は日に
            // 繰り上がるので、割合だけを残す(Excel と同じ)
            let s = a.first().map(|v| v.display()).unwrap_or_default();
            if let Some(t) = super::typed::interpret(s.trim(), date1904) {
                return Ok(Value::Number(t.value.rem_euclid(1.0)));
            }
            let parts: Vec<f64> =
                s.trim().split(':').map(|p| p.trim().parse()).collect::<Result<_, _>>().unwrap_or_default();
            match parts.as_slice() {
                [h, m] => Value::Number(((h * 3600.0 + m * 60.0) / 86400.0).rem_euclid(1.0)),
                [h, m, sec] => {
                    Value::Number(((h * 3600.0 + m * 60.0 + sec) / 86400.0).rem_euclid(1.0))
                }
                _ => Value::Error("#VALUE!".into()),
            }
        }
        "EDATE" | "EOMONTH" => {
            // n ヶ月あと(前)。EDATE は同じ日(無ければ月末)、EOMONTH はその月末
            let serial = a.first().map(|v| v.as_number()).unwrap_or(0.0) as i64;
            let months = a.get(1).map(|v| v.as_number()).unwrap_or(0.0) as i64;
            if serial < 0 || months.unsigned_abs() > 1_000_000 {
                return Ok(Value::Error("#NUM!".into()));
            }
            let (y, m, d) = civil_from_serial(serial, ep);
            let month_end = date_serial_at(y, m + months + 1, 1, ep) - 1;
            match date_value(y, m + months, d, ep) {
                _ if name == "EOMONTH" => date_value(y, m + months + 1, 0, ep),
                Value::Number(n) => Value::Number(n.min(month_end as f64)),
                e => e,
            }
        }
        "DATEDIF" => {
            // DATEDIF(始, 終, 単位) — 単位は Y/M/D/YM/MD/YD
            let s = a.first().map(|v| v.as_number()).unwrap_or(0.0) as i64;
            let e = a.get(1).map(|v| v.as_number()).unwrap_or(0.0) as i64;
            let unit = a.get(2).map(|v| v.display().to_uppercase()).unwrap_or_default();
            if e < s {
                return Ok(Value::Error("#NUM!".into()));
            }
            let (sy, sm, sd) = civil_from_serial(s, ep);
            let (ey, em, ed) = civil_from_serial(e, ep);
            let borrow = (em, ed) < (sm, sd);
            let months = ey * 12 + em - (sy * 12 + sm) - i64::from(ed < sd);
            Value::Number(match unit.as_str() {
                "Y" => ey - sy - i64::from(borrow),
                "M" => months,
                "D" => e - s,
                "YM" => months.rem_euclid(12),
                "YD" => {
                    // 年を無視した日数: 始の年を終の直前まで進めて引く
                    let anchor = date_serial_at(ey - i64::from(borrow), sm, sd, ep);
                    e - anchor
                }
                "MD" => {
                    // 月を無視した日数: 始の「日」を終の月(足りなければ前月)に置いて引く
                    let (ay, am) = if ed >= sd {
                        (ey, em)
                    } else if em == 1 {
                        (ey - 1, 12)
                    } else {
                        (ey, em - 1)
                    };
                    e - date_serial_at(ay, am, sd, ep)
                }
                _ => return Ok(Value::Error("#VALUE!".into())),
            } as f64)
        }
        "WORKDAY" => {
            // WORKDAY(始, 日数, [休みの日…]) — 土日と休みを飛ばして数える
            let mut cur = a.first().map(|v| v.as_number()).unwrap_or(0.0) as i64;
            let days = a.get(1).map(|v| v.as_number()).unwrap_or(0.0) as i64;
            let holidays: HashSet<i64> =
                a.get(2..).unwrap_or(&[]).iter().map(|v| v.as_number() as i64).collect();
            if days.abs() > 1_000_000 {
                return Ok(Value::Error("#NUM!".into()));
            }
            let step = if days < 0 { -1 } else { 1 };
            let mut left = days.abs();
            while left > 0 {
                cur += step;
                let w = weekday0(cur, ep);
                if w != 0 && w != 6 && !holidays.contains(&cur) {
                    left -= 1;
                }
            }
            Value::Number(cur as f64)
        }
        "NETWORKDAYS" => {
            // NETWORKDAYS(始, 終, [休みの日…]) — 両端を含む平日の数
            let s = a.first().map(|v| v.as_number()).unwrap_or(0.0) as i64;
            let e = a.get(1).map(|v| v.as_number()).unwrap_or(0.0) as i64;
            let holidays: HashSet<i64> =
                a.get(2..).unwrap_or(&[]).iter().map(|v| v.as_number() as i64).collect();
            let (lo, hi) = (s.min(e), s.max(e));
            if hi - lo > 10_000_000 {
                return Ok(Value::Error("#NUM!".into()));
            }
            let n = (lo..=hi)
                .filter(|d| {
                    let w = weekday0(*d, ep);
                    w != 0 && w != 6 && !holidays.contains(d)
                })
                .count() as i64;
            Value::Number(if e < s { -n } else { n } as f64)
        }
        "WORKDAY.INTL" => {
            // WORKDAY.INTL(始, 日数, [週末], [休みの日…]) — 週末を選べる形
            let mut cur = a.first().map(|v| v.as_number()).unwrap_or(0.0) as i64;
            let days = a.get(1).map(|v| v.as_number()).unwrap_or(0.0) as i64;
            if matches!(a.get(2), Some(Value::Text(t)) if t.len() != 7 || !t.chars().all(|c| matches!(c, '0' | '1'))) {
                return Ok(Value::Error("#VALUE!".into()));
            }
            let Some(wk) = weekend_days(a.get(2)) else {
                return Ok(Value::Error("#VALUE!".into()));
            };
            let holidays: HashSet<i64> =
                a.get(3..).unwrap_or(&[]).iter().map(|v| v.as_number() as i64).collect();
            if days.abs() > 1_000_000 {
                return Ok(Value::Error("#NUM!".into()));
            }
            let step = if days < 0 { -1 } else { 1 };
            let mut left = days.abs();
            while left > 0 {
                cur += step;
                if !wk[weekday0(cur, ep) as usize] && !holidays.contains(&cur) {
                    left -= 1;
                }
            }
            Value::Number(cur as f64)
        }
        "NETWORKDAYS.INTL" => {
            // NETWORKDAYS.INTL(始, 終, [週末], [休みの日…]) — 両端を含む仕事日の数
            let s = a.first().map(|v| v.as_number()).unwrap_or(0.0) as i64;
            let e = a.get(1).map(|v| v.as_number()).unwrap_or(0.0) as i64;
            if matches!(a.get(2), Some(Value::Text(t)) if t.len() != 7 || !t.chars().all(|c| matches!(c, '0' | '1'))) {
                return Ok(Value::Error("#VALUE!".into()));
            }
            let Some(wk) = weekend_days(a.get(2)) else {
                return Ok(Value::Error("#VALUE!".into()));
            };
            let holidays: HashSet<i64> =
                a.get(3..).unwrap_or(&[]).iter().map(|v| v.as_number() as i64).collect();
            let (lo, hi) = (s.min(e), s.max(e));
            if hi - lo > 10_000_000 {
                return Ok(Value::Error("#NUM!".into()));
            }
            let n = (lo..=hi)
                .filter(|d| !wk[weekday0(*d, ep) as usize] && !holidays.contains(d))
                .count() as i64;
            Value::Number(if e < s { -n } else { n } as f64)
        }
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
        "LEN" => Value::Number(a.first().map(|v| v.display().chars().count())
            .unwrap_or(0) as f64),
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
        // ---- 文字列 ----
        "TEXT" => {
            // TEXT(値, 表示形式) — セルの表示と同じ描き方で文字列にする
            let v = a.first().cloned().unwrap_or(Value::Empty);
            let code = a.get(1).map(|v| v.display()).unwrap_or_default();
            // An empty cell is the number 0 (`TEXT(A1,"0")` is "0")
            let v = if v.is_empty() && !code.is_empty() && code != "@" { Value::Number(0.0) } else { v };
            Value::Text(format_value(&v, Some(&code), date1904))
        }
        "REPLACE" => {
            // REPLACE(文字列, 開始位置, 文字数, 置く文字)。**位置は1から**、
            // 数え方は文字(バイトではない) — 日本語で崩れないように
            let src: Vec<char> = a.first().map(|v| v.display()).unwrap_or_default().chars().collect();
            let start = a.get(1).map(|v| v.as_number()).unwrap_or(1.0);
            let n = a.get(2).map(|v| v.as_number()).unwrap_or(0.0);
            let new = a.get(3).map(|v| v.display()).unwrap_or_default();
            if start < 1.0 || n < 0.0 {
                return Ok(Value::Error("#VALUE!".into()));
            }
            let i = ((start as usize) - 1).min(src.len());
            let j = (i + n as usize).min(src.len());
            let mut out: String = src[..i].iter().collect();
            out.push_str(&new);
            out.extend(&src[j..]);
            Value::Text(out)
        }
        "SUBSTITUTE" => {
            // SUBSTITUTE(文字列, 探す, 置く, [何個目だけ])
            let s = a.first().map(|v| v.display()).unwrap_or_default();
            let old = a.get(1).map(|v| v.display()).unwrap_or_default();
            let new = a.get(2).map(|v| v.display()).unwrap_or_default();
            if old.is_empty() {
                return Ok(Value::Text(s));
            }
            match a.get(3) {
                None => Value::Text(s.replace(&old, &new)),
                Some(nth) => {
                    let n = nth.as_number() as usize;
                    match s.match_indices(&old).nth(n.saturating_sub(1)) {
                        Some((i, _)) if n >= 1 => {
                            let mut t = s.clone();
                            t.replace_range(i..i + old.len(), &new);
                            Value::Text(t)
                        }
                        _ => Value::Text(s),
                    }
                }
            }
        }
        "FIND" | "SEARCH" => {
            // FIND(探す, 文字列, [開始]) — 1起点の文字番号。SEARCH は大文字小文字を見ない
            let (mut needle, mut hay) = (
                a.first().map(|v| v.display()).unwrap_or_default(),
                a.get(1).map(|v| v.display()).unwrap_or_default(),
            );
            if name == "SEARCH" {
                needle = needle.to_lowercase();
                hay = hay.to_lowercase();
            }
            let start = (a.get(2).map(|v| v.as_number()).unwrap_or(1.0) as usize).max(1);
            let ch: Vec<char> = hay.chars().collect();
            // SEARCH はワイルドカード(* ? と ~ の逃がし)を受ける。FIND は受けない
            if name == "SEARCH" && has_wildcard(&needle) {
                let rest: Vec<char> = ch.iter().skip(start - 1).cloned().collect();
                let hit = (0..=rest.len()).find(|i| {
                    let tail: String = rest[*i..].iter().collect();
                    wild_match(&needle, &tail, false)
                });
                return Ok(match hit {
                    Some(i) if start <= ch.len() => Value::Number((start + i) as f64),
                    _ => Value::Error("#VALUE!".into()),
                });
            }
            let from: String = ch.iter().skip(start - 1).collect();
            match from.find(&needle) {
                Some(b) => {
                    // バイト位置 → 文字番号(1起点、開始位置ぶんを足し戻す)
                    let chars_before = from[..b].chars().count();
                    Value::Number((start + chars_before) as f64)
                }
                None => Value::Error("#VALUE!".into()),
            }
        }
        "VALUE" => {
            // 「¥1,234」のような表示も数に戻す(記号と桁区切りを外して読む)
            if matches!(a.first(), Some(Value::Empty)) {
                return Ok(Value::Number(0.0));
            }
            let s = a.first().map(|v| v.display()).unwrap_or_default();
            if let Some(t) = super::typed::interpret(&s, date1904) {
                return Ok(Value::Number(t.value));
            }
            let t: String =
                s.trim().chars().filter(|c| !matches!(c, ',' | '¥' | '\u{a0}' | ' ')).collect();
            match t.trim_end_matches('%').parse::<f64>() {
                Ok(n) if t.ends_with('%') => Value::Number(n / 100.0),
                Ok(n) => Value::Number(n),
                Err(_) => Value::Error("#VALUE!".into()),
            }
        }
        "TEXTJOIN" => {
            // TEXTJOIN(区切り, 空を飛ばすか, 値…)
            // The separators of an array or a range are used in turn
            let delims: Vec<String> = args.first().map(|g| g.values().iter().map(|v| v.display()).collect()).unwrap_or_default();
            let skip_empty = args.get(1).map(|g| g.first().as_number() != 0.0).unwrap_or(true);
            let parts: Vec<String> = args
                .get(2..)
                .unwrap_or(&[])
                .iter()
                .flat_map(|g| g.values())
                .map(|v| v.display())
                .filter(|s| !(skip_empty && s.is_empty())) // 空文字も「空」と見る
                .collect();
            let mut out = String::new();
            for (i, p) in parts.iter().enumerate() {
                if i > 0 && !delims.is_empty() {
                    out.push_str(&delims[(i - 1) % delims.len()]);
                }
                out.push_str(p);
            }
            Value::Text(out)
        }
        "TEXTBEFORE" | "TEXTAFTER" => {
            // TEXTBEFORE(文字, 区切り, [何番目], [見つからない時の値])
            // 何番目が負なら**後ろから**数える(Excel と同じ)。
            // 見つからなければ #N/A(4つ目を渡していればその値)
            let s = a.first().map(|v| v.display()).unwrap_or_default();
            let d = a.get(1).map(|v| v.display()).unwrap_or_default();
            let nth = a.get(2).map(|v| v.as_number() as i64).unwrap_or(1);
            let not_found = a.get(3).cloned();
            if d.is_empty() || nth == 0 {
                return Ok(Value::Error("#VALUE!".into()));
            }
            let hits: Vec<usize> = s.match_indices(d.as_str()).map(|(i, _)| i).collect();
            let idx = if nth > 0 {
                hits.get(nth as usize - 1).copied()
            } else {
                hits.iter().rev().nth((-nth) as usize - 1).copied()
            };
            match idx {
                Some(i) => Value::Text(if name == "TEXTBEFORE" {
                    s[..i].to_string()
                } else {
                    s[i + d.len()..].to_string()
                }),
                None => not_found.unwrap_or(Value::Error("#N/A".into())),
            }
        }
        "REPT" => {
            let s = a.first().map(|v| v.display()).unwrap_or_default();
            let n = a.get(1).map(|v| v.as_number()).unwrap_or(0.0);
            if n < 0.0 || s.chars().count() as f64 * n > 32767.0 {
                Value::Error("#VALUE!".into())
            } else {
                Value::Text(s.repeat(n as usize))
            }
        }
        "CHAR" | "UNICHAR" => {
            let n = a.first().map(|v| v.as_number()).unwrap_or(0.0) as u32;
            match char::from_u32(n) {
                Some(c) if n > 0 => Value::Text(c.to_string()),
                _ => Value::Error("#VALUE!".into()),
            }
        }
        "CODE" | "UNICODE" => {
            match a.first().map(|v| v.display()).unwrap_or_default().chars().next() {
                Some(c) => Value::Number(c as u32 as f64),
                None => Value::Error("#VALUE!".into()),
            }
        }
        // ---- 統計(第2段 2026-08-05)----
        "MEDIAN" => {
            let mut ns = nums(&a);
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
            let ns = nums(&a);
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
            let ns = nums(&a);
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
            let ns = nums(&a);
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
        "NORM.DIST" | "NORM.S.DIST" | "NORMDIST" | "NORMSDIST" => {
            let g = |i: usize| a.get(i).map(|v| v.as_number()).unwrap_or(0.0);
            let x = g(0);
            let s_form = name.contains("S.") || name == "NORMSDIST";
            let (m, s, cum) = if s_form {
                (0.0, 1.0, a.get(1).map(|v| v.as_number() != 0.0).unwrap_or(true))
            } else {
                (g(1), g(2), a.get(3).map(|v| v.as_number() != 0.0).unwrap_or(true))
            };
            if s <= 0.0 {
                return Ok(Value::Error("#NUM!".into()));
            }
            let z = (x - m) / s;
            Value::Number(if cum {
                norm_cdf(z)
            } else {
                (-z * z / 2.0).exp() / (s * (2.0 * std::f64::consts::PI).sqrt())
            })
        }
        "NORM.INV" | "NORM.S.INV" | "NORMINV" | "NORMSINV" => {
            let g = |i: usize| a.get(i).map(|v| v.as_number()).unwrap_or(0.0);
            let p = g(0);
            let s_form = name.contains("S.") || name == "NORMSINV";
            let (m, s) = if s_form { (0.0, 1.0) } else { (g(1), g(2)) };
            if !(0.0..1.0).contains(&p) || p == 0.0 || s <= 0.0 {
                return Ok(Value::Error("#NUM!".into()));
            }
            match probit(p) {
                Some(z) => Value::Number(m + s * z),
                None => Value::Error("#NUM!".into()),
            }
        }
        "LOGNORM.DIST" | "LOGNORM.INV" => {
            let g = |i: usize| a.get(i).map(|v| v.as_number()).unwrap_or(0.0);
            let (x, m, s) = (g(0), g(1), g(2));
            if s <= 0.0 {
                return Ok(Value::Error("#NUM!".into()));
            }
            if name == "LOGNORM.INV" {
                if !(0.0..1.0).contains(&x) || x == 0.0 {
                    return Ok(Value::Error("#NUM!".into()));
                }
                return Ok(match probit(x) {
                    Some(z) => Value::Number((m + s * z).exp()),
                    None => Value::Error("#NUM!".into()),
                });
            }
            let cum = a.get(3).map(|v| v.as_number() != 0.0).unwrap_or(true);
            if x <= 0.0 {
                return Ok(Value::Error("#NUM!".into()));
            }
            let z = (x.ln() - m) / s;
            Value::Number(if cum {
                norm_cdf(z)
            } else {
                (-z * z / 2.0).exp()
                    / (x * s * (2.0 * std::f64::consts::PI).sqrt())
            })
        }
        "EXPON.DIST" => {
            let g = |i: usize| a.get(i).map(|v| v.as_number()).unwrap_or(0.0);
            let (x, lambda) = (g(0), g(1));
            let cum = a.get(2).map(|v| v.as_number() != 0.0).unwrap_or(true);
            if x < 0.0 || lambda <= 0.0 {
                Value::Error("#NUM!".into())
            } else if cum {
                Value::Number(1.0 - (-lambda * x).exp())
            } else {
                Value::Number(lambda * (-lambda * x).exp())
            }
        }
        "WEIBULL.DIST" | "WEIBULL" => {
            let g = |i: usize| a.get(i).map(|v| v.as_number()).unwrap_or(0.0);
            let (x, alpha, beta) = (g(0), g(1), g(2));
            let cum = a.get(3).map(|v| v.as_number() != 0.0).unwrap_or(true);
            if x < 0.0 || alpha <= 0.0 || beta <= 0.0 {
                return Ok(Value::Error("#NUM!".into()));
            }
            let t = (x / beta).powf(alpha);
            Value::Number(if cum {
                1.0 - (-t).exp()
            } else {
                alpha / beta * (x / beta).powf(alpha - 1.0) * (-t).exp()
            })
        }
        "GAMMA.DIST" | "GAMMADIST" => {
            let g = |i: usize| a.get(i).map(|v| v.as_number()).unwrap_or(0.0);
            let (x, alpha, beta) = (g(0), g(1), g(2));
            let cum = a.get(3).map(|v| v.as_number() != 0.0).unwrap_or(true);
            if x < 0.0 || alpha <= 0.0 || beta <= 0.0 {
                return Ok(Value::Error("#NUM!".into()));
            }
            Value::Number(if cum {
                gamma_p(alpha, x / beta)
            } else if x == 0.0 {
                if alpha < 1.0 {
                    return Ok(Value::Error("#NUM!".into()));
                } else if alpha == 1.0 {
                    1.0 / beta
                } else {
                    0.0
                }
            } else {
                ((alpha - 1.0) * x.ln() - x / beta - ln_gamma(alpha) - alpha * beta.ln())
                    .exp()
            })
        }
        "GAMMA.INV" | "GAMMAINV" => {
            let g = |i: usize| a.get(i).map(|v| v.as_number()).unwrap_or(0.0);
            let (p, alpha, beta) = (g(0), g(1), g(2));
            if !(0.0..1.0).contains(&p) || alpha <= 0.0 || beta <= 0.0 {
                return Ok(Value::Error("#NUM!".into()));
            }
            match invert_cdf_pos(&|x| gamma_p(alpha, x / beta), p) {
                Some(x) => Value::Number(x),
                None => Value::Error("#NUM!".into()),
            }
        }
        "CHISQ.DIST" | "CHISQ.DIST.RT" | "CHIDIST" => {
            let g = |i: usize| a.get(i).map(|v| v.as_number()).unwrap_or(0.0);
            let (x, df) = (g(0), g(1).floor());
            let rt = name != "CHISQ.DIST";
            let cum =
                rt || a.get(2).map(|v| v.as_number() != 0.0).unwrap_or(true);
            if x < 0.0 || df < 1.0 {
                return Ok(Value::Error("#NUM!".into()));
            }
            let p = gamma_p(df / 2.0, x / 2.0);
            Value::Number(if rt {
                1.0 - p
            } else if cum {
                p
            } else if x == 0.0 {
                if df < 2.0 {
                    return Ok(Value::Error("#NUM!".into()));
                } else if df == 2.0 {
                    0.5
                } else {
                    0.0
                }
            } else {
                ((df / 2.0 - 1.0) * x.ln() - x / 2.0 - ln_gamma(df / 2.0)
                    - (df / 2.0) * 2f64.ln())
                    .exp()
            })
        }
        "CHISQ.INV" | "CHISQ.INV.RT" | "CHIINV" => {
            let g = |i: usize| a.get(i).map(|v| v.as_number()).unwrap_or(0.0);
            let (mut p, df) = (g(0), g(1).floor());
            if name != "CHISQ.INV" {
                p = 1.0 - p;
            }
            if !(0.0..1.0).contains(&p) || df < 1.0 {
                return Ok(Value::Error("#NUM!".into()));
            }
            match invert_cdf_pos(&|x| gamma_p(df / 2.0, x / 2.0), p) {
                Some(x) => Value::Number(x),
                None => Value::Error("#NUM!".into()),
            }
        }
        "POISSON.DIST" | "POISSON" => {
            let g = |i: usize| a.get(i).map(|v| v.as_number()).unwrap_or(0.0);
            let (x, m) = (g(0).floor(), g(1));
            let cum = a.get(2).map(|v| v.as_number() != 0.0).unwrap_or(true);
            if x < 0.0 || m < 0.0 {
                return Ok(Value::Error("#NUM!".into()));
            }
            Value::Number(if cum {
                1.0 - gamma_p(x + 1.0, m)
            } else if m == 0.0 {
                if x == 0.0 { 1.0 } else { 0.0 }
            } else {
                (x * m.ln() - m - ln_gamma(x + 1.0)).exp()
            })
        }
        "BINOM.DIST" | "BINOMDIST" => {
            let g = |i: usize| a.get(i).map(|v| v.as_number()).unwrap_or(0.0);
            let (k, n, p) = (g(0).floor(), g(1).floor(), g(2));
            let cum = a.get(3).map(|v| v.as_number() != 0.0).unwrap_or(true);
            if k < 0.0 || k > n || !(0.0..=1.0).contains(&p) {
                return Ok(Value::Error("#NUM!".into()));
            }
            let pmf = |k: f64| -> f64 {
                if p == 0.0 {
                    return if k == 0.0 { 1.0 } else { 0.0 };
                }
                if p == 1.0 {
                    return if k == n { 1.0 } else { 0.0 };
                }
                (ln_gamma(n + 1.0) - ln_gamma(k + 1.0) - ln_gamma(n - k + 1.0)
                    + k * p.ln()
                    + (n - k) * (1.0 - p).ln())
                    .exp()
            };
            Value::Number(if !cum {
                pmf(k)
            } else if k >= n {
                1.0
            } else {
                // P(X ≤ k) = I_{1-p}(n-k, k+1)
                beta_i(n - k, k + 1.0, 1.0 - p)
            })
        }
        "BINOM.INV" | "CRITBINOM" => {
            // 累積確率が基準以上になる最小の回数
            let g = |i: usize| a.get(i).map(|v| v.as_number()).unwrap_or(0.0);
            let (n, p, alpha) = (g(0).floor(), g(1), g(2));
            if n < 0.0 || !(0.0..=1.0).contains(&p) || !(0.0..=1.0).contains(&alpha) {
                return Ok(Value::Error("#NUM!".into()));
            }
            let mut c = 0.0;
            let mut ans = n;
            for k in 0..=n as i64 {
                let k = k as f64;
                c += (ln_gamma(n + 1.0) - ln_gamma(k + 1.0) - ln_gamma(n - k + 1.0)
                    + if p > 0.0 { k * p.ln() } else if k == 0.0 { 0.0 } else { f64::NEG_INFINITY }
                    + if p < 1.0 { (n - k) * (1.0 - p).ln() } else if k == n { 0.0 } else { f64::NEG_INFINITY })
                    .exp();
                if c >= alpha {
                    ans = k;
                    break;
                }
            }
            Value::Number(ans)
        }
        "VALUETOTEXT" => {
            // VALUETOTEXT(値, [形式]) — 0=簡潔・1=厳密(文字を引用符で囲む)
            let v = a.first().cloned().unwrap_or(Value::Empty);
            let strict = a.get(1).map(|v| v.as_number() != 0.0).unwrap_or(false);
            Value::Text(match &v {
                Value::Bool(b) => if *b { "TRUE" } else { "FALSE" }.into(),
                Value::Text(t) if strict => format!("\"{}\"", t.replace('"', "\"\"")),
                other => other.display(),
            })
        }
        "BINOM.DIST.RANGE" => {
            // 成功数が s から s2 の間に入る確率(s2 を省いたら s ちょうど)
            let g = |i: usize| a.get(i).map(|v| v.as_number()).unwrap_or(0.0);
            let (n, p, s) = (g(0).floor(), g(1), g(2).floor());
            let s2 = a.get(3).map(|v| v.as_number().floor()).unwrap_or(s);
            if n < 0.0 || !(0.0..=1.0).contains(&p) || s < 0.0 || s2 < s || s2 > n {
                return Ok(Value::Error("#NUM!".into()));
            }
            let mut sum = 0.0;
            let mut k = s;
            while k <= s2 {
                sum += (ln_gamma(n + 1.0) - ln_gamma(k + 1.0) - ln_gamma(n - k + 1.0)
                    + if p > 0.0 { k * p.ln() } else if k == 0.0 { 0.0 } else { f64::NEG_INFINITY }
                    + if p < 1.0 { (n - k) * (1.0 - p).ln() } else if k == n { 0.0 } else { f64::NEG_INFINITY })
                    .exp();
                k += 1.0;
            }
            Value::Number(sum)
        }
        "NEGBINOM.DIST" | "NEGBINOMDIST" => {
            // 失敗が f 回、成功が s 回になる確率
            let g = |i: usize| a.get(i).map(|v| v.as_number()).unwrap_or(0.0);
            let (f, s, p) = (g(0).floor(), g(1).floor(), g(2));
            let cum = a.get(3).map(|v| v.as_number() != 0.0).unwrap_or(false);
            if f < 0.0 || s < 1.0 || !(0.0..=1.0).contains(&p) {
                return Ok(Value::Error("#NUM!".into()));
            }
            Value::Number(if cum {
                beta_i(s, f + 1.0, p)
            } else {
                (ln_gamma(f + s) - ln_gamma(f + 1.0) - ln_gamma(s)
                    + s * p.ln()
                    + f * (1.0 - p).ln())
                    .exp()
            })
        }
        "HYPGEOM.DIST" | "HYPGEOMDIST" => {
            // 標本 n 個のうち当たりが k 個(母集団 nn 個・当たり kk 個)
            let g = |i: usize| a.get(i).map(|v| v.as_number()).unwrap_or(0.0);
            let (k, n, kk, nn) = (g(0).floor(), g(1).floor(), g(2).floor(), g(3).floor());
            let cum = a.get(4).map(|v| v.as_number() != 0.0).unwrap_or(false);
            let lo = (n + kk - nn).max(0.0);
            let hi = n.min(kk);
            if k < lo || k > hi || n < 0.0 || kk < 0.0 || nn < 1.0 || n > nn || kk > nn {
                return Ok(Value::Error("#NUM!".into()));
            }
            let lnc = |n: f64, k: f64| -> f64 {
                ln_gamma(n + 1.0) - ln_gamma(k + 1.0) - ln_gamma(n - k + 1.0)
            };
            let pmf =
                |k: f64| -> f64 { (lnc(kk, k) + lnc(nn - kk, n - k) - lnc(nn, n)).exp() };
            Value::Number(if cum {
                let mut sum = 0.0;
                let mut j = lo;
                while j <= k {
                    sum += pmf(j);
                    j += 1.0;
                }
                sum
            } else {
                pmf(k)
            })
        }
        "T.DIST" | "T.DIST.RT" | "T.DIST.2T" | "TDIST" => {
            let g = |i: usize| a.get(i).map(|v| v.as_number()).unwrap_or(0.0);
            let (x, df) = (g(0), g(1).floor());
            if df < 1.0 {
                return Ok(Value::Error("#NUM!".into()));
            }
            match name {
                "T.DIST" => {
                    let cum = a.get(2).map(|v| v.as_number() != 0.0).unwrap_or(true);
                    Value::Number(if cum {
                        t_cdf(x, df)
                    } else {
                        (ln_gamma((df + 1.0) / 2.0) - ln_gamma(df / 2.0)).exp()
                            / (df * std::f64::consts::PI).sqrt()
                            * (1.0 + x * x / df).powf(-(df + 1.0) / 2.0)
                    })
                }
                "T.DIST.RT" => Value::Number(1.0 - t_cdf(x, df)),
                _ => {
                    // 両側(x は正で渡す約束 — Excel と同じ)
                    if x < 0.0 {
                        return Ok(Value::Error("#NUM!".into()));
                    }
                    // TDIST(x, degrees, tails): 1 or 2 tails
                    let tails = if name == "TDIST" { g(2).trunc() } else { 2.0 };
                    if tails != 1.0 && tails != 2.0 {
                        return Ok(Value::Error("#NUM!".into()));
                    }
                    Value::Number(tails * (1.0 - t_cdf(x, df)))
                }
            }
        }
        "T.INV" | "T.INV.2T" | "TINV" => {
            let g = |i: usize| a.get(i).map(|v| v.as_number()).unwrap_or(0.0);
            let (p, df) = (g(0), g(1).floor());
            if !(0.0..=1.0).contains(&p) || p == 0.0 || df < 1.0 {
                return Ok(Value::Error("#NUM!".into()));
            }
            // 両側(T.INV.2T と古い TINV)は上側 p/2 の点
            let target = if name == "T.INV" { p } else { 1.0 - p / 2.0 };
            let mut hi = 1.0;
            for _ in 0..2000 {
                if t_cdf(hi, df) >= target && t_cdf(-hi, df) <= target {
                    break;
                }
                hi *= 2.0;
            }
            match bisect(&|x| t_cdf(x, df) - target, -hi, hi) {
                Some(x) => Value::Number(x),
                None => Value::Error("#NUM!".into()),
            }
        }
        "F.DIST" | "F.DIST.RT" | "FDIST" => {
            let g = |i: usize| a.get(i).map(|v| v.as_number()).unwrap_or(0.0);
            let (x, d1, d2) = (g(0), g(1).floor(), g(2).floor());
            if x < 0.0 || d1 < 1.0 || d2 < 1.0 {
                return Ok(Value::Error("#NUM!".into()));
            }
            let cdf = beta_i(d1 / 2.0, d2 / 2.0, d1 * x / (d1 * x + d2));
            if name == "F.DIST" {
                let cum = a.get(3).map(|v| v.as_number() != 0.0).unwrap_or(true);
                Value::Number(if cum {
                    cdf
                } else if x == 0.0 {
                    if d1 < 2.0 {
                        return Ok(Value::Error("#NUM!".into()));
                    } else if d1 == 2.0 {
                        1.0
                    } else {
                        0.0
                    }
                } else {
                    ((d1 / 2.0) * d1.ln() + (d2 / 2.0) * d2.ln()
                        + (d1 / 2.0 - 1.0) * x.ln()
                        - ((d1 + d2) / 2.0) * (d2 + d1 * x).ln()
                        - (ln_gamma(d1 / 2.0) + ln_gamma(d2 / 2.0)
                            - ln_gamma((d1 + d2) / 2.0)))
                        .exp()
                })
            } else {
                Value::Number(1.0 - cdf)
            }
        }
        "F.INV" | "F.INV.RT" | "FINV" => {
            let g = |i: usize| a.get(i).map(|v| v.as_number()).unwrap_or(0.0);
            let (mut p, d1, d2) = (g(0), g(1).floor(), g(2).floor());
            if name != "F.INV" {
                p = 1.0 - p;
            }
            if !(0.0..1.0).contains(&p) || d1 < 1.0 || d2 < 1.0 {
                return Ok(Value::Error("#NUM!".into()));
            }
            match invert_cdf_pos(&|x| beta_i(d1 / 2.0, d2 / 2.0, d1 * x / (d1 * x + d2)), p) {
                Some(x) => Value::Number(x),
                None => Value::Error("#NUM!".into()),
            }
        }
        "BETA.DIST" | "BETADIST" => {
            // BETA.DIST(x, α, β, 累積, [下限 A], [上限 B])
            let g = |i: usize| a.get(i).map(|v| v.as_number()).unwrap_or(0.0);
            let (x, al, be) = (g(0), g(1), g(2));
            // BETADIST has no "cumulative": its limits come right after alpha and beta
            let old = name == "BETADIST";
            // (an ods may have it as the sixth)
            let cum = a.get(if old { 5 } else { 3 }).map(|v| v.as_number() != 0.0).unwrap_or(true);
            let lo = a.get(if old { 3 } else { 4 }).map(|v| v.as_number()).unwrap_or(0.0);
            let hi = a.get(if old { 4 } else { 5 }).map(|v| v.as_number()).unwrap_or(1.0);
            if al <= 0.0 || be <= 0.0 || hi <= lo || x < lo || x > hi {
                return Ok(Value::Error("#NUM!".into()));
            }
            let t = (x - lo) / (hi - lo);
            Value::Number(if cum {
                beta_i(al, be, t)
            } else {
                ((al - 1.0) * t.ln() + (be - 1.0) * (1.0 - t).ln()
                    - (ln_gamma(al) + ln_gamma(be) - ln_gamma(al + be)))
                    .exp()
                    / (hi - lo)
            })
        }
        "BETA.INV" | "BETAINV" => {
            let g = |i: usize| a.get(i).map(|v| v.as_number()).unwrap_or(0.0);
            let (p, al, be) = (g(0), g(1), g(2));
            let lo = a.get(3).map(|v| v.as_number()).unwrap_or(0.0);
            let hi = a.get(4).map(|v| v.as_number()).unwrap_or(1.0);
            if !(0.0..=1.0).contains(&p) || p == 0.0 || al <= 0.0 || be <= 0.0 || hi <= lo {
                return Ok(Value::Error("#NUM!".into()));
            }
            if p == 1.0 {
                return Ok(Value::Number(hi));
            }
            match bisect(&|t| beta_i(al, be, t) - p, 0.0, 1.0) {
                Some(t) => Value::Number(lo + t * (hi - lo)),
                None => Value::Error("#NUM!".into()),
            }
        }
        "CONFIDENCE.NORM" | "CONFIDENCE" | "CONFIDENCE.T" => {
            // 信頼区間の幅の半分
            let g = |i: usize| a.get(i).map(|v| v.as_number()).unwrap_or(0.0);
            let (alpha, sd, n) = (g(0), g(1), g(2).floor());
            if !(0.0..1.0).contains(&alpha) || alpha == 0.0 || sd <= 0.0 || n < 1.0 {
                return Ok(Value::Error("#NUM!".into()));
            }
            if name == "CONFIDENCE.T" {
                if n < 2.0 {
                    return Ok(Value::Error("#DIV/0!".into()));
                }
                let df = n - 1.0;
                let target = 1.0 - alpha / 2.0;
                let mut hi = 1.0;
                for _ in 0..2000 {
                    if t_cdf(hi, df) >= target {
                        break;
                    }
                    hi *= 2.0;
                }
                return Ok(match bisect(&|x| t_cdf(x, df) - target, 0.0, hi) {
                    Some(t) => Value::Number(t * sd / n.sqrt()),
                    None => Value::Error("#NUM!".into()),
                });
            }
            match probit(1.0 - alpha / 2.0) {
                Some(z) => Value::Number(z * sd / n.sqrt()),
                None => Value::Error("#NUM!".into()),
            }
        }
        // The empty text that a formula answers counts too (18.17.7.52)
        "COUNTBLANK" => Value::Number(
            a.iter().filter(|v| v.is_empty() || matches!(v, Value::Text(t) if t.is_empty())).count() as f64),
        "SUMSQ" => Value::Number(nums(&a).iter().map(|x| x * x).sum()),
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
            let ns: Vec<i64> = nums(&a).iter().map(|x| x.abs().floor() as i64).collect();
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
            let ns = nums(&a);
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
        "T" => match a.first() {
            Some(Value::Text(s)) => Value::Text(s.clone()),
            Some(e @ Value::Error(_)) => e.clone(),
            _ => Value::Text(String::new()),
        },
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
        "PROPER" => {
            let s = a.first().map(|v| v.display()).unwrap_or_default();
            let mut out = String::new();
            let mut head = true;
            for c in s.chars() {
                if c.is_alphabetic() {
                    out.extend(if head { c.to_uppercase().collect::<Vec<_>>() }
                               else { c.to_lowercase().collect() });
                    head = false;
                } else {
                    out.push(c);
                    head = true;
                }
            }
            Value::Text(out)
        }
        "EXACT" => Value::Bool(
            a.first().map(|v| v.display()) == a.get(1).map(|v| v.display())),
        "CLEAN" => Value::Text(
            a.first().map(|v| v.display()).unwrap_or_default()
                .chars().filter(|c| !c.is_control()).collect()),
        "FIXED" | "YEN" | "DOLLAR" => {
            // 数を文字にする(桁区切りつき)。YEN は ¥、DOLLAR は $ を頭に
            let x = a.first().map(|v| v.as_number()).unwrap_or(0.0);
            let dec = a.get(1).map(|v| v.as_number()).unwrap_or(2.0) as i32;
            let no_comma = name == "FIXED"
                && a.get(2).map(|v| v.as_number() != 0.0).unwrap_or(false);
            let code = match (name, no_comma) {
                (_, true) => format!("0.{}", "0".repeat(dec.max(0) as usize)),
                ("YEN", _) => format!("¥#,##0{}", if dec > 0 {
                    format!(".{}", "0".repeat(dec as usize)) } else { String::new() }),
                ("DOLLAR", _) => format!("$#,##0.{}", "0".repeat(dec.max(0) as usize)),
                _ => format!("#,##0{}", if dec > 0 {
                    format!(".{}", "0".repeat(dec as usize)) } else { String::new() }),
            };
            // 桁数が負なら、その桁で丸める(FIXED(-2) は百の位)
            let x = if dec < 0 {
                crate::round15::round_at(x, dec)
            } else {
                x
            };
            Value::Text(format_value(&Value::Number(x), Some(&code), date1904))
        }
        "NUMBERVALUE" => {
            // NUMBERVALUE(文字列, [小数点], [桁区切り])
            let s = a.first().map(|v| v.display()).unwrap_or_default();
            let dec = a.get(1).map(|v| v.display()).unwrap_or_else(|| ".".into());
            let grp = a.get(2).map(|v| v.display()).unwrap_or_else(|| ",".into());
            let t: String = s
                .trim()
                .chars()
                .filter(|c| !grp.contains(*c) && !c.is_whitespace())
                .map(|c| if dec.contains(c) { '.' } else { c })
                .collect();
            // Nothing at all is 0, and every percent sign at the end divides by 100 (18.17.7.224)
            let bare = t.trim_end_matches('%');
            match bare.parse::<f64>() {
                _ if t.is_empty() => Value::Number(0.0),
                Ok(n) => Value::Number(n / 100f64.powi((t.len() - bare.len()) as i32)),
                Err(_) => Value::Error("#VALUE!".into()),
            }
        }
        // バイト数の一族。**日本の古い帳票の定番** — 全角は2、半角(ASCII と
        // 半角カナ)は1と数える(Excel の日本語ロケールと同じ数え方)
        "LENB" => Value::Number(
            a.first().map(|v| v.display()).unwrap_or_default()
                .chars().map(jchar_width).sum::<usize>() as f64),
        "LEFTB" | "RIGHTB" | "MIDB" => {
            let s = a.first().map(|v| v.display()).unwrap_or_default();
            let ch: Vec<char> = s.chars().collect();
            // LEFTB and RIGHTB take one byte when no number is given
            let n = |i: usize| a.get(i).map(|v| v.as_number() as usize).unwrap_or(usize::from(name != "MIDB"));
            let take_bytes = |it: &mut dyn Iterator<Item = &char>, budget: usize| -> String {
                let mut used = 0;
                let mut out = String::new();
                for c in it {
                    let w = jchar_width(*c);
                    if used + w > budget {
                        break;
                    }
                    used += w;
                    out.push(*c);
                }
                out
            };
            Value::Text(match name {
                "LEFTB" => take_bytes(&mut ch.iter(), n(1)),
                "RIGHTB" => {
                    // 後ろから測って、前から出す
                    let total: usize = ch.iter().map(|c| jchar_width(*c)).sum();
                    let skip = total.saturating_sub(n(1));
                    let mut used = 0;
                    ch.iter()
                        .skip_while(|c| {
                            used += jchar_width(**c);
                            used <= skip
                        })
                        .collect()
                }
                _ => {
                    // MIDB(文字列, 始まり, 数)。始まりは1起点のバイト位置
                    let start = n(1).saturating_sub(1);
                    let mut used = 0;
                    let rest: Vec<&char> = ch
                        .iter()
                        .skip_while(|c| {
                            if used < start {
                                used += jchar_width(**c);
                                true
                            } else {
                                false
                            }
                        })
                        .collect();
                    take_bytes(&mut rest.into_iter(), n(2))
                }
            })
        }
        "FINDB" | "SEARCHB" => {
            // FIND/SEARCH のバイト版 — 答えは1起点のバイト位置。
            // SEARCHB は大文字小文字を見ない(SEARCH と同じ)
            let (mut needle, mut hay) = (
                a.first().map(|v| v.display()).unwrap_or_default(),
                a.get(1).map(|v| v.display()).unwrap_or_default(),
            );
            if name == "SEARCHB" {
                needle = needle.to_lowercase();
                hay = hay.to_lowercase();
            }
            let start = (a.get(2).map(|v| v.as_number()).unwrap_or(1.0) as usize).max(1);
            let ch: Vec<char> = hay.chars().collect();
            let nch: Vec<char> = needle.chars().collect();
            if nch.is_empty() {
                return Ok(Value::Number(start as f64));
            }
            // 開始位置(バイト)まで進めてから、1文字ずつ照らす
            let mut byte_pos = 1usize;
            let mut i = 0usize;
            while i < ch.len() && byte_pos < start {
                byte_pos += jchar_width(ch[i]);
                i += 1;
            }
            let mut ans = None;
            while i + nch.len() <= ch.len() {
                if ch[i..i + nch.len()] == nch[..] {
                    ans = Some(byte_pos);
                    break;
                }
                byte_pos += jchar_width(ch[i]);
                i += 1;
            }
            match ans {
                Some(b) => Value::Number(b as f64),
                None => Value::Error("#VALUE!".into()),
            }
        }
        "REPLACEB" => {
            // REPLACE のバイト版 — 開始位置と数え方がバイト。
            // 文字の途中に掛かる指定は、その文字ごと置き換える
            let src: Vec<char> = a.first().map(|v| v.display()).unwrap_or_default().chars().collect();
            let start = a.get(1).map(|v| v.as_number()).unwrap_or(1.0);
            let n = a.get(2).map(|v| v.as_number()).unwrap_or(0.0);
            let new = a.get(3).map(|v| v.display()).unwrap_or_default();
            if start < 1.0 || n < 0.0 {
                return Ok(Value::Error("#VALUE!".into()));
            }
            let (start, n) = (start as usize, n as usize);
            let mut out = String::new();
            let mut used = 0usize;
            let mut i = 0usize;
            // 開始バイトより前に収まる文字は残す
            while i < src.len() && used + jchar_width(src[i]) < start {
                out.push(src[i]);
                used += jchar_width(src[i]);
                i += 1;
            }
            out.push_str(&new);
            // 置き換えるバイト数ぶんの文字を飛ばす
            let end = start - 1 + n;
            while i < src.len() && used < end {
                used += jchar_width(src[i]);
                i += 1;
            }
            out.extend(&src[i..]);
            Value::Text(out)
        }
        // 全角と半角(日本語一級の道具)
        "ASC" => Value::Text(asc_hankaku(&a.first().map(|v| v.display()).unwrap_or_default())),
        "JIS" | "DBCS" => {
            Value::Text(jis_zenkaku(&a.first().map(|v| v.display()).unwrap_or_default()))
        }
        "DATESTRING" => {
            // 通し番号 → 和暦の文字(令和08年08月05日)。明治より前は西暦で
            let serial = a.first().map(|v| v.as_number()).unwrap_or(0.0) as i64;
            Value::Text(wareki(serial, ep))
        }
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
        "DAYS" => {
            let end = a.first().map(|v| v.as_number()).unwrap_or(0.0);
            let start = a.get(1).map(|v| v.as_number()).unwrap_or(0.0);
            Value::Number(end - start)
        }
        "DAYS360" => {
            // DAYS360(開始日, 終了日, [方式])。方式 FALSE(既定)= 米国方式、
            // TRUE = ヨーロッパ方式
            let s = a.first().map(|v| v.as_number()).unwrap_or(0.0) as i64;
            let e = a.get(1).map(|v| v.as_number()).unwrap_or(0.0) as i64;
            let european = a.get(2).map(|v| v.as_number() != 0.0).unwrap_or(false);
            Value::Number(days360(s, e, ep, european) as f64)
        }
        "YEARFRAC" => {
            // 基準 0=30/360 米国(既定) 1=実際の日数/実際の年の日数 2=/360
            // 3=/365 4=30/360 ヨーロッパ。開始日と終了日が逆でも正の値(Excel と同じ)
            let s0 = a.first().map(|v| v.as_number()).unwrap_or(0.0) as i64;
            let e0 = a.get(1).map(|v| v.as_number()).unwrap_or(0.0) as i64;
            let (s, e) = (s0.min(e0), s0.max(e0));
            let basis = a.get(2).map(|v| v.as_number()).unwrap_or(0.0) as i64;
            let days = (e - s) as f64;
            let (sy, sm, sd) = civil_from_serial(s, ep);
            let (ey, em, ed) = civil_from_serial(e, ep);
            let year_len = |y: i64| if is_leap(y) { 366.0 } else { 365.0 };
            Value::Number(match basis {
                1 => {
                    // 同じ年ならその年の日数。1年以内なら、間に 2月29日 が
                    // あるとき 366、無ければ 365。1年を超えるなら、またぐ
                    // 年の日数の平均(Excel と同じ)
                    let within_a_year =
                        ey == sy + 1 && (em < sm || (em == sm && ed <= sd));
                    let denom = if sy == ey {
                        year_len(sy)
                    } else if within_a_year {
                        let leap_day = (is_leap(sy) && sm <= 2)
                            || (is_leap(ey) && (em > 2 || (em == 2 && ed == 29)));
                        if leap_day { 366.0 } else { 365.0 }
                    } else {
                        (sy..=ey).map(year_len).sum::<f64>() / (ey - sy + 1) as f64
                    };
                    days / denom
                }
                2 => days / 360.0,
                3 => days / 365.0,
                4 => days360(s, e, ep, true) as f64 / 360.0,
                _ => {
                    // 米国(NASD)方式。開始日が 2月の最終日なら 30 日、
                    // 終了日も 2月の最終日ならそれも 30 日。31 日は 30 日に
                    // (終了日は開始日が 30 日のときだけ)
                    let (mut sd, mut ed) = (sd, ed);
                    if is_feb_end(sy, sm, sd) {
                        sd = 30;
                        if is_feb_end(ey, em, ed) {
                            ed = 30;
                        }
                    }
                    if sd == 31 {
                        sd = 30;
                    }
                    if ed == 31 && sd == 30 {
                        ed = 30;
                    }
                    ((ey - sy) * 360 + (em - sm) * 30 + (ed - sd)) as f64 / 360.0
                }
            })
        }
        "WEEKNUM" => {
            // WEEKNUM(日付, [基準])。基準 1(既定)は日曜始まり、2 は月曜始まり、
            // 11〜17 は月曜〜日曜始まり、21 は ISO 8601(月曜始まりで、木曜を
            // 含む週が第1週)。1 月 1 日を含む週が第1週です(Excel と同じ)
            let serial = a.first().map(|v| v.as_number()).unwrap_or(0.0) as i64;
            let kind = a.get(1).map(|v| v.as_number()).unwrap_or(1.0) as i64;
            if kind == 21 {
                return Ok(Value::Number(iso_weeknum(serial, ep) as f64));
            }
            let Some(start) = week_start(kind).filter(|_| kind != 3) else {
                return Ok(Value::Error("#NUM!".into()));
            };
            let (y, _, _) = civil_from_serial(serial, ep);
            let jan1 = date_serial_at(y, 1, 1, ep);
            let head = (weekday0(jan1, ep) - start).rem_euclid(7);
            // Floor division: serial 0 (the fictitious 1900-01-00) is week 0, as in Excel
            Value::Number(((serial - jan1 + head).div_euclid(7) + 1) as f64)
        }
        "ISOWEEKNUM" => {
            // ISO 8601: 木曜を含む週がその年の第1週
            let serial = a.first().map(|v| v.as_number()).unwrap_or(0.0) as i64;
            Value::Number(iso_weeknum(serial, ep) as f64)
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
        "FORECAST.ETS" | "FORECAST.ETS.CONFINT" | "FORECAST.ETS.SEASONALITY" | "FORECAST.ETS.STAT" => {
            ets::eval(name, &args, date1904).unwrap_or_else(|| Value::Error("#NAME?".into()))
        }
        "PY" => Value::Error("#PY単独".into()), // =PY(…) はセル単独でだけ使える
        // Not a built-in function: a custom function written in Rust or
        // registered from Python, if one has that name (built-ins come first
        // and cannot be replaced)
        _ => match super::gc::eval(name, &args, date1904) {
            // Taken from GridCraft (calc/gc): a grid answer gives its top-left element here
            Some(super::gc::Answer::Scalar(v)) => v,
            Some(super::gc::Answer::Grid(g)) => {
                g.into_iter().next().and_then(|r| r.into_iter().next()).unwrap_or(Value::Empty)
            }
            None => match super::custom::find(name) {
                Some(f) => f.call(&a, &super::custom::Ctx { date1904 }),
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

//! Functions that answer an array: SORT, FILTER, UNIQUE, VSTACK and the others.
//!
//! An argument that is left out between two commas (`SORT(A1:C9,,-1)`) has its default, as in
//! Excel. The rules are those of the function pages of Microsoft Support (read 2026-12-28).
use super::text::Delimiters;
use super::*;

type Rows = Vec<Vec<Value>>;

/// More cells than this are not calculated
const MOST: f64 = 200_000.0;

pub(in crate::calc) fn array_call(name: &str, args: Vec<Arg>) -> Result<Rows, Value> {
    let a = Given(&args);
    match name {
        "SEQUENCE" => sequence(a),
        "RANDARRAY" => rand_array(a),
        "MODE.MULT" => modes(&args),
        "UNIQUE" => unique(a),
        "SORT" => sort(a),
        "SORTBY" => sort_by(a),
        "FILTER" => filter(a),
        "TEXTSPLIT" => text_split(a),
        "VSTACK" => Ok(stacked(args.iter().map(rows_of).collect())),
        "HSTACK" => Ok(transpose(stacked(args.iter().map(|g| transpose(rows_of(g))).collect()))),
        "TAKE" | "DROP" => take_or_drop(name == "TAKE", a),
        "TOCOL" | "TOROW" => in_a_line(name == "TOCOL", a),
        "TRANSPOSE" => Ok(transpose(a.rows(0)?)),
        // Functions taken from GridCraft (regression, MMULT ...) that answer a grid
        _ => match super::super::gc::eval(name, &args, false) {
            Some(super::super::gc::Answer::Grid(g)) => Ok(g),
            Some(super::super::gc::Answer::Scalar(Value::Error(e))) => Err(Value::Error(e)),
            Some(super::super::gc::Answer::Scalar(v)) => Ok(vec![vec![v]]),
            None => Err(error("#NAME?")),
        },
    }
}

fn error(s: &str) -> Value {
    Value::Error(s.into())
}

fn wrong() -> Value {
    error("#VALUE!")
}

/// The arguments of the call
#[derive(Clone, Copy)]
struct Given<'a>(&'a [Arg]);

impl<'a> Given<'a> {
    fn get(self, i: usize) -> Option<&'a Arg> {
        self.0.get(i).filter(|g| !g.left_out())
    }

    fn rows(self, i: usize) -> Result<Rows, Value> {
        self.get(i).map(rows_of).ok_or_else(wrong)
    }

    fn num(self, i: usize, left_out: f64) -> Result<f64, Value> {
        self.get(i).map_or(Ok(left_out), |g| number(&g.first()))
    }

    fn flag(self, i: usize) -> Result<bool, Value> {
        self.num(i, 0.0).map(|n| n != 0.0)
    }
}

fn number(v: &Value) -> Result<f64, Value> {
    match v {
        Value::Error(_) => Err(v.clone()),
        Value::Text(t) => t.trim().parse().map_err(|_| wrong()),
        v => Ok(v.as_number()),
    }
}

/// The rows of a range. The union of several is no array: `#VALUE!`
fn rows_of(a: &Arg) -> Rows {
    match a {
        Arg::One(v) | Arg::Cell(v) => vec![vec![v.clone()]],
        Arg::Rect(_, vals) if vals.is_empty() => vec![vec![Value::Empty]],
        Arg::Rect(w, vals) => vals.chunks((*w).max(1) as usize).map(|r| r.to_vec()).collect(),
        Arg::Union(..) => vec![vec![wrong()]],
    }
}

fn transpose(rows: Rows) -> Rows {
    let w = rows.iter().map(|r| r.len()).max().unwrap_or(0);
    (0..w).map(|c| rows.iter().map(|r| r.get(c).cloned().unwrap_or(Value::Empty)).collect()).collect()
}

/// An array without a cell is `#CALC!`
fn some(rows: Rows) -> Result<Rows, Value> {
    if rows.first().is_none_or(|r| r.is_empty()) { Err(error("#CALC!")) } else { Ok(rows) }
}

/// The size that is asked for; `#NUM!` when there is no such array
fn size(rows: f64, cols: f64) -> Result<(usize, usize), Value> {
    let fits = rows >= 1.0 && cols >= 1.0 && rows.trunc() * cols.trunc() <= MOST;
    fits.then_some((rows as usize, cols as usize)).ok_or_else(|| error("#NUM!"))
}

/// SEQUENCE([rows], [columns], [start], [step]), each 1 when it is left out
fn sequence(a: Given) -> Result<Rows, Value> {
    let (h, w) = size(a.num(0, 1.0)?, a.num(1, 1.0)?)?;
    let (start, step) = (a.num(2, 1.0)?, a.num(3, 1.0)?);
    Ok((0..h).map(|r| (0..w).map(|c| Value::Number(start + step * (r * w + c) as f64)).collect()).collect())
}

/// RANDARRAY([rows], [columns], [min], [max], [whole numbers])
fn rand_array(a: Given) -> Result<Rows, Value> {
    let (h, w) = size(a.num(0, 1.0)?, a.num(1, 1.0)?)?;
    let (lo, hi, whole) = (a.num(2, 0.0)?, a.num(3, 1.0)?, a.flag(4)?);
    if lo > hi || whole && (lo.fract() != 0.0 || hi.fract() != 0.0) {
        return Err(wrong());
    }
    let one = || if whole { lo + (rand01() * (hi - lo + 1.0)).floor().min(hi - lo) } else { lo + (hi - lo) * rand01() };
    Ok((0..h).map(|_| (0..w).map(|_| Value::Number(one())).collect()).collect())
}

/// MODE.MULT: the numbers that are there most often, one below the other in the order they come.
/// `#N/A` when none is there twice
fn modes(args: &[Arg]) -> Result<Rows, Value> {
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
        return Err(error("#N/A"));
    }
    Ok(counts.into_iter().filter(|(_, c)| *c == best).map(|(n, _)| vec![Value::Number(n)]).collect())
}

/// UNIQUE(array, [compare the columns], [only what is there once]). Text is the same without
/// regard to case; the number 1 and the text "1" are not the same
fn unique(a: Given) -> Result<Rows, Value> {
    let (by_col, once) = (a.flag(1)?, a.flag(2)?);
    let rows = if by_col { transpose(a.rows(0)?) } else { a.rows(0)? };
    let key = |row: &Vec<Value>| -> Vec<(u8, String)> {
        row.iter().map(|v| (kind(v), if let Value::Number(n) = v { n.to_string() } else { v.display().to_lowercase() })).collect()
    };
    let mut count: std::collections::HashMap<_, usize> = Default::default();
    for row in &rows {
        *count.entry(key(row)).or_insert(0) += 1;
    }
    let mut seen = HashSet::new();
    let out: Rows = rows.into_iter().filter(|row| {
        let k = key(row);
        (!once || count[&k] == 1) && seen.insert(k)
    })
    .collect();
    some(out).map(|out| if by_col { transpose(out) } else { out })
}

/// The kinds of values in the order that Excel sorts them
fn kind(v: &Value) -> u8 {
    match v {
        Value::Text(_) => 1,
        Value::Bool(_) => 2,
        Value::Error(_) => 3,
        Value::Empty => 4,
        _ => 0,
    }
}

/// The order of two keys. Empty cells come last in either direction
fn order(x: &Value, y: &Value, down: bool) -> std::cmp::Ordering {
    let o = kind(x).cmp(&kind(y));
    if x.is_empty() || y.is_empty() {
        return o;
    }
    let o = o.then_with(|| if kind(x) == 3 { std::cmp::Ordering::Equal } else { compare_values(x, y) });
    if down { o.reverse() } else { o }
}

/// 1 is ascending and -1 descending; nothing else is allowed
fn descending(v: &Value) -> Result<bool, Value> {
    match number(v)? {
        1.0 => Ok(false),
        -1.0 => Ok(true),
        _ => Err(wrong()),
    }
}

/// The rows in the order of their keys, one list of values with its direction after the other
fn sorted(rows: Rows, keys: &[(Vec<Value>, bool)]) -> Rows {
    let mut at: Vec<usize> = (0..rows.len()).collect();
    at.sort_by(|x, y| {
        let by = |k: &(Vec<Value>, bool)| order(&k.0[*x], &k.0[*y], k.1);
        keys.iter().map(by).find(|o| o.is_ne()).unwrap_or(std::cmp::Ordering::Equal)
    });
    at.into_iter().map(|i| rows[i].clone()).collect()
}

/// SORT(array, [sort index], [order], [by column]). The index and the order may be arrays, for
/// several keys: `SORT(A1:C9,{1,3},{1,-1})`
fn sort(a: Given) -> Result<Rows, Value> {
    let by_col = a.flag(3)?;
    let rows = if by_col { transpose(a.rows(0)?) } else { a.rows(0)? };
    let w = rows.first().map_or(0, |r| r.len());
    let index = a.get(1).map_or_else(|| vec![Value::Number(1.0)], |g| g.values().to_vec());
    let down = a.get(2).map_or_else(|| vec![Value::Number(1.0)], |g| g.values().to_vec());
    if down.len() != 1 && down.len() != index.len() {
        return Err(wrong());
    }
    let mut keys = Vec::new();
    for (i, k) in index.iter().enumerate() {
        let k = number(k)? as usize;
        if k == 0 || k > w {
            return Err(wrong());
        }
        let column = rows.iter().map(|r| r[k - 1].clone()).collect();
        keys.push((column, descending(down.get(i).unwrap_or(&down[0]))?));
    }
    let rows = sorted(rows, &keys);
    Ok(if by_col { transpose(rows) } else { rows })
}

/// SORTBY(array, by, [order], [by, order]…). A column sorts the rows, a row sorts the columns
fn sort_by(a: Given) -> Result<Rows, Value> {
    let rows = a.rows(0)?;
    let (h, w) = (rows.len(), rows.first().map_or(0, |r| r.len()));
    let (mut keys, mut across) = (Vec::new(), None);
    for i in (1..a.0.len().max(2)).step_by(2) {
        let by = a.rows(i)?;
        let flat = match (by.len(), by[0].len()) {
            (n, 1) if n == h => false,
            (1, n) if n == w => true,
            _ => return Err(wrong()),
        };
        if across.replace(flat).is_some_and(|x| x != flat) {
            return Err(wrong());
        }
        let down = a.get(i + 1).map_or(Ok(false), |g| descending(&g.first()))?;
        keys.push((by.into_iter().flatten().collect::<Vec<Value>>(), down));
    }
    if across == Some(true) { Ok(transpose(sorted(transpose(rows), &keys))) } else { Ok(sorted(rows, &keys)) }
}

/// FILTER(array, include, [if empty]). `include` has one value for each row, or for each column
fn filter(a: Given) -> Result<Rows, Value> {
    let rows = a.rows(0)?;
    let include = a.rows(1)?;
    let (h, w) = (rows.len(), rows.first().map_or(0, |r| r.len()));
    let by_row = include.len() == h && include[0].len() == 1;
    if !by_row && !(include.len() == 1 && include[0].len() == w) {
        return Err(wrong());
    }
    let mut taken = Vec::new();
    for v in include.iter().flatten() {
        taken.push(match v {
            Value::Error(_) => return Err(v.clone()),
            Value::Text(t) if t.eq_ignore_ascii_case("TRUE") => true,
            Value::Text(t) if t.eq_ignore_ascii_case("FALSE") => false,
            Value::Text(_) => return Err(wrong()),
            v => v.as_number() != 0.0,
        });
    }
    let of = |i: usize| taken[i];
    let out: Rows = if by_row {
        rows.into_iter().enumerate().filter(|(i, _)| of(*i)).map(|(_, r)| r).collect()
    } else {
        rows.into_iter().map(|r| r.into_iter().enumerate().filter(|(i, _)| of(*i)).map(|(_, v)| v).collect()).collect()
    };
    some(out).or_else(|e| a.0.get(2).map(rows_of).ok_or(e))
}

/// TEXTSPLIT(text, column delimiter, [row delimiter], [leave out empty], [match mode], [pad
/// with]). A row with fewer texts than the longest is filled up
fn text_split(a: Given) -> Result<Rows, Value> {
    let s: Vec<char> = match a.0.first().map(|g| g.first()) {
        Some(e @ Value::Error(_)) => return Err(e),
        v => v.unwrap_or(Value::Empty).display().chars().collect(),
    };
    let (leave_out, fold) = (a.flag(3)?, a.flag(4)?);
    let (of_cols, of_rows) = (Delimiters::of(a.get(1), fold), Delimiters::of(a.get(2), fold));
    if of_cols.is_empty() && of_rows.is_empty() {
        return Err(wrong());
    }
    fn split<'s>(s: &'s [char], by: &Delimiters) -> Vec<&'s [char]> {
        let mut from = 0;
        let mut out: Vec<&[char]> = by.places(s).into_iter().map(|(a, z)| &s[std::mem::replace(&mut from, z)..a]).collect();
        out.push(&s[from..]);
        out
    }
    let mut out = Vec::new();
    for line in split(&s, &of_rows) {
        let row: Vec<Value> = split(line, &of_cols).into_iter()
            .filter(|c| !(leave_out && c.is_empty()))
            .map(|c| Value::Text(c.iter().collect()))
            .collect();
        if !row.is_empty() {
            out.push(row);
        }
    }
    if out.is_empty() {
        out.push(vec![Value::Text(String::new())]);
    }
    let pad = a.0.get(5).map_or_else(|| error("#N/A"), |g| g.first());
    Ok(filled_up(out, &pad))
}

/// Rows of the same length: the missing cells are `with`
fn filled_up(mut rows: Rows, with: &Value) -> Rows {
    let w = rows.iter().map(|r| r.len()).max().unwrap_or(0);
    rows.iter_mut().for_each(|r| r.resize(w, with.clone()));
    rows
}

/// VSTACK: one array below the other. A narrower one is filled up with `#N/A`
fn stacked(parts: Vec<Rows>) -> Rows {
    filled_up(parts.into_iter().flatten().collect(), &error("#N/A"))
}

/// TAKE and DROP (array, [rows], [columns]). A number below 0 counts from the end
fn take_or_drop(take: bool, a: Given) -> Result<Rows, Value> {
    let part = |len: usize, n: Option<&Arg>| -> Result<std::ops::Range<usize>, Value> {
        let Some(n) = n else { return Ok(0..len) };
        let n = number(&n.first())?;
        let k = (n.abs() as usize).min(len);
        // What is taken from the start is what is left when the rest is dropped from the end
        Ok(match (take, n >= 0.0) {
            (true, true) => 0..k,
            (true, false) => len - k..len,
            (false, true) => k..len,
            (false, false) => 0..len - k,
        })
    };
    let rows = a.rows(0)?;
    let down = part(rows.len(), a.get(1))?;
    let across = part(rows.first().map_or(0, |r| r.len()), a.get(2))?;
    some(rows[down].iter().map(|r| r[across.clone()].to_vec()).collect())
}

/// TOCOL and TOROW (array, [ignore], [scan by column]): 1 leaves out empty cells, 2 errors, 3 both
fn in_a_line(down: bool, a: Given) -> Result<Rows, Value> {
    let ignore = a.num(1, 0.0)?.trunc();
    if !(0.0..=3.0).contains(&ignore) {
        return Err(wrong());
    }
    let (empty, errors) = (ignore == 1.0 || ignore == 3.0, ignore >= 2.0);
    let rows = if a.flag(2)? { transpose(a.rows(0)?) } else { a.rows(0)? };
    let left_out = |v: &Value| empty && v.is_empty() || errors && matches!(v, Value::Error(_));
    let line: Vec<Value> = rows.into_iter().flatten().filter(|v| !left_out(v)).collect();
    some(if down { line.into_iter().map(|v| vec![v]).collect() } else { vec![line] })
}

/// XLOOKUP whose answer is a whole row or column of a range with several of them. `None`: the
/// call answers one value
pub(in crate::calc) fn lookup_line(args: &[Arg]) -> Option<Result<Rows, Value>> {
    let (hay, back) = (args.get(1)?, args.get(2)?);
    let (key, hay_rows, rows) = (args.first()?.first(), rows_of(hay), rows_of(back));
    let (h, w) = (rows.len(), rows.first()?.len());
    let upright = hay_rows[0].len() == 1 && hay_rows.len() == h && w > 1;
    if !upright && !(hay_rows.len() == 1 && hay_rows[0].len() == w && h > 1) {
        return None;
    }
    let a = Given(args);
    let found = || -> Result<Rows, Value> {
        if let Value::Error(_) = key {
            return Err(key.clone());
        }
        let (mode, direction) = (a.num(4, 0.0)?, a.num(5, 1.0)?);
        if !xlookup_modes_ok(mode, direction) {
            return Err(wrong());
        }
        match xlookup_find(hay.values(), &key, mode, direction) {
            Some(i) if upright => Ok(vec![rows[i].clone()]),
            Some(i) => Ok(rows.iter().map(|r| vec![r[i].clone()]).collect()),
            None => a.get(3).map(rows_of).ok_or_else(|| error("#N/A")),
        }
    };
    Some(found())
}

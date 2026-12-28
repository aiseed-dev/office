//! **式を読む。** 字句に割り、構文の木を辿りながらその場で畳む。
//!
//! 参照(`A1` `Sheet2!B3` `表[列]`)の解決もここ。

use std::collections::HashMap;

use crate::grid::Grid;
use crate::{Pos, Value};

use super::funcs::*;

// ---------- 字句 ----------

/// 列全体の参照(`A:B`)の終わりの行。Excel の最大行(1,048,576 行)の添字。
/// 値を取り出すときは [`clamp_span`] で中身のある所まで縮めます
pub const WHOLE_ROWS: u32 = 1_048_575;
/// 行全体の参照(`1:3`)の終わりの列。Excel の最大列(16,384 列)の添字
pub const WHOLE_COLS: u32 = 16_383;

/// `A1:B3` のほか、**列全体 `A:B` と行全体 `1:3`** も (始点, 終点) にする。
/// 前は列全体が字句で落ちて #ERROR! になり、`VLOOKUP(A7,前月!A:B,2,FALSE)` の
/// ような他所の xlsx で並の頻度の式が計算できなかった(2026-09-08、Excel と
/// 並べて見つけた。棚卸表)
pub(super) fn span_pair(w1: &str, w2: &str) -> Option<(Pos, Pos)> {
    if let (Some(a), Some(z)) = (Pos::parse(w1), Pos::parse(w2)) {
        return Some((a, z));
    }
    let strip = |s: &str| s.trim().chars().filter(|c| *c != '$').collect::<String>();
    let (s1, s2) = (strip(w1), strip(w2));
    if s1.is_empty() || s2.is_empty() {
        return None;
    }
    if s1.chars().all(|c| c.is_ascii_alphabetic()) && s2.chars().all(|c| c.is_ascii_alphabetic()) {
        let a = Pos::parse(&format!("{s1}1"))?;
        let z = Pos::parse(&format!("{s2}1"))?;
        return Some((Pos::new(0, a.col.min(z.col)), Pos::new(WHOLE_ROWS, a.col.max(z.col))));
    }
    if let (Ok(r1), Ok(r2)) = (s1.parse::<u32>(), s2.parse::<u32>()) {
        if r1 >= 1 && r2 >= 1 {
            return Some((Pos::new(r1.min(r2) - 1, 0), Pos::new(r1.max(r2) - 1, WHOLE_COLS)));
        }
    }
    None
}

/// 列全体・行全体の参照を、そのシートに中身のある所まで縮める。
/// 縮めないと 100 万行を回ることになる。`extent` は (行数, 列数)
pub fn clamp_span(extent: (u32, u32), a: Pos, z: Pos) -> (Pos, Pos) {
    let mut z = z;
    if z.row >= WHOLE_ROWS {
        z.row = extent.0.saturating_sub(1).max(a.row);
    }
    if z.col >= WHOLE_COLS {
        z.col = extent.1.saturating_sub(1).max(a.col);
    }
    (a, z)
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Tok {
    Num(f64),
    Str(String),
    /// An error value written in a formula (`#N/A`, `#REF!`)
    Err(&'static str),
    Ref(Pos),
    Range(Pos, Pos),
    /// 別のシートの参照(シート名, 始点, 終点)。1セルなら始点=終点。
    /// 値は**その時の値を写す**(位置では持ち帰れない — RefAns::Rect と同じ理屈)
    Sheet(String, Pos, Pos),
    /// 串刺し集計 `Sheet1:Sheet3!A1`(始めのシート, 終わりのシート, 始点, 終点)。
    /// **ブックの並び順**で2枚の間にある全シートの同じ場所を集める
    Sheet3(String, String, Pos, Pos),
    /// 構造化参照(表の名前 — `[@列]` のときは None, 列の名前, この行だけか)。
    /// `Table1[金額]` = その列のデータ本体、`[@金額]` = いまの行の同じ列
    Table(Option<String>, String, bool),
    /// A structured reference with item specifiers or a column range: the table (None when
    /// omitted), the rows as a mask of `TBL_*`, and the first and last column (both None when
    /// no column is named: every column). `Tbl[[#This Row],[a]:[b]]`, `Tbl[#All]`
    TableX(Option<String>, u8, Option<String>, Option<String>),
    Name(String),
    Op(char),
    Cmp(String),
    LParen,
    RParen,
    Comma,
    /// 配列定数 `{1,2;3,4}` の括りと行の区切り
    LBrace,
    RBrace,
    Semi,
    /// `:` between two operands that are not both cells (`first:last` of two names)
    Colon,
    /// `Sheet!name`: a defined name of a sheet (its name in upper case)
    QName(String, String),
}

/// A character that can be part of a name
pub(super) fn name_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '$' | '_' | '.' | '?' | '\\') || (!c.is_ascii() && !c.is_whitespace())
}

/// `Sheet!name` at `i`: the sheet, the name and the position behind it
fn qualified_name(b: &[char], i: usize) -> Option<(String, String, usize)> {
    let (sheet, j) = if b.get(i) == Some(&'\'') {
        quoted_name(b, i)?
    } else {
        let mut j = i;
        while b.get(j).is_some_and(|c| c.is_alphanumeric() || *c == '_' || *c == '.') {
            j += 1;
        }
        (b[i..j].iter().collect(), j)
    };
    if sheet.is_empty() || b.get(j) != Some(&'!') {
        return None;
    }
    let st = j + 1;
    if !b.get(st).is_some_and(|c| c.is_alphabetic() || matches!(c, '_' | '\\')) {
        return None;
    }
    let mut k = st;
    while b.get(k).is_some_and(|c| name_char(*c)) {
        k += 1;
    }
    let word: String = b[st..k].iter().collect();
    (b.get(k) != Some(&'(')).then(|| (sheet, word.to_ascii_uppercase(), k))
}

/// Rows of a structured reference (ECMA-376 18.17.2.7 `keyword`): a mask, so that
/// `[[#Headers],[#Data]]` is both
pub(super) const TBL_HEADERS: u8 = 1;
pub(super) const TBL_DATA: u8 = 2;
pub(super) const TBL_TOTALS: u8 = 4;
pub(super) const TBL_THIS_ROW: u8 = 8;

/// One `[…]` item of a structured reference, from `b[i] == '['`: its text with the escapes
/// (`'` before `[`, `]`, `#` or `'`) taken off, and the position after the `]`.
/// The text between `[` and `]` with its escapes read, and the position after it
fn table_item(b: &[char], i: usize) -> Option<(String, usize)> {
    if b.get(i) != Some(&'[') {
        return None;
    }
    let mut k = i + 1;
    let mut s = String::new();
    while k < b.len() {
        match b[k] {
            '\'' if k + 1 < b.len() => {
                s.push(b[k + 1]);
                k += 2;
            }
            ']' => return Some((s, k + 1)),
            '[' => return None,
            c => {
                s.push(c);
                k += 1;
            }
        }
    }
    None // not closed
}

/// The column a structured reference names. The text between the brackets is the heading as
/// it is, spaces included (ECMA-376 18.5.1.1 `tableColumn@name`). When no heading is equal, a
/// heading is taken that is equal after trimming both, so a reference typed with stray
/// spaces in an older workbook keeps working
fn find_column(
    cols: std::ops::RangeInclusive<u32>,
    head: impl Fn(u32) -> String,
    name: &str,
) -> Option<u32> {
    // A line break in a heading may be written with its carriage return in one place and
    // without it in the other
    let (head, name) = (|c| head(c).replace('\r', ""), name.replace('\r', ""));
    cols.clone()
        .find(|c| head(*c) == name)
        .or_else(|| cols.into_iter().find(|c| head(*c).trim() == name.trim()))
}

/// The cells of a reference: the sheet when it is not the formula's own, and two corners
pub(super) type Place = (Option<String>, Pos, Pos);

/// The rows a `#…` item names, as a `TBL_*` mask
fn table_keyword(item: &str) -> Option<u8> {
    Some(match item.trim().to_ascii_lowercase().as_str() {
        "#all" => TBL_HEADERS | TBL_DATA | TBL_TOTALS,
        "#data" => TBL_DATA,
        "#headers" => TBL_HEADERS,
        "#totals" => TBL_TOTALS,
        "#this row" => TBL_THIS_ROW,
        _ => return None,
    })
}

/// Reads a structured reference (ECMA-376 18.17.2.7): `Table1[金額]`, `Table1[@金額]`,
/// `[@金額]`, `[金額]`, and the forms with item specifiers and column ranges:
/// `Table1[[#This Row],[金額]]`, `Table1[[#Data],[a]:[b]]`, `Table1[#All]`. On success returns
/// the token and the next position. A form that cannot be read is None, which makes the
/// formula an error: better than reading another range without saying so
pub(super) fn lex_table_ref(b: &[char], i: usize) -> Option<(Tok, usize)> {
    let (tbl, open) = if b.get(i) == Some(&'[') {
        (None, i) // no table name: the table the cell is in
    } else {
        let mut j = i;
        let mut s = String::new();
        while j < b.len() && (b[j].is_alphanumeric() || b[j] == '_' || b[j] == '.') {
            s.push(b[j]);
            j += 1;
        }
        if s.is_empty() || b.get(j) != Some(&'[') {
            return None;
        }
        (Some(s), j)
    };
    // `[[…],[…]]`: a list of items between one more pair of brackets
    if b.get(open + 1) == Some(&'[') {
        let mut k = open + 1;
        let mut rows = 0u8;
        let mut cols: Vec<String> = Vec::new();
        loop {
            let escaped = b.get(k + 1) == Some(&'\'');
            let (item, next) = table_item(b, k)?;
            k = next;
            if let Some(m) = table_keyword(&item).filter(|_| !escaped) {
                if !cols.is_empty() {
                    return None;
                }
                rows |= m;
            } else {
                // The text inside the brackets is the column name as it is, spaces included
                if item.is_empty() || (!escaped && item.trim().starts_with('#')) || cols.len() >= 2 {
                    return None;
                }
                cols.push(item);
                if b.get(k) == Some(&':') {
                    let escaped = b.get(k + 2) == Some(&'\'');
                    let (second, next) = table_item(b, k + 1)?;
                    if second.is_empty()
                        || (!escaped && second.trim().starts_with('#'))
                    {
                        return None;
                    }
                    cols.push(second);
                    k = next;
                }
            }
            while b.get(k) == Some(&' ') {
                k += 1;
            }
            match b.get(k) {
                Some(',') => {
                    k += 1;
                    while b.get(k) == Some(&' ') {
                        k += 1;
                    }
                }
                Some(']') => {
                    k += 1;
                    break;
                }
                _ => return None,
            }
        }
        let this_row = rows == TBL_THIS_ROW;
        if rows & TBL_THIS_ROW != 0 && !this_row {
            return None; // `#This Row` goes with no other item
        }
        let one = cols.len() == 1;
        // The common forms stay the simple token: one column of the data, or of this row
        if one && (rows == 0 || rows == TBL_DATA) {
            return Some((Tok::Table(tbl, cols.remove(0), false), k));
        }
        if one && this_row {
            return Some((Tok::Table(tbl, cols.remove(0), true), k));
        }
        if rows == 0 {
            rows = TBL_DATA; // `Tbl[[a]:[b]]`
        }
        let last = if cols.len() == 2 { cols.pop() } else { None };
        return Some((Tok::TableX(tbl, rows, cols.pop(), last), k));
    }
    // `Tbl[@[col name]]`: this row, with the column in brackets
    if b.get(open + 1) == Some(&'@') && b.get(open + 2) == Some(&'[') {
        let escaped = b.get(open + 3) == Some(&'\'');
        let (col, k) = table_item(b, open + 2)?;
        if b.get(k) != Some(&']') || col.is_empty() || (!escaped && col.trim().starts_with('#')) {
            return None;
        }
        return Some((Tok::Table(tbl, col, true), k + 1));
    }
    // The body is read up to `]`
    let (inner, k) = table_item(b, open)?;
    // `Tbl[#All]`, `Tbl[#This Row]`… the whole table's rows
    if inner.trim().starts_with('#') && b.get(open + 1) != Some(&'\'') {
        return Some((Tok::TableX(tbl, table_keyword(&inner)?, None, None), k));
    }
    // `Tbl[]`: the data of the table
    if inner.is_empty() && tbl.is_some() {
        return Some((Tok::TableX(tbl, TBL_DATA, None, None), k));
    }
    let this_row = inner.starts_with('@');
    let col = inner.strip_prefix('@').unwrap_or(&inner).to_string();
    if col.is_empty() {
        return None;
    }
    Some((Tok::Table(tbl, col, this_row), k))
}

/// The cells of a structured reference in the cell `at` of `sheet`: the sheet of the table and
/// two corners
fn table_area<'a>(
    sheet: &'a dyn Grid,
    others: &[&'a dyn Grid],
    at: Pos,
        tbl: Option<&str>,
    rows: u8,
    first: Option<&str>,
    last: Option<&str>,
) -> Option<(&'a dyn Grid, Pos, Pos)> {
    let inside = |t: &crate::TableDef, p: Pos| {
        p.row >= t.a.row && p.row <= t.b.row && p.col >= t.a.col && p.col <= t.b.col
    };
    let own = |g: &dyn Grid| match tbl {
        Some(n) => g.tables().iter().find(|t| t.name == n).cloned(),
        None => g.tables().iter().find(|t| inside(t, at)).cloned(),
    };
    let (grid, t): (&dyn Grid, crate::TableDef) = match own(sheet) {
        Some(t) => (sheet, t),
        None => {
            let n = tbl?;
            let g = others.iter().find(|g| g.tables().iter().any(|t| t.name == n))?;
            (*g, own(*g)?)
        }
    };
    let own_sheet = std::ptr::addr_eq(grid as *const dyn Grid, sheet as *const dyn Grid);
    let head = |c: u32| {
        if t.header {
            grid.value(Pos::new(t.a.row, c)).display()
        } else {
            t.col_names.get((c - t.a.col) as usize).cloned().unwrap_or_default()
        }
    };
    let col_of = |name: &str| -> Option<u32> { find_column(t.a.col..=t.b.col, head, name) };
    let (c0, c1) = match (first, last) {
        (None, _) => (t.a.col, t.b.col),
        (Some(a), None) => {
            let c = col_of(a)?;
            (c, c)
        }
        (Some(a), Some(z)) => {
            let (x, y) = (col_of(a)?, col_of(z)?);
            (x.min(y), x.max(y))
        }
    };
    // The data rows lie between the heading row and the totals row
    let d0 = t.a.row + u32::from(t.header);
    let d1 = if t.totals { t.b.row.checked_sub(1)? } else { t.b.row };
    let (r0, r1) = if rows & TBL_THIS_ROW != 0 {
        if !own_sheet || at.row < d0 || at.row > d1 {
            return None;
        }
        (at.row, at.row)
    } else {
        let mut lo = u32::MAX;
        let mut hi = 0u32;
        let mut add = |a: u32, b: u32| {
            lo = lo.min(a);
            hi = hi.max(b);
        };
        // `#Headers` or `#Totals` alone needs that row; among other items a row the
        // table does not have is left out
        if (rows == TBL_HEADERS && !t.header) || (rows == TBL_TOTALS && !t.totals) {
            return None;
        }
        if rows & TBL_HEADERS != 0 && t.header {
            add(t.a.row, t.a.row);
        }
        if rows & TBL_DATA != 0 && d0 <= d1 {
            add(d0, d1);
        }
        if rows & TBL_TOTALS != 0 && t.totals {
            add(t.b.row, t.b.row);
        }
        if lo > hi {
            return None;
        }
        (lo, hi)
    };
    Some((grid, Pos::new(r0, c0), Pos::new(r1, c1)))
}

/// The formula `f` of the cell `at` on the sheet `si` with every structured reference written as
/// the cells it names (`SUM(T[amount])` → `SUM($B$2:$B$9)`), for a file that has no such
/// references (ods). A column or a table that is not there gives `#REF!`. None when the formula
/// has no structured reference
pub fn plain_table_refs(book: &crate::Book, si: usize, at: Pos, f: &str) -> Option<String> {
    if !f.contains('[') {
        return None;
    }
    let sheet = book.sheets.get(si)?;
    let others: Vec<&dyn Grid> = book.sheets.iter().enumerate().filter(|(i, _)| *i != si).map(|(_, s)| s as &dyn Grid).collect();
    let b: Vec<char> = f.chars().collect();
    let mut out = String::new();
    let (mut i, mut changed) = (0, false);
    while i < b.len() {
        if b[i] == '"' {
            let end = b[i + 1..].iter().position(|c| *c == '"').map_or(b.len(), |n| i + n + 2);
            out.extend(&b[i..end]);
            i = end;
            continue;
        }
        if b[i] == '\'' {
            let end = quoted_name(&b, i).map_or(b.len(), |(_, k)| k);
            out.extend(&b[i..end]);
            i = end;
            continue;
        }
        if b[i..].starts_with(&['[', '0', ']', '!']) {
            changed = true;
            i += 4;
            continue;
        }
        let word = b[i..].iter().take_while(|c| c.is_alphanumeric() || matches!(c, '_' | '.')).count();
        let read = match lex_table_ref(&b, i) {
            Some((Tok::Table(t, col, this), k)) => Some((t, if this { TBL_THIS_ROW } else { TBL_DATA }, Some(col), None, k)),
            Some((Tok::TableX(t, rows, first, last), k)) => Some((t, rows, first, last, k)),
            _ => None,
        };
        // `[1]Sheet1!A1` reads another workbook
        let read = read.filter(|(t, .., k)| t.is_some() || !b.get(*k).is_some_and(|c| c.is_alphanumeric() || *c == '\''));
        let known = |t: &Option<String>| match t {
            Some(n) => book.sheets.iter().any(|s| s.tables.iter().any(|t| t.name == *n)),
            None => sheet.tables.iter().any(|t| (t.a.row..=t.b.row).contains(&at.row) && (t.a.col..=t.b.col).contains(&at.col)),
        };
        let Some((t, rows, first, last, k)) = read else {
            out.extend(&b[i..i + word.max(1)]);
            i += word.max(1);
            continue;
        };
        if !known(&t) {
            out.push_str("#REF!");
            changed = true;
            i = k;
            continue;
        }
        match table_area(sheet, &others, at, t.as_deref(), rows, first.as_deref(), last.as_deref()) {
            Some((g, a, z)) => {
                if !std::ptr::addr_eq(g as *const dyn Grid, sheet as &dyn Grid as *const dyn Grid) {
                    out.push_str(&crate::refs::quote_sheet(g.name()));
                    out.push('!');
                }
                // The own row moves with the cell
                let row = if rows == TBL_THIS_ROW { "" } else { "$" };
                let one = |p: Pos| {
                    let a1 = p.a1();
                    let col = a1.trim_end_matches(|c: char| c.is_ascii_digit());
                    format!("${col}{row}{}", p.row + 1)
                };
                out.push_str(&one(a));
                if a != z {
                    out.push(':');
                    out.push_str(&one(z));
                }
            }
            None => out.push_str("#REF!"),
        }
        changed = true;
        i = k;
    }
    changed.then_some(out)
}

/// A sheet name in single quotes, from the opening quote at `i`: the name (`''` is one quote,
/// ECMA-376 18.17.2.? sheet-name) and the position after the closing quote
fn quoted_name(b: &[char], i: usize) -> Option<(String, usize)> {
    let mut j = i + 1;
    let mut s = String::new();
    loop {
        match b.get(j)? {
            '\'' if b.get(j + 1) == Some(&'\'') => {
                s.push('\'');
                j += 2;
            }
            '\'' => return Some((s, j + 1)),
            c => {
                s.push(*c);
                j += 1;
            }
        }
    }
}

/// `Sheet2!A1` / `売上!A1:B3` / `'4月 実績'!B2` を読む。
/// 読めたら (シート名, 始点, 終点, 次の位置)。**後ろに `!` があるときだけ**
/// 当たるので、既存の字句の読み方は変わらない(当たらなければ None で素通し)。
/// 和文のシート名(売上・4月)も通すため、名前の走査は Unicode の英数字で見る
#[allow(clippy::type_complexity)]
pub(super) fn lex_sheet_ref(
    b: &[char],
    i: usize,
) -> Option<(String, Option<String>, Pos, Pos, usize)> {
    let (name, after) = if b.get(i) == Some(&'\'') {
        // 引用符つき = 空白や記号を含む名前('4月 実績'!B2)
        let (s, j) = quoted_name(b, i)?; // not closed: the other branches take it
        (s, j)
    } else {
        let mut j = i;
        let mut s = String::new();
        while j < b.len() && (b[j].is_alphanumeric() || b[j] == '_' || b[j] == '.') {
            s.push(b[j]);
            j += 1;
        }
        (s, j)
    };
    if name.is_empty() {
        return None;
    }
    // `Sheet1:Sheet3!A1` — 2枚目の名前(串刺し集計)
    let (name2, after) = if b.get(after) == Some(&':') {
        let mut j = after + 1;
        let mut s2 = String::new();
        if b.get(j) == Some(&'\'') {
            let (n, e) = quoted_name(b, j)?;
            s2 = n;
            j = e;
        } else {
            while j < b.len() && (b[j].is_alphanumeric() || b[j] == '_' || b[j] == '.') {
                s2.push(b[j]);
                j += 1;
            }
        }
        if s2.is_empty() {
            return None;
        }
        (Some(s2), j)
    } else {
        (None, after)
    };
    if b.get(after) != Some(&'!') {
        return None;
    }
    // `!` の後ろの A1 か A1:B3(列全体 A:B・行全体 1:3 も)
    let one = |from: usize| -> (String, usize) {
        let mut j = from;
        while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == '$') {
            j += 1;
        }
        (b[from..j].iter().collect::<String>(), j)
    };
    let (w1, j) = one(after + 1);
    if b.get(j) == Some(&':') {
        let (w2, k) = one(j + 1);
        if let Some((a, z)) = span_pair(&w1, &w2) {
            return Some((name, name2, a, z, k));
        }
    }
    let a = Pos::parse(&w1)?;
    Some((name, name2, a, a, j))
}

/// The error values a formula can hold as constants (ECMA-376 18.17.2.1 `error-constant`)
const ERROR_VALUES: &[&str] = &["#DIV/0!", "#N/A", "#NAME?", "#NULL!", "#NUM!", "#REF!", "#VALUE!"];

/// `name!#REF!` or `'name'!#REF!` at `i`: the position behind it
fn gone_sheet_ref(b: &[char], i: usize) -> Option<usize> {
    let mut j = i;
    if b.get(j) == Some(&'\'') {
        j += 1;
        while let Some(c) = b.get(j) {
            j += 1;
            if *c == '\'' {
                if b.get(j) != Some(&'\'') {
                    break;
                }
                j += 1;
            }
        }
    } else {
        while b.get(j).is_some_and(|c| c.is_alphanumeric() || *c == '_' || *c == '.') {
            j += 1;
        }
    }
    let tail: Vec<char> = "!#REF!".chars().collect();
    (j > i && b[j.min(b.len())..].starts_with(&tail)).then_some(j + tail.len())
}

pub(super) fn lex(src: &str) -> Result<Vec<Tok>, String> {
    let (mut out, mut spaces, _) = lex_raw(src)?;
    intersect(&mut out, &mut spaces);
    stretch_sum_range(&mut out);
    Ok(out)
}

/// The cells that SUMIF and AVERAGEIF add start at the first cell of the third argument and have
/// the size of the first one: `SUMIF(A1:A5,"x",C1)` adds C1:C5 (function pages of Microsoft
/// Support, 2026-12-28)
pub(super) fn stretch_sum_range(toks: &mut [Tok]) {
    let corners = |t: &Tok| match t {
        Tok::Ref(p) => Some((*p, *p)),
        Tok::Range(a, z) | Tok::Sheet(_, a, z) => Some((*a, *z)),
        _ => None,
    };
    for k in 0..toks.len() {
        if !matches!(&toks[k], Tok::Name(n) if n == "SUMIF" || n == "AVERAGEIF") {
            continue;
        }
        let Some((a, z)) = toks.get(k + 2).and_then(corners) else { continue };
        if toks[k + 1] != Tok::LParen || toks.get(k + 3) != Some(&Tok::Comma) {
            continue;
        }
        // The last argument, when it is one reference
        let mut depth = 0;
        let mut commas = 0;
        let mut last = None;
        for (i, t) in toks.iter().enumerate().skip(k + 1) {
            match t {
                Tok::LParen | Tok::LBrace => depth += 1,
                Tok::RParen | Tok::RBrace => {
                    depth -= 1;
                    if depth == 0 {
                        last = (commas == 2 && toks[i - 2] == Tok::Comma).then_some(i - 1);
                        break;
                    }
                }
                Tok::Comma if depth == 1 => commas += 1,
                _ => {}
            }
        }
        let Some((i, (from, to))) = last.and_then(|i| Some((i, corners(&toks[i])?))) else { continue };
        let end = Pos::new(from.row + (z.row - a.row), from.col + (z.col - a.col));
        // A range that would go past the edge of the sheet stays as it is written
        if end == to || end.row > WHOLE_ROWS || end.col > WHOLE_COLS {
            continue;
        }
        toks[i] = match &toks[i] {
            Tok::Sheet(n, ..) => Tok::Sheet(n.clone(), from, end),
            _ => Tok::Range(from, end),
        };
    }
}

/// Tokens, where a space stood (before token `k`), and the characters each token was read from
pub(super) type Lexed = (Vec<Tok>, Vec<usize>, Vec<(usize, usize)>);

/// [`lex`] before the intersections are taken
pub(super) fn lex_raw(src: &str) -> Result<Lexed, String> {
    let b: Vec<char> = src.chars().collect();
    let mut spans: Vec<(usize, usize)> = Vec::new();
    // Where the last token began
    let mut began = 0;
    let mut i = 0;
    let mut out = Vec::new();
    // Where a space stood between two tokens: before token `k` of `out`
    let mut spaces: Vec<usize> = Vec::new();
    while i < b.len() {
        if out.len() > spans.len() {
            spans.push((began, i));
        }
        began = i;
        let c = b[i];
        if c.is_whitespace() {
            spaces.push(out.len());
            i += 1;
            continue;
        }
        if c == '"' {
            let mut s = String::new();
            i += 1;
            loop {
                match b.get(i) {
                    None => return Err("文字列が閉じていません".into()),
                    // Two quotes in a row are one quote in the text (ECMA-376 18.17.2.1 string-constant)
                    Some('"') if b.get(i + 1) == Some(&'"') => {
                        s.push('"');
                        i += 2;
                    }
                    Some('"') => break,
                    Some(c) => {
                        s.push(*c);
                        i += 1;
                    }
                }
            }
            i += 1;
            out.push(Tok::Str(s));
            continue;
        }
        if c == '#' {
            let hit = ERROR_VALUES.iter().find(|e| e.chars().enumerate().all(|(k, x)| b.get(i + k).is_some_and(|y| y.eq_ignore_ascii_case(&x))));
            if let Some(e) = hit {
                i += e.len();
                // Excel leaves the cells behind the name of a sheet that is gone: `#REF!$A$1:B2`
                if *e == "#REF!" {
                    let more = |c: &char| c.is_ascii_alphanumeric() || matches!(c, '$' | ':');
                    while b.get(i).is_some_and(more) {
                        i += 1;
                    }
                }
                out.push(Tok::Err(e));
                continue;
            }
        }
        // `Sheet1!#REF!`: the cells it named were deleted
        if let Some(k) = gone_sheet_ref(&b, i) {
            out.push(Tok::Err("#REF!"));
            i = k;
            continue;
        }
        // 別シートの参照は**数の枝より先**に見る(`4月!B2` のように
        // 数字で始まる名前があるため)。`!` が無ければ素通しする
        if let Some((name, name2, a, z, k)) = lex_sheet_ref(&b, i) {
            out.push(match name2 {
                Some(n2) => Tok::Sheet3(name, n2, a, z),
                None => Tok::Sheet(name, a, z),
            });
            i = k;
            continue;
        }
        if let Some((sheet, name, k)) = qualified_name(&b, i) {
            out.push(Tok::QName(sheet, name));
            i = k;
            continue;
        }
        // Workbook 0 is the workbook itself: `[0]!name`
        if b[i..].starts_with(&['[', '0', ']', '!']) {
            i += 4;
            continue;
        }
        // 構造化参照(表の列)。`[` が要るので、これも当たらなければ素通し
        if let Some((tok, k)) = lex_table_ref(&b, i) {
            out.push(tok);
            i = k;
            continue;
        }
        // 行全体の参照 `1:3`(数の前に見る。`1:3` は数と `:` ではない)
        if c.is_ascii_digit() {
            let mut j = i;
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            if b.get(j) == Some(&':') && b.get(j + 1).is_some_and(|d| d.is_ascii_digit()) {
                let mut k = j + 1;
                while k < b.len() && b[k].is_ascii_digit() {
                    k += 1;
                }
                let (w1, w2): (String, String) = (b[i..j].iter().collect(), b[j + 1..k].iter().collect());
                if let Some((a, z)) = span_pair(&w1, &w2) {
                    out.push(Tok::Range(a, z));
                    i = k;
                    continue;
                }
            }
        }
        if c.is_ascii_digit() || (c == '.' && i + 1 < b.len() && b[i + 1].is_ascii_digit()) {
            let st = i;
            while i < b.len() && (b[i].is_ascii_digit() || b[i] == '.') {
                i += 1;
            }
            // **指数の書き方**(`1E15`・`1.5E-14`)。Excel も LibreOffice も
            // 数として読みます。数の直後にセル参照は来られないので、
            // `1E15` を「1 と セル E15」と取り違えることはありません。
            // 後ろに数字が続くときだけ取ります(`1E` は数ではありません)
            if i < b.len() && (b[i] == 'e' || b[i] == 'E') {
                let mut j = i + 1;
                if j < b.len() && (b[j] == '+' || b[j] == '-') {
                    j += 1;
                }
                if j < b.len() && b[j].is_ascii_digit() {
                    while j < b.len() && b[j].is_ascii_digit() {
                        j += 1;
                    }
                    i = j;
                }
            }
            let s: String = b[st..i].iter().collect();
            out.push(Tok::Num(s.parse().map_err(|_| format!("数値として読めません: {s}"))?));
            continue;
        }
        // 名前の頭は **ASCII に限らない** — plugins の関数は日本語で名づける
        // (`=集計(A1:B9)`)。セル参照は ASCII なので取り違えは起きない
        if c.is_alphabetic() || matches!(c, '$' | '_' | '\\') {
            let st = i;
            while i < b.len() && name_char(b[i]) {
                i += 1;
            }
            let word: String = b[st..i].iter().collect();
            // A1:B3 の範囲
            if i < b.len() && b[i] == ':' {
                let st2 = i + 1;
                let mut j = st2;
                while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == '$') {
                    j += 1;
                }
                let word2: String = b[st2..j].iter().collect();
                // A1:B3 のほか、列全体 A:B も
                if let Some((a, z)) = span_pair(&word, &word2) {
                    out.push(Tok::Range(a, z));
                    i = j;
                    continue;
                }
            }
            // ATAN2 や LOG10 は「ATAN 列の 2 行目」とも読めてしまう —
            // **直後が ( なら関数名**(セル参照を関数のようには呼べない)
            let called = b.get(i).copied() == Some('(');
            match Pos::parse(&word) {
                Some(p) if !called => out.push(Tok::Ref(p)),
                // `_xlfn.XLOOKUP` and `_xlpm.x` of a file are read as `XLOOKUP` and `x`
                _ => out.push(Tok::Name(crate::xlfn::strip_name(&word).to_ascii_uppercase())),
            }
            continue;
        }
        // 比較演算子
        if "<>=".contains(c) {
            let two: String = b[i..(i + 2).min(b.len())].iter().collect();
            if ["<=", ">=", "<>"].contains(&two.as_str()) {
                out.push(Tok::Cmp(two));
                i += 2;
                continue;
            }
            out.push(Tok::Cmp(c.to_string()));
            i += 1;
            continue;
        }
        match c {
            '+' | '-' | '*' | '/' | '^' | '&' | '%' => out.push(Tok::Op(c)),
            '(' => out.push(Tok::LParen),
            ')' => out.push(Tok::RParen),
            ',' => out.push(Tok::Comma),
            '{' => out.push(Tok::LBrace),
            '}' => out.push(Tok::RBrace),
            ';' => out.push(Tok::Semi),
            ':' => out.push(Tok::Colon),
            _ => return Err(format!("読めない文字: {c}")),
        }
        i += 1;
    }
    if out.len() > spans.len() {
        spans.push((began, i));
    }
    Ok((out, spaces, spans))
}

/// `a:b` where the two sides are references that names gave: the range around both
pub(super) fn merge_colons(out: &mut Vec<Tok>, spaces: &mut Vec<usize>) {
    let part = |t: &Tok| -> Option<(Option<String>, Pos, Pos)> {
        match t {
            Tok::Ref(p) => Some((None, *p, *p)),
            Tok::Range(a, z) => Some((None, *a, *z)),
            Tok::Sheet(n, a, z) => Some((Some(n.clone()), *a, *z)),
            _ => None,
        }
    };
    let mut k = 1;
    while k + 1 < out.len() {
        if out[k] == Tok::Colon {
            if let (Some((n1, a1, z1)), Some((n2, a2, z2))) = (part(&out[k - 1]), part(&out[k + 1])) {
                // `Sheet!a:b` — the second one without a sheet is on the sheet of the first
                if n2.is_none() || n1.as_ref().zip(n2.as_ref()).is_some_and(|(x, y)| x.eq_ignore_ascii_case(y)) {
                    let a = Pos::new(a1.row.min(z1.row).min(a2.row.min(z2.row)), a1.col.min(z1.col).min(a2.col.min(z2.col)));
                    let z = Pos::new(a1.row.max(z1.row).max(a2.row.max(z2.row)), a1.col.max(z1.col).max(a2.col.max(z2.col)));
                    let tok = match n1 {
                        Some(n) => Tok::Sheet(n, a, z),
                        None => Tok::Range(a, z),
                    };
                    out.splice(k - 1..=k + 1, [tok]);
                    spaces.retain(|s| *s != k && *s != k + 1);
                    for s in spaces.iter_mut().filter(|s| **s > k + 1) {
                        *s -= 2;
                    }
                    continue;
                }
            }
        }
        k += 1;
    }
}

/// A space between two references is the intersection (ECMA-376 18.17.2.2): `A1:C5 C1:C10`
/// is the cells they share, `#NULL!` when there are none
pub(super) fn intersect(out: &mut Vec<Tok>, spaces: &mut Vec<usize>) {
    let mut k = 1;
    while k < out.len() {
        let at_space = spaces.contains(&k);
        let part = |t: &Tok| -> Option<(Option<String>, Pos, Pos)> {
            match t {
                Tok::Ref(p) => Some((None, *p, *p)),
                Tok::Range(a, z) => Some((None, *a, *z)),
                Tok::Sheet(n, a, z) => Some((Some(n.clone()), *a, *z)),
                _ => None,
            }
        };
        if let (true, Some((n1, a1, z1)), Some((n2, a2, z2))) = (at_space, part(&out[k - 1]), part(&out[k])) {
            let same = match (&n1, &n2) {
                (None, None) => true,
                (Some(x), Some(y)) => x.eq_ignore_ascii_case(y),
                _ => false,
            };
            if same {
                let (r0, r1) = (a1.row.min(z1.row).max(a2.row.min(z2.row)), a1.row.max(z1.row).min(a2.row.max(z2.row)));
                let (c0, c1) = (a1.col.min(z1.col).max(a2.col.min(z2.col)), a1.col.max(z1.col).min(a2.col.max(z2.col)));
                let tok = if r0 > r1 || c0 > c1 {
                    Tok::Err("#NULL!")
                } else {
                    let (a, z) = (Pos::new(r0, c0), Pos::new(r1, c1));
                    match n1 {
                        Some(n) => Tok::Sheet(n, a, z),
                        None => Tok::Range(a, z),
                    }
                };
                out.splice(k - 1..=k, [tok]);
                spaces.retain(|s| *s != k);
                for s in spaces.iter_mut().filter(|s| **s > k) {
                    *s -= 1;
                }
                continue;
            }
        }
        k += 1;
    }
}

// ---------- 構文と評価(再帰下降) ----------

/// How many levels a formula may nest (parentheses, calls, a chain of signs or
/// of `^`). Excel allows 64 levels of functions. Without a limit a hostile file
/// overflows the stack of the whole app.
pub(super) const MAX_FORMULA_DEPTH: usize = 256;

thread_local! {
    static FORMULA_DEPTH: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Counts one level of nesting while it lives. The count is per thread and
/// shared by the scalar parser `P` and the array parser `AP`, which call each
/// other.
pub(super) struct DepthGuard;

impl DepthGuard {
    pub(super) fn enter() -> Result<DepthGuard, String> {
        FORMULA_DEPTH.with(|d| {
            if d.get() >= MAX_FORMULA_DEPTH {
                return Err(format!("式の入れ子が深すぎます(上限は {MAX_FORMULA_DEPTH} 段です)"));
            }
            d.set(d.get() + 1);
            Ok(DepthGuard)
        })
    }
}

impl Drop for DepthGuard {
    fn drop(&mut self) {
        FORMULA_DEPTH.with(|d| d.set(d.get() - 1));
    }
}

pub(super) struct P<'a> {
    pub(super) t: &'a [Tok],
    pub(super) i: usize,
    pub(super) sheet: &'a dyn Grid,
    pub(super) resolved: &'a HashMap<Pos, Value>,
    /// いま計算しているセル。ROW()/COLUMN()(引数なし)が使う
    pub(super) at: Pos,
    /// 同じブックの他のシート(読み取りだけ)。INDIRECT("別の表!A1") が引く。
    /// recalc(1枚だけ)では空 — そのときの別シート参照は #REF!
    pub(super) others: &'a [&'a dyn Grid],
    /// 自分がブックの何枚目か。**others は「自分より前」+「自分より後」の
    /// 並びなので、これが無いとブックの並び順を復元できない**(串刺し集計が使う)
    pub(super) sheet_at: usize,
    /// 範囲を読むとき、隠れた行を飛ばす。0 = 飛ばさない、
    /// 1 = 絞り込みで隠れた行(filter_hidden)を飛ばす、
    /// 2 = 手で隠した行(row_hidden)も飛ばす。
    /// SUBTOTAL/AGGREGATE の引数を読む間だけ立つ(Excel の約束)
    pub(super) skip_hidden: std::cell::Cell<u8>,
    /// While the arguments of SUBTOTAL are read, a cell that holds a SUBTOTAL formula is read as
    /// empty (Excel and Euro-Office leave nested subtotals out)
    pub(super) skip_nested: std::cell::Cell<bool>,
    /// The names that LET gives to values, in upper case. The last one counts: an inner LET
    /// hides the name of an outer one
    pub(super) lets: Vec<(String, AVal)>,
    /// The names of the workbook, for INDIRECT. In the formula itself they are replaced already
    pub(super) names: Option<&'a super::names::Names>,
    /// Where the workbook came from (an absolute path). Only `CELL("filename")`
    /// uses it. **Empty = it has not been saved yet** (Excel also returns an
    /// empty string)
    pub(super) book_path: &'a str,
    /// 1904 起点のブックか(日付の関数と表示の境目が使う)
    pub(super) date1904: bool,
}

/// 参照を計算する関数(OFFSET/INDIRECT)の答え。
/// 別のシートの中身は「位置」では持ち帰れないので、値の形も持つ
pub(super) enum RefAns {
    /// このシートの範囲
    At(Pos, Pos),
    /// 別のシートから写した値(列数, 行優先)
    Rect(u32, Vec<Value>),
    /// 参照として成り立たない(エラー値をそのまま出す)
    Bad(Value),
}

/// The number a text reads as: a plain number, or what a person would type as a date, a time,
/// a percent or an amount. `nan` and `inf` are words, not numbers.
pub(super) fn typed_number(t: &str, date1904: bool) -> Option<f64> {
    t.trim()
        .parse()
        .ok()
        .filter(|n: &f64| n.is_finite())
        .or_else(|| super::typed::interpret(t, date1904).map(|x| x.value))
}

/// **四則のための数。** `as_number` と違い、**文字を 0 にしない。**
///
/// 表計算には数の取り方が2つある。混ぜると黙って違う答えが出る:
///
/// - **集計**(`SUM`・`AVERAGE`)は文字を**飛ばす**。`nums()` の担当
/// - **四則**(`+ - * / ^`)は文字が混じったら **`#VALUE!`**。ここの担当
///
/// `="あ"+1` が `1` になっていた(2026-08-10 に ironcalc と突き合わせて判明)。
/// 文字の混じった列の合計が**それらしい数**として出るので、台帳でいちばん困る。
///
/// 数字だけの文字列(`"5"`)は読む — Excel も `="5"+1` は 6 にする。
/// 真偽は 1/0(`=TRUE+1` は 2)。空欄は 0。
pub(super) fn arith(v: &Value) -> Result<f64, Value> {
    match v {
        Value::Number(n) => Ok(*n),
        Value::Bool(b) => Ok(*b as i32 as f64),
        Value::Empty => Ok(0.0),
        // A number, or text a person would type as a date, a time or a percent (`"2026/1/5"+1`)
        Value::Text(t) => typed_number(t, false).ok_or_else(|| Value::Error("#VALUE!".into())),
        Value::Error(e) => Err(Value::Error(e.clone())),
        // Arithmetic sees the moment in UTC, so the difference of two moments
        // is the real time between them
        Value::Zoned { serial, .. } => Ok(*serial),
    }
}

/// 2つの値を四則の数にする。**どちらかが文字なら `#VALUE!`。**
pub(super) fn arith2(a: &Value, b: &Value) -> Result<(f64, f64), Value> {
    Ok((arith(a)?, arith(b)?))
}

/// Whether argument `k` (1 or 2) of `IF`, or argument 1 of `IFERROR`, is the answer
fn branch_taken(is_if: bool, first: &Arg, k: usize) -> bool {
    let v = match first {
        Arg::One(v) | Arg::Cell(v) => v,
        _ => return true,
    };
    if !is_if {
        return matches!(v, Value::Error(_));
    }
    match v {
        Value::Bool(b) => *b == (k == 1),
        Value::Number(n) => (*n != 0.0) == (k == 1),
        Value::Empty => k == 2,
        Value::Error(_) => false,
        _ => true,
    }
}

/// Whether the arguments of `INDEX` that begin at `t[i]` are a reference and one or two numbers:
/// it then reads one cell of the reference, not all of them
pub(super) fn index_reads_one(t: &[Tok], i: usize) -> bool {
    if !matches!(t.get(i), Some(Tok::Range(..) | Tok::Sheet(..) | Tok::Table(..) | Tok::TableX(..))) || t.get(i + 1) != Some(&Tok::Comma) {
        return false;
    }
    let (mut depth, mut commas) = (0, 1);
    for k in i + 2..t.len() {
        match &t[k] {
            Tok::LParen | Tok::LBrace => depth += 1,
            Tok::RParen | Tok::RBrace if depth > 0 => depth -= 1,
            Tok::RParen => return commas <= 2 && t[k - 1] != Tok::Comma,
            Tok::Comma if depth == 0 => {
                if t[k - 1] == Tok::Comma {
                    return false;
                }
                commas += 1;
            }
            _ => {}
        }
    }
    false
}

impl<'a> P<'a> {
    pub(super) fn peek(&self) -> Option<&Tok> {
        self.t.get(self.i)
    }
    pub(super) fn next(&mut self) -> Option<Tok> {
        let t = self.t.get(self.i).cloned();
        self.i += 1;
        t
    }

    pub(super) fn cell(&self, p: Pos) -> Value {
        self.resolved.get(&p).cloned().unwrap_or_else(|| self.sheet.value(p))
    }

    pub(super) fn range_values(&self, a: Pos, z: Pos) -> Vec<Value> {
        let (a, z) = clamp_span(self.sheet.extent(), a, z);
        let (r0, r1) = (a.row.min(z.row), a.row.max(z.row));
        let (c0, c1) = (a.col.min(z.col), a.col.max(z.col));
        let skip = self.skip_hidden.get();
        let mut v = Vec::new();
        for r in r0..=r1 {
            // SUBTOTAL/AGGREGATE のときだけ、隠れた行は数に入れない
            if (skip >= 1 && self.sheet.row_filtered(r))
                || (skip >= 2 && self.sheet.row_hidden(r))
            {
                continue;
            }
            for c in c0..=c1 {
                let p = Pos::new(r, c);
                if self.skip_nested.get() && self.sheet.is_subtotal(p) {
                    v.push(Value::Empty);
                } else {
                    v.push(self.cell(p));
                }
            }
        }
        v
    }

    // ECMA-376 18.17.2.2, loosest first: comparison, `&`, `+ -`, `* /`, `^`, `%`, negation.
    // Every level is taken from the left
    pub(super) fn expr(&mut self) -> Result<Value, String> {
        let _depth = DepthGuard::enter()?;
        let mut v = self.concat()?;
        while let Some(Tok::Cmp(op)) = self.peek().cloned() {
            self.next();
            let rhs = self.concat()?;
            if !matches!(op.as_str(), "=" | "<>" | "<" | ">" | "<=" | ">=") {
                return Err(format!("比較演算子が不正: {op}"));
            }
            if let Value::Error(_) = v {
                continue;
            }
            v = match rhs {
                e @ Value::Error(_) => e,
                r => Value::Bool(cmp_values(op.as_str(), &v, &r)),
            };
        }
        Ok(v)
    }

    pub(super) fn concat(&mut self) -> Result<Value, String> {
        let mut v = self.add()?;
        while let Some(Tok::Op('&')) = self.peek() {
            self.next();
            let r = self.add()?;
            if let Value::Error(_) = v { continue }
            if let Value::Error(_) = r { v = r; continue }
            // & joins the texts; neither side is read as a number
            v = Value::Text(format!("{}{}", v.display(), r.display()));
        }
        Ok(v)
    }

    pub(super) fn add(&mut self) -> Result<Value, String> {
        let mut v = self.mul()?;
        while let Some(Tok::Op(o @ ('+' | '-'))) = self.peek().cloned() {
            self.next();
            let r = self.mul()?;
            // エラーは伝播する(表計算の作法)。ここで消すと循環参照が0になって隠れる
            if let Value::Error(_) = v { continue }
            if let Value::Error(_) = r { v = r; continue }
            // **打ち消し合ったら 0 にします**(LibreOffice と同じ)。
            // 式の評価はここと funcs.rs の2本あるので、両方に入れます
            v = match arith2(&v, &r) {
                Err(e) => e,
                Ok((x, y)) => Value::Number(if o == '+' {
                    super::funcs::snapped_sum(x, y)
                } else {
                    super::funcs::snapped_difference(x, y)
                }),
            };
        }
        Ok(v)
    }


    pub(super) fn mul(&mut self) -> Result<Value, String> {
        let mut v = self.pow()?;
        while let Some(Tok::Op(o @ ('*' | '/'))) = self.peek().cloned() {
            self.next();
            let r = self.pow()?;
            if let Value::Error(_) = v { continue }
            if let Value::Error(_) = r { v = r; continue }
            // **型の誤りが零除算より先に立つ。** `="あ"/0` は Excel でも
            // #VALUE!(#DIV/0! ではない)
            let (x, y) = match arith2(&v, &r) {
                Err(e) => {
                    v = e;
                    continue;
                }
                Ok(p) => p,
            };
            if o == '/' && y == 0.0 {
                return Ok(Value::Error("#DIV/0!".into()));
            }
            v = super::funcs::finite(if o == '*' { x * y } else { x / y });
        }
        Ok(v)
    }

    /// `^` binds to the left: `2^3^2` is `(2^3)^2` = 64, as in Excel (ECMA-376 18.17.2.2)
    pub(super) fn pow(&mut self) -> Result<Value, String> {
        let mut v = self.percent()?;
        while let Some(Tok::Op('^')) = self.peek() {
            self.next();
            let _depth = DepthGuard::enter()?;
            let r = self.percent()?;
            if let Value::Error(_) = v { continue }
            v = match arith2(&v, &r) {
                Err(e) => e,
                Ok((x, y)) => match x.powf(y) {
                    n if n.is_finite() => Value::Number(n),
                    _ => Value::Error("#NUM!".into()),
                },
            };
        }
        Ok(v)
    }

    /// A percent sign after a value divides it by 100; it binds tighter than `^` and looser
    /// than the sign in front (ECMA-376 18.17.2.2)
    pub(super) fn percent(&mut self) -> Result<Value, String> {
        let mut v = self.unary()?;
        while let Some(Tok::Op('%')) = self.peek() {
            self.next();
            v = match v {
                e @ Value::Error(_) => e,
                v => match arith(&v) {
                    Err(e) => e,
                    Ok(x) => Value::Number(x / 100.0),
                },
            };
        }
        Ok(v)
    }

    pub(super) fn unary(&mut self) -> Result<Value, String> {
        match self.peek().cloned() {
            Some(Tok::Op('-')) => {
                self.next();
                let _depth = DepthGuard::enter()?;
                match self.unary()? {
                    e @ Value::Error(_) => Ok(e),
                    v => Ok(match arith(&v) {
                        Err(e) => e,
                        Ok(x) => Value::Number(-x),
                    }),
                }
            }
            Some(Tok::Op('+')) => {
                self.next();
                let _depth = DepthGuard::enter()?;
                self.unary()
            }
            _ => self.atom(),
        }
    }

    pub(super) fn args(&mut self) -> Result<Vec<Arg>, String> {
        self.args_with(None)
    }

    /// The arguments of a call. `single` names the arguments that take one value each (an empty
    /// list: all of them): a range there is the cell in the row or column of the formula, as
    /// everywhere outside an array formula
    pub(super) fn args_with(&mut self, single: Option<&[usize]>) -> Result<Vec<Arg>, String> {
        // 関数の引数は**配列数式として**読む — 範囲は形(列数)を保ち、
        // あふれる関数(FILTER 等)や要素ごとの演算(C1:C9>100、
        // SEQUENCE(3)*2)もそのまま並びとして渡る。
        // 1つの値に落ちるものは従来どおり1つの値
        let mut out: Vec<Arg> = Vec::new();
        if let Some(Tok::RParen) = self.peek() {
            self.next();
            return Ok(out);
        }
        // Every argument is read, but only the branch that IF or IFERROR answers counts for the
        // order of the calculation. A condition that is not ready itself chooses no branch
        let branches = match self.i.checked_sub(2).and_then(|k| self.t.get(k)) {
            Some(Tok::Name(n)) if n == "IF" || n == "IFERROR" => Some(n == "IF"),
            _ => None,
        };
        let before = self.sheet.unready();
        let mut held = before;
        loop {
            if branches.is_some() && !out.is_empty() {
                if out.len() == 1 {
                    held = self.sheet.unready();
                } else if held > before || !branch_taken(branches == Some(true), &out[0], out.len() - 1) {
                    self.sheet.forget_unready(held);
                } else {
                    held = self.sheet.unready();
                }
            }
            let one = single.is_some_and(|at| at.is_empty() || at.contains(&out.len()));
            // A range of another sheet that is a whole argument (`Raw!A:A`) becomes the argument
            // as it is: going through rows would copy every value twice more, and a criteria
            // function over tens of thousands of such calls spends its time there
            if let (false, Some(Tok::Sheet(name, a, z)), Some(Tok::Comma | Tok::RParen)) = (one, self.t.get(self.i), self.t.get(self.i + 1)) {
                if let Some((cols, vals)) = self.sheet_shared(name, *a, *z) {
                    self.i += 1;
                    out.push(Arg::Rect(cols, Cells::Shared(vals)));
                    match self.next() {
                        Some(Tok::Comma) => continue,
                        Some(Tok::RParen) => break,
                        _ => return Err("引数の括弧が閉じていません".into()),
                    }
                }
            }
            // Nothing between two commas, or before the closing bracket: an empty value
            if matches!(self.peek(), Some(Tok::Comma | Tok::RParen)) {
                out.push(Arg::One(Value::Empty));
                match self.next() {
                    Some(Tok::Comma) => continue,
                    _ => break,
                }
            }
            // A single cell as a whole argument is a reference (see `Arg::Cell`)
            let bare_cell = match (self.t.get(self.i), self.t.get(self.i + 1)) {
                (Some(Tok::Ref(_)), Some(Tok::Comma | Tok::RParen)) => true,
                (Some(Tok::Sheet(_, a, z)), Some(Tok::Comma | Tok::RParen)) => a == z,
                _ => false,
            };
            let v = if one {
                AVal::One(self.expr()?)
            } else {
                AP { p: self }.expr()?
            };
            // 2次元の並びを(列数, 行優先の値)に直す
            let flat = |rows: Vec<Vec<Value>>| -> (u32, Vec<Value>) {
                let w = rows.iter().map(|r| r.len()).max().unwrap_or(0).max(1);
                let mut vals = Vec::new();
                for row in &rows {
                    for c in 0..w {
                        vals.push(row.get(c).cloned().unwrap_or(Value::Empty));
                    }
                }
                (w as u32, vals)
            };
            out.push(match v {
                AVal::One(x) if bare_cell => Arg::Cell(x),
                AVal::One(x) => Arg::One(x),
                AVal::Arr(rows) => {
                    let (w, vals) = flat(rows);
                    Arg::Rect(w, vals.into())
                }
                // 参照の和は領域の形を控えて、値は続けて並べる
                AVal::Union(areas) => {
                    let mut shape = Vec::new();
                    let mut vals = Vec::new();
                    for rows in areas {
                        let (w, vs) = flat(rows);
                        shape.push((w, vs.len()));
                        vals.extend(vs);
                    }
                    Arg::Union(shape, vals)
                }
            });
            match self.next() {
                Some(Tok::Comma) => continue,
                Some(Tok::RParen) => break,
                _ => return Err("引数の括弧が閉じていません".into()),
            }
        }
        if branches.is_some() && out.len() > 1 && (held > before || !branch_taken(branches == Some(true), &out[0], out.len() - 1)) {
            self.sheet.forget_unready(held);
        }
        Ok(out)
    }

    /// `INDEX(reference, row, [column])` that answers one cell: only that cell is read. Stands
    /// behind the opening bracket. None, with nothing taken, for the other forms (a whole row or
    /// column, an array, an area number, an error among the numbers)
    pub(super) fn index_one(&mut self) -> Result<Option<Value>, String> {
        let start = self.i;
        if !index_reads_one(self.t, start) || self.skip_hidden.get() != 0 || self.skip_nested.get() {
            return Ok(None);
        }
        let Some(Ok((sheet, a, z))) = self.t.get(start).and_then(|t| self.token_place(t)) else { return Ok(None) };
        let noted = self.sheet.unready();
        self.i = start + 1;
        let mut given = Vec::new();
        while self.peek() == Some(&Tok::Comma) {
            self.next();
            match (AP { p: self }).expr()? {
                AVal::One(Value::Number(n)) => given.push(n),
                _ => break,
            }
        }
        let (rows, cols) = (a.row.abs_diff(z.row) as usize + 1, a.col.abs_diff(z.col) as usize + 1);
        let place = match given.as_slice() {
            [n] if rows == 1 => Some((1, *n as usize)),
            [n] if cols == 1 => Some((*n as usize, 1)),
            [r, c] => Some((*r as usize, *c as usize)),
            _ => None,
        };
        let value = match place {
            Some((r, c)) if self.peek() == Some(&Tok::RParen) && r > 0 && c > 0 => {
                if r > rows || c > cols {
                    Some(Value::Error("#REF!".into()))
                } else {
                    let p = Pos::new(a.row.min(z.row) + r as u32 - 1, a.col.min(z.col) + c as u32 - 1);
                    match &sheet {
                        None => Some(self.cell(p)),
                        Some(n) => self.others.iter().find(|g| g.name() == n).map(|g| g.value(p)),
                    }
                }
            }
            _ => None,
        };
        if value.is_some() {
            self.next();
        } else {
            self.i = start;
            self.sheet.forget_unready(noted);
        }
        Ok(value)
    }

    /// 配列定数 `{1,2;3,4}` の中身を読む(`{` は読んだ後に呼ぶ)。
    /// 中身は定数だけ — 数(負の符号つきも)・文字・TRUE/FALSE。
    /// `,` が列の区切り、`;` が行の区切り(Excel と同じ書き方)
    pub(super) fn array_const(&mut self) -> Result<Vec<Vec<Value>>, String> {
        let mut rows = vec![Vec::new()];
        loop {
            let v = match self.next() {
                Some(Tok::Num(n)) => Value::Number(n),
                Some(Tok::Str(s)) => Value::Text(s),
                Some(Tok::Err(e)) => Value::Error(e.into()),
                Some(Tok::Op(sign @ ('-' | '+'))) => match self.next() {
                    Some(Tok::Num(n)) => Value::Number(if sign == '-' { -n } else { n }),
                    _ => return Err("配列定数の符号の後ろが数ではありません".into()),
                },
                Some(Tok::Name(n)) if n == "TRUE" => Value::Bool(true),
                Some(Tok::Name(n)) if n == "FALSE" => Value::Bool(false),
                _ => return Err("配列定数の中身が読めません".into()),
            };
            rows.last_mut().expect("1行は必ずある").push(v);
            match self.next() {
                Some(Tok::Comma) => {}
                Some(Tok::Semi) => rows.push(Vec::new()),
                Some(Tok::RBrace) => return Ok(rows),
                _ => return Err("配列定数が閉じていません".into()),
            }
        }
    }

    /// The range of another sheet as shared values, when that sheet keeps them ready
    pub(super) fn sheet_shared(&self, name: &str, a: Pos, z: Pos) -> Option<(u32, std::rc::Rc<Vec<Value>>)> {
        if name == self.sheet.name() || self.skip_hidden.get() > 0 || self.skip_nested.get() {
            return None;
        }
        let other = self.others.iter().find(|s| s.name() == name)?;
        let (a, z) = clamp_span(other.extent(), a, z);
        let cols = a.col.abs_diff(z.col) + 1;
        other.range_shared(a, z).map(|v| (cols, v))
    }

    /// 別のシートの範囲を答える。直書きの `Sheet2!A1` と
    /// `INDIRECT("Sheet2!A1")` の両方がここを通る(道を1本にする)。
    /// 自分のシート名なら普通の範囲、知らない名前と1枚だけの計算では #REF!
    pub(super) fn sheet_ans(&self, name: &str, a: Pos, z: Pos) -> RefAns {
        if name.eq_ignore_ascii_case(self.sheet.name()) {
            return RefAns::At(a, z);
        }
        match self.others.iter().find(|s| s.name().eq_ignore_ascii_case(name)) {
            // 別のシートの値は**その時の値**を写す(位置では持ち帰れない)
            Some(other) => {
                let (a, z) = clamp_span(other.extent(), a, z);
                let cols = a.col.abs_diff(z.col) + 1;
                let (skip, nested) = (self.skip_hidden.get(), self.skip_nested.get());
                if skip == 0 && !nested {
                    if let Some(vals) = other.range_ready(a, z) {
                        return RefAns::Rect(cols, vals);
                    }
                }
                let mut vals = Vec::new();
                for r in a.row.min(z.row)..=a.row.max(z.row) {
                    // SUBTOTAL leaves the hidden rows of another sheet out too
                    if (skip >= 1 && other.row_filtered(r)) || (skip >= 2 && other.row_hidden(r)) {
                        continue;
                    }
                    for c in a.col.min(z.col)..=a.col.max(z.col) {
                        let p = Pos::new(r, c);
                        vals.push(if nested && other.is_subtotal(p) { Value::Empty } else { other.value(p) });
                    }
                }
                RefAns::Rect(cols, vals)
            }
            // 知らない名前・1枚だけの計算では #REF!(黙って自シートと読まない)
            None => RefAns::Bad(Value::Error("#REF!".into())),
        }
    }

    /// The value that LET gave to a name
    pub(super) fn bound(&self, name: &str) -> Option<&AVal> {
        self.lets.iter().rev().find(|(n, _)| n == name).map(|(_, v)| v)
    }

    /// LET from after its `(` to its closing bracket. The names hold inside it only
    pub(super) fn let_body<T: From<Value>>(&mut self, body: impl Fn(&mut Self) -> Result<T, String>) -> Result<T, String> {
        let depth = self.lets.len();
        let r = self.let_pairs(body);
        self.lets.truncate(depth);
        r
    }

    /// Pairs of a name and its value, and then the formula. A value may be an array
    fn let_pairs<T: From<Value>>(&mut self, body: impl Fn(&mut Self) -> Result<T, String>) -> Result<T, String> {
        loop {
            // A name only when `,` follows: the formula can be a name alone (`LET(x,1,x)`)
            let pair = matches!(
                (self.t.get(self.i), self.t.get(self.i + 1)),
                (Some(Tok::Name(_)), Some(Tok::Comma))
            );
            if pair {
                let Some(Tok::Name(n)) = self.t.get(self.i).cloned() else {
                    unreachable!("上で確かめた")
                };
                self.i += 2;
                let v = AP { p: self }.expr()?;
                self.lets.push((n, v));
                match self.next() {
                    Some(Tok::Comma) => continue,
                    // There is no formula after the last value
                    _ => return Ok(Value::Error("#VALUE!".into()).into()),
                }
            }
            let body = body(self)?;
            return match self.next() {
                Some(Tok::RParen) => Ok(body),
                _ => Err("引数の括弧が閉じていません".into()),
            };
        }
    }

    /// 構造化参照を範囲に直す。表の名前(省いたらいまのセルが入っている表)と
    /// **見出しの字**で列を引く。見出し行の無い表は、ファイルが与えた列の名前(`col_names`)で引く
    pub(super) fn table_range(&self, tbl: Option<&str>, col: &str, this_row: bool) -> Option<(Pos, Pos)> {
        let inside = |t: &crate::TableDef, p: Pos| {
            p.row >= t.a.row && p.row <= t.b.row && p.col >= t.a.col && p.col <= t.b.col
        };
        let t = match tbl {
            Some(n) => self.sheet.tables().iter().find(|t| t.name == n)?,
            None => self.sheet.tables().iter().find(|t| inside(t, self.at))?,
        };
        // 見出しの字で列を引く。**中身の無いセルは空文字**なので、
        // `value` の答えをそのまま比べれば足ります(`Value::Empty` の
        // `display` は空文字です)。A table without a header row has the names the file gave
        // (`col_names`): formulas keep finding their columns when the header row is switched off
        let head = |c: u32| {
            if t.header {
                self.sheet.value(Pos::new(t.a.row, c)).display()
            } else {
                t.col_names.get((c - t.a.col) as usize).cloned().unwrap_or_default()
            }
        };
        let c = find_column(t.a.col..=t.b.col, head, col)?;
        let d0 = t.a.row + u32::from(t.header);
        if this_row {
            // いまの行の同じ列。表の外や見出しの行なら引けない
            if self.at.row < d0 || self.at.row > t.b.row {
                return None;
            }
            return Some((Pos::new(self.at.row, c), Pos::new(self.at.row, c)));
        }
        // データ本体(見出しと合計行は外す)
        let r0 = d0;
        let r1 = if t.totals { t.b.row.checked_sub(1)? } else { t.b.row };
        (r0 <= r1).then_some((Pos::new(r0, c), Pos::new(r1, c)))
    }

    /// The cells of a structured reference with item specifiers or a column range
    /// (`Tbl[[#Data],[a]:[b]]`, `Tbl[#All]`), as (width, values by rows). `rows` is a mask of
    /// `TBL_*`; `first` and `last` name the columns by their headings (None: every column).
    /// A table of another sheet is read where the table is; `#This Row` is of the own sheet
    pub(super) fn table_area_values(
        &self,
        tbl: Option<&str>,
        rows: u8,
        first: Option<&str>,
        last: Option<&str>,
    ) -> Option<(usize, Vec<Value>)> {
        let (grid, a, z) = self.table_area(tbl, rows, first, last)?;
        let width = (z.col - a.col + 1) as usize;
        if std::ptr::addr_eq(grid as *const dyn Grid, self.sheet as *const dyn Grid) {
            return Some((width, self.range_values(a, z)));
        }
        let mut v = Vec::new();
        for r in a.row..=z.row {
            for c in a.col..=z.col {
                v.push(grid.value(Pos::new(r, c)));
            }
        }
        Some((width, v))
    }

    /// Where [`Self::table_area_values`] reads: the sheet of the table and two corners
    fn table_area(
        &self,
        tbl: Option<&str>,
        rows: u8,
        first: Option<&str>,
        last: Option<&str>,
    ) -> Option<(&'a dyn Grid, Pos, Pos)> {
        table_area(self.sheet, self.others, self.at, tbl, rows, first, last)
    }

    /// The cells a reference token names; None for another token
    fn token_place(&self, t: &Tok) -> Option<Result<Place, Value>> {
        let table = |tbl: &Option<String>, rows: u8, first: Option<&str>, last: Option<&str>| {
            match self.table_area(tbl.as_deref(), rows, first, last) {
                Some((g, a, z)) => {
                    let own = std::ptr::addr_eq(g as *const dyn Grid, self.sheet as *const dyn Grid);
                    Ok(((!own).then(|| g.name().to_string()), a, z))
                }
                None => Err(Value::Error("#REF!".into())),
            }
        };
        Some(match t {
            Tok::Ref(p) => Ok((None, *p, *p)),
            Tok::Range(a, z) => Ok((None, *a, *z)),
            Tok::Sheet(n, a, z) => Ok(((n != self.sheet.name()).then(|| n.clone()), *a, *z)),
            Tok::Table(tbl, col, this_row) => table(tbl, if *this_row { TBL_THIS_ROW } else { TBL_DATA }, Some(col), None),
            Tok::TableX(tbl, rows, first, last) => table(tbl, *rows, first.as_deref(), last.as_deref()),
            _ => return None,
        })
    }

    /// Whether what stands here is the left side of a range operator: a reference, or a call
    /// that answers one (INDEX, OFFSET, INDIRECT), with `:` after it (ECMA-376 18.17.2.2)
    pub(super) fn at_range(&self) -> bool {
        let mut k = self.i;
        match self.t.get(k) {
            Some(Tok::Ref(_) | Tok::Range(..) | Tok::Sheet(..) | Tok::Table(..) | Tok::TableX(..)) => {}
            Some(Tok::Name(n)) if matches!(n.as_str(), "INDEX" | "OFFSET" | "INDIRECT") => {
                let mut depth = 0;
                loop {
                    k += 1;
                    match self.t.get(k) {
                        Some(Tok::LParen) => depth += 1,
                        Some(Tok::RParen) => depth -= 1,
                        Some(_) => {}
                        None => return false,
                    }
                    if depth == 0 {
                        break;
                    }
                }
            }
            _ => return false,
        }
        self.t.get(k + 1) == Some(&Tok::Colon)
    }

    /// Whether `INDEX(reference, …)` stands here with a row or a column left out or 0: the
    /// answer is then a whole row or column of the reference
    pub(super) fn at_whole_index(&self) -> bool {
        let is_ref = |t: Option<&Tok>| matches!(t, Some(Tok::Ref(_) | Tok::Range(..) | Tok::Sheet(..) | Tok::Table(..) | Tok::TableX(..)));
        if !(matches!(self.t.get(self.i), Some(Tok::Name(n)) if n == "INDEX")
            && self.t.get(self.i + 1) == Some(&Tok::LParen)
            && is_ref(self.t.get(self.i + 2))
            && self.t.get(self.i + 3) == Some(&Tok::Comma))
        {
            return false;
        }
        let (mut depth, mut slot, mut whole) = (0, 0, false);
        for k in self.i + 4..self.t.len() {
            match &self.t[k] {
                Tok::LParen | Tok::LBrace => depth += 1,
                Tok::RParen | Tok::RBrace if depth > 0 => depth -= 1,
                t @ (Tok::Comma | Tok::RParen) if depth == 0 => {
                    slot += 1;
                    let empty = matches!(self.t[k - 1], Tok::Comma);
                    let zero = self.t[k - 1] == Tok::Num(0.0) && self.t[k - 2] == Tok::Comma;
                    whole |= slot <= 2 && (empty || zero);
                    if *t == Tok::RParen {
                        // With an area number it is not this form
                        return whole && slot <= 2;
                    }
                }
                _ => {}
            }
        }
        false
    }

    /// A reference with the range operators after it: the range around all of them
    pub(super) fn reference(&mut self) -> Result<Result<Place, Value>, String> {
        let _depth = DepthGuard::enter()?;
        let mut place = self.one_reference()?;
        while self.peek() == Some(&Tok::Colon) {
            self.next();
            let other = self.one_reference()?;
            place = match (place, other) {
                (Ok((n, a, z)), Ok((m, b, y))) if n == m => Ok((
                    n,
                    Pos::new(a.row.min(z.row).min(b.row.min(y.row)), a.col.min(z.col).min(b.col.min(y.col))),
                    Pos::new(a.row.max(z.row).max(b.row.max(y.row)), a.col.max(z.col).max(b.col.max(y.col))),
                )),
                (Err(e), _) | (_, Err(e)) => Err(e),
                _ => Err(Value::Error("#VALUE!".into())),
            };
        }
        Ok(place)
    }

    fn one_reference(&mut self) -> Result<Result<Place, Value>, String> {
        let Some(t) = self.next() else { return Err("参照がありません".into()) };
        if let Some(p) = self.token_place(&t) {
            return Ok(p);
        }
        let Tok::Name(name) = t else { return Err("参照ではありません".into()) };
        if self.next() != Some(Tok::LParen) {
            return Err("参照ではありません".into());
        }
        match name.as_str() {
            "OFFSET" | "INDIRECT" => Ok(match self.ref_call(&name)? {
                RefAns::At(a, z) => Ok((None, a, z)),
                RefAns::Bad(v) => Err(v),
                // The position on another sheet is not carried back
                RefAns::Rect(..) => Err(Value::Error("#VALUE!".into())),
            }),
            "INDEX" => self.index_place(),
            _ => Err("参照ではありません".into()),
        }
    }

    /// `INDEX(reference, row, [column], [area])` as a reference. 0 or nothing takes the whole
    /// row or column; with one number on a single row it is the column (18.17.7.176)
    fn index_place(&mut self) -> Result<Result<Place, Value>, String> {
        let base = self.reference()?;
        let mut given = Vec::new();
        loop {
            match self.next() {
                Some(Tok::Comma) => given.push(match self.peek() {
                    Some(Tok::Comma | Tok::RParen) => Ok(0.0),
                    _ => arith(&self.expr()?),
                }),
                Some(Tok::RParen) => break,
                _ => return Err("引数の括弧が閉じていません".into()),
            }
        }
        let (n, a, z) = match base {
            Ok(b) => b,
            Err(e) => return Ok(Err(e)),
        };
        let given: Vec<f64> = match given.into_iter().collect() {
            Ok(g) => g,
            Err(e) => return Ok(Err(e)),
        };
        let (rows, cols) = (i64::from(a.row.abs_diff(z.row)) + 1, i64::from(a.col.abs_diff(z.col)) + 1);
        let mut row = given.first().map(|v| *v as i64).unwrap_or(0);
        let mut col = given.get(1).map(|v| *v as i64).unwrap_or(0);
        if given.len() == 1 && rows == 1 {
            (row, col) = (0, row);
        }
        if !(0..=rows).contains(&row) || !(0..=cols).contains(&col) {
            return Ok(Err(Value::Error("#REF!".into())));
        }
        let (r0, c0) = (a.row.min(z.row), a.col.min(z.col));
        let (r1, r2) = if row == 0 { (0, rows - 1) } else { (row - 1, row - 1) };
        let (c1, c2) = if col == 0 { (0, cols - 1) } else { (col - 1, col - 1) };
        Ok(Ok((n, Pos::new(r0 + r1 as u32, c0 + c1 as u32), Pos::new(r0 + r2 as u32, c0 + c2 as u32))))
    }

    /// The values of a range made with the range operator, as (width, values by rows)
    pub(super) fn place_values(&mut self) -> Result<Result<(usize, Vec<Value>), Value>, String> {
        Ok(match self.reference()? {
            Err(e) => Err(e),
            Ok((n, a, z)) => {
                let width = (a.col.abs_diff(z.col) + 1) as usize;
                match n {
                    None => Ok((width, self.range_values(a, z))),
                    Some(n) => match self.sheet_ans(&n, a, z) {
                        RefAns::Rect(cols, vals) => Ok((cols as usize, vals)),
                        RefAns::At(a, z) => Ok((width, self.range_values(a, z))),
                        RefAns::Bad(v) => Err(v),
                    },
                }
            }
        })
    }

    /// The values of a structured reference, as (width, values by rows).
    /// A table of the own sheet is read as before ([`Self::table_range`]).
    /// Otherwise, a table named in the reference is looked for in the other
    /// sheets (table names are workbook-wide) and read from that sheet.
    /// `[@column]` means the own sheet's table only.
    pub(super) fn table_values(&self, tbl: Option<&str>, col: &str, this_row: bool) -> Option<(usize, Vec<Value>)> {
        if let Some((a, z)) = self.table_range(tbl, col, this_row) {
            let cols = (a.col.abs_diff(z.col) + 1) as usize;
            return Some((cols, self.range_values(a, z)));
        }
        let name = tbl?;
        if this_row || self.sheet.tables().iter().any(|t| t.name == name) {
            return None;
        }
        let other = self.others.iter().find(|g| g.tables().iter().any(|t| t.name == name))?;
        let t = other.tables().iter().find(|t| t.name == name)?;
        let head = |c: u32| {
            if t.header {
                other.value(Pos::new(t.a.row, c)).display()
            } else {
                t.col_names.get((c - t.a.col) as usize).cloned().unwrap_or_default()
            }
        };
        let c = find_column(t.a.col..=t.b.col, head, col)?;
        let r0 = t.a.row + u32::from(t.header);
        let r1 = if t.totals { t.b.row.checked_sub(1)? } else { t.b.row };
        if r0 > r1 {
            return None;
        }
        Some((1, (r0..=r1).map(|r| other.value(Pos::new(r, c))).collect()))
    }

    /// ブックの並び順のシート一覧(自分を含む)。串刺し集計が使う —
    /// others は「自分より前」+「自分より後」の並びなので、
    /// sheet_at の所へ自分を挿し戻せば元の順になる
    pub(super) fn sheets_in_order(&self) -> Vec<&'a dyn Grid> {
        let k = self.sheet_at.min(self.others.len());
        let mut v: Vec<&'a dyn Grid> = Vec::with_capacity(self.others.len() + 1);
        v.extend(self.others[..k].iter().copied());
        v.push(self.sheet);
        v.extend(self.others[k..].iter().copied());
        v
    }

    /// 串刺し集計 `Sheet1:Sheet3!A1` — 並び順で2枚の間にある全シートの
    /// 同じ場所を集めて1つの並びにする。どちらかの名前が無ければ #REF!
    pub(super) fn sheet3_ans(&self, from: &str, to: &str, a: Pos, z: Pos) -> RefAns {
        let all = self.sheets_in_order();
        let (Some(i), Some(j)) = (
            all.iter().position(|s| s.name() == from),
            all.iter().position(|s| s.name() == to),
        ) else {
            return RefAns::Bad(Value::Error("#REF!".into()));
        };
        let (i, j) = (i.min(j), i.max(j));
        // 列全体なら、串刺しの全シートの中で一番広い所まで
        let widest = all[i..=j].iter().fold((0u32, 0u32), |(r, c), sh| {
            let e = sh.extent();
            (r.max(e.0), c.max(e.1))
        });
        let (a, z) = clamp_span(widest, a, z);
        let cols = a.col.abs_diff(z.col) + 1;
        let mut vals = Vec::new();
        for sh in &all[i..=j] {
            for r in a.row.min(z.row)..=a.row.max(z.row) {
                for c in a.col.min(z.col)..=a.col.max(z.col) {
                    let p = Pos::new(r, c);
                    // 自分のシートは計算途中の値(resolved)を見る
                    vals.push(if sh.name() == self.sheet.name() {
                        self.cell(p)
                    } else {
                        sh.value(p)
                    });
                }
            }
        }
        RefAns::Rect(cols, vals)
    }

    /// `CELL(kind, [reference])` after its opening bracket: what is known of the first cell of the
    /// reference, or of the cell of the formula (18.17.7.29). The kinds about the look of a cell
    /// (format, color, width, …) are not answered: #N/A
    fn cell_info(&mut self) -> Result<Value, String> {
        let kind = self.expr()?.display().to_ascii_lowercase();
        let (sheet, p) = match self.next() {
            Some(Tok::RParen) => (None, self.at),
            Some(Tok::Comma) => {
                let place = self.reference()?;
                if self.next() != Some(Tok::RParen) {
                    return Err("引数の括弧が閉じていません".into());
                }
                match place {
                    Ok((n, a, z)) => (n, Pos::new(a.row.min(z.row), a.col.min(z.col))),
                    Err(e) => return Ok(e),
                }
            }
            _ => return Err("引数の括弧が閉じていません".into()),
        };
        let value = |me: &Self| match &sheet {
            None => me.cell(p),
            Some(n) => me.others.iter().find(|s| s.name() == n).map(|s| s.value(p)).unwrap_or(Value::Error("#REF!".into())),
        };
        Ok(match kind.as_str() {
            "filename" => Value::Text(cell_filename(self.book_path, sheet.as_deref().unwrap_or(self.sheet.name()))),
            "row" => Value::Number(f64::from(p.row + 1)),
            "col" => Value::Number(f64::from(p.col + 1)),
            "address" => {
                let a1 = p.a1();
                let k = a1.find(|c: char| c.is_ascii_digit()).unwrap_or(0);
                let a1 = format!("${}${}", &a1[..k], &a1[k..]);
                Value::Text(match &sheet {
                    None => a1,
                    Some(n) => format!("{}!{a1}", crate::refs::quote_sheet(n)),
                })
            }
            "contents" => match value(self) {
                Value::Empty => Value::Number(0.0),
                v => v,
            },
            "type" => Value::Text(
                match value(self) {
                    Value::Empty => "b",
                    Value::Text(_) => "l",
                    _ => "v",
                }
                .into(),
            ),
            "color" | "format" | "parentheses" | "prefix" | "protect" | "width" => Value::Error("#N/A".into()),
            _ => Value::Error("#VALUE!".into()),
        })
    }

    /// OFFSET / INDIRECT — **計算して決まる参照**。
    /// Ok(RefAns) / Err(構文エラー) の2層
    pub(super) fn ref_call(&mut self, name: &str) -> Result<RefAns, String> {
        if name == "INDIRECT" {
            // INDIRECT(文字列, [参照形式]) — "A1"・"A1:B2"・"別の表!A1" を受ける。
            // 参照形式が FALSE なら R1C1 形式("R2C3"・"R[1]C[-1]")として読む
            let v = self.expr()?;
            let a1 = match self.next() {
                Some(Tok::RParen) => true,
                Some(Tok::Comma) => {
                    // Nothing after the comma is FALSE
                    let a1 = match self.peek() {
                        Some(Tok::RParen) => false,
                        _ => self.expr()?.as_number() != 0.0,
                    };
                    match self.next() {
                        Some(Tok::RParen) => a1,
                        _ => return Err("引数の括弧が閉じていません".into()),
                    }
                }
                _ => return Err("引数の括弧が閉じていません".into()),
            };
            if let Value::Error(_) = v {
                return Ok(RefAns::Bad(v));
            }
            let s = v.display();
            let (sheet_name, rest) = match s.rsplit_once('!') {
                Some((n, r)) => {
                    let bare = n.strip_prefix('\'').and_then(|x| x.strip_suffix('\'')).map(|x| x.replace("''", "'"));
                    (Some(bare.unwrap_or_else(|| n.to_string())), r.to_string())
                }
                None => (None, s),
            };
            // R1C1 は A1 に直してから同じ道を通す(R[1] はいまのセルから数える)
            let rest = if a1 {
                rest
            } else {
                let moved = crate::refs::formula_from_r1c1(&rest, self.at);
                // `A1` is no address of the R1C1 form
                if moved == rest {
                    return Ok(RefAns::Bad(Value::Error("#REF!".into())));
                }
                moved
            };
            let range = match rest.split_once(':') {
                Some((a, z)) => Pos::parse(a).zip(Pos::parse(z)).or_else(|| match lex(&rest).as_deref() {
                    // Whole rows or columns: "1:4", "A:B"
                    Ok([Tok::Range(a, z)]) => Some((*a, *z)),
                    _ => None,
                }),
                None => Pos::parse(&rest).map(|p| (p, p)),
            };
            let Some((a, z)) = range else {
                // A defined name, or a column of a table (`"表1[品名]"`)
                let place = (a1 && sheet_name.is_none()).then(|| {
                    let toks = match self.names {
                        Some(n) => n.expand(&rest, self.sheet_at, self.at).ok()?.toks,
                        None => lex(&rest).ok()?,
                    };
                    match toks.as_slice() {
                        [t] => self.token_place(t),
                        _ => None,
                    }
                });
                return Ok(match place.flatten() {
                    Some(Ok((None, a, z))) => RefAns::At(a, z),
                    Some(Ok((Some(n), a, z))) => self.sheet_ans(&n, a, z),
                    Some(Err(e)) => RefAns::Bad(e),
                    None => RefAns::Bad(Value::Error("#REF!".into())),
                });
            };
            return Ok(match sheet_name {
                None => RefAns::At(a, z),
                Some(n) => self.sheet_ans(&n, a, z),
            });
        }
        // OFFSET(基準, 行, 列, [高さ], [幅])
        let mut other: Option<String> = None;
        let (a, z) = match self.next() {
            Some(Tok::Ref(p)) => (p, p),
            Some(Tok::Range(a, z)) => (a, z),
            // The base can be on another sheet: the answer is on it too
            Some(Tok::Sheet(n, a, z)) => {
                other = Some(n);
                (a, z)
            }
            _ => return Ok(RefAns::Bad(Value::Error("#VALUE!".into()))),
        };
        let mut vals = Vec::new();
        loop {
            match self.next() {
                Some(Tok::Comma) => vals.push(match self.peek() {
                    Some(Tok::Comma | Tok::RParen) => None,
                    _ => Some(self.expr()?.as_number()),
                }),
                Some(Tok::RParen) => break,
                _ => return Err("引数の括弧が閉じていません".into()),
            }
        }
        if !(2..=4).contains(&vals.len()) {
            return Ok(RefAns::Bad(Value::Error("#VALUE!".into())));
        }
        let (r0, c0) = (a.row.min(z.row) as i64, a.col.min(z.col) as i64);
        let (dr, dc) = (vals[0].unwrap_or(0.0) as i64, vals[1].unwrap_or(0.0) as i64);
        let h = vals.get(2).copied().flatten().map(|v| v as i64).unwrap_or(i64::from(a.row.abs_diff(z.row)) + 1);
        let w = vals.get(3).copied().flatten().map(|v| v as i64).unwrap_or(i64::from(a.col.abs_diff(z.col)) + 1);
        let (nr, nc) = (r0 + dr, c0 + dc);
        // 表の外に出た参照は #REF!(Excel と同じ数え方の上限)
        if nr < 0 || nc < 0 || h < 1 || w < 1 || nr + h > 1_048_576 || nc + w > 16_384 {
            return Ok(RefAns::Bad(Value::Error("#REF!".into())));
        }
        let (a, z) = (Pos::new(nr as u32, nc as u32), Pos::new((nr + h - 1) as u32, (nc + w - 1) as u32));
        Ok(match other {
            Some(n) => self.sheet_ans(&n, a, z),
            None => RefAns::At(a, z),
        })
    }

    /// ROW / COLUMN / ROWS / COLUMNS — 参照の位置と大きさを答える。
    /// 値ではなく**参照そのもの**が要るので、args() で崩す前に読む。
    /// 引数なしの ROW()/COLUMN() は、いま計算しているセルの位置
    pub(super) fn pos_fn(&mut self, name: &str) -> Result<Value, String> {
        // ROWS/COLUMNS also take an array: the result of a spilling function,
        // an array constant or a table column. Only a plain reference is read
        // by position below; anything else is evaluated as an array and its
        // shape is counted
        if matches!(name, "ROWS" | "COLUMNS") {
            let plain = match self.peek() {
                Some(Tok::RParen) => true,
                Some(Tok::Ref(_) | Tok::Range(..) | Tok::Sheet(..)) => {
                    self.t.get(self.i + 1) == Some(&Tok::RParen)
                }
                _ => false,
            };
            if !plain {
                let args = self.args()?;
                return Ok(match args.as_slice() {
                    [Arg::Rect(w, vals)] => {
                        let w = (*w as usize).max(1);
                        Value::Number(if name == "ROWS" { vals.len().div_ceil(w) } else { w } as f64)
                    }
                    [Arg::One(e @ Value::Error(_))] => e.clone(),
                    [Arg::One(_)] => Value::Number(1.0),
                    _ => Value::Error("#VALUE!".into()),
                });
            }
        }
        let reference = self.at_range()
            || matches!(self.peek(), Some(Tok::Ref(_) | Tok::Range(..) | Tok::Sheet(..) | Tok::Table(..) | Tok::TableX(..)));
        let (a, z) = match self.peek() {
            Some(Tok::RParen) => (self.at, self.at),
            // A reference to another sheet has its position and size the same way (ROWS(前月!A:A))
            _ if reference => match self.reference()? {
                Ok((_, a, z)) => (a, z),
                Err(e) => {
                    return match self.next() {
                        Some(Tok::RParen) => Ok(e),
                        _ => Err("引数の括弧が閉じていません".into()),
                    }
                }
            },
            _ => return Ok(Value::Error("#VALUE!".into())),
        };
        match self.next() {
            Some(Tok::RParen) => {}
            _ => return Err("引数の括弧が閉じていません".into()),
        }
        Ok(Value::Number(match name {
            "ROW" => (a.row.min(z.row) + 1) as f64,
            "COLUMN" => (a.col.min(z.col) + 1) as f64,
            "ROWS" => (a.row.abs_diff(z.row) + 1) as f64,
            _ => (a.col.abs_diff(z.col) + 1) as f64,
        }))
    }

    /// `ROW(A1:A9)` and `COLUMN(A1:C1)` among arrays: the number of every row or column.
    /// Stands behind the opening bracket
    pub(super) fn row_numbers(&mut self, name: &str) -> Result<super::funcs::AVal, String> {
        use super::funcs::AVal;
        let refers = self.at_range()
            || matches!(self.peek(), Some(Tok::Range(..) | Tok::Sheet(..) | Tok::Table(..) | Tok::TableX(..)))
            || matches!(self.peek(), Some(Tok::Name(n)) if matches!(n.as_str(), "OFFSET" | "INDIRECT"));
        if refers {
            let place = self.reference()?;
            if self.next() != Some(Tok::RParen) {
                return Err("引数の括弧が閉じていません".into());
            }
            let (n, a, z) = match place {
                Ok(p) => p,
                Err(e) => return Ok(AVal::One(e)),
            };
            // A whole column or row has the size its values have
            let grid = n.and_then(|n| self.others.iter().find(|g| g.name() == n));
            let (a, z) = clamp_span(grid.map_or(self.sheet.extent(), |g| g.extent()), a, z);
            let number = |n: u32| Value::Number(n as f64 + 1.0);
            return Ok(if name == "ROW" {
                AVal::Arr((a.row.min(z.row)..=a.row.max(z.row)).map(|r| vec![number(r)]).collect())
            } else {
                AVal::Arr(vec![(a.col.min(z.col)..=a.col.max(z.col)).map(number).collect()])
            });
        }
        Ok(AVal::One(self.pos_fn(name)?))
    }

    /// The one cell a range stands for where one value is wanted: the cell of a column in the
    /// row of the formula, or of a row in its column (ECMA-376 18.17.2.7, implicit intersection).
    /// In a block of rows and columns it is the cell at the place of the formula (a block of
    /// another sheet, such as a merged cell). A formula outside gives #VALUE!
    fn crossing(&self, sheet: Option<&str>, a: Pos, z: Pos) -> Value {
        let (lo, hi) = (Pos::new(a.row.min(z.row), a.col.min(z.col)), Pos::new(a.row.max(z.row), a.col.max(z.col)));
        let pick = |lo: u32, hi: u32, at: u32| if lo == hi { Some(lo) } else { (lo..=hi).contains(&at).then_some(at) };
        let (Some(row), Some(col)) = (pick(lo.row, hi.row, self.at.row), pick(lo.col, hi.col, self.at.col)) else {
            return Value::Error("#VALUE!".into());
        };
        let p = Pos::new(row, col);
        match sheet.map(|n| self.sheet_ans(n, p, p)) {
            None | Some(RefAns::At(..)) => self.cell(p),
            Some(RefAns::Rect(_, vals)) => vals.into_iter().next().unwrap_or(Value::Empty),
            Some(RefAns::Bad(e)) => e,
        }
    }

    pub(super) fn atom(&mut self) -> Result<Value, String> {
        let place = matches!(self.peek(), Some(Tok::Range(..) | Tok::Sheet(..) | Tok::Table(..) | Tok::TableX(..)));
        if place || self.at_range() || self.at_whole_index() {
            return Ok(match self.reference()? {
                Ok((n, a, z)) => self.crossing(n.as_deref(), a, z),
                Err(e) => e,
            });
        }
        match self.next() {
            Some(Tok::Num(n)) => Ok(Value::Number(n)),
            Some(Tok::Str(s)) => Ok(Value::Text(s)),
            Some(Tok::Err(e)) => Ok(Value::Error(e.into())),
            Some(Tok::Ref(p)) => Ok(self.cell(p)),
            Some(Tok::Sheet3(from, to, a, z)) => {
                Ok(match self.sheet3_ans(&from, &to, a, z) {
                    RefAns::Rect(_, vals) => vals.into_iter().next().unwrap_or(Value::Empty),
                    RefAns::Bad(v) => v,
                    RefAns::At(a, z) => {
                        self.range_values(a, z).into_iter().next().unwrap_or(Value::Empty)
                    }
                })
            }
            Some(Tok::LParen) => {
                let v = self.expr()?;
                match self.next() {
                    Some(Tok::RParen) => Ok(v),
                    // `(A1:B2,C3:D4)` の参照の和。1つの値が要る場面では
                    // 使えない(Excel も #VALUE!)。残りは読み飛ばす
                    Some(Tok::Comma) => {
                        loop {
                            self.expr()?;
                            match self.next() {
                                Some(Tok::Comma) => continue,
                                Some(Tok::RParen) => break,
                                _ => return Err("括弧が閉じていません".into()),
                            }
                        }
                        Ok(Value::Error("#VALUE!".into()))
                    }
                    _ => Err("括弧が閉じていません".into()),
                }
            }
            // 配列定数。1つの値が要る場面では左上の値を使う
            // (並びのまま要る場面は配列の読み手 AP が受ける)
            Some(Tok::LBrace) => {
                let rows = self.array_const()?;
                Ok(rows
                    .into_iter()
                    .next()
                    .and_then(|r| r.into_iter().next())
                    .unwrap_or(Value::Empty))
            }
            Some(Tok::Name(name)) => {
                match self.peek() {
                    Some(Tok::LParen) => {
                        self.next();
                        // 参照の「位置」を答える関数は、値に崩す前に受ける
                        if matches!(name.as_str(), "ROW" | "COLUMN" | "ROWS" | "COLUMNS") {
                            return self.pos_fn(&name);
                        }
                        // 計算して決まる参照。式の中では1セルの値として使う
                        if matches!(name.as_str(), "OFFSET" | "INDIRECT") {
                            return Ok(match self.ref_call(&name)? {
                                RefAns::At(a, z) => self.crossing(None, a, z),
                                RefAns::Rect(_, vals) if vals.len() == 1 => {
                                    vals.into_iter().next().unwrap()
                                }
                                RefAns::Bad(v) => v,
                                _ => Value::Error("#VALUE!".into()),
                            });
                        }
                        // ふりがな。シートが持つ読み(xlsx の rPh)を引く。
                        // 読みが無ければセルの字そのもの(Excel と同じ約束)
                        if name == "PHONETIC" {
                            let (a, z) = match self.next() {
                                Some(Tok::Ref(p)) => (p, p),
                                Some(Tok::Range(a, z)) => (a, z),
                                _ => return Ok(Value::Error("#VALUE!".into())),
                            };
                            match self.next() {
                                Some(Tok::RParen) => {}
                                _ => return Err("引数の括弧が閉じていません".into()),
                            }
                            let mut out = String::new();
                            let (a, z) = clamp_span(self.sheet.extent(), a, z);
                            for r in a.row.min(z.row)..=a.row.max(z.row) {
                                for c in a.col.min(z.col)..=a.col.max(z.col) {
                                    let p = Pos::new(r, c);
                                    match self.sheet.phonetic(p) {
                                        Some(ruby) => out.push_str(ruby),
                                        None => out.push_str(&self.cell(p).display()),
                                    }
                                }
                            }
                            return Ok(Value::Text(out));
                        }
                        // CELL("filename") returns **`path[file name]sheet
                        // name`**. In real workbooks it is used as the standard
                        // way to take the part after `]` as the sheet name
                        // (=MID(CELL("filename",A1), FIND("]",…)+1, 31)).
                        // **Only this form is implemented.** "address", "row",
                        // "width" and the rest stay #NAME? as before, and are
                        // added once we know they are needed.
                        //
                        // The second argument is a reference, but the answer
                        // does not change within the same workbook, so we take
                        // it and drop it. Before the file is saved the answer is
                        // an empty string (the same as Excel. We do not leave it
                        // as #NAME?, because something we can implement should
                        // not be an error people have to work around)
                        if name == "CELL" {
                            return self.cell_info();
                        }
                        // LET(name, value, [name, value]…, formula). A value is calculated
                        // when its turn comes, so what follows sees the names before it
                        if name == "LET" {
                            return self.let_body(Self::expr);
                        }
                        // SUBTOTAL は絞り込みで隠れた行をいつも飛ばし、
                        // 101〜111 は手で隠した行も飛ばす。AGGREGATE は
                        // 第2引数のオプション 1・3・5・7 のとき隠れた行を
                        // 飛ばす(Excel と同じ)。番号は引数を**読んでみてから**
                        // 分かるので、飛ばす行があれば読み直す(字句は残って
                        // いるので安い)
                        if matches!(name.as_str(), "SUBTOTAL" | "AGGREGATE") {
                            let save = self.i;
                            let args = self.args()?;
                            let n = args.first().map(|g| g.first().as_number()).unwrap_or(0.0);
                            let opt = args.get(1).map(|g| g.first().as_number()).unwrap_or(0.0) as i64;
                            let mode: u8 = if name == "SUBTOTAL" {
                                if n > 100.0 { 2 } else { 1 }
                            } else if matches!(opt, 1 | 3 | 5 | 7) {
                                2
                            } else {
                                0
                            };
                            // SUBTOTAL leaves the cells that hold a SUBTOTAL out of what it adds
                            // (AGGREGATE with the options 0 to 3)
                            let nested = name == "SUBTOTAL" || opt < 4;
                            let hides = |g: &dyn Grid| (mode >= 1 && g.any_row_filtered()) || (mode >= 2 && g.any_row_hidden());
                            let again = nested || hides(self.sheet) || self.others.iter().any(|g| hides(*g));
                            if again {
                                self.i = save;
                                self.skip_hidden.set(mode);
                                self.skip_nested.set(nested);
                                let again = self.args();
                                self.skip_hidden.set(0);
                                self.skip_nested.set(false);
                                return call(&name, again?, self.date1904);
                            }
                            return call(&name, args, self.date1904);
                        }
                        if name == "INDEX" {
                            if let Some(v) = self.index_one()? {
                                return Ok(v);
                            }
                        }
                        // N and T read the first cell of a reference
                        let single = super::funcs::one_value_args(&name).filter(|_| !matches!(name.as_str(), "N" | "T"));
                        let args = self.args_with(single)?;
                        call(&name, args, self.date1904)
                    }
                    _ => match name.as_str() {
                        "TRUE" => Ok(Value::Bool(true)),
                        "FALSE" => Ok(Value::Bool(false)),
                        _ => match self.bound(&name) {
                            Some(v) => Ok(v.at(0, 0)),
                            None => Ok(Value::Error("#NAME?".into())),
                        },
                    },
                }
            }
            other => Err(format!("式が途中で終わっています: {other:?}")),
        }
    }
}

/// The answer of `CELL("filename")`, which is **`path[file name]sheet name`**.
///
/// When the path is empty (the file has not been saved yet) the answer is an
/// empty string. As in Excel, `FIND("]",…)` then gives #VALUE!, which is how
/// the original behaves.
///
/// The path separator is the one the OS uses, as it is (`\` on Windows). Excel
/// does the same, and a formula only picks up the part after `]`, so this makes
/// no difference
pub fn cell_filename(book_path: &str, sheet_name: &str) -> String {
    if book_path.is_empty() {
        return String::new();
    }
    let p = std::path::Path::new(book_path);
    let file = p.file_name().map(|s| s.to_string_lossy()).unwrap_or_default();
    let dir = p.parent().map(|s| s.to_string_lossy()).unwrap_or_default();
    // Excel puts a separator at the end of the path (`C:\帳票\[売上.xlsx]4月`)
    let sep = std::path::MAIN_SEPARATOR;
    if dir.is_empty() {
        format!("[{file}]{sheet_name}")
    } else {
        format!("{dir}{sep}[{file}]{sheet_name}")
    }
}

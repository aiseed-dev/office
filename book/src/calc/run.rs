//! **再計算の駆動。** 何を、どの順で、何回計算するか。
//!
//! 依存の解決・循環の検出・スピルの跡・Python の UDF。

use std::collections::{HashMap, HashSet};

use crate::grid::Grid;
use crate::{Cell, Ours, Pos, Sheet, TableDef, Value};

use super::funcs::*;
use super::names::Names;
use super::parse::*;

/// PY セルの呼び出しを解く: (関数名, 引数)。引数は式をいま評価した値
/// (範囲は列数つきの2次元)。**Python は動かさない** — 材料を出すだけ。
pub enum PyArg {
    One(Value),
    /// (列数, 行優先の値)
    Rect(u32, Vec<Value>),
}

/// plugins にある UDF の名前(ASCII は大文字にして入れる)。
/// **sheet はファイルを覗かない** — calc が起動時と plugins が変わったときに
/// 名前だけ渡し、こちらは式の見立て(=集計(A1) は UDF か)に使う。
pub(super) static UDF_NAMES: std::sync::RwLock<Option<std::collections::HashSet<String>>> =
    std::sync::RwLock::new(None);

/// plugins の UDF の名前を入れ替える(calc から呼ぶ)。
pub fn set_udf_names<I: IntoIterator<Item = String>>(names: I) {
    let set: HashSet<String> = names.into_iter().map(|n| n.to_ascii_uppercase()).collect();
    if let Ok(mut g) = UDF_NAMES.write() {
        *g = Some(set);
    }
}

/// その名前は plugins の UDF か。字句解析は ASCII を大文字にするので、
/// 渡す名前も大文字で持っている(日本語の名前はそのまま)。
pub fn is_udf_name(n: &str) -> bool {
    UDF_NAMES
        .read()
        .ok()
        .and_then(|g| g.as_ref().map(|s| s.contains(n)))
        .unwrap_or(false)
}

pub fn eval_py_call(sheet: &Sheet, formula: &str) -> Option<(String, Vec<PyArg>)> {
    if !is_py_formula(formula) {
        return None;
    }
    let names = Names::of_sheet(sheet);
    let toks = names.expand(formula, 0, Pos::new(0, 0)).ok()?.toks;
    // PY ( の中の引数を、通常の引数解析(範囲は形つき)で読む
    let resolved = HashMap::new();
    // PY セルの引数評価では ROW()/COLUMN() の「いまのセル」は分からない — 原点で代える
    let mut p = P { t: &toks, i: 0, sheet, resolved: &resolved, at: Pos::new(0, 0), others: &[], sheet_at: 0, skip_hidden: Default::default(), skip_nested: Default::default(), lets: Vec::new(), names: Some(&names), book_path: "", date1904: false };
    // 素直な書き方 `=集計(A1:B9)` と、古い書き方 `=PY("集計", A1:B9)` の両方
    let bare = match (p.next(), p.next()) {
        (Some(Tok::Name(n)), Some(Tok::LParen)) if n == "PY" => None,
        (Some(Tok::Name(n)), Some(Tok::LParen)) if is_udf_name(&n) => Some(n),
        _ => return None,
    };
    let args = p.args().ok()?;
    let mut it = args.into_iter();
    let name = match &bare {
        Some(n) => n.clone(),
        // 古い書き方は1つ目が関数名の文字でなければならない
        None => match it.next()? {
            Arg::One(Value::Text(t)) => t,
            _ => return None,
        },
    };
    let rest = it
        .map(|a| match a {
            Arg::One(v) | Arg::Cell(v) => PyArg::One(v),
            Arg::Rect(c, vs) => PyArg::Rect(c, vs.into_vec()),
            // 参照の和は Python へは渡せない(1つの2次元にならない)
            Arg::Union(..) => PyArg::One(Value::Error("#VALUE!".into())),
        })
        .collect();
    Some((name, rest))
}

// ---------- 再計算 ----------

/// Whether `h` contains `needle` (written in ASCII upper case), ignoring the case of ASCII
/// letters. The same answer as `h.to_ascii_uppercase().contains(needle)` without the copy.
pub(super) fn contains_ci(h: &str, needle: &str) -> bool {
    let (h, n) = (h.as_bytes(), needle.as_bytes());
    if n.is_empty() {
        return true;
    }
    if h.len() < n.len() {
        return false;
    }
    let first = n[0];
    h[..=h.len() - n.len()]
        .iter()
        .enumerate()
        .any(|(i, b)| b.to_ascii_uppercase() == first && h[i..i + n.len()].eq_ignore_ascii_case(n))
}

/// Whether `h` contains any of `needles` (ASCII upper case), ignoring the case of ASCII
/// letters, in one pass over `h`.
pub(super) fn has_any_ci(h: &str, needles: &[&str]) -> bool {
    let mut firsts = [false; 256];
    for n in needles {
        if let Some(b) = n.as_bytes().first() {
            firsts[*b as usize] = true;
        }
    }
    let hb = h.as_bytes();
    for (i, b) in hb.iter().enumerate() {
        let u = b.to_ascii_uppercase();
        if firsts[u as usize] {
            for n in needles {
                let nb = n.as_bytes();
                if nb[0] == u && hb.len() - i >= nb.len() && hb[i..i + nb.len()].eq_ignore_ascii_case(nb) {
                    return true;
                }
            }
        }
    }
    false
}

/// What the dynamic scan looks for (`recalc_impl`): the names whose references are only known
/// once calculated, structured references (`[`), and the functions that spill.
fn dynamic_needles() -> &'static [&'static str] {
    static N: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();
    N.get_or_init(|| {
        let mut v = vec!["OFFSET", "INDIRECT", "[", ":INDEX("];
        v.extend(ARRAY_FNS.iter().copied());
        v
    })
}

/// 式が参照しているセルを集める(依存関係)。トレース(参照元の可視化)にも使う。
pub fn deps(formula: &str) -> Vec<Pos> {
    deps_within(formula, (WHOLE_ROWS + 1, WHOLE_COLS + 1))
}

/// [`deps`] と同じで、列全体・行全体の参照は `extent`(行数, 列数)まで。
/// 再計算の並びを決めるときは、シートに中身のある所までで足りる
pub fn deps_within(formula: &str, extent: (u32, u32)) -> Vec<Pos> {
    match lex(formula) {
        Ok(toks) => deps_of_tokens(&toks, extent),
        Err(_) => Vec::new(),
    }
}

/// The places in `toks` of the ranges of which `INDEX` reads one cell
fn index_ranges(toks: &[Tok]) -> Vec<usize> {
    let at = |k: &usize| toks[*k + 1] == Tok::LParen && super::parse::index_reads_one(toks, k + 2);
    (0..toks.len().saturating_sub(3))
        .filter(|k| matches!(&toks[*k], Tok::Name(n) if n == "INDEX"))
        .filter(at)
        .map(|k| k + 2)
        .collect()
}

/// [`deps_within`] for a formula that is already lexed.
fn deps_of_tokens(toks: &[Tok], extent: (u32, u32)) -> Vec<Pos> {
    deps_without(toks, extent, &[])
}

/// [`deps_of_tokens`] without the references at the places `skip`
fn deps_without(toks: &[Tok], extent: (u32, u32), skip: &[usize]) -> Vec<Pos> {
    let mut out = Vec::new();
    {
        for (k, t) in toks.iter().enumerate() {
            if skip.contains(&k) {
                continue;
            }
            match t {
                Tok::Ref(p) => out.push(*p),
                Tok::Range(a, z) => {
                    let (a, z) = clamp_span(extent, *a, *z);
                    for r in a.row.min(z.row)..=a.row.max(z.row) {
                        for c in a.col.min(z.col)..=a.col.max(z.col) {
                            out.push(Pos::new(r, c));
                        }
                    }
                }
                _ => {}
            }
        }
    }
    out
}

/// シート全体を再計算する。循環参照は #CIRC! にする(黙って0にしない)。
/// この式は UDF(plugins の関数)のセルか。`=集計(A1:B9)` が**単独で**
/// 立っていること(古い書き方の `=PY("集計", …)` も同じ扱い)。
/// UDF は普通の再計算では計算しない — 別スレッドでまとめて回し、
/// 答えが揃ってから1手で書き戻す(画面を止めないため)。
/// 「集計(…)+1」のような複合式は UDF のセルではない。
pub fn is_py_formula(f: &str) -> bool {
    // Most formulas start with a function name that is neither PY nor a UDF: tell that
    // from the first letters, without lexing the whole formula
    let t = f.trim_start();
    let t = t.strip_prefix('=').unwrap_or(t).trim_start();
    let run = t.bytes().take_while(|b| b.is_ascii_alphabetic()).count();
    if run > 0 && t.as_bytes().get(run) == Some(&b'(') {
        let name = t[..run].to_ascii_uppercase();
        if name != "PY" && !is_udf_name(&name) {
            return false;
        }
    }
    let Ok(toks) = lex(f) else { return false };
    let mut it = toks.iter();
    if !matches!(it.next(), Some(Tok::Name(n)) if n == "PY" || is_udf_name(n)) {
        return false;
    }
    if !matches!(it.next(), Some(Tok::LParen)) {
        return false;
    }
    // 括弧の釣り合いが最後のトークンでちょうど閉じること
    let mut depth = 1i32;
    for (i, t) in it.enumerate() {
        match t {
            Tok::LParen => depth += 1,
            Tok::RParen => {
                depth -= 1;
                if depth == 0 {
                    return i + 3 == toks.len(); // これが末尾でなければ複合式
                }
            }
            _ => {}
        }
    }
    false
}

/// 式を1本、`at` の位置に置いたつもりで解く(表には**書かない**)。
///
/// 条件付き書式の `expression` が使う — 表のどのセルにも無い式を、
/// 「そこにあったら何になるか」で確かめるための入口。
/// 引数なしの `ROW()`/`COLUMN()` は `at` を答える。
///
/// **他のシートは引けない**(`others` が空)。`別表!A1` は #REF! になる。
/// 相対参照のずらしは呼ぶ側の仕事(`model::offset_refs`)
pub fn eval_once(sheet: &Sheet, at: Pos, formula: &str) -> Value {
    let f = formula.trim();
    // Only the names that the sheet holds are known here
    let names = Names::of_sheet(sheet);
    match names.expand(f.strip_prefix('=').unwrap_or(f), 0, at) {
        Ok(e) => eval_tokens(sheet, at, &e.toks, Some(&names)),
        Err(_) => Value::Error("#ERROR!".into()),
    }
}

/// **値を引ける表なら何でも**、式を1つ計算する。
///
/// `eval_once` のシートに縛られない形です。文書の中の表
/// ([`crate::grid::CellsGrid`])を渡せば、`=SUM(売上台帳[金額])` が
/// 文章の中でも動きます(DESIGN「エンジンの統一」3段目)。
///
/// **他の表は引けません**(`others` が空)。`別表!A1` は #REF! です。
/// 名前の定義も展開しません — 使う側が要るなら先に展開してください。
pub fn eval_in(grid: &dyn Grid, at: Pos, formula: &str) -> Value {
    let f = formula.trim();
    let f = f.strip_prefix('=').unwrap_or(f);
    let Ok(toks) = lex(f) else { return Value::Error("#ERROR!".into()) };
    eval_tokens(grid, at, &toks, None)
}

fn eval_tokens(grid: &dyn Grid, at: Pos, toks: &[Tok], names: Option<&Names>) -> Value {
    // 途中結果の控えは無い(この式は表の依存の輪に入っていない)。
    // セルの値は表に入っている確定値をそのまま読む
    let resolved: HashMap<Pos, Value> = HashMap::new();
    let mut p = P {
        t: toks,
        i: 0,
        sheet: grid,
        resolved: &resolved,
        at,
        others: &[],
        sheet_at: 0,
        skip_hidden: Default::default(), skip_nested: Default::default(),
        lets: Vec::new(),
        names,
        book_path: "",
        date1904: false,
    };
    match p.expr() {
        Ok(v) if p.i == toks.len() => v,
        _ => Value::Error("#ERROR!".into()),
    }
}

/// One formula of the workbook worked out as if it stood in cell `at` of sheet `si`: the other
/// sheets can be read, and the names of the whole workbook are known. For what is not in a cell
/// (the formulas of a data validation). The sheet itself is not changed.
pub fn eval_in_book(book: &crate::Book, si: usize, at: Pos, formula: &str) -> Value {
    eval_in_book_with(book, si, at, formula, None)
}

/// The values of a formula that answers a range or an array, row by row, worked out as in
/// [`eval_in_book`]: the choices of a list rule such as `=INDIRECT(A2)`
pub fn eval_rows_in_book(book: &crate::Book, si: usize, at: Pos, formula: &str) -> Result<Vec<Vec<Value>>, Value> {
    let bad = || Value::Error("#ERROR!".into());
    let sheet = book.sheets.get(si).ok_or_else(bad)?;
    let f = formula.trim();
    let names = Names::of_book(book);
    let toks = names.expand(f.strip_prefix('=').unwrap_or(f), si, at).map_err(|_| bad())?.toks;
    let held: Vec<WithExtent> = book.sheets.iter().enumerate().filter(|(i, _)| *i != si).map(|(_, s)| WithExtent::new(s)).collect();
    let others: Vec<&dyn Grid> = held.iter().map(|s| s as &dyn Grid).collect();
    eval_array(sheet, &others, si, &toks, at, "", book.date1904, Some(&names))
}

/// A sheet that shows `typed` in one cell instead of what the cell holds: what the formula of a
/// data validation sees while the new value is being checked
struct Overlay<'a> {
    sheet: &'a Sheet,
    typed: Option<(Pos, Value)>,
}

impl Grid for Overlay<'_> {
    fn name(&self) -> &str {
        &self.sheet.name
    }
    fn value(&self, p: Pos) -> Value {
        match &self.typed {
            Some((q, v)) if *q == p => v.clone(),
            _ => self.sheet.value(p),
        }
    }
    fn extent(&self) -> (u32, u32) {
        self.sheet.extent()
    }
    fn tables(&self) -> &[TableDef] {
        &self.sheet.tables
    }
}

/// [`eval_in_book`] with `typed` (a cell and the value it is given) put in the sheet
pub fn eval_in_book_with(book: &crate::Book, si: usize, at: Pos, formula: &str, typed: Option<(Pos, Value)>) -> Value {
    let Some(sheet) = book.sheets.get(si) else { return Value::Error("#REF!".into()) };
    let f = formula.trim();
    let f = f.strip_prefix('=').unwrap_or(f);
    let names = Names::of_book(book);
    let Ok(expanded) = names.expand(f, si, at) else { return Value::Error("#ERROR!".into()) };
    let toks = expanded.toks;
    let held: Vec<WithExtent> = book.sheets.iter().enumerate().filter(|(i, _)| *i != si).map(|(_, s)| WithExtent::new(s)).collect();
    let others: Vec<&dyn Grid> = held.iter().map(|s| s as &dyn Grid).collect();
    let resolved: HashMap<Pos, Value> = HashMap::new();
    let grid = Overlay { sheet, typed };
    let mut p = P {
        t: &toks,
        i: 0,
        sheet: &grid,
        resolved: &resolved,
        at,
        others: &others,
        sheet_at: si,
        skip_hidden: Default::default(), skip_nested: Default::default(),
        lets: Vec::new(),
        names: Some(&names),
        book_path: "",
        date1904: book.date1904,
    };
    match p.expr() {
        Ok(v) if p.i == toks.len() => v,
        _ => Value::Error("#ERROR!".into()),
    }
}

/// 並びを返す関数(スピルする関数)。セル単独でも、四則・比較・& と
/// 組み合わせた配列数式でも使える。答えが2次元なら隣へあふれる
pub(super) const ARRAY_FNS: &[&str] = &[
    "FILTER", "SORT", "UNIQUE", "SEQUENCE", "TRANSPOSE", "TEXTSPLIT",
    "SORTBY", "RANDARRAY", "VSTACK", "HSTACK", "TAKE", "DROP", "TOCOL", "TOROW",
    "MODE.MULT",
    // Taken from GridCraft (calc/gc)
    "LINEST", "LOGEST", "TREND", "GROWTH", "FREQUENCY", "MMULT", "MINVERSE", "MUNIT",
];

pub fn recalc(sheet: &mut Sheet) {
    // A single-sheet calculation has no workbook, so there is no path either,
    // and the date system stays at the 1899 default
    let names = Names::of_sheet(sheet);
    recalc_impl(sheet, &[], 0, "", false, &names);
}

/// Recalculates the sheet `target` after a change on it, and then the sheets that read it,
/// directly or through others, each after the sheets it reads.
pub fn recalc_book(book: &mut crate::Book, target: usize) {
    recalc_one(book, target);
    recalc_readers(book, &[target]);
}

/// Recalculates the sheets that read one of the sheets `changed`, directly or through others.
/// [`recalc_one`] on the changed sheets and one call of this at the end is what many changes in
/// a row need: a summary of a large book is not calculated for each of them.
pub fn recalc_readers(book: &mut crate::Book, changed: &[usize]) {
    if book.sheets.len() < 2 {
        return;
    }
    let readers = sheet_readers(book);
    let mut todo = vec![false; book.sheets.len()];
    for r in changed.iter().filter_map(|c| readers.get(*c)).flatten() {
        todo[*r] = true;
    }
    run_sheets(book, &readers, todo);
}

/// Whether a change on the sheet `at` can come back to it through other sheets
pub fn reads_itself(book: &crate::Book, at: usize) -> bool {
    book.sheets.len() > 1 && at < book.sheets.len() && reach(&sheet_readers(book), at)[at]
}

/// The sheet of every table, by its name in lower case
fn table_sheets(book: &crate::Book) -> HashMap<String, usize> {
    let mut tables: HashMap<String, usize> = HashMap::new();
    for (i, s) in book.sheets.iter().enumerate() {
        tables.extend(s.tables.iter().map(|t| (t.name.to_lowercase(), i)));
        if s.data.is_some() {
            tables.insert(s.name.to_lowercase(), i);
        }
    }
    tables
}

/// For each sheet, the other sheets whose formulas read it. A sheet with INDIRECT counts as a
/// reader of every sheet: what it reads is known only when it is calculated.
fn sheet_readers(book: &crate::Book) -> Vec<Vec<usize>> {
    let n = book.sheets.len();
    let by_name: HashMap<String, usize> = book.sheets.iter().enumerate().rev().map(|(i, s)| (s.name.to_lowercase(), i)).collect();
    let tables = table_sheets(book);
    let mut readers: Vec<Vec<usize>> = vec![Vec::new(); n];
    let word = |c: char| c.is_alphanumeric() || c == '_' || c == '.';
    // What the defined names read
    let names = Names::of_book(book);
    let name_reads = names.reads(&tables);
    // The word that ends at the end of `t`
    let last_word = |t: &str| -> usize { t.char_indices().rev().take_while(|(_, c)| word(*c)).last().map_or(t.len(), |(i, _)| i) };
    for (i, s) in book.sheets.iter().enumerate() {
        let mut reads = vec![false; n];
        // The same few names come back in most formulas of a sheet
        let mut seen: HashSet<&str> = HashSet::new();
        let texts = s.cells.values().filter_map(|c| c.formula.as_deref()).chain(s.names.iter().map(|d| d.range.as_str()));
        let mut used: HashSet<usize> = HashSet::new();
        for f in texts {
            if !names.is_empty() {
                for d in names.mentioned(f, i) {
                    if used.insert(d) {
                        let (of_name, all) = &name_reads.0[d];
                        reads.iter_mut().zip(of_name).for_each(|(r, n)| *r |= *n || *all);
                    }
                }
            }
            for (k, b) in f.bytes().enumerate() {
                if b == b'[' {
                    let t = &f[last_word(&f[..k])..k];
                    if !t.is_empty() && seen.insert(t) {
                        if let Some(j) = tables.get(&t.to_lowercase()) {
                            reads[*j] = true;
                        }
                    }
                }
                if b != b'!' {
                    continue;
                }
                let head = &f[..k];
                // `name!`, `'name'!`, and a run of sheets (`first:last!`, `'first:last'!`)
                let from = match head.strip_suffix('\'') {
                    Some(q) => {
                        let mut at = q.len();
                        loop {
                            match q[..at].rfind('\'') {
                                Some(a) if a > 0 && q.as_bytes()[a - 1] == b'\'' => at = a - 1,
                                Some(a) => break a,
                                None => break 0,
                            }
                        }
                    }
                    None => {
                        let a = last_word(head);
                        if head[..a].ends_with(':') { last_word(&head[..a - 1]) } else { a }
                    }
                };
                let t = &head[from..];
                if t.is_empty() || !seen.insert(t) {
                    continue;
                }
                let name = t.trim_matches('\'').replace("''", "'").to_lowercase();
                if let Some(j) = by_name.get(&name) {
                    reads[*j] = true;
                } else if let Some((a, z)) = name.split_once(':') {
                    match (by_name.get(a.trim_end_matches('\'')), by_name.get(z.trim_start_matches('\''))) {
                        (Some(a), Some(z)) => (*a.min(z)..=*a.max(z)).for_each(|j| reads[j] = true),
                        (_, Some(z)) => reads[*z] = true,
                        _ => {}
                    }
                }
            }
            if !reads.iter().all(|r| *r) && contains_ci(f, "INDIRECT") {
                reads.fill(true);
            }
        }
        for (j, _) in reads.iter().enumerate().filter(|(j, r)| **r && *j != i) {
            readers[j].push(i);
        }
    }
    readers
}

/// The sheets that a change on `at` can reach
fn reach(readers: &[Vec<usize>], at: usize) -> Vec<bool> {
    let mut hit = vec![false; readers.len()];
    let mut stack = vec![at];
    while let Some(s) = stack.pop() {
        for r in &readers[s] {
            if !hit[*r] {
                hit[*r] = true;
                stack.push(*r);
            }
        }
    }
    hit
}

/// How often one sheet is calculated at most in one go: sheets that read each other are
/// calculated in turns until no value changes
const TURNS: usize = 20;

/// Calculates the sheets of `todo`, each after the sheets it reads, and the readers of every
/// sheet on which a value changed
fn run_sheets(book: &mut crate::Book, readers: &[Vec<usize>], mut todo: Vec<bool>) {
    let n = book.sheets.len();
    let hits: Vec<Vec<bool>> = (0..n).map(|i| reach(readers, i)).collect();
    let mut turns = vec![0usize; n];
    // With iterative calculation the sheets that read each other take as many turns as the
    // iterations asked for, as one sheet takes them for itself; without it they take
    // `TURNS` and a sheet that is still moving then is in a cycle
    let cap = book.calc_iter.map_or(TURNS, |(count, _)| count.max(1) as usize);
    let delta = book.calc_iter.map_or(0.0, |(_, d)| d);
    // The #CIRC! that an earlier calculation without iteration left is a start of 0 now, as the
    // cells of one sheet take it
    if book.calc_iter.is_some() {
        for sh in book.sheets.iter_mut() {
            for c in sh.cells.values_mut() {
                if c.formula.is_some() && matches!(&c.value, crate::Value::Error(e) if e == "#CIRC!") {
                    c.value = crate::Value::Number(0.0);
                }
            }
        }
    }
    let names = Names::of_book(book);
    let volatile_names = names.volatile();
    // A df may write a column of a large table: the sheets that read one are calculated again, once
    let mut wrote_once = false;
    loop {
        // The first sheet that no other waiting sheet leads to; two that read each other are
        // taken in the order of the book, the one calculated less often first
        let next = (0..n)
            .filter(|i| todo[*i])
            .filter(|i| !(0..n).any(|j| j != *i && todo[j] && hits[j][*i] && !hits[*i][j]))
            .min_by_key(|i| (turns[*i], *i));
        let Some(i) = next else { break };
        todo[i] = false;
        turns[i] += 1;
        let (changed, wrote) = recalc_one(book, i);
        if wrote && !wrote_once {
            wrote_once = true;
            for j in (0..n).filter(|j| book.sheets[*j].data.is_some()) {
                readers[j].iter().filter(|r| **r != i).for_each(|r| todo[*r] = true);
            }
        }
        if readers[i].is_empty() {
            continue;
        }
        let moved = changed
            || turns[i] == 1
                && book.sheets[i].cells.values().any(|c| {
                    c.formula.as_deref().is_some_and(|f| has_any_ci(f, &["RAND", "NOW", "TODAY"]) || names.formula_uses(f, i, &volatile_names))
                });
        if moved {
            readers[i].iter().filter(|r| turns[**r] < cap).for_each(|r| todo[*r] = true);
        }
    }
    let _ = delta;
    // Sheets that read each other and were still changing when their turns ran out are a
    // circular reference over sheets: what one sheet shows for it, #CIRC!, without iterative
    // calculation (otherwise the numbers drifted on for 20 turns)
    if book.calc_iter.is_none() {
        let tables = table_sheets(book);
        let name_reads = names.reads(&tables);
        for i in (0..n).filter(|i| turns[*i] >= cap) {
            let partners: Vec<String> = (0..n)
                .filter(|j| *j != i && hits[i][*j] && hits[*j][i])
                .map(|j| book.sheets[j].name.to_lowercase())
                .collect();
            if partners.is_empty() {
                continue;
            }
            // A name can read a partner without the formula naming it
            let through: HashSet<usize> = name_reads
                .0
                .iter()
                .enumerate()
                .filter(|(_, (r, _))| (0..n).any(|j| j != i && r[j] && hits[i][j] && hits[j][i]))
                .map(|(d, _)| d)
                .collect();
            for c in book.sheets[i].cells.values_mut() {
                if c.formula.as_deref().is_some_and(|f| {
                    let lower = f.to_lowercase();
                    partners.iter().any(|p| lower.contains(p.as_str())) || names.formula_uses(f, i, &through)
                }) {
                    c.value = crate::Value::Error("#CIRC!".into());
                }
            }
        }
    }
}

/// Recalculates one sheet, reading the others as they are. Returns whether a value on it
/// changed, and whether a `=df(...)` wrote a column into a large table of another sheet.
pub fn recalc_one(book: &mut crate::Book, target: usize) -> (bool, bool) {
    if target >= book.sheets.len() {
        return (false, false);
    }
    let mut any = false;
    super::df::clear_queue();
    let iter = book.calc_iter;
    // シートを借り分ける前に写しておく(借用が重なるため)
    let path = book.path.clone();
    let d1904 = book.date1904;
    // NOW() and TODAY() read the workbook's time zone while it is calculated
    let _zone = crate::tz::CalcZone::set(&book.time_zone);
    let mut wrote = false;
    let names = Names::of_book(book);
    // The names of the whole workbook that other sheets hold (a name is kept on the sheet its
    // cells are on) are known to `=df(...)` and PY of this sheet while it is calculated, with
    // the sheet name in front of their cells
    let extra = names_of_other_sheets(book, target);
    let own_names = book.sheets[target].names.len();
    book.sheets[target].names.extend(extra);
    // Twice at most: the second time reads the columns that a df wrote to a
    // large table in the first
    for round in 0..2 {
        {
            let (left, rest) = book.sheets.split_at_mut(target);
            let (tgt, right) = rest.split_first_mut().expect("上で確かめた");
            // `&Sheet` から `&dyn Grid` へ — 式の計算が見る面だけに絞る
            // Each other sheet's extent is taken once here: a reference to another sheet asks for
            // it, and scanning every cell of the sheet per reference made a recalculation of
            // tens of thousands of cross-sheet SUMIFS take minutes.
            let held: Vec<WithExtent> = left.iter().chain(right.iter()).map(WithExtent::new).collect();
            let others: Vec<&dyn Grid> = held.iter().map(|s| s as &dyn Grid).collect();
            match iter {
                Some((count, delta)) => {
                    // 反復計算: 循環は前回の値で埋めて、変化が delta 以下に
                    // 落ち着くまで(上限 count 回)回す — Excel と同じ枠組み
                    for _ in 0..count.max(1) {
                        let (changed, maxd) = recalc_pass_iter(tgt, &others, target, true, &path, d1904, &names);
                        any |= changed;
                        if !changed || maxd <= delta {
                            break;
                        }
                    }
                    stamp_py(tgt);
                }
                None => any |= recalc_impl(tgt, &others, target, &path, d1904, &names),
            }
        }
        if !super::df::flush_queue(book) {
            break;
        }
        wrote = true;
        if round == 1 {
            break;
        }
    }
    book.sheets[target].names.truncate(own_names);
    super::funcs::clear_range_indexes();
    (any, wrote)
}

/// The defined names of the whole workbook that sheets other than `target` hold, with the cells
/// of each named in front by the sheet (`'S1'!$B$2:$B$4`), for the formulas of sheet `target`.
/// A name the target sheet has itself (its own, or the same name) is not repeated.
pub(crate) fn names_of_other_sheets(book: &crate::Book, target: usize) -> Vec<crate::DefinedName> {
    let mine: HashSet<String> = book.sheets[target].names.iter().map(|d| d.name.to_lowercase()).collect();
    let mut out = Vec::new();
    for (i, s) in book.sheets.iter().enumerate() {
        if i == target {
            continue;
        }
        for d in s.names.iter().filter(|d| !d.scoped && !mine.contains(&d.name.to_lowercase())) {
            let is_cells = d.range.split(':').all(|p| Pos::parse(&p.replace('$', "")).is_some());
            let range = if is_cells && !d.range.contains('!') {
                format!("{}!{}", crate::refs::quote_sheet(&s.name), d.range)
            } else {
                d.range.clone()
            };
            out.push(crate::DefinedName { name: d.name.clone(), range, scoped: true });
        }
    }
    out
}

/// A sheet read by the formulas of another sheet, with its extent taken once
struct WithExtent<'a> {
    sheet: &'a Sheet,
    extent: (u32, u32),
    /// The ranges of this sheet that formulas of another sheet have asked for, read once
    ranges: std::cell::RefCell<HashMap<(u32, u32, u32, u32), std::rc::Rc<Vec<Value>>>>,
    /// The cells of this sheet with a formula to calculate, during its own recalculation
    waiting: Option<&'a HashSet<Pos>>,
    /// Those that were read from here, so before they were calculated ([`Grid::unready`])
    unready: std::cell::RefCell<Vec<Pos>>,
}

impl<'a> WithExtent<'a> {
    fn new(sheet: &'a Sheet) -> Self {
        WithExtent { sheet, extent: sheet.extent(), ranges: Default::default(), waiting: None, unready: Default::default() }
    }
}

impl Grid for WithExtent<'_> {
    fn name(&self) -> &str {
        Grid::name(self.sheet)
    }
    fn value(&self, p: Pos) -> Value {
        if self.waiting.is_some_and(|w| w.contains(&p)) {
            self.unready.borrow_mut().push(p);
        }
        Grid::value(self.sheet, p)
    }
    fn unready(&self) -> usize {
        self.unready.borrow().len()
    }
    fn forget_unready(&self, n: usize) {
        self.unready.borrow_mut().truncate(n);
    }
    fn row_hidden(&self, row: u32) -> bool {
        Grid::row_hidden(self.sheet, row)
    }
    fn extent(&self) -> (u32, u32) {
        self.extent
    }
    fn any_row_hidden(&self) -> bool {
        Grid::any_row_hidden(self.sheet)
    }
    fn is_subtotal(&self, p: Pos) -> bool {
        Grid::is_subtotal(self.sheet, p)
    }
    fn row_filtered(&self, row: u32) -> bool {
        Grid::row_filtered(self.sheet, row)
    }
    fn any_row_filtered(&self) -> bool {
        Grid::any_row_filtered(self.sheet)
    }
    fn tables(&self) -> &[TableDef] {
        Grid::tables(self.sheet)
    }
    fn phonetic(&self, p: Pos) -> Option<&str> {
        Grid::phonetic(self.sheet, p)
    }
    fn data(&self) -> Option<&crate::DataTable> {
        Grid::data(self.sheet)
    }
    fn range_ready(&self, a: Pos, z: Pos) -> Option<Vec<Value>> {
        self.range_shared(a, z).map(|r| (*r).clone())
    }
    fn range_shared(&self, a: Pos, z: Pos) -> Option<std::rc::Rc<Vec<Value>>> {
        let key = (a.row.min(z.row), a.col.min(z.col), a.row.max(z.row), a.col.max(z.col));
        let ready = self
            .ranges
            .borrow_mut()
            .entry(key)
            .or_insert_with(|| {
                let mut vals = Vec::with_capacity(((key.2 - key.0 + 1) as usize).saturating_mul((key.3 - key.1 + 1) as usize).min(1 << 22));
                for r in key.0..=key.2 {
                    for c in key.1..=key.3 {
                        vals.push(Grid::value(self.sheet, Pos::new(r, c)));
                    }
                }
                std::rc::Rc::new(vals)
            })
            .clone();
        Some(ready)
    }
}

/// What a cell with a formula shows for the answer `v`: an empty answer is 0
fn shown(v: Value) -> Value {
    if v.is_empty() { Value::Number(0.0) } else { v }
}

/// A fingerprint of a formula without the cells it names, which move when rows are inserted
fn shape_of(toks: &[Tok]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for t in toks {
        match t {
            Tok::Ref(_) | Tok::Range(..) => 'r'.hash(&mut h),
            Tok::Sheet(n, ..) => n.hash(&mut h),
            Tok::Sheet3(a, z, ..) => (a, z).hash(&mut h),
            t => format!("{t:?}").hash(&mut h),
        }
    }
    h.finish()
}

fn rows_print(rows: &[Vec<Value>]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    format!("{rows:?}").hash(&mut h);
    h.finish()
}

/// Whether an array formula gives what it gave from the values of the file, and the file's own
/// value is still in its first cell
fn file_array_stands(sheet: &Sheet, origin: Pos, toks: &[Tok], rows: &[Vec<Value>]) -> bool {
    sheet.file_values.get(&origin).is_some_and(|k| {
        k.shape == shape_of(toks) && sheet.value(origin) == k.file && k.ours == Ours::Many(rows_print(rows))
    })
}

/// Functions whose answer changes with no change of a cell, as Excel treats them
const VOLATILE_FNS: &[&str] = &["RAND", "RANDBETWEEN", "RANDARRAY", "NOW", "TODAY", "OFFSET", "INDIRECT", "CELL", "INFO"];

/// Calculates a workbook as it is opened from a file that holds values.
///
/// The values of the file stay. Calculated are the formulas the file gives no value, the
/// volatile ones and what depends on them, `=df(...)`, and everything when the file asks for
/// it. Where this engine computes another value than the file from the same inputs, both are
/// remembered, so that a later calculation changes the cell only when an input changed
pub fn recalc_opened(book: &mut crate::Book) {
    let wanted = note_file_values(book);
    if book.full_calc_on_load || book.sheets.iter().any(|s| s.full_calc_on_load) {
        recalc_full(book);
    } else if wanted {
        let readers = sheet_readers(book);
        let all = vec![true; book.sheets.len()];
        run_sheets(book, &readers, all);
    } else {
        for s in &mut book.sheets {
            stamp_py(s);
        }
    }
}

/// An explicit command to calculate: every formula, also where the file had another value.
/// A formula with a function or a syntax this engine does not know keeps the value it holds
pub fn recalc_full(book: &mut crate::Book) {
    for s in &mut book.sheets {
        s.forget_file_values();
    }
    recalc_all(book);
}

/// Fills [`Sheet::file_values`]: every formula that has a value is calculated once from the
/// values the cells hold, with nothing written. Returns whether the book has formulas that
/// must be calculated now
fn note_file_values(book: &mut crate::Book) -> bool {
    let mut wanted = false;
    let path = book.path.clone();
    let date1904 = book.date1904;
    let _zone = crate::tz::CalcZone::set(&book.time_zone);
    let names = Names::of_book(book);
    let volatile_names = names.volatile();
    for at in 0..book.sheets.len() {
        let mut notes: Vec<(Pos, crate::FileValue)> = Vec::new();
        // Results that carry more than the file can: a moment with its zone
        let mut zoned: Vec<(Pos, Value)> = Vec::new();
        {
            let sheet = &book.sheets[at];
            let held: Vec<WithExtent> = book.sheets.iter().enumerate().filter(|(i, _)| *i != at).map(|(_, s)| WithExtent::new(s)).collect();
            let others: Vec<&dyn Grid> = held.iter().map(|s| s as &dyn Grid).collect();
            let own = WithExtent::new(sheet);
            let none = HashMap::new();
            for (p, c) in &sheet.cells {
                let Some(f) = c.formula.as_deref() else { continue };
                if is_py_formula(f) || super::df::is_df_formula(f) {
                    wanted |= c.value.is_empty() || super::df::is_df_formula(f);
                    continue;
                }
                if c.value.is_empty() {
                    wanted = true;
                    continue;
                }
                let Ok(e) = names.expand(f, at, *p) else { continue };
                if e.keep {
                    continue;
                }
                if super::names::unknown_call(&e.toks) {
                    notes.push((*p, crate::FileValue { shape: shape_of(&e.toks), file: c.value.clone(), ours: crate::Ours::Unknown }));
                    continue;
                }
                let volatile = e.toks.windows(2).any(|w| matches!(&w[0], Tok::Name(n) if w[1] == Tok::LParen && VOLATILE_FNS.contains(&n.as_str())))
                    || (e.named && names.formula_uses(f, at, &volatile_names));
                if volatile {
                    wanted = true;
                    continue;
                }
                let cse = sheet.cse.get(p).copied();
                let ours = if cse.is_some() || is_array_tokens(&e.toks) {
                    let Ok(rows) = eval_array(sheet, &others, at, &e.toks, *p, &path, date1904, Some(&names)) else { continue };
                    let (h, w) = cse.unwrap_or((rows.len() as u32, rows.iter().map(|r| r.len()).max().unwrap_or(0) as u32));
                    let one = if rows.len() == 1 && rows[0].len() == 1 { rows[0].first() } else { None };
                    let same = (0..h).all(|r| {
                        (0..w).all(|col| {
                            let v = one.or_else(|| rows.get(r as usize).and_then(|x| x.get(col as usize)));
                            let q = Pos::new(p.row + r, p.col + col);
                            sheet.value(q) == v.cloned().map(shown).unwrap_or_else(|| Value::Error("#N/A".into()))
                        })
                    });
                    if same {
                        continue;
                    }
                    crate::Ours::Many(rows_print(&rows))
                } else {
                    let mut pp = P { t: &e.toks, i: 0, sheet: &own, resolved: &none, at: *p, others: &others, sheet_at: at, skip_hidden: Default::default(), skip_nested: Default::default(), lets: Vec::new(), names: Some(&names), book_path: &path, date1904 };
                    let v = match pp.expr() {
                        Ok(v) if pp.i == e.toks.len() => shown(v),
                        _ => Value::Error("#ERROR!".into()),
                    };
                    if let Value::Zoned { .. } = v {
                        zoned.push((*p, v));
                        continue;
                    }
                    if v == c.value {
                        continue;
                    }
                    crate::Ours::One(v)
                };
                notes.push((*p, crate::FileValue { shape: shape_of(&e.toks), file: c.value.clone(), ours }));
            }
        }
        super::funcs::clear_range_indexes();
        let sheet = &mut book.sheets[at];
        for (p, v) in zoned {
            if let Some(c) = sheet.cells.get_mut(&p) {
                if c.value == Value::Number(v.local_serial()) {
                    c.value = v;
                }
            }
        }
        sheet.file_values = notes.into_iter().collect();
    }
    wanted
}

/// Recalculates every sheet, each after the sheets it reads
pub fn recalc_all(book: &mut crate::Book) {
    let readers = sheet_readers(book);
    // A file cannot hold #CIRC!: a save writes #VALUE! for it. That error reads itself back on
    // sheets that read each other and never changes, so the circle was not seen after opening:
    // there the formulas that show it start as empty cells
    if book.sheets.len() > 1 {
        for i in (0..book.sheets.len()).filter(|i| reach(&readers, *i)[*i]) {
            for c in book.sheets[i].cells.values_mut() {
                if matches!(&c.value, crate::Value::Error(e) if e == "#VALUE!") && c.formula.as_deref().is_some_and(|f| !is_py_formula(f)) {
                    c.value = crate::Value::Empty;
                }
            }
        }
    }
    let all = vec![true; book.sheets.len()];
    run_sheets(book, &readers, all);
}

/// UDF のセルの「関数名+引数」の指紋を取り直す。**関数は回さない** —
/// これを見て calc が「計算し直しが要る」を判断する(引数が変われば変わる)。
/// UDF のセルが無ければ 0 で、そのときの費用はセルの走査1回だけ。
/// **セル1つ分**の指紋(関数名と引数の中身)。同じなら計算し直さない。
/// 引数が解けない式は式そのもので取る。**セルごとに持つのが要点** —
/// シート全体で1つだと、走っている最中に増えたセルを取りこぼす
/// (2026-08-14 に表の3行目が #PY? のまま残って分かった)
pub fn py_cell_stamp(sheet: &Sheet, p: Pos) -> Option<u64> {
    use std::hash::{Hash, Hasher};
    let f = sheet.cells.get(&p).and_then(|c| c.formula.clone())?;
    if !is_py_formula(&f) {
        return None;
    }
    let mut h = std::collections::hash_map::DefaultHasher::new();
    match eval_py_call(sheet, &f) {
        Some((name, args)) => {
            name.hash(&mut h);
            for a in &args {
                match a {
                    PyArg::One(v) => v.display().hash(&mut h),
                    PyArg::Rect(c, vs) => {
                        c.hash(&mut h);
                        for v in vs {
                            v.display().hash(&mut h);
                        }
                    }
                }
            }
        }
        None => f.hash(&mut h),
    }
    Some(h.finish() | 1)
}

pub(super) fn stamp_py(sheet: &mut Sheet) {
    use std::hash::{Hash, Hasher};
    let py_cells: Vec<Pos> = sheet
        .cells
        .iter()
        .filter_map(|(p, c)| c.formula.as_ref().filter(|f| is_py_formula(f)).map(|_| *p))
        .collect();
    if py_cells.is_empty() {
        sheet.py_stamp = 0;
        return;
    }
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for p in py_cells {
        let Some(f) = sheet.cells.get(&p).and_then(|c| c.formula.clone()) else { continue };
        p.hash(&mut h);
        match eval_py_call(sheet, &f) {
            Some((name, args)) => {
                name.hash(&mut h);
                for a in &args {
                    match a {
                        PyArg::One(v) => v.display().hash(&mut h),
                        PyArg::Rect(c, vs) => {
                            c.hash(&mut h);
                            for v in vs {
                                v.display().hash(&mut h);
                            }
                        }
                    }
                }
            }
            // 引数が解けない式も、式そのものが変われば指紋が変わる
            None => f.hash(&mut h),
        }
    }
    // 0 は「UDF のセルが無い」の意味に取ってあるので避ける
    sheet.py_stamp = h.finish() | 1;
}

/// Returns whether a value changed (the cells of RAND, NOW and TODAY are not counted).
pub(super) fn recalc_impl(sheet: &mut Sheet, others: &[&dyn Grid], at: usize, book_path: &str, date1904: bool, names: &Names) -> bool {
    // OFFSET/INDIRECT(計算で決まる参照)とスピルは、1回の走査では依存の順が
    // 読めないことがある — そのときだけ、値が動かなくなるまで回す(上限つき。
    // RAND/NOW 入りの式は毎回変わるので、比較からは外している)
    let dynamic_names = names.dynamic();
    let dynamic = !sheet.spills.is_empty()
        || sheet.cells.values().any(|c| {
            c.formula
                .as_ref()
                .map(|f| {
                    // 構造化参照(`[`)も deps では位置に解けない —
                    // 依存の順が読めないので、値が動かなくなるまで回す組に入れる
                    has_any_ci(f, dynamic_needles())
                        || (contains_ci(f, "IF") && is_array_formula(&f.to_ascii_uppercase()))
                        || names.formula_uses(f, at, &dynamic_names)
                })
                .unwrap_or(false)
        });
    if !dynamic {
        let changed = recalc_pass(sheet, others, at, book_path, date1904, names);
        stamp_py(sheet);
        return changed;
    }
    let mut any = false;
    for _ in 0..5 {
        if !recalc_pass(sheet, others, at, book_path, date1904, names) {
            break;
        }
        any = true;
    }
    stamp_py(sheet);
    any
}

/// A formula ready to be calculated
pub(super) struct Code {
    /// None when the text cannot be read
    toks: Option<Vec<Tok>>,
    /// It uses a defined name
    named: bool,
}

/// 再計算の1周。値が動いたら true(まだ安定していないかもしれない)
pub(super) fn recalc_pass(sheet: &mut Sheet, others: &[&dyn Grid], at: usize, book_path: &str, date1904: bool, names: &Names) -> bool {
    recalc_pass_iter(sheet, others, at, false, book_path, date1904, names).0
}

/// 再計算の1周(反復モードつき)。反復モードでは循環参照を #CIRC! に
/// せず**前回の値**で埋める。返りは (動いたか, 数の最大変化量)
pub(super) fn recalc_pass_iter(
    sheet: &mut Sheet,
    others: &[&dyn Grid],
    at: usize,
    iter_mode: bool,
    book_path: &str,
    date1904: bool,
    names: &Names,
) -> (bool, f64) {
    // A large-table sheet has no formulas and no cells to write to
    if sheet.data.is_some() {
        return (false, 0.0);
    }
    // PY セルはここでは計算しない(最後に計算した値を保つ)。
    // まだ一度も計算していなければ「#PY?」の印を置く(空白で誤魔化さない)
    let py_cells: Vec<Pos> = sheet
        .cells
        .iter()
        .filter_map(|(p, c)| {
            c.formula.as_ref().filter(|f| is_py_formula(f)).map(|_| *p)
        })
        .collect();
    for p in &py_cells {
        if let Some(c) = sheet.cells.get_mut(p) {
            if c.value.is_empty() {
                c.value = Value::Error("#PY?".into());
            }
        }
    }
    // `=df(...)` の列の定義を先に埋める。普通の式はその値を読む。
    // df のセルそのものの値(定義した列の名前かエラー)もここで置く
    let mut changed = super::df::apply(sheet, others, at, book_path, date1904);
    // 式を集める。あふれる関数の入った式は「配列数式」として別扱い
    let mut formulas: Vec<(Pos, Code)> = Vec::new();
    let mut arrays: Vec<(Pos, Vec<Tok>)> = Vec::new();
    let mut cse_list: Vec<(Pos, Vec<Tok>, (u32, u32))> = Vec::new();
    // Cells that use a name that cannot be calculated keep the value they have
    let mut kept_empty: Vec<Pos> = Vec::new();
    let mut kept: HashSet<Pos> = HashSet::new();
    // RAND/NOW/TODAY 入りの式は毎回値が変わる — 安定の判定から外す
    let mut volatile: HashSet<Pos> = HashSet::new();
    let volatile_names = names.volatile();
    for (p, c) in &sheet.cells {
        let Some(f) = c.formula.as_ref().filter(|f| !is_py_formula(f) && !super::df::is_df_formula(f)) else {
            continue;
        };
        let (toks, named) = match names.expand(f, at, *p) {
            // A function this engine does not have: a value that came from the file stays. The
            // cell may have moved since (a sort), so the formula and the value say which it is
            Ok(e) if !e.keep && !c.value.is_empty() && super::names::unknown_call(&e.toks) && {
                let shape = shape_of(&e.toks);
                sheet.file_values.values().any(|k| k.ours == Ours::Unknown && k.shape == shape && k.file == c.value)
            } => {
                kept.insert(*p);
                continue;
            }
            Ok(e) if e.keep => {
                kept.insert(*p);
                if c.value.is_empty() {
                    kept_empty.push(*p);
                }
                continue;
            }
            Ok(e) => (Some(e.toks), e.named),
            Err(_) => (None, false),
        };
        if has_any_ci(f, &["RAND", "NOW", "TODAY"]) || (named && names.formula_uses(f, at, &volatile_names)) {
            volatile.insert(*p);
        }
        // **昔ながらの配列数式(CSE)は、中身に関わらず配列として計算する。**
        // =SUM(A1:A3*B1:B3) は普通に計算すると #VALUE! か1組だけの合計に
        // なってしまう — 古い帳票が静かに違う値になる。
        // ただし**覆う範囲は人が決めた大きさで固定**なので、あふれる
        // スピルとは別の列に積む
        if let Some(size) = sheet.cse.get(p) {
            cse_list.push((*p, toks.unwrap_or_default(), *size));
        } else if toks.as_deref().is_some_and(is_array_tokens) {
            arrays.push((*p, toks.unwrap_or_default()));
        } else {
            formulas.push((*p, Code { toks, named }));
        }
    }
    for p in kept_empty {
        if let Some(c) = sheet.cells.get_mut(&p) {
            changed = true;
            c.value = Value::Error("#NAME?".into());
        }
    }
    // 前回のスピルの影(起点以外)。**ここではまだ消さない** — 先に消すと
    // 通常の式が「消された直後」を読んで、値が縮んだまま安定してしまう。
    // 影の席は「置き直してよい席」として覚えるだけ。掃除は置き場所が
    // 決まったあと(この関数の後半)
    let mut freed: HashSet<Pos> = HashSet::new();
    for (o, (h, w)) in sheet.spills.iter().filter(|(o, _)| !kept.contains(o)) {
        for r in o.row..o.row + h {
            for c in o.col..o.col + w {
                let p = Pos::new(r, c);
                if p != *o {
                    freed.insert(p);
                }
            }
        }
    }

    let mut resolved: HashMap<Pos, Value> = HashMap::new();
    let mut visiting: HashSet<Pos> = HashSet::new();

    // The arguments are not bundled: they are separate things, and a struct
    // would hide from the caller what it passes.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn eval_at(
        p: Pos,
        map: &mut HashMap<Pos, Code>,
        sheet: &Sheet,
        others: &[&dyn Grid],
        at: usize,
        names: &Names,
        book_path: &str,
    date1904: bool,
        resolved: &mut HashMap<Pos, Value>,
        visiting: &mut HashSet<Pos>,
        iter_mode: bool,
        // The sheet's extent, taken once: it scans every cell, so asking for it
        // per formula would make a recalculation quadratic.
        extent: (u32, u32),
        // The cells of `map`
        waiting: &HashSet<Pos>,
    ) -> Value {
        // The value a cell gets when it is asked for while it is still being
        // calculated (a cycle). Iterative calculation fills it with the
        // previous number, starting from 0 as Excel does. Otherwise it is #CIRC!.
        let cycle_value = |q: Pos| -> Value {
            if iter_mode {
                match sheet.value(q) {
                    Value::Number(n) => Value::Number(n),
                    _ => Value::Number(0.0),
                }
            } else {
                Value::Error("#CIRC!".into())
            }
        };
        if let Some(v) = resolved.get(&p) {
            return v.clone();
        }
        if !map.contains_key(&p) {
            return sheet.value(p);
        }
        if !visiting.insert(p) {
            return cycle_value(p);
        }
        // The dependencies are resolved on a stack of frames on the heap, not by
        // calling this function again: a chain of 100,000 cells that each read
        // the next one must not use 100,000 levels of the thread's stack.
        struct Frame {
            at: Pos,
            // The same tokens give the dependencies of the cell now and its value later
            code: Code,
            deps: Vec<Pos>,
            next: usize,
            // The ranges of which INDEX reads one cell: not among `deps`
            index: Vec<usize>,
        }
        let frame = |at: Pos, map: &mut HashMap<Pos, Code>| {
            let c = map.get_mut(&at).expect("checked by the caller");
            let code = Code { toks: c.toks.take(), named: c.named };
            let index = code.toks.as_deref().map(index_ranges).unwrap_or_default();
            let deps = code.toks.as_deref().map(|t| deps_without(t, extent, &index)).unwrap_or_default();
            Frame { at, code, deps, next: 0, index }
        };
        let mut stack: Vec<Frame> = Vec::new();
        // The sheet's extent is known: a formula that reads a range of its own sheet must not
        // scan every cell of the sheet to learn it
        let own = WithExtent { sheet, extent, ranges: Default::default(), waiting: Some(waiting), unready: Default::default() };
        stack.push(frame(p, map));
        loop {
            let top = stack.last_mut().expect("the stack holds the cell being calculated");
            if top.next < top.deps.len() {
                let d = top.deps[top.next];
                top.next += 1;
                if map.contains_key(&d) && !resolved.contains_key(&d) {
                    if visiting.insert(d) {
                        stack.push(frame(d, map));
                    } else {
                        // `d` is being calculated further down the stack: a cycle
                        resolved.insert(d, cycle_value(d));
                    }
                }
                continue;
            }
            let Frame { at: cell, code: Code { toks, named }, index, .. } = stack.pop().expect("just looked at it");
            own.forget_unready(0);
            let shape = sheet.file_values.get(&cell).and(toks.as_deref()).map(shape_of);
            let mut v = match &toks {
                Some(toks) => {
                    let mut p2 = P { t: toks, i: 0, sheet: &own, resolved, at: cell, others, sheet_at: at, skip_hidden: Default::default(), skip_nested: Default::default(), lets: Vec::new(), names: Some(names), book_path, date1904 };
                    match p2.expr() {
                        Ok(v) if p2.i == toks.len() => v,
                        Ok(_) => Value::Error("#ERROR!".into()),
                        Err(_) => Value::Error("#ERROR!".into()),
                    }
                }
                None => Value::Error("#ERROR!".into()),
            };
            // Cells read before their formula was calculated: which cells a structured reference,
            // INDEX, OFFSET or INDIRECT reads is only known here. They are calculated first, and
            // then this cell again. One that waits for this cell is a circle when INDEX reads it;
            // of the other references the value it had stands, and the passes go on
            let mut first: Vec<Pos> = own.unready.take();
            first.sort_unstable();
            first.dedup();
            first.retain(|d| !resolved.contains_key(d));
            if !first.is_empty() {
                let (circle, ready): (Vec<Pos>, Vec<Pos>) = first.into_iter().partition(|d| visiting.contains(d));
                let of_index = |d: &Pos| {
                    index.iter().any(|k| match toks.as_deref().map(|t| &t[*k]) {
                        Some(Tok::Range(a, z)) => {
                            (a.row.min(z.row)..=a.row.max(z.row)).contains(&d.row) && (a.col.min(z.col)..=a.col.max(z.col)).contains(&d.col)
                        }
                        _ => false,
                    })
                };
                let hard: Vec<Pos> = circle.into_iter().filter(of_index).collect();
                for d in &hard {
                    resolved.insert(*d, cycle_value(*d));
                }
                if !ready.is_empty() || !hard.is_empty() {
                    stack.push(Frame { at: cell, code: Code { toks, named }, deps: ready, next: 0, index });
                    continue;
                }
            }
            // `=A9` with an empty A9 is the number 0 for the formulas that read this cell too:
            // COUNT and AVERAGE count it, ISBLANK is FALSE
            v = shown(v);
            // A formula that does not read here: the value the cell holds stays
            if matches!(&v, Value::Error(e) if e == "#ERROR!") && !sheet.value(cell).is_empty() {
                v = sheet.value(cell);
            }
            // The same answer as from the values of the file: the file's value stands
            if let (Some(shape), Some(k)) = (shape, sheet.file_values.get(&cell)) {
                let held = sheet.value(cell);
                if k.shape == shape && held == k.file && matches!(&k.ours, Ours::One(o) if *o == v) {
                    v = held;
                }
            }
            visiting.remove(&cell);
            if stack.is_empty() {
                resolved.insert(cell, v.clone());
                return v;
            }
            resolved.insert(cell, v);
        }
    }

    let order: Vec<Pos> = formulas.iter().map(|(p, _)| *p).collect();
    let mut map: HashMap<Pos, Code> = formulas.into_iter().collect();
    let extent = sheet.extent();
    let waiting: HashSet<Pos> = order.iter().copied().collect();
    for p in &order {
        let v = eval_at(*p, &mut map, sheet, others, at, names, book_path, date1904, &mut resolved, &mut visiting, iter_mode, extent, &waiting);
        resolved.insert(*p, v);
    }
    let mut max_delta = 0.0f64;
    for (p, v) in resolved {
        // **式の答えが「空」なら 0 です。** Excel は空のセルを指す式
        // (`=基本情報入力!D5`)を 0 と出します。式のあるセルは、答えが
        // 空になっても空のセルにはなりません。こちらは空のまま出していた
        // ので、日野市の労務台帳(r6daicho_itaku.xlsx)では商号・所在地・
        // 担当者名など 25 か所の 0 が抜け、日付の欄も「1900年1月0日」に
        // なりませんでした(2026-09-09、Excel の PDF と比べて見つけました)。
        // 空の文字列を返す式(`IF(A1="","",…)`)は文字列なので、そのままです
        let v = shown(v);
        if let Some(c) = sheet.cells.get_mut(&p) {
            if c.formula.is_some() {
                if c.value != v && !volatile.contains(&p) {
                    changed = true;
                    if let (Value::Number(a), Value::Number(b)) = (&c.value, &v) {
                        max_delta = max_delta.max((a - b).abs());
                    } else {
                        max_delta = f64::INFINITY; // 数でない変化は「まだ大きい」
                    }
                }
                c.value = v;
            }
        }
    }

    // 配列の式(スピル)。通常の式のあとに評価し、置き先をまず全部決めてから
    // (掃除 → 書き込み)の順で反映する
    let mut new_spills: std::collections::BTreeMap<Pos, (u32, u32)> = Default::default();
    let mut writes: Vec<(Pos, Value)> = Vec::new();
    let mut written: HashSet<Pos> = HashSet::new();
    for (origin, f) in &arrays {
        let put_origin = |sheet: &mut Sheet, v: Value, changed: &mut bool| {
            if let Some(c) = sheet.cells.get_mut(origin) {
                if c.value != v && !volatile.contains(origin) {
                    *changed = true;
                }
                c.value = v;
            }
        };
        let rows = match eval_array(sheet, others, at, f, *origin, book_path, date1904, Some(names)) {
            Err(e) => {
                put_origin(sheet, e, &mut changed);
                continue;
            }
            Ok(r) => r,
        };
        let h = rows.len() as u32;
        let w = rows.iter().map(|r| r.len()).max().unwrap_or(0) as u32;
        if file_array_stands(sheet, *origin, f, &rows) {
            let size = sheet.spills.get(origin).copied();
            if let Some((h, w)) = size {
                for r in 0..h {
                    written.extend((0..w).map(|c| Pos::new(origin.row + r, origin.col + c)));
                }
                new_spills.insert(*origin, (h, w));
            }
            continue;
        }
        if h == 0 || w == 0 || h.saturating_mul(w) > 200_000 {
            put_origin(sheet, Value::Error("#NUM!".into()), &mut changed);
            continue;
        }
        // 1×1 の答えは普通の値として置く(=SUM(FILTER(…))+1 のような集計)
        if h == 1 && w == 1 {
            let v = shown(rows[0].first().cloned().unwrap_or(Value::Empty));
            put_origin(sheet, v, &mut changed);
            continue;
        }
        // 席の検査: 既に中身のあるセルへは**あふれない**(黙って潰さない)。
        // 前回の自分たちの影(freed)は空席と見る。同じ周の別のスピルとも争わない
        let mut blocked = false;
        'seek: for r in 0..h {
            for c in 0..w {
                let p = Pos::new(origin.row + r, origin.col + c);
                if p == *origin {
                    continue;
                }
                if written.contains(&p) {
                    blocked = true;
                    break 'seek;
                }
                if let Some(cell) = sheet.cells.get(&p) {
                    if cell.formula.is_some()
                        || (!cell.value.is_empty() && !freed.contains(&p))
                    {
                        blocked = true;
                        break 'seek;
                    }
                }
            }
        }
        if blocked {
            put_origin(sheet, Value::Error("#SPILL!".into()), &mut changed);
            continue;
        }
        for (r, row) in rows.iter().enumerate() {
            for c in 0..w as usize {
                let p = Pos::new(origin.row + r as u32, origin.col + c as u32);
                // An empty cell that spills is 0, as in Excel
                let v = shown(row.get(c).cloned().unwrap_or(Value::Empty));
                if p == *origin {
                    put_origin(sheet, v, &mut changed);
                } else {
                    written.insert(p);
                    writes.push((p, v));
                }
            }
        }
        new_spills.insert(*origin, (h, w));
    }

    // **昔ながらの配列数式(CSE)。** 覆う範囲は人が決めた大きさで固定
    // なので、あふれ先を探さない・#SPILL! にもしない。答えがその範囲より
    // 小さければ足りない席は #N/A(Excel と同じ)、大きければ切る。
    // 1つの値しか返らない式は範囲いっぱいに配る(これも Excel と同じ)
    for (origin, f, (h, w)) in &cse_list {
        let rows = match eval_array(sheet, others, at, f, *origin, book_path, date1904, Some(names)) {
            Err(e) => {
                if let Some(c) = sheet.cells.get_mut(origin) {
                    if c.value != e && !volatile.contains(origin) {
                        changed = true;
                    }
                    c.value = e;
                }
                continue;
            }
            Ok(r) => r,
        };
        if file_array_stands(sheet, *origin, f, &rows) {
            for r in 0..*h {
                written.extend((0..*w).map(|c| Pos::new(origin.row + r, origin.col + c)));
            }
            continue;
        }
        let one = if rows.len() == 1 && rows[0].len() == 1 { rows[0].first().cloned() } else { None };
        let narrow = rows.iter().all(|r| r.len() == 1);
        for r in 0..*h {
            for c in 0..*w {
                let p = Pos::new(origin.row + r, origin.col + c);
                // One row or one column of answers fills every row or column of the range
                let row = rows.get(if rows.len() == 1 { 0 } else { r as usize });
                let v = match (&one, row) {
                    (Some(v), _) => v.clone(),
                    (None, Some(row)) => row.get(if narrow { 0 } else { c as usize }).cloned().unwrap_or_else(|| Value::Error("#N/A".into())),
                    _ => Value::Error("#N/A".into()),
                };
                // 配列の式でも、答えの「空」は 0 です(上の普通の式と同じ)
                let v = if v.is_empty() { Value::Number(0.0) } else { v };
                if p == *origin {
                    if let Some(cell) = sheet.cells.get_mut(origin) {
                        if cell.value != v && !volatile.contains(origin) {
                            changed = true;
                        }
                        cell.value = v;
                    }
                } else {
                    written.insert(p);
                    writes.push((p, v));
                }
            }
        }
    }
    // A formula that was not calculated keeps the cells it had spilled into
    for o in &kept {
        if let Some(size) = sheet.spills.get(o) {
            new_spills.insert(*o, *size);
        }
    }
    // 掃除: 前回の影のうち、今回書かない席だけ空にする(書式は残す)
    for p in &freed {
        if written.contains(p) {
            continue;
        }
        if let Some(cell) = sheet.cells.get_mut(p) {
            if cell.formula.is_none() && !cell.value.is_empty() {
                changed = true;
                cell.value = Value::Empty;
            }
        }
        if sheet
            .cells
            .get(p)
            .map(|c| c.formula.is_none() && c.value.is_empty() && c.fmt == Default::default())
            .unwrap_or(false)
        {
            sheet.cells.remove(p);
        }
    }
    // 書き込み
    for (p, v) in writes {
        match sheet.cells.get_mut(&p) {
            Some(cell) => {
                if cell.value != v {
                    changed = true;
                }
                cell.value = v;
            }
            None => {
                if !v.is_empty() {
                    changed = true;
                }
                sheet.cells.insert(p, Cell { formula: None, value: v, fmt: Default::default() });
            }
        }
    }
    // A one-cell dynamic array read from a file (`t="array"` with `cm`, ECMA-376 18.3.1.40 and
    // the XLDAPR metadata) calculates here as an ordinary formula, so the pass above does not
    // find it. Its mark stays while the cell still holds a formula, or a save would write
    // it as a plain formula (Excel 365 then adds the implicit intersection `@`).
    for (o, (h, w)) in sheet.spills.iter() {
        if (*h, *w) == (1, 1)
            && !new_spills.contains_key(o)
            && !sheet.cse.contains_key(o)
            && sheet.cells.get(o).is_some_and(|c| c.formula.is_some())
        {
            new_spills.insert(*o, (1, 1));
        }
    }
    if sheet.spills != new_spills {
        changed = true;
        sheet.spills = new_spills;
    }
    (changed, max_delta)
}

/// 配列数式か — あふれる関数(FILTER 等)か配列定数 `{…}` が式の
/// どこかに入っているか。文字列の中の "FILTER" を拾わないよう、
/// 字句にしてから見る
pub(super) fn is_array_formula(f: &str) -> bool {
    lex(f).map(|toks| is_array_tokens(&toks)).unwrap_or(false)
}

fn is_array_tokens(toks: &[Tok]) -> bool {
    toks.iter().any(|t| {
        matches!(t, Tok::Name(n) if ARRAY_FNS.contains(&n.as_str()))
            || matches!(t, Tok::LBrace)
    }) || has_array_criteria(toks)
}

/// Whether a COUNTIF-family call has a range or an array as a criteria
/// argument (`COUNTIF(A1:A5,A1:A5)`). Such a call answers one value per
/// criterion and spills, so the formula is an array formula.
fn has_array_criteria(toks: &[Tok]) -> bool {
    for (i, t) in toks.iter().enumerate() {
        let Tok::Name(n) = t else { continue };
        if crit_arg_indices(n, usize::MAX).is_none() || toks.get(i + 1) != Some(&Tok::LParen) {
            continue;
        }
        // Split the arguments at the commas of this call's own depth
        let mut args: Vec<&[Tok]> = Vec::new();
        let (mut depth, mut start) = (0i32, i + 2);
        for (j, t) in toks.iter().enumerate().skip(i + 1) {
            match t {
                Tok::LParen | Tok::LBrace => depth += 1,
                Tok::RParen | Tok::RBrace => {
                    depth -= 1;
                    if depth == 0 {
                        args.push(&toks[start..j]);
                        break;
                    }
                }
                Tok::Comma if depth == 1 => {
                    args.push(&toks[start..j]);
                    start = j + 1;
                }
                _ => {}
            }
        }
        let array_like = |a: &[Tok]| {
            a.iter().any(|t| match t {
                Tok::Range(..) | Tok::Sheet(..) | Tok::Sheet3(..) | Tok::LBrace => true,
                Tok::Table(_, _, this_row) => !this_row,
                Tok::TableX(_, rows, ..) => *rows != super::parse::TBL_THIS_ROW,
                Tok::Name(n) => ARRAY_FNS.contains(&n.as_str()),
                _ => false,
            })
        };
        if crit_arg_indices(n, args.len()).unwrap_or_default().iter().any(|&k| {
            args.get(k).is_some_and(|a| array_like(a))
        }) {
            return true;
        }
    }
    false
}

/// Whether the formula is one call of a spilling function as a whole, such as `UNIQUE(A1:A1)`.
/// Excel marks such a formula as a dynamic array even when its answer is a single value.
/// A spilling function inside another call (`SUM(FILTER(..))`) is not that.
pub fn is_dynamic_array_formula(f: &str) -> bool {
    // The first name has to be one of ARRAY_FNS, so the text has to contain one
    if !has_any_ci(f, ARRAY_FNS) {
        return false;
    }
    let Ok(toks) = lex(f) else { return false };
    if !matches!(toks.first(), Some(Tok::Name(n)) if ARRAY_FNS.contains(&n.as_str())) {
        return false;
    }
    if !matches!(toks.get(1), Some(Tok::LParen)) {
        return false;
    }
    let mut depth = 0i32;
    for (i, t) in toks.iter().enumerate().skip(1) {
        match t {
            Tok::LParen => depth += 1,
            Tok::RParen => {
                depth -= 1;
                if depth == 0 {
                    return i + 1 == toks.len();
                }
            }
            _ => {}
        }
    }
    false
}

/// 配列数式を評価して、行ごとの値にする。
/// =SEQUENCE(3)+1 のように演算子と組み合わせた式も、要素ごとに計算される
pub(super) fn eval_array(
    sheet: &Sheet,
    others: &[&dyn Grid],
    sheet_at: usize,
    toks: &[Tok],
    at: Pos,
    book_path: &str,
    date1904: bool,
    names: Option<&Names>,
) -> Result<Vec<Vec<Value>>, Value> {
    let err = |s: &str| Value::Error(s.into());
    let resolved = HashMap::new();
    let mut p = P { t: toks, i: 0, sheet, resolved: &resolved, at, others, sheet_at, skip_hidden: Default::default(), skip_nested: Default::default(), lets: Vec::new(), names, book_path, date1904 };
    let v = {
        let mut ap = AP { p: &mut p };
        ap.expr().map_err(|_| err("#ERROR!"))?
    };
    if p.i != toks.len() {
        return Err(err("#ERROR!"));
    }
    Ok(match v {
        AVal::One(x) => vec![vec![x]],
        AVal::Arr(rows) => rows,
        // 参照の和はそのままでは並びにならない(Excel も #VALUE!)
        AVal::Union(_) => vec![vec![err("#VALUE!")]],
    })
}
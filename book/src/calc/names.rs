//! **Defined names in formulas** (ECMA-376 18.2.5 `definedName`, 18.17.2.5 names).
//!
//! A name stands for a constant, a reference or a formula. The names of the model
//! (`Sheet::names`) and those kept as the text of the file (`Book::names_raw`) are read into one
//! table, and a formula is expanded token by token: strings, function names, sheet names and the
//! names that LET binds are never touched.
//!
//! A relative reference in a name is stored as seen from A1 and moves with the cell that uses
//! the name (as Excel does; 18.17.2.3 describes relative references as offsets from the cell of
//! the formula). In the text of a file every part without `$` is relative. A range of the model
//! without any `$` is absolute, which is how the reader stores `$A$1:$B$2`.
//!
//! A name this engine cannot calculate (another workbook, a macro, a function it does not have)
//! is reported as such, so that the cell keeps the value the file had.

use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};

use crate::{Book, Pos, Sheet};

use super::parse::*;
use super::run::{has_any_ci, ARRAY_FNS};

/// The longest formula an expansion may give (a chain of names can double it at every step)
const MAX_TOKENS: usize = 20_000;
/// The deepest chain of names
const MAX_CHAIN: usize = 64;

/// Which parts of a reference move with the cell: column and row of the start and of the end
#[derive(Clone, Copy, Default)]
struct Rel {
    a_col: bool,
    a_row: bool,
    z_col: bool,
    z_row: bool,
}

/// The formula of a name, read once
struct Body {
    toks: Vec<Tok>,
    rel: Vec<Rel>,
    /// A space stood in front of the token (intersection)
    spaced: Vec<bool>,
}

struct Def {
    /// The sheet the name is of; None for a name of the whole workbook
    scope: Option<usize>,
    /// The sheet that a reference without a sheet name is on
    holder: usize,
    text: String,
    /// The text comes from the file: every part without `$` is relative
    from_file: bool,
    /// A macro function or the like
    unusable: bool,
    body: OnceCell<Option<Body>>,
}

impl Def {
    fn body(&self) -> Option<&Body> {
        self.body
            .get_or_init(|| {
                if self.unusable || reads_another_book(&self.text) {
                    return None;
                }
                let (toks, spaces, spans) = lex_raw(&self.text).ok()?;
                let chars: Vec<char> = self.text.chars().collect();
                let rel = spans
                    .iter()
                    .map(|(a, z)| {
                        let t: String = chars[*a..*z].iter().collect();
                        if self.from_file || t.contains('$') {
                            rel_of(&t)
                        } else {
                            Rel::default()
                        }
                    })
                    .collect();
                let mut spaced = vec![false; toks.len()];
                for k in spaces {
                    if let Some(s) = spaced.get_mut(k) {
                        *s = true;
                    }
                }
                Some(Body { toks, rel, spaced })
            })
            .as_ref()
    }
}

/// `$A1` → the row moves; `A:B` → both columns move
fn rel_of(text: &str) -> Rel {
    let refs = text.rsplit('!').next().unwrap_or(text);
    let part = |p: &str| -> (bool, bool) {
        let p = p.trim();
        let col = p.starts_with(|c: char| c.is_ascii_alphabetic());
        let row = p.find(|c: char| c.is_ascii_digit()).is_some_and(|i| !p[..i].ends_with('$'));
        (col, row)
    };
    let (a, z) = refs.split_once(':').unwrap_or((refs, refs));
    let ((a_col, a_row), (z_col, z_row)) = (part(a), part(z));
    Rel { a_col, a_row, z_col, z_row }
}

/// What a formula becomes
pub(super) struct Expanded {
    pub(super) toks: Vec<Tok>,
    /// It uses a defined name
    pub(super) named: bool,
    /// It uses a name that cannot be calculated here: the cell keeps its value
    pub(super) keep: bool,
}

struct Item {
    tok: Tok,
    spaced: bool,
}

struct Walk<'a> {
    out: Vec<Item>,
    stack: Vec<usize>,
    named: bool,
    keep: bool,
    full: bool,
    at: Pos,
    /// The sheet of the formula
    current: usize,
    names: &'a Names,
}

#[derive(Default)]
pub(crate) struct Names {
    sheets: Vec<String>,
    defs: Vec<Def>,
    global: HashMap<String, usize>,
    local: HashMap<(usize, String), usize>,
}

/// The key of a name as the lexer gives it
fn key(name: &str) -> String {
    crate::xlfn::strip_name(name).to_ascii_uppercase()
}

impl Names {
    /// The names of one sheet, for a calculation without a workbook
    pub(super) fn of_sheet(sheet: &Sheet) -> Names {
        let mut n = Names { sheets: vec![sheet.name.clone()], ..Default::default() };
        for d in &sheet.names {
            n.add(&d.name, d.scoped.then_some(0), 0, d.range.clone(), false, false);
        }
        n
    }

    pub(crate) fn of_book(book: &Book) -> Names {
        let mut n = Names { sheets: book.sheets.iter().map(|s| s.name.clone()).collect(), ..Default::default() };
        for (i, s) in book.sheets.iter().enumerate() {
            for d in &s.names {
                let body = d.range.strip_prefix('=');
                n.add(&d.name, d.scoped.then_some(i), i, body.unwrap_or(&d.range).to_string(), body.is_some(), false);
            }
        }
        // The names of the model come first: one of the same name and scope wins
        for raw in &book.names_raw {
            let Some(r) = read_raw(raw) else { continue };
            // The number counts the sheets of the file that was read
            let scope = match r.sheet {
                Some(k) => match book.file_sheets.get(k) {
                    Some(id) => match book.sheets.iter().position(|s| s.file_id == Some(*id)) {
                        Some(at) => Some(at),
                        None => continue,
                    },
                    None => Some(k),
                },
                None => None,
            };
            n.add(&r.name, scope, scope.unwrap_or(0), r.body, true, r.unusable);
        }
        n
    }

    fn add(&mut self, name: &str, scope: Option<usize>, holder: usize, text: String, from_file: bool, unusable: bool) {
        let k = key(name);
        let at = self.defs.len();
        let new = match scope {
            Some(s) => *self.local.entry((s, k)).or_insert(at) == at,
            None => *self.global.entry(k).or_insert(at) == at,
        };
        if new {
            self.defs.push(Def { scope, holder, text, from_file, unusable, body: OnceCell::new() });
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.defs.is_empty()
    }

    /// The name that a formula on sheet `scope` means: the one of the sheet, else the one of
    /// the workbook
    fn find(&self, scope: Option<usize>, name: &str) -> Option<usize> {
        if let Some(s) = scope {
            if !self.local.is_empty() {
                if let Some(d) = self.local.get(&(s, name.to_string())) {
                    return Some(*d);
                }
            }
        }
        self.global.get(name).copied()
    }

    fn sheet_index(&self, name: &str) -> Option<usize> {
        self.sheets.iter().position(|s| s.eq_ignore_ascii_case(name))
    }

    /// The tokens of the formula `src` in cell `at` of sheet `current`, with every name replaced
    /// by what it stands for
    pub(super) fn expand(&self, src: &str, current: usize, at: Pos) -> Result<Expanded, String> {
        // A formula that reads another workbook cannot be calculated either
        let outside = src.contains('[') && src.contains('!') && reads_another_book(src);
        let (toks, spaces, _) = match lex_raw(src) {
            Ok(x) => x,
            Err(_) if outside => return Ok(Expanded { toks: Vec::new(), named: false, keep: true }),
            Err(e) => return Err(e),
        };
        let uses = toks.iter().any(|t| match t {
            Tok::Name(n) => !self.is_empty() && self.find(Some(current), n).is_some(),
            Tok::QName(..) => true,
            _ => false,
        });
        if !uses {
            let mut toks = toks;
            let mut spaces = spaces;
            self.settle(&mut toks, &mut spaces, current);
            return Ok(Expanded { toks, named: false, keep: outside });
        }
        let mut w = Walk { out: Vec::new(), stack: Vec::new(), named: false, keep: outside, full: false, at, current, names: self };
        let mut spaced = vec![false; toks.len()];
        for k in spaces {
            if let Some(s) = spaced.get_mut(k) {
                *s = true;
            }
        }
        w.walk(&toks, None, &spaced, Some(current), current);
        let Walk { out, named, mut keep, full, .. } = w;
        let mut spaces: Vec<usize> = Vec::new();
        let mut toks: Vec<Tok> = Vec::with_capacity(out.len());
        for (k, i) in out.into_iter().enumerate() {
            if i.spaced {
                spaces.push(k);
            }
            toks.push(i.tok);
        }
        self.settle(&mut toks, &mut spaces, current);
        // A function that this engine does not have, in the formula or inside a name
        keep |= full
            || (named && toks.windows(2).any(|w| matches!(&w[0], Tok::Name(n) if w[1] == Tok::LParen && !known_function(n))));
        Ok(Expanded { toks, named, keep })
    }

    /// Makes the references of the tokens ready. One that names the sheet of the formula itself
    /// (`Sheet1!A1` on Sheet1) is a plain reference: its cell is calculated first, and a circle
    /// through it is found. Read as another sheet it gave the value of the calculation before
    fn settle(&self, toks: &mut Vec<Tok>, spaces: &mut Vec<usize>, current: usize) {
        if let Some(own) = self.sheets.get(current) {
            for t in toks.iter_mut() {
                if let Tok::Sheet(n, a, z) = t {
                    if n.eq_ignore_ascii_case(own) {
                        *t = if a == z { Tok::Ref(*a) } else { Tok::Range(*a, *z) };
                    }
                }
            }
        }
        merge_colons(toks, spaces);
        intersect(toks, spaces);
        stretch_sum_range(toks);
    }

    /// The cells that `src` is when it is a single reference, also through names: the sheet
    /// (None for `current`) and the corners. Whole rows and columns are not taken
    pub(crate) fn reference(&self, src: &str, current: usize, at: Pos) -> Option<(Option<String>, Pos, Pos)> {
        let toks = self.expand(src, current, at).ok()?.toks;
        let (sheet, a, z) = match toks.as_slice() {
            [Tok::Ref(p)] => (None, *p, *p),
            [Tok::Range(a, z)] => (None, *a, *z),
            [Tok::Sheet(n, a, z)] => (Some(n.clone()), *a, *z),
            _ => return None,
        };
        (z.row < WHOLE_ROWS && z.col < WHOLE_COLS).then_some((sheet, a, z))
    }

    /// Whether a formula of sheet `current` uses a name whose formula, or a name inside it,
    /// passes `test`
    fn uses(&self, formula: &str, current: usize, wanted: &HashSet<usize>) -> bool {
        words(formula).any(|(w, _)| self.find(Some(current), &key(w)).is_some_and(|d| wanted.contains(&d)))
    }

    /// The names (by number) whose formula passes `test`, directly or through other names
    fn closure(&self, test: impl Fn(&str) -> bool) -> HashSet<usize> {
        let mut hit: HashSet<usize> = (0..self.defs.len()).filter(|d| test(&self.defs[*d].text)).collect();
        if hit.is_empty() {
            return hit;
        }
        loop {
            let more: Vec<usize> = (0..self.defs.len())
                .filter(|d| !hit.contains(d))
                .filter(|d| {
                    let def = &self.defs[*d];
                    words(&def.text).any(|(w, _)| self.find(def.scope, &key(w)).is_some_and(|x| hit.contains(&x)))
                })
                .collect();
            if more.is_empty() {
                return hit;
            }
            hit.extend(more);
        }
    }

    /// The names whose value can change from one calculation to the next
    pub(super) fn volatile(&self) -> HashSet<usize> {
        self.closure(|t| has_any_ci(t, &["RAND", "NOW", "TODAY"]))
    }

    /// The names whose references are only known once calculated, or that give arrays
    pub(super) fn dynamic(&self) -> HashSet<usize> {
        self.closure(|t| has_any_ci(t, &["OFFSET", "INDIRECT", "[", "{"]) || has_any_ci(t, ARRAY_FNS))
    }

    pub(super) fn formula_uses(&self, formula: &str, current: usize, wanted: &HashSet<usize>) -> bool {
        !wanted.is_empty() && self.uses(formula, current, wanted)
    }

    /// The sheets that each name reads, directly or through other names. `None` is every sheet
    /// (INDIRECT). `tables` maps a table name in lower case to its sheet
    pub(super) fn reads(&self, tables: &HashMap<String, usize>) -> NameReads {
        let mut out: Vec<(Vec<bool>, bool)> = self
            .defs
            .iter()
            .map(|def| {
                let mut reads = vec![false; self.sheets.len()];
                let mut all = false;
                let Some(b) = def.body() else { return (reads, false) };
                for (k, t) in b.toks.iter().enumerate() {
                    match t {
                        Tok::Ref(_) | Tok::Range(..) => {
                            if let Some(r) = reads.get_mut(def.holder) {
                                *r = true;
                            }
                        }
                        Tok::Sheet(n, ..) => {
                            if let Some(i) = self.sheet_index(n) {
                                reads[i] = true;
                            }
                        }
                        Tok::Sheet3(a, z, ..) => {
                            if let (Some(a), Some(z)) = (self.sheet_index(a), self.sheet_index(z)) {
                                reads[a.min(z)..=a.max(z)].fill(true);
                            }
                        }
                        Tok::Table(Some(n), ..) | Tok::TableX(Some(n), ..) => {
                            if let Some(i) = tables.get(&n.to_lowercase()) {
                                reads[*i] = true;
                            }
                        }
                        Tok::Name(n) => all |= n == "INDIRECT" && b.toks.get(k + 1) == Some(&Tok::LParen),
                        _ => {}
                    }
                }
                (reads, all)
            })
            .collect();
        // Through the names inside, until nothing is added
        loop {
            let mut moved = false;
            for (d, def) in self.defs.iter().enumerate() {
                let Some(b) = def.body() else { continue };
                for t in &b.toks {
                    let inner = match t {
                        Tok::Name(n) => self.find(def.scope, n),
                        Tok::QName(s, n) => self.find(self.sheet_index(s), n),
                        _ => None,
                    };
                    let Some(x) = inner.filter(|x| *x != d) else { continue };
                    let (more, all) = out[x].clone();
                    for (r, m) in out[d].0.iter_mut().zip(more) {
                        moved |= m && !*r;
                        *r |= m;
                    }
                    moved |= all && !out[d].1;
                    out[d].1 |= all;
                }
            }
            if !moved {
                return NameReads(out);
            }
        }
    }

    /// The names that the text of a formula of sheet `current` mentions
    pub(super) fn mentioned<'a>(&'a self, formula: &'a str, current: usize) -> impl Iterator<Item = usize> + 'a {
        words(formula).filter_map(move |(w, sheet)| {
            let k = key(w);
            match sheet.and_then(|s| self.sheet_index(s)) {
                Some(s) => self.find(Some(s), &k),
                None => self.find(Some(current), &k),
            }
        })
    }
}

/// The sheets that the names read, by the number of the name
pub(super) struct NameReads(pub(super) Vec<(Vec<bool>, bool)>);

/// The words of a formula that can be names, each with the sheet written in front of it
fn words(f: &str) -> impl Iterator<Item = (&str, Option<&str>)> {
    let word = |c: char| name_char(c) && c != '$';
    f.split_inclusive(move |c: char| !word(c)).scan(None::<&str>, move |before, piece| {
        let w = piece.trim_end_matches(|c: char| !word(c));
        let sheet = *before;
        *before = piece[w.len()..].starts_with('!').then(|| w.trim_matches('\''));
        Some((w, sheet))
    })
    .filter(|(w, _)| !w.is_empty())
}

impl Walk<'_> {
    fn push(&mut self, tok: Tok, spaced: bool) {
        if self.out.len() >= MAX_TOKENS {
            self.full = true;
            return;
        }
        self.out.push(Item { tok, spaced });
    }

    /// Appends `toks`. `def` is the name whose formula they are (None for the formula of the
    /// cell), `scope` where its names are looked up, `holder` the sheet of its bare references
    fn walk(&mut self, toks: &[Tok], def: Option<(&Body, &Def)>, spaced: &[bool], scope: Option<usize>, holder: usize) {
        // The names that LET binds, and the brackets open: (of a LET, argument number)
        let mut bound: Vec<String> = Vec::new();
        let mut frames: Vec<(bool, usize, usize, Option<String>)> = Vec::new();
        for (k, t) in toks.iter().enumerate() {
            if self.full {
                return;
            }
            let sp = spaced.get(k).copied().unwrap_or(false);
            match t {
                Tok::LParen | Tok::LBrace => {
                    let is_let = *t == Tok::LParen && k > 0 && matches!(&toks[k - 1], Tok::Name(n) if n == "LET");
                    frames.push((is_let, 0, bound.len(), None));
                }
                Tok::RParen | Tok::RBrace => {
                    if let Some((_, _, n, _)) = frames.pop() {
                        bound.truncate(n);
                    }
                }
                Tok::Comma => {
                    if let Some((true, arg, _, param)) = frames.last_mut() {
                        // A name is visible once its value has ended
                        if *arg % 2 == 1 {
                            bound.extend(param.take());
                        }
                        *arg += 1;
                    }
                }
                Tok::Name(n) => {
                    let called = toks.get(k + 1) == Some(&Tok::LParen);
                    if let Some((true, arg, _, param)) = frames.last_mut() {
                        if *arg % 2 == 0 && toks.get(k + 1) == Some(&Tok::Comma) {
                            *param = Some(n.clone());
                            self.push(t.clone(), sp);
                            continue;
                        }
                    }
                    if !bound.contains(n) && n != "TRUE" && n != "FALSE" {
                        if let Some(d) = self.names.find(scope, n) {
                            if called {
                                // A name called as a function (LAMBDA) unless it is one
                                if !known_function(n) {
                                    self.named = true;
                                    self.keep = true;
                                }
                            } else {
                                self.name(d, sp);
                                continue;
                            }
                        }
                    }
                }
                Tok::QName(sheet, n) => {
                    let found = self.names.sheet_index(sheet).and_then(|s| self.names.find(Some(s), n));
                    match found {
                        Some(d) => self.name(d, sp),
                        None => self.push(Tok::Err("#NAME?"), sp),
                    }
                    continue;
                }
                _ => {}
            }
            match def {
                Some((b, _)) => {
                    let t = self.placed(t, b.rel[k], holder);
                    self.push(t, sp);
                }
                None => self.push(t.clone(), sp),
            }
        }
    }

    /// The formula of name `d` in place of the name
    fn name(&mut self, d: usize, spaced: bool) {
        self.named = true;
        if self.stack.contains(&d) || self.stack.len() >= MAX_CHAIN {
            // A name that refers to itself has no value
            self.push(Tok::Err("#NAME?"), spaced);
            return;
        }
        let names = self.names;
        let def = &names.defs[d];
        let Some(body) = def.body() else {
            self.keep = true;
            self.push(Tok::Err("#NAME?"), spaced);
            return;
        };
        let start = self.out.len();
        self.stack.push(d);
        self.walk(&body.toks, Some((body, def)), &body.spaced, def.scope, def.holder);
        self.stack.pop();
        self.areas(start);
        // A single operand stays as it is, so that functions that want a reference take it
        let single = self.out.len() == start + 1;
        if let Some(first) = self.out.get_mut(start) {
            if single {
                first.spaced = spaced;
                return;
            }
        }
        self.out.insert(start, Item { tok: Tok::LParen, spaced });
        self.push(Tok::RParen, false);
    }

    /// In a name of several areas (`A1:A2,C1`) a single cell is an area too
    fn areas(&mut self, start: usize) {
        let mut depth = 0i32;
        let union = self.out.iter().skip(start).any(|i| {
            match i.tok {
                Tok::LParen | Tok::LBrace => depth += 1,
                Tok::RParen | Tok::RBrace => depth -= 1,
                _ => {}
            }
            depth == 0 && i.tok == Tok::Comma
        });
        if union {
            for i in self.out.iter_mut().skip(start) {
                if let Tok::Ref(p) = i.tok {
                    i.tok = Tok::Range(p, p);
                }
            }
        }
    }

    /// A reference of a name as it reads in the cell of the formula
    fn placed(&self, t: &Tok, rel: Rel, holder: usize) -> Tok {
        let at = self.at;
        let mv = |p: Pos, row: bool, col: bool| {
            Pos::new(
                if row { (p.row + at.row) % (WHOLE_ROWS + 1) } else { p.row },
                if col { (p.col + at.col) % (WHOLE_COLS + 1) } else { p.col },
            )
        };
        let (a_of, z_of) = (|p| mv(p, rel.a_row, rel.a_col), |p| mv(p, rel.z_row, rel.z_col));
        let own = |s: &str| self.names.sheets.get(self.current).is_some_and(|n| n.eq_ignore_ascii_case(s));
        let holder_name = || self.names.sheets.get(holder).cloned().unwrap_or_default();
        match t {
            Tok::Ref(p) if holder == self.current => Tok::Ref(a_of(*p)),
            Tok::Ref(p) => Tok::Sheet(holder_name(), a_of(*p), a_of(*p)),
            Tok::Range(a, z) if holder == self.current => Tok::Range(a_of(*a), z_of(*z)),
            Tok::Range(a, z) => Tok::Sheet(holder_name(), a_of(*a), z_of(*z)),
            // On the sheet of the formula it is an ordinary reference, which the order of
            // calculation follows
            Tok::Sheet(s, a, z) if own(s) => {
                if a == z {
                    Tok::Ref(a_of(*a))
                } else {
                    Tok::Range(a_of(*a), z_of(*z))
                }
            }
            Tok::Sheet(s, a, z) => Tok::Sheet(s.clone(), a_of(*a), z_of(*z)),
            Tok::Sheet3(x, y, a, z) => Tok::Sheet3(x.clone(), y.clone(), a_of(*a), z_of(*z)),
            t => t.clone(),
        }
    }
}

/// Whether the formula calls a function that this engine does not have
pub(super) fn unknown_call(toks: &[Tok]) -> bool {
    toks.windows(2).any(|w| matches!(&w[0], Tok::Name(n) if w[1] == Tok::LParen && !known_function(n)))
}

/// Whether the engine calculates a function of this name
fn known_function(n: &str) -> bool {
    thread_local! {
        static KNOWN: std::cell::RefCell<HashMap<String, bool>> = Default::default();
    }
    if matches!(n, "ROW" | "COLUMN" | "ROWS" | "COLUMNS" | "OFFSET" | "INDIRECT" | "PHONETIC" | "CELL" | "LET" | "SUBTOTAL" | "AGGREGATE" | "PY")
        || n.starts_with("FORECAST.ETS")
        || ARRAY_FNS.contains(&n)
        || super::run::is_udf_name(n)
        || super::custom::find(n).is_some()
    {
        return true;
    }
    if let Some(k) = KNOWN.with(|k| k.borrow().get(n).copied()) {
        return k;
    }
    let k = !matches!(super::funcs::call(n, Vec::new(), false), Ok(crate::Value::Error(e)) if e == "#NAME?");
    KNOWN.with(|m| m.borrow_mut().insert(n.to_string(), k));
    k
}

/// `[1]Sheet1!A1`, `[1]!Name`: a number in brackets that does not follow the name of a table
fn reads_another_book(f: &str) -> bool {
    if !f.contains('[') {
        return false;
    }
    let c: Vec<char> = f.chars().collect();
    let mut quoted = false;
    for i in 0..c.len() {
        if c[i] == '"' {
            quoted = !quoted;
        }
        if quoted || c[i] != '[' || (i > 0 && (c[i - 1].is_alphanumeric() || matches!(c[i - 1], '_' | ']' | '['))) {
            continue;
        }
        let digits = c[i + 1..].iter().take_while(|x| x.is_ascii_digit()).count();
        // `[0]!name` is a name of this workbook
        let own = digits == 1 && c[i + 1] == '0';
        if digits > 0 && !own && c.get(i + 1 + digits) == Some(&']') {
            return true;
        }
    }
    false
}

/// A name of `names_raw`
struct Raw {
    name: String,
    sheet: Option<usize>,
    body: String,
    unusable: bool,
}

fn read_raw(raw: &str) -> Option<Raw> {
    use quick_xml::events::Event;
    let mut r = quick_xml::Reader::from_str(raw);
    let mut name = None;
    let mut sheet = None;
    let mut unusable = false;
    let mut body = String::new();
    loop {
        match r.read_event() {
            Ok(Event::Start(e)) => {
                for a in e.attributes().flatten() {
                    let v = a.unescape_value().ok()?.into_owned();
                    let on = v == "1" || v == "true";
                    match a.key.as_ref() {
                        b"name" => name = Some(v),
                        b"localSheetId" => sheet = Some(v.parse().ok()?),
                        b"function" | b"vbProcedure" | b"xlm" => unusable |= on,
                        _ => {}
                    }
                }
            }
            Ok(Event::Text(t)) => body.push_str(&t.unescape().ok()?),
            Ok(Event::Eof) => break,
            Err(_) => return None,
            _ => {}
        }
    }
    let name = name?;
    if name.starts_with("_xlnm.") || body.trim().is_empty() {
        return None;
    }
    Some(Raw { name, sheet, body: body.trim().to_string(), unusable })
}

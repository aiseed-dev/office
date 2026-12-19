//! The prefixes of newer functions in a file: `_xlfn.XLOOKUP`, `_xlfn._xlws.SORT`,
//! `_xlfn.LET(_xlpm.x,…)`.
//!
//! A file stores a function that Excel 2007 did not have under a prefixed name
//! ([MS-XLSX] 2.2.2 Formulas, "future-function"; ECMA-376 Part 1 18.17.7 says an
//! unknown name is read as a future function). Excel shows the plain name, and a
//! file without the prefix computes `#NAME?` in Excel.
//!
//! The model holds the plain name (`XLOOKUP`, `LET(x,5,x*2)`), as the formula bar
//! and Python show it. [`strip`] removes the prefixes when a file is read and
//! [`add`] puts them back when a file is written. Both leave text inside string
//! literals, quoted sheet names and table references alone, and both can run on
//! a text twice.
//!
//! The list of names is the one of GridCraft (`crates/xlsx/src/tables.rs`,
//! MIT OR Apache-2.0, Copyright (c) 2026 ArtCraft Team and the GridCraft
//! contributors; commit 11a5711, licence text in NOTICE.md), checked against the
//! list of [MS-XLSX] 2.2.2 and extended by the names that only [MS-XLSX] has.
//! `_xlws.` marks the two functions that exist only in worksheets (FILTER, SORT).
//!
//! Checked against Excel 16.0 build 20625 on 2026-11-25: Excel writes exactly these prefixes for every
//! name of this list that it was asked for (about 510 names tried, `tools/winvm_xlfn.py`), and none for
//! NETWORKDAYS.INTL, WORKDAY.INTL, ECMA.CEILING, ISO.CEILING and EUROCONVERT.

/// Functions that a file stores as `_xlfn.NAME`
const FUTURE_FUNCTIONS: &[&str] = &[
    "ACOT",
    "ACOTH",
    "AGGREGATE",
    "ARABIC",
    "ARRAYTOTEXT",
    "BASE",
    "BETA.DIST",
    "BETA.INV",
    "BINOM.DIST",
    "BINOM.DIST.RANGE",
    "BINOM.INV",
    "BITAND",
    "BITLSHIFT",
    "BITOR",
    "BITRSHIFT",
    "BITXOR",
    "BYCOL",
    "BYROW",
    "CEILING.MATH",
    "CEILING.PRECISE",
    "CHISQ.DIST",
    "CHISQ.DIST.RT",
    "CHISQ.INV",
    "CHISQ.INV.RT",
    "CHISQ.TEST",
    "CHOOSECOLS",
    "CHOOSEROWS",
    "COMBINA",
    "CONCAT",
    "CONFIDENCE.NORM",
    "CONFIDENCE.T",
    "COPILOT",
    "COT",
    "COTH",
    "COVARIANCE.P",
    "COVARIANCE.S",
    "CSC",
    "CSCH",
    "DAYS",
    "DECIMAL",
    "DETECTLANGUAGE",
    "DROP",
    "ENCODEURL",
    "ERF.PRECISE",
    "ERFC.PRECISE",
    "EXPAND",
    "EXPON.DIST",
    "F.DIST",
    "F.DIST.RT",
    "F.INV",
    "F.INV.RT",
    "F.TEST",
    "FIELDVALUE",
    "FILTERXML",
    "FLOOR.MATH",
    "FLOOR.PRECISE",
    "FORECAST.ETS",
    "FORECAST.ETS.CONFINT",
    "FORECAST.ETS.SEASONALITY",
    "FORECAST.ETS.STAT",
    "FORECAST.LINEAR",
    "FORMULATEXT",
    "GAMMA",
    "GAMMA.DIST",
    "GAMMA.INV",
    "GAMMALN.PRECISE",
    "GAUSS",
    "GROUPBY",
    "HSTACK",
    "HYPGEOM.DIST",
    "IFNA",
    "IFS",
    "IMAGE",
    "IMCOSH",
    "IMCOT",
    "IMCSC",
    "IMCSCH",
    "IMSEC",
    "IMSECH",
    "IMSINH",
    "IMTAN",
    "ISFORMULA",
    "ISOMITTED",
    "ISOWEEKNUM",
    "LAMBDA",
    "LET",
    "LOGNORM.DIST",
    "LOGNORM.INV",
    "LONGTEXT",
    "MAKEARRAY",
    "MAP",
    "MAXIFS",
    "MINIFS",
    "MODE.MULT",
    "MODE.SNGL",
    "MUNIT",
    "NEGBINOM.DIST",
    "NORM.DIST",
    "NORM.INV",
    "NORM.S.DIST",
    "NORM.S.INV",
    "NUMBERVALUE",
    "PDURATION",
    "PERCENTILE.EXC",
    "PERCENTILE.INC",
    "PERCENTOF",
    "PERCENTRANK.EXC",
    "PERCENTRANK.INC",
    "PERMUTATIONA",
    "PHI",
    "PIVOTBY",
    "POISSON.DIST",
    "PQSOURCE",
    "PYTHON_STR",
    "PYTHON_TYPE",
    "PYTHON_TYPENAME",
    "QUARTILE.EXC",
    "QUARTILE.INC",
    "QUERYSTRING",
    "RANDARRAY",
    "RANK.AVG",
    "RANK.EQ",
    "REDUCE",
    "REGEXEXTRACT",
    "REGEXREPLACE",
    "REGEXTEST",
    "RRI",
    "SCAN",
    "SEC",
    "SECH",
    "SEQUENCE",
    "SHEET",
    "SHEETS",
    "SINGLE",
    "SKEW.P",
    "SORTBY",
    "STDEV.P",
    "STDEV.S",
    "STOCKHISTORY",
    "SWITCH",
    "T.DIST",
    "T.DIST.2T",
    "T.DIST.RT",
    "T.INV",
    "T.INV.2T",
    "T.TEST",
    "TAKE",
    "TEXTAFTER",
    "TEXTBEFORE",
    "TEXTJOIN",
    "TEXTSPLIT",
    "TOCOL",
    "TOROW",
    "TRANSLATE",
    "TRIMRANGE",
    "UNICHAR",
    "UNICODE",
    "UNIQUE",
    "VALUETOTEXT",
    "VAR.P",
    "VAR.S",
    "VSTACK",
    "WEBSERVICE",
    "WEIBULL.DIST",
    "WRAPCOLS",
    "WRAPROWS",
    "XLOOKUP",
    "XMATCH",
    "XOR",
    "Z.TEST",
];

/// Functions that a file stores as `_xlfn._xlws.NAME`
const WORKSHEET_ONLY: &[&str] = &[
    "FILTER",
    "SORT",
];

/// Functions whose arguments (all but the last, or every second one for LET) are names
const PARAM_NAME_FUNCTIONS: &[&str] = &["LET", "LAMBDA"];

fn is_start(c: char) -> bool {
    c.is_alphabetic() || c == '_'
}

fn is_part(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '.'
}

/// The name to write for a function (`XLOOKUP` becomes `_xlfn.XLOOKUP`,
/// `SORT` becomes `_xlfn._xlws.SORT`), or `None` for a function every Excel knows
pub fn file_function_name(name: &str) -> Option<String> {
    let u = name.to_ascii_uppercase();
    if WORKSHEET_ONLY.contains(&u.as_str()) {
        return Some(format!("_xlfn._xlws.{u}"));
    }
    FUTURE_FUNCTIONS.contains(&u.as_str()).then(|| format!("_xlfn.{u}"))
}

/// A name without its prefix: `_xlfn._xlws.SORT`, `_xlfn.XLOOKUP`, `_xlws.SORT`,
/// `_xlpm.x` become `SORT`, `XLOOKUP`, `SORT`, `x`. Other names stay as they are
/// (`_xludf.` marks a user-defined function and stays).
pub fn strip_name(name: &str) -> &str {
    let mut s = name;
    loop {
        let low = s.get(..6).map(str::to_ascii_lowercase);
        let rest = match low.as_deref() {
            Some("_xlfn.") | Some("_xlws.") | Some("_xlpm.") => &s[6..],
            _ => return s,
        };
        if rest.is_empty() {
            return s;
        }
        s = rest;
    }
}

/// One piece of a formula text
enum Piece<'a> {
    /// A name (function, defined name, parameter), or a cell reference
    Name(&'a str),
    /// Anything else: operators, numbers, strings, quoted sheet names, table references
    Other(&'a str),
}

/// Cuts a formula into names and the rest. A string literal (`"…"`), a quoted
/// sheet name (`'…'`) and a table reference (`[…]`) are never cut into names.
fn pieces(f: &str) -> Vec<Piece<'_>> {
    let b: Vec<(usize, char)> = f.char_indices().collect();
    let at = |i: usize| b.get(i).map(|x| x.0).unwrap_or(f.len());
    let mut out = Vec::new();
    let mut i = 0;
    let mut other_from = 0;
    macro_rules! flush {
        ($to:expr) => {
            if other_from < $to {
                out.push(Piece::Other(&f[other_from..$to]));
            }
        };
    }
    while i < b.len() {
        let c = b[i].1;
        if c == '"' || c == '\'' {
            i += 1;
            while i < b.len() && b[i].1 != c {
                i += 1;
            }
            i += 1;
        } else if c == '[' {
            let mut depth = 0;
            while i < b.len() {
                match b[i].1 {
                    '[' => depth += 1,
                    ']' => {
                        depth -= 1;
                        if depth == 0 {
                            i += 1;
                            break;
                        }
                    }
                    _ => {}
                }
                i += 1;
            }
        } else if c.is_ascii_digit() {
            // 1E5, 1.5, 2nd: a number is never cut into a name
            while i < b.len() && (b[i].1.is_alphanumeric() || b[i].1 == '.') {
                i += 1;
            }
        } else if is_start(c) {
            let st = i;
            while i < b.len() && is_part(b[i].1) {
                i += 1;
            }
            flush!(at(st));
            out.push(Piece::Name(&f[at(st)..at(i)]));
            other_from = at(i);
        } else {
            i += 1;
        }
    }
    flush!(f.len());
    out
}

/// A formula as the model holds it: the prefixes `_xlfn.`, `_xlws.` and `_xlpm.` are gone
pub fn strip(f: &str) -> String {
    if !f.contains('_') {
        return f.to_string();
    }
    let mut out = String::with_capacity(f.len());
    for p in pieces(f) {
        match p {
            Piece::Name(n) => out.push_str(strip_name(n)),
            Piece::Other(s) => out.push_str(s),
        }
    }
    out
}

/// Whether some name in `f` could be a function that [`add`] gives a prefix to.
/// A `true` answer is not a promise; `false` means `add` would return `f` unchanged.
fn may_need_prefix(f: &str) -> bool {
    static NAMES: std::sync::OnceLock<std::collections::HashSet<&'static str>> = std::sync::OnceLock::new();
    let names = NAMES.get_or_init(|| FUTURE_FUNCTIONS.iter().chain(WORKSHEET_ONLY).copied().collect());
    let b = f.as_bytes();
    for (j, c) in b.iter().enumerate() {
        if *c != b'(' {
            continue;
        }
        let mut s = j;
        while s > 0 && (b[s - 1].is_ascii_alphanumeric() || b[s - 1] == b'_' || b[s - 1] == b'.') {
            s -= 1;
        }
        for st in s..j {
            if !(b[st].is_ascii_alphabetic() || b[st] == b'_') || j - st > 32 {
                continue;
            }
            let mut buf = [0u8; 32];
            for (k, x) in b[st..j].iter().enumerate() {
                buf[k] = x.to_ascii_uppercase();
            }
            if let Ok(u) = std::str::from_utf8(&buf[..j - st]) {
                if names.contains(u) {
                    return true;
                }
            }
        }
    }
    false
}

/// A formula as a file holds it: newer functions get `_xlfn.` (FILTER and SORT
/// `_xlfn._xlws.`), and the names of LET and LAMBDA get `_xlpm.`
pub fn add(f: &str) -> String {
    // Most formulas call no function that needs a prefix: tell that without cutting the text
    // into pieces. A name that gets a prefix is a whole name (letters, digits, `_` and `.`)
    // that stands right before a `(`, so it is a tail of the run of such characters before
    // the `(` and starts with a letter or `_`.
    if !may_need_prefix(f) {
        return f.to_string();
    }
    // A formula nested deeper than the formula parser allows is refused when it
    // is read. It is left as it is here, so that the nested calls of
    // `add_params` stay bounded.
    if paren_depth(f) > MAX_PAREN_DEPTH {
        return f.to_string();
    }
    let named = add_params(f);
    let ps = pieces(&named);
    let mut out = String::with_capacity(named.len() + 16);
    for (k, p) in ps.iter().enumerate() {
        match p {
            Piece::Name(n) => {
                let called = matches!(ps.get(k + 1), Some(Piece::Other(s)) if s.starts_with('('));
                match called.then(|| file_function_name(n)).flatten() {
                    Some(w) => out.push_str(&w),
                    None => out.push_str(n),
                }
            }
            Piece::Other(s) => out.push_str(s),
        }
    }
    out
}

/// The end (index of the matching `)`) of the call whose text starts after its `(`
fn call_end(s: &str) -> Option<usize> {
    let mut depth = 1;
    let mut quote: Option<char> = None;
    for (i, c) in s.char_indices() {
        match quote {
            Some(q) => {
                if c == q {
                    quote = None;
                }
            }
            None => match c {
                '"' | '\'' => quote = Some(c),
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(i);
                    }
                }
                _ => {}
            },
        }
    }
    None
}

/// The arguments of a call at the top level, as byte ranges of `s`
fn split_args(s: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut depth = 0;
    let mut quote: Option<char> = None;
    let mut from = 0;
    for (i, c) in s.char_indices() {
        match quote {
            Some(q) => {
                if c == q {
                    quote = None;
                }
            }
            None => match c {
                '"' | '\'' => quote = Some(c),
                '(' | '{' | '[' => depth += 1,
                ')' | '}' | ']' => depth -= 1,
                ',' if depth == 0 => {
                    out.push((from, i));
                    from = i + 1;
                }
                _ => {}
            },
        }
    }
    out.push((from, s.len()));
    out
}

/// The deepest nesting of `(` in a formula, not counting quoted text
fn paren_depth(f: &str) -> usize {
    let (mut depth, mut deepest) = (0usize, 0usize);
    let mut quote: Option<char> = None;
    for c in f.chars() {
        match quote {
            Some(q) => {
                if c == q {
                    quote = None;
                }
            }
            None => match c {
                '"' | '\'' => quote = Some(c),
                '(' => {
                    depth += 1;
                    deepest = deepest.max(depth);
                }
                ')' => depth = depth.saturating_sub(1),
                _ => {}
            },
        }
    }
    deepest
}

/// The same limit as the formula parser (`MAX_FORMULA_DEPTH` in `calc::parse`)
const MAX_PAREN_DEPTH: usize = 256;

/// `LET(x,5,x*2)` becomes `LET(_xlpm.x,5,_xlpm.x*2)`, and the same for LAMBDA
///
/// A call inside the arguments is handled by a call of this function. `add`
/// has already checked that the parentheses are not nested too deep.
fn add_params(f: &str) -> String {
    let upper = f.to_ascii_uppercase();
    if !PARAM_NAME_FUNCTIONS.iter().any(|n| upper.contains(&format!("{n}("))) {
        return f.to_string();
    }
    let ps = pieces(f);
    let mut out = String::with_capacity(f.len() + 16);
    let mut k = 0;
    while k < ps.len() {
        let (n, next) = match (&ps[k], ps.get(k + 1)) {
            (Piece::Name(n), Some(Piece::Other(s))) if s.starts_with('(') => (*n, *s),
            (Piece::Name(n), _) => {
                out.push_str(n);
                k += 1;
                continue;
            }
            (Piece::Other(s), _) => {
                out.push_str(s);
                k += 1;
                continue;
            }
        };
        let un = n.to_ascii_uppercase();
        let is_let = un == "LET";
        if !(is_let || un == "LAMBDA") {
            out.push_str(n);
            k += 1;
            continue;
        }
        // `next` starts with the `(`; the text after it holds the arguments
        let rest_start = n.len() + 1;
        let _ = next;
        // Rebuild the text from this name to the end and find the call there
        let tail: String = ps[k..]
            .iter()
            .map(|p| match p {
                Piece::Name(s) | Piece::Other(s) => *s,
            })
            .collect();
        let inner_all = &tail[rest_start..];
        let Some(end) = call_end(inner_all) else {
            out.push_str(n);
            k += 1;
            continue;
        };
        let inner = &inner_all[..end];
        let args = split_args(inner);
        let last = args.len().saturating_sub(1);
        let mut names: Vec<String> = Vec::new();
        for (j, (a, z)) in args.iter().enumerate() {
            let is_param = if is_let { j % 2 == 0 && j < last } else { j < last };
            let t = inner[*a..*z].trim();
            if is_param && !t.is_empty() && t.chars().next().is_some_and(is_start) && t.chars().all(is_part) && !t.starts_with('_') {
                names.push(t.to_string());
            }
        }
        // Rewrite the arguments: every use of a parameter name gets the prefix
        let mut body = String::new();
        let ips = pieces(inner);
        for (m, p) in ips.iter().enumerate() {
            match p {
                Piece::Name(s) => {
                    let called = matches!(ips.get(m + 1), Some(Piece::Other(o)) if o.starts_with('('));
                    if !called && names.iter().any(|x| x.eq_ignore_ascii_case(s)) {
                        body.push_str("_xlpm.");
                    }
                    body.push_str(s);
                }
                Piece::Other(s) => body.push_str(s),
            }
        }
        // Calls inside the arguments (a nested LET) are handled on their own
        out.push_str(n);
        out.push('(');
        out.push_str(&add_params(&body));
        out.push(')');
        // Skip the pieces that the call covered
        let consumed = rest_start + end + 1;
        let mut got = 0;
        while k < ps.len() && got < consumed {
            let len = match &ps[k] {
                Piece::Name(s) | Piece::Other(s) => s.len(),
            };
            if got + len > consumed {
                // The call ends inside this piece: write what follows it
                let s = match &ps[k] {
                    Piece::Name(s) | Piece::Other(s) => *s,
                };
                out.push_str(&s[consumed - got..]);
                k += 1;
                break;
            }
            got += len;
            k += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefixes_come_off() {
        assert_eq!(strip("_xlfn.XLOOKUP(2,A1:A2,B1:B2)"), "XLOOKUP(2,A1:A2,B1:B2)");
        assert_eq!(strip("SUM(_xlfn._xlws.SORT(A1:A2,1,-1))"), "SUM(SORT(A1:A2,1,-1))");
        assert_eq!(strip("_xlfn.LET(_xlpm.x,5,_xlpm.x*2)"), "LET(x,5,x*2)");
        assert_eq!(strip("\"_xlfn.A\"&_xlfn.CONCAT(\"_xlfn.\")"), "\"_xlfn.A\"&CONCAT(\"_xlfn.\")");
        assert_eq!(strip("_xludf.MYFUNC(1)"), "_xludf.MYFUNC(1)");
        assert_eq!(strip("'_xlfn.x'!A1"), "'_xlfn.x'!A1");
    }

    #[test]
    fn prefixes_go_on() {
        assert_eq!(add("XLOOKUP(2,A1:A2,B1:B2)"), "_xlfn.XLOOKUP(2,A1:A2,B1:B2)");
        assert_eq!(add("sum(sort(A1:A2,1,-1))"), "sum(_xlfn._xlws.SORT(A1:A2,1,-1))");
        assert_eq!(add("T.TEST(A1:A3,B1:B3,2,1)+STDEV.S(A1:A3)"), "_xlfn.T.TEST(A1:A3,B1:B3,2,1)+_xlfn.STDEV.S(A1:A3)");
        assert_eq!(add("SUM(1)+IFERROR(1,2)+NETWORKDAYS.INTL(A1,B1)"), "SUM(1)+IFERROR(1,2)+NETWORKDAYS.INTL(A1,B1)");
        assert_eq!(add("\"XLOOKUP(\"&Sheet1!A1"), "\"XLOOKUP(\"&Sheet1!A1");
        assert_eq!(add("Table1[XOR(1)]"), "Table1[XOR(1)]");
    }

    #[test]
    fn let_and_lambda_names_get_the_parameter_prefix() {
        assert_eq!(add("LET(x,5,x*2)"), "_xlfn.LET(_xlpm.x,5,_xlpm.x*2)");
        assert_eq!(
            add("LET(a,1,b,a+1,SUM(a,b))"),
            "_xlfn.LET(_xlpm.a,1,_xlpm.b,_xlpm.a+1,SUM(_xlpm.a,_xlpm.b))"
        );
        assert_eq!(add("LET(x,1,LET(y,x,y+x))+1"), "_xlfn.LET(_xlpm.x,1,_xlfn.LET(_xlpm.y,_xlpm.x,_xlpm.y+_xlpm.x))+1");
        assert_eq!(add("MAP(A1:A3,LAMBDA(v,v*2))"), "MAP(A1:A3,_xlfn.LAMBDA(_xlpm.v,_xlpm.v*2))".replacen("MAP", "_xlfn.MAP", 1));
        assert_eq!(add("SUM(1)"), "SUM(1)");
    }

    #[test]
    fn both_directions_can_run_twice() {
        for f in ["XLOOKUP(2,A1:A2,B1:B2)", "LET(x,5,x*2)", "SUM(SORT(A1:A2))", "A1+B2"] {
            assert_eq!(add(&add(f)), add(f));
            assert_eq!(strip(&strip(&add(f))), f);
        }
    }
}

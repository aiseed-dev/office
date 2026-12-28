//! OpenFormula (ODF 1.2 Part 2) to the A1 form the engine calculates.
//!
//! An ods keeps a formula as `of:=SUM([.A1:.B2];[Sheet2.C3])`: references in
//! square brackets with the sheet before a dot, `;` between arguments, and
//! `|` between the rows of an inline array. The engine keeps formulas the way
//! an xlsx does, without the leading `=`: `SUM(A1:B2,Sheet2!C3)`.
//!
//! Some functions have another name in an ods than in Excel: a vendor prefix
//! (`COM.MICROSOFT.TEXTJOIN`, `LEGACY.CHIDIST`) or a word of its own (`FDIST` is
//! the F.DIST of Excel). [`PREFIXED`] and [`RENAMED`] are the names LibreOffice
//! 26.8 writes when it saves a workbook with every function as an ods; without
//! them it shows #NAME?. Other prefixed names are left as they are, so the engine
//! says #NAME? for them instead of calculating something else.

/// Functions written as `COM.MICROSOFT.<name>`
const PREFIXED: &[&str] = &[
    "AGGREGATE", "BETA.DIST", "BETA.INV", "BINOM.DIST", "BINOM.INV", "CEILING", "CEILING.MATH",
    "CEILING.PRECISE", "CHISQ.DIST", "CHISQ.DIST.RT", "CHISQ.INV", "CHISQ.INV.RT", "CHISQ.TEST", "CONCAT",
    "CONFIDENCE.NORM", "CONFIDENCE.T", "COVARIANCE.P", "COVARIANCE.S", "DROP", "ERF.PRECISE", "ERFC.PRECISE",
    "EXPON.DIST", "F.DIST.RT", "F.INV.RT", "F.TEST", "FILTER", "FLOOR", "FLOOR.MATH", "FLOOR.PRECISE",
    "FORECAST.ETS", "FORECAST.ETS.CONFINT", "FORECAST.ETS.SEASONALITY", "FORECAST.ETS.STAT",
    "FORECAST.LINEAR", "GAMMA.DIST", "GAMMA.INV", "GAMMALN.PRECISE", "HSTACK", "HYPGEOM.DIST", "IFS",
    "ISO.CEILING", "LET", "LOGNORM.DIST", "LOGNORM.INV", "MAXIFS", "MINIFS", "MODE.MULT", "MODE.SNGL",
    "NEGBINOM.DIST", "NETWORKDAYS.INTL", "NORM.DIST", "NORM.INV", "NORM.S.DIST", "NORM.S.INV",
    "PERCENTILE.EXC", "PERCENTILE.INC", "PERCENTRANK.EXC", "PERCENTRANK.INC", "POISSON.DIST", "QUARTILE.EXC",
    "QUARTILE.INC", "RANDARRAY", "RANK.AVG", "RANK.EQ", "SEQUENCE", "SORT", "SORTBY", "STDEV.P", "STDEV.S",
    "SWITCH", "T.DIST", "T.DIST.2T", "T.DIST.RT", "T.INV", "T.INV.2T", "T.TEST", "TAKE", "TEXTAFTER",
    "TEXTBEFORE", "TEXTJOIN", "TEXTSPLIT", "TOCOL", "TOROW", "UNIQUE", "VAR.P", "VAR.S", "VSTACK",
    "WEIBULL.DIST", "WORKDAY.INTL", "XLOOKUP", "XMATCH", "Z.TEST",
];

/// (Excel, ods) for the functions with another name in an ods
const RENAMED: &[(&str, &str)] = &[
    ("BINOM.DIST.RANGE", "B"),
    ("CHIDIST", "LEGACY.CHIDIST"),
    ("CHIINV", "LEGACY.CHIINV"),
    ("CHITEST", "LEGACY.CHITEST"),
    ("DBCS", "JIS"),
    ("F.DIST", "FDIST"),
    ("F.INV", "FINV"),
    ("FDIST", "LEGACY.FDIST"),
    ("FINV", "LEGACY.FINV"),
    ("FORMULATEXT", "FORMULA"),
    ("NORMSDIST", "LEGACY.NORMSDIST"),
    ("NORMSINV", "LEGACY.NORMSINV"),
    ("SKEW.P", "SKEWP"),
    ("TDIST", "LEGACY.TDIST"),
];

/// (ods, Excel) for the names that are only read. CEILING and FLOOR of an ods round a negative
/// number as CEILING.MATH and FLOOR.MATH do; the CEILING of Excel is `COM.MICROSOFT.CEILING`
const READ_AS: &[(&str, &str)] =
    &[("CEILING", "CEILING.MATH"), ("FLOOR", "FLOOR.MATH"), ("CHISQDIST", "CHISQ.DIST"), ("CHISQINV", "CHISQ.INV")];

/// The function of an ods that takes "cumulative" as a fourth argument under its old name
const WITH_CUMULATIVE: (&str, usize, &str) = ("LOGNORMDIST", 4, "LOGNORM.DIST");

/// The functions of an ods whose last argument, "cumulative", may be left out (TRUE), and the
/// number of arguments then. In Excel the argument is required
const CUMULATIVE: &[(&str, usize)] = &[("FDIST", 3), ("CHISQDIST", 2)];

/// Turn an ods `table:formula` into an engine formula (no leading `=`).
/// None when the text is not a formula this reader understands (an unknown
/// namespace such as `ooow:`), so the caller keeps the cached value only
pub fn to_a1(src: &str) -> Option<String> {
    let body = strip_namespace(src)?;
    let body = body.strip_prefix('=').unwrap_or(body);
    let mut out = String::with_capacity(body.len());
    let chars: Vec<char> = body.chars().collect();
    let mut i = 0;
    // Depth of `{…}`: inside an inline array `;` separates columns and `|` rows
    let mut brace = 0usize;
    // The open brackets: the number of arguments so far, and how many leave "cumulative" out
    let mut open: Vec<(usize, Option<usize>)> = Vec::new();
    let mut pending = None;
    // Where the name of each open call begins, when it depends on the number of arguments
    let mut starts: Vec<Option<usize>> = Vec::new();
    let mut start = None;
    while i < chars.len() {
        let c = chars[i];
        match c {
            '"' => {
                // A string literal; `""` is a quote inside it
                out.push('"');
                i += 1;
                while i < chars.len() {
                    out.push(chars[i]);
                    if chars[i] == '"' {
                        if chars.get(i + 1) == Some(&'"') {
                            out.push('"');
                            i += 2;
                            continue;
                        }
                        break;
                    }
                    i += 1;
                }
                i += 1;
            }
            '[' => {
                let start = i + 1;
                let mut j = start;
                let mut quoted = false;
                while j < chars.len() {
                    match chars[j] {
                        '\'' => quoted = !quoted,
                        ']' if !quoted => break,
                        _ => {}
                    }
                    j += 1;
                }
                let inner: String = chars[start..j.min(chars.len())].iter().collect();
                out.push_str(&reference(&inner));
                i = j + 1;
            }
            // An error value (`#REF!`, `#DIV/0!`): its `!` is not the intersection
            '#' => {
                let name = chars[i + 1..].iter().take_while(|c| c.is_ascii_uppercase() || matches!(c, '0'..='9' | '/')).count();
                let end = i + 1 + name + usize::from(name > 0 && chars.get(i + 1 + name) == Some(&'!'));
                out.extend(&chars[i..end]);
                i = end;
            }
            '{' => {
                brace += 1;
                out.push('{');
                i += 1;
            }
            '}' => {
                brace = brace.saturating_sub(1);
                out.push('}');
                i += 1;
            }
            ';' => {
                out.push(',');
                if let (Some(o), 0) = (open.last_mut(), brace) {
                    o.0 += 1;
                }
                i += 1;
            }
            '(' => {
                open.push((1, pending.take()));
                starts.push(start.take());
                out.push('(');
                i += 1;
            }
            ')' => {
                let mut counted = 0;
                if let Some((n, short)) = open.pop() {
                    if Some(n) == short {
                        out.push_str(",TRUE");
                    }
                    counted = n;
                }
                if let Some(Some(at)) = starts.pop() {
                    let (old, count, new) = WITH_CUMULATIVE;
                    if counted == count {
                        out.replace_range(at..at + old.len(), new);
                    }
                }
                out.push(')');
                i += 1;
            }
            // The union and the intersection of references
            '~' => {
                out.push(',');
                i += 1;
            }
            '!' => {
                out.push(' ');
                i += 1;
            }
            '|' if brace > 0 => {
                out.push(';');
                i += 1;
            }
            _ if c.is_ascii_alphabetic() || c == '_' => {
                // A name: a function, a defined name or TRUE/FALSE
                let mut j = i;
                while j < chars.len() && (chars[j].is_alphanumeric() || matches!(chars[j], '_' | '.')) {
                    j += 1;
                }
                let name: String = chars[i..j].iter().collect();
                // Only a call has another name: `B` alone is a defined name
                if chars.get(j) == Some(&'(') {
                    out.push_str(function_name(&name));
                    start = (name == WITH_CUMULATIVE.0).then(|| out.len() - name.len());
                    pending = CUMULATIVE.iter().find(|(f, _)| *f == name).map(|(_, n)| *n);
                } else {
                    out.push_str(&name);
                }
                i = j;
            }
            _ => {
                out.push(c);
                i += 1;
            }
        }
    }
    Some(out)
}

/// `of:=…` and a bare `=…` are OpenFormula. `msoxl:=…` is Excel's own syntax
/// in an ods; its A1 references are already what the engine reads
fn strip_namespace(src: &str) -> Option<&str> {
    let s = src.trim_start();
    if s.starts_with('=') {
        return Some(s);
    }
    let (ns, rest) = s.split_once(':')?;
    match ns {
        "of" | "msoxl" => Some(rest),
        _ => None,
    }
}

fn function_name(name: &str) -> &str {
    if let Some(n) = name.strip_prefix("COM.MICROSOFT.") {
        return n;
    }
    if name == "JIS" {
        return name;
    }
    RENAMED
        .iter()
        .find(|(_, of)| *of == name)
        .map(|(x, _)| *x)
        .or_else(|| READ_AS.iter().find(|(of, _)| *of == name).map(|(_, x)| *x))
        .unwrap_or(name)
}

fn ods_name(name: &str) -> String {
    if PREFIXED.contains(&name) {
        return format!("COM.MICROSOFT.{name}");
    }
    RENAMED.iter().find(|(x, _)| *x == name).map_or(name, |(_, of)| *of).to_string()
}

/// The inside of `[…]`: one cell `.A1`, a range `.A1:.B2`, with an optional
/// sheet (`Sheet2.A1`, `$'My sheet'.A1`). A range across sheets
/// (`Sheet1.A1:Sheet3.A1`) becomes the 3-D form `Sheet1:Sheet3!A1`
fn reference(inner: &str) -> String {
    let parts = split_top(inner, ':');
    let parsed: Vec<(Option<String>, String)> = parts.iter().map(|p| one(p)).collect();
    match parsed.as_slice() {
        [(sheet, cell)] => with_sheet(sheet.as_deref(), cell),
        [(s1, c1), (s2, c2)] => match (s1, s2) {
            (Some(a), Some(b)) if a != b && c1 == c2 => {
                format!("{}:{}!{}", quote(a), quote(b), c1)
            }
            (Some(a), Some(b)) if a != b => {
                // Different cells on different sheets has no A1 spelling;
                // keep the first sheet so the formula still parses
                format!("{}!{}:{}", quote(a), c1, c2)
            }
            _ => with_sheet(s1.as_deref().or(s2.as_deref()), &format!("{c1}:{c2}")),
        },
        _ => inner.to_string(),
    }
}

fn with_sheet(sheet: Option<&str>, cell: &str) -> String {
    match sheet {
        Some(s) => format!("{}!{}", quote(s), cell),
        None => cell.to_string(),
    }
}

/// One side of a reference: (sheet, cell). The sheet is empty before a
/// leading dot (`.A1` is on the formula's own sheet)
fn one(p: &str) -> (Option<String>, String) {
    let p = p.trim();
    // The last dot outside quotes separates the sheet from the cell
    let mut quoted = false;
    let mut dot = None;
    for (i, ch) in p.char_indices() {
        match ch {
            '\'' => quoted = !quoted,
            '.' if !quoted => dot = Some(i),
            _ => {}
        }
    }
    let Some(d) = dot else { return (None, p.to_string()) };
    let sheet = p[..d].trim_start_matches('$');
    let cell = p[d + 1..].to_string();
    if sheet.is_empty() {
        return (None, cell);
    }
    let sheet = match sheet.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')) {
        Some(q) => q.replace("''", "'"),
        None => sheet.to_string(),
    };
    (Some(sheet), cell)
}

fn split_top(s: &str, sep: char) -> Vec<&str> {
    let mut out = Vec::new();
    let mut quoted = false;
    let mut last = 0;
    for (i, ch) in s.char_indices() {
        match ch {
            '\'' => quoted = !quoted,
            c if c == sep && !quoted => {
                out.push(&s[last..i]);
                last = i + c.len_utf8();
            }
            _ => {}
        }
    }
    out.push(&s[last..]);
    out
}

/// A sheet name needs quotes when it is not one plain word. Japanese names
/// such as `4月` are written bare, as Excel writes them
fn quote(name: &str) -> String {
    let plain = !name.is_empty()
        && name.chars().all(|c| c.is_alphanumeric() || c == '_')
        && !name.chars().next().is_some_and(|c| c.is_ascii_digit());
    let plain_ja = !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_') && !name.is_ascii();
    if plain || plain_ja {
        name.to_string()
    } else {
        format!("'{}'", name.replace('\'', "''"))
    }
}

/// The inverse of [`to_a1`]: an engine formula (no leading `=`) as an ods
/// `table:formula` (`of:=SUM([.A1:.B2];[Sheet2.C3])`).
///
/// References are found the way the engine writes them: an optional sheet
/// (`Sheet2!`, `'My sheet'!`, `Apr:Jun!`), then a cell (`$A$1`), a column
/// range (`A:C`) or a row range (`1:3`) after a sheet. A name followed by `(`
/// is a function, and anything else that is not a reference stays a name
pub fn to_of(a1: &str) -> String {
    let ch: Vec<char> = a1.chars().collect();
    let mut out = String::from("of:=");
    let mut i = 0;
    let mut brace = 0usize;
    // For each open bracket whether it holds the arguments of a function
    let mut calls: Vec<bool> = Vec::new();
    while i < ch.len() {
        let c = ch[i];
        if c == '"' {
            let j = string_end(&ch, i);
            out.extend(&ch[i..j]);
            i = j;
            continue;
        }
        match c {
            '{' => {
                brace += 1;
                out.push('{');
                i += 1;
                continue;
            }
            '}' => {
                brace = brace.saturating_sub(1);
                out.push('}');
                i += 1;
                continue;
            }
            '(' => {
                calls.push(i > 0 && (is_word(ch[i - 1]) || ch[i - 1] == '.'));
                out.push('(');
                i += 1;
                continue;
            }
            ')' => {
                calls.pop();
                out.push(')');
                i += 1;
                continue;
            }
            // In brackets of its own a comma joins references: `SUM((A1:A2,B1:B2))`
            ',' if brace == 0 && calls.last() == Some(&false) => {
                out.push('~');
                i += 1;
                continue;
            }
            // A space between two references is their intersection
            ' ' if i > 0 && (is_word(ch[i - 1]) || ch[i - 1] == ')') => {
                let next = ch[i..].iter().find(|c| **c != ' ').copied().unwrap_or(' ');
                out.push(if is_word(next) || matches!(next, '$' | '\'') { '!' } else { ' ' });
                i += 1;
                while ch.get(i) == Some(&' ') {
                    i += 1;
                }
                continue;
            }
            ',' => {
                out.push(';');
                i += 1;
                continue;
            }
            ';' if brace > 0 => {
                out.push('|');
                i += 1;
                continue;
            }
            _ => {}
        }
        // A quoted sheet name: 'My sheet'!A1
        if c == '\'' {
            let mut j = i + 1;
            while j < ch.len() {
                if ch[j] == '\'' {
                    if ch.get(j + 1) == Some(&'\'') {
                        j += 2;
                        continue;
                    }
                    break;
                }
                j += 1;
            }
            let name: String = ch[i + 1..j.min(ch.len())].iter().collect::<String>().replace("''", "'");
            if ch.get(j + 1) == Some(&'!') {
                if let Some((r, k)) = after_sheet(&ch, j + 2, &[name]) {
                    out.push_str(&r);
                    i = k;
                    continue;
                }
            }
            out.extend(&ch[i..(j + 1).min(ch.len())]);
            i = j + 1;
            continue;
        }
        if is_word(c) || c == '$' {
            let mut j = i;
            while j < ch.len() && (is_word(ch[j]) || ch[j] == '$' || ch[j] == '.') {
                j += 1;
            }
            let word: String = ch[i..j].iter().collect();
            // A sheet, or a 3-D pair of sheets: Apr!A1, Apr:Jun!A1
            if ch.get(j) == Some(&'!') {
                if let Some((r, k)) = after_sheet(&ch, j + 1, std::slice::from_ref(&word)) {
                    out.push_str(&r);
                    i = k;
                    continue;
                }
            }
            if ch.get(j) == Some(&':') {
                let mut k = j + 1;
                while k < ch.len() && (is_word(ch[k]) || ch[k] == '$') {
                    k += 1;
                }
                let second: String = ch[j + 1..k].iter().collect();
                if ch.get(k) == Some(&'!') && !second.is_empty() {
                    if let Some((r, m)) = after_sheet(&ch, k + 1, &[word.clone(), second.clone()]) {
                        out.push_str(&r);
                        i = m;
                        continue;
                    }
                }
                if let Some(r) = range(&word, &second, None) {
                    out.push_str(&r);
                    i = k;
                    continue;
                }
            }
            if ch.get(j) != Some(&'(') && is_cell(&word) {
                out.push_str(&format!("[.{word}]"));
            } else if ch.get(j) == Some(&'(') {
                out.push_str(&ods_name(&word));
            } else {
                out.push_str(&word);
            }
            i = j;
            continue;
        }
        out.push(c);
        i += 1;
    }
    out
}

fn string_end(ch: &[char], start: usize) -> usize {
    let mut j = start + 1;
    while j < ch.len() {
        if ch[j] == '"' {
            if ch.get(j + 1) == Some(&'"') {
                j += 2;
                continue;
            }
            return j + 1;
        }
        j += 1;
    }
    ch.len()
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// After `Sheet!`: a cell or a range on that sheet (or between two sheets)
fn after_sheet(ch: &[char], at: usize, sheets: &[String]) -> Option<(String, usize)> {
    let mut k = at;
    while k < ch.len() && (is_word(ch[k]) || ch[k] == '$') {
        k += 1;
    }
    let first: String = ch[at..k].iter().collect();
    if ch.get(k) == Some(&':') {
        let mut m = k + 1;
        while m < ch.len() && (is_word(ch[m]) || ch[m] == '$') {
            m += 1;
        }
        let second: String = ch[k + 1..m].iter().collect();
        if let Some(r) = range(&first, &second, Some(&sheets[0])) {
            return Some((r, m));
        }
    }
    if !is_cell(&first) {
        return None;
    }
    let s1 = of_sheet(&sheets[0]);
    Some(match sheets.get(1) {
        Some(s2) => (format!("[{s1}.{first}:{}.{first}]", of_sheet(s2)), k),
        None => (format!("[{s1}.{first}]"), k),
    })
}

/// `A1:B2`, `A:C` or `1:3`
fn range(a: &str, b: &str, sheet: Option<&str>) -> Option<String> {
    let cells = is_cell(a) && is_cell(b);
    let cols = is_col(a) && is_col(b);
    let rows = is_row(a) && is_row(b);
    if !(cells || cols || rows) {
        return None;
    }
    let s = sheet.map(of_sheet).unwrap_or_default();
    Some(format!("[{s}.{a}:{s}.{b}]"))
}

fn of_sheet(name: &str) -> String {
    let plain = name.chars().all(|c| c.is_alphanumeric() || c == '_');
    if plain {
        format!("${name}")
    } else {
        format!("$'{}'", name.replace('\'', "''"))
    }
}

/// `A1`, `$A$1`, `XFD1048576`: letters then digits, inside the sheet
fn is_cell(w: &str) -> bool {
    let w = w.replace('$', "");
    let split = w.find(|c: char| c.is_ascii_digit());
    let Some(split) = split else { return false };
    let (letters, digits) = w.split_at(split);
    !letters.is_empty()
        && letters.len() <= 3
        && letters.chars().all(|c| c.is_ascii_uppercase())
        && digits.chars().all(|c| c.is_ascii_digit())
        && col_number(letters) <= 16384
        && digits.parse::<u32>().is_ok_and(|r| (1..=1_048_576).contains(&r))
}

fn is_col(w: &str) -> bool {
    let w = w.trim_start_matches('$');
    !w.is_empty() && w.len() <= 3 && w.chars().all(|c| c.is_ascii_uppercase()) && col_number(w) <= 16384
}

fn is_row(w: &str) -> bool {
    let w = w.trim_start_matches('$');
    !w.is_empty() && w.chars().all(|c| c.is_ascii_digit())
}

fn col_number(letters: &str) -> u32 {
    letters.chars().fold(0, |n, c| n * 26 + (c as u32 - 'A' as u32 + 1))
}

#[cfg(test)]
mod tests {
    use super::{to_a1, to_of};

    /// The names LibreOffice 26.8 reads and writes
    #[test]
    fn functions_have_their_ods_names() {
        for (a1, of) in [
            ("STDEV.S(A1:A5)", "of:=COM.MICROSOFT.STDEV.S([.A1:.A5])"),
            ("XLOOKUP(2,A1:A5,B1:B5)", "of:=COM.MICROSOFT.XLOOKUP(2;[.A1:.A5];[.B1:.B5])"),
            ("CEILING(-2.5,-2)", "of:=COM.MICROSOFT.CEILING(-2.5;-2)"),
            ("CHIDIST(1,2)+F.DIST(1,2,3,TRUE)", "of:=LEGACY.CHIDIST(1;2)+FDIST(1;2;3;TRUE)"),
            ("FDIST(1,2,3)", "of:=LEGACY.FDIST(1;2;3)"),
            ("SUM(1:3)+SUM($2:$4)", "of:=SUM([.1:.3])+SUM([.$2:.$4])"),
            ("SUM((A1:A2,B4:B5))", "of:=SUM(([.A1:.A2]~[.B4:.B5]))"),
            ("SUM(A1:D5 C2:D3)", "of:=SUM([.A1:.D5]![.C2:.D3])"),
            ("SUM(A1, B1) + 2", "of:=SUM([.A1]; [.B1]) + 2"),
            ("(A1+B1)*IF(C1>1,2,3)", "of:=([.A1]+[.B1])*IF([.C1]>1;2;3)"),
        ] {
            assert_eq!(to_of(a1), of);
            assert_eq!(to_a1(of).as_deref(), Some(a1));
        }
        // Read only: rounding of negative numbers, and "cumulative" left out
        assert_eq!(to_a1("of:=CEILING([.A1];2)").as_deref(), Some("CEILING.MATH(A1,2)"));
        assert_eq!(to_a1("of:=FDIST([.A1];MAX(1;2);3)").as_deref(), Some("F.DIST(A1,MAX(1,2),3,TRUE)"));
        assert_eq!(to_a1("of:=LOGNORMDIST(1;MAX(0;1);1;0)").as_deref(), Some("LOGNORM.DIST(1,MAX(0,1),1,0)"));
        assert_eq!(to_a1("of:=LOGNORMDIST(1;0;1)").as_deref(), Some("LOGNORMDIST(1,0,1)"));
        assert_eq!(to_a1("of:=B*2").as_deref(), Some("B*2"));
    }

    #[test]
    fn cells_and_ranges_on_the_same_sheet() {
        assert_eq!(to_a1("of:=[.F18]").as_deref(), Some("F18"));
        assert_eq!(to_a1("of:=SUM([.B11:.B17])").as_deref(), Some("SUM(B11:B17)"));
        assert_eq!(to_a1("of:=[.$A$1]*2").as_deref(), Some("$A$1*2"));
    }

    #[test]
    fn arguments_are_separated_by_commas_but_strings_are_kept() {
        assert_eq!(
            to_a1(r#"of:=IF([.C3]>0;"a;b";1)"#).as_deref(),
            Some(r#"IF(C3>0,"a;b",1)"#)
        );
        assert_eq!(to_a1(r#"of:="say ""hi"";""#).as_deref(), Some(r#""say ""hi"";""#));
    }

    #[test]
    fn other_sheets_and_quoted_names() {
        assert_eq!(to_a1("of:=[Sheet2.C3]").as_deref(), Some("Sheet2!C3"));
        assert_eq!(to_a1("of:=[$Sheet2.$C$3]").as_deref(), Some("Sheet2!$C$3"));
        assert_eq!(to_a1("of:=SUM(['4月 実績'.B1:.B5])").as_deref(), Some("SUM('4月 実績'!B1:B5)"));
        assert_eq!(to_a1("of:=[4月.B2]").as_deref(), Some("4月!B2"));
        assert_eq!(to_a1("of:=['it''s'.A1]").as_deref(), Some("'it''s'!A1"));
    }

    #[test]
    fn a_range_across_sheets_becomes_three_d() {
        assert_eq!(to_a1("of:=SUM([Apr.B2:Jun.B2])").as_deref(), Some("SUM(Apr:Jun!B2)"));
    }

    #[test]
    fn inline_arrays_swap_their_separators() {
        assert_eq!(to_a1("of:={1;2|3;4}").as_deref(), Some("{1,2;3,4}"));
    }

    #[test]
    fn excel_prefixes_are_dropped_and_unknown_namespaces_refused() {
        assert_eq!(
            to_a1("of:=COM.MICROSOFT.TEXTJOIN(\",\";1;[.A1:.A3])").as_deref(),
            Some("TEXTJOIN(\",\",1,A1:A3)")
        );
        assert_eq!(to_a1("ooow:=1+1"), None);
    }
    #[test]
    fn engine_formulas_become_openformula_and_back() {
        for f in [
            "F18",
            "SUM(B11:B17)",
            "$A$1*2",
            r#"IF(C3>0,"a;b",1)"#,
            "Sheet2!C3",
            "SUM('4月 実績'!B1:B5)",
            "4月!B2",
            "SUM(Apr:Jun!B2)",
            "{1,2;3,4}",
            "VLOOKUP(3,A1:B5,2,FALSE)",
            "LOG10(A1)+TAX2024",
            "SUM(A:A)",
            "COUNTIF(Sheet2!A1:A9,\">0\")",
        ] {
            let of = super::to_of(f);
            assert_eq!(to_a1(&of).as_deref(), Some(f), "{f} -> {of}");
        }
        assert_eq!(super::to_of("SUM(B11:B17)"), "of:=SUM([.B11:.B17])");
        assert_eq!(super::to_of("Sheet2!C3"), "of:=[$Sheet2.C3]");
    }
}

//! The text of `=df(...)`: a lexer and a parser for the Python polars syntax.
//!
//! The right-hand side of a definition is written the way polars is written
//! in Python (`売上[単価] * 売上[数量]`, `pl.when(...).then(...)`,
//! `売上[金額].cum_sum()`). This file only reads the text into a tree; it does
//! not need polars, so a build without polars still tells what is wrong with a
//! definition. The computation is in `df_eval.rs`.
//!
//! It does not use the Excel lexer (`parse::lex`): polars syntax (strings in
//! `'...'`, `.method()`, `//`, `**`, `==`) does not lex there.

/// The left side of a definition.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum Lhs {
    /// `表[列]`
    Column { table: String, col: String },
    /// A plain name: a constant of this df cell
    Name(String),
}

impl Lhs {
    pub(super) fn text(&self) -> String {
        match self {
            Lhs::Column { table, col } => format!("{table}[{col}]"),
            Lhs::Name(n) => n.clone(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    FloorDiv,
    Rem,
    Pow,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum UnOp {
    Neg,
    Pos,
    Not,
}

/// The tree of a right-hand side.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Ast {
    Num(f64),
    Str(String),
    Bool(bool),
    Null,
    List(Vec<Ast>),
    /// `表[列]`; `table` is `None` for `pl.col("列")` (the table of the left side)
    Col { table: Option<String>, col: String },
    /// A name: a constant of the cell, a defined name of the sheet or a cell
    Ident(String),
    Unary(UnOp, Box<Ast>),
    Bin(BinOp, Box<Ast>, Box<Ast>),
    /// `pl.Int64` and the like
    Dtype(String),
    /// `pl.when(c).then(a)...otherwise(b)`
    When { branches: Vec<(Ast, Ast)>, otherwise: Option<Box<Ast>> },
    /// `recv.name(args)` or `recv.ns.name(args)`
    Call { recv: Box<Ast>, ns: Option<&'static str>, name: String, args: Vec<Ast>, kwargs: Vec<(String, Ast)> },
}

impl Ast {
    /// Visit this node and every node below it, parents first.
    #[cfg(feature = "polars")]
    pub(super) fn walk<'a>(&'a self, f: &mut dyn FnMut(&'a Ast)) {
        f(self);
        match self {
            Ast::List(v) => v.iter().for_each(|a| a.walk(f)),
            Ast::Unary(_, a) => a.walk(f),
            Ast::Bin(_, a, b) => {
                a.walk(f);
                b.walk(f);
            }
            Ast::When { branches, otherwise } => {
                for (c, v) in branches {
                    c.walk(f);
                    v.walk(f);
                }
                if let Some(o) = otherwise {
                    o.walk(f);
                }
            }
            Ast::Call { recv, args, kwargs, .. } => {
                recv.walk(f);
                args.iter().for_each(|a| a.walk(f));
                kwargs.iter().for_each(|(_, a)| a.walk(f));
            }
            _ => {}
        }
    }
}

// ---------- the lexer ----------

#[derive(Debug, Clone, PartialEq)]
pub(super) enum T {
    Num(f64),
    Str(String),
    Ident(String),
    /// A name immediately followed by `[`: the table and the column name
    TableRef(String, String),
    Op(&'static str),
    /// A single `=`
    Assign,
    LParen,
    RParen,
    LBracket,
    RBracket,
    Comma,
    Dot,
}

fn is_ident_start(c: char) -> bool {
    c.is_alphabetic() || c == '_' || c == '$'
}

fn is_ident_part(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

pub(super) fn lex(src: &str) -> Result<Vec<T>, String> {
    let ch: Vec<char> = src.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < ch.len() {
        let c = ch[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c.is_ascii_digit() {
            let start = i;
            while i < ch.len() && ch[i].is_ascii_digit() {
                i += 1;
            }
            if i + 1 < ch.len() && ch[i] == '.' && ch[i + 1].is_ascii_digit() {
                i += 1;
                while i < ch.len() && ch[i].is_ascii_digit() {
                    i += 1;
                }
            }
            if i < ch.len() && (ch[i] == 'e' || ch[i] == 'E') {
                let mut j = i + 1;
                if j < ch.len() && (ch[j] == '+' || ch[j] == '-') {
                    j += 1;
                }
                if j < ch.len() && ch[j].is_ascii_digit() {
                    while j < ch.len() && ch[j].is_ascii_digit() {
                        j += 1;
                    }
                    i = j;
                }
            }
            let s: String = ch[start..i].iter().collect();
            let n: f64 = s.parse().map_err(|_| format!("数 {s} を読めません"))?;
            out.push(T::Num(n));
            continue;
        }
        if c == '"' || c == '\'' {
            let q = c;
            i += 1;
            let mut s = String::new();
            let mut closed = false;
            while i < ch.len() {
                let d = ch[i];
                if d == '\\' && i + 1 < ch.len() {
                    match ch[i + 1] {
                        '"' => s.push('"'),
                        '\'' => s.push('\''),
                        '\\' => s.push('\\'),
                        'n' => s.push('\n'),
                        't' => s.push('\t'),
                        // Any other escape stays as written (`\d` in a pattern)
                        other => {
                            s.push('\\');
                            s.push(other);
                        }
                    }
                    i += 2;
                    continue;
                }
                if d == q {
                    closed = true;
                    i += 1;
                    break;
                }
                s.push(d);
                i += 1;
            }
            if !closed {
                return Err("文字列が閉じていません(\" か ' が足りません)".into());
            }
            out.push(T::Str(s));
            continue;
        }
        if is_ident_start(c) {
            let start = i;
            while i < ch.len() && is_ident_part(ch[i]) {
                i += 1;
            }
            let name: String = ch[start..i].iter().collect();
            if i < ch.len() && ch[i] == '[' {
                let from = i + 1;
                let Some(len) = ch[from..].iter().position(|c| *c == ']') else {
                    return Err(format!("{name}[ の ] が足りません"));
                };
                let col: String = ch[from..from + len].iter().collect();
                out.push(T::TableRef(name, col.trim().to_string()));
                i = from + len + 1;
            } else {
                out.push(T::Ident(name));
            }
            continue;
        }
        let two: String = ch[i..(i + 2).min(ch.len())].iter().collect();
        let op2: Option<&'static str> = match two.as_str() {
            "==" => Some("=="),
            "!=" => Some("!="),
            "<=" => Some("<="),
            ">=" => Some(">="),
            "//" => Some("//"),
            "**" => Some("**"),
            _ => None,
        };
        if let Some(op) = op2 {
            out.push(T::Op(op));
            i += 2;
            continue;
        }
        let t = match c {
            '+' => T::Op("+"),
            '-' => T::Op("-"),
            '*' => T::Op("*"),
            '/' => T::Op("/"),
            '%' => T::Op("%"),
            '<' => T::Op("<"),
            '>' => T::Op(">"),
            '&' => T::Op("&"),
            '|' => T::Op("|"),
            '~' => T::Op("~"),
            '=' => T::Assign,
            '(' => T::LParen,
            ')' => T::RParen,
            '[' => T::LBracket,
            ']' => T::RBracket,
            ',' => T::Comma,
            '.' => T::Dot,
            '^' => return Err("べき乗は ** と書きます".into()),
            '!' => return Err("等しくないかどうかは != と書きます".into()),
            other => return Err(format!("df の中で使えない文字です({other})")),
        };
        out.push(t);
        i += 1;
    }
    Ok(out)
}

/// The text after `=df(`, or `None` when the formula does not begin like a df.
fn after_open(f: &str) -> Option<&str> {
    let s = f.trim_start();
    let s = s.strip_prefix('=').unwrap_or(s).trim_start();
    let head: String = s.chars().take(2).collect();
    if !head.eq_ignore_ascii_case("df") {
        return None;
    }
    let s = s[2..].trim_start();
    s.strip_prefix('(')
}

/// Is this formula a `=df(...)` cell? The text begins with `df(` and the
/// parenthesis that matches it is the last character (`=df(...)+1` is not a df).
/// Strings are skipped by the lexer, so a `)` in a string does not count. A text
/// that does not lex is a df when it ends with `)`: the cell then tells what is
/// wrong.
pub fn is_df_formula(f: &str) -> bool {
    let Some(rest) = after_open(f) else { return false };
    let Ok(toks) = lex(rest) else { return rest.trim_end().ends_with(')') };
    let mut depth = 1i32;
    for (i, t) in toks.iter().enumerate() {
        match t {
            T::LParen => depth += 1,
            T::RParen => {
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

/// A definition read from the text. The right side may fail to parse while
/// the left side is known, so that the other definitions still work.
pub(super) struct ParsedDef {
    pub lhs: Lhs,
    pub rhs: Result<Ast, String>,
}

/// Read the definitions of a `=df(...)` formula. An error here is about the
/// whole cell.
pub(super) fn parse_df(f: &str) -> Result<Vec<ParsedDef>, String> {
    let rest = after_open(f).ok_or_else(|| "df の形ではありません".to_string())?;
    let mut toks = lex(rest)?;
    if !matches!(toks.last(), Some(T::RParen)) {
        return Err(") が足りません".into());
    }
    toks.pop();
    // Split at the commas of the outermost level
    let mut pieces: Vec<&[T]> = Vec::new();
    let mut depth = 0i32;
    let mut start = 0;
    for (i, t) in toks.iter().enumerate() {
        match t {
            T::LParen | T::LBracket => depth += 1,
            T::RParen | T::RBracket => depth -= 1,
            T::Comma if depth == 0 => {
                pieces.push(&toks[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    pieces.push(&toks[start..]);
    let mut defs = Vec::new();
    for piece in pieces {
        let lhs = match piece.first() {
            Some(T::TableRef(t, c)) => Lhs::Column { table: t.clone(), col: c.clone() },
            Some(T::LBracket) => {
                return Err("df の左辺には表の名前が要ります(売上[金額] のように書きます)".into())
            }
            Some(T::Ident(n)) if !matches!(n.as_str(), "True" | "False" | "None" | "TRUE" | "FALSE" | "pl") => {
                Lhs::Name(n.clone())
            }
            _ => return Err("df の定義は「表[列] = 数式」か「名前 = 数式」の形で書きます".into()),
        };
        if !matches!(piece.get(1), Some(T::Assign)) {
            return Err(format!("{} の後ろに = が要ります", lhs.text()));
        }
        let rhs = &piece[2..];
        if rhs.is_empty() {
            return Err(format!("{} の右辺が空です", lhs.text()));
        }
        defs.push(ParsedDef { lhs, rhs: parse_rhs(rhs) });
    }
    Ok(defs)
}

// ---------- the parser ----------

/// The deepest nesting of one right-hand side (brackets, calls and signs). A received
/// file can hold any text, so the recursion is bounded. One level takes about ten
/// frames of the parser, so the bound is low enough for the 2 MiB stack of a thread
/// in a debug build; a df written by hand nests a few levels.
const MAX_DEPTH: usize = 32;

/// The Excel function names df refuses, with how to write it in polars.
fn excel_hint(name: &str) -> &'static str {
    match name {
        "IF" => "pl.when(条件).then(値).otherwise(値)",
        "ROUND" => "列.round(桁)",
        "SUM" => "列.sum()",
        "AVERAGE" => "列.mean()",
        "MIN" => "列.min()",
        "MAX" => "列.max()",
        "COUNT" => "列.count()",
        "ABS" => "列.abs()",
        "LEFT" => "列.str.slice(0, 文字数)",
        "LEN" => "列.str.len_chars()",
        "UPPER" => "列.str.to_uppercase()",
        "LOWER" => "列.str.to_lowercase()",
        "AND" => "(a) & (b)",
        "OR" => "(a) | (b)",
        "NOT" => "~a",
        "IFERROR" => "列.fill_null(値)",
        "ISBLANK" => "列.is_null()",
        "VLOOKUP" | "XLOOKUP" => "列.replace_strict(表[キー], 表[値])",
        _ => "polars の書き方",
    }
}

/// The methods without a namespace.
const METHODS: &[&str] = &[
    "sum", "mean", "min", "max", "median", "count", "len", "first", "last", "std", "var", "n_unique",
    "cum_sum", "cum_max", "cum_min", "cum_prod", "cum_count", "round", "floor", "ceil", "abs", "sqrt",
    "exp", "log", "sign", "pow", "clip", "fill_null", "is_null", "is_not_null", "fill_nan", "cast",
    "is_in", "is_between", "replace", "replace_strict", "diff", "shift", "rank",
];

const STR_METHODS: &[&str] = &[
    "len_chars", "to_uppercase", "to_lowercase", "strip_chars", "slice", "contains", "starts_with",
    "ends_with", "replace", "replace_all", "zfill", "pad_start",
];

const DT_METHODS: &[&str] = &["year", "month", "day", "weekday", "ordinal_day", "quarter", "strftime"];

const DTYPES: &[&str] = &[
    "Int8", "Int16", "Int32", "Int64", "UInt8", "UInt16", "UInt32", "UInt64", "Float32", "Float64",
    "String", "Utf8", "Boolean", "Date",
];

struct Parser<'a> {
    t: &'a [T],
    i: usize,
    depth: usize,
}

fn parse_rhs(toks: &[T]) -> Result<Ast, String> {
    // A tree is as deep as the text is long, and it is walked by recursion
    if toks.len() > 2000 {
        return Err("式が長すぎます(2,000 語までです)".into());
    }
    let mut p = Parser { t: toks, i: 0, depth: 0 };
    let ast = p.expr()?;
    match p.t.get(p.i) {
        None => Ok(ast),
        Some(T::Assign) => Err("等しいかどうかは == と書きます".into()),
        Some(T::RParen) => Err(") が多すぎます".into()),
        Some(T::RBracket) => Err("] が多すぎます".into()),
        Some(t) => Err(format!("式の途中に読めない所があります({})", show(t))),
    }
}

fn show(t: &T) -> String {
    match t {
        T::Num(n) => n.to_string(),
        T::Str(s) => format!("\"{s}\""),
        T::Ident(n) => n.clone(),
        T::TableRef(a, b) => format!("{a}[{b}]"),
        T::Op(o) => o.to_string(),
        T::Assign => "=".into(),
        T::LParen => "(".into(),
        T::RParen => ")".into(),
        T::LBracket => "[".into(),
        T::RBracket => "]".into(),
        T::Comma => ",".into(),
        T::Dot => ".".into(),
    }
}

impl Parser<'_> {
    fn peek(&self) -> Option<&T> {
        self.t.get(self.i)
    }

    fn peek_at(&self, n: usize) -> Option<&T> {
        self.t.get(self.i + n)
    }

    fn eat(&mut self, t: &T) -> bool {
        if self.peek() == Some(t) {
            self.i += 1;
            true
        } else {
            false
        }
    }

    fn expect(&mut self, t: &T, what: &str) -> Result<(), String> {
        if self.eat(t) {
            Ok(())
        } else {
            Err(format!("{what} が要ります"))
        }
    }

    fn enter(&mut self) -> Result<(), String> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err("式の入れ子が深すぎます".into());
        }
        Ok(())
    }

    fn expr(&mut self) -> Result<Ast, String> {
        self.enter()?;
        let r = self.cmp();
        self.depth -= 1;
        r
    }

    fn cmp_op(&self) -> Option<BinOp> {
        match self.peek() {
            Some(T::Op("==")) => Some(BinOp::Eq),
            Some(T::Op("!=")) => Some(BinOp::Ne),
            Some(T::Op("<")) => Some(BinOp::Lt),
            Some(T::Op("<=")) => Some(BinOp::Le),
            Some(T::Op(">")) => Some(BinOp::Gt),
            Some(T::Op(">=")) => Some(BinOp::Ge),
            _ => None,
        }
    }

    fn cmp(&mut self) -> Result<Ast, String> {
        let a = self.or()?;
        let Some(op) = self.cmp_op() else { return Ok(a) };
        self.i += 1;
        let b = self.or()?;
        if self.cmp_op().is_some() {
            return Err("比較を続けて書くことはできません。(a < b) & (b < c) のように分けます".into());
        }
        Ok(Ast::Bin(op, Box::new(a), Box::new(b)))
    }

    fn or(&mut self) -> Result<Ast, String> {
        let mut a = self.and()?;
        while self.peek() == Some(&T::Op("|")) {
            self.i += 1;
            let b = self.and()?;
            a = Ast::Bin(BinOp::Or, Box::new(a), Box::new(b));
        }
        Ok(a)
    }

    fn and(&mut self) -> Result<Ast, String> {
        let mut a = self.add()?;
        while self.peek() == Some(&T::Op("&")) {
            self.i += 1;
            let b = self.add()?;
            a = Ast::Bin(BinOp::And, Box::new(a), Box::new(b));
        }
        Ok(a)
    }

    fn add(&mut self) -> Result<Ast, String> {
        let mut a = self.mul()?;
        loop {
            let op = match self.peek() {
                Some(T::Op("+")) => BinOp::Add,
                Some(T::Op("-")) => BinOp::Sub,
                _ => return Ok(a),
            };
            self.i += 1;
            let b = self.mul()?;
            a = Ast::Bin(op, Box::new(a), Box::new(b));
        }
    }

    fn mul(&mut self) -> Result<Ast, String> {
        let mut a = self.unary()?;
        loop {
            let op = match self.peek() {
                Some(T::Op("*")) => BinOp::Mul,
                Some(T::Op("/")) => BinOp::Div,
                Some(T::Op("//")) => BinOp::FloorDiv,
                Some(T::Op("%")) => BinOp::Rem,
                _ => return Ok(a),
            };
            self.i += 1;
            let b = self.unary()?;
            a = Ast::Bin(op, Box::new(a), Box::new(b));
        }
    }

    fn unary(&mut self) -> Result<Ast, String> {
        let op = match self.peek() {
            Some(T::Op("-")) => UnOp::Neg,
            Some(T::Op("+")) => UnOp::Pos,
            Some(T::Op("~")) => UnOp::Not,
            _ => return self.power(),
        };
        self.i += 1;
        self.enter()?;
        let a = self.unary();
        self.depth -= 1;
        let a = a?;
        Ok(match (op, a) {
            (UnOp::Neg, Ast::Num(n)) => Ast::Num(-n),
            (UnOp::Pos, a @ Ast::Num(_)) => a,
            (op, a) => Ast::Unary(op, Box::new(a)),
        })
    }

    /// `a ** b`: right associative, and the exponent may carry a sign.
    fn power(&mut self) -> Result<Ast, String> {
        let a = self.postfix()?;
        if self.peek() == Some(&T::Op("**")) {
            self.i += 1;
            let b = self.unary()?;
            return Ok(Ast::Bin(BinOp::Pow, Box::new(a), Box::new(b)));
        }
        Ok(a)
    }

    fn postfix(&mut self) -> Result<Ast, String> {
        let mut a = self.atom()?;
        while self.peek() == Some(&T::Dot) {
            self.i += 1;
            let Some(T::Ident(name)) = self.peek().cloned() else {
                return Err(". の後ろに名前が要ります".into());
            };
            self.i += 1;
            let (ns, name) = if (name == "str" || name == "dt") && self.peek() == Some(&T::Dot) {
                self.i += 1;
                let Some(T::Ident(m)) = self.peek().cloned() else {
                    return Err(". の後ろに名前が要ります".into());
                };
                self.i += 1;
                (Some(if name == "str" { "str" } else { "dt" }), m)
            } else {
                (None, name)
            };
            let shown = match ns {
                Some(n) => format!(".{n}.{name}"),
                None => format!(".{name}"),
            };
            let known = match ns {
                None => METHODS.contains(&name.as_str()),
                Some("str") => STR_METHODS.contains(&name.as_str()),
                Some(_) => DT_METHODS.contains(&name.as_str()),
            };
            if !known || self.peek() != Some(&T::LParen) {
                return Err(format!("df で使えない操作です({shown})"));
            }
            self.i += 1;
            let (args, kwargs) = self.args()?;
            a = Ast::Call { recv: Box::new(a), ns, name, args, kwargs };
        }
        Ok(a)
    }

    /// The arguments of a call, after the `(` up to and including the `)`.
    fn args(&mut self) -> Result<(Vec<Ast>, Vec<(String, Ast)>), String> {
        let mut args = Vec::new();
        let mut kwargs: Vec<(String, Ast)> = Vec::new();
        if self.eat(&T::RParen) {
            return Ok((args, kwargs));
        }
        loop {
            if let (Some(T::Ident(n)), Some(T::Assign)) = (self.peek().cloned(), self.peek_at(1)) {
                self.i += 2;
                let v = self.expr()?;
                kwargs.push((n, v));
            } else {
                if !kwargs.is_empty() {
                    return Err("キーワード引数(名前=値)の後ろに、普通の引数は書けません".into());
                }
                args.push(self.expr()?);
            }
            if self.eat(&T::Comma) {
                // A trailing comma is allowed
                if self.eat(&T::RParen) {
                    break;
                }
                continue;
            }
            self.expect(&T::RParen, ")")?;
            break;
        }
        Ok((args, kwargs))
    }

    fn atom(&mut self) -> Result<Ast, String> {
        let Some(t) = self.peek().cloned() else {
            return Err("式が途中で終わっています".into());
        };
        self.i += 1;
        match t {
            T::Num(n) => Ok(Ast::Num(n)),
            T::Str(s) => Ok(Ast::Str(s)),
            T::TableRef(table, col) => Ok(Ast::Col { table: Some(table), col }),
            T::LParen => {
                let a = self.expr()?;
                self.expect(&T::RParen, ")")?;
                Ok(a)
            }
            T::LBracket => {
                let mut items = Vec::new();
                if !self.eat(&T::RBracket) {
                    loop {
                        items.push(self.expr()?);
                        if self.eat(&T::Comma) {
                            if self.eat(&T::RBracket) {
                                break;
                            }
                            continue;
                        }
                        self.expect(&T::RBracket, "]")?;
                        break;
                    }
                }
                Ok(Ast::List(items))
            }
            T::Assign => Err("等しいかどうかは == と書きます".into()),
            T::Ident(n) => match n.as_str() {
                "True" | "TRUE" => Ok(Ast::Bool(true)),
                "False" | "FALSE" => Ok(Ast::Bool(false)),
                "None" => Ok(Ast::Null),
                "pl" if self.peek() == Some(&T::Dot) => self.pl(),
                _ => {
                    if self.peek() == Some(&T::LParen) {
                        let up = n.to_uppercase();
                        return Err(format!(
                            "df の中では Excel の関数 {up} は使えません。{} と書きます",
                            excel_hint(&up)
                        ));
                    }
                    Ok(Ast::Ident(n))
                }
            },
            other => Err(format!("式の途中に読めない所があります({})", show(&other))),
        }
    }

    /// After `pl`, at the `.`.
    fn pl(&mut self) -> Result<Ast, String> {
        self.i += 1;
        let Some(T::Ident(name)) = self.peek().cloned() else {
            return Err(". の後ろに名前が要ります".into());
        };
        self.i += 1;
        match name.as_str() {
            "lit" => {
                self.expect(&T::LParen, "(")?;
                let a = self.expr()?;
                self.expect(&T::RParen, ")")?;
                Ok(a)
            }
            "col" => {
                self.expect(&T::LParen, "(")?;
                let Some(T::Str(s)) = self.peek().cloned() else {
                    return Err("pl.col(\"列の名前\") のように、名前を文字列で書きます".into());
                };
                self.i += 1;
                self.expect(&T::RParen, ")")?;
                Ok(Ast::Col { table: None, col: s })
            }
            "when" => {
                let mut branches = Vec::new();
                let mut first = true;
                loop {
                    // `when(` was read for the first; later ones are `.when(`
                    if !first {
                        self.i += 2;
                    }
                    first = false;
                    self.expect(&T::LParen, "(")?;
                    let c = self.expr()?;
                    self.expect(&T::RParen, ")")?;
                    if !(self.eat(&T::Dot) && matches!(self.peek(), Some(T::Ident(n)) if n == "then")) {
                        return Err("pl.when(条件) の後ろには .then(値) が要ります".into());
                    }
                    self.i += 1;
                    self.expect(&T::LParen, "(")?;
                    let v = self.expr()?;
                    self.expect(&T::RParen, ")")?;
                    branches.push((c, v));
                    let again = self.peek() == Some(&T::Dot)
                        && matches!(self.peek_at(1), Some(T::Ident(n)) if n == "when")
                        && self.peek_at(2) == Some(&T::LParen);
                    if !again {
                        break;
                    }
                    // Leave the cursor on the `.` of `.when`; the loop skips `.when`
                }
                let mut otherwise = None;
                if self.peek() == Some(&T::Dot) && matches!(self.peek_at(1), Some(T::Ident(n)) if n == "otherwise") {
                    self.i += 2;
                    self.expect(&T::LParen, "(")?;
                    otherwise = Some(Box::new(self.expr()?));
                    self.expect(&T::RParen, ")")?;
                }
                Ok(Ast::When { branches, otherwise })
            }
            n if DTYPES.contains(&n) => Ok(Ast::Dtype(n.to_string())),
            n => Err(format!("df で使えない操作です(pl.{n})")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rhs(s: &str) -> Result<Ast, String> {
        parse_rhs(&lex(s)?)
    }

    #[test]
    fn a_df_is_the_whole_formula() {
        assert!(is_df_formula("=df(売上[金額] = 売上[単価])"));
        assert!(is_df_formula("DF ( a = 1 )"));
        assert!(is_df_formula("=df(a = \")\")"));
        assert!(!is_df_formula("=df(a = 1) + 1"));
        assert!(!is_df_formula("=dfx(a = 1)"));
        assert!(!is_df_formula("=SUM(A1)"));
    }

    #[test]
    fn precedence_follows_python() {
        // -2 ** 2 is -(2 ** 2)
        let a = rhs("-2 ** 2").unwrap();
        assert!(matches!(a, Ast::Unary(UnOp::Neg, _)), "{a:?}");
        // 2 ** 3 ** 2 is 2 ** (3 ** 2)
        let a = rhs("2 ** 3 ** 2").unwrap();
        let Ast::Bin(BinOp::Pow, _, r) = a else { panic!() };
        assert!(matches!(*r, Ast::Bin(BinOp::Pow, ..)));
        // a == 1 | b: the comparison is the lowest
        let a = rhs("a == 1 | b").unwrap();
        assert!(matches!(a, Ast::Bin(BinOp::Eq, ..)));
    }

    #[test]
    fn a_chain_of_comparisons_is_refused() {
        assert!(rhs("a < b < c").unwrap_err().contains("続けて"));
    }

    #[test]
    fn the_refusals_say_how_to_write_it() {
        assert_eq!(
            rhs("IF(a, 1, 2)").unwrap_err(),
            "df の中では Excel の関数 IF は使えません。pl.when(条件).then(値).otherwise(値) と書きます"
        );
        assert!(rhs("FOO(1)").unwrap_err().ends_with("polars の書き方 と書きます"));
        assert_eq!(rhs("a = 1").unwrap_err(), "等しいかどうかは == と書きます");
        assert_eq!(rhs("a ^ 2").unwrap_err(), "べき乗は ** と書きます");
        assert_eq!(rhs("売上[a].rolling_mean(3)").unwrap_err(), "df で使えない操作です(.rolling_mean)");
        assert_eq!(rhs("売上[a].str.foo()").unwrap_err(), "df で使えない操作です(.str.foo)");
    }

    #[test]
    fn a_table_reference_ends_at_the_bracket() {
        assert_eq!(rhs("売上[単価 (円)]").unwrap(), Ast::Col { table: Some("売上".into()), col: "単価 (円)".into() });
    }

    #[test]
    fn when_chains() {
        let a = rhs("pl.when(a > 1).then(1).when(a > 0).then(2).otherwise(3)").unwrap();
        let Ast::When { branches, otherwise } = a else { panic!() };
        assert_eq!(branches.len(), 2);
        assert!(otherwise.is_some());
        let a = rhs("pl.when(a > 1).then(1)").unwrap();
        assert!(matches!(a, Ast::When { otherwise: None, .. }));
    }

    #[test]
    fn strings_keep_unknown_escapes() {
        assert_eq!(rhs(r"'a\d\'b'").unwrap(), Ast::Str(r"a\d'b".into()));
        assert_eq!(rhs(r#""x\"y""#).unwrap(), Ast::Str("x\"y".into()));
    }

    #[test]
    fn definitions_split_at_the_outer_commas() {
        let d = parse_df("=df(税率 = 0.1, 売上[金額] = 売上[単価].round(0))").unwrap();
        assert_eq!(d.len(), 2);
        assert_eq!(d[0].lhs, Lhs::Name("税率".into()));
        assert!(d[1].rhs.is_ok());
    }

    #[test]
    fn nesting_is_bounded() {
        let s = format!("{}1{}", "(".repeat(30), ")".repeat(30));
        assert!(rhs(&s).is_ok());
        let s = format!("{}1{}", "(".repeat(33), ")".repeat(33));
        assert!(rhs(&s).unwrap_err().contains("深すぎ"));
        let s = format!("{}1{}", "(".repeat(500), ")".repeat(500));
        assert!(rhs(&s).unwrap_err().contains("深すぎ"));
        assert!(rhs(&format!("{}1", "-".repeat(500))).unwrap_err().contains("深すぎ"));
        assert!(rhs(&format!("1{}", "**-1".repeat(400))).unwrap_err().contains("深すぎ"));
        let s = format!("{}1{}", "(".repeat(100_000), ")".repeat(100_000));
        assert!(rhs(&s).unwrap_err().contains("長すぎ"));
    }
}

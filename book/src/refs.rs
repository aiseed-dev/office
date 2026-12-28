//! **式の中の参照を動かす。** 行や列を入れたときの付け替え、R1C1 との
//! 行き来、コピーのときのずらし。


use super::types::*;

/// 式の中の A1 参照を、行・列の出し入れに合わせてずらす。
///
/// **これをやらないと、行を挿しただけで式が別のセルを指す。**
/// 「動かない」ではなく「**間違った答えを黙って出す**」側の欠陥なので、
/// 帳票では致命的になる。
///
/// 絶対参照(`$C$5`)の `$` は形として残す — 利用者が書いたものを勝手に消さない。
/// 参照先が消えたときは `#REF!` にする(黙って別のセルを指すより良い)。
pub fn shift_refs(formula: &str, at: u32, delta: i64, is_row: bool) -> String {
    let ch: Vec<char> = formula.chars().collect();
    let mut out = String::new();
    // A df is written in polars syntax: `'...'` is a string too, and a word after
    // a `.` is a method or a type (`pl.Int64`), never a cell
    let df = crate::calc::is_df_formula(formula);
    let mut i = 0;
    while i < ch.len() {
        // 文字列の中の A1 らしきものは触らない
        if ch[i] == '"' || (df && ch[i] == '\'') {
            let quote = ch[i];
            out.push(quote);
            i += 1;
            while i < ch.len() {
                out.push(ch[i]);
                if df && ch[i] == '\\' && i + 1 < ch.len() {
                    out.push(ch[i + 1]);
                    i += 2;
                    continue;
                }
                if ch[i] == quote {
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }
        if df && i > 0 && ch[i - 1] == '.' && (ch[i].is_alphanumeric() || ch[i] == '_') {
            while i < ch.len() && (ch[i].is_alphanumeric() || ch[i] == '_') {
                out.push(ch[i]);
                i += 1;
            }
            continue;
        }
        // 参照の形: [$]英字+[$]数字+
        let start = i;
        let mut j = i;
        let abs_col = j < ch.len() && ch[j] == '$';
        if abs_col {
            j += 1;
        }
        let letters = j;
        while j < ch.len() && ch[j].is_ascii_alphabetic() {
            j += 1;
        }
        if j == letters {
            out.push(ch[i]);
            i += 1;
            continue;
        }
        let abs_row = j < ch.len() && ch[j] == '$';
        if abs_row {
            j += 1;
        }
        let digits = j;
        while j < ch.len() && ch[j].is_ascii_digit() {
            j += 1;
        }
        if j == digits {
            // 英字だけ = 関数名。触らない
            out.extend(&ch[start..j]);
            i = j;
            continue;
        }
        let raw: String = ch[start..j].iter().collect();
        out.push_str(&shift_one(&raw, at, delta, is_row, abs_col, abs_row));
        i = j;
    }
    out
}

pub(super) fn shift_one(raw: &str, at: u32, delta: i64, is_row: bool, abs_col: bool, abs_row: bool) -> String {
    let Some(p) = Pos::parse(raw) else { return raw.to_string() };
    let target = if is_row { p.row } else { p.col };
    // 挿した/抜いた場所より手前は動かない
    if target < at {
        return raw.to_string();
    }
    // 抜いた行そのものを指していたら、指す先が無い
    if delta < 0 && target == at {
        return "#REF!".to_string();
    }
    let moved = (target as i64 + delta).max(0) as u32;
    let np = if is_row { Pos { row: moved, col: p.col } } else { Pos { row: p.row, col: moved } };
    // $ の形を戻す
    let a1 = np.a1();
    let split = a1.find(|c: char| c.is_ascii_digit()).unwrap_or(a1.len());
    let (c, r) = a1.split_at(split);
    format!("{}{c}{}{r}", if abs_col { "$" } else { "" }, if abs_row { "$" } else { "" })
}

/// 参照の引き直しの結果。
/// 式の A1 参照を R1C1 の書き方に(`at` = 式のあるセル)。表示用。
/// 文字列の中は触らない。関数名(後ろが `(`)とシート名(後ろが `!`)も触らない
pub fn formula_to_r1c1(formula: &str, at: Pos) -> String {
    let ch: Vec<char> = formula.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < ch.len() {
        if ch[i] == '"' {
            out.push('"');
            i += 1;
            while i < ch.len() {
                out.push(ch[i]);
                if ch[i] == '"' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }
        let start = i;
        let mut j = i;
        let abs_col = j < ch.len() && ch[j] == '$';
        if abs_col {
            j += 1;
        }
        let letters = j;
        while j < ch.len() && ch[j].is_ascii_alphabetic() {
            j += 1;
        }
        if j == letters {
            out.push(ch[i]);
            i += 1;
            continue;
        }
        let abs_row = j < ch.len() && ch[j] == '$';
        if abs_row {
            j += 1;
        }
        let digits = j;
        while j < ch.len() && ch[j].is_ascii_digit() {
            j += 1;
        }
        if j == digits {
            out.extend(&ch[start..j]);
            i = j;
            continue;
        }
        let raw: String = ch[start..j].iter().collect();
        // LOG10( のような関数名、ABC1! のようなシート名は参照ではない
        let next = ch.get(j).copied();
        if next == Some('(') || next == Some('!') || next == Some('[') {
            out.push_str(&raw);
            i = j;
            continue;
        }
        match Pos::parse(&raw) {
            Some(p) => {
                let r = if abs_row {
                    format!("R{}", p.row + 1)
                } else if p.row == at.row {
                    "R".into()
                } else {
                    format!("R[{}]", p.row as i64 - at.row as i64)
                };
                let c = if abs_col {
                    format!("C{}", p.col + 1)
                } else if p.col == at.col {
                    "C".into()
                } else {
                    format!("C[{}]", p.col as i64 - at.col as i64)
                };
                out.push_str(&r);
                out.push_str(&c);
            }
            None => out.push_str(&raw),
        }
        i = j;
    }
    out
}

/// R1C1 の書き方の参照を A1 に戻す(`at` = 式を打ったセル)。
/// 範囲の外に出る相対参照(R[-9]C を1行目で 等)は #REF! にする
pub fn formula_from_r1c1(formula: &str, at: Pos) -> String {
    let ch: Vec<char> = formula.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    // R / C の後ろの「[数]」「数」「無し」を読む。返りは (絶対か, 番地, 進んだ先)
    fn part(ch: &[char], mut j: usize, base: u32) -> Option<(bool, i64, usize)> {
        if ch.get(j) == Some(&'[') {
            let mut k = j + 1;
            let neg = ch.get(k) == Some(&'-');
            if neg {
                k += 1;
            }
            let d0 = k;
            while k < ch.len() && ch[k].is_ascii_digit() {
                k += 1;
            }
            if k == d0 || ch.get(k) != Some(&']') {
                return None;
            }
            let n: i64 = ch[d0..k].iter().collect::<String>().parse().ok()?;
            Some((false, base as i64 + if neg { -n } else { n }, k + 1))
        } else {
            let d0 = j;
            while j < ch.len() && ch[j].is_ascii_digit() {
                j += 1;
            }
            if j == d0 {
                // 数が無い = 自分の行/列
                Some((false, base as i64, j))
            } else {
                let n: i64 = ch[d0..j].iter().collect::<String>().parse().ok()?;
                Some((true, n - 1, j))
            }
        }
    }
    while i < ch.len() {
        if ch[i] == '"' {
            out.push('"');
            i += 1;
            while i < ch.len() {
                out.push(ch[i]);
                if ch[i] == '"' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }
        // 語の途中(英字・数字・_ の続き)から R を拾わない
        let prev_word = i > 0 && (ch[i - 1].is_ascii_alphanumeric() || ch[i - 1] == '_');
        if !prev_word && (ch[i] == 'R' || ch[i] == 'r') {
            if let Some((abs_r, row, jc)) = part(&ch, i + 1, at.row) {
                if (ch.get(jc) == Some(&'C') || ch.get(jc) == Some(&'c'))
                    && ch.get(jc + 1) != Some(&'(')
                {
                    if let Some((abs_c, col, jend)) = part(&ch, jc + 1, at.col) {
                        // 後ろに英字が続くなら参照ではない(RC1A のような語)
                        let tail_word = ch
                            .get(jend)
                            .map(|c| c.is_ascii_alphabetic() || *c == '_' || *c == '(')
                            .unwrap_or(false);
                        if !tail_word {
                            if row < 0 || col < 0 {
                                out.push_str("#REF!");
                            } else {
                                let p = Pos::new(row as u32, col as u32);
                                let a1 = p.a1();
                                let split = a1
                                    .find(|c: char| c.is_ascii_digit())
                                    .unwrap_or(a1.len());
                                let (cs, rs) = a1.split_at(split);
                                out.push_str(&format!(
                                    "{}{cs}{}{rs}",
                                    if abs_c { "$" } else { "" },
                                    if abs_r { "$" } else { "" }
                                ));
                            }
                            i = jend;
                            continue;
                        }
                    }
                }
            }
        }
        out.push(ch[i]);
        i += 1;
    }
    out
}

pub enum MapRef {
    /// そのまま
    Keep,
    /// 参照先が動いた(一緒に動かす)
    To(Pos),
    /// 参照先が消えた(#REF! にする — 黙って別のセルを指すより良い)
    Broken,
}

/// 式の中の A1 参照を、写像 `f` で引き直す。
/// 文字列の中・関数名は触らない。`$` の形は保つ。
pub fn map_refs(formula: &str, f: impl Fn(Pos) -> MapRef) -> String {
    let ch: Vec<char> = formula.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < ch.len() {
        if ch[i] == '"' {
            out.push('"');
            i += 1;
            while i < ch.len() {
                out.push(ch[i]);
                if ch[i] == '"' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }
        let start = i;
        let mut j = i;
        let abs_col = j < ch.len() && ch[j] == '$';
        if abs_col {
            j += 1;
        }
        let letters = j;
        while j < ch.len() && ch[j].is_ascii_alphabetic() {
            j += 1;
        }
        if j == letters {
            out.push(ch[i]);
            i += 1;
            continue;
        }
        let abs_row = j < ch.len() && ch[j] == '$';
        if abs_row {
            j += 1;
        }
        let digits = j;
        while j < ch.len() && ch[j].is_ascii_digit() {
            j += 1;
        }
        if j == digits {
            out.extend(&ch[start..j]);
            i = j;
            continue;
        }
        let raw: String = ch[start..j].iter().collect();
        // A function name (LOG10), a table name (Tbl1[qty]) or a sheet name (Q1!A1) is not a reference
        if matches!(ch.get(j), Some('(') | Some('[') | Some('!')) {
            out.push_str(&raw);
            i = j;
            continue;
        }
        match Pos::parse(&raw) {
            Some(p) => match f(p) {
                MapRef::Keep => out.push_str(&raw),
                MapRef::Broken => out.push_str("#REF!"),
                MapRef::To(np) => {
                    let a1 = np.a1();
                    let split = a1.find(|c: char| c.is_ascii_digit()).unwrap_or(a1.len());
                    let (c, r) = a1.split_at(split);
                    out.push_str(&format!(
                        "{}{c}{}{r}",
                        if abs_col { "$" } else { "" },
                        if abs_row { "$" } else { "" }
                    ));
                }
            },
            None => out.push_str(&raw),
        }
        i = j;
    }
    out
}

/// 式の中の相対参照を (dr, dc) だけずらす。**コピーの規則**。
///
/// 行の出し入れ(`shift_refs`)とは別物 — コピーでは位置に関係なく
/// **相対参照が全部ずれ、`$` の付いた側だけ止まる**。
/// 紙の外(負の位置)を指すことになったら `#REF!`。
pub fn offset_refs(formula: &str, dr: i64, dc: i64) -> String {
    offset_refs_impl(formula, dr, dc, false)
}

/// Like [`offset_refs`], but a reference that names a sheet (`Sheet2!A1`, `Sheet2!A1:B2`) stays
/// as it is. This is what Euro-Office does to the formulas of the rows that a sort moves
/// (`changeOffset` with `notOffset3d`).
pub fn offset_refs_local(formula: &str, dr: i64, dc: i64) -> String {
    offset_refs_impl(formula, dr, dc, true)
}

fn offset_refs_impl(formula: &str, dr: i64, dc: i64, keep_sheet_refs: bool) -> String {
    // End (in chars) of the last reference that names a sheet, to keep the second half of `S!A1:B2`
    let mut qualified_end: Option<usize> = None;
    let ch: Vec<char> = formula.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < ch.len() {
        if ch[i] == '"' {
            out.push('"');
            i += 1;
            while i < ch.len() {
                out.push(ch[i]);
                if ch[i] == '"' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }
        let start = i;
        let mut j = i;
        let abs_col = j < ch.len() && ch[j] == '$';
        if abs_col {
            j += 1;
        }
        let letters = j;
        while j < ch.len() && ch[j].is_ascii_alphabetic() {
            j += 1;
        }
        if j == letters {
            out.push(ch[i]);
            i += 1;
            continue;
        }
        let abs_row = j < ch.len() && ch[j] == '$';
        if abs_row {
            j += 1;
        }
        let digits = j;
        while j < ch.len() && ch[j].is_ascii_digit() {
            j += 1;
        }
        if j == digits {
            out.extend(&ch[start..j]);
            i = j;
            continue;
        }
        let raw: String = ch[start..j].iter().collect();
        // A function name (LOG10), a table name (Tbl1[qty]) or a sheet name (Q1!A1) is not a reference
        if matches!(ch.get(j), Some('(') | Some('[') | Some('!')) {
            out.push_str(&raw);
            i = j;
            continue;
        }
        if keep_sheet_refs {
            // `Q1!A1`: the name of a sheet that looks like a cell is not a reference
            if j < ch.len() && ch[j] == '!' {
                out.push_str(&raw);
                i = j;
                continue;
            }
            let after_bang = start > 0 && ch[start - 1] == '!';
            let after_colon = start > 0 && ch[start - 1] == ':' && qualified_end == Some(start - 1);
            if after_bang || after_colon {
                qualified_end = Some(j);
                out.push_str(&raw);
                i = j;
                continue;
            }
        }
        match Pos::parse(&raw) {
            Some(p) => {
                let nr = if abs_row { p.row as i64 } else { p.row as i64 + dr };
                let nc = if abs_col { p.col as i64 } else { p.col as i64 + dc };
                if nr < 0 || nc < 0 {
                    out.push_str("#REF!");
                } else {
                    let a1 = Pos { row: nr as u32, col: nc as u32 }.a1();
                    let split = a1.find(|c: char| c.is_ascii_digit()).unwrap_or(a1.len());
                    let (c, r) = a1.split_at(split);
                    out.push_str(&format!(
                        "{}{c}{}{r}",
                        if abs_col { "$" } else { "" },
                        if abs_row { "$" } else { "" }
                    ));
                }
            }
            None => out.push_str(&raw),
        }
        i = j;
    }
    out
}

/// Outside string literals, puts the name `new` where the formula names the sheet `old`: `old!A1`,
/// `'old'!A1` and an end of `old:last!A1`. A quote inside a name is written twice
/// (ECMA-376 18.17.2.3) and names are compared without regard to case. A sheet of another
/// workbook (`[1]old!A1`) and a longer word that ends with the name are left alone. Text such as
/// the argument of INDIRECT is data and stays, as in Excel. Returns the new formula when it changed.
pub fn rename_refs_in(f: &str, old: &str, new: &str) -> Option<String> {
    let word = |c: char| c.is_alphanumeric() || matches!(c, '_' | '.') || (!c.is_ascii() && !c.is_whitespace());
    let is_old = |n: &str| n.to_lowercase() == old.to_lowercase();
    // `first:last!`: one pair of quotes goes around both names
    let pair = |a: &str, z: &str| -> Option<String> {
        if !is_old(a) && !is_old(z) {
            return None;
        }
        let pick = |n: &str| if is_old(n) { new.to_string() } else { n.to_string() };
        let (a, z) = (pick(a), pick(z));
        Some(if quote_sheet(&a) == a && quote_sheet(&z) == z {
            format!("{a}:{z}")
        } else {
            format!("'{}:{}'", a.replace('\'', "''"), z.replace('\'', "''"))
        })
    };
    let cs: Vec<char> = f.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    let mut changed = false;
    while i < cs.len() {
        let c = cs[i];
        let mut end = i + 1;
        let mut to = None;
        if c == '"' {
            while end < cs.len() && cs[end] != '"' {
                end += 1;
            }
            end = (end + 1).min(cs.len());
        } else if c == '\'' {
            // A quote that is no sheet name is the escape of a structured reference (`T['#]`)
            let (mut j, mut name) = (i + 1, String::new());
            while j < cs.len() && (cs[j] != '\'' || cs.get(j + 1) == Some(&'\'')) {
                name.push(cs[j]);
                j += if cs[j] == '\'' { 2 } else { 1 };
            }
            if j < cs.len() && cs.get(j + 1) == Some(&'!') {
                end = j + 1;
                to = match name.split_once(':') {
                    Some((a, z)) => pair(a, z),
                    None => is_old(&name).then(|| quote_sheet(new)),
                };
            }
        } else if word(c) {
            let run = |mut j: usize| {
                while j < cs.len() && word(cs[j]) {
                    j += 1;
                }
                j
            };
            end = run(i);
            let name: String = cs[i..end].iter().collect();
            if i > 0 && cs[i - 1] == ']' {
                // A sheet of another workbook
            } else if cs.get(end) == Some(&'!') {
                to = is_old(&name).then(|| quote_sheet(new));
            } else if cs.get(end) == Some(&':') && Pos::parse(&name).is_none() {
                let last = run(end + 1);
                if cs.get(last) == Some(&'!') {
                    to = pair(&name, &cs[end + 1..last].iter().collect::<String>());
                    end = last;
                }
            }
        }
        match to {
            Some(t) => {
                out.push_str(&t);
                changed = true;
            }
            None => out.extend(&cs[i..end]),
        }
        i = end;
    }
    changed.then_some(out)
}

/// Outside string literals, rewrites the structured references that name the
/// table `old` (`old[金額]`) to name `new`. A name that is the tail of another
/// word (`大売上[金額]`) is left alone. Returns the new formula when it changed.
pub fn rename_table_refs_in(f: &str, old: &str, new: &str) -> Option<String> {
    if old.is_empty() || new.chars().any(char::is_whitespace) {
        return None;
    }
    let from: Vec<char> = format!("{old}[").chars().collect();
    let cs: Vec<char> = f.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    let mut changed = false;
    let mut in_str = false;
    while i < cs.len() {
        let c = cs[i];
        if c == '"' {
            in_str = !in_str;
        } else if !in_str
            && cs[i..].starts_with(&from)
            && !(i > 0 && (cs[i - 1].is_alphanumeric() || cs[i - 1] == '_'))
        {
            out.push_str(new);
            out.push('[');
            i += from.len();
            changed = true;
            continue;
        }
        out.push(c);
        i += 1;
    }
    changed.then_some(out)
}

/// 全シートの式と名前の定義の中のシート参照を、新しい名前へ書き換える。
/// 書き換えた式の数を返す(黙って直さない — 呼び側が件数を言える)
///
/// When the renamed sheet is a large-table sheet, its table is named after the
/// sheet, so the structured references that name the table (`旧[金額]`) are
/// rewritten too. This works before or after `Sheet::rename`: the sheet is
/// found by the old name or the new one.
pub fn rename_sheet_refs(book: &mut Book, old: &str, new: &str) -> usize {
    let mut n = 0;
    let table_renamed = book.sheets.iter().any(|s| s.data.is_some() && (s.name == old || s.name == new));
    let rewrite = |f: &str| -> Option<String> {
        let g = rename_refs_in(f, old, new);
        if table_renamed {
            return rename_table_refs_in(g.as_deref().unwrap_or(f), old, new).or(g);
        }
        g
    };
    for s in book.sheets.iter_mut() {
        n += crate::lineedit::rewrite_sheet_formulas(s, &rewrite);
    }
    for raw in &mut book.names_raw {
        crate::sheetlist::rewrite_raw_name(raw, rewrite);
    }
    // A pivot table names the sheet it lies on and the sheet it reads
    for d in book.pivots.iter_mut() {
        for name in [&mut d.sheet, &mut d.source] {
            if name == old {
                *name = new.to_string();
            }
        }
    }
    for c in book.carried_pivots.iter_mut() {
        if c.sheet == old {
            c.sheet = new.to_string();
        }
        if c.src_sheet.as_deref() == Some(old) {
            c.src_sheet = Some(new.to_string());
        }
    }
    n
}

/// Cells that a cut moves: the block `a..=b` of sheet `src` goes `dr` rows and `dc` columns
/// further, into the sheet `dst` (the same sheet for a cut inside a sheet).
pub struct MoveSpec<'a> {
    pub src: &'a str,
    pub a: Pos,
    pub b: Pos,
    pub dr: i64,
    pub dc: i64,
    pub dst: &'a str,
}

impl MoveSpec<'_> {
    fn inside(&self, p: Pos) -> bool {
        (self.a.row..=self.b.row).contains(&p.row) && (self.a.col..=self.b.col).contains(&p.col)
    }
    fn moved(&self, p: Pos) -> Pos {
        Pos::new((p.row as i64 + self.dr).max(0) as u32, (p.col as i64 + self.dc).max(0) as u32)
    }
}

/// A sheet name as it stands before `!`: in quotes when it is not one plain word, begins with a
/// digit, or can be read as a cell (`A1`, `R1C1`) or a logical value
pub fn quote_sheet(name: &str) -> String {
    let r1c1 = |n: &str| {
        let u = n.to_ascii_uppercase();
        let rest = u.strip_prefix('R').map_or(u.as_str(), |x| x.trim_start_matches(|c: char| c.is_ascii_digit()));
        let rest = rest.strip_prefix('C').map_or(rest, |x| x.trim_start_matches(|c: char| c.is_ascii_digit()));
        rest.is_empty()
    };
    let plain = name.chars().next().is_some_and(|c| !c.is_ascii_digit())
        && name.chars().all(|c| c.is_alphanumeric() || c == '_')
        && Pos::parse(name).is_none()
        && !r1c1(name)
        && !name.eq_ignore_ascii_case("true")
        && !name.eq_ignore_ascii_case("false");
    if plain { name.to_string() } else { format!("'{}'", name.replace('\'', "''")) }
}

/// `[$]LETTERS[$]DIGITS` at `i`, with the end of it (None when it is a function name, a sheet
/// name or a longer word)
pub(crate) fn cell_ref_at(ch: &[char], i: usize) -> Option<(Pos, bool, bool, usize)> {
    let mut j = i;
    let abs_col = ch.get(j) == Some(&'$');
    if abs_col {
        j += 1;
    }
    let l0 = j;
    while j < ch.len() && ch[j].is_ascii_alphabetic() {
        j += 1;
    }
    if j == l0 || j - l0 > 3 {
        return None;
    }
    let abs_row = ch.get(j) == Some(&'$');
    if abs_row {
        j += 1;
    }
    let d0 = j;
    while j < ch.len() && ch[j].is_ascii_digit() {
        j += 1;
    }
    if j == d0 {
        return None;
    }
    if let Some(n) = ch.get(j) {
        if n.is_alphanumeric() || *n == '_' || *n == '.' || *n == '(' || *n == '!' {
            return None;
        }
    }
    let raw: String = ch[i..j].iter().filter(|c| **c != '$').collect();
    Some((Pos::parse(&raw)?, abs_col, abs_row, j))
}

pub(crate) fn put_ref(out: &mut String, p: Pos, abs_col: bool, abs_row: bool) {
    let a1 = p.a1();
    let split = a1.find(|c: char| c.is_ascii_digit()).unwrap_or(a1.len());
    let (c, r) = a1.split_at(split);
    out.push_str(&format!("{}{c}{}{r}", if abs_col { "$" } else { "" }, if abs_row { "$" } else { "" }));
}

/// The formula after a cut has moved a block of cells: the references into the block follow
/// it (a range only when the whole range is in the block), also from other sheets, and also
/// into another sheet. `own` is the sheet the formula is in; `own_moves` is true when the
/// formula's own cell is in the block, so that it lives in `spec.dst` afterwards. A reference
/// that is written without a sheet keeps pointing at the same cell. None: nothing changed.
pub fn move_refs_in(formula: &str, own: &str, own_moves: bool, spec: &MoveSpec) -> Option<String> {
    if crate::calc::is_df_formula(formula) {
        return None;
    }
    let own_after = if own_moves { spec.dst } else { own };
    let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
    let ch: Vec<char> = formula.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < ch.len() {
        if ch[i] == '"' {
            out.push('"');
            i += 1;
            while i < ch.len() {
                out.push(ch[i]);
                if ch[i] == '"' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }
        let word_before = i > 0 && (ch[i - 1].is_alphanumeric() || ch[i - 1] == '_' || ch[i - 1] == '.');
        if word_before {
            out.push(ch[i]);
            i += 1;
            continue;
        }
        // An optional sheet name in front of the reference
        let mut sheet: Option<String> = None;
        let mut ref_at = i;
        if ch[i] == '\'' {
            let mut j = i + 1;
            let mut name = String::new();
            while j < ch.len() {
                if ch[j] == '\'' {
                    if ch.get(j + 1) == Some(&'\'') {
                        name.push('\'');
                        j += 2;
                        continue;
                    }
                    break;
                }
                name.push(ch[j]);
                j += 1;
            }
            if ch.get(j + 1) == Some(&'!') {
                sheet = Some(name);
                ref_at = j + 2;
            } else {
                out.push(ch[i]);
                i += 1;
                continue;
            }
        } else if ch[i].is_alphanumeric() || ch[i] == '_' || ch[i] == '$' {
            let mut j = i;
            while j < ch.len() && (ch[j].is_alphanumeric() || ch[j] == '_' || ch[j] == '.') {
                j += 1;
            }
            if j > i && ch.get(j) == Some(&'!') {
                sheet = Some(ch[i..j].iter().collect());
                ref_at = j + 1;
            }
        }
        let Some((p1, ac1, ar1, e1)) = cell_ref_at(&ch, ref_at) else {
            if sheet.is_some() {
                // A sheet name in front of something else (`S!A:A`, `S!Name`): copy it
                out.extend(&ch[i..ref_at]);
                i = ref_at;
            } else {
                out.push(ch[i]);
                i += 1;
            }
            continue;
        };
        let second = if ch.get(e1) == Some(&':') { cell_ref_at(&ch, e1 + 1) } else { None };
        let end = second.map(|s| s.3).unwrap_or(e1);
        let ref_sheet = sheet.as_deref().unwrap_or(own);
        let hits = same(ref_sheet, spec.src);
        let moved = hits
            && spec.inside(p1)
            && second.map(|s| spec.inside(s.0)).unwrap_or(true);
        // Where the reference points at afterwards, and where the formula is
        let target = if moved { spec.dst } else { ref_sheet };
        if !moved && same(own, own_after) {
            out.extend(&ch[i..end]);
            i = end;
            continue;
        }
        if sheet.is_some() || !same(target, own_after) {
            out.push_str(&quote_sheet(target));
            out.push('!');
        }
        let np1 = if moved { spec.moved(p1) } else { p1 };
        put_ref(&mut out, np1, ac1, ar1);
        if let Some((p2, ac2, ar2, _)) = second {
            out.push(':');
            put_ref(&mut out, if moved { spec.moved(p2) } else { p2 }, ac2, ar2);
        }
        i = end;
    }
    (out != formula).then_some(out)
}

/// Cut and paste of the block `a..=b` of sheet `src` to `dr` rows and `dc` columns away in sheet
/// `dst`: every reference to it follows (the formulas of all sheets, the defined names, the
/// ranges of charts, conditional formats and data validations that lie in the block). Call it
/// before the cells are moved. Returns how many formulas changed.
pub fn retarget_refs(book: &mut Book, src: usize, a: Pos, b: Pos, dst: usize, dr: i64, dc: i64) -> usize {
    let (a, b) = (Pos::new(a.row.min(b.row), a.col.min(b.col)), Pos::new(a.row.max(b.row), a.col.max(b.col)));
    let names: Vec<String> = book.sheets.iter().map(|s| s.name.clone()).collect();
    let (Some(sn), Some(dn)) = (names.get(src), names.get(dst)) else { return 0 };
    let spec = MoveSpec { src: sn, a, b, dr, dc, dst: dn };
    let mut n = 0;
    for (si, s) in book.sheets.iter_mut().enumerate() {
        let own = names[si].as_str();
        let hits: Vec<(Pos, String)> = s
            .cells
            .iter()
            .filter_map(|(p, c)| {
                let own_moves = si == src && spec.inside(*p);
                c.formula.as_ref().and_then(|f| move_refs_in(f, own, own_moves, &spec)).map(|nf| (*p, nf))
            })
            .collect();
        for (p, nf) in hits {
            if let Some(c) = s.cells.get_mut(&p) {
                c.formula = Some(nf);
                n += 1;
            }
        }
        for d in s.names.iter_mut() {
            if let Some(nr) = move_refs_in(&d.range, own, false, &spec) {
                d.range = nr;
            }
        }
        for sh in s.shapes.iter_mut().chain(s.shapes_new.iter_mut()) {
            if let Some(ch) = sh.chart.as_mut() {
                for ser in ch.series.iter_mut() {
                    for d in [&mut ser.title, &mut ser.cat, &mut ser.val, &mut ser.x, &mut ser.size].into_iter().flatten() {
                        if let Some(nr) = move_refs_in(&d.f, own, false, &spec) {
                            d.f = nr;
                        }
                    }
                }
            }
        }
        // What lies on the cut sheet and wholly in the block goes with it, when it stays there
        if si == src && src == dst {
            let inside = |r: &(Pos, Pos)| spec.inside(r.0) && spec.inside(r.1);
            for c in s.cond.iter_mut() {
                if inside(&c.range) {
                    c.range = (spec.moved(c.range.0), spec.moved(c.range.1));
                }
            }
            for v in s.validations.iter_mut() {
                if inside(&v.range) {
                    v.range = (spec.moved(v.range.0), spec.moved(v.range.1));
                }
            }
        }
    }
    // A cut that goes to another sheet takes them along: they leave the sheet it was cut from
    // and are added to the one it goes to
    if src != dst {
        let inside = |r: &(Pos, Pos)| spec.inside(r.0) && spec.inside(r.1);
        let (mut conds, mut vals) = (Vec::new(), Vec::new());
        if let Some(s) = book.sheets.get_mut(src) {
            let (go, stay): (Vec<_>, Vec<_>) = std::mem::take(&mut s.cond).into_iter().partition(|c| inside(&c.range));
            s.cond = stay;
            conds = go;
            let (go, stay): (Vec<_>, Vec<_>) = std::mem::take(&mut s.validations).into_iter().partition(|v| inside(&v.range));
            s.validations = stay;
            vals = go;
        }
        if let Some(d) = book.sheets.get_mut(dst) {
            for mut c in conds {
                c.range = (spec.moved(c.range.0), spec.moved(c.range.1));
                d.cond.push(c);
            }
            for mut v in vals {
                v.range = (spec.moved(v.range.0), spec.moved(v.range.1));
                d.validations.push(v);
            }
        }
    }
    n
}

#[cfg(test)]
mod structured_ref_tests {
    use super::*;

    #[test]
    fn a_table_name_or_function_name_is_not_a_cell_reference() {
        let to = |p: Pos| MapRef::To(Pos::new(p.row + 1, p.col));
        assert_eq!(map_refs("SUM(Tbl1[qty])+A1", to), "SUM(Tbl1[qty])+A2");
        assert_eq!(map_refs("LOG10(A1)", to), "LOG10(A2)");
        assert_eq!(offset_refs("SUM(Tbl1[qty])+A1", 1, 0), "SUM(Tbl1[qty])+A2");
        assert_eq!(offset_refs_local("ATAN2(A1,B1)", 1, 0), "ATAN2(A2,B2)");
    }
}

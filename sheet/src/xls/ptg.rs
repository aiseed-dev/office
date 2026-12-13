//! Parsed formulas (Rgce, [MS-XLS] 2.5.198.104) turned back into formula text.
//!
//! A formula is stored as a list of tokens (Ptg, 2.5.198.25) in reverse Polish
//! order. The text is rebuilt with a stack: an operand pushes its text, an
//! operator or function pops its arguments and pushes the joined text. The
//! parentheses of the source are tokens of their own (PtgParen, 2.5.198.80),
//! so the operators need no precedence rules here.
//!
//! The text is in the form the xlsx reader keeps: English function names,
//! comma separators, A1 references, no leading `=`.

use super::ftab;

/// A SupBook record ([MS-XLS] 2.4.271) with the ExternName records after it
#[derive(Debug, Clone, Default)]
pub struct SupBook {
    /// The workbook itself (cch is 0x0401)
    pub internal: bool,
    /// Add-in functions (cch is 0x3A01)
    pub addin: bool,
    pub path: String,
    pub sheets: Vec<String>,
    /// ExternName records (2.4.105), in order
    pub names: Vec<String>,
}

/// What the tokens of a formula refer to
pub struct Ctx<'a> {
    /// Sheet names in the order of the BoundSheet8 records
    pub sheets: &'a [String],
    /// ExternSheet (2.4.106) entries: iSupBook, itabFirst, itabLast (XTI, 2.5.344)
    pub xti: &'a [(u16, u16, u16)],
    pub supbooks: &'a [SupBook],
    /// The names of the Lbl records (2.4.150), in order; PtgName counts from 1
    pub names: &'a [String],
    /// The cell a relative token (PtgRefN, PtgAreaN) is relative to: row, column
    pub base: (u32, u32),
}

const ERRS: &[(u8, &str)] = &[
    (0x00, "#NULL!"),
    (0x07, "#DIV/0!"),
    (0x0F, "#VALUE!"),
    (0x17, "#REF!"),
    (0x1D, "#NAME?"),
    (0x24, "#NUM!"),
    (0x2A, "#N/A"),
    (0x2B, "#GETTING_DATA"),
];

/// The error value of a BErr (2.5.198.2)
pub fn err_name(code: u8) -> Option<&'static str> {
    ERRS.iter().find(|(c, _)| *c == code).map(|(_, n)| *n)
}

pub fn col_letters(mut c: u32) -> String {
    let mut s = Vec::new();
    loop {
        s.push(b'A' + (c % 26) as u8);
        if c < 26 {
            break;
        }
        c = c / 26 - 1;
    }
    s.reverse();
    String::from_utf8(s).unwrap_or_default()
}

/// A sheet name as it is written in front of `!`: quoted when it holds
/// anything but letters, digits, `_` and `.`, starts with a digit, or looks
/// like a cell reference.
pub fn sheet_ref_name(n: &str) -> String {
    let plain = !n.is_empty()
        && n.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '.')
        && !n.chars().next().is_some_and(|c| c.is_ascii_digit())
        && book::Pos::parse(n).is_none()
        && !is_r1c1_like(n);
    if plain {
        n.to_string()
    } else {
        format!("'{}'", n.replace('\'', "''"))
    }
}

fn is_r1c1_like(n: &str) -> bool {
    let u = n.to_ascii_uppercase();
    let b = u.as_bytes();
    let mut i = 0;
    if b.first() == Some(&b'R') {
        i = 1;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
    }
    if i < b.len() && b[i] == b'C' {
        i += 1;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
    }
    i == b.len() && i > 0
}

struct St<'a> {
    c: &'a Ctx<'a>,
    stack: Vec<String>,
    /// External references met (the caller reports them)
    external: bool,
}

impl St<'_> {
    fn pop(&mut self) -> Result<String, String> {
        self.stack.pop().ok_or_else(|| "formula token stack is empty".to_string())
    }

    fn sheet_prefix(&mut self, ixti: u16) -> Result<Option<String>, String> {
        let Some(&(sb, first, last)) = self.c.xti.get(ixti as usize) else {
            return Err(format!("no ExternSheet entry {ixti}"));
        };
        let Some(book) = self.c.supbooks.get(sb as usize) else {
            return Err(format!("no SupBook {sb}"));
        };
        // 0xFFFF: a deleted sheet; 0xFFFE: the workbook, not a sheet (2.5.344)
        if first == 0xFFFF || last == 0xFFFF {
            return Ok(None);
        }
        if first == 0xFFFE {
            return Ok(Some(String::new()));
        }
        let name = |i: u16| -> Option<String> {
            if book.internal {
                self.c.sheets.get(i as usize).cloned()
            } else {
                book.sheets.get(i as usize).cloned()
            }
        };
        let (Some(a), Some(b)) = (name(first), name(last)) else {
            return Ok(None);
        };
        if book.internal {
            let t = if first == last {
                sheet_ref_name(&a)
            } else if sheet_ref_name(&a).starts_with('\'') || sheet_ref_name(&b).starts_with('\'') {
                format!("'{}:{}'", a.replace('\'', "''"), b.replace('\'', "''"))
            } else {
                format!("{a}:{b}")
            };
            Ok(Some(format!("{t}!")))
        } else {
            self.external = true;
            let file = book.path.rsplit(['/', '\\', '\u{3}']).next().unwrap_or("");
            let both = if first == last { a } else { format!("{a}:{b}") };
            Ok(Some(format!("'[{}]{}'!", file.replace('\'', "''"), both.replace('\'', "''"))))
        }
    }
}

fn cell_text(row: u32, col: u32, row_abs: bool, col_abs: bool) -> String {
    format!(
        "{}{}{}{}",
        if col_abs { "$" } else { "" },
        col_letters(col),
        if row_abs { "$" } else { "" },
        row + 1
    )
}

fn area_text(r1: u32, r2: u32, c1: u32, c2: u32, ra1: bool, ra2: bool, ca1: bool, ca2: bool) -> String {
    // A whole column or row: BIFF8 has 65536 rows and 256 columns
    if r1 == 0 && r2 == 0xFFFF {
        return format!(
            "{}{}:{}{}",
            if ca1 { "$" } else { "" },
            col_letters(c1),
            if ca2 { "$" } else { "" },
            col_letters(c2)
        );
    }
    if c1 == 0 && c2 == 0xFF {
        return format!(
            "{}{}:{}{}",
            if ra1 { "$" } else { "" },
            r1 + 1,
            if ra2 { "$" } else { "" },
            r2 + 1
        );
    }
    format!("{}:{}", cell_text(r1, c1, ra1, ca1), cell_text(r2, c2, ra2, ca2))
}

/// The text of a string literal
fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

/// Decompiles `rgce` (the tokens) with `extra` (the data after them: the
/// values of PtgArray, 2.5.198.59). Returns the formula text and whether an
/// external workbook was referred to.
pub fn decompile(c: &Ctx, rgce: &[u8], extra: &[u8]) -> Result<(String, bool), String> {
    let mut st = St { c, stack: Vec::new(), external: false };
    let mut r = super::rec::R::new(rgce);
    let mut ex = super::rec::R::new(extra);
    while !r.eof() {
        let ptg = r.u8();
        // The class of a token is in bits 5 and 6 (value, reference, array);
        // the text is the same for all three
        let base = if ptg >= 0x20 { (ptg & 0x1F) | 0x20 } else { ptg };
        match base {
            0x01 | 0x02 => return Err("shared formula or data table token inside a formula".into()),
            0x03..=0x0E | 0x0F | 0x10 | 0x11 => {
                let op = match base {
                    0x03 => "+",
                    0x04 => "-",
                    0x05 => "*",
                    0x06 => "/",
                    0x07 => "^",
                    0x08 => "&",
                    0x09 => "<",
                    0x0A => "<=",
                    0x0B => "=",
                    0x0C => ">=",
                    0x0D => ">",
                    0x0E => "<>",
                    0x0F => " ",
                    0x10 => ",",
                    _ => ":",
                };
                let b = st.pop()?;
                let a = st.pop()?;
                st.stack.push(format!("{a}{op}{b}"));
            }
            0x12 => {
                let a = st.pop()?;
                st.stack.push(format!("+{a}"));
            }
            0x13 => {
                let a = st.pop()?;
                st.stack.push(format!("-{a}"));
            }
            0x14 => {
                let a = st.pop()?;
                st.stack.push(format!("{a}%"));
            }
            0x15 => {
                let a = st.pop()?;
                st.stack.push(format!("({a})"));
            }
            0x16 => st.stack.push(String::new()),
            0x17 => {
                // PtgStr: ShortXLUnicodeString (2.5.198.89)
                let s = r.short_str();
                st.stack.push(quote(&s));
            }
            0x18 => return Err("extended token (structured reference or similar)".into()),
            0x19 => {
                // PtgAttr (2.5.198.33 and the ones around it)
                let flags = r.u8();
                if flags & 0x04 != 0 {
                    // PtgAttrChoose: count, then (count + 1) offsets
                    let n = r.u16() as usize;
                    r.skip((n + 1) * 2);
                } else if flags & 0x10 != 0 {
                    r.skip(2);
                    let a = st.pop()?;
                    st.stack.push(format!("SUM({a})"));
                } else {
                    // semi (volatile), if, goto, baxcel, space: 2 bytes of data
                    r.skip(2);
                }
            }
            0x1C => {
                let code = r.u8();
                st.stack.push(err_name(code).unwrap_or("#VALUE!").to_string());
            }
            0x1D => {
                let b = r.u8();
                st.stack.push(if b != 0 { "TRUE" } else { "FALSE" }.to_string());
            }
            0x1E => {
                let n = r.u16();
                st.stack.push(n.to_string());
            }
            0x1F => {
                let n = r.f64();
                st.stack.push(num_text(n));
            }
            0x20 => {
                // PtgArray: 7 reserved bytes; the values are in `extra`
                r.skip(7);
                st.stack.push(array_text(&mut ex)?);
            }
            0x21 => {
                // PtgFunc: a function with a fixed number of arguments
                let i = r.u16();
                let Some((name, Some(n))) = ftab::lookup(i) else {
                    return Err(format!("function {i:#x} is not supported"));
                };
                call(&mut st, name, n as usize)?;
            }
            0x22 => {
                // PtgFuncVar: argument count (7 bits, bit 7: command function), function (15 bits)
                let cp = r.u8();
                let tab = r.u16();
                let n = (cp & 0x7F) as usize;
                if cp & 0x80 != 0 || tab & 0x8000 != 0 {
                    return Err("command function".into());
                }
                let Some((name, _)) = ftab::lookup(tab & 0x7FFF) else {
                    return Err(format!("function {:#x} is not supported", tab & 0x7FFF));
                };
                if tab & 0x7FFF == 255 {
                    // A user defined function: the first argument is its name
                    if st.stack.len() < n || n == 0 {
                        return Err("formula token stack is empty".into());
                    }
                    let args = st.stack.split_off(st.stack.len() - n);
                    let fname = args[0].clone();
                    st.stack.push(format!("{}({})", fname, args[1..].join(",")));
                } else {
                    call(&mut st, name, n)?;
                }
            }
            0x23 => {
                // PtgName (2.5.198.76)
                let i = r.u32() as usize;
                let n = c.names.get(i.wrapping_sub(1)).filter(|s| !s.is_empty());
                match n {
                    Some(n) => st.stack.push(n.clone()),
                    None => return Err(format!("name {i} is not defined")),
                }
            }
            0x24 => {
                // PtgRef (2.5.198.84): row, column with the relative flags
                let row = r.u16() as u32;
                let cw = r.u16();
                let col = (cw & 0x3FFF) as u32;
                st.stack.push(cell_text(row, col, cw & 0x8000 == 0, cw & 0x4000 == 0));
            }
            0x25 => {
                // PtgArea (2.5.198.27)
                let (r1, r2) = (r.u16() as u32, r.u16() as u32);
                let (c1w, c2w) = (r.u16(), r.u16());
                st.stack.push(area_text(
                    r1,
                    r2,
                    (c1w & 0x3FFF) as u32,
                    (c2w & 0x3FFF) as u32,
                    c1w & 0x8000 == 0,
                    c2w & 0x8000 == 0,
                    c1w & 0x4000 == 0,
                    c2w & 0x4000 == 0,
                ));
            }
            0x26 | 0x27 | 0x28 => {
                // PtgMemArea, PtgMemErr, PtgMemNoMem: 4 unused bytes and the length of the
                // sub-expression that follows in the same token list
                r.skip(6);
            }
            0x29 => {
                // PtgMemFunc: the length of the sub-expression that follows
                r.skip(2);
            }
            0x2A => {
                r.skip(4);
                st.stack.push("#REF!".into());
            }
            0x2B => {
                r.skip(8);
                st.stack.push("#REF!".into());
            }
            0x2C => {
                // PtgRefN (2.5.198.88): offsets from the cell of the formula
                let row = r.u16();
                let cw = r.u16();
                let (br, bc) = c.base;
                let (rr, ca) = (cw & 0x8000 != 0, cw & 0x4000 != 0);
                let rowv = if rr { (br as i64 + row as i16 as i64).rem_euclid(65536) as u32 } else { row as u32 };
                let colv = if ca { (bc as i64 + (cw & 0xFF) as u8 as i8 as i64).rem_euclid(256) as u32 } else { (cw & 0xFF) as u32 };
                st.stack.push(cell_text(rowv, colv, !rr, !ca));
            }
            0x2D => {
                // PtgAreaN (2.5.198.31)
                let (rf, rl) = (r.u16(), r.u16());
                let (cf, cl) = (r.u16(), r.u16());
                let (br, bc) = c.base;
                let row = |v: u16, rel: bool| {
                    if rel { (br as i64 + v as i16 as i64).rem_euclid(65536) as u32 } else { v as u32 }
                };
                let col = |v: u16, rel: bool| {
                    if rel { (bc as i64 + (v & 0xFF) as u8 as i8 as i64).rem_euclid(256) as u32 } else { (v & 0xFF) as u32 }
                };
                let (rr1, rr2) = (cf & 0x8000 != 0, cl & 0x8000 != 0);
                let (cr1, cr2) = (cf & 0x4000 != 0, cl & 0x4000 != 0);
                st.stack.push(area_text(
                    row(rf, rr1),
                    row(rl, rr2),
                    col(cf, cr1),
                    col(cl, cr2),
                    !rr1,
                    !rr2,
                    !cr1,
                    !cr2,
                ));
            }
            0x39 => {
                // PtgNameX (2.5.198.77): a name of another workbook, or an add-in function
                let ixti = r.u16();
                let idx = r.u32() as usize;
                let &(sb, ..) = c.xti.get(ixti as usize).ok_or("no ExternSheet entry")?;
                let book = c.supbooks.get(sb as usize).ok_or("no SupBook")?;
                if book.internal {
                    match c.names.get(idx.wrapping_sub(1)).filter(|s| !s.is_empty()) {
                        Some(n) => st.stack.push(n.clone()),
                        None => return Err(format!("name {idx} is not defined")),
                    }
                } else {
                    let n = book.names.get(idx.wrapping_sub(1)).ok_or("no ExternName")?;
                    if !book.addin {
                        st.external = true;
                    }
                    st.stack.push(n.clone());
                }
            }
            0x3A => {
                // PtgRef3d (2.5.198.85)
                let ixti = r.u16();
                let row = r.u16() as u32;
                let cw = r.u16();
                let t = cell_text(row, (cw & 0x3FFF) as u32, cw & 0x8000 == 0, cw & 0x4000 == 0);
                match st.sheet_prefix(ixti)? {
                    Some(p) => st.stack.push(format!("{p}{t}")),
                    None => st.stack.push("#REF!".into()),
                }
            }
            0x3B => {
                // PtgArea3d (2.5.198.28)
                let ixti = r.u16();
                let (r1, r2) = (r.u16() as u32, r.u16() as u32);
                let (c1w, c2w) = (r.u16(), r.u16());
                let t = area_text(
                    r1,
                    r2,
                    (c1w & 0x3FFF) as u32,
                    (c2w & 0x3FFF) as u32,
                    c1w & 0x8000 == 0,
                    c2w & 0x8000 == 0,
                    c1w & 0x4000 == 0,
                    c2w & 0x4000 == 0,
                );
                match st.sheet_prefix(ixti)? {
                    Some(p) => st.stack.push(format!("{p}{t}")),
                    None => st.stack.push("#REF!".into()),
                }
            }
            0x3C => {
                r.skip(6);
                st.stack.push("#REF!".into());
            }
            0x3D => {
                r.skip(10);
                st.stack.push("#REF!".into());
            }
            other => return Err(format!("token {other:#04x} is not supported")),
        }
    }
    if st.stack.len() != 1 {
        return Err(format!("formula leaves {} values on the stack", st.stack.len()));
    }
    Ok((st.stack.pop().unwrap_or_default(), st.external))
}

fn call(st: &mut St, name: &str, n: usize) -> Result<(), String> {
    if st.stack.len() < n {
        return Err("formula token stack is empty".into());
    }
    let args = st.stack.split_off(st.stack.len() - n);
    st.stack.push(format!("{}({})", name, args.join(",")));
    Ok(())
}

/// A number as formula text: the shortest text that reads back to the same number
fn num_text(n: f64) -> String {
    if n.is_finite() && n == n.trunc() && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

/// The array constant of PtgExtraArray (2.5.198.59): columns - 1 (1 byte),
/// rows - 1 (2 bytes) and the values in row order (SerAr, 2.5.198.112)
fn array_text(ex: &mut super::rec::R) -> Result<String, String> {
    let cols = ex.u8() as usize + 1;
    let rows = ex.u16() as usize + 1;
    if rows * cols > 100_000 {
        return Err("array constant is too large".into());
    }
    let mut out = String::from("{");
    for i in 0..rows {
        if i > 0 {
            out.push(';');
        }
        for j in 0..cols {
            if j > 0 {
                out.push(',');
            }
            if ex.eof() {
                return Err("array constant is cut short".into());
            }
            match ex.u8() {
                0x00 => ex.skip(8),
                0x01 => out.push_str(&num_text(ex.f64())),
                0x02 => {
                    let s = ex.xl_str();
                    out.push_str(&quote(&s));
                }
                0x04 => {
                    out.push_str(if ex.u8() != 0 { "TRUE" } else { "FALSE" });
                    ex.skip(7);
                }
                0x10 => {
                    let e = ex.u8();
                    out.push_str(err_name(e).unwrap_or("#VALUE!"));
                    ex.skip(7);
                }
                t => return Err(format!("array element type {t:#x}")),
            }
        }
    }
    out.push('}');
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx<'a>(sheets: &'a [String], xti: &'a [(u16, u16, u16)], sb: &'a [SupBook], names: &'a [String]) -> Ctx<'a> {
        Ctx { sheets, xti, supbooks: sb, names, base: (0, 0) }
    }

    #[test]
    fn column_letters() {
        assert_eq!(col_letters(0), "A");
        assert_eq!(col_letters(25), "Z");
        assert_eq!(col_letters(26), "AA");
        assert_eq!(col_letters(255), "IV");
    }

    #[test]
    fn sums_and_operators() {
        let sheets = vec![];
        let c = ctx(&sheets, &[], &[], &[]);
        // =SUM(A1:B2)*2  : area, attr sum? use PtgFuncVar SUM with 1 argument
        let mut t = vec![0x25, 0, 0, 1, 0, 0x00, 0xC0, 0x01, 0xC0]; // PtgArea A1:B2, relative
        t.extend([0x1E, 2, 0]); // 2
        t.push(0x05); // *
        let (s, _) = decompile(&c, &t, &[]).unwrap();
        assert_eq!(s, "A1:B2*2");
        let mut t = vec![0x24, 0, 0, 0x00, 0xC0]; // PtgRef A1, both flags set = relative
        t.extend([0x22, 1, 4, 0]); // SUM, 1 argument
        let (s, _) = decompile(&c, &t, &[]).unwrap();
        assert_eq!(s, "SUM(A1)");
    }

    #[test]
    fn relative_tokens_follow_the_cell() {
        let sheets = vec![];
        let mut c = ctx(&sheets, &[], &[], &[]);
        c.base = (4, 3); // D5
        // PtgRefN with row offset -1 and column offset +1, both relative: E4
        let t = vec![0x2C, 0xFF, 0xFF, 0x01, 0xC0];
        let (s, _) = decompile(&c, &t, &[]).unwrap();
        assert_eq!(s, "E4");
    }

    #[test]
    fn three_d_reference_and_quoting() {
        let sheets = vec!["Sheet1".to_string(), "My Sheet".to_string()];
        let sb = vec![SupBook { internal: true, ..Default::default() }];
        let xti = vec![(0u16, 1u16, 1u16)];
        let c = ctx(&sheets, &xti, &sb, &[]);
        let t = vec![0x3A, 0, 0, 2, 0, 1, 0xC0];
        let (s, _) = decompile(&c, &t, &[]).unwrap();
        assert_eq!(s, "'My Sheet'!B3");
    }

    #[test]
    fn strings_and_arrays() {
        let sheets = vec![];
        let c = ctx(&sheets, &[], &[], &[]);
        let t = vec![0x17, 2, 0, b'a', b'"'];
        assert_eq!(decompile(&c, &t, &[]).unwrap().0, "\"a\"\"\"");
        // {1,2} : one row, two columns
        let t = vec![0x40, 0, 0, 0, 0, 0, 0, 0];
        let mut ex = vec![1u8, 0, 0];
        ex.push(1);
        ex.extend(1f64.to_le_bytes());
        ex.push(1);
        ex.extend(2f64.to_le_bytes());
        assert_eq!(decompile(&c, &t, &ex).unwrap().0, "{1,2}");
    }

    #[test]
    fn whole_columns() {
        assert_eq!(area_text(0, 0xFFFF, 0, 0, true, true, true, true), "$A:$A");
        assert_eq!(area_text(0, 4, 0, 0xFF, false, false, false, false), "1:5");
    }
}

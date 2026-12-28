//! **Defined names that are not a plain area**: a constant, a formula, a structured reference,
//! several areas. The model keeps them as the `<definedName>` text of the file
//! (`Book::names_raw`, ECMA-376 18.2.5). Here they are read for the files that hold a name and its
//! formula: `.sheet.adoc` and ods.
//!
//! Left out: hidden names, macro names, the `_xlnm.` names (the sheet has its own places for
//! print areas and titles), names that point at nothing (`#REF!`) and names that read another
//! workbook (`[1]Sheet1!A1`). The comment of a name is not given either.

use crate::Book;
use quick_xml::events::Event;

/// A name of `Book::names_raw` that other files can hold
#[derive(Debug, Clone, PartialEq)]
pub struct RawName {
    pub name: String,
    /// The sheet the name is of (its place in `Book::sheets`); None for the whole workbook
    pub sheet: Option<usize>,
    /// What the name stands for, without the leading `=`
    pub body: String,
}

fn read(raw: &str) -> Option<RawName> {
    let mut r = quick_xml::Reader::from_str(raw);
    let mut name = None;
    let mut sheet = None;
    let mut body = String::new();
    loop {
        match r.read_event() {
            Ok(Event::Start(e)) => {
                for a in e.attributes().flatten() {
                    let v = a.unescape_value().ok()?.into_owned();
                    match a.key.as_ref() {
                        b"name" => name = Some(v),
                        b"localSheetId" => sheet = Some(v.parse().ok()?),
                        b"hidden" | b"function" | b"vbProcedure" | b"xlm" if v == "1" || v == "true" => return None,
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
    // A row of the table is one line
    let body = body.replace("\r\n", " ").replace(['\r', '\n'], " ").trim().to_string();
    let usable = !name.starts_with("_xlnm.") && !body.is_empty() && !body.contains("#REF!") && !reads_another_book(&body);
    usable.then_some(RawName { name, sheet, body })
}

/// `[1]Sheet1!A1`: a number in brackets that does not follow the name of a table
fn reads_another_book(f: &str) -> bool {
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

/// The names of [`Book::names_raw`] with their formulas. A name of a sheet that is no longer
/// there is left out
pub fn raw_names(book: &Book) -> Vec<RawName> {
    let place = |k: usize| match book.file_sheets.get(k) {
        // The number counts the sheets of the file that was read
        Some(id) => book.sheets.iter().position(|s| s.file_id == Some(*id)),
        None => (k < book.sheets.len()).then_some(k),
    };
    book.names_raw
        .iter()
        .filter_map(|r| read(r))
        .filter_map(|r| match r.sheet {
            Some(k) => place(k).map(|at| RawName { sheet: Some(at), ..r }),
            None => Some(r),
        })
        .collect()
}

/// Puts names read from a file into [`Book::names_raw`]. The sheets are numbered as those of a
/// file that was read, so that a name follows its sheet when sheets move
pub fn keep_raw_names(book: &mut Book, names: Vec<RawName>) {
    let esc = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;");
    if names.iter().any(|n| n.sheet.is_some()) {
        let mut ids = vec![None; book.sheets.len()];
        book.last_file_id = crate::fill_sheet_ids(&mut ids, 0);
        for (s, id) in book.sheets.iter_mut().zip(&ids) {
            s.file_id = *id;
        }
        book.file_sheets = ids.into_iter().flatten().collect();
    }
    for n in names {
        let local = n.sheet.map_or(String::new(), |at| format!(" localSheetId=\"{at}\""));
        book.names_raw.push(format!("<definedName name=\"{}\"{local}>{}</definedName>", esc(&n.name), esc(&n.body)));
    }
}

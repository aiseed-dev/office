//! **Defined names that are not a plain area**: a constant, a formula, a structured reference,
//! several areas. The model keeps them as the `<definedName>` text of the file
//! (`Book::names_raw`, ECMA-376 18.2.5). The workbook text holds them as rows of the
//! `[.names]` table whose `range` is `=formula`, as "Refers to" shows them.
//!
//! Not written: hidden names, macro names, the `_xlnm.` names (the sheet has its own places for
//! print areas and titles), names that point at nothing (`#REF!`) and names that read another
//! workbook (`[1]Sheet1!A1`). The comment of a name is not written either.

use book::{Book, DefinedName};
use quick_xml::events::Event;
use std::borrow::Cow;

/// A name of `names_raw` that the text can hold
struct Raw {
    name: String,
    /// The `localSheetId`: the sheet the name is of
    sheet: Option<usize>,
    body: String,
}

fn read(raw: &str) -> Option<Raw> {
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
    usable.then_some(Raw { name, sheet, body })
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
        if digits > 0 && c.get(i + 1 + digits) == Some(&']') {
            return true;
        }
    }
    false
}

/// The book with those names in the list of their sheet (a name of the whole workbook goes to
/// the first sheet), as the writer of the text takes them
pub(super) fn lower(book: &Book) -> Cow<'_, Book> {
    if book.names_raw.iter().all(|r| read(r).is_none()) {
        return Cow::Borrowed(book);
    }
    let mut out = book.clone();
    for r in book.names_raw.iter().filter_map(|r| read(r)) {
        // The number counts the sheets of the file that was read
        let at = match r.sheet {
            Some(k) => match book.file_sheets.get(k) {
                Some(id) => match book.sheets.iter().position(|s| s.file_id == Some(*id)) {
                    Some(at) => at,
                    None => continue,
                },
                None => k,
            },
            None => 0,
        };
        if let Some(s) = out.sheets.get_mut(at) {
            s.names.push(DefinedName { name: r.name, range: format!("={}", r.body), scoped: r.sheet.is_some() });
        }
    }
    out.names_raw.clear();
    Cow::Owned(out)
}

/// The reverse: the rows with `=formula` leave the lists of the sheets for `names_raw`
pub(super) fn lift(book: &mut Book) {
    let esc = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;");
    let mut scoped = false;
    for (at, s) in book.sheets.iter_mut().enumerate() {
        s.names.retain(|n| {
            let Some(body) = n.range.strip_prefix('=') else { return true };
            let local = if n.scoped { format!(" localSheetId=\"{at}\"") } else { String::new() };
            scoped |= n.scoped;
            book.names_raw.push(format!("<definedName name=\"{}\"{local}>{}</definedName>", esc(&n.name), esc(body)));
            false
        });
    }
    // Numbered as a file that was read, so that the names follow their sheet when sheets move
    if scoped {
        let mut ids = vec![None; book.sheets.len()];
        book.last_file_id = book::fill_sheet_ids(&mut ids, 0);
        for (s, id) in book.sheets.iter_mut().zip(&ids) {
            s.file_id = *id;
        }
        book.file_sheets = ids.into_iter().flatten().collect();
    }
}

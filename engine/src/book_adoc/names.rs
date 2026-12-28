//! The defined names that are not a plain area ([`book::raw_names`]) as rows of the `[.names]`
//! table whose `range` is `=formula`, as "Refers to" shows them.

use book::{Book, DefinedName, RawName};
use std::borrow::Cow;

/// The book with those names in the list of their sheet (a name of the whole workbook goes to
/// the first sheet), as the writer of the text takes them
pub(super) fn lower(book: &Book) -> Cow<'_, Book> {
    let names = book::raw_names(book);
    if names.is_empty() {
        return Cow::Borrowed(book);
    }
    let mut out = book.clone();
    for r in names {
        if let Some(s) = out.sheets.get_mut(r.sheet.unwrap_or(0)) {
            s.names.push(DefinedName { name: r.name, range: format!("={}", r.body), scoped: r.sheet.is_some() });
        }
    }
    out.names_raw.clear();
    Cow::Owned(out)
}

/// The reverse: the rows with `=formula` leave the lists of the sheets for `names_raw`
pub(super) fn lift(book: &mut Book) {
    let mut names = Vec::new();
    for (at, s) in book.sheets.iter_mut().enumerate() {
        s.names.retain(|n| {
            let Some(body) = n.range.strip_prefix('=') else { return true };
            names.push(RawName { name: n.name.clone(), sheet: n.scoped.then_some(at), body: body.to_string() });
            false
        });
    }
    book::keep_raw_names(book, names);
}

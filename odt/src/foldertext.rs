//! The text of the files the folder search reads (docx, doc, odt, xlsx, xls, ods and the
//! rest as the replace in all files reads them). The app (`ui::foldersearch`) and the Python
//! function `officework.search` share this, so that both find the same files.

use std::path::Path;

/// The text of a word-processor file: docx and doc through ooxml, the rest as the folder-wide
/// replace reads them, so that the search finds every file the replace changes.
pub fn extract_doc(p: &Path) -> Option<String> {
    let e = p.extension().and_then(|x| x.to_str())?.to_ascii_lowercase();
    if e == "ott" {
        return Some(crate::read(std::io::Cursor::new(std::fs::read(p).ok()?)).ok()?.0.body_text());
    }
    // A template and a document with macros hold their text in the same way
    if !matches!(e.as_str(), "docx" | "docm" | "dotx" | "dotm" | "doc") {
        return crate::replace::text_of(p);
    }
    let bytes = std::fs::read(p).ok()?;
    let (doc, _) = if e == "doc" {
        ooxml::word97::read(std::io::Cursor::new(bytes)).ok()?
    } else {
        // Search also finds text in what can be read of a damaged file; nothing is written
        ooxml::read_damaged(std::io::Cursor::new(bytes)).ok()?
    };
    Some(doc.body_text())
}

/// The text of a workbook, one line for each row of a sheet (so that the line number of a hit
/// is near the row of the cell). Other files (docx, odt) are read as the replace reads them.
pub fn extract_sheet(p: &Path) -> Option<String> {
    let e = p.extension().and_then(|x| x.to_str())?.to_ascii_lowercase();
    let f = std::fs::File::open(p).ok()?;
    let f = std::io::BufReader::new(f);
    let book = match e.as_str() {
        "xlsx" | "xlsm" | "xltx" | "xltm" => sheet::xlsx::read_damaged(f).ok()?.0,
        "xls" => sheet::xls::read(f).ok()?.0,
        "ods" | "ots" => sheet::ods::read(f).ok()?.0,
        _ => return crate::replace::text_of(p),
    };
    let mut out = String::new();
    for sh in &book.sheets {
        out.push_str(&format!("[{}]\n", sh.name));
        let (rows, cols) = sh.extent();
        for r in 0..rows {
            let mut line = String::new();
            for c in 0..cols {
                let v = sh.get(book::Pos::new(r, c)).map(|x| x.value.display()).unwrap_or_default();
                if !line.is_empty() {
                    line.push('\t');
                }
                line.push_str(&v);
            }
            out.push_str(line.trim_end());
            out.push('\n');
        }
    }
    Some(out)
}

/// A workbook is read as cells, any other file as a document.
pub fn extract_any(p: &Path) -> Option<String> {
    let e = p.extension().and_then(|x| x.to_str()).map(|x| x.to_ascii_lowercase());
    match e.as_deref() {
        Some("xlsx" | "xlsm" | "xltx" | "xltm" | "xls" | "ods" | "ots") => extract_sheet(p),
        _ => extract_doc(p),
    }
}

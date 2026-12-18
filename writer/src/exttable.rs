//! The rows of the `table::` tables of a text document.
//!
//! `table::売上.parquet[]` names a Parquet file in the folder of the document (or under it).
//! The text of the document does not hold the rows. When the document is opened, shown as
//! pages or turned into another format, the file is read and the first rows are put in the
//! table (`typeset::fill_external_tables`). The rows are for showing: saving as `.adoc`
//! writes the line again and never the rows.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

/// A table that was read, with what the file looked like then
struct Entry {
    path: PathBuf,
    len: u64,
    modified: Option<SystemTime>,
    data: Arc<book::DataTable>,
}

/// The tables read last. The pages of a text are made again at each keystroke, and reading
/// a file again each time would make the typing slow.
static CACHE: Mutex<Vec<Entry>> = Mutex::new(Vec::new());

/// A file over this many bytes is not kept for the next time (the table in memory is many times
/// the size of the file)
const KEEP_BYTES: u64 = 64 << 20;

const KEEP_TABLES: usize = 4;

fn load(dir: &Path, rel: &str) -> Result<Arc<book::DataTable>, String> {
    let path = dir.join(rel);
    let stamp = std::fs::metadata(&path).ok().map(|m| (m.len(), m.modified().ok()));
    if let Some((len, modified)) = stamp {
        let cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(e) = cache.iter().find(|e| e.path == path && e.len == len && e.modified == modified) {
            return Ok(e.data.clone());
        }
    }
    let data = Arc::new(pivot::parquet::load_data_table(dir, rel, false)?);
    if let Some((len, modified)) = stamp.filter(|(len, _)| *len <= KEEP_BYTES) {
        let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        cache.retain(|e| e.path != path);
        if cache.len() >= KEEP_TABLES {
            cache.remove(0);
        }
        cache.push(Entry { path, len, modified, data: data.clone() });
    }
    Ok(data)
}

/// Reads the files of the `table::` tables of the documents that the text `file` holds, and
/// puts their rows in the tables. Returns what could not be read, one thing per line.
pub(crate) fn fill(docs: &mut [typeset::Document], file: &Path) -> Vec<String> {
    let dir = match file.parent() {
        Some(d) if !d.as_os_str().is_empty() => d,
        _ => Path::new("."),
    };
    let mut notes = Vec::new();
    for d in docs.iter_mut() {
        notes.extend(typeset::fill_external_tables(d, |e| load(dir, &e.target)));
    }
    notes
}

/// Is the table at this number (counted among the tables of the document) one that is read
/// from a file? Its cells are not edited.
pub(crate) fn is_external(doc: &typeset::Document, table: usize) -> bool {
    doc.tables().nth(table).is_some_and(|t| t.external.is_some())
}

//! The folder search for Python (`officework.search`). It runs the same code as the dialog
//! "Search a folder" of the app: `face::search::walk` with the extractors of `odt::foldertext`.

use pyo3::prelude::*;

/// One hit: (line, text, spans as character offsets of `text`, near)
type PyHit = (u32, String, Vec<(usize, usize)>, bool);
/// One file: (path, size in bytes, modified time in seconds since 1970 or None, near, hits)
type PyFile = (String, u64, Option<f64>, bool, Vec<PyHit>);
/// The counts: (looked, matched, hits, unread, cut)
type PyTally = (usize, usize, usize, usize, bool);

/// Searches a folder and returns the files in the order of the dialog, with the counts.
#[pyfunction]
#[pyo3(signature = (folder, query, fuzzy = true, case = false, files = "", max_files = 4000, max_hits = 3000))]
fn search_folder(
    py: Python<'_>,
    folder: &str,
    query: &str,
    fuzzy: bool,
    case: bool,
    files: &str,
    max_files: usize,
    max_hits: usize,
) -> PyResult<(Vec<PyFile>, PyTally)> {
    let dir = std::path::PathBuf::from(folder);
    if !dir.is_dir() {
        return Err(pyo3::exceptions::PyNotADirectoryError::new_err(format!("not a folder: {folder}")));
    }
    let mode = if fuzzy { face::search::Match::Fuzzy } else { face::search::Match::Exact };
    let opt = face::fuzzy::Opt { case, smart: fuzzy };
    let parsed = face::fuzzy::parse(query, opt);
    let (found, t) = py.detach(|| {
        let q = face::search::Query {
            term: query.to_string(),
            glob: files.to_string(),
            case,
            mode,
            max_files,
            max_hits,
            extract: &odt::foldertext::extract_any,
        };
        face::search::walk(&dir, &q)
    });
    let out = found
        .into_iter()
        .map(|f| {
            let hits = f
                .hits
                .iter()
                .map(|h| {
                    let spans = face::fuzzy::highlights(&h.text, &parsed, opt)
                        .into_iter()
                        .map(|r| (h.text[..r.start].chars().count(), h.text[..r.end].chars().count()))
                        .collect();
                    (h.line, h.text.clone(), spans, h.near)
                })
                .collect();
            let secs = f
                .mtime
                .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs_f64());
            (f.path.to_string_lossy().to_string(), f.size, secs, f.near, hits)
        })
        .collect();
    Ok((out, (t.looked, t.matched, t.hits, t.unread, t.cut)))
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(search_folder, m)?)
}

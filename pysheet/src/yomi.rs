//! The reading dictionary for Python: `officework.yomi(text)` and `officework.yomi_parts(text)`.
//! They run the same code as the "Furigana" button of the app (`lang::ja::yomi`).

use pyo3::exceptions::PyRuntimeError;
use pyo3::prelude::*;

const NOT_INSTALLED: &str = "the reading dictionary is not installed: install the package officework-yomi, \
    or put officework-yomi.bin in ~/.local/share/officework/yomi/ (or name it in OFFICEWORK_YOMI)";

fn dictionary() -> PyResult<&'static lang::ja::yomi::Yomi> {
    lang::ja::yomi::global().ok_or_else(|| PyRuntimeError::new_err(NOT_INSTALLED))
}

/// The reading of `text` in hiragana. A kanji that the dictionary does not know stays as it is.
#[pyfunction]
fn yomi(py: Python<'_>, text: &str) -> PyResult<String> {
    let y = dictionary()?;
    Ok(py.detach(|| {
        let mut s = String::new();
        for p in y.parts(text) {
            if p.known {
                s.push_str(&p.reading);
            } else {
                s.push_str(&text[p.range]);
            }
        }
        s
    }))
}

/// The pieces of `text` as (surface, reading) pairs. The reading is "" for a kanji that
/// the dictionary does not know.
#[pyfunction]
fn yomi_parts(py: Python<'_>, text: &str) -> PyResult<Vec<(String, String)>> {
    let y = dictionary()?;
    Ok(py.detach(|| y.parts(text).into_iter().map(|p| (text[p.range].to_string(), p.reading)).collect()))
}

/// The path of the dictionary file that is in use, or None.
#[pyfunction]
fn yomi_path() -> Option<String> {
    lang::ja::yomi::search_paths().into_iter().find(|p| p.is_file()).map(|p| p.display().to_string())
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(yomi, m)?)?;
    m.add_function(wrap_pyfunction!(yomi_parts, m)?)?;
    m.add_function(wrap_pyfunction!(yomi_path, m)?)?;
    Ok(())
}

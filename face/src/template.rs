//! **Templates** (the files File > New from template lists, and the files that open as a
//! new untitled document).
//!
//! A template is a file of the template type of a format: `.dotx` (Word), `.ott` (ODF text),
//! `.xltx` (Excel) and `.ots` (ODF spreadsheet). It is read by the reader of its document
//! format; only the declared type differs (ECMA-376 Part 1, 11.3 and 15.2.12 for the OOXML
//! content types, ODF 1.3 Part 3, 3.1 for the template mimetypes). This module is not the
//! folder format file `テンプレート.toml` (the look of the `.adoc` of a folder).

use std::path::{Path, PathBuf};

/// The extensions of the template types of text documents
pub const TEXT: &[&str] = &["dotx", "ott"];
/// The extensions of the template types of spreadsheets
pub const SHEET: &[&str] = &["xltx", "ots"];

/// Whether the path names a template (the extension decides, as for every kind of file)
pub fn is_template(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        TEXT.iter().chain(SHEET).any(|x| e.eq_ignore_ascii_case(x))
    })
}

/// The folder of the templates of the user: `templates` in the folder of the settings
pub fn user_dir() -> PathBuf {
    lang::config_dir().join("templates")
}

/// The templates of the extensions `exts` that File > New from template lists: those of the
/// folder being worked in (`folder`), then those of the user's folder. Hidden files and a file
/// that appears twice are left out; each folder is sorted by name.
pub fn list(exts: &[&str], folder: Option<&Path>) -> Vec<PathBuf> {
    list_in(exts, folder, &user_dir())
}

/// [`list`] with the user's folder given (the tests use their own)
pub fn list_in(exts: &[&str], folder: Option<&Path>, user: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for dir in folder.into_iter().chain(std::iter::once(user)) {
        let Ok(rd) = std::fs::read_dir(dir) else { continue };
        let mut found: Vec<PathBuf> = rd
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| p.is_file())
            .filter(|p| {
                let hidden = p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with('.') || n.starts_with("~$"));
                let ok = p.extension().and_then(|e| e.to_str()).is_some_and(|e| exts.iter().any(|x| e.eq_ignore_ascii_case(x)));
                ok && !hidden
            })
            .collect();
        found.sort_by_key(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()));
        for p in found {
            if !out.contains(&p) {
                out.push(p);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_four_template_types_are_templates_and_the_documents_are_not() {
        for n in ["a.dotx", "a.OTT", "b.xltx", "b.ots"] {
            assert!(is_template(Path::new(n)), "{n}");
        }
        for n in ["a.docx", "a.odt", "b.xlsx", "b.ods", "テンプレート.toml"] {
            assert!(!is_template(Path::new(n)), "{n}");
        }
    }

    #[test]
    fn the_list_has_the_folder_first_then_the_user_folder_without_hidden_files() {
        let base = std::env::temp_dir().join(format!("jo-template-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (here, user) = (base.join("here"), base.join("user"));
        std::fs::create_dir_all(&here).unwrap();
        std::fs::create_dir_all(&user).unwrap();
        for f in ["b.dotx", "a.ott", "c.docx", ".h.dotx", "~$x.dotx", "n.xltx"] {
            std::fs::write(here.join(f), "x").unwrap();
        }
        std::fs::write(user.join("u.dotx"), "x").unwrap();
        let got = list_in(TEXT, Some(&here), &user);
        let names: Vec<String> = got.iter().map(|p| p.file_name().unwrap().to_string_lossy().to_string()).collect();
        assert_eq!(names, ["a.ott", "b.dotx", "u.dotx"]);
        // The same folder given twice lists a file once
        assert_eq!(list_in(TEXT, Some(&user), &user).len(), 1);
        let _ = std::fs::remove_dir_all(&base);
    }
}

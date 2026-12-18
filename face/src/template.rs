//! **Templates** (the files File > New from template lists, and the files that open as a
//! new untitled document).
//!
//! A template is a file of the template type of a format: `.dotx` (Word), `.ott` (ODF text),
//! `.xltx` (Excel) and `.ots` (ODF spreadsheet). It is read by the reader of its document
//! format; only the declared type differs (ECMA-376 Part 1, 11.3 and 15.2.12 for the OOXML
//! content types, ODF 1.3 Part 3, 3.1 for the template mimetypes).
//!
//! A plain `.adoc` or `.md` kept in a `テンプレート` folder is a template too (DESIGN, "テンプレートと
//! 書式を分ける", 2026-12-14). It holds the content only and names the format it uses with
//! `:書式: 名前` (`書式: 名前` in the front matter of an `.md`). It is listed for the text apps (`PLAIN_TEXT`) and only from a `テンプレート`
//! folder, because an `.adoc` anywhere else is a document. This module is not the formats
//! (`書式/名前.toml`, the look of the `.adoc` of a folder; see `typeset::theme`).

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

/// The extensions of a template that is a plain text file (kept in a `テンプレート` folder only)
pub const PLAIN_TEXT: &[&str] = &["adoc", "md"];

/// The name of the folder that holds templates, in the folder being worked in and in the
/// settings folder
pub const FOLDER: &str = "テンプレート";

/// The folder of the templates of the user: `テンプレート` in the folder of the settings
pub fn user_dir() -> PathBuf {
    lang::config_dir().join(FOLDER)
}

/// The templates that File > New from template lists: for the extensions `exts` (template
/// types) those in the folder being worked in (`folder`) and in its `テンプレート` folder, then
/// those in the user's folder; for the extensions `plain` (plain text) only those in a
/// `テンプレート` folder. Hidden files and a file that appears twice are left out; each folder
/// is sorted by name.
pub fn list(exts: &[&str], plain: &[&str], folder: Option<&Path>) -> Vec<PathBuf> {
    list_in(exts, plain, folder, &user_dir())
}

/// [`list`] with the user's folder given (the tests use their own)
pub fn list_in(exts: &[&str], plain: &[&str], folder: Option<&Path>, user: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    let mut places: Vec<(PathBuf, bool)> = Vec::new();
    if let Some(f) = folder {
        places.push((f.to_path_buf(), false));
        places.push((f.join(FOLDER), true));
    }
    places.push((user.to_path_buf(), true));
    for (dir, is_template_folder) in places {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        let mut found: Vec<PathBuf> = rd
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| p.is_file())
            .filter(|p| {
                let hidden = p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with('.') || n.starts_with("~$"));
                let has = |list: &[&str]| p.extension().and_then(|e| e.to_str()).is_some_and(|e| list.iter().any(|x| e.eq_ignore_ascii_case(x)));
                (has(exts) || (is_template_folder && has(plain))) && !hidden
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

/// Whether a template is a plain text one (an `.adoc` or an `.md`)
pub fn is_plain_text(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| PLAIN_TEXT.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_four_template_types_are_templates_and_the_documents_are_not() {
        for n in ["a.dotx", "a.OTT", "b.xltx", "b.ots"] {
            assert!(is_template(Path::new(n)), "{n}");
        }
        for n in ["a.docx", "a.odt", "b.xlsx", "b.ods", "書式.toml"] {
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
        let got = list_in(TEXT, &[], Some(&here), &user);
        let names: Vec<String> = got.iter().map(|p| p.file_name().unwrap().to_string_lossy().to_string()).collect();
        assert_eq!(names, ["a.ott", "b.dotx", "u.dotx"]);
        // The same folder given twice lists a file once
        assert_eq!(list_in(TEXT, &[], Some(&user), &user).len(), 1);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn an_adoc_or_md_is_a_template_only_in_a_template_folder() {
        let base = std::env::temp_dir().join(format!("jo-template-adoc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (here, user) = (base.join("here"), base.join("user"));
        std::fs::create_dir_all(here.join(FOLDER)).unwrap();
        std::fs::create_dir_all(&user).unwrap();
        std::fs::write(here.join("memo.adoc"), "x").unwrap();
        std::fs::write(here.join(FOLDER).join("通知.adoc"), "x").unwrap();
        std::fs::write(here.join(FOLDER).join("報告.dotx"), "x").unwrap();
        std::fs::write(user.join("共通.adoc"), "x").unwrap();
        std::fs::write(here.join(FOLDER).join("連絡.md"), "x").unwrap();
        std::fs::write(here.join("README.md"), "x").unwrap();
        let names = |plain: &[&str]| -> Vec<String> {
            list_in(TEXT, plain, Some(&here), &user)
                .iter()
                .map(|p| p.file_name().unwrap().to_string_lossy().to_string())
                .collect()
        };
        assert_eq!(names(PLAIN_TEXT), ["報告.dotx", "通知.adoc", "連絡.md", "共通.adoc"]);
        // A spreadsheet app lists no adoc
        assert_eq!(names(&[]), ["報告.dotx"]);
        assert!(is_plain_text(Path::new("a.ADOC")) && is_plain_text(Path::new("a.md")) && !is_plain_text(Path::new("a.dotx")));
        let _ = std::fs::remove_dir_all(&base);
    }
}

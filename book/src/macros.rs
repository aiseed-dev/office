//! Macros that a file carries. officework never runs them (DESIGN "決め: ODF を先にする",
//! "開く=実行しない"), and its writers do not write them: a save would drop them. The
//! readers look for them with these functions and keep the result in the model
//! (`Book::macro_parts`, `Document::macro_parts`), so that the open and the save can both
//! say so.
//!
//! A save into a macro-enabled format (`.docm`, `.dotm`, `.xlsm`, `.xltm`) is the exception
//! for VBA: the project parts are carried over byte for byte (never run). The writers learn
//! the target from [`with_target`], which a caller wraps around the save.

use std::cell::RefCell;
use std::path::Path;

thread_local! {
    static TARGET_EXT: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Runs `f` (a save) with the file being saved to `path`: the OOXML writers keep the VBA
/// project when its extension is macro-enabled. Outside this call a writer drops the project.
pub fn with_target<T>(path: &Path, f: impl FnOnce() -> T) -> T {
    let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase());
    let prev = TARGET_EXT.with(|c| c.replace(ext));
    let r = f();
    TARGET_EXT.with(|c| *c.borrow_mut() = prev);
    r
}

/// The same as [`with_target`] for a caller that cannot wrap its save in a closure: the
/// target is in force until the guard is dropped
pub struct TargetGuard(Option<String>);

impl TargetGuard {
    pub fn new(path: &Path) -> Self {
        let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase());
        TargetGuard(TARGET_EXT.with(|c| c.replace(ext)))
    }
}

impl Drop for TargetGuard {
    fn drop(&mut self) {
        let prev = self.0.take();
        TARGET_EXT.with(|c| *c.borrow_mut() = prev);
    }
}

/// The lower-case extension of the file the save in progress writes to (set by
/// [`with_target`] or [`TargetGuard`]), `None` outside a save. The ODF writers read it to
/// write the template types (`.ott`, `.ots`).
pub fn target_extension() -> Option<String> {
    TARGET_EXT.with(|c| c.borrow().clone())
}

/// True when the save in progress goes to a macro-enabled extension
pub fn keep_vba() -> bool {
    TARGET_EXT.with(|c| c.borrow().as_deref().is_some_and(|e| matches!(e, "docm" | "dotm" | "xlsm" | "xltm")))
}

const WORD_DOC: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml";
const WORD_DOC_M: &str = "application/vnd.ms-word.document.macroEnabled.main+xml";
const WORD_TMPL: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml.template.main+xml";
const WORD_TMPL_M: &str = "application/vnd.ms-word.template.macroEnabledTemplate.main+xml";
const XL_BOOK: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml";
const XL_BOOK_M: &str = "application/vnd.ms-excel.sheet.macroEnabled.main+xml";
const XL_TMPL: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.template.main+xml";
const XL_TMPL_M: &str = "application/vnd.ms-excel.template.macroEnabled.main+xml";

/// The main part's content type in `ct`, set for the target of the save in progress: the
/// macro-enabled type for `.docm` `.dotm` `.xlsm` `.xltm` (Word and Excel refuse the plain
/// type under these extensions), the plain type in every other case (a project is not written
/// there).
pub fn retarget_main_type(ct: &str) -> String {
    let ext = TARGET_EXT.with(|c| c.borrow().clone()).unwrap_or_default();
    let mut ct = ct.to_string();
    let (pairs, to): (&[(&str, &str)], Option<&str>) = match ext.as_str() {
        "docm" => (&[(WORD_DOC, WORD_DOC_M), (WORD_TMPL, WORD_DOC_M), (WORD_TMPL_M, WORD_DOC_M)], None),
        "dotm" => (&[(WORD_TMPL, WORD_TMPL_M), (WORD_DOC, WORD_TMPL_M), (WORD_DOC_M, WORD_TMPL_M)], None),
        "xlsm" => (&[(XL_BOOK, XL_BOOK_M), (XL_TMPL, XL_BOOK_M), (XL_TMPL_M, XL_BOOK_M)], None),
        "xltm" => (&[(XL_TMPL, XL_TMPL_M), (XL_BOOK, XL_TMPL_M), (XL_BOOK_M, XL_TMPL_M)], None),
        // A template (ECMA-376 Part 1, 11.3 / 15.2.12 content types) is the same package with
        // the template main type
        "dotx" => (&[(WORD_DOC, WORD_TMPL), (WORD_DOC_M, WORD_TMPL), (WORD_TMPL_M, WORD_TMPL)], None),
        "xltx" => (&[(XL_BOOK, XL_TMPL), (XL_BOOK_M, XL_TMPL), (XL_TMPL_M, XL_TMPL)], None),
        // Any other target is a plain document: what was opened from a template or a
        // macro-enabled file is written with the document type
        _ => (
            &[
                (WORD_DOC_M, WORD_DOC),
                (WORD_TMPL_M, WORD_DOC),
                (WORD_TMPL, WORD_DOC),
                (XL_BOOK_M, XL_BOOK),
                (XL_TMPL_M, XL_BOOK),
                (XL_TMPL, XL_BOOK),
            ],
            None,
        ),
    };
    let _ = to;
    for (from, to) in pairs {
        ct = ct.replace(from, to);
    }
    ct
}

/// The macros of an OpenDocument package: `names` are the file names of the zip, `texts` the
/// text of `META-INF/manifest.xml`, `content.xml` and `styles.xml` (any of them may be
/// absent). Returns what was found, without repeats: `basic` (the `Basic/` and `Dialogs/`
/// libraries), `python` (the `Scripts/` folder) and `event-listener` (a document or a
/// control that calls a macro: `office:event-listeners`, `script:event-listener` or a
/// `vnd.sun.star.script:` link).
pub fn odf(names: &[&str], texts: &[&str]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut put = |s: &str| {
        if !out.iter().any(|x| x == s) {
            out.push(s.to_string());
        }
    };
    for n in names {
        if n.starts_with("Basic/") || n.starts_with("Dialogs/") {
            put("basic");
        } else if n.starts_with("Scripts/") {
            put("python");
        }
    }
    for t in texts {
        if t.contains("manifest:full-path=\"Basic/") || t.contains("manifest:full-path=\"Dialogs/") {
            put("basic");
        }
        if t.contains("manifest:full-path=\"Scripts/") {
            put("python");
        }
        if t.contains("<office:event-listeners") || t.contains("<script:event-listener") || t.contains("vnd.sun.star.script:") {
            put("event-listener");
        }
    }
    out
}

/// The macros of an Office Open XML package (docx, xlsx): the VBA project
/// (`vbaProject.bin`), the Excel 4 macro sheets, and a content type that says macro-enabled
/// (the `.docm` and `.xlsm` types) in `[Content_Types].xml`. Returns `vba` once when any is
/// there.
pub fn ooxml(names: &[&str], content_types: &str) -> Vec<String> {
    let found = names.iter().any(|n| {
        let l = n.to_ascii_lowercase();
        l.ends_with("vbaproject.bin") || l.ends_with("vbadata.xml") || l.contains("/macrosheets/")
    }) || content_types.contains("macroEnabled");
    if found {
        vec!["vba".to_string()]
    } else {
        Vec::new()
    }
}

/// The one line that says what the parts are, for the notes of a reader and a writer
pub fn describe(parts: &[String]) -> String {
    let what: Vec<&str> = parts
        .iter()
        .map(|p| match p.as_str() {
            "basic" => "Basic",
            "python" => "Python",
            "event-listener" => "event listeners",
            "vba" => "VBA",
            other => other,
        })
        .collect();
    what.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_odf_package_with_libraries_and_listeners_is_found() {
        assert!(odf(&["content.xml", "mimetype"], &["<office:scripts/>"]).is_empty());
        assert_eq!(odf(&["Basic/Standard/Module1.xml", "Basic/script-lc.xml"], &[]), vec!["basic"]);
        assert_eq!(odf(&["Scripts/python/a.py"], &[]), vec!["python"]);
        let c = "<office:event-listeners><script:event-listener xlink:href=\"vnd.sun.star.script:x\"/></office:event-listeners>";
        assert_eq!(odf(&[], &[c]), vec!["event-listener"]);
        assert_eq!(odf(&[], &["<manifest:file-entry manifest:full-path=\"Basic/\" />"]), vec!["basic"]);
    }

    #[test]
    fn the_target_extension_decides_the_main_type_and_the_project() {
        use std::path::Path;
        let plain = format!("<Override ContentType=\"{WORD_DOC}\"/>");
        assert!(!keep_vba());
        assert_eq!(retarget_main_type(&plain), plain);
        with_target(Path::new("a.DOCM"), || {
            assert!(keep_vba());
            assert!(retarget_main_type(&plain).contains(WORD_DOC_M));
        });
        with_target(Path::new("a.docx"), || {
            assert!(!keep_vba());
            assert!(retarget_main_type(&format!("\"{WORD_DOC_M}\"")).contains(WORD_DOC));
        });
        assert!(!keep_vba());
    }

    #[test]
    fn an_ooxml_package_with_vba_is_found() {
        assert!(ooxml(&["word/document.xml"], "<Types/>").is_empty());
        assert_eq!(ooxml(&["xl/vbaProject.bin"], ""), vec!["vba"]);
        assert_eq!(ooxml(&["word/document.xml"], "application/vnd.ms-word.document.macroEnabled.main+xml"), vec!["vba"]);
        assert_eq!(describe(&["basic".into(), "event-listener".into()]), "Basic, event listeners");
    }
}

#[cfg(test)]
mod template_tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn a_template_target_gets_the_template_type_and_any_other_target_the_document_type() {
        let doc = format!("\"{WORD_DOC}\"");
        let tmpl = format!("\"{WORD_TMPL}\"");
        let sheet = format!("\"{XL_BOOK}\"");
        let stmpl = format!("\"{XL_TMPL}\"");
        with_target(Path::new("a.DOTX"), || {
            assert!(!keep_vba());
            assert_eq!(retarget_main_type(&doc), tmpl);
        });
        with_target(Path::new("a.xltx"), || assert_eq!(retarget_main_type(&sheet), stmpl));
        // What was opened from a template and is saved under a document name is a document
        with_target(Path::new("a.docx"), || assert_eq!(retarget_main_type(&tmpl), doc));
        with_target(Path::new("a.xlsx"), || assert_eq!(retarget_main_type(&stmpl), sheet));
        with_target(Path::new("a.ots"), || assert_eq!(target_extension().as_deref(), Some("ots")));
        assert_eq!(target_extension(), None);
    }
}

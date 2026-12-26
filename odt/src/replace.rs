//! **Replacing text in an odt or an ods without writing the file again from the model.**
//!
//! The same method as for docx and xlsx (`ooxml::replace`): the text nodes of `content.xml`
//! (and of `styles.xml` for a text document, which holds the headers and footers) are
//! replaced, and every other entry of the zip file is copied as it is.
//!
//! # What is replaced (OpenDocument 1.3, Part 1)
//!
//! - The text of paragraphs and headings, `text:p` (5.1.3) and `text:h` (5.1.2), including the
//!   text of `text:span` (6.1.7), `text:a` and the other elements inside them; in tables, in
//!   frames and text boxes, in notes (`text:note`, 6.3.2) and in annotations.
//! - A word split over several `text:span` with different styles is found in the text of the
//!   paragraph. The replacement takes the style of the span where the match starts and the
//!   rest of the match is removed from the following spans.
//! - A match does not run over a space run `text:s` (6.1.3), a tab `text:tab` (6.1.4), a line
//!   break `text:line-break` (6.1.5), a frame or a note. The note number (`text:note-citation`)
//!   and the pronunciation of ruby (`text:ruby-text`) are not replaced.
//! - In a table cell (`table:table-cell`, 9.1.4) only text is replaced: a cell with a number,
//!   a date, a percentage, a currency amount or a boolean (`office:value-type`, 19.385) and a
//!   cell with a formula (`table:formula`, 19.640) show a value that is made from something
//!   else, so their text is left as it is.
//! - A run of spaces in the replacement is written as `text:s` with `text:c`, because the
//!   spaces of a paragraph are otherwise folded into one.
use ooxml::replace::{patch_zip, Patched, Role, Rules, Skip};
use quick_xml::events::BytesStart;
use std::io::{Cursor, Read};

fn attr(e: &BytesStart, key: &[u8]) -> Option<String> {
    e.attributes()
        .flatten()
        .find(|a| a.key.as_ref() == key)
        .and_then(|a| a.unescape_value().ok().map(|v| v.into_owned()))
}

struct OdfRules;

impl Rules for OdfRules {
    fn role(&self, name: &[u8], e: &BytesStart) -> Role {
        match name {
            b"text:p" | b"text:h" => Role::Para,
            b"text:s" | b"text:tab" | b"text:line-break" => Role::Barrier,
            b"draw:frame" | b"draw:custom-shape" | b"text:note" | b"office:annotation" => Role::Container,
            b"text:note-citation" | b"text:ruby-text" => Role::Excluded,
            b"table:table-cell" | b"table:covered-table-cell" => {
                let typed = attr(e, b"office:value-type")
                    .is_some_and(|t| t != "string");
                let ok = !typed && !e.attributes().flatten().any(|a| a.key.as_ref() == b"table:formula");
                Role::Cell { ok }
            }
            _ => Role::Other,
        }
    }

    fn direct_text(&self) -> bool {
        true
    }

    fn encode(&self, s: &str) -> String {
        let esc = quick_xml::escape::partial_escape(s);
        // A run of n spaces is a space and n-1 more as text:s (6.1.3)
        let mut out = String::with_capacity(esc.len());
        let mut run = 0usize;
        let flush = |out: &mut String, run: &mut usize| {
            if *run > 0 {
                out.push(' ');
                if *run > 1 {
                    out.push_str(&format!("<text:s text:c=\"{}\"/>", *run - 1));
                }
                *run = 0;
            }
        };
        for c in esc.chars() {
            if c == ' ' {
                run += 1;
            } else {
                flush(&mut out, &mut run);
                out.push(c);
            }
        }
        flush(&mut out, &mut run);
        out
    }
}

fn pick_text(name: &str) -> Option<&'static dyn Rules> {
    (name == "content.xml" || name == "styles.xml").then_some(&OdfRules as &dyn Rules)
}

fn pick_sheet(name: &str) -> Option<&'static dyn Rules> {
    (name == "content.xml").then_some(&OdfRules as &dyn Rules)
}

/// A file protected with a password has `manifest:encryption-data` in its manifest.
fn is_encrypted(bytes: &[u8]) -> bool {
    let Ok(mut z) = zip::ZipArchive::new(Cursor::new(bytes)) else { return false };
    let mut xml = Vec::new();
    // `patch_zip` looks at the sizes of the parts only after this: no more is read than a
    // manifest of tens of thousands of parts needs
    let found = match z.by_name("META-INF/manifest.xml") {
        Ok(f) => f.take(16 << 20).read_to_end(&mut xml).is_ok() && String::from_utf8_lossy(&xml).contains("encryption-data"),
        Err(_) => false,
    };
    found
}

/// Replaces in an odt (the bytes of the whole file).
pub fn patch_odt(bytes: &[u8], term: &str, repl: &str, case: bool) -> Result<Patched, Skip> {
    if is_encrypted(bytes) {
        return Err(Skip::Encrypted);
    }
    patch_zip(bytes, &pick_text, term, repl, case)
}

/// Replaces in an ods (the bytes of the whole file).
pub fn patch_ods(bytes: &[u8], term: &str, repl: &str, case: bool) -> Result<Patched, Skip> {
    if is_encrypted(bytes) {
        return Err(Skip::Encrypted);
    }
    patch_zip(bytes, &pick_sheet, term, repl, case)
}

/// **The text of a file as the folder search reads it** for the formats that the replace
/// patches (docx, xlsx, odt, ods): the same paragraphs and cells, so that every file the replace
/// would change is found by the search. `None` for other files and for files that cannot be
/// read (a password, damage).
pub fn text_of(path: &std::path::Path) -> Option<String> {
    let e = path.extension()?.to_str()?.to_ascii_lowercase();
    match e.as_str() {
        "odt" | "ott" | "ods" | "ots" => {
            let bytes = std::fs::read(path).ok()?;
            if is_encrypted(&bytes) {
                return None;
            }
            let pick: &dyn Fn(&str) -> Option<&'static dyn Rules> =
                if e == "odt" || e == "ott" { &pick_text } else { &pick_sheet };
            ooxml::replace::text_zip(&bytes, pick)
        }
        _ => ooxml::replace::text_of(path),
    }
}

/// The text of the formats that are only read (.doc, .xls), for the confirmation to list the
/// files that hold the text and cannot be written. `None` for other files.
pub fn old_format_text(path: &std::path::Path) -> Option<String> {
    let e = path.extension()?.to_str()?.to_ascii_lowercase();
    match e.as_str() {
        "doc" => {
            let bytes = std::fs::read(path).ok()?;
            let (doc, _) = ooxml::word97::read(Cursor::new(bytes)).ok()?;
            Some(doc.body_text())
        }
        "xls" => {
            let f = std::io::BufReader::new(std::fs::File::open(path).ok()?);
            let book = sheet::xls::read(f).ok()?.0;
            let mut out = String::new();
            for sh in &book.sheets {
                let (rows, cols) = sh.extent();
                for r in 0..rows {
                    for c in 0..cols {
                        if let Some(x) = sh.get(book::Pos::new(r, c)) {
                            out.push_str(&x.value.display());
                            out.push('\n');
                        }
                    }
                }
            }
            Some(out)
        }
        _ => None,
    }
}

/// **The replace of every format that is a zip of XML**: docx and xlsx (`ooxml::replace`),
/// odt and ods. `None` for any other file. The writer and the calc share this one function.
pub fn patch_file(
    path: &std::path::Path,
    term: &str,
    repl: &str,
    case: bool,
) -> Option<Result<Patched, Skip>> {
    let e = path.extension()?.to_str()?.to_ascii_lowercase();
    match e.as_str() {
        "odt" | "ott" | "ods" | "ots" => {
            let bytes = match std::fs::read(path) {
                Ok(b) => b,
                Err(_) => return Some(Err(Skip::Unreadable)),
            };
            Some(if e == "odt" || e == "ott" {
                patch_odt(&bytes, term, repl, case)
            } else {
                patch_ods(&bytes, term, repl, case)
            })
        }
        _ => ooxml::replace::patch_file(path, term, repl, case),
    }
}

/// **What a folder-wide replace would do** (nothing is written). The one call of the writer and
/// the calc; `extract` gives the text of the formats that are only read, so that a match in
/// one of them is listed as a file that cannot be replaced.
pub fn plan_folder(
    dir: &std::path::Path,
    term: &str,
    glob: &str,
    case: bool,
    repl: &str,
    extract: &dyn Fn(&std::path::Path) -> Option<String>,
) -> face::replace::Plan {
    let q = face::search::Query {
        term: term.to_string(),
        glob: glob.to_string(),
        case,
        // The replace is exact and literal
        mode: face::search::Match::Literal,
        max_files: 4000,
        max_hits: 3000,
        extract,
    };
    face::replace::plan(dir, &q, repl, &patch_file)
}

/// Writes a plan made by [`plan_folder`].
pub fn apply_plan(plan: &face::replace::Plan) -> face::replace::Applied {
    face::replace::apply(plan, &patch_file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn make_zip(mime: &str, entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        {
            let mut z = zip::ZipWriter::new(&mut out);
            let stored: zip::write::FileOptions<'_, ()> =
                zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Stored);
            z.start_file("mimetype", stored).unwrap();
            z.write_all(mime.as_bytes()).unwrap();
            for (n, b) in entries {
                let o: zip::write::FileOptions<'_, ()> = zip::write::FileOptions::default()
                    .compression_method(zip::CompressionMethod::Deflated);
                z.start_file(*n, o).unwrap();
                z.write_all(b).unwrap();
            }
            z.finish().unwrap();
        }
        out.into_inner()
    }

    fn entries(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
        let mut z = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        (0..z.len())
            .map(|i| {
                let mut f = z.by_index(i).unwrap();
                let mut b = Vec::new();
                f.read_to_end(&mut b).unwrap();
                (f.name().to_string(), b)
            })
            .collect()
    }

    fn part(b: &[u8], name: &str) -> String {
        String::from_utf8(entries(b).into_iter().find(|e| e.0 == name).unwrap().1).unwrap()
    }

    const NS: &str = r#"xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0""#;

    fn odt() -> Vec<u8> {
        let content = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><office:document-content {NS} office:version="1.3"><office:body><office:text>
<text:p text:style-name="P1">Dear Hel<text:span text:style-name="T1">lo</text:span> &amp; <text:span text:style-name="T2">Wor</text:span>ld</text:p>
<text:h text:outline-level="1">Heading hello</text:h>
<text:p>hello<text:s text:c="2"/>hello and hel<text:tab/>lo</text:p>
<text:p>note<text:note text:note-class="footnote"><text:note-citation>1</text:note-citation><text:note-body><text:p>footnote hello</text:p></text:note-body></text:note> end</text:p>
<table:table><table:table-row><table:table-cell office:value-type="string"><text:p>cell hello</text:p></table:table-cell><table:table-cell office:value-type="float" office:value="5"><text:p>hello 5</text:p></table:table-cell><table:table-cell office:value-type="string" table:formula="of:=&quot;hello&quot;"><text:p>hello</text:p></table:table-cell></table:table-row></table:table>
</office:text></office:body></office:document-content>"#
        );
        let styles = format!(r#"<office:document-styles {NS}><office:master-styles><style:master-page style:name="Standard"><style:header><text:p>header hello</text:p></style:header></style:master-page></office:master-styles></office:document-styles>"#);
        let manifest = r#"<manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0"><manifest:file-entry manifest:full-path="/" manifest:media-type="application/vnd.oasis.opendocument.text"/></manifest:manifest>"#;
        make_zip(
            "application/vnd.oasis.opendocument.text",
            &[
                ("content.xml", content.as_bytes()),
                ("styles.xml", styles.as_bytes()),
                ("META-INF/manifest.xml", manifest.as_bytes()),
                ("Pictures/a.png", &[0x89, b'P', b'N', b'G', 9, 8, 7]),
                ("Basic/Standard/Module1.xml", b"<script>hello</script>"),
            ],
        )
    }

    #[test]
    fn odt_spans_tables_notes_and_headers_change_and_the_rest_stays() {
        let src = odt();
        let r = patch_odt(&src, "hello", "Hi & <b>", false).unwrap();
        // paragraph 1 (split over spans), heading, two in paragraph 3 (one before and one after
        // the space run; "hel tab lo" is not a match), footnote, string cell, header
        assert_eq!(r.count, 1 + 1 + 2 + 1 + 1 + 1);
        let out = r.bytes.unwrap();
        let c = part(&out, "content.xml");
        assert!(c.contains(r#"Dear Hi &amp; &lt;b&gt;</text:p>"#) || c.contains(r#"Dear Hi &amp; &lt;b&gt;<text:span text:style-name="T1"></text:span>"#), "{c}");
        assert!(c.contains(r#"<text:span text:style-name="T2">Wor</text:span>ld"#));
        assert!(c.contains("Heading Hi &amp; &lt;b&gt;"));
        assert!(c.contains(r#"Hi &amp; &lt;b&gt;<text:s text:c="2"/>Hi &amp; &lt;b&gt; and hel<text:tab/>lo"#));
        assert!(c.contains("footnote Hi &amp; &lt;b&gt;"));
        assert!(c.contains("<text:note-citation>1</text:note-citation>"));
        assert!(c.contains("cell Hi &amp; &lt;b&gt;"));
        // a number cell and a formula cell are left as they are
        assert!(c.contains("<text:p>hello 5</text:p>"));
        assert!(c.contains("<text:p>hello</text:p></table:table-cell>"));
        assert!(part(&out, "styles.xml").contains("header Hi &amp; &lt;b&gt;"));
        // the other entries, the mimetype first and stored
        let (a, b) = (entries(&src), entries(&out));
        assert_eq!(a.iter().map(|e| &e.0).collect::<Vec<_>>(), b.iter().map(|e| &e.0).collect::<Vec<_>>());
        for (x, y) in a.iter().zip(&b) {
            if x.0 != "content.xml" && x.0 != "styles.xml" {
                assert_eq!(x, y);
            }
        }
        let mut z = zip::ZipArchive::new(Cursor::new(&out)).unwrap();
        assert_eq!(z.by_index(0).unwrap().compression(), zip::CompressionMethod::Stored);
    }

    #[test]
    fn spaces_in_the_replacement_become_text_s() {
        let src = odt();
        let out = patch_odt(&src, "Heading", "A  B   C", true).unwrap().bytes.unwrap();
        assert!(part(&out, "content.xml").contains(r#"A <text:s text:c="1"/>B <text:s text:c="2"/>C hello"#));
    }

    fn ods() -> Vec<u8> {
        let content = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><office:document-content {NS} office:version="1.3"><office:body><office:spreadsheet><table:table table:name="apple"><table:table-row>
<table:table-cell office:value-type="string"><text:p>an apple</text:p></table:table-cell>
<table:table-cell office:value-type="string"><text:p>ap<text:span text:style-name="T1">ple</text:span> pie</text:p></table:table-cell>
<table:table-cell office:value-type="float" office:value="12"><text:p>12</text:p></table:table-cell>
<table:table-cell office:value-type="string" table:formula="of:=&quot;apple&quot;"><text:p>apple</text:p></table:table-cell>
</table:table-row></table:table></office:spreadsheet></office:body></office:document-content>"#
        );
        let manifest = r#"<manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0"/>"#;
        make_zip(
            "application/vnd.oasis.opendocument.spreadsheet",
            &[("content.xml", content.as_bytes()), ("META-INF/manifest.xml", manifest.as_bytes())],
        )
    }

    #[test]
    fn ods_cell_text_changes_and_numbers_and_formulas_stay() {
        let r = patch_ods(&ods(), "apple", "pear", false).unwrap();
        assert_eq!(r.count, 2);
        let c = part(&r.bytes.unwrap(), "content.xml");
        assert!(c.contains("<text:p>an pear</text:p>"));
        assert!(c.contains(r#"<text:p>pear<text:span text:style-name="T1"></text:span> pie</text:p>"#));
        assert!(c.contains("<text:p>12</text:p>"));
        assert!(c.contains("<text:p>apple</text:p></table:table-cell>"));
        assert!(c.contains(r#"table:name="apple""#));
    }

    #[test]
    fn the_readers_show_the_new_text() {
        let out = patch_ods(&ods(), "apple", "pear", false).unwrap().bytes.unwrap();
        let (book, _) = sheet::ods::read(Cursor::new(out)).unwrap();
        let sh = &book.sheets[0];
        let at = |c| sh.get(book::Pos::new(0, c)).map(|x| x.value.display()).unwrap_or_default();
        assert_eq!(at(0), "an pear");
        assert_eq!(at(1), "pear pie");
        assert_eq!(at(2), "12");
    }

    #[test]
    fn a_password_protected_file_is_not_touched() {
        let content = br#"<office:document-content/>"#;
        let manifest = br#"<manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0"><manifest:file-entry manifest:full-path="content.xml"><manifest:encryption-data/></manifest:file-entry></manifest:manifest>"#;
        let z = make_zip("application/vnd.oasis.opendocument.text", &[("content.xml", content), ("META-INF/manifest.xml", manifest)]);
        assert_eq!(patch_odt(&z, "a", "b", false).unwrap_err(), Skip::Encrypted);
    }

    #[test]
    fn the_odt_reader_shows_the_new_text() {
        let out = patch_odt(&odt(), "hello", "Bye", false).unwrap().bytes.unwrap();
        let (doc, _) = crate::read(Cursor::new(out)).unwrap();
        let text = doc.body_text();
        assert!(text.contains("Dear Bye & World"), "{text}");
        assert!(text.contains("Heading Bye"), "{text}");
    }

    fn dir(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("owodtrepl-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn the_plan_lists_a_protected_file_and_the_write_leaves_it_alone() {
        let d = dir("plan");
        let docx = make_zip(
            "x",
            &[("word/document.xml", br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>hello</w:t></w:r></w:p></w:body></w:document>"#)],
        );
        let locked = ooxml::crypt::encrypt(&docx, "pw").unwrap();
        std::fs::write(d.join("locked.docx"), &locked).unwrap();
        std::fs::write(d.join("open.docx"), &docx).unwrap();
        std::fs::write(d.join("a.odt"), odt()).unwrap();
        std::fs::write(d.join("b.ods"), ods()).unwrap();
        std::fs::write(d.join("broken.xlsx"), b"not a zip at all").unwrap();
        std::fs::write(d.join("old.doc"), b"\xD0\xCF\x11\xE0 not really a doc").unwrap();
        let plan = plan_folder(&d, "hello", "", false, "bye", &old_format_text);
        let names = |skip: bool| -> Vec<String> {
            plan.items
                .iter()
                .filter(|i| i.skip.is_some() == skip)
                .map(|i| i.path.file_name().unwrap().to_string_lossy().to_string())
                .collect()
        };
        assert_eq!(names(false), vec!["a.odt", "open.docx"]);
        assert_eq!(names(true), vec!["broken.xlsx", "locked.docx"]);
        let why = |n: &str| plan.items.iter().find(|i| i.path.ends_with(n)).unwrap().skip;
        assert_eq!(why("locked.docx"), Some(Skip::Encrypted));
        assert_eq!(why("broken.xlsx"), Some(Skip::Unreadable));
        let r = apply_plan(&plan);
        assert_eq!(r.done.len(), 2, "{r:?}");
        assert_eq!(std::fs::read(d.join("locked.docx")).unwrap(), locked);
        assert_eq!(std::fs::read(d.join("broken.xlsx")).unwrap(), b"not a zip at all");
        let out = std::fs::read(d.join("open.docx")).unwrap();
        assert!(String::from_utf8_lossy(&ooxml::replace::text_of(&d.join("open.docx")).unwrap().into_bytes()).contains("bye"), "{}", out.len());
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A template and a workbook with macros are changed too, and their other parts stay
    #[test]
    fn templates_and_files_with_macros_are_replaced() {
        let d = dir("templates");
        let word = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>hello</w:t></w:r></w:p></w:body></w:document>"#;
        let docm = make_zip("x", &[("word/document.xml", word), ("word/vbaProject.bin", b"\xD0\xCF\x11\xE0")]);
        for name in ["a.docm", "a.dotx"] {
            std::fs::write(d.join(name), &docm).unwrap();
        }
        std::fs::write(d.join("a.ott"), odt()).unwrap();
        std::fs::write(d.join("a.ots"), ods()).unwrap();
        for name in ["a.docm", "a.dotx", "a.ott"] {
            assert!(text_of(&d.join(name)).unwrap().contains("hello"), "{name}");
            let done = patch_file(&d.join(name), "hello", "bye", true).unwrap().unwrap();
            assert!(done.count > 0, "{name}");
        }
        assert!(patch_file(&d.join("a.ots"), "apple", "pear", true).unwrap().unwrap().count > 0);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_search_text_is_what_the_replace_changes() {
        let d = dir("text");
        std::fs::write(d.join("a.odt"), odt()).unwrap();
        std::fs::write(d.join("b.ods"), ods()).unwrap();
        let t = text_of(&d.join("a.odt")).unwrap();
        assert!(t.contains("Dear Hello & World\n"), "{t}");
        assert!(t.contains("cell hello\n"));
        // the number cell and the formula cell are not text for the search either
        assert!(!t.contains("hello 5"));
        let t = text_of(&d.join("b.ods")).unwrap();
        assert!(t.contains("apple pie") && !t.contains("12"), "{t}");
        let _ = std::fs::remove_dir_all(&d);
    }
}

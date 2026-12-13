//! Tests for the Word 97-2003 (.doc) reader.
//!
//! The files in testdata/word97 were written by LibreOffice 26.8.3.1 680: each `.docx` is the
//! original and the `.doc` next to it was converted from it with
//! `soffice --headless --convert-to doc`. The tests read both and compare what the two readers
//! return.

use kumihan::*;
use std::io::{Cursor, Read, Seek, Write};

const NAMES: [&str; 11] = [
    "rich",
    "form",
    "tools",
    "monthly",
    "vertical-letter",
    "04-vertical-section",
    "06-japanese-properties",
    "03-ruby",
    "InsertImage_List1JP",
    "minutes",
    "Page_break_List3JP",
];

fn path(name: &str, ext: &str) -> String {
    format!("{}/testdata/word97/{name}.{ext}", env!("CARGO_MANIFEST_DIR"))
}

fn both(name: &str) -> (Document, Document) {
    let (a, _) = ooxml::read(std::fs::File::open(path(name, "docx")).unwrap()).unwrap();
    let (b, _) = ooxml::word97::read(std::fs::File::open(path(name, "doc")).unwrap()).unwrap();
    (a, b)
}

fn paras(d: &Document) -> Vec<&Paragraph> {
    let mut v = vec![];
    for b in &d.blocks {
        match b {
            Block::Para(p) => v.push(p),
            Block::Table(t) => {
                for r in &t.rows {
                    for c in r {
                        v.extend(c.paragraphs.iter());
                    }
                }
            }
        }
    }
    v
}

fn text(p: &Paragraph) -> String {
    p.runs.iter().map(|r| r.text.as_str()).collect()
}

#[test]
fn text_and_paragraph_styles_match() {
    for n in NAMES {
        let (a, b) = both(n);
        // LibreOffice writes an empty paragraph to carry each section break in the docx, so
        // the empty paragraphs are left out
        let (pa, pb) = (paras(&a), paras(&b));
        let (pa, pb): (Vec<_>, Vec<_>) = (pa.into_iter().filter(|p| !text(p).is_empty()).collect(), pb.into_iter().filter(|p| !text(p).is_empty()).collect());
        assert_eq!(pa.len(), pb.len(), "{n}: paragraph count");
        for (i, (x, y)) in pa.iter().zip(&pb).enumerate() {
            assert_eq!(text(x), text(y), "{n}: text of paragraph {i}");
            // the headings of these files carry no style in the file itself (LibreOffice itself
            // reads it back without the heading style)
            if ["form", "tools", "monthly", "vertical-letter"].contains(&n) && x.style_id.as_deref().map_or(false, |s| s.starts_with("Heading")) {
                continue;
            }
            let id = |p: &Paragraph| p.style_id.clone().filter(|s| s != "Normal");
            assert_eq!(id(x), id(y), "{n}: style of paragraph {i}");
        }
    }
}

#[test]
fn run_properties_match() {
    for n in NAMES {
        let (a, b) = both(n);
        let chars = |d: &Document| {
            let mut v = vec![];
            for p in paras(d) {
                for r in &p.runs {
                    for ch in r.text.chars() {
                        v.push((ch, r.size_pt, r.font.clone(), r.fmt.bold, r.fmt.italic, r.fmt.underline, r.fmt.color.clone()));
                    }
                }
            }
            v
        };
        let (ca, cb) = (chars(&a), chars(&b));
        assert_eq!(ca.len(), cb.len(), "{n}");
        for (i, (x, y)) in ca.iter().zip(&cb).enumerate() {
            assert_eq!(x, y, "{n}: character {i}");
        }
    }
}

#[test]
fn paragraph_layout_matches() {
    // alignment, indents and spacing, for the files whose paragraphs have no list numbering
    for n in ["form", "tools", "monthly", "04-vertical-section", "03-ruby", "InsertImage_List1JP"] {
        let (a, b) = both(n);
        for (i, (x, y)) in paras(&a).iter().zip(paras(&b)).enumerate() {
            let k = |p: &Paragraph| (p.left_twips, p.right_twips, p.first_line_twips, p.space_before_pt, p.space_after_pt, p.line_spacing);
            assert_eq!(k(x), k(y), "{n}: paragraph {i}");
        }
    }
}

#[test]
fn tables_match() {
    let mut seen = 0;
    for n in NAMES {
        let (a, b) = both(n);
        let tables = |d: &Document| d.blocks.iter().filter_map(|x| if let Block::Table(t) = x { Some(t.clone()) } else { None }).collect::<Vec<_>>();
        let (ta, tb) = (tables(&a), tables(&b));
        assert_eq!(ta.len(), tb.len(), "{n}: table count");
        for (x, y) in ta.iter().zip(&tb) {
            seen += 1;
            assert_eq!(x.rows.len(), y.rows.len(), "{n}: rows");
            assert!(x.col_mm.len() == y.col_mm.len() && x.col_mm.iter().zip(&y.col_mm).all(|(a, b)| (a - b).abs() < 0.1), "{n}: column widths {:?} vs {:?}", x.col_mm, y.col_mm);
            for (rx, ry) in x.rows.iter().zip(&y.rows) {
                assert_eq!(rx.len(), ry.len(), "{n}: cells");
                for (cx, cy) in rx.iter().zip(ry) {
                    assert_eq!(cx.col_span, cy.col_span, "{n}: span");
                    let t = |c: &Cellbox| c.paragraphs.iter().map(|p| text(p)).collect::<Vec<_>>();
                    assert_eq!(t(cx), t(cy), "{n}: cell text");
                }
            }
        }
    }
    assert!(seen >= 3);
}

#[test]
fn page_size_and_margins_match() {
    for n in NAMES {
        let (a, b) = both(n);
        let (Some(pa), Some(pb)) = (a.page, b.page) else { continue };
        let close = |x: f32, y: f32| (x - y).abs() < 0.5;
        // LibreOffice leaves the header and footer distances out of the .doc, so they are not compared
        // monthly.doc and vertical-letter.doc have no page size in the file, so the reader uses the
        // Word default (Letter, [MS-DOC] sprmSXaPage and sprmSYaPage)
        let default_size = n == "vertical-letter" || n == "monthly";
        let ok = default_size || (close(pa.w_mm, pb.w_mm) && close(pa.h_mm, pb.h_mm));
        assert!(ok, "{n}: page size {:?} vs {:?}", (pa.w_mm, pa.h_mm), (pb.w_mm, pb.h_mm));
        if n != "vertical-letter" && n != "monthly" {
            let m = |p: &PageSetup| [p.left_mm, p.right_mm, p.top_mm, p.bottom_mm];
            for (x, y) in m(&pa).iter().zip(m(&pb)) {
                assert!(close(*x, y), "{n}: margins {:?} vs {:?}", m(&pa), m(&pb));
            }
        }
    }
}

#[test]
fn notes_comments_and_lists_arrive() {
    let (_, b) = both("rich");
    assert!(!b.footnotes.is_empty());
    assert!(b.paragraphs().any(|p| !p.comments.is_empty()));
    assert!(b.paragraphs().any(|p| p.list != ListKind::None));
    assert!(b.paragraphs().any(|p| !p.bookmarks.is_empty()));
}

fn patched(name: &str, patch: impl Fn(&mut Vec<u8>)) -> Vec<u8> {
    let bytes = std::fs::read(path(name, "doc")).unwrap();
    let mut cf = cfb::CompoundFile::open(Cursor::new(bytes)).unwrap();
    let mut wd = Vec::new();
    cf.open_stream("/WordDocument").unwrap().read_to_end(&mut wd).unwrap();
    patch(&mut wd);
    let mut s = cf.open_stream("/WordDocument").unwrap();
    s.rewind().unwrap();
    s.write_all(&wd).unwrap();
    drop(s);
    cf.into_inner().into_inner()
}

#[test]
fn encrypted_and_old_files_are_refused() {
    // [MS-DOC] 2.5.1 Fib: fEncrypted is bit 8 of the flags u16 at offset 10 (0x0100 is the high byte), nFib is at offset 2
    let enc = patched("rich", |w| w[11] |= 0x01);
    let e = ooxml::word97::read(Cursor::new(enc)).err().unwrap();
    assert!(e.to_lowercase().contains("encrypt"), "{e}");
    let old = patched("rich", |w| w[2..4].copy_from_slice(&0x65u16.to_le_bytes()));
    let e = ooxml::word97::read(Cursor::new(old)).err().unwrap();
    assert!(e.contains("Word 6") || e.contains("95"), "{e}");
    assert!(ooxml::word97::read(Cursor::new(b"not a compound file".to_vec())).is_err());
}

#[test]
fn compound_file_signature_is_detected() {
    let head = std::fs::read(path("rich", "doc")).unwrap();
    assert!(ooxml::word97::is_cfb(&head));
    assert!(!ooxml::word97::is_cfb(b"PK\x03\x04"));
}

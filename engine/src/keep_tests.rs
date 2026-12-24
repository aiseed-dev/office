//! Tests of source keeping (`keep.rs`): a text file that is read and written again does not
//! change where its content did not change.

use crate::md::{read, write};

/// Every construct the reader and the generator treat differently from the source
const SAMPLE: &str = "---\ntitle: Sample\ntags: [a, b]\n---\n\n# Heading one\n\nA paragraph with *stars* and _unders_ and **bold** and __bold2__.  \nHard break above. A [link](http://example.com/a_b) and `code`.\n\nSetext heading\n==============\n\n|a|b|\n|---|:-:|\n|1| |\n|x<br>y|trailing   |\n\n* star item\n* second item\n\n1. First\n2. Second\n\n   Continued paragraph of two.\n3. Third\n    - nested four spaces\n\n7. Starts at seven\n7. Repeated number\n\n```rust\nfn main() {}\n```\n\n~~~\ntilde\n~~~\n\n<!-- a comment -->\n\n***\n\n> quote line\n> more\n\n[ref]: http://example.com/ref\n\nText with [ref link][ref].\n\n\n\nAfter three blank lines.";

fn changed_lines(a: &str, b: &str) -> usize {
    let (la, lb): (Vec<_>, Vec<_>) = (a.split('\n').collect(), b.split('\n').collect());
    if la.len() != lb.len() {
        return usize::MAX;
    }
    la.iter().zip(&lb).filter(|(x, y)| x != y).count()
}

#[test]
fn an_unchanged_file_is_written_byte_for_byte() {
    for text in [SAMPLE.to_string(), format!("{SAMPLE}\n"), SAMPLE.replace('\n', "\r\n"), format!("\u{feff}{SAMPLE}\n"), "a\n\n\n".into(), "\n\n# x\n".into(), "".into()] {
        let d = read(&text);
        assert_eq!(write(&d).0, text, "{text:?}");
    }
}

#[test]
fn an_edited_paragraph_changes_only_its_lines() {
    let text = format!("{SAMPLE}\n");
    let mut d = read(&text);
    let mut hit = false;
    for b in d.blocks.iter_mut() {
        if let crate::doc::Block::Para(p) = b {
            if let Some(r) = p.runs.iter_mut().find(|r| r.text == "After three blank lines.") {
                r.text = "After three blank lines!".into();
                hit = true;
            }
        }
    }
    assert!(hit);
    let out = write(&d).0;
    assert_eq!(out, text.replace("lines.\n", "lines!\n").replace("After three blank lines.", "After three blank lines!"));
    // A middle block: only its own lines
    let mut d = read(&text);
    for b in d.blocks.iter_mut() {
        if let crate::doc::Block::Para(p) = b {
            if let Some(r) = p.runs.iter_mut().find(|r| r.text.contains("Hard break")) {
                r.text.push('X');
            }
        }
    }
    let out = write(&d).0;
    let (a, b): (Vec<_>, Vec<_>) = (text.split('\n').collect(), out.split('\n').collect());
    let same_head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let same_tail = a.iter().rev().zip(b.iter().rev()).take_while(|(x, y)| x == y).count();
    // The paragraph has two lines of source: only the line with the edit changes
    assert_eq!(a.len() - same_head - same_tail, 1, "{out}");
    let _ = changed_lines;
}

#[test]
fn a_deleted_block_leaves_the_others_as_they_were() {
    let text = "# A\n\n\nfirst\n\n* x\n* y\n\nlast\n";
    let mut d = read(text);
    d.blocks.remove(1);
    assert_eq!(write(&d).0, "# A\n\n\n* x\n* y\n\nlast\n");
}

fn generated(text: &str) -> String {
    let mut d = read(text);
    d.keep = None;
    write(&d).0
}

#[test]
fn br_in_a_cell_is_a_line_break() {
    let d = read("|a|b|\n|---|---|\n|x<br>y|p<BR/>q|\n");
    let crate::doc::Block::Table(t) = &d.blocks[0] else { panic!("no table") };
    let cell = &t.rows[1][0].paragraphs[0];
    let text: String = cell.runs.iter().map(|r| r.text.as_str()).collect();
    assert_eq!(text, "x\ny");
    let out = generated("|a|b|\n|---|---|\n|x<br>y|p<BR/>q|\n");
    assert!(out.contains("| x<br>y | p<br>q |"), "{out}");
}

#[test]
fn a_paragraph_of_an_item_stays_in_the_list_and_the_numbers_go_on() {
    let src = "4. **Four.** text\n\n   Second paragraph of four.\n5. **Five.**\n12. Twelve\n    - nested\n\n    after the nested list\n13. Thirteen\n";
    let d = read(src);
    let items: Vec<_> = d.paragraphs().map(|p| (p.list, p.indent, p.list_text.clone())).collect();
    assert_eq!(items[1].0, crate::doc::ListKind::None);
    assert_eq!(items[1].1, 1);
    let out = generated(src);
    assert_eq!(
        out,
        "4. **Four.** text\n\n   Second paragraph of four.\n\n5. **Five.**\n6. Twelve\n   - nested\n\n   after the nested list\n\n7. Thirteen\n"
    );
    // The same text read again gives the same model
    assert_eq!(generated(&out), out);
}

fn adoc_kept(text: &str) -> crate::doc::Document {
    let mut d = crate::adoc::parse_many_full(text).unwrap().0.remove(0);
    crate::adoc::keep_source(&mut d, text);
    d
}

/// The files of this repository that are written by hand: open and save with no edit gives the same text
#[test]
fn adoc_files_of_the_repository_are_written_back_as_they_were() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    for rel in ["docs/ja/writer-manual.adoc", "docs/en/writer-manual.adoc", "DESIGN.adoc"] {
        let text = std::fs::read_to_string(root.join(rel)).unwrap();
        let d = adoc_kept(&text);
        let k = d.keep.as_ref().unwrap_or_else(|| panic!("{rel}: no keep"));
        println!("{rel}: {} segments, {} blocks", k.segs.len(), k.hashes.len());
        let out = crate::adoc::write(&d);
        assert!(out == text, "{rel}: differs");
        // One character typed into a paragraph in the middle changes the lines of that paragraph only
        let mut d = d;
        let mid = d.blocks.len() / 2;
        let mut done = false;
        for b in d.blocks.iter_mut().skip(mid) {
            if let crate::doc::Block::Para(p) = b {
                if p.style == crate::doc::ParaStyle::Body && p.list == crate::doc::ListKind::None && p.style_id.is_none() && p.runs.len() == 1 && p.runs[0].text.chars().count() > 20 {
                    p.runs[0].text.push('X');
                    done = true;
                    break;
                }
            }
        }
        assert!(done, "{rel}");
        let out = crate::adoc::write(&d);
        let (a, b): (Vec<_>, Vec<_>) = (text.split('\n').collect(), out.split('\n').collect());
        let head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
        let tail = a.iter().rev().zip(b.iter().rev()).take_while(|(x, y)| x == y).count();
        let (na, nb) = (a.len() - head.min(a.len()) - tail.min(a.len()), b.len() - head.min(b.len()) - tail.min(b.len()));
        println!("{rel}: one edit: {na} lines became {nb}");
        assert!(na <= 12 && nb <= 12, "{rel}: {na} -> {nb}");
    }
}

const ADOC: &str = "= Title\n:author: Someone\n\n== First\n\nA sentence one. A sentence two.\nSecond line with *bold* and a literal * star and ``double``.\n\n* item one\n* item two\n\nSee link:../en/x.adoc[the manual] and https://example.com[a site].\n\n\n\n[source,bash]\n----\nls -l\n\nls\n----\n\n|===\n|a |b\n\n|1 |2\n|===\n\n. one\n. two\n\n'''\n\nlast paragraph";

#[test]
fn an_unchanged_adoc_is_written_byte_for_byte() {
    for text in [ADOC.to_string(), format!("{ADOC}\n"), ADOC.replace('\n', "\r\n"), "no head\n\nBody only.\n".to_string(), "\n\n== H\n\ntext\n".to_string()] {
        let norm = text.replace("\r\n", "\n");
        let mut d = crate::adoc::parse_many_full(&norm).unwrap().0.remove(0);
        crate::adoc::keep_source(&mut d, &text);
        assert!(d.keep.is_some(), "{text:?}");
        assert_eq!(crate::adoc::write(&d), text, "{text:?}");
    }
}

/// A document saved as the other text format is written in that format: the lines that were kept
/// from the file it was read from are not in it.
#[test]
fn the_kept_lines_are_not_written_into_the_other_format() {
    let md = "## 見出し\n\n**太字** の文です。\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n- 一\n- 二\n";
    let out = crate::adoc::write(&read(md));
    assert!(out.contains("=== 見出し") && out.contains("*太字*") && out.contains("|==="), "{out}");
    assert!(!out.contains("## ") && !out.contains("**太字**") && !out.contains("|---|"), "{out}");

    let d = adoc_kept("= 題\n\n== 見出し\n\n*太字* の文です。\n\n|===\n|a |b\n\n|1 |2\n|===\n");
    let (out, _) = write(&d);
    assert!(out.contains("## 見出し") && out.contains("**太字**") && out.contains("| 1 | 2 |"), "{out}");
    assert!(!out.contains("== ") && !out.contains("|==="), "{out}");
}

#[test]
fn an_edited_adoc_paragraph_changes_only_its_lines() {
    let mut d = adoc_kept(ADOC);
    let mut hit = false;
    for b in d.blocks.iter_mut() {
        if let crate::doc::Block::Para(p) = b {
            if let Some(r) = p.runs.iter_mut().find(|r| r.text.contains("item two")) {
                r.text = r.text.replace("item two", "item 2");
                hit = true;
            }
        }
    }
    assert!(hit);
    let out = crate::adoc::write(&d);
    assert_eq!(out, ADOC.replace("* item two", "* item 2"), "{out}");
    // A relative link keeps `link:` where it is written by the generator
    let mut d = adoc_kept(ADOC);
    d.keep = None;
    let out = crate::adoc::write(&d);
    assert!(out.contains("link:../en/x.adoc[the manual]"), "{out}");
}

const WITH_HTML: &str = "---\ntitle: T\n---\n\nFirst.\n\n<div class=\"gallery\" data-columns=\"3\">\n<figure><img src=\"a.png\" alt=\"A\"></figure>\n</div>\n\n<div class=\"columns columns-2\">\n\n<div>\n\nLeft.\n\n</div>\n\n<div>\n\nRight.\n\n</div>\n\n</div>\n\n<!-- a\n\ncomment -->\n\n  <iframe src=\"https://example.com/v\"></iframe>\n\nLast.\n";

#[test]
fn html_blocks_are_written_byte_for_byte() {
    for text in [WITH_HTML.to_string(), WITH_HTML.replace('\n', "\r\n"), WITH_HTML.trim_end().to_string()] {
        let d = read(&text);
        assert!(d.keep.is_some());
        assert_eq!(write(&d).0, text);
    }
}

#[test]
fn editing_a_paragraph_next_to_html_blocks_changes_only_that_paragraph() {
    let mut d = read(WITH_HTML);
    let mut hit = 0;
    for b in d.blocks.iter_mut() {
        if let crate::doc::Block::Para(p) = b {
            for r in p.runs.iter_mut().filter(|r| r.text == "Left." || r.text == "Last.") {
                r.text = format!("{}!", r.text.trim_end_matches('.'));
                hit += 1;
            }
        }
    }
    assert_eq!(hit, 2);
    assert_eq!(write(&d).0, WITH_HTML.replace("Left.", "Left!").replace("Last.", "Last!"));
}

#[test]
fn editing_the_lines_of_an_html_block_changes_only_that_block() {
    let mut d = read(WITH_HTML);
    let mut hit = false;
    for b in d.blocks.iter_mut() {
        if let crate::doc::Block::Para(p) = b {
            for r in p.runs.iter_mut().filter(|r| r.text.contains("a.png")) {
                r.text = r.text.replace("a.png", "z.png");
                hit = true;
            }
        }
    }
    assert!(hit);
    assert_eq!(write(&d).0, WITH_HTML.replace("a.png", "z.png"));
}

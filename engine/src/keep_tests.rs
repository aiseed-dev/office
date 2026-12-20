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
    // The paragraph has three lines of source; the rest is untouched
    assert_eq!(a.len() - same_head - same_tail, 2, "{out}");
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

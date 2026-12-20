//! Tests of line by line source keeping (`keep_lines.rs`): one typed character changes one line
//! inside a code block, a note, a quote, a sidebar and a Markdown quote. The texts are made up.

use crate::doc::{Block, Document};

fn md(text: &str) -> Document {
    crate::md::read(text)
}

fn adoc(text: &str) -> Document {
    let mut d = crate::adoc::parse_many_full(text).unwrap().0.remove(0);
    crate::adoc::keep_source(&mut d, text);
    d
}

/// Types `Z` after `at` characters of the first block whose text has `needle`
fn type_in(d: &mut Document, needle: &str, at: usize) {
    for b in d.blocks.iter_mut() {
        if let Block::Para(p) = b {
            let all: String = p.runs.iter().map(|r| r.text.as_str()).collect();
            if all.contains(needle) {
                let mut left = at;
                for r in p.runs.iter_mut() {
                    let n = r.text.chars().count();
                    if left <= n {
                        let b = r.text.char_indices().nth(left).map_or(r.text.len(), |x| x.0);
                        r.text.insert(b, 'Z');
                        return;
                    }
                    left -= n;
                }
            }
        }
    }
    panic!("no block with {needle:?}");
}

/// The lines that differ between two texts, as (old, new) lines
fn changed(a: &str, b: &str) -> (Vec<String>, Vec<String>) {
    let (la, lb): (Vec<_>, Vec<_>) = (a.split('\n').collect(), b.split('\n').collect());
    let head = la.iter().zip(&lb).take_while(|(x, y)| x == y).count();
    let tail = la.iter().rev().zip(lb.iter().rev()).take(la.len().min(lb.len()) - head).take_while(|(x, y)| x == y).count();
    (la[head..la.len() - tail].iter().map(|s| s.to_string()).collect(), lb[head..lb.len() - tail].iter().map(|s| s.to_string()).collect())
}

fn round(text: &str, is_md: bool) -> Document {
    let d = if is_md { md(text) } else { adoc(text) };
    let out = if is_md { crate::md::write(&d).0 } else { crate::adoc::write(&d) };
    assert_eq!(out, text, "no edit");
    d
}

fn write(d: &Document, is_md: bool) -> String {
    if is_md {
        crate::md::write(d).0
    } else {
        crate::adoc::write(d)
    }
}

const CODE: &str = "= Title\n\nA paragraph that runs into the code:\n[source,rust]\n----\nfn main() {\n\n    println!(\"hi\");\n}\n----\n\nAfter the code.\n";

#[test]
fn a_line_in_a_code_block_changes_one_line() {
    let mut d = round(CODE, false);
    type_in(&mut d, "println", 4);
    let out = write(&d, false);
    assert_eq!(changed(CODE, &out), (vec!["    println!(\"hi\");".to_string()], vec!["    Zprintln!(\"hi\");".to_string()]));
}

#[test]
fn a_blank_line_in_a_code_block_stays() {
    let mut d = round(CODE, false);
    type_in(&mut d, "fn main", 3);
    let out = write(&d, false);
    assert_eq!(out, CODE.replace("fn main", "fn Zmain"));
}

#[test]
fn a_paragraph_before_a_code_block_gets_no_blank_line() {
    let mut d = round(CODE, false);
    type_in(&mut d, "A paragraph", 3);
    let out = write(&d, false);
    assert_eq!(out, CODE.replace("A paragraph", "A pZaragraph"));
}

const SRC: &str = "Intro.\n\n[source,python]\n----\nx = 1\n\ny = 2\n----\n\n....\nliteral  text\n....\n\nEnd.\n";

#[test]
fn a_source_block_and_a_literal_block_change_one_line() {
    let mut d = round(SRC, false);
    type_in(&mut d, "y = 2", 2);
    let mut d2 = round(SRC, false);
    assert_eq!(write(&d, false), SRC.replace("y = 2", "y Z= 2"));
    type_in(&mut d2, "literal", 3);
    assert_eq!(write(&d2, false), SRC.replace("literal", "litZeral"));
}

const NOTE: &str = "Intro.\n\n[NOTE]\n====\nFirst line of the note,\nbroken by hand\nat commas.\n\nSecond paragraph.\n====\n\nEnd.\n";
const SIDE: &str = "Intro.\n\n****\nSide text.\n****\n\nEnd.\n";
const QUOTE: &str = "Intro.\n\n[quote, Someone]\n____\nFirst quoted paragraph,\nbroken by hand.\n\nSecond quoted paragraph.\n____\n\nEnd.\n";

#[test]
fn a_note_block_a_sidebar_and_a_quote_change_one_line() {
    for (text, needle, at, from, to) in [
        (NOTE, "broken by hand", 3, "broken by hand\n", "broZken by hand\n"),
        (NOTE, "Second paragraph", 2, "Second paragraph.", "SeZcond paragraph."),
        (SIDE, "Side text", 2, "Side text.", "SiZde text."),
        (QUOTE, "Second quoted", 4, "Second quoted paragraph.", "SecoZnd quoted paragraph."),
        (QUOTE, "First quoted", 3, "First quoted paragraph,", "FirZst quoted paragraph,"),
    ] {
        let mut e = round(text, false);
        type_in(&mut e, needle, at);
        let out = write(&e, false);
        assert_eq!(out, text.replacen(from, to, 1), "{needle}");
    }
}

const ONE: &str = "Intro.\n\nNOTE: A short note that has one sentence, written\nby hand. And another one.\n\nEnd.\n";

#[test]
fn a_one_line_note_keeps_its_line_breaks() {
    let mut d = round(ONE, false);
    type_in(&mut d, "A short note", 4);
    let out = write(&d, false);
    assert_eq!(out, ONE.replace("A short note", "A shZort note"));
}

const MD: &str = "# Title\n\nSome text.\n```rust\nlet a = 1;\n\nlet b = 2;\n```\n\n> First quoted line\n> goes on here.\n>\n> Second quoted paragraph.\n\n    indented code\n    more code\n\nEnd.\n";

#[test]
fn a_markdown_fence_a_quote_and_indented_code_change_one_line() {
    let d = round(MD, true);
    for (needle, at, from, to) in [
        ("let b", 5, "let b = 2;", "let bZ = 2;"),
        ("Second quoted", 3, "> Second quoted paragraph.", "> SecZond quoted paragraph."),
        ("more code", 2, "    more code", "    moZre code"),
    ] {
        let mut e = d.clone();
        type_in(&mut e, needle, at);
        let out = write(&e, true);
        assert_eq!(out, MD.replacen(from, to, 1), "{needle}");
    }
}

const LIST: &str = "Some words before the list:\n* the **bold** first item\n* second item\n\nAfter.\n";

#[test]
fn a_list_item_with_bold_next_to_a_paragraph_gets_no_blank_line() {
    let mut d = round(LIST, false);
    type_in(&mut d, "second item", 3);
    assert_eq!(write(&d, false), LIST.replace("second item", "secZond item"));
    let mut d = round(LIST, false);
    type_in(&mut d, "first item", 12);
    assert_eq!(write(&d, false), LIST.replace("first item", "firZst item"));
}

const FLOW: &str = "First paragraph, one sentence. It has a second one.\n\nSecond paragraph goes on, and on. Another sentence here.\n\nEnd.\n";

#[test]
fn a_new_paragraph_breaks_its_lines_like_the_paragraphs_around_it() {
    let mut d = round(FLOW, false);
    let mut b = d.blocks[1].clone();
    if let Block::Para(p) = &mut b {
        p.runs.truncate(1);
        p.runs[0].text = "A new paragraph. With two sentences.".into();
    }
    d.blocks.insert(2, b);
    let out = write(&d, false);
    assert_eq!(out, FLOW.replace("End.", "A new paragraph. With two sentences.\n\nEnd."));
}

#[test]
fn two_code_blocks_one_after_the_other_are_kept() {
    for t in [
        "Intro.\n\n[source,python]\n----\na\n----\n\n[source,python]\n----\nb\n----\n\nEnd.\n",
        "Intro.\n\n[source,python]\n----\na\n----\n[source,python]\n----\nb\n----\n\nEnd.\n",
    ] {
        assert!(adoc(t).keep.is_some(), "{t:?}");
        let mut d = round(t, false);
        type_in(&mut d, "b", 0);
        assert_eq!(write(&d, false), t.replacen("\nb\n", "\nZb\n", 1));
    }
}

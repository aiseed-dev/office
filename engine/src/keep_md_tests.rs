//! Only the edited line of a Markdown file changes: cases found by the typing test
//! (`tools/typing_test.sh long … markdown`)

use crate::doc::{Block, Paragraph, Run};
use crate::md;

fn text(p: &Paragraph) -> String {
    p.runs.iter().map(|r| r.text.as_str()).collect()
}

fn run(t: &str) -> Run {
    Run { text: t.into(), size_pt: None, font: None, fmt: Default::default() }
}

/// The place of the paragraph that holds the words
fn at(blocks: &[Block], words: &str) -> usize {
    blocks.iter().position(|b| matches!(b, Block::Para(p) if text(p).contains(words))).unwrap()
}

/// Reads the file, changes the blocks, and gives the saved text. A save without a change gives
/// the file as it was.
fn saved(src: &str, change: impl FnOnce(&mut Vec<Block>)) -> String {
    let mut d = md::read(src);
    md::seal(&mut d);
    assert_eq!(md::write(&d).0, src);
    change(&mut d.blocks);
    md::write(&d).0
}

/// Types `ok` before the words (in a paragraph or in a cell)
fn typed(src: &str, words: &str) -> String {
    saved(src, |b| {
        let mut n = 0;
        crate::each_paragraph_mut(b, &mut |p| {
            if let Some(r) = p.runs.iter_mut().find(|r| n == 0 && r.text.contains(words)) {
                r.text = r.text.replacen(words, &format!("ok{words}"), 1);
                n += 1;
            }
        });
        assert_eq!(n, 1);
    })
}

/// Delete at the end of the paragraph with the words
fn joined(src: &str, words: &str) -> String {
    saved(src, |b| {
        let k = at(b, words);
        let Block::Para(next) = b.remove(k + 1) else { panic!() };
        let Block::Para(p) = &mut b[k] else { panic!() };
        p.runs.extend(next.runs);
    })
}

/// Enter at the end of the paragraph with the words, and `new`
fn entered(src: &str, words: &str) -> String {
    saved(src, |b| {
        let k = at(b, words);
        let Block::Para(mut p) = b[k].clone() else { panic!() };
        p.runs = vec![run("new")];
        b.insert(k + 1, Block::Para(p));
    })
}

/// Typing changes the line with the words and no other
fn only_the_line(src: &str, words: &str) {
    assert_eq!(typed(src, words), src.replacen(words, &format!("ok{words}"), 1));
}

#[test]
fn definitions_and_reference_links_stay_as_they_are() {
    let src = "# Log\n\n## 1.0\n\n* one ([#1])\n* two ([text][b])\n\n[#1]: https://a.example/1\n[b]: https://a.example/2\n\n## 0.9\n\nLast.\n";
    only_the_line(src, "one");
    only_the_line(src, "two");
    only_the_line(src, "Last");
    // Between the items of one list
    let src = "- 2.0\n\n  - see [#1]\n\n[#1]: https://a.example/1\n\n- 1.0\n\n  - see [#2]\n\n[#2]: https://a.example/2\n";
    only_the_line(src, "2.0");
    only_the_line(src, "1.0");
}

#[test]
fn a_join_leaves_the_definitions_in_place() {
    let src = "## 1.0\n\nText.\n\n[a]: https://a.example/1\n\n## 0.9\n\n* one\n* two\n\n[b]: https://a.example/2\n\nEnd.\n";
    assert_eq!(joined(src, "0.9"), src.replace("0.9\n\n* one\n", "0.9one\n\n"));
}

#[test]
fn a_paragraph_joined_with_the_first_item_keeps_the_other_items() {
    let src = "Intro:\n\n* one\n* two\n  goes on\n* three\n\nEnd.\n";
    assert_eq!(joined(src, "Intro"), "Intro:one\n\n* two\n  goes on\n* three\n\nEnd.\n");
}

#[test]
fn code_in_an_item_keeps_its_indent_and_the_numbers_go_on() {
    let src = "1. first\n\n   ```sh\n   run  this\n   ```\n\n2. second\n\n   ```sh\n   and that\n   ```\n\n3. third\n";
    for w in ["first", "run", "second", "and that", "third"] {
        only_the_line(src, w);
    }
    // Written without the source it reads the same
    let mut d = md::read(src);
    d.keep = None;
    let t = md::write(&d).0;
    assert!(t.contains("\n   run  this\n") && t.contains("\n3. third"), "{t}");
}

#[test]
fn a_new_item_under_a_number_has_the_indent_of_its_neighbours() {
    let src = "1. one\n2. two\n   - a\n   - b\n\nEnd.\n";
    assert_eq!(entered(src, "b"), src.replace("   - b\n", "   - b\n   - new\n"));
}

#[test]
fn line_breaks_keep_their_form() {
    let src = "- one<br/>\n  more\n- two<br/>\n  more\n";
    only_the_line(src, "one");
    only_the_line(src, "two");
    // A break at the end of a paragraph, and in a heading
    let add = |src: &str, words: &str, t: &str| {
        saved(src, |b| {
            let k = at(b, words);
            let Block::Para(p) = &mut b[k] else { panic!() };
            p.runs.push(run(t));
        })
    };
    assert_eq!(add("Text\n\nEnd.\n", "Text", "\n"), "Text<br>\n\nEnd.\n");
    assert_eq!(add("# Head\n\nEnd.\n", "Head", "\nmore"), "# Head<br>more\n\nEnd.\n");
}

#[test]
fn a_changed_row_keeps_the_widths_of_the_columns() {
    let src = "| Name  | Value |\n|-------|-------|\n| a     | 1     |\n| b     | 2     |\n";
    assert_eq!(typed(src, "b"), src.replace("| b     |", "| okb   |"));
}

#[test]
fn a_badge_keeps_its_link() {
    let src = "Intro [![logo](https://a.example/b.svg)](https://a.example/) text\n";
    only_the_line(src, "Intro");
}

#[test]
fn notes_do_not_stop_the_source_from_being_kept() {
    let src = "# T\n\nFirst[^a] with\ntwo lines.\n\n* one[^b]\n* two\n\n[^a]: note a\n[^b]: note b\n    more\n\nLast.\n";
    for w in ["First", "one", "Last"] {
        only_the_line(src, w);
    }
    // The text of one note
    let mut d = md::read(src);
    md::seal(&mut d);
    let f = d.footnotes.iter_mut().find(|f| text(&f.paragraphs[0]) == "note a").unwrap();
    f.paragraphs[0].runs[0].text = "changed".into();
    assert_eq!(md::write(&d).0, src.replace("note a", "changed"));
    // A mark that was taken out takes its note along
    let out = saved(src, |b| {
        let k = at(b, "First");
        let Block::Para(p) = &mut b[k] else { panic!() };
        p.runs.retain(|r| r.fmt.footnote.is_none());
    });
    assert!(!out.contains("[^a]") && out.contains("[^b]: note b\n    more\n"), "{out}");
}

#[test]
fn marks_that_cannot_close_are_written_as_tags() {
    let mut d = md::read("word\n");
    d.keep = None;
    let Block::Para(p) = &mut d.blocks[0] else { panic!() };
    let mut bold = run("(a)");
    bold.fmt.bold = true;
    p.runs = vec![run("x"), bold, run("y")];
    let t = md::write(&d).0;
    assert_eq!(t, "x<strong>(a)</strong>y\n");
    let back = md::read(&t);
    let Block::Para(q) = &back.blocks[0] else { panic!() };
    assert_eq!(q.runs.iter().map(|r| (r.text.as_str(), r.fmt.bold)).collect::<Vec<_>>(), [("x", false), ("(a)", true), ("y", false)]);
}

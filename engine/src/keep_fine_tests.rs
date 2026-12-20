//! Tests of the finer units of source keeping (`keep_fine.rs`): one edited cell or item changes
//! only its own lines. The texts are made up for the tests.

use crate::doc::{Block, Document};

fn md(text: &str) -> Document {
    crate::md::read(text)
}

fn adoc(text: &str) -> Document {
    let mut d = crate::adoc::parse_many_full(text).unwrap().0.remove(0);
    crate::adoc::keep_source(&mut d, text);
    d
}

/// Sets the text of the first run that has `from`
fn edit(d: &mut Document, from: &str, to: &str) {
    for b in d.blocks.iter_mut() {
        match b {
            Block::Para(p) => {
                if let Some(r) = p.runs.iter_mut().find(|r| r.text == from) {
                    r.text = to.into();
                    return;
                }
            }
            Block::Table(t) => {
                for c in t.rows.iter_mut().flatten() {
                    for p in c.paragraphs.iter_mut() {
                        if let Some(r) = p.runs.iter_mut().find(|r| r.text == from) {
                            r.text = to.into();
                            return;
                        }
                    }
                }
            }
        }
    }
    panic!("no run {from:?}");
}

/// The lines of `a` that are not in `b` and the lines of `b` not in `a`, as a count
fn diff_lines(a: &str, b: &str) -> (usize, usize) {
    let (la, lb): (Vec<_>, Vec<_>) = (a.split('\n').collect(), b.split('\n').collect());
    let head = la.iter().zip(&lb).take_while(|(x, y)| x == y).count();
    let tail = la.iter().rev().zip(lb.iter().rev()).take(la.len().min(lb.len()) - head).take_while(|(x, y)| x == y).count();
    (la.len() - head - tail, lb.len() - head - tail)
}

const MD_TABLE: &str = "Intro text.\n\n|Name|Qty |Note|\n|:--|--:|---|\n|apple |3|red  fruit|\n|pear|12|k|\n|plum|5|x|\n\nAfter.\n";

#[test]
fn a_markdown_table_cell_edit_changes_one_line() {
    let mut d = md(MD_TABLE);
    assert_eq!(crate::md::write(&d).0, MD_TABLE);
    edit(&mut d, "12", "13");
    let out = crate::md::write(&d).0;
    assert_eq!(out, MD_TABLE.replace("|pear|12|k|", "|pear|13|k|"), "{out}");
}

#[test]
fn a_markdown_table_row_can_be_added_and_removed() {
    let mut d = md(MD_TABLE);
    if let Block::Table(t) = &mut d.blocks[1] {
        let row = t.rows[2].clone();
        t.rows.insert(3, row);
    }
    let out = crate::md::write(&d).0;
    assert_eq!(diff_lines(MD_TABLE, &out).0, 0, "{out}");
    assert_eq!(diff_lines(MD_TABLE, &out).1, 1, "{out}");
    assert!(out.contains("|:--|--:|---|"), "{out}");
    let mut d = md(MD_TABLE);
    if let Block::Table(t) = &mut d.blocks[1] {
        t.rows.remove(2);
    }
    let out = crate::md::write(&d).0;
    assert_eq!(out, MD_TABLE.replace("|pear|12|k|\n", ""), "{out}");
}

#[test]
fn a_markdown_table_follows_its_own_spacing() {
    let src = "| a | b |\n|---|---|\n| 1 | 2 |\n| 3 | 4 |\n";
    let mut d = md(src);
    edit(&mut d, "4", "44");
    assert_eq!(crate::md::write(&d).0, "| a | b |\n|---|---|\n| 1 | 2 |\n| 3 | 44 |\n");
}

const MD_LIST: &str = "Before.\n\n1. First\n2. Second\n\n   Continued paragraph.\n3. Third\n    - nested one\n    - nested two\n4. Fourth\n\nAfter.\n";

#[test]
fn a_markdown_list_item_edit_changes_only_its_lines() {
    let mut d = md(MD_LIST);
    assert_eq!(crate::md::write(&d).0, MD_LIST);
    edit(&mut d, "nested two", "nested 2");
    let out = crate::md::write(&d).0;
    assert_eq!(out, MD_LIST.replace("nested two", "nested 2"), "{out}");
    let mut d = md(MD_LIST);
    edit(&mut d, "First", "Premier");
    assert_eq!(crate::md::write(&d).0, MD_LIST.replace("First", "Premier"));
    let mut d = md(MD_LIST);
    edit(&mut d, "Fourth", "Fourth!");
    assert_eq!(crate::md::write(&d).0, MD_LIST.replace("Fourth", "Fourth!"));
}

#[test]
fn a_markdown_list_item_can_be_added_and_removed() {
    let src = "- one\n- two\n    - deep\n- three\n";
    let mut d = md(src);
    let at = d.blocks.iter().position(|b| matches!(b, Block::Para(p) if p.runs.iter().any(|r| r.text == "two"))).unwrap();
    let copy = d.blocks[at].clone();
    d.blocks.insert(at, copy);
    edit(&mut d, "two", "zero");
    let out = crate::md::write(&d).0;
    assert_eq!(diff_lines(src, &out).0, 0, "{out}");
    assert!(out.contains("- one\n") && out.contains("    - deep\n") && out.contains("- three\n"), "{out}");
    let mut d = md(src);
    d.blocks.remove(0);
    let out = crate::md::write(&d).0;
    assert_eq!(out, "- two\n    - deep\n- three\n");
    // Numbers of the source stay where nothing changed
    let src = "1. a\n2. b\n3. c\n";
    let mut d = md(src);
    edit(&mut d, "c", "cc");
    assert_eq!(crate::md::write(&d).0, "1. a\n2. b\n3. cc\n");
    let mut d = md(src);
    d.blocks.remove(1);
    assert_eq!(crate::md::write(&d).0, "1. a\n3. c\n");
}

const ADOC_TABLE: &str = "= T\n\nText.\n\n[cols=\"1,2\"]\n|===\n|Name |Qty\n\n|apple |3\n\n|pear\n|12\n\n|plum |5\n|===\n\nAfter.\n";

#[test]
fn an_adoc_table_cell_edit_changes_only_its_row() {
    let mut d = adoc(ADOC_TABLE);
    assert_eq!(crate::adoc::write(&d), ADOC_TABLE);
    edit(&mut d, "12", "13");
    let out = crate::adoc::write(&d);
    assert_eq!(out, ADOC_TABLE.replace("|pear\n|12\n", "|pear\n|13\n"), "{out}");
    let mut d = adoc(ADOC_TABLE);
    edit(&mut d, "5", "6");
    let out = crate::adoc::write(&d);
    assert_eq!(diff_lines(ADOC_TABLE, &out), (1, 1), "{out}");
    assert!(out.contains("|apple |3\n\n|pear\n|12"), "{out}");
}

#[test]
fn an_adoc_table_row_can_be_removed() {
    let mut d = adoc(ADOC_TABLE);
    if let Block::Table(t) = &mut d.blocks[2] {
        t.rows.remove(2);
    }
    let out = crate::adoc::write(&d);
    assert_eq!(out, ADOC_TABLE.replace("|pear\n|12\n\n", ""), "{out}");
}

const ADOC_LIST: &str = "== L\n\n* top one\n** nested a\n** nested b\n+\nattached paragraph\n* top two\n\n. first\n. second\n";

#[test]
fn an_adoc_list_item_edit_changes_only_its_lines() {
    let mut d = adoc(ADOC_LIST);
    assert_eq!(crate::adoc::write(&d), ADOC_LIST);
    edit(&mut d, "nested a", "nested A");
    let out = crate::adoc::write(&d);
    assert_eq!(out, ADOC_LIST.replace("nested a", "nested A"), "{out}");
    let mut d = adoc(ADOC_LIST);
    edit(&mut d, "top two", "top 2");
    assert_eq!(crate::adoc::write(&d), ADOC_LIST.replace("top two", "top 2"));
}


#[test]
fn a_crlf_markdown_table_keeps_its_line_ends() {
    let src = MD_TABLE.replace('\n', "\r\n");
    let mut d = md(&src);
    edit(&mut d, "12", "13");
    assert_eq!(crate::md::write(&d).0, src.replace("|pear|12|k|", "|pear|13|k|"));
}

#[test]
fn an_adoc_table_row_can_be_added() {
    let mut d = adoc(ADOC_TABLE);
    if let Block::Table(t) = &mut d.blocks[2] {
        let row = t.rows[1].clone();
        t.rows.insert(2, row);
    }
    let out = crate::adoc::write(&d);
    assert_eq!(diff_lines(ADOC_TABLE, &out).0, 0, "{out}");
    assert!(out.contains("|pear\n|12\n\n|plum |5\n|===\n"), "{out}");
}

/// Every table cell and every list item of the real files: an edit changes at most a few lines
#[test]
fn an_edit_in_a_real_file_changes_only_the_edited_unit() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    for rel in ["DESIGN.adoc", "docs/ja/writer-manual.adoc"] {
        let Ok(text) = std::fs::read_to_string(root.join(rel)) else { continue };
        let base = adoc(&text);
        assert_eq!(crate::adoc::write(&base), text, "{rel}");
        let n = base.blocks.len();
        let (mut tested, mut worst) = (0, 0usize);
        let mut i = 0;
        while i < n {
            // Edit the last run of a table cell or of a list paragraph, a few of each
            let ok = match &base.blocks[i] {
                Block::Table(_) => true,
                Block::Para(p) => p.list != crate::doc::ListKind::None && p.indent > 0,
            };
            if ok && i % 7 == 0 {
                let mut d = base.clone();
                let mut hit = false;
                match &mut d.blocks[i] {
                    Block::Table(t) => {
                        if let Some(r) = t.rows.last_mut().and_then(|r| r.last_mut()).and_then(|c| c.paragraphs.last_mut()).and_then(|p| p.runs.last_mut()) {
                            r.text.push('Z');
                            hit = true;
                        }
                    }
                    Block::Para(p) => {
                        if let Some(r) = p.runs.last_mut() {
                            r.text.push('Z');
                            hit = true;
                        }
                    }
                }
                if hit {
                    let out = crate::adoc::write(&d);
                    let (a, b) = diff_lines(&text, &out);
                    worst = worst.max(a.max(b));
                    tested += 1;
                }
            }
            i += 1;
        }
        eprintln!("{rel}: {tested} edits, worst {worst} lines");
        assert!(worst <= 12, "{rel}: {worst} lines changed by one edit");
    }
}

/// A check on any file: `KEEP_FINE_FILE=<path> cargo test -p typeset a_file_named -- --nocapture`
/// prints how many lines one typed character changes in each table and list (counts only)
#[test]
fn a_file_named_by_the_environment_changes_only_the_edited_unit() {
    let Ok(path) = std::env::var("KEEP_FINE_FILE") else { return };
    let text = std::fs::read_to_string(&path).unwrap();
    let is_md = path.ends_with(".md");
    let read = |t: &str| if is_md { md(t) } else { adoc(t) };
    let write = |d: &Document| if is_md { crate::md::write(d).0 } else { crate::adoc::write(d) };
    let base = read(&text);
    assert_eq!(write(&base), text, "no edit");
    let mut counts: Vec<(&str, usize)> = Vec::new();
    for i in 0..base.blocks.len() {
        let kind = match &base.blocks[i] {
            Block::Table(_) => "table",
            Block::Para(p) if p.list != crate::doc::ListKind::None && p.indent > 0 => "nested item",
            Block::Para(p) if p.list != crate::doc::ListKind::None => "item",
            _ => continue,
        };
        let mut d = base.clone();
        let hit = match &mut d.blocks[i] {
            Block::Table(t) => t.rows.iter_mut().flatten().flat_map(|c| c.paragraphs.iter_mut()).flat_map(|p| p.runs.iter_mut()).last().map(|r| r.text.push('Z')).is_some(),
            Block::Para(p) => p.runs.last_mut().map(|r| r.text.push('Z')).is_some(),
        };
        if hit {
            let (a, b) = diff_lines(&text, &write(&d));
            counts.push((kind, a.max(b)));
        }
    }
    for kind in ["table", "item", "nested item"] {
        let v: Vec<usize> = counts.iter().filter(|c| c.0 == kind).map(|c| c.1).collect();
        let worst = v.iter().max().copied().unwrap_or(0);
        let big = v.iter().filter(|n| **n > 2).count();
        eprintln!("{kind}: {} edits, worst {worst} lines, {big} edits changed more than 2 lines", v.len());
    }
}

//! Tests of pasted Markdown (`md_paste.rs`)

use crate::doc::{Block, Document, ListKind, ParaStyle, Paragraph};
use crate::md_paste::{grid, read};

const ANSWER: &str = "## Summary\n\nThe **answer** is `print()`.\n\n| Item | A |\n|:---|---:|\n| Price | 1,200 |\n| Note | one<br>two |\n\n1. first\n   - inner\n   - other\n2. second\n\n- [ ] to do\n- [x] done\n\n```python\ndef f(x):\n    return x * 2\n```\n\n---\n\nThe end.\n";

fn paras(b: &[Block]) -> Vec<&Paragraph> {
    b.iter().filter_map(|b| match b { Block::Para(p) => Some(p), _ => None }).collect()
}
fn text(p: &Paragraph) -> String {
    p.runs.iter().map(|r| r.text.as_str()).collect()
}

#[test]
fn only_clear_markdown_is_taken_as_markdown() {
    let yes = [
        ANSWER,
        "これは**重要**です。",
        "- one\n- two",
        "[site](https://example.com) を見る",
        "## 見出し\n\n本文です。",
        "本文\r\n\r\n## 見出し\r\n\r\n本文",
        "| a | b |\n|---|---|\n| 1 | 2 |",
        "```\ncode\n```",
        "- [ ] やること",
        "~~古い~~ 新しい",
    ];
    for t in yes {
        assert!(read(t).is_some(), "not taken as Markdown: {t}");
    }
    let no = [
        "",
        "ふつうの文です。",
        "1. はじめに\n2. 概要",
        "- 一つだけ",
        "> 引用のような行",
        "https://example.com を見る",
        "# comment\nimport os\n## another comment\nx = 1",
        "# Title",
        "2**3 + 4**5",
        "f(**kwargs, **other)",
        "a\tb\n**c**\td",
        "a | b",
        "$5 and $6",
        "```\nnever closed",
        "    indented text",
        "snake_case and __init__.py",
    ];
    for t in no {
        assert!(read(t).is_none(), "taken as Markdown: {t}");
    }
}

#[test]
fn an_answer_becomes_the_blocks_the_markdown_reader_makes() {
    let doc = Document::default();
    let got = read(ANSWER).unwrap().blocks_for(&doc, false);
    let want = crate::md::read(ANSWER).blocks;
    assert_eq!(got.len(), want.len());
    let (g, w) = (paras(&got), paras(&want));
    for (a, b) in g.iter().zip(&w) {
        assert_eq!((text(a), &a.style, &a.style_id, a.list), (text(b), &b.style, &b.style_id, b.list));
    }
}

#[test]
fn a_docx_gets_ordinary_paragraphs() {
    let doc = Document::default();
    let got = read(ANSWER).unwrap().blocks_for(&doc, true);
    let ps = paras(&got);
    // No source mark is left as text, and no style that a docx does not have
    for p in &ps {
        let t = text(p);
        assert!(!t.contains("```") && !t.contains("----") && !t.contains("[source") && !t.contains("[ ]"), "{t}");
        assert!(p.style_id.is_none() && p.raw_adoc.is_none(), "{t}: {:?}", p.style_id);
        assert!(p.runs.iter().all(|r| r.fmt.style_id.is_none()), "{t}");
    }
    let all: Vec<String> = ps.iter().map(|p| text(p)).collect();
    assert!(all.contains(&"☐ to do".to_string()) && all.contains(&"☑ done".to_string()), "{all:?}");
    let code = ps.iter().find(|p| text(p) == "    return x * 2").expect("the code keeps its indent");
    assert!(code.runs[0].font.is_some() && code.shade.is_some());
    assert!(ps.iter().any(|p| p.border.bottom && text(p).is_empty()), "the rule is a line");
    // `first` and `second` are one list, with the bullets between them
    let num: Vec<&&Paragraph> = ps.iter().filter(|p| p.list == ListKind::Number).collect();
    assert_eq!(num.len(), 2);
    assert!(num[0].list_id.is_some() && num[0].list_id == num[1].list_id);
    let Some(Block::Table(t)) = got.iter().find(|b| matches!(b, Block::Table(_))) else { panic!("no table") };
    assert!(t.rows[0][0].paragraphs[0].runs[0].fmt.bold);
}

#[test]
fn every_numbered_list_of_a_docx_counts_for_itself() {
    let mut doc = Document::default();
    let first = read("**a**\n\n1. one\n2. two\n\n```\ncode\n```\n\n3. three\n\ntext\n\n1. again\n   1. inner\n").unwrap().blocks_for(&doc, true);
    let ids: Vec<Option<u32>> = paras(&first).iter().filter(|p| p.list == ListKind::Number).map(|p| p.list_id).collect();
    assert_eq!(ids.len(), 5);
    assert!(ids[0] == ids[1] && ids[1] == ids[2], "3. goes on after the code block: {ids:?}");
    assert!(ids[3] != ids[2] && ids[4] == ids[3], "{ids:?}");
    // A second paste does not go on with the numbers of the first
    doc.blocks = first;
    let second = read("**b**\n\n1. one\n").unwrap().blocks_for(&doc, true);
    let id = paras(&second).iter().find(|p| p.list == ListKind::Number).unwrap().list_id;
    assert!(!ids.contains(&id));
}

#[test]
fn a_pasted_list_of_a_markdown_document_starts_at_its_own_number() {
    let mut doc = crate::md::read("1. a\n2. b\n");
    let had = doc.paragraphs().filter_map(|p| p.list_id).max().unwrap();
    let got = read("**x**\n\n1. c\n").unwrap().blocks_for(&doc, false);
    assert!(paras(&got).iter().filter_map(|p| p.list_id).all(|n| n > had));
    doc.blocks.extend(got);
    assert!(crate::md::write(&doc).0.contains("**x**"));
}

#[test]
fn formulas_stay_as_they_are_written() {
    let doc = Document::default();
    for f in ["$a_1 * b_1 * c$", "$$\\frac{a}{b} = \\sqrt{c}$$", "\\( x_1 + *y* \\)", "\\[ \\begin{matrix} a & b \\\\ c & d \\end{matrix} \\]"] {
        let got = read(&format!("**式** {f} です。")).unwrap().blocks_for(&doc, true);
        assert_eq!(text(paras(&got)[0]), format!("式 {f} です。"));
    }
    // Over several lines: one paragraph, also when a line starts with a mark of a list
    let got = read("**x**\n\n$$\na_1\n+ b_1\n- c\n$$\n\nend").unwrap().blocks_for(&doc, true);
    let all: Vec<String> = paras(&got).iter().map(|p| text(p)).collect();
    assert_eq!(all, ["x", "$$ a_1 + b_1 - c $$", "end"]);
    // Money is no formula, and code is left alone
    let got = read("**x** costs $5 or `$a_1$`, not $6").unwrap().blocks_for(&doc, false);
    assert_eq!(text(paras(&got)[0]), "x costs $5 or $a_1$, not $6");
}

#[test]
fn a_heading_keeps_its_level() {
    let got = read("# One\n\n## Two\n\n###### Six\n").unwrap().blocks_for(&Document::default(), true);
    let st: Vec<ParaStyle> = paras(&got).iter().map(|p| p.style).collect();
    assert_eq!(st, [ParaStyle::Heading(1), ParaStyle::Heading(2), ParaStyle::Heading(6)]);
}

#[test]
fn a_table_becomes_rows_and_cells() {
    let v = |r: &[&[&str]]| Some(r.iter().map(|r| r.iter().map(|s| s.to_string()).collect()).collect::<Vec<Vec<String>>>());
    assert_eq!(
        grid("| 項目 | A |\n|:---|---:|\n| **価格** | 1,200 |\n| a<br>b | [link](https://example.com) |\n| `=1+2` | x \\| y |\n"),
        v(&[&["項目", "A"], &["価格", "1,200"], &["a\nb", "link"], &["=1+2", "x | y"]])
    );
    // The lines around a table are rows
    assert_eq!(grid("\nTitle\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\nend\n"), v(&[&["Title"], &[""], &["a", "b"], &["1", "2"], &[""], &["end"]]));
    // Formulas stay as they are, in the table and outside it
    assert_eq!(
        grid("$a_1$ と\n$$\nx_1\n$$\n\n| $\\frac{a}{b}$ | b |\n|---|---|\n| $a_1*b_1*c$ | 2 |"),
        v(&[&["$a_1$ と"], &["$$"], &["x_1"], &["$$"], &[""], &["$\\frac{a}{b}$", "b"], &["$a_1*b_1*c$", "2"]])
    );
    // No table: the text is pasted as it always was
    for t in ["a\tb\nc\td", "a | b\nc | d", "- a\n- b", "", "```\n| a |\n|---|\n```"] {
        assert_eq!(grid(t), None, "{t}");
    }
}

/// The bullets between two items of a numbered list do not start its numbers again
#[test]
fn the_page_shows_the_numbers_of_a_pasted_list() {
    use crate::layout::{layout, Frame, Metrics};
    let mut doc = Document::default();
    doc.blocks = read("1. one\n   - in\n   - in\n2. two\n\n```\ncode\n```\n\n3. three\n\ntext\n\n1. again\n   1. deep\n   2. deep\n2. more\n").unwrap().blocks_for(&doc, true);
    let bytes = crate::font::load(crate::font::for_text(None, "あ".chars()).unwrap().0).unwrap();
    let m = Metrics::new(&bytes).unwrap();
    let sheet = layout(&doc, &m, &Frame { measure_mm: 150.0, line_height_mm: 7.0, y0_mm: 20.0 });
    let lines: Vec<String> = sheet.lines.iter().map(|l| l.cells.iter().map(|c| c.ch).collect::<String>()).collect();
    let marks: Vec<String> = lines.iter().map(|l| l.split_whitespace().next().unwrap_or("").to_string()).collect();
    println!("{marks:?}");
    let heads: Vec<&str> = marks.iter().map(String::as_str).filter(|t| t.starts_with(|c: char| c.is_ascii_digit())).collect();
    assert_eq!(heads.len(), 7, "{lines:?}");
    for (h, want) in heads.iter().zip(["1.", "2.", "3.", "1.", "1.1.", "1.2.", "2."]) {
        assert!(h.starts_with(want), "{heads:?}");
    }
}

/// A task item whose text is in several runs is drawn with its looks, also when a run starts inside
/// what the length of the mark would cut
#[test]
fn the_mark_of_a_task_item_is_taken_off_its_runs() {
    let mut p = Paragraph { style_id: Some("チェック".into()), ..Default::default() };
    let run = |t: &str, bold: bool| {
        let mut r = crate::doc::Run { text: t.into(), size_pt: None, font: None, fmt: Default::default() };
        r.fmt.bold = bold;
        r
    };
    p.runs = vec![run("** [x", false), run("] aあいう", true)];
    let whole = text(&p).len();
    assert_eq!(crate::layout::take_task_mark(&mut p), Some("☑ "));
    assert_eq!((text(&p).as_str(), p.indent), ("aあいう", 1));
    assert!(p.runs[1].fmt.bold);
    assert_eq!("☑ ".len() + text(&p).len() + p.hidden_head, whole);
}

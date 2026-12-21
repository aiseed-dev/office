//! Tests of the HTML reader and writer with source keeping (`html_doc.rs`)

use crate::doc::{Block, ListKind, ParaStyle};
use crate::html_doc::{read, write};

fn texts(d: &crate::Document) -> Vec<String> {
    d.paragraphs().map(|p| p.runs.iter().map(|r| r.text.as_str()).collect::<String>()).collect()
}

const COLS: &str = "<p>前</p>\n<div class=\"columns columns-2\">\n  <div class=\"col\"><h2>左</h2><p>左の文</p></div>\n  <div><p>右の文</p><ul><li>一</li></ul></div>\n</div>\n<p>後</p>\n";

#[test]
fn columns_are_a_table_and_come_back_as_divs() {
    let d = read(COLS);
    assert_eq!(write(&d).0, COLS);
    let t = d.tables().next().expect("columns are a table");
    assert_eq!(t.rows.len(), 1);
    assert_eq!(t.rows[0].len(), 2);
    assert_eq!(t.rows[0][0].paragraphs.len(), 2);
    assert_eq!(texts(&d)[0], "前");
    // An edit inside a cell rewrites the block and keeps the classes
    let mut d = read(COLS);
    if let Some(Block::Table(t)) = d.blocks.get_mut(1) {
        t.rows[0][1].paragraphs[0].runs[0].text = "右を直した".into();
    }
    let out = write(&d).0;
    assert!(out.contains("<div class=\"columns columns-2\">\n<div class=\"col\">\n<h2>左</h2>\n<p>左の文</p>\n</div>\n<div>\n<p>右を直した</p>"), "{out}");
    assert!(out.starts_with("<p>前</p>\n<div") && out.ends_with("</div>\n<p>後</p>\n"), "{out}");
    let back = read(&out);
    assert_eq!(back.tables().next().unwrap().rows[0].len(), 2);
}

#[test]
fn a_gallery_and_a_block_made_by_the_editor_are_written_as_divs() {
    let d = read("<div class=\"gallery\"><img src=\"a.png\" alt=\"一\"><img src=\"b.png\"></div>");
    let t = d.tables().next().unwrap();
    assert_eq!(t.rows[0].len(), 2);
    assert_eq!(write(&d).0, "<div class=\"gallery\"><img src=\"a.png\" alt=\"一\"><img src=\"b.png\"></div>");
    let mut d = read("<p>x</p>");
    d.blocks.push(crate::html_doc::columns_block(3, "columns columns-3"));
    let out = write(&d).0;
    assert_eq!(out, "<p>x</p>\n<div class=\"columns columns-3\">\n<div></div>\n<div></div>\n<div></div>\n</div>");
}

#[test]
fn an_embed_is_a_placeholder_that_is_written_as_an_iframe() {
    use crate::html_doc::{embed_address, embed_paragraph};
    assert_eq!(embed_address("https://www.youtube.com/watch?v=abc123&t=5").as_deref(), Some("https://www.youtube.com/embed/abc123"));
    assert_eq!(embed_address("https://youtu.be/abc123?si=x").as_deref(), Some("https://www.youtube.com/embed/abc123"));
    assert_eq!(embed_address("https://maps.example/embed?pb=1").as_deref(), Some("https://maps.example/embed?pb=1"));
    assert_eq!(embed_address("javascript:alert(1)"), None);
    assert_eq!(embed_address("see https://x.example"), None);
    let mut d = read("<p>x</p>");
    d.blocks.push(Block::Para(embed_paragraph("https://www.youtube.com/embed/abc123")));
    let out = write(&d).0;
    assert!(out.contains("<iframe src=\"https://www.youtube.com/embed/abc123\" width=\"560\" height=\"315\" allowfullscreen></iframe>"), "{out}");
    assert!(texts(&d)[1].starts_with("[iframe] YouTube"));
}

const PAGE: &str = "<!DOCTYPE html>\n<html lang=\"ja\">\n<head>\n<meta charset=\"utf-8\">\n<title>見本</title>\n<style>p { color: red }</style>\n<script>if (1 < 2) { document.write('<p>x</p>') }</script>\n</head>\n<body class=\"page\">\n<!-- header -->\n<div class=\"wrap\">\n  <h1 id=\"top\">題名</h1>\n  <p class=\"lead\">本文の<b>太字</b>と<a href=\"https://example.com/?a=1&amp;b=2\">リンク</a>。</p>\n  <ul>\n    <li>一</li>\n    <li>二<ul><li>二の一</li></ul></li>\n  </ul>\n  <iframe src=\"https://www.youtube.com/embed/abc\" width=\"560\"></iframe>\n  <table class=\"t\">\n    <tr><th>名前</th><th>数</th></tr>\n    <tr><td>りんご</td><td>3</td></tr>\n  </table>\n  <pre><code>let x = 1;\nlet y = &lt;2&gt;;\n</code></pre>\n  <blockquote><p>引用です</p></blockquote>\n  <hr>\n  <p>最後の段落<br>改行あり &nbsp;&copy;</p>\n</div>\n<script src=\"app.js\"></script>\n</body>\n</html>\n";

#[test]
fn an_unchanged_page_is_written_byte_for_byte() {
    for src in [PAGE, &PAGE.replace('\n', "\r\n"), "<p>断片だけ</p>", "", "<p>x", "no tags at all", "<ul><li>a<li>b</ul><p>unclosed<p>second", "<body><div><p>a</p></div></body>"] {
        let d = read(src);
        assert_eq!(write(&d).0, src, "{src:?}");
    }
}

#[test]
fn the_page_is_read_into_blocks() {
    let d = read(PAGE);
    let t = texts(&d);
    assert_eq!(t[0], "題名");
    assert_eq!(t[1], "本文の太字とリンク。");
    assert_eq!(&t[2..5], ["一", "二", "二の一"]);
    assert!(t[5].starts_with("[iframe] YouTube https://www.youtube.com/embed/abc"), "{t:?}");
    let ps: Vec<_> = d.paragraphs().collect();
    assert_eq!(ps[0].style, ParaStyle::Heading(1));
    assert_eq!(ps[2].list, ListKind::Bullet);
    assert_eq!(ps[4].indent, 1);
    assert!(ps[1].runs.iter().any(|r| r.fmt.bold && r.text == "太字"));
    assert!(ps[1].runs.iter().any(|r| r.fmt.link.as_deref() == Some("https://example.com/?a=1&b=2")));
    assert_eq!(d.tables().count(), 1);
    assert!(t.iter().any(|x| x == "let x = 1;"));
    assert!(t.iter().any(|x| x == "let y = <2>;"));
    assert!(ps.iter().any(|p| p.style == ParaStyle::Quote));
    assert_eq!(d.props.title, "見本");
}

fn edit_first_text(d: &mut crate::Document, from: &str, to: &str) {
    for b in &mut d.blocks {
        if let Block::Para(p) = b {
            for r in &mut p.runs {
                if r.text.contains(from) {
                    r.text = r.text.replace(from, to);
                    return;
                }
            }
        }
    }
    panic!("no text {from}");
}

#[test]
fn one_edit_changes_only_that_element() {
    let mut d = read(PAGE);
    edit_first_text(&mut d, "最後の段落", "最後の段落を直した");
    let out = write(&d).0;
    let a: Vec<&str> = PAGE.lines().collect();
    let b: Vec<&str> = out.lines().collect();
    assert_eq!(a.len(), b.len());
    let diff: Vec<usize> = (0..a.len()).filter(|&i| a[i] != b[i]).collect();
    assert_eq!(diff.len(), 1, "{diff:?}\n{out}");
    assert!(b[diff[0]].contains("最後の段落を直した"));
    // The head, the script, the comment and the classes are what they were
    assert!(out.contains("<script>if (1 < 2) { document.write('<p>x</p>') }</script>"));
    assert!(out.contains("<!-- header -->"));
    assert!(out.contains("<div class=\"wrap\">"));
    assert!(out.contains("<body class=\"page\">"));
}

#[test]
fn an_edited_element_keeps_its_attributes() {
    let mut d = read(PAGE);
    edit_first_text(&mut d, "題名", "新しい題名");
    let out = write(&d).0;
    assert!(out.contains("<h1 id=\"top\">新しい題名</h1>"), "{out}");
    let mut d = read(PAGE);
    edit_first_text(&mut d, "本文の", "本文は");
    let out = write(&d).0;
    assert!(out.contains("<p class=\"lead\">本文は<strong>太字</strong>と<a href=\"https://example.com/?a=1&amp;b=2\">リンク</a>。</p>"), "{out}");
}

#[test]
fn a_changed_heading_level_is_written_as_the_new_tag() {
    let mut d = read(PAGE);
    if let Some(Block::Para(p)) = d.blocks.first_mut() {
        p.style = ParaStyle::Heading(6);
    }
    let out = write(&d).0;
    assert!(out.contains("<h6>題名</h6>"), "{out}");
}

#[test]
fn an_embedded_element_is_never_changed() {
    let mut d = read(PAGE);
    edit_first_text(&mut d, "[iframe]", "[iframe] edited");
    let out = write(&d).0;
    assert!(out.contains("<iframe src=\"https://www.youtube.com/embed/abc\" width=\"560\"></iframe>"), "{out}");
}

#[test]
fn a_new_paragraph_is_put_in_line_and_a_removed_one_leaves_no_blank_line() {
    let mut d = read(PAGE);
    // Insert a paragraph after the first one
    let mut p = match &d.blocks[1] {
        Block::Para(p) => p.clone(),
        _ => unreachable!(),
    };
    p.runs.truncate(1);
    p.runs[0].text = "新しい段落".into();
    p.runs[0].fmt = Default::default();
    d.blocks.insert(2, Block::Para(p));
    let out = write(&d).0;
    assert!(out.contains("</p>\n  <p>新しい段落</p>\n  <ul>"), "{out}");
    // Remove the quote
    let mut d = read(PAGE);
    let at = d.blocks.iter().position(|b| matches!(b, Block::Para(p) if p.style == ParaStyle::Quote)).unwrap();
    d.blocks.remove(at);
    let out = write(&d).0;
    assert!(!out.contains("引用です") && !out.contains("blockquote"));
    assert!(!out.contains("\n\n"), "{out}");
    assert!(out.contains("</pre>\n  <hr>"), "{out}");
}

#[test]
fn text_with_marks_is_written_with_tags_of_meaning() {
    let mut d = read("<p>a</p>");
    if let Some(Block::Para(p)) = d.blocks.first_mut() {
        let mut r = p.runs[0].clone();
        r.text = "強調".into();
        r.fmt.bold = true;
        r.fmt.italic = true;
        let mut u = r.clone();
        u.text = "下線 & <>".into();
        u.fmt.bold = false;
        u.fmt.italic = false;
        u.fmt.underline = true;
        u.fmt.strike = true;
        let mut c = r.clone();
        c.text = "code".into();
        c.fmt = Default::default();
        c.fmt.style_id = Some(crate::adoc::MONO.to_string());
        p.runs.push(r);
        p.runs.push(u);
        p.runs.push(c);
    }
    let out = write(&d).0;
    assert_eq!(out, "<p>a<strong><em>強調</em></strong><u><s>下線 &amp; &lt;&gt;</s></u><code>code</code></p>");
}

#[test]
fn a_list_is_written_with_nested_lists() {
    let mut d = read("<p>x</p>\n<ul><li>a</li><li>b<ul><li>c</li></ul></li></ul>");
    // Make the list changed
    if let Some(Block::Para(p)) = d.blocks.get_mut(1) {
        p.runs[0].text = "A".into();
    }
    let out = write(&d).0;
    assert_eq!(out, "<p>x</p>\n<ul>\n<li>A</li>\n<li>b<ul>\n<li>c</li>\n</ul></li>\n</ul>");
    let d2 = read(&out);
    assert_eq!(texts(&d2), ["x", "A", "b", "c"]);
}

#[test]
fn a_table_edit_writes_a_table_that_reads_back_the_same() {
    let mut d = read("<table><tr><th>名前</th><th>数</th></tr><tr><td>りんご</td><td>3</td></tr></table>");
    if let Some(Block::Table(t)) = d.blocks.first_mut() {
        t.rows[1][1].paragraphs[0].runs[0].text = "4".into();
    }
    let out = write(&d).0;
    assert!(out.contains("<th>名前</th><th>数</th>") && out.contains("<td>りんご</td><td>4</td>"), "{out}");
    let d2 = read(&out);
    assert_eq!(d2.tables().count(), 1);
    assert!(d2.tables().next().unwrap().header_row);
}

#[test]
fn a_document_that_is_not_a_page_is_written_as_a_new_page() {
    let d = crate::md::read("# 題\n\n本文\n");
    let (out, _) = write(&d);
    assert!(out.starts_with("<!DOCTYPE html>") && out.contains("<h1>題</h1>") && out.contains("<p>本文</p>"), "{out}");
}

#[test]
fn the_samples_of_the_repository_come_back_unchanged() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../sample/html");
    let mut n = 0;
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.extension().is_some_and(|x| x == "html") {
            let Ok(src) = String::from_utf8(std::fs::read(&p).unwrap()) else { continue };
            let d = read(&src);
            assert_eq!(write(&d).0, src, "{}", p.display());
            n += 1;
        }
    }
    assert!(n >= 8, "{n}");
}

/// Pages listed in the file named by `OW_HTML_LIST` (one path to a line) come back unchanged.
/// Run by hand: `OW_HTML_LIST=list.txt cargo test -p typeset --lib pages_of_a_list -- --ignored`
#[test]
#[ignore]
fn pages_of_a_list_come_back_unchanged() {
    let Ok(list) = std::env::var("OW_HTML_LIST") else { return };
    let (mut n, mut bad) = (0, Vec::new());
    for l in std::fs::read_to_string(list).unwrap().lines() {
        let Ok(src) = std::fs::read_to_string(l) else { continue };
        let d = read(&src);
        n += 1;
        if write(&d).0 != src {
            bad.push(l.to_string());
        }
    }
    assert!(bad.is_empty(), "{} of {n} changed: {:?}", bad.len(), &bad[..bad.len().min(10)]);
}

/// One edit to the first paragraph of each listed page changes only the text around it.
/// Prints the pages where the changed stretch is long. Run by hand like the test above.
#[test]
#[ignore]
fn one_edit_in_pages_of_a_list_stays_local() {
    let Ok(list) = std::env::var("OW_HTML_LIST") else { return };
    let mut report = Vec::new();
    for l in std::fs::read_to_string(list).unwrap().lines() {
        let Ok(src) = std::fs::read_to_string(l) else { continue };
        let mut d = read(&src);
        let Some(i) = d.blocks.iter().position(|b| matches!(b, Block::Para(p) if p.style_id.is_none() && p.list == ListKind::None && p.runs.iter().any(|r| !r.text.is_empty()))) else { continue };
        if let Block::Para(p) = &mut d.blocks[i] {
            p.runs.last_mut().unwrap().text.push('X');
        }
        let out = write(&d).0;
        let pre = src.bytes().zip(out.bytes()).take_while(|(a, b)| a == b).count();
        let suf = src.bytes().rev().zip(out.bytes().rev()).take_while(|(a, b)| a == b).count();
        let span = out.len().saturating_sub(pre + suf);
        if span > 1500 || pre + suf > src.len() + 1 {
            report.push(format!("{l}: {span} bytes changed of {}", src.len()));
        }
    }
    assert!(report.is_empty(), "{report:#?}");
}

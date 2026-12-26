//! Tests of pasting HTML: the forms in which programs put it on the clipboard

use super::*;

/// Blocks as short lines: `H2 text`, `- item`, `1. item`, `> quote`, `| a | b |`; `**bold**`,
/// `_italic_`, `~strike~`, `[text](address)`; two spaces for each level
fn show(blocks: &[Block]) -> String {
    fn para(p: &Paragraph) -> String {
        let mut o = "  ".repeat(p.indent as usize);
        o += match (p.style, p.list) {
            (ParaStyle::Heading(n), _) => ["", "H1 ", "H2 ", "H3 ", "H4 ", "H5 ", "H6 "][n as usize],
            (ParaStyle::Title, _) => "T ",
            (ParaStyle::Quote, _) => "> ",
            (_, ListKind::Bullet) => "- ",
            (_, ListKind::Number) => "1. ",
            _ => "",
        };
        match p.align {
            Align::Center => o += "(c) ",
            Align::Right => o += "(r) ",
            _ => {}
        }
        for r in &p.runs {
            let mut t = r.text.replace('\n', "/");
            for (on, m) in [(r.fmt.bold, "**"), (r.fmt.italic, "_"), (r.fmt.strike, "~"), (r.fmt.underline, "+"), (r.fmt.superscript, "^"), (r.font.is_some() || r.fmt.style_id.is_some(), "`")] {
                if on {
                    t = format!("{m}{t}{m}");
                }
            }
            if let Some(l) = &r.fmt.link {
                t = format!("[{t}]({l})");
            }
            o += &t;
        }
        o
    }
    let mut out = Vec::new();
    for b in blocks {
        match b {
            Block::Para(p) => out.push(para(p)),
            Block::Table(t) => {
                for r in &t.rows {
                    let cells = r.iter().map(|c| {
                        let w = if c.col_span > 1 { format!("{}+", c.col_span) } else { String::new() };
                        if c.v_merge == VMerge::Continue {
                            return format!("{w}^");
                        }
                        format!("{w}{}", c.paragraphs.iter().map(para).collect::<Vec<_>>().join("¶"))
                    });
                    out.push(format!("| {} |", cells.collect::<Vec<_>>().join(" | ")));
                }
            }
        }
    }
    out.join("\n")
}

fn paste(html: &str) -> String {
    read(html, "", &Document::default(), true).map(|b| show(&b)).unwrap_or_else(|| "TEXT".into())
}

#[test]
fn a_page_of_a_browser() {
    // Chrome writes the computed style on every element that was copied
    let html = r#"<meta charset='utf-8'><h2 style="color: rgb(32, 33, 34); font-weight: 600; text-align: start;">歴史</h2>
<p style="font-weight: 400; margin: 0px;">文の<b>太字</b>と<span> </span><a href="https://example.com/a?b=1&amp;c=2" style="text-decoration: underline;">リンク</a>、<i>斜体</i>。<sup>[1]</sup></p>
<ul><li>一つ</li><li>二つ<ol><li>中の一</li><li>中の二</li></ol></li></ul><br class="Apple-interchange-newline">"#;
    assert_eq!(paste(html), "H2 歴史\n文の**太字**と [リンク](https://example.com/a?b=1&c=2)、_斜体_。^[1]^\n- 一つ\n- 二つ\n  1. 中の一\n  1. 中の二");
}

#[test]
fn a_page_of_google_docs() {
    // All is in a `b` that is not bold, and the looks are in `style`
    let html = r#"<meta charset="utf-8"><b style="font-weight:normal;" id="docs-internal-guid-1"><p dir="ltr" style="text-align:center;"><span style="font-weight:400;">前</span><span style="font-weight:700;text-decoration:underline;">太</span><span style="font-style:italic;">斜</span></p><br /><p dir="ltr"><span>後</span></p></b>"#;
    assert_eq!(paste(html), "(c) 前+**太**+_斜_\n後");
}

#[test]
fn a_document_of_word() {
    let html = "<html xmlns:o=\"urn:schemas-microsoft-com:office:office\"><head><style>p {x:1}</style></head><body lang=JA><!--StartFragment-->\r\n\r\n<p class=MsoTitle>報告<o:p></o:p></p>\r\n<h1>はじ\r\nめに</h1>\r\n<p class=MsoNormal>長い文は\r\n途中で折れる and\r\nwords<o:p></o:p></p>\r\n<p class=MsoNormal><o:p>&nbsp;</o:p></p>\r\n<p class=MsoListParagraph style='margin-left:21.0pt;mso-list:l0 level1 lfo1'><![if !supportLists]><span style='font-family:Wingdings;mso-list:Ignore'>l<span style='font:7.0pt \"Times New Roman\"'>&nbsp;&nbsp;</span></span><![endif]>丸</p>\r\n<p class=MsoListParagraph style='mso-list:l1 level1 lfo2'><span style='mso-list:Ignore'>1.<span>&nbsp; </span></span>番号</p>\r\n<p class=MsoListParagraph style='mso-list:l1 level2 lfo2'><span style='mso-list:Ignore'>(a)<span>&nbsp; </span></span>下</p><!--EndFragment--></body></html>";
    assert_eq!(paste(html), "T 報告\nH1 はじめに\n長い文は途中で折れる and words\n\n- 丸\n1. 番号\n  1. 下");
    let b = read(html, "", &Document::default(), true).unwrap();
    let ids: Vec<_> = b.iter().filter_map(|b| if let Block::Para(p) = b { p.list_id } else { None }).collect();
    assert_eq!(ids.len(), 2, "a bullet of a docx has no list of its own");
    assert_eq!(ids[0], ids[1], "the two levels are of one list");
}

#[test]
fn merged_cells() {
    let html = "<table><thead><tr><th rowspan=2>品</th><th colspan=2>数</th></tr><tr><th>春</th><th>夏</th></tr></thead><tbody><tr><td>米<td align=right>1<td><b>2</b><p>下</p></tr></tbody></table>";
    assert_eq!(paste(html), "| **品** | 2+**数** |\n| ^ | **春** | **夏** |\n| 米 | (r) 1 | **2**¶下 |");
    // A cell that goes past the last row, and rows of unequal length
    assert_eq!(paste("<table><tr><td rowspan=9>a<td>b<td>c<tr><td>d</table>"), "| a | b | c |\n| ^ | d |  |");
    // A table that only places things
    assert_eq!(paste("<table><tr><td><h3>見出し</h3><p>文</p></td></tr></table>"), "H3 見出し\n文");
}

#[test]
fn code_formulas_and_pictures() {
    assert_eq!(paste("<p>次</p><pre><code>a &lt; b\n  c</code></pre><p>と<code>x</code></p>"), "次\na < b\n  c\nと`x`".replace("a < b", "`a < b`").replace("  c", "`  c`"));
    let katex = r#"<p>式は<span class="katex"><span class="katex-mathml"><math><semantics><mrow><mi>E</mi></mrow><annotation encoding="application/x-tex">E=mc^2</annotation></semantics></math></span><span class="katex-html" aria-hidden="true">E=mc2</span></span><b>です</b></p>"#;
    assert_eq!(paste(katex), "式は$E=mc^2$**です**");
    // Nothing is loaded; a picture with no words says nothing
    assert_eq!(paste(r#"<p>図<img src="https://example.com/a.png" alt="花"><img src="data:image/png;base64,AAAA" alt="x"></p>"#), "図[花](https://example.com/a.png)");
}

#[test]
fn what_is_only_text_stays_text() {
    assert_eq!(paste("<meta charset='utf-8'><span style=\"color: red; font-size: 14px\">ただの文</span>"), "TEXT");
    // Source code of an editor: coloured spans with fixed spaces
    let code = r#"<meta charset='utf-8'><div style="color: #ccc;background-color: #1f1f1f;font-family: 'Droid Sans Mono', monospace;white-space: pre;"><div><span style="color: #c586c0;font-weight:bold">if</span> x:</div></div>"#;
    assert_eq!(paste(code), "TEXT");
    // A chat page that puts its Markdown in the text
    assert!(read("<p><b>x</b></p>", "**x**", &Document::default(), true).is_none());
    assert!(read("<p><b>x</b></p>", "x", &Document::default(), true).is_some());
}

#[test]
fn an_adoc_document_writes_what_was_pasted() {
    let html = "<h2>題</h2><ol start=1><li>一<ul><li>中</li></ul></li><li>二</li></ol><table><tr><th>a<th>b<tr><td colspan=2>c</table><pre>x\ny</pre><hr><p>終<a href='about:blank'>わり</a></p>";
    let mut d = Document { blocks: read(html, "", &Document::default(), false).unwrap(), ..Default::default() };
    d.blocks.insert(0, Block::Para(Paragraph { runs: vec![Run { text: "前".into(), size_pt: None, font: None, fmt: Default::default() }], ..Default::default() }));
    let adoc = crate::adoc::write(&d);
    for want in ["=== 題", ". 一\n\n** 中\n\n. 二", "2+|c", "----\nx\ny\n----", "'''", "終わり"] {
        assert!(adoc.contains(want), "{want} is missing in\n{adoc}");
    }
}

#[test]
fn deep_and_broken_pages_end() {
    let deep = format!("<h1>T</h1>{}<b>x</b>{}<p>after</p>", "<div>".repeat(5000), "</div>".repeat(5000));
    let got = paste(&deep);
    assert!(got.contains('x') && got.contains("after"), "{got}");
    // A megabyte of open tags, on the stack that the main thread of Windows has
    let far = format!("<h1>T</h1>{}far<p><b>end</b>", "<div>".repeat(200_000));
    let got = std::thread::Builder::new().stack_size(if cfg!(debug_assertions) { 2 << 20 } else { 1 << 20 }).spawn(move || paste(&far)).unwrap().join().unwrap();
    assert!(got.contains("far") && got.contains("end"), "{got}");
    let _ = paste(&"<ul><li>".repeat(300));
    let _ = paste("<table><tr><td rowspan=4000000000 colspan=4000000000>x");
    let _ = paste("<p style='mso-list:l0 level99 lfo1'>x");
}

//! Tests of an HTML page opened as a document: the panel, the grey buttons, and a save that
//! writes back what was not changed as it was (src/mdpanel.rs, typeset::html_doc).

use crate::*;

const PAGE: &str = "<!DOCTYPE html>\n<html lang=\"ja\">\n<head>\n<meta charset=\"utf-8\">\n<title>見本</title>\n<script>var a = '<p>x</p>';</script>\n</head>\n<body>\n<!-- menu -->\n<div class=\"wrap\">\n<h1 id=\"top\">題名</h1>\n<p class=\"lead\">最初の段落。</p>\n<p>次の段落。</p>\n<iframe src=\"https://www.youtube.com/embed/abc\"></iframe>\n<table>\n<tr><th>名前</th><th>数</th></tr>\n<tr><td>りんご</td><td>3</td></tr>\n</table>\n</div>\n</body>\n</html>\n";

fn html_file(name: &str, text: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("ow-htmlpanel-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(name);
    std::fs::write(&p, text).unwrap();
    p
}

fn button(id: &str) -> &'static ribbon::Cmd {
    ribbon::base().iter().flat_map(|t| t.cmds.iter()).find(|c| c.id == id).expect("a button of the ribbon")
}

#[gpui::test]
fn an_html_page_shows_the_html_panel(cx: &mut gpui::TestAppContext) {
    let html = html_file("panel.html", PAGE);
    let adoc = html_file("panel.adoc", "= 題\n\n本文です。\n");
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, _cx| {
        this.open(html.clone());
        assert!(this.is_html_doc() && !this.is_md_doc());
        assert!(this.rp_is_markdown(), "an .html page shows the HTML panel");
        assert_eq!(this.path.as_deref(), Some(html.as_path()));
        assert!(!this.dirty);
        this.open(adoc.clone());
        assert!(!this.is_html_doc());
        assert!(!this.rp_is_markdown());
    });
}

#[gpui::test]
fn buttons_html_cannot_write_are_grey(cx: &mut gpui::TestAppContext) {
    let html = html_file("grey.html", PAGE);
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, cx| {
        this.open(html.clone());
        for id in ["fontcolor", "highlight", "align-center", "fontname", "fontsize", "pagemargins", "edit-header", "insshape", "footnote", "track-changes", "paracolor", "linespace", "co-addcomment"] {
            assert!(!this.usable_here(button(id)), "{id} is grey in an .html");
        }
        for id in ["bold", "italic", "underline", "strikeout", "superscript", "markers", "numbering", "instable", "insimage", "inshyperlink", "save"] {
            assert!(this.usable_here(button(id)), "{id} works in an .html");
        }
        // A grey key says why and changes nothing
        this.ed.select_all();
        let before = this.doc.clone();
        this.run_cmd("footnote", cx);
        assert_eq!(this.status.to_string(), ui::t!("html_not_here"));
        assert!(this.doc == before);
        // The checklist is not an HTML thing
        this.run_cmd("mdp-checklist", cx);
        assert!(this.doc == before);
    });
}

#[gpui::test]
fn saving_an_unchanged_page_leaves_the_file_as_it_was(cx: &mut gpui::TestAppContext) {
    let html = html_file("same.html", PAGE);
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, _cx| {
        this.open(html.clone());
        this.save_to(html.clone());
        assert_eq!(std::fs::read_to_string(&html).unwrap(), PAGE);
        assert!(!this.dirty);
    });
}

#[gpui::test]
fn a_panel_change_rewrites_only_that_element(cx: &mut gpui::TestAppContext) {
    let html = html_file("edit.html", PAGE);
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, cx| {
        this.open(html.clone());
        // The second paragraph becomes a level-2 heading
        let at = this.ed.text().find("次の").unwrap();
        this.ed.move_to(at, false);
        this.run_cmd("mdp-h2", cx);
        this.save_to(html.clone());
        let out = std::fs::read_to_string(&html).unwrap();
        assert_eq!(out, PAGE.replace("<p>次の段落。</p>", "<h2>次の段落。</h2>"), "{out}");
        // A quote, a code block, back to a paragraph
        this.run_cmd("mdp-quote", cx);
        this.save_to(html.clone());
        assert!(std::fs::read_to_string(&html).unwrap().contains("<blockquote><p>次の段落。</p></blockquote>"));
        this.run_cmd("mdp-code-block", cx);
        this.save_to(html.clone());
        assert!(std::fs::read_to_string(&html).unwrap().contains("<pre><code>次の段落。</code></pre>"));
        this.run_cmd("mdp-normal", cx);
        this.save_to(html.clone());
        assert_eq!(std::fs::read_to_string(&html).unwrap(), PAGE);
        // Bold on the first paragraph keeps its class
        let at = this.ed.text().find("最初").unwrap();
        this.ed.move_to(at, false);
        this.ed.move_to(at + "最初".len(), true);
        this.run_cmd("bold", cx);
        this.save_to(html.clone());
        let out = std::fs::read_to_string(&html).unwrap();
        assert!(out.contains("<p class=\"lead\"><strong>最初</strong>の段落。</p>"), "{out}");
        assert!(out.contains("<iframe src=\"https://www.youtube.com/embed/abc\"></iframe>"));
        assert!(out.contains("<script>var a = '<p>x</p>';</script>") && out.contains("<!-- menu -->"));
    });
}

#[gpui::test]
fn the_panel_puts_in_an_embed_and_columns(cx: &mut gpui::TestAppContext) {
    let html = html_file("blocks.html", "<h1>題</h1>\n<p>https://youtu.be/abc123?si=x</p>\n<p>終わり</p>\n");
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, cx| {
        this.open(html.clone());
        // Without an address nothing is put in and the status says what to do
        let at = this.ed.text().find("終わり").unwrap();
        this.ed.move_to(at, false);
        this.run_cmd("mdp-embed", cx);
        assert_eq!(this.status.to_string(), ui::t!("html_embed_address"));
        // The selected address, under the paragraph of the caret
        let a = this.ed.text().find("https").unwrap();
        this.ed.move_to(a, false);
        this.ed.move_to(a + "https://youtu.be/abc123?si=x".len(), true);
        this.run_cmd("mdp-embed", cx);
        this.save_to(html.clone());
        let out = std::fs::read_to_string(&html).unwrap();
        assert!(out.contains("</p>\n<iframe src=\"https://www.youtube.com/embed/abc123\" width=\"560\" height=\"315\" allowfullscreen></iframe>\n<p>終わり</p>"), "{out}");
        // The embed is shown as a line that names the service; nothing is loaded
        assert!(this.ed.text().contains("[iframe] YouTube https://www.youtube.com/embed/abc123"));
        // Columns, then a gallery
        let at = this.ed.text().find("終わり").unwrap();
        this.ed.move_to(at, false);
        this.run_cmd("mdp-cols2", cx);
        this.run_cmd("mdp-gallery", cx);
        this.save_to(html.clone());
        let out = std::fs::read_to_string(&html).unwrap();
        assert!(out.contains("<div class=\"columns columns-2\">\n<div></div>\n<div></div>\n</div>"), "{out}");
        assert!(out.contains("<div class=\"gallery\">"), "{out}");
        assert_eq!(this.doc.tables().count(), 2);
        // The panel buttons do nothing in a Markdown document
        let md = html_file("blocks.md", "本文\n");
        this.open(md);
        let before = this.doc.clone();
        this.run_cmd("mdp-cols2", cx);
        assert!(this.doc == before);
    });
}

#[gpui::test]
fn a_page_with_columns_opens_as_a_table_and_saves_unchanged(cx: &mut gpui::TestAppContext) {
    let src = "<h1>題</h1>\n<div class=\"columns columns-2\">\n  <div><p>左</p></div>\n  <div><p>右</p></div>\n</div>\n";
    let html = html_file("cols.html", src);
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, _cx| {
        this.open(html.clone());
        assert_eq!(this.doc.tables().count(), 1);
        this.save_to(html.clone());
        assert_eq!(std::fs::read_to_string(&html).unwrap(), src);
    });
}

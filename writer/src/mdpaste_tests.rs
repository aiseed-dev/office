//! Tests of pasting Markdown text into a document

use super::*;
use typeset::{Block, ParaStyle};

const ANSWER: &str = "## 比較\n\n次は**重要**です。\n\n| 項目 | A |\n|---|---:|\n| 価格 | 1,200 |\n\n1. 最初\n   - 中\n2. 次\n\n- [x] 済み\n\n```python\nx = 1\n```\n\n終わりです。\n";

fn clip(cx: &mut Context<Writer>, t: &str) {
    cx.write_to_clipboard(gpui::ClipboardItem::new_string(t.to_string()));
}
fn open(this: &mut Writer, native: bool, text: &str) {
    this.target = Target::Body;
    this.native = native;
    this.doc = Document::plain(text);
    this.ed = Editor::new(text);
    this.relayout();
}
fn styles(this: &Writer) -> Vec<(ParaStyle, String)> {
    this.doc.paragraphs().map(|p| (p.style, p.runs.iter().map(|r| r.text.as_str()).collect())).collect()
}

#[gpui::test]
fn an_answer_becomes_headings_lists_and_tables(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, cx| {
        for native in [true, false] {
            open(this, native, "");
            clip(cx, ANSWER);
            this.paste_now(cx);
            let ps = styles(this);
            assert_eq!(ps[0], (ParaStyle::Heading(2), "比較".into()), "native {native}: {ps:?}");
            assert_eq!(this.doc.tables().count(), 1);
            assert!(this.doc.paragraphs().nth(1).unwrap().runs.iter().any(|r| r.text == "重要" && r.fmt.bold));
            assert_eq!(ps.last().unwrap().1, "終わりです。", "no empty paragraph is left");
            assert_eq!(this.ed.cursor(), this.ed.text().len(), "the caret is after the pasted text");
            assert_eq!(this.ed.text(), this.doc.body_text());
            assert!(this.status.to_string().contains("Ctrl+Shift+V"));
            // One step of undo takes it all away
            this.undo_step();
            assert_eq!((this.doc.body_text().as_str(), this.doc.tables().count()), ("", 0), "native {native}");
        }
    });
}

#[gpui::test]
fn what_is_pasted_in_an_adoc_is_written_as_adoc(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, cx| {
        open(this, true, "");
        clip(cx, ANSWER);
        this.paste_now(cx);
        let adoc = typeset::adoc::write(&this.doc);
        for want in ["=== 比較", "*重要*", "|===", ". 最初", "** 中", "* [x] 済み", "[source,python]\n----\nx = 1\n----"] {
            assert!(adoc.contains(want), "{want} is missing in\n{adoc}");
        }
        let (md, _) = typeset::md::write(&this.doc);
        for want in ["## 比較", "**重要**", "| 項目 | A |", "1. 最初", "- [x] 済み", "```python\nx = 1\n```"] {
            assert!(md.contains(want), "{want} is missing in\n{md}");
        }
    });
}

#[gpui::test]
fn one_sentence_goes_into_the_sentence(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, cx| {
        for native in [true, false] {
            open(this, native, "前後");
            this.ed.move_to("前".len(), false);
            clip(cx, "**太字**と`code`\n");
            this.paste_now(cx);
            assert_eq!(this.doc.body_text(), "前太字とcode後");
            let p = this.doc.paragraphs().next().unwrap();
            assert!(p.runs.iter().any(|r| r.text == "太字" && r.fmt.bold), "native {native}: {:?}", p.runs);
            let code = p.runs.iter().find(|r| r.text == "code").expect("the code is a run of its own");
            assert_eq!(code.font.is_some(), !native);
            this.undo_step();
            assert_eq!(this.doc.body_text(), "前後");
        }
    });
}

#[gpui::test]
fn blocks_split_the_paragraph_and_replace_the_selection(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, cx| {
        open(this, false, "abXcd\nnext");
        this.ed.move_to(2, false);
        this.ed.move_to(3, true);
        clip(cx, "- one\n- two");
        this.paste_now(cx);
        assert_eq!(this.doc.body_text(), "ab\none\ntwo\ncd\nnext");
        assert_eq!(this.ed.cursor(), "ab\none\ntwo".len());
        // At the end of a paragraph
        open(this, false, "ab\nnext");
        this.ed.move_to(2, false);
        this.paste_now(cx);
        assert_eq!(this.doc.body_text(), "ab\none\ntwo\nnext");
        assert_eq!(this.ed.cursor(), "ab\none\ntwo".len());
        // A table at the end of the document has a paragraph after it
        open(this, false, "ab");
        this.ed.move_to(2, false);
        clip(cx, "| a |\n|---|\n| 1 |");
        this.paste_now(cx);
        assert!(matches!(this.doc.blocks.last(), Some(Block::Para(_))));
        assert_eq!(this.ed.cursor(), this.ed.text().len());
    });
}

#[gpui::test]
fn ctrl_shift_v_and_places_for_characters_take_the_characters(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, cx| {
        clip(cx, ANSWER);
        open(this, true, "");
        this.status = ui::t!("pasted_markdown").into();
        this.paste_with(true, cx);
        assert_eq!(this.status.as_ref(), "", "what the paste before said");
        assert_eq!(this.doc.body_text(), ANSWER);
        // A plain text file
        open(this, false, "");
        this.path = Some("/nowhere/a.txt".into());
        this.paste_now(cx);
        assert_eq!(this.doc.body_text(), ANSWER);
        this.path = None;
        // The source view of an .adoc
        this.enter_code(std::path::Path::new("/nowhere/a.adoc"), "");
        this.paste_now(cx);
        assert_eq!(this.doc.body_text(), ANSWER);
        this.code = None;
        this.path = None;
        // Ordinary text is ordinary text
        open(this, true, "");
        clip(cx, "1. はじめに\n2. 概要");
        this.paste_now(cx);
        assert_eq!(this.doc.body_text(), "1. はじめに\n2. 概要");
        assert!(this.doc.paragraphs().all(|p| p.list == ListKind::None));
        // A locked document stays as it is
        open(this, false, "locked");
        this.doc.protection = Some("readOnly".into());
        clip(cx, ANSWER);
        this.paste_now(cx);
        assert_eq!(this.doc.body_text(), "locked");
        this.doc.protection = None;
        // Text copied here is not read as Markdown: it comes back as it was
        open(this, true, "a **b** c");
        this.ed.move_to(0, false);
        this.ed.move_to(9, true);
        this.copy_now(cx);
        this.ed.move_to(9, false);
        this.paste_now(cx);
        assert_eq!(this.doc.body_text(), "a **b** ca **b** c");
    });
}

#[gpui::test]
fn a_cell_takes_the_looks_of_the_text(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, cx| {
        for native in [true, false] {
            open(this, native, "");
            clip(cx, "| a | b |\n|---|---|\n| 1 | 2 |");
            this.paste_now(cx);
            this.retarget_fresh(Target::Cell { table: 0, row: 1, col: 0 });
            this.ed.move_to(1, false);
            clip(cx, "**x**");
            this.paste_now(cx);
            let c = this.cell_ref(0, 1, 0).unwrap();
            assert_eq!(c.paragraphs.len(), 1);
            assert!(c.paragraphs[0].runs.iter().any(|r| r.text == "x" && r.fmt.bold), "native {native}: {:?}", c.paragraphs[0].runs);
            assert_eq!(c.paragraphs[0].text_len(), 2);
        }
    });
}

#[gpui::test]
fn a_docx_with_a_pasted_answer_reads_back_the_same(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, cx| {
        open(this, false, "");
        clip(cx, ANSWER);
        this.paste_now(cx);
        let doc = this.doc_for_save(None);
        let mut buf = std::io::Cursor::new(Vec::new());
        ooxml::write(&doc, &mut buf).unwrap();
        buf.set_position(0);
        let (back, _) = ooxml::read(buf).unwrap();
        assert_eq!(back.body_text(), this.doc.body_text());
        assert!(!back.body_text().contains("----") && back.body_text().contains("☑ 済み"));
        assert_eq!(back.tables().count(), 1);
        let ps: Vec<_> = back.paragraphs().collect();
        assert_eq!(ps[0].style, ParaStyle::Heading(2));
        let nums: Vec<_> = ps.iter().filter(|p| p.list == ListKind::Number).map(|p| p.list_id).collect();
        assert!(nums.len() == 2 && nums[0] == nums[1], "{nums:?}");
        assert!(ps.iter().any(|p| p.list == ListKind::Bullet && p.indent == 1));
    });
}

#[gpui::test]
fn the_caret_is_drawn_after_the_pasted_text(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, cx| {
        for (what, src) in [
            ("task", "- [ ] a\n- [x] b\n\nend"),
            ("code", "```python\nx\n```\n\nend"),
            ("rule", "**x**\n\n---\n\nend"),
            ("table", "| a |\n|---|\n| b |\n\nend"),
            ("quote", "> **q**\n\nend"),
            ("break", "**x** a  \nb\n\nend"),
            ("emoji", "**x**\n\nend😀"),
            ("bold rule code", "**x**\n\n```\nx\n```\n\n> q\n\n---\n\nend"),
            ("all", ANSWER),
        ] {
            for native in [true, false] {
                open(this, native, "");
                clip(cx, src);
                this.paste_now(cx);
                let len = this.ed.text().len();
                assert_eq!(this.ed.cursor(), len);
                let last = this.page.lines.iter().rfind(|l| l.from_body).unwrap();
                assert_eq!(last.byte_end(), len, "{what} native {native}: the line of the end");
                // The place after each item of the list too
                for l in this.page.lines.iter().filter(|l| l.from_body) {
                    let end = this.ed.text()[l.byte0..].find('\n').map_or(len, |i| l.byte0 + i);
                    // A line break inside the paragraph is a character of its line
                    let end = end + l.text().ends_with('\n') as usize;
                    assert_eq!(l.byte_end(), end, "{what} native {native}: {:?}", l.text());
                }
            }
        }
    });
}

#[gpui::test]
fn a_page_of_the_web_keeps_its_headings_and_tables(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    let page = "<h2>歴史</h2><p>文の<b>太字</b></p><table><tr><th rowspan=2>a<th>b<tr><td>c</table><p>終わり</p>";
    let text = "歴史\n\n文の太字\na\tb\nc\n終わり";
    let html = |h: Option<&str>| crate::mdpaste::TEST_HTML.with(|t| *t.borrow_mut() = h.map(str::to_string));
    w.update(cx, |this, cx| {
        for native in [true, false] {
            open(this, native, "前\n後");
            this.ed.move_to("前".len(), false);
            clip(cx, text);
            html(Some(page));
            this.paste_now(cx);
            assert_eq!(this.doc.body_text(), "前\n歴史\n文の太字\n終わり\n後", "native {native}");
            assert_eq!(this.doc.paragraphs().nth(1).unwrap().style, ParaStyle::Heading(2));
            let t = this.doc.tables().next().unwrap();
            assert_eq!(t.rows[1][0].v_merge, typeset::VMerge::Continue);
            assert_eq!(t.col_mm.len(), if native { t.col_mm.len() } else { 2 });
            this.undo_step();
            assert_eq!((this.doc.body_text().as_str(), this.doc.tables().count()), ("前\n後", 0));
            // Ctrl+Shift+V: the characters
            this.paste_with(true, cx);
            assert_eq!(this.doc.tables().count(), 0);
            assert!(this.doc.body_text().starts_with("前歴史\n\n文の太字"));
            // Bold words of a page go into the sentence
            open(this, native, "前後");
            this.ed.move_to("前".len(), false);
            clip(cx, "太字");
            html(Some("<meta charset='utf-8'><b>太字</b>"));
            this.paste_now(cx);
            assert_eq!(this.doc.body_text(), "前太字後");
            assert!(this.doc.paragraphs().next().unwrap().runs.iter().any(|r| r.text == "太字" && r.fmt.bold));
        }
        html(None);
    });
}

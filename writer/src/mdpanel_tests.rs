//! Tests of the Markdown panel and of the buttons a Markdown document greys (src/mdpanel.rs).

use crate::*;

fn md_file(name: &str, text: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("ow-mdpanel-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(name);
    std::fs::write(&p, text).unwrap();
    p
}

fn button(id: &str) -> &'static ribbon::Cmd {
    ribbon::base().iter().flat_map(|t| t.cmds.iter()).find(|c| c.id == id).expect("a button of the ribbon")
}

#[gpui::test]
fn a_markdown_document_shows_the_markdown_panel(cx: &mut gpui::TestAppContext) {
    let md = md_file("panel.md", "# 見出し\n\n本文です。\n");
    let adoc = md_file("panel.adoc", "= 題\n\n本文です。\n");
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, _cx| {
        this.open(md.clone());
        assert!(this.is_md_doc());
        assert!(this.rp_is_markdown(), "a .md document shows the Markdown panel");
        this.open(adoc.clone());
        assert!(!this.is_md_doc());
        assert!(!this.rp_is_markdown(), "an .adoc keeps the paragraph panel");
        // A new Markdown document is a Markdown one too
        let mut fresh = Writer::new(None, _cx);
        fresh.make_md();
        assert!(fresh.rp_is_markdown());
    });
}

#[gpui::test]
fn buttons_markdown_cannot_write_are_grey_in_markdown_only(cx: &mut gpui::TestAppContext) {
    let md = md_file("grey.md", "本文です。\n");
    let adoc = md_file("grey.adoc", "本文です。\n");
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, cx| {
        this.open(adoc.clone());
        for id in ["underline", "fontcolor", "highlight", "align-center", "fontname", "pagemargins", "edit-header", "insshape"] {
            assert!(this.usable_here(button(id)), "{id} works in an .adoc");
        }
        this.open(md.clone());
        for id in ["underline", "fontcolor", "highlight", "align-center", "fontname", "fontsize", "pagemargins", "edit-header", "co-addcomment", "track-changes", "paracolor", "linespace"] {
            assert!(!this.usable_here(button(id)), "{id} is grey in a .md");
        }
        for id in ["bold", "italic", "strikeout", "markers", "numbering", "instable", "insimage", "insshape", "footnote", "inshyperlink", "save"] {
            assert!(this.usable_here(button(id)), "{id} works in a .md");
        }
        // The tabs keep their place: none is hidden because all its buttons are grey
        for i in 0..ribbon::writer_tabs().len() {
            assert!(!this.tab_hidden_now(i) || Writer::ctx_tab_hidden(i), "tab {i} was hidden");
        }
        // Ctrl+U comes to the same place as the button: nothing changes, the status says why
        this.ed.insert("字");
        this.doc.set_body_text(this.ed.text());
        let before = this.doc.clone();
        this.status = SharedString::default();
        this.ed.select_all();
        this.run_cmd("underline", cx);
        assert_eq!(this.status.to_string(), ui::t!("md_not_here"));
        assert!(this.doc == before, "underline changed the document");
        // Bold still works
        this.run_cmd("bold", cx);
        assert!(this.doc.char_format_at(this.ed.selection()).bold);
    });
}

#[gpui::test]
fn the_alignment_of_a_table_column_stays_on_in_markdown(cx: &mut gpui::TestAppContext) {
    let md = md_file("table.md", "| a | b |\n|---|---|\n| 1 | 2 |\n");
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, _cx| {
        this.open(md.clone());
        assert!(!this.md_allows("align-center"), "a paragraph has no alignment in Markdown");
        this.switch_target(Target::Cell { table: 0, row: 1, col: 1 });
        assert!(this.md_allows("align-center"), "a column has one");
        assert!(!this.md_allows("align-just"));
        // The fields of the table panel that Markdown cannot write do nothing
        let was = this.doc.tables().next().unwrap().look.last_row;
        this.rp_toggle("t-total");
        assert_eq!(this.doc.tables().next().unwrap().look.last_row, was);
        this.rp_press("t-row-below");
        assert_eq!(this.doc.tables().next().unwrap().rows.len(), 3, "a row can be added");
    });
}

#[gpui::test]
fn the_markdown_panel_changes_the_kind_and_saves_it_as_markdown(cx: &mut gpui::TestAppContext) {
    let md = md_file("kind.md", "# 題\n\n最初の段落。\n\n次の段落。\n");
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, cx| {
        this.open(md.clone());
        // The second paragraph becomes a level-2 heading
        let at = this.ed.text().find("最初").unwrap();
        this.ed.move_to(at, false);
        this.run_cmd("mdp-h2", cx);
        let out = typeset::md::write(&this.doc).0;
        assert!(out.contains("## 最初の段落。"), "{out}");
        assert!(this.rp_para().is_some_and(|p| p.style == typeset::ParaStyle::Heading(2)));
        // Heading 6, the deepest level; the panel labels the headings H1 to H6
        assert_eq!(ui::t!("md_h1"), "H1");
        assert_eq!(ui::t!("md_h6"), "H6");
        this.run_cmd("mdp-h6", cx);
        assert!(typeset::md::write(&this.doc).0.contains("###### 最初の段落。"));
        assert!(this.rp_para().is_some_and(|p| p.style == typeset::ParaStyle::Heading(6)));
        this.run_cmd("mdp-h2", cx);
        // A quote
        let at = this.ed.text().find("次").unwrap();
        this.ed.move_to(at, false);
        this.run_cmd("mdp-quote", cx);
        assert!(typeset::md::write(&this.doc).0.contains("> 次の段落。"));
        // A code block
        this.run_cmd("mdp-code-block", cx);
        let out = typeset::md::write(&this.doc).0;
        assert!(out.contains("```\n次の段落。\n```"), "{out}");
        // Back to a plain paragraph
        this.run_cmd("mdp-normal", cx);
        let out = typeset::md::write(&this.doc).0;
        assert!(out.contains("\n次の段落。\n") && !out.contains("```"), "{out}");
        // A checklist, and back
        this.run_cmd("mdp-checklist", cx);
        let out = typeset::md::write(&this.doc).0;
        assert!(out.contains("- [ ] 次の段落。"), "{out}");
        this.run_cmd("mdp-checklist", cx);
        let out = typeset::md::write(&this.doc).0;
        assert!(out.contains("\n次の段落。\n") && !out.contains("[ ]"), "{out}");
        // A rule under the paragraph
        this.run_cmd("mdp-rule", cx);
        let out = typeset::md::write(&this.doc).0;
        assert!(out.contains("次の段落。\n\n---\n"), "{out}");
        // Inline code
        let at = this.ed.text().find("最初").unwrap();
        this.ed.move_to(at, false);
        this.ed.move_to(at + "最初".len(), true);
        this.run_cmd("mdp-code", cx);
        assert!(typeset::md::write(&this.doc).0.contains("`最初`"));
    });
}

#[gpui::test]
fn the_markdown_panel_buttons_do_nothing_in_other_documents(cx: &mut gpui::TestAppContext) {
    let adoc = md_file("other.adoc", "本文です。\n");
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, cx| {
        this.open(adoc.clone());
        let before = this.doc.clone();
        this.run_cmd("mdp-h2", cx);
        assert!(this.doc == before);
        assert_eq!(this.status.to_string(), ui::t!("md_only_in_markdown"));
    });
}

#[gpui::test]
fn the_panel_leaves_a_rule_and_a_picture_alone(cx: &mut gpui::TestAppContext) {
    let md = md_file("keep.md", "上の段落。\n\n---\n\n下の段落。\n");
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, cx| {
        this.open(md.clone());
        // The rule is the empty paragraph between the two
        let at = this.ed.text().find('\n').unwrap() + 1;
        this.ed.move_to(at, false);
        this.run_cmd("mdp-h2", cx);
        this.run_cmd("mdp-checklist", cx);
        let out = typeset::md::write(&this.doc).0;
        assert!(out.contains("上の段落。\n\n---\n\n下の段落。"), "{out}");
    });
}

/// A shape put into a Markdown document is saved as an SVG file next to it, the Markdown holds a
/// picture line, and opening the file again gives the shape back; a save that changes nothing
/// writes nothing
#[gpui::test]
fn a_shape_in_a_markdown_document_is_saved_as_an_svg_and_opens_again_as_a_shape(cx: &mut gpui::TestAppContext) {
    let md = md_file("shapes.md", "# 見出し\n\n本文です。\n");
    let dir = md.parent().unwrap().to_path_buf();
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, _cx| {
        this.open(md.clone());
        assert!(this.rp_is_markdown());
        this.shape_draw_start("rect", "四角形");
        this.shape_put("rect", "四角形", Some((0, 20.0, 60.0, 50.0, 30.0)), false);
        this.doc.shapes[0].look.text = Some("日本語の図形".into());
        this.save_to(md.clone());
        let src = std::fs::read_to_string(&md).unwrap();
        assert!(src.contains("](images/shapes-図形1.svg)"), "{src}");
        let svg_path = dir.join("images/shapes-図形1.svg");
        let svg = std::fs::read_to_string(&svg_path).expect("the SVG file");
        assert!(svg.contains("日本語の図形") && svg.contains(typeset::md_shape::NS));
        // Reopen: a shape again, and the line is not a picture of the body
        this.open(md.clone());
        assert_eq!(this.doc.shapes.len(), 1);
        assert_eq!(this.doc.shapes[0].look.text.as_deref(), Some("日本語の図形"));
        assert_eq!((this.doc.shapes[0].w_mm, this.doc.shapes[0].h_mm), (50.0, 30.0));
        assert!(this.doc.paragraphs().all(|p| p.images_new.is_empty()));
        // Saving again without a change writes nothing
        let modified = std::fs::metadata(&svg_path).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        this.save_to(md.clone());
        assert_eq!(std::fs::read_to_string(&md).unwrap(), src);
        assert_eq!(std::fs::read_to_string(&svg_path).unwrap(), svg);
        assert_eq!(std::fs::metadata(&svg_path).unwrap().modified().unwrap(), modified);
        // Changing the text rewrites the SVG and keeps the line
        this.doc.shapes[0].look.text = Some("直した".into());
        this.save_to(md.clone());
        assert_eq!(std::fs::read_to_string(&md).unwrap(), src);
        assert!(std::fs::read_to_string(&svg_path).unwrap().contains("直した"));
    });
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui::test]
fn the_style_gallery_of_a_markdown_document_offers_the_kinds_markdown_writes(cx: &mut gpui::TestAppContext) {
    let md = md_file("gallery.md", "# 見出し\n\n本文です。\n");
    let adoc = md_file("gallery.adoc", "= 題\n\n本文です。\n");
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, _cx| {
        let ch = ui::theme::chrome(false, ui::theme::App::Doc);
        this.open(md.clone());
        let (items, _) = this.style_samples(&ch);
        let ids: Vec<&str> = items.iter().map(|i| i.id.as_ref()).collect();
        assert_eq!(
            ids,
            ["mdp-normal", "mdp-h1", "mdp-h2", "mdp-h3", "mdp-h4", "mdp-h5", "mdp-h6", "mdp-quote", "mdp-code-block"]
        );
        assert_eq!(items[1].label.as_ref(), "H1");
        this.ed.move_to(0, false);
        this.press_md_kind("mdp-h2");
        assert_eq!(this.style_now(), "mdp-h2");
        this.open(adoc.clone());
        let (items, _) = this.style_samples(&ch);
        assert!(items.iter().any(|i| i.id.as_ref() == "n:行間詰め"), "an .adoc keeps the styles of Word");
    });
}

#[gpui::test]
fn the_right_panel_of_an_embedded_markdown_document_is_open(cx: &mut gpui::TestAppContext) {
    let md = md_file("embedded.md", "本文です。\n");
    let adoc = md_file("embedded.adoc", "= 題\n\n本文です。\n");
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, _cx| {
        this.enter_part();
        this.part_open(Some(&md)).unwrap();
        this.part_options(&PartOptions { ribbon: true, ..PartOptions::default() });
        assert!(!this.rp_folded && this.rp_is_markdown());
        assert!(!this.usable_here(button("underline")), "the ribbon is grey in an embedded .md");
        this.part_options(&PartOptions::default());
        this.part_open(Some(&adoc)).unwrap();
        this.part_options(&PartOptions { ribbon: true, ..PartOptions::default() });
        assert!(this.rp_folded, "other documents start folded");
    });
}

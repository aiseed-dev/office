//! A content control put over a selection that holds a link, a bookmark and a comment is one
//! control, and the ranges keep their text (`w:sdtContent` holds runs, hyperlinks and range
//! markup, ECMA-376 17.5.2)

use crate::*;

#[gpui::test]
fn a_control_over_a_link_a_bookmark_and_a_comment_is_one(cx: &mut gpui::TestAppContext) {
    let run = |t: &str| typeset::Run { text: t.into(), size_pt: None, font: None, fmt: Default::default() };
    let mut link = run("link");
    link.fmt.link = Some("https://example.com/".into());
    let mut p = typeset::Paragraph { runs: vec![run("see "), link, run(" end")], ..Default::default() };
    let [mut start, mut end] = typeset::BookmarkMark::pair("mark", 12);
    (start.off, end.off) = (4, 12);
    p.bookmarks = vec![start, end];
    p.comments = vec![typeset::Comment { text: "note".into(), range: Some((0, 8)), ..Default::default() }];
    let mut d = Document::plain("");
    d.blocks = vec![typeset::Block::Para(p)];
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, _| {
        this.native = false;
        this.view_only = false;
        this.set_doc(d);
        this.ed.move_to(0, false);
        this.ed.move_to(12, true);
        this.insert_sdt(typeset::SdtKind::Text, Vec::new());
        let mut bytes = Vec::new();
        ooxml::write(&this.doc_for_save(None), std::io::Cursor::new(&mut bytes)).unwrap();
        let x = ooxml::write_document_xml(&this.doc_for_save(None));
        assert_eq!(x.matches("<w:sdt>").count(), 1, "{x}");
        let back = ooxml::read(std::io::Cursor::new(bytes)).unwrap().0;
        let q = back.paragraphs().next().unwrap();
        assert_eq!(q.comments[0].range, Some((0, 8)), "{x}");
        let marks: Vec<usize> = q.bookmarks.iter().map(|b| b.off).collect();
        assert_eq!(marks, [4, 12], "{x}");
    });
}

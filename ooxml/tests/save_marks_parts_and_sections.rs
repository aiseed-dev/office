//! What a save and an edit must keep (2026-12-25, found by the paste tests in long documents):
//! the bookmarks beside a paragraph that is written as it was read (ECMA-376 17.13.6), the parts
//! that have a number in their name (`word/styles2.xml`), and the header, the footer and the
//! first page number of a section when paragraphs are added in front of its end (17.10, 17.6.12).

use std::io::{Cursor, Read, Write};
use typeset::{Block, Paragraph, Run};

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

fn package(body: &str, more: &[(&str, &str, &str)]) -> Vec<u8> {
    let types: String = more.iter().map(|(n, t, _)| format!(r#"<Override PartName="/word/{n}" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.{t}+xml"/>"#)).collect();
    let rels: String = more.iter().enumerate().map(|(i, (n, t, _))| format!(r#"<Relationship Id="rId{}" Type="{REL}/{t}" Target="{n}"/>"#, i + 1)).collect();
    let mut parts = vec![
        ("[Content_Types].xml".to_string(), format!(r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>{types}</Types>"#)),
        ("_rels/.rels".to_string(), format!(r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL}/officeDocument" Target="word/document.xml"/></Relationships>"#)),
        ("word/document.xml".to_string(), format!(r#"<w:document xmlns:w="{W}" xmlns:r="{REL}"><w:body>{body}</w:body></w:document>"#)),
        ("word/_rels/document.xml.rels".to_string(), format!(r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{rels}</Relationships>"#)),
    ];
    parts.extend(more.iter().map(|(n, _, x)| (format!("word/{n}"), x.to_string())));
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let o: zip::write::FileOptions<'_, ()> = Default::default();
    for (n, d) in parts {
        zip.start_file(n, o).unwrap();
        zip.write_all(d.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn read(b: &[u8]) -> typeset::Document {
    ooxml::read(Cursor::new(b.to_vec())).expect("not read").0
}

fn save(doc: &typeset::Document, src: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    ooxml::write_with(doc, Some(Cursor::new(src)), Cursor::new(&mut out)).expect("not written");
    out
}

fn part(zip: &[u8], name: &str) -> Option<String> {
    let mut z = zip::ZipArchive::new(Cursor::new(zip)).unwrap();
    let mut f = z.by_name(name).ok()?;
    let mut s = String::new();
    f.read_to_string(&mut s).unwrap();
    Some(s)
}

fn para(text: &str) -> Paragraph {
    Paragraph { runs: vec![Run { text: text.into(), size_pt: None, font: None, fmt: Default::default() }], ..Default::default() }
}

const P: &str = "<w:p><w:r><w:t>TEXT</w:t></w:r></w:p>";

#[test]
fn bookmarks_beside_a_paragraph_that_was_not_edited_are_saved() {
    let mark = |i: usize, name: &str, p: &str| format!(r#"<w:bookmarkStart w:id="{i}" w:name="{name}"/>{p}<w:bookmarkEnd w:id="{i}"/>"#);
    let sdt = |x: &str| format!("<w:sdt><w:sdtPr/><w:sdtContent>{x}</w:sdtContent></w:sdt>");
    let cell = format!("<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"3000\"/></w:tblGrid><w:tr><w:tc><w:tcPr/>{}</w:tc></w:tr></w:tbl>", mark(4, "four", P));
    let body = format!("{P}{}{}{}{cell}{P}", mark(1, "one", P), sdt(&mark(2, "two", P)), mark(3, "three", ""));
    let src = package(&body, &[]);
    let doc = read(&src);
    let mut edited = doc.clone();
    edited.set_body_text(&format!("x{}", doc.body_text()));
    for (d, what) in [(doc, "as read"), (edited, "edited")] {
        let out = part(&save(&d, &src), "word/document.xml").unwrap();
        for name in ["one", "two", "three", "four"] {
            assert_eq!(out.matches(&format!(r#"w:name="{name}""#)).count(), 1, "{what} {name}: {out}");
        }
        assert_eq!(out.matches("<w:bookmarkEnd").count(), 4, "{what}: {out}");
    }
}

#[test]
fn a_style_is_added_to_a_part_with_a_number_in_its_name() {
    let styles = format!(r#"<w:styles xmlns:w="{W}"><w:style w:type="paragraph" w:default="1" w:styleId="a"><w:name w:val="Normal"/></w:style></w:styles>"#);
    let settings = format!(r#"<w:settings xmlns:w="{W}"><w:zoom w:percent="100"/></w:settings>"#);
    let src = package(P, &[("styles2.xml", "styles", &styles), ("settings2.xml", "settings", &settings)]);
    let mut doc = read(&src);
    // A style with a list, as it comes with text copied in another document
    let list_id = typeset::new_list_id();
    doc.styles_new.push(typeset::StyleInfo {
        id: "Bul".into(),
        name: "My Bullet".into(),
        kind: "paragraph".into(),
        based_on: Some("a".into()),
        look: typeset::StyleLook { font: Some("ＭＳ 明朝".into()), font_latin: Some("Arial".into()), spacing_pt: Some(1.0), ..Default::default() },
        para: typeset::StyleParaLook {
            list: Some(typeset::ListKind::Bullet), list_text: Some("◆".into()), list_id: Some(list_id),
            list_left_twips: Some(360), list_first_twips: Some(-360), right_twips: Some(200), keep_next: Some(true),
            ..Default::default()
        },
        ..Default::default()
    });
    let Block::Para(p) = &mut doc.blocks[0] else { unreachable!() };
    p.style_id = Some("Bul".into());
    let out = save(&doc, &src);
    assert!(part(&out, "word/styles2.xml").is_none() && part(&out, "word/settings2.xml").is_none());
    assert!(!part(&out, "word/_rels/document.xml.rels").unwrap().contains("styles2.xml"));
    assert!(!part(&out, "[Content_Types].xml").unwrap().contains("styles2.xml"));
    assert!(part(&out, "word/styles.xml").unwrap().contains(r#"w:styleId="Bul""#));
    assert!(part(&out, "word/settings.xml").unwrap().contains("w:zoom"));
    let back = read(&out);
    let (was, now) = (&doc.styles_new[0], back.styles.iter().find(|s| s.id == "Bul").expect("the style is not there"));
    assert_eq!((&now.look.font, &now.look.font_latin, now.look.spacing_pt), (&was.look.font, &was.look.font_latin, was.look.spacing_pt));
    assert_eq!((now.para.list, &now.para.list_text, now.para.right_twips, now.para.keep_next), (was.para.list, &was.para.list_text, was.para.right_twips, was.para.keep_next));
    assert_eq!((now.para.left_twips, now.para.first_line_twips), (Some(360), Some(-360)));
}

#[test]
fn a_section_keeps_its_header_when_paragraphs_are_added_before_its_end() {
    let head = |t: &str| format!(r#"<w:hdr xmlns:w="{W}"><w:p><w:r><w:t>{t}</w:t></w:r></w:p></w:hdr>"#);
    let sect = |rid: usize, start: usize| format!(r#"<w:sectPr><w:headerReference w:type="default" r:id="rId{rid}"/><w:pgSz w:w="11906" w:h="16838"/><w:pgNumType w:start="{start}"/></w:sectPr>"#);
    let end = |rid: usize, start: usize| format!("<w:p><w:pPr>{}</w:pPr><w:r><w:t>end</w:t></w:r></w:p>", sect(rid, start));
    let body = format!("{P}{}{P}{}{P}{}", end(1, 5), end(2, 7), sect(3, 9));
    let src = package(&body, &[("header1.xml", "header", &head("first")), ("header2.xml", "header", &head("second")), ("header3.xml", "header", &head("third"))]);
    let mut doc = read(&src);
    let heads = |d: &typeset::Document| -> Vec<(String, Option<i32>)> {
        (0..d.blocks.len()).filter(|j| matches!(&d.blocks[*j], Block::Para(p) if p.sect.is_some()))
            .map(|j| typeset::section_hf_at(d, j).map(|h| (h.header.paragraphs[0].runs[0].text.clone(), h.page_start)).unwrap_or_default())
            .collect()
    };
    let want = vec![("first".to_string(), Some(5)), ("second".to_string(), Some(7))];
    assert_eq!(heads(&doc), want);
    // Enter in the first paragraph, and a paragraph put in before the second end
    doc.set_body_text(&format!("a\nb\n{}", doc.body_text()));
    assert_eq!(heads(&doc), want);
    doc.insert_block(5, Block::Para(para("new")));
    assert_eq!(heads(&doc), want);
    // The first two paragraphs go
    doc.remove_block(0);
    doc.remove_block(0);
    doc.remove_block(0);
    assert_eq!(heads(&doc), want);
    assert_eq!(heads(&read(&save(&doc, &src))), want);
}

#[test]
fn the_indents_of_a_list_in_a_style_come_before_those_of_the_style_below() {
    let mut d = typeset::Document::plain("item");
    let style = |id: &str, base: Option<&str>, para: typeset::StyleParaLook| typeset::StyleInfo {
        id: id.into(), name: id.into(), kind: "paragraph".into(), based_on: base.map(Into::into), para, ..Default::default()
    };
    d.styles = vec![
        style("base", None, typeset::StyleParaLook { left_twips: Some(100), first_line_twips: Some(100), right_twips: Some(50), ..Default::default() }),
        style("item", Some("base"), typeset::StyleParaLook { list_left_twips: Some(360), list_first_twips: Some(-360), ..Default::default() }),
        style("own", Some("item"), typeset::StyleParaLook { left_twips: Some(900), ..Default::default() }),
    ];
    let look = d.style_chain("item").unwrap().1;
    assert_eq!((look.left_twips.or(look.list_left_twips), look.first_line_twips.or(look.list_first_twips), look.right_twips), (Some(360), Some(-360), Some(50)));
    let look = d.style_chain("own").unwrap().1;
    assert_eq!((look.left_twips, look.first_line_twips.or(look.list_first_twips)), (Some(900), Some(-360)));
}

/// A definition that only names a numbering style (`w:numStyleLink`, 17.9.21) has the levels of
/// the definition of that style (`w:styleLink`, 17.9.27)
#[test]
fn a_numbering_style_gives_the_marks_of_the_lists_that_name_it() {
    let num = format!(concat!(
        r#"<w:numbering xmlns:w="{}"><w:abstractNum w:abstractNumId="0"><w:multiLevelType w:val="multilevel"/><w:numStyleLink w:val="Marks"/></w:abstractNum>"#,
        r#"<w:abstractNum w:abstractNumId="1"><w:multiLevelType w:val="multilevel"/><w:styleLink w:val="Marks"/><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="bullet"/><w:lvlText w:val="◆"/><w:lvlJc w:val="left"/><w:pPr><w:ind w:left="700" w:hanging="350"/></w:pPr></w:lvl></w:abstractNum>"#,
        r#"<w:num w:numId="1"><w:abstractNumId w:val="1"/></w:num><w:num w:numId="2"><w:abstractNumId w:val="0"/></w:num></w:numbering>"#), W);
    let body = r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="2"/></w:numPr></w:pPr><w:r><w:t>item</w:t></w:r></w:p>"#;
    let src = package(body, &[("numbering.xml", "numbering", &num)]);
    let doc = read(&src);
    let p = doc.paragraphs().next().unwrap();
    assert_eq!((p.list, p.list_text.as_deref(), p.left_twips, p.first_line_twips), (typeset::ListKind::Bullet, Some("◆"), 700, -350));
    // (the part itself is saved as it was)
    assert_eq!(part(&save(&doc, &src), "word/numbering.xml").unwrap(), num);
}

#[test]
fn notes_in_a_part_with_a_number_in_its_name_are_read_and_kept() {
    let notes = format!(r#"<w:footnotes xmlns:w="{W}"><w:footnote w:id="2"><w:p><w:r><w:t>the note</w:t></w:r></w:p></w:footnote></w:footnotes>"#);
    let body = r#"<w:p><w:r><w:t>text</w:t></w:r><w:r><w:footnoteReference w:id="2"/></w:r></w:p>"#;
    let src = package(body, &[("footnotes2.xml", "footnotes", &notes)]);
    let doc = read(&src);
    assert_eq!(doc.footnotes.len(), 1);
    let back = read(&save(&doc, &src));
    assert_eq!(back.footnotes.len(), 1);
    assert!(part(&save(&doc, &src), "word/footnotes.xml").unwrap().contains("the note"));
}

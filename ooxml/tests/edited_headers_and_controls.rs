//! Headers and footers that are edited (2026-12-25, found by the tests of long documents): the
//! tables in them stay where they stand (ECMA-376 17.10.3), the sections that name no part of
//! their own show the one of the section before them (17.10.5), and a page number in a content
//! control (17.5.2) keeps the text typed beside it. A control is written once when a paragraph in
//! it is cut in two.

use std::io::{Cursor, Read, Write};
use typeset::{Block, Paragraph};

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


fn p(x: &str) -> String {
    format!("<w:p><w:r><w:t>{x}</w:t></w:r></w:p>")
}

fn hdr(tag: &str, x: &str) -> String {
    format!(r#"<w:{tag} xmlns:w="{W}">{x}</w:{tag}>"#)
}

/// Puts `new` for `a..b` of the text, as a key does
fn typed(paras: &mut Vec<Paragraph>, a: usize, b: usize, new: &str) {
    let mut t = typeset::paras_text(paras);
    t.replace_range(a..b, new);
    typeset::set_paras_text_at(paras, &t, Some(typeset::edit::Splice { start: a, end: b, len: new.len() }));
}

fn order(h: &typeset::HeadFoot) -> String {
    h.blocks.iter().map(|b| match b {
        Block::Para(p) => format!("{} ", p.runs.iter().map(|r| r.text.as_str()).collect::<String>()),
        Block::Table(t) => format!("[{}] ", t.rows.iter().flatten().map(|c| typeset::paras_text(&c.paragraphs)).collect::<Vec<_>>().join("|")),
    }).collect::<String>().trim_end().to_string()
}

#[test]
fn the_tables_of_a_header_stay_where_they_stand() {
    let table = |a: &str, b: &str| format!(r#"<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w="3000"/><w:gridCol w:w="3000"/></w:tblGrid><w:tr><w:tc><w:tcPr/>{}</w:tc><w:tc><w:tcPr/>{}</w:tc></w:tr></w:tbl>"#, p(a), p(b));
    let x = hdr("hdr", &format!("{}{}{}{}{}", p("one"), table("a", "b"), p("two"), table("c", "d"), p("three")));
    let body = format!(r#"{}<w:sectPr><w:headerReference w:type="default" r:id="rId1"/></w:sectPr>"#, p("body"));
    let src = package(&body, &[("header1.xml", "header", &x)]);
    let doc = read(&src);
    assert_eq!(typeset::paras_text(&doc.header.paragraphs), "one\ntwo\nthree");
    // (the cell edited, the bytes replaced, the new text, the order after it)
    type Edit = (Option<(usize, usize, usize)>, usize, usize, &'static str, &'static str);
    let edits: [Edit; 6] = [
        (None, 3, 3, "!", "one! [a|b] two [c|d] three"),
        (None, 3, 3, "\nnew", "one new [a|b] two [c|d] three"),
        (None, 4, 4, "new\n", "one [a|b] new two [c|d] three"),
        (None, 6, 10, "", "one [a|b] twree [c|d]"),
        (Some((1, 0, 0)), 1, 1, "\nnew", "one [a|b] two [c\nnew|d] three"),
        (Some((0, 0, 1)), 0, 1, "", "one [a|] two [c|d] three"),
    ];
    for (cell, a, b, new, want) in edits {
        let mut d = doc.clone();
        d.header.edit_paras(cell, Some(a), |ps| typed(ps, a, b, new));
        assert_eq!(order(&d.header), want);
        let back = read(&save(&d, &src));
        assert_eq!(order(&back.header), order(&d.header), "{new:?} at {a}");
        assert_eq!(back.header.paragraphs.len(), d.header.paragraphs.len());
    }
}

#[test]
fn sections_that_show_the_same_footer_change_together() {
    let sect = |x: &str| format!("<w:p><w:pPr><w:sectPr>{x}</w:sectPr></w:pPr></w:p>");
    let f = |n: usize| format!(r#"<w:footerReference w:type="default" r:id="rId{n}"/>"#);
    let body = format!("{}{}{}{}{}<w:sectPr>{}</w:sectPr>", p("a"), sect(&f(1)), p("b"), sect(""), p("c"), f(2));
    let src = package(&body, &[("footer1.xml", "footer", &hdr("ftr", &p("same"))), ("footer2.xml", "footer", &hdr("ftr", &p("other")))]);
    let mut doc = read(&src);
    let texts = |d: &typeset::Document| {
        let mut v = Vec::new();
        d.clone().each_hf_mut(&mut |h| if h.part.is_some() { v.push(typeset::paras_text(&h.paragraphs)) });
        v.sort();
        v
    };
    assert_eq!(texts(&doc), ["other", "same", "same"]);
    let key = *doc.sect_hf.iter().find(|(_, s)| typeset::paras_text(&s.footer.paragraphs) == "same").unwrap().0;
    doc.hf_part_mut(Some(key), typeset::HfPart::Default, true).edit_paras(None, Some(0), |ps| typed(ps, 0, 4, "new"));
    doc.share_hf(Some(key), typeset::HfPart::Default, true);
    assert_eq!(texts(&doc), ["new", "new", "other"]);
    assert_eq!(texts(&read(&save(&doc, &src))), ["new", "new", "other"]);
}

#[test]
fn text_beside_a_page_number_in_a_control_is_saved() {
    let field = r#"<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText>PAGE</w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>2</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r>"#;
    let x = hdr("ftr", &format!(r#"<w:sdt><w:sdtPr><w:docPartObj><w:docPartGallery w:val="Page Numbers (Bottom of Page)"/></w:docPartObj></w:sdtPr><w:sdtContent><w:p>{field}</w:p></w:sdtContent></w:sdt>"#));
    let body = format!(r#"{}<w:sectPr><w:footerReference w:type="default" r:id="rId1"/></w:sectPr>"#, p("body"));
    let src = package(&body, &[("footer1.xml", "footer", &x)]);
    let doc = read(&src);
    let mark = typeset::PAGE_MARK.to_string();
    assert_eq!(typeset::paras_text(&doc.footer.paragraphs), mark);
    for (at, new, want) in [(0, "p. ", format!("p. {mark}")), (3, " end", format!("{mark} end")), (0, "x\n", format!("x\n{mark}"))] {
        let mut d = doc.clone();
        d.footer.edit_paras(None, Some(at), |ps| typed(ps, at, at, new));
        let out = save(&d, &src);
        assert_eq!(typeset::paras_text(&read(&out).footer.paragraphs), want);
        let xml = part(&out, "word/footer1.xml").unwrap();
        assert_eq!((xml.matches("<w:sdt>").count(), xml.matches("</w:sdt>").count(), xml.matches("PAGE<").count()), (1, 1, 1), "{xml}");
    }
}

#[test]
fn a_control_around_paragraphs_is_written_once() {
    let sdt = |x: &str| format!(r#"<w:sdt><w:sdtPr><w:id w:val="5"/></w:sdtPr><w:sdtContent>{x}</w:sdtContent></w:sdt>"#);
    // What stands in a control is in brackets
    let shape = |b: &[u8]| {
        let x = part(b, "word/document.xml").unwrap();
        let mut s = String::new();
        for t in x.split('<') {
            match t.split(['>', ' ']).next().unwrap() {
                "w:sdtContent" => s.push('['),
                "/w:sdtContent" => s.push(']'),
                "/w:p" => s.push('/'),
                "w:t" => s.push_str(t.split('>').nth(1).unwrap_or("")),
                _ => {}
            }
        }
        s
    };
    let one = format!("{}{}{}", p("ab"), sdt(&p("cd")), p("ef"));
    let two = format!("{}{}{}", p("ab"), sdt(&format!("{}{}", p("cd"), p("ef"))), p("gh"));
    // (the text is ab, cd, ef(, gh) with a newline between)
    let cases = [
        (&one, 4, 4, "\n", "ab/[c/d/]ef/"),
        (&one, 4, 4, "\nx\n", "ab/[c/x/d/]ef/"),
        (&two, 4, 7, "", "ab/[cf/]gh/"),
        (&two, 4, 4, "\n", "ab/[c/d/ef/]gh/"),
        (&two, 7, 7, "\n", "ab/[cd/e/f/]gh/"),
        (&one, 4, 7, "", "ab/[cf/]"),
        (&one, 1, 7, "", "af/"),
        (&two, 1, 4, "", "[ad/ef/]gh/"),
    ];
    for (body, a, b, new, want) in cases {
        let src = package(body, &[]);
        let mut d = read(&src);
        d.splice_text(a, b, new);
        let got = shape(&save(&d, &src));
        assert_eq!(got.matches('[').count(), got.matches(']').count(), "{got}");
        assert_eq!(got, want, "{a}..{b} {new:?}");
    }
}

#[test]
fn a_page_number_put_in_keeps_its_look() {
    let src = package(&p("page "), &[]);
    let mut d = read(&src);
    let look = typeset::CharFormat { bold: true, color: Some("C00000".into()), ..Default::default() };
    let run = typeset::Run { text: typeset::PAGE_MARK.to_string(), size_pt: Some(16.0), font: None, fmt: look };
    d.paragraphs_mut().next().unwrap().runs.push(run);
    let back = read(&save(&d, &src));
    let r = back.paragraphs().next().unwrap().runs.last().unwrap();
    assert_eq!((r.text.as_str(), r.size_pt, r.fmt.bold, r.fmt.color.as_deref()), ("\u{e000}", Some(16.0), true, Some("C00000")));
}

#[test]
fn a_table_from_another_file_stands_where_it_is_shown() {
    let set = |v: &str| format!(r#"<w:settings xmlns:w="{W}"><w:compat>{v}</w:compat></w:settings>"#);
    let table = |ind: &str| format!(r#"<w:tbl><w:tblPr>{ind}</w:tblPr><w:tblGrid><w:gridCol w:w="3000"/></w:tblGrid><w:tr><w:tc><w:tcPr/>{}</w:tc></w:tr></w:tbl>{}"#, p("a"), p("b"));
    let file = |new: bool, ind: &str| {
        let v = if new { r#"<w:compatSetting w:name="compatibilityMode" w:uri="http://schemas.microsoft.com/office/word" w:val="15"/>"# } else { "" };
        package(&table(ind), &[("settings.xml", "settings", &set(v))])
    };
    let place = |d: &typeset::Document| d.tables().next().unwrap().indent_mm;
    let ind = r#"<w:tblInd w:w="567" w:type="dxa"/>"#;
    for (from_new, ind) in [(true, ""), (false, ""), (true, ind), (false, ind)] {
        for to_new in [true, false] {
            let from = read(&file(from_new, ind));
            let to = file(to_new, "");
            let mut d = read(&to);
            // (the table alone, as a paste puts it in)
            d.blocks[0] = from.blocks[0].clone();
            let back = read(&save(&d, &to));
            assert!((place(&back) - place(&from)).abs() < 0.02, "{from_new} {to_new} {ind}: {} {}", place(&from), place(&back));
        }
        // and in a new file
        let mut d = typeset::Document::plain("");
        d.blocks.push(read(&file(from_new, ind)).blocks[0].clone());
        let mut out = Vec::new();
        ooxml::write(&d, Cursor::new(&mut out)).unwrap();
        assert!((place(&read(&out)) - place(&d)).abs() < 0.02, "a new file");
    }
}

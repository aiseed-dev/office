//! Footnotes whose text was edited (ECMA-376 17.11): only the paragraphs that were edited are
//! written again, and the number of the note, the other notes and the separators stay
use std::io::{Cursor, Read, Write};

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

fn zip_of(parts: &[(&str, String)]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (n, t) in parts {
        z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(t.as_bytes()).unwrap();
    }
    z.finish().unwrap().into_inner()
}

const NUMBER: &str = r#"<w:r w:rsidR="00AA"><w:rPr><w:rStyle w:val="af"/></w:rPr><w:footnoteRef/></w:r>"#;
const SECOND: &str = r#"<w:p w:rsidR="00BB"><w:r><w:t>second paragraph</w:t></w:r></w:p>"#;
const OTHER: &str = r#"<w:footnote w:id="3"><w:p w:rsidR="00CC"><w:r><w:footnoteRef/></w:r><w:r><w:t>other</w:t></w:r></w:p></w:footnote>"#;
const SEPARATOR: &str = r#"<w:footnote w:type="separator" w:id="-1"><w:p><w:pPr><w:spacing w:after="0"/></w:pPr><w:r><w:separator/></w:r></w:p></w:footnote>"#;

fn notes() -> String {
    format!(
        "<?xml version=\"1.0\"?><w:footnotes xmlns:w=\"{W}\" xmlns:r=\"{R}\">{SEPARATOR}<w:footnote w:id=\"2\"><w:p><w:pPr><w:pStyle w:val=\"ae\"/></w:pPr>{NUMBER}<w:r><w:t xml:space=\"preserve\"> see </w:t></w:r><w:hyperlink r:id=\"rId1\"><w:r><w:t>site</w:t></w:r></w:hyperlink></w:p>{SECOND}</w:footnote>{OTHER}</w:footnotes>"
    )
}

fn file() -> Vec<u8> {
    let rel = |id: &str, t: &str, to: &str, x: &str| format!(r#"<Relationship Id="{id}" Type="{R}/{t}" Target="{to}"{x}/>"#);
    let rels = |s: String| format!(r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{s}</Relationships>"#);
    zip_of(&[
        ("[Content_Types].xml", r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/footnotes.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.footnotes+xml"/></Types>"#.into()),
        ("_rels/.rels", rels(rel("rId1", "officeDocument", "word/document.xml", ""))),
        ("word/_rels/document.xml.rels", rels(rel("rId1", "footnotes", "footnotes.xml", "") + &rel("rId2", "hyperlink", "https://example.com/?a=1&amp;b=2", " TargetMode=\"External\""))),
        ("word/_rels/footnotes.xml.rels", rels(rel("rId1", "hyperlink", "https://example.com/note?a=1&amp;b=2", " TargetMode=\"External\""))),
        ("word/footnotes.xml", notes()),
        ("word/document.xml", format!("<w:document xmlns:w=\"{W}\" xmlns:r=\"{R}\"><w:body><w:p><w:r><w:t>body</w:t></w:r><w:r><w:footnoteReference w:id=\"2\"/></w:r><w:r><w:footnoteReference w:id=\"3\"/></w:r><w:hyperlink r:id=\"rId2\"><w:r><w:t>link</w:t></w:r></w:hyperlink></w:p></w:body></w:document>")),
    ])
}

fn read(b: &[u8]) -> typeset::Document {
    ooxml::read(Cursor::new(b.to_vec())).unwrap().0
}

fn save(d: &typeset::Document, orig: &[u8]) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    ooxml::write_with(d, Some(Cursor::new(orig.to_vec())), &mut out).unwrap();
    out.into_inner()
}

fn part(b: &[u8], name: &str) -> String {
    let mut z = zip::ZipArchive::new(Cursor::new(b.to_vec())).unwrap();
    let mut s = String::new();
    z.by_name(name).unwrap().read_to_string(&mut s).unwrap();
    s
}

#[test]
fn a_note_that_was_not_edited_stays_as_it_was() {
    let f = file();
    let out = save(&read(&f), &f);
    assert_eq!(part(&out, "word/footnotes.xml"), notes());
}

#[test]
fn only_the_edited_paragraph_of_a_note_is_written() {
    let f = file();
    let mut d = read(&f);
    assert_eq!(d.footnotes[0].paragraphs[0].runs.iter().map(|r| r.text.as_str()).collect::<String>(), " see site");
    d.footnotes[0].paragraphs[0].runs[0].text = " look at ".into();
    d.footnotes[0].edited = true;
    let out = save(&d, &f);
    let x = part(&out, "word/footnotes.xml");
    for kept in [NUMBER, SECOND, OTHER, SEPARATOR] {
        assert_eq!(x.matches(kept).count(), 1, "{kept}\n{x}");
    }
    assert!(x.contains("look at") && !x.contains(" see "), "{x}");
    // The link of the note is named by the relationships of the part
    let rels = part(&out, "word/_rels/footnotes.xml.rels");
    let id = x.split("<w:hyperlink r:id=\"").nth(1).and_then(|s| s.split('"').next()).unwrap();
    assert!(rels.contains(&format!("Id=\"{id}\"")) && rels.contains("note?a=1&amp;b=2\""), "{rels}");
    // The same again, from the file just written
    let mut d = read(&out);
    assert_eq!(d.footnotes[0].paragraphs[0].runs.iter().find_map(|r| r.fmt.link.clone()).as_deref(), Some("https://example.com/note?a=1&b=2"));
    d.footnotes[0].paragraphs[1].runs[0].text = "2nd".into();
    d.footnotes[0].edited = true;
    let again = save(&d, &out);
    let y = part(&again, "word/footnotes.xml");
    assert_eq!(y.matches(NUMBER).count(), 1);
    assert_eq!(read(&again).footnotes[0].paragraphs[0], d.footnotes[0].paragraphs[0]);
    assert!(y.contains("2nd") && !y.contains("second"));
}

#[test]
fn paragraphs_are_split_joined_and_deleted_in_a_note() {
    let f = file();
    let text = |b: &[u8]| read(b).footnotes[0].paragraphs.iter().map(|p| p.runs.iter().map(|r| r.text.as_str()).collect::<String>()).collect::<Vec<_>>();
    let edit = |g: &dyn Fn(&mut Vec<typeset::Paragraph>)| {
        let mut d = read(&f);
        g(&mut d.footnotes[0].paragraphs);
        d.footnotes[0].edited = true;
        let out = save(&d, &f);
        assert_eq!(part(&out, "word/footnotes.xml").matches(NUMBER).count(), 1);
        text(&out)
    };
    let new = || { let mut p = typeset::Paragraph::default(); p.runs.push(typeset::Run { text: "new".into(), size_pt: None, font: None, fmt: Default::default() }); p };
    assert_eq!(edit(&|p| p.insert(1, new())), [" see site", "new", "second paragraph"]);
    assert_eq!(edit(&|p| p.push(new())), [" see site", "second paragraph", "new"]);
    assert_eq!(edit(&|p| p.insert(0, new())), ["new", " see site", "second paragraph"]);
    assert_eq!(edit(&|p| { p.remove(0); }), ["second paragraph"]);
    assert_eq!(edit(&|p| { p.pop(); }), [" see site"]);
}

#[test]
fn the_address_of_a_link_is_not_escaped_twice() {
    let f = file();
    let mut d = read(&f);
    if let typeset::Block::Para(p) = &mut d.blocks[0] {
        p.runs[0].text = "text".into();
    }
    let rels = part(&save(&d, &f), "word/_rels/document.xml.rels");
    assert!(rels.contains("?a=1&amp;b=2\"") && !rels.contains("&amp;amp;"), "{rels}");
}

#[test]
fn notes_without_a_part_of_the_file_are_written() {
    let mut d = read(&file());
    // (the ids of the notes of an odt)
    for (n, id) in d.footnotes.iter_mut().zip(["f1", "f2"]) {
        n.id = id.into();
    }
    if let typeset::Block::Para(p) = &mut d.blocks[0] {
        for (f, id) in p.runs.iter_mut().filter_map(|r| r.fmt.footnote.as_mut()).zip(["f1", "f2"]) {
            f.id = id.into();
        }
    }
    let mut out = Cursor::new(Vec::new());
    ooxml::write(&d, &mut out).unwrap();
    let back = read(&out.into_inner());
    assert_eq!(back.footnotes.len(), 2);
    assert!(back.footnotes.iter().all(|n| n.id.parse::<u32>().is_ok()));
    assert_eq!(back.footnotes[1].paragraphs[0].runs[0].text, "other");
}

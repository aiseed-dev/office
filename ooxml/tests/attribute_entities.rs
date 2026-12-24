//! The entities of attribute values (`&amp;`, `&#10;`) are read as letters and written once. A
//! name with `&` was written as `&amp;amp;`, one more at every save

use std::io::{Cursor, Read, Write};

const E: &str = "&lt;A &amp; B&gt; &quot;q&quot;";
const PLAIN: &str = "<A & B> \"q\"";

fn docx() -> Vec<u8> {
    let ns = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main""#;
    let body = format!(
        concat!(
            r#"<w:p><w:bookmarkStart w:id="1" w:name="{e}"/><w:r><w:rPr><w:rFonts w:ascii="{e}" w:hAnsi="{e}" w:eastAsia="{e}"/></w:rPr><w:t>one</w:t></w:r><w:bookmarkEnd w:id="1"/>"#,
            r#"<w:sdt><w:sdtPr><w:alias w:val="{e}"/><w:tag w:val="{e}"/><w:dropDownList><w:listItem w:displayText="{e}" w:value="{e}"/></w:dropDownList></w:sdtPr><w:sdtContent><w:r><w:t>sel</w:t></w:r></w:sdtContent></w:sdt>"#,
            r#"<w:hyperlink w:anchor="{e}" w:tooltip="{e}"><w:r><w:t>link</w:t></w:r></w:hyperlink></w:p>"#,
            r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="9"/></w:numPr></w:pPr><w:r><w:t>item</w:t></w:r></w:p>"#
        ),
        e = E
    );
    let parts = [
        ("[Content_Types].xml", r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/numbering.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml"/></Types>"#.to_string()),
        ("_rels/.rels", r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#.to_string()),
        ("word/_rels/document.xml.rels", r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering" Target="numbering.xml"/></Relationships>"#.to_string()),
        ("word/numbering.xml", format!(r#"<w:numbering {ns}><w:abstractNum w:abstractNumId="9"><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="{E}%1"/><w:lvlJc w:val="left"/></w:lvl></w:abstractNum><w:num w:numId="9"><w:abstractNumId w:val="9"/></w:num></w:numbering>"#)),
        ("word/document.xml", format!(r#"<w:document {ns}><w:body>{body}</w:body></w:document>"#)),
    ];
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, text) in parts {
        z.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(text.as_bytes()).unwrap();
    }
    z.finish().unwrap().into_inner()
}

#[test]
fn names_with_entities_are_read_as_letters_and_written_once() {
    let (mut doc, _) = ooxml::read(Cursor::new(docx())).unwrap();
    let ps: Vec<_> = doc.paragraphs().cloned().collect();
    assert_eq!(ps[0].bookmark_names().collect::<Vec<_>>(), [PLAIN]);
    assert_eq!(ps[0].runs[0].font.as_deref(), Some(PLAIN));
    let field = ps[0].runs.iter().find_map(|r| r.fmt.sdt.clone()).unwrap();
    assert_eq!((field.alias.as_str(), field.tag.as_str(), field.items[0].as_str()), (PLAIN, PLAIN, PLAIN));
    assert_eq!(ps[1].list_text.as_deref(), Some(format!("{PLAIN}%1").as_str()));
    // Edited, so that the paragraphs are written again
    for b in &mut doc.blocks {
        if let typeset::Block::Para(p) = b {
            p.runs[0].text.push('x');
        }
    }
    let mut out = Cursor::new(Vec::new());
    ooxml::write(&doc, &mut out).unwrap();
    let mut z = zip::ZipArchive::new(out).unwrap();
    for part in ["word/document.xml", "word/numbering.xml"] {
        let mut xml = String::new();
        z.by_name(part).unwrap().read_to_string(&mut xml).unwrap();
        assert!(xml.contains(E), "{part}: {xml}");
        assert!(!xml.contains("&amp;amp;") && !xml.contains("&amp;lt;"), "{part}: {xml}");
    }
}

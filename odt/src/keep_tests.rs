//! A save keeps what was not edited as the file had it (`write/keep.rs`).

use std::io::{Cursor, Read, Write};

use typeset::{Block, Document, Paragraph};

const NS: &str = concat!(
    r#"xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" "#,
    r#"xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" "#,
    r#"xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" "#,
    r#"xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" "#,
    r#"xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" "#,
    r#"xmlns:dc="http://purl.org/dc/elements/1.1/" "#,
    r#"xmlns:loext="urn:org:documentfoundation:names:experimental:office:xmlns:loext:1.0" "#,
    r#"office:version="1.3""#
);

/// Elements and attributes the model does not know stand in the paragraphs: a paragraph that is
/// not edited keeps them
const FIRST: &str = r#"<text:p text:style-name="P1" loext:unknown="kept">first<loext:unknown-element loext:a="1"/></text:p>"#;
const MIDDLE: &str = r#"<text:p text:style-name="Standard">middle</text:p>"#;
const NOTE: &str = r#"<text:p text:style-name="Standard" loext:unknown="2">noted<text:note text:id="ftn1" text:note-class="footnote"><text:note-citation>1</text:note-citation><text:note-body><text:p text:style-name="Footnote">the note</text:p></text:note-body></text:note></text:p>"#;
const LIST: &str = r#"<text:list xml:id="list9" text:style-name="L1"><text:list-item><text:p text:style-name="Standard">item one</text:p></text:list-item><text:list-item><text:p text:style-name="Standard">item two</text:p></text:list-item></text:list>"#;
const TABLE: &str = r#"<table:table table:name="Sales"><table:table-column table:number-columns-repeated="2"/><table:table-row><table:table-cell office:value-type="string"><text:p>left</text:p></table:table-cell><table:table-cell office:value-type="string"><text:p>right</text:p></table:table-cell></table:table-row></table:table>"#;
const LAST: &str = r#"<text:p text:style-name="Standard" loext:unknown="3"><text:span text:style-name="T1">last</text:span></text:p>"#;
const DECLS: &str = r#"<text:user-field-decls><text:user-field-decl office:value-type="string" office:string-value="old" text:name="company"/></text:user-field-decls>"#;
const FIELD: &str = r#"<text:p text:style-name="Standard"><text:user-field-get text:name="company">old</text:user-field-get></text:p>"#;

const AUTO: &str = r##"<style:style style:name="P1" style:family="paragraph" style:parent-style-name="Standard"><style:paragraph-properties fo:text-align="center"/></style:style><style:style style:name="T1" style:family="text"><style:text-properties fo:font-style="italic"/></style:style><text:list-style style:name="L1"><text:list-level-style-bullet text:level="1" text:bullet-char="•"><style:list-level-properties text:list-level-position-and-space-mode="label-alignment"><style:list-level-label-alignment text:label-followed-by="listtab" fo:text-indent="-18pt" fo:margin-left="36pt"/></style:list-level-properties><style:text-properties fo:color="#ff0000"/></text:list-level-style-bullet></text:list-style>"##;

fn body() -> String {
    [DECLS, FIRST, MIDDLE, NOTE, LIST, TABLE, FIELD, LAST].concat()
}

fn package() -> Vec<u8> {
    let content = format!(r#"<?xml version="1.0" encoding="UTF-8"?><office:document-content {NS}><office:automatic-styles>{AUTO}</office:automatic-styles><office:body><office:text>{}</office:text></office:body></office:document-content>"#, body());
    let styles = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><office:document-styles {NS}><office:styles><style:default-style style:family="paragraph"><style:text-properties fo:font-size="12pt"/></style:default-style><style:style style:name="Standard" style:family="paragraph"/><style:style style:name="Footnote" style:family="paragraph" style:parent-style-name="Standard"/></office:styles></office:document-styles>"#
    );
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let stored = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let manifest = r#"<?xml version="1.0"?><manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0"><manifest:file-entry manifest:full-path="/" manifest:media-type="application/vnd.oasis.opendocument.text"/></manifest:manifest>"#;
    for (name, data) in [
        ("mimetype", "application/vnd.oasis.opendocument.text"),
        ("content.xml", content.as_str()),
        ("styles.xml", styles.as_str()),
        ("settings.xml", "<office:document-settings><!-- as the file had it --></office:document-settings>"),
        ("Thumbnails/thumbnail.png", "not really a picture"),
        ("META-INF/manifest.xml", manifest),
    ] {
        z.start_file(name, stored).unwrap();
        z.write_all(data.as_bytes()).unwrap();
    }
    z.finish().unwrap().into_inner()
}

fn read(bytes: &[u8]) -> Document {
    crate::read(Cursor::new(bytes)).expect("an odt").0
}

fn save(d: &Document) -> Vec<u8> {
    crate::write_bytes(d).expect("written").0
}

fn entry(bytes: &[u8], name: &str) -> String {
    let mut z = zip::ZipArchive::new(Cursor::new(bytes)).expect("zip");
    let mut v = Vec::new();
    z.by_name(name).expect(name).read_to_end(&mut v).expect("bytes");
    String::from_utf8_lossy(&v).into_owned()
}

/// The paragraph of the body (cells and items too) with this text
fn paragraph<'a>(d: &'a mut Document, text: &str) -> &'a mut Paragraph {
    fn has(p: &Paragraph, text: &str) -> bool {
        p.runs.iter().map(|r| r.text.as_str()).collect::<String>() == text
    }
    for b in &mut d.blocks {
        match b {
            Block::Para(p) if has(p, text) => return p,
            Block::Table(t) => {
                if let Some(p) = t.rows.iter_mut().flatten().flat_map(|c| c.paragraphs.iter_mut()).find(|p| has(p, text)) {
                    return p;
                }
            }
            _ => {}
        }
    }
    panic!("no paragraph {text:?}")
}

fn append(d: &mut Document, text: &str, more: &str) {
    paragraph(d, text).runs.last_mut().expect("a run").text.push_str(more);
}

/// The parts of the original body that the saved file has byte for byte; the file was patched
fn kept(out: &[u8], parts: &[&str]) {
    let content = entry(out, "content.xml");
    assert!(entry(out, "settings.xml").contains("as the file had it"), "the whole package was written anew: {content}");
    assert_eq!(entry(out, "Thumbnails/thumbnail.png"), "not really a picture");
    for p in parts {
        assert!(content.contains(p), "not kept: {p}\n{content}");
    }
}

/// No two definitions of one name in the two parts
fn names_once(bytes: &[u8]) {
    let mut seen = std::collections::BTreeSet::new();
    for part in ["content.xml", "styles.xml"] {
        let tree = crate::xml::parse(&entry(bytes, part));
        fn walk(n: &crate::xml::Node, seen: &mut std::collections::BTreeSet<(String, String)>) {
            for c in n.nodes() {
                if matches!(c.name.as_str(), "style:style" | "text:list-style" | "draw:gradient") {
                    let name = c.attr("style:name").or_else(|| c.attr("draw:name")).unwrap_or_default();
                    let family = c.attr("style:family").unwrap_or(&c.name);
                    assert!(seen.insert((family.to_string(), name.to_string())), "{name} is defined twice");
                }
                walk(c, seen);
            }
        }
        walk(&tree, &mut seen);
    }
}

#[test]
fn a_save_without_a_change_gives_the_same_bytes() {
    let src = package();
    let d = read(&src);
    assert_eq!(save(&d), src);
}

#[test]
fn an_edited_paragraph_leaves_the_others_byte_for_byte() {
    let mut d = read(&package());
    append(&mut d, "middle", " edited");
    let out = save(&d);
    kept(&out, &[DECLS, FIRST, NOTE, LIST, TABLE, FIELD, LAST]);
    assert!(entry(&out, "content.xml").contains("middle edited"));
    assert_eq!(read(&out).body_text(), d.body_text());
}

#[test]
fn an_inserted_and_a_deleted_paragraph_keep_all_others() {
    let mut d = read(&package());
    let mut new = paragraph(&mut d, "middle").clone();
    new.runs[0].text = "added".into();
    d.insert_block(1, Block::Para(new));
    let out = save(&d);
    kept(&out, &[DECLS, FIRST, MIDDLE, NOTE, LIST, TABLE, FIELD, LAST]);
    assert!(entry(&out, "content.xml").contains("added"));

    let mut d = read(&package());
    d.remove_block(1);
    let out = save(&d);
    kept(&out, &[DECLS, FIRST, NOTE, LIST, TABLE, FIELD, LAST]);
    assert!(!entry(&out, "content.xml").contains("middle"));
}

#[test]
fn an_edited_list_item_is_written_with_the_list_of_the_file() {
    let mut d = read(&package());
    append(&mut d, "item two", " edited");
    let out = save(&d);
    kept(&out, &[FIRST, MIDDLE, NOTE, TABLE, LAST]);
    let c = entry(&out, "content.xml");
    assert!(c.contains(r#"<text:list xml:id="list9" text:style-name="L1">"#) && c.contains("item two edited"), "{c}");
    assert_eq!(c.matches("<text:list-style ").count(), 1, "{c}");
}

#[test]
fn an_item_added_at_the_end_of_a_list_goes_into_the_list() {
    let mut d = read(&package());
    let at = d.blocks.iter().position(|b| matches!(b, Block::Para(p) if p.runs.iter().any(|r| r.text == "item two"))).unwrap();
    let Block::Para(mut new) = d.blocks[at].clone() else { unreachable!() };
    new.runs[0].text = "item three".into();
    d.insert_block(at + 1, Block::Para(new));
    let out = save(&d);
    kept(&out, &[FIRST, MIDDLE, NOTE, TABLE, LAST]);
    let c = entry(&out, "content.xml");
    assert_eq!(c.matches("<text:list ").count(), 1, "{c}");
    assert_eq!(c.matches("<text:list-item>").count(), 3, "{c}");
}

#[test]
fn an_edited_cell_writes_the_table_again_and_keeps_its_name() {
    let mut d = read(&package());
    append(&mut d, "right", " edited");
    let out = save(&d);
    kept(&out, &[FIRST, MIDDLE, NOTE, LIST, FIELD, LAST]);
    let c = entry(&out, "content.xml");
    assert!(c.contains(r#"table:name="Sales""#) && c.contains("right edited"), "{c}");
}

#[test]
fn an_edited_footnote_changes_the_paragraph_that_holds_it() {
    let mut d = read(&package());
    d.footnotes[0].paragraphs[0].runs[0].text.push_str(" edited");
    let out = save(&d);
    kept(&out, &[FIRST, MIDDLE, LIST, TABLE, LAST]);
    let c = entry(&out, "content.xml");
    assert!(c.contains("the note edited") && c.contains(r#"text:id="ftn1""#), "{c}");
}

#[test]
fn new_automatic_styles_take_names_the_file_does_not_use() {
    let mut d = read(&package());
    // (`explicit` says that the run states it, as an edit in the app does)
    paragraph(&mut d, "middle").runs[0].fmt.bold = true;
    paragraph(&mut d, "middle").runs[0].fmt.explicit.bold = true;
    paragraph(&mut d, "middle").align = typeset::Align::Right;
    let out = save(&d);
    kept(&out, &[FIRST, NOTE, LIST, TABLE, LAST, AUTO]);
    names_once(&out);
    let back = read(&out);
    let p = &back.blocks[1];
    assert!(matches!(p, Block::Para(p) if p.runs[0].fmt.bold && p.align == typeset::Align::Right), "{p:?}");
}

#[test]
fn a_picture_that_is_added_is_listed_and_the_other_entries_stay() {
    // A PNG of one pixel
    let png: Vec<u8> = vec![
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13, 0x49, 0x48, 0x44, 0x52, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 0x1F, 0x15, 0xC4, 0x89,
    ];
    let mut d = read(&package());
    let p = paragraph(&mut d, "middle");
    p.images_new.push(typeset::InlineImage {
        bytes: std::sync::Arc::new(png),
        shape: None,
        w_mm: 10.0,
        h_mm: 10.0,
        tex: None,
        src: None,
        off: 0,
        fill: None,
        parts: Vec::new(),
        valign: Default::default(),
    });
    let out = save(&d);
    kept(&out, &[FIRST, NOTE, LIST, TABLE, LAST]);
    let manifest = entry(&out, "META-INF/manifest.xml");
    assert!(manifest.contains("Pictures/") && manifest.contains("image/png"), "{manifest}");
    assert_eq!(read(&out).blocks.iter().filter(|b| matches!(b, Block::Para(p) if !p.images.is_empty())).count(), 1);
}

#[test]
fn a_filled_user_field_changes_its_declaration() {
    let mut d = read(&package());
    assert_eq!(d.odf_fill("company", "new"), 1);
    let out = save(&d);
    kept(&out, &[FIRST, MIDDLE, NOTE, LIST, TABLE, LAST]);
    assert!(entry(&out, "content.xml").contains(r#"office:string-value="new" text:name="company""#));
}

#[test]
fn an_edited_style_writes_the_whole_package() {
    let mut d = read(&package());
    let s = d.styles.iter_mut().find(|s| s.id == "Standard").expect("Standard");
    s.apply_edit(&typeset::StyleEdit { bold: Some(true), ..Default::default() });
    let out = save(&d);
    assert!(!entry(&out, "settings.xml").contains("as the file had it"));
}

#[test]
fn saving_twice_defines_each_name_once() {
    let mut d = read(&package());
    append(&mut d, "item one", " a");
    append(&mut d, "right", " a");
    let first = save(&d);
    let mut d = read(&first);
    append(&mut d, "item one a", " b");
    append(&mut d, "right a", " b");
    let second = save(&d);
    names_once(&second);
    kept(&second, &[FIRST, MIDDLE, NOTE, LAST]);
    // And after the whole package was written, which makes a character style for the mark
    let mut d = read(&package());
    let s = d.styles.iter_mut().find(|s| s.id == "Standard").expect("Standard");
    s.apply_edit(&typeset::StyleEdit { bold: Some(true), ..Default::default() });
    let whole = save(&d);
    let mut d = read(&whole);
    append(&mut d, "item one", " c");
    let out = save(&d);
    names_once(&out);
    let mut again = read(&out);
    let s = again.styles.iter_mut().find(|s| s.id == "Standard").expect("Standard");
    s.apply_edit(&typeset::StyleEdit { italic: Some(true), ..Default::default() });
    names_once(&save(&again));
}

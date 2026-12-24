//! The blocks of an AsciiDoc text (code, notes, titles, comments, rules) that went through a docx
//! are the same lines again

use std::io::Cursor;

fn through_docx(src: &str) -> typeset::Document {
    let doc = typeset::adoc::parse(src).unwrap();
    let mut out = Cursor::new(Vec::new());
    ooxml::write(&doc, &mut out).unwrap();
    out.set_position(0);
    ooxml::read(out).unwrap().0
}

#[test]
fn blocks_come_back_from_a_docx() {
    for src in [
        "一。\n\n[source,python]\n----\n./a.py\nimport x\n\n# b\n----\n\n二。\n",
        ".題\n----\nx\n----\n\nNOTE: 注意。\n\n項目:: 値\n\n// 覚え\n\n  字下げ\n\n'''\n\n三。\n",
    ] {
        assert_eq!(typeset::adoc::write(&through_docx(src)), src);
    }
}

/// A mark that lost its partner in Word is text: as a mark it would take in what follows
#[test]
fn a_mark_without_its_partner_is_text() {
    let mut doc = through_docx("一。\n\n----\nx\n----\n\n二。\n");
    let last = doc.blocks.iter().rposition(|b| matches!(b, typeset::Block::Para(p) if p.runs.iter().any(|r| r.text == "----"))).unwrap();
    doc.blocks.remove(last);
    assert_eq!(typeset::adoc::write(&doc), "一。\n\n[.ブロックの区切り]\n{empty}----\n\n----\nx\n----\n\n二。\n");
    let again = typeset::adoc::parse(&typeset::adoc::write(&doc)).unwrap();
    let text: Vec<String> = again.paragraphs().map(|p| p.runs.iter().map(|r| r.text.as_str()).collect()).collect();
    assert_eq!(text.last().map(String::as_str), Some("二。"));
    assert!(again.paragraphs().last().unwrap().raw_adoc.is_none());
}

//! The marks of the lists of a docx (ECMA-376 Part 1, 17.9), as the page shows them. The document
//! was compared with LibreOffice 25.2 (2026-12-25); the marks of 266 documents are compared with
//! PDFs of Word and LibreOffice by `tools/list_marks_check.py`.

use std::io::{Cursor, Write};

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

fn level(l: usize, fmt: &str, text: &str, start: usize, more: &str) -> String {
    format!(r#"<w:lvl w:ilvl="{l}"><w:start w:val="{start}"/><w:numFmt w:val="{fmt}"/>{more}<w:lvlText w:val="{text}"/><w:lvlJc w:val="left"/><w:pPr><w:ind w:left="{}" w:hanging="720"/></w:pPr></w:lvl>"#, (l + 1) * 720)
}

fn numbering() -> String {
    let abs = |id: usize, levels: &[String]| format!(r#"<w:abstractNum w:abstractNumId="{id}">{}</w:abstractNum>"#, levels.concat());
    let num = |id: usize, a: usize, more: &str| format!(r#"<w:num w:numId="{id}"><w:abstractNumId w:val="{a}"/>{more}</w:num>"#);
    [
        format!(r#"<w:numbering xmlns:w="{W}">"#),
        abs(0, &[level(0, "decimal", "%1.", 1, ""), level(1, "decimal", "%1.%2", 1, ""), level(2, "lowerLetter", "%1.%2.%3)", 1, "")]),
        abs(1, &[
            level(0, "decimalFullWidth", "第%1条", 3, ""),
            level(1, "aiueoFullWidth", "(%2)", 2, r#"<w:suff w:val="space"/>"#),
            level(2, "decimalEnclosedCircle", "%3", 1, r#"<w:suff w:val="nothing"/>"#),
        ]),
        abs(2, &[level(0, "upperRoman", "%1", 1, ""), level(1, "decimal", "%1-%2", 1, "<w:isLgl/>"), level(2, "none", "", 1, "")]),
        num(1, 0, ""),
        num(2, 1, ""),
        num(3, 2, ""),
        num(4, 0, r#"<w:lvlOverride w:ilvl="0"><w:startOverride w:val="7"/></w:lvlOverride>"#),
        num(5, 1, &format!(r#"<w:lvlOverride w:ilvl="1">{}</w:lvlOverride>"#, level(1, "irohaFullWidth", "%2、", 1, ""))),
        "</w:numbering>".into(),
    ]
    .concat()
}

fn item(num: usize, level: usize, text: &str) -> String {
    format!(r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="{level}"/><w:numId w:val="{num}"/></w:numPr></w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>"#)
}

fn package(body: &str) -> Vec<u8> {
    let style = |id: &str, num: &str| format!(r#"<w:style w:type="paragraph" w:styleId="{id}"><w:name w:val="{id}"/><w:pPr><w:numPr>{num}<w:numId w:val="1"/></w:numPr></w:pPr></w:style>"#);
    // `Below` states the level alone; the list is the one of the style it is based on
    let below = r#"<w:style w:type="paragraph" w:styleId="Below"><w:name w:val="Below"/><w:basedOn w:val="First"/><w:pPr><w:numPr><w:ilvl w:val="1"/></w:numPr></w:pPr></w:style>"#;
    let para = r#"<w:style w:type="paragraph" w:styleId="Para"><w:name w:val="Para"/><w:pPr><w:ind w:leftChars="400" w:left="840"/></w:pPr></w:style>"#;
    let styles = format!(r#"<w:styles xmlns:w="{W}">{}{}{below}{para}</w:styles>"#, style("First", ""), style("Second", r#"<w:ilvl w:val="1"/>"#));
    let kind = "application/vnd.openxmlformats-officedocument.wordprocessingml";
    let parts = [
        ("[Content_Types].xml", format!(r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Override PartName="/word/document.xml" ContentType="{kind}.document.main+xml"/><Override PartName="/word/numbering.xml" ContentType="{kind}.numbering+xml"/><Override PartName="/word/styles.xml" ContentType="{kind}.styles+xml"/></Types>"#)),
        ("_rels/.rels", format!(r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL}/officeDocument" Target="word/document.xml"/></Relationships>"#)),
        ("word/_rels/document.xml.rels", format!(r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL}/numbering" Target="numbering.xml"/><Relationship Id="rId2" Type="{REL}/styles" Target="styles.xml"/></Relationships>"#)),
        ("word/numbering.xml", numbering()),
        ("word/styles.xml", styles),
        ("word/document.xml", format!(r#"<w:document xmlns:w="{W}"><w:body>{body}</w:body></w:document>"#)),
    ];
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

/// The mark of each line (with what stands behind it), and where the text of the line begins, in mm
/// from the start of the line
fn marks(doc: &typeset::Document) -> Vec<(String, f32)> {
    let (sheet, _, _) = paper::doc_to_sheet(doc, None).expect("not laid out");
    sheet
        .lines
        .iter()
        .map(|l| {
            let n = l.cells.len() - l.body_cells().len();
            (l.cells[..n].iter().map(|c| c.ch).collect(), l.cells[..n].iter().map(|c| c.w_mm).sum())
        })
        .collect()
}

fn texts(doc: &typeset::Document) -> Vec<String> {
    marks(doc).into_iter().map(|m| m.0).collect()
}

#[test]
fn numbers_of_several_levels_starts_and_formats() {
    let items = [
        (1, 0, "1.\t"), (1, 1, "1.1\t"), (1, 1, "1.2\t"), (1, 2, "1.2.a)\t"), (1, 2, "1.2.b)\t"), (1, 0, "2.\t"), (1, 1, "2.1\t"),
        (2, 0, "第３条\t"), (2, 1, "(イ) "), (2, 1, "(ウ) "), (2, 2, "①"), (2, 2, "②"), (2, 0, "第４条\t"), (2, 1, "(イ) "),
        (3, 0, "I\t"), (3, 0, "II\t"), (3, 1, "2-1\t"), (3, 2, ""), (3, 1, "2-2\t"),
        (4, 0, "7.\t"), (4, 1, "7.1\t"), (1, 0, "8.\t"),
        // (it counts on from the list 2, which has the same definition)
        (5, 1, "ハ、\t"),
    ];
    let body: String = items.iter().map(|(n, l, _)| item(*n, *l, "文")).collect();
    let want: Vec<&str> = items.iter().map(|i| i.2).collect();
    assert_eq!(texts(&read(&package(&body))), want);
    // The cells of a table count with the body
    let cell = |x: String| format!(r#"<w:tc><w:tcPr><w:tcW w:w="4000" w:type="dxa"/></w:tcPr>{x}</w:tc>"#);
    let table = format!(r#"<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w="4000"/><w:gridCol w:w="4000"/></w:tblGrid><w:tr>{}{}</w:tr></w:tbl>"#, cell(item(1, 1, "二")), cell(item(1, 1, "三")));
    let doc = read(&package(&[item(1, 0, "一"), table, item(1, 0, "四")].concat()));
    let mut got = texts(&doc);
    got.sort();
    assert_eq!(got, ["1.\t", "1.1\t", "1.2\t", "2.\t"]);
}

/// `w:defaultTabStop` (17.15.1.25), and the tab after a mark whose level has no hanging indent
#[test]
fn a_tab_without_a_stop_goes_to_the_default_ones_of_the_document() {
    let mut doc = read(&package(&item(1, 0, "文")));
    doc.kinsoku_rules.tab_twips = Some(840);
    let typeset::Block::Para(p) = &mut doc.blocks[0] else { panic!() };
    (p.left_twips, p.first_line_twips) = (0, 0);
    p.indent_explicit = true;
    let mm = |twips: f32| twips / 1440.0 * 25.4;
    let got = marks(&doc);
    assert_eq!(got[0].0, "1.\t");
    assert!((got[0].1 - mm(840.0)).abs() < 0.05, "{got:?}");
    let typeset::Block::Para(p) = &mut doc.blocks[0] else { panic!() };
    p.list = typeset::ListKind::None;
    p.runs[0].text = "a\tb".into();
    let (sheet, _, _) = paper::doc_to_sheet(&doc, None).unwrap();
    let to_b: f32 = sheet.lines[0].cells[..2].iter().map(|c| c.w_mm).sum();
    assert!((to_b - mm(840.0)).abs() < 0.05, "{to_b}");
}

#[test]
fn a_style_gives_the_level_and_an_empty_end_of_a_section_has_no_number() {
    let p = |style: &str, more: &str, text: &str| format!(r#"<w:p><w:pPr><w:pStyle w:val="{style}"/>{more}</w:pPr>{text}</w:p>"#);
    let t = "<w:r><w:t>文</w:t></w:r>";
    let sect = r#"<w:sectPr><w:type w:val="continuous"/><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1000" w:right="1000" w:bottom="1000" w:left="1000"/></w:sectPr>"#;
    let doc = read(&package(&[p("First", "", t), p("Second", "", t), p("First", sect, ""), p("Second", "", t), p("First", "", t)].concat()));
    let got: Vec<String> = texts(&doc).into_iter().filter(|m| !m.is_empty()).collect();
    assert_eq!(got, ["1.\t", "1.1\t", "1.2\t", "2.\t"]);
}

#[test]
fn a_list_taken_out_of_its_document_is_saved_with_its_levels() {
    let src = package(&[item(2, 0, "a"), item(2, 1, "b"), item(3, 0, "c"), item(3, 1, "d")].concat());
    let mut doc = read(&src);
    // As the app does when text is pasted from another document
    for old in [2, 3] {
        let new = typeset::new_list_id();
        let def = typeset::ListDef { shared: new, ..doc.list_defs[&old].clone() };
        doc.list_defs.insert(new, def);
        typeset::each_paragraph_mut(&mut doc.blocks, &mut |p| {
            if p.list_id == Some(old) {
                p.list_id = Some(new);
            }
        });
    }
    let want = ["第３条\t", "(イ) ", "I\t", "1-1\t"];
    assert_eq!(texts(&doc), want);
    let (mut with, mut alone) = (Vec::new(), Vec::new());
    ooxml::write_with(&doc, Some(Cursor::new(&src)), Cursor::new(&mut with)).unwrap();
    ooxml::write_with::<Cursor<&Vec<u8>>, _>(&doc, None, Cursor::new(&mut alone)).unwrap();
    assert_eq!(texts(&read(&with)), want);
    assert_eq!(texts(&read(&alone)), want);
}

/// What a `w:ind` leaves out stays with the level of the list or the style (17.3.1.12), and
/// characters of 0 alone are not an indent of 0. Saving a changed paragraph keeps it
#[test]
fn an_indent_that_is_not_stated_stays_with_the_level_or_the_style() {
    let p = |num: &str, ind: &str| format!(r#"<w:p><w:pPr><w:pStyle w:val="Para"/>{num}<w:ind {ind}/></w:pPr><w:r><w:t>x</w:t></w:r></w:p>"#);
    let num = r#"<w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr>"#;
    let body = [
        p(num, r#"w:leftChars="0""#),
        p(num, r#"w:left="1080""#),
        p("", r#"w:hanging="200""#),
        p("", r#"w:leftChars="0""#),
        p("", r#"w:leftChars="0" w:left="0""#),
        p("", r#"w:right="300""#),
        r#"<w:p><w:pPr><w:pStyle w:val="Below"/></w:pPr><w:r><w:t>x</w:t></w:r></w:p>"#.to_string(),
    ]
    .concat();
    let want = [(720, -720, 0), (1080, -720, 0), (840, -200, 0), (840, 0, 0), (0, 0, 0), (840, 0, 300), (1440, -720, 0)];
    let at = |d: &typeset::Document| -> Vec<(i32, i32, i32)> {
        typeset::theme::compose(d, &typeset::theme::default_theme()).paragraphs().map(|p| (p.left_twips, p.first_line_twips, p.right_twips)).collect()
    };
    let file = package(&body);
    let (mut d, _) = ooxml::read(Cursor::new(&file)).unwrap();
    assert_eq!(at(&d), want);
    for b in &mut d.blocks {
        if let typeset::Block::Para(p) = b {
            p.runs[0].text.push('y');
        }
    }
    let mut out = Vec::new();
    ooxml::write_with(&d, Some(Cursor::new(&file)), Cursor::new(&mut out)).unwrap();
    assert_eq!(at(&ooxml::read(Cursor::new(out)).unwrap().0), want, "after an edit and a save");
}

/// A style that came with a paste and is an item of the second level of a list stays at that level
#[test]
fn an_added_style_keeps_the_level_of_its_list() {
    let mut d = typeset::Document::plain("x");
    let look = typeset::StyleParaLook {
        list: Some(typeset::ListKind::Bullet),
        list_id: Some(typeset::OWN_LIST_BASE),
        list_text: Some("o".into()),
        list_level: Some(1),
        ..Default::default()
    };
    d.styles_new.push(typeset::StyleInfo { id: "second".into(), name: "List Bullet 2".into(), kind: "paragraph".into(), para: look, ..Default::default() });
    if let typeset::Block::Para(p) = &mut d.blocks[0] {
        p.style_id = Some("second".into());
    }
    let mut out = Vec::new();
    ooxml::write_with(&d, Some(Cursor::new(package(&item(1, 0, "x")))), Cursor::new(&mut out)).unwrap();
    let (back, _) = ooxml::read(Cursor::new(out)).unwrap();
    let pl = &back.styles.iter().find(|s| s.id == "second").expect("the style").para;
    assert_eq!((pl.list, pl.list_level, pl.list_text.as_deref()), (Some(typeset::ListKind::Bullet), Some(1), Some("o")));
}

//! Every numbered list of a saved docx counts by itself: the numbers Word counts from the package
//! (ECMA-376 17.9.15: the items that name one `w:num` go on through the document) are the numbers
//! the page shows.

use std::collections::BTreeMap;
use std::io::{Cursor, Read};
use typeset::{adoc, Block, Document, ListKind, Paragraph, Run};

fn part(bytes: &[u8], name: &str) -> String {
    let mut z = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut s = String::new();
    z.by_name(name).unwrap_or_else(|_| panic!("no {name}")).read_to_string(&mut s).unwrap();
    s
}

fn save(d: &Document, orig: Option<&[u8]>) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    ooxml::write_with(d, orig.map(Cursor::new), &mut out).unwrap();
    out.into_inner()
}

fn between<'a>(s: &'a str, a: &str, b: &str) -> Option<&'a str> {
    let i = s.find(a)? + a.len();
    Some(&s[i..i + s[i..].find(b)?])
}

/// The text of each paragraph with a number, with the numbers Word counts for it
fn counted(docx: &[u8]) -> Vec<String> {
    let (xml, num) = (part(docx, "word/document.xml"), part(docx, "word/numbering.xml"));
    let mut counts: BTreeMap<String, [u32; 9]> = BTreeMap::new();
    let mut out = Vec::new();
    for p in xml.split("<w:p>").skip(1) {
        let Some(id) = between(p, "<w:numId w:val=\"", "\"") else { continue };
        let level: usize = between(p, "<w:ilvl w:val=\"", "\"").unwrap().parse().unwrap();
        let link = num.split(&format!("<w:num w:numId=\"{id}\">")).nth(1).unwrap_or_else(|| panic!("no list {id}: {num}"));
        let abs = between(link, "<w:abstractNumId w:val=\"", "\"").unwrap();
        let def = num.split(&format!("<w:abstractNum w:abstractNumId=\"{abs}\"")).nth(1).unwrap().split("</w:abstractNum>").next().unwrap();
        let lvl = def.split(&format!("<w:lvl w:ilvl=\"{level}\"")).nth(1).unwrap().split("</w:lvl>").next().unwrap();
        let mut mark = between(lvl, "<w:lvlText w:val=\"", "\"").unwrap().to_string();
        let c = counts.entry(id.to_string()).or_default();
        c[level] += 1;
        c[level + 1..].fill(0);
        for (k, n) in c.iter().enumerate() {
            mark = mark.replace(&format!("%{}", k + 1), &n.to_string());
        }
        let text: String = p.split("<w:t").skip(1).filter_map(|t| between(t, ">", "<")).collect();
        out.push(if lvl.contains("w:val=\"bullet\"") { format!("* {text}") } else { format!("{mark} {text}") });
    }
    out
}

#[test]
fn the_second_list_of_a_text_starts_at_one() {
    let src = "= 題\n\n. a\n. b\n\n間の段落\n\n. c\n. d\n.. e\n.. f\n. g\n.. h\n\n== 見出し\n\n. i\n\n* j\n.. k\n.. l\n* m\n.. n\n";
    let docx = save(&adoc::parse(src).unwrap(), None);
    let want = ["1. a", "2. b", "1. c", "2. d", "1) e", "2) f", "3. g", "1) h", "1. i", "* j", "1) k", "2) l", "* m", "1) n"];
    assert_eq!(counted(&docx), want);
    // Read again and saved again over itself: the same
    let back = ooxml::read(Cursor::new(&docx[..])).unwrap().0;
    assert_eq!(counted(&save(&back, Some(&docx))), want);
    // One list needs nothing of its own
    let one = save(&adoc::parse(". a\n. b\n").unwrap(), None);
    assert_eq!(part(&one, "word/numbering.xml").matches("<w:num ").count(), 2);
}

#[test]
fn lists_in_the_cells_of_a_table_have_their_definitions() {
    let item = |t: &str, list: ListKind| Paragraph {
        runs: vec![Run { text: t.into(), size_pt: None, font: None, fmt: Default::default() }],
        list,
        ..Default::default()
    };
    let cell = |ps: Vec<Paragraph>| typeset::Cellbox { paragraphs: ps, ..Default::default() };
    let (n, b) = (ListKind::Number, ListKind::Bullet);
    let table = Block::Table(typeset::Table {
        col_mm: vec![40.0; 3],
        rows: vec![vec![cell(vec![item("a", n), item("b", n)]), cell(vec![item("c", n)]), cell(vec![item("d", b)])]],
        ..Default::default()
    });
    let mut d = Document { blocks: vec![table, Block::Para(item("e", n))], ..Default::default() };
    assert_eq!(counted(&save(&d, None)), ["1. a", "2. b", "1. c", "* d", "1. e"]);
    // with no list in the body
    d.blocks.pop();
    assert_eq!(counted(&save(&d, None)), ["1. a", "2. b", "1. c", "* d"]);
}

/// The lists of the package stay as they are, and items made here next to them get definitions that
/// are added to it
#[test]
fn items_added_to_a_docx_do_not_go_on_from_each_other() {
    let orig = save(&adoc::parse(". a\n. b\n").unwrap(), None);
    let mut d = ooxml::read(Cursor::new(&orig[..])).unwrap().0;
    let item = |t: &str, id: Option<u32>, indent: u8, mark: Option<&str>| {
        Block::Para(Paragraph {
            runs: vec![Run { text: t.into(), size_pt: None, font: None, fmt: Default::default() }],
            list: ListKind::Number,
            list_id: id,
            indent,
            list_text: mark.map(str::to_string),
            ..Default::default()
        })
    };
    let plain = || Block::Para(Paragraph { runs: vec![Run { text: "x".into(), size_pt: None, font: None, fmt: Default::default() }], ..Default::default() });
    let own = typeset::new_list_id();
    d.blocks.extend([plain(), item("c", None, 0, None), item("d", None, 0, None), plain(), item("e", None, 0, None)]);
    d.blocks.extend([item("f", Some(own), 0, Some("第%1条")), item("g", Some(own), 1, Some("%1.%2")), plain(), item("h", Some(own), 0, Some("第%1条")), item("i", Some(own), 1, Some("%1.%2"))]);
    let want = ["1. a", "2. b", "1. c", "2. d", "1. e", "第1条 f", "1.1 g", "第2条 h", "2.1 i"];
    let saved = save(&d, Some(&orig));
    assert_eq!(counted(&saved), want);
    // the lists that were there keep their numbers
    let ids = |b: &[u8]| part(b, "word/document.xml").split("<w:numId w:val=\"").skip(1).map(|s| s.split('"').next().unwrap().to_string()).collect::<Vec<_>>();
    assert_eq!(ids(&saved)[..2], ids(&orig)[..2]);
    // a second save of the same document over the first original writes the same
    assert_eq!(part(&save(&d, Some(&orig)), "word/numbering.xml"), part(&saved, "word/numbering.xml"));
}

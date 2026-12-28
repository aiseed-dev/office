//! The writer: what is written is read back as the same model.

use typeset::Document;

/// What the reader makes of the same text may be cut into runs in another
/// way: runs of one format are one run, a paragraph with one empty run has none,
/// and a table that states no width has the width of its columns
fn norm_para(p: &mut typeset::Paragraph) {
    let mut out: Vec<typeset::Run> = Vec::new();
    for r in std::mem::take(&mut p.runs) {
        match out.last_mut() {
            Some(l) if l.size_pt == r.size_pt && l.font == r.font && l.fmt == r.fmt && l.fmt.footnote.is_none() => l.text.push_str(&r.text),
            _ => out.push(r),
        }
    }
    if out.len() == 1 && out[0].text.is_empty() && out[0].fmt.footnote.is_none() && out[0].size_pt.is_none() && out[0].font.is_none() && out[0].fmt == Default::default() {
        out.clear();
    }
    p.runs = out;
    for a in p.anchors.iter_mut() {
        *a = fuzzy_anchor(a);
    }
    for i in p.images.iter_mut() {
        if let Some(a) = i.shape.as_mut() {
            *a = fuzzy_anchor(a);
        }
    }
    if let Some(t) = p.nested.as_mut() {
        norm_table(t);
    }
}

/// A drawing anchor without its name and with its big numbers (EMU) cut to
/// three digits: a position goes through millimetres and may differ by a few EMU
fn fuzzy_anchor(a: &str) -> String {
    let mut out = String::new();
    let mut rest = a;
    while let Some(i) = rest.find(" name=\"") {
        out.push_str(&rest[..i]);
        let after = &rest[i + 7..];
        rest = &after[after.find('"').unwrap_or(0)..];
    }
    out.push_str(rest);
    let c: Vec<char> = out.chars().collect();
    let mut o = String::new();
    let mut k = 0;
    while k < c.len() {
        if c[k].is_ascii_digit() {
            let mut e = k;
            while e < c.len() && c[e].is_ascii_digit() {
                e += 1;
            }
            let run: String = c[k..e].iter().collect();
            o.push_str(if run.len() >= 5 { &run[..3] } else { &run });
            k = e;
        } else {
            o.push(c[k]);
            k += 1;
        }
    }
    o
}

fn norm_table(t: &mut typeset::Table) {
    let sum: f32 = t.col_mm.iter().sum();
    if t.width_mm.is_some_and(|w| (w - sum).abs() < 0.2) {
        t.width_mm = None;
    }
    for c in t.rows.iter_mut().flatten() {
        c.paragraphs.iter_mut().for_each(norm_para);
    }
}

fn norm(d: &Document) -> Document {
    let mut d = d.clone();
    for b in d.blocks.iter_mut() {
        match b {
            typeset::Block::Para(p) => norm_para(p),
            typeset::Block::Table(t) => norm_table(t),
        }
    }
    let (mut fh, mut ff) = (d.first_header.take(), d.first_footer.take());
    let (mut eh, mut ef) = (d.even_header.take(), d.even_footer.take());
    for h in [Some(&mut d.header), Some(&mut d.footer), fh.as_mut(), ff.as_mut(), eh.as_mut(), ef.as_mut()].into_iter().flatten() {
        h.paragraphs.iter_mut().for_each(norm_para);
        for b in h.blocks.iter_mut() {
            match b {
                typeset::Block::Para(p) => norm_para(p),
                typeset::Block::Table(t) => norm_table(t),
            }
        }
    }
    d.first_header = fh;
    d.first_footer = ff;
    d.even_header = eh;
    d.even_footer = ef;
    for f in d.footnotes.iter_mut() {
        f.paragraphs.iter_mut().for_each(norm_para);
    }
    // A page with no header has no place for it, and a first page that is said
    // to differ has an empty header when none is given
    let (no_h, no_f) = (d.header.paragraphs.is_empty() && d.header.blocks.is_empty(), d.footer.paragraphs.is_empty() && d.footer.blocks.is_empty());
    let mut pg = d.page.unwrap_or_default();
    if no_h {
        pg.header_mm = pg.top_mm;
    }
    if no_f {
        pg.footer_mm = pg.bottom_mm;
    }
    d.page = Some(pg);
    if d.title_pg {
        d.first_header.get_or_insert_with(Default::default);
        d.first_footer.get_or_insert_with(Default::default);
    }
    d
}

/// The model as text, with the numbers rounded: a length goes through points,
/// millimetres and twips and may come back a hair different
fn shown(d: &Document) -> String {
    let d = &norm(d);
    let s = format!(
        "{:#?}\n{:#?}\n{:#?}\n{:#?}\n{:#?}\n{:#?}\n{:#?}\n{:#?}\n{:#?}",
        d.blocks, d.header, d.footer, d.first_header, d.first_footer, (d.even_odd, &d.even_header, &d.even_footer), d.page, d.footnotes, (&d.font, &d.font_latin, d.size_pt, &d.props.title, &d.kinsoku_rules, d.title_pg, &d.page_color)
    );
    s
}

/// Whether two lines are the same but for numbers that differ by a hair
fn line_equal(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let split = |s: &str| -> (String, Vec<f64>) {
        let mut skel = String::new();
        let mut nums = Vec::new();
        let c: Vec<char> = s.chars().collect();
        let mut i = 0;
        while i < c.len() {
            if (c[i].is_ascii_digit() || (c[i] == '-' && i + 1 < c.len() && c[i + 1].is_ascii_digit())) && !(i > 0 && (c[i - 1].is_alphanumeric() || c[i - 1] == '_')) {
                let mut j = i + 1;
                while j < c.len() && (c[j].is_ascii_digit() || c[j] == '.') {
                    j += 1;
                }
                nums.push(c[i..j].iter().collect::<String>().parse().unwrap_or(0.0));
                skel.push('#');
                i = j;
            } else {
                skel.push(c[i]);
                i += 1;
            }
        }
        (skel, nums)
    };
    let (sa, na) = split(a);
    let (sb, nb) = split(b);
    sa == sb && na.iter().zip(&nb).all(|(x, y)| (x - y).abs() < 0.2)
}

/// The first line where two texts differ
fn first_diff(x: &str, y: &str) -> Option<usize> {
    x.lines().zip(y.lines()).position(|(p, q)| !line_equal(p, q)).or_else(|| (x.lines().count() != y.lines().count()).then(|| x.lines().count().min(y.lines().count())))
}

/// Every number with a fraction rounded to one decimal
#[allow(dead_code)]
fn round_numbers(s: &str) -> String {
    let b: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < b.len() {
        if b[i].is_ascii_digit() && !(i > 0 && (b[i - 1].is_alphanumeric() || b[i - 1] == '_')) {
            let mut j = i;
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            if j + 1 < b.len() && b[j] == '.' && b[j + 1].is_ascii_digit() {
                let mut k = j + 1;
                while k < b.len() && b[k].is_ascii_digit() {
                    k += 1;
                }
                let t: String = b[i..k].iter().collect();
                let v: f64 = t.parse().unwrap_or(0.0);
                let r = format!("{v:.1}");
                out.push_str(if r == "-0.0" { "0.0" } else { &r });
                i = k;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

/// Read a file, write it, read the result
pub(crate) fn round(src: &[u8]) -> (Document, Document, Vec<String>) {
    let (mut a, read) = super::read(std::io::Cursor::new(src)).expect("read");
    // (The whole writer is what is tested: the package of the file is not kept)
    a.odf_pkg = None;
    let (bytes, rep) = super::write_bytes_with(&a, &super::WriteOptions { record_changes: read.record_changes }).expect("write");
    let (b, _) = super::read(std::io::Cursor::new(&bytes)).expect("read again");
    (a, b, rep.notes)
}

fn same(name: &str) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata").join(name);
    let src = std::fs::read(&path).expect("test file");
    let (a, b, _) = round(&src);
    let (x, y) = (shown(&a), shown(&b));
    if let Some(i) = first_diff(&x, &y) {
        panic!("{name} differs at line {i}: {:?} | {:?}", x.lines().nth(i), y.lines().nth(i));
    }
}

/// Exploration: `ODT_RT_DIR=/mnt/hdd2/officework/odt-corpus/lo cargo test -p odt --lib explore -- --ignored --nocapture`
#[test]
#[ignore]
fn explore() {
    let Ok(dir) = std::env::var("ODT_RT_DIR") else { return };
    let mut files: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "odt")).collect();
    files.sort();
    for f in files {
        let src = std::fs::read(&f).unwrap();
        let r = std::panic::catch_unwind(|| round(&src));
        match r {
            Ok((a, b, _)) => {
                let (x, y) = (shown(&a), shown(&b));
                let d = first_diff(&x, &y);
                if d.is_none() {
                    println!("{}: same", f.file_name().unwrap().to_string_lossy());
                } else {
                    let l = d.map(|i| format!("line {i}: {} | {}", x.lines().nth(i).unwrap_or("").trim(), y.lines().nth(i).unwrap_or("").trim()));
                    println!("{}: DIFF {:?}", f.file_name().unwrap().to_string_lossy(), l);
                    if std::env::var("ODT_RT_V").is_ok() {
                        if let Some(i) = d {
                            let (xs, ys): (Vec<_>, Vec<_>) = (x.lines().collect(), y.lines().collect());
                            for k in i.saturating_sub(12)..(i + 6).min(xs.len()).min(ys.len()) {
                                println!("   {k:5} {:<60} | {}", xs[k], ys[k]);
                            }
                        }
                    }
                }
            }
            Err(_) => println!("{}: PANIC", f.file_name().unwrap().to_string_lossy()),
        }
    }
}

#[test]
fn drop_caps_and_gradient_fills_come_back_the_same() {
    same("drop-cap.odt");
    same("gradient-fill.odt");
    let src = std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata").join("drop-cap.odt")).expect("test file");
    let (a, b, _) = round(&src);
    for d in [&a, &b] {
        let caps: Vec<_> = d.paragraphs().filter_map(|p| p.dropcap_odf.clone()).collect();
        assert_eq!(caps.iter().map(|c| (c.lines, c.length)).collect::<Vec<_>>(), vec![(3, 1), (2, 1), (3, 2)]);
    }
}

#[test]
fn the_left_pages_header_and_footer_come_back_the_same() {
    same("header-left.odt");
    let src = std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata").join("header-left.odt")).expect("test file");
    let (a, b, _) = round(&src);
    for d in [&a, &b] {
        assert!(d.even_odd);
        assert_eq!(typeset::paras_text(&d.header.paragraphs), "Right header");
        assert_eq!(typeset::paras_text(&d.even_header.as_ref().expect("left header").paragraphs), "Left header (even)");
        assert_eq!(typeset::paras_text(&d.even_footer.as_ref().expect("left footer").paragraphs), "Left footer (even)");
    }
}

#[test]
fn the_revision_samples_come_back_the_same() {
    for n in ["changes-basic", "changes-format", "changes-join", "changes-recording", "changes-table", "changes-whole"] {
        same(&format!("{n}.odt"));
    }
}

#[test]
#[ignore]
fn dump_tables() {
    let Ok(f) = std::env::var("ODT_DUMP") else { return };
    let (d, _) = super::read(std::io::BufReader::new(std::fs::File::open(f).unwrap())).unwrap();
    for b in &d.blocks {
        if let typeset::Block::Table(t) = b {
            println!("table cols {:?}", t.col_mm);
            for r in &t.rows {
                println!("  {:?}", r.iter().map(|c| (c.col_span, format!("{:?}", c.v_merge))).collect::<Vec<_>>());
            }
        }
    }
}

// ---- hand-written documents ---------------------------------------------------

/// An odt of a body, automatic styles and master styles
fn built(body: &str, auto: &str, styles: &str) -> Document {
    let content = format!(
        r##"<office:document-content xmlns:office="o" xmlns:text="t" xmlns:style="s" xmlns:fo="f" xmlns:table="tb"><office:automatic-styles>{auto}</office:automatic-styles><office:body><office:text>{body}</office:text></office:body></office:document-content>"##
    );
    let styles = format!(
        r##"<office:document-styles><office:styles><style:default-style style:family="paragraph"><style:text-properties fo:font-size="12pt" style:font-name="Serif" style:font-name-asian="Noto Serif CJK JP"/></style:default-style>{styles}</office:styles></office:document-styles>"##
    );
    super::parse(&content, &styles, "").0
}

/// Write a document and read it again
fn again(d: &Document) -> (Document, Vec<u8>) {
    // (The whole writer is what is tested)
    let d = &Document { odf_pkg: None, ..d.clone() };
    let (bytes, _) = super::write_bytes(d).expect("write");
    let (b, _) = super::read(std::io::Cursor::new(&bytes)).expect("read");
    (b, bytes)
}

fn part(bytes: &[u8], name: &str) -> String {
    use std::io::Read;
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("zip");
    let mut s = String::new();
    z.by_name(name).expect(name).read_to_string(&mut s).expect("text");
    s
}

fn assert_same(a: &Document, b: &Document) {
    let (x, y) = (shown(a), shown(b));
    if let Some(i) = first_diff(&x, &y) {
        let ctx: Vec<String> = (i.saturating_sub(8)..i + 3).map(|k| format!("{k}: {:?} | {:?}", x.lines().nth(k), y.lines().nth(k))).collect();
        panic!("differs at line {i}:\n{}", ctx.join("\n"));
    }
}

#[test]
fn the_package_has_the_mimetype_first_and_unpacked_and_every_part_is_listed() {
    let d = built("<text:p>x</text:p>", "", "");
    let (_, bytes) = again(&d);
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(&bytes)).unwrap();
    let first = z.by_index(0).unwrap();
    assert_eq!(first.name(), "mimetype");
    assert_eq!(first.compression(), zip::CompressionMethod::Stored);
    drop(first);
    let manifest = part(&bytes, "META-INF/manifest.xml");
    for p in ["content.xml", "styles.xml", "meta.xml", "settings.xml"] {
        assert!(manifest.contains(&format!("full-path=\"{p}\"")), "{p}");
        // Every part is well formed
        let x = part(&bytes, p);
        let mut r = quick_xml::Reader::from_str(&x);
        loop {
            match r.read_event() {
                Ok(quick_xml::events::Event::Eof) => break,
                Ok(_) => {}
                Err(e) => panic!("{p}: {e}"),
            }
        }
    }
}

#[test]
fn text_with_marks_and_spaces_comes_back() {
    let d = built(
        r#"<text:p text:style-name="P1">  Hello   <text:span text:style-name="B">bold</text:span> world<text:s text:c="2"/>!<text:tab/>x<text:line-break/> y <text:s/></text:p><text:h text:outline-level="2">Head</text:h>"#,
        r##"<style:style style:name="B" style:family="text"><style:text-properties fo:font-weight="bold" fo:color="#ff0000" style:text-underline-style="solid" fo:font-size="20pt"/></style:style><style:style style:name="P1" style:family="paragraph"><style:paragraph-properties fo:text-align="center" fo:margin-left="1cm" fo:text-indent="-0.5cm" fo:margin-top="6pt" fo:line-height="150%" fo:keep-with-next="always" style:line-break="strict" style:punctuation-wrap="simple"><style:tab-stops><style:tab-stop style:position="5cm" style:type="right" style:leader-text="."/></style:tab-stops></style:paragraph-properties></style:style>"##,
        "",
    );
    let (b, bytes) = again(&d);
    assert_same(&d, &b);
    let c = part(&bytes, "content.xml");
    // A space that a reader would drop is a text:s
    assert!(c.contains("<text:tab/>") && c.contains("<text:line-break/>"));
    assert!(c.contains(r#"<text:s text:c="2"/>"#), "{c}");
    assert!(c.contains(r#"text:outline-level="2""#));
}

#[test]
fn japanese_and_western_text_keep_their_faces_and_sizes() {
    let d = built(
        r#"<text:p>日本語 and English <text:span text:style-name="S">混在 mixed</text:span></text:p>"#,
        r##"<style:style style:name="S" style:family="text"><style:text-properties style:font-name="Serif" style:font-name-asian="MS Mincho" fo:font-size="9pt" style:font-size-asian="14pt" style:font-weight-asian="bold" style:font-style-asian="italic"/></style:style>"##,
        "",
    );
    let (b, bytes) = again(&d);
    assert_same(&d, &b);
    let st = part(&bytes, "styles.xml");
    assert!(st.contains(r#"style:country-asian="JP""#) && st.contains(r#"style:language-asian="ja""#), "{st}");
    assert!(st.contains(r#"style:font-name-asian="Noto Serif CJK JP""#));
}

#[test]
fn a_list_comes_back_with_its_levels_marks_and_indents() {
    let d = built(
        r#"<text:list text:style-name="L1"><text:list-item><text:p>one</text:p><text:p>still one</text:p><text:list><text:list-item><text:p>sub</text:p></text:list-item></text:list></text:list-item><text:list-item><text:p>two</text:p></text:list-item></text:list><text:p>between</text:p><text:list text:style-name="L2"><text:list-item><text:p>bullet</text:p></text:list-item></text:list>"#,
        r##"<text:list-style style:name="L1"><text:list-level-style-number text:level="1" style:num-format="a" style:num-prefix="(" style:num-suffix=")"><style:list-level-properties text:list-level-position-and-space-mode="label-alignment"><style:list-level-label-alignment fo:margin-left="1cm" fo:text-indent="-0.5cm"/></style:list-level-properties></text:list-level-style-number><text:list-level-style-number text:level="2" style:num-format="I" style:num-suffix="."><style:list-level-properties text:list-level-position-and-space-mode="label-alignment"><style:list-level-label-alignment fo:margin-left="2cm" fo:text-indent="-0.5cm"/></style:list-level-properties></text:list-level-style-number></text:list-style><text:list-style style:name="L2"><text:list-level-style-bullet text:level="1" text:bullet-char="●"><style:list-level-properties text:list-level-position-and-space-mode="label-alignment"><style:list-level-label-alignment fo:margin-left="1.5cm" fo:text-indent="-0.5cm"/></style:list-level-properties></text:list-level-style-bullet></text:list-style>"##,
        "",
    );
    let (b, bytes) = again(&d);
    assert_same(&d, &b);
    let c = part(&bytes, "content.xml");
    assert_eq!(c.matches("<text:list ").count() + c.matches("<text:list>").count(), 3);
    assert!(c.contains(r#"style:num-prefix="(""#) && c.contains(r#"style:num-format="a""#));
}

#[test]
fn a_table_comes_back_with_spans_borders_and_row_heights() {
    let d = built(
        r#"<table:table table:style-name="T"><table:table-column table:style-name="C" table:number-columns-repeated="3"/><table:table-header-rows><table:table-row table:style-name="R"><table:table-cell table:number-columns-spanned="2" table:style-name="X"><text:p>wide</text:p></table:table-cell><table:covered-table-cell/><table:table-cell table:number-rows-spanned="2"><text:p>tall</text:p></table:table-cell></table:table-row></table:table-header-rows><table:table-row><table:table-cell><text:p>a</text:p></table:table-cell><table:table-cell><text:p>b</text:p><table:table><table:table-column/><table:table-row><table:table-cell><text:p>inner</text:p></table:table-cell></table:table-row></table:table></table:table-cell><table:covered-table-cell/></table:table-row></table:table>"#,
        r##"<style:style style:name="T" style:family="table"><style:table-properties style:width="12cm" fo:margin-left="1cm"/></style:style><style:style style:name="C" style:family="table-column"><style:table-column-properties style:column-width="4cm"/></style:style><style:style style:name="R" style:family="table-row"><style:table-row-properties style:row-height="1.5cm" style:use-optimal-row-height="false"/></style:style><style:style style:name="X" style:family="table-cell"><style:table-cell-properties fo:border-top="1pt solid #ff0000" fo:border-bottom="none" fo:background-color="#00ff00" style:vertical-align="middle" fo:padding="1mm"/></style:style>"##,
        "",
    );
    let (b, _) = again(&d);
    assert_same(&d, &b);
    let typeset::Block::Table(t) = &b.blocks[0] else { panic!("no table") };
    assert_eq!(t.rows[0][0].col_span, 2);
    assert_eq!(t.rows[0][1].v_merge, typeset::VMerge::Start);
    assert!(t.header_row);
}

#[test]
fn the_page_header_footer_and_notes_come_back() {
    let content = r##"<office:document-content><office:body><office:text><text:p>Text<text:note text:id="ftn1" text:note-class="footnote"><text:note-citation>1</text:note-citation><text:note-body><text:p>The note.</text:p></text:note-body></text:note> more<text:note text:id="ftn2" text:note-class="endnote"><text:note-citation>i</text:note-citation><text:note-body><text:p>An end note.</text:p></text:note-body></text:note></text:p></office:text></office:body></office:document-content>"##;
    let styles = r##"<office:document-styles><office:automatic-styles><style:page-layout style:name="pm1"><style:page-layout-properties fo:page-width="21cm" fo:page-height="29.7cm" fo:margin-top="1cm" fo:margin-bottom="2cm" fo:margin-left="2.5cm" fo:margin-right="3cm" fo:background-color="#ffffcc"/><style:header-style><style:header-footer-properties fo:min-height="0.5cm" fo:margin-bottom="0.3cm"/></style:header-style><style:footer-style><style:header-footer-properties fo:min-height="0.7cm" fo:margin-top="0.2cm"/></style:footer-style></style:page-layout></office:automatic-styles><office:master-styles><style:master-page style:name="Standard" style:page-layout-name="pm1"><style:header><text:p>H<text:page-number/></text:p></style:header><style:footer><text:p>F of <text:page-count/></text:p></style:footer><style:header-first><text:p>First</text:p></style:header-first></style:master-page></office:master-styles></office:document-styles>"##;
    let (d, _) = super::parse(content, styles, "");
    let (b, bytes) = again(&d);
    assert_same(&d, &b);
    assert!(b.title_pg && b.first_header.is_some());
    let pg = b.page.unwrap();
    assert_eq!((pg.w_mm, pg.left_mm, pg.right_mm), (210.0, 25.0, 30.0));
    assert!((pg.top_mm - 15.0).abs() < 0.01 && (pg.bottom_mm - 27.0).abs() < 0.01, "{} {}", pg.top_mm, pg.bottom_mm);
    assert_eq!(b.footnotes.len(), 2);
    assert!(b.footnotes.iter().any(|f| f.endnote));
    let c = part(&bytes, "content.xml");
    assert!(c.contains("text:note-class=\"endnote\"") && c.contains("<text:note-body>"));
}

#[test]
fn the_lists_of_forbidden_characters_go_to_settings_when_they_are_not_libreoffices() {
    let mut d = built("<text:p>x</text:p>", "", "");
    let (_, bytes) = again(&d);
    assert!(!part(&bytes, "settings.xml").contains("ForbiddenCharacters"));
    d.kinsoku_rules.no_start = Some("、。".into());
    d.kinsoku_rules.no_end = Some("（".into());
    let (b, bytes) = again(&d);
    assert!(part(&bytes, "settings.xml").contains("ForbiddenCharacters"));
    assert_eq!(b.kinsoku_rules.no_start.as_deref(), Some("、。"));
    assert_eq!(b.kinsoku_rules.no_end.as_deref(), Some("（"));
}

#[test]
fn a_picture_in_the_line_comes_back_with_its_data_and_size() {
    let mut d = built("<text:p>a</text:p>", "", "");
    let png = std::sync::Arc::new(vec![0x89, b'P', b'N', b'G', 1, 2, 3]);
    if let typeset::Block::Para(p) = &mut d.blocks[0] {
        p.images.push(typeset::InlineImage { bytes: png.clone(), shape: None, w_mm: 30.0, h_mm: 20.0, tex: None, src: None, off: 1, fill: None, parts: Vec::new(), valign: Default::default() });
    }
    let (b, bytes) = again(&d);
    let typeset::Block::Para(p) = &b.blocks[0] else { panic!() };
    assert_eq!(p.images.len(), 1);
    assert_eq!(*p.images[0].bytes, *png);
    assert_eq!((p.images[0].w_mm, p.images[0].h_mm), (30.0, 20.0));
    // The picture is named by its content, so two documents never share a name for different pictures
    let m = part(&bytes, "META-INF/manifest.xml");
    assert!(m.contains("Pictures/") && m.contains(".png"), "{m}");
    assert!(!m.contains("Pictures/image1"), "{m}");
}

#[test]
fn bookmarks_comments_and_ruby_come_back() {
    let content = r##"<office:document-content><office:body><office:text><text:p>A<text:bookmark text:name="point"/>B<text:bookmark-start text:name="range"/>C</text:p><text:p>D<text:bookmark-end text:name="range"/>E<office:annotation><dc:creator>Aki</dc:creator><dc:date>2014-02-18T17:40:26</dc:date><meta:creator-initials>AK</meta:creator-initials><text:p>First line</text:p><text:p>Second line</text:p></office:annotation><text:ruby><text:ruby-base>漢字</text:ruby-base><text:ruby-text>かんじ</text:ruby-text></text:ruby></text:p></office:text></office:body></office:document-content>"##;
    let meta = r##"<office:document-meta><office:meta><dc:title>Title</dc:title><dc:subject>Subj</dc:subject><dc:description>Desc</dc:description><meta:initial-creator>Maker</meta:initial-creator><meta:keyword>one</meta:keyword><meta:keyword>two</meta:keyword></office:meta></office:document-meta>"##;
    let (d, rep) = super::parse(content, "<x/>", meta);
    assert!(rep.notes.is_empty(), "{:?}", rep.notes);
    let (b, bytes) = again(&d);
    assert_same(&d, &b);
    let typeset::Block::Para(p) = &b.blocks[0] else { panic!() };
    assert_eq!(p.bookmarks.iter().filter(|m| m.start).count(), 2);
    let typeset::Block::Para(q) = &b.blocks[1] else { panic!() };
    assert_eq!(q.comments.len(), 1);
    assert_eq!(q.comments[0].text, "First line\nSecond line");
    assert_eq!(q.comments[0].date.as_deref(), Some("2014-02-18T17:40:26"));
    assert_eq!(q.comments[0].initials.as_deref(), Some("AK"));
    assert!(q.runs.iter().any(|r| r.fmt.ruby.as_deref() == Some("かんじ") && r.text == "漢字"));
    assert_eq!((b.props.title.as_str(), b.props.creator.as_str(), b.props.keywords.as_str()), ("Title", "Maker", "one, two"));
    assert_eq!((b.props.subject.as_str(), b.props.description.as_str()), ("Subj", "Desc"));
    let c = part(&bytes, "content.xml");
    assert!(c.contains(r#"<text:bookmark text:name="point"/>"#) && c.contains(r#"<text:bookmark-start text:name="range"/>"#) && c.contains(r#"<text:bookmark-end text:name="range"/>"#));
    assert!(c.contains("<dc:creator>Aki</dc:creator><dc:date>2014-02-18T17:40:26</dc:date><meta:creator-initials>AK</meta:creator-initials><text:p>"), "{c}");
}

#[test]
fn a_comment_date_with_z_is_written_without_it() {
    let mut d = built("<text:p>x</text:p>", "", "");
    if let typeset::Block::Para(p) = &mut d.blocks[0] {
        p.comments.push(typeset::Comment { author: "A".into(), text: "t".into(), date: Some("2024-12-17T10:45:00Z".into()), initials: None, ..Default::default() });
    }
    let (b, bytes) = again(&d);
    assert!(part(&bytes, "content.xml").contains("<dc:date>2024-12-17T10:45:00</dc:date>"));
    let typeset::Block::Para(p) = &b.blocks[0] else { panic!() };
    assert_eq!(p.comments[0].date.as_deref(), Some("2024-12-17T10:45:00"));
}

#[test]
fn a_bookmark_with_one_mark_is_not_written() {
    let mut d = built("<text:p>x</text:p>", "", "");
    if let typeset::Block::Para(p) = &mut d.blocks[0] {
        let [s, _] = typeset::BookmarkMark::pair("alone", 1);
        p.bookmarks.push(s);
    }
    let (_, bytes) = again(&d);
    assert!(!part(&bytes, "content.xml").contains("alone"));
}

#[test]
fn text_autospace_none_comes_back() {
    let d = built(
        r#"<text:p text:style-name="P">日本語abc</text:p>"#,
        r##"<style:style style:name="P" style:family="paragraph"><style:paragraph-properties style:text-autospace="none"/></style:style>"##,
        "",
    );
    let typeset::Block::Para(p) = &d.blocks[0] else { panic!() };
    assert_eq!((p.auto_space_de, p.auto_space_dn), (Some(false), Some(false)));
    let (b, bytes) = again(&d);
    assert_same(&d, &b);
    assert!(part(&bytes, "content.xml").contains(r#"style:text-autospace="none""#));
    assert!(part(&bytes, "styles.xml").contains(r#"style:text-autospace="ideograph-alpha""#));
}

/// The position of a tab stop counts from the left indent of the paragraph in an odt (checked
/// in LibreOffice: indent 2cm and a tab stop at 5cm put the text at 7cm). The model counts from the
/// margin; the odt that is written says so in its settings
#[test]
fn tab_stops_count_from_the_margin_in_the_model_and_the_settings_say_so() {
    let body = r#"<text:p text:style-name="P">A<text:tab/>B</text:p>"#;
    let auto = r##"<style:style style:name="P" style:family="paragraph"><style:paragraph-properties fo:margin-left="2cm"><style:tab-stops><style:tab-stop style:position="5cm"/></style:tab-stops></style:paragraph-properties></style:style>"##;
    let d = built(body, auto, "");
    let typeset::Block::Para(p) = &d.blocks[0] else { panic!() };
    assert_eq!(p.tab_stops[0].twips, 2835 + 1134, "7cm from the margin");
    let (b, bytes) = again(&d);
    assert_same(&d, &b);
    assert!(part(&bytes, "settings.xml").contains(r#"config:name="TabsRelativeToIndent" config:type="boolean">false"#));
    // A file that says tabs count from the margin is read that way
    let content = format!(
        r##"<office:document-content xmlns:office="o" xmlns:text="t" xmlns:style="s" xmlns:fo="f"><office:automatic-styles>{auto}</office:automatic-styles><office:body><office:text>{body}</office:text></office:body></office:document-content>"##
    );
    let settings = r##"<office:document-settings><office:settings><config:config-item-set config:name="ooo:configuration-settings"><config:config-item config:name="TabsRelativeToIndent" config:type="boolean">false</config:config-item></config:config-item-set></office:settings></office:document-settings>"##;
    let (d, _) = super::parse_with_settings(&content, "<x/>", "", settings);
    let typeset::Block::Para(p) = &d.blocks[0] else { panic!() };
    assert_eq!(p.tab_stops[0].twips, 2835);
}

/// LibreOffice 25.2.3.2 adds the space after a paragraph to the space before the next unless
/// `AddParaTableSpacing` is false (2026-11-11)
#[test]
fn the_space_between_paragraphs_adds_up_unless_the_file_says_it_does_not() {
    let content = r##"<office:document-content xmlns:office="o" xmlns:text="t" xmlns:style="s" xmlns:fo="f"><office:body><office:text><text:p>a</text:p></office:text></office:body></office:document-content>"##;
    let setting = |v: &str| {
        format!(
            r##"<office:document-settings><office:settings><config:config-item-set config:name="ooo:configuration-settings"><config:config-item config:name="AddParaTableSpacing" config:type="boolean">{v}</config:config-item></config:config-item-set></office:settings></office:document-settings>"##
        )
    };
    let (none, _) = super::parse_with_settings(content, "<x/>", "", "");
    let (yes, _) = super::parse_with_settings(content, "<x/>", "", &setting("true"));
    let (no, _) = super::parse_with_settings(content, "<x/>", "", &setting("false"));
    // `no_html_auto_space` is the model's name for "the two spaces are added"
    assert!(none.no_html_auto_space && yes.no_html_auto_space);
    assert!(!no.no_html_auto_space);
}

/// LibreOffice 25.2.3.2: the automatic colour of a style replaces the colour of the styles it
/// is based on, and a colour stated in a nearer style replaces the automatic one (2026-11-11)
#[test]
fn the_automatic_colour_of_a_style_stops_the_colour_it_inherits() {
    let styles = r##"<style:style style:name="Red" style:family="paragraph"><style:text-properties fo:color="#ff0000"/></style:style><style:style style:name="Auto" style:family="paragraph" style:parent-style-name="Red"><style:text-properties style:use-window-font-color="true"/></style:style><style:style style:name="Blue" style:family="paragraph" style:parent-style-name="Auto"><style:text-properties fo:color="#0000ff"/></style:style>"##;
    let d = built(r#"<text:p text:style-name="Red">a</text:p><text:p text:style-name="Auto">b</text:p><text:p text:style-name="Blue">c</text:p>"#, "", styles);
    let flat = typeset::theme::flatten_odf(&d);
    let ps = paras_of(&flat);
    let colour = |i: usize| ps[i].runs[0].fmt.color.clone();
    assert_eq!(colour(0).as_deref(), Some("FF0000"));
    assert_eq!(colour(1), None);
    assert_eq!(colour(2).as_deref(), Some("0000FF"));
}

/// LibreOffice 25.2.3.2 drops the space before the first paragraph of a page when
/// `AddParaTableSpacingAtStart` is false (2026-11-11)
#[test]
fn the_space_at_the_top_of_a_page_follows_the_settings() {
    let content = r##"<office:document-content xmlns:office="o" xmlns:text="t" xmlns:style="s" xmlns:fo="f"><office:body><office:text><text:p>a</text:p></office:text></office:body></office:document-content>"##;
    let setting = |v: &str| {
        format!(
            r##"<office:document-settings><office:settings><config:config-item-set config:name="ooo:configuration-settings"><config:config-item config:name="AddParaTableSpacingAtStart" config:type="boolean">{v}</config:config-item></config:config-item-set></office:settings></office:document-settings>"##
        )
    };
    let (none, _) = super::parse_with_settings(content, "<x/>", "", "");
    let (yes, _) = super::parse_with_settings(content, "<x/>", "", &setting("true"));
    let (no, _) = super::parse_with_settings(content, "<x/>", "", &setting("false"));
    assert!(none.space_at_page_start() && yes.space_at_page_start());
    assert!(!no.space_at_page_start());
}

#[test]
fn double_lines_and_the_width_of_each_side_of_a_cell_come_back() {
    let d = built(
        r#"<table:table><table:table-column/><table:table-row><table:table-cell table:style-name="X"><text:p>a</text:p></table:table-cell></table:table-row></table:table>"#,
        r##"<style:style style:name="X" style:family="table-cell"><style:table-cell-properties fo:border="0.039cm double #000000" style:border-line-width="0.002cm 0.035cm 0.002cm" fo:border-left="2pt solid #ff0000" fo:border-right="0.5pt solid #0000ff"/></style:style>"##,
        "",
    );
    let typeset::Block::Table(t) = &d.blocks[0] else { panic!("no table") };
    let b = t.rows[0][0].borders;
    assert_eq!((b.top_lines, b.bottom_lines, b.left_lines, b.right_lines), (2, 2, 1, 1));
    assert!((b.top_pt - 0.039 * 28.3465).abs() < 0.02, "{}", b.top_pt);
    assert_eq!((b.left_pt, b.right_pt), (2.0, 0.5));
    let (back, bytes) = again(&d);
    let typeset::Block::Table(t2) = &back.blocks[0] else { panic!("no table") };
    let c = t2.rows[0][0].borders;
    assert_eq!((c.top_lines, c.left_lines, c.right_lines), (2, 1, 1));
    assert!((c.top_pt - b.top_pt).abs() < 0.02 && (c.left_pt - 2.0).abs() < 0.01 && (c.right_pt - 0.5).abs() < 0.01);
    assert_eq!(c.left_rgb, Some([255, 0, 0]));
    assert!(part(&bytes, "content.xml").contains("style:border-line-width-top="));
}

#[test]
fn a_heading_with_no_style_takes_libreoffices_built_in_heading_and_keeps_it_when_written() {
    // The file defines no "Heading 2": LibreOffice 25.2 uses 16pt bold, 0.353cm above and
    // 0.212cm below (measured; see pool.rs)
    let d = built(r#"<text:h text:outline-level="2">Two</text:h><text:p text:style-name="Title">T</text:p>"#, "", "");
    // (The built-in styles are carried with the file's, and the paragraphs stand on them)
    assert!(d.styles.iter().any(|s| s.id == "Heading_20_2" && s.odf.is_some()));
    let flat = typeset::theme::flatten_odf(&d);
    let typeset::Block::Para(h) = &flat.blocks[0] else { panic!("no paragraph") };
    assert!((h.space_before_pt - 10.0).abs() < 0.05 && (h.space_after_pt - 6.0).abs() < 0.05, "{} {}", h.space_before_pt, h.space_after_pt);
    assert_eq!(h.runs[0].size_pt, Some(16.0));
    assert!(h.runs[0].fmt.bold);
    let typeset::Block::Para(t) = &flat.blocks[1] else { panic!("no paragraph") };
    assert_eq!((t.runs[0].size_pt, t.align), (Some(28.0), typeset::Align::Center));
    let (b, _) = again(&d);
    assert_same(&d, &b);
    // A heading the file does define wins as a whole
    let d = built(r#"<text:h text:outline-level="1">One</text:h>"#, "", r#"<style:style style:name="Heading_20_1" style:family="paragraph"><style:text-properties fo:font-size="30pt"/></style:style>"#);
    let flat = typeset::theme::flatten_odf(&d);
    let typeset::Block::Para(h) = &flat.blocks[0] else { panic!("no paragraph") };
    assert_eq!((h.runs[0].size_pt, h.space_before_pt), (Some(30.0), 0.0));
}

#[test]
fn dates_times_and_input_fields_are_kept_as_fields_and_written_back() {
    let styles = r##"<number:date-style style:name="D1" xmlns:number="n"><number:month number:style="long" number:textual="true"/><number:text> </number:text><number:day/><number:text>, </number:text><number:year number:style="long"/></number:date-style><number:time-style style:name="T1" xmlns:number="n"><number:hours number:style="long"/><number:text>:</number:text><number:minutes number:style="long"/></number:time-style>"##;
    let d = built(
        r##"<text:p>On <text:date style:data-style-name="D1" text:date-value="2025-12-09T10:55:23" text:fixed="true">December 9, 2025</text:date> at <text:time style:data-style-name="T1" text:fixed="true">10:55</text:time>: <text:text-input text:description="Name">Dear X</text:text-input>.</text:p>"##,
        "",
        styles,
    );
    let typeset::Block::Para(p) = &d.blocks[0] else { panic!("no paragraph") };
    let spans = p.field_spans();
    assert_eq!(spans.len(), 3, "{:?}", p.fields);
    assert!(spans[0].instr.contains("DATE") && spans[0].instr.contains("MMMM d, yyyy") && spans[0].locked);
    assert!(spans[1].instr.contains("TIME") && spans[1].instr.contains("HH:mm"));
    assert!(spans[2].instr.contains("FILLIN") && spans[2].instr.contains("Name"));
    assert_eq!(p.text_between(spans[0].from, spans[0].to), "December 9, 2025");
    let (b, bytes) = again(&d);
    let c = part(&bytes, "content.xml");
    assert!(c.contains(r#"text:date-value="2025-12-09T00:00:00" text:fixed="true">December 9, 2025</text:date>"#), "{c}");
    assert!(c.contains("<text:time ") && c.contains(r#"<text:text-input text:description="Name">Dear X</text:text-input>"#));
    assert!(c.contains("<number:date-style") && c.contains("<number:time-style"));
    let typeset::Block::Para(q) = &b.blocks[0] else { panic!("no paragraph") };
    assert_eq!(q.field_spans().len(), 3);
    assert_same(&d, &b);
}

#[test]
fn a_date_that_is_not_fixed_shows_now_as_libreoffice_does() {
    let styles = r##"<number:date-style style:name="D1" xmlns:number="n"><number:year number:style="long"/><number:text>-</number:text><number:month number:style="long"/><number:text>-</number:text><number:day number:style="long"/></number:date-style>"##;
    let d = built(r##"<text:p><text:date style:data-style-name="D1" text:date-value="2001-02-03T00:00:00" text:fixed="false">2001-02-03</text:date></text:p>"##, "", styles);
    let typeset::Block::Para(p) = &d.blocks[0] else { panic!("no paragraph") };
    let now = typeset::FieldTime::now();
    let shown: String = p.runs.iter().map(|r| r.text.as_str()).collect();
    assert_eq!(shown, format!("{:04}-{:02}-{:02}", now.year, now.month, now.day));
    assert!(!p.field_spans()[0].locked);
}

#[test]
fn master_pages_are_sections_with_their_own_page_header_and_footer_and_come_back() {
    let content = r##"<office:document-content><office:automatic-styles><style:style style:name="P1" style:family="paragraph" style:master-page-name="One"/><style:style style:name="P2" style:family="paragraph" style:master-page-name="Two"><style:paragraph-properties style:page-number="5"/></style:style></office:automatic-styles><office:body><office:text><text:p text:style-name="P1">A</text:p><text:p>B</text:p><text:p text:style-name="P2">C</text:p><text:p>D</text:p></office:text></office:body></office:document-content>"##;
    let styles = r##"<office:document-styles><office:automatic-styles><style:page-layout style:name="pm1"><style:page-layout-properties fo:page-width="21cm" fo:page-height="29.7cm" fo:margin-top="2cm" fo:margin-bottom="2cm" fo:margin-left="2cm" fo:margin-right="2cm"/></style:page-layout><style:page-layout style:name="pm2"><style:page-layout-properties fo:page-width="29.7cm" fo:page-height="21cm" fo:margin-top="1cm" fo:margin-bottom="1cm" fo:margin-left="3cm" fo:margin-right="3cm"/></style:page-layout></office:automatic-styles><office:master-styles><style:master-page style:name="One" style:page-layout-name="pm1"><style:header><text:p>Head one</text:p></style:header></style:master-page><style:master-page style:name="Two" style:page-layout-name="pm2"><style:footer><text:p>Foot two</text:p></style:footer></style:master-page></office:master-styles></office:document-styles>"##;
    let (d, _) = super::parse(content, styles, "");
    // The paragraph before the second master page ends the first section
    let typeset::Block::Para(b) = &d.blocks[1] else { panic!("no paragraph") };
    let sb = b.sect.as_ref().expect("the first section ends at B");
    assert_eq!((sb.page.w_mm, sb.page.left_mm), (210.0, 20.0));
    assert!(!sb.continuous);
    let hf = d.sect_hf.get(&1).expect("the header of the first section");
    assert_eq!(hf.header.paragraphs.len(), 1);
    assert!(hf.footer.paragraphs.is_empty());
    let pg = d.page.expect("page");
    assert_eq!((pg.w_mm, pg.h_mm, pg.left_mm), (297.0, 210.0, 30.0));
    assert!(d.header.paragraphs.is_empty() && d.footer.paragraphs.len() == 1);
    assert_eq!(d.page_start, Some(5));
    let (back, bytes) = again(&d);
    let typeset::Block::Para(b2) = &back.blocks[1] else { panic!("no paragraph") };
    assert_eq!(b2.sect.as_ref().map(|s| (s.page.w_mm, s.page.left_mm)), Some((210.0, 20.0)));
    assert_eq!(back.sect_hf.get(&1).map(|h| h.header.paragraphs.len()), Some(1));
    assert_eq!(back.page.map(|p| (p.w_mm, p.left_mm)), Some((297.0, 30.0)));
    assert_eq!(back.page_start, Some(5));
    assert!(back.header.paragraphs.is_empty() && back.footer.paragraphs.len() == 1);
    let c = part(&bytes, "content.xml");
    assert!(c.contains(r#"style:master-page-name="Converted1""#) && c.contains(r#"style:page-number="5""#));
    let st = part(&bytes, "styles.xml");
    assert!(st.contains(r#"<style:master-page style:name="Standard""#) && st.contains(r#"<style:master-page style:name="Converted1""#));
    assert_same(&d, &back);
}

/// A heading inside a list starts its master page like one outside
#[test]
fn a_heading_in_a_list_starts_its_master_page() {
    let content = r##"<office:document-content><office:automatic-styles><style:style style:name="H" style:family="paragraph" style:master-page-name="Two"/></office:automatic-styles><office:body><office:text><text:p>A</text:p><text:list><text:list-item><text:h text:style-name="H" text:outline-level="1">B</text:h></text:list-item></text:list></office:text></office:body></office:document-content>"##;
    let styles = r##"<office:document-styles><office:automatic-styles><style:page-layout style:name="pm1"><style:page-layout-properties fo:page-width="21cm" fo:page-height="29.7cm"/></style:page-layout><style:page-layout style:name="pm2"><style:page-layout-properties fo:page-width="29.7cm" fo:page-height="21cm"/></style:page-layout></office:automatic-styles><office:master-styles><style:master-page style:name="Standard" style:page-layout-name="pm1"/><style:master-page style:name="Two" style:page-layout-name="pm2"/></office:master-styles></office:document-styles>"##;
    let (d, _) = super::parse(content, styles, "");
    let typeset::Block::Para(a) = &d.blocks[0] else { panic!("no paragraph") };
    assert_eq!(a.sect.as_ref().map(|s| s.page.w_mm), Some(210.0));
    assert_eq!(d.page.map(|p| p.w_mm), Some(297.0));
    let (back, _) = again(&d);
    let typeset::Block::Para(a) = &back.blocks[0] else { panic!("no paragraph") };
    assert_eq!((a.sect.as_ref().map(|s| s.page.w_mm), back.page.map(|p| p.w_mm)), (Some(210.0), Some(297.0)));
}

#[test]
fn the_empty_paragraph_that_ends_a_section_after_a_table_is_not_written() {
    // The file has a table and then the paragraph that starts the next master page. The model
    // needs a paragraph to end the first section, so the reader puts an empty one in; the writer
    // leaves it out, and the file keeps the blocks it had
    let content = r##"<office:document-content><office:automatic-styles><style:style style:name="P2" style:family="paragraph" style:master-page-name="Two"/></office:automatic-styles><office:body><office:text><table:table table:name="T"><table:table-column/><table:table-row><table:table-cell><text:p>cell</text:p></table:table-cell></table:table-row></table:table><text:p text:style-name="P2">C</text:p></office:text></office:body></office:document-content>"##;
    let styles = r##"<office:document-styles><office:automatic-styles><style:page-layout style:name="pm1"><style:page-layout-properties fo:page-width="21cm" fo:page-height="29.7cm" fo:margin-top="2cm" fo:margin-bottom="2cm" fo:margin-left="2cm" fo:margin-right="2cm"/></style:page-layout></office:automatic-styles><office:master-styles><style:master-page style:name="One" style:page-layout-name="pm1"/><style:master-page style:name="Two" style:page-layout-name="pm1"/></office:master-styles></office:document-styles>"##;
    let (d, _) = super::parse(content, styles, "");
    assert_eq!(d.blocks.len(), 3, "table, the paragraph that ends the section, C");
    let (back, bytes) = again(&d);
    assert_eq!(back.blocks.len(), 3);
    let c = part(&bytes, "content.xml");
    assert_eq!(c.matches("<text:p ").count(), 2, "{c}");
    assert!(c.contains(r#"master-page-name="Converted1""#));
}

#[test]
fn variables_show_their_value_in_a_header_and_are_written_back_as_fields() {
    // The header has a variable-get with nothing in it (LibreOffice works the value out from the
    // variable that the text sets with a setting that shows nothing); a user field has its value
    // in its declaration
    let styles = r##"<office:document-styles><office:automatic-styles><number:date-style style:name="N1" xmlns:number="n"><number:day/><number:text>/</number:text><number:month/><number:text>/</number:text><number:year number:style="long"/></number:date-style><style:page-layout style:name="pm1"><style:page-layout-properties fo:page-width="21cm" fo:page-height="29.7cm" fo:margin-top="2cm" fo:margin-bottom="2cm" fo:margin-left="2cm" fo:margin-right="2cm"/></style:page-layout></office:automatic-styles><office:master-styles><style:master-page style:name="Standard" style:page-layout-name="pm1"><style:header><text:p><text:variable-get style:data-style-name="N1" office:value-type="date" text:name="Rdate"/> / <text:variable-get office:value-type="string" text:name="Grp"/> / <text:user-field-get text:name="Who"/></text:p></style:header></style:master-page></office:master-styles></office:document-styles>"##;
    let content = r##"<office:document-content><office:body><office:text><text:variable-decls><text:variable-decl office:value-type="date" text:name="Rdate"/><text:variable-decl office:value-type="string" text:name="Grp"/></text:variable-decls><text:user-field-decls><text:user-field-decl office:value-type="string" office:string-value="Yamada" text:name="Who"/></text:user-field-decls><text:p>body<text:variable-set office:date-value="2016-10-05T00:00:00.0Z" office:value-type="date" text:name="Rdate" text:formula="ooow:Date(2016;10;05)" text:display="none"/><text:variable-set office:string-value="2014-01" office:value-type="string" text:name="Grp" text:display="none"/></text:p><text:p>later<text:variable-set office:string-value="2014-02" office:value-type="string" text:name="Grp" text:display="none"/> then <text:variable-get office:value-type="string" text:name="Grp"/></text:p></office:text></office:body></office:document-content>"##;
    let (d, _) = super::parse(content, styles, "");
    let shown = |p: &typeset::Paragraph| p.runs.iter().map(|r| r.text.as_str()).collect::<String>();
    // The header shows the first value of the variable; the text shows the value at its place
    assert_eq!(shown(&d.header.paragraphs[0]), "5/10/2016 / 2014-01 / Yamada");
    let typeset::Block::Para(second) = &d.blocks[1] else { panic!("no paragraph") };
    assert_eq!(shown(second), "later then 2014-02");
    let (back, bytes) = again(&d);
    assert_eq!(shown(&back.header.paragraphs[0]), "5/10/2016 / 2014-01 / Yamada");
    let typeset::Block::Para(second) = &back.blocks[1] else { panic!("no paragraph") };
    assert_eq!(shown(second), "later then 2014-02");
    let c = part(&bytes, "content.xml");
    assert!(c.contains(r#"<text:variable-decl office:value-type="date" text:name="Rdate"/>"#), "{c}");
    assert!(c.contains(r#"<text:user-field-decl office:value-type="string" office:string-value="Yamada" text:name="Who"/>"#), "{c}");
    assert!(c.contains(r#"office:date-value="2016-10-05T00:00:00.0Z""#) || c.contains(r#"office:date-value="2016-10-05T00:00:00""#), "{c}");
    assert!(c.contains(r#"text:formula="ooow:Date(2016;10;05)""#) && c.contains(r#"text:display="none""#), "{c}");
    let st = part(&bytes, "styles.xml");
    assert!(st.contains("<text:variable-get") && st.contains("<text:user-field-get"), "{st}");
    assert!(st.contains(r#"style:data-style-name="N"#), "{st}");
}

#[test]
fn a_page_break_before_a_table_goes_through_an_odt() {
    // A table whose style breaks the page (`fo:break-before`), or that names a master page again
    // (LibreOffice starts a page), has an empty paragraph with the break in front of it in the
    // model; the file has the break on the table and no such paragraph
    let auto = r#"<style:style style:name="TB" style:family="table"><style:table-properties fo:break-before="page"/></style:style><style:style style:name="TM" style:family="table" style:master-page-name="Standard"/>"#;
    let table = |style: &str| format!(r#"<table:table table:style-name="{style}"><table:table-column/><table:table-row><table:table-cell><text:p>cell</text:p></table:table-cell></table:table-row></table:table>"#);
    let body = format!("{}{}{}", table(""), table("TB"), table("TM"));
    let styles = r##"<office:document-styles><office:automatic-styles><style:page-layout style:name="pm1"><style:page-layout-properties fo:page-width="21cm" fo:page-height="29.7cm" fo:margin-top="2cm" fo:margin-bottom="2cm" fo:margin-left="2cm" fo:margin-right="2cm"/></style:page-layout></office:automatic-styles><office:master-styles><style:master-page style:name="Standard" style:page-layout-name="pm1"/></office:master-styles></office:document-styles>"##;
    let content = format!(r##"<office:document-content><office:automatic-styles>{auto}</office:automatic-styles><office:body><office:text>{body}</office:text></office:body></office:document-content>"##);
    let (d, _) = super::parse(&content, styles, "");
    let kinds: Vec<&str> = d.blocks.iter().map(|b| match b { typeset::Block::Table(_) => "table", typeset::Block::Para(p) if p.page_break_before => "break", _ => "para" }).collect();
    assert_eq!(kinds, ["table", "break", "table", "break", "table"]);
    let (back, bytes) = again(&d);
    let c = part(&bytes, "content.xml");
    assert_eq!(c.matches("<text:p ").count(), 3, "only the cells' paragraphs: {c}");
    // (the two tables share the one style that has the break)
    assert_eq!(c.matches(r#"fo:break-before="page""#).count(), 1, "{c}");
    assert_eq!(c.matches(r#"table:style-name="Tbl2""#).count(), 2, "{c}");
    assert_eq!(back.blocks.len(), 5);
}

#[test]
fn hidden_sections_are_not_shown_and_are_written_back_where_they_were() {
    // LibreOffice 25.2 hides display="none" and a condition that is true or that it cannot
    // work out; a condition that is false with the variables the file declares shows it
    let d = built(
        r#"<text:user-field-decls><text:user-field-decl office:value-type="string" office:string-value="No" text:name="Hide"/></text:user-field-decls><text:p>before</text:p><text:section text:name="S1" text:display="none"><text:p>hidden one</text:p></text:section><text:p>middle</text:p><text:section text:name="S2" text:display="condition" text:condition="ooow:Hide==&quot;Yes&quot;"><text:p>shown two</text:p></text:section><text:section text:name="S3" text:display="condition" text:condition="ooow:Hide==&quot;No&quot;"><text:p>hidden three</text:p></text:section><text:p>after</text:p>"#,
        "",
        "",
    );
    let shown: Vec<String> = d.blocks.iter().filter_map(|b| if let typeset::Block::Para(p) = b { Some(p.runs.iter().map(|r| r.text.as_str()).collect::<String>()) } else { None }).collect();
    assert_eq!(shown, ["before", "middle", "shown two", "after"]);
    assert_eq!(d.hidden_sections.len(), 2);
    assert_eq!((d.hidden_sections[0].at, d.hidden_sections[0].name.as_str()), (1, "S1"));
    assert_eq!(d.hidden_sections[1].at, 3);
    let (back, bytes) = again(&d);
    assert_eq!(back.hidden_sections.len(), 2);
    assert_eq!((back.hidden_sections[0].at, back.hidden_sections[1].at), (1, 3));
    assert_eq!(back.hidden_sections[1].condition, "ooow:Hide==\"No\"");
    let c = part(&bytes, "content.xml");
    assert!(c.contains(r#"text:display="none""#) && c.contains("hidden three"));
    assert_same(&d, &back);
}

#[test]
fn equal_columns_of_the_page_come_back_and_unequal_ones_are_reported() {
    let content = r##"<office:document-content><office:body><office:text><text:p>x</text:p></office:text></office:body></office:document-content>"##;
    let styles = |cols: &str| format!(r##"<office:document-styles><office:automatic-styles><style:page-layout style:name="pm1"><style:page-layout-properties fo:page-width="21cm" fo:page-height="29.7cm" fo:margin-top="2cm" fo:margin-bottom="2cm" fo:margin-left="2cm" fo:margin-right="2cm">{cols}</style:page-layout-properties></style:page-layout></office:automatic-styles><office:master-styles><style:master-page style:name="Standard" style:page-layout-name="pm1"/></office:master-styles></office:document-styles>"##);
    let (d, rep) = super::parse(content, &styles(r#"<style:columns fo:column-count="2" fo:column-gap="1cm"><style:column style:rel-width="5000*"/><style:column style:rel-width="5000*"/></style:columns>"#), "");
    assert_eq!(d.page.unwrap().columns, 2);
    assert!(rep.notes.iter().all(|n| !n.contains("columns")));
    let (back, bytes) = again(&d);
    assert_eq!(back.page.unwrap().columns, 2);
    assert!(part(&bytes, "styles.xml").contains(r#"fo:column-count="2""#));
    let (d, rep) = super::parse(content, &styles(r#"<style:columns fo:column-count="2"><style:column style:rel-width="3345*"/><style:column style:rel-width="6293*"/></style:columns>"#), "");
    assert_eq!(d.page.unwrap().columns, 1);
    assert!(rep.notes.iter().any(|n| n.contains("columns of different widths")));
}

#[test]
fn the_writing_mode_of_a_paragraph_comes_back() {
    let d = built(
        r#"<text:p text:style-name="R">right to left</text:p><text:p text:style-name="V">down</text:p><text:p>plain</text:p>"#,
        r##"<style:style style:name="R" style:family="paragraph"><style:paragraph-properties style:writing-mode="rl-tb"/></style:style><style:style style:name="V" style:family="paragraph"><style:paragraph-properties style:writing-mode="tb-rl"/></style:style>"##,
        "",
    );
    let flags = |d: &Document, i: usize| match &d.blocks[i] {
        typeset::Block::Para(p) => (p.flags.bidi, p.flags.text_dir),
        _ => panic!("no paragraph"),
    };
    assert_eq!(flags(&d, 0), (Some(true), None));
    assert_eq!(flags(&d, 1), (None, Some(typeset::TextDir::TbRl)));
    assert_eq!(flags(&d, 2), (None, None));
    let (b, _) = again(&d);
    assert_eq!((flags(&b, 0), flags(&b, 1), flags(&b, 2)), (flags(&d, 0), flags(&d, 1), flags(&d, 2)));
}

/// An odt with its own `styles.xml` (and settings)
fn from_parts(body: &str, auto: &str, styles: &str, settings: &str) -> Document {
    let content = format!(
        r##"<office:document-content xmlns:office="o" xmlns:text="t" xmlns:style="s" xmlns:fo="f" xmlns:table="tb" xmlns:draw="d" xmlns:svg="sv" xmlns:loext="l" xmlns:xlink="x"><office:automatic-styles>{auto}</office:automatic-styles><office:body><office:text>{body}</office:text></office:body></office:document-content>"##
    );
    super::parse_with_settings(&content, &format!("<office:document-styles>{styles}</office:document-styles>"), "", settings).0
}

#[test]
fn the_compatibility_settings_of_the_file_are_written_back_as_they_were() {
    let settings = r##"<office:document-settings><office:settings><config:config-item-set config:name="ooo:configuration-settings"><config:config-item config:name="AddParaTableSpacing" config:type="boolean">false</config:config-item><config:config-item config:name="PrinterIndependentLayout" config:type="string">high-resolution</config:config-item><config:config-item config:name="PrinterName" config:type="string">Some_Printer</config:config-item><config:config-item config:name="TabsRelativeToIndent" config:type="boolean">true</config:config-item></config:config-item-set></office:settings></office:document-settings>"##;
    let d = from_parts("<text:p>x</text:p>", "", "", settings);
    // The printer is not a layout setting, and the tab setting is the writer's own
    let names: Vec<&str> = d.odf_compat.as_ref().expect("settings").iter().map(|i| i.0.as_str()).collect();
    assert_eq!(names, ["AddParaTableSpacing", "PrinterIndependentLayout"]);
    let (b, bytes) = again(&d);
    assert_eq!(b.odf_compat, d.odf_compat);
    let s = part(&bytes, "settings.xml");
    assert!(s.contains(r#"config:name="AddParaTableSpacing" config:type="boolean">false<"#), "{s}");
    // One the file does not have stays missing: LibreOffice then takes its old default
    assert!(!s.contains("AddExternalLeading") && !s.contains("Some_Printer"), "{s}");
    assert!(s.contains(r#"config:name="TabsRelativeToIndent" config:type="boolean">false<"#));
    // A document with no settings gets those of a new LibreOffice document
    let (b, bytes) = again(&from_parts("<text:p>x</text:p>", "", "", ""));
    assert_eq!(b.odf_compat.as_ref().map(|c| c.iter().any(|i| i.0 == "AddExternalLeading")), Some(true));
    assert!(part(&bytes, "settings.xml").contains("AddExternalLeading"));
}

#[test]
fn an_empty_paragraph_keeps_the_size_of_its_mark_and_the_style_says_it_too() {
    let styles = r##"<office:styles><style:default-style style:family="paragraph"><style:text-properties fo:font-size="12pt" style:font-name="Serif"/></style:default-style><style:style style:name="Standard" style:family="paragraph"><style:text-properties fo:font-size="18pt"/></style:style></office:styles>"##;
    let d = from_parts(
        r#"<text:p text:style-name="Standard" loext:marker-style-name="M"/><text:p text:style-name="Standard"/>"#,
        r##"<style:style style:name="M" style:family="text"><style:text-properties fo:font-size="5pt" style:font-size-asian="5pt"/></style:style>"##,
        styles,
        "",
    );
    let size = |d: &Document, i: usize| match &typeset::theme::compose(d, &typeset::theme::default_theme()).blocks[i] {
        typeset::Block::Para(p) => p.runs.first().and_then(|r| r.size_pt),
        _ => None,
    };
    // The mark gives the size; with no mark of its own the paragraph style does (the paragraph
    // holds nothing of it: the style is put under it)
    assert_eq!((size(&d, 0), size(&d, 1)), (Some(5.0), Some(18.0)));
    assert!(matches!(&d.blocks[1], typeset::Block::Para(p) if p.runs[0].size_pt.is_none()));
    let (b, bytes) = again(&d);
    assert_eq!((size(&b, 0), size(&b, 1)), (Some(5.0), Some(18.0)));
    let c = part(&bytes, "content.xml");
    assert_eq!(c.matches("loext:marker-style-name=").count(), 1, "the paragraph with no mark gets none: {c}");
    // LibreOffice takes the height of the empty line from the paragraph's own properties:
    // the style of the paragraph has the size as well
    assert!(c.contains(r#"<style:text-properties fo:font-size="5pt""#) && c.matches(r#"fo:font-size="5pt""#).count() >= 2, "{c}");
}

#[test]
fn the_declaration_of_a_face_its_language_and_kerning_come_back() {
    let styles = r##"<office:font-face-decls><style:font-face style:name="Gothic" svg:font-family="'Gothic'" style:font-family-generic="roman" style:font-pitch="variable"/><style:font-face style:name="Gothic1" svg:font-family="'Gothic'" style:font-family-generic="system" style:font-pitch="variable"/></office:font-face-decls><office:styles><style:default-style style:family="paragraph"><style:text-properties fo:font-size="12pt" style:font-name="Gothic" style:font-name-asian="Gothic1" style:letter-kerning="true" fo:language="en" fo:country="US"/></style:default-style></office:styles>"##;
    let d = from_parts(
        r#"<text:p><text:span text:style-name="J">Tony</text:span> 日本語</text:p>"#,
        r##"<style:style style:name="J" style:family="text"><style:text-properties fo:language="ja" fo:country="JP" fo:font-size="9pt"/></style:style>"##,
        styles,
        "",
    );
    assert_eq!(d.kern, Some(0.0));
    let typeset::Block::Para(p) = &d.blocks[0] else { panic!("no paragraph") };
    assert_eq!(p.runs[0].fmt.lang.as_deref(), Some("ja-JP"));
    assert_eq!(p.runs[1].fmt.lang, None);
    let (b, bytes) = again(&d);
    let typeset::Block::Para(q) = &b.blocks[0] else { panic!("no paragraph") };
    assert_eq!(q.runs[0].fmt.lang.as_deref(), Some("ja-JP"));
    let c = part(&bytes, "content.xml");
    assert!(c.contains(r#"fo:language="ja" fo:country="JP""#), "{c}");
    let s = part(&bytes, "styles.xml");
    // Each slot has the declaration the file gave it, the East Asian one under the name with a 1
    assert!(s.contains(r#"style:name="Gothic" svg:font-family="Gothic" style:font-family-generic="roman" style:font-pitch="variable""#), "{s}");
    assert!(s.contains(r#"style:name="Gothic1" svg:font-family="Gothic" style:font-family-generic="system""#), "{s}");
    assert!(s.contains(r#"style:font-name-asian="Gothic1""#) && s.contains(r#"style:letter-kerning="true""#), "{s}");
    // No kerning in the file, none written
    let d = from_parts("<text:p>x</text:p>", "", r#"<office:styles><style:default-style style:family="paragraph"><style:text-properties fo:font-size="12pt" style:letter-kerning="false"/></style:default-style></office:styles>"#, "");
    assert_eq!(d.kern, None);
    assert!(part(&again(&d).1, "styles.xml").contains(r#"style:letter-kerning="false""#));
}

#[test]
fn a_declaration_with_a_pitch_or_no_family_type_is_kept_and_written_back_as_it_was() {
    // LibreOffice picks the stand-in for a face that is missing by the pitch (fixed gives a
    // monospace face) and takes a sans-serif face for a declaration that names no family type,
    // so the layout needs those declarations as well. The East Asian slot has one of its own
    let styles = r##"<office:font-face-decls><style:font-face style:name="Zzyzx" svg:font-family="Zzyzx" style:font-pitch="fixed"/><style:font-face style:name="Plain" svg:font-family="Plain"/><style:font-face style:name="Mincho" svg:font-family="Mincho" style:font-family-generic="roman" style:font-pitch="variable"/></office:font-face-decls><office:styles><style:default-style style:family="paragraph"><style:text-properties fo:font-size="12pt" style:font-name="Zzyzx" style:font-name-asian="Mincho"/></style:default-style></office:styles>"##;
    let d = from_parts(
        r#"<text:p>abc <text:span text:style-name="P">def</text:span></text:p>"#,
        r##"<style:style style:name="P" style:family="text"><style:text-properties style:font-name="Plain"/></style:style>"##,
        styles,
        "",
    );
    let find = |n: &str, asian: bool| d.odf_fonts.iter().find(|f| f.family == n && f.asian == asian).map(|f| (f.generic.as_str(), f.pitch.as_str()));
    assert_eq!(find("Zzyzx", false), Some(("", "fixed")));
    assert_eq!(find("Plain", false), Some(("", "")));
    assert_eq!(find("Mincho", true), Some(("roman", "variable")));
    // The face of the run is the name the file gave, not a stand-in
    let typeset::Block::Para(p) = &d.blocks[0] else { panic!("no paragraph") };
    assert_eq!(p.runs.last().and_then(|r| r.font.as_deref()), Some("Plain"));
    let (_, bytes) = again(&d);
    let s = part(&bytes, "styles.xml");
    assert!(s.contains(r#"style:name="Mincho" svg:font-family="Mincho" style:font-family-generic="roman""#), "{s}");
    assert!(!s.contains("DejaVu") && !s.contains("Noto"), "a stand-in was saved: {s}");
}

#[test]
fn a_table_keeps_its_relative_width_and_its_place_at_the_right() {
    let d = from_parts(
        r#"<table:table table:style-name="T1"><table:table-column table:style-name="C"/><table:table-row><table:table-cell><text:p>a</text:p></table:table-cell></table:table-row></table:table><text:p>b</text:p><table:table table:style-name="T2"><table:table-column table:style-name="C"/><table:table-row><table:table-cell><text:p>c</text:p></table:table-cell></table:table-row></table:table>"#,
        r##"<style:style style:name="T1" style:family="table"><style:table-properties style:width="15cm" style:rel-width="100%" table:align="left" fo:margin-left="-0.5cm"/></style:style><style:style style:name="T2" style:family="table"><style:table-properties style:width="6cm" table:align="right"/></style:style><style:style style:name="C" style:family="table-column"><style:table-column-properties style:column-width="5cm"/></style:style>"##,
        "",
        "",
    );
    let typeset::Block::Table(t1) = &d.blocks[0] else { panic!("no table") };
    let typeset::Block::Table(t2) = &d.blocks[2] else { panic!("no table") };
    assert_eq!((t1.rel_width_pct, t1.width_pct), (Some(100.0), None));
    assert_eq!(t2.align, Some(typeset::Align::Right));
    let (b, bytes) = again(&d);
    let c = part(&bytes, "content.xml");
    assert!(c.contains(r#"style:rel-width="100%""#) && c.contains(r#"table:align="right""#), "{c}");
    let typeset::Block::Table(u) = &b.blocks[0] else { panic!("no table") };
    assert_eq!(u.rel_width_pct, Some(100.0));
}

#[test]
fn a_frame_with_an_svg_and_a_png_is_one_picture_and_the_png_is_shown() {
    let content = r##"<office:document-content xmlns:office="o" xmlns:text="t" xmlns:draw="d" xmlns:xlink="x"><office:body><office:text><text:p><draw:frame text:anchor-type="as-char" svg:width="2cm" svg:height="1cm"><draw:image xlink:href="Pictures/a.svg"/><draw:image xlink:href="Pictures/a.png"/></draw:frame></text:p></office:text></office:body></office:document-content>"##;
    let mut media = std::collections::BTreeMap::new();
    media.insert("Pictures/a.svg".to_string(), std::sync::Arc::new(b"<svg/>".to_vec()));
    media.insert("Pictures/a.png".to_string(), std::sync::Arc::new(b"png".to_vec()));
    let (d, _) = super::parse_with(content, "<office:document-styles/>", "", "", media);
    let typeset::Block::Para(p) = &d.blocks[0] else { panic!("no paragraph") };
    assert_eq!(p.images.len(), 1);
    assert_eq!(p.images[0].bytes.as_slice(), b"png");
}

#[test]
fn a_picture_anchored_as_a_character_reads_its_vertical_position() {
    // LibreOffice 25.2: `middle` to the baseline centres the picture on it, `top` to the line
    // puts its top at the top of the line, `from-top` is an offset from the baseline
    let body = |pos: &str, rel: &str, y: &str| {
        let auto = format!(r##"<style:style style:name="fr" style:family="graphic"><style:graphic-properties style:vertical-pos="{pos}" style:vertical-rel="{rel}"/></style:style>"##);
        let content = format!(r##"<office:document-content xmlns:office="o" xmlns:text="t" xmlns:draw="d" xmlns:xlink="x" xmlns:style="s" xmlns:svg="v"><office:automatic-styles>{auto}</office:automatic-styles><office:body><office:text><text:p>ab<draw:frame draw:style-name="fr" text:anchor-type="as-char" svg:width="2cm" svg:height="1cm"{y}><draw:image xlink:href="Pictures/a.png"/></draw:frame></text:p></office:text></office:body></office:document-content>"##);
        let mut media = std::collections::BTreeMap::new();
        media.insert("Pictures/a.png".to_string(), std::sync::Arc::new(b"png".to_vec()));
        let (d, _) = super::parse_with(&content, "<office:document-styles/>", "", "", media);
        let typeset::Block::Para(p) = &d.blocks[0] else { panic!("no paragraph") };
        p.images[0].valign
    };
    use typeset::ImgVAlign as V;
    assert_eq!(body("top", "baseline", ""), V::Baseline);
    assert_eq!(body("middle", "baseline", ""), V::BaselineMiddle);
    assert_eq!(body("bottom", "char", ""), V::BaselineBottom);
    assert_eq!(body("top", "line", ""), V::LineTop);
    assert_eq!(body("middle", "line", ""), V::LineMiddle);
    assert_eq!(body("bottom", "line", ""), V::LineBottom);
    assert_eq!(body("from-top", "baseline", r#" svg:y="-6mm""#), V::FromBaseline(-6.0));
}

#[test]
fn the_vertical_position_of_a_picture_in_the_line_is_written_back() {
    let mut d = built("<text:p>ab</text:p>", "", "");
    let typeset::Block::Para(p) = &mut d.blocks[0] else { panic!("no paragraph") };
    p.images.push(typeset::InlineImage {
        bytes: std::sync::Arc::new(b"png".to_vec()), shape: None, w_mm: 20.0, h_mm: 10.0, tex: None, src: None,
        off: 1, fill: None, parts: Vec::new(), valign: typeset::ImgVAlign::LineMiddle,
    });
    let (b, bytes) = again(&d);
    let content = part(&bytes, "content.xml");
    assert!(content.contains(r#"style:vertical-pos="middle" style:vertical-rel="line""#), "{content}");
    let typeset::Block::Para(p) = &b.blocks[0] else { panic!("no paragraph") };
    assert_eq!(p.images[0].valign, typeset::ImgVAlign::LineMiddle);
}

#[test]
fn the_indents_of_a_list_in_the_old_mode_win_over_the_margin_of_the_paragraph() {
    let d = from_parts(
        r#"<text:list text:style-name="L"><text:list-item><text:p text:style-name="P">item</text:p></text:list-item></text:list>"#,
        r##"<style:style style:name="P" style:family="paragraph"><style:paragraph-properties fo:margin-left="0cm" fo:text-indent="0cm"/></style:style>"##,
        r##"<office:styles><text:list-style style:name="L"><text:list-level-style-bullet text:level="1" text:bullet-char="o"><style:list-level-properties text:space-before="1.69cm" text:min-label-width="0.5cm"/></text:list-level-style-bullet></text:list-style></office:styles>"##,
        "",
    );
    let typeset::Block::Para(p) = &d.blocks[0] else { panic!("no paragraph") };
    // 1.69cm + 0.5cm to the text, and the label starts 0.5cm before it
    assert!((p.left_twips - 1242).abs() <= 2 && (p.first_line_twips + 283).abs() <= 2, "{} {}", p.left_twips, p.first_line_twips);
}

#[test]
fn a_heading_style_says_it_has_no_list_style() {
    // Without `style:list-style-name=""`, LibreOffice numbers the heading with the outline and
    // indents it (every heading of a Word template came out 2cm to the right). A document that
    // did not come from an odt gets the fixed set of named styles
    let mut d = built("<text:h text:outline-level=\"1\">T</text:h>", "", "");
    d.odf_source = false;
    let (_, bytes) = again(&d);
    let s = part(&bytes, "styles.xml");
    assert!(s.contains(r#"style:default-outline-level="1" style:list-style-name="""#), "{s}");
}

#[test]
fn the_built_in_styles_an_odt_does_not_define_are_defined_from_the_built_in_ones_when_used() {
    // LibreOffice does not look up a style that the file names and does not define (a heading
    // under it came out in the size of the body), so the copy defines the built-in styles its
    // paragraphs stand on (with the values of `pool.rs`), and no others
    let d = built("<text:h text:outline-level=\"1\">T</text:h><text:p>x</text:p>", "", "");
    let (_, bytes) = again(&d);
    let s = part(&bytes, "styles.xml");
    assert!(s.contains(r#"style:name="Heading_20_1" style:display-name="Heading 1""#) && s.contains(r#"style:name="Heading" style:family="paragraph""#), "{s}");
    // (Text body follows the headings; LibreOffice drops a "next" style that is not defined)
    assert!(!s.contains(r#"style:name="Title""#) && s.contains(r#"style:name="Text_20_body""#), "{s}");
    let c = part(&bytes, "content.xml");
    assert!(c.contains(r#"<text:h text:style-name="Heading_20_1""#), "{c}");
}

/// An empty span gives an empty paragraph its height, so its size is read and written: the inner
/// one of nested spans, the last one of several, none without a style
#[test]
fn an_empty_span_of_an_empty_paragraph_is_kept() {
    let t = |n: &str, pt: u32| format!(r#"<style:style style:name="{n}" style:family="text"><style:text-properties fo:font-size="{pt}pt"/></style:style>"#);
    let auto = format!("{}{}", t("T1", 20), t("T2", 7));
    let body = concat!(
        r#"<text:p><text:span text:style-name="T1"/></text:p>"#,
        r#"<text:p><text:span text:style-name="T1"><text:span text:style-name="T2"/></text:span></text:p>"#,
        r#"<text:p><text:span text:style-name="T1"/><text:span text:style-name="T2"/></text:p>"#,
        r#"<text:p><text:span/></text:p>"#,
        r#"<text:p>x<text:span text:style-name="T1"/></text:p>"#
    );
    let sizes = |d: &Document| -> Vec<Option<f32>> { paras_of(d).iter().map(|p| p.odf_empty_span.as_ref().map(|s| s.1)).collect() };
    let d = built(body, &auto, "");
    assert_eq!(sizes(&d), [Some(20.0), Some(7.0), Some(7.0), None, None]);
    assert_eq!(sizes(&again(&d).0), [Some(20.0), Some(7.0), Some(7.0), None, None]);
}

/// The lines that the covered cells under a merged cell state take room between the rows
#[test]
fn the_lines_of_covered_cells_are_kept() {
    let c = |n: &str, top: &str, bottom: &str| format!(r##"<style:style style:name="{n}" style:family="table-cell"><style:table-cell-properties fo:border-top="{top}" fo:border-bottom="{bottom}"/></style:style>"##);
    let auto = format!("{}{}", c("A", "1.5pt solid #000000", "none"), c("B", "none", "none"));
    let row = |a: &str| format!(r#"<table:table-row>{a}<table:table-cell office:value-type="string"><text:p>y</text:p></table:table-cell></table:table-row>"#);
    let body = format!(
        r#"<table:table><table:table-column table:number-columns-repeated="2"/>{}{}{}</table:table>"#,
        row(r#"<table:table-cell table:number-rows-spanned="3" office:value-type="string"><text:p>x</text:p></table:table-cell>"#),
        row(r#"<table:covered-table-cell table:style-name="A"/>"#),
        row(r#"<table:covered-table-cell table:style-name="B"/>"#)
    );
    let rules = |d: &Document| -> Vec<Option<[f32; 2]>> {
        let Some(typeset::Block::Table(t)) = d.blocks.iter().find(|b| matches!(b, typeset::Block::Table(_))) else { panic!("no table") };
        t.rows.iter().map(|r| r[0].covered_rules_pt).collect()
    };
    let d = built(&body, &auto, "");
    assert_eq!(rules(&d), [None, Some([1.5, 0.0]), None]);
    assert_eq!(rules(&again(&d).0), [None, Some([1.5, 0.0]), None]);
}

fn paras_of(d: &Document) -> Vec<&typeset::Paragraph> {
    d.blocks.iter().filter_map(|b| if let typeset::Block::Para(p) = b { Some(p) } else { None }).collect()
}

/// The spaces above and below each paragraph after the layout's own resolving
fn spaces(d: &Document) -> Vec<(f32, f32)> {
    let c = typeset::theme::compose(d, &typeset::theme::default_theme());
    paras_of(&c).iter().map(|p| (p.space_before_pt, p.space_after_pt)).collect()
}

const INFO: &str = r#"<style:style style:name="Info" style:family="paragraph"><style:paragraph-properties fo:margin-top="6pt" fo:margin-bottom="6pt" style:contextual-spacing="true"/></style:style>"#;

#[test]
fn contextual_spacing_stays_a_property_of_the_paragraph() {
    let d = built(r#"<text:p text:style-name="Info">a</text:p><text:p text:style-name="Info">b</text:p><text:p>c</text:p>"#, "", INFO);
    let flat = typeset::theme::flatten_odf(&d);
    let paras = paras_of(&flat);
    // The model keeps the spaces (in its style), the property and the named style it is compared by
    assert_eq!((paras[0].space_before_pt, paras[0].space_after_pt), (6.0, 6.0));
    assert_eq!((paras[1].space_before_pt, paras[1].space_after_pt), (6.0, 6.0));
    assert_eq!(paras_of(&d)[0].space_before_pt, 0.0);
    assert_eq!(paras[0].contextual_spacing, Some(true));
    assert_eq!(paras[0].style_id.as_deref(), Some("Info"));
    // (the paragraph with no style belongs to Standard, which a file with the property keeps too)
    assert!(paras[2].contextual_spacing.is_none() && paras[2].style_id.as_deref() == Some("Standard"));
    assert!(d.odf_source);
    // The layout cuts the space between a and b; the space above a and below b stays
    assert_eq!(spaces(&d), [(6.0, 0.0), (0.0, 6.0), (0.0, 0.0)]);
}

/// LibreOffice's files of before ODF 1.3 write the property as `loext:contextual-spacing`, and
/// LibreOffice 25.2 cuts the space between such paragraphs (tdf75221, checked 2026-11-11)
#[test]
fn contextual_spacing_in_the_loext_namespace_counts_too() {
    let style = INFO.replace("style:contextual-spacing", "loext:contextual-spacing");
    let d = built(r#"<text:p text:style-name="Info">a</text:p><text:p text:style-name="Info">b</text:p><text:p>c</text:p>"#, "", &style);
    assert_eq!(spaces(&d), [(6.0, 0.0), (0.0, 6.0), (0.0, 0.0)]);
}

#[test]
fn contextual_spacing_goes_through_an_odt_and_follows_an_edit() {
    let d = built(r#"<text:p text:style-name="Info">a</text:p><text:p text:style-name="Info">b</text:p>"#, "", INFO);
    let (b, bytes) = again(&d);
    let ps = paras_of(&b);
    assert_eq!(ps.len(), 2);
    assert_eq!(ps[0].contextual_spacing, Some(true));
    assert!(ps[0].style_id.is_some() && ps[0].style_id == ps[1].style_id);
    assert_eq!(spaces(&b), [(6.0, 0.0), (0.0, 6.0)]);
    // The paragraphs stand on the style of the file, which has the property and which
    // LibreOffice compares; they do not say it again
    let c = part(&bytes, "content.xml");
    assert!(c.contains(r#"<text:p text:style-name="Info">"#), "{c}");
    assert!(!c.contains("contextual-spacing"), "{c}");
    let st = part(&bytes, "styles.xml");
    assert!(st.contains(r#"<style:style style:name="Info" style:family="paragraph">"#) && st.contains(r#"style:contextual-spacing="true""#), "{st}");
    assert!(!st.contains("Ctx_"), "{st}");
    // Written again, the name stays
    let (c2, _) = again(&b);
    assert_eq!(paras_of(&c2)[0].style_id, ps[0].style_id);

    // An edit between the two: a paragraph of the other kind breaks the run of one style, and
    // the space comes back; a paragraph of the same style (Enter in a, which copies it) closes up
    let mut plain = b.clone();
    let mut other = typeset::Paragraph::default();
    other.space_before_pt = 6.0;
    other.space_after_pt = 6.0;
    plain.blocks.insert(1, typeset::Block::Para(other));
    assert_eq!(spaces(&plain), [(6.0, 6.0), (6.0, 6.0), (6.0, 6.0)]);
    let mut same = b.clone();
    let copy = same.blocks[0].clone();
    same.blocks.insert(1, copy);
    assert_eq!(spaces(&same), [(6.0, 0.0), (0.0, 0.0), (0.0, 6.0)]);
    // Taking one away: the two that are left are next to each other
    same.blocks.remove(1);
    assert_eq!(spaces(&same), [(6.0, 0.0), (0.0, 6.0)]);
}

#[test]
fn a_neighbour_of_the_same_style_without_the_property_counts_as_the_same_style() {
    // `b` is of style Info but turns the property off on its own; LibreOffice still cuts the
    // space below `a` (it compares the named styles), and does not cut the space above `b`
    let auto = r#"<style:style style:name="P1" style:family="paragraph" style:parent-style-name="Info"><style:paragraph-properties style:contextual-spacing="false"/></style:style>"#;
    let d = built(r#"<text:p text:style-name="Info">a</text:p><text:p text:style-name="P1">b</text:p><text:p text:style-name="Info">c</text:p>"#, auto, INFO);
    let paras = paras_of(&d);
    assert_eq!(paras[1].contextual_spacing, None);
    assert_eq!(paras[1].style_id.as_deref(), Some("Info"));
    assert_eq!(spaces(&d), [(6.0, 0.0), (6.0, 6.0), (6.0, 6.0)]);
    // Written and read again, the three are still of one named style
    let (b, bytes) = again(&d);
    let ps = paras_of(&b);
    assert!(ps[0].style_id.is_some() && ps[0].style_id == ps[1].style_id && ps[1].style_id == ps[2].style_id);
    assert_eq!(spaces(&b), [(6.0, 0.0), (6.0, 6.0), (6.0, 6.0)]);
    // `b` says the property is off over its style
    let c = part(&bytes, "content.xml");
    assert!(c.contains(r#"style:parent-style-name="Info""#) && c.contains(r#"style:contextual-spacing="false""#), "{c}");
    // A paragraph names its style also when the file has no definition of it
    let plain = built(r#"<text:p text:style-name="Info">a</text:p><text:p>b</text:p>"#, "", "");
    assert_eq!(paras_of(&plain).iter().map(|p| p.style_id.as_deref()).collect::<Vec<_>>(), [Some("Info"), Some("Standard")]);
}

#[test]
fn libreoffice_cuts_the_space_above_only_when_both_paragraphs_have_the_property() {
    // Checked with LibreOffice 25.2 on paragraphs of one named style: the space below a flagged
    // paragraph goes whatever the next one has, and the space above a paragraph goes only when
    // it and the one above both have the property. The docx rule (ECMA-376 17.3.1.9) lets the
    // paragraph's own property decide for both its spaces
    let d = built(r#"<text:p text:style-name="Info">a</text:p><text:p text:style-name="Info">b</text:p>"#, "", INFO);
    let with_flags = |a: bool, b: bool, odf: bool| {
        let mut d = d.clone();
        d.odf_source = odf;
        for (i, on) in [a, b].into_iter().enumerate() {
            if let typeset::Block::Para(p) = &mut d.blocks[i] {
                p.contextual_spacing = on.then_some(true);
            }
        }
        spaces(&d)
    };
    assert_eq!(with_flags(true, true, true), [(6.0, 0.0), (0.0, 6.0)]);
    assert_eq!(with_flags(true, false, true), [(6.0, 0.0), (6.0, 6.0)]);
    assert_eq!(with_flags(false, true, true), [(6.0, 6.0), (6.0, 6.0)]);
    assert_eq!(with_flags(true, true, false), [(6.0, 0.0), (0.0, 6.0)]);
    assert_eq!(with_flags(true, false, false), [(6.0, 0.0), (6.0, 6.0)]);
    assert_eq!(with_flags(false, true, false), [(6.0, 6.0), (0.0, 6.0)]);
}

#[test]
fn contextual_spacing_goes_through_a_docx() {
    let d = built(r#"<text:p text:style-name="Info">a</text:p><text:p text:style-name="Info">b</text:p>"#, "", INFO);
    let mut out = std::io::Cursor::new(Vec::new());
    ooxml::write(&d, &mut out).expect("written");
    let (back, _) = ooxml::read(std::io::Cursor::new(out.into_inner())).expect("read back");
    let ps = paras_of(&back);
    assert_eq!(ps.len(), 2);
    assert_eq!(ps[0].contextual_spacing, Some(true));
    assert!(ps[0].style_id.is_some() && ps[0].style_id == ps[1].style_id);
    assert_eq!((ps[0].space_before_pt, ps[0].space_after_pt), (6.0, 6.0));
    // The docx rule applies to what was read back
    assert_eq!(spaces(&back), [(6.0, 0.0), (0.0, 6.0)]);
}

#[test]
fn a_list_that_continues_the_numbering_is_the_same_list() {
    let styles = r#"<text:list-style style:name="N"><text:list-level-style-number text:level="1" style:num-format="I" style:num-suffix="."/></text:list-style>"#;
    let body = r#"<text:list text:style-name="N"><text:list-item><text:p>a</text:p></text:list-item></text:list><text:p>x</text:p><text:list text:continue-numbering="true" text:style-name="N"><text:list-item><text:p>b</text:p></text:list-item></text:list><text:list text:style-name="N"><text:list-item><text:p>c</text:p></text:list-item></text:list>"#;
    let d = from_parts(body, "", &format!("<office:styles>{styles}</office:styles>"), "");
    let ids: Vec<Option<u32>> = d.blocks.iter().filter_map(|b| if let typeset::Block::Para(p) = b { Some(p.list_id) } else { None }).collect();
    assert_eq!(ids[0], ids[2], "{ids:?}");
    assert_ne!(ids[0], ids[3], "{ids:?}");
}

/// A list that goes on from another by `text:continue-list` is the same list, and the writer
/// names the list it goes on from (6418b60a: the numbered headings, which stand in table cells
/// between other lists, were numbered from 1 again each time)
#[test]
fn a_list_that_continues_another_by_its_id_is_the_same_list() {
    let styles = r#"<text:list-style style:name="N"><text:list-level-style-number text:level="1" style:num-format="1" style:num-suffix="."/></text:list-style><text:list-style style:name="M"><text:list-level-style-number text:level="1" style:num-format="a"/></text:list-style>"#;
    let item = |t: &str| format!("<text:list-item><text:p>{t}</text:p></text:list-item>");
    let body = format!(
        r#"<text:list xml:id="a1" text:style-name="N">{}</text:list><text:list xml:id="b1" text:style-name="M">{}</text:list><text:list xml:id="a2" text:continue-list="a1" text:style-name="N">{}</text:list><text:list xml:id="b2" text:continue-list="b1" text:style-name="M">{}</text:list><text:list text:continue-list="a2" text:style-name="N">{}</text:list><text:list text:style-name="N">{}</text:list>"#,
        item("one"), item("x"), item("two"), item("y"), item("three"), item("again")
    );
    let d = from_parts(&body, "", &format!("<office:styles>{styles}</office:styles>"), "");
    let ids: Vec<Option<u32>> = d.blocks.iter().filter_map(|b| if let typeset::Block::Para(p) = b { Some(p.list_id) } else { None }).collect();
    assert_eq!(ids[0], ids[2], "{ids:?}");
    assert_eq!(ids[0], ids[4], "{ids:?}");
    assert_eq!(ids[1], ids[3], "{ids:?}");
    assert_ne!(ids[0], ids[1], "{ids:?}");
    assert_ne!(ids[0], ids[5], "{ids:?}");
    // Written again, each list goes on from the one before it in the same style
    let (back, bytes) = again(&d);
    let content = part(&bytes, "content.xml");
    assert_eq!(content.matches("text:continue-list=").count(), 3, "{content}");
    let ids2: Vec<Option<u32>> = back.blocks.iter().filter_map(|b| if let typeset::Block::Para(p) = b { Some(p.list_id) } else { None }).collect();
    assert_eq!(ids2[0], ids2[2], "{ids2:?}");
    assert_eq!(ids2[0], ids2[4], "{ids2:?}");
    assert_ne!(ids2[0], ids2[5], "{ids2:?}");
}

#[test]
fn the_format_of_the_page_numbers_comes_back() {
    let styles = r##"<office:document-styles><office:automatic-styles><style:page-layout style:name="pm1"><style:page-layout-properties fo:page-width="21cm" fo:page-height="29.7cm" style:num-format="i" fo:margin-top="1cm" fo:margin-bottom="1cm" fo:margin-left="2cm" fo:margin-right="2cm"/></style:page-layout></office:automatic-styles><office:master-styles><style:master-page style:name="Standard" style:page-layout-name="pm1"/></office:master-styles></office:document-styles>"##;
    let content = r##"<office:document-content><office:body><office:text><text:p>x</text:p></office:text></office:body></office:document-content>"##;
    let (d, _) = super::parse(content, styles, "");
    assert_eq!(d.page.expect("page").page_fmt, typeset::NoteNumFmt::LowerRoman);
    let (b, bytes) = again(&d);
    assert_eq!(b.page.expect("page").page_fmt, typeset::NoteNumFmt::LowerRoman);
    assert!(part(&bytes, "styles.xml").contains(r#"style:num-format="i""#));
}

#[test]
fn the_space_under_the_header_is_inside_its_height_and_comes_back() {
    // LibreOffice starts the body under `fo:min-height`; the space only counts when the text of
    // the header is taller than the height less the space
    let mk = |dynamic: &str| {
        let styles = format!(
            r##"<office:document-styles><office:automatic-styles><style:page-layout style:name="pm1"><style:page-layout-properties fo:page-width="21cm" fo:page-height="29.7cm" fo:margin-top="1cm" fo:margin-bottom="1cm" fo:margin-left="2cm" fo:margin-right="2cm"/><style:header-style><style:header-footer-properties fo:min-height="2cm" fo:margin-bottom="1.5cm" style:dynamic-spacing="{dynamic}"/></style:header-style></style:page-layout></office:automatic-styles><office:master-styles><style:master-page style:name="Standard" style:page-layout-name="pm1"><style:header><text:p>H</text:p></style:header></style:master-page></office:master-styles></office:document-styles>"##
        );
        let content = r##"<office:document-content><office:body><office:text><text:p>x</text:p></office:text></office:body></office:document-content>"##;
        super::parse(content, &styles, "").0.page.expect("page")
    };
    let (fixed, dynamic) = (mk("false"), mk("true"));
    assert!((fixed.top_mm - 30.0).abs() < 0.01 && (fixed.header_gap_mm - 15.0).abs() < 0.01, "{} {}", fixed.top_mm, fixed.header_gap_mm);
    assert_eq!((dynamic.top_mm, dynamic.header_gap_mm), (fixed.top_mm, fixed.header_gap_mm));
    assert_eq!((fixed.gap_gives, dynamic.gap_gives), ([false; 2], [true, false]));
    // a save says which of the two it is
    let mut d = built("<text:p>x</text:p>", "", "");
    let hf = typeset::HeadFoot { blocks: vec![typeset::Block::Para(paras_of(&typeset::Document::plain("H"))[0].clone())], ..Default::default() };
    d.header = hf;
    d.page = Some(dynamic);
    let (b, _) = again(&d);
    let pg = b.page.expect("page");
    assert!((pg.header_gap_mm - 15.0).abs() < 0.01 && pg.gap_gives == [true, false], "{} {:?}", pg.header_gap_mm, pg.gap_gives);
}

#[test]
fn a_model_from_a_docx_gets_the_options_libreoffice_gives_a_docx() {
    let mut d = built("<text:p>x</text:p>", "", "");
    d.odf_source = false;
    d.sect_raw = Some("<w:sectPr/>".into());
    let (_, bytes) = again(&d);
    let s = part(&bytes, "settings.xml");
    assert!(s.contains(r#"config:name="AddParaTableSpacing" config:type="boolean">false<"#), "{s}");
    assert!(s.contains(r#"config:name="ApplyParagraphMarkFormatToEmptyLineAtEndOfParagraph" config:type="boolean">true<"#));
}

#[test]
fn a_shape_made_from_a_drawingml_preset_keeps_its_fill() {
    let content = r##"<office:document-content xmlns:office="o" xmlns:text="t" xmlns:draw="d" xmlns:svg="v"><office:automatic-styles><style:style style:name="g" style:family="graphic"><style:graphic-properties draw:fill="solid" draw:fill-color="#fdfaec" draw:stroke="none"/></style:style></office:automatic-styles><office:body><office:text><text:p><draw:custom-shape text:anchor-type="char" draw:style-name="g" svg:width="5cm" svg:height="5cm"><draw:enhanced-geometry draw:type="ooxml-rect"/></draw:custom-shape></text:p></office:text></office:body></office:document-content>"##;
    let (d, _) = super::parse(content, "<office:document-styles/>", "");
    let typeset::Block::Para(p) = &d.blocks[0] else { panic!("no paragraph") };
    assert!(p.anchors.iter().any(|a| a.contains(r#"<a:srgbClr val="FDFAEC"/>"#)), "{:?}", p.anchors);
}

#[test]
fn the_language_of_east_asian_text_comes_from_the_file() {
    let content = r##"<office:document-content><office:body><office:text><text:p>x</text:p></office:text></office:body></office:document-content>"##;
    let styles = r##"<office:document-styles><office:styles><style:default-style style:family="paragraph"><style:text-properties style:language-asian="en" style:country-asian="US"/></style:default-style></office:styles></office:document-styles>"##;
    let (d, _) = super::parse(content, styles, "");
    assert_eq!(d.lang_asian.as_deref(), Some("en-US"));
    let (b, bytes) = again(&d);
    assert_eq!(b.lang_asian.as_deref(), Some("en-US"));
    assert!(part(&bytes, "styles.xml").contains(r#"style:language-asian="en" style:country-asian="US""#));
    // A file that says nothing gets Japanese, which the lists of characters in the settings are for
    let (_, bytes) = again(&built("<text:p>x</text:p>", "", ""));
    assert!(part(&bytes, "styles.xml").contains(r#"style:language-asian="ja" style:country-asian="JP""#));
}

#[test]
fn the_least_space_after_a_mark_of_an_old_mode_list_comes_back() {
    let d = from_parts(
        r#"<text:list text:style-name="L"><text:list-item><text:p>item</text:p></text:list-item></text:list>"#,
        "",
        r##"<office:styles><text:list-style style:name="L"><text:list-level-style-number text:level="1" style:num-format="1"><style:list-level-properties text:space-before="1cm" text:min-label-width="0.5cm" text:min-label-distance="0.3cm"/></text:list-level-style-number></text:list-style></office:styles>"##,
        "",
    );
    let typeset::Block::Para(p) = &d.blocks[0] else { panic!("no paragraph") };
    assert!((p.list_gap_pt - 8.504).abs() < 0.01, "{}", p.list_gap_pt);
    let (b, bytes) = again(&d);
    let typeset::Block::Para(q) = &b.blocks[0] else { panic!("no paragraph") };
    assert!((q.list_gap_pt - p.list_gap_pt).abs() < 0.05, "{}", q.list_gap_pt);
    assert!((q.left_twips - p.left_twips).abs() <= 2 && (q.first_line_twips - p.first_line_twips).abs() <= 2);
    assert!(part(&bytes, "content.xml").contains("text:min-label-distance="));
}

#[test]
fn the_face_of_a_list_mark_comes_back() {
    let d = from_parts(
        r#"<text:list text:style-name="L"><text:list-item><text:p>item</text:p></text:list-item></text:list>"#,
        "",
        r##"<office:styles><style:style style:name="Sym" style:family="text"><style:text-properties fo:font-weight="bold" fo:color="#107082"/></style:style><text:list-style style:name="L"><text:list-level-style-bullet text:level="1" text:style-name="Sym" text:bullet-char="o"><style:list-level-properties text:space-before="1cm" text:min-label-width="0.5cm"/><style:text-properties style:font-name="Symbol"/></text:list-level-style-bullet></text:list-style></office:styles>"##,
        "",
    );
    let typeset::Block::Para(p) = &d.blocks[0] else { panic!("no paragraph") };
    assert_eq!(p.list_font.as_deref(), Some("Symbol"));
    assert!(p.list_bold);
    assert_eq!(p.list_color.as_deref(), Some("107082"));
    let (b, _) = again(&d);
    let typeset::Block::Para(q) = &b.blocks[0] else { panic!("no paragraph") };
    assert_eq!((q.list_font.as_deref(), q.list_bold, q.list_color.as_deref()), (Some("Symbol"), true, Some("107082")));
}

#[test]
fn the_shapes_of_a_group_stand_where_the_group_says() {
    // The group is anchored; its shapes have no position style of their own, and the style they
    // get from the default "Frame" style (centred, text wraps round) must not win
    let content = r##"<office:document-content xmlns:office="o" xmlns:text="t" xmlns:draw="d" xmlns:svg="v"><office:automatic-styles><style:style style:name="grp" style:family="graphic"><style:graphic-properties style:wrap="run-through" style:run-through="background" style:horizontal-pos="from-left" style:horizontal-rel="paragraph" style:vertical-pos="from-top" style:vertical-rel="paragraph"/></style:style><style:style style:name="sh" style:family="graphic" style:parent-style-name="Frame"><style:graphic-properties draw:fill="solid" draw:fill-color="#faf4ee"/></style:style></office:automatic-styles><office:body><office:text><text:p><draw:g text:anchor-type="char" draw:style-name="grp"><draw:custom-shape draw:style-name="sh" svg:x="1cm" svg:y="2cm" svg:width="3cm" svg:height="1cm"><draw:enhanced-geometry draw:type="ooxml-roundRect"/></draw:custom-shape></draw:g></text:p></office:text></office:body></office:document-content>"##;
    let styles = r##"<office:document-styles><office:styles><style:style style:name="Frame" style:family="graphic"><style:graphic-properties style:wrap="parallel" style:horizontal-pos="center" style:horizontal-rel="paragraph" style:vertical-pos="top" style:vertical-rel="paragraph"/></style:style></office:styles></office:document-styles>"##;
    let (d, _) = super::parse(content, styles, "");
    let typeset::Block::Para(p) = &d.blocks[0] else { panic!("no paragraph") };
    let a = p.anchors.first().expect("anchor");
    assert!(a.contains("<wp:wrapNone/>") && a.contains(r#"behindDoc="1""#), "{a}");
    assert!(a.contains("<wp:posOffset>360000</wp:posOffset>") && a.contains("<wp:posOffset>720000</wp:posOffset>"), "{a}");
}

/// The offsets of the drawings of the first paragraph, in mm
fn offsets(d: &Document) -> Vec<(f32, f32)> {
    let typeset::Block::Para(p) = &d.blocks[0] else { panic!("no paragraph") };
    let off = |a: &str| -> Vec<f32> { a.split("<wp:posOffset>").skip(1).take(2).map(|t| t.split('<').next().unwrap().parse::<f32>().unwrap() / 36000.0).collect() };
    p.anchors.iter().map(|a| { let o = off(a); (o[0], o[1]) }).collect()
}

#[test]
fn a_group_that_is_aligned_is_aligned_as_a_whole() {
    // A turned shape counts with the box around it: 2 x 6 cm lying down is 6 x 2 cm, from 1 cm
    let body = r##"<text:p><draw:g text:anchor-type="char" draw:style-name="grp"><draw:custom-shape draw:style-name="sh" svg:width="2cm" svg:height="6cm" draw:transform="rotate (1.5707963) translate (1cm 5cm)"><draw:enhanced-geometry draw:type="ooxml-rect"/></draw:custom-shape><draw:line draw:style-name="sh" svg:x1="4cm" svg:y1="4cm" svg:x2="11cm" svg:y2="9cm"/></draw:g></text:p>"##;
    let of = |h: &str, hr: &str, v: &str, vr: &str| {
        let auto = format!(r##"<style:style style:name="grp" style:family="graphic"><style:graphic-properties style:wrap="run-through" style:horizontal-pos="{h}" style:horizontal-rel="{hr}" style:vertical-pos="{v}" style:vertical-rel="{vr}"/></style:style><style:style style:name="sh" style:family="graphic"><style:graphic-properties draw:stroke="solid"/></style:style>"##);
        let page = r#"<office:automatic-styles><style:page-layout style:name="pm1"><style:page-layout-properties fo:page-width="21cm" fo:page-height="29.7cm" fo:margin-top="1cm" fo:margin-bottom="2cm" fo:margin-left="2cm" fo:margin-right="3cm"/></style:page-layout></office:automatic-styles><office:master-styles><style:master-page style:name="Standard" style:page-layout-name="pm1"/></office:master-styles>"#;
        from_parts(body, &auto, page, "")
    };
    let near = |d: &Document, want: [(f32, f32); 2]| {
        for (a, b) in offsets(d).iter().zip(want) {
            assert!((a.0 - b.0).abs() < 0.02 && (a.1 - b.1).abs() < 0.02, "{a:?} {b:?}");
        }
    };
    // The group is 10 cm wide (1 to 11) and 6 cm high (3 to 9). The turned shape stands at 3, 1
    // before its turn, the line at 4, 4
    near(&of("from-left", "page", "from-top", "page"), [(30.0, 10.0), (40.0, 40.0)]);
    near(&of("left", "page", "top", "page"), [(20.0, -20.0), (30.0, 10.0)]);
    near(&of("right", "page", "middle", "page"), [(130.0, 98.5), (140.0, 128.5)]);
    near(&of("center", "page-content", "bottom", "page-content"), [(50.0, 187.0), (60.0, 217.0)]);
    // Below the paragraph only the top is known
    near(&of("center", "page", "from-top", "paragraph"), [(75.0, 10.0), (85.0, 40.0)]);
    // A save writes the group and its shapes as they were; one that is moved is written by the move
    let mut d = of("right", "page", "top", "page");
    let (b, bytes) = again(&d);
    let c = part(&bytes, "content.xml");
    assert!(c.contains(r#"style:horizontal-pos="right""#) && c.contains(r#"svg:x1="4cm""#) && c.contains("translate (1cm 5cm)"), "{c}");
    assert_eq!(offsets(&b), offsets(&d));
    assert!(d.edit_drawing(1, &typeset::DrawingEdit { y_mm: Some(20.0), ..Default::default() }));
    let c = part(&again(&d).1, "content.xml");
    assert!(c.contains(r#"svg:x1="40mm""#) && c.contains(r#"svg:y1="50mm""#), "{c}");
}

#[test]
fn a_drawing_of_a_header_is_listed_and_written_once() {
    let header = r#"<draw:custom-shape text:anchor-type="paragraph" draw:style-name="sh" svg:x="1cm" svg:y="2cm" svg:width="3cm" svg:height="1cm"><draw:enhanced-geometry draw:type="ooxml-rect"/></draw:custom-shape>"#;
    let styles = format!(r##"<office:automatic-styles><style:style style:name="sh" style:family="graphic"><style:graphic-properties draw:fill="solid" draw:fill-color="#ff0000"/></style:style><style:page-layout style:name="pm1"><style:page-layout-properties fo:page-width="21cm" fo:page-height="29.7cm"/></style:page-layout></office:automatic-styles><office:master-styles><style:master-page style:name="Standard" style:page-layout-name="pm1"><style:header><text:p>a</text:p><text:p>{header}b</text:p></style:header><style:header-first><text:p>{header}</text:p></style:header-first></style:master-page></office:master-styles>"##);
    let d = from_parts("<text:p>x</text:p>", "", &styles, "");
    assert_eq!((d.header.anchors.len(), d.header.anchor_para.clone()), (1, vec![1]));
    assert_eq!(d.first_header.as_ref().expect("first header").anchors.len(), 1);
    let (bytes, rep) = super::write_bytes(&Document { odf_pkg: None, ..d }).expect("write");
    assert_eq!(part(&bytes, "styles.xml").matches("<draw:custom-shape ").count(), 2);
    assert!(rep.notes.is_empty(), "{:?}", rep.notes);
}

#[test]
fn a_cell_past_the_last_declared_column_is_not_part_of_the_table() {
    // A docx that LibreOffice made can have a row with one cell more than the table has columns;
    // LibreOffice shows none, and a fourth column made the others narrower
    let d = from_parts(
        r#"<table:table table:style-name="T"><table:table-column/><table:table-column/><table:table-row><table:table-cell><text:p>a</text:p></table:table-cell><table:table-cell><text:p>b</text:p></table:table-cell><table:table-cell><text:p>extra</text:p></table:table-cell></table:table-row></table:table>"#,
        "",
        "",
        "",
    );
    let typeset::Block::Table(t) = &d.blocks[0] else { panic!("no table") };
    assert_eq!(t.col_mm.len(), 2);
    assert_eq!(t.rows[0].len(), 2);
}

const FRAME_BODY: &str = r#"<text:p text:style-name="Standard"><draw:frame draw:style-name="fr1" draw:name="F" text:anchor-type="paragraph" svg:x="0cm" svg:y="0cm" svg:width="10cm"><draw:text-box fo:min-height="0cm"><table:table table:name="T"><table:table-column/><table:table-row><table:table-cell office:value-type="string"><text:p>outer cell</text:p><text:p><draw:frame draw:style-name="fr2" draw:name="G" text:anchor-type="paragraph" svg:x="0cm" svg:y="0cm" svg:width="3cm"><draw:text-box fo:min-height="0cm"><text:p>inner box</text:p></draw:text-box></draw:frame></text:p></table:table-cell></table:table-row></table:table></draw:text-box></draw:frame></text:p>"#;

fn frame_doc() -> Document {
    // The default graphic style gives a stroke and no padding; the frame style `Frame` pads all
    // four sides at once and the frame's own style takes the padding and the border away
    let defaults = r##"<style:default-style style:family="graphic"><style:graphic-properties svg:stroke-color="#3465a4" fo:padding-left="0.25cm" fo:padding-top="0.125cm"/></style:default-style><style:style style:name="Frame" style:family="graphic"><style:graphic-properties fo:padding="0.15cm" fo:border="0.06pt solid #000000"/></style:style>"##;
    let auto = r##"<style:style style:name="fr1" style:family="graphic" style:parent-style-name="Frame"><style:graphic-properties fo:padding="0cm" fo:border="none"/></style:style><style:style style:name="fr2" style:family="graphic" style:parent-style-name="Frame"><style:graphic-properties fo:padding="0.2cm" fo:border="1pt solid #ff0000"/></style:style>"##;
    from_parts(FRAME_BODY, auto, &format!("<office:styles>{defaults}</office:styles>"), "")
}

#[test]
fn a_text_box_that_holds_a_table_with_a_text_box_in_it_is_written_whole() {
    let (_, bytes) = again(&frame_doc());
    let c = part(&bytes, "content.xml");
    assert!(c.contains("outer cell") && c.contains("inner box"), "{c}");
    assert_eq!(c.matches("<draw:text-box").count(), 2, "{c}");
}

#[test]
fn a_picture_in_a_cell_of_a_table_in_a_frame_is_written() {
    let body = FRAME_BODY.replace(
        "<text:p>outer cell</text:p>",
        r#"<text:p>outer cell</text:p><text:p><draw:frame text:anchor-type="as-char" svg:width="2cm" svg:height="1cm"><draw:image xlink:href="Pictures/a.png"/></draw:frame></text:p>"#,
    );
    // A picture in the inner box too (the text box of a cell, which holds a picture of its own)
    let body = body.replace(
        "<text:p>inner box</text:p>",
        r#"<text:p>inner box</text:p><text:p><draw:frame text:anchor-type="as-char" svg:width="1cm" svg:height="1cm"><draw:image xlink:href="Pictures/b.png"/></draw:frame></text:p>"#,
    );
    let content = format!(
        r##"<office:document-content xmlns:office="o" xmlns:text="t" xmlns:style="s" xmlns:fo="f" xmlns:table="tb" xmlns:draw="d" xmlns:svg="sv" xmlns:xlink="x"><office:automatic-styles/><office:body><office:text>{body}</office:text></office:body></office:document-content>"##
    );
    let mut media = std::collections::BTreeMap::new();
    media.insert("Pictures/a.png".to_string(), std::sync::Arc::new(b"\x89PNG\r\n\x1a\naaaa".to_vec()));
    media.insert("Pictures/b.png".to_string(), std::sync::Arc::new(b"\x89PNG\r\n\x1a\nbbbb".to_vec()));
    let (d, _) = super::parse_with(&content, "<office:document-styles/>", "", "", media);
    let (bytes, _) = super::write_bytes(&d).expect("write");
    let c = part(&bytes, "content.xml");
    assert_eq!(c.matches("<draw:image").count(), 2, "{c}");
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut pics = 0;
    for i in 0..z.len() {
        let f = z.by_index(i).unwrap();
        if f.name().starts_with("Pictures/") && f.size() > 0 {
            pics += 1;
        }
    }
    assert_eq!(pics, 2);
}

/// An odt with pictures in a table inside a frame, written as a docx: each picture is a part of
/// the package, and the text of the frame names it by a relationship that exists
#[test]
fn a_picture_in_a_cell_of_a_table_in_a_frame_is_a_part_of_the_docx() {
    use std::io::Read;
    let body = FRAME_BODY.replace(
        "<text:p>outer cell</text:p>",
        r#"<text:p>outer cell</text:p><text:p><draw:frame text:anchor-type="as-char" svg:width="2cm" svg:height="1cm"><draw:image xlink:href="Pictures/a.png"/></draw:frame></text:p>"#,
    );
    let body = body.replace(
        "<text:p>inner box</text:p>",
        r#"<text:p>inner box</text:p><text:p><draw:frame text:anchor-type="as-char" svg:width="1cm" svg:height="1cm"><draw:image xlink:href="Pictures/b.png"/></draw:frame></text:p>"#,
    );
    let content = format!(
        r##"<office:document-content xmlns:office="o" xmlns:text="t" xmlns:style="s" xmlns:fo="f" xmlns:table="tb" xmlns:draw="d" xmlns:svg="sv" xmlns:xlink="x"><office:automatic-styles/><office:body><office:text>{body}</office:text></office:body></office:document-content>"##
    );
    let a = b"\x89PNG\r\n\x1a\naaaa".to_vec();
    let b = b"\x89PNG\r\n\x1a\nbbbb".to_vec();
    let mut media = std::collections::BTreeMap::new();
    media.insert("Pictures/a.png".to_string(), std::sync::Arc::new(a.clone()));
    media.insert("Pictures/b.png".to_string(), std::sync::Arc::new(b.clone()));
    let (d, _) = super::parse_with(&content, "<office:document-styles/>", "", "", media);
    let mut out = std::io::Cursor::new(Vec::new());
    ooxml::write_with_report(&d, None::<std::io::Cursor<Vec<u8>>>, None, &mut out).expect("docx");
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(out.into_inner())).unwrap();
    let mut read = |name: &str| {
        let mut v = Vec::new();
        z.by_name(name).unwrap_or_else(|_| panic!("{name} in the package")).read_to_end(&mut v).unwrap();
        v
    };
    let doc = String::from_utf8(read("word/document.xml")).unwrap();
    let rels = String::from_utf8(read("word/_rels/document.xml.rels")).unwrap();
    assert!(!doc.contains("rIdodt"), "a relationship that does not exist: {doc}");
    // Both pictures are named by the text, each by a relationship to a part with its bytes
    let mut found = Vec::new();
    for part in doc.split("r:embed=\"").skip(1) {
        let rid = &part[..part.find('"').unwrap()];
        let at = rels.find(&format!("Id=\"{rid}\"")).unwrap_or_else(|| panic!("{rid} in {rels}"));
        let tag = &rels[rels[..at].rfind('<').unwrap()..at + rels[at..].find("/>").unwrap()];
        let target = tag.split("Target=\"").nth(1).unwrap().split('"').next().unwrap().to_string();
        found.push(read(&format!("word/{target}")));
    }
    assert!(found.contains(&a) && found.contains(&b), "{} pictures found", found.len());
}

#[test]
fn a_frame_keeps_its_own_border_and_padding_not_those_of_the_shapes() {
    let (_, bytes) = again(&frame_doc());
    let c = part(&bytes, "content.xml");
    // The outer frame: no border (the default stroke is for shapes) and no padding, as its style
    // says over the sides that `Frame` and the defaults give. The inner one: its own border and padding
    let styles: Vec<&str> = c.split("<style:style ").filter(|s| s.contains(r#"style:family="graphic""#)).collect();
    let outer = styles.iter().find(|s| s.contains(r#"fo:border="none""#)).expect("a frame with no border");
    assert!(outer.contains(r#"fo:padding-left="0mm""#), "{outer}");
    let inner = styles.iter().find(|s| s.contains("#ff0000")).expect("the inner frame's border");
    assert!(inner.contains(r#"fo:padding-left="2mm""#), "{inner}");
}

#[test]
fn the_empty_line_of_a_file_of_word_is_measured_in_the_east_asian_size() {
    // `ApplyParagraphMarkFormatToEmptyLineAtEndOfParagraph` is on in a file that LibreOffice made
    // from a Word file; its empty lines then follow the East Asian size (checked in LibreOffice 25.2)
    let styles = r#"<office:styles><style:default-style style:family="paragraph"><style:text-properties fo:font-size="11pt" style:font-size-asian="18pt" style:language-asian="ja" style:country-asian="JP"/></style:default-style></office:styles>"#;
    let on = r#"<office:document-settings><office:settings><config:config-item-set config:name="ooo:configuration-settings"><config:config-item config:name="ApplyParagraphMarkFormatToEmptyLineAtEndOfParagraph" config:type="boolean">true</config:config-item></config:config-item-set></office:settings></office:document-settings>"#;
    let size = |d: &Document| match &typeset::theme::compose(d, &typeset::theme::default_theme()).blocks[0] {
        typeset::Block::Para(p) => p.runs[0].size_pt,
        _ => None,
    };
    assert_eq!(size(&from_parts("<text:p/>", "", styles, on)), Some(18.0));
    assert_eq!(size(&from_parts("<text:p/>", "", styles, "")), Some(11.0));
}

#[test]
fn the_mark_of_a_paragraph_with_text_goes_through_an_odt() {
    // In a file of Word the mark of a paragraph gives the height of its last line, so a mark
    // larger than the text is kept: the paragraph's marker style comes back
    let on = r#"<office:document-settings><office:settings><config:config-item-set config:name="ooo:configuration-settings"><config:config-item config:name="ApplyParagraphMarkFormatToEmptyLineAtEndOfParagraph" config:type="boolean">true</config:config-item></config:config-item-set></office:settings></office:document-settings>"#;
    let auto = r#"<style:style style:name="T9" style:family="text"><style:text-properties fo:font-size="30pt"/></style:style>"#;
    let d = from_parts(r#"<text:p loext:marker-style-name="T9">text</text:p><text:p>plain</text:p>"#, auto, "", on);
    let marks: Vec<Option<f32>> = d.blocks.iter().filter_map(|b| if let typeset::Block::Para(p) = b { Some(p.mark.as_ref().and_then(|m| m.size_pt)) } else { None }).collect();
    assert_eq!(marks[0], Some(30.0));
    let (b, bytes) = again(&d);
    assert!(part(&bytes, "content.xml").contains("loext:marker-style-name"));
    let back: Vec<Option<f32>> = b.blocks.iter().filter_map(|b| if let typeset::Block::Para(p) = b { Some(p.mark.as_ref().and_then(|m| m.size_pt)) } else { None }).collect();
    assert_eq!(back[0], Some(30.0));
    // The text's own runs do not get the size
    if let typeset::Block::Para(p) = &b.blocks[0] {
        assert!(p.runs.iter().all(|r| r.size_pt != Some(30.0)));
    }
    // Without the option of Word the mark is not held
    let off = from_parts(r#"<text:p loext:marker-style-name="T9">text</text:p>"#, auto, "", "");
    assert!(matches!(&off.blocks[0], typeset::Block::Para(p) if p.mark.is_none()));
}

#[test]
fn a_list_item_with_no_mark_whose_level_sets_the_size_keeps_no_mark() {
    // LibreOffice formats the label by the mark over the character style of the level, where a
    // paragraph with no mark of its own has its paragraph style under the level. A mark read
    // from the paragraph style and written back as the marker would put the 9pt of the style
    // over the 10pt of the level
    let on = r#"<office:document-settings><office:settings><config:config-item-set config:name="ooo:configuration-settings"><config:config-item config:name="ApplyParagraphMarkFormatToEmptyLineAtEndOfParagraph" config:type="boolean">true</config:config-item></config:config-item-set></office:settings></office:document-settings>"#;
    let level = |text: &str| {
        format!(r#"<text:list-style style:name="N"><text:list-level-style-number text:level="1" style:num-format="1"><style:list-level-properties text:list-level-position-and-space-mode="label-alignment"><style:list-level-label-alignment text:label-followed-by="listtab" fo:text-indent="-18pt" fo:margin-left="36pt"/></style:list-level-properties>{text}</text:list-level-style-number></text:list-style>"#)
    };
    let mark_of = |d: &Document| match &d.blocks[0] {
        typeset::Block::Para(p) => p.mark.as_ref().and_then(|m| m.size_pt),
        _ => None,
    };
    let body = r#"<text:list text:style-name="N"><text:list-item><text:p>item</text:p></text:list-item></text:list>"#;
    let auto = r#"<style:style style:name="T9" style:family="text"><style:text-properties fo:font-size="9pt"/></style:style>"#;
    let styles = |l: &str| format!(r#"<office:styles><style:default-style style:family="paragraph"><style:text-properties fo:font-size="9pt"/></style:default-style>{}</office:styles>"#, level(l));
    // A mark that says nothing over the paragraph's style is not held (the style gives it), whether
    // the level says a size or not
    assert_eq!(mark_of(&from_parts(body, auto, &styles(r#"<style:text-properties fo:font-size="10pt"/>"#), on)), None);
    assert_eq!(mark_of(&from_parts(body, auto, &styles(""), on)), None);
    // A mark the file gives is kept either way
    let with = r#"<text:list text:style-name="N"><text:list-item><text:p loext:marker-style-name="T9">item</text:p></text:list-item></text:list>"#;
    assert_eq!(mark_of(&from_parts(with, auto, &styles(r#"<style:text-properties fo:font-size="10pt"/>"#), on)), Some(9.0));
}

#[test]
fn the_indents_of_a_list_level_win_over_the_indent_a_style_has_further_up() {
    // LibreOffice puts the label at the indent of the level, not at the first line indent that
    // the list paragraph style gets from Standard (checked on 972db91c). The paragraph's own style
    // (or the named style under an automatic one) still wins
    let styles = r#"<office:styles><style:style style:name="Standard" style:family="paragraph"><style:paragraph-properties fo:margin-left="10pt" fo:text-indent="25pt"/></style:style><style:style style:name="Item" style:family="paragraph" style:parent-style-name="Standard"/><style:style style:name="Own" style:family="paragraph" style:parent-style-name="Standard"><style:paragraph-properties fo:margin-left="5pt"/></style:style><text:list-style style:name="N"><text:list-level-style-number text:level="1" style:num-format="1"><style:list-level-properties text:list-level-position-and-space-mode="label-alignment"><style:list-level-label-alignment text:label-followed-by="listtab" fo:text-indent="-18pt" fo:margin-left="36pt"/></style:list-level-properties></text:list-level-style-number></text:list-style></office:styles>"#;
    let item = |style: &str| format!(r#"<text:list text:style-name="N"><text:list-item><text:p text:style-name="{style}">item</text:p></text:list-item></text:list>"#);
    let indents = |style: &str| match &from_parts(&item(style), "", styles, "").blocks[0] {
        typeset::Block::Para(p) => (p.left_twips, p.first_line_twips),
        _ => (0, 0),
    };
    assert_eq!(indents("Item"), (720, -360));
    assert_eq!(indents("Own"), (100, -360));
}

#[test]
fn a_shape_or_a_group_in_the_line_is_one_drawing_of_the_line() {
    // They were drawings at the left edge of the paragraph that took no room in the line
    let shape = |name: &str, x: &str| format!(r#"<draw:custom-shape draw:name="{name}" svg:width="1cm" svg:height="2cm" svg:x="{x}" svg:y="0cm"><draw:enhanced-geometry draw:type="ellipse"/></draw:custom-shape>"#);
    let body = format!(r#"<text:p>ab<draw:g text:anchor-type="as-char">{}{}</draw:g>c</text:p>"#, shape("one", "0cm"), shape("two", "3cm"));
    let d = built(&body, MOVABLE_STYLES, "");
    let ps = paras_of(&d);
    let p = &ps[0];
    assert_eq!((p.anchors.len(), p.images.len(), p.line_pt), (1, 1, None), "{:?}", p.anchors);
    let im = &p.images[0];
    assert_eq!(im.off, 2);
    assert!((im.w_mm - 40.0).abs() < 0.1 && (im.h_mm - 20.0).abs() < 0.1, "{} x {}", im.w_mm, im.h_mm);
    assert!(p.anchors[0].contains("<wp:inline") && p.anchors[0].contains("<wpg:wgp"));
    // Written, it is the group again, in its place in the text
    let (b, bytes) = again(&d);
    let c = part(&bytes, "content.xml");
    assert_eq!((c.matches("<draw:g ").count(), c.matches("<draw:custom-shape").count()), (1, 2), "{c}");
    assert!(c.contains(r#"draw:name="one""#) && c.contains(r#"draw:name="two""#), "{c}");
    assert!(c.find("ab").unwrap() < c.find("<draw:g ").unwrap(), "{c}");
    assert_eq!(paras_of(&b)[0].images[0].off, 2);
    // Made twice as wide, its shapes take their share
    let mut d = d;
    for blk in d.blocks.iter_mut() {
        if let typeset::Block::Para(p) = blk {
            let old = p.anchors[0].clone();
            let new = old.replacen(r#"<wp:extent cx="1440000""#, r#"<wp:extent cx="2880000""#, 1);
            assert_ne!(old, new);
            if let Some(o) = p.anchor_offs.remove(&old) {
                p.anchor_offs.insert(new.clone(), o);
            }
            p.anchors[0] = new.clone();
            p.images[0].shape = Some(new);
            p.images[0].w_mm = 80.0;
        }
    }
    let (b, _) = again(&d);
    let im = &paras_of(&b)[0].images[0];
    assert!((im.w_mm - 80.0).abs() < 0.2 && (im.h_mm - 20.0).abs() < 0.1, "{} x {}", im.w_mm, im.h_mm);
}

#[test]
fn the_language_of_western_text_in_a_text_box_comes_back() {
    // The text of a box goes through WordprocessingML (`w:lang`), and the Western text in
    // Japanese is set in a Japanese face by LibreOffice, which is wider than the stand-in for
    // English (the cover title of 7e53ee0d lost a character to the next line without it)
    let auto = r#"<style:style style:name="T1" style:family="text"><style:text-properties fo:language="ja" fo:country="JP"/></style:style><style:style style:name="fr1" style:family="graphic"><style:graphic-properties style:vertical-pos="from-top" style:vertical-rel="paragraph" style:horizontal-pos="from-left" style:horizontal-rel="page-content"/></style:style>"#;
    let body = r#"<text:p><draw:frame draw:style-name="fr1" text:anchor-type="paragraph" svg:x="0cm" svg:y="0cm" svg:width="6cm"><draw:text-box fo:min-height="1cm"><text:p><text:span text:style-name="T1">[title]</text:span></text:p></draw:text-box></draw:frame></text:p>"#;
    let d = from_parts(body, auto, "", "");
    let (_, bytes) = again(&d);
    let c = part(&bytes, "content.xml");
    assert!(c.contains(r#"fo:language="ja""#) && c.contains(r#"fo:country="JP""#), "{c}");
}

#[test]
fn an_empty_heading_of_a_style_of_the_file_is_not_written_under_heading_n() {
    let styles = r#"<style:style style:name="Subtitle" style:family="paragraph"><style:paragraph-properties fo:margin-top="0pt"/></style:style><style:style style:name="Heading_20_1" style:family="paragraph" style:default-outline-level="1"/>"#;
    let body = r#"<text:h text:style-name="Subtitle" text:outline-level="2"/><text:h text:style-name="Heading_20_1" text:outline-level="1"/><text:h text:style-name="Subtitle" text:outline-level="2">text</text:h>"#;
    let d = built(body, "", styles);
    let ids: Vec<Option<&str>> = d.blocks.iter().filter_map(|b| if let typeset::Block::Para(p) = b { Some(p.style_id.as_deref()) } else { None }).collect();
    assert_eq!(ids, [Some("Subtitle"), None, Some("Subtitle")]);
    let (_, bytes) = again(&d);
    let c = part(&bytes, "content.xml");
    // The headings stand on the styles the file gave them, not on Heading N of their level (the
    // height of an empty line depends on it)
    // (An empty heading that says nothing over its style is written as the file had it: the style
    // alone, with no automatic style and no marker)
    assert_eq!(c.matches(r#"style:parent-style-name="Subtitle""#).count(), 0, "{c}");
    assert_eq!(c.matches(r#"<text:h text:style-name="Subtitle""#).count(), 2, "{c}");
    assert!(!c.contains("marker-style-name"), "{c}");
    assert_eq!(c.matches(r#"<text:h text:style-name="Heading_20_1""#).count(), 1, "{c}");
    assert!(!c.contains("Heading_20_2") && !c.contains(r#"style:parent-style-name="Heading""#), "{c}");
}

// ---- named styles ------------------------------------------------------------------------

const STYLES: &str = concat!(
    r#"<style:style style:name="Standard" style:family="paragraph" style:class="text"/>"#,
    r##"<style:style style:name="Text_20_body" style:display-name="Text body" style:family="paragraph" style:parent-style-name="Standard" style:next-style-name="Text_20_body" style:class="text"><style:paragraph-properties fo:margin-top="0cm" fo:margin-bottom="0.5cm" fo:line-height="120%"/><style:text-properties fo:font-size="11pt" fo:color="#223344"/></style:style>"##,
    r#"<style:style style:name="Heading_20_1" style:display-name="Heading 1" style:family="paragraph" style:parent-style-name="Standard" style:next-style-name="Text_20_body" style:default-outline-level="1" style:list-style-name="" style:class="text"><style:paragraph-properties fo:margin-top="1cm" fo:margin-bottom="0.3cm" fo:keep-with-next="always"/><style:text-properties fo:font-size="20pt" fo:font-weight="bold"/></style:style>"#,
    r##"<style:style style:name="Strong_20_Emphasis" style:display-name="Strong Emphasis" style:family="text"><style:text-properties fo:font-weight="bold" fo:color="#aa0000"/></style:style>"##,
    r#"<text:list-style style:name="Numbering_20_123" style:display-name="Numbering 123"><text:list-level-style-number text:level="1" style:num-format="1"/></text:list-style>"#
);

const NAMED_BODY: &str = concat!(
    r#"<text:h text:style-name="Heading_20_1" text:outline-level="1">Title</text:h>"#,
    r#"<text:p text:style-name="Text_20_body">plain <text:span text:style-name="Strong_20_Emphasis">strong</text:span> text</text:p>"#,
    r#"<text:p text:style-name="P1">own margin and not bold</text:p>"#,
    r#"<text:p text:style-name="Text_20_body"><text:span text:style-name="T1">own colour</text:span></text:p>"#
);

const NAMED_AUTO: &str = concat!(
    r#"<style:style style:name="P1" style:family="paragraph" style:parent-style-name="Text_20_body"><style:paragraph-properties fo:margin-top="1cm" fo:margin-bottom="0.5cm"/><style:text-properties fo:font-weight="bold"/></style:style>"#,
    r##"<style:style style:name="T1" style:family="text"><style:text-properties fo:color="#00aa00"/></style:style>"##
);

fn named_doc() -> Document {
    built(NAMED_BODY, NAMED_AUTO, STYLES)
}

#[test]
fn the_named_styles_of_an_odt_are_held_by_the_model_with_their_names() {
    let d = named_doc();
    let by = |id: &str| d.styles.iter().find(|s| s.id == id).unwrap_or_else(|| panic!("no style {id}"));
    let body = by("Text_20_body");
    assert_eq!((body.kind.as_str(), body.name.as_str()), ("paragraph", "Text body"));
    assert_eq!((body.based_on.as_deref(), body.next.as_deref()), (Some("Standard"), Some("Text_20_body")));
    assert!(body.odf.as_ref().is_some_and(|o| o.xml.contains(r#"fo:margin-bottom="0.5cm""#) && o.xml.contains("fo:line-height")));
    let h = by("Heading_20_1");
    assert_eq!((h.name.as_str(), h.outline, h.next.as_deref()), ("Heading 1", Some(1), Some("Text_20_body")));
    assert_eq!((by("Strong_20_Emphasis").kind.as_str(), by("Strong_20_Emphasis").name.as_str()), ("character", "Strong Emphasis"));
    assert_eq!(by("Numbering_20_123").kind, "numbering");
    // A style that has no display name has the name decoded
    assert_eq!(by("Standard").name, "Standard");
    // The paragraphs and runs name theirs; a heading of Heading N is named by its level
    let ps = paras_of(&d);
    assert_eq!(ps[0].style_id, None);
    assert_eq!(ps[1].style_id.as_deref(), Some("Text_20_body"));
    assert_eq!(ps[2].style_id.as_deref(), Some("Text_20_body"));
    assert_eq!(ps[1].runs[1].fmt.style_id.as_deref(), Some("Strong_20_Emphasis"));
    assert_eq!(ps[3].runs[0].fmt.style_id, None);
}

#[test]
fn the_named_styles_come_back_with_their_definitions_and_the_paragraphs_say_only_what_is_theirs() {
    let d = named_doc();
    let (b, bytes) = again(&d);
    // The same styles, with the same definitions
    let key = |d: &Document| d.styles.iter().map(|s| (s.id.clone(), s.name.clone(), s.kind.clone(), s.based_on.clone(), s.next.clone(), s.outline, s.odf.as_ref().map(|o| o.xml.clone()))).collect::<Vec<_>>();
    assert_eq!(key(&d), key(&b));
    // The same paragraphs and runs
    assert_same(&d, &b);
    let st = part(&bytes, "styles.xml");
    assert!(st.contains(r#"<style:style style:name="Text_20_body" style:display-name="Text body" style:family="paragraph" style:parent-style-name="Standard" style:next-style-name="Text_20_body" style:class="text">"#), "{st}");
    assert!(st.contains(r#"fo:margin-bottom="0.5cm" fo:line-height="120%""#) && st.contains(r#"<style:style style:name="Strong_20_Emphasis" style:display-name="Strong Emphasis" style:family="text">"#), "{st}");
    assert!(st.contains(r#"style:default-outline-level="1""#) && st.contains(r#"<text:list-style style:name="Numbering_20_123""#), "{st}");
    // The paragraphs name the file's styles; the ones that agree with their style have no
    // automatic style, the others have the differences only
    let c = part(&bytes, "content.xml");
    assert!(c.contains(r#"<text:h text:style-name="Heading_20_1""#), "{c}");
    assert!(c.contains(r#"<text:p text:style-name="Text_20_body">plain <text:span text:style-name="Strong_20_Emphasis">strong</text:span> text</text:p>"#), "{c}");
    let auto = &c[c.find("<office:automatic-styles>").unwrap()..c.find("</office:automatic-styles>").unwrap()];
    // P1 and the colour: margin-top 1cm is 28.346pt, and the weight and colour are said once
    assert!(auto.contains(r#"style:parent-style-name="Text_20_body""#), "{auto}");
    assert!(!auto.contains("line-height") && !auto.contains("font-size"), "{auto}");
    assert!(auto.contains(r##"fo:color="#00aa00""##) && auto.contains(r#"fo:font-weight="bold""#), "{auto}");
    assert!(!auto.contains("223344"), "{auto}");
}

#[test]
fn a_paragraph_that_turns_off_what_its_style_says_says_so() {
    // The style is bold with a coloured text; this paragraph is not
    let styles = r##"<style:style style:name="Loud" style:family="paragraph"><style:paragraph-properties fo:text-align="center" fo:keep-with-next="always"/><style:text-properties fo:font-weight="bold" fo:font-style="italic" fo:color="#ff0000"/></style:style>"##;
    let auto = r#"<style:style style:name="P1" style:family="paragraph" style:parent-style-name="Loud"><style:paragraph-properties fo:text-align="start" fo:keep-with-next="auto"/><style:text-properties fo:font-weight="normal" fo:font-style="normal" style:use-window-font-color="true"/></style:style>"#;
    let d = built(r#"<text:p text:style-name="P1">quiet</text:p><text:p text:style-name="Loud">loud</text:p>"#, auto, styles);
    // (The paragraphs hold what they say over their style; the style is put under them)
    let flat = typeset::theme::flatten_odf(&d);
    let ps = paras_of(&flat);
    assert!(!ps[0].runs[0].fmt.bold && !ps[0].runs[0].fmt.italic && ps[0].align == typeset::Align::Left);
    assert!(ps[1].runs[0].fmt.bold && ps[1].runs[0].fmt.italic && ps[1].align == typeset::Align::Center);
    // The first one turns off what its style says: it states so; the second says nothing itself
    assert!(paras_of(&d)[0].runs[0].fmt.explicit.bold && paras_of(&d)[0].runs[0].fmt.explicit.italic);
    assert!(!paras_of(&d)[1].runs[0].fmt.explicit.bold && !paras_of(&d)[1].runs[0].fmt.bold && !paras_of(&d)[1].align_explicit);
    let (b, bytes) = again(&d);
    assert_same(&d, &b);
    let c = part(&bytes, "content.xml");
    assert!(c.contains(r#"fo:font-weight="normal""#) && c.contains(r#"fo:font-style="normal""#) && c.contains(r#"fo:keep-with-next="auto""#) && c.contains(r#"fo:text-align="start""#), "{c}");
    assert!(c.contains(r#"<text:p text:style-name="Loud">loud</text:p>"#), "{c}");
}

#[test]
fn a_style_is_defined_once_and_the_paragraphs_only_name_it() {
    // A change of the style in the written file (in LibreOffice) reaches every paragraph of it:
    // the definition is in one place (`styles.xml`), the paragraphs only name it
    let d = named_doc();
    let (_, bytes) = again(&d);
    let c = part(&bytes, "content.xml");
    assert_eq!(c.matches(r#"text:style-name="Text_20_body""#).count(), 2, "{c}");
    let st = part(&bytes, "styles.xml");
    assert_eq!(st.matches("fo:line-height=\"120%\"").count(), 1, "{st}");
}

// ---- the styles of a docx --------------------------------------------------------------

fn docx_model() -> Document {
    use typeset::{Align, Block, CharFormat, Paragraph, Run, StyleInfo, StyleLook, StyleParaLook};
    let mut d = Document::default();
    d.size_pt = Some(11.0);
    d.font_latin = Some("Calibri".into());
    d.styles = vec![
        StyleInfo { id: "Normal".into(), name: "Normal".into(), kind: "paragraph".into(), default: true, ..Default::default() },
        StyleInfo {
            id: "Heading1".into(),
            name: "heading 1".into(),
            kind: "paragraph".into(),
            based_on: Some("Normal".into()),
            next: Some("Normal".into()),
            look: StyleLook { bold: Some(true), size_pt: Some(16.0), color: Some("365F91".into()), ..Default::default() },
            para: StyleParaLook { space_before_pt: Some(24.0), keep_next: Some(true), ..Default::default() },
            ..Default::default()
        },
        StyleInfo {
            id: "BodyText".into(),
            name: "Body Text".into(),
            kind: "paragraph".into(),
            based_on: Some("Normal".into()),
            para: StyleParaLook { align: Some(Align::Justify), space_after_pt: Some(6.0), ..Default::default() },
            ..Default::default()
        },
        StyleInfo { id: "MyNote".into(), name: "My Note".into(), kind: "paragraph".into(), based_on: Some("BodyText".into()), look: StyleLook { italic: Some(true), ..Default::default() }, ..Default::default() },
        StyleInfo { id: "Strong".into(), name: "Strong".into(), kind: "character".into(), look: StyleLook { bold: Some(true), ..Default::default() }, ..Default::default() },
    ];
    let para = |id: &str, text: &str, f: CharFormat| Paragraph {
        style_id: Some(id.into()),
        runs: vec![Run { text: text.into(), size_pt: Some(11.0), font: Some("Calibri".into()), fmt: f }],
        ..Default::default()
    };
    let mut h = para("Heading1", "Title", CharFormat { bold: true, ..Default::default() });
    h.style = typeset::ParaStyle::Heading(1);
    h.runs[0].size_pt = Some(16.0);
    h.runs[0].fmt.color = Some("365F91".into());
    h.space_before_pt = 24.0;
    h.before_explicit = true;
    h.keep_next = Some(true);
    let mut b = para("BodyText", "justified", CharFormat::default());
    b.align = Align::Justify;
    b.space_after_pt = 6.0;
    b.after_explicit = true;
    let mut s = para("BodyText", "strong", CharFormat { bold: true, style_id: Some("Strong".into()), ..Default::default() });
    s.align = Align::Justify;
    s.space_after_pt = 6.0;
    s.after_explicit = true;
    // A body paragraph that is centred over its style
    let mut c = para("BodyText", "centred", CharFormat::default());
    c.align = Align::Center;
    c.space_after_pt = 6.0;
    c.after_explicit = true;
    d.blocks = vec![Block::Para(h), Block::Para(b), Block::Para(s), Block::Para(c)];
    d
}

#[test]
fn the_styles_of_a_docx_are_written_as_named_styles_with_the_names_libreoffice_gives_them() {
    let d = docx_model();
    let (bytes, _) = super::write_bytes(&d).expect("write");
    let st = part(&bytes, "styles.xml");
    assert!(st.contains(r#"<style:style style:name="Heading_20_1" style:display-name="Heading 1" style:family="paragraph" style:parent-style-name="Standard" style:next-style-name="Standard" style:default-outline-level="1" style:list-style-name="">"#), "{st}");
    assert!(st.contains(r#"fo:margin-top="24pt""#) && st.contains(r#"fo:keep-with-next="always""#) && st.contains(r#"fo:font-size="16pt""#) && st.contains(r##"fo:color="#365f91""##), "{st}");
    assert!(st.contains(r#"<style:style style:name="Text_20_body" style:display-name="Text body" style:family="paragraph" style:parent-style-name="Standard">"#), "{st}");
    assert!(st.contains(r#"fo:text-align="justify""#) && st.contains(r#"fo:margin-bottom="6pt""#), "{st}");
    assert!(st.contains(r#"<style:style style:name="My_20_Note" style:display-name="My Note" style:family="paragraph" style:parent-style-name="Text_20_body">"#), "{st}");
    assert!(st.contains(r#"<style:style style:name="Strong_20_Emphasis" style:display-name="Strong Emphasis" style:family="text">"#), "{st}");
    // Heading 1 is defined once, by the docx's definition (the fixed set has none of it)
    assert_eq!(st.matches(r#"style:name="Heading_20_1""#).count(), 1, "{st}");
    // The paragraphs stand on them and say what is theirs
    let c = part(&bytes, "content.xml");
    assert!(c.contains(r#"<text:h text:style-name="Heading_20_1" text:outline-level="1">"#), "{c}");
    assert!(c.contains(r#"<text:p text:style-name="Text_20_body">justified</text:p>"#), "{c}");
    assert!(c.contains(r#"<text:span text:style-name="Strong_20_Emphasis">strong</text:span>"#), "{c}");
    assert!(c.contains(r#"style:parent-style-name="Text_20_body"><style:paragraph-properties fo:text-align="center"/>"#), "{c}");
    // and the odt reads back with the same styles
    let (b, _) = super::read(std::io::Cursor::new(&bytes)).expect("read");
    for (id, name) in [("Heading_20_1", "Heading 1"), ("Text_20_body", "Text body"), ("My_20_Note", "My Note")] {
        assert!(b.styles.iter().any(|s| s.id == id && s.name == name), "{id}");
    }
    assert_eq!(b.styles.iter().find(|s| s.id == "My_20_Note").and_then(|s| s.based_on.as_deref()), Some("Text_20_body"));
}

/// **A named style edited in the model reaches its paragraphs**, on the page and in the saved file
/// (`StyleInfo::look` and `para` are what the style states; the paragraphs hold what they say over it).
#[test]
fn a_named_style_that_is_edited_changes_its_paragraphs_on_the_page_and_in_the_saved_file() {
    let mut d = named_doc();
    {
        let s = d.styles.iter_mut().find(|s| s.id == "Text_20_body").expect("style");
        // As the file has it: 0.5cm below, 120% lines, 11pt, colour 223344
        assert_eq!(s.para.line_spacing, Some(1.2));
        assert_eq!(s.look.size_pt, Some(11.0));
        s.para.space_after_pt = Some(20.0);
        s.para.align = Some(typeset::Align::Center);
        s.para.left_twips = Some(600);
        s.look.size_pt = Some(14.0);
        s.look.bold = Some(true);
        s.look.color = Some("112233".into());
    }
    let on_page = |d: &Document| -> Vec<(f32, typeset::Align, i32, Option<f32>, bool, Option<String>)> {
        let c = typeset::theme::compose(d, &typeset::theme::default_theme());
        paras_of(&c).iter().map(|p| (p.space_after_pt, p.align, p.left_twips, p.runs[0].size_pt, p.runs[0].fmt.bold, p.runs[0].fmt.color.clone())).collect()
    };
    let now = on_page(&d);
    // The heading is on another style: nothing changes
    assert!((now[0].0 - 0.3 * 28.346457).abs() < 0.01);
    // The three paragraphs of Text body: the one that says its own margin keeps its margin above
    // (and the space below, which it only has from the style, follows the edit)
    for k in 1..4 {
        assert_eq!(now[k].0, 20.0, "paragraph {k}");
        assert_eq!(now[k].1, typeset::Align::Center, "paragraph {k}");
        assert_eq!(now[k].2, 600, "paragraph {k}");
        assert_eq!(now[k].3, Some(14.0), "paragraph {k}");
        assert!(now[k].4, "paragraph {k}");
    }
    // The run that says its own colour keeps it; the others follow the style
    assert_eq!(now[3].5.as_deref(), Some("00AA00"));
    assert_eq!(now[1].5.as_deref(), Some("112233"));
    assert_eq!(now[2].5.as_deref(), Some("112233"));
    let c = typeset::theme::compose(&d, &typeset::theme::default_theme());
    assert_eq!(paras_of(&c)[1].runs[1].fmt.color.as_deref(), Some("AA0000"), "the strong run keeps the colour of its character style");
    // Saved: the definition of the style has the new values; the paragraphs do not repeat them
    let (b, bytes) = again(&d);
    let st = part(&bytes, "styles.xml");
    let def = &st[st.find(r#"style:name="Text_20_body""#).unwrap()..];
    let def = &def[..def.find("</style:style>").unwrap()];
    assert!(def.contains(r#"fo:margin-bottom="20pt""#) && def.contains(r#"fo:text-align="center""#) && def.contains(r#"fo:font-size="14pt""#), "{def}");
    assert!(def.contains(r#"fo:font-weight="bold""#) && def.contains(r##"fo:color="#112233""##) && def.contains(r#"fo:margin-left="30pt""#), "{def}");
    assert!(def.contains(r#"fo:line-height="120%""#), "what the style says besides stays: {def}");
    let c = part(&bytes, "content.xml");
    assert!(c.contains(r#"<text:p text:style-name="Text_20_body">"#) && !c.contains("112233"), "{c}");
    // Read again, it is the same: the style and what is on the page
    let s2 = b.styles.iter().find(|s| s.id == "Text_20_body").expect("style");
    let s1 = d.styles.iter().find(|s| s.id == "Text_20_body").expect("style");
    assert_eq!((s2.para.space_after_pt, s2.para.align, s2.para.left_twips), (s1.para.space_after_pt, s1.para.align, s1.para.left_twips));
    assert_eq!((s2.look.size_pt, s2.look.bold, s2.look.color.clone()), (s1.look.size_pt, s1.look.bold, s1.look.color.clone()));
    assert_eq!(on_page(&b), now);
    // A style that was not touched is written as it was
    let h = |d: &Document| d.styles.iter().find(|s| s.id == "Heading_20_1").and_then(|s| s.odf.as_ref().map(|o| o.xml.clone()));
    assert_eq!(h(&d), h(&b));
}

// ---- the groups that a style states and a paragraph states over it ---------------------------

/// A body of two paragraphs on the style `Base`, and a third that states `own` over it
fn grouped(style_props: &str, own: &str) -> Document {
    let styles = format!(r##"<style:style style:name="Base" style:family="paragraph" style:parent-style-name="Standard">{style_props}</style:style>"##);
    let auto = format!(r##"<style:style style:name="P1" style:family="paragraph" style:parent-style-name="Base">{own}</style:style>"##);
    built(r#"<text:p text:style-name="Base">a</text:p><text:p text:style-name="Base">b</text:p><text:p text:style-name="P1">c</text:p>"#, &auto, &styles)
}

fn base_def(bytes: &[u8]) -> String {
    let st = part(bytes, "styles.xml");
    let def = &st[st.find(r#"style:name="Base""#).expect("Base")..];
    def[..def.find("</style:style>").expect("end")].to_string()
}

#[test]
fn the_tab_stops_of_a_style_reach_its_paragraphs_and_the_paragraph_that_lists_its_own_keeps_them() {
    let mut d = grouped(
        r#"<style:paragraph-properties><style:tab-stops><style:tab-stop style:position="5cm"/></style:tab-stops></style:paragraph-properties>"#,
        r#"<style:paragraph-properties><style:tab-stops><style:tab-stop style:position="8cm" style:type="right"/></style:tab-stops></style:paragraph-properties>"#,
    );
    // The paragraphs on the style hold no list; the one that lists its own holds all of it
    let ps = paras_of(&d);
    assert!(ps[0].tab_stops.is_empty() && !ps[0].tabs_explicit);
    assert!(ps[2].tabs_explicit && ps[2].tab_stops.len() == 1 && ps[2].tab_stops[0].kind == typeset::TabKind::Right);
    let on_page = |d: &Document| -> Vec<Vec<(i32, typeset::TabKind)>> {
        let c = typeset::theme::compose(d, &typeset::theme::default_theme());
        paras_of(&c).iter().map(|p| p.tab_stops.iter().map(|t| (t.twips, t.kind)).collect()).collect()
    };
    assert_eq!(on_page(&d)[0], vec![(2835, typeset::TabKind::Left)]);
    assert_eq!(on_page(&d)[2][0].0, 4535);
    // Edited: the stop moves for the two, the third keeps its own
    d.styles.iter_mut().find(|s| s.id == "Base").unwrap().para.tab_stops = vec![typeset::TabStop { twips: 3000, kind: typeset::TabKind::Center, leader: Some('.') }];
    let now = on_page(&d);
    assert_eq!(now[0], vec![(3000, typeset::TabKind::Center)]);
    assert_eq!(now[1], now[0]);
    assert_eq!(now[2][0].0, 4535);
    let (b, bytes) = again(&d);
    let def = base_def(&bytes);
    assert!(def.contains(r#"style:position="150pt""#) && def.contains(r#"style:type="center""#) && !def.contains("5cm"), "{def}");
    let c = part(&bytes, "content.xml");
    assert_eq!(c.matches("style:tab-stop ").count(), 1, "only the paragraph that lists its own writes them: {c}");
    assert_eq!(on_page(&b), now);
}

#[test]
fn the_line_breaking_rules_of_a_style_reach_its_paragraphs_and_a_paragraph_can_say_otherwise() {
    let mut d = grouped(
        r#"<style:paragraph-properties style:line-break="normal" style:punctuation-wrap="simple" style:text-autospace="none"/>"#,
        r#"<style:paragraph-properties style:line-break="strict" style:text-autospace="ideograph-alpha"/>"#,
    );
    let flags = |d: &Document| -> Vec<(Option<bool>, Option<bool>, Option<bool>)> {
        let c = typeset::theme::compose(d, &typeset::theme::default_theme());
        paras_of(&c).iter().map(|p| (p.flags.kinsoku, p.flags.overflow_punct, p.auto_space_de)).collect()
    };
    assert_eq!(paras_of(&d)[0].flags.kinsoku, None);
    assert_eq!(flags(&d), vec![(Some(false), Some(false), Some(false)), (Some(false), Some(false), Some(false)), (Some(true), Some(false), None)]);
    d.styles.iter_mut().find(|s| s.id == "Base").unwrap().para.flags.kinsoku = Some(true);
    d.styles.iter_mut().find(|s| s.id == "Base").unwrap().para.flags.overflow_punct = None;
    let now = flags(&d);
    assert_eq!(now[0].0, Some(true));
    assert_eq!(now[1], now[0]);
    let (b, bytes) = again(&d);
    let def = base_def(&bytes);
    assert!(def.contains(r#"style:line-break="strict""#) && !def.contains("punctuation-wrap") && def.contains(r#"style:text-autospace="none""#), "{def}");
    assert_eq!(flags(&b), now);
}

#[test]
fn the_borders_of_a_style_reach_its_paragraphs_and_a_paragraph_that_says_none_keeps_none() {
    let mut d = grouped(
        r##"<style:paragraph-properties fo:border-bottom="1pt solid #000000" fo:padding="2pt"/>"##,
        r#"<style:paragraph-properties fo:border="none"/>"#,
    );
    let on_page = |d: &Document| -> Vec<(bool, bool, f32)> {
        let c = typeset::theme::compose(d, &typeset::theme::default_theme());
        paras_of(&c).iter().map(|p| (p.border.bottom, p.border.top, p.border.space_pt)).collect()
    };
    assert!(!paras_of(&d)[0].border.present() && !paras_of(&d)[0].border_explicit);
    assert!(paras_of(&d)[2].border_explicit);
    assert_eq!(on_page(&d), vec![(true, false, 2.0), (true, false, 2.0), (false, false, 0.0)]);
    // Edited: all four sides, 3pt inside; the paragraph that says none still says none
    let b4 = typeset::ParaBorder { top: true, bottom: true, left: true, right: true, w_pt: 2.0, space_pt: 3.0, ..Default::default() };
    d.styles.iter_mut().find(|s| s.id == "Base").unwrap().para.border = Some(b4);
    let now = on_page(&d);
    assert_eq!(now, vec![(true, true, 3.0), (true, true, 3.0), (false, false, 0.0)]);
    let (b, bytes) = again(&d);
    let def = base_def(&bytes);
    assert!(def.contains(r#"fo:border-top="2pt solid #000000""#) && def.contains(r#"fo:padding="3pt""#) && def.contains("fo:border-left"), "{def}");
    let c = part(&bytes, "content.xml");
    assert!(c.contains(r#"fo:border-top="none""#), "the paragraph takes the border back: {c}");
    assert_eq!(on_page(&b), now);
}

#[test]
fn the_language_of_a_style_reaches_its_runs_and_a_run_can_say_the_default() {
    let styles = r##"<style:style style:name="Base" style:family="paragraph" style:parent-style-name="Standard"><style:text-properties fo:language="de" fo:country="DE" style:language-asian="zh" style:country-asian="CN"/></style:style>"##;
    let auto = r##"<style:style style:name="T1" style:family="text"><style:text-properties fo:language="en" fo:country="US"/></style:style>"##;
    let mut d = built(r#"<text:p text:style-name="Base">a<text:span text:style-name="T1">b</text:span>字</text:p>"#, auto, styles);
    let langs = |d: &Document| -> Vec<Option<String>> {
        let c = typeset::theme::compose(d, &typeset::theme::default_theme());
        paras_of(&c)[0].runs.iter().map(|r| r.fmt.lang.clone()).collect()
    };
    // The first run takes the style's; the second says American English over it (the default is held
    // when it is said over a style); the East Asian one takes the style's
    let held: Vec<Option<String>> = paras_of(&d)[0].runs.iter().map(|r| r.fmt.lang.clone()).collect();
    assert_eq!(held, vec![None, Some("en-US".to_string()), None]);
    assert_eq!(langs(&d), vec![Some("de-DE".to_string()), Some("en-US".to_string()), Some("zh-CN".to_string())]);
    {
        let l = &mut d.styles.iter_mut().find(|s| s.id == "Base").unwrap().look;
        l.lang = Some("fr-FR".into());
        l.lang_asian = Some("ko-KR".into());
    }
    let now = langs(&d);
    assert_eq!(now, vec![Some("fr-FR".to_string()), Some("en-US".to_string()), Some("ko-KR".to_string())]);
    let (b, bytes) = again(&d);
    let def = base_def(&bytes);
    assert!(def.contains(r#"fo:language="fr""#) && def.contains(r#"fo:country="FR""#) && def.contains(r#"style:language-asian="ko""#) && !def.contains("de"), "{def}");
    assert_eq!(langs(&b), now);
}

#[test]
fn a_line_height_stated_by_the_nearer_style_replaces_the_one_of_the_farther_style() {
    // The line height is one item of LibreOffice's: a child that says "at least" does not keep the
    // proportional height of its parent (checked in LibreOffice 25.2: the lines of the child were
    // single spaced under a parent of 200%)
    let styles = r##"<style:style style:name="Parent" style:family="paragraph" style:parent-style-name="Standard"><style:paragraph-properties fo:line-height="200%"/></style:style><style:style style:name="Child" style:family="paragraph" style:parent-style-name="Parent"><style:paragraph-properties style:line-height-at-least="0.5cm"/></style:style>"##;
    let d = built(r#"<text:p text:style-name="Parent">a</text:p><text:p text:style-name="Child">b</text:p>"#, "", styles);
    let c = typeset::theme::compose(&d, &typeset::theme::default_theme());
    let ps = paras_of(&c);
    assert_eq!((ps[0].line_spacing, ps[0].line_pt), (2.0, None));
    assert_eq!(ps[1].line_spacing, 0.0);
    assert!(matches!(ps[1].line_pt, Some((v, false)) if (v - 14.15).abs() < 0.001), "{:?}", ps[1].line_pt);
    // and the file written says it as it was
    let (b, _) = again(&d);
    let c = typeset::theme::compose(&b, &typeset::theme::default_theme());
    assert_eq!(paras_of(&c)[1].line_pt.map(|p| p.1), Some(false));
}

/// A Fontwork shape is shown as plain text: the size fits the box on one line (the size of
/// its text style is ignored, as LibreOffice does), the letters in the colour of a visible stroke
/// (else the fill colour), no fill and no line on the box
#[test]
fn a_fontwork_shape_shows_its_text_with_the_stroke_else_the_fill_as_text_colour() {
    let geo = r##"<draw:enhanced-geometry draw:type="fontwork-plain-text" draw:text-path="true" svg:viewBox="0 0 21600 21600" draw:enhanced-path="M 0 0 L 21600 0 21600 21600 0 21600 0 0 Z N"/>"##;
    let auto = r##"<style:style style:name="fw" style:family="graphic"><style:graphic-properties draw:fill="solid" draw:fill-color="#c00000" draw:stroke="solid" svg:stroke-color="#000000"/></style:style><style:style style:name="ts" style:family="paragraph"><style:text-properties fo:font-size="32pt"/></style:style>"##;
    let shape = |ts: &str, h: &str| format!(r##"<text:p>x<draw:custom-shape text:anchor-type="paragraph" draw:style-name="fw"{ts} svg:width="8cm" svg:height="{h}" svg:x="1cm" svg:y="1cm"><text:p>見積書</text:p>{geo}</draw:custom-shape></text:p>"##);
    let anchors = |d: &Document| d.paragraphs().flat_map(|p| p.anchors.iter().cloned()).collect::<Vec<_>>().join("");
    // 8 cm x 2 cm: the height gives 0.8 x 56.7 pt = 45.4 pt, the width allows 71.8 pt. The 32 pt of
    // the text style is not used
    let a = anchors(&built(&shape(r#" draw:text-style-name="ts""#, "2cm"), auto, ""));
    assert!(a.contains("見積書"), "{a}");
    // the stroke is visible (solid, #000000): the letters take its colour, not the fill's
    assert!(a.contains(r#"<w:sz w:val="91""#) && a.contains(r#"w:val="000000""#) && !a.contains("C00000"), "{a}");
    assert!(a.contains("<a:noFill/>") && a.contains("<a:ln><a:noFill/></a:ln>") && a.contains(r#"<w:jc w:val="center""#), "{a}");
    // With no style the size is the same
    let a = anchors(&built(&shape("", "2cm"), auto, ""));
    assert!(a.contains(r#"<w:sz w:val="91""#), "{a}");
    // No stroke (draw:stroke="none"): the fill colour
    let none = auto.replace(r#"draw:stroke="solid""#, r#"draw:stroke="none""#);
    let a = anchors(&built(&shape("", "2cm"), &none, ""));
    assert!(a.contains(r#"w:val="C00000""#), "{a}");
    // A stroke without a stroke-color gives no colour: the fill
    let nocol = auto.replace(r##" svg:stroke-color="#000000""##, "");
    let a = anchors(&built(&shape("", "2cm"), &nocol, ""));
    assert!(a.contains(r#"w:val="C00000""#), "{a}");
}

/// A Fontwork shape with a large style size in a small box gets a size that fits the box on
/// one line; bold and italic come from the text style
#[test]
fn a_fontwork_shape_in_a_small_box_is_fitted_to_the_box_and_takes_bold_from_its_style() {
    let geo = r##"<draw:enhanced-geometry draw:type="fontwork-plain-text" draw:text-path="true" svg:viewBox="0 0 21600 21600" draw:enhanced-path="M 0 0 L 21600 0 21600 21600 0 21600 0 0 Z N"/>"##;
    let auto = r##"<style:style style:name="fw" style:family="graphic"><style:graphic-properties draw:fill="solid" draw:fill-color="#ff8000"/></style:style><style:style style:name="ts" style:family="paragraph"><style:text-properties fo:font-size="32pt" fo:font-weight="bold" fo:font-style="italic"/></style:style>"##;
    let body = format!(r##"<text:p>x<draw:custom-shape text:anchor-type="paragraph" draw:style-name="fw" draw:text-style-name="ts" svg:width="2.631cm" svg:height="0.585cm" svg:x="1cm" svg:y="1cm"><text:p>フォントワーク</text:p>{geo}</draw:custom-shape></text:p>"##);
    let d = built(&body, auto, "");
    let a = d.paragraphs().flat_map(|p| p.anchors.iter().cloned()).collect::<Vec<_>>().join("");
    // 7 full-width characters in 74.6 pt x 0.95: 10.1 pt, one line (the 32 pt of the style would
    // wrap into four lines and run out of the box)
    assert!(a.contains(r#"<w:sz w:val="20""#), "{a}");
    assert!(a.contains("<w:b/>") && a.contains("<w:i/>"), "{a}");
    // A save writes the text as the file had it: no size and no colour were added to it
    let (_, bytes) = again(&d);
    let c = part(&bytes, "content.xml");
    assert!(c.contains("フォントワーク") && c.contains(r#"draw:text-path="true""#), "{c}");
    let auto_styles = &c[c.find("<office:automatic-styles>").unwrap()..c.find("</office:automatic-styles>").unwrap()];
    assert!(!auto_styles.contains("font-size") && !auto_styles.contains("fo:color"), "{auto_styles}");
}

/// A Fontwork shape (text art) of a received odt is written back with its
/// text path, its text and its fill, twice over
#[test]
fn a_fontwork_shape_is_written_back_with_its_text_path() {
    let body = r##"<text:p>x<draw:custom-shape text:anchor-type="paragraph" draw:style-name="fw" draw:text-style-name="ts" svg:width="8cm" svg:height="2cm" svg:x="1cm" svg:y="1cm"><text:p>見積書</text:p><draw:enhanced-geometry draw:type="fontwork-plain-text" draw:text-path="true" draw:text-path-mode="normal" svg:viewBox="0 0 21600 21600" draw:enhanced-path="M 0 0 L 21600 0 21600 21600 0 21600 0 0 Z N"/></draw:custom-shape></text:p>"##;
    let auto = r##"<style:style style:name="fw" style:family="graphic"><style:graphic-properties draw:fill="solid" draw:fill-color="#c00000" draw:stroke="none"/></style:style>"##;
    let d = built(body, auto, "");
    let mut book = d;
    for _ in 0..2 {
        let (b, bytes) = again(&book);
        let c = part(&bytes, "content.xml");
        assert!(c.contains(r#"draw:text-path="true""#) && c.contains(r#"draw:type="fontwork-plain-text""#), "{c}");
        assert!(c.contains("見積書"), "{c}");
        assert!(c.contains(r##"draw:fill-color="#c00000""##), "{c}");
        book = b;
    }
}

#[test]
fn a_group_of_shapes_is_written_as_a_group_of_custom_shapes_with_their_geometry() {
    let body = r##"<text:p><draw:g text:anchor-type="char" draw:z-index="0" draw:name="G1" draw:style-name="grp"><draw:custom-shape draw:name="bar" draw:style-name="sh" draw:text-style-name="ts" svg:width="0.024cm" svg:height="29.7cm" svg:x="-1.4cm" svg:y="0cm"><text:p/><draw:enhanced-geometry draw:type="ooxml-non-primitive" svg:viewBox="0 0 0 0" draw:enhanced-path="M 0 0 L 6235 0 6235 6858000 0 6858000 Z N"><draw:equation draw:name="f0" draw:formula="0*logwidth/6234"/></draw:enhanced-geometry></draw:custom-shape><draw:custom-shape draw:name="bar2" draw:style-name="sh" svg:width="1cm" svg:height="1cm" svg:x="3cm" svg:y="0cm"><svg:desc>d</svg:desc><text:p/><draw:enhanced-geometry draw:type="ooxml-rect"/></draw:custom-shape></draw:g></text:p>"##;
    let auto = r##"<style:style style:name="grp" style:family="graphic"><style:graphic-properties style:wrap="run-through" style:run-through="background" style:horizontal-pos="from-left" style:horizontal-rel="page-content" style:vertical-pos="top" style:vertical-rel="page"/></style:style><style:style style:name="sh" style:family="graphic"><style:graphic-properties draw:fill="solid" draw:fill-color="#ff0000" draw:stroke="none"/></style:style>"##;
    let d = built(body, auto, "");
    let (b, bytes) = again(&d);
    let c = part(&bytes, "content.xml");
    assert_eq!(c.matches("<draw:g ").count(), 1, "{c}");
    assert!(c.contains(r#"text:anchor-type="char""#) && c.contains(r#"draw:name="G1""#), "{c}");
    assert_eq!(c.matches("<draw:custom-shape ").count(), 2, "{c}");
    assert!(!c.contains("<draw:frame"), "{c}");
    assert!(c.contains(r#"draw:enhanced-path="M 0 0 L 6235 0 6235 6858000 0 6858000 Z N""#) && c.contains(r#"<draw:equation draw:name="f0""#), "{c}");
    assert!(c.contains(r##"draw:fill-color="#ff0000""##) && c.contains("<svg:desc>d</svg:desc>"), "{c}");
    // The shapes are in the group, and a second save writes the same
    let g = &c[c.find("<draw:g ").expect("group")..c.find("</draw:g>").expect("end")];
    assert_eq!(g.matches("<draw:custom-shape ").count(), 2, "{g}");
    let (_, bytes2) = again(&b);
    assert_eq!(part(&bytes2, "content.xml").matches("<draw:g ").count(), 1);
}

#[test]
fn the_drawing_resources_of_the_styles_come_back() {
    let styles = r##"<draw:gradient draw:name="Grad" draw:style="linear" draw:start-color="#000000" draw:end-color="#ffffff"/><draw:stroke-dash draw:name="Dash" draw:style="rect" draw:dots1="1" draw:dots1-length="0.2cm" draw:distance="0.1cm"/>"##;
    let d = built("<text:p>x</text:p>", "", styles);
    let (_, bytes) = again(&d);
    let s = part(&bytes, "styles.xml");
    assert!(s.contains(r#"<draw:gradient draw:name="Grad""#) && s.contains(r#"<draw:stroke-dash draw:name="Dash""#), "{s}");
}

#[test]
fn a_table_of_plain_widths_is_written_with_plain_widths() {
    // Shares of the columns make LibreOffice lay the columns out a little differently from the
    // widths of the file (f71d060c wrapped the lines of its columns), so a table that was read
    // with plain widths is written with plain widths, and one that fills the text keeps both
    let table = |w: &str| {
        format!(
            r#"<table:table table:style-name="T"><table:table-column table:style-name="C1"/><table:table-column table:style-name="C2"/><table:table-row><table:table-cell><text:p>a</text:p></table:table-cell><table:table-cell><text:p>b</text:p></table:table-cell></table:table-row></table:table>{w}"#
        )
    };
    let auto = r#"<style:style style:name="T" style:family="table"><style:table-properties style:width="10cm" table:align="left"/></style:style><style:style style:name="C1" style:family="table-column"><style:table-column-properties style:column-width="4cm"/></style:style><style:style style:name="C2" style:family="table-column"><style:table-column-properties style:column-width="6cm"/></style:style>"#;
    let d = built(&table(""), auto, "");
    let (_, bytes) = again(&d);
    let c = part(&bytes, "content.xml");
    assert!(c.contains("style:column-width=") && !c.contains("rel-column-width"), "{c}");
    assert!(c.contains(r#"table:align="left""#), "a table narrower than the text keeps its own width: {c}");
}

#[test]
fn a_style_that_states_no_tab_stops_cancels_those_of_its_parent() {
    let styles = r##"<style:style style:name="A" style:family="paragraph"><style:paragraph-properties><style:tab-stops><style:tab-stop style:position="5cm"/></style:tab-stops></style:paragraph-properties></style:style><style:style style:name="B" style:family="paragraph" style:parent-style-name="A"><style:paragraph-properties><style:tab-stops/></style:paragraph-properties></style:style><style:style style:name="C" style:family="paragraph" style:parent-style-name="A"/>"##;
    let d = built("<text:p>x</text:p>", "", styles);
    let a = d.style_chain("A").expect("A").1;
    let b = d.style_chain("B").expect("B").1;
    let c = d.style_chain("C").expect("C").1;
    assert_eq!(a.tab_stops.len(), 1);
    assert!(b.tab_stops.is_empty() && b.tabs_stated, "{b:?}");
    assert_eq!(c.tab_stops.len(), 1, "a style that says nothing keeps the parent's");
}

// ---- shapes that are edited after the file was read; nested groups; theme colours -------------

const MOVABLE: &str = r##"<text:p>before</text:p><text:p>x<draw:custom-shape draw:style-name="sh" draw:name="A" text:anchor-type="paragraph" draw:z-index="3" svg:x="1cm" svg:y="2cm" svg:width="3cm" svg:height="1cm"><text:p>old words</text:p><draw:enhanced-geometry draw:type="ooxml-rect"/></draw:custom-shape><draw:line draw:style-name="sh" draw:name="L" text:anchor-type="paragraph" svg:x1="0cm" svg:y1="0cm" svg:x2="4cm" svg:y2="2cm"><text:p/></draw:line></text:p>"##;
const MOVABLE_STYLES: &str = r##"<style:style style:name="sh" style:family="graphic"><style:graphic-properties draw:fill="solid" draw:fill-color="#ff0000" draw:stroke="solid" svg:stroke-color="#0000ff" svg:stroke-width="1pt" style:wrap="run-through" style:horizontal-pos="from-left" style:horizontal-rel="paragraph" style:vertical-pos="from-top" style:vertical-rel="paragraph" loext:marker="keep"/></style:style>"##;

/// The attribute of the first element of this name in the content
fn attr_of_elem(c: &str, elem: &str, attr: &str) -> String {
    let i = c.find(&format!("<{elem} ")).unwrap_or_else(|| panic!("no {elem} in {c}"));
    let e = c[i..].find('>').expect("end") + i;
    let seg = &c[i..e];
    let k = seg.find(&format!(" {attr}=\"")).unwrap_or_else(|| panic!("no {attr} in {seg}")) + attr.len() + 3;
    seg[k..seg[k..].find('"').expect("quote") + k].to_string()
}

#[test]
fn the_opacity_of_a_shape_is_read_for_the_fill_and_the_line() {
    let styles = MOVABLE_STYLES.replace(r#"draw:fill="solid""#, r#"draw:opacity="40%" draw:fill="solid""#).replace(r#"draw:stroke="solid""#, r#"svg:stroke-opacity="75%" draw:stroke="solid""#);
    let d = built(MOVABLE, &styles, "");
    let typeset::Block::Para(p) = &d.blocks[1] else { panic!("no paragraph") };
    let xml = &p.anchors[0];
    assert!(xml.contains(r#"<a:srgbClr val="FF0000"><a:alpha val="40000"/>"#), "{xml}");
    assert!(xml.contains(r#"<a:alpha val="75000"/></a:srgbClr></a:solidFill></a:ln>"#), "{xml}");
}

#[test]
fn a_shape_that_is_not_edited_is_written_as_the_file_had_it() {
    let d = built(MOVABLE, MOVABLE_STYLES, "");
    let (_, bytes) = again(&d);
    let c = part(&bytes, "content.xml");
    assert_eq!(attr_of_elem(&c, "draw:custom-shape", "svg:x"), "1cm", "{c}");
    assert_eq!(attr_of_elem(&c, "draw:custom-shape", "svg:width"), "3cm");
    assert_eq!(attr_of_elem(&c, "draw:custom-shape", "draw:z-index"), "3");
    assert_eq!(attr_of_elem(&c, "draw:line", "svg:x2"), "4cm");
    assert!(c.contains(r#"loext:marker="keep""#), "{c}");
}

#[test]
fn a_shape_that_is_moved_resized_or_given_new_text_is_written_from_the_model() {
    let mut d = built(MOVABLE, MOVABLE_STYLES, "");
    assert_eq!(d.drawings().len(), 2);
    let e = typeset::DrawingEdit { x_mm: Some(50.0), y_mm: Some(70.0), w_mm: Some(60.0), h_mm: Some(15.0), text: Some("new words".into()), at: None, wrap: None, format: None };
    assert!(d.edit_drawing(0, &e));
    let (b, bytes) = again(&d);
    let c = part(&bytes, "content.xml");
    assert_eq!(attr_of_elem(&c, "draw:custom-shape", "svg:x"), "50mm", "{c}");
    assert_eq!(attr_of_elem(&c, "draw:custom-shape", "svg:y"), "70mm");
    assert_eq!(attr_of_elem(&c, "draw:custom-shape", "svg:width"), "60mm");
    assert_eq!(attr_of_elem(&c, "draw:custom-shape", "svg:height"), "15mm");
    assert!(c.contains("new words") && !c.contains("old words"), "{c}");
    // What the model does not hold stays as the file had it, and the shape not touched too
    assert_eq!(attr_of_elem(&c, "draw:custom-shape", "draw:z-index"), "3");
    assert!(c.contains(r#"loext:marker="keep""#) && c.contains(r#"<draw:enhanced-geometry draw:type="ooxml-rect"/>"#), "{c}");
    assert_eq!(attr_of_elem(&c, "draw:line", "svg:x2"), "4cm");
    // The file written reads back as the model that was edited
    let info = b.drawings();
    assert_eq!((info[0].x_mm, info[0].y_mm, info[0].w_mm, info[0].h_mm), (50.0, 70.0, 60.0, 15.0));
    assert_eq!(info[0].text, "new words");
    // and a second save writes it the same
    let (_, bytes2) = again(&b);
    assert_eq!(attr_of_elem(&part(&bytes2, "content.xml"), "draw:custom-shape", "svg:x"), "50mm");
}

#[test]
fn a_line_that_is_moved_is_written_with_its_new_ends_and_a_deleted_shape_is_not_written() {
    let mut d = built(MOVABLE, MOVABLE_STYLES, "");
    assert!(d.edit_drawing(1, &typeset::DrawingEdit { x_mm: Some(10.0), y_mm: Some(20.0), ..Default::default() }));
    let (_, bytes) = again(&d);
    let c = part(&bytes, "content.xml");
    assert_eq!((attr_of_elem(&c, "draw:line", "svg:x1").as_str(), attr_of_elem(&c, "draw:line", "svg:x2").as_str()), ("10mm", "50mm"), "{c}");
    assert_eq!((attr_of_elem(&c, "draw:line", "svg:y1").as_str(), attr_of_elem(&c, "draw:line", "svg:y2").as_str()), ("20mm", "40mm"));
    assert!(d.delete_drawing(0));
    assert!(!d.delete_drawing(1));
    let (b, bytes) = again(&d);
    let c = part(&bytes, "content.xml");
    assert!(!c.contains("<draw:custom-shape") && c.contains("<draw:line"), "{c}");
    assert_eq!(b.drawings().len(), 1);
}

#[test]
fn the_fill_the_order_and_the_wrap_of_a_shape_come_from_the_model_when_they_were_edited() {
    let mut d = built(MOVABLE, MOVABLE_STYLES, "");
    for b in d.blocks.iter_mut() {
        if let typeset::Block::Para(p) = b {
            for a in p.anchors.iter_mut().filter(|a| a.contains("<wps:wsp")) {
                *a = a.replace(r#"<a:srgbClr val="FF0000"/>"#, r#"<a:srgbClr val="00FF00"/>"#).replace(r#"relativeHeight="251658243""#, r#"relativeHeight="251658250""#).replace("<wp:wrapNone/>", "<wp:wrapTopAndBottom/>");
            }
        }
    }
    let (_, bytes) = again(&d);
    let c = part(&bytes, "content.xml");
    let s = part(&bytes, "content.xml");
    let style = attr_of_elem(&c, "draw:custom-shape", "draw:style-name");
    let def = &s[s.find(&format!(r#"style:name="{style}""#)).expect("style")..];
    let def = &def[..def.find("</style:style>").expect("end")];
    assert!(def.contains(r##"draw:fill-color="#00ff00""##) && def.contains(r#"style:wrap="none""#), "{def}");
    assert!(def.contains(r##"svg:stroke-color="#0000ff""##), "the line was not edited: {def}");
    assert_eq!(attr_of_elem(&c, "draw:custom-shape", "draw:z-index"), "10", "{c}");
}

#[test]
fn a_shape_of_a_group_that_is_moved_stays_in_its_group() {
    let body = r##"<text:p><draw:g text:anchor-type="char" draw:name="G"><draw:custom-shape draw:name="a" draw:style-name="sh" svg:x="1cm" svg:y="1cm" svg:width="2cm" svg:height="2cm"><draw:enhanced-geometry draw:type="ooxml-rect"/></draw:custom-shape><draw:custom-shape draw:name="b" draw:style-name="sh" svg:x="5cm" svg:y="1cm" svg:width="2cm" svg:height="2cm"><draw:enhanced-geometry draw:type="ooxml-rect"/></draw:custom-shape></draw:g></text:p>"##;
    let mut d = built(body, MOVABLE_STYLES, "");
    assert!(d.edit_drawing(1, &typeset::DrawingEdit { x_mm: Some(80.0), ..Default::default() }));
    let (_, bytes) = again(&d);
    let c = part(&bytes, "content.xml");
    let g = &c[c.find("<draw:g ").expect("group")..c.find("</draw:g>").expect("end")];
    assert!(g.contains(r#"svg:x="10mm""#.replace("10mm", "1cm").as_str()) && g.contains(r#"svg:x="80mm""#) && !g.contains(r#"svg:x="5cm""#), "{g}");
}

#[test]
fn the_shapes_of_an_odt_group_know_each_other() {
    let body = r##"<text:p>x<draw:g text:anchor-type="char" draw:name="G"><draw:custom-shape draw:name="a" draw:style-name="sh" svg:x="1cm" svg:y="1cm" svg:width="2cm" svg:height="2cm"><draw:enhanced-geometry draw:type="ooxml-rect"/></draw:custom-shape><draw:custom-shape draw:name="b" draw:style-name="sh" svg:x="5cm" svg:y="1cm" svg:width="2cm" svg:height="2cm"><draw:enhanced-geometry draw:type="ooxml-rect"/></draw:custom-shape></draw:g></text:p><text:p>y<draw:custom-shape draw:name="c" draw:style-name="sh" text:anchor-type="paragraph" svg:x="1cm" svg:y="1cm" svg:width="2cm" svg:height="2cm"><draw:enhanced-geometry draw:type="ooxml-rect"/></draw:custom-shape></text:p>"##;
    let d = built(body, MOVABLE_STYLES, "");
    assert_eq!(d.drawing_group(0), vec![0, 1]);
    assert_eq!(d.drawing_group(1), vec![0, 1]);
    // a shape in no group is alone
    assert_eq!(d.drawing_group(2), vec![2]);
    // and the group is still known once a shape was moved
    let mut d = d;
    assert!(d.edit_drawing(1, &typeset::DrawingEdit { x_mm: Some(80.0), ..Default::default() }));
    assert_eq!(d.drawing_group(0), vec![0, 1]);
}

#[test]
fn a_group_moved_to_another_paragraph_is_written_there_as_a_group() {
    let body = r##"<text:p>x<draw:g text:anchor-type="char" draw:name="G"><draw:custom-shape draw:name="a" draw:style-name="sh" svg:x="1cm" svg:y="1cm" svg:width="2cm" svg:height="2cm"><draw:enhanced-geometry draw:type="ooxml-rect"/></draw:custom-shape><draw:custom-shape draw:name="b" draw:style-name="sh" svg:x="5cm" svg:y="1cm" svg:width="2cm" svg:height="2cm"><draw:enhanced-geometry draw:type="ooxml-rect"/></draw:custom-shape></draw:g></text:p><text:p>y</text:p>"##;
    let mut d = built(body, MOVABLE_STYLES, "");
    assert_eq!(d.move_drawings_to(&[0, 1], typeset::InlineDest::Block(1), 0), Some(vec![0, 1]));
    assert_eq!(d.drawing_group(0), vec![0, 1]);
    let (b, bytes) = again(&d);
    let c = part(&bytes, "content.xml");
    let first_end = c.find(">x</text:p>").expect("the first paragraph");
    let g = c.find("<draw:g ").expect("group");
    assert!(g > first_end, "the group is in the second paragraph: {c}");
    assert_eq!(c.matches("<draw:g ").count(), 1, "{c}");
    assert_eq!(b.drawing_group(0), vec![0, 1]);
}

#[test]
fn a_group_inside_a_group_is_written_inside_it_with_its_own_style() {
    let body = r##"<text:p><draw:g text:anchor-type="char" draw:name="Outer" draw:style-name="go"><svg:desc>decoration</svg:desc><draw:custom-shape draw:name="a" draw:style-name="sh" svg:x="1cm" svg:y="1cm" svg:width="2cm" svg:height="2cm"><draw:enhanced-geometry draw:type="ooxml-rect"/></draw:custom-shape><draw:g draw:name="Inner" draw:style-name="gi"><draw:custom-shape draw:name="b" draw:style-name="sh" svg:x="5cm" svg:y="1cm" svg:width="2cm" svg:height="2cm"><draw:enhanced-geometry draw:type="ooxml-rect"/></draw:custom-shape><draw:g draw:name="Deep"><draw:custom-shape draw:name="c" draw:style-name="sh" svg:x="9cm" svg:y="1cm" svg:width="2cm" svg:height="2cm"><draw:enhanced-geometry draw:type="ooxml-rect"/></draw:custom-shape></draw:g></draw:g><draw:custom-shape draw:name="d" draw:style-name="sh" svg:x="13cm" svg:y="1cm" svg:width="2cm" svg:height="2cm"><draw:enhanced-geometry draw:type="ooxml-rect"/></draw:custom-shape></draw:g></text:p>"##;
    let auto = format!(r##"{MOVABLE_STYLES}<style:style style:name="go" style:family="graphic"><style:graphic-properties style:wrap="run-through" style:horizontal-pos="from-left" style:horizontal-rel="paragraph" style:vertical-pos="from-top" style:vertical-rel="paragraph"/></style:style><style:style style:name="gi" style:family="graphic"><style:graphic-properties draw:opacity="40%"/></style:style>"##);
    let d = built(body, &auto, "");
    let (b, bytes) = again(&d);
    let c = part(&bytes, "content.xml");
    assert_eq!(c.matches("<draw:g ").count(), 3, "{c}");
    assert!(c.contains("<svg:desc>decoration</svg:desc>"), "the description of a group comes back: {c}");
    // Outer holds a, Inner (b, Deep (c)), d; the order of the shapes is the file's
    let pos = |n: &str| c.find(&format!(r#"draw:name="{n}""#)).unwrap_or_else(|| panic!("{n} in {c}"));
    assert!(pos("Outer") < pos("a") && pos("a") < pos("Inner") && pos("Inner") < pos("b") && pos("b") < pos("Deep") && pos("Deep") < pos("c") && pos("c") < pos("d"), "{c}");
    let inner = &c[pos("Inner")..];
    let inner = &inner[..inner.find(r#"draw:name="d""#).expect("d")];
    assert_eq!(inner.matches("</draw:g>").count(), 2, "Deep and Inner close before d: {inner}");
    // d is in Outer, after Inner closed: the group count at d is 1
    let before_d = &c[..pos("d")];
    assert_eq!(before_d.matches("<draw:g ").count() - before_d.matches("</draw:g>").count(), 1, "{c}");
    // The inner group has its own style
    let st = attr_of_elem(&c[pos("Inner") - 40..], "draw:g", "draw:style-name");
    assert!(c.contains(&format!(r#"style:name="{st}""#)), "{c}");
    assert!(c.contains(r#"draw:opacity="40%""#), "the style of the inner group is kept: {c}");
    // and it reads back and is written the same again
    let (_, bytes2) = again(&b);
    assert_eq!(part(&bytes2, "content.xml").matches("<draw:g ").count(), 3);
}

#[test]
fn the_theme_colours_of_a_graphic_style_come_back() {
    let body = r##"<text:p><draw:custom-shape draw:name="a" draw:style-name="sh" text:anchor-type="paragraph" svg:x="1cm" svg:y="1cm" svg:width="2cm" svg:height="2cm"><draw:enhanced-geometry draw:type="ooxml-rect"/></draw:custom-shape></text:p>"##;
    let auto = r##"<style:style style:name="sh" style:family="graphic"><style:graphic-properties draw:fill="solid" draw:fill-color="#4472c4"><loext:fill-complex-color loext:color-type="theme" loext:theme-type="accent1"><loext:transformation loext:type="lummod" loext:value="75%"/></loext:fill-complex-color><loext:stroke-complex-color loext:color-type="theme" loext:theme-type="accent2"/></style:graphic-properties></style:style>"##;
    let d = built(body, auto, "");
    let (b, bytes) = again(&d);
    let c = part(&bytes, "content.xml");
    assert!(c.contains(r#"<loext:fill-complex-color loext:color-type="theme" loext:theme-type="accent1"><loext:transformation loext:type="lummod" loext:value="75%"/></loext:fill-complex-color>"#), "{c}");
    assert!(c.contains(r#"<loext:stroke-complex-color loext:color-type="theme" loext:theme-type="accent2"/>"#), "{c}");
    let (_, bytes2) = again(&b);
    assert!(part(&bytes2, "content.xml").contains("loext:fill-complex-color"));
    // A fill that is set again takes the theme colour away
    let mut d = d;
    for blk in d.blocks.iter_mut() {
        if let typeset::Block::Para(p) = blk {
            for a in p.anchors.iter_mut() {
                *a = a.replace(r#"val="4472C4""#, r#"val="123456""#);
            }
        }
    }
    let (_, bytes3) = again(&d);
    let c3 = part(&bytes3, "content.xml");
    assert!(c3.contains(r##"draw:fill-color="#123456""##) && !c3.contains("fill-complex-color") && c3.contains("stroke-complex-color"), "{c3}");
}

#[test]
fn a_single_shape_in_the_line_keeps_its_edits() {
    let body = r##"<text:p>x<draw:custom-shape draw:name="a" draw:style-name="sh" text:anchor-type="as-char" svg:width="5cm" svg:height="5cm"><text:p>old</text:p><draw:enhanced-geometry draw:type="ooxml-rect"/></draw:custom-shape></text:p>"##;
    let d = built(body, MOVABLE_STYLES, "");
    let im = &paras_of(&d)[0].images[0];
    assert!((im.h_mm - 50.0).abs() < 0.1 && im.off == 1, "{} {}", im.h_mm, im.off);
    let (_, bytes) = again(&d);
    let c = part(&bytes, "content.xml");
    assert!(!c.contains("line-height-at-least") && c.contains(r#"text:anchor-type="as-char""#), "{c}");
    let mut d = d;
    for blk in d.blocks.iter_mut() {
        if let typeset::Block::Para(p) = blk {
            let old = p.anchors[0].clone();
            // (the graphic alone: the note keeps the shape as the file had it)
            let g = old.find("<a:graphic ").unwrap();
            let new = format!("{}{}", &old[..g], old[g..].replace(">old<", ">new<"));
            assert_ne!(old, new);
            if let Some(o) = p.anchor_offs.remove(&old) {
                p.anchor_offs.insert(new.clone(), o);
            }
            p.anchors[0] = new.clone();
            p.images[0].shape = Some(new);
        }
    }
    let (_, bytes) = again(&d);
    let c = part(&bytes, "content.xml");
    assert!(c.contains("new") && !c.contains(">old<"), "{c}");
}

/// A document whose first paragraph carries the page shape of this look, written as an odt:
/// the content, and what the writer says it could not write
fn page_shape_odt(look: book::SheetShape, x: f32, y: f32, w: f32, h: f32) -> (String, Vec<String>) {
    let mut d = Document::plain("x");
    let sp = typeset::DocShape { page: 0, x_mm: x, y_mm: y, w_mm: w, h_mm: h, look, z: 0, boxed: None };
    if let Some(typeset::Block::Para(p)) = d.blocks.get_mut(0) {
        p.anchors.push(ooxml::shape_anchor_run(&sp, 9000));
    }
    let (bytes, rep) = super::write_bytes(&d).expect("write");
    (part(&bytes, "content.xml"), rep.notes)
}

fn look_of(kind: &str) -> book::SheetShape {
    book::SheetShape { kind: kind.into(), fill: Some("99CCFF".into()), line: Some("0000FF".into()), ..Default::default() }
}

#[test]
fn a_page_shape_of_each_preset_kind_is_written_as_that_shape() {
    // The kinds ODF has a type for
    for (kind, odf) in [
        ("rect", "rectangle"),
        ("ellipse", "ellipse"),
        ("roundRect", "round-rectangle"),
        ("diamond", "diamond"),
        ("rightArrow", "right-arrow"),
        ("triangle", "isosceles-triangle"),
        ("star5", "star5"),
    ] {
        let (c, notes) = page_shape_odt(look_of(kind), 20.0, 30.0, 40.0, 20.0);
        assert!(c.contains("<draw:custom-shape") && c.contains(&format!(r#"draw:type="{odf}""#)), "{kind}: {c}");
        assert!(notes.is_empty(), "{kind}: {notes:?}");
    }
    // A kind ODF has no type for is written as the outlines of its definition, never as a rectangle
    for kind in ["wave", "mathPlus", "flowChartDelay", "bentArrow"] {
        let (c, notes) = page_shape_odt(look_of(kind), 20.0, 30.0, 40.0, 20.0);
        assert!(c.contains(r#"draw:type="non-primitive""#) && c.contains("draw:enhanced-path="), "{kind}: {c}");
        assert!(!c.contains(r#"draw:type="rectangle""#), "{kind}: {c}");
        assert!(notes.is_empty(), "{kind}: {notes:?}");
    }
    // A line is a line, with its ends
    let (c, _) = page_shape_odt(look_of("line"), 10.0, 20.0, 40.0, 20.0);
    assert_eq!((attr_of_elem(&c, "draw:line", "svg:x1").as_str(), attr_of_elem(&c, "draw:line", "svg:y2").as_str()), ("10mm", "40mm"), "{c}");
}

#[test]
fn a_page_shape_with_adjust_values_keeps_its_form() {
    let mut look = look_of("roundRect");
    look.adj = vec![("adj".into(), 50000.0)];
    let (c, notes) = page_shape_odt(look, 20.0, 30.0, 40.0, 20.0);
    assert!(c.contains("draw:enhanced-path=") && !c.contains(r#"draw:type="round-rectangle""#), "{c}");
    assert!(notes.is_empty(), "{notes:?}");
}

#[test]
fn a_curved_free_form_page_shape_is_written_with_its_curves() {
    let mut look = look_of("path");
    let mut p0 = book::PathPoint::at(0.0, 1.0);
    p0.c_out = Some((0.0, 0.0));
    let mut p1 = book::PathPoint::at(1.0, 1.0);
    p1.c_in = Some((1.0, 0.0));
    look.points = vec![p0, p1, book::PathPoint::at(0.0, 1.0)];
    let (c, notes) = page_shape_odt(look, 20.0, 30.0, 40.0, 20.0);
    assert!(c.contains(r#"draw:type="non-primitive""#), "{c}");
    let path = attr_of_elem(&c, "draw:enhanced-geometry", "draw:enhanced-path");
    assert!(path.starts_with("M ") && path.contains(" C ") && path.ends_with(" Z"), "{path}");
    assert!(notes.is_empty(), "{notes:?}");
    // And it is not a rectangle
    assert!(!c.contains(r#"draw:type="rectangle""#), "{c}");
}

#[test]
fn a_free_form_page_shape_of_two_outlines_keeps_both() {
    let mut look = look_of("path");
    let sq = |x: f32, y: f32, s: f32| -> Vec<book::PathPoint> {
        vec![
            book::PathPoint::start_at(x, y),
            book::PathPoint::at(x + s, y),
            book::PathPoint::at(x + s, y + s),
            book::PathPoint::at(x, y + s),
            book::PathPoint::at(x, y),
        ]
    };
    let mut pts = sq(0.0, 0.0, 1.0);
    pts.extend(sq(0.25, 0.25, 0.5));
    pts[0].start = false;
    look.points = pts;
    let (c, _) = page_shape_odt(look, 20.0, 30.0, 40.0, 40.0);
    let path = attr_of_elem(&c, "draw:enhanced-geometry", "draw:enhanced-path");
    assert_eq!(path.matches('M').count(), 2, "{path}");
    assert_eq!(path.matches('Z').count(), 2, "{path}");
}

#[test]
fn a_turned_and_a_flipped_page_shape_keep_their_turn_and_flip() {
    let mut look = look_of("rightArrow");
    look.rot = 30.0;
    let (c, _) = page_shape_odt(look, 80.0, 90.0, 40.0, 20.0);
    let t = attr_of_elem(&c, "draw:custom-shape", "draw:transform");
    // Clockwise 30 degrees is -0.5236 rad in ODF; the corner of the box goes to
    // (100 - 20 cos30 + 10 sin30, 100 - 20 sin30 - 10 cos30) = (87.68, 81.34)
    assert!(t.starts_with("rotate (-0.523599) translate (87.67"), "{t}");
    assert!(t.contains("81.3397"), "{t}");
    // A mirrored shape turns the other way in LibreOffice's model: 30 degrees with a flip is
    // stored as 330
    let mut look = look_of("rightArrow");
    look.rot = 30.0;
    look.flip_h = true;
    let (c, _) = page_shape_odt(look, 80.0, 90.0, 40.0, 20.0);
    assert!(attr_of_elem(&c, "draw:custom-shape", "draw:transform").starts_with("rotate (-5.759586)"), "{c}");
    assert!(c.contains(r#"draw:mirror-horizontal="true""#), "{c}");
    // A text box that is turned is a shape that holds its text, not a frame
    let mut look = look_of("rect");
    look.rot = 10.0;
    look.text = Some("hello".into());
    let (c, _) = page_shape_odt(look, 20.0, 30.0, 40.0, 20.0);
    assert!(c.contains("<draw:custom-shape") && !c.contains("<draw:frame") && c.contains("hello"), "{c}");
}

/// A stop with an opacity is written as LibreOffice writes it: a `draw:opacity` of the same shape and
/// stops, named by `draw:opacity-name` in the shape's style. A solid fill and a line say theirs
/// in `draw:opacity` and `svg:stroke-opacity`
#[test]
fn the_transparency_of_a_gradient_a_fill_and_a_line_is_written() {
    let mut look = look_of("ellipse");
    look.fill = Some("808080".into());
    look.fill_grad = Some(book::Gradient { center: None,
        degree_c: 0,
        stops: vec![(0, "FF0000".into()), (500, "00FF00".into()), (1000, "0000FF".into())],
        path: None,
        alphas: vec![100_000, 50_000, 20_000],
    });
    let (c, notes) = page_shape_odt(look.clone(), 20.0, 30.0, 40.0, 20.0);
    assert!(c.contains(r#"draw:opacity-name="OwOpacity1""#), "{c}");
    assert!(notes.is_empty(), "{notes:?}");
    let mut d = Document::plain("x");
    let sp = typeset::DocShape { page: 0, x_mm: 1.0, y_mm: 2.0, w_mm: 30.0, h_mm: 20.0, look, z: 0, boxed: None };
    let mut round = sp.clone();
    round.look.fill_grad = Some(book::Gradient { center: None,
        degree_c: 0,
        stops: vec![(0, "FFFF00".into()), (1000, "800000".into())],
        path: Some("circle".into()),
        alphas: vec![100_000, 0],
    });
    if let Some(typeset::Block::Para(p)) = d.blocks.get_mut(0) {
        p.anchors.push(ooxml::shape_anchor_run(&sp, 9000));
        p.anchors.push(ooxml::shape_anchor_run(&round, 9001));
    }
    let (bytes, _) = super::write_bytes(&d).expect("write");
    let s = part(&bytes, "styles.xml");
    assert!(s.contains(r#"<draw:opacity draw:name="OwOpacity1" draw:style="linear" draw:angle="90deg" draw:start="100%" draw:end="20%" draw:border="0%">"#), "{s}");
    assert!(s.contains(r#"<loext:opacity-stop svg:offset="0.5" svg:stop-opacity="0.5"/>"#), "{s}");
    // A gradient that follows the shape runs from the outside: its first stop is the last one
    assert!(s.contains(r#"draw:style="radial" draw:cx="50%" draw:cy="50%" draw:start="0%" draw:end="100%""#), "{s}");
    assert!(s.contains(r#"<draw:opacity draw:name="OwOpacity2""#), "{s}");
    // The definitions are read back (the file keeps them as it keeps the gradients)
    let (back, _) = crate::read(std::io::Cursor::new(bytes.clone())).expect("read");
    assert!(back.odf_draw_defs.iter().any(|d| d.xml.contains("OwOpacity1")), "{:?}", back.odf_draw_defs);
    // A solid fill and a line
    let mut look = look_of("rect");
    look.fill = Some("FF0000".into());
    look.alpha = 0.25;
    let mut doc = Document::plain("x");
    let sp = typeset::DocShape { page: 0, x_mm: 1.0, y_mm: 2.0, w_mm: 30.0, h_mm: 20.0, look, z: 0, boxed: None };
    if let Some(typeset::Block::Para(p)) = doc.blocks.get_mut(0) {
        p.anchors.push(ooxml::shape_anchor_run(&sp, 9000));
    }
    let (bytes, _) = super::write_bytes(&doc).expect("write");
    let c = part(&bytes, "content.xml");
    assert!(c.contains(r#"draw:opacity="25%""#) && c.contains(r#"svg:stroke-opacity="25%""#), "{c}");
}

#[test]
fn a_shape_of_a_geometry_that_odt_cannot_hold_is_said_in_the_notes() {
    let mut d = Document::plain("x");
    let sp = typeset::DocShape { page: 0, x_mm: 20.0, y_mm: 30.0, w_mm: 40.0, h_mm: 20.0, look: look_of("rect"), z: 0, boxed: None };
    if let Some(typeset::Block::Para(p)) = d.blocks.get_mut(0) {
        p.anchors.push(ooxml::shape_anchor_run(&sp, 9000).replace(r#"prst="rect""#, r#"prst="noSuchKind""#));
    }
    let (bytes, rep) = super::write_bytes(&d).expect("write");
    assert!(!part(&bytes, "content.xml").contains("<draw:custom-shape"));
    assert!(rep.notes.iter().any(|n| n.contains("保存で失われる")), "{:?}", rep.notes);
}

#[test]
fn a_gradient_fill_of_a_page_shape_is_written_as_a_gradient() {
    let grad = |degree_c: i32, stops: &[(u32, &str)], path: Option<&str>| {
        let mut look = look_of("ellipse");
        look.fill = Some("808080".into());
        look.fill_grad = Some(book::Gradient { center: None, alphas: Vec::new(),
            degree_c,
            stops: stops.iter().map(|(p, c)| (*p, c.to_string())).collect(),
            path: path.map(String::from),
        });
        look
    };
    // Two colours at 45 degrees (DrawingML) are 45 degrees in ODF; 0 degrees is 90
    let (c, notes) = page_shape_odt(grad(4500, &[(0, "FF0000"), (1000, "0000FF")], None), 20.0, 30.0, 40.0, 20.0);
    assert!(c.contains(r#"draw:fill="gradient""#) && c.contains(r#"draw:fill-gradient-name="OwGradient1""#), "{c}");
    assert!(notes.is_empty(), "{notes:?}");
    // The definition stands in styles.xml, the stops as LibreOffice writes them
    let mut d = Document::plain("x");
    let sp = typeset::DocShape { page: 0, x_mm: 1.0, y_mm: 2.0, w_mm: 30.0, h_mm: 20.0, look: grad(0, &[(0, "FF0000"), (300, "00FF00"), (1000, "0000FF")], None), z: 0, boxed: None };
    let sp2 = typeset::DocShape { look: grad(0, &[(0, "FFFF00"), (1000, "800000")], Some("circle")), ..sp.clone() };
    if let Some(typeset::Block::Para(p)) = d.blocks.get_mut(0) {
        p.anchors.push(ooxml::shape_anchor_run(&sp, 9000));
        p.anchors.push(ooxml::shape_anchor_run(&sp2, 9001));
    }
    let (bytes, _) = super::write_bytes(&d).expect("write");
    let s = part(&bytes, "styles.xml");
    assert!(s.contains(r##"draw:name="OwGradient1" draw:style="linear" draw:angle="90deg" draw:start-color="#ff0000" draw:end-color="#0000ff""##), "{s}");
    assert!(s.contains(r##"svg:offset="0.3" loext:color-type="rgb" loext:color-value="#00ff00""##), "{s}");
    // A gradient that follows the shape starts from the outside
    assert!(s.contains(r##"draw:style="radial" draw:cx="50%" draw:cy="50%" draw:start-color="#800000" draw:end-color="#ffff00""##), "{s}");
    // And it is read back as the same gradient from the file it was written to
    let (back, _) = crate::read(std::io::Cursor::new(bytes.clone())).expect("read");
    assert!(back.odf_draw_defs.iter().any(|d| d.xml.contains("OwGradient1")), "{:?}", back.odf_draw_defs);
}

/// A table whose grid columns state no width (`<w:gridCol/>`, a table left to fit its text) is
/// written with the width of the text shared by its columns; a column of 0mm is squeezed to a
/// letter wide by LibreOffice, and the 事業のご報告 sample went from two pages to three
#[test]
fn a_table_of_columns_without_a_width_shares_the_text_width() {
    let cell = |t: &str| typeset::Cellbox { paragraphs: vec![typeset::Paragraph { runs: vec![typeset::Run { text: t.into(), size_pt: None, font: None, fmt: Default::default() }], ..Default::default() }], ..Default::default() };
    let t = typeset::Table { col_mm: vec![0.0; 4], rows: vec![vec![cell("a"), cell("b"), cell("c"), cell("d")]], ..Default::default() };
    let mut d = typeset::Document::plain("x");
    d.blocks.push(typeset::Block::Table(t));
    let (_, bytes) = again(&d);
    let content = part(&bytes, "content.xml");
    assert!(!content.contains(r#"style:column-width="0mm""#), "{content}");
    let widths: Vec<f32> = content
        .split(r#"style:column-width=""#)
        .skip(1)
        .filter_map(|s| s.split("mm").next()?.parse().ok())
        .collect();
    // (the four columns share one style)
    assert!(!widths.is_empty() && widths.iter().all(|w| *w > 20.0), "{widths:?}");
    assert_eq!(content.matches("<table:table-column ").count(), 4);
}

/// The character style of a drop cap (`style:style-name` of `style:drop-cap`) is read, applies
/// to the capital, and is written back with the style it names
#[test]
fn the_character_style_of_a_drop_cap_comes_back() {
    same("drop-cap-style.odt");
    let src = std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata").join("drop-cap-style.odt")).expect("test file");
    let (a, b, _) = round(&src);
    for d in [&a, &b] {
        let first = d.paragraphs().find_map(|p| p.dropcap_odf.clone()).expect("a drop cap");
        let st = first.style.expect("the character style of the first drop cap");
        assert_eq!(st.name, "CapStyle");
        assert!(st.fmt.bold && st.fmt.color.as_deref() == Some("CC0000"), "{:?}", st.fmt);
        assert_eq!(st.font.as_deref(), Some("Liberation Sans"));
        // The other drop caps name no style
        assert!(d.paragraphs().filter_map(|p| p.dropcap_odf.clone()).skip(1).all(|c| c.style.is_none()));
    }
}

/// The size, the weight and the colour of the mark of a list level are written as a named
/// character style that the level names: LibreOffice takes them from there and not from the
/// properties inside the level (a mark of 10pt came out at the size of the paragraph). A bullet in
/// a symbol face keeps the face on the level, with the charset that makes LibreOffice draw it
#[test]
fn the_mark_of_a_list_level_is_a_named_character_style() {
    let mut d = Document::plain("one");
    if let Some(typeset::Block::Para(p)) = d.blocks.get_mut(0) {
        p.list = typeset::ListKind::Number;
        p.list_fmt = Some(typeset::ListNumFmt::UpperRoman);
        p.list_size_pt = Some(10.0);
        p.list_bold = true;
    }
    let mut b = Document::plain("two");
    if let Some(typeset::Block::Para(p)) = b.blocks.get_mut(0) {
        p.list = typeset::ListKind::Bullet;
        p.list_size_pt = Some(20.0);
        p.list_color = Some("ED377A".into());
        p.list_font = Some("Symbol".into());
    }
    for (doc, bullet) in [(d, false), (b, true)] {
        let (bytes, _) = super::write_bytes_with(&doc, &super::WriteOptions { record_changes: false }).expect("write");
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes.clone())).unwrap();
        let mut read = |n: &str| {
            let mut s = String::new();
            std::io::Read::read_to_string(&mut z.by_name(n).unwrap(), &mut s).unwrap();
            s
        };
        let (content, styles) = (read("content.xml"), read("styles.xml"));
        assert!(content.contains(r#"text:style-name="OwLabel1""#), "{content}");
        let i = styles.find(r#"<style:style style:name="OwLabel1" style:family="text">"#).expect("the named style");
        assert!(styles[..i].contains("<office:styles>") && !styles[..i].contains("<office:automatic-styles>"), "not among the named styles");
        let props = &styles[i..i + 200];
        if bullet {
            assert!(props.contains(r#"fo:font-size="20pt""#) && props.contains(r##"fo:color="#ed377a""##), "{props}");
            assert!(content.contains(r#"fo:font-family="Symbol" style:font-charset="x-symbol""#), "{content}");
        } else {
            assert!(props.contains(r#"fo:font-size="10pt""#) && props.contains(r#"fo:font-weight="bold""#), "{props}");
        }
        // And it is read back
        let (back, _) = super::read(std::io::Cursor::new(&bytes)).expect("read again");
        let p = back.paragraphs().next().expect("a paragraph");
        assert_eq!(p.list_size_pt, Some(if bullet { 20.0 } else { 10.0 }));
        assert_eq!(p.list_bold, !bullet);
        assert_eq!(p.list_font.as_deref(), bullet.then_some("Symbol"));
    }
}

#[test]
fn a_cover_frame_that_holds_a_table_with_a_picture_and_a_text_box_stays_a_frame() {
    // The text of the frame is kept as DrawingML text, and the picture of a cell stands in it as a
    // drawing: that is not a picture of the frame (the cover of 7e53ee0d lost the whole frame)
    let body = FRAME_BODY.replace(
        "<text:p>outer cell</text:p>",
        r#"<text:p>outer cell</text:p><text:p><draw:frame text:anchor-type="as-char" svg:width="2cm" svg:height="1cm"><draw:image xlink:href="Pictures/a.png"/></draw:frame></text:p>"#,
    );
    let content = format!(
        r##"<office:document-content xmlns:office="o" xmlns:text="t" xmlns:style="s" xmlns:fo="f" xmlns:table="tb" xmlns:draw="d" xmlns:svg="sv" xmlns:xlink="x"><office:automatic-styles/><office:body><office:text>{body}</office:text></office:body></office:document-content>"##
    );
    let mut media = std::collections::BTreeMap::new();
    media.insert("Pictures/a.png".to_string(), std::sync::Arc::new(b"\x89PNG\r\n\x1a\nxxxx".to_vec()));
    let (d, _) = super::parse_with(&content, "<office:document-styles/>", "", "", media);
    let (bytes, notes) = super::write_bytes(&d).expect("write");
    assert!(!notes.notes.iter().any(|n| n.contains("odt に書けない")), "{:?}", notes.notes);
    let c = part(&bytes, "content.xml");
    assert!(c.contains("outer cell") && c.contains("inner box"), "{c}");
    assert_eq!(c.matches("<draw:text-box").count(), 2, "{c}");
}

/// What a docx states for the whole document and the odt can say is written: the language of
/// the defaults and the hyphenation. A link keeps its tooltip, its frame and its place
#[test]
fn the_language_the_hyphenation_and_the_link_attributes_of_a_docx_are_written() {
    let mut d = Document::plain("see here");
    d.hyphenate = true;
    d.lang_default = typeset::DocLang { val: Some("de-DE".into()), east_asia: Some("ja-JP".into()), bidi: None };
    if let Some(typeset::Block::Para(p)) = d.blocks.get_mut(0) {
        p.runs[0].fmt.link = Some("https://example.com/a".into());
        p.runs[0].fmt.link_attrs = Some(Box::new(typeset::LinkAttrs {
            tooltip: Some("a tip".into()),
            tgt_frame: Some("_blank".into()),
            doc_location: Some("part2".into()),
            ..Default::default()
        }));
    }
    let (bytes, _) = super::write_bytes(&d).expect("write");
    let s = part(&bytes, "styles.xml");
    assert!(s.contains(r#"fo:hyphenate="true""#), "{s}");
    assert!(s.contains(r#"fo:language="de" fo:country="DE""#), "{s}");
    let c = part(&bytes, "content.xml");
    assert!(c.contains(r#"xlink:href="https://example.com/a#part2" office:title="a tip" office:target-frame-name="_blank""#), "{c}");
}

/// The text of a table for assistive software, the diagonal lines of a cell and the read-only
/// protection of the document are written, and read back; the other kinds of protection of Word
/// are in the notes of the write
#[test]
fn the_alt_text_of_a_table_the_diagonals_of_a_cell_and_the_read_only_protection_are_written() {
    let mut d = Document::plain("x");
    d.protection = Some("readOnly".into());
    let mut cell = typeset::Cellbox::default();
    cell.paragraphs.push(typeset::Paragraph::default());
    cell.borders.diag_down = true;
    cell.borders.diag_up = true;
    let mut t = typeset::Table::default();
    t.alt_title = Some("title & co".into());
    t.alt_descr = Some("what it shows".into());
    t.rows = vec![vec![cell]];
    t.col_mm = vec![30.0];
    d.blocks.push(typeset::Block::Table(t));
    let (bytes, rep) = super::write_bytes(&d).expect("write");
    assert!(rep.notes.is_empty(), "{:?}", rep.notes);
    let c = part(&bytes, "content.xml");
    assert!(c.contains("<table:title>title &amp; co</table:title><table:desc>what it shows</table:desc><table:table-column"), "{c}");
    assert!(c.contains(r##"style:diagonal-tl-br="0.5pt solid #000000""##) && c.contains(r##"style:diagonal-bl-tr="0.5pt solid #000000""##), "{c}");
    assert!(part(&bytes, "settings.xml").contains(r#"config:name="LoadReadonly" config:type="boolean">true<"#));
    // Read again: the protection and the text come back
    let (back, _) = super::read(std::io::Cursor::new(&bytes)).expect("read again");
    assert_eq!(back.protection.as_deref(), Some("readOnly"));
    let t = back.tables().next().expect("a table");
    assert_eq!((t.alt_title.as_deref(), t.alt_descr.as_deref()), (Some("title & co"), Some("what it shows")));
    // The other kinds of protection have no setting
    d.protection = Some("comments".into());
    let (bytes, rep) = super::write_bytes(&d).expect("write");
    assert!(rep.notes.iter().any(|n| n.contains("文書の保護") && n.contains("保存で失われる")), "{:?}", rep.notes);
    assert!(!part(&bytes, "settings.xml").contains("LoadReadonly"));
    let plain = Document::plain("x");
    let (bytes, rep) = super::write_bytes(&plain).expect("write");
    assert!(rep.notes.is_empty(), "{:?}", rep.notes);
    assert!(!part(&bytes, "settings.xml").contains("LoadReadonly"));
}

#[test]
fn the_formula_of_a_table_cell_is_written_back_with_its_value() {
    let table = r#"<table:table table:name="T"><table:table-column table:number-columns-repeated="2"/><table:table-row><table:table-cell office:value-type="float" office:value="2"><text:p>2</text:p></table:table-cell><table:table-cell office:value-type="float" office:value="3"><text:p>3</text:p></table:table-cell></table:table-row><table:table-row><table:table-cell table:formula="ooow:sum &lt;A1:B1&gt;" office:value-type="float" office:value="0"><text:p>0</text:p></table:table-cell><table:table-cell table:formula="ooow:&lt;A1&gt;/0" office:value-type="float" office:value="0"><text:p>0</text:p></table:table-cell></table:table-row></table:table>"#;
    let d = from_parts(table, "", "", "");
    let (b, bytes) = again(&d);
    let c = part(&bytes, "content.xml");
    // the value is what the formula gives now; a faulty formula keeps its text
    assert!(c.contains(r#"office:value-type="float" office:value="5" table:formula="ooow:sum &lt;A1:B1&gt;""#), "{c}");
    assert!(c.contains(r#"table:formula="ooow:&lt;A1&gt;/0""#), "{c}");
    let typeset::Block::Table(t) = &b.blocks[0] else { panic!("a table") };
    assert_eq!(t.rows[1][0].odf_formula.as_deref(), Some("ooow:sum <A1:B1>"));
    assert_eq!(typeset::paras_text(&t.rows[1][0].paragraphs), "5");
    assert_eq!(t.rows[0][0].odf_formula, None);
}

#[test]
fn a_table_with_currency_cells_does_not_keep_its_formulas() {
    // A formula over cells that hold currency values: the file writes no number format, so the
    // cells go back as text and the formula would sum them to 0 in LibreOffice
    let table = r#"<table:table table:name="T"><table:table-column/><table:table-row><table:table-cell table:style-name="c1" office:value-type="currency" office:currency="EUR" office:value="2580"><text:p>2.580 €</text:p></table:table-cell></table:table-row><table:table-row><table:table-cell table:style-name="c1" table:formula="ooow:sum &lt;A1:A1&gt;" office:value-type="currency" office:currency="EUR" office:value="0"><text:p>0 €</text:p></table:table-cell></table:table-row></table:table>"#;
    let styles = r##"<number:currency-style style:name="n1"><number:number number:min-integer-digits="1" number:grouping="true" number:decimal-places="0"/><number:text> </number:text><number:currency-symbol>€</number:currency-symbol></number:currency-style><style:style style:name="c1" style:family="table-cell" style:data-style-name="n1"/>"##;
    let content = format!(
        r##"<office:document-content xmlns:office="o" xmlns:text="t" xmlns:style="s" xmlns:fo="f" xmlns:table="tb" xmlns:number="n" xmlns:draw="d" xmlns:svg="sv" xmlns:loext="l" xmlns:xlink="x"><office:automatic-styles>{styles}</office:automatic-styles><office:body><office:text>{table}</office:text></office:body></office:document-content>"##
    );
    let d = super::parse(&content, "<office:document-styles/>", "").0;
    let (_, bytes) = again(&d);
    let c = part(&bytes, "content.xml");
    assert!(!c.contains("table:formula"), "{c}");
    assert!(c.contains("2,580 €") || c.contains("2.580 €") || c.contains("2 580 €"), "{c}");
}

#[test]
fn the_number_cells_of_a_table_with_formulas_are_written_as_numbers() {
    let table = r#"<table:table table:name="T"><table:table-column/><table:table-row><table:table-cell office:value-type="float" office:value="2"><text:p>2</text:p></table:table-cell></table:table-row><table:table-row><table:table-cell table:formula="ooow:sum &lt;A1:A1&gt;" office:value-type="float" office:value="0"><text:p>0</text:p></table:table-cell></table:table-row></table:table>"#;
    let d = from_parts(table, "", "", "");
    let (_, bytes) = again(&d);
    let c = part(&bytes, "content.xml");
    assert!(c.contains(r#"office:value-type="float" office:value="2""#), "{c}");
    assert!(c.contains(r#"table:formula="ooow:sum &lt;A1:A1&gt;""#), "{c}");
}

#[test]
fn the_rows_that_stay_whole_and_the_fixed_heights_come_back_the_same() {
    // fo:keep-together "always" (a row that does not break across pages), style:row-height (a
    // fixed height, which LibreOffice never splits) and style:min-row-height (a floor) are written
    // and read back as they were
    let rows = r##"<style:style style:name="K" style:family="table-row"><style:table-row-properties fo:keep-together="always"/></style:style><style:style style:name="E" style:family="table-row"><style:table-row-properties style:row-height="3cm" style:use-optimal-row-height="false" fo:keep-together="auto"/></style:style><style:style style:name="M" style:family="table-row"><style:table-row-properties style:min-row-height="2cm" style:use-optimal-row-height="false"/></style:style><style:style style:name="B" style:family="table-row"><style:table-row-properties style:row-height="2cm" style:use-optimal-row-height="false" fo:keep-together="always"/></style:style>"##;
    let cell = "<table:table-cell><text:p>a</text:p></table:table-cell>";
    let table = format!(
        r#"<table:table table:name="T"><table:table-column/><table:table-row table:style-name="K">{cell}</table:table-row><table:table-row table:style-name="E">{cell}</table:table-row><table:table-row table:style-name="M">{cell}</table:table-row><table:table-row table:style-name="B">{cell}</table:table-row><table:table-row>{cell}</table:table-row></table:table>"#
    );
    let d = built(&table, rows, "");
    let typeset::Block::Table(t) = &d.blocks[0] else { panic!("not a table") };
    assert_eq!(t.row_keep, vec![true, false, false, true, false]);
    assert_eq!(t.row_exact, vec![false, true, false, true, false]);
    let (back, bytes) = again(&d);
    let typeset::Block::Table(u) = &back.blocks[0] else { panic!("not a table") };
    assert_eq!(u.row_keep, t.row_keep);
    assert_eq!(u.row_exact, t.row_exact);
    assert_eq!(u.row_mm.len(), t.row_mm.len());
    for (a, b) in u.row_mm.iter().zip(&t.row_mm) {
        assert!((a - b).abs() < 0.01, "{:?} {:?}", u.row_mm, t.row_mm);
    }
    // The file says so too: keep-together, the fixed height and the floor each in their own word
    let c = part(&bytes, "content.xml");
    assert_eq!(c.matches(r#"fo:keep-together="always""#).count(), 2, "{c}");
    assert_eq!(c.matches("style:row-height=").count(), 2, "{c}");
    assert_eq!(c.matches("style:min-row-height=").count(), 1, "{c}");
}

#[test]
fn an_ott_is_the_text_template_type_and_reads_back_as_the_same_document() {
    let d = built("<text:p>見積書</text:p>", "", "");
    let (plain, _) = again(&d);
    let bytes = {
        let _target = book::macros::TargetGuard::new(std::path::Path::new("見積書.ott"));
        super::write_bytes(&d).expect("write").0
    };
    let mime = part(&bytes, "mimetype");
    assert_eq!(mime, "application/vnd.oasis.opendocument.text-template");
    assert!(part(&bytes, "META-INF/manifest.xml").contains(r#"manifest:media-type="application/vnd.oasis.opendocument.text-template""#));
    // The first entry stays the unpacked mimetype
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(&bytes)).unwrap();
    assert_eq!(z.by_index(0).unwrap().name(), "mimetype");
    let (back, _) = super::read(std::io::Cursor::new(&bytes)).expect("an ott reads");
    assert_same(&plain, &back);
    // An .odt written next is the document type again
    assert_eq!(part(&super::write_bytes(&d).unwrap().0, "mimetype"), "application/vnd.oasis.opendocument.text");
}

#[test]
fn a_filled_external_table_is_written_as_an_ordinary_table() {
    use book::{ColumnSpec, ColumnValues, DataTable};
    let mut d = typeset::adoc::parse("前です。\n\ntable::a.parquet[rows=3]\n\n後です。\n").unwrap();
    // A table that is not filled is left out
    let bare = super::write_bytes(&d).expect("write").0;
    let (back, _) = super::read(std::io::Cursor::new(&bare)).expect("reads");
    assert!(back.tables().next().is_none());
    let data = DataTable::from_columns(vec![
        ColumnSpec::new("品名", ColumnValues::Text((0..10).map(|i| Some(format!("品{i}"))).collect())),
        ColumnSpec::new("数量", ColumnValues::Number((0..10).map(|i| Some(i as f64)).collect())),
    ])
    .unwrap();
    let data = std::sync::Arc::new(data);
    typeset::fill_external_tables(&mut d, |_| Ok(data.clone()));
    let bytes = super::write_bytes(&d).expect("write").0;
    let (back, _) = super::read(std::io::Cursor::new(&bytes)).expect("reads");
    let t = back.tables().next().expect("the table is written");
    assert_eq!(t.rows.len(), 5);
    let text = |c: &typeset::Cellbox| -> String {
        c.paragraphs.iter().flat_map(|p| p.runs.iter().map(|r| r.text.clone())).collect()
    };
    assert_eq!(text(&t.rows[0][1]), "数量");
    assert_eq!(text(&t.rows[3][0]), "品2");
    assert_eq!(text(&t.rows[4][0]), "全 10 行のうち 3 行を表示しています");
}

/// The title of a table is written as a paragraph just before the table
#[test]
fn the_title_of_a_table_is_written_as_a_paragraph_before_it() {
    let d = typeset::adoc::parse("前です。\n\n.売上\n|===\n|あ |い\n\n|う |え\n|===\n\n後です。\n").unwrap();
    let bytes = super::write_bytes(&d).expect("write").0;
    let (back, _) = super::read(std::io::Cursor::new(&bytes)).expect("reads");
    let kinds: Vec<String> = back.blocks.iter().map(|b| match b {
        typeset::Block::Para(p) => p.runs.iter().map(|r| r.text.as_str()).collect(),
        typeset::Block::Table(_) => "<table>".to_string(),
    }).collect();
    assert_eq!(kinds, ["前です。", "売上", "<table>", "後です。"]);
}

/// What the default style says and the model does not hold (the distance of the tab stops) stays,
/// and a face is written by its family, also when its declaration has another name
#[test]
fn the_default_style_of_the_file_is_kept() {
    let styles = r##"<office:font-face-decls><style:font-face style:name="Gothic 1" svg:font-family="Gothic" style:font-family-generic="roman" style:font-pitch="variable"/><style:font-face style:name="F" svg:font-family="" style:font-family-generic="system" style:font-pitch="variable"/></office:font-face-decls><office:styles><style:default-style style:family="paragraph"><style:paragraph-properties style:tab-stop-distance="1.27cm" style:line-break="strict"/><style:text-properties fo:color="#595959" fo:font-size="12pt" style:font-name="Gothic 1" style:font-name-asian="F" style:font-size-complex="9pt"/></style:default-style></office:styles>"##;
    let d = from_parts("<text:p>x</text:p>", "", styles, "");
    let (b, bytes) = again(&d);
    let s = part(&bytes, "styles.xml");
    for w in [r#"style:tab-stop-distance="1.27cm""#, r#"style:font-size-complex="9pt""#, r#"style:font-name="Gothic""#, r#"style:font-name-asian="F""#, r#"svg:font-family="""#] {
        assert!(s.contains(w), "{w}: {s}");
    }
    assert!(!s.contains("Gothic 1"), "{s}");
    let faces = |d: &Document| (d.odf_default.0.font.clone(), d.odf_default.0.font_latin.clone(), d.odf_default.0.color.clone());
    assert_eq!(faces(&b), faces(&d));
    assert_eq!(b.odf_fonts, d.odf_fonts);
}

/// LibreOffice sets `…` and other signs in the script of the text before them, those at the start
/// of a paragraph in that of the text after them; a tab is Western
#[test]
fn signs_go_with_the_text_around_them() {
    let styles = r##"<style:style style:name="Standard" style:family="paragraph"><style:text-properties style:font-name="West" style:font-name-asian="East"/></style:style>"##;
    let auto = r##"<style:style style:name="T1" style:family="text"><style:text-properties style:script-type="asian"/></style:style>"##;
    let faces = |body: &str| -> String {
        let d = built(&format!(r#"<text:p text:style-name="Standard">{body}</text:p>"#), auto, styles);
        let see = |d: &Document| -> String {
            let c = typeset::theme::compose(d, &typeset::theme::default_theme());
            paras_of(&c)[0].runs.iter().flat_map(|r| r.text.chars().map(|_| if r.font.as_deref() == Some("East") { 'E' } else { 'W' }).collect::<Vec<_>>()).collect()
        };
        let now = see(&d);
        assert_eq!(see(&again(&d).0), now, "{body}");
        now
    };
    assert_eq!(faces("あ…A…"), "EEWW");
    assert_eq!(faces("…あ"), "EE");
    assert_eq!(faces("→A"), "WW");
    assert_eq!(faces("—"), "E");
    assert_eq!(faces("あ<text:tab/>…"), "EWW");
    assert_eq!(faces(r#"A<text:span text:style-name="T1">…</text:span>"#), "WE");
}

/// A heading that takes no number from the outline stays without one, and its lines keep their
/// colour and kind
#[test]
fn an_unnumbered_heading_and_the_colour_of_its_lines_come_back() {
    let styles = r##"<text:outline-style style:name="Outline"><text:outline-level-style text:level="1" style:num-format="1" style:num-suffix="."/></text:outline-style><style:style style:name="Heading_20_1" style:display-name="Heading 1" style:family="paragraph" style:default-outline-level="1"><style:text-properties fo:font-weight="bold"/></style:style>"##;
    let auto = r##"<style:style style:name="P1" style:family="paragraph" style:parent-style-name="Heading_20_1" style:list-style-name=""><style:paragraph-properties fo:padding="1pt" fo:border-top="none" fo:border-left="none" fo:border-right="none" fo:border-bottom="1.5pt dashed #888888"/></style:style>"##;
    let d = built(r#"<text:h text:style-name="Heading_20_1" text:outline-level="1">A</text:h><text:h text:style-name="P1" text:outline-level="1">B</text:h>"#, auto, styles);
    let p = |d: &Document| paras_of(d).into_iter().cloned().collect::<Vec<_>>();
    let (a, b) = (p(&d), p(&again(&d).0));
    assert_eq!((a[0].outline_num, a[1].outline_num), (true, false));
    assert_eq!((b[0].outline_num, b[1].outline_num), (true, false));
    assert_eq!(a[1].border, b[1].border);
    assert!(format!("{:?}", a[1].border).contains("Rgb([136, 136, 136])"), "{:?}", a[1].border);
}

/// The line grid and the character grid of a page: read, and written so that LibreOffice takes
/// them the same way (the mode of the grid is only read from the default page layout)
#[test]
fn the_grids_of_the_page_come_back() {
    let page = |mode: &str| {
        format!(
            r##"<office:document-styles><office:styles><style:default-style style:family="paragraph"><style:text-properties fo:font-size="12pt" style:font-size-asian="12pt"/></style:default-style><style:style style:name="Standard" style:family="paragraph"><style:text-properties fo:font-size="10.5pt" style:font-size-asian="10.5pt"/></style:style>{mode}</office:styles><office:automatic-styles><style:page-layout style:name="pm1"><style:page-layout-properties fo:page-width="210mm" fo:page-height="297mm" fo:margin-top="20mm" fo:margin-bottom="20mm" fo:margin-left="20mm" fo:margin-right="20mm" style:layout-grid-mode="both" style:layout-grid-base-height="18pt" style:layout-grid-ruby-height="0pt" style:layout-grid-base-width="12pt" style:layout-grid-snap-to="false"/></style:page-layout></office:automatic-styles><office:master-styles><style:master-page style:name="Standard" style:page-layout-name="pm1"/></office:master-styles></office:document-styles>"##
        )
    };
    let content = r##"<office:document-content><office:automatic-styles><style:style style:name="P1" style:family="paragraph" style:parent-style-name="Standard"><style:paragraph-properties style:snap-to-layout-grid="false"/></style:style></office:automatic-styles><office:body><office:text><text:p text:style-name="Standard">漢字</text:p><text:p text:style-name="P1">漢字</text:p></office:text></office:body></office:document-content>"##;
    let standard = r##"<style:default-page-layout><style:page-layout-properties style:layout-grid-standard-mode="true"/></style:default-page-layout>"##;
    for (mode, squared, space) in [(standard, false, 1.5), ("", true, 7.5)] {
        let d = super::parse(content, &page(mode), "").0;
        let near = |a: f32, b: f32| (a - b).abs() < 0.03;
        let check = |d: &Document, what: &str| {
            let p = d.page.expect("a page");
            assert_eq!(d.odf_grid_squared, squared, "{what}");
            assert!(near(p.line_pitch_pt, 18.0) && p.char_grid, "{what}: {} {}", p.line_pitch_pt, p.char_grid);
            assert!(near(p.char_space_pt, space), "{what}: {} for {space}", p.char_space_pt);
            let snaps: Vec<bool> = d.blocks.iter().map(|b| matches!(b, typeset::Block::Para(p) if p.no_grid != Some(true))).collect();
            assert_eq!(snaps, [true, false], "{what}");
        };
        check(&d, "read");
        let (back, bytes) = again(&d);
        check(&back, "written and read");
        assert_eq!(part(&bytes, "styles.xml").contains("layout-grid-standard-mode=\"true\""), !squared);
    }
}

#[test]
fn a_turned_shape_is_read_where_it_stands_and_can_be_moved() {
    let mut look = look_of("wedgeRectCallout");
    look.rot = 30.0;
    let mut d = Document::plain("x");
    let sp = typeset::DocShape { page: 0, x_mm: 80.0, y_mm: 90.0, w_mm: 40.0, h_mm: 20.0, look, z: 0, boxed: None };
    if let Some(typeset::Block::Para(p)) = d.blocks.get_mut(0) {
        p.anchors.push(ooxml::shape_anchor_run(&sp, 9000));
    }
    let place = |d: &Document| -> (f32, f32, String) {
        let typeset::Block::Para(p) = &d.blocks[0] else { panic!() };
        let a = &p.anchors[0];
        let of = |tag: &str| {
            let i = a.find(tag).unwrap();
            let v = a[i..].split_once("<wp:posOffset>").unwrap().1.split_once('<').unwrap().0;
            v.parse::<f32>().unwrap() / 36000.0
        };
        let sp = &a[a.find("<wps:spPr>").unwrap()..];
        (of("<wp:positionH"), of("<wp:positionV"), sp[..sp.find("</a:xfrm>").unwrap()].to_string())
    };
    let (mut back, _) = again(&d);
    let (x, y, turn) = place(&back);
    assert!((x - 80.0).abs() < 0.01 && (y - 90.0).abs() < 0.01, "{x} {y}");
    assert!(turn.contains(r#"<a:xfrm rot="1800"#), "{turn}");
    // Moved by 10 mm: the turn stays and the place is said by `draw:transform` alone
    let typeset::Block::Para(p) = &mut back.blocks[0] else { panic!() };
    let a = p.anchors[0].clone();
    let i = a.find("<wp:posOffset>").unwrap() + "<wp:posOffset>".len();
    let e = i + a[i..].find('<').unwrap();
    p.anchors[0] = format!("{}{}{}", &a[..i], 90 * 36000, &a[e..]);
    let (moved, bytes) = again(&back);
    let c = part(&bytes, "content.xml");
    assert!(attr_of_elem(&c, "draw:custom-shape", "draw:transform").starts_with("rotate (-0.5235"), "{c}");
    assert!(!c.contains("svg:x="), "{c}");
    let (x, y, turn) = place(&moved);
    assert!((x - 90.0).abs() < 0.01 && (y - 90.0).abs() < 0.01, "{x} {y}");
    assert!(turn.contains(r#"<a:xfrm rot="1800"#), "{turn}");
}

/// A document of `body` (the inside of `w:body`) read as a docx is, for the shapes of a docx
/// written to an odt
fn of_docx(body: &str) -> Document {
    let xml = format!(
        r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:wp="wp" xmlns:a="a" xmlns:wps="wps" xmlns:wpg="wpg" xmlns:wp14="wp14"><w:body>{body}</w:body></w:document>"#
    );
    ooxml::parse_document_with(&xml, &Default::default()).0
}

/// One shape of a docx: `x` and `w` in mm, with the fill `fill` and the text `text`
fn wsp(prst: &str, x: u32, w: u32, fill: &str, text: &str) -> String {
    let body = if text.is_empty() { String::new() } else { format!("<wps:txbx><w:txbxContent>{text}</w:txbxContent></wps:txbx>") };
    format!(
        r#"<wps:wsp><wps:cNvSpPr/><wps:spPr><a:xfrm><a:off x="{}" y="0"/><a:ext cx="{}" cy="360000"/></a:xfrm><a:prstGeom prst="{prst}"><a:avLst/></a:prstGeom>{fill}<a:ln><a:noFill/></a:ln></wps:spPr>{body}<wps:bodyPr/></wps:wsp>"#,
        x * 36000,
        w * 36000
    )
}

/// A group of 20 x 10 mm around `kids`, with the fill `fill`
fn wgp(fill: &str, kids: &str) -> String {
    format!(
        r#"<a:graphic><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingGroup"><wpg:wgp><wpg:cNvGrpSpPr/><wpg:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="720000" cy="360000"/><a:chOff x="0" y="0"/><a:chExt cx="720000" cy="360000"/></a:xfrm>{fill}</wpg:grpSpPr>{kids}</wpg:wgp></a:graphicData></a:graphic>"#
    )
}

fn floating(z: i32, behind: bool, graphic: &str) -> String {
    format!(
        r#"<w:r><w:drawing><wp:anchor relativeHeight="{z}" behindDoc="{}"><wp:positionH relativeFrom="column"><wp:posOffset>1080000</wp:posOffset></wp:positionH><wp:positionV relativeFrom="paragraph"><wp:posOffset>0</wp:posOffset></wp:positionV><wp:extent cx="720000" cy="360000"/><wp:wrapNone/><wp:docPr id="1" name="n"/>{graphic}</wp:anchor></w:drawing></w:r>"#,
        u8::from(behind)
    )
}

#[test]
fn the_groups_of_a_docx_are_written_with_all_their_shapes() {
    let red = r#"<a:solidFill><a:srgbClr val="C00000"/></a:solidFill>"#;
    let kids = format!("{}{}", wsp("ellipse", 0, 10, "<a:grpFill/>", ""), wsp("rect", 10, 10, r#"<a:solidFill><a:srgbClr val="0070C0"/></a:solidFill>"#, "<w:p><w:r><w:t>in the group</w:t></w:r></w:p>"));
    let g = wgp(red, &kids);
    let inline = format!(r#"<w:r><w:drawing><wp:inline><wp:extent cx="720000" cy="360000"/><wp:docPr id="2" name="g"/>{g}</wp:inline></w:drawing></w:r>"#);
    let back = floating(5, true, &g);
    let front = floating(3, false, &g);
    let d = of_docx(&format!("<w:p><w:r><w:t>ab</w:t></w:r>{inline}<w:r><w:t>cd</w:t></w:r></w:p><w:p>{front}{back}<w:r><w:t>x</w:t></w:r></w:p>"));
    let (bytes, _) = super::write_bytes(&d).expect("write");
    let c = part(&bytes, "content.xml");
    let groups: Vec<&str> = c.split("<draw:g ").skip(1).map(|g| &g[..g.find("</draw:g>").unwrap()]).collect();
    assert_eq!(groups.len(), 3, "{c}");
    for g in &groups {
        assert_eq!(g.matches("<draw:custom-shape").count(), 2, "{g}");
        assert!(g.contains("in the group"), "{g}");
    }
    assert_eq!(c.matches(r#"fo:wrap-option="wrap""#).count(), 2, "the text turns at the side of the shapes: {c}");
    // The one in the line stands between the letters
    let at = c.find(r#"text:anchor-type="as-char""#).expect("a group in the line");
    assert!(c[..at].contains("ab") && !c[..at].contains("cd"), "{c}");
    // The fill of the group is the fill of the child that asks for it
    assert_eq!(c.matches(r##"draw:fill-color="#c00000""##).count(), 1, "{c}");
    assert!(c.contains(r##"draw:fill-color="#0070c0""##), "{c}");
    // One order for all: behind the text, in the line, in front of the text
    let z = |g: &str| g.split_once(r#"draw:z-index=""#).unwrap().1.split_once('"').unwrap().0.parse::<i32>().unwrap();
    let line = z(groups.iter().find(|g| g.contains("as-char")).unwrap());
    let mut others: Vec<i32> = groups.iter().filter(|g| !g.contains("as-char")).map(|g| z(g)).collect();
    others.sort();
    assert!(others[0] < line && line < others[1], "{others:?} {line}");
}

#[test]
fn the_shapes_of_a_docx_take_the_colours_of_its_theme() {
    let fill = r#"<a:solidFill><a:schemeClr val="accent1"/></a:solidFill>"#;
    let one = format!(r#"<a:graphic><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape">{}</a:graphicData></a:graphic>"#, wsp("ellipse", 0, 20, fill, ""));
    let mut d = of_docx(&format!("<w:p>{}<w:r><w:t>x</w:t></w:r></w:p>", floating(1, false, &one)));
    d.theme_colors = ["FFFFFF", "000000", "EEECE1", "1F497D", "4F81BD", "C0504D", "9BBB59", "8064A2", "4BACC6", "F79646"].map(String::from).to_vec();
    let (bytes, _) = super::write_bytes(&d).expect("write");
    let c = part(&bytes, "content.xml");
    assert!(c.contains(r##"draw:fill-color="#4f81bd""##), "{c}");
}

#[test]
fn the_text_of_a_docx_shape_says_the_look_of_its_style_itself() {
    let text = r#"<w:p><w:pPr><w:pStyle w:val="Big"/></w:pPr><w:r><w:t>Heading of the shape</w:t></w:r></w:p>"#;
    let one = format!(r#"<a:graphic><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape">{}</a:graphicData></a:graphic>"#, wsp("ellipse", 0, 20, "", text));
    let mut d = of_docx(&format!("<w:p>{}<w:r><w:t>x</w:t></w:r></w:p>", floating(1, false, &one)));
    d.box_reader = ooxml::text_box_reader(Default::default(), &[]);
    d.styles.push(typeset::StyleInfo {
        id: "Big".into(),
        name: "Big".into(),
        kind: "paragraph".into(),
        look: typeset::StyleLook { size_pt: Some(40.0), bold: Some(true), ..Default::default() },
        ..Default::default()
    });
    let (bytes, _) = super::write_bytes(&d).expect("write");
    let c = part(&bytes, "content.xml");
    let at = c.find("Heading of the shape").expect("the text");
    let name = c[..at].rsplit(r#"text:style-name=""#).next().unwrap().split('"').next().unwrap();
    let style = &c[c.find(&format!(r#"<style:style style:name="{name}""#)).expect("its style")..];
    let style = &style[..style.find("</style:style>").unwrap()];
    assert!(style.contains(r#"fo:font-size="40pt""#) && style.contains(r#"fo:font-weight="bold""#), "{style}");
}

#[test]
fn photo_fills_and_dashes_of_a_docx_shape_come_back_from_an_odt() {
    let photo = r#"<a:blipFill><a:blip r:embed="rId7"/><a:stretch><a:fillRect/></a:stretch></a:blipFill>"#;
    let line = r#"<a:ln w="25400"><a:solidFill><a:srgbClr val="00AA00"/></a:solidFill><a:prstDash val="sysDot"/></a:ln>"#;
    let shape = wsp("ellipse", 0, 20, photo, "").replace("<a:ln><a:noFill/></a:ln>", line);
    let graphic = format!(r#"<a:graphic><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape">{shape}</a:graphicData></a:graphic>"#);
    let inline = format!(r#"<w:r><w:drawing><wp:inline><wp:extent cx="720000" cy="360000"/><wp:docPr id="2" name="g"/>{graphic}</wp:inline></w:drawing></w:r>"#);
    let body = format!(
        r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:wp="wp" xmlns:a="a" xmlns:wps="wps"><w:body><w:p>{inline}<w:r><w:t>a</w:t></w:r></w:p><w:p>{}<w:r><w:t>b</w:t></w:r></w:p></w:body></w:document>"#,
        floating(1, false, &graphic)
    );
    let bytes = std::sync::Arc::new(b"\x89PNG\r\n\x1a\nphoto".to_vec());
    let media = std::collections::BTreeMap::from([("rId7".to_string(), bytes.clone())]);
    let d = ooxml::parse_document_with(&body, &media).0;
    let (out, _) = super::write_bytes(&d).expect("write");
    let (c, st) = (part(&out, "content.xml"), part(&out, "styles.xml"));
    // Each is one shape, filled with the picture; no picture stands beside it
    assert_eq!((c.matches("<draw:custom-shape").count(), c.matches("<draw:image").count()), (2, 0), "{c}");
    assert!(c.contains(r#"draw:fill="bitmap""#) && c.contains(r#"draw:stroke="dash""#), "{c}");
    assert_eq!((st.matches("<draw:fill-image").count(), st.matches("<draw:stroke-dash").count()), (1, 1), "{st}");
    // Read again: the dash and the picture with its bytes
    let (back, _) = super::read(std::io::Cursor::new(&out)).expect("read");
    let shapes: Vec<&typeset::Paragraph> = back.paragraphs().collect();
    for p in &shapes {
        assert!(p.anchors.iter().any(|a| a.contains(r#"<a:prstDash val="sysDot"/>"#) && ooxml::shape_has_picture_fill(a)), "{:?}", p.anchors);
        assert!(p.images.iter().any(|i| *i.bytes == *bytes || i.parts.iter().any(|x| *x.0 == *bytes)));
    }
    // And saved as a docx the picture is a part that the shape names
    let mut docx = std::io::Cursor::new(Vec::new());
    ooxml::write_with_report(&back, None::<std::io::Cursor<Vec<u8>>>, None, &mut docx).expect("docx");
    let mut z = zip::ZipArchive::new(docx).unwrap();
    let mut x = String::new();
    std::io::Read::read_to_string(&mut z.by_name("word/document.xml").unwrap(), &mut x).unwrap();
    assert!(x.matches("<a:blipFill").count() >= 2 && !x.contains(r#"r:embed="rIdodt"#), "{x}");
}

#[test]
fn the_cut_the_mirror_and_the_turn_of_a_picture_come_back_from_an_odt() {
    // 200 x 100 pixels at 96 dpi
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    png.extend([0, 0, 0, 200, 0, 0, 0, 100, 8, 2, 0, 0, 0, 0, 0, 0, 0]);
    let bytes = std::sync::Arc::new(png);
    let pic = |xfrm: &str| {
        format!(
            r#"<a:graphic><a:graphicData uri="p"><pic:pic><pic:blipFill><a:blip r:embed="rId7"/><a:srcRect l="10000" t="20000" r="30000"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm{xfrm}><a:off x="0" y="0"/><a:ext cx="720000" cy="360000"/></a:xfrm><a:prstGeom prst="rect"/></pic:spPr></pic:pic></a:graphicData></a:graphic>"#
        )
    };
    let inline = format!(r#"<w:r><w:drawing><wp:inline><wp:extent cx="720000" cy="360000"/><wp:docPr id="2" name="g"/>{}</wp:inline></w:drawing></w:r>"#, pic(""));
    let body = format!(
        r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:wp="wp" xmlns:a="a" xmlns:pic="pic"><w:body><w:p>{inline}</w:p><w:p>{}<w:r><w:t>b</w:t></w:r></w:p></w:body></w:document>"#,
        floating(1, false, &pic(r#" rot="1800000" flipH="1""#))
    );
    let media = std::collections::BTreeMap::from([("rId7".to_string(), bytes)]);
    let d = ooxml::parse_document_with(&body, &media).0;
    let (out, _) = super::write_bytes(&d).expect("write");
    let c = part(&out, "content.xml");
    assert_eq!(c.matches(r#"fo:clip="rect("#).count(), 2, "{c}");
    assert!(c.contains(r#"style:mirror="horizontal""#) && c.contains("draw:transform="), "{c}");
    let (back, _) = super::read(std::io::Cursor::new(&out)).expect("read");
    let near = |a: [f32; 4], b: [f32; 4]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 0.001);
    // 60% of the width and 80% of the height fill the box
    let fill = [-1.0 / 6.0, -0.25, -0.5, 0.0];
    let p: Vec<&typeset::Paragraph> = back.paragraphs().collect();
    assert!(near(d.paragraphs().next().unwrap().images[0].fill.unwrap(), fill));
    assert!(near(p[0].images[0].fill.unwrap(), fill), "{:?}", p[0].images[0].fill);
    let a = &p[1].anchors[0];
    assert!(near(ooxml::src_rect_of(a).unwrap(), [0.1, 0.2, 0.3, 0.0]), "{a}");
    let turn = ooxml::group::xfrm_turn(&a[a.find("<pic:spPr").unwrap()..]);
    assert!((turn.deg - 30.0).abs() < 0.1 && turn.flip_h && !turn.flip_v, "{turn:?}");
}

#[test]
fn the_photos_of_a_group_stay_with_their_shapes_and_keep_their_cut() {
    let fill = |id: &str, rect: &str| format!(r#"<a:blipFill dpi="0" rotWithShape="1"><a:blip r:embed="{id}"/><a:srcRect/><a:stretch><a:fillRect{rect}/></a:stretch></a:blipFill>"#);
    let two = fill("rId8", r#" l="-30000" t="-1071805" r="-70000" b="2""#);
    let group = wgp("", &format!("{}{}", wsp("rect", 0, 10, &fill("rId7", ""), ""), wsp("rect", 10, 10, &two, "")));
    let body = format!(
        r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:wp="wp" xmlns:a="a" xmlns:wps="wps" xmlns:wpg="wpg"><w:body><w:p>{}<w:r><w:t>b</w:t></w:r></w:p></w:body></w:document>"#,
        floating(1, false, &group)
    );
    let photo = |n: &str| std::sync::Arc::new([b"\x89PNG\r\n\x1a\n", n.as_bytes()].concat());
    let media = std::collections::BTreeMap::from([("rId7".to_string(), photo("one")), ("rId8".to_string(), photo("two"))]);
    let d = ooxml::parse_document_with(&body, &media).0;
    let (out, _) = super::write_bytes(&d).expect("write");
    let (c, st) = (part(&out, "content.xml"), part(&out, "styles.xml"));
    assert_eq!(st.matches("<draw:fill-image ").count(), 2, "{st}");
    // 200% wide beginning 30% before the box: 15% of its width; 1171.8% high, all of it above
    assert!(c.contains(r#"draw:fill-image-ref-point-x="85%""#) && c.contains(r#"draw:fill-image-ref-point-y="9%""#), "{c}");
    let (back, _) = super::read(std::io::Cursor::new(&out)).expect("read");
    let p = back.paragraphs().next().unwrap();
    let fills: Vec<[f32; 4]> = p.anchors.iter().flat_map(|a| a.split("<a:blipFill").skip(1)).map(|x| ooxml::shown_of(x).unwrap_or_default()).collect();
    assert_eq!(fills.len(), 2, "{:?}", p.anchors);
    assert_eq!(fills[0], [0.0; 4]);
    assert!((fills[1][0] + 0.3).abs() < 0.01 && (fills[1][2] + 0.7).abs() < 0.01 && fills[1][1] < -10.5 && fills[1][3] <= 0.001, "{:?}", fills[1]);
    let found: Vec<&[u8]> = p.images.iter().map(|i| &i.bytes[8..]).collect();
    assert_eq!(found, [b"one", b"two"]);
}

#[test]
fn the_arrow_heads_of_a_line_come_back_from_an_odt() {
    let ends = r#"<a:headEnd type="oval" w="med" len="med"/><a:tailEnd type="stealth" w="lg" len="sm"/>"#;
    let line = |prst: &str| {
        let ln = format!(r#"<a:ln w="28575"><a:solidFill><a:srgbClr val="0000FF"/></a:solidFill>{ends}</a:ln>"#);
        let shape = wsp(prst, 0, 20, "", "").replace("<a:ln><a:noFill/></a:ln>", &ln);
        floating(1, false, &format!(r#"<a:graphic><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape">{shape}</a:graphicData></a:graphic>"#))
    };
    let d = of_docx(&format!("<w:p>{}<w:r><w:t>a</w:t></w:r></w:p><w:p>{}<w:r><w:t>b</w:t></w:r></w:p>", line("line"), line("curvedConnector3")));
    let (out, _) = super::write_bytes(&d).expect("write");
    let (c, st) = (part(&out, "content.xml"), part(&out, "styles.xml"));
    assert!(st.contains(r#"draw:display-name="msArrowOvalEnd 5""#) && st.contains(r#"draw:display-name="msArrowStealthEnd 7""#), "{st}");
    assert!(c.contains(r#"draw:marker-start-center="true""#) && c.contains(r#"draw:marker-end-center="false""#), "{c}");
    let (back, _) = super::read(std::io::Cursor::new(&out)).expect("read");
    for p in back.paragraphs() {
        assert!(p.anchors[0].contains(ends), "{}", p.anchors[0]);
    }
}

// ---- indents in characters (`loext:margin-left="4ic"`) -----------------------------------------

/// Paragraphs on "Standard" (East Asian text of 10pt) and on a style that states its indents in
/// characters for text of 14pt. The lengths are those of LibreOffice 26.8.3.1's PDF
fn in_chars() -> Document {
    let styles = r##"<office:styles><style:default-style style:family="paragraph"><style:text-properties fo:font-size="8pt" style:font-size-asian="8pt"/></style:default-style><style:style style:name="Standard" style:family="paragraph"><style:text-properties fo:font-size="12pt" style:font-size-asian="10pt"/></style:style><style:style style:name="Ind" style:family="paragraph" style:parent-style-name="Standard"><style:paragraph-properties loext:margin-left="4ic" loext:text-indent="-2ic" loext:margin-right="3ic"/><style:text-properties style:font-size-asian="14pt"/></style:style><style:style style:name="Ind20" style:family="paragraph" style:parent-style-name="Ind"><style:text-properties style:font-size-asian="20pt"/></style:style></office:styles>"##;
    let one = |name: &str, parent: &str, para: &str, text: &str| {
        format!(r#"<style:style style:name="{name}" style:family="paragraph" style:parent-style-name="{parent}"><style:paragraph-properties {para}/><style:text-properties {text}/></style:style>"#)
    };
    let auto = [
        one("A", "Standard", r#"loext:margin-left="1.67ic" loext:text-indent="-1ic""#, ""),
        one("B", "Standard", r#"loext:margin-left="4ic""#, r#"style:font-size-asian="16pt""#),
        one("C", "Standard", r#"loext:margin-left="2ic" fo:margin-left="1cm""#, ""),
        one("D", "Standard", r#"fo:margin-left="1cm" loext:margin-left="2ic""#, ""),
        one("E", "Ind", r#"fo:margin-left="0cm""#, ""),
        one("F", "Ind", "", r#"style:font-size-asian="20pt""#),
        one("G", "Standard", r#"loext:margin-left="2em""#, ""),
    ]
    .concat();
    let names = ["A", "B", "C", "D", "E", "F", "G", "Ind", "Ind20"];
    from_parts(&names.map(|n| format!(r#"<text:p text:style-name="{n}">x</text:p>"#)).concat(), &auto, styles, "")
}

/// Left, first line and right of each paragraph as the page has them, in points
fn indents(d: &Document) -> Vec<(f32, f32, f32)> {
    let c = typeset::theme::compose(d, &typeset::theme::default_theme());
    paras_of(&c).iter().map(|p| [p.left_twips, p.first_line_twips, p.right_twips].map(|v| v as f32 / 20.0)).map(|[a, b, c]| (a, b, c)).collect()
}

#[test]
fn an_indent_in_characters_is_as_wide_as_the_east_asian_text_of_the_paragraph() {
    let want = [
        (16.7, -10.0, 0.0),
        (64.0, 0.0, 0.0),
        // (the one that is written last counts)
        (28.35, 0.0, 0.0),
        (20.0, 0.0, 0.0),
        (0.0, -28.0, 42.0),
        (80.0, -40.0, 60.0),
        (24.0, 0.0, 0.0),
        (56.0, -28.0, 42.0),
        (80.0, -40.0, 60.0),
    ];
    let d = in_chars();
    let check = |d: &Document| {
        for (k, (a, b)) in indents(d).iter().zip(want).enumerate() {
            assert!((a.0 - b.0).abs() < 0.06 && (a.1 - b.1).abs() < 0.06 && (a.2 - b.2).abs() < 0.06, "paragraph {k}: {a:?}, not {b:?}");
        }
    };
    check(&d);
    let (b, bytes) = again(&d);
    check(&b);
    // A docx gets the lengths
    let mut buf = std::io::Cursor::new(Vec::new());
    ooxml::write(&d, &mut buf).expect("docx");
    let x = part(buf.get_ref(), "word/document.xml");
    assert!(x.contains(r#"w:left="334""#) && !x.contains("Chars="), "{x}");
    // They are written in characters again, and an indent that was edited in a length
    let c = part(&bytes, "content.xml");
    assert!(c.contains(r#"loext:margin-left="1.67ic""#) && c.contains(r#"loext:text-indent="-1ic""#), "{c}");
    let mut e = d.clone();
    let typeset::Block::Para(p) = &mut e.blocks[0] else { panic!("no paragraph") };
    p.left_twips = 1000;
    let c = part(&again(&e).1, "content.xml");
    assert!(c.contains(r#"fo:margin-left="50pt""#) && !c.contains("1.67ic"), "{c}");
}

#[test]
fn an_indent_of_a_style_in_characters_is_replaced_when_the_style_is_edited() {
    let mut d = in_chars();
    d.styles.iter_mut().find(|s| s.id == "Ind").expect("Ind").para.left_twips = Some(400);
    let (b, bytes) = again(&d);
    let st = part(&bytes, "styles.xml");
    let i = st.find(r#"style:name="Ind""#).expect("Ind");
    let def = &st[i..i + st[i..].find("</style:style>").unwrap()];
    assert!(def.contains(r#"fo:margin-left="20pt""#) && !def.contains("loext:margin-left") && def.contains(r#"loext:text-indent="-2ic""#), "{def}");
    assert!((indents(&b)[7].0 - 20.0).abs() < 0.06);
}

#[test]
fn a_shape_takes_no_border_from_the_frame_style_above_its_own() {
    let shape = |stroke: &str| {
        from_parts(
            r#"<text:p><draw:custom-shape text:anchor-type="char" draw:style-name="s" svg:x="1cm" svg:y="1cm" svg:width="3cm" svg:height="1cm"><text:p>a</text:p><draw:enhanced-geometry draw:type="ooxml-rect"/></draw:custom-shape></text:p>"#,
            &format!(r##"<style:style style:name="s" style:family="graphic" style:parent-style-name="Frame"><style:graphic-properties draw:stroke="{stroke}" svg:stroke-color="#ff0000"/></style:style>"##),
            r##"<office:styles><style:style style:name="Frame" style:family="graphic"><style:graphic-properties fo:border="0.06pt solid #000000"/></style:style></office:styles>"##,
            "",
        )
    };
    let line = |d: &Document| ooxml::foreign_shape(&paras_of(d)[0].anchors[0]).expect("shape").look.line;
    assert_eq!(line(&shape("none")), None);
    assert!(line(&shape("solid")).is_some_and(|c| c.to_ascii_lowercase().contains("ff0000")));
}

#[test]
fn a_table_in_a_shape_is_read_and_written_back_there() {
    let d = from_parts(
        r#"<text:p><draw:custom-shape text:anchor-type="char" svg:x="1cm" svg:y="1cm" svg:width="6cm" svg:height="3cm"><loext:table table:name="T"><loext:table-column/><loext:table-row><loext:table-cell office:value-type="string"><text:p>in a cell</text:p></loext:table-cell></loext:table-row></loext:table><text:p>below</text:p><draw:enhanced-geometry draw:type="ooxml-rect"/></draw:custom-shape></text:p>"#,
        "",
        "",
        "",
    );
    let check = |d: &Document| {
        let b = d.text_boxes.values().next().expect("no text");
        assert!(matches!(&b[0], typeset::Block::Table(t) if typeset::paras_text(&t.rows[0][0].paragraphs) == "in a cell"));
    };
    check(&d);
    let (b, bytes) = again(&d);
    check(&b);
    let c = part(&bytes, "content.xml");
    assert_eq!((c.matches("<loext:table ").count(), c.matches("in a cell").count(), c.contains("<table:table")), (1, 1, false), "{c}");
}

/// The width of the letters (`style:text-scale`) was written but not read: "はい・いいえ" at 86%
/// broke in a narrow cell
#[test]
fn the_width_of_letters_is_read_and_written_back() {
    let d = built(
        r#"<text:p><text:span text:style-name="T1">narrow</text:span><text:span text:style-name="T2">plain</text:span></text:p>"#,
        r#"<style:style style:name="T1" style:family="text"><style:text-properties style:text-scale="86%"/></style:style><style:style style:name="T2" style:family="text"><style:text-properties style:text-scale="100%"/></style:style>"#,
        "",
    );
    let widths = |d: &Document| paras_of(d)[0].runs.iter().map(|r| r.fmt.w_pct).collect::<Vec<_>>();
    assert_eq!(widths(&d), [86.0, 0.0]);
    let (b, bytes) = again(&d);
    assert_eq!(widths(&b), [86.0, 0.0]);
    assert!(part(&bytes, "content.xml").contains(r#"style:text-scale="86%""#));
}

/// The kinds and colours of underlines, the borders round text, the last line of justified text and
/// the broken lines of cells were not read
#[test]
fn the_looks_of_lines_are_read_and_written_back() {
    let d = built(
        r#"<text:p text:style-name="P1"><text:span text:style-name="T1">wave</text:span><text:span text:style-name="T2">box</text:span></text:p><table:table table:name="T"><table:table-column/><table:table-row><table:table-cell table:style-name="C1"><text:p>c</text:p></table:table-cell></table:table-row></table:table>"#,
        r##"<style:style style:name="P1" style:family="paragraph"><style:paragraph-properties fo:text-align="justify" fo:text-align-last="justify"/></style:style><style:style style:name="T1" style:family="text"><style:text-properties style:text-underline-style="wave" style:text-underline-width="bold" style:text-underline-color="#ff0000"/></style:style><style:style style:name="T2" style:family="text"><style:text-properties loext:border="0.5pt solid #0000ff" loext:padding="1pt"/></style:style><style:style style:name="C1" style:family="table-cell"><style:table-cell-properties fo:border-top="0.5pt dotted #000000" fo:border-bottom="1pt dashed #00ff00" fo:border-left="1pt fine-dashed #000000" fo:border-right="0.5pt solid #000000"/></style:style>"##,
        "",
    );
    let check = |d: &Document| {
        let p = paras_of(d)[0];
        assert_eq!(p.align, typeset::Align::Distribute);
        let u = p.runs[0].fmt.deco().expect("no look");
        assert_eq!((u.style, u.heavy, u.color.as_deref()), (typeset::deco::UlStyle::Wave, true, Some("FF0000")));
        let b = p.runs[1].fmt.border().expect("no border");
        assert_eq!((b.w_pt, b.pad_pt), (0.5, 1.0));
        let t = d.blocks.iter().find_map(|b| if let typeset::Block::Table(t) = b { Some(t) } else { None }).expect("no table");
        let kinds = t.rows[0][0].borders.pens.map(|p| p.map_or(0, |p| p.dash()));
        assert_eq!(kinds[..4], [1, 5, 2, 0]);
    };
    check(&d);
    let (b, bytes) = again(&d);
    check(&b);
    let c = part(&bytes, "content.xml");
    for say in [r#"fo:text-align-last="justify""#, r##"style:text-underline-color="#ff0000""##, "0.5pt dotted", "1pt dashed", "1pt fine-dashed"] {
        assert!(c.contains(say), "{say}: {c}");
    }
}

#[test]
fn the_rows_under_merged_cells_keep_their_cells_apart_and_have_their_borders() {
    let cell = |n: &str, side: &str| format!(r##"<style:style style:name="{n}" style:family="table-cell"><style:table-cell-properties fo:border-{side}="1.5pt solid #000000" fo:border-bottom="0.75pt dashed #ff0000"/></style:style>"##);
    let auto = format!(r#"<style:style style:name="Co" style:family="table-column"><style:table-column-properties style:column-width="3cm"/></style:style>{}{}"#, cell("A", "left"), cell("B", "right"));
    let cov = "<table:covered-table-cell/>";
    let body = format!(
        r#"<table:table><table:table-column table:style-name="Co" table:number-columns-repeated="4"/><table:table-row><table:table-cell table:style-name="A" table:number-rows-spanned="3"><text:p>a</text:p></table:table-cell><table:table-cell table:style-name="B" table:number-rows-spanned="3" table:number-columns-spanned="2"><text:p>b</text:p></table:table-cell>{cov}<table:table-cell><text:p>1</text:p></table:table-cell></table:table-row><table:table-row>{cov}{cov}{cov}<table:table-cell><text:p>2</text:p></table:table-cell></table:table-row><table:table-row>{cov}{cov}{cov}<table:table-cell><text:p>3</text:p></table:table-cell></table:table-row></table:table>"#
    );
    let look = |d: &Document| {
        let t = d.blocks.iter().find_map(|b| if let typeset::Block::Table(t) = b { Some(t) } else { None }).expect("table");
        for (ri, row) in t.rows.iter().enumerate().skip(1) {
            let spans: Vec<_> = row.iter().map(|c| (c.col_span.max(1), c.v_merge == typeset::VMerge::Continue)).collect();
            assert_eq!(spans, [(1, true), (2, true), (1, false)], "row {ri}");
            let (a, b) = (&row[0].borders, &row[1].borders);
            assert_eq!((a.left, a.left_pt, b.right, b.right_pt), (Some(true), 1.5, Some(true), 1.5), "row {ri}");
            // the bottom is the last row's
            let bottom = (ri == 2).then_some([255, 0, 0]);
            assert_eq!((a.bottom == Some(true), a.bottom_rgb, b.bottom_rgb), (ri == 2, bottom, bottom), "row {ri}");
        }
    };
    let d = built(&body, &auto, "");
    look(&d);
    look(&again(&d).0);
}

#[test]
fn a_chart_gets_its_own_picture_when_the_names_are_one_apart() {
    let after = |files: &[&str]| {
        let names: Vec<String> = files.iter().map(|s| s.to_string()).collect();
        let mut media = names.iter().filter(|n| n.starts_with("ObjectR")).map(|n| (n.clone(), std::sync::Arc::new(n.clone().into_bytes()))).collect();
        super::objects_take_their_pictures(&mut media, &names);
        media.into_iter().map(|(k, v)| (k[19..].to_string(), String::from_utf8(v[19..].to_vec()).unwrap())).collect::<Vec<_>>()
    };
    let pairs = |v: &[(&str, &str)]| v.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect::<Vec<_>>();
    // as LibreOffice writes the charts of a docx
    let charts = ["Object 2/content.xml", "Object 3/content.xml", "ObjectReplacements/Object 1", "ObjectReplacements/Object 2"];
    assert_eq!(after(&charts), pairs(&[("Object 2", "Object 1"), ("Object 3", "Object 2")]));
    // names that fit stay, and so do those that are not all one apart
    let fit = ["Object 1/content.xml", "Object 2/content.xml", "ObjectReplacements/Object 1", "ObjectReplacements/Object 2"];
    assert_eq!(after(&fit), pairs(&[("Object 1", "Object 1"), ("Object 2", "Object 2")]));
    assert_eq!(after(&charts[1..]), pairs(&[("Object 1", "Object 1"), ("Object 2", "Object 2")]));
}

/// `style:tab-stop-distance` of the default style is the default tab distance of the document. It
/// is read, written again and goes into a docx
#[test]
fn the_default_tab_distance_is_kept() {
    let styles = r##"<office:styles><style:default-style style:family="paragraph"><style:paragraph-properties style:tab-stop-distance="1.482cm"/><style:text-properties fo:font-size="10.5pt"/></style:default-style></office:styles>"##;
    let d = from_parts("<text:p>a<text:tab/>b</text:p>", "", styles, "");
    assert_eq!(d.kinsoku_rules.tab_twips, Some(840));
    let (b, bytes) = again(&d);
    assert_eq!(b.kinsoku_rules.tab_twips, Some(840));
    assert!(part(&bytes, "styles.xml").contains("style:tab-stop-distance=\"1.482cm\""));
}

/// White space as LibreOffice reads it: one space after a tab, a line break or a `text:s` and at
/// the end of the paragraph stays, the ones at the start go
#[test]
fn single_spaces_after_a_tab_and_at_the_end_stay() {
    let d = built("<text:p>  a<text:tab/>  b<text:line-break/> c<text:s/> d  </text:p>", "", "");
    let text: String = paras_of(&d)[0].runs.iter().map(|r| r.text.as_str()).collect();
    assert_eq!(text, "a\t b\n c  d ");
}

/// The unseen mark LibreOffice has at the start of a content control is East Asian after Japanese
/// text, with the look of the text inside: it is read, because the line grows with it. After Latin
/// text it is as high as the text it stands before, and nothing is kept
#[test]
fn the_start_of_a_content_control_after_japanese_text_is_read() {
    let auto = r#"<style:style style:name="T" style:family="text"><style:text-properties fo:font-size="8pt" style:font-size-asian="20pt"/></style:style>"#;
    let start = |before: &str| {
        let d = from_parts(&format!(r#"<text:p>{before}<loext:content-control loext:id="1"><text:span text:style-name="T">bc</text:span></loext:content-control></text:p>"#), auto, "", "");
        let p = d.paragraphs().next().unwrap();
        p.runs.last().unwrap().fmt.odf_control.as_ref().and_then(|c| c.start.as_ref().map(|s| s.1))
    };
    assert_eq!(start("漢"), Some(20.0));
    assert_eq!(start("a"), None);
}

/// A table whose width is a share of the room goes by the page it stands on
#[test]
fn a_table_of_shares_goes_by_the_page_it_stands_on() {
    let layout = |n: u32, m: &str| format!(r#"<style:page-layout style:name="pm{n}"><style:page-layout-properties fo:page-width="21cm" fo:page-height="29.7cm" fo:margin-left="{m}" fo:margin-right="{m}"/></style:page-layout>"#);
    let styles = format!(
        r#"<office:automatic-styles>{}{}</office:automatic-styles><office:master-styles><style:master-page style:name="Standard" style:page-layout-name="pm1"/><style:master-page style:name="Two" style:page-layout-name="pm2"/></office:master-styles>"#,
        layout(1, "1cm"), layout(2, "3cm")
    );
    let auto = r#"<style:style style:name="P" style:family="paragraph" style:master-page-name="Two"/><style:style style:name="Ta" style:family="table"><style:table-properties style:rel-width="100%"/></style:style><style:style style:name="A" style:family="table-column"><style:table-column-properties style:rel-column-width="1*"/></style:style><style:style style:name="B" style:family="table-column"><style:table-column-properties style:rel-column-width="2*"/></style:style>"#;
    let t = r#"<table:table table:style-name="Ta"><table:table-column table:style-name="A"/><table:table-column table:style-name="B"/><table:table-row><table:table-cell><text:p>a</text:p></table:table-cell><table:table-cell><text:p>b</text:p></table:table-cell></table:table-row></table:table>"#;
    let d = from_parts(&format!(r#"<text:p>x</text:p>{t}<text:p text:style-name="P">y</text:p>{t}"#), auto, &styles, "");
    let widths: Vec<Vec<f32>> = d.blocks.iter().filter_map(|b| if let typeset::Block::Table(t) = b { Some(t.col_mm.clone()) } else { None }).collect();
    assert_eq!(widths.len(), 2);
    for (w, want) in widths.iter().zip([[190.0 / 3.0, 380.0 / 3.0], [50.0, 100.0]]) {
        assert!(w.iter().zip(want).all(|(a, b)| (a - b).abs() < 0.1), "{w:?} {want:?}");
    }
}

/// The alignment of a list number and the distance of each line of a border are kept on saving
#[test]
fn number_alignment_and_border_distances_are_kept() {
    let auto = r##"<style:style style:name="H" style:family="paragraph"><style:paragraph-properties fo:border-bottom="1pt solid #000000" fo:border-top="1pt solid #000000" fo:border-left="none" fo:border-right="none" fo:padding-top="2pt" fo:padding-bottom="8pt" fo:padding-left="0cm" fo:padding-right="0cm"/></style:style><text:list-style style:name="Ls"><text:list-level-style-number text:level="1" style:num-suffix="." style:num-format="I"><style:list-level-properties text:list-level-position-and-space-mode="label-alignment" fo:text-align="end"><style:list-level-label-alignment text:label-followed-by="listtab" fo:text-indent="-1cm" fo:margin-left="4cm"/></style:list-level-properties></text:list-level-style-number></text:list-style>"##;
    let d = built(r#"<text:p text:style-name="H">h</text:p><text:list text:style-name="Ls"><text:list-item><text:p>i</text:p></text:list-item></text:list>"#, auto, "");
    for d in [&d, &again(&d).0] {
        let p: Vec<_> = d.paragraphs().collect();
        assert_eq!((p[0].border.space_of(0), p[0].border.space_of(2)), (2.0, 8.0));
        assert_eq!(p[1].list_jc, 1.0);
    }
}

/// A box with a numbered list and one with bullets, over a list of the body with another mark
fn boxed_lists() -> Document {
    let auto = r#"<style:style style:name="fr1" style:family="graphic"><style:graphic-properties style:vertical-pos="from-top" style:vertical-rel="paragraph" style:horizontal-pos="from-left" style:horizontal-rel="page-content"/></style:style><text:list-style style:name="N"><text:list-level-style-number text:level="1" style:num-format="1" style:num-prefix="(" style:num-suffix=")"/></text:list-style><text:list-style style:name="B"><text:list-level-style-bullet text:level="1" text:bullet-char="・"/></text:list-style><text:list-style style:name="S"><text:list-level-style-bullet text:level="1" text:bullet-char="★"/></text:list-style>"#;
    let list = |name: &str| format!(r#"<text:list text:style-name="{name}"><text:list-item><text:p>first</text:p></text:list-item><text:list-item><text:p>second</text:p></text:list-item></text:list>"#);
    let frame = |y: u32, name: &str| format!(r#"<text:p><draw:frame draw:style-name="fr1" text:anchor-type="paragraph" svg:x="0cm" svg:y="{y}cm" svg:width="6cm"><draw:text-box fo:min-height="1cm">{}</draw:text-box></draw:frame>text</text:p>"#, list(name));
    from_parts(&format!("{}{}{}", list("S"), frame(0, "N"), frame(4, "B")), auto, "", "")
}

/// The marks of the lists in the boxes, in the order of the anchors
fn marks_in_boxes(d: &Document) -> Vec<(typeset::ListKind, String)> {
    d.text_box_sources()
        .iter()
        .flat_map(|c| d.text_boxes[c].iter())
        .filter_map(|b| match b {
            typeset::Block::Para(p) if p.list != typeset::ListKind::None => Some((p.list, p.list_text.clone().unwrap_or_default())),
            _ => None,
        })
        .collect()
}

#[test]
fn a_list_in_a_text_box_has_the_mark_of_its_own_definition() {
    // The page showed the default bullets: the text of a box names its lists by number, and
    // nothing behind it said what the numbers are
    use typeset::ListKind::{Bullet, Number};
    let want = [(Number, "(%1)"), (Number, "(%1)"), (Bullet, "・"), (Bullet, "・")].map(|(k, t)| (k, t.to_string()));
    let d = boxed_lists();
    assert_eq!(marks_in_boxes(&d), want);
    let (back, _) = again(&d);
    assert_eq!(marks_in_boxes(&back), want);
}

#[test]
fn a_docx_defines_the_lists_in_the_text_boxes_of_an_odt() {
    let d = boxed_lists();
    let save = |d: &Document| {
        let mut out = std::io::Cursor::new(Vec::new());
        ooxml::write(d, &mut out).unwrap();
        out.into_inner()
    };
    let bytes = save(&d);
    let (doc, num) = (part(&bytes, "word/document.xml"), part(&bytes, "word/numbering.xml"));
    let named: std::collections::BTreeSet<&str> = doc.split(r#"<w:numId w:val=""#).skip(1).map(|s| &s[..s.find('"').unwrap()]).collect();
    assert_eq!(named.len(), 3, "{named:?}");
    for id in named {
        assert_eq!(num.matches(&format!(r#"<w:num w:numId="{id}">"#)).count(), 1, "{id}: {num}");
    }
    assert!(num.find("<w:num ").unwrap() > num.rfind("<w:abstractNum ").unwrap(), "{num}");
    let (back, _) = ooxml::read(std::io::Cursor::new(&bytes)).unwrap();
    assert_eq!(marks_in_boxes(&back), marks_in_boxes(&d));
    // What was saved before in the same program changes nothing
    let other = Document { blocks: vec![typeset::Block::Para(typeset::Paragraph { list: typeset::ListKind::Bullet, list_text: Some("◆".into()), ..Default::default() })], ..Default::default() };
    save(&other);
    assert_eq!(part(&save(&boxed_lists()), "word/document.xml"), doc);
}

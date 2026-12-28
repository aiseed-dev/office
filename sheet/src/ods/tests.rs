use std::io::{Cursor, Write};

use book::{Pos, Value};

/// A minimal ods around the given `<office:spreadsheet>` body
fn ods(body: &str, auto_styles: &str) -> Vec<u8> {
    let content = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:calcext="urn:org:documentfoundation:names:experimental:calc:xmlns:calcext:1.0" office:version="1.3"><office:automatic-styles>{auto_styles}</office:automatic-styles><office:body><office:spreadsheet>{body}</office:spreadsheet></office:body></office:document-content>"#
    );
    let mut buf = Cursor::new(Vec::new());
    {
        let mut z = zip::ZipWriter::new(&mut buf);
        let st = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        z.start_file("mimetype", st).unwrap();
        z.write_all(b"application/vnd.oasis.opendocument.spreadsheet").unwrap();
        z.start_file("content.xml", st).unwrap();
        z.write_all(content.as_bytes()).unwrap();
        z.finish().unwrap();
    }
    buf.into_inner()
}

fn read(bytes: Vec<u8>) -> (book::Book, super::Report) {
    super::read(Cursor::new(bytes)).expect("reads")
}

#[test]
fn values_of_every_type_are_read() {
    let body = r#"<table:table table:name="S"><table:table-row>
<table:table-cell office:value-type="float" office:value="1.5"><text:p>1.5</text:p></table:table-cell>
<table:table-cell office:value-type="string"><text:p>a</text:p><text:p>b<text:s text:c="2"/>c</text:p></table:table-cell>
<table:table-cell office:value-type="boolean" office:boolean-value="true"><text:p>TRUE</text:p></table:table-cell>
<table:table-cell office:value-type="date" office:date-value="2026-08-04"><text:p>2026/8/4</text:p></table:table-cell>
<table:table-cell office:value-type="time" office:time-value="PT12H00M00S"><text:p>12:00</text:p></table:table-cell>
<table:table-cell office:value-type="percentage" office:value="0.25"><text:p>25%</text:p></table:table-cell>
</table:table-row></table:table>"#;
    let (b, rep) = read(ods(body, ""));
    let s = &b.sheets[0];
    assert_eq!(s.name, "S");
    assert_eq!(s.value(Pos::new(0, 0)), Value::Number(1.5));
    assert_eq!(s.value(Pos::new(0, 1)), Value::Text("a\nb  c".into()));
    assert_eq!(s.value(Pos::new(0, 2)), Value::Bool(true));
    // 2026-08-04 is serial 46238 counted from 1899-12-30
    assert_eq!(s.value(Pos::new(0, 3)), Value::Number(46238.0));
    assert_eq!(s.value(Pos::new(0, 4)), Value::Number(0.5));
    assert_eq!(s.value(Pos::new(0, 5)), Value::Number(0.25));
    assert!(rep.is_lossless());
}

#[test]
fn repeated_cells_and_rows_are_spread_and_empty_ones_only_move_on() {
    let body = r#"<table:table table:name="S">
<table:table-row table:number-rows-repeated="2"><table:table-cell table:number-columns-repeated="2" office:value-type="float" office:value="7"/><table:table-cell table:number-columns-repeated="16382"/></table:table-row>
<table:table-row table:number-rows-repeated="1048570"><table:table-cell table:number-columns-repeated="16384"/></table:table-row>
</table:table>"#;
    let (b, _) = read(ods(body, ""));
    let s = &b.sheets[0];
    for p in [Pos::new(0, 0), Pos::new(0, 1), Pos::new(1, 0), Pos::new(1, 1)] {
        assert_eq!(s.value(p), Value::Number(7.0), "{p:?}");
    }
    assert_eq!(s.cells.len(), 4);
}

#[test]
fn formulas_keep_their_cached_values_and_merges_are_read() {
    let body = r#"<table:table table:name="S"><table:table-row>
<table:table-cell table:number-columns-spanned="2" table:number-rows-spanned="1" office:value-type="string"><text:p>Title</text:p></table:table-cell><table:covered-table-cell/>
<table:table-cell table:formula="of:=SUM([.A2:.B2])" office:value-type="float" office:value="3"><text:p>3</text:p></table:table-cell>
</table:table-row><table:table-row>
<table:table-cell office:value-type="float" office:value="1"/><table:table-cell office:value-type="float" office:value="2"/>
<table:table-cell table:formula="of:=1/0" office:value-type="string" calcext:value-type="error"><text:p>#DIV/0!</text:p></table:table-cell>
</table:table-row></table:table>"#;
    let (b, _) = read(ods(body, ""));
    let s = &b.sheets[0];
    assert_eq!(s.merges, vec![(Pos::new(0, 0), Pos::new(0, 1))]);
    let f = s.get(Pos::new(0, 2)).unwrap();
    assert_eq!(f.formula.as_deref(), Some("SUM(A2:B2)"));
    assert_eq!(f.value, Value::Number(3.0));
    assert_eq!(s.value(Pos::new(1, 2)), Value::Error("#DIV/0!".into()));
}

#[test]
fn widths_heights_and_hidden_rows_come_from_the_styles() {
    let styles = r#"<style:style style:name="co1" style:family="table-column"><style:table-column-properties style:column-width="2.5cm"/></style:style>
<style:style style:name="co2" style:family="table-column"><style:table-column-properties style:column-width="0.889in"/></style:style>
<style:style style:name="ro1" style:family="table-row"><style:table-row-properties style:row-height="0.5in" style:use-optimal-row-height="false"/></style:style>
<style:style style:name="ta1" style:family="table"><style:table-properties table:display="false"/></style:style>"#;
    let body = r#"<table:table table:name="S" table:style-name="ta1">
<table:table-column table:style-name="co1"/><table:table-column table:style-name="co2" table:number-columns-repeated="16383"/>
<table:table-row table:style-name="ro1"><table:table-cell office:value-type="float" office:value="1"/></table:table-row>
<table:table-row table:visibility="collapse"><table:table-cell office:value-type="float" office:value="2"/></table:table-row>
</table:table>"#;
    let (b, _) = read(ods(body, styles));
    let s = &b.sheets[0];
    assert!(s.hidden);
    assert_eq!(s.col_mm.get(&0).copied(), Some(25.0));
    assert!((s.default_col_mm.unwrap() - 22.58).abs() < 0.01);
    assert_eq!(s.row_height.get(&0).copied(), Some(36.0));
    assert!(s.row_hidden.contains(&1));
}

#[test]
fn a_comment_is_read_and_kept_out_of_the_cell_text() {
    let body = r#"<table:table table:name="S"><table:table-row>
<table:table-cell office:value-type="string"><office:annotation><text:p>note</text:p></office:annotation><text:p>v</text:p></table:table-cell>
</table:table-row></table:table>"#;
    let (b, rep) = read(ods(body, ""));
    assert_eq!(b.sheets[0].value(Pos::new(0, 0)), Value::Text("v".into()));
    assert!(rep.is_lossless(), "{:?}", rep.unsupported);
    assert_eq!(b.sheets[0].comments[&Pos::new(0, 0)].text(), "note");
}

/// A quotation made by LibreOffice 24.2 from sample/見積書.xlsx
/// (`tools/lo_pdf.py --to ods`)
#[test]
fn a_quotation_saved_by_libreoffice() {
    let bytes = include_bytes!("testdata/quote.ods").to_vec();
    let (b, _) = read(bytes);
    let s = &b.sheets[0];
    assert_eq!(s.name, "見積書");
    assert_eq!(s.value(Pos::new(0, 0)), Value::Text("御 見 積 書".into()));
    assert!(s.merges.contains(&(Pos::new(0, 0), Pos::new(0, 5))));
    let total = s.get(Pos::new(5, 2)).unwrap();
    assert_eq!(total.formula.as_deref(), Some("F18"));
    assert_eq!(total.value, Value::Number(640200.0));
    let line = s.get(Pos::new(10, 5)).unwrap();
    assert_eq!(line.formula.as_deref(), Some("C11*E11"));
    assert_eq!(line.value, Value::Number(450000.0));
}

/// A comment, a picture and a shape are written into their cells and read
/// back the same
#[test]
fn comments_pictures_and_shapes_round_trip() {
    let mut b = book::Book::new();
    let sh = &mut b.sheets[0];
    sh.set(Pos::new(0, 0), book::Cell { value: Value::Text("見出し".into()), ..Default::default() });
    sh.comments.insert(
        Pos::new(0, 0),
        book::CommentThread { done: false, entries: vec![book::CommentEntry { who: "山田".into(), when: "2026-10-05T09:00:00".into(), text: "確認".into() }] },
    );
    // A 1x1 PNG
    let png: Vec<u8> = vec![
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13, 0x49, 0x48, 0x44, 0x52, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 0x1F,
        0x15, 0xC4, 0x89, 0, 0, 0, 13, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0, 0, 0x03, 0x01, 0x01, 0x00, 0xC9, 0xFE,
        0x92, 0xEF, 0, 0, 0, 0, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
    ];
    sh.images.push(book::SheetImage { file: String::new(), look: Default::default(), at: Pos::new(2, 1), dx_px: 4.0, dy_px: 2.0, width_px: 96.0, height_px: 48.0, data: png.clone(), z: 1 });
    sh.shapes.push(book::SheetShape {
        at: Pos::new(4, 0),
        kind: "roundRect".into(),
        width_px: 200.0,
        height_px: 40.0,
        fill: Some("FFF2CC".into()),
        text: Some("社外秘".into()),
        z: 2,
        ..Default::default()
    });
    let (bytes, rep) = super::write(&b);
    assert!(rep.is_lossless(), "{:?}", rep.left_out);
    let (r, read_rep) = read(bytes);
    assert!(read_rep.is_lossless(), "{:?}", read_rep.unsupported);
    let s = &r.sheets[0];
    assert_eq!(s.value(Pos::new(0, 0)), Value::Text("見出し".into()));
    let t = &s.comments[&Pos::new(0, 0)];
    assert_eq!((t.entries[0].who.as_str(), t.entries[0].text.as_str()), ("山田", "確認"));
    let i = &s.images[0];
    assert_eq!((i.at, i.data.clone()), (Pos::new(2, 1), png));
    assert!((i.width_px - 96.0).abs() < 0.1 && (i.dx_px - 4.0).abs() < 0.1);
    let h = &s.shapes[0];
    assert_eq!((h.at, h.kind.as_str(), h.fill.as_deref(), h.text.as_deref()), (Pos::new(4, 0), "roundRect", Some("FFF2CC"), Some("社外秘")));
    assert!((h.width_px - 200.0).abs() < 0.1);
}

/// A chart (an embedded object) is kept as written: its frame stays in its
/// cell and its folder goes back into the package, under a fresh number
#[test]
fn a_chart_is_kept_through_a_round_trip() {
    let content = r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0" xmlns:xlink="http://www.w3.org/1999/xlink" office:version="1.3"><office:body><office:spreadsheet><table:table table:name="S"><table:table-row><table:table-cell office:value-type="float" office:value="1"><text:p>1</text:p><draw:frame draw:z-index="0" svg:width="6cm" svg:height="4cm" svg:x="0cm" svg:y="0cm"><draw:object xlink:href="./Object 7"/><draw:image xlink:href="./ObjectReplacements/Object 7"/></draw:frame></table:table-cell></table:table-row></table:table></office:spreadsheet></office:body></office:document-content>"#;
    let manifest = r#"<?xml version="1.0" encoding="UTF-8"?><manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0"><manifest:file-entry manifest:full-path="/" manifest:media-type="application/vnd.oasis.opendocument.spreadsheet"/><manifest:file-entry manifest:full-path="Object 7/" manifest:media-type="application/vnd.oasis.opendocument.chart"/><manifest:file-entry manifest:full-path="Object 7/content.xml" manifest:media-type="text/xml"/></manifest:manifest>"#;
    let mut buf = Cursor::new(Vec::new());
    {
        let mut z = zip::ZipWriter::new(&mut buf);
        let st = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        for (name, data) in [
            ("mimetype", b"application/vnd.oasis.opendocument.spreadsheet".as_slice()),
            ("content.xml", content.as_bytes()),
            ("META-INF/manifest.xml", manifest.as_bytes()),
            ("Object 7/content.xml", b"<chart/>".as_slice()),
            ("ObjectReplacements/Object 7", b"stand-in".as_slice()),
        ] {
            z.start_file(name, st).unwrap();
            z.write_all(data).unwrap();
        }
        z.finish().unwrap();
    }
    let (b, rep) = read(buf.into_inner());
    assert!(rep.is_lossless(), "{:?}", rep.unsupported);
    let k = &b.sheets[0].kept_objects[0];
    assert_eq!(k.at, Some(Pos::new(0, 0)));
    assert_eq!(b.sheets[0].value(Pos::new(0, 0)), Value::Number(1.0));

    let (bytes, _) = super::write(&b);
    let mut z = zip::ZipArchive::new(Cursor::new(bytes.clone())).unwrap();
    let mut chart = String::new();
    std::io::Read::read_to_string(&mut z.by_name("Object 1/content.xml").unwrap(), &mut chart).unwrap();
    assert_eq!(chart, "<chart/>");
    assert!(z.by_name("ObjectReplacements/Object 1").is_ok());
    let (again, _) = read(bytes);
    let k2 = &again.sheets[0].kept_objects[0];
    assert!(k2.xml.contains("\"./Object 1\""), "{}", k2.xml);
    assert_eq!(k2.files.len(), k.files.len());
}

/// A Fontwork shape (text art) is kept as written, with the styles it names,
/// so that saving the ods does not lose it. It is also shown as plain text in
/// a box; that display shape is not written, so the node is written once
#[test]
fn a_fontwork_shape_is_kept_through_a_round_trip() {
    let content = r##"<?xml version="1.0" encoding="UTF-8"?>
<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0" xmlns:xlink="http://www.w3.org/1999/xlink" xmlns:foo="urn:example:foo" office:version="1.3"><office:automatic-styles><style:style style:name="gr1" style:family="graphic" style:parent-style-name="standard"><style:graphic-properties draw:fill="solid" draw:fill-color="#ff0000"/></style:style><style:style style:name="P1" style:family="paragraph"><style:text-properties fo:font-size="32pt"/></style:style></office:automatic-styles><office:body><office:spreadsheet><table:table table:name="S"><table:table-row><table:table-cell office:value-type="float" office:value="1"><text:p>1</text:p><draw:custom-shape draw:style-name="gr1" draw:text-style-name="P1" draw:layer="layout" svg:width="8cm" svg:height="2cm" svg:x="1cm" svg:y="1cm" foo:note="kept"><text:p>見積書</text:p><draw:enhanced-geometry draw:type="fontwork-plain-text" draw:text-path="true" draw:text-path-mode="normal" svg:viewBox="0 0 21600 21600" draw:enhanced-path="M 0 0 L 21600 0 21600 21600 0 21600 0 0 Z N"/></draw:custom-shape></table:table-cell></table:table-row></table:table></office:spreadsheet></office:body></office:document-content>"##;
    let manifest = r#"<?xml version="1.0" encoding="UTF-8"?><manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0"><manifest:file-entry manifest:full-path="/" manifest:media-type="application/vnd.oasis.opendocument.spreadsheet"/></manifest:manifest>"#;
    let mut buf = Cursor::new(Vec::new());
    {
        let mut z = zip::ZipWriter::new(&mut buf);
        let st = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        for (name, data) in [
            ("mimetype", b"application/vnd.oasis.opendocument.spreadsheet".as_slice()),
            ("content.xml", content.as_bytes()),
            ("META-INF/manifest.xml", manifest.as_bytes()),
        ] {
            z.start_file(name, st).unwrap();
            z.write_all(data).unwrap();
        }
        z.finish().unwrap();
    }
    let (b, rep) = read(buf.into_inner());
    assert!(rep.is_lossless(), "{:?}", rep.unsupported);
    let sh = &b.sheets[0];
    assert_eq!(sh.shapes.len(), 1, "a Fontwork shape is shown as one text shape");
    let d = &sh.shapes[0];
    assert!(d.kept, "the display shape is marked as a copy of the kept node");
    assert_eq!(d.text.as_deref(), Some("見積書"));
    // The 32 pt of the text style is not used: 8 cm x 2 cm gives 0.8 x 56.7 pt (see `book::fontwork`)
    let size = d.text_fmt.size_pt.unwrap();
    assert!((size - 45.35).abs() < 0.1, "{size}");
    assert_eq!(d.text_fmt.color.as_deref(), Some("FF0000"));
    assert!((d.width_px - 8.0 / 2.54 * 96.0).abs() < 1.0 && (d.dx_px - 1.0 / 2.54 * 96.0).abs() < 1.0);
    assert!(d.fill.is_none() && d.line.is_none());
    assert_eq!(sh.kept_objects.len(), 1);
    let k = &sh.kept_objects[0];
    assert_eq!(k.at, Some(Pos::new(0, 0)));
    assert!(k.xml.contains("fontwork-plain-text") && k.xml.contains("見積書"), "{}", k.xml);
    assert!(k.xml.contains("xmlns:foo="), "the namespace the node uses is declared: {}", k.xml);
    assert!(k.styles.contains("#ff0000") && k.styles.contains("32pt"), "{}", k.styles);
    assert_eq!(b.sheets[0].value(Pos::new(0, 0)), Value::Number(1.0));

    // Saved and read again, twice: the node, its text and its look stay
    let mut book = b;
    for _ in 0..2 {
        let (bytes, wrep) = super::write(&book);
        assert!(wrep.is_lossless(), "{:?}", wrep.left_out);
        let mut z = zip::ZipArchive::new(Cursor::new(bytes.clone())).unwrap();
        let mut xml = String::new();
        std::io::Read::read_to_string(&mut z.by_name("content.xml").unwrap(), &mut xml).unwrap();
        assert!(xml.contains("draw:text-path=\"true\"") && xml.contains("見積書"), "{xml}");
        assert_eq!(xml.matches("<draw:custom-shape").count(), 1, "the node is written once: {xml}");
        assert_eq!(xml.matches("見積書").count(), 1, "{xml}");
        assert!(xml.contains("#ff0000"), "the fill colour went with the node: {xml}");
        let (again, rrep) = read(bytes);
        assert!(rrep.is_lossless(), "{:?}", rrep.unsupported);
        assert_eq!(again.sheets[0].kept_objects.len(), 1, "the node is still there");
        assert_eq!(again.sheets[0].shapes.len(), 1, "and it is still shown");
        assert!(again.sheets[0].kept_objects[0].xml.contains("fontwork-plain-text"));
        book = again;
    }
}

/// A Fontwork shape made by LibreOffice 26.8.3.1: in an empty cell, 3 cm x 0.66 cm, with a style
/// of 32 pt bold and the geometry equations. It is shown on one line that fits the box, in bold,
/// and the node is still written once
/// The letters of a Fontwork shape take the colour of a visible stroke; else the fill colour
#[test]
fn the_letters_of_a_fontwork_shape_take_the_stroke_colour_else_the_fill() {
    let content = r##"<?xml version="1.0" encoding="UTF-8"?>
<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0" xmlns:xlink="http://www.w3.org/1999/xlink" xmlns:foo="urn:example:foo" office:version="1.3"><office:automatic-styles><style:style style:name="gr1" style:family="graphic" style:parent-style-name="standard"><style:graphic-properties draw:fill="solid" draw:fill-color="#ff0000"/></style:style><style:style style:name="P1" style:family="paragraph"><style:text-properties fo:font-size="32pt"/></style:style></office:automatic-styles><office:body><office:spreadsheet><table:table table:name="S"><table:table-row><table:table-cell office:value-type="float" office:value="1"><text:p>1</text:p><draw:custom-shape draw:style-name="gr1" draw:text-style-name="P1" draw:layer="layout" svg:width="8cm" svg:height="2cm" svg:x="1cm" svg:y="1cm" foo:note="kept"><text:p>見積書</text:p><draw:enhanced-geometry draw:type="fontwork-plain-text" draw:text-path="true" draw:text-path-mode="normal" svg:viewBox="0 0 21600 21600" draw:enhanced-path="M 0 0 L 21600 0 21600 21600 0 21600 0 0 Z N"/></draw:custom-shape></table:table-cell></table:table-row></table:table></office:spreadsheet></office:body></office:document-content>"##;
    let manifest = r#"<?xml version="1.0" encoding="UTF-8"?><manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0"><manifest:file-entry manifest:full-path="/" manifest:media-type="application/vnd.oasis.opendocument.spreadsheet"/></manifest:manifest>"#;
    let colour = |graphic: &str| {
        let content = content.replace(r##"draw:fill="solid" draw:fill-color="#ff0000"/>"##, graphic);
        let mut buf = Cursor::new(Vec::new());
        {
            let mut z = zip::ZipWriter::new(&mut buf);
            let st = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
            for (name, data) in [
                ("mimetype", b"application/vnd.oasis.opendocument.spreadsheet".as_slice()),
                ("content.xml", content.as_bytes()),
                ("META-INF/manifest.xml", manifest.as_bytes()),
            ] {
                z.start_file(name, st).unwrap();
                z.write_all(data).unwrap();
            }
            z.finish().unwrap();
        }
        let (b, _) = read(buf.into_inner());
        b.sheets[0].shapes[0].text_fmt.color.clone()
    };
    // fill red, stroke blue and visible: blue
    assert_eq!(colour(r##"draw:fill="solid" draw:fill-color="#ff0000" draw:stroke="solid" svg:stroke-color="#0000ff"/>"##).as_deref(), Some("0000FF"));
    // no stroke: the fill
    assert_eq!(colour(r##"draw:fill="solid" draw:fill-color="#ff0000" draw:stroke="none" svg:stroke-color="#0000ff"/>"##).as_deref(), Some("FF0000"));
    // no stroke at all in the style: the fill
    assert_eq!(colour(r##"draw:fill="solid" draw:fill-color="#ff0000"/>"##).as_deref(), Some("FF0000"));
}

#[test]
fn a_fontwork_shape_of_libreoffice_is_fitted_to_its_box_and_is_bold() {
    let content = r##"<?xml version="1.0" encoding="UTF-8"?>
<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0" office:version="1.3"><office:automatic-styles><style:style style:name="gr1" style:family="graphic" style:parent-style-name="Default"><style:graphic-properties draw:fill="solid" draw:fill-color="#ff8000"/><style:text-properties fo:font-size="32pt" fo:font-weight="bold"/></style:style><style:style style:name="P1" style:family="paragraph"><style:text-properties fo:font-size="32pt" fo:font-weight="bold"/></style:style></office:automatic-styles><office:body><office:spreadsheet><table:table table:name="S"><table:table-row><table:table-cell office:value-type="float" office:value="10"><text:p>10</text:p></table:table-cell></table:table-row><table:table-row><table:table-cell><draw:custom-shape draw:z-index="0" draw:style-name="gr1" draw:text-style-name="P1" svg:width="2.993cm" svg:height="0.659cm" svg:x="5.503cm" svg:y="1.5cm"><text:p>フォントワーク</text:p><draw:enhanced-geometry svg:viewBox="0 0 21600 21600" draw:text-areas="0 0 21600 21600" draw:text-path="true" draw:text-path-mode="normal" draw:text-path-scale="path" draw:type="fontwork-plain-text" draw:modifiers="10800" draw:enhanced-path="M ?f3 0 L ?f5 0 N M ?f6 21600 L ?f7 21600 N"><draw:equation draw:name="f0" draw:formula="$0 -10800"/><draw:equation draw:name="f1" draw:formula="?f0 *2"/><draw:handle draw:handle-range-x-minimum="6629" draw:handle-range-x-maximum="14971" draw:handle-position="$0 21600" draw:handle-position-x="$0" draw:handle-position-y="21600"/></draw:enhanced-geometry></draw:custom-shape></table:table-cell><table:table-cell/></table:table-row></table:table></office:spreadsheet></office:body></office:document-content>"##;
    let manifest = r#"<?xml version="1.0" encoding="UTF-8"?><manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0" manifest:version="1.3"><manifest:file-entry manifest:full-path="/" manifest:media-type="application/vnd.oasis.opendocument.spreadsheet"/><manifest:file-entry manifest:full-path="content.xml" manifest:media-type="text/xml"/></manifest:manifest>"#;
    let mut buf = Cursor::new(Vec::new());
    {
        let mut z = zip::ZipWriter::new(&mut buf);
        let st = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        for (name, data) in [
            ("mimetype", b"application/vnd.oasis.opendocument.spreadsheet".as_slice()),
            ("content.xml", content.as_bytes()),
            ("META-INF/manifest.xml", manifest.as_bytes()),
        ] {
            z.start_file(name, st).unwrap();
            z.write_all(data).unwrap();
        }
        z.finish().unwrap();
    }
    let (b, rep) = read(buf.into_inner());
    assert!(rep.is_lossless(), "{:?}", rep.unsupported);
    let sh = &b.sheets[0];
    assert_eq!(sh.shapes.len(), 1);
    let d = &sh.shapes[0];
    assert_eq!(d.at, Pos::new(1, 0));
    assert!(d.text_fmt.bold, "bold comes from the text style");
    // 7 full-width characters in 84.8 pt x 0.95 give 11.5 pt; 32 pt would wrap into several lines
    let size = d.text_fmt.size_pt.unwrap();
    assert!((size - 11.5).abs() < 0.3, "{size}");
    assert!(size * 7.0 <= d.width_px * 0.75, "the line fits the width of the box");
    let (bytes, wrep) = super::write(&b);
    assert!(wrep.is_lossless(), "{:?}", wrep.left_out);
    let mut z = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut xml = String::new();
    std::io::Read::read_to_string(&mut z.by_name("content.xml").unwrap(), &mut xml).unwrap();
    assert_eq!(xml.matches("<draw:custom-shape").count(), 1, "the node is written once: {xml}");
    assert_eq!(xml.matches("フォントワーク").count(), 1, "{xml}");
}

/// Data validation rules are written once before the sheets, their cells
/// name them, and they read back the same, messages included
#[test]
fn data_validation_round_trips() {
    let mut b = book::Book::new();
    let sh = &mut b.sheets[0];
    sh.set(Pos::new(0, 0), book::Cell { value: Value::Text("区分".into()), ..Default::default() });
    let rule = |range, kind: &str, op: &str, f1: &str, f2: &str| book::Validation {
        range,
        formula: f1.into(),
        kind: kind.into(),
        op: op.into(),
        formula2: f2.into(),
        input_msg: None,
        error_msg: None,
        allow_blank: true,
        hide_arrow: false,
    };
    let mut list = rule((Pos::new(1, 0), Pos::new(30, 0)), "list", "", "\"甲,乙,丙\"", "");
    list.input_msg = Some(("区分".into(), "一覧から選びます".into()));
    list.error_msg = Some(("warning".into(), "確認".into(), "一覧に無い値です\n入れ直してください".into()));
    let mut whole = rule((Pos::new(1, 2), Pos::new(5000, 3)), "whole", "between", "1", "100");
    whole.allow_blank = false;
    // A relative reference is written for the first cell of the rule
    let length = rule((Pos::new(2, 5), Pos::new(2, 5)), "textLength", "lessThanOrEqual", "H3", "");
    // Any value, with only a message to show
    let mut any = rule((Pos::new(4, 6), Pos::new(9, 6)), "", "", "", "");
    any.input_msg = Some(("メモ".into(), "自由に書きます".into()));
    sh.validations = vec![list, whole, length, any];
    let (bytes, rep) = super::write(&b);
    assert!(rep.is_lossless(), "{:?}", rep.left_out);
    let (r, read_rep) = read(bytes);
    assert!(read_rep.is_lossless(), "{:?}", read_rep.unsupported);
    let mut got = r.sheets[0].validations.clone();
    let mut want = b.sheets[0].validations.clone();
    got.sort_by_key(|v| (v.range.0.col, v.range.0.row));
    want.sort_by_key(|v| (v.range.0.col, v.range.0.row));
    assert_eq!(got, want);
}

/// Page breaks, sheet protection, unlocked cells, links, frozen panes and
/// tables are written and read back the same
#[test]
fn breaks_protection_links_and_frozen_panes_round_trip() {
    let mut b = book::Book::new();
    b.sheets.push(book::Sheet::new("Data Sheet"));
    let sh = &mut b.sheets[0];
    for (r, t) in [(0, "見出し"), (1, "社外"), (2, "社内"), (3, "範囲")] {
        sh.set(Pos::new(r, 0), book::Cell { value: Value::Text(t.into()), ..Default::default() });
    }
    sh.row_breaks = vec![20, 40];
    sh.col_breaks = vec![5];
    sh.protected = true;
    sh.protect_allow.insert_rows = true;
    sh.protect_allow.select_locked = false;
    let mut open = book::Cell { value: Value::Number(1.0), ..Default::default() };
    open.fmt.unlocked = true;
    sh.set(Pos::new(1, 2), open);
    let mut hidden = book::Cell { value: Value::Number(2.0), formula: Some("C2*2".into()), ..Default::default() };
    hidden.fmt.formula_hidden = true;
    sh.set(Pos::new(2, 2), hidden);
    sh.links.insert(Pos::new(1, 0), "https://example.com/a?b=1&c=2".into());
    sh.links.insert(Pos::new(2, 0), "#'Data Sheet'!B3".into());
    sh.links.insert(Pos::new(3, 0), "#'Data Sheet'!A1:C4".into());
    sh.freeze = Some(book::FreezePane { frozen_rows: 1, frozen_columns: 2 });
    sh.tables.push(book::TableDef { name: "名簿".into(), a: Pos::new(0, 0), b: Pos::new(3, 2), ..Default::default() });
    b.sheets[1].freeze = Some(book::FreezePane { frozen_rows: 3, frozen_columns: 0 });
    let (bytes, rep) = super::write(&b);
    assert!(rep.is_lossless(), "{:?}", rep.left_out);
    let (r, read_rep) = read(bytes);
    assert!(read_rep.is_lossless(), "{:?}", read_rep.unsupported);
    let (x, y) = (&b.sheets[0], &r.sheets[0]);
    assert_eq!((&y.row_breaks, &y.col_breaks), (&x.row_breaks, &x.col_breaks));
    assert_eq!((y.protected, &y.protect_allow), (true, &x.protect_allow));
    let c = |s: &book::Sheet, r, c| s.get(Pos::new(r, c)).map(|c| (c.fmt.unlocked, c.fmt.formula_hidden));
    assert_eq!((c(y, 1, 2), c(y, 2, 2)), (Some((true, false)), Some((false, true))));
    assert_eq!(y.links, x.links);
    assert_eq!(y.freeze, x.freeze);
    assert_eq!(r.sheets[1].freeze, b.sheets[1].freeze);
    assert_eq!(y.tables, x.tables);
}

/// Header and footer text keeps its font, size and bold, its runs of
/// spaces, and the headers of even and first pages
#[test]
fn header_looks_and_even_and_first_pages_round_trip() {
    let mut b = book::Book::new();
    let sh = &mut b.sheets[0];
    sh.set(Pos::new(0, 0), book::Cell { value: Value::Number(1.0), ..Default::default() });
    sh.header = Some("&C&\"ＭＳ Ｐ明朝,Regular\"&16 第 ２ 表   収入&B支出&R&P / &N".into());
    sh.footer = Some("&L&\"Arial,Bold Italic\"社外秘&C&A".into());
    sh.hf_diff_odd_even = true;
    sh.header_even = Some("&L偶数 &P".into());
    sh.hf_diff_first = true;
    sh.footer_first = Some("&C表紙".into());
    let (bytes, rep) = super::write(&b);
    assert!(rep.is_lossless(), "{:?}", rep.left_out);
    let (r, _) = read(bytes);
    let (x, y) = (&b.sheets[0], &r.sheets[0]);
    assert_eq!(y.header, x.header);
    assert_eq!(y.footer, x.footer);
    assert_eq!((y.hf_diff_odd_even, &y.header_even, &y.footer_even), (true, &x.header_even, &None));
    assert_eq!((y.hf_diff_first, &y.header_first, &y.footer_first), (true, &None, &x.footer_first));
}

/// Presets with their adjust values, free forms, dashes, line ends and the looks of the letters
/// come back from an ods
#[test]
fn shapes_of_every_kind_round_trip() {
    use book::shaperuns::ShapePara;
    use book::{PathPoint, RichRun, SheetShape};
    let run = |t: &str| RichRun { text: t.into(), ..Default::default() };
    let look = SheetShape {
        width_px: 120.0, height_px: 60.0, fill: Some("FFE699".into()), line: Some("1F4E79".into()), line_w: 2.0, ..Default::default()
    };
    let mut plate = SheetShape { kind: "homePlate".into(), adj: vec![("adj".into(), 20000.0)], flip_h: true, rot: 30.0, ..look.clone() };
    plate.dash = Some("sysDot".into());
    plate.set_paras(vec![
        ShapePara { runs: vec![run("H"), RichRun { vert: Some(book::RunPosition::Subscript), ..run("2") }, run("O\u{b}水")], ..Default::default() },
        ShapePara { runs: vec![RichRun { bold: Some(false), color: Some("000000".into()), ..run("右") }], align: Some(book::HAlign::Right), ..Default::default() },
    ]);
    plate.text_fmt = book::TextFmt { bold: true, color: Some("C00000".into()), size_pt: Some(10.0), upright: true, ..Default::default() };
    let mut end = PathPoint::at(0.0, 1.0);
    end.c_in = Some((1.0, 1.0));
    let mut start = PathPoint::at(0.0, 0.0);
    start.c_out = Some((1.0, 0.0));
    let hole = vec![start, end, PathPoint::at(0.0, 0.0), PathPoint::start_at(0.2, 0.3), PathPoint::at(0.5, 0.5), PathPoint::at(0.2, 0.7), PathPoint::at(0.2, 0.3)];
    let free = SheetShape { kind: "path".into(), points: hole, ..look.clone() };
    let arrow = SheetShape {
        kind: "bentConnector3".into(), fill: None, ends: book::ends::from_text("oval triangle,lg,sm"), alpha: 0.5, line_alpha: Some(0.25), ..look.clone()
    };
    let line = SheetShape { kind: "line".into(), fill: None, flip_h: true, flip_v: true, ends: arrow.ends, ..look };
    let mut b = book::Book::new();
    b.sheets[0].shapes = vec![plate, free, arrow, line];
    let (bytes, rep) = super::write(&b);
    assert!(rep.left_out.is_empty(), "{:?}", rep.left_out);
    let (r, _) = read(bytes);
    assert_eq!(r.sheets[0].shapes.len(), 4);
    for (x, y) in b.sheets[0].shapes.iter().zip(&r.sheets[0].shapes) {
        assert_eq!((&x.kind, &x.fill, &x.line, &x.dash, x.ends), (&y.kind, &y.fill, &y.line, &y.dash, y.ends));
        assert_eq!((x.flip_h, x.flip_v, x.rot, x.alpha, x.line_alpha), (y.flip_h, y.flip_v, y.rot, y.alpha, y.line_alpha), "{}", x.kind);
        let adj = |s: &SheetShape| book::spec_adj_values(&s.kind, &s.adj);
        assert_eq!((adj(x), &x.text, &x.paras, &x.text_fmt), (adj(y), &y.text, &y.paras, &y.text_fmt));
        assert_eq!(x.points.len(), y.points.len());
        for (p, q) in x.points.iter().zip(&y.points) {
            assert!((p.at.0 - q.at.0).abs() < 1e-3 && (p.at.1 - q.at.1).abs() < 1e-3 && p.start == q.start, "{p:?} {q:?}");
            assert_eq!((p.c_in.is_some(), p.c_out.is_some()), (q.c_in.is_some(), q.c_out.is_some()));
        }
    }
}

/// A connector, a polygon and a text box as LibreOffice writes them
#[test]
fn connectors_polygons_and_text_boxes_of_libreoffice_are_shown() {
    let content = r##"<?xml version="1.0" encoding="UTF-8"?>
<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0" office:version="1.3"><office:automatic-styles><style:style style:name="gr1" style:family="graphic"><style:graphic-properties draw:stroke="solid" svg:stroke-color="#000000" draw:fill="solid" draw:fill-color="#ff0000"/></style:style></office:automatic-styles><office:body><office:spreadsheet><table:table table:name="S"><table:table-row><table:table-cell>
<draw:connector draw:style-name="gr1" svg:x1="1cm" svg:y1="2cm" svg:x2="3cm" svg:y2="1cm" svg:d="M1000 2000h1000v-1000h1000" svg:viewBox="0 0 2001 1001"><text:p/></draw:connector>
<draw:connector draw:type="line" draw:style-name="gr1" svg:x1="3cm" svg:y1="1cm" svg:x2="1cm" svg:y2="2cm" svg:d="M3000 1000l-2000 1000" svg:viewBox="0 0 2001 1001"><text:p/></draw:connector>
<draw:polygon draw:style-name="gr1" svg:width="2cm" svg:height="1cm" svg:x="1cm" svg:y="1cm" svg:viewBox="0 0 2000 1000" draw:points="0,0 2000,0 1000,1000"><text:p/></draw:polygon>
<draw:frame draw:style-name="gr1" svg:width="2cm" svg:height="1cm" svg:x="1cm" svg:y="1cm"><draw:text-box><text:p>箱の中</text:p></draw:text-box></draw:frame></table:table-cell></table:table-row></table:table></office:spreadsheet></office:body></office:document-content>"##;
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let o = zip::write::SimpleFileOptions::default();
    for (n, t) in [("mimetype", "application/vnd.oasis.opendocument.spreadsheet"), ("content.xml", content)] {
        z.start_file(n, o).unwrap();
        std::io::Write::write_all(&mut z, t.as_bytes()).unwrap();
    }
    let (b, _) = read(z.finish().unwrap().into_inner());
    let s = &b.sheets[0].shapes;
    assert_eq!(s.iter().map(|s| s.kind.as_str()).collect::<Vec<_>>(), ["path", "line", "path", "rect"]);
    let at: Vec<(f32, f32)> = s[0].points.iter().map(|p| p.at).collect();
    assert_eq!((at, s[0].fill.as_deref()), (vec![(0.0, 1.0), (0.5, 1.0), (0.5, 0.0), (1.0, 0.0)], None));
    assert!((s[0].width_px - 75.6).abs() < 0.1 && (s[0].dx_px - 37.8).abs() < 0.1, "{} {}", s[0].width_px, s[0].dx_px);
    assert!(s[1].flip_h && !s[1].flip_v);
    assert_eq!((s[2].points.len(), s[2].fill.as_deref()), (4, Some("FF0000")));
    assert_eq!(s[3].text.as_deref(), Some("箱の中"));
}

/// A turned shape is written with a transform and read back with the same
/// angle and box
#[test]
fn a_turned_shape_round_trips() {
    let mut b = book::Book::new();
    let sh = &mut b.sheets[0];
    sh.set(Pos::new(0, 0), book::Cell { value: Value::Number(1.0), ..Default::default() });
    sh.shapes.push(book::SheetShape {
        at: Pos::new(2, 1),
        kind: "rect".into(),
        dx_px: 10.0,
        dy_px: 5.0,
        width_px: 200.0,
        height_px: 60.0,
        rot: 30.0,
        fill: Some("DDEBF7".into()),
        text: Some("回して  置く".into()),
        z: 1,
        ..Default::default()
    });
    let (bytes, rep) = super::write(&b);
    assert!(rep.is_lossless(), "{:?}", rep.left_out);
    let (r, _) = read(bytes);
    let (x, y) = (&b.sheets[0].shapes[0], &r.sheets[0].shapes[0]);
    assert!((y.rot - 30.0).abs() < 0.01, "{}", y.rot);
    assert_eq!(y.at, x.at);
    for (a, b) in [(x.dx_px, y.dx_px), (x.dy_px, y.dy_px), (x.width_px, y.width_px), (x.height_px, y.height_px)] {
        assert!((a - b).abs() < 0.1, "{a} vs {b}");
    }
    assert_eq!(y.text, x.text);
}

#[test]
fn a_span_keeps_its_underline_and_strike_through_and_the_book_prints_as_libreoffice() {
    let styles = r##"<style:style style:name="T1" style:family="text"><style:text-properties style:text-underline-style="solid" fo:color="#ff0000"/></style:style><style:style style:name="T2" style:family="text"><style:text-properties style:text-line-through-style="solid"/></style:style>"##;
    let body = r#"<table:table table:name="S"><table:table-row>
<table:table-cell office:value-type="string"><text:p>plain <text:span text:style-name="T1">under</text:span> <text:span text:style-name="T2">struck</text:span></text:p></table:table-cell>
</table:table-row></table:table>"#;
    let (b, _) = read(ods(body, styles));
    assert!(b.print_as_libreoffice, "the ods reader asks for LibreOffice's print rules");
    let runs = &b.sheets[0].rich_runs[&Pos::new(0, 0)];
    let under = runs.iter().find(|r| r.text == "under").expect("run");
    assert_eq!((under.underline, under.strike, under.color.as_deref()), (Some(true), None, Some("FF0000")));
    let struck = runs.iter().find(|r| r.text == "struck").expect("run");
    assert_eq!((struck.underline, struck.strike), (None, Some(true)));
}

/// The pictures of an ods are written with the type of their own format
#[test]
fn every_picture_format_is_written_into_the_ods_with_its_own_type() {
    for (ext, mime, bytes) in crate::xlsx::tests_picture_samples() {
        let mut b = book::Book::new();
        b.sheets[0].images.push(book::SheetImage { file: String::new(), look: Default::default(), at: Pos::new(2, 1), dx_px: 0.0, dy_px: 0.0, width_px: 30.0, height_px: 20.0, data: bytes.clone(), z: 1 });
        let (out, _) = super::write(&b);
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(out)).unwrap();
        let mut manifest = String::new();
        std::io::Read::read_to_string(&mut z.by_name("META-INF/manifest.xml").unwrap(), &mut manifest).unwrap();
        let want = if ext == "jpeg" { "jpg" } else { ext };
        let entry = manifest.split("<manifest:file-entry").find(|e| e.contains("Pictures/") && e.contains(&format!(".{want}\""))).unwrap_or_else(|| panic!("{ext}: {manifest}"));
        assert!(entry.contains(&format!(r#"manifest:media-type="{mime}""#)), "{ext}: {entry}");
        let name = entry.split("manifest:full-path=\"").nth(1).unwrap().split('"').next().unwrap();
        let mut got = Vec::new();
        std::io::Read::read_to_end(&mut z.by_name(name).unwrap(), &mut got).unwrap();
        assert_eq!(got, bytes, "{ext}");
    }
}

/// A sheet's AutoFilter and sort go to `__Anonymous_Sheet_DB__` and come back.
#[test]
fn the_sheet_auto_filter_and_sort_round_trip() {
    use book::{FilterCol, FilterCrit, FilterOp, SheetFilter, SortKey, SortState};
    let mut b = book::Book::new();
    for r in 0..5u32 {
        b.sheets[0].set(Pos::new(r, 0), book::Cell::input(&format!("n{r}")));
    }
    let f = SheetFilter {
        a: Pos::new(0, 0),
        b: Pos::new(4, 2),
        cols: vec![
            FilterCol { col: 0, crit: FilterCrit::Values { shown: vec!["n1".into(), "n2".into()], blank: false } },
            FilterCol {
                col: 1,
                crit: FilterCrit::Custom { a: (FilterOp::Gt, "20".into()), b: Some((FilterOp::Contains, "x".into())), and: false },
            },
            FilterCol { col: 2, crit: FilterCrit::Top10 { top: false, count: 30, percent: true } },
        ],
        sort: Some(SortState {
            a: Pos::new(0, 0),
            b: Pos::new(4, 2),
            keys: vec![SortKey { index: 1, desc: true }],
            case_sensitive: true,
            by_row: false,
        }),
    };
    b.sheets[0].filter = Some(f.clone());
    b.sheets[0].filter_hidden.insert(2);
    let (bytes, _) = super::write(&b);
    let (back, _) = read(bytes);
    assert_eq!(back.sheets[0].filter, Some(f));
    assert!(back.sheets[0].filter_hidden.contains(&2));
}

/// LibreOffice's own file: value list, and, begins-with (made from an xlsx by LibreOffice 25).
#[test]
fn a_filter_libreoffice_wrote_is_read() {
    use book::{FilterCrit, FilterOp};
    let (b, _) = read(include_bytes!("../../tests/data/lo_autofilter.ods").to_vec());
    let f = b.sheets[0].filter.as_ref().expect("no filter");
    assert_eq!((f.a, f.b), (Pos::new(0, 0), Pos::new(7, 2)));
    let by = |c: u32| f.cols.iter().find(|x| x.col == c).map(|x| x.crit.clone());
    assert_eq!(by(0), Some(FilterCrit::Values { shown: vec!["n1".into(), "n2".into(), "n3".into()], blank: false }));
    assert_eq!(
        by(1),
        Some(FilterCrit::Custom { a: (FilterOp::Gt, "20".into()), b: Some((FilterOp::Lt, "80".into())), and: true })
    );
    assert_eq!(by(2), Some(FilterCrit::Custom { a: (FilterOp::Begins, "ab".into()), b: None, and: true }));
    let (c, _) = read(include_bytes!("../../tests/data/lo_colorfilter.ods").to_vec());
    let f = c.sheets[0].filter.as_ref().expect("no colour filter");
    assert!(f.cols.iter().any(|x| matches!(x.crit, FilterCrit::Color { font: true, .. })));
}

#[test]
fn a_hyperlink_screen_tip_round_trips() {
    let mut b = book::Book::new();
    b.sheets[0].set(Pos::new(0, 0), book::Cell::input("a"));
    b.sheets[0].links.insert(Pos::new(0, 0), "https://example.com/".into());
    b.sheets[0].link_tips.insert(Pos::new(0, 0), "Go \"there\" & see".into());
    let (bytes, _) = super::write(&b);
    let (back, _) = read(bytes);
    assert_eq!(back.sheets[0].link_tips, b.sheets[0].link_tips);
}

/// The points of a data bar and of a colour scale are written and read back, so that
/// open and save change nothing.
#[test]
fn the_points_of_a_data_bar_and_a_colour_scale_round_trip() {
    use book::{CondKind, CondRule, CondVo, CondVoKind as K};
    let mut b = book::Book::new();
    for r in 0..4u32 {
        b.sheets[0].set(Pos::new(r, 0), book::Cell::input(&format!("{}", r * 10)));
    }
    let range = (Pos::new(0, 0), Pos::new(3, 0));
    let bar = CondKind::Bar("638EC6".into())
        .with_vos(vec![CondVo::new(K::Num, "5"), CondVo::new(K::Percent, "80")]);
    let plain = CondKind::Bar("FF0000".into());
    let scale = CondKind::Scale("F8696B".into(), Some("FFEB84".into()), "63BE7B".into())
        .with_vos(vec![CondVo::new(K::Percentile, "10"), CondVo::new(K::Num, "25"), CondVo::new(K::Formula, "$B$1")]);
    assert!(matches!(bar, CondKind::Graded(..)));
    for kind in [&bar, &plain, &scale] {
        b.sheets[0].cond.push(CondRule { range, kind: kind.clone(), look: Default::default() });
    }
    let (bytes, _) = super::write(&b);
    let (back, _) = read(bytes);
    let cond = &back.sheets[0].cond;
    assert_eq!(cond.len(), 3);
    assert_eq!(cond[0].kind, bar, "the points of the data bar are lost");
    assert_eq!(cond[1].kind, plain);
    assert_eq!(cond[2].kind, scale);
}

#[test]
fn the_options_of_a_bar_and_an_icon_set_round_trip() {
    use book::{BarExt, CondKind, CondLook, CondOpts, CondRule};
    let mut b = book::Book::new();
    for r in 0..4u32 {
        b.sheets[0].set(Pos::new(r, 0), book::Cell::input(&format!("{}", r * 10)));
    }
    let range = (Pos::new(0, 0), Pos::new(3, 0));
    let bar = CondLook {
        opts: CondOpts {
            min_len: Some(5),
            max_len: Some(80),
            hide_value: true,
            bar: Some(Box::new(BarExt {
                solid: true,
                neg_fill: Some("FF0000".into()),
                axis: Some("middle".into()),
                axis_color: Some("404040".into()),
                ..Default::default()
            })),
            ..Default::default()
        },
        ..Default::default()
    };
    let icons = CondLook { opts: CondOpts { hide_value: true, ..Default::default() }, ..Default::default() };
    b.sheets[0].cond.push(CondRule { range, kind: CondKind::Bar("638EC6".into()), look: bar.clone() });
    b.sheets[0].cond.push(CondRule { range, kind: CondKind::Icons("3Arrows".into()), look: icons.clone() });
    let (bytes, rep) = super::write(&b);
    assert!(rep.is_lossless(), "{:?}", rep.left_out);
    let (back, _) = read(bytes);
    let cond = &back.sheets[0].cond;
    assert_eq!(cond.len(), 2);
    assert_eq!(cond[0].look.opts, bar.opts, "the options of the data bar are lost");
    assert_eq!(cond[1].look.opts, icons.opts, "show value of the icon set is lost");
}

#[test]
fn what_odf_cannot_hold_of_a_bar_and_an_icon_set_is_listed() {
    use book::{BarExt, CondKind, CondLook, CondOpts, CondRule};
    let mut b = book::Book::new();
    let range = (Pos::new(0, 0), Pos::new(3, 0));
    let reversed = CondLook { opts: CondOpts { reverse: true, ..Default::default() }, ..Default::default() };
    let bordered = CondLook {
        opts: CondOpts { bar: Some(Box::new(BarExt { border: true, ..Default::default() })), ..Default::default() },
        ..Default::default()
    };
    b.sheets[0].cond.push(CondRule { range, kind: CondKind::Icons("3Arrows".into()), look: reversed });
    b.sheets[0].cond.push(CondRule { range, kind: CondKind::Bar("638EC6".into()), look: bordered });
    let (_, rep) = super::write(&b);
    assert_eq!(rep.left_out, vec![("conditional_formatting".to_string(), 2)]);
}

#[test]
fn the_points_of_an_icon_set_round_trip() {
    use book::{CondKind, CondRule, CondVo, CondVoKind as K};
    let mut b = book::Book::new();
    for r in 0..4u32 {
        b.sheets[0].set(Pos::new(r, 0), book::Cell::input(&format!("{}", r * 10)));
    }
    let range = (Pos::new(0, 0), Pos::new(3, 0));
    let custom = CondKind::Icons("3Arrows".into())
        .with_vos(vec![CondVo::new(K::Percent, "0"), CondVo::new(K::Num, "15"), CondVo::new(K::Percentile, "90")]);
    assert!(matches!(custom, CondKind::Graded(..)));
    let plain = CondKind::Icons("4Arrows".into());
    for kind in [&custom, &plain] {
        b.sheets[0].cond.push(CondRule { range, kind: kind.clone(), look: Default::default() });
    }
    let (bytes, _) = super::write(&b);
    let (back, _) = read(bytes);
    let cond = &back.sheets[0].cond;
    assert_eq!(cond.len(), 2);
    assert_eq!(cond[0].kind, custom, "the thresholds of the icon set are lost");
    assert_eq!(cond[1].kind, plain, "an icon set with the usual thresholds stays plain");
}

/// A thread with a reply or a resolved mark is written as one note without the mark: the save
/// names it instead of dropping it silently
#[test]
fn a_comment_thread_with_a_reply_or_a_resolved_mark_is_named_as_left_out() {
    let entry = |t: &str| book::CommentEntry { who: String::new(), when: String::new(), text: t.into() };
    let mut b = book::Book::new();
    let sh = &mut b.sheets[0];
    sh.comments.insert(Pos::new(0, 0), book::CommentThread { done: false, entries: vec![entry("a"), entry("b")] });
    sh.comments.insert(Pos::new(1, 0), book::CommentThread { done: true, entries: vec![entry("c")] });
    sh.comments.insert(Pos::new(2, 0), book::CommentThread { done: false, entries: vec![entry("d")] });
    let (bytes, rep) = super::write(&b);
    assert_eq!(rep.left_out, vec![("comment".to_string(), 2)]);
    // The text of the replies stays in the note
    let (r, _) = read(bytes);
    assert_eq!(r.sheets[0].comments[&Pos::new(0, 0)].text(), "a\nb");
}

/// The ods reader walks the events of the XML with flat state and builds no tree, so elements
/// nested 100,000 deep neither recurse nor overflow the stack.
#[test]
fn elements_nested_100000_deep_are_read_without_recursion() {
    const N: usize = 100_000;
    let bodies = [
        format!("{}x{}", "<table:table table:name=\"S\">".repeat(N), "</table:table>".repeat(N)),
        format!(
            "<table:table table:name=\"S\"><table:table-row><table:table-cell office:value-type=\"string\"><text:p>{}x{}</text:p></table:table-cell></table:table-row></table:table>",
            "<text:span>".repeat(N),
            "</text:span>".repeat(N)
        ),
        format!(
            "<table:table table:name=\"S\"><table:table-row>{}{}</table:table-row></table:table>",
            "<table:table-cell>".repeat(N),
            "</table:table-cell>".repeat(N)
        ),
    ];
    for body in bodies {
        let bytes = ods(&body, "");
        let r = std::thread::Builder::new()
            .stack_size(8 << 20)
            .spawn(move || super::read(Cursor::new(bytes)).map(|_| ()))
            .unwrap()
            .join()
            .unwrap();
        // read or refused, either way it returned
        let _ = r;
    }
}

#[test]
fn an_ots_is_the_spreadsheet_template_type_and_reads_back_as_the_same_workbook() {
    use book::{Cell, Pos};
    let mut b = book::Book::new();
    b.sheets[0].set(Pos::new(0, 0), Cell::input("見積書"));
    let as_text = |bytes: &[u8], name: &str| {
        let mut z = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut s = String::new();
        std::io::Read::read_to_string(&mut z.by_name(name).unwrap(), &mut s).unwrap();
        s
    };
    let bytes = {
        let _target = book::macros::TargetGuard::new(std::path::Path::new("見積書.ots"));
        super::write(&b).0
    };
    assert_eq!(as_text(&bytes, "mimetype"), "application/vnd.oasis.opendocument.spreadsheet-template");
    assert!(as_text(&bytes, "META-INF/manifest.xml")
        .contains(r#"manifest:media-type="application/vnd.oasis.opendocument.spreadsheet-template""#));
    let (back, _) = read(bytes);
    assert_eq!(back.sheets[0].get(Pos::new(0, 0)).unwrap().value.display(), "見積書");
    // An .ods written next is the spreadsheet type again
    assert_eq!(as_text(&super::write(&b).0, "mimetype"), "application/vnd.oasis.opendocument.spreadsheet");
}

/// The look of a whole column is the default cell style of the column, and the look of a whole
/// row is written as cells of the used columns; both are read back
#[test]
fn the_look_of_a_whole_column_is_its_default_cell_style_and_comes_back() {
    let mut b = book::Book::new();
    let red = book::CellFormat { fill: Some("FF0000".into()), ..Default::default() };
    b.sheets[0].set(Pos::new(0, 2), book::Cell::input("x"));
    b.sheets[0].col_fmt.insert(0, red.clone());
    b.sheets[0].row_fmt.insert(3, book::CellFormat { bold: true, ..Default::default() });
    let (bytes, _) = super::write::write(&b);
    let (back, _) = read(bytes);
    assert_eq!(back.sheets[0].col_fmt.get(&0).and_then(|f| f.fill.clone()), red.fill);
    // The row has cells in the used columns, with its look
    assert!(back.sheets[0].cells.get(&Pos::new(3, 1)).is_some_and(|c| c.fmt.bold));
    assert!(!back.sheets[0].col_fmt.contains_key(&1));
}

/// A part of a cell's text in bold is saved to an ods as a span and read back as the same runs
#[test]
fn partial_bold_goes_through_a_saved_ods() {
    let mut b = book::Book::new();
    b.sheets[0].set(Pos::new(0, 0), book::Cell::input("abcdef"));
    b.sheets[0].rich_runs.insert(
        Pos::new(0, 0),
        vec![
            book::RichRun { text: "abcd".into(), ..Default::default() },
            book::RichRun { text: "ef".into(), bold: Some(true), ..Default::default() },
        ],
    );
    let (out, _) = super::write(&b);
    let (back, _) = read(out);
    let runs = back.sheets[0].rich_runs.get(&Pos::new(0, 0)).expect("the runs are kept");
    assert_eq!(runs.iter().map(|r| (r.text.as_str(), r.bold)).collect::<Vec<_>>(), [("abcd", None), ("ef", Some(true))]);
}

/// An array formula fills its cells, and a function of Excel has the name LibreOffice knows
#[test]
fn array_formulas_and_function_names_round_trip() {
    let body = r#"<table:table table:name="S"><table:table-row>
<table:table-cell office:value-type="float" office:value="1"/>
<table:table-cell table:number-matrix-columns-spanned="1" table:number-matrix-rows-spanned="2" table:formula="of:=[.A1:.A2]*2" office:value-type="float" office:value="2"/>
<table:table-cell table:formula="of:=COM.MICROSOFT.STDEV.S([.A1:.A2])" office:value-type="float" office:value="1"/>
</table:table-row><table:table-row>
<table:table-cell office:value-type="float" office:value="3"/><table:table-cell office:value-type="float" office:value="6"/>
</table:table-row></table:table>"#;
    let (first, _) = read(ods(body, ""));
    let (again, _) = read(super::write(&first).0);
    for b in [&first, &again] {
        let s = &b.sheets[0];
        assert_eq!(s.cse.get(&Pos::new(0, 1)), Some(&(2, 1)));
        assert_eq!(s.get(Pos::new(0, 1)).unwrap().formula.as_deref(), Some("A1:A2*2"));
        assert_eq!(s.get(Pos::new(0, 2)).unwrap().formula.as_deref(), Some("STDEV.S(A1:A2)"));
    }
}

/// A formula that spills is still one after saving: its range follows the answer, and the cells it
/// filled are not taken for values of their own
#[test]
fn a_spill_round_trips() {
    use book::{Book, Cell, Sheet};
    let mut b = Book::default();
    b.sheets.push(Sheet { name: "S".into(), ..Default::default() });
    b.sheets[0].set(Pos::new(0, 0), Cell::input("3"));
    b.sheets[0].set(Pos::new(0, 2), Cell::input("=SEQUENCE(A1)"));
    book::calc::recalc_all(&mut b);
    let (mut back, _) = read(super::write(&b).0);
    book::calc::recalc_opened(&mut back);
    let column = |b: &Book| (0..5).map(|r| b.sheets[0].value(Pos::new(r, 2)).display()).collect::<Vec<_>>().join(",");
    assert_eq!(column(&back), "1,2,3,,");
    assert!(back.sheets[0].cse.is_empty());
    back.sheets[0].set(Pos::new(0, 0), Cell::input("4"));
    book::calc::recalc_all(&mut back);
    assert_eq!(column(&back), "1,2,3,4,");
}

/// The `!` of an error value is a part of its name, not the intersection of two references
#[test]
fn error_values_in_formulas_keep_their_name() {
    let a1 = |f: &str| super::formula::to_a1(f).unwrap();
    assert_eq!(a1("of:=SUM(#REF!;[.A1])+1"), "SUM(#REF!,A1)+1");
    assert_eq!(a1("of:=IF([.A1]=#DIV/0!;#N/A;#NAME?)"), "IF(A1=#DIV/0!,#N/A,#NAME?)");
    assert_eq!(a1("of:=SUM([.A1:.B2]![.B1:.C2])"), "SUM(A1:B2 B1:C2)");
}

/// The references of a condition count from its base cell, which need not be a cell of the range
#[test]
fn a_condition_counts_from_its_base_cell() {
    let body = r#"<table:table table:name="S"><table:table-row><table:table-cell/></table:table-row>
<calcext:conditional-formats><calcext:conditional-format calcext:target-range-address="S.B16:S.C17 S.E15">
<calcext:condition calcext:apply-style-name="x" calcext:value="formula-is(WEEKDAY([.$B15])=1)" calcext:base-cell-address="S.B15"/>
<calcext:condition calcext:apply-style-name="x" calcext:value="&gt;[.A1]" calcext:base-cell-address="S.B15"/>
</calcext:conditional-format></calcext:conditional-formats></table:table>"#;
    let (b, _) = read(ods(body, ""));
    let got: Vec<_> = b.sheets[0].cond.iter().map(|r| (r.range.0.a1(), r.kind.clone())).collect();
    let f = |at: &str, f: &str| (at.to_string(), book::CondKind::Formula(f.into()));
    assert_eq!(got, [f("B16", "WEEKDAY($B16)=1"), f("E15", "WEEKDAY($B15)=1"), f("B16", "B16>A2"), f("E15", "E15>D1")]);
}

/// Names for a constant, a formula or a moving cell, and the columns of a table: a book that is
/// saved as ods gives the answers it gave before
#[test]
fn names_and_tables_give_the_same_answers_after_an_ods() {
    let mut b = book::Book::new();
    b.sheets[0].name = "S!1".into();
    for (at, t) in [
        ("A1", "item"), ("B1", "sum"), ("A2", "x"), ("B2", "10"), ("A3", "y"), ("B3", "32"),
        ("D1", "=SUM(T[sum])*rate"), ("D2", "=T[[#This Row],[sum]]+1"), ("D3", "=left_one*2"), ("D4", "=own&\"!\""), ("D5", "=both"),
    ] {
        b.sheets[0].set(Pos::parse(at).unwrap(), book::Cell::input(t));
    }
    b.sheets[0].tables.push(book::TableDef { name: "T".into(), a: Pos::new(0, 0), b: Pos::new(2, 1), header: true, ..Default::default() });
    let name = |n: &str, range: &str| book::DefinedName { name: n.into(), range: range.into(), scoped: false };
    b.sheets[0].names.push(name("left_one", "$B1"));
    b.sheets[0].names.push(name("both", "B3"));
    b.sheets.push(book::Sheet::new("second"));
    let raw = |n: &str, sheet: Option<usize>, body: &str| book::RawName { name: n.into(), sheet, body: body.into() };
    book::keep_raw_names(&mut b, vec![raw("own", Some(0), "\"a \"&'S!1'!$A$2"), raw("rate", None, "0.5")]);
    let answers = |b: &mut book::Book| {
        book::calc::recalc_all(b);
        ["D1", "D2", "D3", "D4", "D5"].map(|at| b.sheets[0].value(Pos::parse(at).unwrap()).display())
    };
    let want = ["21", "11", "64", "a x!", "32"].map(String::from);
    assert_eq!(answers(&mut b), want);
    let mut once = read(super::write(&b).0).0;
    assert_eq!(answers(&mut once), want);
    assert_eq!(once.sheets[0].names, b.sheets[0].names);
    assert_eq!(book::raw_names(&once), book::raw_names(&b));
    let mut twice = read(super::write(&once).0).0;
    assert_eq!(answers(&mut twice), want);
}

/// The names of a file that LibreOffice wrote: a part without `$` counts from the base cell, an
/// address without a sheet, whole rows, a name of a sheet for a cell of another one, and a
/// formula without `of:=`
#[test]
fn names_of_libreoffice() {
    let range = |n: &str, base: &str, to: &str| {
        format!(r#"<table:named-range table:name="{n}" table:base-cell-address="{base}" table:cell-range-address="{to}"/>"#)
    };
    let body = format!(
        r#"<table:table table:name="S"><table:table-row><table:table-cell/></table:table-row><table:named-expressions>{}{}</table:named-expressions></table:table>
<table:table table:name="T"><table:table-row><table:table-cell/></table:table-row></table:table>
<table:named-expressions>{}{}{}{}<table:named-expression table:name="list" table:base-cell-address="$S.$A$1" table:expression="{{1;2|3;4}}"/></table:named-expressions>"#,
        range("here", "$S.$E$7", ".$C$1:.$C$3"),
        range("there", "$S.$A$1", "$T.$A$5"),
        range("up", "$S.$A$8", "$S.$B3:.$B31"),
        range("left", "$S.$C$2", "$S.B2"),
        range("row", "$S.$A$2", "$S.$4:.$4"),
        range("block", "$T.$B$5", "$T.$A$1:.$B$4"),
    );
    let (b, _) = read(ods(&body, ""));
    let held: Vec<_> = b.sheets.iter().flat_map(|s| &s.names).map(|n| (n.name.as_str(), n.range.as_str(), n.scoped)).collect();
    assert_eq!(held, [("here", "C1:C3", true), ("up", "$B1048572:$B24", false), ("block", "A1:B4", false)]);
    let raw: Vec<_> = book::raw_names(&b).into_iter().map(|n| (n.name, n.sheet, n.body)).collect();
    let want = [("there", Some(0), "T!$A$5"), ("left", None, "S!XFD1"), ("row", None, "S!$4:$4"), ("list", None, "{1,2;3,4}")];
    assert_eq!(raw, want.map(|(n, s, b)| (n.to_string(), s, b.to_string())));
}

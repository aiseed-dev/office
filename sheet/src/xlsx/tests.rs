//! xlsx の読み書きの試験。**往復で確かめる** — 書いて読み直し、
//! 出したものと同じものが返るか。

use std::io::{Cursor, Read, Write};


use book::{Book, Cell, Pos, Value};

use super::read::*;
use super::write::*;

/// The same workbook with the mark of this program taken out of its drawings: a file as another
/// program (Excel, openpyxl) wrote it, whose pictures and shapes are received ones
pub(crate) fn unmark(bytes: &[u8]) -> Vec<u8> {
    use std::io::{Read, Write};
    let mut zip_in = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut out = Cursor::new(Vec::new());
    {
        let mut zout = zip::ZipWriter::new(&mut out);
        for i in 0..zip_in.len() {
            let mut f = zip_in.by_index(i).unwrap();
            let name = f.name().to_string();
            let mut data = Vec::new();
            f.read_to_end(&mut data).unwrap();
            if name.starts_with("xl/drawings/") && name.ends_with(".xml") {
                data = String::from_utf8(data).unwrap().replace(OWN_MARK, "").into_bytes();
            }
            zout.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            zout.write_all(&data).unwrap();
        }
        zout.finish().unwrap();
    }
    out.into_inner()
}

/// What a read gives for a file this program wrote: the pictures and shapes it wrote come back
/// as its own objects (`images_new`, `shapes_new`). The tests of what the file holds look at them
/// as the received ones, in the order of the drawing
pub(crate) fn as_received(mut b: Book) -> Book {
    for s in &mut b.sheets {
        let mut z = (s.shapes.len() + s.images.len()) as u32;
        for sp in &mut s.shapes_new {
            sp.z = z;
            z += 1;
        }
        for im in &mut s.images_new {
            im.z = z;
            z += 1;
        }
        let new_shapes = std::mem::take(&mut s.shapes_new);
        s.shapes.extend(new_shapes);
        let new_images = std::mem::take(&mut s.images_new);
        s.images.extend(new_images);
    }
    b
}

mod fmt_round {

    /// **図形の塗りに、字の色を使わない。**
    ///
    /// `<a:noFill/>` の図形の中にあるテキストボックスの `<a:rPr>` が
    /// `<a:srgbClr val="000000"/>` を持つと、それを図形の塗りとして拾って
    /// いました。国税庁の消費税の表の縦書きの箱が真っ黒に潰れていました
    /// (2026-08-31 発注者)。
    // The photo box of the MHLW resume form (2026-09-24): the line is the
    // theme's lt1 with a 50% shade (ECMA-376 20.1.2.3.31) and a sysDash
    #[test]
    fn a_theme_colour_with_a_shade_and_a_dash_is_read() {
        let dr = r#"<xdr:wsDr xmlns:xdr="x" xmlns:a="a"><xdr:twoCellAnchor><xdr:from><xdr:col>8</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>2</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:to><xdr:col>9</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>8</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to><xdr:sp><xdr:nvSpPr><xdr:cNvPr id="2" name="t"/><xdr:cNvSpPr txBox="1"/></xdr:nvSpPr><xdr:spPr><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:solidFill><a:schemeClr val="lt1"/></a:solidFill><a:ln w="9525" cmpd="sng"><a:solidFill><a:schemeClr val="lt1"><a:shade val="50000"/></a:schemeClr></a:solidFill><a:prstDash val="sysDash"/></a:ln></xdr:spPr><xdr:txBody><a:bodyPr/><a:p><a:endParaRPr sz="800"><a:latin typeface="ＭＳ Ｐ明朝"/><a:ea typeface="ＭＳ Ｐ明朝"/></a:endParaRPr></a:p><a:p><a:r><a:rPr sz="800"><a:solidFill><a:schemeClr val="dk1"/></a:solidFill><a:latin typeface="ＭＳ Ｐ明朝"/><a:ea typeface="ＭＳ Ｐ明朝"/></a:rPr><a:t>　　写真をはる位置</a:t></a:r></a:p><a:p><a:endParaRPr sz="800"/></a:p><a:p><a:r><a:rPr sz="800"><a:latin typeface="ＭＳ 明朝"/><a:ea typeface="ＭＳ 明朝"/></a:rPr><a:t>1. 縦</a:t></a:r></a:p></xdr:txBody></xdr:sp><xdr:clientData/></xdr:twoCellAnchor></xdr:wsDr>"#;
        let theme: Vec<String> = book::theme::OFFICE.iter().map(|s| s.to_string()).collect();
        let v = crate::xlsx::read::parse_drawing_anchors_with(dr, &theme);
        let sp = v.iter().find_map(|t| match &t.5 {
            crate::xlsx::read::DrawKind::Shape(s) => Some(s.as_ref()),
            _ => None,
        }).expect("no shape");
        assert_eq!(sp.fill.as_deref(), Some("FFFFFF"), "lt1 is the fill");
        assert_eq!(sp.line.as_deref(), Some("BCBCBC"), "lt1 with a 50% shade");
        assert_eq!(sp.dash.as_deref(), Some("sysDash"));
        assert!((sp.line_w - 0.75).abs() < 1e-6);
        // each paragraph is a line, and an empty paragraph keeps its line
        // (ECMA-376 21.1.2.2.6); the box's font is the first ea typeface
        assert_eq!(sp.text.as_deref(), Some("\n　　写真をはる位置\n\n1. 縦"));
        assert_eq!(sp.text_fmt.font.as_deref(), Some("ＭＳ Ｐ明朝"));
        assert_eq!(sp.text_fmt.size_pt, Some(8.0));
    }

    #[test]
    fn a_shapes_fill_is_not_its_text_colour() {
        // **実物の形そのままです**(国税庁の消費税の表の drawing1.xml)。
        // `<a:noFill/>` が2つ、その後ろの `<a:rPr>` に字の色があります
        let dr = r#"<xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">
<xdr:twoCellAnchor><xdr:from><xdr:col>0</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>0</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from>
<xdr:to><xdr:col>1</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>3</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to>
<xdr:sp macro="" textlink=""><xdr:nvSpPr><xdr:cNvPr id="1" name="Text Box 9"/><xdr:cNvSpPr txBox="1"/></xdr:nvSpPr>
<xdr:spPr bwMode="auto"><a:xfrm><a:off x="36711" y="4718146"/><a:ext cx="110992" cy="789768"/></a:xfrm>
<a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:noFill/><a:ln w="9525"><a:noFill/><a:miter lim="800000"/><a:headEnd/><a:tailEnd/></a:ln><a:effectLst/></xdr:spPr>
<xdr:txBody><a:bodyPr vert="vert" wrap="none" anchor="b"/><a:lstStyle/><a:p><a:pPr algn="l"/><a:r>
<a:rPr lang="en-US" sz="600" b="0" i="0" strike="noStrike"><a:solidFill><a:srgbClr val="000000"/></a:solidFill><a:latin typeface="Century"/></a:rPr>
<a:t>For the current year</a:t></a:r></a:p></xdr:txBody></xdr:sp>
<xdr:clientData/></xdr:twoCellAnchor></xdr:wsDr>"#;
        let v = crate::xlsx::read::parse_drawing_anchors(dr);
        let sp = v
            .iter()
            .find_map(|t| match &t.5 {
                crate::xlsx::read::DrawKind::Shape(s) => Some(s.as_ref()),
                _ => None,
            })
            .expect("図形が読めない");
        assert_eq!(sp.fill, None, "塗らない図形に色が付いた");
        assert_eq!(sp.line, None, "線を引かない図形に色が付いた");
        assert!(sp.text_fmt.vertical, "縦組みを読んでいない");
        assert_eq!(sp.text.as_deref(), Some("For the current year"));
        // twoCellAnchor は右下のセルも持つ(セルと一緒に伸び縮みする)
        assert_eq!(
            sp.to,
            Some((Pos { row: 3, col: 1 }, 0.0, 0.0)),
            "右下のアンカーを読んでいない"
        );
    }

    /// **数式(OMML)を LaTeX に読む。**
    ///
    /// Excel はテキストボックスの中に
    /// `<mc:AlternateContent><mc:Choice><a14:m>` として書きます。
    /// 読み飛ばさないと、中の `m:t` が図形の文字に混ざります(docx で
    /// 同じ穴を踏みました)。代わりの字(`mc:Fallback`)も落とします。
    #[test]
    fn an_equation_in_a_text_box_becomes_latex() {
        let dr = r#"<xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">
<xdr:twoCellAnchor><xdr:from><xdr:col>2</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>1</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from>
<xdr:to><xdr:col>5</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>4</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to>
<xdr:sp macro="" textlink=""><xdr:nvSpPr><xdr:cNvPr id="2" name="テキスト ボックス 1"/><xdr:cNvSpPr txBox="1"/></xdr:nvSpPr>
<xdr:spPr><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:noFill/></xdr:spPr>
<xdr:txBody><a:bodyPr/><a:lstStyle/><a:p><mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006">
<mc:Choice xmlns:a14="http://schemas.microsoft.com/office/drawing/2010/main" Requires="a14"><a14:m>
<m:oMathPara xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"><m:oMath><m:f>
<m:num><m:r><m:t>a+b</m:t></m:r></m:num><m:den><m:r><m:t>c</m:t></m:r></m:den>
</m:f></m:oMath></m:oMathPara></a14:m></mc:Choice>
<mc:Fallback><a:r><a:t>(a+b)/c</a:t></a:r></mc:Fallback></mc:AlternateContent></a:p></xdr:txBody></xdr:sp>
<xdr:clientData/></xdr:twoCellAnchor></xdr:wsDr>"#;
        let v = crate::xlsx::read::parse_drawing_anchors(dr);
        let tex = v
            .iter()
            .find_map(|t| match &t.5 {
                crate::xlsx::read::DrawKind::Math(s) => Some(s.as_str()),
                _ => None,
            })
            .expect("数式が読めない");
        assert_eq!(tex, "\\frac{a+b}{c}");
        // 図形としては出さない(中の字が図形の文字に混ざっていた)
        assert!(
            !v.iter().any(|t| matches!(t.5, crate::xlsx::read::DrawKind::Shape(_))),
            "数式が図形としても出た"
        );
    }

    /// editAs="oneCell" は「セルと動くが、大きさは変えない」。
    /// 右下を持たせると、列の幅を変えたとき図形まで伸びてしまう
    #[test]
    fn edit_as_one_cell_keeps_the_absolute_size() {
        let dr = r#"<xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">
<xdr:twoCellAnchor editAs="oneCell"><xdr:from><xdr:col>0</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>0</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from>
<xdr:to><xdr:col>1</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>3</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to>
<xdr:sp macro="" textlink=""><xdr:nvSpPr><xdr:cNvPr id="1" name="Rect 1"/><xdr:cNvSpPr/></xdr:nvSpPr>
<xdr:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="95250" cy="95250"/></a:xfrm>
<a:prstGeom prst="rect"><a:avLst/></a:prstGeom></xdr:spPr></xdr:sp>
<xdr:clientData/></xdr:twoCellAnchor></xdr:wsDr>"#;
        let v = crate::xlsx::read::parse_drawing_anchors(dr);
        let sp = v
            .iter()
            .find_map(|t| match &t.5 {
                crate::xlsx::read::DrawKind::Shape(s) => Some(s.as_ref()),
                _ => None,
            })
            .expect("図形が読めない");
        assert_eq!(sp.to, None, "oneCell の図形が右下を持っている");
    }
    use book::{Borders, Cell, CellFormat, Edge, HAlign, Pos, Value};
    use book::{Book, Sheet};

    fn book(fmt: CellFormat) -> Book {
        let mut s = Sheet { name: "帳票".into(), ..Default::default() };
        s.set(Pos { row: 0, col: 0 }, Cell {
            formula: None, value: Value::Text("品名".into()), fmt: fmt.clone() });
        s.set(Pos { row: 0, col: 1 }, Cell {
            formula: None, value: Value::Number(1200.0), fmt });
        Book { sheets: vec![s], ..Default::default() }
    }

    fn roundtrip(b: &Book) -> Book {
        let mut buf = Vec::new();
        crate::xlsx::write(b, std::io::Cursor::new(&mut buf)).unwrap();
        crate::xlsx::read(std::io::Cursor::new(&buf)).unwrap().0
    }

    #[test]
    fn borders_round_trip() {
        // 日本の帳票の本体。落とすと書類として通らない
        let f = CellFormat { borders: Borders::ALL, ..Default::default() };
        let back = roundtrip(&book(f.clone()));
        let c = back.sheets[0].get(Pos { row: 0, col: 0 }).unwrap();
        assert_eq!(c.fmt.borders, Borders::ALL, "罫線が消えた: {:?}", c.fmt);
    }

    #[test]
    fn bold_fill_and_alignment_round_trip() {
        let f = CellFormat {
            bold: true,
            fill: Some("FFFF00".into()),
            align: HAlign::Center,
            borders: Borders { bottom: Edge::THIN, ..Borders::NONE },
            ..Default::default()
        };
        let back = roundtrip(&book(f.clone()));
        let c = back.sheets[0].get(Pos { row: 0, col: 0 }).unwrap();
        assert_eq!(c.fmt, f, "書式が変わった");
    }

    #[test]
    fn number_formats_round_trip() {
        let f = CellFormat { number_format: Some("#,##0".into()), ..Default::default() };
        let back = roundtrip(&book(f.clone()));
        let c = back.sheets[0].get(Pos { row: 0, col: 1 }).unwrap();
        assert_eq!(c.fmt.number_format.as_deref(), Some("#,##0"));
        assert_eq!(c.value, Value::Number(1200.0), "値が壊れた");
    }

    #[test]
    fn a_plain_style_gets_no_index() {
        // 余計な索引を書かない(他の道具が読むときの雑音になる)
        let mut buf = Vec::new();
        crate::xlsx::write(&book(CellFormat::default()), std::io::Cursor::new(&mut buf)).unwrap();
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(&buf)).unwrap();
        let mut s = String::new();
        use std::io::Read;
        z.by_name("xl/worksheets/sheet1.xml").unwrap().read_to_string(&mut s).unwrap();
        assert!(!s.contains(" s=\""), "素の書式に索引を付けた");
    }

    #[test]
    fn a_cell_with_only_borders_survives() {
        // 値が無くても、罫線が引いてあれば帳票では意味を持つ
        let mut sh = Sheet { name: "枠".into(), ..Default::default() };
        sh.set(Pos { row: 2, col: 2 }, Cell {
            formula: None,
            value: Value::Empty,
            fmt: CellFormat { borders: Borders::ALL, ..Default::default() },
        });
        let back = roundtrip(&Book { sheets: vec![sh], ..Default::default() });
        let c = back.sheets[0].get(Pos { row: 2, col: 2 });
        assert!(c.is_some(), "値の無い罫線セルが消えた");
        assert_eq!(c.unwrap().fmt.borders, Borders::ALL);
    }
}

#[cfg(test)]
mod merge_round {
    use book::{Cell, Pos, Value};
    use book::{Book, Sheet};

    fn roundtrip(b: &Book) -> Book {
        let mut buf = Vec::new();
        crate::xlsx::write(b, std::io::Cursor::new(&mut buf)).unwrap();
        crate::xlsx::read(std::io::Cursor::new(&buf)).unwrap().0
    }

    #[test]
    fn cell_merges_round_trip() {
        // 開いて保存しただけで帳票の枠組みが壊れてはいけない
        let mut s = Sheet { name: "帳票".into(), ..Default::default() };
        s.set(Pos::parse("A1").unwrap(), Cell {
            formula: None, value: Value::Text("見出し".into()), fmt: Default::default() });
        s.merges.push((Pos::parse("A1").unwrap(), Pos::parse("C1").unwrap()));
        s.merges.push((Pos::parse("A2").unwrap(), Pos::parse("A4").unwrap()));
        let back = roundtrip(&Book { sheets: vec![s], ..Default::default() });
        assert_eq!(back.sheets[0].merges.len(), 2, "結合が消えた");
        assert_eq!(back.sheets[0].merges[0],
                   (Pos::parse("A1").unwrap(), Pos::parse("C1").unwrap()));
    }

    #[test]
    fn inserting_and_deleting_rows_moves_the_merges() {
        let mut s = Sheet { name: "帳票".into(), ..Default::default() };
        s.merges.push((Pos::parse("A3").unwrap(), Pos::parse("C3").unwrap()));
        s.insert_row(1);
        assert_eq!(s.merges[0], (Pos::parse("A4").unwrap(), Pos::parse("C4").unwrap()),
                   "結合が置き去りになった");
        s.remove_row(1);
        assert_eq!(s.merges[0], (Pos::parse("A3").unwrap(), Pos::parse("C3").unwrap()));
    }

    #[test]
    fn a_collapsed_merge_disappears() {
        // A1:A2 の縦結合で2行目を抜くと、1セルになる。1セルの結合は結合ではない
        let mut s = Sheet { name: "帳票".into(), ..Default::default() };
        s.merges.push((Pos::parse("A1").unwrap(), Pos::parse("A2").unwrap()));
        s.remove_row(1);
        assert!(s.merges.is_empty(), "1セルの結合が残った: {:?}", s.merges);
    }

    #[test]
    fn a_swallowed_position_can_be_found() {
        let mut s = Sheet { name: "帳票".into(), ..Default::default() };
        s.merges.push((Pos::parse("A1").unwrap(), Pos::parse("B2").unwrap()));
        assert!(!s.covered_by_merge(Pos::parse("A1").unwrap()), "左上まで呑んだ");
        assert!(s.covered_by_merge(Pos::parse("B2").unwrap()));
        assert!(!s.covered_by_merge(Pos::parse("C1").unwrap()));
    }
}

#[cfg(test)]
mod colwidth_round {
    use book::{Cell, Pos, Value};
    use book::{Book, Sheet};

    #[test]
    fn column_widths_round_trip() {
        // 読み飛ばして保存すると帳票の形が変わる
        let bs = book::ColBasis::default();
        let mut s = Sheet { name: "帳票".into(), ..Default::default() };
        s.set(Pos::parse("A1").unwrap(), Cell {
            formula: None, value: Value::Text("品".into()), fmt: Default::default() });
        s.set_col_xlsx(0, 3.5, &bs);
        s.set_col_xlsx(2, 24.0, &bs);
        // a width that does not sit on the pixel grid, as the Ministry's form has
        s.set_col_xlsx(4, 1.875, &bs);
        let mut buf = Vec::new();
        crate::xlsx::write(&Book { sheets: vec![s], ..Default::default() }, std::io::Cursor::new(&mut buf)).unwrap();
        let back = crate::xlsx::read(std::io::Cursor::new(&buf)).unwrap().0;
        let s = &back.sheets[0];
        assert_eq!(s.col_xlsx.get(&0), Some(&3.5), "列幅が消えた: {:?}", s.col_xlsx);
        assert_eq!(s.col_xlsx.get(&2), Some(&24.0));
        assert_eq!(s.col_xlsx.get(&4), Some(&1.875), "変えていない列の値が変わった");
        assert_eq!(s.col_xlsx.get(&1), None, "指定していない列に幅が付いた");
        let b = back.col_basis;
        assert_eq!(s.col_mm.get(&2).copied(), Some(b.chars_to_mm(24.0)), "mm がブックの換算どおりでない");
        // The book named no default font, so the file has a nameless one;
        // its widths come back as wide as they were written (the print
        // factors that reading adds are another matter)
        assert_eq!((b.dpi, b.mdw), (bs.dpi, bs.mdw), "the nameless default font was read with another digit width");
    }

    /// **The same file has other widths on a Mac** (decided 2026-09-23): a
    /// reading option picks Excel for Mac's way (72 dpi) over the default,
    /// Windows's (96 dpi, the standard's example)
    #[test]
    fn the_mac_option_reads_the_widths_the_mac_way() {
        // Calibri 11pt: 7 pixels on Windows, 6 points on a Mac, so the two
        // ways give other widths. (MS PGothic 11pt is 8 pixels on Windows,
        // Excel 16.0.20527 on 2026-11-04, and so the same as the Mac's 6
        // points at 21.375 digits)
        let bs = book::ColBasis::new(book::Platform::Windows, 5.5);
        let mut s = Sheet { name: "帳票".into(), ..Default::default() };
        s.set_col_xlsx(0, 21.375, &bs);
        let mut buf = Vec::new();
        let b = Book { sheets: vec![s], default_font: Some(("Calibri".into(), 11.0)), col_basis: bs, ..Default::default() };
        crate::xlsx::write(&b, std::io::Cursor::new(&mut buf)).unwrap();
        let (win, _) = crate::xlsx::read(std::io::Cursor::new(&buf)).unwrap();
        let opts = crate::xlsx::ReadOptions { platform: book::Platform::Mac, ..Default::default() };
        let (mac, _) = crate::xlsx::read_with(std::io::Cursor::new(&buf), &opts).unwrap();
        assert_eq!(win.platform, book::Platform::Windows, "既定が Windows でない");
        assert_eq!(mac.platform, book::Platform::Mac);
        assert_eq!((win.col_basis.dpi, mac.col_basis.dpi), (96.0, 72.0), "画素の数え方が違う");
        let (w, m) = (win.sheets[0].col_mm[&0], mac.sheets[0].col_mm[&0]);
        assert_eq!(w, win.col_basis.chars_to_mm(21.375), "Windows の換算どおりでない");
        assert_eq!(m, mac.col_basis.chars_to_mm(21.375), "Mac の換算どおりでない");
        assert!((w - m).abs() > 0.1, "同じ幅になった: {w}mm / {m}mm");
        // either way the number written back is the one read
        assert_eq!(mac.sheets[0].col_xlsx_to_write(0, &mac.col_basis), Some(21.375));
    }

    #[test]
    fn a_moment_with_a_zone_is_saved_as_its_formula_and_clock_time() {
        let mut s = Sheet { name: "旅程".into(), ..Default::default() };
        s.set(book::Pos::parse("A1").unwrap(),
              book::Cell::input(r#"=ZONED("2026-10-01 04:30", "America/Los_Angeles")"#));
        let mut b = Book { sheets: vec![s], ..Default::default() };
        book::calc::recalc_all(&mut b);
        let mut buf = Vec::new();
        crate::xlsx::write(&b, std::io::Cursor::new(&mut buf)).unwrap();
        // the cell's <v> is the clock time in LA (what Excel shows)
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(&buf)).unwrap();
        let mut xml = String::new();
        std::io::Read::read_to_string(&mut z.by_name("xl/worksheets/sheet1.xml").unwrap(), &mut xml).unwrap();
        let v: f64 = xml.split("<v>").nth(1).and_then(|t| t.split("</v>").next()).unwrap().parse().unwrap();
        assert!((v - (46296.0 + 4.5 / 24.0)).abs() < 1e-9, "<v> is {v}:\n{xml}");
        // reading it back brings the zone back from the formula
        // (the reader returns the saved values; whoever opens the file
        // recalculates, as calc and Python do)
        let (mut back, _) = crate::xlsx::read(std::io::Cursor::new(&buf)).unwrap();
        book::calc::recalc_all(&mut back);
        assert_eq!(back.sheets[0].value(book::Pos::parse("A1").unwrap()).display(),
                   "2026-10-01 04:30 America/Los_Angeles");
    }

    #[test]
    fn a_text_box_keeps_its_paragraphs_and_font() {
        let mut s = Sheet { name: "様式".into(), ..Default::default() };
        s.shapes_new.push(book::SheetShape {
            kind: "rect".into(),
            width_px: 120.0,
            height_px: 150.0,
            line: Some("BCBCBC".into()),
            dash: Some("sysDash".into()),
            text: Some("\n写真をはる位置\n\n1. 縦".into()),
            text_fmt: book::TextFmt { font: Some("ＭＳ Ｐ明朝".into()), size_pt: Some(8.0), ..Default::default() },
            ..Default::default()
        });
        let mut buf = Vec::new();
        crate::xlsx::write(&Book { sheets: vec![s], ..Default::default() }, std::io::Cursor::new(&mut buf)).unwrap();
        let (back, _) = crate::xlsx::read(std::io::Cursor::new(&buf)).unwrap();
        let back = crate::xlsx::tests::as_received(back);
        let sp = back.sheets[0].shapes.first().expect("the box is gone");
        assert_eq!(sp.text.as_deref(), Some("\n写真をはる位置\n\n1. 縦"));
        assert_eq!(sp.text_fmt.font.as_deref(), Some("ＭＳ Ｐ明朝"));
        assert_eq!(sp.dash.as_deref(), Some("sysDash"));
    }

    // ECMA-376 18.3.1.73: ht is the row height whether or not customHeight is
    // set; an automatic height stays automatic when saved unchanged
    #[test]
    fn a_row_height_without_custom_height_is_read_and_kept_automatic() {
        let mut s = Sheet { name: "様式".into(), ..Default::default() };
        s.set(book::Pos::new(2, 0), book::Cell::input("年"));
        s.set(book::Pos::new(3, 0), book::Cell::input("月"));
        s.set(book::Pos::new(4, 0), book::Cell::input("日"));
        s.row_height.insert(2, 24.0);
        s.row_height_auto.insert(2, 24.0);
        s.row_height.insert(3, 30.0);
        s.row_height.insert(4, 18.0);
        s.row_height_auto.insert(4, 15.0); // changed after reading
        let mut buf = Vec::new();
        crate::xlsx::write(&Book { sheets: vec![s], ..Default::default() }, std::io::Cursor::new(&mut buf)).unwrap();
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(&buf)).unwrap();
        let mut xml = String::new();
        std::io::Read::read_to_string(&mut z.by_name("xl/worksheets/sheet1.xml").unwrap(), &mut xml).unwrap();
        let row = |r: u32| xml.split(&format!("<row r=\"{r}\"")).nth(1).and_then(|t| t.split('>').next()).unwrap_or("").to_string();
        assert!(row(3).contains(r#"ht="24""#) && !row(3).contains("customHeight"), "{}", row(3));
        assert!(row(4).contains(r#"customHeight="1""#), "{}", row(4));
        assert!(row(5).contains(r#"customHeight="1""#), "a changed height is manual: {}", row(5));
        let (back, _) = crate::xlsx::read(std::io::Cursor::new(&buf)).unwrap();
        assert_eq!(back.sheets[0].row_height.get(&2), Some(&24.0), "ht without customHeight is the height");
        assert_eq!(back.sheets[0].row_height_auto.get(&2), Some(&24.0));
        assert_eq!(back.sheets[0].row_height_auto.get(&3), None);
    }

    #[test]
    fn the_time_zone_option_sets_the_workbook_zone() {
        let mut buf = Vec::new();
        crate::xlsx::write(&Book::new(), std::io::Cursor::new(&mut buf)).unwrap();
        let (plain, _) = crate::xlsx::read(std::io::Cursor::new(&buf)).unwrap();
        assert_eq!(plain.time_zone, "", "the default is not the computer's zone");
        let la = crate::xlsx::ReadOptions {
            time_zone: Some("America/Los_Angeles".into()),
            ..Default::default()
        };
        let (b, _) = crate::xlsx::read_with(std::io::Cursor::new(&buf), &la).unwrap();
        assert_eq!(b.time_zone, "America/Los_Angeles");
        // a name that is not in the IANA database is not kept
        let bad = crate::xlsx::ReadOptions { time_zone: Some("Mars/Olympus".into()), ..Default::default() };
        let (b, _) = crate::xlsx::read_with(std::io::Cursor::new(&buf), &bad).unwrap();
        assert_eq!(b.time_zone, "");
    }

    #[test]
    fn inserting_and_deleting_columns_moves_the_widths() {
        let bs = book::ColBasis::default();
        let mut s = Sheet { name: "帳票".into(), ..Default::default() };
        s.set_col_xlsx(1, 20.0, &bs);
        s.insert_col(0);
        assert_eq!(s.col_xlsx.get(&2), Some(&20.0), "幅が置き去り: {:?}", s.col_xlsx);
        assert!(s.col_mm.contains_key(&2) && !s.col_mm.contains_key(&1), "mm の幅が置き去り: {:?}", s.col_mm);
        s.remove_col(0);
        assert_eq!(s.col_xlsx.get(&1), Some(&20.0));
        assert!(s.col_mm.contains_key(&1));
    }

    #[test]
    fn the_column_widths_of_a_real_template_read() {
        let p = "/mnt/sdb/home/dev/ドキュメント/機構/yoryou-yoshiki/実施要領様式7_提案見積書.xlsx";
        let Ok(f) = std::fs::File::open(p) else { return }; // 無い機械では飛ばす
        let (book, _) = crate::xlsx::read(f).unwrap();
        let n: usize = book.sheets.iter().map(|s| s.col_mm.len()).sum();
        assert!(n > 0, "実物の列幅を1つも読めていない");
    }
}

#[cfg(test)]
mod rowheight_round {
    use book::{Cell, Pos, Value};
    use book::{Book, Sheet};

    #[test]
    fn row_heights_round_trip() {
        let mut s = Sheet { name: "帳票".into(), ..Default::default() };
        s.set(Pos::parse("A3").unwrap(), Cell {
            formula: None, value: Value::Text("高い行".into()), fmt: Default::default() });
        s.row_height.insert(2, 27.5);
        let mut buf = Vec::new();
        crate::xlsx::write(&Book { sheets: vec![s], ..Default::default() }, std::io::Cursor::new(&mut buf)).unwrap();
        let back = crate::xlsx::read(std::io::Cursor::new(&buf)).unwrap().0;
        assert_eq!(back.sheets[0].row_height.get(&2), Some(&27.5), "行の高さが消えた");
    }

    #[test]
    fn inserting_and_deleting_rows_moves_the_heights() {
        let mut s = Sheet { name: "帳票".into(), ..Default::default() };
        s.row_height.insert(3, 30.0);
        s.insert_row(0);
        assert_eq!(s.row_height.get(&4), Some(&30.0), "{:?}", s.row_height);
        s.remove_row(0);
        assert_eq!(s.row_height.get(&3), Some(&30.0));
    }
}

#[cfg(test)]
mod carry_tests {
    use book::{Cell, Pos};
    use book::{Book, Sheet};
    use std::io::{Cursor, Read, Write};

    fn xlsx_with_parts() -> Vec<u8> {
        let mut book = Book::default();
        let mut s = Sheet { name: "帳票".into(), ..Default::default() };
        s.set(Pos::parse("A1").unwrap(), Cell::input("品名"));
        book.sheets.push(s);
        let mut base = Vec::new();
        crate::xlsx::write(&book, Cursor::new(&mut base)).unwrap();
        // 原本に「こちらが知らない部品」を足し、シートに印刷設定と図形を差す
        let mut z = zip::ZipArchive::new(Cursor::new(&base)).unwrap();
        let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let o: zip::write::FileOptions<'_, ()> = Default::default();
        for i in 0..z.len() {
            let mut f = z.by_index(i).unwrap();
            let name = f.name().to_string();
            let mut buf = Vec::new();
            f.read_to_end(&mut buf).unwrap();
            // The theme written is replaced by the one this test adds below
            if name == "xl/theme/theme1.xml" {
                continue;
            }
            if name == "xl/worksheets/sheet1.xml" {
                let s = String::from_utf8(buf).unwrap().replace(
                    "</worksheet>",
                    r#"<pageMargins left="0.7" right="0.7" top="0.75" bottom="0.75" header="0.3" footer="0.3"/><pageSetup paperSize="9" orientation="landscape"/><drawing r:id="rId9"/></worksheet>"#,
                );
                buf = s.into_bytes();
            }
            out.start_file(name, o).unwrap();
            out.write_all(&buf).unwrap();
        }
        out.start_file("xl/theme/theme1.xml", o).unwrap();
        out.write_all(b"<theme/>").unwrap();
        out.start_file("xl/drawings/drawing1.xml", o).unwrap();
        out.write_all(b"<wsDr/>").unwrap();
        out.start_file("xl/printerSettings/printerSettings1.bin", o).unwrap();
        out.write_all(b"\x01\x02printer").unwrap();
        out.finish().unwrap().into_inner()
    }

    /// A workbook whose theme part has another name than `theme1.xml` (Excel's
    /// gallery templates keep `xl/theme/theme11.xml`) is read through its
    /// relationship, and a save writes one theme, not two (2026-10-16)
    #[test]
    fn a_theme_part_of_another_name_is_found_and_not_doubled() {
        let mut book = Book::new();
        book.theme = book::theme::OFFICE.iter().map(|s| s.to_string()).collect();
        book.theme[4] = "2F75B5".into();
        let mut base = Vec::new();
        crate::xlsx::write(&book, Cursor::new(&mut base)).unwrap();
        let mut z = zip::ZipArchive::new(Cursor::new(&base)).unwrap();
        let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let o: zip::write::FileOptions<'_, ()> = Default::default();
        for i in 0..z.len() {
            let mut f = z.by_index(i).unwrap();
            let mut name = f.name().to_string();
            let mut buf = Vec::new();
            f.read_to_end(&mut buf).unwrap();
            if name == "xl/theme/theme1.xml" {
                name = "xl/theme/theme11.xml".into();
            }
            if name == "xl/_rels/workbook.xml.rels" || name == "[Content_Types].xml" {
                buf = String::from_utf8(buf).unwrap().replace("theme1.xml", "theme11.xml").into_bytes();
            }
            out.start_file(name, o).unwrap();
            out.write_all(&buf).unwrap();
        }
        let src = out.finish().unwrap().into_inner();
        let (read, _) = crate::xlsx::read(Cursor::new(&src)).unwrap();
        assert_eq!(read.theme[4], "2F75B5", "theme11.xml was not read");
        let mut saved = Vec::new();
        crate::xlsx::write_with(&read, Some(Cursor::new(&src)), Cursor::new(&mut saved)).unwrap();
        let mut z = zip::ZipArchive::new(Cursor::new(&saved)).unwrap();
        let names: Vec<String> = (0..z.len()).map(|i| z.by_index(i).unwrap().name().into()).collect();
        let themes: Vec<&String> = names.iter().filter(|n| n.starts_with("xl/theme/")).collect();
        assert_eq!(themes, vec!["xl/theme/theme1.xml"], "{names:?}");
        let mut ct = String::new();
        z.by_name("[Content_Types].xml").unwrap().read_to_string(&mut ct).unwrap();
        assert!(!ct.contains("theme11.xml"), "the old theme is still declared");
        let (again, _) = crate::xlsx::read(Cursor::new(&saved)).unwrap();
        assert_eq!(again.theme[4], "2F75B5");
    }

    #[test]
    fn open_and_save_keeps_the_parts() {
        let src = xlsx_with_parts();
        let (book, _) = crate::xlsx::read(Cursor::new(&src)).unwrap();
        let mut out = Vec::new();
        crate::xlsx::write_with(&book, Some(Cursor::new(&src)), Cursor::new(&mut out)).unwrap();
        let mut z = zip::ZipArchive::new(Cursor::new(&out)).unwrap();
        let names: Vec<String> =
            (0..z.len()).map(|i| z.by_index(i).unwrap().name().into()).collect();
        for want in ["xl/theme/theme1.xml", "xl/drawings/drawing1.xml",
                     "xl/printerSettings/printerSettings1.bin"] {
            assert!(names.iter().any(|n| n == want), "{want} が消えた: {names:?}");
        }
        // 印刷の向きと図形の参照がシートに戻っている
        let mut s = String::new();
        z.by_name("xl/worksheets/sheet1.xml").unwrap().read_to_string(&mut s).unwrap();
        assert!(s.contains("landscape"), "印刷の向きが消えた");
        assert!(s.contains("<drawing"), "図形の参照が消えた");
        // 値も生きている
        let (back, _) = crate::xlsx::read(Cursor::new(&out)).unwrap();
        assert_eq!(back.sheets[0].get(Pos::parse("A1").unwrap()).map(|c| c.value.display()),
                   Some("品名".into()));
    }

    /// 原本の `docProps/custom.xml` を、宣言(Content_Types)と
    /// 関係(_rels/.rels)ごと差した xlsx を作る。
    fn xlsx_with_custom(inner: &str) -> Vec<u8> {
        let mut book = Book::default();
        book.sheets.push(Sheet { name: "帳票".into(), ..Default::default() });
        let mut base = Vec::new();
        crate::xlsx::write(&book, Cursor::new(&mut base)).unwrap();
        let mut z = zip::ZipArchive::new(Cursor::new(&base)).unwrap();
        let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let o: zip::write::FileOptions<'_, ()> = Default::default();
        for i in 0..z.len() {
            let mut f = z.by_index(i).unwrap();
            let name = f.name().to_string();
            let mut buf = Vec::new();
            f.read_to_end(&mut buf).unwrap();
            if name == "[Content_Types].xml" {
                buf = String::from_utf8(buf).unwrap().replace("</Types>",
                    r#"<Override PartName="/docProps/custom.xml" ContentType="application/vnd.openxmlformats-officedocument.custom-properties+xml"/></Types>"#).into_bytes();
            }
            if name == "_rels/.rels" {
                buf = String::from_utf8(buf).unwrap().replace("</Relationships>",
                    r#"<Relationship Id="rIdCustom" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/custom-properties" Target="docProps/custom.xml"/></Relationships>"#).into_bytes();
            }
            out.start_file(name, o).unwrap();
            out.write_all(&buf).unwrap();
        }
        out.start_file("docProps/custom.xml", o).unwrap();
        out.write_all(format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/custom-properties" xmlns:vt="http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes">{inner}</Properties>"#).as_bytes()).unwrap();
        out.finish().unwrap().into_inner()
    }

    /// 部品・宣言・関係の3つを一度に見る(どれか1つでも欠けたら包みが壊れる)
    fn custom_parts(saved: &[u8]) -> (bool, bool, bool, String) {
        let mut z = zip::ZipArchive::new(Cursor::new(saved)).unwrap();
        let names: Vec<String> =
            (0..z.len()).map(|i| z.by_index(i).unwrap().name().into()).collect();
        let part = names.iter().any(|n| n == "docProps/custom.xml");
        let mut ct = String::new();
        z.by_name("[Content_Types].xml").unwrap().read_to_string(&mut ct).unwrap();
        let mut rels = String::new();
        z.by_name("_rels/.rels").unwrap().read_to_string(&mut rels).unwrap();
        let mut body = String::new();
        if part {
            z.by_name("docProps/custom.xml").unwrap().read_to_string(&mut body).unwrap();
        }
        (part, ct.contains("/docProps/custom.xml"), rels.contains("docProps/custom.xml"), body)
    }

    #[test]
    fn the_originals_custom_properties_survive_open_and_save() {
        let src = xlsx_with_custom(
            r#"<property fmtid="{D5CDD505-2E9C-101B-9397-08002B2CF9AE}" pid="2" name="発注番号"><vt:lpwstr>A-1234</vt:lpwstr></property>"#,
        );
        let (book, _) = crate::xlsx::read(Cursor::new(&src)).unwrap();
        assert_eq!(book.props.custom.len(), 1, "読めていない");
        assert_eq!(book.props.custom[0].name, "発注番号");
        let mut saved = Vec::new();
        crate::xlsx::write_with(&book, Some(Cursor::new(&src)), Cursor::new(&mut saved)).unwrap();
        let (part, ct, rels, body) = custom_parts(&saved);
        assert!(part && ct && rels, "部品/宣言/関係のどれかが消えた: {part} {ct} {rels}");
        assert!(body.contains("A-1234") && body.contains("発注番号"), "中身が変わった: {body}");
    }

    #[test]
    fn the_four_custom_property_types_round_trip() {
        use book::{CustomProp, CustomVal};
        let mut b = Book::new();
        let mk = |n: &str, v: CustomVal| CustomProp { name: n.into(), value: v, link: None };
        b.props.custom = vec![
            mk("発注番号", CustomVal::Text("A-1234 <検>".into())),
            mk("数量", CustomVal::Number(12.5)),
            mk("納期", CustomVal::Date("2026-08-13T00:00:00Z".into())),
            mk("承認済み", CustomVal::Bool(true)),
        ];
        let mut buf = Vec::new();
        crate::xlsx::write(&b, Cursor::new(&mut buf)).unwrap();
        // 新規ブックでも部品・宣言・関係の3つが揃う
        let (part, ct, rels, _) = custom_parts(&buf);
        assert!(part && ct && rels, "3つ揃わない: {part} {ct} {rels}");
        let (back, _) = crate::xlsx::read(Cursor::new(&buf)).unwrap();
        assert_eq!(back.props.custom, b.props.custom, "カスタムプロパティが往復しない");
    }

    #[test]
    fn links_to_unknown_types_and_targets_are_kept() {
        // vt:i4 はこちらが型として持たない。linkTarget も繋ぎ直さない。
        // **どちらも保存で同じ姿に戻す**のが約束(黙って落とさない)
        let src = xlsx_with_custom(
            r#"<property fmtid="{D5CDD505-2E9C-101B-9397-08002B2CF9AE}" pid="2" name="通し番号"><vt:i4>7</vt:i4></property><property fmtid="{D5CDD505-2E9C-101B-9397-08002B2CF9AE}" pid="3" name="部署" linkTarget="部署名"><vt:lpwstr>総務</vt:lpwstr></property>"#,
        );
        let (book, _) = crate::xlsx::read(Cursor::new(&src)).unwrap();
        assert_eq!(book.props.custom.len(), 2);
        assert_eq!(
            book.props.custom[0].value,
            book::CustomVal::Other("i4".into(), "7".into()),
            "知らない型を落とした"
        );
        assert_eq!(book.props.custom[1].link.as_deref(), Some("部署名"));
        let mut saved = Vec::new();
        crate::xlsx::write_with(&book, Some(Cursor::new(&src)), Cursor::new(&mut saved)).unwrap();
        let (_, _, _, body) = custom_parts(&saved);
        assert!(body.contains("<vt:i4>7</vt:i4>"), "知らない型が保存で化けた: {body}");
        assert!(body.contains(r#"linkTarget="部署名""#), "リンクが消えた: {body}");
    }

    #[test]
    fn clearing_every_custom_property_removes_the_part_and_relation() {
        // 部品だけ消して宣言や関係を残すと、包みが「無い先」を指す —
        // Excel はそれを「修復しました」と言って開く
        let src = xlsx_with_custom(
            r#"<property fmtid="{D5CDD505-2E9C-101B-9397-08002B2CF9AE}" pid="2" name="発注番号"><vt:lpwstr>A-1234</vt:lpwstr></property>"#,
        );
        let (mut book, _) = crate::xlsx::read(Cursor::new(&src)).unwrap();
        book.props.custom.clear();
        let mut saved = Vec::new();
        crate::xlsx::write_with(&book, Some(Cursor::new(&src)), Cursor::new(&mut saved)).unwrap();
        let (part, ct, rels, _) = custom_parts(&saved);
        assert!(!part, "部品が残っている");
        assert!(!ct, "宣言が残っている");
        assert!(!rels, "関係が残っている(無い先を指す)");
    }

    #[test]
    fn several_authors_round_trip_through_the_separator() {
        let mut b = Book::new();
        b.props.creators = vec!["山田 太郎".into(), "鈴木 花子".into()];
        let mut buf = Vec::new();
        crate::xlsx::write(&b, Cursor::new(&mut buf)).unwrap();
        let mut z = zip::ZipArchive::new(Cursor::new(&buf)).unwrap();
        let mut core = String::new();
        z.by_name("docProps/core.xml").unwrap().read_to_string(&mut core).unwrap();
        assert!(core.contains("山田 太郎; 鈴木 花子"), "`;` で繋がっていない: {core}");
        let (back, _) = crate::xlsx::read(Cursor::new(&buf)).unwrap();
        assert_eq!(back.props.creators, ["山田 太郎", "鈴木 花子"], "著者が往復しない");
    }

    #[test]
    fn blank_authors_and_extra_separators_are_not_counted() {
        // 「山田;」は1人。名無しの2人目はいない
        assert_eq!(crate::xlsx::read::split_creators("山田; ; 鈴木 ;"), ["山田", "鈴木"]);
        assert_eq!(crate::xlsx::read::split_creators("").len(), 0);
        // 名前そのものの `;` は繋ぐ前に落とす(開き直して2人に化けさせない)
        let one = vec!["山;田".to_string()];
        assert_eq!(crate::xlsx::read::split_creators(&crate::xlsx::write::join_creators(&one)).len(), 1);
    }


    #[test]
    fn the_name_of_an_added_shape_round_trips() {
        // prstGeom の名前をそのまま種類にしているので、Excel で作った形も
        // ここを通る。**名前を知らない形に丸めない**
        let mut b = Book::new();
        for (i, k) in ["star5", "hexagon", "wedgeEllipseCallout", "flowChartDecision"]
            .iter()
            .enumerate()
        {
            b.sheets[0].shapes_new.push(book::SheetShape {
                at: Pos::new(i as u32, 0),
                width_px: 100.0,
                height_px: 60.0,
                kind: (*k).into(),
                fill: Some("DCE6F1".into()),
                ..Default::default()
            });
        }
        let mut buf = Vec::new();
        crate::xlsx::write(&b, Cursor::new(&mut buf)).unwrap();
        let (back, _) = crate::xlsx::read(Cursor::new(&buf)).unwrap();
        let back = crate::xlsx::tests::as_received(back);
        let got: Vec<String> = back.sheets[0].shapes.iter().map(|s| s.kind.clone()).collect();
        assert_eq!(got, ["star5", "hexagon", "wedgeEllipseCallout", "flowChartDecision"],
                   "図形の種類が往復しない");
    }

    #[test]
    fn an_undrawable_shape_is_reported_not_silently_squared() {
        // 保存では元の prstGeom の名前を返すのでファイルは壊れない。
        // だが画面では四角に見える — **見える物が違うなら言う**
        let mut b = Book::new();
        b.sheets[0].shapes_new.push(book::SheetShape {
            at: Pos::new(0, 0),
            width_px: 80.0,
            height_px: 50.0,
            kind: "nonesuch".into(), // こちらが作図を持たない形(cube は
            // 定義データの187種に入って描けるようになった)
            fill: Some("DCE6F1".into()),
            ..Default::default()
        });
        let mut buf = Vec::new();
        crate::xlsx::write(&b, Cursor::new(&mut buf)).unwrap();
        let (back, rep) = crate::xlsx::read(Cursor::new(&buf)).unwrap();
        let back = crate::xlsx::tests::as_received(back);
        assert_eq!(back.sheets[0].shapes[0].kind, "nonesuch", "名前まで失っている");
        assert!(
            rep.unsupported.iter().any(|(n, _)| n.contains("表示できない図形")),
            "表示できない図形を黙って通した: {:?}",
            rep.unsupported
        );
    }


    #[test]
    fn text_box_layout_round_trips() {
        use book::{HAlign, TextAnchor, TextFmt};
        let mut b = Book::new();
        b.sheets[0].shapes_new.push(book::SheetShape {
            at: Pos::new(0, 0),
            width_px: 200.0,
            height_px: 90.0,
            kind: "rect".into(),
            text: Some("見出し".into()),
            text_fmt: TextFmt {
                align: HAlign::Center,
                anchor: TextAnchor::Middle,
                vertical: true, upright: false, char_pt: 0.0,
                ins_mm: TextFmt::default().ins_mm, line_pt: None, font: None,
                bold: false, color: None,
                bullet: Some(true),
                strike: true,
                sup: true,
                sub: false,
                size_pt: Some(14.0),
            },
            ..Default::default()
        });
        let mut buf = Vec::new();
        crate::xlsx::write(&b, Cursor::new(&mut buf)).unwrap();
        let (back, _) = crate::xlsx::read(Cursor::new(&buf)).unwrap();
        let back = crate::xlsx::tests::as_received(back);
        let sp = &back.sheets[0].shapes[0];
        assert_eq!(sp.text.as_deref(), Some("見出し"));
        assert_eq!(sp.text_fmt, b.sheets[0].shapes_new[0].text_fmt, "組み方が往復しない");
    }

    #[test]
    fn runs_and_paragraphs_of_a_shape_round_trip() {
        use book::{HAlign, RichRun, ShapePara};
        let mut b = Book::new();
        let mut sp = book::SheetShape {
            at: Pos::new(0, 0),
            width_px: 200.0,
            height_px: 90.0,
            kind: "rect".into(),
            ..Default::default()
        };
        sp.set_paras(vec![
            ShapePara {
                runs: vec![
                    RichRun { text: "ab".into(), bold: Some(true), ..Default::default() },
                    RichRun { text: "cd".into(), italic: Some(true), underline: Some(true), color: Some("C00000".into()), size_pt: Some(16.0), ..Default::default() },
                    RichRun { text: "ef".into(), ..Default::default() },
                ],
                ..Default::default()
            },
            ShapePara {
                runs: vec![RichRun { text: "二行目".into(), strike: Some(true), font: Some("MS Mincho".into()), ..Default::default() }],
                align: Some(HAlign::Right),
                bullet: Some(Some(false)),
                ..Default::default()
            },
        ]);
        b.sheets[0].shapes_new.push(sp.clone());
        let mut buf = Vec::new();
        crate::xlsx::write(&b, Cursor::new(&mut buf)).unwrap();
        let mut z = zip::ZipArchive::new(Cursor::new(&buf)).unwrap();
        let mut dx = String::new();
        for i in 0..z.len() {
            let mut f = z.by_index(i).unwrap();
            if f.name().starts_with("xl/drawings/drawing") && f.name().ends_with(".xml") {
                std::io::Read::read_to_string(&mut f, &mut dx).unwrap();
            }
        }
        assert_eq!(dx.matches("<a:p>").count(), 2, "{dx}");
        assert!(dx.contains(r#"b="1""#) && dx.contains(r#"i="1""#) && dx.contains(r#"u="sng""#), "{dx}");
        let (back, _) = crate::xlsx::read(Cursor::new(&buf)).unwrap();
        let back = crate::xlsx::tests::as_received(back);
        let got = &back.sheets[0].shapes[0];
        assert_eq!(got.text, sp.text);
        // The same looks, whichever run holds the look of the whole
        let looks = |s: &book::SheetShape| -> Vec<(String, book::RunLook, (HAlign, Option<bool>))> {
            s.rich().unwrap().iter().flat_map(|p| p.runs.iter().map(move |r| (r.text.clone(), book::RunLook::of(&s.text_fmt, r), s.para_look(p)))).collect()
        };
        assert_eq!(looks(got), looks(&sp), "{got:?}");
        assert!(!got.text_locked);
    }

    /// The file with the mark of this program taken out of its drawing, as if another program had
    /// written it
    fn as_foreign(buf: &[u8]) -> Vec<u8> {
        use std::io::{Read, Write};
        let mut z = zip::ZipArchive::new(Cursor::new(buf)).unwrap();
        let mut out = Cursor::new(Vec::new());
        let mut w = zip::ZipWriter::new(&mut out);
        for i in 0..z.len() {
            let mut f = z.by_index(i).unwrap();
            let name = f.name().to_string();
            let mut data = Vec::new();
            f.read_to_end(&mut data).unwrap();
            if name.starts_with("xl/drawings/drawing") && name.ends_with(".xml") {
                data = String::from_utf8(data).unwrap().replace(crate::xlsx::write::OWN_MARK, "").into_bytes();
            }
            w.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            w.write_all(&data).unwrap();
        }
        w.finish().unwrap();
        out.into_inner()
    }

    fn drawing_of(buf: &[u8]) -> String {
        let mut z = zip::ZipArchive::new(Cursor::new(buf)).unwrap();
        let mut dx = String::new();
        for i in 0..z.len() {
            let mut f = z.by_index(i).unwrap();
            if f.name().starts_with("xl/drawings/drawing") && f.name().ends_with(".xml") {
                std::io::Read::read_to_string(&mut f, &mut dx).unwrap();
            }
        }
        dx
    }

    #[test]
    fn a_shape_of_another_program_is_edited_in_place() {
        use book::{RichRun, ShapePara};
        let mut b = Book::new();
        let mut a = book::SheetShape { at: Pos::new(0, 0), width_px: 200.0, height_px: 90.0, kind: "rect".into(), ..Default::default() };
        let para = |t: &str, bold: bool| ShapePara {
            runs: vec![RichRun { text: t.into(), bold: Some(bold), ..Default::default() }],
            ..Default::default()
        };
        a.set_paras(vec![para("first", true), para("second", false)]);
        let plain = |r: u32| book::SheetShape { at: Pos::new(r, 0), width_px: 50.0, height_px: 40.0, kind: "rect".into(), ..Default::default() };
        b.sheets[0].shapes_new.extend([a, plain(5), plain(9)]);
        let mut buf = Vec::new();
        crate::xlsx::write(&b, Cursor::new(&mut buf)).unwrap();
        let foreign = as_foreign(&buf);
        let before = drawing_of(&foreign);
        let (mut book2, _) = crate::xlsx::read(Cursor::new(&foreign)).unwrap();
        assert_eq!(book2.sheets[0].shapes.len(), 3);
        // Opened and saved with no edit: the drawing is the same bytes
        let mut same = Vec::new();
        crate::xlsx::write_with(&book2, Some(Cursor::new(&foreign)), Cursor::new(&mut same)).unwrap();
        assert_eq!(drawing_of(&same), before);
        // The first shape: its second paragraph is typed over; the second moves; the third goes
        {
            let sh = &mut book2.sheets[0];
            let s0 = &mut sh.shapes[0];
            let mut p = s0.paras_or_plain();
            p[1].runs = vec![RichRun { text: "changed".into(), italic: Some(true), ..Default::default() }];
            s0.set_paras(p);
            sh.shapes[1].dx_px += 30.0;
            sh.shapes.remove(2);
        }
        let mut out = Vec::new();
        crate::xlsx::write_with(&book2, Some(Cursor::new(&foreign)), Cursor::new(&mut out)).unwrap();
        let after = drawing_of(&out);
        assert_eq!(after.matches("<xdr:twoCellAnchor").count() + after.matches("<xdr:oneCellAnchor").count(), 2, "{after}");
        // The first paragraph is the very bytes the file had
        let first = |d: &str| {
            let i = d.find("<a:p>").unwrap();
            d[i..d[i..].find("</a:p>").unwrap() + i + 6].to_string()
        };
        assert_eq!(first(&before), first(&after));
        assert!(after.contains("changed") && !after.contains("second"), "{after}");
        assert!(after.contains(r#"i="1""#));
        assert!(after.contains("<xdr:colOff>285750</xdr:colOff>"), "{after}");
        // And it reads back
        let (back, _) = crate::xlsx::read(Cursor::new(&out)).unwrap();
        assert_eq!(back.sheets[0].shapes.len(), 2);
        assert_eq!(back.sheets[0].shapes[0].text.as_deref(), Some("first\nchanged"));
    }

    /// A hand-made drawing with one shape whose text is `body`
    fn foreign_book_with(body: &str) -> Vec<u8> {
        let mut b = Book::new();
        b.sheets[0].shapes_new.push(book::SheetShape { at: Pos::new(0, 0), width_px: 200.0, height_px: 90.0, kind: "rect".into(), text: Some("x".into()), ..Default::default() });
        let mut buf = Vec::new();
        crate::xlsx::write(&b, Cursor::new(&mut buf)).unwrap();
        let buf = as_foreign(&buf);
        let dx = drawing_of(&buf);
        let a = dx.find("<xdr:txBody>").unwrap() + "<xdr:txBody>".len();
        let e = dx.find("</xdr:txBody>").unwrap();
        let head = &dx[a..e];
        let body_pr = &head[..head.find("<a:p>").unwrap()];
        let new_dx = format!("{}{}{}{}", &dx[..a], body_pr, body, &dx[e..]);
        use std::io::{Read, Write};
        let mut z = zip::ZipArchive::new(Cursor::new(&buf)).unwrap();
        let mut out = Cursor::new(Vec::new());
        let mut w = zip::ZipWriter::new(&mut out);
        for i in 0..z.len() {
            let mut f = z.by_index(i).unwrap();
            let name = f.name().to_string();
            let mut data = Vec::new();
            f.read_to_end(&mut data).unwrap();
            if name.starts_with("xl/drawings/drawing") && name.ends_with(".xml") {
                data = new_dx.clone().into_bytes();
            }
            w.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            w.write_all(&data).unwrap();
        }
        w.finish().unwrap();
        out.into_inner()
    }

    #[test]
    fn fields_and_breaks_are_kept_and_the_attributes_of_unchanged_runs_stay() {
        let body = concat!(
            r#"<a:p><a:r><a:rPr lang="en-US" sz="1100" dirty="0"/><a:t>Page </a:t></a:r>"#,
            r#"<a:fld id="{1}" type="slidenum"><a:rPr lang="en-US" sz="1100"/><a:t>7</a:t></a:fld>"#,
            r#"<a:br><a:rPr lang="en-US" sz="1100"/></a:br>"#,
            r#"<a:r><a:rPr lang="en-US" sz="1100"/><a:t>tail</a:t></a:r><a:endParaRPr lang="en-US"/></a:p>"#
        );
        let foreign = foreign_book_with(body);
        let before = drawing_of(&foreign);
        let (mut b2, _) = crate::xlsx::read(Cursor::new(&foreign)).unwrap();
        let sp = &b2.sheets[0].shapes[0];
        assert!(!sp.text_locked);
        assert_eq!(sp.text.as_deref(), Some("Page 7\u{b}tail"));
        let p = &sp.paras.as_ref().unwrap()[0];
        assert_eq!(p.fields.len(), 1);
        assert_eq!((p.fields[0].at, p.fields[0].len), (5, 1));
        // Unchanged: the same bytes
        let mut same = Vec::new();
        crate::xlsx::write_with(&b2, Some(Cursor::new(&foreign)), Cursor::new(&mut same)).unwrap();
        assert_eq!(drawing_of(&same), before);
        // Text typed at the end: the field, the break and the first run keep their bytes, the new
        // letters take the language of their neighbour
        {
            let s0 = &mut b2.sheets[0].shapes[0];
            let mut ps = s0.paras_or_plain();
            let last = ps[0].runs.last_mut().unwrap();
            last.text.push_str(" end");
            s0.set_paras(ps);
        }
        let mut out = Vec::new();
        crate::xlsx::write_with(&b2, Some(Cursor::new(&foreign)), Cursor::new(&mut out)).unwrap();
        let after = drawing_of(&out);
        for keep in [
            r#"<a:rPr lang="en-US" sz="1100" dirty="0"/><a:t>Page </a:t>"#,
            r#"<a:fld id="{1}" type="slidenum"><a:rPr lang="en-US" sz="1100"/><a:t>7</a:t></a:fld>"#,
            r#"<a:br><a:rPr lang="en-US" sz="1100"/></a:br>"#,
            r#"<a:endParaRPr lang="en-US"/>"#,
        ] {
            assert!(after.contains(keep), "{keep} is gone: {after}");
        }
        assert!(after.contains(r#"<a:r><a:rPr lang="en-US" sz="1100"/><a:t>tail</a:t></a:r><a:r><a:rPr lang="en-US" sz="1100"/><a:t> end</a:t></a:r>"#), "{after}");
        assert!(!after.contains("ja-JP"), "{after}");
        let (back, _) = crate::xlsx::read(Cursor::new(&out)).unwrap();
        assert_eq!(back.sheets[0].shapes[0].text.as_deref(), Some("Page 7\u{b}tail end"));
    }

    #[test]
    fn a_picture_of_another_program_is_moved_and_deleted_in_place() {
        let mut b = Book::new();
        let pic = |r: u32| book::SheetImage {
            file: String::new(),
            look: Default::default(),
            at: Pos::new(r, 0),
            dx_px: 0.0,
            dy_px: 0.0,
            width_px: 40.0,
            height_px: 30.0,
            data: book::image_format::BLANK_PNG.to_vec(),
            z: 0,
        };
        b.sheets[0].images_new.extend([pic(1), pic(5), pic(9)]);
        let mut buf = Vec::new();
        crate::xlsx::write(&b, Cursor::new(&mut buf)).unwrap();
        let foreign = as_foreign(&buf);
        let (mut book2, _) = crate::xlsx::read(Cursor::new(&foreign)).unwrap();
        assert_eq!(book2.sheets[0].images.len(), 3);
        book2.sheets[0].images[1].dx_px = 20.0;
        book2.sheets[0].images.remove(2);
        let mut out = Vec::new();
        crate::xlsx::write_with(&book2, Some(Cursor::new(&foreign)), Cursor::new(&mut out)).unwrap();
        let (back, _) = crate::xlsx::read(Cursor::new(&out)).unwrap();
        assert_eq!(back.sheets[0].images.len(), 2);
        assert_eq!(back.sheets[0].images[0].at, Pos::new(1, 0));
        assert!((back.sheets[0].images[1].dx_px - 20.0).abs() < 0.6, "{:?}", back.sheets[0].images[1]);
    }

    /// The anchors of a drawing as the file has them, one string each
    fn anchors_of(d: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut rest = d;
        while let Some(i) = rest.find("<xdr:twoCellAnchor").into_iter().chain(rest.find("<xdr:oneCellAnchor")).min() {
            let close = if rest[i..].starts_with("<xdr:twoCellAnchor") { "</xdr:twoCellAnchor>" } else { "</xdr:oneCellAnchor>" };
            let e = rest[i..].find(close).unwrap() + i + close.len();
            out.push(rest[i..e].to_string());
            rest = &rest[e..];
        }
        out
    }

    /// A drawing with pictures and shapes mixed: pictures deleted and moved, shapes edited,
    /// moved and deleted in one save, and saved again from that file, change exactly those
    /// anchors and no other
    #[test]
    fn pictures_and_shapes_edited_in_one_save_hit_the_right_anchors() {
        use book::RichRun;
        let mut b = Book::new();
        let pic = |r: u32| book::SheetImage {
            file: String::new(),
            look: Default::default(),
            at: Pos::new(r, 0),
            dx_px: 0.0,
            dy_px: 0.0,
            width_px: 40.0,
            height_px: 30.0,
            data: book::image_format::BLANK_PNG.to_vec(),
            z: 0,
        };
        let shp = |r: u32, t: &str| book::SheetShape {
            at: Pos::new(r, 3),
            width_px: 80.0,
            height_px: 40.0,
            kind: "rect".into(),
            text: Some(t.into()),
            ..Default::default()
        };
        b.sheets[0].images_new.extend([pic(1), pic(5), pic(9)]);
        b.sheets[0].shapes_new.extend([shp(2, "A"), shp(6, "B"), shp(10, "C"), shp(14, "D")]);
        let mut buf = Vec::new();
        crate::xlsx::write(&b, Cursor::new(&mut buf)).unwrap();
        let foreign = as_foreign(&buf);
        let before = anchors_of(&drawing_of(&foreign));
        assert_eq!(before.len(), 7);
        let (mut book2, _) = crate::xlsx::read(Cursor::new(&foreign)).unwrap();
        assert_eq!((book2.sheets[0].images.len(), book2.sheets[0].shapes.len()), (3, 4));
        // The anchor of each object as the file has it
        let text_of = |a: &str| a.contains("<a:t>");
        let pic_idx: Vec<usize> = (0..7).filter(|&i| !text_of(&before[i])).collect();
        let shape_idx: Vec<usize> = (0..7).filter(|&i| text_of(&before[i])).collect();
        {
            let sh = &mut book2.sheets[0];
            // pictures: the first goes, the second moves; shapes: A is typed over, B moves, C goes
            sh.images.remove(0);
            sh.images[0].dx_px = 20.0;
            let mut p = sh.shapes[0].paras_or_plain();
            p[0].runs = vec![RichRun { text: "A2".into(), ..Default::default() }];
            sh.shapes[0].set_paras(p);
            sh.shapes[1].dx_px += 30.0;
            sh.shapes.remove(2);
        }
        let mut out = Vec::new();
        crate::xlsx::write_with(&book2, Some(Cursor::new(&foreign)), Cursor::new(&mut out)).unwrap();
        let after = anchors_of(&drawing_of(&out));
        assert_eq!(after.len(), 5, "{after:#?}");
        let joined = |a: &str| a.split("<a:t>").skip(1).filter_map(|x| x.split("</a:t>").next()).collect::<String>();
        let find = |t: &str| after.iter().find(|a| joined(a) == t).cloned();
        assert!(find("A2").is_some() && find("A").is_none(), "{after:#?}");
        assert!(find("C").is_none(), "the deleted shape is still there");
        assert_eq!(find("D").as_deref(), Some(before[shape_idx[3]].as_str()), "D changed");
        assert_eq!(after.iter().rfind(|a| !a.contains("<a:t>")), Some(&before[pic_idx[2]]), "the last picture changed");
        let (back, _) = crate::xlsx::read(Cursor::new(&out)).unwrap();
        assert_eq!((back.sheets[0].images.len(), back.sheets[0].shapes.len()), (2, 3));
        assert_eq!(back.sheets[0].shapes[0].text.as_deref(), Some("A2"));
        assert_eq!(back.sheets[0].shapes[1].text.as_deref(), Some("B"));
        assert!((back.sheets[0].shapes[1].dx_px - 30.0).abs() < 0.6);
        assert!((back.sheets[0].images[0].dx_px - 20.0).abs() < 0.6);
        assert_eq!(back.sheets[0].images[0].at, Pos::new(5, 0));
        // The second save: from the file just written, with the book that read it and that
        // changes the last shape and moves a picture again
        let (mut book3, _) = crate::xlsx::read(Cursor::new(&out)).unwrap();
        book3.sheets[0].shapes[2].dy_px += 10.0;
        book3.sheets[0].images.remove(0);
        let mut out2 = Vec::new();
        crate::xlsx::write_with(&book3, Some(Cursor::new(&out)), Cursor::new(&mut out2)).unwrap();
        let after2 = anchors_of(&drawing_of(&out2));
        assert_eq!(after2.len(), 4);
        assert_eq!(after2.iter().rfind(|a| !a.contains("<a:t>")), Some(&before[pic_idx[2]]));
        let (back2, _) = crate::xlsx::read(Cursor::new(&out2)).unwrap();
        assert_eq!(back2.sheets[0].shapes[0].text.as_deref(), Some("A2"));
        assert_eq!(back2.sheets[0].shapes[1].text.as_deref(), Some("B"));
        assert_eq!(back2.sheets[0].shapes[2].text.as_deref(), Some("D"));
    }

    /// Save, Undo past the save, edit and save again, with the numbers of the anchors following
    /// each file written as the program does: the objects not touched stay byte for byte and the
    /// one that Undo brought back is written again
    #[test]
    fn saves_and_undo_between_them_keep_the_untouched_anchors() {
        let mut b = Book::new();
        let pic = |r: u32| book::SheetImage {
            file: String::new(),
            look: Default::default(),
            at: Pos::new(r, 0),
            dx_px: 0.0,
            dy_px: 0.0,
            width_px: 40.0,
            height_px: 30.0,
            data: book::image_format::BLANK_PNG.to_vec(),
            z: 0,
        };
        let shp = |r: u32, t: &str| book::SheetShape {
            at: Pos::new(r, 3),
            width_px: 80.0,
            height_px: 40.0,
            kind: "rect".into(),
            text: Some(t.into()),
            ..Default::default()
        };
        b.sheets[0].images_new.extend([pic(1), pic(5)]);
        b.sheets[0].shapes_new.extend([shp(2, "A"), shp(6, "B"), shp(10, "C")]);
        let mut buf = Vec::new();
        crate::xlsx::write(&b, Cursor::new(&mut buf)).unwrap();
        let file0 = as_foreign(&buf);
        let joined = |a: &str| a.split("<a:t>").skip(1).filter_map(|x| x.split("</a:t>").next()).collect::<String>();
        let a0 = anchors_of(&drawing_of(&file0));
        let (book0, _) = crate::xlsx::read(Cursor::new(&file0)).unwrap();
        // The first picture goes; saved
        let mut live = book0.clone();
        live.sheets[0].images.remove(0);
        let mut file1 = Vec::new();
        let rep = crate::xlsx::write_with_report(&live, Some(Cursor::new(&file0)), Cursor::new(&mut file1)).unwrap();
        let a1 = anchors_of(&drawing_of(&file1));
        assert_eq!(a1.len(), 4);
        // What the program does after the save: the book and the steps of Undo follow the file
        let mut undo = book0.clone();
        crate::xlsx::renumber_anchors(&mut live, &rep);
        for (_, map) in &rep.anchors {
            crate::xlsx::renumber_sheet(&mut undo.sheets[0], map);
        }
        // Undo: the picture is back (it has no anchor in the file any more)
        let mut live = undo.clone();
        assert!(live.sheets[0].images.iter().any(|i| i.z == book::DETACHED_Z));
        // Then shape B gets other text and C moves; saved from the file just written
        let mut p = live.sheets[0].shapes[1].paras_or_plain();
        p[0].runs = vec![book::RichRun { text: "B2".into(), ..Default::default() }];
        live.sheets[0].shapes[1].set_paras(p);
        live.sheets[0].shapes[2].dx_px += 25.0;
        let mut file2 = Vec::new();
        crate::xlsx::write_with(&live, Some(Cursor::new(&file1)), Cursor::new(&mut file2)).unwrap();
        let a2 = anchors_of(&drawing_of(&file2));
        assert_eq!(a2.len(), 5, "{a2:#?}");
        let by = |v: &[String], t: &str| v.iter().find(|a| joined(a) == t).cloned();
        assert_eq!(by(&a2, "A"), by(&a0, "A"), "A changed");
        assert!(by(&a2, "B2").is_some() && by(&a2, "B").is_none());
        assert!(by(&a2, "C").unwrap().contains("<xdr:colOff>238125</xdr:colOff>"));
        let pics: Vec<&String> = a2.iter().filter(|a| a.contains("<xdr:pic>")).collect();
        assert_eq!(pics.len(), 2);
        assert!(pics.iter().any(|a| **a == a0.iter().filter(|a| a.contains("<xdr:pic>")).nth(1).cloned().unwrap()), "the untouched picture changed");
        let (back, _) = crate::xlsx::read(Cursor::new(&file2)).unwrap();
        assert_eq!(back.sheets[0].images.len() + back.sheets[0].images_new.len(), 2);
    }

    #[test]
    fn the_default_layout_writes_no_attribute() {
        // **書かないことが既定を表す**(xlsx の作法)。既定で属性を書くと、
        // Excel で開いたとき「わざわざ左寄せにした」ことになる
        let mut b = Book::new();
        b.sheets[0].shapes_new.push(book::SheetShape {
            at: Pos::new(0, 0),
            width_px: 100.0,
            height_px: 50.0,
            kind: "rect".into(),
            text: Some("素".into()),
            ..Default::default()
        });
        let mut buf = Vec::new();
        crate::xlsx::write(&b, Cursor::new(&mut buf)).unwrap();
        let mut z = zip::ZipArchive::new(Cursor::new(&buf)).unwrap();
        let mut dx = String::new();
        let name = (0..z.len())
            .map(|i| z.by_index(i).unwrap().name().to_string())
            .find(|n| n.starts_with("xl/drawings/drawing") && n.ends_with(".xml"))
            .expect("drawing が無い");
        z.by_name(&name).unwrap().read_to_string(&mut dx).unwrap();
        for attr in ["anchor=", "vert=", "algn=", "strike=", "baseline=", "buChar", "buAutoNum"] {
            assert!(!dx.contains(attr), "既定なのに {attr} を書いた:\n{dx}");
        }
    }

    #[test]
    fn superscript_and_subscript_are_never_both_on() {
        // baseline は1つの属性。両方立てても書けるのは片方だけ
        use book::TextFmt;
        let mut b = Book::new();
        b.sheets[0].shapes_new.push(book::SheetShape {
            at: Pos::new(0, 0),
            width_px: 100.0,
            height_px: 50.0,
            kind: "rect".into(),
            text: Some("x".into()),
            text_fmt: TextFmt { sup: true, sub: true, ..Default::default() },
            ..Default::default()
        });
        let mut buf = Vec::new();
        crate::xlsx::write(&b, Cursor::new(&mut buf)).unwrap();
        let (back, _) = crate::xlsx::read(Cursor::new(&buf)).unwrap();
        let back = crate::xlsx::tests::as_received(back);
        let tf = &back.sheets[0].shapes[0].text_fmt;
        assert!(tf.sup != tf.sub, "上付きと下付きが両方立っている: {tf:?}");
    }


    #[test]
    fn layout_is_folded_per_shape() {
        // **1つだけの往復では出ない穴。** 読みの途中の控えを図形ごとに
        // 畳んでいないと、前の箱の揃えや箇条書きが次へ漏れる
        // (2026-08-13、6つ並べた実物の見本で見つけた)
        use book::{HAlign, TextAnchor, TextFmt};
        let mut b = Book::new();
        let mk = |row: u32, t: &str, tf: TextFmt| book::SheetShape {
            at: Pos::new(row, 0),
            width_px: 100.0,
            height_px: 50.0,
            kind: "rect".into(),
            text: Some(t.into()),
            text_fmt: tf,
            ..Default::default()
        };
        b.sheets[0].shapes_new.push(mk(0, "飾りつき", TextFmt {
            align: HAlign::Right,
            anchor: TextAnchor::Bottom,
            bullet: Some(true),
            strike: true,
            ..Default::default()
        }));
        b.sheets[0].shapes_new.push(mk(4, "素のまま", TextFmt::default()));
        let mut buf = Vec::new();
        crate::xlsx::write(&b, Cursor::new(&mut buf)).unwrap();
        let (back, _) = crate::xlsx::read(Cursor::new(&buf)).unwrap();
        let back = crate::xlsx::tests::as_received(back);
        assert_eq!(back.sheets[0].shapes.len(), 2);
        assert_eq!(
            back.sheets[0].shapes[1].text_fmt,
            TextFmt::default(),
            "前の図形の組み方が漏れている"
        );
    }


    #[test]
    fn comment_threads_authors_and_resolution_round_trip() {
        use book::{CommentEntry, CommentThread};
        let mut b = Book::new();
        let p = Pos::parse("A1").unwrap();
        b.sheets[0].set(p, Cell::input("値"));
        b.sheets[0].comments.insert(p, CommentThread {
            done: true,
            entries: vec![
                CommentEntry { who: "山田 太郎".into(), when: "2026-08-01T09:00:00Z".into(),
                               text: "元のコメント".into() },
                CommentEntry { who: "鈴木 花子".into(), when: "2026-08-02T10:00:00Z".into(),
                               text: "返信です".into() },
            ],
        });
        let mut buf = Vec::new();
        crate::xlsx::write(&b, Cursor::new(&mut buf)).unwrap();
        let (back, _) = crate::xlsx::read(Cursor::new(&buf)).unwrap();
        assert_eq!(
            back.sheets[0].comments.get(&p),
            b.sheets[0].comments.get(&p),
            "コメントの筋が往復しない"
        );
    }

    #[test]
    fn an_edited_comment_stays_consistent_with_the_legacy_copy() {
        // **これが直したかった穴。** 近代の Excel はスレッド側を見るので、
        // 古い写しだけ書き換えると、直した文が Excel に映らない
        // (2026-08-13 に実測してから直した)
        use book::CommentThread;
        let mut b = Book::new();
        let p = Pos::parse("A1").unwrap();
        b.sheets[0].comments.insert(p, CommentThread::new("元の文", "山田"));
        let mut src = Vec::new();
        crate::xlsx::write(&b, Cursor::new(&mut src)).unwrap();

        let (mut back, _) = crate::xlsx::read(Cursor::new(&src)).unwrap();
        back.sheets[0].comments.get_mut(&p).unwrap().entries[0].text = "直した文".into();
        let mut saved = Vec::new();
        crate::xlsx::write_with(&back, Some(Cursor::new(&src)), Cursor::new(&mut saved)).unwrap();

        let mut z = zip::ZipArchive::new(Cursor::new(&saved)).unwrap();
        for n in ["xl/threadedComments/threadedComment1.xml", "xl/comments1.xml"] {
            let mut s = String::new();
            z.by_name(n).unwrap().read_to_string(&mut s).unwrap();
            assert!(s.contains("直した文"), "{n} が古いまま");
            assert!(!s.contains("元の文"), "{n} に古い文が残っている");
        }
    }

    #[test]
    fn comment_authors_read_from_older_workbooks_too() {
        // 前は <authors> と authorId を捨てていたので、誰が書いたか
        // 分からなくなっていた。スレッドの部品が無い古いブックの写し
        let cs = r#"<?xml version="1.0"?><comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><authors><author>サンプル商事</author></authors><commentList><comment ref="B2" authorId="0"><text><r><t>覚書</t></r></text></comment></commentList></comments>"#;
        let got = crate::xlsx::read::parse_comments(cs);
        assert_eq!(got[0].1.entries[0].who, "サンプル商事", "著者を読み落とした");
    }

    /// The legacy copy of a thread is by the author `tc={id}` and has `xr:uid` with the id of the
    /// first entry of the thread, as Excel writes it; Euro-Office finds the thread by them, and
    /// without them it shows one flat text (replies, state and times gone).
    #[test]
    fn the_legacy_copy_of_a_thread_names_its_threaded_comment() {
        use book::{CommentEntry, CommentThread};
        let mut b = Book::new();
        let (a1, c3) = (Pos::parse("A1").unwrap(), Pos::parse("C3").unwrap());
        b.sheets[0].comments.insert(a1, CommentThread::new("one", "Taro"));
        b.sheets[0].comments.insert(c3, CommentThread {
            done: true,
            entries: vec![
                CommentEntry { who: "Taro".into(), when: "2026-08-01T09:00:00Z".into(), text: "first".into() },
                CommentEntry { who: "Hana".into(), when: "2026-08-02T10:00:00Z".into(), text: "reply".into() },
            ],
        });
        let mut buf = Vec::new();
        crate::xlsx::write(&b, Cursor::new(&mut buf)).unwrap();
        let mut z = zip::ZipArchive::new(Cursor::new(&buf)).unwrap();
        let (mut cs, mut tc) = (String::new(), String::new());
        z.by_name("xl/comments1.xml").unwrap().read_to_string(&mut cs).unwrap();
        z.by_name("xl/threadedComments/threadedComment1.xml").unwrap().read_to_string(&mut tc).unwrap();
        // The id of the first entry of each thread in the threaded part
        let heads: Vec<String> = tc.split("<threadedComment ").skip(1).filter(|t| !t.contains("parentId"))
            .map(|t| t.split("id=\"").nth(1).unwrap().split('"').next().unwrap().to_string()).collect();
        assert_eq!(heads.len(), 2);
        for id in &heads {
            assert!(cs.contains(&format!("<author>tc={id}</author>")), "no author tc={id}: {cs}");
            assert!(cs.contains(&format!("xr:uid=\"{id}\"")), "no xr:uid={id}: {cs}");
        }
        assert!(cs.contains("mc:Ignorable=\"xr\""), "{cs}");
        // The round trip keeps the thread
        let (back, _) = crate::xlsx::read(Cursor::new(&buf)).unwrap();
        assert_eq!(back.sheets[0].comments.get(&c3), b.sheets[0].comments.get(&c3));
    }


    /// The password of an allowed range (18.3.1.79) is kept by a plain save
    #[test]
    fn the_password_of_a_protected_range_survives_a_save() {
        let mut b = Book::new();
        let sh = &mut b.sheets[0];
        sh.protected = true;
        sh.protect_ranges.push(("Range 1".into(), "B2:C3".into()));
        sh.protect_range_keys.insert("Range 1".into(), vec![
            ("algorithmName".into(), "SHA-512".into()), ("hashValue".into(), "AAAA".into()),
            ("saltValue".into(), "BBBB".into()), ("spinCount".into(), "100000".into()),
        ]);
        let mut buf = Vec::new();
        crate::xlsx::write(&b, Cursor::new(&mut buf)).unwrap();
        let (back, _) = crate::xlsx::read(Cursor::new(&buf)).unwrap();
        assert_eq!(back.sheets[0].protect_range_keys, b.sheets[0].protect_range_keys);
        let mut saved = Vec::new();
        crate::xlsx::write(&back, Cursor::new(&mut saved)).unwrap();
        let mut z = zip::ZipArchive::new(Cursor::new(&saved)).unwrap();
        let mut x = String::new();
        z.by_name("xl/worksheets/sheet1.xml").unwrap().read_to_string(&mut x).unwrap();
        assert!(x.contains(r#"hashValue="AAAA""#) && x.contains(r#"saltValue="BBBB""#), "{x}");
    }

    #[test]
    fn sparkline_point_markers_round_trip() {
        use book::SparkMarks;
        let mut b = Book::new();
        for (kind, base) in [("spark", 0.0f32), ("spark-col", 1.0), ("spark-wl", 0.5)] {
            b.sheets[0].shapes_new.push(book::SheetShape {
                at: Pos::new(0, 0),
                width_px: 90.0,
                height_px: 24.0,
                kind: kind.into(),
                line: Some("1B6E3C".into()),
                points: vec![book::PathPoint::at(0.0, 0.8), book::PathPoint::at(0.33, 0.2), book::PathPoint::at(0.66, 0.6), book::PathPoint::at(1.0, 0.1)],
                base,
                spark_marks: SparkMarks { high: true, low: true, last: true, ..Default::default() },
                ..Default::default()
            });
        }
        let mut buf = Vec::new();
        crate::xlsx::write(&b, Cursor::new(&mut buf)).unwrap();
        let (back, _) = crate::xlsx::read(Cursor::new(&buf)).unwrap();
        for sp in &back.sheets[0].shapes {
            assert_eq!(
                sp.spark_marks,
                SparkMarks { high: true, low: true, last: true, ..Default::default() },
                "{} の点の印が往復しない",
                sp.kind
            );
        }
    }

    #[test]
    fn an_old_entry_without_the_flag_column_still_reads() {
        // 札は `jo:種類:底` だった。**印は後から足した欄**なので、
        // 古いブックの札を壊さずに読めなければならない
        use book::SparkMarks;
        let mut b = Book::new();
        b.sheets[0].shapes_new.push(book::SheetShape {
            at: Pos::new(0, 0),
            width_px: 90.0,
            height_px: 24.0,
            kind: "spark-col".into(),
            line: Some("1B6E3C".into()),
            points: vec![book::PathPoint::at(0.0, 0.8), book::PathPoint::at(0.5, 0.2)],
            base: 1.0,
            ..Default::default()
        });
        let mut buf = Vec::new();
        crate::xlsx::write(&b, Cursor::new(&mut buf)).unwrap();
        // 3欄目を削って古い札に戻す
        let s = String::from_utf8_lossy(&buf).to_string();
        assert!(s.contains("jo:spark-col:1.0000:") || !s.contains("jo:"), "札の形が変わった");
        let (back, _) = crate::xlsx::read(Cursor::new(&buf)).unwrap();
        let back = crate::xlsx::tests::as_received(back);
        assert_eq!(back.sheets[0].shapes[0].kind, "spark-col", "種類を読み違えた");
        assert!((back.sheets[0].shapes[0].base - 1.0).abs() < 0.01, "底を読み違えた");
        assert_eq!(back.sheets[0].shapes[0].spark_marks, SparkMarks::default());
    }


    #[test]
    fn curve_control_points_round_trip() {
        use book::PathPoint;
        let mut b = Book::new();
        b.sheets[0].shapes_new.push(book::SheetShape {
            at: Pos::new(0, 0),
            width_px: 160.0,
            height_px: 100.0,
            kind: "path".into(),
            fill: Some("DCE6F1".into()),
            line: Some("1B6E3C".into()),
            points: vec![
                PathPoint::at(0.0, 1.0),
                PathPoint { at: (0.5, 0.0), start: false, c_in: Some((0.2, 0.0)), c_out: Some((0.8, 0.0)) },
                PathPoint::at(1.0, 1.0),
            ],
            ..Default::default()
        });
        let mut buf = Vec::new();
        crate::xlsx::write(&b, Cursor::new(&mut buf)).unwrap();
        let mut z = zip::ZipArchive::new(Cursor::new(&buf)).unwrap();
        let name = (0..z.len())
            .map(|i| z.by_index(i).unwrap().name().to_string())
            .find(|n| n.starts_with("xl/drawings/drawing"))
            .unwrap();
        let mut dx = String::new();
        z.by_name(&name).unwrap().read_to_string(&mut dx).unwrap();
        assert!(dx.contains("cubicBezTo"), "曲線を書いていない:\n{dx}");

        let (back, _) = crate::xlsx::read(Cursor::new(&buf)).unwrap();
        let back = crate::xlsx::tests::as_received(back);
        let got = &back.sheets[0].shapes[0].points;
        assert_eq!(got.len(), 3, "点の数が変わった: {got:?}");
        let near = |a: (f32, f32), b: (f32, f32)| {
            (a.0 - b.0).abs() < 0.002 && (a.1 - b.1).abs() < 0.002
        };
        assert!(near(got[1].at, (0.5, 0.0)), "頂点が動いた: {:?}", got[1]);
        assert!(
            got[1].c_in.is_some_and(|c| near(c, (0.2, 0.0))),
            "入りの制御点が往復しない: {:?}",
            got[1]
        );
        assert!(
            got[1].c_out.is_some_and(|c| near(c, (0.8, 0.0))),
            "出の制御点が往復しない: {:?}",
            got[1]
        );
    }

    #[test]
    fn a_polyline_without_control_points_stays_straight() {
        // **スパークラインやペンの線を曲線にしない。** 制御点が無いなら
        // lnTo のまま — 曲線で書くと Excel 側の見た目がわずかに変わる
        use book::PathPoint;
        let mut b = Book::new();
        b.sheets[0].shapes_new.push(book::SheetShape {
            at: Pos::new(0, 0),
            width_px: 90.0,
            height_px: 24.0,
            kind: "spark".into(),
            line: Some("1B6E3C".into()),
            points: vec![PathPoint::at(0.0, 0.8), PathPoint::at(0.5, 0.2), PathPoint::at(1.0, 0.5)],
            ..Default::default()
        });
        let mut buf = Vec::new();
        crate::xlsx::write(&b, Cursor::new(&mut buf)).unwrap();
        let mut z = zip::ZipArchive::new(Cursor::new(&buf)).unwrap();
        let name = (0..z.len())
            .map(|i| z.by_index(i).unwrap().name().to_string())
            .find(|n| n.starts_with("xl/drawings/drawing"))
            .unwrap();
        let mut dx = String::new();
        z.by_name(&name).unwrap().read_to_string(&mut dx).unwrap();
        assert!(!dx.contains("cubicBezTo"), "直線を曲線で書いた:\n{dx}");
        assert!(dx.contains("lnTo"), "直線を書いていない");
    }


    #[test]
    fn the_scope_of_a_name_round_trips() {
        // **重なっていなくてもシート限定にできる。** 前は「同じ名前が
        // 2枚にあるか」から当てていたので、これが作れなかった
        use book::DefinedName;
        let mut b = Book::new();
        b.sheets.push(book::Sheet::new("2枚目"));
        b.sheets[0].names.push(DefinedName { name: "限定".into(), range: "A1".into(), scoped: true });
        b.sheets[0].names.push(DefinedName { name: "全体".into(), range: "B2".into(), scoped: false });
        let mut buf = Vec::new();
        crate::xlsx::write(&b, Cursor::new(&mut buf)).unwrap();
        let (back, _) = crate::xlsx::read(Cursor::new(&buf)).unwrap();
        let g = |n: &str| back.sheets[0].names.iter().find(|d| d.name == n).cloned();
        assert!(g("限定").is_some_and(|d| d.scoped), "シート限定が往復しない");
        assert!(g("全体").is_some_and(|d| !d.scoped), "ブック全体がシート限定に落ちた");
    }

    #[test]
    fn an_overlapping_workbook_wide_name_is_narrowed_on_export() {
        // ブック全体の名前が2つあると Excel は開けない。**印が無くても防ぐ**
        use book::DefinedName;
        let mut b = Book::new();
        b.sheets.push(book::Sheet::new("2枚目"));
        b.sheets[0].names.push(DefinedName::new("売上", "A1"));
        b.sheets[1].names.push(DefinedName::new("売上", "B2"));
        let mut buf = Vec::new();
        crate::xlsx::write(&b, Cursor::new(&mut buf)).unwrap();
        let mut z = zip::ZipArchive::new(Cursor::new(&buf)).unwrap();
        let mut wb = String::new();
        z.by_name("xl/workbook.xml").unwrap().read_to_string(&mut wb).unwrap();
        assert_eq!(wb.matches("localSheetId").count(), 2, "重なりを限定していない: {wb}");
    }

    #[test]
    fn the_old_calculation_chain_is_not_carried_over() {
        // calcChain が古いままだと Excel が誤った順で開くことがある
        let src = xlsx_with_parts();
        let mut with_chain = Vec::new();
        {
            let mut z = zip::ZipArchive::new(Cursor::new(&src)).unwrap();
            let mut out = zip::ZipWriter::new(Cursor::new(&mut with_chain));
            let o: zip::write::FileOptions<'_, ()> = Default::default();
            for i in 0..z.len() {
                let mut f = z.by_index(i).unwrap();
                let name = f.name().to_string();
                let mut buf = Vec::new();
                f.read_to_end(&mut buf).unwrap();
                out.start_file(name, o).unwrap();
                out.write_all(&buf).unwrap();
            }
            out.start_file("xl/calcChain.xml", o).unwrap();
            out.write_all(b"<calcChain/>").unwrap();
            out.finish().unwrap();
        }
        let (book, _) = crate::xlsx::read(Cursor::new(&with_chain)).unwrap();
        let mut out = Vec::new();
        crate::xlsx::write_with(&book, Some(Cursor::new(&with_chain)), Cursor::new(&mut out)).unwrap();
        let z = zip::ZipArchive::new(Cursor::new(&out)).unwrap();
        let names: Vec<String> = z.file_names().map(String::from).collect();
        assert!(!names.iter().any(|n| n == "xl/calcChain.xml"), "古い計算順を持ち越した");
    }
}

#[cfg(test)]
mod name_roundtrip_tests {
    use super::*;
    use book::Cell;
    use book::calc::recalc;

    #[test]
    fn defined_names_round_trip_and_work_in_formulas() {
        let mut b = Book::new();
        b.sheets[0].set(Pos::parse("A1").unwrap(), Cell::input("100"));
        b.sheets[0].set(Pos::parse("B1").unwrap(), Cell::input("=単価*2"));
        b.sheets[0].names.push(book::DefinedName::new("単価", "A1"));
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("書けない");
        buf.set_position(0);
        let (mut back, _) = read(buf).expect("読めない");
        assert_eq!(back.sheets[0].names, vec![book::DefinedName::new("単価", "A1")],
            "名前が往復しない");
        recalc(&mut back.sheets[0]);
        assert_eq!(back.sheets[0].value(Pos::parse("B1").unwrap()), Value::Number(200.0));
    }

    #[test]
    fn a_real_files_print_area_is_not_broken() {
        let src = "/mnt/sdb/home/dev/ドキュメント/機構/yoryou-yoshiki/実施要領様式7_提案見積書.xlsx";
        let Ok(bytes) = std::fs::read(src) else { return };
        let (book, _) = read(Cursor::new(&bytes)).expect("読めない");
        let mut out = Cursor::new(Vec::new());
        write_with(&book, Some(Cursor::new(&bytes)), &mut out).expect("書けない");
        out.set_position(0);
        let mut z = zip::ZipArchive::new(out).expect("zipでない");
        let mut s = String::new();
        use std::io::Read as _;
        z.by_name("xl/workbook.xml").expect("workbookが無い")
            .read_to_string(&mut s).unwrap();
        assert!(s.contains("_xlnm.Print_Area"),
            "印刷範囲(Print_Area)が保存で消えた");
    }
}

#[cfg(test)]
mod link_comment_tests {
    use super::*;
    use book::Cell;

    fn roundtrip(b: &Book) -> Book {
        let mut buf = Cursor::new(Vec::new());
        write(b, &mut buf).expect("書けない");
        buf.set_position(0);
        read(buf).expect("読めない").0
    }

    #[test]
    fn hyperlinks_round_trip() {
        let mut b = Book::new();
        let p = Pos::parse("B2").unwrap();
        b.sheets[0].set(p, Cell::input("会社サイト"));
        b.sheets[0].links.insert(p, "https://example.co.jp/".into());
        let back = roundtrip(&b);
        assert_eq!(back.sheets[0].links.get(&p).map(|s| s.as_str()),
            Some("https://example.co.jp/"), "リンクが往復しない");
    }

    #[test]
    fn an_internal_link_round_trips_through_location() {
        let mut b = Book::new();
        b.sheets.push(book::Sheet::new("集計"));
        let p = Pos::parse("B2").unwrap();
        b.sheets[0].set(p, Cell::input("集計へ"));
        b.sheets[0].links.insert(p, "#集計!B5".into());
        let back = roundtrip(&b);
        assert_eq!(back.sheets[0].links.get(&p).map(|s| s.as_str()),
            Some("#集計!B5"), "帳面の中へのリンクが往復しない");
    }

    #[test]
    fn data_bars_color_scales_and_icon_sets_round_trip() {
        use book::{CondKind, CondRule};
        let mut b = Book::new();
        for (i, v) in ["10", "20", "30"].iter().enumerate() {
            b.sheets[0].set(Pos::new(i as u32, 0), Cell::input(v));
        }
        let range = (Pos::new(0, 0), Pos::new(2, 0));
        b.sheets[0].cond.push(CondRule {
            range, kind: CondKind::Bar("638EC6".into()), look: Default::default() });
        b.sheets[0].cond.push(CondRule {
            range,
            kind: CondKind::Scale("F8696B".into(), Some("FFEB84".into()), "63BE7B".into()),
            look: Default::default() });
        b.sheets[0].cond.push(CondRule {
            range, kind: CondKind::Icons("3Arrows".into()), look: Default::default() });
        let back = roundtrip(&b);
        let cond = &back.sheets[0].cond;
        assert_eq!(cond.len(), 3, "本数が違う: {cond:?}");
        assert_eq!(cond[0].kind, CondKind::Bar("638EC6".into()), "バーが往復しない");
        assert_eq!(
            cond[1].kind,
            CondKind::Scale("F8696B".into(), Some("FFEB84".into()), "63BE7B".into()),
            "スケールが往復しない(FF の剥がし過ぎに注意)"
        );
        assert_eq!(cond[2].kind, CondKind::Icons("3Arrows".into()), "アイコンが往復しない");
    }

    #[test]
    fn the_thresholds_of_an_icon_set_are_kept_as_the_file_has_them() {
        use book::{CondKind, CondRule, CondVo, CondVoKind as K};
        let mut b = Book::new();
        for (i, v) in ["10", "20", "30", "100"].iter().enumerate() {
            b.sheets[0].set(Pos::new(i as u32, 0), Cell::input(v));
        }
        let range = (Pos::new(0, 0), Pos::new(3, 0));
        // Numbers, one point that needs a greater value (gte="0"), and a formula
        let mut second = CondVo::new(K::Num, "50");
        second.gte = false;
        let custom = CondKind::Icons("4TrafficLights".into()).with_vos(vec![
            CondVo::new(K::Percent, "0"), CondVo::new(K::Num, "25"), second, CondVo::new(K::Formula, "$B$1"),
        ]);
        let five = CondKind::Icons("5Rating".into())
            .with_vos(vec![
                CondVo::new(K::Percent, "0"), CondVo::new(K::Percentile, "10"), CondVo::new(K::Percentile, "30"),
                CondVo::new(K::Percentile, "70"), CondVo::new(K::Percentile, "90"),
            ]);
        let plain3 = CondKind::Icons("3Arrows".into());
        for k in [&custom, &five, &plain3] {
            b.sheets[0].cond.push(CondRule { range, kind: k.clone(), look: Default::default() });
        }
        assert!(matches!(custom, CondKind::Graded(..)) && matches!(five, CondKind::Graded(..)));
        assert!(matches!(plain3, CondKind::Icons(_)));
        let back = roundtrip(&b);
        let cond = &back.sheets[0].cond;
        assert_eq!(cond.len(), 3);
        assert_eq!(cond[0].kind, custom, "the thresholds are lost");
        assert_eq!(cond[1].kind, five);
        assert_eq!(cond[2].kind, plain3, "the usual thresholds stay a plain icon set");
        // Writing again changes nothing
        let again = roundtrip(&back);
        assert_eq!(again.sheets[0].cond.iter().map(|r| r.kind.clone()).collect::<Vec<_>>(),
            cond.iter().map(|r| r.kind.clone()).collect::<Vec<_>>());
    }

    #[test]
    fn an_icon_set_written_by_excel_with_the_usual_points_is_plain() {
        // Excel writes 0, 33 and 67 per cent for three icons
        assert_eq!(
            book::CondKind::Icons("3Arrows".into()).default_vos().iter().map(|v| v.val.clone()).collect::<Vec<_>>(),
            vec!["0", "33", "67"]
        );
        assert_eq!(
            book::CondKind::Icons("5Rating".into()).default_vos().iter().map(|v| v.val.clone()).collect::<Vec<_>>(),
            vec!["0", "20", "40", "60", "80"]
        );
    }

    #[test]
    fn the_points_of_a_bar_and_a_scale_round_trip() {
        use book::{CondKind, CondRule, CondVo, CondVoKind as K};
        let mut b = Book::new();
        for (i, v) in ["10", "20", "30", "100"].iter().enumerate() {
            b.sheets[0].set(Pos::new(i as u32, 0), Cell::input(v));
        }
        let range = (Pos::new(0, 0), Pos::new(3, 0));
        let bar = CondKind::Bar("638EC6".into())
            .with_vos(vec![CondVo::new(K::Num, "0"), CondVo::new(K::Percent, "80")]);
        let scale = CondKind::Scale("F8696B".into(), Some("FFEB84".into()), "63BE7B".into())
            .with_vos(vec![CondVo::new(K::Percentile, "10"), CondVo::new(K::Num, "25"), CondVo::new(K::Formula, "$B$1")]);
        assert!(matches!(bar, CondKind::Graded(..)));
        b.sheets[0].cond.push(CondRule { range, kind: bar.clone(), look: Default::default() });
        b.sheets[0].cond.push(CondRule { range, kind: scale.clone(), look: Default::default() });
        let back = roundtrip(&b);
        let cond = &back.sheets[0].cond;
        assert_eq!(cond.len(), 2);
        assert_eq!(cond[0].kind, bar, "the points of the bar are lost");
        assert_eq!(cond[1].kind, scale, "the points of the scale are lost");
    }

    #[test]
    fn the_options_of_a_bar_and_an_icon_set_round_trip() {
        use book::{BarExt, CondKind, CondLook, CondOpts, CondRule};
        let mut b = Book::new();
        for (i, v) in ["-10", "20", "30", "100"].iter().enumerate() {
            b.sheets[0].set(Pos::new(i as u32, 0), Cell::input(v));
        }
        let range = (Pos::new(0, 0), Pos::new(3, 0));
        let icons = CondLook { opts: CondOpts { hide_value: true, reverse: true, not_percent: true, ..Default::default() }, ..Default::default() };
        let short = CondLook { opts: CondOpts { min_len: Some(5), max_len: Some(80), hide_value: true, ..Default::default() }, ..Default::default() };
        let ext = BarExt {
            solid: true,
            border: true,
            border_color: Some("0070C0".into()),
            neg_fill: Some("FF0000".into()),
            neg_border_color: Some("C00000".into()),
            neg_same_fill: false,
            neg_border_own: true,
            axis: Some("middle".into()),
            axis_color: Some("404040".into()),
            direction: Some("rightToLeft".into()),
        };
        let full = CondLook { opts: CondOpts { min_len: Some(0), max_len: Some(100), bar: Some(Box::new(ext)), ..Default::default() }, ..Default::default() };
        for (k, look) in [
            (CondKind::Icons("3Arrows".into()), icons.clone()),
            (CondKind::Bar("638EC6".into()), short.clone()),
            (CondKind::Bar("63BE7B".into()), full.clone()),
            (CondKind::Bar("FF0000".into()), CondLook::default()),
        ] {
            b.sheets[0].cond.push(CondRule { range, kind: k, look });
        }
        let mut buf = Vec::new();
        crate::xlsx::write(&b, std::io::Cursor::new(&mut buf)).unwrap();
        // The extension is written once, for the bar that has one
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(&buf)).unwrap();
        let mut xml = String::new();
        std::io::Read::read_to_string(&mut z.by_name("xl/worksheets/sheet1.xml").unwrap(), &mut xml).unwrap();
        assert_eq!(xml.matches("<x14:cfRule ").count(), 1, "{xml}");
        assert!(xml.contains(r#"showValue="0""#) && xml.contains(r#"reverse="1""#) && xml.contains(r#"percent="0""#));
        let back = crate::xlsx::read(std::io::Cursor::new(&buf)).unwrap().0;
        let cond = &back.sheets[0].cond;
        assert_eq!(cond.len(), 4);
        assert_eq!(cond[0].look.opts, icons.opts, "the options of the icon set are lost");
        assert_eq!(cond[1].look.opts, short.opts, "the lengths of the bar are lost");
        assert_eq!(cond[2].look.opts, full.opts, "the extension of the bar is lost");
        assert_eq!(cond[3].look.opts, CondOpts::default());
    }

    #[test]
    fn a_rule_that_only_the_extension_has_is_kept_as_written() {
        // A rule of the Excel 2010 extension that no rule of the sheet names: it is kept as written
        let mut b = Book::new();
        b.sheets[0].set(Pos::new(0, 0), Cell::input("1"));
        let mut buf = Vec::new();
        crate::xlsx::write(&b, std::io::Cursor::new(&mut buf)).unwrap();
        let src = std::io::Cursor::new(&buf);
        let mut z = zip::ZipArchive::new(src).unwrap();
        let mut out = Vec::new();
        {
            let mut w = zip::ZipWriter::new(std::io::Cursor::new(&mut out));
            for i in 0..z.len() {
                let mut f = z.by_index(i).unwrap();
                let name = f.name().to_string();
                let mut data = Vec::new();
                std::io::Read::read_to_end(&mut f, &mut data).unwrap();
                if name == "xl/worksheets/sheet1.xml" {
                    let s = String::from_utf8(data).unwrap().replace(
                        "</worksheet>",
                        r#"<extLst><ext uri="{78C0D931-6437-407d-A8EE-F0AAD7539E65}" xmlns:x14="http://schemas.microsoft.com/office/spreadsheetml/2009/9/main" xmlns:xm="http://schemas.microsoft.com/office/excel/2006/main"><x14:conditionalFormattings><x14:conditionalFormatting><x14:cfRule type="dataBar" priority="1" id="{11111111-1111-4111-8111-111111111111}"><x14:dataBar><x14:cfvo type="autoMin"/><x14:cfvo type="autoMax"/><x14:fillColor rgb="FF638EC6"/></x14:dataBar></x14:cfRule><xm:sqref>A1</xm:sqref></x14:conditionalFormatting></x14:conditionalFormattings></ext></extLst></worksheet>"#,
                    );
                    data = s.into_bytes();
                }
                w.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
                std::io::Write::write_all(&mut w, &data).unwrap();
            }
            w.finish().unwrap();
        }
        let (b, rep) = crate::xlsx::read(std::io::Cursor::new(&out)).unwrap();
        let b = crate::xlsx::tests::as_received(b);
        assert!(!rep.unsupported.iter().any(|(n, _)| n.contains("拡張部分の規則")), "{:?}", rep.unsupported);
        assert_eq!(b.sheets[0].cond_x14_raw.len(), 1);
        assert_eq!(b.sheets[0].cond_x14_raw[0].0, None);
    }

    #[test]
    fn a_column_sparkline_round_trips_as_a_column() {
        let mut b = Book::new();
        b.sheets[0].shapes_new.push(book::SheetShape {
            at: Pos::parse("C2").unwrap(),
            width_px: 90.0,
            height_px: 22.0,
            kind: "spark-col".into(),
            line: Some("1B6E3C".into()),
            points: vec![book::PathPoint::at(0.17, 0.0), book::PathPoint::at(0.5, 0.9), book::PathPoint::at(0.83, 0.25)],
            base: 0.75,
            ..Default::default()
        });
        let back = crate::xlsx::tests::as_received(roundtrip(&b));
        let sp = back.sheets[0]
            .shapes
            .iter()
            .find(|s| s.kind == "spark-col")
            .expect("棒が折れ線に化けた(jo: の札が読めていない)");
        assert!((sp.base - 0.75).abs() < 1e-3, "底が違う: {}", sp.base);
        assert_eq!(sp.points.len(), 3, "棒の本数が違う: {:?}", sp.points);
        assert!((sp.points[1].at.0 - 0.5).abs() < 0.02, "中心が違う: {:?}", sp.points[1]);
        assert!((sp.points[1].at.1 - 0.9).abs() < 0.02, "先端が違う: {:?}", sp.points[1]);
    }

    #[test]
    fn comments_round_trip() {
        let mut b = Book::new();
        let p = Pos::parse("C3").unwrap();
        b.sheets[0].set(p, Cell::input("単価"));
        b.sheets[0].comments.insert(p, "去年の実績から仮置き。要確認".into());
        let back = roundtrip(&b);
        assert_eq!(back.sheets[0].comments.get(&p).map(|s| s.text()),
            Some("去年の実績から仮置き。要確認"), "コメントが往復しない");
    }

    #[test]
    fn adding_a_comment_to_a_real_file_creates_the_parts() {
        let src = "/mnt/sdb/home/dev/ドキュメント/機構/yoryou-yoshiki/実施要領様式7_提案見積書.xlsx";
        let Ok(bytes) = std::fs::read(src) else { return };
        let (mut book, _) = read(Cursor::new(&bytes)).expect("読めない");
        let p = Pos::parse("A30").unwrap();
        book.sheets[0].comments.insert(p, "ここに社名を書く".into());
        book.sheets[0].links.insert(p, "https://example.co.jp/".into());
        let mut out = Cursor::new(Vec::new());
        write_with(&book, Some(Cursor::new(&bytes)), &mut out).expect("書けない");
        out.set_position(0);
        // 読み直せて中身が残る
        let (back, _) = read(Cursor::new(out.get_ref().clone())).expect("読み直せない");
        assert_eq!(back.sheets[0].comments.get(&p).map(|s| s.text()),
            Some("ここに社名を書く"));
        assert!(back.sheets[0].links.contains_key(&p), "実物でリンクが消えた");
        // 部品の宣言も揃っている
        let mut z = zip::ZipArchive::new(out).unwrap();
        let mut ct = String::new();
        use std::io::Read as _;
        z.by_name("[Content_Types].xml").unwrap().read_to_string(&mut ct).unwrap();
        assert!(ct.contains("/xl/comments1.xml"), "コメントの宣言が無い");
        assert!(ct.contains("Extension=\"vml\""), "VML の宣言が無い");
    }
}

#[cfg(test)]
mod cond_tests {
    use super::*;
    use book::{Cell, CondAux, CondKind, CondLook, CondOp, CondRule};

    /// **dxf は色と塗りだけではない。** 太字・斜体・下線・取り消し線も
    /// 持てる。前は読んでおらず、Excel で「赤字・太字」にした規則が
    /// **規則は残ったまま太字と文字色だけ落ちて**開いていた
    /// (2026-08-10 pyoffice セッションの報告)
    #[test]
    fn reads_decorations() {
        let look = |body: &str| {
            super::parse_dxfs(&format!(
                r#"<styleSheet><dxfs count="1"><dxf>{body}</dxf></dxfs></styleSheet>"#
            ), &[])
            .first()
            .cloned()
            .unwrap_or_default()
        };
        // The shape the tests on the other side use (the template in
        // xlsx-sidecar.test.ts)
        let lk = look(
            r#"<font><b/><color rgb="FF9C0006"/></font><fill><patternFill><bgColor rgb="FFFFC7CE"/></patternFill></fill>"#,
        );
        assert_eq!(lk.bold, Some(true), "太字が落ちている");
        assert_eq!(lk.color.as_deref(), Some("9C0006"), "文字色が落ちている");
        assert_eq!(lk.fill.as_deref(), Some("FFC7CE"));

        let lk = look(r#"<font><b/><i/><u/><strike/></font>"#);
        assert_eq!(
            (lk.bold, lk.italic, lk.underline, lk.strike),
            (Some(true), Some(true), Some(true), Some(true)),
            "4つとも読めていない"
        );

        // **三択を潰さない。** 書いていない=触らない、val="0"=外す
        let lk = look(r#"<font><b val="0"/><u val="none"/></font>"#);
        assert_eq!(lk.bold, Some(false), "val=0 は「外す」");
        assert_eq!(lk.underline, Some(false), "u val=none は「外す」");
        assert_eq!(lk.italic, None, "書いていない飾りまで決めている");
        assert_eq!(look("").bold, None, "font が無いのに太字を決めている");
    }

    /// Excel writes the colours a person picks as theme colours, or as numbers of the old palette
    #[test]
    fn theme_and_numbered_colours_of_a_rule_are_read_and_written() {
        let theme: Vec<String> = book::theme::OFFICE.iter().map(|s| s.to_string()).collect();
        let look = |body: &str| super::parse_dxfs(&format!("<styleSheet><dxfs><dxf>{body}</dxf></dxfs></styleSheet>"), &theme).remove(0);
        let mut a = look(r#"<font><color theme="4" tint="-0.25"/></font><fill><patternFill><fgColor theme="1"/><bgColor theme="9"/></patternFill></fill>"#);
        assert_eq!(a.color.as_deref(), Some(book::theme::resolve(&theme, 4, -0.25).as_str()));
        assert_eq!((a.fill.as_deref(), a.fill_theme), (Some(theme[9].as_str()), Some((9, 0))));
        let b = look(r#"<font><color auto="1"/></font><fill><patternFill patternType="solid"><fgColor indexed="22"/><bgColor indexed="65"/></patternFill></fill>"#);
        assert_eq!((b.color, b.fill.as_deref()), (None, Some("C0C0C0")));
        // An empty `dxf` and an empty `font` move nothing
        let all = super::parse_dxfs(
            r#"<styleSheet><dxfs><dxf/><dxf><font/><border><left><color rgb="FF00FF00"/></left></border></dxf><dxf><font><i/></font></dxf></dxfs></styleSheet>"#,
            &theme,
        );
        assert_eq!((all.len(), all[1].color.as_deref(), all[2].italic), (3, None, Some(true)));

        let mut bk = Book::new();
        bk.theme = theme.clone();
        a.bold = Some(true);
        bk.sheets[0].cond.push(CondRule { range: (Pos::new(0, 0), Pos::new(1, 0)), kind: CondKind::Dup(false), look: a.clone() });
        let mut buf = Cursor::new(Vec::new());
        write(&bk, &mut buf).unwrap();
        let mut xml = String::new();
        zip::ZipArchive::new(&mut buf).unwrap().by_name("xl/styles.xml").unwrap().read_to_string(&mut xml).unwrap();
        assert!(xml.contains(r#"<color theme="4" tint="-0.25"/>"#) && xml.contains(r#"<bgColor theme="9"/>"#), "{xml}");
        // The look follows a change of the theme
        let mut other = theme;
        other[9] = "123456".into();
        assert_eq!(book::theme::follow_look(&mut a, &other), 1);
        assert_eq!(a.fill.as_deref(), Some("123456"));
    }

    /// 飾りが保存で消えないこと。**読めたのに書かないと、開いて保存した
    /// だけで帳票が痩せる**
    #[test]
    fn decorations_round_trip() {
        let mut b = Book::new();
        b.sheets[0].set(Pos::parse("A1").unwrap(), Cell::input("-5"));
        b.sheets[0].cond.push(CondRule {
            range: (Pos::parse("A1").unwrap(), Pos::parse("A9").unwrap()),
            kind: CondKind::Cmp(CondOp::Lt, 0.0),
            look: CondLook {
                color: Some("9C0006".into()),
                fill: Some("FFC7CE".into()),
                bold: Some(true),
                italic: Some(true),
                underline: Some(false),
                strike: None,
                ..Default::default()
            },
        });
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("書けない");
        buf.set_position(0);
        let r = read(buf).expect("読めない").0;
        let lk = &r.sheets[0].cond[0].look;
        assert_eq!(lk.color.as_deref(), Some("9C0006"), "文字色が往復しない");
        assert_eq!(lk.fill.as_deref(), Some("FFC7CE"), "塗りが往復しない");
        assert_eq!(lk.bold, Some(true), "太字が往復しない");
        assert_eq!(lk.italic, Some(true), "斜体が往復しない");
        assert_eq!(lk.underline, Some(false), "「下線を外す」が往復しない");
        assert_eq!(lk.strike, None, "触らないはずの取り消し線が決まっている");
    }

    #[test]
    fn fill_reads_from_either_fg_color_or_bg_color() {
        // 書き手ごとに置き場所が違う。片方しか見ないと、条件付き書式の
        // 色が**黙って消える**(規則は残るので気付きにくい)
        let dxf = |body: &str| {
            super::parse_dxfs(&format!(
                r#"<styleSheet><dxfs count="1"><dxf>{body}</dxf></dxfs></styleSheet>"#
            ), &[])
            .first()
            .cloned()
            .map(|lk| lk.fill)
            .unwrap_or_default()
        };
        assert_eq!(
            dxf(r#"<fill><patternFill><bgColor rgb="FFDDEBF7"/></patternFill></fill>"#),
            Some("DDEBF7".into()),
            "LibreOffice の書き方(bgColor)が読めない"
        );
        assert_eq!(
            dxf(r#"<fill><patternFill patternType="solid"><fgColor rgb="00DDEBF7"/></patternFill></fill>"#),
            Some("DDEBF7".into()),
            "openpyxl の書き方(solid + fgColor)が読めない"
        );
        // 両方あるとき: rgb を持っている bgColor が勝つ
        assert_eq!(
            dxf(r#"<fill><patternFill patternType="solid"><fgColor indexed="64"/><bgColor rgb="FFFFC7CE"/></patternFill></fill>"#),
            Some("FFC7CE".into()),
            "Excel の書き方(indexed の fgColor + bgColor)が読めない"
        );
    }

    fn roundtrip(b: &Book) -> Book {
        let mut buf = Cursor::new(Vec::new());
        write(b, &mut buf).expect("書けない");
        buf.set_position(0);
        read(buf).expect("読めない").0
    }

    #[test]
    fn conditional_formatting_round_trips() {
        let mut b = Book::new();
        b.sheets[0].set(Pos::parse("A1").unwrap(), Cell::input("-5"));
        b.sheets[0].cond.push(CondRule {
            range: (Pos::parse("A1").unwrap(), Pos::parse("A9").unwrap()),
            kind: CondKind::Cmp(CondOp::Lt, 0.0),
            look: CondLook {
                color: Some("C00000".into()),
                ..Default::default()
            },
        });
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("書けない");
        buf.set_position(0);
        let (back, _) = read(buf).expect("読めない");
        let r = &back.sheets[0].cond;
        assert_eq!(r.len(), 1, "規則が往復しない");
        assert_eq!(r[0].kind, CondKind::Cmp(CondOp::Lt, 0.0));
        assert_eq!(r[0].look.color.as_deref(), Some("C00000"), "見た目(dxf)が往復しない");
        // 効き方
        let aux = CondAux::default();
        assert!(r[0].hits(Pos::parse("A1").unwrap(), &Value::Number(-5.0), &aux));
        assert!(!r[0].hits(Pos::parse("A1").unwrap(), &Value::Number(5.0), &aux));
        assert!(
            !r[0].hits(Pos::parse("B1").unwrap(), &Value::Number(-5.0), &aux),
            "範囲の外に効いた"
        );
    }

    #[test]
    fn a_banding_rule_given_by_formula_round_trips_and_works() {
        // 実物の帳票でいちばん多い条件付き書式。読めないでは済まない
        let mut b = Book::new();
        for i in 0..10u32 {
            b.sheets[0].set(Pos::new(i, 0), Cell::input(&format!("{}", i + 1)));
        }
        b.sheets[0].cond.push(CondRule {
            range: (Pos::parse("A1").unwrap(), Pos::parse("B10").unwrap()),
            kind: CondKind::Formula("MOD(ROW(),2)=0".into()),
            look: CondLook {
                fill: Some("DDEBF7".into()),
                ..Default::default()
            },
        });
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("書けない");
        buf.set_position(0);
        let (back, rep) = read(buf).expect("読めない");
        assert!(
            rep.unsupported.is_empty(),
            "読めたのに報告が出た: {:?}",
            rep.unsupported
        );
        let r = &back.sheets[0].cond;
        assert_eq!(r.len(), 1, "規則が往復しない: {r:?}");
        assert_eq!(
            r[0].kind,
            CondKind::Formula("MOD(ROW(),2)=0".into()),
            "式の原文が往復しない"
        );
        assert_eq!(r[0].look.fill.as_deref(), Some("DDEBF7"), "見た目(dxf)が往復しない");
        // 効き方 — ROW() は1から数えるので、偶数行(A2/A4…)が当たる
        let sh = &back.sheets[0];
        let aux = r[0].aux(sh);
        for (a1, want) in [("A1", false), ("A2", true), ("A3", false), ("B4", true)] {
            let p = Pos::parse(a1).unwrap();
            assert_eq!(r[0].hits(p, &sh.value(p), &aux), want, "{a1} の縞が違う");
        }
        assert!(
            !r[0].hits(Pos::parse("C2").unwrap(), &sh.value(Pos::parse("C2").unwrap()), &aux),
            "範囲の外に効いた"
        );
    }

    /// A `cellIs` rule whose operand is a text or a reference (ECMA-376 18.3.1.10, 18.3.1.43)
    #[test]
    fn a_cell_value_rule_with_a_formula_operand_round_trips() {
        let mut b = Book::new();
        let sh = &mut b.sheets[0];
        let at = |a: &str| Pos::parse(a).unwrap();
        for (a, v) in [("A1", "✔"), ("A2", "✖"), ("B1", "3"), ("B2", "9"), ("C1", "5")] {
            sh.set(at(a), Cell::input(v));
        }
        let look = CondLook { bold: Some(true), ..Default::default() };
        sh.cond.push(CondRule { range: (at("A1"), at("A2")), kind: CondKind::Cell(CondOp::Eq, "\"✔\"".into()), look: look.clone() });
        sh.cond.push(CondRule { range: (at("B1"), at("B2")), kind: CondKind::Cell(CondOp::Le, "$C$1".into()), look });
        let back = roundtrip(&b);
        let sh = &back.sheets[0];
        let kinds: Vec<_> = sh.cond.iter().map(|r| r.kind.clone()).collect();
        assert_eq!(kinds, b.sheets[0].cond.iter().map(|r| r.kind.clone()).collect::<Vec<_>>());
        for (rule, a1, want) in [(0, "A1", true), (0, "A2", false), (1, "B1", true), (1, "B2", false)] {
            let r = &sh.cond[rule];
            let p = at(a1);
            assert_eq!(r.hits(p, &sh.value(p), &r.aux(sh)), want, "{a1}");
        }
    }

    #[test]
    fn a_formula_rule_shifts_relative_references_from_the_top_left() {
        // **ここが静かに狂う所。** 式は範囲の左上のことを書いたものとして
        // 貯まっているので、他のセルではずらして解かないと1行ずれる
        let mut b = Book::new();
        let sh = &mut b.sheets[0];
        sh.set(Pos::parse("C2").unwrap(), Cell::input("あ"));
        sh.set(Pos::parse("C3").unwrap(), Cell::input("ああああ"));
        sh.set(Pos::parse("C4").unwrap(), Cell::input("いい"));
        // $ で列を固定した、行まるごとの色分け(実物でよく使う形)
        sh.set(Pos::parse("A2").unwrap(), Cell::input("済"));
        sh.set(Pos::parse("A3").unwrap(), Cell::input("未"));
        sh.cond.push(CondRule {
            range: (Pos::parse("C2").unwrap(), Pos::parse("C4").unwrap()),
            kind: CondKind::Formula("LEN(C2)>3".into()),
            look: CondLook {
                color: Some("C00000".into()),
                ..Default::default()
            },
        });
        sh.cond.push(CondRule {
            range: (Pos::parse("B2").unwrap(), Pos::parse("C3").unwrap()),
            kind: CondKind::Formula(r#"$A2="済""#.into()),
            look: CondLook {
                fill: Some("FFF2CC".into()),
                ..Default::default()
            },
        });
        let back = roundtrip(&b);
        let sh = &back.sheets[0];
        let r = &sh.cond;
        assert_eq!(r.len(), 2, "規則が往復しない: {r:?}");

        let aux = r[0].aux(sh);
        for (a1, want) in [("C2", false), ("C3", true), ("C4", false)] {
            let p = Pos::parse(a1).unwrap();
            assert_eq!(
                r[0].hits(p, &sh.value(p), &aux),
                want,
                "{a1}: 錨がずれている(左上の式をそのまま使っていないか)"
            );
        }

        // $A は列を固定 — B列でも C列でも A列を見る。行だけがずれる
        let aux = r[1].aux(sh);
        for (a1, want) in [("B2", true), ("C2", true), ("B3", false), ("C3", false)] {
            let p = Pos::parse(a1).unwrap();
            assert_eq!(
                r[1].hits(p, &sh.value(p), &aux),
                want,
                "{a1}: $ で固定した列が動いている"
            );
        }
    }

    #[test]
    fn an_unresolvable_formula_rule_keeps_its_source() {
        // 評価に失敗しても**ファイルは減らない** — 保存はいつも原文を返す
        let mut b = Book::new();
        let f = "COUNTIF(知らない表!A:A,A1)>0";
        b.sheets[0].cond.push(CondRule {
            range: (Pos::parse("A1").unwrap(), Pos::parse("A3").unwrap()),
            kind: CondKind::Formula(f.into()),
            look: CondLook {
                fill: Some("FCE4D6".into()),
                ..Default::default()
            },
        });
        let back = roundtrip(&b);
        let sh = &back.sheets[0];
        assert_eq!(
            sh.cond.first().map(|r| &r.kind),
            Some(&CondKind::Formula(f.into())),
            "解けない式が保存で失われた"
        );
        // 解けない式は当たらない側へ倒す(見当違いの色を付けない)
        let aux = sh.cond[0].aux(sh);
        let p = Pos::parse("A1").unwrap();
        assert!(!sh.cond[0].hits(p, &sh.value(p), &aux), "解けない式で色が付いた");
    }

    #[test]
    fn new_rule_kinds_round_trip_and_work() {
        let mut b = Book::new();
        let s = &mut b.sheets[0];
        for (i, v) in ["10", "20", "20", "5"].iter().enumerate() {
            s.set(Pos::new(i as u32, 0), Cell::input(v));
        }
        let range = (Pos::new(0, 0), Pos::new(3, 0));
        s.cond.push(CondRule { range, kind: CondKind::Between(8.0, 15.0, false), look: CondLook { fill: Some("FFF2CC".into()), ..Default::default() } });
        s.cond.push(CondRule { range, kind: CondKind::Text("2".into()), look: CondLook { fill: Some("E2EFDA".into()), ..Default::default() } });
        s.cond.push(CondRule { range, kind: CondKind::Dup(false), look: CondLook { color: Some("9C0006".into()), ..Default::default() } });
        s.cond.push(CondRule { range, kind: CondKind::Top(2, false), look: CondLook { fill: Some("D9E1F2".into()), ..Default::default() } });
        s.cond.push(CondRule { range, kind: CondKind::Avg(false), look: Default::default() });
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("書けない");
        buf.set_position(0);
        let (back, _) = read(buf).expect("読めない");
        let sh = &back.sheets[0];
        let r = &sh.cond;
        assert_eq!(r.len(), 5, "規則が往復しない: {r:?}");
        assert_eq!(r[0].kind, CondKind::Between(8.0, 15.0, false));
        assert_eq!(r[1].kind, CondKind::Text("2".into()));
        assert_eq!(r[2].kind, CondKind::Dup(false));
        assert_eq!(r[3].kind, CondKind::Top(2, false));
        assert_eq!(r[4].kind, CondKind::Avg(false));
        // 効き方(下ごしらえ込み)
        let p0 = Pos::new(0, 0);
        let aux = r[2].aux(sh);
        assert!(r[2].hits(Pos::new(1, 0), &Value::Number(20.0), &aux), "重複が効かない");
        assert!(!r[2].hits(p0, &Value::Number(10.0), &aux), "重複でない値に効いた");
        let aux = r[3].aux(sh);
        assert!(r[3].hits(Pos::new(1, 0), &Value::Number(20.0), &aux), "上位2が効かない");
        assert!(!r[3].hits(Pos::new(3, 0), &Value::Number(5.0), &aux));
        let aux = r[4].aux(sh);
        // 平均 = 13.75 → 20 は上
        assert!(r[4].hits(Pos::new(1, 0), &Value::Number(20.0), &aux));
        assert!(!r[4].hits(p0, &Value::Number(10.0), &aux));
        let aux = CondAux::default();
        assert!(r[0].hits(p0, &Value::Number(10.0), &aux), "間が効かない");
        assert!(r[1].hits(Pos::new(1, 0), &Value::Number(20.0), &aux), "文字を含むが効かない");
        // Upper and lower case are the same
        let has = CondRule { kind: CondKind::Text("aBc".into()), ..r[1].clone() };
        assert!(has.hits(p0, &Value::Text("xABCx".into()), &aux));
    }
}

#[cfg(test)]
mod validation_roundtrip_tests {
    use super::*;
    use book::{Cell, Validation};

    /// **壊れた xlsx から拾う**(2026-08-22。台帳「開いて修復」)。
    ///
    /// 中央目録が読めなくても、局所ヘッダから部品を拾えることを見ます。
    /// 拾えなかった部品は**黙って落とさず名前を並べる**ことも見ます。
    #[test]
    fn a_broken_central_directory_can_still_be_read() {
        let mut b = Book::new();
        b.sheets[0].set(Pos::parse("A1").unwrap(), Cell::input("品名"));
        b.sheets[0].set(Pos::parse("A2").unwrap(), Cell::input("鉛筆"));
        b.sheets[0].set(Pos::parse("B2").unwrap(), Cell::input("100"));
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("書けない");
        let from = buf.into_inner();

        // 普通の読み手はこれを開けない状態にする — 末尾(中央目録)を落とす
        let broken = &from[..from.len() - 40];
        assert!(read(Cursor::new(broken.to_vec())).is_err(), "壊れていない");

        let s = crate::xlsx::salvage(broken);
        assert!(s.any(), "1つも拾えない: {:?}", s.lost);
        assert!(
            s.kept.iter().any(|n| n.contains("sheet1.xml")),
            "本体を拾えていない: {:?}",
            s.kept
        );
        let (back, _) = read(Cursor::new(s.bytes)).expect("拾った物が読めない");
        assert_eq!(
            back.sheets[0].get(Pos::parse("A2").unwrap()).map(|c| c.value.display()),
            Some("鉛筆".to_string()),
            "中身が拾えていない"
        );
    }

    /// 部品の中身が化けていたら、**その部品だけを捨てて名前を控える**。
    #[test]
    fn a_corrupt_part_is_dropped_and_its_name_recorded() {
        let mut b = Book::new();
        b.sheets[0].set(Pos::parse("A1").unwrap(), Cell::input("あ"));
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("書けない");
        let mut raw = buf.into_inner();
        // sharedStrings の中身のどこかを塗り潰す(名前は残す)
        let mark = b"xl/sharedStrings.xml";
        let at = raw.windows(mark.len()).position(|w| w == mark).expect("見つからない");
        for i in at + mark.len() + 8..at + mark.len() + 40 {
            if i < raw.len() {
                raw[i] = 0xFF;
            }
        }
        let s = crate::xlsx::salvage(&raw);
        // 他の部品は拾えている
        assert!(s.kept.iter().any(|n| n.contains("workbook.xml")), "{:?}", s.kept);
        // 捨てた物があるなら、名前が出ている
        for (n, why) in &s.lost {
            assert!(!n.is_empty(), "名前の無い報せがある");
            assert!(!why.is_empty(), "理由の無い報せがある");
        }
    }

    /// 何も拾えない物を渡しても、**慌てず「拾えません」と言う**。
    #[test]
    fn a_non_zip_file_yields_nothing() {
        let s = crate::xlsx::salvage(b"this is not a zip at all");
        assert!(!s.any(), "拾えないはずの物から拾った");
        assert!(s.kept.is_empty());
    }

    #[test]
    fn scenarios_round_trip() {
        let mut b = Book::new();
        b.sheets[0].scenarios.push(book::Scenario {
            name: "強気".into(),
            cells: vec![
                (Pos::parse("B2").unwrap(), "120".into()),
                (Pos::parse("B3").unwrap(), "0.08".into()),
            ],
            comment: "単価を上げた場合".into(),
        });
        b.sheets[0].scenarios.push(book::Scenario {
            name: "弱気".into(),
            cells: vec![(Pos::parse("B2").unwrap(), "90".into())],
            comment: String::new(),
        });
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("書けない");
        buf.set_position(0);
        let (back, _) = read(buf).expect("読めない");
        let sc = &back.sheets[0].scenarios;
        assert_eq!(sc.len(), 2, "シナリオが往復しない: {sc:?}");
        assert_eq!(sc[0].name, "強気");
        assert_eq!(sc[0].comment, "単価を上げた場合");
        assert_eq!(sc[0].cells.len(), 2);
        assert_eq!(sc[0].cells[0], (Pos::parse("B2").unwrap(), "120".to_string()));
        assert_eq!(sc[1].name, "弱気");
        assert_eq!(sc[1].comment, "", "覚え書きが無いのに何か入った");
    }

    #[test]
    fn data_validation_round_trips() {
        let mut b = Book::new();
        b.sheets[0].set(Pos::parse("D2").unwrap(), Cell::input("東京"));
        b.sheets[0].set(Pos::parse("D3").unwrap(), Cell::input("大阪"));
        b.sheets[0].validations.push(Validation::list(
            (Pos::parse("B2").unwrap(), Pos::parse("B10").unwrap()),
            r#""甲,乙,丙""#.into(),
        ));
        b.sheets[0].validations.push(Validation::list(
            (Pos::parse("C2").unwrap(), Pos::parse("C2").unwrap()),
            "$D$2:$D$3".into(),
        ));
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("書けない");
        buf.set_position(0);
        let (back, rep) = read(buf).expect("読めない");
        let v = &back.sheets[0].validations;
        assert_eq!(v.len(), 2, "規則が往復しない: {v:?}");
        assert_eq!(v[0].formula, r#""甲,乙,丙""#, "直書きの原文が変わった");
        assert_eq!(v[0].range, (Pos::parse("B2").unwrap(), Pos::parse("B10").unwrap()));
        assert_eq!(v[1].formula, "$D$2:$D$3", "範囲参照の原文が変わった");
        // 候補も引ける
        assert_eq!(v[0].options(&back.sheets[0]), vec!["甲", "乙", "丙"]);
        assert_eq!(v[1].options(&back.sheets[0]), vec!["東京", "大阪"]);
        assert!(rep.unsupported.is_empty(), "全部読めるのに報告が出た: {:?}", rep.unsupported);
    }

    #[test]
    fn validation_rules_other_than_list_are_carried_over() {
        // 手書きの最小 xlsx を作るのは大掛かりなので、書いた xlsx の
        // dataValidation の type を書き換えて読み直す
        let mut b = Book::new();
        b.sheets[0].validations.push(Validation::list(
            (Pos::parse("A1").unwrap(), Pos::parse("A1").unwrap()),
            r#""x""#.into(),
        ));
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("書けない");
        // zip の中の sheet1.xml を直に書き換える
        let mut z = zip::ZipArchive::new(Cursor::new(buf.get_ref().clone())).unwrap();
        let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
        use std::io::{Read as _, Write as _};
        for i in 0..z.len() {
            let mut f = z.by_index(i).unwrap();
            let name = f.name().to_string();
            let mut s = Vec::new();
            f.read_to_end(&mut s).unwrap();
            if name.ends_with("sheet1.xml") {
                let t = String::from_utf8(s).unwrap()
                    .replace(r#"type="list""#, r#"type="whole""#);
                s = t.into_bytes();
            }
            w.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            w.write_all(&s).unwrap();
        }
        let out = w.finish().unwrap();
        let (back, _rep) = read(Cursor::new(out.into_inner())).expect("読めない");
        // 2026-08-06 改訂: list 以外も落とさず、種類ごと持ち越す
        assert_eq!(back.sheets[0].validations.len(), 1, "規則が消えた");
        assert_eq!(back.sheets[0].validations[0].kind, "whole", "種類が持ち越せない");
    }

    /// Rules in the x14 extension give their range as an xm:sqref child.
    /// ONLYOFFICE writes every rule there
    #[test]
    fn validation_rules_in_the_x14_extension_are_read() {
        let mut b = Book::new();
        b.sheets[0].set(Pos::parse("A1").unwrap(), Cell::input("x"));
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("writes");
        let ext = r#"<extLst><ext uri="{CCE6A557-97BC-4b89-ADB6-D9C93CAAB3DF}" xmlns:x14="http://schemas.microsoft.com/office/spreadsheetml/2009/9/main"><x14:dataValidations count="2" xmlns:xm="http://schemas.microsoft.com/office/excel/2006/main"><x14:dataValidation type="list" allowBlank="1" showErrorMessage="1" errorTitle="t" error="e"><x14:formula1><xm:f>Sheet2!$A$1:$A$3</xm:f></x14:formula1><xm:sqref>B2:B20 D2</xm:sqref></x14:dataValidation><x14:dataValidation type="whole" operator="between" allowBlank="0"><x14:formula1><xm:f>1</xm:f></x14:formula1><x14:formula2><xm:f>E2+$E$1</xm:f></x14:formula2><xm:sqref>C5 C2:C4</xm:sqref></x14:dataValidation></x14:dataValidations></ext></extLst>"#;
        let mut z = zip::ZipArchive::new(Cursor::new(buf.get_ref().clone())).unwrap();
        let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
        use std::io::{Read as _, Write as _};
        for i in 0..z.len() {
            let mut f = z.by_index(i).unwrap();
            let name = f.name().to_string();
            let mut s = Vec::new();
            f.read_to_end(&mut s).unwrap();
            if name.ends_with("sheet1.xml") {
                s = String::from_utf8(s).unwrap().replace("</worksheet>", &format!("{ext}</worksheet>")).into_bytes();
            }
            w.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            w.write_all(&s).unwrap();
        }
        let out = w.finish().unwrap();
        let (back, _rep) = read(Cursor::new(out.into_inner())).expect("reads");
        let v = &back.sheets[0].validations;
        let got: Vec<_> = v.iter().map(|v| (v.range.0.a1(), v.range.1.a1(), v.kind.as_str(), v.formula.as_str(), v.formula2.as_str(), v.allow_blank)).collect();
        assert_eq!(
            got,
            vec![
                ("B2".to_string(), "B20".to_string(), "list", "Sheet2!$A$1:$A$3", "", true),
                ("D2".to_string(), "D2".to_string(), "list", "Sheet2!$A$1:$A$3", "", true),
                // The formula is written for C2, the first cell of both ranges
                ("C5".to_string(), "C5".to_string(), "whole", "1", "E5+$E$1", false),
                ("C2".to_string(), "C4".to_string(), "whole", "1", "E2+$E$1", false),
            ]
        );
        assert_eq!(v[0].error_msg, Some(("stop".into(), "t".into(), "e".into())));
    }

    #[test]
    fn image_offsets_round_trip() {
        let mut b = Book::new();
        b.sheets[0].set(Pos::parse("A1").unwrap(), Cell::input("x"));
        b.sheets[0].images_new.push(book::SheetImage {
            file: String::new(),
            look: Default::default(),
            at: Pos::parse("B2").unwrap(),
            dx_px: 30.0,
            dy_px: 12.0,
            width_px: 100.0,
            height_px: 50.0,
            data: vec![0x89, 0x50, 0x4E, 0x47],
            z: 0,
        });
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("書けない");
        buf.set_position(0);
        let (back, _) = read(buf).expect("読めない");
        let back = crate::xlsx::tests::as_received(back);
        // 読み側は images(読んだ画像)に入る。位置と大きさが保たれている
        assert_eq!(back.sheets[0].images.len(), 1, "画像が往復しない");
        let im = &back.sheets[0].images[0];
        assert_eq!(im.at, Pos::parse("B2").unwrap());
        assert_eq!(im.width_px.round(), 100.0);
        assert_eq!((im.dx_px.round(), im.dy_px.round()), (30.0, 12.0), "the offset inside the cell was lost");
    }

    /// The drawing's stacking order comes back: a photo written after its
    /// white frame is read above it (ECMA-376 Part 1 §20.5.2.35, §19.3.1.45).
    /// The sheet screen drew every picture under every shape, so a filled
    /// resume's photo was hidden by its frame
    #[test]
    fn a_photo_written_after_its_frame_is_read_above_it() {
        let mut b = Book::new();
        b.sheets[0].set(Pos::parse("A1").unwrap(), Cell::input("x"));
        b.sheets[0].shapes_new.push(book::SheetShape {
            at: Pos::parse("B2").unwrap(), width_px: 120.0, height_px: 160.0,
            kind: "rect".into(), fill: Some("FFFFFF".into()),
            ..Default::default()
        });
        b.sheets[0].images_new.push(book::SheetImage {
            file: String::new(),
            look: Default::default(),
            at: Pos::parse("B2").unwrap(),
            dx_px: 5.0,
            dy_px: 5.0,
            width_px: 100.0,
            height_px: 140.0,
            data: vec![0x89, 0x50, 0x4E, 0x47],
            z: 0,
        });
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("書けない");
        buf.set_position(0);
        let (back, _) = read(buf).expect("読めない");
        let back = crate::xlsx::tests::as_received(back);
        let sh = &back.sheets[0];
        assert_eq!((sh.shapes.len(), sh.images.len()), (1, 1));
        assert!(sh.images[0].z > sh.shapes[0].z, "the photo is not above its frame");
    }

    /// A shape held by two cells is saved held by them (twoCellAnchor)
    #[test]
    fn a_two_cell_shape_keeps_both_cells() {
        let mut b = Book::new();
        b.sheets[0].set(Pos::parse("A1").unwrap(), Cell::input("x"));
        b.sheets[0].shapes_new.push(book::SheetShape {
            at: Pos::parse("B2").unwrap(), dx_px: 4.0, dy_px: 2.0, width_px: 120.0, height_px: 80.0,
            kind: "rect".into(), to: Some((Pos::parse("D6").unwrap(), 10.0, 5.0)),
            ..Default::default()
        });
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("書けない");
        buf.set_position(0);
        let (back, _) = read(buf).expect("読めない");
        let back = crate::xlsx::tests::as_received(back);
        let sp = &back.sheets[0].shapes[0];
        let (to, tdx, tdy) = sp.to.expect("the second cell was lost");
        assert_eq!(to, Pos::parse("D6").unwrap());
        assert_eq!((tdx.round(), tdy.round()), (10.0, 5.0));
        assert_eq!((sp.dx_px.round(), sp.dy_px.round()), (4.0, 2.0));
    }

    #[test]
    fn headers_and_footers_round_trip() {
        let mut b = Book::new();
        b.sheets[0].set(Pos::parse("A1").unwrap(), Cell::input("x"));
        b.sheets[0].header = Some("&C月次売上&R&P / &N".into());
        b.sheets[0].footer = Some("&L社外秘".into());
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("書けない");
        buf.set_position(0);
        let (back, _) = read(buf).expect("読めない");
        assert_eq!(back.sheets[0].header.as_deref(), Some("&C月次売上&R&P / &N"));
        assert_eq!(back.sheets[0].footer.as_deref(), Some("&L社外秘"));
    }

    #[test]
    fn border_style_and_color_round_trip() {
        use book::{BStyle, Edge};
        let mut b = Book::new();
        let mut cell = Cell::input("x");
        cell.fmt.borders.bottom = Edge::line(BStyle::MediumDashed, Some(0x00B050));
        cell.fmt.borders.top = Edge::line(BStyle::Double, None);
        b.sheets[0].set(Pos::parse("B2").unwrap(), cell);
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("書けない");
        buf.set_position(0);
        let (back, _) = read(buf).expect("読めない");
        let bd = back.sheets[0].get(Pos::parse("B2").unwrap()).unwrap().fmt.borders;
        assert_eq!(bd.bottom.style, BStyle::MediumDashed, "線種が往復しない");
        assert_eq!(bd.bottom.color, Some(0x00B050), "線の色が往復しない");
        assert_eq!(bd.top.style, BStyle::Double);
        assert_eq!(bd.top.color, None, "自動(黒)が色付きに化けた");
        assert!(!bd.left.on);
    }

    #[test]
    fn pivot_filters_round_trip() {
        let mut b = Book::new();
        b.pivots.push(book::PivotDef {
            sheet: "Sheet1".into(),
            src: (Pos::parse("A1").unwrap(), Pos::parse("C4").unwrap()),
            rows_sel: vec!["区分".into()],
            cols_sel: vec!["月".into()],
            value: "金額".into(),
            agg: "合計".into(),
            totals: true,
            subtotals: false,
            blank_rows: false,
            compact: false,
            chart_at: None,
            dest: Pos::parse("E1").unwrap(),
            size: (3, 3),
            hide: vec![("区分".into(), vec!["紙製品".into(), "その他".into()])],
            style: String::new(),
            name: String::new(),
            vfilter: Some((">=".into(), 1000.0)),
            group_by: vec![("日付".into(), "四半期".into()), ("金額".into(), "幅:100".into())],
            show_as: "累計".into(),
            sort: String::new(),
            source: String::new(),
            source_name: String::new(),
            caption: String::new(),
            grand_caption: String::new(),
            subtotal_caption: String::new(),
            snap: None,
            file: None,
        });
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("書けない");
        buf.set_position(0);
        let (back, _) = read(buf).expect("読めない");
        assert_eq!(back.pivots.len(), 1);
        assert_eq!(
            back.pivots[0].hide,
            vec![("区分".to_string(), vec!["紙製品".to_string(), "その他".to_string()])],
            "絞り込みが往復しない"
        );
        assert_eq!(
            back.pivots[0].vfilter,
            Some((">=".to_string(), 1000.0)),
            "値のフィルターが往復しない"
        );
        assert_eq!(
            back.pivots[0].group_by,
            vec![
                ("日付".to_string(), "四半期".to_string()),
                ("金額".to_string(), "幅:100".to_string())
            ],
            "グループ化が往復しない"
        );
        assert_eq!(back.pivots[0].show_as, "累計", "計算の種類が往復しない");
    }

    #[test]
    fn manual_calculation_round_trips() {
        // 手動(calcPr calcMode="manual")を落とすと、開き直しで勝手に自動へ戻る
        let mut b = Book::new();
        b.calc_manual = true;
        b.calc_iter = Some((50, 0.01));
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("書けない");
        buf.set_position(0);
        let (back, _) = read(buf).expect("読めない");
        assert!(back.calc_manual, "手動計算が往復しない");
        assert_eq!(back.calc_iter, Some((50, 0.01)), "反復計算が往復しない");
        let mut b2 = Book::new();
        b2.r1c1 = true;
        let mut buf = Cursor::new(Vec::new());
        write(&b2, &mut buf).expect("書けない");
        buf.set_position(0);
        let (back2, _) = read(buf).expect("読めない");
        assert!(back2.r1c1, "R1C1 が往復しない");
        // 自動(既定)は calcPr を書かない → 読みも false
        let b2 = Book::new();
        let mut buf2 = Cursor::new(Vec::new());
        write(&b2, &mut buf2).expect("書けない");
        buf2.set_position(0);
        let (back2, _) = read(buf2).expect("読めない");
        assert!(!back2.calc_manual);
    }

    #[test]
    // **日本語の試験名は家の作法。** ラテン大文字が混じると non_snake_case が鳴る
    #[allow(non_snake_case)]
    fn only_calc_mode_is_replaced_in_the_original_calc_pr() {
        // calcId 等の他の属性は据え置き
        let src = r#"<workbook><sheets/><calcPr calcId="191029"/></workbook>"#;
        let out = patch_calc_pr(src, true);
        assert!(out.contains(r#"calcMode="manual""#), "{out}");
        assert!(out.contains(r#"calcId="191029""#), "calcId が消えた: {out}");
        // 手動 → 自動へ戻すときは calcMode の値だけ書き換える
        let back = patch_calc_pr(&out, false);
        assert!(back.contains(r#"calcMode="auto""#), "{back}");
        // calcPr が無い原本に手動を差し込む(スキーマの順 = sheets の後)
        let none = r#"<workbook><sheets><sheet name="a"/></sheets></workbook>"#;
        let ins = patch_calc_pr(none, true);
        assert!(ins.contains(r#"</sheets><calcPr calcMode="manual"/>"#), "{ins}");
    }

    #[test]
    fn the_whole_number_rule_and_its_messages_round_trip() {
        let mut b = Book::new();
        b.sheets[0].set(Pos::parse("A1").unwrap(), Cell::input("x"));
        let mut v = Validation::list(
            (Pos::parse("B2").unwrap(), Pos::parse("B9").unwrap()),
            "1".into(),
        );
        v.kind = "whole".into();
        v.op = "between".into();
        v.formula2 = "100".into();
        v.input_msg = Some(("数量".into(), "1 から 100 の整数で".into()));
        v.error_msg = Some(("stop".into(), "".into(), "その数は使えません".into()));
        v.allow_blank = false; // 「空白を無視」を外した形も往復する
        v.hide_arrow = true; // ▾ を出さない指定(showDropDown)も往復する
        b.sheets[0].validations.push(v);
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("書けない");
        buf.set_position(0);
        let (back, _) = read(buf).expect("読めない");
        let v = &back.sheets[0].validations[0];
        assert_eq!(v.kind, "whole");
        assert_eq!(v.op, "between");
        assert_eq!((v.formula.as_str(), v.formula2.as_str()), ("1", "100"));
        assert_eq!(
            v.input_msg,
            Some(("数量".to_string(), "1 から 100 の整数で".to_string()))
        );
        assert_eq!(
            v.error_msg,
            Some(("stop".to_string(), String::new(), "その数は使えません".to_string()))
        );
        assert!(!v.allow_blank, "allowBlank が往復しない");
        assert!(v.hide_arrow, "showDropDown が往復しない");
        // 判定も一緒に確かめる
        let s = &back.sheets[0];
        assert!(v.passes(s, "50"));
        assert!(!v.passes(s, "0"), "範囲の外が通った");
        assert!(!v.passes(s, "2.5"), "小数が整数の規則を通った");
        assert!(!v.passes(s, "あ"), "文字が数の規則を通った");
    }
}

#[cfg(test)]
mod page_setup_tests {
    use super::*;

    #[test]
    fn print_settings_are_read() {
        // 最小の xlsx を書き、sheet1.xml に pageSetup / pageMargins を差して読み直す
        let b = Book::new();
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("書けない");
        let mut z = zip::ZipArchive::new(Cursor::new(buf.get_ref().clone())).unwrap();
        let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
        use std::io::{Read as _, Write as _};
        for i in 0..z.len() {
            let mut f = z.by_index(i).unwrap();
            let name = f.name().to_string();
            let mut s = Vec::new();
            f.read_to_end(&mut s).unwrap();
            if name.ends_with("sheet1.xml") {
                let t = String::from_utf8(s).unwrap().replace(
                    "</worksheet>",
                    r#"<pageMargins left="0.7" right="0.7" top="0.75" bottom="0.75" header="0.3" footer="0.3"/><pageSetup paperSize="8" orientation="landscape"/></worksheet>"#,
                );
                s = t.into_bytes();
            }
            w.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            w.write_all(&s).unwrap();
        }
        let out = w.finish().unwrap();
        let (back, _) = read(Cursor::new(out.into_inner())).expect("読めない");
        let sh = &back.sheets[0];
        assert!(sh.landscape, "横向きが読めない");
        assert_eq!(sh.paper_size, Some(8), "用紙コードが読めない");
        let (l, _, t, _) = sh.margins_mm.expect("余白が読めない");
        assert!((l - 17.78).abs() < 0.01, "0.7インチ = 17.78mm でない: {l}");
        assert!((t - 19.05).abs() < 0.01, "{t}");
    }
}

#[cfg(test)]
mod print_setup_roundtrip_tests {
    use super::*;

    #[test]
    fn print_settings_and_print_area_round_trip_through_the_model() {
        let mut b = Book::new();
        b.sheets[0].set(Pos::parse("A1").unwrap(), Cell::input("x"));
        b.sheets[0].landscape = true;
        b.sheets[0].paper_size = Some(12);
        b.sheets[0].margins_mm = Some((10.0, 10.0, 20.0, 20.0));
        b.sheets[0]
            .print_areas
            .push((Pos::parse("A1").unwrap(), Pos::parse("G30").unwrap()));
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("書けない");
        buf.set_position(0);
        let (back, _) = read(buf).expect("読めない");
        let sh = &back.sheets[0];
        assert!(sh.landscape, "向きが往復しない");
        assert_eq!(sh.paper_size, Some(12), "用紙が往復しない");
        let (l, _, t, _) = sh.margins_mm.expect("余白が往復しない");
        assert!((l - 10.0).abs() < 0.05, "{l}");
        assert!((t - 20.0).abs() < 0.05, "{t}");
        assert_eq!(
            sh.print_areas,
            vec![(Pos::parse("A1").unwrap(), Pos::parse("G30").unwrap())],
            "印刷範囲が往復しない"
        );
    }

    /// A sheet that never had margins is written with the margin officework
    /// prints it with (20mm), so Excel prints it the same; a sheet read
    /// without `pageMargins` takes Excel's normal margins (ECMA-376 Part 1,
    /// 18.3.1.62 gives none for the element's absence)
    #[test]
    fn margins_are_written_when_unset_and_read_as_excels_when_absent() {
        let mut b = Book::new();
        b.sheets[0].set(Pos::parse("A1").unwrap(), Cell::input("x"));
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("cannot write");
        let xml = {
            let mut z = zip::ZipArchive::new(Cursor::new(buf.get_ref().clone())).unwrap();
            let mut s = String::new();
            std::io::Read::read_to_string(&mut z.by_name("xl/worksheets/sheet1.xml").unwrap(), &mut s).unwrap();
            s
        };
        assert!(xml.contains(r#"<pageMargins left="0.78740" right="0.78740" top="0.78740" bottom="0.78740""#), "{xml}");

        // Without the element: Excel's 0.7in, 0.75in, 0.3in
        let bare = xml.split("<pageMargins").next().unwrap().to_string()
            + xml[xml.find("<pageMargins").unwrap()..].split_once("/>").unwrap().1;
        let mut z = zip::ZipArchive::new(Cursor::new(buf.into_inner())).unwrap();
        let mut out = Cursor::new(Vec::new());
        {
            let mut w = zip::ZipWriter::new(&mut out);
            for i in 0..z.len() {
                let mut f = z.by_index(i).unwrap();
                let mut data = Vec::new();
                std::io::Read::read_to_end(&mut f, &mut data).unwrap();
                let name = f.name().to_string();
                w.start_file(&name, zip::write::SimpleFileOptions::default()).unwrap();
                let data = if name == "xl/worksheets/sheet1.xml" { bare.clone().into_bytes() } else { data };
                std::io::Write::write_all(&mut w, &data).unwrap();
            }
            w.finish().unwrap();
        }
        out.set_position(0);
        let (back, _) = read(out).expect("cannot read");
        let (l, r, t, bo) = back.sheets[0].margins_mm.expect("no margins");
        assert!((l - 17.78).abs() < 0.01 && (r - 17.78).abs() < 0.01, "{l} {r}");
        assert!((t - 19.05).abs() < 0.01 && (bo - 19.05).abs() < 0.01, "{t} {bo}");
        let (h, f) = back.sheets[0].hf_margins_mm.expect("no header margin");
        assert!((h - 7.62).abs() < 0.01 && (f - 7.62).abs() < 0.01, "{h} {f}");
    }

    /// A text box's inset is written when it is not DrawingML's default, and
    /// read back; before, every saved box went back to the default
    #[test]
    fn a_text_inset_is_written_and_read_back() {
        let mut b = Book::new();
        b.sheets[0].set(Pos::parse("A1").unwrap(), Cell::input("x"));
        let mut tf = book::TextFmt::default();
        tf.ins_mm = (0.0, 0.0, 0.0, 0.0);
        b.sheets[0].shapes_new.push(book::SheetShape {
            at: Pos::parse("B2").unwrap(), width_px: 40.0, height_px: 14.0,
            kind: "rect".into(), text: Some("4,000".into()), text_fmt: tf, ..Default::default()
        });
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("cannot write");
        let bytes = buf.into_inner();
        let mut z = zip::ZipArchive::new(Cursor::new(bytes.clone())).unwrap();
        let name = z.file_names().find(|n| n.starts_with("xl/drawings/drawing") && n.ends_with(".xml")).unwrap().to_string();
        let mut x = String::new();
        std::io::Read::read_to_string(&mut z.by_name(&name).unwrap(), &mut x).unwrap();
        assert!(x.contains(r#"lIns="0" tIns="0" rIns="0" bIns="0""#), "{x}");
        let (back, _) = read(Cursor::new(bytes)).expect("cannot read");
        let sh = &back.sheets[0];
        let sp = sh.shapes.iter().chain(sh.shapes_new.iter()).find(|s| s.text.as_deref() == Some("4,000")).expect("no box");
        assert_eq!(sp.text_fmt.ins_mm, (0.0, 0.0, 0.0, 0.0));
    }

    /// `default_row_auto` (a workbook made through `officework.openpyxl`) saves
    /// the default row height as a hint, without `customHeight`, as openpyxl does
    #[test]
    fn the_default_row_height_is_a_hint_when_it_is_automatic() {
        let sheet_format = |auto: bool| -> String {
            let mut b = Book::new();
            b.sheets[0].default_row_height = Some(15.0);
            b.sheets[0].default_row_auto = auto;
            let mut buf = Cursor::new(Vec::new());
            write(&b, &mut buf).expect("cannot write");
            let mut z = zip::ZipArchive::new(Cursor::new(buf.into_inner())).unwrap();
            let mut x = String::new();
            std::io::Read::read_to_string(&mut z.by_name("xl/worksheets/sheet1.xml").unwrap(), &mut x).unwrap();
            let i = x.find("<sheetFormatPr").unwrap();
            x[i..i + x[i..].find("/>").unwrap()].to_string()
        };
        assert!(sheet_format(false).contains(r#"customHeight="1""#));
        let auto = sheet_format(true);
        assert!(auto.contains(r#"defaultRowHeight="15""#) && !auto.contains("customHeight"), "{auto}");
    }

    /// A chart made through the engine's Python is saved as one chart part
    /// (ECMA-376 21.2), with series that point at the cells, and the shapes
    /// drawn for the screen are not written
    #[test]
    fn a_chart_is_written_as_a_chart_part() {
        let mut b = Book::new();
        let sh = &mut b.sheets[0];
        sh.set(Pos::parse("A1").unwrap(), Cell::input("Month"));
        sh.set(Pos::parse("B1").unwrap(), Cell::input("Sales"));
        for (i, v) in [120, 135, 160].iter().enumerate() {
            sh.set(Pos::new(i as u32 + 1, 0), Cell::input(&format!("M{}", i + 1)));
            sh.set(Pos::new(i as u32 + 1, 1), Cell::input(&v.to_string()));
        }
        let data = |f: &str, numeric: bool, cache: &[&str]| book::ChartData {
            f: f.into(),
            numeric,
            cache: cache.iter().map(|c| Some(c.to_string())).collect(),
            fmt: None,
        };
        let spec = book::ChartSpec {
            kind: "bar".into(),
            bar_dir: "col".into(),
            grouping: "clustered".into(),
            title: Some("Sales & costs".into()),
            x_title: Some("Month".into()),
            y_title: Some("Sales".into()),
            legend: Some("r".into()),
            series: vec![book::ChartSeries {
                title: Some(data("'Sheet1'!$B$1", false, &["Sales"])),
                cat: Some(data("'Sheet1'!$A$2:$A$4", false, &["M1", "M2", "M3"])),
                val: Some(data("'Sheet1'!$B$2:$B$4", true, &["120", "135", "160"])),
                ..Default::default()
            }],
            ..Default::default()
        };
        let frame = book::SheetShape {
            at: Pos::parse("D2").unwrap(), width_px: 480.0, height_px: 288.0,
            kind: "rect".into(), chart_part: 1, chart: Some(Box::new(spec)), ..Default::default()
        };
        let piece = book::SheetShape {
            at: Pos::parse("D2").unwrap(), width_px: 40.0, height_px: 14.0,
            kind: "rect".into(), text: Some("drawn piece".into()), chart_part: 1, ..Default::default()
        };
        b.sheets[0].shapes_new.push(frame);
        b.sheets[0].shapes_new.push(piece);
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("cannot write");
        let bytes = buf.into_inner();
        let mut z = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut get = |name: &str| -> String {
            let mut x = String::new();
            std::io::Read::read_to_string(&mut z.by_name(name).unwrap_or_else(|_| panic!("no part {name}")), &mut x).unwrap();
            x
        };
        let chart = get("xl/charts/chartC1.xml");
        assert!(chart.contains("<c:barChart><c:barDir val=\"col\"/><c:grouping val=\"clustered\"/>"), "{chart}");
        assert!(chart.contains("<c:f>'Sheet1'!$B$2:$B$4</c:f>"), "{chart}");
        assert!(chart.contains("<c:strRef><c:f>'Sheet1'!$A$2:$A$4</c:f>"), "{chart}");
        assert!(chart.contains("<c:pt idx=\"2\"><c:v>160</c:v></c:pt>"), "{chart}");
        assert!(chart.contains("Sales &amp; costs"), "{chart}");
        assert!(chart.contains("<c:legendPos val=\"r\"/>"), "{chart}");
        // Elements in the order of the schema: title, plot area, legend
        assert!(chart.find("<c:title>").unwrap() < chart.find("<c:plotArea>").unwrap());
        assert!(chart.find("</c:plotArea>").unwrap() < chart.find("<c:legend>").unwrap());
        // Well formed
        let mut rd = quick_xml::Reader::from_str(&chart);
        loop {
            match rd.read_event() {
                Ok(quick_xml::events::Event::Eof) => break,
                Err(e) => panic!("chart part is not XML: {e}"),
                _ => {}
            }
        }
        let drawing = get("xl/drawings/drawingC1.xml");
        assert!(drawing.contains("<xdr:graphicFrame"), "{drawing}");
        assert!(drawing.contains("r:id=\"rIdCH1\""), "{drawing}");
        assert!(drawing.contains(r#"<xdr:ext cx="4572000" cy="2743200"/>"#), "{drawing}");
        assert!(!drawing.contains("drawn piece"), "the drawn shapes of the chart are written: {drawing}");
        assert!(get("xl/drawings/_rels/drawingC1.xml.rels").contains("../charts/chartC1.xml"));
        assert!(get("[Content_Types].xml").contains(
            r#"<Override PartName="/xl/charts/chartC1.xml" ContentType="application/vnd.openxmlformats-officedocument.drawingml.chart+xml"/>"#
        ));
    }

    /// A drawing's offset is written within its cell (ECMA-376 20.5.2.11 and
    /// 20.5.2.27): a shape kept as cell A1 and an offset past it is written at
    /// the cell that holds that point. Excel kept such an offset inside A1 and
    /// piled a chart's shapes up there (2026-10-12)
    #[test]
    fn a_drawing_offset_is_written_within_its_cell() {
        let mut b = Book::new();
        b.sheets[0].set(Pos::parse("A1").unwrap(), Cell::input("x"));
        let bs = b.col_basis;
        let col_px = b.sheets[0].col_width_mm(0, &bs) * 96.0 / 25.4;
        let mut sp = book::SheetShape {
            at: Pos::parse("A1").unwrap(), width_px: 100.0, height_px: 40.0,
            kind: "rect".into(), ..Default::default()
        };
        sp.dx_px = col_px * 2.0 + 5.0;
        sp.dy_px = 7.0 * 96.0 / 25.4 * 3.0 + 4.0;
        b.sheets[0].shapes_new.push(sp);
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("cannot write");
        let mut z = zip::ZipArchive::new(Cursor::new(buf.into_inner())).unwrap();
        let name = z.file_names().find(|n| n.starts_with("xl/drawings/drawing") && n.ends_with(".xml")).unwrap().to_string();
        let mut x = String::new();
        std::io::Read::read_to_string(&mut z.by_name(&name).unwrap(), &mut x).unwrap();
        assert!(x.contains("<xdr:col>2</xdr:col><xdr:colOff>47625</xdr:colOff>"), "{x}");
        assert!(x.contains("<xdr:row>3</xdr:row><xdr:rowOff>38100</xdr:rowOff>"), "{x}");
    }

    /// **「紙 N 枚に収める」は、選ばれているときだけ効く。**
    ///
    /// `fitToWidth` は `<pageSetUpPr fitToPage="1"/>` と組で意味を持ちます。
    /// 印が無ければ Excel は `scale` のほうを使います。国税庁の消費税の表は
    /// `scale="78"` と `fitToWidth="2"` の両方を持っていて、後者を使うと
    /// 倍率が 83.7% に**上がり**、紙が1列ぶん増えていました(2026-08-31)。
    #[test]
    fn fit_to_width_needs_the_fit_to_page_mark() {
        use std::io::Write as _;
        let read_it = |mark_of: &str| {
            let b0 = Book::new();
            let mut buf = Cursor::new(Vec::new());
            write(&b0, &mut buf).expect("書けない");
            let mut z = zip::ZipArchive::new(Cursor::new(buf.get_ref().clone())).unwrap();
            let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
            for i in 0..z.len() {
                let mut f = z.by_index(i).unwrap();
                let name = f.name().to_string();
                let mut s = Vec::new();
                f.read_to_end(&mut s).unwrap();
                if name.ends_with("sheet1.xml") {
                    let t = String::from_utf8(s).unwrap().replace(
                        "</worksheet>",
                        r#"<pageSetup paperSize="9" scale="78" fitToWidth="2" orientation="portrait"/></worksheet>"#,
                    );
                    // sheetPr は worksheet の最初の子でなければならない
                    let t = t.replacen("><", &format!(">{mark_of}<"), 1);
                    s = t.into_bytes();
                }
                w.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
                w.write_all(&s).unwrap();
            }
            read(Cursor::new(w.finish().unwrap().into_inner())).expect("読めない").0
        };
        let none_of = read_it("");
        assert_eq!(none_of.sheets[0].fit_to_w, None, "印が無いのに紙に収めようとした");
        assert_eq!(none_of.sheets[0].print_scale, Some(78), "倍率まで落とした");
        let on_the_way = read_it(r#"<sheetPr><pageSetUpPr fitToPage="1"/></sheetPr>"#);
        assert_eq!(on_the_way.sheets[0].fit_to_w, Some(2), "印があるのに読んでいない");
        // **書いていない側の既定は1枚**です(ISO/IEC 29500 の
        // `fitToHeight` は `default="1"`)。総務省の給与所得の表は印だけを
        // 立てて2つとも書いていないので、縦横1枚の意味になります
        assert_eq!(on_the_way.sheets[0].fit_to_h, Some(1), "書いていない側が1枚になっていない");
        // 保存でも印を書く。書かないと Excel 側で効きません
        let mut buf = Cursor::new(Vec::new());
        write(&on_the_way, &mut buf).expect("書けない");
        let mut z = zip::ZipArchive::new(Cursor::new(buf.into_inner())).unwrap();
        let mut s = String::new();
        z.by_name("xl/worksheets/sheet1.xml").unwrap().read_to_string(&mut s).unwrap();
        assert!(s.contains(r#"<pageSetUpPr fitToPage="1"/>"#), "保存で印が消えた");
        buf = Cursor::new(Vec::new());
        write(&none_of, &mut buf).expect("書けない");
        let mut z = zip::ZipArchive::new(Cursor::new(buf.into_inner())).unwrap();
        let mut s = String::new();
        z.by_name("xl/worksheets/sheet1.xml").unwrap().read_to_string(&mut s).unwrap();
        assert!(!s.contains("pageSetUpPr"), "選ばれていない印を書いた");
    }

    #[test]
    fn unknown_source_attributes_survive_while_only_the_direction_changes() {
        // 拡大縮小(scale)付きの原本を読み、向きだけ変えて保存する
        let b0 = Book::new();
        let mut buf = Cursor::new(Vec::new());
        write(&b0, &mut buf).expect("書けない");
        let mut z = zip::ZipArchive::new(Cursor::new(buf.get_ref().clone())).unwrap();
        let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
        use std::io::Write as _;
        for i in 0..z.len() {
            let mut f = z.by_index(i).unwrap();
            let name = f.name().to_string();
            let mut s = Vec::new();
            f.read_to_end(&mut s).unwrap();
            if name.ends_with("sheet1.xml") {
                let t = String::from_utf8(s).unwrap().replace(
                    "</worksheet>",
                    r#"<pageSetup paperSize="9" scale="85" orientation="landscape"/></worksheet>"#,
                );
                s = t.into_bytes();
            }
            w.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            w.write_all(&s).unwrap();
        }
        let original = w.finish().unwrap().into_inner();
        let (mut book, _) = read(Cursor::new(original.clone())).expect("読めない");
        assert!(book.sheets[0].landscape, "原本の向きが読めていない");
        book.sheets[0].landscape = false; // 縦に変える
        let mut out = Cursor::new(Vec::new());
        write_with(&book, Some(Cursor::new(original)), &mut out).expect("書けない");
        let mut z = zip::ZipArchive::new(Cursor::new(out.into_inner())).unwrap();
        let mut s = String::new();
        z.by_name("xl/worksheets/sheet1.xml").unwrap().read_to_string(&mut s).unwrap();
        assert!(s.contains(r#"scale="85""#), "知らない属性(scale)が消えた");
        assert!(s.contains(r#"orientation="portrait""#), "変えた向きが書かれていない");
        assert!(!s.contains("landscape"), "古い向きが残った");
    }
}

#[cfg(test)]
mod image_roundtrip_tests {
    use super::*;
    use book::SheetImage;

    fn png() -> Vec<u8> {
        // 実体は問わない(読みは復号しない)。PNG の魔法数だけ本物
        let mut d = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        d.extend_from_slice(&[0; 32]);
        d
    }

    #[test]
    fn an_inserted_image_round_trips() {
        let mut b = Book::new();
        b.sheets[0].set(Pos::parse("A1").unwrap(), Cell::input("x"));
        b.sheets[0].images_new.push(SheetImage {
            file: String::new(),
            look: Default::default(),
            at: Pos::new(2, 3),
            dx_px: 0.0,
            dy_px: 0.0,
            width_px: 300.0,
            height_px: 200.0,
            data: png(),
            z: 0,
        });
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("書けない");
        buf.set_position(0);
        let (back, _) = read(buf).expect("読めない");
        // The picture this program wrote is its own object again, not a received one
        assert!(back.sheets[0].images.is_empty(), "the picture written here came back as a received one");
        let ims = &back.sheets[0].images_new;
        assert_eq!(ims.len(), 1, "画像が往復しない");
        assert_eq!(ims[0].at, Pos::new(2, 3), "アンカーのセルが違う");
        assert!((ims[0].width_px - 300.0).abs() < 1.0, "幅が違う: {}", ims[0].width_px);
        assert_eq!(ims[0].data, png(), "実体が化けた");
    }

    #[test]
    fn adding_to_a_file_that_has_images_keeps_both() {
        // 1枚入りを作る → それを原本にもう1枚足して保存 → 2枚とも読める
        let mut b = Book::new();
        b.sheets[0].set(Pos::parse("A1").unwrap(), Cell::input("x"));
        b.sheets[0].images_new.push(SheetImage {
            file: String::new(),
            look: Default::default(),
            at: Pos::new(0, 0),
            dx_px: 0.0,
            dy_px: 0.0,
            width_px: 100.0,
            height_px: 50.0,
            data: png(),
            z: 0,
        });
        let mut buf1 = Cursor::new(Vec::new());
        write(&b, &mut buf1).expect("書けない");
        buf1 = Cursor::new(crate::xlsx::tests::unmark(&buf1.into_inner())); // the drawing of another program
        buf1.set_position(0);
        let (b2, _) = read(buf1.clone()).expect("読めない");
        let mut b2 = crate::xlsx::tests::as_received(b2);
        assert_eq!(b2.sheets[0].images.len(), 1);
        b2.sheets[0].images_new.push(SheetImage {
            file: String::new(),
            look: Default::default(),
            at: Pos::new(5, 5),
            dx_px: 0.0,
            dy_px: 0.0,
            width_px: 200.0,
            height_px: 100.0,
            data: png(),
            z: 0,
        });
        let mut buf2 = Cursor::new(Vec::new());
        buf1.set_position(0);
        write_with(&b2, Some(buf1), &mut buf2).expect("書けない");
        buf2.set_position(0);
        let (b3, _) = read(buf2).expect("読めない");
        // One is the received one, one is this program's own
        assert_eq!((b3.sheets[0].images.len(), b3.sheets[0].images_new.len()), (1, 1));
        let b3 = crate::xlsx::tests::as_received(b3);
        assert_eq!(b3.sheets[0].images.len(), 2, "継ぎ足しで枚数が合わない");
        assert!(
            b3.sheets[0].images.iter().any(|im| im.at == Pos::new(5, 5)),
            "足した方のアンカーが無い"
        );
    }

    /// Two pictures written, read back and then moved or resized in the model: a save with the
    /// file as the original puts them at the new place and leaves the other picture alone
    #[test]
    fn a_read_picture_that_was_moved_or_resized_is_written_at_its_new_place() {
        let pic = |at: Pos, w: f32, h: f32| SheetImage { file: String::new(), look: Default::default(), at, dx_px: 0.0, dy_px: 0.0, width_px: w, height_px: h, data: png(), z: 0 };
        let mut b = Book::new();
        b.sheets[0].set(Pos::parse("A1").unwrap(), Cell::input("x"));
        b.sheets[0].images_new.push(pic(Pos::new(0, 0), 100.0, 50.0));
        b.sheets[0].images_new.push(pic(Pos::new(10, 5), 200.0, 100.0));
        let mut buf1 = Cursor::new(Vec::new());
        write(&b, &mut buf1).expect("write");
        buf1 = Cursor::new(crate::xlsx::tests::unmark(&buf1.into_inner())); // the drawing of another program
        buf1.set_position(0);
        let (b2, _) = read(buf1.clone()).expect("read");
        let mut b2 = crate::xlsx::tests::as_received(b2);
        assert_eq!(b2.sheets[0].images.len(), 2);
        // The first is moved, the second is made smaller
        b2.sheets[0].images[0].at = Pos::new(3, 2);
        b2.sheets[0].images[0].dx_px = 7.0;
        b2.sheets[0].images[1].width_px = 120.0;
        b2.sheets[0].images[1].height_px = 60.0;
        let mut buf2 = Cursor::new(Vec::new());
        write_with(&b2, Some(buf1.clone()), &mut buf2).expect("write");
        buf2.set_position(0);
        let (b3, _) = read(buf2.clone()).expect("read");
        let ims = &b3.sheets[0].images;
        assert_eq!(ims.len(), 2, "a picture was lost or doubled");
        assert_eq!(ims[0].at, Pos::new(3, 2));
        assert!((ims[0].dx_px - 7.0).abs() < 0.6, "{}", ims[0].dx_px);
        assert!((ims[0].width_px - 100.0).abs() < 0.6, "the moved picture changed its size");
        assert_eq!(ims[1].at, Pos::new(10, 5), "the other picture moved");
        assert!((ims[1].width_px - 120.0).abs() < 0.6 && (ims[1].height_px - 60.0).abs() < 0.6);
        assert_eq!(ims[0].data, png());

        // A picture that was saved from the app (z is the maximum) is the last anchor
        let (mut b4, _) = read(buf1.clone()).expect("read");
        b4.sheets[0].images[1].z = u32::MAX;
        b4.sheets[0].images[1].at = Pos::new(20, 1);
        let mut buf4 = Cursor::new(Vec::new());
        write_with(&b4, Some(buf1), &mut buf4).expect("write");
        buf4.set_position(0);
        let (b5, _) = read(buf4).expect("read");
        assert_eq!(b5.sheets[0].images[0].at, Pos::new(0, 0));
        assert_eq!(b5.sheets[0].images[1].at, Pos::new(20, 1));
    }

    /// A two cell anchor (as Excel writes a picture) keeps its size when the picture moves
    #[test]
    fn a_moved_two_cell_picture_keeps_its_size() {
        let anchors = |from: (u32, u32), to: (u32, u32)| format!(
            "<xdr:twoCellAnchor editAs=\"oneCell\"><xdr:from><xdr:col>{}</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>{}</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from>\
<xdr:to><xdr:col>{}</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>{}</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to>\
<xdr:pic><xdr:nvPicPr><xdr:cNvPr id=\"2\" name=\"p\"/><xdr:cNvPicPr/></xdr:nvPicPr><xdr:blipFill><a:blip r:embed=\"rIdC1\"/></xdr:blipFill>\
<xdr:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"1905000\" cy=\"952500\"/></a:xfrm></xdr:spPr></xdr:pic><xdr:clientData/></xdr:twoCellAnchor>",
            from.0, from.1, to.0, to.1);
        let mut b = Book::new();
        b.sheets[0].set(Pos::parse("A1").unwrap(), Cell::input("x"));
        b.sheets[0].images_new.push(SheetImage { file: String::new(), look: Default::default(), at: Pos::new(1, 1), dx_px: 0.0, dy_px: 0.0, width_px: 200.0, height_px: 100.0, data: png(), z: 0 });
        let mut buf1 = Cursor::new(Vec::new());
        write(&b, &mut buf1).expect("write");
        // Replace the one cell anchor of the file with a two cell anchor
        let mut zip_in = zip::ZipArchive::new(Cursor::new(buf1.into_inner())).unwrap();
        let mut out = Cursor::new(Vec::new());
        {
            let mut zw = zip::ZipWriter::new(&mut out);
            for i in 0..zip_in.len() {
                let mut f = zip_in.by_index(i).unwrap();
                let name = f.name().to_string();
                let mut data = Vec::new();
                std::io::Read::read_to_end(&mut f, &mut data).unwrap();
                if name.starts_with("xl/drawings/drawing") && name.ends_with(".xml") {
                    let x = String::from_utf8(data).unwrap();
                    let a = x.find("<xdr:oneCellAnchor>").unwrap();
                    let e = x.find("</xdr:oneCellAnchor>").unwrap() + "</xdr:oneCellAnchor>".len();
                    data = format!("{}{}{}", &x[..a], anchors((1, 1), (4, 6)), &x[e..]).into_bytes();
                }
                zw.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
                std::io::Write::write_all(&mut zw, &data).unwrap();
            }
            zw.finish().unwrap();
        }
        out.set_position(0);
        let (mut b2, _) = read(out.clone()).expect("read");
        assert_eq!(b2.sheets[0].images.len(), 1);
        b2.sheets[0].images[0].at = Pos::new(8, 3);
        let mut buf2 = Cursor::new(Vec::new());
        write_with(&b2, Some(out), &mut buf2).expect("write");
        let bytes = buf2.into_inner();
        let mut z = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let name = z.file_names().find(|n| n.starts_with("xl/drawings/drawing") && n.ends_with(".xml")).unwrap().to_string();
        let mut x = String::new();
        std::io::Read::read_to_string(&mut z.by_name(&name).unwrap(), &mut x).unwrap();
        // The corners moved by 7 rows and 2 columns, as the size is unchanged
        assert!(x.contains("<xdr:from><xdr:col>3</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>8</xdr:row>"), "{x}");
        assert!(x.contains("<xdr:to><xdr:col>6</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>13</xdr:row>"), "{x}");
        assert!(x.contains("cx=\"1905000\""), "{x}");
    }
}

#[cfg(test)]
mod print_extras_roundtrip_tests {
    use super::*;

    #[test]
    fn scaling_page_breaks_and_title_rows_round_trip() {
        let mut b = Book::new();
        b.sheets[0].set(Pos::parse("A1").unwrap(), Cell::input("x"));
        b.sheets[0].print_scale = Some(80);
        b.sheets[0].row_breaks = vec![10, 30];
        b.sheets[0].print_gridlines = true;
        b.sheets[0].print_headings = true;
        b.sheets[0].print_title_rows = Some((0, 1));
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("書けない");
        buf.set_position(0);
        let (back, _) = read(buf).expect("読めない");
        let sh = &back.sheets[0];
        assert_eq!(sh.print_scale, Some(80), "scale が往復しない");
        assert_eq!(sh.row_breaks, vec![10, 30], "改ページが往復しない");
        assert!(sh.print_gridlines && sh.print_headings, "printOptions が往復しない");
        assert_eq!(sh.print_title_rows, Some((0, 1)), "タイトル行が往復しない");
    }

    #[test]
    fn a_legacy_array_formula_round_trips_and_computes() {
        // **これが読めないと古い帳票が静かに違う値になる。**
        // =SUM(A1:A3*B1:B3) は普通に計算すると配列にならない
        let mut b = Book::new();
        for (i, (x, y)) in [(1.0, 10.0), (2.0, 20.0), (3.0, 30.0)].iter().enumerate() {
            b.sheets[0].set(Pos::new(i as u32, 0), Cell::input(&x.to_string()));
            b.sheets[0].set(Pos::new(i as u32, 1), Cell::input(&y.to_string()));
        }
        let at = Pos::parse("D1").unwrap();
        b.sheets[0].set(at, Cell::input("=SUM(A1:A3*B1:B3)"));
        b.sheets[0].cse.insert(at, (1, 1));
        book::calc::recalc(&mut b.sheets[0]);
        // 1*10 + 2*20 + 3*30 = 140
        assert_eq!(b.sheets[0].get(at).unwrap().value.display(), "140",
                   "配列として計算されていない");

        // xlsx を往復しても配列数式のままか(落ちると次の計算で値が変わる)
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("書けない");
        let bytes = buf.into_inner();
        let x = {
            let mut z = zip::ZipArchive::new(Cursor::new(bytes.clone())).unwrap();
            let mut f = z.by_name("xl/worksheets/sheet1.xml").unwrap();
            let mut out = String::new();
            std::io::Read::read_to_string(&mut f, &mut out).unwrap();
            out
        };
        assert!(x.contains(r#"t="array""#), "t=\"array\" が書かれていない");
        assert!(x.contains(r#"ref="D1""#), "覆う範囲が書かれていない");
        let (back, _) = read(Cursor::new(bytes)).expect("読めない");
        assert_eq!(back.sheets[0].cse.get(&at), Some(&(1, 1)), "配列数式の印が往復しない");
        let mut b2 = back;
        book::calc::recalc(&mut b2.sheets[0]);
        assert_eq!(b2.sheets[0].get(at).unwrap().value.display(), "140",
                   "往復したら値が変わった");
    }

    #[test]
    // **日本語の試験名は家の作法。** ラテン大文字が混じると non_snake_case が鳴る
    #[allow(non_snake_case)]
    fn an_array_formula_fits_its_declared_range_and_pads_with_na() {
        let mut b = Book::new();
        for i in 0..3u32 {
            b.sheets[0].set(Pos::new(i, 0), Cell::input(&((i + 1) * 2).to_string()));
        }
        // 3つしか返らない式を5つぶんの範囲に入れた(Excel は #N/A で埋める)
        let at = Pos::parse("C1").unwrap();
        b.sheets[0].set(at, Cell::input("=A1:A3*10"));
        b.sheets[0].cse.insert(at, (5, 1));
        book::calc::recalc(&mut b.sheets[0]);
        assert_eq!(b.sheets[0].get(at).unwrap().value.display(), "20");
        assert_eq!(b.sheets[0].get(Pos::parse("C3").unwrap()).unwrap().value.display(), "60");
        assert_eq!(
            b.sheets[0].get(Pos::parse("C4").unwrap()).unwrap().value.display(),
            "#N/A",
            "足りない席が埋まっていない"
        );
    }

    #[test]
    fn the_read_only_recommendation_round_trips() {
        // **鍵ではなくお願い。** password は書かない(掛けた振りをしない)
        let mut b = Book::new();
        b.sheets[0].set(Pos::parse("A1").unwrap(), Cell::input("x"));
        b.read_only_rec = true;
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("書けない");
        let bytes = buf.into_inner();
        let wb = {
            let mut z = zip::ZipArchive::new(Cursor::new(bytes.clone())).unwrap();
            let mut f = z.by_name("xl/workbook.xml").unwrap();
            let mut out = String::new();
            std::io::Read::read_to_string(&mut f, &mut out).unwrap();
            out
        };
        assert!(wb.contains(r#"readOnlyRecommended="1""#), "勧めが書かれていない");
        assert!(!wb.contains("workbookPassword"), "掛けてもいない鍵を書いた");
        let (back, _) = read(Cursor::new(bytes)).expect("読めない");
        assert!(back.read_only_rec, "勧めが往復しない");

        // 外したら消える(残ると開くたびに言い続ける)
        let mut b2 = back;
        b2.read_only_rec = false;
        let mut buf2 = Cursor::new(Vec::new());
        write(&b2, &mut buf2).expect("書けない");
        let (back2, _) = read(Cursor::new(buf2.into_inner())).expect("読めない");
        assert!(!back2.read_only_rec, "外したのに残っている");
    }

    #[test]
    fn a_name_is_scoped_to_a_sheet_only_when_it_exists_on_two() {
        // **付けないと「ブック全体の名前が2つ」になって開けないファイルに
        // なる。全部に付けるとブック全体の名前がシート限定に落ちる**
        let mut b = Book::new();
        b.sheets.push(book::Sheet::new("Sheet2"));
        b.sheets[0].set(Pos::parse("A1").unwrap(), Cell::input("x"));
        b.sheets[1].set(Pos::parse("A1").unwrap(), Cell::input("y"));
        b.sheets[0].names.push(book::DefinedName::new("売上", "A1:A3"));
        b.sheets[1].names.push(book::DefinedName::new("売上", "A1:A5")); // 同じ名前
        b.sheets[0].names.push(book::DefinedName::new("税率", "B1")); // こちらは1枚だけ

        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("書けない");
        let bytes = buf.into_inner();
        let wb = {
            let mut z = zip::ZipArchive::new(Cursor::new(bytes.clone())).unwrap();
            let mut f = z.by_name("xl/workbook.xml").unwrap();
            let mut out = String::new();
            std::io::Read::read_to_string(&mut f, &mut out).unwrap();
            out
        };
        assert_eq!(wb.matches(r#"name="売上""#).count(), 2, "重なった名前が両方書かれていない");
        assert_eq!(
            wb.matches(r#"name="売上" localSheetId="#).count(),
            2,
            "重なった名前にシート限定の印が付いていない"
        );
        assert!(
            wb.contains(r#"name="税率">"#),
            "1枚だけの名前にまで印が付いた(ブック全体の名前が壊れる)"
        );
        // 読み返しても両方が元のシートに戻る
        let (back, _) = read(Cursor::new(bytes)).expect("読めない");
        assert_eq!(back.sheets[0].names.iter().filter(|d| d.name == "売上").count(), 1);
        assert_eq!(back.sheets[1].names.iter().filter(|d| d.name == "売上").count(), 1);
    }

    #[test]
    fn a_template_differs_only_in_its_declaration_and_still_reads() {
        let mut b = Book::new();
        b.sheets[0].set(Pos::parse("A1").unwrap(), Cell::input("見積書"));
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("書けない");
        let x = buf.into_inner();
        let t = to_template(&x).expect("型紙にできない");
        // 宣言が型紙になっている
        let ct = {
            let mut z = zip::ZipArchive::new(Cursor::new(t.clone())).unwrap();
            let mut f = z.by_name("[Content_Types].xml").unwrap();
            let mut out = String::new();
            std::io::Read::read_to_string(&mut f, &mut out).unwrap();
            out
        };
        assert!(ct.contains("spreadsheetml.template.main+xml"), "型紙の宣言が無い");
        assert!(!ct.contains("spreadsheetml.sheet.main+xml"), "ブックの宣言が残っている");
        // **中身は同じ** — 型紙もこちらで開けること
        let (back, _) = read(Cursor::new(t)).expect("型紙が読めない");
        assert_eq!(
            back.sheets[0].get(Pos::parse("A1").unwrap()).unwrap().value.display(),
            "見積書"
        );
    }

    #[test]
    fn saving_to_an_xltx_writes_the_template_type_and_an_xlsx_after_it_the_workbook_type() {
        let mut b = Book::new();
        b.sheets[0].set(Pos::parse("A1").unwrap(), Cell::input("見積書"));
        let ct_of = |bytes: Vec<u8>| {
            let mut z = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
            let mut out = String::new();
            std::io::Read::read_to_string(&mut z.by_name("[Content_Types].xml").unwrap(), &mut out).unwrap();
            out
        };
        let mut tmpl = Cursor::new(Vec::new());
        {
            let _target = book::macros::TargetGuard::new(std::path::Path::new("見積書.xltx"));
            write(&b, &mut tmpl).expect("writes");
        }
        let tmpl = tmpl.into_inner();
        assert!(ct_of(tmpl.clone()).contains("spreadsheetml.template.main+xml"));
        // The template is the original of a workbook saved under a workbook name
        let (back, _) = read(Cursor::new(tmpl.clone())).expect("a template reads");
        assert_eq!(back.sheets[0].get(Pos::parse("A1").unwrap()).unwrap().value.display(), "見積書");
        let mut plain = Cursor::new(Vec::new());
        {
            let _target = book::macros::TargetGuard::new(std::path::Path::new("見積書.xlsx"));
            write_with(&back, Some(Cursor::new(tmpl)), &mut plain).expect("writes");
        }
        let ct = ct_of(plain.into_inner());
        assert!(ct.contains("spreadsheetml.sheet.main+xml") && !ct.contains("template.main"), "{ct}");
    }

    #[test]
    fn fit_to_paper_and_vertical_page_breaks_round_trip() {
        let mut b = Book::new();
        b.sheets[0].set(Pos::parse("A1").unwrap(), Cell::input("x"));
        b.sheets[0].fit_to_w = Some(1);
        b.sheets[0].fit_to_h = None; // 横だけ合わせる(縦は何枚でもよい)
        b.sheets[0].col_breaks = vec![3, 7];
        b.sheets[0].row_breaks = vec![20];
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("書けない");
        buf.set_position(0);
        let (back, _) = read(buf).expect("読めない");
        let sh = &back.sheets[0];
        assert_eq!(sh.fit_to_w, Some(1), "横の枚数が往復しない");
        assert_eq!(sh.fit_to_h, None, "「合わせない」(0)が枚数に化けた");
        // **縦と横を取り違えない。** どちらも <brk> なので混ざりやすい
        assert_eq!(sh.col_breaks, vec![3, 7], "縦の改ページが往復しない");
        assert_eq!(sh.row_breaks, vec![20], "横の改ページに縦が混ざった");
    }
}

#[cfg(test)]
mod shape_roundtrip_tests {
    use super::*;
    use book::SheetShape;

    /// **グラフは持たないが、黙って捨てない。**
    ///
    /// officework はグラフの模型を持たない — 描くのは matplotlib で、
    /// 出来上がりは画像として置く(発注者確定)。だから系列も軸も読まない。
    ///
    /// だが 2026-08-11 まで、`graphicFrame` は**見てすらいなかった**
    /// (`grep graphicFrame` で 0 件)。他人の作ったグラフ入りの帳票を開くと、
    /// **出ないだけでなく、出なかったとも言わなかった** — 家訓に反する。
    ///
    /// **「持たない」と「黙って捨てる」は別のこと。** リッチテキストで
    /// 同じ区別をしたのと同じ形。保存では原本の drawing がそのまま
    /// 持ち越されるので、**壊れはしない。**
    #[test]
    fn charts_are_not_read_but_are_logged() {
        let b = Book::new();
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("書けない");
        // 図形の入った drawing を差し込む。**グラフの入れ物だけ**入れて、
        // 中身(系列・軸)は空にしてある — 読み手はそこへ入らない
        let mut z = zip::ZipArchive::new(Cursor::new(buf.get_ref().clone())).unwrap();
        let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
        use std::io::{Read as _, Write as _};
        let mut patched = false;
        for i in 0..z.len() {
            let mut f = z.by_index(i).unwrap();
            let name = f.name().to_string();
            let mut body = Vec::new();
            f.read_to_end(&mut body).unwrap();
            if name.ends_with("sheet1.xml") {
                let t = String::from_utf8(body).unwrap();
                let t = t.replace("</worksheet>", r#"<drawing r:id="rIdD"/></worksheet>"#);
                patched = true;
                body = t.into_bytes();
            }
            w.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            w.write_all(&body).unwrap();
        }
        assert!(patched, "型紙を差す先が無い(書き出しの形が変わった)");
        const XDR: &str = "http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing";
        const A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
        const PKG: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
        const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
        for (name, body) in [
            (
                "xl/worksheets/_rels/sheet1.xml.rels",
                format!(
                    r#"<Relationships xmlns="{PKG}"><Relationship Id="rIdD" Type="{REL}/drawing" Target="../drawings/drawing1.xml"/></Relationships>"#
                ),
            ),
            (
                "xl/drawings/drawing1.xml",
                format!(
                    r#"<xdr:wsDr xmlns:xdr="{XDR}" xmlns:a="{A}"><xdr:twoCellAnchor>
                    <xdr:from><xdr:col>1</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>1</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from>
                    <xdr:to><xdr:col>6</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>12</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to>
                    <xdr:graphicFrame><xdr:nvGraphicFramePr><xdr:cNvPr id="2" name="売上"/></xdr:nvGraphicFramePr>
                    <a:graphic><a:graphicData/></a:graphic></xdr:graphicFrame><xdr:clientData/>
                    </xdr:twoCellAnchor></xdr:wsDr>"#
                ),
            ),
        ] {
            w.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            w.write_all(body.as_bytes()).unwrap();
        }
        let out = w.finish().unwrap();
        let (back, rep) = read(Cursor::new(out.into_inner())).expect("読めない");

        assert!(back.sheets[0].shapes.is_empty(), "グラフを図形として読んでしまった");
        assert!(back.sheets[0].images.is_empty(), "グラフを画像として読んでしまった");
        assert!(
            rep.unsupported.iter().any(|(w, n)| w.contains("グラフ") && *n == 1),
            "**グラフが黙って消えた** — 帳簿: {:?}",
            rep.unsupported
        );
    }

    #[test]
    fn an_inserted_shape_round_trips() {
        let mut b = Book::new();
        b.sheets[0].set(Pos::parse("A1").unwrap(), Cell::input("x"));
        b.sheets[0].shapes_new.push(SheetShape {
            at: Pos::new(1, 2),
            width_px: 160.0,
            height_px: 100.0,
            kind: "rightArrow".into(),
            fill: Some("FFF2CC".into()),
            line: Some("1B6E3C".into()),
            ..Default::default()
        });
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("書けない");
        buf.set_position(0);
        let (back, _) = read(buf).expect("読めない");
        let back = crate::xlsx::tests::as_received(back);
        let sp = &back.sheets[0].shapes;
        assert_eq!(sp.len(), 1, "図形が往復しない");
        assert_eq!(sp[0].kind, "rightArrow");
        assert_eq!(sp[0].at, Pos::new(1, 2));
        assert_eq!(sp[0].fill.as_deref(), Some("FFF2CC"));
        assert_eq!(sp[0].line.as_deref(), Some("1B6E3C"), "線の色が塗りと混ざった");
        assert!((sp[0].width_px - 160.0).abs() < 1.0);
        assert!(back.sheets[0].shapes_new.is_empty());
    }

    /// `<a:noFill/>` of the shape itself holds against the references of its style, for the fill and
    /// the line, and only for that shape of a group
    #[test]
    fn no_line_of_a_shape_holds_against_its_style() {
        let xdr = "http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing";
        let a = "http://schemas.openxmlformats.org/drawingml/2006/main";
        let style = r#"<xdr:style><a:lnRef idx="3"><a:srgbClr val="FFFFFF"/></a:lnRef><a:fillRef idx="1"><a:srgbClr val="4472C4"/></a:fillRef><a:effectRef idx="0"><a:srgbClr val="000000"/></a:effectRef><a:fontRef idx="minor"><a:srgbClr val="FFFFFF"/></a:fontRef></xdr:style>"#;
        let sp = |n: &str, look: &str| format!(r#"<xdr:sp><xdr:nvSpPr><xdr:cNvPr id="2" name="{n}"/><xdr:cNvSpPr/></xdr:nvSpPr><xdr:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="952500" cy="952500"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom>{look}</xdr:spPr>{style}</xdr:sp>"#);
        let three = [sp("a", "<a:ln><a:noFill/></a:ln>"), sp("b", "<a:noFill/>"), sp("c", "")];
        let from = r#"<xdr:from><xdr:col>0</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>0</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:ext cx="952500" cy="952500"/>"#;
        let alone: String = three.iter().map(|s| format!("<xdr:oneCellAnchor>{from}{s}</xdr:oneCellAnchor>")).collect();
        let group = format!(r#"<xdr:oneCellAnchor>{from}<xdr:grpSp><xdr:nvGrpSpPr><xdr:cNvPr id="1" name="g"/><xdr:cNvGrpSpPr/></xdr:nvGrpSpPr><xdr:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="952500" cy="952500"/><a:chOff x="0" y="0"/><a:chExt cx="952500" cy="952500"/></a:xfrm></xdr:grpSpPr>{}</xdr:grpSp></xdr:oneCellAnchor>"#, three.concat());
        for body in [alone, group] {
            let got: Vec<(bool, bool)> = parse_drawing_anchors(&format!(r#"<xdr:wsDr xmlns:xdr="{xdr}" xmlns:a="{a}">{body}</xdr:wsDr>"#))
                .iter()
                .map(|g| match &g.5 {
                    DrawKind::Shape(s) => (s.fill.is_some(), s.line.is_some()),
                    _ => panic!("not a shape"),
                })
                .collect();
            assert_eq!(got, [(true, false), (false, true), (true, true)]);
        }
    }

    /// A print area of whole columns or whole rows is one of the model and stays as it was written
    #[test]
    fn a_print_area_of_whole_columns_round_trips() {
        let area = |v: &str| parse_print_area(&format!(r#"<definedName name="_xlnm.Print_Area" localSheetId="0">{v}</definedName>"#));
        let last = book::Pos::new(1_048_575, 9);
        assert_eq!(area("'1 月'!$A:$J"), Some((0, vec![(book::Pos::new(0, 0), last)])));
        assert_eq!(area("S!$2:$5"), Some((0, vec![(book::Pos::new(1, 0), book::Pos::new(4, 16_383))])));
        let mut b = Book::new();
        b.sheets[0].name = "S".into();
        b.sheets[0].print_areas = vec![(book::Pos::new(0, 0), last)];
        assert!(crate::xlsx::write::defined_names_xml(&b).contains(">'S'!$A:$J<"), "{}", crate::xlsx::write::defined_names_xml(&b));
        b.sheets[0].print_areas = vec![(book::Pos::new(1, 0), book::Pos::new(4, 16_383))];
        assert!(crate::xlsx::write::defined_names_xml(&b).contains(">'S'!$2:$5<"));
    }

    /// The anchor of a shape turned on its side holds the turned box (as Excel writes it); the shape
    /// stands about the middle of that box, and a move or a new size is written the same way
    #[test]
    fn a_shape_on_its_side_stands_in_the_box_of_its_anchor() {
        let xdr = "http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing";
        let a = "http://schemas.openxmlformats.org/drawingml/2006/main";
        // 600 by 100 px, turned by 270 degrees: 100 px wide and 600 px high from (10, 20)
        let xml = format!(r#"<xdr:wsDr xmlns:xdr="{xdr}" xmlns:a="{a}"><xdr:twoCellAnchor><xdr:from><xdr:col>0</xdr:col><xdr:colOff>95250</xdr:colOff><xdr:row>0</xdr:row><xdr:rowOff>190500</xdr:rowOff></xdr:from><xdr:to><xdr:col>1</xdr:col><xdr:colOff>400000</xdr:colOff><xdr:row>30</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to><xdr:sp><xdr:nvSpPr><xdr:cNvPr id="2" name="t"/><xdr:cNvSpPr/></xdr:nvSpPr><xdr:spPr><a:xfrm rot="16200000"><a:off x="0" y="0"/><a:ext cx="5715000" cy="952500"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></xdr:spPr></xdr:sp><xdr:clientData/></xdr:twoCellAnchor></xdr:wsDr>"#);
        let px = |v: i64| v as f32 / 9525.0;
        let got = parse_drawing_anchors(&xml);
        assert_eq!((px(got[0].1), px(got[0].2), px(got[0].3), px(got[0].4)), (10.0 - 250.0, 20.0 + 250.0, 600.0, 100.0));
        let DrawKind::Shape(s) = &got[0].5 else { panic!("not a shape") };
        let mut b = Book::new();
        let mut s = book::SheetShape { dx_px: -240.0, dy_px: 270.0, width_px: 600.0, height_px: 100.0, ..(**s).clone() };
        assert_eq!((s.to, s.anchor_box()), (None, (10.0, 20.0, 100.0, 600.0)));
        s.line = Some("000000".into());
        b.sheets[0].shapes_new.push(s);
        let mut buf = Cursor::new(Vec::new());
        crate::xlsx::write(&b, &mut buf).unwrap();
        let (r, _) = crate::xlsx::read(Cursor::new(buf.into_inner())).unwrap();
        let t = &r.sheets[0].shapes_new[0];
        assert_eq!((t.at, t.width_px, t.height_px, t.rot), (book::Pos::new(0, 0), 600.0, 100.0, 270.0));
        assert!((t.dx_px + 240.0).abs() < 0.1 && (t.dy_px - 270.0).abs() < 0.1, "{} {}", t.dx_px, t.dy_px);
    }

    /// A free form of Excel is filled, alone and in a group, and stays so when it is written
    #[test]
    fn a_free_form_is_filled_also_in_a_group() {
        let xdr = "http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing";
        let a = "http://schemas.openxmlformats.org/drawingml/2006/main";
        let form = r#"<xdr:sp><xdr:nvSpPr><xdr:cNvPr id="2" name="花"/><xdr:cNvSpPr/></xdr:nvSpPr><xdr:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="952500" cy="952500"/></a:xfrm><a:custGeom><a:avLst/><a:pathLst><a:path w="100" h="100"><a:moveTo><a:pt x="0" y="0"/></a:moveTo><a:lnTo><a:pt x="100" y="0"/></a:lnTo><a:lnTo><a:pt x="50" y="100"/></a:lnTo><a:close/></a:path></a:pathLst></a:custGeom><a:solidFill><a:srgbClr val="BA6ECB"/></a:solidFill><a:ln><a:noFill/></a:ln></xdr:spPr></xdr:sp>"#;
        let from = r#"<xdr:from><xdr:col>0</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>0</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:ext cx="952500" cy="952500"/>"#;
        let group = format!(r#"<xdr:grpSp><xdr:nvGrpSpPr><xdr:cNvPr id="1" name="g"/><xdr:cNvGrpSpPr/></xdr:nvGrpSpPr><xdr:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="952500" cy="952500"/><a:chOff x="0" y="0"/><a:chExt cx="952500" cy="952500"/></a:xfrm></xdr:grpSpPr>{form}{form}</xdr:grpSp>"#);
        let xml = format!(r#"<xdr:wsDr xmlns:xdr="{xdr}" xmlns:a="{a}"><xdr:oneCellAnchor>{from}{form}</xdr:oneCellAnchor><xdr:oneCellAnchor>{from}{group}</xdr:oneCellAnchor></xdr:wsDr>"#);
        let got = parse_drawing_anchors(&xml);
        assert_eq!(got.len(), 3);
        for d in got {
            let DrawKind::Shape(s) = d.5 else { panic!("not a shape") };
            assert_eq!((s.kind.as_str(), s.points.len(), s.fill.as_deref()), ("path", 4, Some("BA6ECB")));
            assert!(!crate::xlsx::write::shape_xml(&s, 2, None).contains(r#"fill="none""#));
        }
    }

    /// The arrow heads and the dash of a line come back
    #[test]
    fn the_ends_of_a_line_round_trip() {
        let ends = book::ends::from_text("oval,sm,lg triangle");
        let mut b = Book::new();
        b.sheets[0].shapes_new.push(SheetShape {
            width_px: 160.0, height_px: 100.0, kind: "straightConnector1".into(), line: Some("1B6E3C".into()),
            dash: Some("dash".into()), ends, ..Default::default()
        });
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).unwrap();
        buf.set_position(0);
        let back = crate::xlsx::tests::as_received(read(buf).unwrap().0);
        let sp = &back.sheets[0].shapes[0];
        assert_eq!((sp.ends, sp.dash.as_deref()), (ends, Some("dash")));
    }

    /// An empty row keeps its own height
    #[test]
    fn an_empty_row_keeps_its_height() {
        let mut b = Book::new();
        b.sheets[0].set(Pos::parse("A3").unwrap(), Cell::input("x"));
        b.sheets[0].row_height.insert(0, 12.0);
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("書けない");
        buf.set_position(0);
        let (back, _) = read(buf).expect("読めない");
        assert_eq!(back.sheets[0].row_height.get(&0), Some(&12.0), "the empty row lost its height");
    }

    /// A shape that was read (from an adoc book, say) is written when no
    /// original file is there to carry it
    #[test]
    fn read_shapes_are_written_without_an_original() {
        let mut b = Book::new();
        b.sheets[0].set(Pos::parse("A1").unwrap(), Cell::input("x"));
        b.sheets[0].shapes.push(SheetShape {
            at: Pos::new(1, 1),
            width_px: 120.0,
            height_px: 80.0,
            kind: "rect".into(),
            text: Some("写真".into()),
            ..Default::default()
        });
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("書けない");
        buf.set_position(0);
        let (back, _) = read(buf).expect("読めない");
        let back = crate::xlsx::tests::as_received(back);
        let sp = &back.sheets[0].shapes;
        assert_eq!(sp.len(), 1, "the read shape was not written");
        assert_eq!(sp[0].text.as_deref(), Some("写真"));
    }

    #[test]
    fn rotation_flip_line_width_opacity_and_shadow_round_trip() {
        let mut b = Book::new();
        b.sheets[0].set(Pos::parse("A1").unwrap(), Cell::input("x"));
        b.sheets[0].shapes_new.push(SheetShape {
            at: Pos::new(1, 1),
            width_px: 120.0,
            height_px: 80.0,
            kind: "roundRect".into(),
            fill: Some("FFF2CC".into()),
            line: Some("1B6E3C".into()),
            rot: 30.0,
            flip_h: true,
            line_w: 3.0,
            alpha: 0.5,
            shadow: true,
            ..Default::default()
        });
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("書けない");
        buf.set_position(0);
        let (back, _) = read(buf).expect("読めない");
        let back = crate::xlsx::tests::as_received(back);
        let sp = &back.sheets[0].shapes;
        assert_eq!(sp.len(), 1, "図形が往復しない");
        assert!((sp[0].rot - 30.0).abs() < 0.01, "回転が往復しない: {}", sp[0].rot);
        assert!(sp[0].flip_h && !sp[0].flip_v, "反転が往復しない");
        assert!((sp[0].line_w - 3.0).abs() < 0.01, "線幅が往復しない: {}", sp[0].line_w);
        assert!((sp[0].alpha - 0.5).abs() < 0.01, "不透明度が往復しない: {}", sp[0].alpha);
        assert!(sp[0].shadow, "影が往復しない");
        // 影の色や alpha が塗り・線に化けていない
        assert_eq!(sp[0].fill.as_deref(), Some("FFF2CC"));
        assert_eq!(sp[0].line.as_deref(), Some("1B6E3C"));
        // 素の図形は既定のまま(余計な性質が付かない)
        let mut b2 = Book::new();
        b2.sheets[0].set(Pos::parse("A1").unwrap(), Cell::input("x"));
        b2.sheets[0].shapes_new.push(SheetShape {
            at: Pos::new(0, 0),
            width_px: 100.0,
            height_px: 50.0,
            kind: "rect".into(),
            line: Some("1B6E3C".into()),
            ..Default::default()
        });
        let mut buf2 = Cursor::new(Vec::new());
        write(&b2, &mut buf2).expect("書けない");
        buf2.set_position(0);
        let (back2, _) = read(buf2).expect("読めない");
        let back2 = crate::xlsx::tests::as_received(back2);
        let q = &back2.sheets[0].shapes[0];
        assert!(q.rot == 0.0 && !q.flip_h && !q.flip_v && !q.shadow);
        assert!((q.alpha - 1.0).abs() < 0.01 && (q.line_w - 1.5).abs() < 0.01);
    }
}

#[cfg(test)]
mod textbox_spark_roundtrip_tests {
    use super::*;
    use book::SheetShape;

    #[test]
    fn shapes_with_text_and_polylines_round_trip() {
        let mut b = Book::new();
        b.sheets[0].set(Pos::parse("A1").unwrap(), Cell::input("x"));
        b.sheets[0].shapes_new.push(SheetShape {
            at: Pos::new(0, 5),
            width_px: 200.0,
            height_px: 80.0,
            kind: "rect".into(),
            line: Some("7F7F7F".into()),
            text: Some("注意: 締切は8/10 <厳守>".into()),
            ..Default::default()
        });
        b.sheets[0].shapes_new.push(SheetShape {
            at: Pos::new(3, 5),
            width_px: 108.0,
            height_px: 24.0,
            kind: "spark".into(),
            line: Some("1B6E3C".into()),
            points: vec![book::PathPoint::at(0.0, 1.0), book::PathPoint::at(0.5, 0.0), book::PathPoint::at(1.0, 0.6)],
            ..Default::default()
        });
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("書けない");
        buf.set_position(0);
        let (back, _) = read(buf).expect("読めない");
        let back = crate::xlsx::tests::as_received(back);
        let sp = &back.sheets[0].shapes;
        assert_eq!(sp.len(), 2, "図形が往復しない: {sp:?}");
        let tb = sp.iter().find(|s| s.kind == "rect").expect("文字箱が無い");
        assert_eq!(tb.text.as_deref(), Some("注意: 締切は8/10 <厳守>"), "文字が化けた");
        let sk = sp.iter().find(|s| s.kind == "spark").expect("折れ線が無い");
        assert_eq!(sk.points.len(), 3);
        assert!((sk.points[1].at.0 - 0.5).abs() < 0.01 && sk.points[1].at.1.abs() < 0.01);
    }
}

#[cfg(test)]
mod style_keep_tests {
    use super::*;

    /// `<c r=… s=…>` の対応表(セル → 書式索引)を抜く
    fn smap(xml: &str) -> std::collections::BTreeMap<String, String> {
        let mut m = std::collections::BTreeMap::new();
        for part in xml.split("<c ").skip(1) {
            // 頭に空白を足して、最初の属性も「 名前="」で引けるようにする
            let tag = format!(" {}", &part[..part.find('>').unwrap_or(0)]);
            let g = |k: &str| {
                tag.split(&format!(" {k}=\""))
                    .nth(1)
                    .and_then(|r| r.split('"').next())
                    .map(str::to_string)
            };
            if let (Some(r), Some(s)) = (g("r"), g("s")) {
                m.insert(r, s);
            }
        }
        m
    }

    fn part(zip_bytes: &[u8], name: &str) -> String {
        let mut z = zip::ZipArchive::new(Cursor::new(zip_bytes.to_vec())).unwrap();
        let mut s = String::new();
        use std::io::Read as _;
        z.by_name(name).unwrap().read_to_string(&mut s).unwrap();
        s
    }

    /// **実物の様式を開いて保存しただけなら、書式は1字も変わらない。**
    /// styles.xml は据え置き、セルの書式索引も原本のまま
    /// (勝手な書式設定をするな — 発注者 2026-08-06)。
    /// 様式が無い環境では黙って飛ばす
    #[test]
    fn saving_a_real_template_leaves_the_style_table_alone() {
        let src = std::path::Path::new(
            "/mnt/sdb/home/dev/ドキュメント/機構/yoryou-yoshiki/実施要領様式7_提案見積書.xlsx",
        );
        let Ok(bytes) = std::fs::read(src) else { return };
        let (book, _) = read(Cursor::new(bytes.clone())).unwrap();
        let mut out = Cursor::new(Vec::new());
        write_with(&book, Some(Cursor::new(bytes.clone())), &mut out).unwrap();
        let out = out.into_inner();
        assert_eq!(
            part(&bytes, "xl/styles.xml"),
            part(&out, "xl/styles.xml"),
            "開いて保存しただけで styles.xml が変わった"
        );
        // セルの書式索引も原本のまま(消えたセルも無い)
        let orig = smap(&part(&bytes, "xl/worksheets/sheet1.xml"));
        let now = smap(&part(&out, "xl/worksheets/sheet1.xml"));
        for (r, s) in &orig {
            assert_eq!(now.get(r), Some(s), "セル {r} の書式索引が変わった");
        }
    }

    /// 書式を1つ触ったら、原本の表はそのままで**末尾に追記**される
    #[test]
    fn a_touched_style_is_taken_as_an_append() {
        let src = std::path::Path::new(
            "/mnt/sdb/home/dev/ドキュメント/機構/yoryou-yoshiki/実施要領様式7_提案見積書.xlsx",
        );
        let Ok(bytes) = std::fs::read(src) else { return };
        let (mut book, _) = read(Cursor::new(bytes.clone())).unwrap();
        // A1 を太字にする(書式を1つだけ触る)
        let p = Pos::parse("A1").unwrap();
        let mut c = book.sheets[0].get(p).cloned().unwrap_or_default();
        c.fmt.bold = true;
        book.sheets[0].set(p, c);
        let mut out = Cursor::new(Vec::new());
        write_with(&book, Some(Cursor::new(bytes.clone())), &mut out).unwrap();
        let out = out.into_inner();
        let orig_styles = part(&bytes, "xl/styles.xml");
        let now_styles = part(&out, "xl/styles.xml");
        // 原本の cellXfs の中身がそっくり残っている(据え置き+追記)
        let orig_xfs = {
            let a = orig_styles.find("<cellXfs").unwrap();
            let a = a + orig_styles[a..].find('>').unwrap() + 1;
            let b = orig_styles.find("</cellXfs>").unwrap();
            orig_styles[a..b].to_string()
        };
        assert!(
            now_styles.contains(&orig_xfs),
            "原本の xf が書き換わった(追記でなく作り直しになっている)"
        );
        // 触っていないセルの索引は変わらない
        let orig_map = smap(&part(&bytes, "xl/worksheets/sheet1.xml"));
        let now_map = smap(&part(&out, "xl/worksheets/sheet1.xml"));
        for (r, s) in &orig_map {
            if r == "A1" {
                continue;
            }
            assert_eq!(now_map.get(r), Some(s), "触っていないセル {r} の索引が動いた");
        }
    }
}

#[cfg(test)]
mod script_roundtrip_tests {
    use super::*;

    #[test]
    fn the_workbook_holds_no_functions_or_procedures() {
        // 発注者確定 2026-08-09: データとプログラムを1つのファイルにしない。
        // 関数(UDF)も手続きも plugins の .py にある — ブックは何も運ばない
        let mut b = Book::new();
        b.sheets[0].set(Pos::parse("A1").unwrap(), Cell::input("x"));
        b.scripts.push((
            "関数集計".into(),
            "def 集計(x):\n    return 1 < 2 and x".into(),
        ));
        b.scripts.push(("取り込み".into(), "print('手続き')".into()));
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("書けない");
        buf.set_position(0);
        let (back, _) = read(buf).expect("読めない");
        assert!(back.scripts.is_empty(), "コードがブックに残った(ファイルが実行の起点になる)");
    }

    #[test]
    fn macro_code_in_an_old_workbook_reads_is_reported_and_is_dropped_on_save() {
        // 黙って落とさない: 開くときに報告し、@export で取り出せる状態にはする
        let mut old = Book::new();
        old.scripts.push(("関数集計".into(), "def 集計(x):\n    return 1 < 2 and x".into()));
        // 古い形の xlsx を手で組む(いまの write はもう joPython を書かないため)
        let mut buf = Cursor::new(Vec::new());
        write(&old, &mut buf).expect("書けない");
        buf.set_position(0);
        let with_py = add_jopython_to_old(buf.into_inner(), &old.scripts);

        let (back, rep) = read(Cursor::new(with_py.clone())).expect("読めない");
        assert_eq!(back.scripts.len(), 1, "古いブックのコードが読めない(@export できない)");
        assert!(back.scripts[0].1.contains("1 < 2"), "コードの逃がしが壊れた");
        assert!(
            rep.unsupported.iter().any(|(n, _)| n.contains("ブックに載っていた Python")),
            "黙って落とした(報告が無い): {:?}",
            rep.unsupported
        );
        // 保存し直すと消える(原本を渡しても持ち越さない)
        let mut buf2 = Cursor::new(Vec::new());
        write_with(&back, Some(Cursor::new(with_py)), &mut buf2).expect("書けない");
        buf2.set_position(0);
        let (b3, _) = read(buf2).expect("読めない");
        assert!(b3.scripts.is_empty(), "保存し直してもコードが残った");
    }

    /// 試験のための小道具 — zip に xl/joPython.xml を足した「古い形」を作る
    #[allow(non_snake_case)]
    fn add_jopython_to_old(bytes: Vec<u8>, scripts: &[(String, String)]) -> Vec<u8> {
        let mut zip_in = zip::ZipArchive::new(Cursor::new(bytes)).expect("zip が読めない");
        let mut out = Cursor::new(Vec::new());
        {
            let mut zw = zip::ZipWriter::new(&mut out);
            let opts: zip::write::FileOptions<()> =
                zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Deflated);
            for i in 0..zip_in.len() {
                let mut f = zip_in.by_index(i).expect("項目が読めない");
                let name = f.name().to_string();
                let mut v = Vec::new();
                f.read_to_end(&mut v).expect("中身が読めない");
                zw.start_file(name, opts).expect("書けない");
                zw.write_all(&v).expect("書けない");
            }
            let mut sx = String::from(
                "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<joPython>",
            );
            for (n, code) in scripts {
                sx.push_str(&format!("<script name=\"{}\">{}</script>", esc(n), esc(code)));
            }
            sx.push_str("</joPython>");
            zw.start_file("xl/joPython.xml", opts).expect("書けない");
            zw.write_all(sx.as_bytes()).expect("書けない");
            zw.finish().expect("閉じられない");
        }
        out.into_inner()
    }

    #[test]
    fn workbook_properties_round_trip() {
        let mut b = Book::new();
        b.sheets[0].set(Pos::parse("A1").unwrap(), Cell::input("x"));
        b.props.creators = vec!["サンプル商事".into()];
        b.props.title = "見積 <2026>".into();
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("書けない");
        buf.set_position(0);
        let (back, _) = read(buf).expect("読めない");
        assert_eq!(back.props.creators, ["サンプル商事"], "作成者が往復しない");
        assert_eq!(back.props.title, "見積 <2026>", "逃がしが往復しない");
        assert_eq!(back.props.subject, "", "空欄は空欄のまま");
    }

    #[test]
    fn shape_offsets_round_trip() {
        let mut b = Book::new();
        b.sheets[0].shapes_new.push(book::SheetShape {
            at: Pos::parse("B2").unwrap(),
            width_px: 100.0,
            height_px: 50.0,
            kind: "rect".into(),
            fill: None,
            line: Some("1B6E3C".into()),
            dx_px: 30.0,
            dy_px: 12.0,
            ..Default::default()
        });
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("書けない");
        buf.set_position(0);
        let (back, _) = read(buf).expect("読めない");
        let back = crate::xlsx::tests::as_received(back);
        let sp = &back.sheets[0].shapes[0];
        assert!((sp.dx_px - 30.0).abs() < 0.2, "colOff が往復しない: {}", sp.dx_px);
        assert!((sp.dy_px - 12.0).abs() < 0.2, "rowOff が往復しない: {}", sp.dy_px);
    }

    #[test]
    fn theme_colors_round_trip_and_follow_a_palette_change() {
        let mut b = Book::new();
        b.theme = book::theme::OFFICE.iter().map(|s| s.to_string()).collect();
        let p = Pos::parse("A1").unwrap();
        let mut c = Cell::input("色");
        // アクセント1(4番)を明るくした色を、由来つきで持つ
        c.fmt.color_theme = Some((4, 400));
        c.fmt.color = Some(book::theme::resolve(&b.theme, 4, 0.4));
        b.sheets[0].set(p, c);
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("書けない");
        buf.set_position(0);
        let (back, _) = read(buf).expect("読めない");
        let f = &back.sheets[0].get(p).unwrap().fmt;
        assert_eq!(f.color_theme, Some((4, 400)), "テーマ由来が往復しない");
        assert_eq!(f.color.as_deref(), Some(book::theme::resolve(&back.theme, 4, 0.4).as_str()), "色が解けない");
        // 配色を変えると、同じ由来から別の色が出る(追従の土台)
        let warm = book::theme::SCHEMES[1].1;
        let after = book::theme::resolve(
            &warm.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
            4,
            0.4,
        );
        assert_ne!(after, f.color.clone().unwrap(), "配色を変えても色が変わらない");
    }

    #[test]
    fn table_objects_and_right_to_left_round_trip() {
        let mut b = Book::new();
        for (r, row) in [["部署", "金額"], ["営業", "100"]].iter().enumerate() {
            for (c, v) in row.iter().enumerate() {
                b.sheets[0].set(Pos::new(r as u32, c as u32), Cell::input(v));
            }
        }
        b.sheets[0].tables.push(book::TableDef {
            name: "売上表".into(),
            a: Pos::new(0, 0),
            b: Pos::new(1, 1),
            totals: true,
            banded_cols: true,
            first_col: true,
            ..Default::default()
        });
        b.sheets[0].rtl = true;
        let p = Pos::parse("A1").unwrap();
        let mut c = b.sheets[0].get(p).cloned().unwrap();
        c.fmt.rtl_text = true;
        b.sheets[0].set(p, c);
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("書けない");
        buf.set_position(0);
        let (back, _) = read(buf).expect("読めない");
        let t = back.sheets[0].tables.first().expect("表が往復しない");
        assert_eq!(t.name, "売上表");
        assert_eq!((t.a, t.b), (Pos::new(0, 0), Pos::new(1, 1)), "範囲が違う");
        assert!(t.header && t.totals && t.first_col && t.banded_cols, "性質が往復しない");
        assert!(back.sheets[0].rtl, "右から左が往復しない");
        assert!(back.sheets[0].get(p).unwrap().fmt.rtl_text, "右横書きが往復しない");
    }

    /// A table header with a line break is written as `_x000a_` in `tableColumn/@name`; a raw
    /// line break becomes a space when the file is read and no longer matches the header cell,
    /// so Excel refuses the file.
    #[test]
    fn a_line_break_in_a_table_header_is_escaped_in_the_column_name() {
        let mut b = Book::new();
        b.sheets[0].set(Pos::new(0, 0), Cell::input("期末\n残高"));
        b.sheets[0].set(Pos::new(1, 0), Cell::input("1"));
        b.sheets[0].tables.push(book::TableDef {
            name: "T".into(),
            a: Pos::new(0, 0),
            b: Pos::new(1, 0),
            ..Default::default()
        });
        let mut buf = Vec::new();
        crate::xlsx::write(&b, Cursor::new(&mut buf)).unwrap();
        let mut z = zip::ZipArchive::new(Cursor::new(&buf)).unwrap();
        let mut t = String::new();
        z.by_name("xl/tables/table1.xml").unwrap().read_to_string(&mut t).unwrap();
        assert!(t.contains(r#"name="期末_x000a_残高""#), "{t}");
    }

    /// Three things that made Excel refuse a saved file (2026-12-16): an `Override` whose
    /// `ContentType` comes first was not found, so a part was declared twice; the text of a
    /// defined name was cut 3 bytes early when workbook.xml starts with a BOM; and a
    /// `vt:vector` custom property was written as `</vt:vector size=".." …>`.
    #[test]
    fn content_types_names_with_a_bom_and_vector_properties_stay_well_formed() {
        let mut b = Book::new();
        b.sheets[0].set(Pos::new(0, 0), Cell::input("a"));
        let mut base = Vec::new();
        crate::xlsx::write(&b, Cursor::new(&mut base)).unwrap();
        let orig = {
            let mut z = zip::ZipArchive::new(Cursor::new(&base)).unwrap();
            let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
            let o: zip::write::FileOptions<'_, ()> = Default::default();
            for i in 0..z.len() {
                let mut f = z.by_index(i).unwrap();
                let name = f.name().to_string();
                let mut text = String::new();
                f.read_to_string(&mut text).unwrap();
                if name == "[Content_Types].xml" {
                    text = text.replace(
                        r#"<Override PartName="/xl/worksheets/sheet1.xml" ContentType="#,
                        r#"<Override ContentType="#,
                    );
                    // ContentType first: PartName comes after the value
                    text = text.replacen(
                        r#"<Override ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>"#,
                        r#"<Override ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml" PartName="/xl/worksheets/sheet1.xml"/>"#,
                        1,
                    );
                }
                if name == "xl/workbook.xml" {
                    text = format!(
                        "\u{feff}{}",
                        text.replace(
                            "</sheets>",
                            r#"</sheets><definedNames><definedName name="Hid" hidden="1">Sheet1!$A$1</definedName></definedNames>"#
                        )
                    );
                }
                out.start_file(name, o).unwrap();
                out.write_all(text.as_bytes()).unwrap();
            }
            out.start_file("docProps/custom.xml", o).unwrap();
            out.write_all(
                br#"<Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/custom-properties" xmlns:vt="http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes"><property fmtid="{D5CDD505-2E9C-101B-9397-08002B2CF9AE}" pid="2" name="V"><vt:vector size="1" baseType="lpwstr"><vt:lpwstr>1.0</vt:lpwstr></vt:vector></property></Properties>"#,
            )
            .unwrap();
            out.finish().unwrap().into_inner()
        };
        let (book, _) = crate::xlsx::read(Cursor::new(&orig)).unwrap();
        let mut out = Vec::new();
        crate::xlsx::write_with(&book, Some(Cursor::new(&orig)), Cursor::new(&mut out)).unwrap();
        let mut z = zip::ZipArchive::new(Cursor::new(&out)).unwrap();
        let mut part = |n: &str| {
            let mut s = String::new();
            z.by_name(n).unwrap().read_to_string(&mut s).unwrap();
            s
        };
        let ct = part("[Content_Types].xml");
        assert_eq!(ct.matches("/xl/worksheets/sheet1.xml").count(), 1, "declared twice: {ct}");
        let wb = part("xl/workbook.xml");
        assert!(
            wb.contains(r#"<definedName name="Hid" hidden="1">Sheet1!$A$1</definedName>"#),
            "{wb}"
        );
        let cu = part("docProps/custom.xml");
        assert!(cu.contains("<vt:vector size=\"1\" baseType=\"lpwstr\"><vt:lpwstr>1.0</vt:lpwstr></vt:vector>"), "{cu}");
    }

    /// The column names of a table without a header row survive a save: formulas refer to a
    /// column by name (`Table[[#Totals],[Name]]`), and a renamed column made Excel refuse the
    /// file.
    #[test]
    fn column_names_of_a_table_without_a_header_row_survive() {
        let mut b = Book::new();
        b.sheets[0].set(Pos::new(0, 0), Cell::input("1"));
        b.sheets[0].set(Pos::new(0, 1), Cell::input("2"));
        b.sheets[0].tables.push(book::TableDef {
            name: "T".into(),
            a: Pos::new(0, 0),
            b: Pos::new(0, 1),
            header: false,
            col_names: vec!["項目".into(), "期間 0".into()],
            ..Default::default()
        });
        let mut buf = Vec::new();
        crate::xlsx::write(&b, Cursor::new(&mut buf)).unwrap();
        let back = crate::xlsx::read(Cursor::new(&buf)).unwrap().0;
        let t = &back.sheets[0].tables[0];
        assert_eq!(t.col_names, vec!["項目".to_string(), "期間 0".to_string()]);
    }

    /// The cells that share a formula (`<f t="shared" si="N"/>`) get the master's formula moved
    /// by their distance from it; they were read as plain values, which lost the formula and
    /// broke the total row of a table.
    #[test]
    fn shared_formulas_are_expanded() {
        let mut b = Book::new();
        b.sheets[0].set(Pos::new(0, 0), Cell::input("1"));
        let mut base = Vec::new();
        crate::xlsx::write(&b, Cursor::new(&mut base)).unwrap();
        let mut z = zip::ZipArchive::new(Cursor::new(&base)).unwrap();
        let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let o: zip::write::FileOptions<'_, ()> = Default::default();
        for i in 0..z.len() {
            let mut f = z.by_index(i).unwrap();
            let name = f.name().to_string();
            let mut text = String::new();
            f.read_to_string(&mut text).unwrap();
            if name == "xl/worksheets/sheet1.xml" {
                let a = text.find("<sheetData").unwrap();
                let e = text.find("</sheetData>").unwrap() + "</sheetData>".len();
                text.replace_range(a..e, r#"<sheetData><row r="1"><c r="A1"><v>1</v></c><c r="B1"><v>2</v></c></row><row r="2"><c r="A2"><f t="shared" ref="A2:B3" si="0">SUM(A1,B$1)</f><v>0</v></c><c r="B2"><f t="shared" si="0"/><v>0</v></c></row><row r="3"><c r="A3"><f t="shared" si="0"/><v>0</v></c></row></sheetData>"#);
            }
            out.start_file(name, o).unwrap();
            out.write_all(text.as_bytes()).unwrap();
        }
        let bytes = out.finish().unwrap().into_inner();
        let (book, _) = crate::xlsx::read(Cursor::new(&bytes)).unwrap();
        let f = |a: &str| book.sheets[0].get(Pos::parse(a).unwrap()).and_then(|c| c.formula.clone());
        assert_eq!(f("A2").as_deref(), Some("SUM(A1,B$1)"));
        assert_eq!(f("B2").as_deref(), Some("SUM(B1,C$1)"));
        assert_eq!(f("A3").as_deref(), Some("SUM(A2,B$1)"));
    }

    /// `definedNames` goes after `externalReferences` (ECMA-376 18.2.27); Excel refuses a
    /// workbook where it comes before.
    #[test]
    fn defined_names_follow_external_references() {
        let wb = r#"<workbook><sheets><sheet name="A" sheetId="1"/></sheets><externalReferences><externalReference r:id="rId3"/></externalReferences><calcPr/></workbook>"#;
        let out = super::patch_defined_names(wb, "<definedNames><definedName name=\"X\">A!$A$1</definedName></definedNames>");
        assert!(out.find("</externalReferences>").unwrap() < out.find("<definedNames>").unwrap(), "{out}");
        assert!(out.find("</definedNames>").unwrap() < out.find("<calcPr").unwrap(), "{out}");
    }

    /// A save keeps the `dxf`s the original styles.xml has, because custom table styles point at
    /// them (`tableStyleElement/@dxfId`, ECMA-376 18.8.40). The `dxf`s of the conditional formats
    /// follow them, and every `dxfId` of the written file points at an existing `dxf`. Replacing
    /// the whole `dxfs` left the table styles with ids out of range and Excel refused the file.
    #[test]
    fn original_dxfs_are_kept_and_ours_follow_them() {
        let mut b = Book::new();
        for (i, v) in ["10", "20"].iter().enumerate() {
            b.sheets[0].set(Pos::new(i as u32, 0), Cell::input(v));
        }
        b.sheets[0].cond.push(book::CondRule {
            range: (Pos::new(0, 0), Pos::new(1, 0)),
            kind: book::CondKind::Dup(false),
            look: book::CondLook { bold: Some(true), ..Default::default() },
        });
        let mut base = Vec::new();
        crate::xlsx::write(&b, Cursor::new(&mut base)).unwrap();
        let rewrite = |src: &[u8], f: &dyn Fn(&str, String) -> String| -> Vec<u8> {
            let mut z = zip::ZipArchive::new(Cursor::new(src)).unwrap();
            let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
            let o: zip::write::FileOptions<'_, ()> = Default::default();
            for i in 0..z.len() {
                let mut file = z.by_index(i).unwrap();
                let name = file.name().to_string();
                let mut buf = Vec::new();
                file.read_to_end(&mut buf).unwrap();
                let text = f(&name, String::from_utf8_lossy(&buf).into_owned());
                out.start_file(name, o).unwrap();
                out.write_all(text.as_bytes()).unwrap();
            }
            out.finish().unwrap().into_inner()
        };
        let part = |src: &[u8], name: &str| -> String {
            let mut z = zip::ZipArchive::new(Cursor::new(src)).unwrap();
            let mut s = String::new();
            z.by_name(name).unwrap().read_to_string(&mut s).unwrap();
            s
        };
        // Give the original three dxfs and a custom table style that uses the last two
        let orig = rewrite(&base, &|name, text| {
            if name != "xl/styles.xml" {
                return text;
            }
            let i = text.find("<dxfs").unwrap();
            let j = text.find("</dxfs>").unwrap() + "</dxfs>".len();
            let mut t = text[..i].to_string();
            t.push_str(r#"<dxfs count="3"><dxf><font><b/></font></dxf><dxf><font><i/></font></dxf><dxf><font><b/><i/></font></dxf></dxfs>"#);
            t.push_str(r#"<tableStyles count="1" defaultTableStyle="Mine" defaultPivotStyle="PivotStyleLight16"><tableStyle name="Mine" pivot="0" count="2"><tableStyleElement type="wholeTable" dxfId="1"/><tableStyleElement type="headerRow" dxfId="2"/></tableStyle></tableStyles>"#);
            t.push_str(&text[j..]);
            t
        });
        let (mut book, _) = crate::xlsx::read(Cursor::new(&orig)).unwrap();
        // A rule whose look is as it was read keeps pointing at its dxf; this one is changed
        book.sheets[0].cond[0].look.color = Some("FF0000".into());
        let mut out = Vec::new();
        crate::xlsx::write_with(&book, Some(Cursor::new(&orig)), Cursor::new(&mut out)).unwrap();
        let styles = part(&out, "xl/styles.xml");
        assert!(styles.contains(r#"<dxfs count="4">"#), "the original dxfs are lost: {styles}");
        assert!(styles.contains(r#"tableStyleElement type="headerRow" dxfId="2""#), "{styles}");
        // The dxf of the rule is the fourth one (id 3), after the three of the original
        let sheet = part(&out, "xl/worksheets/sheet1.xml");
        assert!(sheet.contains(r#"dxfId="3""#), "the rule does not use the dxf after the original ones: {sheet}");
        // Saving again does not add the dxf of the rule a second time: the rule points at
        // the dxf it was read with
        let (book2, _) = crate::xlsx::read(Cursor::new(&out)).unwrap();
        let mut out2 = Vec::new();
        crate::xlsx::write_with(&book2, Some(Cursor::new(&out)), Cursor::new(&mut out2)).unwrap();
        let again = part(&out2, "xl/worksheets/sheet1.xml");
        assert!(again.contains(r#"dxfId="3""#), "{again}");
        assert!(part(&out2, "xl/styles.xml").contains(r#"<dxfs count="4">"#));
    }

    /// **表の様式の名前を決め打ちにしていた。** `<tableStyleInfo name>` を
    /// 読まず、書くときは必ず `TableStyleMedium2`。淡い緑の表を開いて
    /// 保存すると、**黙って青くなっていた**。
    ///
    /// 表そのものの名前(`Table1`)と様式の名前(`TableStyleLight9`)は
    /// 別物で、同じ `name` という綴りなのが罠(2026-08-10)。
    #[test]
    fn the_table_style_name_round_trips() {
        let mut b = Book::new();
        b.sheets[0].set(Pos::new(0, 0), Cell::input("部署"));
        b.sheets[0].set(Pos::new(1, 0), Cell::input("営業"));
        b.sheets[0].tables.push(book::TableDef {
            name: "売上表".into(),
            style: Some("TableStyleLight9".into()),
            a: Pos::new(0, 0),
            b: Pos::new(1, 0),
            ..Default::default()
        });
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("書けない");
        buf.set_position(0);
        let (back, _) = read(buf).expect("読めない");
        let t = back.sheets[0].tables.first().expect("表が往復しない");
        assert_eq!(t.style.as_deref(), Some("TableStyleLight9"), "様式の名前が往復しない");
        assert_eq!(t.name, "売上表", "表の名前と様式の名前を取り違えている");

        // 様式の指定が無い表は、書くときに既定へ落ちる(Excel が新しい表に
        // 付けるもの)。**None のまま書いて属性を欠かすと Excel が開けない**
        let mut b2 = Book::new();
        b2.sheets[0].set(Pos::new(0, 0), Cell::input("あ"));
        b2.sheets[0].tables.push(book::TableDef {
            a: Pos::new(0, 0),
            b: Pos::new(0, 0),
            ..Default::default()
        });
        let mut buf2 = Cursor::new(Vec::new());
        write(&b2, &mut buf2).expect("書けない");
        buf2.set_position(0);
        let (back2, _) = read(buf2).expect("読めない");
        assert_eq!(
            back2.sheets[0].tables[0].style.as_deref(),
            Some("TableStyleMedium2"),
            "指定の無い表が既定に落ちない"
        );
    }

    /// A table whose file gives no style name (`<tableStyleInfo
    /// showRowStripes="1"/>`, as in the invoice template of Excel's
    /// gallery) is drawn without a style, as Excel 16.0.20430 draws it, and
    /// written back without a name. It used to take TableStyleMedium2, blue
    /// over the template's purple, and kept it on a save (2026-10-16)
    /// ECMA-376 18.5.1.3: the total row of a table is written as `totalsRowLabel` and
    /// `totalsRowFunction` of the columns, and read back with the cells it has.
    #[test]
    fn the_total_row_of_a_table_round_trips_as_label_and_function() {
        let mut b = Book::new();
        for (r, row) in [["部署", "金額", "備考"], ["営業", "100", "a"], ["総務", "50", "b"]].iter().enumerate() {
            for (c, v) in row.iter().enumerate() {
                b.sheets[0].set(Pos::new(r as u32, c as u32), Cell::input(v));
            }
        }
        b.sheets[0].tables.push(book::TableDef { name: "表1".into(), a: Pos::new(0, 0), b: Pos::new(2, 2), ..Default::default() });
        typeset::tabledesign::add_total_row(&mut b.sheets[0], Pos::new(0, 0), Pos::new(2, 2));
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("write");
        let mut z = zip::ZipArchive::new(Cursor::new(buf.get_ref().clone())).unwrap();
        let mut xml = String::new();
        z.by_name("xl/tables/table1.xml").unwrap().read_to_string(&mut xml).unwrap();
        assert!(xml.contains(r#"totalsRowCount="1""#), "{xml}");
        assert!(xml.contains(r#"name="部署" totalsRowLabel="合計""#), "label of the first column: {xml}");
        assert!(!xml.contains(r#"name="金額" totalsRowFunction"#), "the middle column stays empty: {xml}");
        assert!(xml.contains(r#"name="備考" totalsRowFunction="count""#), "text column counts: {xml}");
        buf.set_position(0);
        let (back, _) = read(buf).expect("read");
        let s = &back.sheets[0];
        assert_eq!(s.get(Pos::new(3, 0)).unwrap().value.display(), "合計");
        assert_eq!(s.get(Pos::new(3, 2)).unwrap().formula.as_deref().map(|f| f.to_ascii_uppercase()), Some("SUBTOTAL(103,C2:C3)".to_string()));
        assert!(s.tables[0].totals);
    }

    /// Excel keeps the function and the label of a column while the total row is off: they come
    /// back when the row is shown again, and are written again by a save.
    #[test]
    fn what_a_file_keeps_for_a_hidden_total_row_survives() {
        let mut b = Book::new();
        for (r, row) in [["部署", "金額"], ["営業", "100"]].iter().enumerate() {
            for (c, v) in row.iter().enumerate() {
                b.sheets[0].set(Pos::new(r as u32, c as u32), Cell::input(v));
            }
        }
        b.sheets[0].tables.push(book::TableDef {
            name: "表1".into(),
            a: Pos::new(0, 0),
            b: Pos::new(1, 1),
            total_keep: vec![Some("Total".into()), Some("=SUBTOTAL(101,B2:B2)".into())],
            ..Default::default()
        });
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("write");
        let mut z = zip::ZipArchive::new(Cursor::new(buf.get_ref().clone())).unwrap();
        let mut xml = String::new();
        z.by_name("xl/tables/table1.xml").unwrap().read_to_string(&mut xml).unwrap();
        assert!(!xml.contains("totalsRowCount=\"1\""), "{xml}");
        assert!(xml.contains(r#"totalsRowLabel="Total""#) && xml.contains(r#"totalsRowFunction="average""#), "{xml}");
        buf.set_position(0);
        let (back, _) = read(buf).expect("read");
        assert_eq!(back.sheets[0].tables[0].total_keep, vec![Some("Total".to_string()), Some("=SUBTOTAL(101,B2:B2)".to_string())]);
    }

    #[test]
    fn a_table_without_a_style_name_stays_without_a_style() {
        let mut b = Book::new();
        b.sheets[0].set(Pos::new(0, 0), Cell::input("数量"));
        b.sheets[0].set(Pos::new(1, 0), Cell::input("1"));
        b.sheets[0].tables.push(book::TableDef {
            name: "明細".into(),
            style: Some(String::new()),
            a: Pos::new(0, 0),
            b: Pos::new(1, 0),
            header: true,
            banded_rows: true,
            ..Default::default()
        });
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("書けない");
        let mut z = zip::ZipArchive::new(Cursor::new(buf.get_ref().clone())).unwrap();
        let mut xml = String::new();
        z.by_name("xl/tables/table1.xml").unwrap().read_to_string(&mut xml).unwrap();
        assert!(xml.contains("<tableStyleInfo showFirstColumn"), "a name was added: {xml}");
        buf.set_position(0);
        let (back, _) = read(buf).expect("読めない");
        let t = &back.sheets[0].tables[0];
        assert_eq!(t.style.as_deref(), Some(""), "the absent name did not survive");
        assert!(book::table_style::table_look(t, &back.theme, Pos::new(0, 0)).is_none(),
                "a style was drawn for a table without one");
    }

    #[test]
    fn freeze_panes_and_view_settings_round_trip() {
        use book::FreezePane;
        let mut b = Book::new();
        b.sheets[0].set(Pos::parse("A1").unwrap(), Cell::input("見出し"));
        // 見出しの1行と左の1列を止める。右から左と重ねて、同じ sheetView に
        // 両方が載ること(片方が片方を追い出さないこと)も見る
        b.sheets[0].freeze = Some(FreezePane { frozen_rows: 1, frozen_columns: 1 });
        b.sheets[0].rtl = true;
        b.sheets[0].show_gridlines = Some(false);
        b.sheets[0].show_formulas = Some(true);
        b.sheets[0].zoom_scale = Some(85);
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("書けない");
        buf.set_position(0);
        let (back, _) = read(buf).expect("読めない");
        let sh = &back.sheets[0];
        assert_eq!(
            sh.freeze,
            Some(FreezePane { frozen_rows: 1, frozen_columns: 1 }),
            "固定枠が往復しない"
        );
        assert!(sh.rtl, "固定枠と一緒だと右から左が落ちる");
        assert_eq!(sh.show_gridlines, Some(false), "格子線が往復しない");
        assert_eq!(sh.show_formulas, Some(true), "式の表示が往復しない");
        assert_eq!(sh.zoom_scale, Some(85), "表示倍率が往復しない");
    }

    #[test]
    fn the_height_of_an_empty_row_can_be_read() {
        // **`<row r="71" ht="23.1" customHeight="1"/>`** — 高さだけ決めた空行。
        // 帳票では行間の調整に使う。Start の枝にしか置いていなかったので
        // 高さが落ちていた(日銀の資金循環で 115 箇所。2026-08-10)。
        //
        // **同じ形の穴は3度目。** sheetView は Empty の枝にしか無く、
        // docx の `<w:p/>` は Start の枝にしか無かった。**quick-xml で読む所は
        // Start と Empty の両方に置いたかを要素ごとに確かめること**
        let b = Book::new();
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("書けない");
        let mut z = zip::ZipArchive::new(Cursor::new(buf.get_ref().clone())).unwrap();
        let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
        use std::io::{Read as _, Write as _};
        let mut replaced = false;
        for i in 0..z.len() {
            let mut f = z.by_index(i).unwrap();
            let name = f.name().to_string();
            let mut s = Vec::new();
            f.read_to_end(&mut s).unwrap();
            if name.ends_with("sheet1.xml") {
                let t = String::from_utf8(s).unwrap().replace(
                    "<sheetData></sheetData>",
                    r#"<sheetData><row r="3" ht="23.1" customHeight="1"/><row r="5" ht="9" customHeight="1" hidden="1"/></sheetData>"#,
                );
                // **本当に置き換わったかを見る。** 名前で真にすると、
                // 差す先の綴りが変わったときに空振りしたまま緑になる
                // (2026-08-10 に踏んだ — `<sheetData/>` を探していたが
                //  書き出しは `<sheetData></sheetData>` だった)
                replaced = t.contains("<row r=\"3\"");
                s = t.into_bytes();
            }
            w.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            w.write_all(&s).unwrap();
        }
        assert!(replaced, "型紙を差す先が無い(書き出しの形が変わった)");
        let out = w.finish().unwrap();
        let (back, _) = read(Cursor::new(out.into_inner())).expect("読めない");
        let sh = &back.sheets[0];
        assert_eq!(sh.row_height.get(&2), Some(&23.1), "中身の無い行の高さが落ちている");
        assert_eq!(sh.row_height.get(&4), Some(&9.0), "隠した空行の高さも落ちている");
        assert!(sh.row_hidden.contains(&4), "中身の無い行の hidden が落ちている");
    }

    #[test]
    fn a_real_file_with_a_frozen_header_row_reads() {
        // **Excel が書く sheetView は `<selection>` や `<pane>` を抱えるので
        // Start で来る。** Empty でしか見ていなかったので、固定枠だけでなく
        // rtl も実物では読めていなかった — その形を型紙にして押さえる
        let b = Book::new();
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("書けない");
        let mut z = zip::ZipArchive::new(Cursor::new(buf.get_ref().clone())).unwrap();
        let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
        use std::io::{Read as _, Write as _};
        let mut replaced = false;
        for i in 0..z.len() {
            let mut f = z.by_index(i).unwrap();
            let name = f.name().to_string();
            let mut s = Vec::new();
            f.read_to_end(&mut s).unwrap();
            if name.ends_with("sheet1.xml") {
                let t = String::from_utf8(s).unwrap().replace(
                    r#"<sheetViews><sheetView workbookViewId="0"/></sheetViews>"#,
                    r#"<sheetViews><sheetView tabSelected="1" rightToLeft="1" showGridLines="0" zoomScale="85" workbookViewId="0"><pane ySplit="1" topLeftCell="A2" activePane="bottomLeft" state="frozen"/><selection pane="bottomLeft" activeCell="A2" sqref="A2"/></sheetView></sheetViews>"#,
                );
                replaced = true;
                s = t.into_bytes();
            }
            w.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            w.write_all(&s).unwrap();
        }
        assert!(replaced, "型紙を差す先が無い(書き出しの形が変わった)");
        let out = w.finish().unwrap();
        let (back, _) = read(Cursor::new(out.into_inner())).expect("読めない");
        let sh = &back.sheets[0];
        assert_eq!(
            sh.freeze,
            Some(book::FreezePane { frozen_rows: 1, frozen_columns: 0 }),
            "見出し行の固定が読めない"
        );
        assert!(sh.rtl, "子を持つ sheetView の rtl が読めない");
        assert_eq!(sh.show_gridlines, Some(false), "格子線が読めない");
        assert_eq!(sh.zoom_scale, Some(85), "表示倍率が読めない");
    }

    /// **中身も書式も無いセルも、シートの大きさには数える。**
    ///
    /// `<c r="D1" s="0"/>` は `cells` には入れない(`extent` は「中身のある
    /// 範囲」の意味で 38 箇所から使われている)。だが要素が置かれているのは
    /// **書き手がそこまで書いたということ**で、`<dimension>` の無いファイル
    /// では、それが唯一の手掛かりになる。
    ///
    /// 落とすと、呼ぶ側が正しく要求した範囲を「シートの外」と断ってしまう
    /// (2026-08-10、genoffice の試験が教えてくれた)。
    #[test]
    fn the_size_counts_up_to_the_last_present_cell_even_if_empty() {
        let b = Book::new();
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("書けない");
        let mut z = zip::ZipArchive::new(Cursor::new(buf.get_ref().clone())).unwrap();
        let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
        use std::io::{Read as _, Write as _};
        let mut replaced = false;
        for i in 0..z.len() {
            let mut f = z.by_index(i).unwrap();
            let name = f.name().to_string();
            let mut s = Vec::new();
            f.read_to_end(&mut s).unwrap();
            if name.ends_with("sheet1.xml") {
                let t = String::from_utf8(s).unwrap();
                // **`<dimension>` ごと消す。** 申告が残っていると、そちらで
                // 大きさが埋まってしまい、何を試しているのか分からなくなる
                let t = match (t.find("<dimension"), t.find("<sheetData")) {
                    (Some(a), Some(_)) => {
                        let e = t[a..].find("/>").expect("dimension が閉じない") + a + 2;
                        format!("{}{}", &t[..a], &t[e..])
                    }
                    _ => t,
                };
                let t = t.replace(
                    "<sheetData></sheetData>",
                    r#"<sheetData><row r="1"><c r="A1" t="str"><v>あ</v></c><c r="D1" s="0"/></row></sheetData>"#,
                );
                assert!(t.contains(r#"<c r="D1""#), "型紙を差せていない");
                replaced = true;
                s = t.into_bytes();
            }
            w.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            w.write_all(&s).unwrap();
        }
        assert!(replaced, "型紙を差す先が無い(書き出しの形が変わった)");
        let out = w.finish().unwrap();
        let (back, _) = read(Cursor::new(out.into_inner())).expect("読めない");
        let sh = &back.sheets[0];
        // 中身があるのは A1 だけ
        assert_eq!(sh.extent(), (1, 1), "extent の意味を変えてしまっている");
        // **見せる大きさは D 列まで。** 要素が置かれていた所まで数える
        assert_eq!(sh.size(), (1, 4), "空でも要素のあるセルを大きさに数えていない");
        assert!(sh.get(Pos::new(0, 3)).is_none(), "中身の無いセルを持ってしまっている");
    }

    #[test]
    fn a_dragged_split_does_not_become_a_freeze() {
        // state="split" の pane は仕切りであって固定ではない。しかも xSplit は
        // 列数ではなく 1/20 ポイントの座標なので、固定として読むと
        // 途方もない列数になる — 撥ねていることを押さえる
        let b = Book::new();
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("書けない");
        let mut z = zip::ZipArchive::new(Cursor::new(buf.get_ref().clone())).unwrap();
        let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
        use std::io::{Read as _, Write as _};
        for i in 0..z.len() {
            let mut f = z.by_index(i).unwrap();
            let name = f.name().to_string();
            let mut s = Vec::new();
            f.read_to_end(&mut s).unwrap();
            if name.ends_with("sheet1.xml") {
                let t = String::from_utf8(s).unwrap().replace(
                    r#"<sheetView workbookViewId="0"/>"#,
                    r#"<sheetView workbookViewId="0"><pane xSplit="2310" ySplit="1170" topLeftCell="C4" activePane="bottomRight"/></sheetView>"#,
                );
                s = t.into_bytes();
            }
            w.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            w.write_all(&s).unwrap();
        }
        let out = w.finish().unwrap();
        let (back, _) = read(Cursor::new(out.into_inner())).expect("読めない");
        assert_eq!(back.sheets[0].freeze, None, "分割を固定枠として読んでいる");
    }

    #[test]
    fn a_stored_view_setting_freeze_pane_is_ignored() {
        // customSheetView は「誰かが昔しまい込んだ表示設定」で、そこにも pane が
        // ぶら下がる。いまの画面の固定枠として読むと、開いた人が設定した覚えの
        // ない場所で表が止まる
        let b = Book::new();
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("書けない");
        let mut z = zip::ZipArchive::new(Cursor::new(buf.get_ref().clone())).unwrap();
        let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
        use std::io::{Read as _, Write as _};
        for i in 0..z.len() {
            let mut f = z.by_index(i).unwrap();
            let name = f.name().to_string();
            let mut s = Vec::new();
            f.read_to_end(&mut s).unwrap();
            if name.ends_with("sheet1.xml") {
                let t = String::from_utf8(s).unwrap().replace(
                    "</worksheet>",
                    r#"<customSheetViews><customSheetView guid="{00000000-0000-0000-0000-000000000001}"><pane xSplit="3" ySplit="7" topLeftCell="D8" activePane="bottomRight" state="frozen"/></customSheetView></customSheetViews></worksheet>"#,
                );
                s = t.into_bytes();
            }
            w.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            w.write_all(&s).unwrap();
        }
        let out = w.finish().unwrap();
        let (back, _) = read(Cursor::new(out.into_inner())).expect("読めない");
        assert_eq!(back.sheets[0].freeze, None, "しまい込んだ表示設定の固定枠を拾っている");
    }

    #[test]
    fn removing_a_table_removes_its_part_and_declaration() {
        // 表つきで書いたものを読み、表を外して書き直す(範囲に変換の道)
        let mut b = Book::new();
        b.sheets[0].set(Pos::parse("A1").unwrap(), Cell::input("x"));
        b.sheets[0].tables.push(book::TableDef {
            a: Pos::new(0, 0),
            b: Pos::new(1, 1),
            ..Default::default()
        });
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).unwrap();
        buf.set_position(0);
        let (mut back, _) = read(buf).unwrap();
        assert_eq!(back.sheets[0].tables.len(), 1);
        back.sheets[0].tables.clear();
        // 原本を持ち越しながら書き直す(実際の保存と同じ道)
        let orig = {
            let mut b2 = Cursor::new(Vec::new());
            write(&b, &mut b2).unwrap();
            b2.set_position(0);
            b2
        };
        let mut out = Cursor::new(Vec::new());
        write_with(&back, Some(orig), &mut out).unwrap();
        let bytes = out.into_inner();
        let (again, _) = read(Cursor::new(bytes.clone())).unwrap();
        assert!(again.sheets[0].tables.is_empty(), "外した表が残っている");
        // 宣言も残っていない(残ると Excel が壊れたと言う)
        let mut z = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut ct = String::new();
        use std::io::Read as _;
        z.by_name("[Content_Types].xml").unwrap().read_to_string(&mut ct).unwrap();
        assert!(!ct.contains("/xl/tables/"), "Content_Types に宣言が残っている");
    }

    #[test]
    fn hidden_sheets_subscript_and_rotation_round_trip() {
        let mut b = Book::new();
        b.sheets.push(book::Sheet::new("裏"));
        b.sheets[1].hidden = true;
        let p = Pos::parse("A1").unwrap();
        let mut c = Cell::input("x");
        c.fmt.subscript = true;
        c.fmt.rotation = Some(255);
        c.fmt.align = book::HAlign::Justify;
        b.sheets[0].set(p, c);
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("書けない");
        buf.set_position(0);
        let (back, _) = read(buf).expect("読めない");
        assert!(back.sheets[1].hidden, "隠しシートが往復しない");
        let f = &back.sheets[0].get(p).unwrap().fmt;
        assert!(f.subscript, "下付きが往復しない");
        assert_eq!(f.rotation, Some(255), "回転が往復しない");
        assert_eq!(f.align, book::HAlign::Justify, "両端揃えが往復しない");
    }

    /// A whole cell raised: `<vertAlign val="superscript"/>` in the font of the cell style
    /// (ECMA-376 18.4.14) is read, and written back, and never together with subscript
    #[test]
    fn superscript_of_a_whole_cell_round_trips() {
        let mut b = Book::new();
        let (p, q) = (Pos::parse("A1").unwrap(), Pos::parse("A2").unwrap());
        let mut c = Cell::input("2");
        c.fmt.superscript = true;
        b.sheets[0].set(p, c);
        let mut d = Cell::input("2");
        d.fmt.subscript = true;
        b.sheets[0].set(q, d);
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("write");
        let bytes = buf.into_inner();
        let mut z = zip::ZipArchive::new(Cursor::new(bytes.clone())).unwrap();
        let mut st = String::new();
        std::io::Read::read_to_string(&mut z.by_name("xl/styles.xml").unwrap(), &mut st).unwrap();
        assert!(st.contains("<vertAlign val=\"superscript\"/>"), "{st}");
        assert!(st.contains("<vertAlign val=\"subscript\"/>"), "{st}");
        let (back, _) = read(Cursor::new(bytes)).expect("read");
        let (f, g) = (&back.sheets[0].get(p).unwrap().fmt, &back.sheets[0].get(q).unwrap().fmt);
        assert!(f.superscript && !f.subscript, "superscript lost");
        assert!(g.subscript && !g.superscript, "subscript lost");
    }

    /// Letters raised or lowered inside a cell (ECMA-376 18.4.14 in `rPr`): the runs keep their
    /// own position, and a run on the line inside a raised cell is written as `baseline`
    #[test]
    fn raised_letters_round_trip_and_a_run_on_the_line_in_a_raised_cell_says_baseline() {
        let mut b = Book::new();
        let (p, q) = (Pos::parse("A1").unwrap(), Pos::parse("A2").unwrap());
        b.sheets[0].set(p, Cell::input("m2"));
        b.sheets[0].rich_runs.insert(p, vec![
            book::RichRun { text: "m".into(), ..Default::default() },
            book::RichRun { text: "2".into(), vert: Some(book::RunPosition::Superscript), ..Default::default() },
        ]);
        let mut c = Cell::input("ab");
        c.fmt.superscript = true;
        b.sheets[0].set(q, c);
        b.sheets[0].rich_runs.insert(q, vec![
            book::RichRun { text: "a".into(), ..Default::default() },
            book::RichRun { text: "b".into(), vert: Some(book::RunPosition::Baseline), ..Default::default() },
        ]);
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("write");
        let bytes = buf.into_inner();
        let (back, _) = read(Cursor::new(bytes)).expect("read");
        let r = &back.sheets[0].rich_runs[&p];
        assert_eq!((r[1].text.as_str(), r[1].vert), ("2", Some(book::RunPosition::Superscript)));
        assert_ne!(r[0].vert, Some(book::RunPosition::Superscript));
        let r = &back.sheets[0].rich_runs[&q];
        assert_eq!(r[0].vert, Some(book::RunPosition::Superscript), "a run follows the raised cell");
        assert_eq!(r[1].vert, Some(book::RunPosition::Baseline), "the run on the line says so");
    }

    /// 横の揃えは6通りとも、開いて保存して開き直しても元のまま。
    ///
    /// **前は畳んでいた** — `centerContinuous` を `center` に、`distributed` を
    /// `justify` に寄せていたので、開くだけで見た目が変わっていた
    /// (日銀の統計表の題を genoffice の読み手と突き合わせて発覚)
    #[test]
    fn all_six_horizontal_alignments_round_trip() {
        use book::HAlign;
        let all = [
            ("A1", HAlign::Left),
            ("A2", HAlign::Center),
            ("A3", HAlign::Right),
            ("A4", HAlign::Justify),
            ("A5", HAlign::CenterContinuous),
            ("A6", HAlign::Distribute),
        ];
        let mut b = Book::new();
        for (a1, al) in all {
            let mut c = Cell::input("氏名");
            c.fmt.align = al;
            b.sheets[0].set(Pos::parse(a1).unwrap(), c);
        }
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("書けない");
        let bytes = buf.into_inner();

        // xlsx の綴りのまま書けているか。**往復だけ見ても足りない** —
        // 読み書き両方で同じ綴りに畳んでいれば往復は通ってしまう
        let mut z = zip::ZipArchive::new(Cursor::new(bytes.clone())).unwrap();
        let mut s = String::new();
        use std::io::Read as _;
        z.by_name("xl/styles.xml").unwrap().read_to_string(&mut s).unwrap();
        assert!(
            s.contains("horizontal=\"centerContinuous\""),
            "styles.xml に centerContinuous が無い"
        );
        assert!(
            s.contains("horizontal=\"distributed\""),
            "styles.xml に distributed が無い"
        );

        let (back, _) = read(Cursor::new(bytes)).expect("読めない");
        for (a1, al) in all {
            let p = Pos::parse(a1).unwrap();
            assert_eq!(
                back.sheets[0].get(p).unwrap().fmt.align,
                al,
                "{a1} の揃えが往復しない"
            );
        }
    }

    #[test]
    fn sheet_protection_round_trips() {
        let mut b = Book::new();
        b.sheets[0].set(Pos::parse("A1").unwrap(), Cell::input("x"));
        b.sheets[0].protected = true;
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("書けない");
        buf.set_position(0);
        let (back, _) = read(buf).expect("読めない");
        assert!(back.sheets[0].protected, "保護が往復しない");
    }

    #[test]
    fn sheet_tab_color_round_trips() {
        let mut b = Book::new();
        b.sheets[0].set(Pos::parse("A1").unwrap(), Cell::input("x"));
        b.sheets[0].tab_color = Some("FFC00000".into());
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("書けない");
        buf.set_position(0);
        let (back, _) = read(buf).expect("読めない");
        assert_eq!(
            back.sheets[0].tab_color.as_deref(),
            Some("FFC00000"),
            "シート見出しの色が往復しない"
        );
    }

    #[test]
    fn grouping_and_collapsing_round_trip() {
        let mut b = Book::new();
        let s = &mut b.sheets[0];
        s.set(Pos::parse("A1").unwrap(), Cell::input("見出し"));
        s.set(Pos::parse("A5").unwrap(), Cell::input("x"));
        s.row_outline.insert(1, 1);
        s.row_outline.insert(2, 2);
        s.row_outline.insert(3, 1); // 行4: 中身の無い行(それでも消えない)
        s.row_hidden.insert(2);
        s.col_outline.insert(2, 1);
        s.col_outline.insert(3, 1);
        s.col_hidden.insert(3);
        // The summary row and column of a collapsed group (18.3.1.73, 18.3.1.13)
        s.row_collapsed.insert(4);
        s.col_collapsed.insert(4);
        let bs = b.col_basis;
        s.set_col_xlsx(2, 20.0, &bs);
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("書けない");
        buf.set_position(0);
        let (back, _) = read(buf).expect("読めない");
        let s = &back.sheets[0];
        assert_eq!(s.row_outline.get(&1), Some(&1));
        assert_eq!(s.row_outline.get(&2), Some(&2));
        assert_eq!(s.row_outline.get(&3), Some(&1), "中身の無い行の深さが消えた");
        assert!(s.row_hidden.contains(&2), "畳んだ行が開いてしまう");
        assert_eq!(s.col_outline.get(&2), Some(&1));
        assert!(s.col_hidden.contains(&3));
        assert_eq!(s.col_xlsx.get(&2), Some(&20.0), "幅と深さの同居で幅が消えた");
        assert!(s.row_collapsed.contains(&4), "row collapsed is lost");
        assert!(s.col_collapsed.contains(&4), "col collapsed is lost");
        assert_eq!(s.row_collapsed.len() + s.col_collapsed.len(), 2);
    }

    /// Every `col` element carries a width, also one that only says collapsed,
    /// hidden or a level (Euro-Office writes the default width there; 18.3.1.13)
    #[test]
    fn every_col_element_has_a_width() {
        let mut b = Book::new();
        let s = &mut b.sheets[0];
        s.set(Pos::parse("A1").unwrap(), Cell::input("x"));
        s.col_collapsed.insert(5);
        s.col_outline.insert(2, 1);
        s.col_hidden.insert(8);
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("write");
        let mut z = zip::ZipArchive::new(Cursor::new(buf.get_ref().clone())).unwrap();
        let mut xml = String::new();
        std::io::Read::read_to_string(&mut z.by_name("xl/worksheets/sheet1.xml").unwrap(), &mut xml).unwrap();
        let cols = xml.split("<cols>").nth(1).unwrap().split("</cols>").next().unwrap();
        let n = cols.matches("<col ").count();
        assert_eq!(n, 3, "{cols}");
        assert_eq!(cols.matches(" width=\"").count(), n, "{cols}");
    }

    #[test]
    fn pivot_definitions_round_trip() {
        let mut b = Book::new();
        b.sheets[0].set(Pos::parse("A1").unwrap(), Cell::input("x"));
        b.pivots.push(book::PivotDef {
            sheet: "Sheet1".into(),
            src: (Pos::parse("A1").unwrap(), Pos::parse("C5").unwrap()),
            rows_sel: vec!["部署".into(), "係".into()],
            cols_sel: vec!["月".into()],
            value: "金額 <税込>".into(),
            agg: "平均".into(),
            totals: true,
            subtotals: false,
            blank_rows: true,
            compact: false,
            chart_at: None,
            dest: Pos::parse("E1").unwrap(),
            show_as: String::new(),
            sort: String::new(),
            size: (4, 3),
            hide: Vec::new(),
            style: "緑".into(),
            name: "ピボットテーブル1".into(),
            vfilter: None,
            group_by: Vec::new(),
            source: String::new(),
            source_name: String::new(),
            caption: String::new(),
            grand_caption: String::new(),
            subtotal_caption: String::new(),
            snap: None,
            file: None,
        });
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("書けない");
        buf.set_position(0);
        let (back, _) = read(buf.clone()).expect("読めない");
        assert_eq!(back.pivots.len(), 1, "指図が往復しない");
        assert_eq!(back.pivots[0], b.pivots[0], "中身が変わった: {:?}", back.pivots[0]);
        // もう一往復(古い部品と二重にならない)
        let mut buf2 = Cursor::new(Vec::new());
        buf.set_position(0);
        write_with(&back, Some(buf), &mut buf2).expect("書けない");
        buf2.set_position(0);
        let (b3, _) = read(buf2).expect("読めない");
        assert_eq!(b3.pivots.len(), 1, "二往復で二重になった");
    }
    /// 名前の定義に属性を差し込んだ xlsx を作って読み直す。
    /// 既定値まで書く書き手(LibreOffice)を真似るための道具
    fn reread_with_attrs(extra: &str) -> Book {
        let mut b = Book::new();
        b.sheets[0].set(Pos::parse("A1").unwrap(), Cell::input("1"));
        b.sheets[0].names.push(book::DefinedName::new("名前つき", "A1:A5"));
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("書けない");
        // zip の中の workbook.xml の definedName に属性を差し込む
        let mut z = zip::ZipArchive::new(Cursor::new(buf.get_ref().clone())).unwrap();
        let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
        use std::io::{Read as _, Write as _};
        let mut hit = false;
        for i in 0..z.len() {
            let mut f = z.by_index(i).unwrap();
            let name = f.name().to_string();
            let mut s = Vec::new();
            f.read_to_end(&mut s).unwrap();
            if name == "xl/workbook.xml" {
                let t = String::from_utf8(s).unwrap().replace(
                    "<definedName name=\"名前つき\"",
                    &format!("<definedName {extra} name=\"名前つき\""),
                );
                hit = t.contains(extra);
                s = t.into_bytes();
            }
            w.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            w.write_all(&s).unwrap();
        }
        assert!(hit, "属性を差し込めなかった(書き出しの形が変わった?)");
        let out = w.finish().unwrap();
        read(Cursor::new(out.into_inner())).expect("読めない").0
    }

    #[test]
    fn a_name_with_a_default_resolves_from_a_formula() {
        // LibreOffice は名前の定義すべてに真偽の属性を**既定値でも**書く。
        // 属性の数で「単純か」を決めていたので、中身は Excel と同じなのに
        // 全部「理解できない名前」へ落ち、式から引くと #NAME? だった
        let back = reread_with_attrs(r#"function="false" hidden="false" vbProcedure="false""#);
        assert_eq!(
            back.sheets[0].names,
            vec![book::DefinedName::new("名前つき", "A1:A5")],
            "偽の属性で名前が使えなくなった(names_raw: {:?})",
            back.names_raw
        );
        assert!(back.names_raw.is_empty(), "単純な名前が原文へ回った: {:?}", back.names_raw);
    }

    #[test]
    fn hidden_names_are_carried_over_verbatim() {
        // hidden="1" は**立っている**ので単純ではない。式からは引かせず、
        // 捨てもせず原文で持ち越す(今までどおり)
        let back = reread_with_attrs(r#"hidden="1""#);
        assert!(back.sheets[0].names.is_empty(), "隠し名前が式から引けてしまう");
        assert_eq!(back.names_raw.len(), 1, "隠し名前を落とした: {:?}", back.names_raw);
        assert!(
            back.names_raw[0].contains("hidden=\"1\""),
            "原文が変わった: {}",
            back.names_raw[0]
        );
    }
}
/// シートの割り当て — `<sheet>` の `r:id` を rels で解いているか。
///
/// **2026-08-09 の [大]。** 部品を文字列で並べ替えて位置で対にしていたので、
/// `sheet10.xml` が `sheet2.xml` より前に来て、シートが 10 枚以上ある帳面は
/// 中身が丸ごと入れ替わっていた(日銀の資金循環統計 30 枚で発覚)。
/// **黙って別のシートの中身を返す**のがいちばん悪い型なので、受入試験を置く。
///
/// 自分で書く xlsx は `sheet1..9` しか作らないので、この形は
/// **こちらの答案では永久に出ない** — 型紙を手で組む
#[cfg(test)]
mod sheet_rid {
    use book::{Pos, Value};
    use std::io::Write;

    /// 12 枚。`<sheet>` の並びと部品の番号を**わざと食い違わせる**。
    ///
    /// `<sheet name="表{i}" r:id="rId{i}"/>` を i=1..12 の順に並べ、
    /// rels では `rId{i}` → `sheet{13-i}.xml`(逆順)へ向ける。
    /// 各部品の A1 には**自分の部品番号**を書いてあるので、
    /// 取り違えれば値で分かる
    fn pattern() -> Vec<u8> {
        const N: usize = 12;
        let mut buf = Vec::new();
        {
            let mut z = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
            let o: zip::write::FileOptions<'_, ()> = zip::write::FileOptions::default();
            let put = |z: &mut zip::ZipWriter<_>, name: &str, s: &str| {
                z.start_file(name, o).unwrap();
                z.write_all(s.as_bytes()).unwrap();
            };
            let ct: String = (1..=N)
                .map(|i| format!(r#"<Override PartName="/xl/worksheets/sheet{i}.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>"#))
                .collect();
            put(&mut z, "[Content_Types].xml", &super::CT.replace("__SHEETS__", &ct));
            put(&mut z, "_rels/.rels", super::RELS);
            let sheets: String = (1..=N)
                .map(|i| format!(r#"<sheet name="表{i}" sheetId="{i}" r:id="rId{i}"/>"#))
                .collect();
            put(&mut z, "xl/workbook.xml", &format!(
                r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<workbook xmlns="{}" xmlns:r="{}"><sheets>{sheets}</sheets></workbook>"#,
                super::NS, super::RNS));
            // **逆順に向ける** — rId の順も部品の番号も当てにならない形
            let rels: String = (1..=N)
                .map(|i| format!(
                    r#"<Relationship Id="rId{i}" Type="{}/worksheet" Target="worksheets/sheet{}.xml"/>"#,
                    super::RNS, N + 1 - i))
                .collect();
            put(&mut z, "xl/_rels/workbook.xml.rels", &format!(
                r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{rels}</Relationships>"#));
            for p in 1..=N {
                put(&mut z, &format!("xl/worksheets/sheet{p}.xml"), &format!(
                    r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<worksheet xmlns="{}"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>部品{p}</t></is></c></row></sheetData></worksheet>"#,
                    super::NS));
            }
            z.finish().unwrap();
        }
        buf
    }

    fn a1(sh: &book::Sheet) -> String {
        match sh.get(Pos { row: 0, col: 0 }).map(|c| c.value.clone()) {
            Some(Value::Text(t)) => t,
            v => panic!("A1 が文字列でない: {v:?}"),
        }
    }

    #[test]
    fn reads_the_part_resolved_by_r_id() {
        let (book, _) = crate::xlsx::read(std::io::Cursor::new(pattern())).unwrap();
        assert_eq!(book.sheets.len(), 12, "シートの枚数");
        for (i, sh) in book.sheets.iter().enumerate() {
            // 並びは `<sheet>` の順のまま
            assert_eq!(sh.name, format!("表{}", i + 1), "{i} 枚目の名前");
            // 中身は rels の指す部品(逆順)
            assert_eq!(a1(sh), format!("部品{}", 12 - i), "{} の中身が別のシートの物", sh.name);
        }
    }

    #[test]
    fn the_string_sort_has_not_come_back() {
        // 文字列で並べると sheet10 が sheet2 より前に来る。
        // その狂い方(表2 に 部品10 系の中身)を名指しで撥ねる
        let (book, _) = crate::xlsx::read(std::io::Cursor::new(pattern())).unwrap();
        assert_eq!(a1(&book.sheets[1]), "部品11", "表2 が文字列の並べ替えの中身を掴んでいる");
    }

    #[test]
    fn a_round_trip_does_not_move_the_sheet_contents() {
        // 書き出しは部品を並び順に振り直すので、**ブックの rels の的も
        // 向け直さないと**、開き直したときに別のシートを指す
        let original = pattern();
        let (book, _) = crate::xlsx::read(std::io::Cursor::new(original.clone())).unwrap();
        let mut out = Vec::new();
        crate::xlsx::write_with(&book, Some(std::io::Cursor::new(&original)), std::io::Cursor::new(&mut out))
            .unwrap();
        let (back, _) = crate::xlsx::read(std::io::Cursor::new(&out)).unwrap();
        assert_eq!(back.sheets.len(), book.sheets.len(), "枚数が変わった");
        for (before, after) in book.sheets.iter().zip(&back.sheets) {
            assert_eq!(after.name, before.name, "名前の並びが変わった");
            assert_eq!(a1(after), a1(before), "{} の中身が別のシートへ移った", before.name);
        }
    }

    #[test]
    fn parts_and_declarations_stay_consistent_after_a_round_trip() {
        // 的の向け直しで、宣言(Content_Types)と rels と部品の三つが揃うこと。
        // ずれていると Excel が「修復」に入る
        let original = pattern();
        let (book, _) = crate::xlsx::read(std::io::Cursor::new(original.clone())).unwrap();
        let mut out = Vec::new();
        crate::xlsx::write_with(&book, Some(std::io::Cursor::new(&original)), std::io::Cursor::new(&mut out))
            .unwrap();
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(&out)).unwrap();
        let mut ct = String::new();
        let mut rels = String::new();
        {
            use std::io::Read;
            z.by_name("[Content_Types].xml").unwrap().read_to_string(&mut ct).unwrap();
            z.by_name("xl/_rels/workbook.xml.rels").unwrap().read_to_string(&mut rels).unwrap();
        }
        for i in 1..=12 {
            let part = format!("xl/worksheets/sheet{i}.xml");
            assert!(z.by_name(&part).is_ok(), "{part} が無い");
            assert!(ct.contains(&format!(r#"PartName="/{part}""#)), "{part} の宣言が無い");
            // `<sheet>` の i 枚目(rId{i})は i 番の部品を指すこと
            assert!(
                rels.contains(&format!(r#"Id="rId{i}" Type="{}/worksheet" Target="worksheets/sheet{i}.xml""#, super::RNS)),
                "rId{i} の的が sheet{i}.xml へ向いていない: {rels}"
            );
        }
        // 宣言が余っていない(原本の番号を持ち越していない)
        assert_eq!(ct.matches(r#"PartName="/xl/worksheets/"#).count(), 12, "シートの宣言の数");
    }

    #[test]
    fn without_an_r_id_sheets_sort_numerically() {
        // 控えの道。**文字列**で並べると sheet10 が sheet2 より前に来る
        let mut buf = Vec::new();
        {
            let mut z = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
            let o: zip::write::FileOptions<'_, ()> = zip::write::FileOptions::default();
            let put = |z: &mut zip::ZipWriter<_>, name: &str, s: &str| {
                z.start_file(name, o).unwrap();
                z.write_all(s.as_bytes()).unwrap();
            };
            put(&mut z, "_rels/.rels", super::RELS);
            // r:id を書かない(古い書き手や壊れた帳面の形)
            let sheets: String =
                (1..=12).map(|i| format!(r#"<sheet name="表{i}" sheetId="{i}"/>"#)).collect();
            put(&mut z, "xl/workbook.xml", &format!(
                r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<workbook xmlns="{}" xmlns:r="{}"><sheets>{sheets}</sheets></workbook>"#,
                super::NS, super::RNS));
            for p in 1..=12 {
                put(&mut z, &format!("xl/worksheets/sheet{p}.xml"), &format!(
                    r#"<worksheet xmlns="{}"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>部品{p}</t></is></c></row></sheetData></worksheet>"#,
                    super::NS));
            }
            z.finish().unwrap();
        }
        let (book, _) = crate::xlsx::read(std::io::Cursor::new(buf)).unwrap();
        assert_eq!(book.sheets.len(), 12);
        for (i, sh) in book.sheets.iter().enumerate() {
            assert_eq!(a1(sh), format!("部品{}", i + 1), "{} が数の順で対になっていない", sh.name);
        }
    }
}

/// 計算の結果が xlsx を往復するか。**式そのものの試験は typeset の側**に
/// あります(2026-08-26、エンジンを3つに分けたとき)。ここに置くのは
/// 「計算で出来た物が保存で残るか」だけです。
#[cfg(test)]
mod calc_round {
    use book::{Book, Cell, Pos, Value};
    use book::calc::recalc;

    fn book_with(cells: &[(&str, &str)]) -> Book {
        let mut b = Book::new();
        b.sheets[0].name = "Sheet1".into();
        for (at, text) in cells {
            let p = Pos::parse(at).unwrap();
            let c = if let Some(f) = text.strip_prefix('=') {
                Cell { formula: Some(f.to_string()), ..Default::default() }
            } else {
                Cell { value: Value::Text((*text).into()), ..Default::default() }
            };
            b.sheets[0].set(p, c);
        }
        b
    }

    fn roundtrip(b: &Book) -> Book {
        let mut buf = std::io::Cursor::new(Vec::new());
        crate::xlsx::write(b, &mut buf).unwrap();
        crate::xlsx::read(std::io::Cursor::new(buf.into_inner())).unwrap().0
    }

    #[test]
    fn the_spill_record_round_trips_through_xlsx() {
        let mut book = book_with(&[("A1", "=SEQUENCE(3,1)"), ("C1", "=SUM(A1:A3)")]);
        recalc(&mut book.sheets[0]);
        let mut back = roundtrip(&book);
        assert_eq!(back.sheets[0].spills.get(&Pos::parse("A1").unwrap()), Some(&(3, 1)),
            "スピルの記録が往復しない");
        // 開き直して再計算しても、自分の跡を先客と間違えない
        recalc(&mut back.sheets[0]);
        assert_eq!(back.sheets[0].value(Pos::parse("A1").unwrap()), Value::Number(1.0),
            "開き直しで偽の #SPILL! になった");
        assert_eq!(back.sheets[0].value(Pos::parse("A3").unwrap()), Value::Number(3.0));
    }

    #[test]
    fn furigana_round_trips_through_xlsx() {
        // rPh — 欧米の実装が落とす宝
        let mut book = book_with(&[("A1", "日本")]);
        book.sheets[0].phonetics.insert(Pos::parse("A1").unwrap(), "ニホン".into());
        let back = roundtrip(&book);
        assert_eq!(
            back.sheets[0].phonetics.get(&Pos::parse("A1").unwrap()),
            Some(&"ニホン".to_string()),
            "ふりがなが保存で落ちた"
        );
    }

    /// The phonetic settings of a cell (kind, alignment, font) are written to its string's
    /// `phoneticPr` and read back
    #[test]
    fn the_phonetic_settings_of_a_cell_round_trip_through_xlsx() {
        let mut book = book_with(&[("A1", "日本"), ("A2", "東京"), ("A3", "大阪")]);
        let a1 = Pos::parse("A1").unwrap();
        let a2 = Pos::parse("A2").unwrap();
        let sh = &mut book.sheets[0];
        sh.phonetics.insert(a1, "ニホン".into());
        sh.phonetics.insert(a2, "トウキョウ".into());
        sh.phonetic_show.insert(a1);
        sh.phonetic_look.insert(a1, book::PhoneticLook {
            kind: book::PhoneticType::Hiragana,
            align: book::GuideAlign::Center,
            font: Some(book::GuideFont { name: Some("Meiryo".into()), size_pt: Some(7.5), bold: true, italic: false, color: Some("FF0000".into()) }),
            font_id: None,
        });
        sh.phonetic_look.insert(a2, book::PhoneticLook { kind: book::PhoneticType::HalfKatakana, align: book::GuideAlign::Distributed, font: None, font_id: None });
        let back = roundtrip(&book);
        let l1 = back.sheets[0].phonetic_look.get(&a1).expect("A1 keeps its settings");
        assert_eq!((l1.kind, l1.align), (book::PhoneticType::Hiragana, book::GuideAlign::Center));
        let f = l1.font.as_ref().expect("the font is kept");
        assert_eq!(f.name.as_deref(), Some("Meiryo"));
        assert_eq!(f.size_pt, Some(7.5));
        assert!(f.bold && !f.italic);
        assert_eq!(f.color.as_deref(), Some("FF0000"));
        let l2 = back.sheets[0].phonetic_look.get(&a2).expect("A2 keeps its settings");
        assert_eq!((l2.kind, l2.align), (book::PhoneticType::HalfKatakana, book::GuideAlign::Distributed));
        assert!(l2.font.is_none());
        assert!(!back.sheets[0].phonetic_look.contains_key(&Pos::parse("A3").unwrap()));
        // A second save keeps the font once
        let again = roundtrip(&back);
        assert_eq!(again.sheets[0].phonetic_look.get(&a1), back.sheets[0].phonetic_look.get(&a1));
    }

    #[test]
    fn readings_stay_with_their_cells_after_a_row_is_inserted_and_saved() {
        let mut book = book_with(&[("A1", "日本"), ("A2", "東京")]);
        for (a1, r) in [("A1", "ニホン"), ("A2", "トウキョウ")] {
            book.sheets[0].phonetics.insert(Pos::parse(a1).unwrap(), r.into());
            book.sheets[0].phonetic_show.insert(Pos::parse(a1).unwrap());
        }
        book.sheets[0].insert_row(1);
        let back = roundtrip(&book);
        let ph = |a1: &str| back.sheets[0].phonetics.get(&Pos::parse(a1).unwrap()).map(|s| s.as_str());
        assert_eq!(ph("A1"), Some("ニホン"));
        assert_eq!(ph("A2"), None);
        assert_eq!(ph("A3"), Some("トウキョウ"), "the reading did not move with its cell");
        assert!(back.sheets[0].phonetic_show.contains(&Pos::parse("A3").unwrap()));
        assert!(!back.sheets[0].phonetic_show.contains(&Pos::parse("A2").unwrap()));
    }
}

/// **束ねた図形が xlsx を往復する。**
///
/// 2026-08-29 発注者「グループ化」。名前で覚える細工ではなく、本物の
/// `xdr:grpSp` で書きます。Excel でも束として開けます。
#[test]
fn grouped_shapes_survive_a_round_trip() {
    let mut b = book::Book::new();
    for (kind, fill, dx, g) in
        [("rect", "DDE7F0", 20.0f32, 1u32), ("ellipse", "C0504D", 160.0, 1), ("diamond", "9BBB59", 20.0, 0)]
    {
        b.sheets[0].shapes_new.push(book::SheetShape {
            at: book::Pos::new(2, 0),
            dx_px: dx,
            dy_px: 20.0,
            width_px: 110.0,
            height_px: 70.0,
            kind: kind.into(),
            fill: Some(fill.into()),
            line: Some("2E5A87".into()),
            line_w: 1.5,
            alpha: 1.0,
            group: g,
            ..Default::default()
        });
    }
    let mut buf = Vec::new();
    super::write(&b, std::io::Cursor::new(&mut buf)).expect("書けない");

    // 束は1つの入れ物、束ねていない図形は別の入れ物
    let x = {
        use std::io::Read;
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(&buf)).expect("開けない");
        let na: Vec<String> =
            (0..z.len()).map(|i| z.by_index(i).unwrap().name().to_string()).collect();
        let d = na.iter().find(|n| n.contains("drawings/") && n.ends_with(".xml")).expect("描画");
        let mut t = String::new();
        z.by_name(d).unwrap().read_to_string(&mut t).unwrap();
        t
    };
    assert_eq!(x.matches("<xdr:grpSp>").count(), 1, "束が grpSp になっていない");
    assert_eq!(x.matches("<xdr:oneCellAnchor>").count(), 2, "入れ物の数が違う");

    let (b2, _) = super::read(std::io::Cursor::new(&buf)).expect("読めない");
    let b2 = crate::xlsx::tests::as_received(b2);
    let sp = &b2.sheets[0].shapes;
    assert_eq!(sp.len(), 3, "図形の数が違う");
    assert_eq!(sp[0].group, 1, "束の番号が落ちた");
    assert_eq!(sp[1].group, 1, "束の番号が落ちた");
    assert_eq!(sp[2].group, 0, "束ねていない図形に番号が付いた");
    // 束の子の位置も戻る(束の中の位置 + 入れ物の位置)
    assert!((sp[0].dx_px - 20.0).abs() < 1.0, "1つ目の位置: {}", sp[0].dx_px);
    assert!((sp[1].dx_px - 160.0).abs() < 1.0, "2つ目の位置: {}", sp[1].dx_px);
    assert_eq!(sp[1].kind, "ellipse");
    assert_eq!(sp[1].fill.as_deref(), Some("C0504D"));
}

/// **ブックの構造の保護が往復する。**
///
/// 2026-08-30 発注者「ブックを保護」。鍵ではないので password は書きません
/// — 掛けた振りをしないためです(読み取り専用のお願いと同じ考え)。
#[test]
fn the_workbook_structure_lock_round_trips() {
    let mut b = book::Book::new();
    b.lock_structure = true;
    let mut buf = Vec::new();
    super::write(&b, std::io::Cursor::new(&mut buf)).expect("書けない");

    let x = {
        use std::io::Read;
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(&buf)).expect("開けない");
        let mut t = String::new();
        z.by_name("xl/workbook.xml").unwrap().read_to_string(&mut t).unwrap();
        t
    };
    assert!(x.contains(r#"lockStructure="1""#), "構造の保護が書かれていない");
    assert!(!x.contains("password"), "鍵を書いている(掛けた振りをしない)");

    let (b2, _) = super::read(std::io::Cursor::new(&buf)).expect("読めない");
    assert!(b2.lock_structure, "読み戻せていない");

    // 外したら消える
    let mut b3 = b2;
    b3.lock_structure = false;
    let mut buf2 = Vec::new();
    super::write(&b3, std::io::Cursor::new(&mut buf2)).expect("書けない");
    let (b4, _) = super::read(std::io::Cursor::new(&buf2)).expect("読めない");
    assert!(!b4.lock_structure, "外したのに残っている");
}

/// A password of a sheet and of the workbook is kept when the file is saved and read again,
/// and it still opens with the same password only.
#[test]
fn the_protection_passwords_round_trip() {
    let mut b = book::Book::new();
    b.lock_structure = true;
    b.lock_key = Some(book::ProtectKey::new("book-pw"));
    b.sheets[0].protected = true;
    b.sheets[0].protect_key = Some(book::ProtectKey::new("sheet-pw"));
    let mut buf = Vec::new();
    super::write(&b, std::io::Cursor::new(&mut buf)).expect("write");
    let (b2, _) = super::read(std::io::Cursor::new(&buf)).expect("read");
    assert_eq!(b2.sheets[0].protect_key.as_ref().and_then(|k| k.check("sheet-pw")), Some(true));
    assert_eq!(b2.sheets[0].protect_key.as_ref().and_then(|k| k.check("other")), Some(false));
    assert_eq!(b2.lock_key.as_ref().and_then(|k| k.check("book-pw")), Some(true));
    assert_eq!(b2.lock_key.as_ref().and_then(|k| k.check("sheet-pw")), Some(false));
    // Saved again without a change: the hash stays the same
    let mut buf2 = Vec::new();
    super::write(&b2, std::io::Cursor::new(&mut buf2)).expect("write");
    let (b3, _) = super::read(std::io::Cursor::new(&buf2)).expect("read");
    assert_eq!(b3.sheets[0].protect_key, b2.sheets[0].protect_key);
    assert_eq!(b3.lock_key, b2.lock_key);
}

/// **範囲ごとの保護が往復する。**
///
/// 2026-08-30 発注者「範囲を保護」。鍵は持ちません — password を書かず、
/// 掛けた振りをしないためです(ブックの保護と同じ考え)。
#[test]
fn protected_ranges_round_trip() {
    let mut b = book::Book::new();
    b.sheets[0].protected = true;
    b.sheets[0].protect_ranges = vec![
        ("入力欄".into(), "B2:D10".into()),
        ("合計".into(), "F2:F10".into()),
    ];
    let mut buf = Vec::new();
    super::write(&b, std::io::Cursor::new(&mut buf)).expect("書けない");

    let x = {
        use std::io::Read;
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(&buf)).expect("開けない");
        let mut t = String::new();
        z.by_name("xl/worksheets/sheet1.xml").unwrap().read_to_string(&mut t).unwrap();
        t
    };
    assert!(x.contains("<protectedRanges>"), "範囲の保護が書かれていない");
    assert!(x.contains(r#"sqref="B2:D10""#), "範囲が書かれていない");
    assert!(!x.contains("password"), "鍵を書いている(掛けた振りをしない)");
    // **作法どおり sheetProtection の後**(順が違うと Excel が読まない)
    let (i, j) = (x.find("sheetProtection").unwrap(), x.find("protectedRanges").unwrap());
    assert!(i < j, "並びが作法どおりでない");

    let (b2, _) = super::read(std::io::Cursor::new(&buf)).expect("読めない");
    assert_eq!(b2.sheets[0].protect_ranges.len(), 2, "読み戻せていない");
    assert_eq!(b2.sheets[0].protect_ranges[0], ("入力欄".into(), "B2:D10".into()));
    assert_eq!(b2.sheets[0].protect_ranges[1].1, "F2:F10");
}

#[cfg(test)]
mod package_tests {
    //! **関係(rels)が指す部品は、必ず包みの中にある。** 部品が無いのに関係だけ
    //! あると、Excel はファイルが壊れていると見て開きません(2026-09-08、
    //! Mac の Excel で確かめた。テーマの関係が空のブックにも書かれていた)。
    //! LibreOffice と openpyxl は見過ごすので、この試験が代わりに見ます。
    use super::*;
    use book::{CellFormat, Sheet};

    /// 包みの中の全部の .rels を読み、Target が指す部品が包みにあるか数える
    fn dangling_targets(buf: &[u8]) -> Vec<String> {
        let mut z = zip::ZipArchive::new(Cursor::new(buf)).unwrap();
        let names: Vec<String> = (0..z.len()).map(|i| z.by_index(i).unwrap().name().to_string()).collect();
        let mut bad = Vec::new();
        for name in names.iter().filter(|n| n.ends_with(".rels")) {
            let mut xml = String::new();
            z.by_name(name).unwrap().read_to_string(&mut xml).unwrap();
            // "_rels/.rels" は根、"xl/_rels/workbook.xml.rels" は xl/ の中の関係
            let base = name.strip_suffix(".rels").unwrap();
            let dir = base.rsplit_once("/_rels/").map(|(d, _)| format!("{d}/")).unwrap_or_default();
            for piece in xml.split("<Relationship ").skip(1) {
                if piece.contains(r#"TargetMode="External""#) { continue }
                let Some(t) = piece.split("Target=\"").nth(1).and_then(|s| s.split('"').next()) else { continue };
                let mut parts: Vec<&str> = if let Some(abs) = t.strip_prefix('/') {
                    abs.split('/').collect()
                } else {
                    dir.split('/').filter(|s| !s.is_empty()).chain(t.split('/')).collect()
                };
                let mut path: Vec<&str> = Vec::new();
                for p in parts.drain(..) {
                    if p == ".." { path.pop(); } else if p != "." { path.push(p); }
                }
                let full = path.join("/");
                if !names.contains(&full) {
                    bad.push(format!("{name} → {full}"));
                }
            }
        }
        bad
    }

    /// 包みの中の部品で、どの関係からも指されていない物(.rels と
    /// [Content_Types].xml は除く)
    fn unreferenced_parts(buf: &[u8]) -> Vec<String> {
        let mut z = zip::ZipArchive::new(Cursor::new(buf)).unwrap();
        let names: Vec<String> = (0..z.len()).map(|i| z.by_index(i).unwrap().name().to_string()).collect();
        let mut targets: Vec<String> = Vec::new();
        for name in names.iter().filter(|n| n.ends_with(".rels")) {
            let mut xml = String::new();
            z.by_name(name).unwrap().read_to_string(&mut xml).unwrap();
            let base = name.strip_suffix(".rels").unwrap();
            let dir = base.rsplit_once("/_rels/").map(|(d, _)| format!("{d}/")).unwrap_or_default();
            for piece in xml.split("<Relationship ").skip(1) {
                if piece.contains(r#"TargetMode="External""#) { continue }
                let Some(t) = piece.split("Target=\"").nth(1).and_then(|s| s.split('"').next()) else { continue };
                let parts: Vec<&str> = if let Some(abs) = t.strip_prefix('/') {
                    abs.split('/').collect()
                } else {
                    dir.split('/').filter(|s| !s.is_empty()).chain(t.split('/')).collect()
                };
                let mut path: Vec<&str> = Vec::new();
                for p in parts {
                    if p == ".." { path.pop(); } else if p != "." { path.push(p); }
                }
                targets.push(path.join("/"));
            }
        }
        names
            .into_iter()
            .filter(|n| !n.ends_with(".rels") && n != "[Content_Types].xml" && !targets.contains(n))
            .collect()
    }

    /// **スレッド形式のコメントを書くと、人の一覧の部品にブックからの関係が付く。**
    /// 部品だけあって関係が無いと、Excel は開かない(2026-09-08、出勤簿で)
    #[test]
    fn a_threaded_comment_ties_the_persons_part_to_the_workbook() {
        let mut s = Sheet { name: "出勤簿".into(), ..Default::default() };
        s.set(Pos { row: 0, col: 0 }, Cell {
            formula: None, value: Value::Text("出勤".into()), fmt: CellFormat::default() });
        s.comments.insert(Pos { row: 0, col: 0 }, book::CommentThread {
            entries: vec![book::CommentEntry { who: "事務局".into(), when: String::new(), text: "確認".into() }],
            ..Default::default()
        });
        let book = Book { sheets: vec![s], ..Default::default() };
        let mut buf = Vec::new();
        write(&book, Cursor::new(&mut buf)).unwrap();
        let mut z = zip::ZipArchive::new(Cursor::new(&buf)).unwrap();
        assert!(z.by_name("xl/persons/person.xml").is_ok(), "人の一覧の部品が無い");
        let bad = unreferenced_parts(&buf);
        assert!(bad.is_empty(), "どの関係からも指されていない部品: {bad:?}");
        assert!(dangling_targets(&buf).is_empty());
    }

    /// **標準の書体と行の既定の高さは、Excel が決め直せない形で書く。**
    /// 空の `<font/>` だと Excel は自分の既定(游ゴシック 12pt など)を当て、
    /// 列の幅と行の高さがこちらの紙と合わない(2026-09-08、Excel の PDF と
    /// 並べて見つけた)
    fn part_names(buf: &[u8]) -> Vec<String> {
        let mut z = zip::ZipArchive::new(Cursor::new(buf)).unwrap();
        (0..z.len()).map(|i| z.by_index(i).unwrap().name().to_string()).collect()
    }

    fn part_text(buf: &[u8], name: &str) -> String {
        let mut z = zip::ZipArchive::new(Cursor::new(buf)).unwrap();
        let mut s = String::new();
        z.by_name(name).unwrap().read_to_string(&mut s).unwrap();
        s
    }

    /// The values of `attr="…"` in `xml`, in order
    fn attr_values<'a>(xml: &'a str, attr: &str) -> Vec<&'a str> {
        let key = format!("{attr}=\"");
        xml.split(key.as_str()).skip(1).filter_map(|s| s.split('"').next()).collect()
    }

    /// Parts that have no content type, neither an `Override` of their own
    /// nor a `Default` for their extension (ECMA-376 Part 2, 10.1.2.3), and
    /// overrides for parts that are not in the package
    fn content_type_problems(buf: &[u8]) -> Vec<String> {
        let names = part_names(buf);
        let ct = part_text(buf, "[Content_Types].xml");
        let defaults: Vec<String> = attr_values(&ct, "Extension").iter().map(|e| e.to_lowercase()).collect();
        let overrides: Vec<&str> = attr_values(&ct, "PartName");
        let mut bad = Vec::new();
        for n in names.iter().filter(|n| *n != "[Content_Types].xml") {
            let ext = n.rsplit('.').next().unwrap_or("").to_lowercase();
            if !overrides.contains(&format!("/{n}").as_str()) && !defaults.contains(&ext) {
                bad.push(format!("no content type: {n}"));
            }
        }
        for o in overrides {
            if !names.contains(&o.trim_start_matches('/').to_string()) {
                bad.push(format!("override of a missing part: {o}"));
            }
        }
        bad
    }

    /// `r:id`, `r:embed` and `r:link` in an XML part that name a relationship
    /// the part's .rels does not have, and Ids used twice in one .rels
    fn relationship_id_problems(buf: &[u8]) -> Vec<String> {
        let names = part_names(buf);
        let mut bad = Vec::new();
        for n in names.iter().filter(|n| n.ends_with(".rels")) {
            let ids = attr_values(&part_text(buf, n), "Id").into_iter().map(String::from).collect::<Vec<_>>();
            for (i, id) in ids.iter().enumerate() {
                if ids[..i].contains(id) {
                    bad.push(format!("{n}: Id {id} is used twice"));
                }
            }
        }
        for n in names.iter().filter(|n| n.ends_with(".xml") && *n != "[Content_Types].xml") {
            let xml = part_text(buf, n);
            let used: Vec<&str> = ["r:id", "r:embed", "r:link", "r:pict"]
                .iter()
                .flat_map(|a| attr_values(&xml, a))
                .collect();
            if used.is_empty() { continue }
            let (dir, base) = n.rsplit_once('/').unwrap_or(("", n));
            let rels = if dir.is_empty() { format!("_rels/{base}.rels") } else { format!("{dir}/_rels/{base}.rels") };
            let have: Vec<String> = if names.contains(&rels) {
                attr_values(&part_text(buf, &rels), "Id").into_iter().map(String::from).collect()
            } else {
                Vec::new()
            };
            for u in used {
                if !have.iter().any(|h| h == u) {
                    bad.push(format!("{n}: {u} has no relationship"));
                }
            }
        }
        bad
    }

    /// Everything the package must satisfy: no relationship to a missing
    /// part, a content type for every part, no dangling r:id
    fn package_problems(buf: &[u8]) -> Vec<String> {
        let mut bad = dangling_targets(buf);
        bad.extend(content_type_problems(buf));
        bad.extend(relationship_id_problems(buf));
        bad
    }

    /// **The writer never writes a relationship whose target is missing,
    /// whatever the book holds.** Excel takes such a package for a damaged
    /// file and does not open it (13 of the 17 files in sample/ were written
    /// so by an older writer; found by opening them in Excel 16.0.20527,
    /// 2026-11-04). This book has one of every kind of part the writer
    /// makes, and it is written both new and over the file it wrote.
    #[test]
    fn a_book_with_every_kind_of_part_is_a_consistent_package() {
        let png = {
            let mut d = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
            d.extend_from_slice(&[0; 32]);
            d
        };
        let mut b = Book::new();
        b.sheets.push(book::Sheet::new("集計"));
        b.theme = vec!["FFFFFF".into(), "000000".into()];
        for (r, v) in [["品名", "数量"], ["鉛筆", "3"]].iter().enumerate() {
            for (c, t) in v.iter().enumerate() {
                b.sheets[0].set(Pos::new(r as u32, c as u32), Cell::input(t));
            }
        }
        b.sheets[0].links.insert(Pos::new(1, 0), "https://example.co.jp/".into());
        b.sheets[0].links.insert(Pos::new(1, 1), "#集計!A1".into());
        b.sheets[0].comments.insert(Pos::new(0, 0), book::CommentThread {
            entries: vec![book::CommentEntry { who: "事務局".into(), when: String::new(), text: "確認".into() }],
            ..Default::default()
        });
        b.sheets[0].comments.insert(Pos::new(0, 1), "古い形のコメント".into());
        b.sheets[0].images_new.push(book::SheetImage {
            file: String::new(),
            look: Default::default(),
            at: Pos::new(4, 3), dx_px: 0.0, dy_px: 0.0, width_px: 100.0, height_px: 60.0, data: png, z: 0,
        });
        b.sheets[0].shapes_new.push(book::SheetShape {
            at: Pos::new(8, 1), width_px: 120.0, height_px: 80.0, kind: "rect".into(),
            text: Some("枠".into()), ..Default::default()
        });
        b.sheets[0].tables.push(book::TableDef {
            name: "売上表".into(), a: Pos::new(0, 0), b: Pos::new(1, 1), ..Default::default()
        });
        b.sheets[1].set(Pos::new(0, 0), Cell::input("二枚目"));

        let mut first = Vec::new();
        write(&b, Cursor::new(&mut first)).unwrap();
        let bad = package_problems(&first);
        assert!(bad.is_empty(), "a new package: {bad:?}");

        // saved over the file it wrote: what is carried over keeps its relationships
        let (read_back, _) = crate::xlsx::read(Cursor::new(&first)).unwrap();
        let mut second = Vec::new();
        crate::xlsx::write_with(&read_back, Some(Cursor::new(&first)), Cursor::new(&mut second)).unwrap();
        let bad = package_problems(&second);
        assert!(bad.is_empty(), "a package saved over its original: {bad:?}");
    }

    /// The sample workbooks of the repository are packages Excel can open
    /// (and the writer writes them again without breaking the package)
    #[test]
    fn the_sample_workbooks_are_consistent_packages() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../sample");
        let mut n = 0;
        for e in std::fs::read_dir(&dir).unwrap().flatten() {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()) != Some("xlsx") { continue }
            let bytes = std::fs::read(&p).unwrap();
            let bad = package_problems(&bytes);
            assert!(bad.is_empty(), "{}: {bad:?}", p.display());
            let (book, _) = crate::xlsx::read(Cursor::new(&bytes)).unwrap();
            let mut out = Vec::new();
            crate::xlsx::write_with(&book, Some(Cursor::new(&bytes)), Cursor::new(&mut out)).unwrap();
            let bad = package_problems(&out);
            assert!(bad.is_empty(), "{} saved again: {bad:?}", p.display());
            n += 1;
        }
        assert!(n >= 10, "the sample workbooks were not found ({n})");
    }

    /// A workbook with no `sheetFormatPr` has the default row of its standard
    /// font: Excel gives 15pt for Calibri 11pt and 14.25pt for MS PGothic 11pt
    /// (it was 18.75pt, Yu Gothic's, whatever the font)
    #[test]
    fn a_sheet_without_sheet_format_pr_has_the_default_row_of_its_font() {
        fn book_of(font: &str) -> Book {
            let ns = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
            let mut buf = Vec::new();
            {
                let mut z = zip::ZipWriter::new(Cursor::new(&mut buf));
                let o = zip::write::SimpleFileOptions::default();
                let parts: [(&str, String); 5] = [
                    ("[Content_Types].xml", r#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/></Types>"#.into()),
                    ("_rels/.rels", r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#.into()),
                    ("xl/workbook.xml", format!(r#"<?xml version="1.0"?><workbook xmlns="{ns}" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="S" sheetId="1" r:id="rId1"/></sheets></workbook>"#)),
                    ("xl/_rels/workbook.xml.rels", r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>"#.into()),
                    ("xl/styles.xml", format!(r#"<?xml version="1.0"?><styleSheet xmlns="{ns}"><fonts count="1"><font><sz val="11"/><name val="{font}"/></font></fonts><fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills><borders count="1"><border/></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs><cellXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/></cellXfs></styleSheet>"#)),
                ];
                for (n, t) in parts {
                    z.start_file(n, o).unwrap();
                    z.write_all(t.as_bytes()).unwrap();
                }
                z.start_file("xl/worksheets/sheet1.xml", o).unwrap();
                z.write_all(format!(r#"<?xml version="1.0"?><worksheet xmlns="{ns}"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>x</t></is></c></row></sheetData></worksheet>"#).as_bytes()).unwrap();
                z.finish().unwrap();
            }
            crate::xlsx::read(Cursor::new(&buf)).unwrap().0
        }
        assert_eq!(book_of("Calibri").sheets[0].default_row_height, Some(15.0));
        assert_eq!(book_of("ＭＳ Ｐゴシック").sheets[0].default_row_height, Some(14.25));
        assert_eq!(book_of("游ゴシック").sheets[0].default_row_height, Some(18.75));
    }

    #[test]
    fn the_default_font_and_row_height_are_written_explicitly() {
        let mut s = Sheet { name: "帳票".into(), ..Default::default() };
        s.set(Pos { row: 0, col: 0 }, Cell {
            formula: None, value: Value::Text("品名".into()), fmt: CellFormat::default() });
        let book = Book { sheets: vec![s], ..Default::default() };
        let mut buf = Vec::new();
        write(&book, Cursor::new(&mut buf)).unwrap();
        let mut z = zip::ZipArchive::new(Cursor::new(&buf)).unwrap();
        let mut st = String::new();
        z.by_name("xl/styles.xml").unwrap().read_to_string(&mut st).unwrap();
        let font0 = st.split("<font>").nth(1).expect("書体が無い");
        assert!(font0.contains(r#"<sz val="11"/>"#), "標準の大きさが無い: {font0}");
        let mut sh = String::new();
        z.by_name("xl/worksheets/sheet1.xml").unwrap().read_to_string(&mut sh).unwrap();
        assert!(sh.contains(r#"<sheetFormatPr defaultRowHeight="18.75" customHeight="1""#), "行の既定の高さが無い: {sh}");
        // 読み戻すと同じ既定になる
        let (back, _) = crate::xlsx::read(Cursor::new(&buf)).unwrap();
        assert_eq!(back.sheets[0].default_row_height, Some(book::DEFAULT_ROW_PT));
        assert_eq!(back.default_font.as_ref().map(|(_, pt)| *pt), Some(book::DEFAULT_CELL_PT));
    }

    #[test]
    fn every_relationship_points_at_a_part_in_a_fresh_book() {
        let mut s = Sheet { name: "帳票".into(), ..Default::default() };
        s.set(Pos { row: 0, col: 0 }, Cell {
            formula: None, value: Value::Text("品名".into()), fmt: CellFormat::default() });
        let book = Book { sheets: vec![s], ..Default::default() };
        assert!(book.theme.is_empty(), "新しいブックはテーマを持たない前提");
        let mut buf = Vec::new();
        write(&book, Cursor::new(&mut buf)).unwrap();
        let bad = dangling_targets(&buf);
        assert!(bad.is_empty(), "包みに無い部品を指す関係: {bad:?}");
        let bad = unreferenced_parts(&buf);
        assert!(bad.is_empty(), "どの関係からも指されていない部品: {bad:?}");
    }

    #[test]
    fn every_relationship_points_at_a_part_when_a_theme_is_kept() {
        let mut s = Sheet { name: "帳票".into(), ..Default::default() };
        s.set(Pos { row: 0, col: 0 }, Cell {
            formula: None, value: Value::Text("品名".into()), fmt: CellFormat::default() });
        let book = Book {
            sheets: vec![s],
            theme: vec!["FFFFFF".into(), "000000".into()],
            ..Default::default()
        };
        let mut buf = Vec::new();
        write(&book, Cursor::new(&mut buf)).unwrap();
        let bad = dangling_targets(&buf);
        assert!(bad.is_empty(), "包みに無い部品を指す関係: {bad:?}");
        let mut z = zip::ZipArchive::new(Cursor::new(&buf)).unwrap();
        assert!(z.by_name("xl/theme/theme1.xml").is_ok(), "テーマがある時は部品も書く");
    }
}

#[cfg(test)]
pub(crate) mod picture_formats {
    use super::*;

    pub(crate) fn samples() -> Vec<(&'static str, &'static str, Vec<u8>)> {
        let mut emf = vec![0u8; 88];
        emf[0] = 1;
        emf[40..44].copy_from_slice(b" EMF");
        let mut bmp = b"BM".to_vec();
        bmp.extend_from_slice(&[0x3A, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x36, 0, 0, 0]);
        vec![
            ("png", "image/png", vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 1, 2]),
            ("jpeg", "image/jpeg", vec![0xFF, 0xD8, 0xFF, 0xE0, 1, 2]),
            ("gif", "image/gif", b"GIF89a\x01\x00\x01\x00".to_vec()),
            ("bmp", "image/bmp", bmp),
            ("tiff", "image/tiff", b"II*\x00\x08\x00\x00\x00".to_vec()),
            ("svg", "image/svg+xml", b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"1\" height=\"1\"/>".to_vec()),
            ("emf", "image/x-emf", emf),
            ("wmf", "image/x-wmf", vec![0xD7, 0xCD, 0xC6, 0x9A, 0, 0, 0, 0, 1, 2]),
            ("webp", "image/webp", b"RIFF\x10\x00\x00\x00WEBPVP8 ".to_vec()),
        ]
    }

    fn text_of(z: &mut zip::ZipArchive<Cursor<Vec<u8>>>, name: &str) -> String {
        let mut s = String::new();
        z.by_name(name).unwrap_or_else(|_| panic!("no {name}")).read_to_string(&mut s).unwrap();
        s
    }

    /// A picture put in with the app is written with the extension, content type and
    /// relationship of its own format (before 2026-11-04 a TIFF, an EMF, a WMF and an SVG were
    /// written as a png part, which Excel cannot open)
    #[test]
    fn every_picture_format_is_written_with_its_own_type() {
        for (ext, mime, bytes) in samples() {
            let mut b = Book::new();
            b.sheets[0].set(Pos::parse("A1").unwrap(), Cell::input("x"));
            b.sheets[0].images_new.push(book::SheetImage { file: String::new(), look: Default::default(), at: Pos::new(2, 3), dx_px: 0.0, dy_px: 0.0, width_px: 30.0, height_px: 20.0, data: bytes.clone(), z: 0 });
            let mut buf = Cursor::new(Vec::new());
            write(&b, &mut buf).expect("written");
            let mut z = zip::ZipArchive::new(Cursor::new(buf.into_inner())).unwrap();
            let ct = text_of(&mut z, "[Content_Types].xml");
            assert!(ct.contains(&format!(r#"Extension="{ext}" ContentType="{mime}""#)), "{ext}: {ct}");
            let mut got = Vec::new();
            let part = if ext == "svg" { "xl/media/imageC2.svg" } else { "xl/media/imageC1." };
            let name = if ext == "svg" { part.to_string() } else { format!("{part}{ext}") };
            z.by_name(&name).unwrap_or_else(|_| panic!("{ext}: no {name}")).read_to_end(&mut got).unwrap();
            assert_eq!(got, bytes, "{ext}");
            if ext == "svg" {
                let drawing = text_of(&mut z, "xl/drawings/drawingC1.xml");
                assert!(drawing.contains("asvg:svgBlip") && drawing.contains(r#"r:embed="rIdC2""#) && drawing.contains(r#"r:embed="rIdC1""#), "{drawing}");
                assert!(z.by_name("xl/media/imageC1.png").is_ok());
            } else {
                // and what is read is what was put in
                let mut again = Cursor::new(Vec::new());
                write(&b, &mut again).expect("written");
                again.set_position(0);
                let (back, _) = read(again).expect("read");
                let back = crate::xlsx::tests::as_received(back);
                assert_eq!(back.sheets[0].images.len(), 1, "{ext}");
                assert_eq!(back.sheets[0].images[0].data, bytes, "{ext}");
            }
        }
    }

    /// A picture whose format cannot be told is reported when the xlsx is written
    #[test]
    fn a_picture_of_an_unknown_format_is_reported_when_the_xlsx_is_written() {
        let mut b = Book::new();
        b.sheets[0].images_new.push(book::SheetImage { file: String::new(), look: Default::default(), at: Pos::new(2, 3), dx_px: 0.0, dy_px: 0.0, width_px: 30.0, height_px: 20.0, data: vec![1, 2, 3], z: 0 });
        let rep = write_with_report(&b, None::<Cursor<Vec<u8>>>, Cursor::new(Vec::new())).expect("written");
        assert!(rep.notes.iter().any(|n| n.contains("画像") && n.contains("保存で失われる")), "{:?}", rep.notes);
        b.sheets[0].images_new[0].data = book::image_format::BLANK_PNG.to_vec();
        let rep = write_with_report(&b, None::<Cursor<Vec<u8>>>, Cursor::new(Vec::new())).expect("written");
        assert!(rep.notes.is_empty(), "{:?}", rep.notes);
    }
}

/// The prefixes `_xlfn.`, `_xlws.` and `_xlpm.` of newer functions in a file
/// ([MS-XLSX] 2.2.2, ECMA-376 Part 1 18.17.7: unknown names are future functions).
#[cfg(test)]
mod xlfn_prefix {
    use super::super::{read, write};
    use book::{Book, Cell, Pos, Value};
    use std::io::{Cursor, Read};

    /// What Excel stores for these cells: the prefixed text
    fn excel_book() -> Book {
        let mut b = Book::new();
        b.sheets[0].name = "Sheet1".into();
        let set = |b: &mut Book, at: &str, v: Value, f: Option<&str>| {
            b.sheets[0].set(
                Pos::parse(at).unwrap(),
                Cell { formula: f.map(str::to_string), value: v, ..Default::default() },
            );
        };
        set(&mut b, "A1", Value::Number(1.0), None);
        set(&mut b, "A2", Value::Number(2.0), None);
        set(&mut b, "B1", Value::Text("one".into()), None);
        set(&mut b, "B2", Value::Text("two".into()), None);
        set(&mut b, "C1", Value::Empty, Some("_xlfn.XLOOKUP(2,A1:A2,B1:B2)"));
        set(&mut b, "C2", Value::Empty, Some("_xlfn.CONCAT(B1,B2)"));
        set(&mut b, "C3", Value::Empty, Some("_xlfn.STDEV.S(A1:A2)"));
        set(&mut b, "C4", Value::Empty, Some("_xlfn.LET(_xlpm.x,5,_xlpm.x*2)"));
        set(&mut b, "C5", Value::Empty, Some("SUM(_xlfn._xlws.SORT(A1:A2,1,-1))"));
        b
    }

    fn saved(b: &Book) -> Vec<u8> {
        let mut buf = Cursor::new(Vec::new());
        write(b, &mut buf).unwrap();
        buf.into_inner()
    }

    fn sheet_xml(bytes: &[u8]) -> String {
        let mut z = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut s = String::new();
        z.by_name("xl/worksheets/sheet1.xml").unwrap().read_to_string(&mut s).unwrap();
        s
    }

    fn val(b: &Book, at: &str) -> Value {
        b.sheets[0].value(Pos::parse(at).unwrap())
    }

    #[test]
    fn prefixed_functions_are_computed_after_reading() {
        let (mut b, _) = read(Cursor::new(saved(&excel_book()))).unwrap();
        book::calc::recalc_all(&mut b);
        assert_eq!(val(&b, "C1"), Value::Text("two".into()));
        assert_eq!(val(&b, "C2"), Value::Text("onetwo".into()));
        assert!(matches!(val(&b, "C3"), Value::Number(n) if (n - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-6), "{:?}", val(&b, "C3"));
        assert_eq!(val(&b, "C4"), Value::Number(10.0));
        assert_eq!(val(&b, "C5"), Value::Number(3.0));
    }

    #[test]
    fn the_plain_name_is_shown_and_the_prefix_comes_back_on_save() {
        let (b, _) = read(Cursor::new(saved(&excel_book()))).unwrap();
        let f = |at: &str| b.sheets[0].get(Pos::parse(at).unwrap()).and_then(|c| c.formula.clone());
        assert_eq!(f("C1").as_deref(), Some("XLOOKUP(2,A1:A2,B1:B2)"));
        assert_eq!(f("C4").as_deref(), Some("LET(x,5,x*2)"));
        let xml = sheet_xml(&saved(&b));
        assert!(xml.contains("<f>_xlfn.XLOOKUP(2,A1:A2,B1:B2)</f>"), "{xml}");
        assert!(xml.contains("<f>_xlfn.CONCAT(B1,B2)</f>"), "{xml}");
        assert!(xml.contains("<f>_xlfn.STDEV.S(A1:A2)</f>"), "{xml}");
        assert!(xml.contains("<f>_xlfn.LET(_xlpm.x,5,_xlpm.x*2)</f>"), "{xml}");
        assert!(xml.contains("<f>SUM(_xlfn._xlws.SORT(A1:A2,1,-1))</f>"), "{xml}");
    }

    #[test]
    fn a_formula_typed_with_a_new_function_is_saved_with_the_prefix() {
        let mut b = Book::new();
        b.sheets[0].set(
            Pos::parse("A1").unwrap(),
            Cell { formula: Some("XLOOKUP(1,B1:B2,C1:C2)+IFERROR(1,2)+SUM(\"XLOOKUP(\")".into()), ..Default::default() },
        );
        let xml = sheet_xml(&saved(&b));
        assert!(xml.contains("_xlfn.XLOOKUP(1,B1:B2,C1:C2)+IFERROR(1,2)+SUM(&quot;XLOOKUP(&quot;)"), "{xml}");
    }

    #[test]
    fn data_validation_and_conditional_formats_follow_the_same_rule() {
        let mut b = Book::new();
        let p = Pos::parse("A1").unwrap();
        b.sheets[0].validations.push(book::Validation {
            kind: "custom".into(),
            formula: "XLOOKUP(A1,B1:B2,C1:C2)>0".into(),
            ..book::Validation::list((p, p), String::new())
        });
        let bytes = saved(&b);
        let mut z = zip::ZipArchive::new(Cursor::new(&bytes)).unwrap();
        let mut xml = String::new();
        z.by_name("xl/worksheets/sheet1.xml").unwrap().read_to_string(&mut xml).unwrap();
        assert!(xml.contains("<formula1>_xlfn.XLOOKUP(A1,B1:B2,C1:C2)>0</formula1>"), "{xml}");
        let (back, _) = read(Cursor::new(bytes)).unwrap();
        assert_eq!(back.sheets[0].validations[0].formula, "XLOOKUP(A1,B1:B2,C1:C2)>0");
    }
}

#[cfg(test)]
mod dynamic_array_marks {
    use super::super::{read, write};
    use book::{Book, Cell, Pos};
    use std::io::{Cursor, Read};

    fn part(bytes: &[u8], name: &str) -> Option<String> {
        let mut z = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut s = String::new();
        z.by_name(name).ok()?.read_to_string(&mut s).ok()?;
        Some(s)
    }

    fn book() -> Book {
        let mut b = Book::new();
        b.sheets[0].name = "Sheet1".into();
        let s = &mut b.sheets[0];
        for (i, n) in [3.0, 1.0, 4.0].iter().enumerate() {
            s.set(Pos::new(i as u32, 0), Cell::input(&n.to_string()));
        }
        for (at, f) in [("C1", "SEQUENCE(2,2)"), ("F1", "UNIQUE(A1:A1)"), ("H1", "SUM(FILTER(A1:A3,A1:A3>2))"), ("H2", "A1*2")] {
            s.set(Pos::parse(at).unwrap(), Cell { formula: Some(f.into()), ..Default::default() });
        }
        s.set(Pos::parse("J1").unwrap(), Cell { formula: Some("SUM(A1:A3*A1:A3)".into()), ..Default::default() });
        s.cse.insert(Pos::parse("J1").unwrap(), (1, 1));
        book::calc::recalc_all(&mut b);
        b
    }

    #[test]
    fn a_spill_is_written_with_cm_ref_and_metadata_and_read_back_as_a_spill() {
        let b = book();
        assert_eq!(b.sheets[0].spills.get(&Pos::parse("C1").unwrap()), Some(&(2, 2)));
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).unwrap();
        let bytes = buf.into_inner();
        let xml = part(&bytes, "xl/worksheets/sheet1.xml").unwrap();
        assert!(xml.contains(r#"<c r="C1" cm="1"><f t="array" ref="C1:D2">_xlfn.SEQUENCE(2,2)</f>"#), "{xml}");
        // A single value of a spilling function is a dynamic array of one cell
        assert!(xml.contains(r#"<c r="F1" cm="1"><f t="array" ref="F1">_xlfn.UNIQUE(A1:A1)</f>"#), "{xml}");
        // A spilling function inside another call, a plain formula and a CSE formula carry no mark
        assert!(xml.contains("<c r=\"H1\"><f>SUM(_xlfn._xlws.FILTER(A1:A3,A1:A3&gt;2))</f>"), "{xml}");
        assert!(xml.contains("<c r=\"H2\"><f>A1*2</f>"), "{xml}");
        assert!(xml.contains(r#"<c r="J1"><f t="array" ref="J1">"#), "{xml}");
        let meta = part(&bytes, "xl/metadata.xml").unwrap();
        assert!(meta.contains(r#"metadataType name="XLDAPR""#) && meta.contains(r#"fDynamic="1""#), "{meta}");
        assert!(part(&bytes, "xl/_rels/workbook.xml.rels").unwrap().contains("/relationships/sheetMetadata\" Target=\"metadata.xml\""));
        assert!(part(&bytes, "[Content_Types].xml").unwrap().contains("/xl/metadata.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheetMetadata+xml\""));
        assert!(part(&bytes, "xl/joSpill.xml").is_some());

        let (back, _) = read(Cursor::new(bytes)).unwrap();
        let s = &back.sheets[0];
        assert_eq!(s.spills.get(&Pos::parse("C1").unwrap()), Some(&(2, 2)));
        assert!(s.spills.contains_key(&Pos::parse("F1").unwrap()));
        assert!(!s.cse.contains_key(&Pos::parse("C1").unwrap()) && !s.cse.contains_key(&Pos::parse("F1").unwrap()));
        assert_eq!(s.cse.get(&Pos::parse("J1").unwrap()), Some(&(1, 1)));
    }

    #[test]
    fn excel_saved_dynamic_array_without_the_own_spill_part_lands_in_spills() {
        // Drop officework's own part: only the Excel marks are left to read
        let b = book();
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).unwrap();
        let bytes = buf.into_inner();
        let mut z = zip::ZipArchive::new(Cursor::new(&bytes)).unwrap();
        let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for i in 0..z.len() {
            let mut f = z.by_index(i).unwrap();
            if f.name() == "xl/joSpill.xml" {
                continue;
            }
            let mut d = Vec::new();
            f.read_to_end(&mut d).unwrap();
            let o: zip::write::FileOptions<'_, ()> = zip::write::FileOptions::default();
            std::io::Write::write_all(&mut { out.start_file(f.name(), o).unwrap(); &mut out }, &d).unwrap();
        }
        let bytes = out.finish().unwrap().into_inner();
        let (back, _) = read(Cursor::new(bytes)).unwrap();
        assert_eq!(back.sheets[0].spills.get(&Pos::parse("C1").unwrap()), Some(&(2, 2)));
        assert!(back.sheets[0].cse.contains_key(&Pos::parse("J1").unwrap()));
    }

    #[test]
    fn a_book_without_dynamic_arrays_has_no_metadata_part() {
        let mut b = Book::new();
        b.sheets[0].set(Pos::parse("A1").unwrap(), Cell { formula: Some("1+1".into()), ..Default::default() });
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).unwrap();
        let bytes = buf.into_inner();
        assert!(part(&bytes, "xl/metadata.xml").is_none());
        assert!(!part(&bytes, "[Content_Types].xml").unwrap().contains("metadata"));
    }

    /// The sheet's AutoFilter with every kind of column filter, the last sort, and the rows it
    /// hides survive a save and a read (ECMA-376 18.3.2.1, 18.3.1.92).
    #[test]
    fn the_sheet_auto_filter_round_trips() {
        use book::{FilterCol, FilterCrit, FilterOp, SheetFilter, SortKey, SortState};
        let mut b = Book::new();
        for r in 0..6u32 {
            b.sheets[0].set(Pos::new(r, 0), Cell::input(&format!("n{r}")));
            b.sheets[0].set(Pos::new(r, 1), Cell::input(&format!("{}", r * 10)));
        }
        let f = SheetFilter {
            a: Pos::new(0, 0),
            b: Pos::new(5, 1),
            cols: vec![
                FilterCol { col: 0, crit: FilterCrit::Values { shown: vec!["n1".into(), "n2".into()], blank: true } },
                FilterCol {
                    col: 1,
                    crit: FilterCrit::Custom {
                        a: (FilterOp::Ge, "10".into()),
                        b: Some((FilterOp::Contains, "ab".into())),
                        and: false,
                    },
                },
            ],
            sort: Some(SortState {
                a: Pos::new(0, 0),
                b: Pos::new(5, 1),
                keys: vec![SortKey { index: 1, desc: true }],
                case_sensitive: true,
                by_row: false,
            }),
        };
        b.sheets[0].filter = Some(f.clone());
        b.sheets[0].filter_hidden.insert(3);
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).unwrap();
        let bytes = buf.into_inner();
        let sheet = part(&bytes, "xl/worksheets/sheet1.xml").unwrap();
        assert!(sheet.contains(r#"<autoFilter ref="A1:B6">"#), "{sheet}");
        assert!(sheet.contains(r#"<row r="4" hidden="1">"#), "{sheet}");
        let (back, _) = read(Cursor::new(bytes)).unwrap();
        let g = back.sheets[0].filter.clone().expect("the filter is lost");
        assert_eq!(g, f);
        assert!(back.sheets[0].filter_hidden.contains(&3), "the hidden row stays the filter's");
        assert!(!back.sheets[0].row_hidden.contains(&3));
    }

    /// Top 10, average and colour filters, and a table's filter state.
    #[test]
    fn top10_average_color_and_table_filters_round_trip() {
        use book::{FilterCol, FilterCrit, SheetFilter};
        let mut b = Book::new();
        for r in 0..4u32 {
            b.sheets[0].set(Pos::new(r, 0), Cell::input(&format!("{}", r)));
        }
        let mk = |crit| SheetFilter { a: Pos::new(0, 0), b: Pos::new(3, 2), cols: vec![FilterCol { col: 1, crit }], sort: None };
        for crit in [
            FilterCrit::Top10 { top: false, count: 20, percent: true },
            FilterCrit::Average { above: false },
            FilterCrit::Color { font: false, rgb: Some("FFC7CE".into()) },
            FilterCrit::Color { font: true, rgb: Some("006100".into()) },
        ] {
            b.sheets[0].filter = Some(mk(crit.clone()));
            let mut buf = Cursor::new(Vec::new());
            write(&b, &mut buf).unwrap();
            buf.set_position(0);
            let (back, _) = read(buf).unwrap();
            assert_eq!(back.sheets[0].filter, Some(mk(crit)));
        }
        b.sheets[0].filter = None;
        b.sheets[0].tables.push(book::TableDef { name: "T".into(), a: Pos::new(0, 0), b: Pos::new(3, 2), ..Default::default() });
        b.sheets[0].table_filters.insert("T".into(), mk(FilterCrit::Average { above: true }));
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).unwrap();
        buf.set_position(0);
        let (back, _) = read(buf).unwrap();
        assert_eq!(back.sheets[0].table_filters.get("T"), Some(&mk(FilterCrit::Average { above: true })));
    }

    /// The rule types of Excel that came after the first ones are read and written as they are.
    #[test]
    fn the_newer_conditional_format_types_round_trip() {
        use book::{CondKind, CondLook, CondMore as M, CondPeriod, CondRule};
        let kinds = vec![
            CondKind::Text("a \"b\" & <c>".into()),
            CondKind::More(M::Begins("ab".into())),
            CondKind::More(M::Ends("a\"b".into())),
            CondKind::More(M::NotContains("x&y".into())),
            CondKind::More(M::Blanks(true)),
            CondKind::More(M::Blanks(false)),
            CondKind::More(M::Errors(true)),
            CondKind::More(M::Errors(false)),
            CondKind::More(M::Period(CondPeriod::LastWeek)),
            CondKind::More(M::TopPercent(15, true)),
            CondKind::More(M::AvgEx { below: true, equal: true, std: 0 }),
            CondKind::More(M::AvgEx { below: false, equal: false, std: 2 }),
        ];
        let mut b = Book::new();
        for k in &kinds {
            b.sheets[0].cond.push(CondRule {
                range: (Pos::new(0, 0), Pos::new(5, 0)),
                kind: k.clone(),
                look: CondLook { fill: Some("FFC7CE".into()), ..Default::default() },
            });
        }
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).unwrap();
        // Excel tests a rule by its formula, so "contains" has one like the others (18.3.1.43)
        let mut xml = String::new();
        zip::ZipArchive::new(&mut buf).unwrap().by_name("xl/worksheets/sheet1.xml").unwrap().read_to_string(&mut xml).unwrap();
        let f = "<formula>NOT(ISERROR(SEARCH(&quot;a &quot;&quot;b&quot;&quot; &amp; &lt;c>&quot;,A1)))</formula>";
        assert!(xml.contains(f), "{xml}");
        buf.set_position(0);
        let (back, rep) = read(buf).unwrap();
        let got: Vec<CondKind> = back.sheets[0].cond.iter().map(|r| r.kind.clone()).collect();
        assert_eq!(got, kinds, "{:?}", rep.unsupported);
    }

    /// An `&` in an address or a place comes back as one character, not as `&amp;`
    #[test]
    fn a_link_with_an_ampersand_reads_back_as_written() {
        let mut b = Book::new();
        b.sheets[0].set(Pos::new(0, 0), Cell::input("a"));
        b.sheets[0].set(Pos::new(1, 0), Cell::input("b"));
        b.sheets[0].links.insert(Pos::new(0, 0), "https://example.com/?a=1&b=2".into());
        b.sheets[0].links.insert(Pos::new(1, 0), "#'A&B'!A1".into());
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).unwrap();
        buf.set_position(0);
        let (back, _) = read(buf).unwrap();
        assert_eq!(back.sheets[0].links, b.sheets[0].links);
    }

    #[test]
    fn a_hyperlink_screen_tip_round_trips() {
        let mut b = Book::new();
        b.sheets[0].set(Pos::new(0, 0), Cell::input("a"));
        b.sheets[0].set(Pos::new(1, 0), Cell::input("b"));
        b.sheets[0].links.insert(Pos::new(0, 0), "https://example.com/?a=1&b=2".into());
        b.sheets[0].link_tips.insert(Pos::new(0, 0), "Go \"there\" & see".into());
        b.sheets[0].links.insert(Pos::new(1, 0), "#Sheet1!B2".into());
        b.sheets[0].link_tips.insert(Pos::new(1, 0), "inside".into());
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).unwrap();
        buf.set_position(0);
        let (back, _) = read(buf).unwrap();
        assert_eq!(back.sheets[0].link_tips, b.sheets[0].link_tips);
    }
}

/// SmartArt in a received xlsx (MS-ODRAWXML 2.1.3; schema in 5.6): the laid-out
/// drawing part is shown as shapes, the frame is not a chart, and a save with
/// the original writes the frame and the diagram parts once.
#[cfg(test)]
mod smartart_tests {
    use super::*;

    const XDR: &str = "http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing";
    const A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
    const PKG: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
    const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    const DGM: &str = "http://schemas.openxmlformats.org/drawingml/2006/diagram";
    const DSP: &str = "http://schemas.microsoft.com/office/drawing/2008/diagram";

    fn sp(name: &str, x: i64, y: i64, fill: &str, text: &str) -> String {
        format!(
            r#"<dsp:sp modelId="{{{name}}}"><dsp:nvSpPr><dsp:cNvPr id="0" name="{name}"/><dsp:cNvSpPr/></dsp:nvSpPr>
<dsp:spPr><a:xfrm><a:off x="{x}" y="{y}"/><a:ext cx="952500" cy="476250"/></a:xfrm><a:prstGeom prst="roundRect"><a:avLst/></a:prstGeom>
<a:solidFill><a:srgbClr val="{fill}"/></a:solidFill><a:ln w="12700"><a:solidFill><a:srgbClr val="FFFFFF"/></a:solidFill></a:ln></dsp:spPr>
<dsp:style><a:lnRef idx="2"><a:scrgbClr r="0" g="0" b="0"/></a:lnRef><a:fillRef idx="1"><a:scrgbClr r="0" g="0" b="0"/></a:fillRef><a:effectRef idx="0"><a:scrgbClr r="0" g="0" b="0"/></a:effectRef><a:fontRef idx="minor"><a:schemeClr val="lt1"/></a:fontRef></dsp:style>
<dsp:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr lang="en-US"/><a:t>{text}</a:t></a:r></a:p></dsp:txBody>
<dsp:txXfrm><a:off x="1" y="1"/><a:ext cx="2" cy="2"/></dsp:txXfrm></dsp:sp>"#
        )
    }

    /// An xlsx with one SmartArt frame at B2 (offset 100000, 200000 EMU in the cell)
    fn xlsx_with_smartart(with_drawing_part: bool) -> Vec<u8> {
        let b = Book::new();
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("write");
        let mut z = zip::ZipArchive::new(Cursor::new(buf.into_inner())).unwrap();
        let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let o = zip::write::SimpleFileOptions::default();
        for i in 0..z.len() {
            let mut f = z.by_index(i).unwrap();
            let name = f.name().to_string();
            let mut body = Vec::new();
            f.read_to_end(&mut body).unwrap();
            if name.ends_with("sheet1.xml") {
                let t = String::from_utf8(body).unwrap();
                body = t
                    .replace("</worksheet>", r#"<drawing r:id="rIdD"/></worksheet>"#)
                    .into_bytes();
            }
            w.start_file(name, o).unwrap();
            w.write_all(&body).unwrap();
        }
        let mut parts: Vec<(&str, String)> = vec![
            (
                "xl/worksheets/_rels/sheet1.xml.rels",
                format!(r#"<Relationships xmlns="{PKG}"><Relationship Id="rIdD" Type="{REL}/drawing" Target="../drawings/drawing1.xml"/></Relationships>"#),
            ),
            (
                "xl/drawings/drawing1.xml",
                format!(
                    r#"<xdr:wsDr xmlns:xdr="{XDR}" xmlns:a="{A}" xmlns:r="{REL}"><xdr:twoCellAnchor>
<xdr:from><xdr:col>1</xdr:col><xdr:colOff>100000</xdr:colOff><xdr:row>1</xdr:row><xdr:rowOff>200000</xdr:rowOff></xdr:from>
<xdr:to><xdr:col>6</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>12</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to>
<xdr:graphicFrame macro=""><xdr:nvGraphicFramePr><xdr:cNvPr id="2" name="Diagram 1"/><xdr:cNvGraphicFramePr/></xdr:nvGraphicFramePr>
<xdr:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/></xdr:xfrm>
<a:graphic><a:graphicData uri="{DGM}"><dgm:relIds xmlns:dgm="{DGM}" r:dm="rId1" r:lo="rId2" r:qs="rId3" r:cs="rId4"/></a:graphicData></a:graphic>
</xdr:graphicFrame><xdr:clientData/></xdr:twoCellAnchor></xdr:wsDr>"#
                ),
            ),
            (
                "xl/drawings/_rels/drawing1.xml.rels",
                format!(
                    r#"<Relationships xmlns="{PKG}"><Relationship Id="rId1" Type="{REL}/diagramData" Target="../diagrams/data1.xml"/>{}</Relationships>"#,
                    if with_drawing_part {
                        r#"<Relationship Id="rId6" Type="http://schemas.microsoft.com/office/2007/relationships/diagramDrawing" Target="../diagrams/drawing1.xml"/>"#
                    } else {
                        ""
                    }
                ),
            ),
            (
                "xl/diagrams/data1.xml",
                format!(
                    r#"<dgm:dataModel xmlns:dgm="{DGM}" xmlns:a="{A}"><dgm:ptLst/><dgm:extLst><a:ext uri="http://schemas.microsoft.com/office/drawing/2008/diagram"><dsp:dataModelExt xmlns:dsp="{DSP}" relId="rId6" minVer="{DGM}"/></a:ext></dgm:extLst></dgm:dataModel>"#
                ),
            ),
        ];
        if with_drawing_part {
            parts.push((
                "xl/diagrams/drawing1.xml",
                format!(
                    r#"<dsp:drawing xmlns:dgm="{DGM}" xmlns:dsp="{DSP}" xmlns:a="{A}"><dsp:spTree><dsp:nvGrpSpPr><dsp:cNvPr id="0" name=""/><dsp:cNvGrpSpPr/></dsp:nvGrpSpPr><dsp:grpSpPr/>{}{}{}</dsp:spTree></dsp:drawing>"#,
                    sp("one", 0, 0, "4472C4", "First"),
                    sp("two", 1000000, 0, "ED7D31", "Second"),
                    sp("three", 2000000, 500000, "A5A5A5", "Third"),
                ),
            ));
        }
        for (name, body) in parts {
            w.start_file(name, o).unwrap();
            w.write_all(body.as_bytes()).unwrap();
        }
        w.finish().unwrap().into_inner()
    }

    #[test]
    fn a_smartart_is_shown_as_shapes_and_is_not_a_chart() {
        let (b, rep) = read(Cursor::new(xlsx_with_smartart(true))).unwrap();
        let sh = &b.sheets[0];
        assert_eq!(sh.shapes.len(), 3);
        assert!(!rep.unsupported.iter().any(|(w, _)| w.contains("グラフ")), "{:?}", rep.unsupported);
        let s = &sh.shapes[1];
        assert_eq!(s.at, Pos::new(1, 1));
        assert_eq!(s.kind, "roundRect");
        // frame offset (100000, 200000) + the shape's own (1000000, 0), in px
        assert_eq!(s.dx_px, 1_100_000.0 / 9525.0);
        assert_eq!(s.dy_px, 200_000.0 / 9525.0);
        assert_eq!(s.width_px, 100.0);
        assert_eq!(s.height_px, 50.0);
        assert_eq!(s.text.as_deref(), Some("Second"));
        // the fill is the shape's own, not the colour of dsp:style
        assert_eq!(s.fill.as_deref(), Some("ED7D31"));
        assert_eq!(s.rot, 0.0);
        assert_eq!(sh.shapes[2].dy_px, 700_000.0 / 9525.0);
    }

    /// `dsp:style/a:fontRef` gives the text colour (white here, theme lt1); a run's own colour
    /// wins over it, and the style's fill reference never replaces the shape's own fill
    #[test]
    fn a_smartart_text_takes_the_font_reference_colour() {
        let (b, _) = read(Cursor::new(xlsx_with_smartart(true))).unwrap();
        for s in &b.sheets[0].shapes {
            assert_eq!(s.text_fmt.color.as_deref(), Some("FFFFFF"), "{:?}", s.name);
        }
        let own = format!(
            r#"<dsp:drawing xmlns:dsp="{DSP}" xmlns:a="{A}"><dsp:spTree>{}</dsp:spTree></dsp:drawing>"#,
            sp("x", 0, 0, "4472C4", "T").replace(
                r#"<a:rPr lang="en-US"/>"#,
                r#"<a:rPr lang="en-US"><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill></a:rPr>"#
            )
        );
        let theme: Vec<String> = book::theme::OFFICE.iter().map(|s| s.to_string()).collect();
        let v = parse_diagram_drawing(&own, &theme);
        assert_eq!(v[0].4.text_fmt.color.as_deref(), Some("FF0000"));
        assert_eq!(v[0].4.fill.as_deref(), Some("4472C4"));
    }

    /// A shape in a `dsp:grpSp` is placed by the group's `a:xfrm` (ECMA-376 20.1.7.6): its
    /// offset and size are scaled from the child coordinates (`chOff`, `chExt`) to the group's
    #[test]
    fn a_shape_in_a_group_follows_the_group_transform() {
        let one = sp("g", 1000, 500, "4472C4", "G");
        let xml = format!(
            r#"<dsp:drawing xmlns:dsp="{DSP}" xmlns:a="{A}"><dsp:spTree><dsp:nvGrpSpPr/><dsp:grpSpPr/>
<dsp:grpSp><dsp:nvGrpSpPr/><dsp:grpSpPr><a:xfrm><a:off x="10000" y="20000"/><a:ext cx="2000000" cy="1000000"/><a:chOff x="500" y="100"/><a:chExt cx="1000000" cy="500000"/></a:xfrm></dsp:grpSpPr>{one}</dsp:grpSp>
{}</dsp:spTree></dsp:drawing>"#,
            sp("free", 7, 8, "ED7D31", "F")
        );
        let theme: Vec<String> = book::theme::OFFICE.iter().map(|s| s.to_string()).collect();
        let v = parse_diagram_drawing(&xml, &theme);
        assert_eq!(v.len(), 2);
        // scale 2 on both axes: x = 10000 + (1000 - 500) * 2, y = 20000 + (500 - 100) * 2
        assert_eq!((v[0].0, v[0].1), (11000, 20800));
        assert_eq!((v[0].2, v[0].3), (1_905_000, 952_500));
        // the shape outside the group keeps its own place
        assert_eq!((v[1].0, v[1].1, v[1].2), (7, 8, 952_500));
    }

    /// A connector of Excel's own org chart (cut from the diagram drawing part of a real file,
    /// Excel 16.0 build 20625): its `a:path` has no `w` / `h`, so the points are in the
    /// units of the shape's own extent (ECMA-376 20.1.9.15, `default="0"` in dml-main.xsd).
    /// They were read against 1000 and the line ran off the page.
    #[test]
    fn a_connector_path_without_a_size_uses_the_extent_of_the_shape() {
        let cn = r#"<dsp:sp modelId="{3002E91F-A470-4774-831C-8FB18EF28117}"><dsp:nvSpPr><dsp:cNvPr id="0" name=""/><dsp:cNvSpPr/></dsp:nvSpPr><dsp:spPr><a:xfrm><a:off x="1905000" y="567112"/><a:ext cx="1347801" cy="1024774"/></a:xfrm><a:custGeom><a:avLst/><a:gdLst/><a:ahLst/><a:cxnLst/><a:rect l="0" t="0" r="0" b="0"/><a:pathLst><a:path><a:moveTo><a:pt x="0" y="0"/></a:moveTo><a:lnTo><a:pt x="0" y="907816"/></a:lnTo><a:lnTo><a:pt x="1347801" y="907816"/></a:lnTo><a:lnTo><a:pt x="1347801" y="1024774"/></a:lnTo></a:path></a:pathLst></a:custGeom><a:noFill/><a:ln w="19050" cap="flat" cmpd="sng" algn="ctr"><a:solidFill><a:schemeClr val="accent1"><a:shade val="60000"/></a:schemeClr></a:solidFill><a:prstDash val="solid"/><a:miter lim="800000"/></a:ln><a:effectLst/></dsp:spPr><dsp:style><a:lnRef idx="2"><a:scrgbClr r="0" g="0" b="0"/></a:lnRef><a:fillRef idx="0"><a:scrgbClr r="0" g="0" b="0"/></a:fillRef><a:effectRef idx="0"><a:scrgbClr r="0" g="0" b="0"/></a:effectRef><a:fontRef idx="minor"><a:schemeClr val="tx1"/></a:fontRef></dsp:style></dsp:sp>"#;
        let xml = format!(r#"<dsp:drawing xmlns:dsp="{DSP}" xmlns:a="{A}"><dsp:spTree>{cn}</dsp:spTree></dsp:drawing>"#);
        let theme: Vec<String> = book::theme::OFFICE.iter().map(|s| s.to_string()).collect();
        let v = parse_diagram_drawing(&xml, &theme);
        assert_eq!(v.len(), 1);
        let (x, y, cx, cy, s) = &v[0];
        assert_eq!((*x, *y, *cx, *cy), (1_905_000, 567_112, 1_347_801, 1_024_774));
        assert_eq!(s.points.len(), 4);
        let near = |a: f32, b: f32| (a - b).abs() < 1e-4;
        // the box is the whole path: every point lies inside it, the last at its bottom right
        assert!(s.points.iter().all(|p| (0.0..=1.0).contains(&p.at.0) && (0.0..=1.0).contains(&p.at.1)), "{:?}", s.points);
        assert!(near(s.points[2].at.0, 1.0) && near(s.points[2].at.1, 907_816.0 / 1_024_774.0));
        assert!(near(s.points[3].at.0, 1.0) && near(s.points[3].at.1, 1.0));
        assert_eq!((s.flip_h, s.flip_v, s.rot), (false, false, 0.0));
        // no fill: the connector is a line only
        assert_eq!(s.fill, None);
        assert!(s.line.is_some());
        // a `w` / `h` the file states still wins
        let own = xml.replace("<a:path>", r#"<a:path w="2695602" h="2049548">"#);
        let v = parse_diagram_drawing(&own, &theme);
        assert!(near(v[0].4.points[3].at.0, 0.5) && near(v[0].4.points[3].at.1, 0.5), "{:?}", v[0].4.points);
    }

    /// WordArt of Excel (`a:rPr` with an outline `a:ln` first and then the fill): text art is
    /// drawn as plain letters, and a solid outline gives their colour (it is what makes the
    /// letters readable); without an outline the fill does. Colour transforms (tint, satMod, ...)
    /// apply. The outline width is not the width of the shape's line.
    #[test]
    fn wordart_letters_take_the_run_outline_colour_else_the_fill() {
        let one = |rpr: &str| {
            let xml = format!(
                r#"<xdr:wsDr xmlns:xdr="{XDR}" xmlns:a="{A}"><xdr:oneCellAnchor><xdr:from><xdr:col>3</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>27</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:ext cx="2954655" cy="864789"/><xdr:sp macro="" textlink=""><xdr:nvSpPr><xdr:cNvPr id="4" name="x"/><xdr:cNvSpPr/></xdr:nvSpPr><xdr:spPr><a:xfrm><a:off x="1" y="1"/><a:ext cx="2954655" cy="864789"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:noFill/></xdr:spPr><xdr:txBody><a:bodyPr wrap="none"/><a:lstStyle/><a:p><a:r><a:rPr lang="ja-JP" sz="3600">{rpr}<a:latin typeface="MS Gothic"/></a:rPr><a:t>A</a:t></a:r></a:p></xdr:txBody></xdr:sp><xdr:clientData/></xdr:oneCellAnchor></xdr:wsDr>"#
            );
            match parse_drawing_anchors(&xml).remove(0).5 {
                DrawKind::Shape(s) => *s,
                _ => panic!("not a shape"),
            }
        };
        // the real run: outline tx2 (dark), fill bg2 (light)
        let real = one(r#"<a:ln w="12700"><a:solidFill><a:srgbClr val="112233"/></a:solidFill><a:prstDash val="solid"/></a:ln><a:solidFill><a:srgbClr val="DDEEFF"/></a:solidFill><a:effectLst><a:outerShdw blurRad="41275" dist="20320"><a:srgbClr val="000000"/></a:outerShdw></a:effectLst>"#);
        assert_eq!(real.text_fmt.color.as_deref(), Some("112233"));
        assert_eq!(real.line_w, 1.5, "the outline of a run is not the line of the shape");
        assert_eq!(real.line, None);
        // outline only
        let outline = one(r#"<a:ln w="12700"><a:solidFill><a:srgbClr val="112233"/></a:solidFill></a:ln><a:noFill/>"#);
        assert_eq!(outline.text_fmt.color.as_deref(), Some("112233"));
        // an outline with colour transforms: tint 50% of 00FF00 is BCFFBC
        let tinted = one(r#"<a:ln w="12700"><a:solidFill><a:srgbClr val="00FF00"><a:tint val="50000"/></a:srgbClr></a:solidFill></a:ln><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill>"#);
        assert_eq!(tinted.text_fmt.color.as_deref(), Some("BCFFBC"));
        // no outline: the fill, with its transforms
        let fill_only = one(r#"<a:solidFill><a:srgbClr val="00FF00"><a:tint val="50000"/></a:srgbClr></a:solidFill>"#);
        assert_eq!(fill_only.text_fmt.color.as_deref(), Some("BCFFBC"));
        // an outline without a colour (a:noFill) does not give the letter colour
        let no_line = one(r#"<a:ln><a:noFill/></a:ln><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill>"#);
        assert_eq!(no_line.text_fmt.color.as_deref(), Some("FF0000"));
        // a fill and an outline-less run are as before
        let plain = one(r#"<a:solidFill><a:srgbClr val="FF0000"/></a:solidFill>"#);
        assert_eq!(plain.text_fmt.color.as_deref(), Some("FF0000"));
    }

    #[test]
    fn a_smartart_without_the_drawing_part_shows_nothing_and_is_not_a_chart() {
        let (b, rep) = read(Cursor::new(xlsx_with_smartart(false))).unwrap();
        assert!(b.sheets[0].shapes.is_empty());
        assert!(!rep.unsupported.iter().any(|(w, _)| w.contains("グラフ")), "{:?}", rep.unsupported);
        assert!(rep.unsupported.iter().any(|(w, _)| w.contains("SmartArt")));
    }

    #[test]
    fn a_smartart_is_kept_once_through_save_and_adds_no_shape() {
        let src = xlsx_with_smartart(true);
        let (b, _) = read(Cursor::new(src.clone())).unwrap();
        let mut out = Cursor::new(Vec::new());
        write_with(&b, Some(Cursor::new(src)), &mut out).expect("write");
        let saved = out.into_inner();
        let mut z = zip::ZipArchive::new(Cursor::new(saved.clone())).unwrap();
        let mut text = |n: &str| {
            let mut s = String::new();
            z.by_name(n).unwrap().read_to_string(&mut s).unwrap();
            s
        };
        let d = text("xl/drawings/drawing1.xml");
        assert_eq!(d.matches("<xdr:graphicFrame").count(), 1);
        assert_eq!(d.matches("<xdr:sp").count(), 0, "display shapes were written");
        assert_eq!(text("xl/diagrams/drawing1.xml").matches("<dsp:sp ").count(), 3);
        assert!(text("xl/diagrams/data1.xml").contains("dataModelExt"));
        assert!(text("xl/drawings/_rels/drawing1.xml.rels").contains("diagramDrawing"));
        // read again: the same three shapes
        let (b3, _) = read(Cursor::new(saved)).unwrap();
        assert_eq!(b3.sheets[0].shapes.len(), 3);
    }

    /// What a save with the original does to the shapes that were read: the
    /// list `Sheet::shapes` is display only, so a moved or deleted received
    /// shape comes back as it was received (the app does not let the user
    /// select one; a macro can still change it). A shape added in the app
    /// (`shapes_new`) is written
    #[test]
    fn edits_to_a_received_shape_are_not_written_but_new_shapes_are() {
        let src = xlsx_with_smartart(true);
        let (mut b, _) = read(Cursor::new(src.clone())).unwrap();
        let old = b.sheets[0].shapes[0].dx_px;
        b.sheets[0].shapes[0].dx_px += 50.0;
        b.sheets[0].shapes.pop();
        b.sheets[0].shapes_new.push(book::SheetShape { kind: "rect".into(), width_px: 40.0, height_px: 20.0, ..Default::default() });
        let mut out = Cursor::new(Vec::new());
        write_with(&b, Some(Cursor::new(src)), &mut out).expect("write");
        let (b2, _) = read(Cursor::new(out.into_inner())).unwrap();
        let b2 = crate::xlsx::tests::as_received(b2);
        // the moved shape is where it was, the deleted one is back, the new one is added
        assert_eq!(b2.sheets[0].shapes.len(), 3 + 1);
        assert_eq!(b2.sheets[0].shapes[0].dx_px, old);
    }
}

/// What a received xlsx keeps when it is opened and saved again (beta condition 1)
#[cfg(test)]
mod kept_on_save {
    use super::*;

    pub(super) const HEAD: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;
    const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

    /// A zip of the given parts, with the package rels and `[Content_Types].xml` added
    pub(super) fn pack(parts: &[(&str, String)]) -> Vec<u8> {
        let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let o: zip::write::FileOptions<'_, ()> = Default::default();
        for (n, d) in parts {
            out.start_file(*n, o).unwrap();
            out.write_all(d.as_bytes()).unwrap();
        }
        out.finish().unwrap().into_inner()
    }

    pub(super) fn text_of(zip_bytes: &[u8], name: &str) -> Option<String> {
        let mut z = zip::ZipArchive::new(Cursor::new(zip_bytes)).unwrap();
        let mut s = String::new();
        z.by_name(name).ok()?.read_to_string(&mut s).ok()?;
        Some(s)
    }

    pub(super) fn save(src: &[u8]) -> (Book, Vec<u8>) {
        let (b, _) = crate::xlsx::read(Cursor::new(src.to_vec())).unwrap();
        let mut out = Vec::new();
        crate::xlsx::write_with(&b, Some(Cursor::new(src.to_vec())), Cursor::new(&mut out)).unwrap();
        (b, out)
    }

    /// One worksheet and one chart sheet whose drawing holds a chart
    #[test]
    fn a_chart_sheet_stays_a_chart_sheet_with_its_chart() {
        let chart = format!(r#"{HEAD}<c:chartSpace xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart"><c:chart><c:plotArea><c:barChart/></c:plotArea></c:chart></c:chartSpace>"#);
        let parts = vec![
            ("[Content_Types].xml", format!(r#"{HEAD}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/><Override PartName="/xl/chartsheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.chartsheet+xml"/><Override PartName="/xl/drawings/drawing1.xml" ContentType="application/vnd.openxmlformats-officedocument.drawing+xml"/><Override PartName="/xl/charts/chart1.xml" ContentType="application/vnd.openxmlformats-officedocument.drawingml.chart+xml"/></Types>"#)),
            ("_rels/.rels", format!(r#"{HEAD}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL}/officeDocument" Target="xl/workbook.xml"/></Relationships>"#)),
            ("xl/workbook.xml", format!(r#"{HEAD}<workbook xmlns="{MAIN}" xmlns:r="{REL}"><sheets><sheet name="Data" sheetId="1" r:id="rId1"/><sheet name="Graph" sheetId="2" r:id="rId2"/></sheets></workbook>"#)),
            ("xl/_rels/workbook.xml.rels", format!(r#"{HEAD}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL}/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="{REL}/chartsheet" Target="chartsheets/sheet1.xml"/></Relationships>"#)),
            ("xl/worksheets/sheet1.xml", format!(r#"{HEAD}<worksheet xmlns="{MAIN}"><sheetData><row r="1"><c r="A1"><v>3</v></c></row></sheetData></worksheet>"#)),
            ("xl/chartsheets/sheet1.xml", format!(r#"{HEAD}<chartsheet xmlns="{MAIN}" xmlns:r="{REL}"><sheetViews><sheetView workbookViewId="0" zoomToFit="1"/></sheetViews><drawing r:id="rId1"/></chartsheet>"#)),
            ("xl/chartsheets/_rels/sheet1.xml.rels", format!(r#"{HEAD}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL}/drawing" Target="../drawings/drawing1.xml"/></Relationships>"#)),
            ("xl/drawings/drawing1.xml", format!(r#"{HEAD}<xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><xdr:absoluteAnchor><xdr:pos x="0" y="0"/><xdr:ext cx="9000000" cy="6000000"/><xdr:graphicFrame macro=""><xdr:nvGraphicFramePr><xdr:cNvPr id="2" name="Chart 1"/><xdr:cNvGraphicFramePr/></xdr:nvGraphicFramePr><xdr:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/></xdr:xfrm><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/chart"><c:chart xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:r="{REL}" r:id="rId1"/></a:graphicData></a:graphic></xdr:graphicFrame><xdr:clientData/></xdr:absoluteAnchor></xdr:wsDr>"#)),
            ("xl/drawings/_rels/drawing1.xml.rels", format!(r#"{HEAD}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL}/chart" Target="../charts/chart1.xml"/></Relationships>"#)),
            ("xl/charts/chart1.xml", chart.clone()),
        ];
        let src = pack(&parts);
        let (b, out) = save(&src);
        assert!(!b.sheets[0].chartsheet);
        assert!(b.sheets[1].chartsheet, "the chart sheet was not recognised");
        for (n, d) in &parts {
            if n.starts_with("xl/chart") || n.starts_with("xl/drawings") {
                assert_eq!(text_of(&out, n).as_deref(), Some(d.as_str()), "{n} changed");
            }
        }
        let rels = text_of(&out, "xl/_rels/workbook.xml.rels").unwrap();
        assert!(rels.contains(r#"Target="chartsheets/sheet1.xml""#) && rels.contains("/chartsheet\""), "{rels}");
        assert!(rels.contains(r#"Target="worksheets/sheet1.xml""#), "{rels}");
        assert!(text_of(&out, "xl/worksheets/sheet2.xml").is_none(), "an empty worksheet was written for it");
        let ct = text_of(&out, "[Content_Types].xml").unwrap();
        assert_eq!(ct.matches("/xl/chartsheets/sheet1.xml").count(), 1, "{ct}");
        assert_eq!(ct.matches("/xl/worksheets/sheet1.xml").count(), 1, "{ct}");
        assert_eq!(ct.matches("/xl/worksheets/sheet2.xml").count(), 0, "{ct}");
        let (again, _) = crate::xlsx::read(Cursor::new(out)).unwrap();
        assert_eq!(again.sheets.len(), 2);
        assert!(again.sheets[1].chartsheet);
        assert_eq!(again.sheets[1].name, "Graph");
    }

    /// A workbook of one worksheet (`sheet`), with the given `styles.xml` and extra parts
    pub(super) fn one_sheet(sheet: &str, styles: &str, extra: &[(&str, String)]) -> Vec<u8> {
        let mut parts = vec![
            ("[Content_Types].xml", format!(r#"{HEAD}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/><Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/></Types>"#)),
            ("_rels/.rels", format!(r#"{HEAD}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL}/officeDocument" Target="xl/workbook.xml"/></Relationships>"#)),
            ("xl/workbook.xml", format!(r#"{HEAD}<workbook xmlns="{MAIN}" xmlns:r="{REL}"><sheets><sheet name="S" sheetId="1" r:id="rId1"/></sheets></workbook>"#)),
            ("xl/_rels/workbook.xml.rels", format!(r#"{HEAD}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL}/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="{REL}/styles" Target="styles.xml"/></Relationships>"#)),
            ("xl/worksheets/sheet1.xml", format!(r#"{HEAD}<worksheet xmlns="{MAIN}" xmlns:r="{REL}">{sheet}</worksheet>"#)),
            ("xl/styles.xml", format!(r#"{HEAD}<styleSheet xmlns="{MAIN}">{styles}</styleSheet>"#)),
        ];
        parts.extend(extra.iter().cloned());
        pack(&parts)
    }

    const DATA: &str = r#"<sheetData><row r="1"><c r="A1"><v>1</v></c><c r="B1"><v>2</v></c><c r="C1"><v>3</v></c></row></sheetData>"#;
    const FONTS: &str = r#"<fonts count="1"><font><sz val="11"/><name val="Calibri"/></font></fonts><fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills><borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs><cellXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/></cellXfs>"#;

    #[test]
    fn a_rule_over_several_ranges_stops_if_true_and_keeps_its_dxf() {
        let styles = format!(r#"{FONTS}<dxfs count="2"><dxf><font><b/></font></dxf><dxf><font><color rgb="FFFF0000"/></font><border><left style="thin"><color auto="1"/></left><right style="thin"><color auto="1"/></right><top style="thin"><color auto="1"/></top><bottom style="thin"><color auto="1"/></bottom></border></dxf></dxfs>"#);
        let sheet = format!(r#"{DATA}<conditionalFormatting sqref="A1 C1:D2"><cfRule type="cellIs" dxfId="1" priority="1" stopIfTrue="1" operator="greaterThan"><formula>1</formula></cfRule></conditionalFormatting>"#);
        let src = one_sheet(&sheet, &styles, &[]);
        let (b, out) = save(&src);
        assert_eq!(b.sheets[0].cond.len(), 2, "one rule for each range");
        assert!(b.sheets[0].cond.iter().all(|c| c.look.opts.stop));
        let sh = text_of(&out, "xl/worksheets/sheet1.xml").unwrap();
        assert_eq!(sh.matches(r#"stopIfTrue="1""#).count(), 2, "{sh}");
        assert_eq!(sh.matches(r#"dxfId="1""#).count(), 2, "{sh}");
        let st = text_of(&out, "xl/styles.xml").unwrap();
        assert!(st.contains(r#"<left style="thin">"#) && st.contains(r#"<dxfs count="2">"#), "{st}");
        // a changed look is a new dxf; the old one stays for others
        let mut b2 = b.clone();
        b2.sheets[0].cond[0].look.fill = Some("00FF00".into());
        let mut out2 = Vec::new();
        crate::xlsx::write_with(&b2, Some(Cursor::new(src.clone())), Cursor::new(&mut out2)).unwrap();
        let sh2 = text_of(&out2, "xl/worksheets/sheet1.xml").unwrap();
        assert!(sh2.contains(r#"dxfId="2""#) && sh2.contains(r#"dxfId="1""#), "{sh2}");
    }

    /// A chart sheet part may have the same file name as a worksheet part (`sheet1.xml` in
    /// another folder); it must not take the tables of the worksheet
    #[test]
    fn a_chart_sheet_does_not_read_the_rels_of_the_worksheet_of_the_same_name() {
        let src = pack(&[
            ("xl/workbook.xml", format!(r#"{HEAD}<workbook xmlns="{MAIN}" xmlns:r="{REL}"><sheets><sheet name="Data" sheetId="1" r:id="rId1"/><sheet name="Graph" sheetId="2" r:id="rId2"/></sheets></workbook>"#)),
            ("xl/_rels/workbook.xml.rels", format!(r#"{HEAD}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL}/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="{REL}/chartsheet" Target="/xl/chartsheets/sheet1.xml"/></Relationships>"#)),
            ("xl/worksheets/sheet1.xml", format!(r#"{HEAD}<worksheet xmlns="{MAIN}" xmlns:r="{REL}"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>h</t></is></c></row></sheetData><tableParts count="1"><tablePart r:id="rId1"/></tableParts></worksheet>"#)),
            ("xl/worksheets/_rels/sheet1.xml.rels", format!(r#"{HEAD}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL}/table" Target="../tables/table1.xml"/></Relationships>"#)),
            ("xl/tables/table1.xml", format!(r#"{HEAD}<table xmlns="{MAIN}" id="1" name="T" displayName="T" ref="A1:A2"><tableColumns count="1"><tableColumn id="1" name="h"/></tableColumns></table>"#)),
            ("xl/chartsheets/sheet1.xml", format!(r#"{HEAD}<chartsheet xmlns="{MAIN}" xmlns:r="{REL}"><sheetViews><sheetView workbookViewId="0"/></sheetViews></chartsheet>"#)),
        ]);
        let (b, _) = crate::xlsx::read(Cursor::new(src)).unwrap();
        assert_eq!(b.sheets[0].tables.len(), 1);
        assert!(b.sheets[1].chartsheet && b.sheets[1].tables.is_empty(), "{:?}", b.sheets[1].tables);
    }

    /// A cell without `s` has the first cell format (ECMA-376 18.3.1.4: `s` is 0 by default)
    #[test]
    fn a_cell_without_a_style_number_has_the_first_cell_format() {
        let styles = FONTS.replace("<cellXfs count=\"1\"><xf numFmtId=\"0\"", "<cellXfs count=\"1\"><xf numFmtId=\"3\"");
        assert!(styles.contains(r#"numFmtId="3""#), "{styles}");
        let sheet = r#"<sheetData><row r="1"><c r="A1"><v>1234</v></c><c r="B1" s="0"><v>1</v></c></row></sheetData>"#;
        let src = one_sheet(sheet, &styles, &[]);
        let (b, _) = crate::xlsx::read(Cursor::new(src)).unwrap();
        for a in ["A1", "B1"] {
            let c = b.sheets[0].get(Pos::parse(a).unwrap()).unwrap();
            assert_eq!(c.fmt.number_format.as_deref(), Some("#,##0"), "{a}");
        }
    }

    /// A name of one sheet that is a formula stays a name of that sheet (18.2.5 localSheetId)
    #[test]
    fn a_formula_name_of_a_sheet_keeps_its_sheet() {
        let src = one_sheet(DATA, FONTS, &[]);
        let mut z = zip::ZipArchive::new(Cursor::new(src)).unwrap();
        let mut parts = Vec::new();
        for i in 0..z.len() {
            let mut f = z.by_index(i).unwrap();
            let mut s = String::new();
            f.read_to_string(&mut s).unwrap();
            let s = s.replace("</sheets>", "</sheets><definedNames><definedName name=\"today\" localSheetId=\"0\">TODAY()</definedName></definedNames>");
            parts.push((f.name().to_string(), s));
        }
        let parts: Vec<(&str, String)> = parts.iter().map(|(n, s)| (n.as_str(), s.clone())).collect();
        let (b, _) = crate::xlsx::read(Cursor::new(pack(&parts))).unwrap();
        assert_eq!(b.names_raw, [r#"<definedName name="today" localSheetId="0">TODAY()</definedName>"#]);
    }

    #[test]
    fn a_rule_that_cannot_be_held_and_the_extension_of_an_icon_set_are_kept() {
        let x14 = r#"xmlns:x14="http://schemas.microsoft.com/office/spreadsheetml/2009/9/main""#;
        let sheet = format!(r#"{DATA}<conditionalFormatting sqref="A1:A3"><cfRule type="cellIs" priority="1" operator="between"><formula>$B$1</formula><formula>$C$1</formula></cfRule></conditionalFormatting><conditionalFormatting sqref="B1:B3"><cfRule type="iconSet" priority="2"><iconSet iconSet="3Arrows"><cfvo type="percent" val="0"/><cfvo type="percent" val="33"/><cfvo type="percent" val="67"/></iconSet><extLst><ext uri="{{B025F937-C7B1-47D3-B67F-A62EFF666E3E}}" {x14}><x14:id>{{AAAAAAAA-0000-4000-8000-000000000001}}</x14:id></ext></extLst></cfRule></conditionalFormatting><extLst><ext uri="{{78C0D931-6437-407d-A8EE-F0AAD7539E65}}" {x14}><x14:conditionalFormattings><x14:conditionalFormatting xmlns:xm="http://schemas.microsoft.com/office/excel/2006/main"><x14:cfRule type="iconSet" priority="3" id="{{AAAAAAAA-0000-4000-8000-000000000001}}"><x14:iconSet iconSet="3Arrows" custom="1"><x14:cfvo type="percent"><xm:f>0</xm:f></x14:cfvo><x14:cfvo type="percent"><xm:f>33</xm:f></x14:cfvo><x14:cfvo type="percent"><xm:f>67</xm:f></x14:cfvo><x14:cfIcon iconSet="3Flags" iconId="0"/><x14:cfIcon iconSet="3Arrows" iconId="1"/><x14:cfIcon iconSet="3Arrows" iconId="2"/></x14:iconSet></x14:cfRule><xm:sqref>B1:B3</xm:sqref></x14:conditionalFormatting></x14:conditionalFormattings></ext></extLst>"#);
        let src = one_sheet(&sheet, FONTS, &[]);
        let (b, out) = save(&src);
        assert_eq!(b.sheets[0].cond.len(), 1, "the icon set is a rule of the model");
        assert_eq!(b.sheets[0].cond_raw.len(), 1, "the rule between two cell references is kept as written");
        assert_eq!(b.sheets[0].cond_x14_raw.len(), 1);
        let sh = text_of(&out, "xl/worksheets/sheet1.xml").unwrap();
        assert!(sh.contains("<formula>$B$1</formula>"), "{sh}");
        assert!(sh.contains(r#"<x14:cfIcon iconSet="3Flags" iconId="0"/>"#), "{sh}");
        assert!(sh.contains("<x14:id>{AAAAAAAA-0000-4000-8000-000000000001}</x14:id>"), "{sh}");
        // the priorities are not used twice
        let pri: Vec<&str> = sh.match_indices(" priority=\"").map(|(i, _)| &sh[i + 11..i + 12]).collect();
        let mut u = pri.clone();
        u.sort();
        u.dedup();
        assert_eq!(pri.len(), u.len(), "{pri:?}");
        // deleting the rule takes its extension with it
        let mut b2 = b.clone();
        b2.sheets[0].cond.clear();
        let mut out2 = Vec::new();
        crate::xlsx::write_with(&b2, Some(Cursor::new(src)), Cursor::new(&mut out2)).unwrap();
        let sh2 = text_of(&out2, "xl/worksheets/sheet1.xml").unwrap();
        assert!(!sh2.contains("x14:cfIcon") && sh2.contains("<formula>$B$1</formula>"), "{sh2}");
    }

    /// ECMA-376 18.3.1.10: the lowest number is the highest priority, wherever the rule stands
    #[test]
    fn the_rules_come_in_the_order_of_their_priority() {
        let sheet = format!(r#"{DATA}<conditionalFormatting sqref="A1:C1"><cfRule type="cellIs" dxfId="0" priority="7" operator="greaterThan"><formula>1</formula></cfRule></conditionalFormatting><conditionalFormatting sqref="B1"><cfRule type="cellIs" dxfId="1" priority="2" stopIfTrue="1" operator="greaterThan"><formula>1</formula></cfRule></conditionalFormatting>"#);
        let styles = format!(r#"{FONTS}<dxfs count="2"><dxf><font><b/></font><fill><patternFill><bgColor rgb="FF00FF00"/></patternFill></fill></dxf><dxf><fill><patternFill><bgColor rgb="FFFF0000"/></patternFill></fill></dxf></dxfs>"#);
        let (b, out) = save(&one_sheet(&sheet, &styles, &[]));
        let back = crate::xlsx::read(Cursor::new(out)).unwrap().0;
        for b in [&b, &back] {
            let at: Vec<String> = b.sheets[0].cond.iter().map(|r| r.range.0.a1()).collect();
            assert_eq!(at, ["B1", "A1"]);
            assert_eq!(b.sheets[0].cond.iter().map(|r| r.look.opts.stop).collect::<Vec<_>>(), [true, false]);
        }
    }

    /// The rules that Excel 2010 and later write only in the extension: one with a formula that
    /// names another sheet, and an icon set of one's own icons
    #[test]
    fn the_rules_of_the_extension_alone_are_shown_and_written_again() {
        let rule = r#"<x14:conditionalFormatting xmlns:xm="http://schemas.microsoft.com/office/excel/2006/main"><x14:cfRule type="expression" priority="1" id="{AAAAAAAA-0000-4000-8000-000000000001}"><xm:f>S!$A$1&lt;A1</xm:f><x14:dxf><font><b/></font><border><left style="thin"><color auto="1"/></left></border></x14:dxf></x14:cfRule><xm:sqref>A1:C1</xm:sqref></x14:conditionalFormatting>"#;
        let icons = r#"<x14:conditionalFormatting xmlns:xm="http://schemas.microsoft.com/office/excel/2006/main"><x14:cfRule type="iconSet" priority="2" id="{AAAAAAAA-0000-4000-8000-000000000002}"><x14:iconSet iconSet="3Flags" showValue="0" custom="1"><x14:cfvo type="percent"><xm:f>0</xm:f></x14:cfvo><x14:cfvo type="num"><xm:f>2</xm:f></x14:cfvo><x14:cfvo type="num" gte="0"><xm:f>2</xm:f></x14:cfvo><x14:cfIcon iconSet="NoIcons" iconId="0"/><x14:cfIcon iconSet="3Flags" iconId="1"/><x14:cfIcon iconSet="3Symbols2" iconId="2"/></x14:iconSet></x14:cfRule><xm:sqref>A1:C1</xm:sqref></x14:conditionalFormatting>"#;
        let sheet = format!(r#"{DATA}<extLst><ext uri="{{78C0D931-6437-407d-A8EE-F0AAD7539E65}}" xmlns:x14="http://schemas.microsoft.com/office/spreadsheetml/2009/9/main"><x14:conditionalFormattings>{rule}{icons}</x14:conditionalFormattings></ext></extLst>"#);
        let src = one_sheet(&sheet, FONTS, &[]);
        let (b, out) = save(&src);
        let back = crate::xlsx::read(Cursor::new(out.clone())).unwrap().0;
        for b in [&b, &back] {
            let s = &b.sheets[0];
            assert_eq!((s.cond.len(), s.cond_x14_raw.len()), (2, 0));
            assert_eq!(s.cond[0].look.bold, Some(true));
            assert_eq!(s.cond[1].look.opts.icons, [("NoIcons".to_string(), 0), ("3Flags".into(), 1), ("3Symbols2".into(), 2)]);
            assert!(s.cond[1].look.opts.hide_value);
            let ready = b.cond_ready(0, &|_| true);
            let hit = |c| ready[0].0.hits(Pos::new(0, c), &Value::Number(0.0), &ready[0].1);
            assert_eq!([hit(0), hit(1), hit(2)], [false, true, true]);
        }
        let sh = text_of(&out, "xl/worksheets/sheet1.xml").unwrap();
        assert!(!sh.contains("<cfRule"), "{sh}");
        for part in [
            r#"<xm:f>S!$A$1&lt;A1</xm:f><x14:dxf><font><b/></font><border><left style="thin"><color auto="1"/></left></border></x14:dxf></x14:cfRule><xm:sqref>A1:C1</xm:sqref>"#,
            r#"<x14:cfvo type="num" gte="0"><xm:f>2</xm:f></x14:cfvo><x14:cfIcon iconSet="NoIcons" iconId="0"/>"#,
        ] {
            assert!(sh.contains(part), "{part}\n{sh}");
        }
        // Another look takes the place of the one of the file
        let mut b2 = b.clone();
        b2.sheets[0].cond[0].look.fill = Some("FFFF00".into());
        let mut out2 = Vec::new();
        crate::xlsx::write_with(&b2, Some(Cursor::new(src)), Cursor::new(&mut out2)).unwrap();
        let sh2 = text_of(&out2, "xl/worksheets/sheet1.xml").unwrap();
        assert!(sh2.contains(r#"<x14:dxf><font><b/></font><fill><patternFill><bgColor rgb="FFFFFF00"/></patternFill></fill><border><left style="thin"><color auto="1"/></left></border></x14:dxf>"#), "{sh2}");
    }

    /// The borders, the number format and the pattern of a `dxf` are read, and written when the look
    /// is not that of the file any more
    #[test]
    fn a_rule_holds_borders_a_number_format_and_a_pattern() {
        use book::{BStyle, Edge};
        let sheet = format!(r#"{DATA}<conditionalFormatting sqref="A1"><cfRule type="cellIs" dxfId="0" priority="1" operator="greaterThan"><formula>0</formula></cfRule></conditionalFormatting>"#);
        let styles = format!(r#"{FONTS}<dxfs count="1"><dxf><numFmt numFmtId="183" formatCode="0&quot;人&quot;"/><fill><patternFill patternType="lightUp"><fgColor rgb="FF112233"/><bgColor rgb="FFFFFF00"/></patternFill></fill><border><left/><right style="dashed"><color rgb="FFC00000"/></right><top style="thin"><color auto="1"/></top></border></dxf></dxfs>"#);
        let src = one_sheet(&sheet, &styles, &[]);
        let (mut b, _) = save(&src);
        b.sheets[0].cond[0].look.bold = Some(true);
        let mut out = Vec::new();
        crate::xlsx::write_with(&b, Some(Cursor::new(src)), Cursor::new(&mut out)).unwrap();
        let st = text_of(&out, "xl/styles.xml").unwrap();
        assert!(st.contains(r#"formatCode="0&quot;人&quot;"/><fill><patternFill patternType="lightUp">"#), "{st}");
        let back = crate::xlsx::read(Cursor::new(out)).unwrap().0;
        for b in [&b, &back] {
            let l = &b.sheets[0].cond[0].look;
            assert_eq!(l.number_format.as_deref(), Some("0\"人\""));
            assert_eq!((l.fill.as_deref(), l.hatch.clone()), (Some("FFFF00"), Some(("lightUp".into(), "112233".into()))));
            assert_eq!(l.edges, [Some(Edge::line(BStyle::Thin, None)), None, Some(Edge::OFF), Some(Edge::line(BStyle::Dashed, Some(0xC00000)))]);
        }
    }

    #[test]
    fn ignored_errors_and_a_theme_tab_colour_are_kept() {
        let sheet = format!(r#"<sheetPr><tabColor theme="4"/></sheetPr>{DATA}<ignoredErrors><ignoredError sqref="A1:B1" numberStoredAsText="1"/></ignoredErrors>"#);
        let src = one_sheet(&sheet, FONTS, &[]);
        let (b, out) = save(&src);
        // accent1 of the default theme (theme index 4)
        assert_eq!(b.sheets[0].tab_color.as_deref(), Some("FF156082"));
        let sh = text_of(&out, "xl/worksheets/sheet1.xml").unwrap();
        assert!(sh.contains(r#"<ignoredErrors><ignoredError sqref="A1:B1" numberStoredAsText="1"/></ignoredErrors>"#), "{sh}");
        assert!(sh.contains(r#"<tabColor theme="4"/>"#), "{sh}");
        // A colour that was changed is written as the colour it is
        let mut b2 = b.clone();
        b2.sheets[0].tab_color = Some("FF112233".into());
        let mut out2 = Vec::new();
        crate::xlsx::write_with(&b2, Some(Cursor::new(src)), Cursor::new(&mut out2)).unwrap();
        assert!(text_of(&out2, "xl/worksheets/sheet1.xml").unwrap().contains(r#"<tabColor rgb="FF112233"/>"#));
    }

    #[test]
    fn a_table_keeps_its_dxfs_calculated_columns_sort_state_buttons_and_extension() {
        let sheet = r#"<sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Item</t></is></c><c r="B1" t="inlineStr"><is><t>Cost</t></is></c></row><row r="2"><c r="A2"><v>1</v></c><c r="B2"><f>A2*2</f><v>2</v></c></row></sheetData><tableParts count="1"><tablePart r:id="rId1"/></tableParts>"#.to_string();
        let table = format!(r#"{HEAD}<table xmlns="{MAIN}" id="1" name="Items" displayName="Items" ref="A1:B2" totalsRowShown="0" headerRowDxfId="1" dataDxfId="0" tableBorderDxfId="0"><autoFilter ref="A1:B2"><filterColumn colId="1" hiddenButton="1"/></autoFilter><sortState ref="A2:B2"><sortCondition ref="A2:A2"/></sortState><tableColumns count="2"><tableColumn id="1" name="Item" dataDxfId="0" dataCellStyle="Normal"/><tableColumn id="2" name="Cost" dataDxfId="1"><calculatedColumnFormula>Items[[#This Row],[Item]]*2</calculatedColumnFormula></tableColumn></tableColumns><tableStyleInfo name="TableStyleMedium2" showFirstColumn="0" showLastColumn="0" showRowStripes="1" showColumnStripes="0"/><extLst><ext uri="{{504A1905-F514-4f6f-8877-14C23A59335A}}" xmlns:x14="http://schemas.microsoft.com/office/spreadsheetml/2009/9/main"><x14:table altTextSummary="Items by cost"/></ext></extLst></table>"#);
        let styles = format!(r#"{FONTS}<dxfs count="2"><dxf><font><b/></font></dxf><dxf><font><i/></font></dxf></dxfs>"#);
        let src = one_sheet(&sheet, &styles, &[
            ("xl/worksheets/_rels/sheet1.xml.rels", format!(r#"{HEAD}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL}/table" Target="../tables/table1.xml"/></Relationships>"#)),
            ("xl/tables/table1.xml", table),
        ]);
        let (b, out) = save(&src);
        assert_eq!(b.sheets[0].tables.len(), 1);
        let t = text_of(&out, "xl/tables/table1.xml").unwrap();
        for want in [
            r#"headerRowDxfId="1""#, r#"dataDxfId="0""#, r#"tableBorderDxfId="0""#, r#"totalsRowShown="0""#,
            r#"<filterColumn colId="1" hiddenButton="1"/>"#, r#"<sortCondition ref="A2:A2"/>"#,
            r#"dataCellStyle="Normal""#,
            "<calculatedColumnFormula>Items[[#This Row],[Item]]*2</calculatedColumnFormula>",
            r#"<x14:table altTextSummary="Items by cost"/>"#,
        ] {
            assert!(t.contains(want), "missing {want}: {t}");
        }
        assert_eq!(t.matches("<sortState").count(), 1, "{t}");
        assert_eq!(t.matches("xmlns=").count(), 1, "{t}");
        // and the part is still a table that reads back
        let (again, _) = crate::xlsx::read(Cursor::new(out)).unwrap();
        assert_eq!(again.sheets[0].tables[0].name, "Items");
    }

    #[test]
    fn column_and_row_styles_view_options_phonetic_settings_and_sparklines_are_kept() {
        let x14 = r#"xmlns:x14="http://schemas.microsoft.com/office/spreadsheetml/2009/9/main""#;
        let styles = FONTS_2.to_string();
        let sheet = format!(r#"<sheetViews><sheetView showZeros="0" view="pageBreakPreview" zoomScaleNormal="80" workbookViewId="0"/></sheetViews><sheetFormatPr defaultRowHeight="15"/><cols><col min="1" max="1" width="12" customWidth="1" style="1"/><col min="3" max="3" width="20" customWidth="1"/><col min="5" max="16384" width="9.5" style="1"/></cols><sheetData><row r="1" s="1" customFormat="1"><c r="A1"><v>1</v></c></row><row r="3" s="1" customFormat="1"/></sheetData><phoneticPr fontId="0" type="Hiragana"/><extLst><ext uri="{{05C60535-1F16-4fd2-B633-F4F36F0B64E0}}" {x14}><x14:sparklineGroups xmlns:xm="http://schemas.microsoft.com/office/excel/2006/main"><x14:sparklineGroup lineWeight="1" xr2:uid="{{00000000-0003-0000-0000-000000000000}}"><x14:colorSeries theme="3"/><x14:sparklines><x14:sparkline><xm:f>S!A1:C1</xm:f><xm:sqref>D1</xm:sqref></x14:sparkline></x14:sparklines></x14:sparklineGroup></x14:sparklineGroups></ext></extLst>"#);
        let src = one_sheet(&sheet, &styles, &[]);
        let (_, out) = save(&src);
        let sh = text_of(&out, "xl/worksheets/sheet1.xml").unwrap();
        assert!(sh.contains(r#"showZeros="0""#) && sh.contains(r#"view="pageBreakPreview""#) && sh.contains(r#"zoomScaleNormal="80""#), "{sh}");
        assert!(sh.contains(r#"<phoneticPr fontId="0" type="Hiragana"/>"#), "{sh}");
        assert!(sh.contains("<x14:sparkline><xm:f>S!A1:C1</xm:f>") && !sh.contains("xr2:uid"), "{sh}");
        assert!(sh.contains(r#"<row r="1" s="1" customFormat="1">"#) && sh.contains(r#"<row r="3" s="1" customFormat="1">"#), "{sh}");
        // ranges of `col` do not overlap: 1, gap 2 (default), 3, gap 4, 5..16384
        let cols: Vec<(u32, u32)> = sh
            .match_indices("<col ")
            .map(|(i, _)| {
                let t = &sh[i..sh[i..].find("/>").unwrap() + i];
                let g = |k: &str| -> u32 {
                    let a = t.find(&format!("{k}=\"")).unwrap() + k.len() + 2;
                    t[a..t[a..].find('"').unwrap() + a].parse().unwrap()
                };
                (g("min"), g("max"))
            })
            .collect();
        for w in cols.windows(2) {
            assert!(w[0].1 < w[1].0, "overlapping columns {cols:?}");
        }
        assert_eq!(cols.first().map(|c| c.0), Some(1));
        assert!(sh.contains(r#"min="1" max="1""#) && sh.contains(r#"style="1""#), "{sh}");
        let (again, _) = crate::xlsx::read(Cursor::new(out)).unwrap();
        assert_eq!(again.sheets[0].col_xf.get(&0), Some(&1));
        assert_eq!(again.sheets[0].default_col_xf, Some(1));
        assert_eq!(again.sheets[0].row_xf.get(&2), Some(&1));
    }

    /// A format on a whole column or row is a column style and a row style (`<col style>`,
    /// `<row s customFormat>`), not a cell for every row: a new book with column A coloured is
    /// as small as an empty one, and the format is read back as the column's
    #[test]
    fn a_format_on_a_whole_column_or_row_is_written_as_a_column_or_row_style() {
        let red = || book::CellFormat { fill: Some("FF0000".into()), ..Default::default() };
        let size = |b: &Book| {
            let mut out = Vec::new();
            crate::xlsx::write(b, Cursor::new(&mut out)).unwrap();
            out
        };
        let empty = size(&Book::new());
        let sheet_xml = |bytes: &[u8]| text_of(bytes, "xl/worksheets/sheet1.xml").unwrap();
        let mut b = Book::new();
        b.sheets[0].col_fmt.insert(0, red());
        b.sheets[0].row_fmt.insert(4, book::CellFormat { bold: true, ..Default::default() });
        let out = size(&b);
        let x = sheet_xml(&out);
        assert_eq!(x.matches("<c ").count(), 0, "{x}");
        assert!(x.contains(r#"<col min="1" max="1""#) && x.contains(r#"style=""#), "{x}");
        assert!(x.contains(r#"<row r="5""#) && x.contains(r#"customFormat="1""#), "{x}");
        assert!(out.len() < empty.len() + 400, "the file grew from {} to {} bytes", empty.len(), out.len());
        let (again, _) = crate::xlsx::read(Cursor::new(out.clone())).unwrap();
        assert_eq!(again.sheets[0].col_fmt.get(&0), Some(&red()));
        assert_eq!(again.sheets[0].row_fmt.get(&4).map(|f| f.bold), Some(true));
        assert_eq!(again.sheets[0].cells.len(), 0, "no cell is made for the line");
        // Written again from what was read, it is the same. The width that the column was given
        // for the file (a `col` always has one, 18.3.1.13) is read back as the column's own, so
        // the second file also says customWidth for it
        let again_out = size(&again);
        assert_eq!(sheet_xml(&again_out).replace(r#" customWidth="1""#, ""), x);
        // A line whose format was taken away has no style
        b.sheets[0].col_fmt.clear();
        assert!(!sheet_xml(&size(&b)).contains("<col "));
    }

    /// A file opened and saved with no edit keeps the style numbers of its columns and rows,
    /// and a line that was changed gets a style of the new format
    #[test]
    fn the_style_of_a_column_or_row_stays_while_unchanged_and_follows_an_edit() {
        let styles = FONTS_2.to_string();
        let sheet = r#"<cols><col min="1" max="1" width="12" customWidth="1" style="1"/></cols><sheetData><row r="3" s="1" customFormat="1"/></sheetData>"#;
        let src = one_sheet(sheet, &styles, &[]);
        let (b, out) = save(&src);
        assert_eq!(b.sheets[0].col_fmt.get(&0).map(|f| f.align), Some(book::HAlign::Center));
        let x = text_of(&out, "xl/worksheets/sheet1.xml").unwrap();
        assert!(x.contains(r#"style="1""#) && x.contains(r#"<row r="3" s="1" customFormat="1""#), "{x}");
        let mut b2 = b.clone();
        b2.sheets[0].col_fmt.get_mut(&0).unwrap().bold = true;
        b2.sheets[0].row_fmt.clear();
        let mut out2 = Vec::new();
        crate::xlsx::write_with(&b2, Some(Cursor::new(src.clone())), Cursor::new(&mut out2)).unwrap();
        let x2 = text_of(&out2, "xl/worksheets/sheet1.xml").unwrap();
        assert!(x2.contains(r#"style="2""#) && !x2.contains("customFormat"), "{x2}");
        let (again, _) = crate::xlsx::read(Cursor::new(out2)).unwrap();
        assert!(again.sheets[0].col_fmt[&0].bold && again.sheets[0].row_fmt.is_empty());
    }

    const FONTS_2: &str = r#"<fonts count="1"><font><sz val="11"/><name val="Calibri"/></font></fonts><fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills><borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs><cellXfs count="2"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0" applyAlignment="1"><alignment horizontal="center"/></xf></cellXfs>"#;

    /// The segments of a reading (`rPh` with `sb` and `eb`) and `phoneticPr` stay while the
    /// reading is as it was; a reading that was edited is written whole
    #[test]
    fn the_segments_of_a_furigana_stay_unless_the_reading_is_changed() {
        let sst = format!(r#"{HEAD}<sst xmlns="{MAIN}" count="1" uniqueCount="1"><si><t>債務証券</t><rPh sb="0" eb="2"><t>サイム</t></rPh><rPh sb="2" eb="4"><t>ショウケン</t></rPh><phoneticPr fontId="8" type="noConversion"/></si></sst>"#);
        let sheet = r#"<sheetData><row r="1"><c r="A1" t="s"><v>0</v></c></row></sheetData>"#;
        let mut src_parts = vec![("xl/sharedStrings.xml", sst)];
        let src = one_sheet(sheet, FONTS, &std::mem::take(&mut src_parts));
        let (b, out) = save(&src);
        assert_eq!(b.sheets[0].phonetics.get(&Pos::new(0, 0)).map(|s| s.as_str()), Some("サイムショウケン"));
        let s = text_of(&out, "xl/sharedStrings.xml").unwrap();
        assert!(s.contains(r#"<rPh sb="0" eb="2"><t>サイム</t></rPh><rPh sb="2" eb="4"><t>ショウケン</t></rPh>"#), "{s}");
        assert!(s.contains(r#"type="noConversion""#), "{s}");
        let mut b2 = b.clone();
        b2.sheets[0].phonetics.insert(Pos::new(0, 0), "ザイム".into());
        let mut out2 = Vec::new();
        crate::xlsx::write_with(&b2, Some(Cursor::new(src)), Cursor::new(&mut out2)).unwrap();
        let s2 = text_of(&out2, "xl/sharedStrings.xml").unwrap();
        assert!(s2.contains(r#"<rPh sb="0" eb="4"><t>ザイム</t></rPh>"#), "{s2}");
    }

    /// Hyperlink text, the position of a validation message, the sheet's code name and
    /// outline settings, the selected cell and the consolidation are kept
    #[test]
    fn link_text_validation_windows_sheet_settings_selection_and_consolidation_are_kept() {
        let sheet = r#"<sheetPr codeName="Sheet1" filterMode="1"><tabColor theme="5" tint="0.39997558519241921"/><outlinePr summaryBelow="0" summaryRight="0"/><pageSetUpPr autoPageBreaks="0"/></sheetPr><dimension ref="A1"/><sheetViews><sheetView tabSelected="1" topLeftCell="B3" workbookViewId="0"><selection activeCell="C5" sqref="C5:D6"/></sheetView></sheetViews><sheetFormatPr defaultRowHeight="15"/><sheetData><row r="1"><c r="A1"><v>1</v></c></row></sheetData><dataConsolidate function="sum" link="1"><dataRefs count="1"><dataRef ref="A1:B2" sheet="Other"/></dataRefs></dataConsolidate><dataValidations count="1" xWindow="100" yWindow="200"><dataValidation type="whole" imeMode="hiragana" allowBlank="1" showErrorMessage="1" sqref="A1"><formula1>1</formula1></dataValidation></dataValidations>"#;
        let sheet = format!(r#"{sheet}<hyperlinks><hyperlink ref="A1:B2" location="Other!A1" display="Go &amp; see"/></hyperlinks>"#);
        let src = one_sheet(&sheet, FONTS, &[]);
        let (_, out) = save(&src);
        let sh = text_of(&out, "xl/worksheets/sheet1.xml").unwrap();
        assert!(sh.contains(r#"codeName="Sheet1""#) && sh.contains(r#"filterMode="1""#), "{sh}");
        assert!(sh.contains(r#"<outlinePr summaryBelow="0" summaryRight="0"/>"#), "{sh}");
        assert!(sh.contains(r#"autoPageBreaks="0""#), "{sh}");
        assert!(sh.contains(r#"tabSelected="1""#) && sh.contains(r#"topLeftCell="B3""#), "{sh}");
        assert!(sh.contains(r#"<selection activeCell="C5" sqref="C5:D6"/>"#), "{sh}");
        assert!(sh.contains(r#"<dataConsolidate function="sum" link="1"><dataRefs count="1"><dataRef ref="A1:B2" sheet="Other"/></dataRefs></dataConsolidate>"#), "{sh}");
        assert!(sh.find("<dataConsolidate").unwrap() < sh.find("<dataValidations").unwrap());
        assert!(sh.contains(r#"xWindow="100""#) && sh.contains(r#"yWindow="200""#) && sh.contains(r#"imeMode="hiragana""#), "{sh}");
        assert!(sh.contains(r#"showErrorMessage="1""#) && sh.contains(r#"showInputMessage="0""#), "{sh}");
        assert!(sh.contains(r#"display="Go &amp; see""#), "{sh}");
        assert_eq!(sh.matches("<hyperlink ").count(), 4, "{sh}");
        assert!(sh.contains(r#"<tabColor theme="5" tint="0.39997558519241921"/>"#), "{sh}");
        // The order of sheetPr children and of the sheet itself is the schema's
        assert!(sh.find("<sheetPr").unwrap() < sh.find("<sheetViews").unwrap());
    }

    /// A selection read with a frozen pane is dropped when the pane is changed
    #[test]
    fn a_selection_is_not_written_for_another_frozen_pane() {
        let sheet = r#"<sheetViews><sheetView workbookViewId="0"><pane xSplit="1" topLeftCell="B1" activePane="topRight" state="frozen"/><selection pane="topRight" activeCell="B1" sqref="B1"/></sheetView></sheetViews><sheetData><row r="1"><c r="A1"><v>1</v></c></row></sheetData>"#;
        let src = one_sheet(sheet, FONTS, &[]);
        let (b, out) = save(&src);
        assert!(text_of(&out, "xl/worksheets/sheet1.xml").unwrap().contains(r#"<selection pane="topRight""#));
        let mut b2 = b.clone();
        b2.sheets[0].freeze = Some(book::FreezePane { frozen_rows: 1, frozen_columns: 0 });
        let mut out2 = Vec::new();
        crate::xlsx::write_with(&b2, Some(Cursor::new(src)), Cursor::new(&mut out2)).unwrap();
        assert!(!text_of(&out2, "xl/worksheets/sheet1.xml").unwrap().contains("<selection"));
    }

    /// The theme colours of a data bar and a colour scale come back as theme colours
    #[test]
    fn the_theme_colours_of_a_data_bar_and_a_colour_scale_stay_theme_colours() {
        let sheet = r#"<sheetData><row r="1"><c r="A1"><v>1</v></c><c r="B1"><v>2</v></c></row></sheetData><conditionalFormatting sqref="A1"><cfRule type="dataBar" priority="1"><dataBar><cfvo type="min"/><cfvo type="max"/><color theme="4" tint="-0.25"/></dataBar></cfRule></conditionalFormatting><conditionalFormatting sqref="B1"><cfRule type="colorScale" priority="2"><colorScale><cfvo type="min"/><cfvo type="max"/><color theme="5"/><color rgb="FF00FF00"/></colorScale></cfRule></conditionalFormatting>"#;
        let (_, out) = save(&one_sheet(sheet, FONTS, &[]));
        let sh = text_of(&out, "xl/worksheets/sheet1.xml").unwrap();
        assert!(sh.contains(r#"<color theme="4" tint="-0.25"/></dataBar>"#), "{sh}");
        assert!(sh.contains(r#"<color theme="5"/><color rgb="FF00FF00"/></colorScale>"#), "{sh}");
    }

    /// The runs of a comment and the box of its note stay while the comment is not edited
    #[test]
    fn a_comment_keeps_its_runs_and_its_box_until_it_is_edited() {
        let comments = format!(r#"{HEAD}<comments xmlns="{MAIN}"><authors><author>Kato</author></authors><commentList><comment ref="B2" authorId="0" shapeId="0"><text><r><rPr><b/><sz val="9"/><rFont val="Tahoma"/></rPr><t>Kato:</t></r><r><rPr><sz val="9"/><rFont val="Tahoma"/></rPr><t xml:space="preserve">
check this</t></r></text></comment></commentList></comments>"#);
        let vml = r##"<xml xmlns:v="urn:schemas-microsoft-com:vml" xmlns:o="urn:schemas-microsoft-com:office:office" xmlns:x="urn:schemas-microsoft-com:office:excel"><o:shapelayout v:ext="edit"><o:idmap v:ext="edit" data="1"/></o:shapelayout><v:shapetype id="_x0000_t202" coordsize="21600,21600" o:spt="202" path="m,l,21600r21600,l21600,xe"><v:path gradientshapeok="t" o:connecttype="rect"/></v:shapetype><v:shape id="_x0000_s1030" type="#_x0000_t202" style="position:absolute;margin-left:200pt;margin-top:10pt;width:300pt;height:90pt;z-index:1;visibility:hidden" fillcolor="#ffffe1"><x:ClientData ObjectType="Note"><x:Anchor>3, 15, 1, 10, 6, 15, 6, 4</x:Anchor><x:Row>1</x:Row><x:Column>1</x:Column></x:ClientData></v:shape></xml>"##.to_string();
        let rels = format!(r#"{HEAD}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL}/comments" Target="../comments1.xml"/><Relationship Id="rId2" Type="{REL}/vmlDrawing" Target="../drawings/vmlDrawing1.vml"/></Relationships>"#);
        let sheet = format!(r#"{DATA}<legacyDrawing r:id="rId2"/>"#);
        let src = one_sheet(&sheet, FONTS, &[("xl/comments1.xml", comments), ("xl/drawings/vmlDrawing1.vml", vml), ("xl/worksheets/_rels/sheet1.xml.rels", rels)]);
        let (b, out) = save(&src);
        assert_eq!(b.sheets[0].comments.len(), 1);
        let cm = text_of(&out, "xl/comments1.xml").unwrap();
        assert!(cm.contains(r#"<rPr><b/><sz val="9"/><rFont val="Tahoma"/></rPr><t>Kato:</t>"#), "{cm}");
        let v = text_of(&out, "xl/drawings/vmlDrawing1.vml").unwrap();
        assert!(v.contains("<x:Anchor>3, 15, 1, 10, 6, 15, 6, 4</x:Anchor>") && v.contains(r#"id="_x0000_s1030""#), "{v}");
        // Edited: the text is written plain and the box is made again
        let mut b2 = b.clone();
        b2.sheets[0].comments.get_mut(&Pos::new(1, 1)).unwrap().entries[0].text = "changed".into();
        let mut out2 = Vec::new();
        crate::xlsx::write_with(&b2, Some(Cursor::new(src)), Cursor::new(&mut out2)).unwrap();
        let cm2 = text_of(&out2, "xl/comments1.xml").unwrap();
        assert!(cm2.contains("changed") && !cm2.contains("Tahoma"), "{cm2}");
        assert!(!text_of(&out2, "xl/drawings/vmlDrawing1.vml").unwrap().contains("<x:Anchor>"));
    }

    /// The box of a comment goes with its cell when a row comes in above it: the row and the
    /// column the box names and the cells of its corners (Euro-Office moves the box the same way)
    #[test]
    fn the_box_of_a_comment_follows_the_row_that_comes_in_above() {
        let comments = format!(r#"{HEAD}<comments xmlns="{MAIN}"><authors><author>Kato</author></authors><commentList><comment ref="B2" authorId="0" shapeId="0"><text><r><t>note</t></r></text></comment></commentList></comments>"#);
        let vml = r##"<xml xmlns:v="urn:schemas-microsoft-com:vml" xmlns:o="urn:schemas-microsoft-com:office:office" xmlns:x="urn:schemas-microsoft-com:office:excel"><v:shape id="_x0000_s1030" type="#_x0000_t202" style="position:absolute;margin-left:200pt;margin-top:10pt;width:300pt;height:90pt;z-index:1;visibility:hidden" fillcolor="#ffffe1"><x:ClientData ObjectType="Note"><x:Anchor>3, 15, 1, 10, 6, 15, 6, 4</x:Anchor><x:Row>1</x:Row><x:Column>1</x:Column></x:ClientData></v:shape></xml>"##.to_string();
        let rels = format!(r#"{HEAD}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL}/comments" Target="../comments1.xml"/><Relationship Id="rId2" Type="{REL}/vmlDrawing" Target="../drawings/vmlDrawing1.vml"/></Relationships>"#);
        let sheet = format!(r#"{DATA}<legacyDrawing r:id="rId2"/>"#);
        let src = one_sheet(&sheet, FONTS, &[("xl/comments1.xml", comments), ("xl/drawings/vmlDrawing1.vml", vml), ("xl/worksheets/_rels/sheet1.xml.rels", rels)]);
        let (mut b, _) = save(&src);
        b.insert_row_at(0, 0);
        b.insert_col_at_with(0, 0, "Column");
        let mut out = Vec::new();
        crate::xlsx::write_with(&b, Some(Cursor::new(src)), Cursor::new(&mut out)).unwrap();
        let v = text_of(&out, "xl/drawings/vmlDrawing1.vml").unwrap();
        assert!(v.contains("<x:Row>2</x:Row><x:Column>2</x:Column>"), "{v}");
        assert!(v.contains("<x:Anchor>4, 15, 2, 10, 7, 15, 7, 4</x:Anchor>"), "{v}");
        assert!(v.contains(r#"id="_x0000_s1030""#), "the box is the one the file had: {v}");
    }

    /// A string with only a `phoneticPr` keeps it
    #[test]
    fn a_string_with_only_a_phonetic_setting_keeps_it() {
        let sst = format!(r#"{HEAD}<sst xmlns="{MAIN}" count="1" uniqueCount="1"><si><t>合計</t><phoneticPr fontId="0" type="noConversion"/></si></sst>"#);
        let sheet = r#"<sheetData><row r="1"><c r="A1" t="s"><v>0</v></c></row></sheetData>"#;
        let (_, out) = save(&one_sheet(sheet, FONTS, &[("xl/sharedStrings.xml", sst)]));
        let s = text_of(&out, "xl/sharedStrings.xml").unwrap();
        assert!(s.contains(r#"<phoneticPr fontId="0" type="noConversion"/>"#) && !s.contains("<rPh"), "{s}");
    }

    /// The same text with another reading in another cell is another string
    #[test]
    fn the_same_text_with_another_reading_keeps_each_reading() {
        let sst = format!(r#"{HEAD}<sst xmlns="{MAIN}" count="2" uniqueCount="2"><si><t>日本</t><rPh sb="0" eb="2"><t>ニホン</t></rPh><phoneticPr fontId="0"/></si><si><t>日本</t><rPh sb="0" eb="2"><t>ニッポン</t></rPh><phoneticPr fontId="0"/></si></sst>"#);
        let sheet = r#"<sheetData><row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="s"><v>1</v></c></row></sheetData>"#;
        let (b, out) = save(&one_sheet(sheet, FONTS, &[("xl/sharedStrings.xml", sst)]));
        assert_eq!(b.sheets[0].phonetics.get(&Pos::new(0, 0)).map(|s| s.as_str()), Some("ニホン"));
        assert_eq!(b.sheets[0].phonetics.get(&Pos::new(0, 1)).map(|s| s.as_str()), Some("ニッポン"));
        let s = text_of(&out, "xl/sharedStrings.xml").unwrap();
        assert!(s.contains("<t>ニホン</t>") && s.contains("<t>ニッポン</t>"), "{s}");
        let (again, _) = crate::xlsx::read(Cursor::new(out)).unwrap();
        assert_eq!(again.sheets[0].phonetics.get(&Pos::new(0, 1)).map(|s| s.as_str()), Some("ニッポン"));
        assert_eq!(again.sheets[0].phonetics.get(&Pos::new(0, 0)).map(|s| s.as_str()), Some("ニホン"));
    }

    /// A hidden `_FilterDatabase` that points somewhere is kept; one that points at nothing is not
    #[test]
    fn a_hidden_filter_name_that_points_somewhere_is_kept() {
        let mut b = Book::new();
        b.names_raw.push(r#"<definedName name="_xlnm._FilterDatabase" localSheetId="0" hidden="1">Sheet1!$H$19:$K$22</definedName>"#.into());
        b.names_raw.push(r#"<definedName name="_xlnm._FilterDatabase" localSheetId="1" hidden="1">Sheet1!#REF!</definedName>"#.into());
        let x = crate::xlsx::write::defined_names_xml(&b);
        assert!(x.contains(r#"hidden="1">Sheet1!$H$19:$K$22"#) && !x.contains("#REF!"), "{x}");
    }

    /// Form controls (check boxes, buttons, scroll bars) are the legacy VML shapes plus
    /// `<controls>` and one `ctrlProp` part for each. They are carried as they are (before this
    /// they were dropped and the `ctrlProp` parts were left behind)
    #[test]
    fn form_controls_are_carried_with_their_drawing_and_properties() {
        let sheet = format!(r#"{DATA}<legacyDrawing r:id="rId1"/><mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"><mc:Choice Requires="x14"><controls><mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"><mc:Choice Requires="x14"><control shapeId="1025" r:id="rId2" name="Check Box 1"><controlPr defaultSize="0"><anchor moveWithCells="1"><from><xdr:col>1</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>2</xdr:row><xdr:rowOff>0</xdr:rowOff></from><to><xdr:col>3</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>3</xdr:row><xdr:rowOff>0</xdr:rowOff></to></anchor></controlPr></control></mc:Choice></mc:AlternateContent></controls></mc:Choice></mc:AlternateContent>"#);
        let vml = r##"<xml xmlns:v="urn:schemas-microsoft-com:vml" xmlns:o="urn:schemas-microsoft-com:office:office" xmlns:x="urn:schemas-microsoft-com:office:excel"><o:shapelayout v:ext="edit"><o:idmap v:ext="edit" data="1"/></o:shapelayout><v:shapetype id="_x0000_t201" coordsize="21600,21600" o:spt="201" path="m,l,21600r21600,l21600,xe"><v:stroke joinstyle="miter"/></v:shapetype><v:shape id="_x0000_s1025" type="#_x0000_t201"><x:ClientData ObjectType="Checkbox"><x:Anchor>1, 0, 2, 0, 3, 0, 3, 0</x:Anchor></x:ClientData></v:shape></xml>"##.to_string();
        let rels = format!(r#"{HEAD}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL}/vmlDrawing" Target="../drawings/vmlDrawing1.vml"/><Relationship Id="rId2" Type="{REL}/ctrlProp" Target="../ctrlProps/ctrlProp1.xml"/></Relationships>"#);
        let prop = format!(r#"{HEAD}<formControlPr xmlns="http://schemas.microsoft.com/office/spreadsheetml/2009/9/main" objectType="CheckBox"/>"#);
        let src = one_sheet(&sheet, FONTS, &[("xl/drawings/vmlDrawing1.vml", vml), ("xl/ctrlProps/ctrlProp1.xml", prop), ("xl/worksheets/_rels/sheet1.xml.rels", rels)]);
        let (_, out) = save(&src);
        let sh = text_of(&out, "xl/worksheets/sheet1.xml").unwrap();
        assert!(sh.contains(r#"<legacyDrawing r:id="rId1"/>"#), "{sh}");
        assert!(sh.contains(r#"<control shapeId="1025" r:id="rId2" name="Check Box 1">"#), "{sh}");
        // The namespaces the controls use are declared where they are written
        assert!(sh.contains("xmlns:x14=") && sh.contains("xmlns:xdr="), "{sh}");
        assert!(sh.find("<legacyDrawing").unwrap() < sh.find("<mc:AlternateContent").unwrap(), "{sh}");
        let rl = text_of(&out, "xl/worksheets/_rels/sheet1.xml.rels").unwrap();
        assert!(rl.contains(r#"Id="rId1""#) && rl.contains("/vmlDrawing") && rl.contains(r#"Id="rId2""#) && rl.contains("ctrlProp1.xml"), "{rl}");
        assert!(text_of(&out, "xl/drawings/vmlDrawing1.vml").unwrap().contains(r#"ObjectType="Checkbox""#));
        assert!(text_of(&out, "xl/ctrlProps/ctrlProp1.xml").is_some());
        assert!(text_of(&out, "[Content_Types].xml").unwrap().contains(r#"Extension="vml""#));
        // Saved again, the controls are still there (the carried parts read back as originals)
        let (_, out2) = save(&out);
        assert!(text_of(&out2, "xl/worksheets/sheet1.xml").unwrap().contains("<control shapeId=\"1025\""));
        assert!(text_of(&out2, "xl/drawings/vmlDrawing1.vml").unwrap().contains("Checkbox"));
    }

    /// A sheet with comments and form controls has one drawing for both: the boxes of the
    /// comments are the model's and the controls are kept in it, with ids that do not meet
    #[test]
    fn the_drawing_of_comments_keeps_the_controls_that_share_it() {
        let comments = format!(r#"{HEAD}<comments xmlns="{MAIN}"><authors><author>Kato</author></authors><commentList><comment ref="B2" authorId="0"><text><r><t>note</t></r></text></comment></commentList></comments>"#);
        let vml = r##"<xml xmlns:v="urn:schemas-microsoft-com:vml" xmlns:o="urn:schemas-microsoft-com:office:office" xmlns:x="urn:schemas-microsoft-com:office:excel"><o:shapelayout v:ext="edit"><o:idmap v:ext="edit" data="1,3"/></o:shapelayout><v:shapetype id="_x0000_t202" coordsize="21600,21600" o:spt="202" path="m,l,21600r21600,l21600,xe"/><v:shapetype id="_x0000_t201" coordsize="21600,21600" o:spt="201" path="m,l,21600r21600,l21600,xe"/><v:shape id="_x0000_s1025" type="#_x0000_t202"><x:ClientData ObjectType="Note"><x:Row>1</x:Row><x:Column>1</x:Column></x:ClientData></v:shape><v:shape id="_x0000_s3073" type="#_x0000_t201"><x:ClientData ObjectType="Checkbox"/></v:shape><v:shape id="_x0000_s1026" type="#_x0000_t201"><x:ClientData ObjectType="Button"/></v:shape></xml>"##.to_string();
        let rels = format!(r#"{HEAD}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL}/comments" Target="../comments1.xml"/><Relationship Id="rId2" Type="{REL}/vmlDrawing" Target="../drawings/vmlDrawing1.vml"/></Relationships>"#);
        let sheet = format!(r#"{DATA}<legacyDrawing r:id="rId2"/>"#);
        let src = one_sheet(&sheet, FONTS, &[("xl/comments1.xml", comments), ("xl/drawings/vmlDrawing1.vml", vml), ("xl/worksheets/_rels/sheet1.xml.rels", rels)]);
        let (b, out) = save(&src);
        assert_eq!(b.sheets[0].comments.len(), 1);
        let v = text_of(&out, "xl/drawings/vmlDrawing1.vml").unwrap();
        assert!(v.contains(r#"ObjectType="Checkbox""#) && v.contains(r#"ObjectType="Button""#) && v.contains("_x0000_t201"), "{v}");
        assert_eq!(v.matches(r#"ObjectType="Note""#).count(), 1, "{v}");
        assert!(v.contains(r#"data="1,3""#), "{v}");
        let ids: Vec<&str> = v.match_indices("<v:shape id=\"").map(|(i, _)| &v[i + 13..i + 13 + v[i + 13..].find('"').unwrap()]).collect();
        let mut sorted = ids.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(ids.len(), sorted.len(), "shape ids {ids:?}");
        assert_eq!(text_of(&out, "xl/worksheets/sheet1.xml").unwrap().matches("<legacyDrawing ").count(), 1);
    }

    /// The parts a reading is written in stay with the cell (the same text and reading can be
    /// divided differently in two cells), and `ph` (show the reading) stays
    #[test]
    fn the_parts_of_a_reading_and_the_ph_mark_stay_with_each_cell() {
        let sst = format!(r#"{HEAD}<sst xmlns="{MAIN}" count="2" uniqueCount="2"><si><t>技術者名簿</t><rPh sb="0" eb="2"><t>ギジュツ</t></rPh><rPh sb="2" eb="3"><t>シャ</t></rPh><rPh sb="3" eb="5"><t>メイボ</t></rPh><phoneticPr fontId="1"/></si><si><t>技術者名簿</t><rPh sb="0" eb="3"><t>ギジュツシャ</t></rPh><rPh sb="3" eb="5"><t>メイボ</t></rPh><phoneticPr fontId="1"/></si></sst>"#);
        let sheet = r#"<sheetData><row r="1"><c r="A1" t="s" ph="1"><v>0</v></c><c r="B1" t="s"><v>1</v></c></row></sheetData>"#;
        let (b, out) = save(&one_sheet(sheet, FONTS, &[("xl/sharedStrings.xml", sst)]));
        assert!(b.sheets[0].phonetic_show.contains(&Pos::new(0, 0)) && !b.sheets[0].phonetic_show.contains(&Pos::new(0, 1)));
        let s = text_of(&out, "xl/sharedStrings.xml").unwrap();
        assert!(s.contains(r#"<rPh sb="0" eb="2"><t>ギジュツ</t></rPh><rPh sb="2" eb="3"><t>シャ</t></rPh>"#), "{s}");
        assert!(s.contains(r#"<rPh sb="0" eb="3"><t>ギジュツシャ</t></rPh><rPh sb="3" eb="5">"#), "{s}");
        assert_eq!(s.matches("<si>").count(), 2, "{s}");
        let sh = text_of(&out, "xl/worksheets/sheet1.xml").unwrap();
        assert!(sh.contains(r#"<c r="A1" t="s" ph="1">"#) && !sh.contains(r#"<c r="B1" t="s" ph="1">"#), "{sh}");
    }

    /// A sheet that Excel hides from the Unhide list (`veryHidden`) is not shown in it after a
    /// save (ECMA-376 18.18.68 ST_SheetState)
    #[test]
    fn a_very_hidden_sheet_stays_very_hidden() {
        let src = one_sheet(DATA, FONTS, &[]);
        let wb = String::from_utf8(zip_part(&src, "xl/workbook.xml")).unwrap().replace(r#"r:id="rId1"/>"#, r#"state="veryHidden" r:id="rId1"/>"#);
        let src = replace_part(&src, "xl/workbook.xml", wb.as_bytes());
        let (b, out) = save(&src);
        assert!(b.sheets[0].hidden && b.sheets[0].very_hidden);
        let w = text_of(&out, "xl/workbook.xml").unwrap();
        assert!(w.contains(r#"state="veryHidden""#) && !w.contains(r#"state="hidden""#), "{w}");
        // A sheet that was hidden the ordinary way stays so
        let mut b2 = b.clone();
        b2.sheets[0].very_hidden = false;
        let mut out2 = Vec::new();
        crate::xlsx::write_with(&b2, Some(Cursor::new(src)), Cursor::new(&mut out2)).unwrap();
        assert!(text_of(&out2, "xl/workbook.xml").unwrap().contains(r#"state="hidden""#));
    }

    fn zip_part(zip_bytes: &[u8], name: &str) -> Vec<u8> {
        let mut z = zip::ZipArchive::new(Cursor::new(zip_bytes)).unwrap();
        let mut d = Vec::new();
        z.by_name(name).unwrap().read_to_end(&mut d).unwrap();
        d
    }

    /// The same zip with one part replaced
    fn replace_part(zip_bytes: &[u8], name: &str, data: &[u8]) -> Vec<u8> {
        let mut z = zip::ZipArchive::new(Cursor::new(zip_bytes)).unwrap();
        let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let o: zip::write::FileOptions<'_, ()> = Default::default();
        for i in 0..z.len() {
            let mut f = z.by_index(i).unwrap();
            let n = f.name().to_string();
            let mut d = Vec::new();
            f.read_to_end(&mut d).unwrap();
            out.start_file(n.as_str(), o).unwrap();
            out.write_all(if n == name { data } else { &d }).unwrap();
        }
        out.finish().unwrap().into_inner()
    }

    /// A character that XML cannot hold is written as `_xHHHH_`, and a text that looks like such a
    /// code is protected (`_x005F_`), so both read back as they were (ECMA-376 22.9.2.19)
    #[test]
    fn characters_xml_cannot_hold_are_written_as_x_codes_in_strings() {
        let mut b = Book::new();
        b.sheets[0].set(Pos::new(0, 0), Cell::input("a\u{1}b"));
        b.sheets[0].set(Pos::new(1, 0), Cell::input("_x0041_ is text"));
        let mut out = Vec::new();
        crate::xlsx::write_with(&b, None::<Cursor<Vec<u8>>>, Cursor::new(&mut out)).unwrap();
        let s = text_of(&out, "xl/sharedStrings.xml").unwrap();
        assert!(s.contains("a_x0001_b") && s.contains("_x005F_x0041_ is text") && !s.contains('\u{1}'), "{s}");
        let (back, _) = crate::xlsx::read(Cursor::new(out)).unwrap();
        assert_eq!(back.sheets[0].value(Pos::new(0, 0)), book::Value::Text("a\u{1}b".into()));
        assert_eq!(back.sheets[0].value(Pos::new(1, 0)), book::Value::Text("_x0041_ is text".into()));
    }

    /// The project of a macro-enabled file is not written to an .xlsx, and nothing that names it
    /// stays (a relationship or a declaration of a part that is not there makes Excel repair)
    #[test]
    fn a_saved_xlsx_has_no_trace_of_the_vba_project() {
        let src = one_sheet(DATA, FONTS, &[("xl/vbaProject.bin", "BIN".into())]);
        let rels = String::from_utf8(zip_part(&src, "xl/_rels/workbook.xml.rels")).unwrap()
            .replace("</Relationships>", r#"<Relationship Id="rId9" Type="http://schemas.microsoft.com/office/2006/relationships/vbaProject" Target="vbaProject.bin"/></Relationships>"#);
        let src = replace_part(&src, "xl/_rels/workbook.xml.rels", rels.as_bytes());
        let ct = String::from_utf8(zip_part(&src, "[Content_Types].xml")).unwrap()
            .replace("</Types>", r#"<Override PartName="/xl/vbaProject.bin" ContentType="application/vnd.ms-office.vbaProject"/></Types>"#);
        let src = replace_part(&src, "[Content_Types].xml", ct.as_bytes());
        let (_, out) = save(&src);
        assert!(text_of(&out, "xl/vbaProject.bin").is_none());
        assert!(!text_of(&out, "xl/_rels/workbook.xml.rels").unwrap().contains("vbaProject"));
        assert!(!text_of(&out, "[Content_Types].xml").unwrap().contains("vbaProject"));
    }

    /// A one-cell dynamic array (`t="array"` with `cm`, and the XLDAPR mark) stays one after
    /// the recalculation a save does
    #[test]
    fn a_one_cell_dynamic_array_stays_one_after_a_recalculation() {
        let mut b = Book::new();
        b.sheets[0].set(Pos::new(0, 0), Cell::input("3"));
        b.sheets[0].set(Pos::new(0, 1), Cell { formula: Some("IFERROR(A1*2,\"\")".into()), ..Default::default() });
        b.sheets[0].spills.insert(Pos::new(0, 1), (1, 1));
        book::calc::recalc_all(&mut b);
        assert_eq!(b.sheets[0].spills.get(&Pos::new(0, 1)), Some(&(1, 1)));
        let mut out = Vec::new();
        crate::xlsx::write_with(&b, None::<Cursor<Vec<u8>>>, Cursor::new(&mut out)).unwrap();
        let sh = text_of(&out, "xl/worksheets/sheet1.xml").unwrap();
        assert!(sh.contains(r#"<c r="B1" cm="1"><f t="array" ref="B1">"#), "{sh}");
        assert!(text_of(&out, "xl/metadata.xml").is_some());
    }

    /// A styles.xml that is not well-formed (no space between attributes) is not carried to the
    /// saved file as it is
    #[test]
    fn a_styles_part_that_is_not_well_formed_is_not_carried() {
        let src = one_sheet(DATA, FONTS, &[]);
        let styles = String::from_utf8(zip_part(&src, "xl/styles.xml")).unwrap();
        let bad = styles.replacen("<xf ", "<xf a=\"1\"b=\"2\" ", 1);
        assert_ne!(bad, styles);
        let src = replace_part(&src, "xl/styles.xml", bad.as_bytes());
        let (_, out) = save(&src);
        let out_styles = text_of(&out, "xl/styles.xml").unwrap();
        assert!(!out_styles.contains("b=\"2\""), "{out_styles}");
        assert!(super::super::write::well_formed_for_test(out_styles.as_bytes()));
    }
}

/// A line chart in a received xlsx (ECMA-376 21.2, `c:lineChart`): the frame is read
/// into the shapes that the screen and the PDF draw, nothing is reported as skipped,
/// and a save with the original keeps the chart part and the frame as they were.
#[cfg(test)]
mod chart_read_tests {
    use super::*;

    const XDR: &str = "http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing";
    const A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
    const PKG: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
    const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    const C: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";

    fn chart_part(kind: &str) -> String {
        let pts = |m: i32| -> String {
            (0..5).map(|i| format!("<c:pt idx=\"{i}\"><c:v>{}</c:v></c:pt>", (i + 1) * m)).collect()
        };
        format!(
            r#"<c:chartSpace xmlns:c="{C}" xmlns:a="{A}"><c:chart><c:title><c:tx><c:rich><a:bodyPr/><a:p><a:r><a:t>Visitors</a:t></a:r></a:p></c:rich></c:tx></c:title>
<c:plotArea><c:{kind}><c:grouping val="standard"/><c:ser><c:idx val="0"/><c:order val="0"/>
<c:spPr><a:ln w="15875"><a:solidFill><a:srgbClr val="4472C4"/></a:solidFill></a:ln></c:spPr>
<c:cat><c:numRef><c:f>Sheet1!$A$2:$A$6</c:f><c:numCache><c:formatCode>General</c:formatCode><c:ptCount val="5"/>{}</c:numCache></c:numRef></c:cat>
<c:val><c:numRef><c:f>Sheet1!$B$2:$B$6</c:f><c:numCache><c:formatCode>General</c:formatCode><c:ptCount val="5"/>{}</c:numCache></c:numRef></c:val></c:ser>
<c:axId val="10"/><c:axId val="20"/></c:{kind}>
<c:catAx><c:axId val="10"/><c:delete val="0"/></c:catAx>
<c:valAx><c:axId val="20"/><c:delete val="0"/><c:majorGridlines/></c:valAx></c:plotArea></c:chart></c:chartSpace>"#,
            pts(1),
            pts(10)
        )
    }

    fn xlsx_with_chart(kind: &str) -> Vec<u8> {
        // The cells hold the values the chart part caches: a chart is drawn from the cells
        let mut b = Book::new();
        for i in 0..5u32 {
            b.sheets[0].set(Pos::new(i + 1, 0), Cell::input(&format!("{}", i + 1)));
            b.sheets[0].set(Pos::new(i + 1, 1), Cell::input(&format!("{}", (i + 1) * 10)));
        }
        let mut buf = Cursor::new(Vec::new());
        write(&b, &mut buf).expect("write");
        let mut z = zip::ZipArchive::new(Cursor::new(buf.into_inner())).unwrap();
        let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let o = zip::write::SimpleFileOptions::default();
        for i in 0..z.len() {
            let mut f = z.by_index(i).unwrap();
            let name = f.name().to_string();
            let mut body = Vec::new();
            f.read_to_end(&mut body).unwrap();
            if name.ends_with("sheet1.xml") {
                body = String::from_utf8(body).unwrap()
                    .replace("</worksheet>", r#"<drawing r:id="rIdD"/></worksheet>"#).into_bytes();
            }
            w.start_file(name, o).unwrap();
            w.write_all(&body).unwrap();
        }
        let parts: Vec<(&str, String)> = vec![
            ("xl/worksheets/_rels/sheet1.xml.rels", format!(r#"<Relationships xmlns="{PKG}"><Relationship Id="rIdD" Type="{REL}/drawing" Target="../drawings/drawing1.xml"/></Relationships>"#)),
            ("xl/drawings/drawing1.xml", format!(
                r#"<xdr:wsDr xmlns:xdr="{XDR}" xmlns:a="{A}" xmlns:r="{REL}"><xdr:twoCellAnchor editAs="oneCell">
<xdr:from><xdr:col>1</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>2</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from>
<xdr:to><xdr:col>9</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>20</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to>
<xdr:graphicFrame macro=""><xdr:nvGraphicFramePr><xdr:cNvPr id="2" name="Chart 1"/><xdr:cNvGraphicFramePr/></xdr:nvGraphicFramePr>
<xdr:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/></xdr:xfrm>
<a:graphic><a:graphicData uri="{C}"><c:chart xmlns:c="{C}" r:id="rId1"/></a:graphicData></a:graphic>
</xdr:graphicFrame><xdr:clientData/></xdr:twoCellAnchor></xdr:wsDr>"#)),
            ("xl/drawings/_rels/drawing1.xml.rels", format!(r#"<Relationships xmlns="{PKG}"><Relationship Id="rId1" Type="{REL}/chart" Target="../charts/chart1.xml"/></Relationships>"#)),
            ("xl/charts/chart1.xml", chart_part(kind)),
        ];
        for (name, body) in parts {
            w.start_file(name, o).unwrap();
            w.write_all(body.as_bytes()).unwrap();
        }
        w.finish().unwrap().into_inner()
    }

    #[test]
    fn a_line_chart_is_read_into_shapes() {
        let (b, rep) = read(Cursor::new(xlsx_with_chart("lineChart"))).unwrap();
        assert!(!rep.unsupported.iter().any(|(w, _)| w.contains("グラフ")), "{:?}", rep.unsupported);
        let sh = &b.sheets[0];
        // The frame is the first shape, at the cell the chart is anchored to
        assert_eq!(sh.shapes[0].kind, "rect");
        assert_eq!(sh.shapes[0].at, Pos::new(2, 1));
        assert!(sh.shapes[0].width_px > 100.0 && sh.shapes[0].height_px > 100.0);
        assert!(sh.shapes.iter().any(|s| s.text.as_deref() == Some("Visitors")));
        let line = sh.shapes.iter().find(|s| s.kind == "path").expect("the line");
        assert_eq!(line.points.len(), 5);
        assert_eq!(line.line.as_deref(), Some("4472C4"));
    }

    #[test]
    fn a_chart_type_that_is_not_drawn_is_still_reported() {
        let (b, rep) = read(Cursor::new(xlsx_with_chart("stockChart"))).unwrap();
        assert!(rep.unsupported.iter().any(|(w, _)| w.contains("グラフ")), "{:?}", rep.unsupported);
        assert!(b.sheets[0].shapes.is_empty());
    }

    #[test]
    fn a_column_chart_is_read_into_bars() {
        let (b, rep) = read(Cursor::new(xlsx_with_chart("barChart"))).unwrap();
        assert!(!rep.unsupported.iter().any(|(w, _)| w.contains("グラフ")), "{:?}", rep.unsupported);
        let bars = b.sheets[0].shapes.iter().filter(|s| s.kind == "rect" && s.fill.as_deref() == Some("4472C4")).count();
        assert_eq!(bars, 5);
    }

    /// The shapes are display copies: a save writes the original frame and chart part once
    #[test]
    fn a_save_keeps_the_original_chart() {
        for kind in ["lineChart", "barChart"] {
            a_save_keeps_the_original(kind);
        }
    }

    fn a_save_keeps_the_original(kind: &str) {
        let src = xlsx_with_chart(kind);
        let (book, _) = read(Cursor::new(&src)).unwrap();
        let mut out = Vec::new();
        crate::xlsx::write_with(&book, Some(Cursor::new(&src)), Cursor::new(&mut out)).unwrap();
        let mut z = zip::ZipArchive::new(Cursor::new(out)).unwrap();
        let mut get = |n: &str| {
            let mut s = String::new();
            z.by_name(n).unwrap_or_else(|_| panic!("no part {n}")).read_to_string(&mut s).unwrap();
            s
        };
        assert_eq!(get("xl/charts/chart1.xml"), chart_part(kind));
        let d = get("xl/drawings/drawing1.xml");
        assert_eq!(d.matches("<xdr:graphicFrame").count(), 1, "{d}");
        assert!(!d.contains("<xdr:sp>") && !d.contains("<xdr:sp "), "the display shapes were written: {d}");
        // Read again: the same chart
        let (again, _) = read(Cursor::new(z.into_inner().into_inner())).unwrap();
        assert_eq!(again.sheets[0].shapes.len(), book.sheets[0].shapes.len());
    }

    /// A cell without `s` and a column without `style` have format 0 of the file (ECMA-376 18.3.1.4,
    /// 18.3.1.13)
    #[test]
    fn a_cell_without_a_style_has_format_0() {
        let mut b = Book::new();
        b.sheets[0].set(Pos::new(0, 0), Cell::input("a"));
        let mut out = Cursor::new(Vec::new());
        write(&b, &mut out).unwrap();
        let src = crate::tests_damaged::with_part(&out.into_inner(), "xl/styles.xml", |x| {
            let at = x.find("<cellXfs").unwrap();
            let (head, tail) = x.split_at(at);
            let end = tail.find("/>").unwrap();
            let xf = tail[..end].to_string();
            format!(r#"{head}{xf} applyAlignment="1"><alignment vertical="center" indent="1" horizontal="left"/></xf>{}"#, &tail[end + 2..])
        });
        let (b, _) = read(Cursor::new(&src)).unwrap();
        let s = &b.sheets[0];
        assert_eq!((s.get(Pos::new(0, 0)).unwrap().fmt.valign, s.get(Pos::new(0, 0)).unwrap().fmt.indent), (book::VAlign::Middle, 1));
        assert_eq!(s.cell_or_line(Pos::new(5, 0)).fmt.indent, 1);
    }

    /// Format 0 stays number 0 when the styles are written anew, and does not become the format of
    /// the columns
    #[test]
    fn format_0_of_a_workbook_stays_format_0() {
        let mut b = Book::new();
        b.sheets[0].base_fmt = Some(book::CellFormat { valign: book::VAlign::Middle, ..Default::default() });
        b.sheets[0].set(Pos::new(0, 0), Cell::input("a"));
        b.sheets[0].set(Pos::new(1, 1), Cell { value: Value::Text("b".into()), fmt: book::CellFormat { bold: true, ..Default::default() }, ..Default::default() });
        for _ in 0..2 {
            let mut out = Cursor::new(Vec::new());
            write(&b, &mut out).unwrap();
            b = read(Cursor::new(&out.into_inner())).unwrap().0;
            let s = &b.sheets[0];
            assert!(s.col_fmt.is_empty(), "{:?}", s.col_fmt);
            assert_eq!(s.cell_or_line(Pos::new(9, 9)).fmt.valign, book::VAlign::Middle);
            assert_eq!(s.get(Pos::new(0, 0)).unwrap().fmt.valign, book::VAlign::Middle);
            let f = &s.get(Pos::new(1, 1)).unwrap().fmt;
            assert!(f.bold && f.valign != book::VAlign::Middle, "{f:?}");
        }
    }

    /// The switches of the header stay: that it keeps its size, and does not follow the margins
    #[test]
    fn the_switches_of_the_header_stay() {
        let mut b = Book::new();
        let s = &mut b.sheets[0];
        s.set(Pos::new(0, 0), Cell::input("a"));
        (s.footer, s.hf_fixed, s.hf_own_margins) = (Some("&P".into()), true, true);
        let mut out = Cursor::new(Vec::new());
        write(&b, &mut out).unwrap();
        let out = out.into_inner();
        assert!(part_text(&out, "xl/worksheets/sheet1.xml").contains(r#"<headerFooter scaleWithDoc="0" alignWithMargins="0">"#));
        let (b, _) = read(Cursor::new(&out)).unwrap();
        assert!(b.sheets[0].hf_fixed && b.sheets[0].hf_own_margins);
    }

    /// The text an old Excel shows in the place of a slicer is not drawn
    #[test]
    fn the_stand_in_of_a_slicer_is_not_drawn() {
        let dr = r#"<xdr:wsDr xmlns:xdr="x" xmlns:a="a"><xdr:twoCellAnchor><xdr:from><xdr:col>1</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>2</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:to><xdr:col>3</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>8</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to><mc:AlternateContent><mc:Choice Requires="a14"><xdr:graphicFrame><a:graphic><a:graphicData uri="http://schemas.microsoft.com/office/drawing/2010/slicer"><sle:slicer name="x"/></a:graphicData></a:graphic></xdr:graphicFrame></mc:Choice><mc:Fallback><xdr:sp><xdr:spPr><a:prstGeom prst="rect"/></xdr:spPr><xdr:txBody><a:p><a:r><a:t>old</a:t></a:r></a:p></xdr:txBody></xdr:sp></mc:Fallback></mc:AlternateContent><xdr:clientData/></xdr:twoCellAnchor></xdr:wsDr>"#;
        let v = crate::xlsx::read::parse_drawing_anchors(dr);
        assert!(matches!(v.as_slice(), [(.., crate::xlsx::read::DrawKind::Slicer)]));
    }

    /// The cut and the turn of a picture, and that it is not printed, are read, and written for a
    /// picture put in here. The anchor of a picture on its side holds the turned box
    #[test]
    fn a_picture_that_is_cut_and_turned_comes_back() {
        let look = book::PictureLook { rot: 270.0, flip_h: true, flip_v: false, crop: [0.1, 0.0, 0.8, 0.0], no_print: true };
        let mut b = Book::new();
        b.sheets[0].images_new.push(book::SheetImage {
            file: String::new(),
            look,
            at: Pos::new(4, 4),
            dx_px: 60.0,
            dy_px: 10.0,
            width_px: 40.0,
            height_px: 100.0,
            data: book::image_format::BLANK_PNG.to_vec(),
            z: 0,
        });
        let mut sp = book::SheetShape { at: Pos::new(1, 1), width_px: 50.0, height_px: 20.0, no_print: true, ..Default::default() };
        sp.kind = "rect".into();
        b.sheets[0].shapes_new.push(sp);
        let mut out = Cursor::new(Vec::new());
        write(&b, &mut out).unwrap();
        let out = out.into_inner();
        let x = part_text(&out, "xl/drawings/drawingC1.xml");
        assert!(x.contains(r#"<a:srcRect l="10000" t="0" r="80000" b="0"/>"#), "{x}");
        assert!(x.contains(r#"<xdr:ext cx="952500" cy="381000"/>"#), "the turned box: {x}");
        let (b, _) = read(Cursor::new(&out)).unwrap();
        let s = &b.sheets[0];
        let im = s.images.iter().chain(&s.images_new).next().expect("the picture");
        assert_eq!(im.look, look);
        assert_eq!((im.width_px, im.height_px), (40.0, 100.0));
        assert_eq!((im.dx_px, im.dy_px), (60.0, 10.0));
        assert!(s.shapes.iter().chain(&s.shapes_new).all(|s| s.no_print));
    }

    /// The ranges of a chart of a PivotTable run over the grand total and the heading of the columns:
    /// neither is in the chart, nor in the cache that a save writes
    #[test]
    fn the_chart_of_a_pivot_table_leaves_out_the_total() {
        let name = r#"<c:tx><c:strRef><c:f>Sheet1!$C$1:$C$2</c:f><c:strCache><c:ptCount val="1"/><c:pt idx="0"><c:v>old</c:v></c:pt></c:strCache></c:strRef></c:tx>"#;
        let src = crate::tests_damaged::with_part(&xlsx_with_chart("barChart"), "xl/charts/chart1.xml", |x| {
            x.replace("<c:chart>", r#"<c:pivotSource><c:name>p</c:name><c:fmtId val="0"/></c:pivotSource><c:chart>"#)
                .replace(r#"<c:order val="0"/>"#, &format!(r#"<c:order val="0"/>{name}"#))
                .replace(r#"<c:ptCount val="5"/>"#, r#"<c:ptCount val="4"/>"#)
        });
        let (mut b, _) = read(Cursor::new(&src)).unwrap();
        for (r, t) in [(0, "heading"), (1, "sales")] {
            b.sheets[0].set(Pos::new(r, 2), Cell::input(t));
        }
        crate::xlsx::refresh_read_charts(&mut b);
        let bars = b.sheets[0].shapes.iter().filter(|s| s.kind == "rect" && s.fill.as_deref() == Some("4472C4")).count();
        assert!(bars <= 5, "{bars} bars");
        let mut out = Vec::new();
        crate::xlsx::write_with(&b, Some(Cursor::new(&src)), Cursor::new(&mut out)).unwrap();
        let mut x = String::new();
        zip::ZipArchive::new(Cursor::new(&out)).unwrap().by_name("xl/charts/chart1.xml").unwrap().read_to_string(&mut x).unwrap();
        assert_eq!(x.matches(r#"<c:ptCount val="4"/>"#).count(), 2, "{x}");
        assert!(x.contains(r#"<c:strCache><c:ptCount val="1"/><c:pt idx="0"><c:v>sales</c:v></c:pt></c:strCache>"#), "{x}");
        assert!(!x.contains("<c:v>50</c:v>"), "{x}");
    }

    /// The ranges of a chart of the file follow inserted and deleted rows and a new sheet name, in
    /// what is drawn and in the file; also of a kind that is not drawn, and after a second save
    #[test]
    fn the_ranges_of_a_chart_of_the_file_follow_the_cells() {
        for kind in ["barChart", "stockChart"] {
            let src = xlsx_with_chart(kind);
            let (mut b, _) = read(Cursor::new(&src)).unwrap();
            let save = |b: &Book, from: &[u8]| {
                let mut out = Vec::new();
                crate::xlsx::write_with(b, Some(Cursor::new(from)), Cursor::new(&mut out)).unwrap();
                let mut x = String::new();
                zip::ZipArchive::new(Cursor::new(&out)).unwrap().by_name("xl/charts/chart1.xml").unwrap().read_to_string(&mut x).unwrap();
                (out, x)
            };
            b.insert_row_at(0, 3);
            crate::xlsx::refresh_read_charts(&mut b);
            let (f1, x) = save(&b, &src);
            assert!(x.contains("<c:f>Sheet1!$B$2:$B$7</c:f>") && x.contains("<c:f>Sheet1!$A$2:$A$7</c:f>"), "{kind}: {x}");
            assert!(x.contains("<c:ptCount val=\"6\"/>"), "{kind}: the cache is of the new range: {x}");
            // The saved file is the base of the next save
            b.remove_row_at(0, 0);
            let old = b.sheets[0].name.clone();
            b.sheets[0].name = "My data".into();
            book::rename_sheet_refs(&mut b, &old, "My data");
            let (_, x) = save(&b, &f1);
            assert!(x.contains("<c:f>'My data'!$B$1:$B$6</c:f>"), "{kind}: {x}");
        }
    }

    /// The file of `xlsx_with_chart` with what a chart of Excel has besides its part (an embedded
    /// workbook, a style and a colours part) and three pictures, the first two of them sharing
    /// one picture part
    fn xlsx_with_chart_and_pictures() -> Vec<u8> {
        let src = xlsx_with_chart("barChart");
        let mut z = zip::ZipArchive::new(Cursor::new(src)).unwrap();
        let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let o = zip::write::SimpleFileOptions::default();
        let pic = |n: u32, row: u32, rid: &str| {
            format!(
                r#"<xdr:oneCellAnchor><xdr:from><xdr:col>12</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>{row}</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:ext cx="381000" cy="285750"/><xdr:pic><xdr:nvPicPr><xdr:cNvPr id="{n}" name="Picture {n}"/><xdr:cNvPicPr/></xdr:nvPicPr><xdr:blipFill><a:blip r:embed="{rid}"/><a:stretch><a:fillRect/></a:stretch></xdr:blipFill><xdr:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="381000" cy="285750"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></xdr:spPr></xdr:pic><xdr:clientData/></xdr:oneCellAnchor>"#
            )
        };
        for i in 0..z.len() {
            let mut f = z.by_index(i).unwrap();
            let name = f.name().to_string();
            let mut body = Vec::new();
            f.read_to_end(&mut body).unwrap();
            let mut s = String::from_utf8_lossy(&body).to_string();
            if name == "xl/drawings/drawing1.xml" {
                s = s.replace("</xdr:wsDr>", &format!("{}{}{}</xdr:wsDr>", pic(5, 2, "rIdP1"), pic(6, 6, "rIdP1"), pic(7, 10, "rIdP2")));
                body = s.into_bytes();
            } else if name == "xl/drawings/_rels/drawing1.xml.rels" {
                s = s.replace("</Relationships>", &format!(r#"<Relationship Id="rIdP1" Type="{REL}/image" Target="../media/image1.png"/><Relationship Id="rIdP2" Type="{REL}/image" Target="../media/image2.png"/></Relationships>"#));
                body = s.into_bytes();
            } else if name == "[Content_Types].xml" {
                s = s.replace("</Types>", r#"<Override PartName="/xl/charts/chart1.xml" ContentType="application/vnd.openxmlformats-officedocument.drawingml.chart+xml"/><Override PartName="/xl/charts/style1.xml" ContentType="application/vnd.ms-office.chartstyle+xml"/><Override PartName="/xl/charts/colors1.xml" ContentType="application/vnd.ms-office.chartcolorstyle+xml"/></Types>"#);
                body = s.into_bytes();
            }
            w.start_file(name, o).unwrap();
            w.write_all(&body).unwrap();
        }
        let png = book::image_format::BLANK_PNG.to_vec();
        let extra: Vec<(&str, Vec<u8>)> = vec![
            ("xl/charts/_rels/chart1.xml.rels", format!(r#"<Relationships xmlns="{PKG}"><Relationship Id="rId1" Type="{REL}/package" Target="../embeddings/Microsoft_Excel_Sheet1.xlsx"/><Relationship Id="rId2" Type="http://schemas.microsoft.com/office/2011/relationships/chartStyle" Target="style1.xml"/><Relationship Id="rId3" Type="http://schemas.microsoft.com/office/2011/relationships/chartColorStyle" Target="colors1.xml"/></Relationships>"#).into_bytes()),
            ("xl/embeddings/Microsoft_Excel_Sheet1.xlsx", b"PK-embedded".to_vec()),
            ("xl/charts/style1.xml", b"<cs:chartStyle xmlns:cs=\"http://schemas.microsoft.com/office/drawing/2012/chartStyle\"/>".to_vec()),
            ("xl/charts/colors1.xml", b"<cs:colorStyle xmlns:cs=\"http://schemas.microsoft.com/office/drawing/2012/chartStyle\"/>".to_vec()),
            ("xl/media/image1.png", png.clone()),
            ("xl/media/image2.png", png),
        ];
        for (name, body) in extra {
            w.start_file(name, o).unwrap();
            w.write_all(&body).unwrap();
        }
        w.finish().unwrap().into_inner()
    }

    fn parts_of(bytes: &[u8]) -> Vec<String> {
        let mut z = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        (0..z.len()).map(|i| z.by_index(i).unwrap().name().to_string()).collect()
    }

    fn part_text(bytes: &[u8], name: &str) -> String {
        let mut z = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut s = String::new();
        z.by_name(name).unwrap().read_to_string(&mut s).unwrap();
        s
    }

    /// A deleted chart or picture leaves nothing in the package that nothing else names: its
    /// part, the parts of the part, the relationships and the declarations of the content types;
    /// a picture part that another anchor uses stays
    #[test]
    fn a_deleted_chart_or_picture_leaves_no_part_nothing_names() {
        let src = xlsx_with_chart_and_pictures();
        let (book, _) = read(Cursor::new(&src)).unwrap();
        assert_eq!((book.sheets[0].images.len(), book.sheets[0].read_charts.len()), (3, 1));
        let save = |b: &Book| {
            let mut out = Vec::new();
            crate::xlsx::write_with(b, Some(Cursor::new(&src)), Cursor::new(&mut out)).unwrap();
            out
        };
        // Nothing deleted: every part is there
        let same = parts_of(&save(&book));
        for n in ["xl/charts/chart1.xml", "xl/charts/_rels/chart1.xml.rels", "xl/embeddings/Microsoft_Excel_Sheet1.xlsx", "xl/charts/style1.xml", "xl/charts/colors1.xml", "xl/media/image1.png", "xl/media/image2.png"] {
            assert!(same.iter().any(|p| p == n), "{n} is gone: {same:?}");
        }
        // The chart and the third picture (the only one of image2) are deleted
        let mut b = book.clone();
        b.sheets[0].read_charts[0].deleted = true;
        b.sheets[0].images.remove(2);
        let out = save(&b);
        let parts = parts_of(&out);
        for n in ["xl/charts/chart1.xml", "xl/charts/_rels/chart1.xml.rels", "xl/embeddings/Microsoft_Excel_Sheet1.xlsx", "xl/charts/style1.xml", "xl/charts/colors1.xml", "xl/media/image2.png"] {
            assert!(!parts.iter().any(|p| p == n), "{n} was left: {parts:?}");
        }
        assert!(parts.iter().any(|p| p == "xl/media/image1.png"), "a picture part that is used was taken out");
        let ct = part_text(&out, "[Content_Types].xml");
        assert!(!ct.contains("/xl/charts/"), "the content types name a part that is gone: {ct}");
        let rels = part_text(&out, "xl/drawings/_rels/drawing1.xml.rels");
        assert!(!rels.contains("chart") && !rels.contains("image2") && rels.contains("image1"), "{rels}");
        // The steps of Undo follow the file: a chart whose part is gone comes back from its text
        let mut undo = book.clone();
        let mut sink = Vec::new();
        let rep = crate::xlsx::write_with_report(&b, Some(Cursor::new(&src)), Cursor::new(&mut sink)).unwrap();
        for (_, map) in &rep.anchors {
            crate::xlsx::renumber_sheet(&mut undo.sheets[0], map);
        }
        assert!(!undo.sheets[0].read_charts[0].deleted && undo.sheets[0].shapes.iter().any(|s| s.read_chart != 0));
        let mut back = Vec::new();
        crate::xlsx::write_with(&undo, Some(Cursor::new(&sink)), Cursor::new(&mut back)).unwrap();
        let (b3, _) = read(Cursor::new(&back)).unwrap();
        assert_eq!((b3.sheets[0].images.len() + b3.sheets[0].images_new.len(), b3.sheets[0].read_charts.len()), (3, 1));
        // Saved once more from what was read: still one chart, and nothing names a part that is gone
        let mut again = Vec::new();
        crate::xlsx::write_with(&b3, Some(Cursor::new(&back)), Cursor::new(&mut again)).unwrap();
        let parts = parts_of(&again);
        assert_eq!(parts.iter().filter(|p| p.starts_with("xl/charts/chart")).count(), 1, "{parts:?}");
        assert!(part_text(&again, "[Content_Types].xml").contains("/xl/charts/chartC1.xml"));
        assert_eq!(part_text(&again, "xl/drawings/drawing1.xml").matches("graphicFrame ").count(), 1);
        // The picture that shares image1 goes: the part stays for the other
        let mut b2 = b.clone();
        b2.sheets[0].images.remove(1);
        let mut out2 = Vec::new();
        crate::xlsx::write_with(&b2, Some(Cursor::new(&src)), Cursor::new(&mut out2)).unwrap();
        assert!(parts_of(&out2).iter().any(|p| p == "xl/media/image1.png"));
        // The last picture of all goes: the part goes
        let mut b3 = b2.clone();
        b3.sheets[0].images.clear();
        let mut out3 = Vec::new();
        crate::xlsx::write_with(&b3, Some(Cursor::new(&src)), Cursor::new(&mut out3)).unwrap();
        let p3 = parts_of(&out3);
        assert!(!p3.iter().any(|p| p.starts_with("xl/media/")), "{p3:?}");
        assert_eq!(part_text(&out3, "xl/drawings/drawing1.xml").matches("<xdr:pic>").count(), 0);
        read(Cursor::new(&out3)).unwrap();
    }
}


#[cfg(test)]
mod own_objects_tests {
    use super::*;
    use book::{SheetImage, SheetShape};
    use std::io::{Cursor, Read};

    fn png() -> Vec<u8> {
        book::image_format::BLANK_PNG.to_vec()
    }

    fn names(bytes: &[u8]) -> Vec<String> {
        let mut z = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        (0..z.len()).map(|i| z.by_index(i).unwrap().name().to_string()).collect()
    }

    fn text(bytes: &[u8], name: &str) -> String {
        let mut z = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut s = String::new();
        z.by_name(name).unwrap().read_to_string(&mut s).unwrap();
        s
    }

    fn rect(at: Pos) -> SheetShape {
        SheetShape { at, width_px: 50.0, height_px: 30.0, kind: "rect".into(), line: Some("1B6E3C".into()), ..Default::default() }
    }

    fn pic(at: Pos) -> SheetImage {
        SheetImage { file: String::new(), look: Default::default(), at, dx_px: 0.0, dy_px: 0.0, width_px: 40.0, height_px: 20.0, data: png(), z: 0 }
    }

    fn save(b: &Book, original: Option<&[u8]>) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        match original {
            Some(o) => write_with(b, Some(Cursor::new(o.to_vec())), &mut out).unwrap(),
            None => write(b, &mut out).unwrap(),
        }
        out.into_inner()
    }

    /// Objects the program wrote come back as its own objects, are written once by every later
    /// save, and one deleted since leaves nothing behind: no anchor, no relationship, no picture
    #[test]
    fn a_deleted_object_leaves_nothing_in_the_next_save() {
        let mut b = Book::new();
        b.sheets[0].shapes_new.push(rect(Pos::new(1, 1)));
        b.sheets[0].shapes_new.push(rect(Pos::new(5, 1)));
        b.sheets[0].images_new.push(pic(Pos::new(9, 1)));
        let first = save(&b, None);
        let (b1, _) = read(Cursor::new(first.clone())).unwrap();
        assert_eq!((b1.sheets[0].shapes.len(), b1.sheets[0].shapes_new.len()), (0, 2), "own shapes");
        assert_eq!((b1.sheets[0].images.len(), b1.sheets[0].images_new.len()), (0, 1), "own picture");
        assert!(names(&first).iter().any(|n| n.starts_with("xl/media/")), "the picture is in the file");
        // Saved again without any change: the same objects, each once
        let second = save(&b1, Some(&first));
        let d = names(&second).into_iter().find(|n| n.starts_with("xl/drawings/") && n.ends_with(".xml") && !n.contains("_rels")).unwrap();
        let dx = text(&second, &d);
        assert_eq!(dx.matches("<xdr:sp ").count() + dx.matches("<xdr:sp>").count(), 2, "{dx}");
        assert_eq!(dx.matches("<xdr:pic>").count(), 1, "{dx}");
        // Delete the picture and one shape, save again
        let (mut b2, _) = read(Cursor::new(second.clone())).unwrap();
        b2.sheets[0].images_new.clear();
        b2.sheets[0].shapes_new.remove(0);
        let third = save(&b2, Some(&second));
        let dx = text(&third, &d);
        assert_eq!(dx.matches("<xdr:pic>").count(), 0, "{dx}");
        assert_eq!(dx.matches("<xdr:sp ").count() + dx.matches("<xdr:sp>").count(), 1, "{dx}");
        assert!(!names(&third).iter().any(|n| n.starts_with("xl/media/")), "a picture of a deleted object is left in the file: {:?}", names(&third));
        let rels = text(&third, &d.replace("drawings/", "drawings/_rels/").replace(".xml", ".xml.rels"));
        assert!(!rels.contains("image"), "a relationship of a deleted picture is left: {rels}");
        // The file is still read, with the one shape left
        let (b3, _) = read(Cursor::new(third)).unwrap();
        assert_eq!((b3.sheets[0].shapes_new.len(), b3.sheets[0].images_new.len()), (1, 0));
    }

    /// The anchors of another program are never taken out
    #[test]
    fn the_drawing_of_another_program_stays_when_the_program_saves_its_own_objects() {
        let mut b = Book::new();
        b.sheets[0].images_new.push(pic(Pos::new(0, 0)));
        let first = unmark(&save(&b, None));
        let (mut b1, _) = read(Cursor::new(first.clone())).unwrap();
        assert_eq!(b1.sheets[0].images.len(), 1, "received");
        b1.sheets[0].shapes_new.push(rect(Pos::new(4, 4)));
        let second = save(&b1, Some(&first));
        let (b2, _) = read(Cursor::new(second)).unwrap();
        assert_eq!((b2.sheets[0].images.len(), b2.sheets[0].shapes_new.len()), (1, 1));
    }
}

#[cfg(test)]
mod empty_form_tests {
    use super::*;

    /// An element read only in its empty form is read in its start-and-end form too
    /// (Euro-Office writes `<x a="1"></x>`).
    #[test]
    fn elements_without_children_are_read_in_either_form() {
        for empty in [true, false] {
            let el = |open: &str, name: &str| if empty { format!("<{open}/>") } else { format!("<{open}></{name}>") };
            let xml = format!(
                r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetPr>{}</sheetPr><sheetData/>{}<protectedRanges>{}</protectedRanges>{}</worksheet>"#,
                el(r#"tabColor rgb="FF00FF00""#, "tabColor"),
                el(r#"sheetProtection sheet="1" hashValue="HH""#, "sheetProtection"),
                el(r#"protectedRange sqref="B2:C3" name="R" hashValue="KK""#, "protectedRange"),
                el(r#"pageMargins left="1" right="1" top="1" bottom="1" header="0.5" footer="0.5""#, "pageMargins"),
            );
            let mut rep = Report::default();
            let sh = crate::xlsx::read::parse_sheet(&xml, &[], &[], &[], &[], "S", &mut rep);
            assert!(sh.protected, "sheetProtection was not read (empty form: {empty})");
            assert_eq!(sh.protect_ranges, vec![("R".to_string(), "B2:C3".to_string())], "{empty}");
            assert_eq!(sh.protect_range_keys.get("R").map(|k| k.len()), Some(1), "{empty}");
            assert_eq!(sh.tab_color.as_deref(), Some("FF00FF00"), "{empty}");
        }
    }
}

#[cfg(test)]
mod empty_pt_tests {
    /// The points of a drawn line made by Euro-Office, `<a:pt x=".." y=".."></a:pt>`, are read
    /// as those of `<a:pt x=".." y=".."/>`.
    #[test]
    fn the_points_of_a_freeform_are_read_in_either_form() {
        let mut got = Vec::new();
        for empty in [true, false] {
            let pt = |x: i32, y: i32| if empty { format!(r#"<a:pt x="{x}" y="{y}"/>"#) } else { format!(r#"<a:pt x="{x}" y="{y}"></a:pt>"#) };
            let xml = format!(
                r#"<xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><xdr:twoCellAnchor><xdr:from><xdr:col>1</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>1</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:to><xdr:col>3</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>4</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to><xdr:sp macro="" textlink=""><xdr:nvSpPr><xdr:cNvPr id="2" name="Pen"/><xdr:cNvSpPr/></xdr:nvSpPr><xdr:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="100" cy="100"/></a:xfrm><a:custGeom><a:avLst/><a:gdLst/><a:ahLst/><a:cxnLst/><a:rect l="0" t="0" r="r" b="b"/><a:pathLst><a:path w="100" h="100"><a:moveTo>{}</a:moveTo><a:lnTo>{}</a:lnTo><a:lnTo>{}</a:lnTo></a:path></a:pathLst></a:custGeom><a:ln w="9525"><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill></a:ln></xdr:spPr></xdr:sp><xdr:clientData/></xdr:twoCellAnchor></xdr:wsDr>"#,
                pt(0, 0), pt(50, 100), pt(100, 20)
            );
            let n = crate::xlsx::read::parse_drawing_anchors(&xml)
                .into_iter()
                .map(|(.., k)| match k {
                    crate::xlsx::read::DrawKind::Shape(sp) => sp.points.len(),
                    _ => 0,
                })
                .sum::<usize>();
            got.push(n);
        }
        assert_eq!(got[0], 3, "the empty form is the reference");
        assert_eq!(got[0], got[1], "points in the start-and-end form were dropped: {got:?}");
    }
}

#[cfg(test)]
mod page_setup_back_to_default_tests {
    use super::*;

    /// A paper size or scale that is back to the default of the screen (none in the model) is
    /// written over the one the original file had.
    #[test]
    fn paper_and_scale_back_to_the_default_replace_the_ones_of_the_file() {
        let mut b = Book::new();
        b.sheets[0].paper_size = Some(8);
        b.sheets[0].print_scale = Some(70);
        let mut src = Vec::new();
        crate::xlsx::write(&b, Cursor::new(&mut src)).unwrap();
        let (mut back, _) = crate::xlsx::read(Cursor::new(&src)).unwrap();
        assert_eq!((back.sheets[0].paper_size, back.sheets[0].print_scale), (Some(8), Some(70)));
        back.sheets[0].paper_size = None;
        back.sheets[0].print_scale = None;
        let mut saved = Vec::new();
        crate::xlsx::write_with(&back, Some(Cursor::new(&src)), Cursor::new(&mut saved)).unwrap();
        let (again, _) = crate::xlsx::read(Cursor::new(&saved)).unwrap();
        assert_ne!(again.sheets[0].paper_size, Some(8), "the old paper stayed in the file");
        assert_ne!(again.sheets[0].print_scale, Some(70), "the old scale stayed in the file");
    }
}

#[cfg(test)]
mod empty_form_parts_tests {
    use super::*;

    /// `<x a="1"/>` -> `<x a="1"></x>` in the styles, workbook, table and chart parts, as
    /// Euro-Office writes them
    fn spread(xml: &str) -> String {
        let mut out = String::with_capacity(xml.len() + xml.len() / 8);
        let mut rest = xml;
        while let Some(i) = rest.find("/>") {
            let head = &rest[..i];
            let Some(open) = head.rfind('<') else { break };
            let tag = &head[open + 1..];
            let name: String = tag.chars().take_while(|c| !c.is_whitespace() && *c != '/').collect();
            if tag.starts_with('?') || tag.starts_with('!') || name.is_empty() || tag.contains('>') {
                out.push_str(&rest[..i + 2]);
            } else {
                out.push_str(head);
                out.push_str(&format!("></{name}>"));
            }
            rest = &rest[i + 2..];
        }
        out.push_str(rest);
        out
    }

    fn respread(bytes: &[u8]) -> Vec<u8> {
        let mut z = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut out = Vec::new();
        {
            let mut w = zip::ZipWriter::new(Cursor::new(&mut out));
            for i in 0..z.len() {
                let mut f = z.by_index(i).unwrap();
                let name = f.name().to_string();
                let mut data = Vec::new();
                f.read_to_end(&mut data).unwrap();
                let hit = name == "xl/styles.xml" || name == "xl/workbook.xml" || name.starts_with("xl/tables/") || name.starts_with("xl/charts/chart");
                if hit && name.ends_with(".xml") {
                    data = spread(&String::from_utf8(data).unwrap()).into_bytes();
                }
                w.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
                std::io::Write::write_all(&mut w, &data).unwrap();
            }
            w.finish().unwrap();
        }
        out
    }

    #[test]
    fn the_start_and_end_form_of_an_empty_element_reads_like_the_empty_form() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../sample");
        let mut files: Vec<_> = std::fs::read_dir(&dir).unwrap().filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "xlsx")).collect();
        files.sort();
        assert!(!files.is_empty());
        let mut bad = Vec::new();
        for f in files {
            let bytes = std::fs::read(&f).unwrap();
            let spread_bytes = respread(&bytes);
            let (a, _) = crate::xlsx::read(Cursor::new(&bytes)).unwrap();
            let (b, _) = crate::xlsx::read(Cursor::new(&spread_bytes)).unwrap();
            // Compare what a save writes: it shows what was read of every part
            let (mut wa, mut wb) = (Vec::new(), Vec::new());
            crate::xlsx::write(&a, Cursor::new(&mut wa)).unwrap();
            crate::xlsx::write(&b, Cursor::new(&mut wb)).unwrap();
            for part in ["xl/styles.xml", "xl/workbook.xml"] {
                let get = |v: &Vec<u8>| {
                    let mut z = zip::ZipArchive::new(Cursor::new(v)).unwrap();
                    let mut s = String::new();
                    z.by_name(part).unwrap().read_to_string(&mut s).unwrap();
                    s
                };
                if get(&wa) != get(&wb) {
                    bad.push(format!("{} {part}", f.file_name().unwrap().to_string_lossy()));
                }
            }
        }
        assert!(bad.is_empty(), "read differently in the start-and-end form: {bad:?}");
    }
}

#[cfg(test)]
mod circular_over_sheets_tests {
    use book::{Book, Cell, Pos, Sheet};

    #[test]
    fn a_circular_reference_over_two_sheets_shows_circ_after_a_save_and_open() {
        let mut a = Sheet { name: "A".into(), ..Default::default() };
        let mut b = Sheet { name: "B".into(), ..Default::default() };
        a.set(Pos::parse("A1").unwrap(), Cell::input("=B!A1+1"));
        b.set(Pos::parse("A1").unwrap(), Cell::input("=A!A1+1"));
        let mut bk = Book { sheets: vec![a, b], ..Default::default() };
        book::calc::recalc_all(&mut bk);
        let shown = |bk: &Book| bk.sheets[0].value(Pos::parse("A1").unwrap()).display();
        assert_eq!(shown(&bk), "#CIRC!");
        let mut buf = Vec::new();
        crate::xlsx::write(&bk, std::io::Cursor::new(&mut buf)).unwrap();
        // The reader gives the values of the file; opening calculates them again
        let (mut back, _) = crate::xlsx::read(std::io::Cursor::new(&buf)).unwrap();
        assert_eq!(shown(&back), "#VALUE!");
        book::calc::recalc_all(&mut back);
        assert_eq!(shown(&back), "#CIRC!");
    }

    /// Reading a file does not calculate it: one cell with #VALUE! leaves the values of the others
    #[test]
    fn a_value_error_in_a_file_leaves_the_other_values_as_they_are() {
        let mut a = Sheet { name: "A".into(), ..Default::default() };
        let cell = |f: &str, v: book::Value| Cell { value: v, ..Cell::input(f) };
        a.set(Pos::parse("A1").unwrap(), cell("=\"x\"+1", book::Value::Error("#VALUE!".into())));
        a.set(Pos::parse("A2").unwrap(), cell("=1+1", book::Value::Number(7.0)));
        let mut buf = Vec::new();
        crate::xlsx::write(&Book { sheets: vec![a], ..Default::default() }, std::io::Cursor::new(&mut buf)).unwrap();
        let (back, _) = crate::xlsx::read(std::io::Cursor::new(&buf)).unwrap();
        assert_eq!(back.sheets[0].value(Pos::parse("A2").unwrap()).display(), "7");
    }
}

mod save_twice {
    use super::*;

    fn drawing(buf: &[u8]) -> String {
        let mut z = zip::ZipArchive::new(Cursor::new(buf)).unwrap();
        let mut dx = String::new();
        for i in 0..z.len() {
            let mut f = z.by_index(i).unwrap();
            if f.name().starts_with("xl/drawings/drawing") && f.name().ends_with(".xml") {
                Read::read_to_string(&mut f, &mut dx).unwrap();
            }
        }
        dx
    }

    fn counts(buf: &[u8]) -> (usize, usize) {
        let dx = drawing(buf);
        (dx.matches("<xdr:pic>").count(), dx.matches("<xdr:sp ").count() + dx.matches("<xdr:sp>").count())
    }

    fn make() -> Book {
        let mut b = Book::new();
        let pic = |r: u32| book::SheetImage {
            file: String::new(),
            look: Default::default(),
            at: Pos::new(r, 0),
            dx_px: 0.0,
            dy_px: 0.0,
            width_px: 40.0,
            height_px: 30.0,
            data: book::image_format::BLANK_PNG.to_vec(),
            z: 0,
        };
        let shp = |r: u32, t: &str| book::SheetShape {
            at: Pos::new(r, 3),
            width_px: 80.0,
            height_px: 40.0,
            kind: "rect".into(),
            text: Some(t.into()),
            ..Default::default()
        };
        b.sheets[0].images_new.extend([pic(1), pic(5)]);
        b.sheets[0].shapes_new.extend([shp(2, "A"), shp(6, "B")]);
        b
    }

    /// A workbook made in the program (no file it came from), saved twice in a row to the same
    /// file as the program does: the model is kept, the second save reads the first file as
    /// the original
    #[test]
    fn a_second_save_keeps_the_shapes_and_pictures() {
        let mut b = make();
        b.number_sheets();
        let mut f1 = Vec::new();
        let r1 = crate::xlsx::write_with_report(&b, None::<Cursor<Vec<u8>>>, Cursor::new(&mut f1)).unwrap();
        assert_eq!(counts(&f1), (2, 2));
        crate::xlsx::renumber_anchors(&mut b, &r1);
        let mut f2 = Vec::new();
        let r2 = crate::xlsx::write_with_report(&b, Some(Cursor::new(f1.clone())), Cursor::new(&mut f2)).unwrap();
        assert_eq!(counts(&f2), (2, 2), "{}", drawing(&f2));
        crate::xlsx::renumber_anchors(&mut b, &r2);
        let mut f3 = Vec::new();
        crate::xlsx::write_with(&b, Some(Cursor::new(f2.clone())), Cursor::new(&mut f3)).unwrap();
        assert_eq!(counts(&f3), (2, 2), "{}", drawing(&f3));
        // The file read again and saved over itself
        let (back, _) = crate::xlsx::read(Cursor::new(&f3)).unwrap();
        let mut f4 = Vec::new();
        crate::xlsx::write_with(&back, Some(Cursor::new(f3.clone())), Cursor::new(&mut f4)).unwrap();
        assert_eq!(counts(&f4), (2, 2), "{}", drawing(&f4));
    }

    /// A workbook that read shapes and pictures of another program, written with no original
    /// (what Save As to .sheet.adoc and back gives), then saved again over the file just
    /// written: nothing of the first file is carried, so every object must be written again
    #[test]
    fn received_objects_written_without_an_original_survive_the_next_save() {
        let b = make();
        let mut buf = Vec::new();
        crate::xlsx::write(&b, Cursor::new(&mut buf)).unwrap();
        let foreign = unmark(&buf);
        let (mut book2, _) = crate::xlsx::read(Cursor::new(&foreign)).unwrap();
        assert_eq!((book2.sheets[0].images.len(), book2.sheets[0].shapes.len()), (2, 2));
        book2.number_sheets();
        let mut f1 = Vec::new();
        let r1 = crate::xlsx::write_with_report(&book2, None::<Cursor<Vec<u8>>>, Cursor::new(&mut f1)).unwrap();
        assert_eq!(counts(&f1), (2, 2));
        crate::xlsx::renumber_anchors(&mut book2, &r1);
        let mut f2 = Vec::new();
        crate::xlsx::write_with(&book2, Some(Cursor::new(f1.clone())), Cursor::new(&mut f2)).unwrap();
        assert_eq!(counts(&f2), (2, 2), "{}", drawing(&f2));
    }
}

#[cfg(test)]
mod follow_lines_tests {
    use super::*;

    const NS: &str = r#"xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main""#;

    fn sp(name: &str, cx: i64, cy: i64) -> String {
        format!(r#"<xdr:sp macro="" textlink=""><xdr:nvSpPr><xdr:cNvPr id="2" name="{name}"/><xdr:cNvSpPr/></xdr:nvSpPr><xdr:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></xdr:spPr></xdr:sp>"#)
    }

    fn corner(tag: &str, c: u32, r: u32) -> String {
        format!("<xdr:{tag}><xdr:col>{c}</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>{r}</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:{tag}>")
    }

    /// A workbook as another program wrote it: a drawing with shapes held in every way the
    /// schema has (20.5.2.33 editAs, 20.5.2.24, 20.5.2.1). Rows are 20 px (15 pt), columns 64 px
    fn file() -> Vec<u8> {
        let mut b = Book::new();
        b.sheets[0].default_row_height = Some(15.0);
        b.sheets[0].shapes_new.push(book::SheetShape { kind: "rect".into(), width_px: 10.0, height_px: 10.0, ..Default::default() });
        let first = unmark(&save(&b, None));
        let mut z = zip::ZipArchive::new(Cursor::new(&first)).unwrap();
        let name = (0..z.len()).map(|i| z.by_index(i).unwrap().name().to_string()).find(|n| n.starts_with("xl/drawings/drawing")).unwrap();
        let two = |edit: &str, f: (u32, u32), t: (u32, u32), n: &str| {
            format!(r#"<xdr:twoCellAnchor editAs="{edit}">{}{}{}<xdr:clientData/></xdr:twoCellAnchor>"#, corner("from", f.0, f.1), corner("to", t.0, t.1), sp(n, (t.0 - f.0) as i64 * 609600, (t.1 - f.1) as i64 * 190500))
        };
        let body = [
            two("twoCell", (1, 4), (3, 8), "Two"),
            two("oneCell", (5, 4), (7, 8), "TwoOne"),
            two("absolute", (9, 4), (11, 8), "TwoAbs"),
            format!(r#"<xdr:oneCellAnchor>{}<xdr:ext cx="952500" cy="571500"/>{}<xdr:clientData/></xdr:oneCellAnchor>"#, corner("from", 1, 12), sp("One", 952500, 571500)),
            format!(r#"<xdr:absoluteAnchor><xdr:pos x="3048000" y="2286000"/><xdr:ext cx="952500" cy="571500"/>{}<xdr:clientData/></xdr:absoluteAnchor>"#, sp("Abs", 952500, 571500)),
        ]
        .concat();
        let dx = format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><xdr:wsDr {NS}>{body}</xdr:wsDr>"#);
        replace_part(&first, &name, dx.as_bytes())
    }

    /// `(name, from col, from row, to col, to row)` of each anchor of the drawing, and the
    /// `pos` of an absolute one
    fn anchors(buf: &[u8]) -> Vec<(String, Vec<i64>)> {
        let mut z = zip::ZipArchive::new(Cursor::new(buf)).unwrap();
        let mut dx = String::new();
        for i in 0..z.len() {
            let mut f = z.by_index(i).unwrap();
            if f.name().starts_with("xl/drawings/drawing") && f.name().ends_with(".xml") {
                f.read_to_string(&mut dx).unwrap();
            }
        }
        let mut out = Vec::new();
        for part in dx.split("Anchor>").collect::<Vec<_>>().chunks(1).flatten().copied() {
            let Some(i) = part.find("name=\"") else { continue };
            let name: String = part[i + 6..].chars().take_while(|c| *c != '"').collect();
            let nums: Vec<i64> = ["from", "to"]
                .iter()
                .flat_map(|t| {
                    let a = part.find(&format!("<xdr:{t}>"));
                    a.map(|a| {
                        let seg = &part[a..part[a..].find(&format!("</xdr:{t}>")).map(|e| e + a).unwrap()];
                        ["col", "row"].map(|k| {
                            let o = format!("<xdr:{k}>");
                            let s = seg.find(&o).unwrap() + o.len();
                            seg[s..].split('<').next().unwrap().parse::<i64>().unwrap()
                        })
                        .to_vec()
                    })
                    .unwrap_or_default()
                })
                .collect();
            let pos: Vec<i64> = part.find("<xdr:pos ").map(|a| {
                let seg = &part[a..];
                ["x", "y"].iter().map(|k| { let o = format!("{k}=\""); let s = seg.find(&o).unwrap() + o.len(); seg[s..].split('"').next().unwrap().parse().unwrap() }).collect()
            }).unwrap_or_default();
            out.push((name, if pos.is_empty() { nums } else { pos }));
        }
        out
    }

    fn after(f: impl Fn(&mut Book)) -> Vec<(String, Vec<i64>)> {
        let orig = file();
        let (mut b, _) = read(Cursor::new(orig.clone())).unwrap();
        f(&mut b);
        anchors(&save(&b, Some(&orig)))
    }

    fn save(b: &Book, original: Option<&[u8]>) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        match original {
            Some(o) => write_with(b, Some(Cursor::new(o.to_vec())), &mut out).unwrap(),
            None => write(b, &mut out).unwrap(),
        }
        out.into_inner()
    }

    fn replace_part(zip_bytes: &[u8], name: &str, data: &[u8]) -> Vec<u8> {
        let mut z = zip::ZipArchive::new(Cursor::new(zip_bytes)).unwrap();
        let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let o: zip::write::FileOptions<'_, ()> = Default::default();
        for i in 0..z.len() {
            let mut f = z.by_index(i).unwrap();
            let n = f.name().to_string();
            let mut d = Vec::new();
            f.read_to_end(&mut d).unwrap();
            out.start_file(n.as_str(), o).unwrap();
            out.write_all(if n == name { data } else { &d }).unwrap();
        }
        out.finish().unwrap().into_inner()
    }

    fn get(a: &[(String, Vec<i64>)], n: &str) -> Vec<i64> {
        a.iter().find(|(k, _)| k == n).unwrap().1.clone()
    }

    /// What Euro-Office saved for the same file after the same steps (the program, 2026-12-23:
    /// two rows inserted at row 7, a row at row 3, then rows 7 and 8 deleted)
    #[test]
    fn the_anchors_of_a_file_follow_inserted_rows_as_euro_office_does() {
        let base = after(|_| {});
        assert_eq!(get(&base, "Two"), vec![1, 4, 3, 8]);
        // Two rows inside the objects that are 5 rows from the top
        let a = after(|b| {
            b.insert_row_at(0, 6);
            b.insert_row_at(0, 6);
        });
        assert_eq!(get(&a, "Two"), vec![1, 4, 3, 10], "moves and sizes: the end goes down");
        assert_eq!(get(&a, "TwoOne"), vec![5, 4, 7, 8], "moves, keeps its size: not touched by a line inside");
        assert_eq!(get(&a, "TwoAbs"), vec![9, 4, 11, 8], "stays");
        assert_eq!(get(&a, "One"), vec![1, 14], "one cell: moves");
        assert_eq!(get(&a, "Abs"), vec![3048000, 2286000], "absolute: not touched");
        // A row above everything
        let a = after(|b| b.insert_row_at(0, 0));
        assert_eq!(get(&a, "Two"), vec![1, 5, 3, 9]);
        assert_eq!(get(&a, "TwoOne"), vec![5, 5, 7, 9]);
        assert_eq!(get(&a, "TwoAbs"), vec![9, 4, 11, 8]);
        assert_eq!(get(&a, "One"), vec![1, 13]);
        assert_eq!(get(&a, "Abs"), vec![3048000, 2286000]);
        // A column in front
        let a = after(|b| b.insert_col_at_with(0, 0, "Column"));
        assert_eq!(get(&a, "Two"), vec![2, 4, 4, 8]);
        assert_eq!(get(&a, "TwoAbs"), vec![9, 4, 11, 8]);
    }

    #[test]
    fn the_anchors_of_a_file_follow_deleted_rows_as_euro_office_does() {
        // The first row of the object goes (rows 6 and 7 of the sheet): the object starts on the
        // row that takes its place; one cell objects stay on their row
        let a = after(|b| {
            b.remove_row_at(0, 5);
            b.remove_row_at(0, 4);
        });
        assert_eq!(get(&a, "Two"), vec![1, 4, 3, 6], "the end comes up by the rows that went");
        assert_eq!(get(&a, "TwoOne"), vec![5, 4, 7, 8]);
        assert_eq!(get(&a, "One"), vec![1, 10]);
        // Rows above everything
        let a = after(|b| b.remove_row_at(0, 0));
        assert_eq!(get(&a, "Two"), vec![1, 3, 3, 7]);
        assert_eq!(get(&a, "TwoAbs"), vec![9, 4, 11, 8]);
        assert_eq!(get(&a, "One"), vec![1, 11]);
        // Rows that cover the whole object: it is one row high where they were
        let a = after(|b| {
            for r in (3..=8).rev() {
                b.remove_row_at(0, r);
            }
        });
        assert_eq!(get(&a, "Two"), vec![1, 3, 3, 4]);
    }
}

/// Relative references in defined names (ECMA-376 18.2.5)
#[cfg(test)]
mod relative_name_tests {
    use super::*;

    #[test]
    fn a_relative_name_is_written_as_it_was_read() {
        let mut b = book::Book { sheets: vec![book::Sheet::new("S")], ..Default::default() };
        b.sheets[0].names.push(book::DefinedName::new("mixed", "$F1"));
        b.sheets[0].names.push(book::DefinedName::new("fixed", "A1:B2"));
        b.names_raw.push("<definedName name=\"rel\">S!A1</definedName>".into());
        let block = defined_names_xml(&b);
        assert!(block.contains(">'S'!$F1</definedName>"), "{block}");
        assert!(block.contains(">'S'!$A$1:$B$2</definedName>"), "{block}");
        assert_eq!(split_defined("S!$F1"), Some(("S".into(), "$F1".into())));
        assert_eq!(split_defined("'S'!$A$1:$B$2"), Some(("S".into(), "A1:B2".into())));
        assert_eq!(split_defined("S!A1"), None);
        assert_eq!(split_defined("S!A1:B2"), None);
    }

    #[test]
    fn a_model_name_replaces_the_text_of_the_same_name() {
        let mut b = book::Book { sheets: vec![book::Sheet::new("S")], ..Default::default() };
        b.names_raw.push("<definedName name=\"Rate\">0.1</definedName>".into());
        b.sheets[0].names.push(book::DefinedName::new("rate", "A1"));
        let block = defined_names_xml(&b);
        assert!(!block.contains(">0.1<"), "{block}");
        assert_eq!(block.matches("<definedName ").count(), 1, "{block}");
    }
}

/// Opening keeps the values of the file (the cached values of ECMA-376 18.3.1.96)
#[cfg(test)]
mod cached_value_tests {
    use super::super::{read::*, write::*};
    use book::{Pos, Value};
    use std::io::{Cursor, Read, Write};

    /// A workbook whose first sheet holds `data` in place of its sheetData, and `calc_pr`
    fn file(data: &str, calc_pr: &str) -> Vec<u8> {
        let book = book::Book { sheets: vec![book::Sheet::new("S")], ..Default::default() };
        let mut base = Vec::new();
        write(&book, Cursor::new(&mut base)).unwrap();
        let mut z = zip::ZipArchive::new(Cursor::new(&base)).unwrap();
        let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for i in 0..z.len() {
            let mut f = z.by_index(i).unwrap();
            let name = f.name().to_string();
            let mut buf = Vec::new();
            f.read_to_end(&mut buf).unwrap();
            let mut s = String::from_utf8_lossy(&buf).into_owned();
            if name == "xl/worksheets/sheet1.xml" {
                let a = s.find("<sheetData").unwrap();
                let z = s[a..].find("/>").map(|k| a + k + 2).filter(|k| !s[a..*k - 2].contains('>')).unwrap_or_else(|| s.find("</sheetData>").unwrap() + 12);
                s.replace_range(a..z, data);
                buf = s.into_bytes();
            } else if name == "xl/workbook.xml" {
                buf = s.replace("</workbook>", &format!("{calc_pr}</workbook>")).into_bytes();
            }
            out.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            out.write_all(&buf).unwrap();
        }
        out.finish().unwrap().into_inner()
    }

    fn values(b: &book::Book) -> Vec<Value> {
        (0..7).map(|r| b.sheets[0].value(Pos::new(r, 1))).collect()
    }

    #[test]
    fn open_and_save_keeps_every_type_of_value() {
        let cell = |r: u32, t: &str, f: &str, v: &str| format!("<row r=\"{r}\"><c r=\"B{r}\"{t}><f>{f}</f>{v}</c></row>");
        let data = format!(
            "<sheetData>{}{}{}{}{}{}{}</sheetData>",
            cell(1, "", "NOSUCHFN(1)", "<v>5</v>"),
            cell(2, " t=\"str\"", "NOSUCHFN(2)", "<v xml:space=\"preserve\"> - </v>"),
            cell(3, " t=\"str\"", "NOSUCHFN(3)", "<v></v>"),
            cell(4, " t=\"b\"", "1=2", "<v>1</v>"),
            cell(5, " t=\"e\"", "1+1", "<v>#N/A</v>"),
            cell(6, "", "1+1", "<v>9</v>"),
            cell(7, "", "1+1", ""),
        );
        let held = vec![
            Value::Number(5.0),
            Value::Text(" - ".into()),
            Value::Text(String::new()),
            Value::Bool(true),
            Value::Error("#N/A".into()),
            Value::Number(9.0),
            Value::Number(2.0),
        ];
        let bytes = file(&data, "");
        let (mut book, _) = read_with(Cursor::new(&bytes), &ReadOptions::default()).unwrap();
        assert!(!book.full_calc_on_load);
        book::calc::recalc_opened(&mut book);
        assert_eq!(values(&book), held);
        let mut saved = Vec::new();
        write_with(&book, Some(Cursor::new(&bytes)), Cursor::new(&mut saved)).unwrap();
        let (again, _) = read_with(Cursor::new(&saved), &ReadOptions::default()).unwrap();
        assert_eq!(values(&again), held);
        // The text a formula gives stands in the cell, also the empty one (`t="str"`, 18.18.11)
        let mut zip = zip::ZipArchive::new(Cursor::new(&saved)).unwrap();
        let mut xml = String::new();
        std::io::Read::read_to_string(&mut zip.by_name("xl/worksheets/sheet1.xml").unwrap(), &mut xml).unwrap();
        assert_eq!(xml.matches("t=\"str\"").count(), 2, "{xml}");
        assert!(xml.contains("<v> - </v>") && xml.contains("<v></v>") && !xml.contains("t=\"s\""), "{xml}");
    }

    /// `calcPr@fullCalcOnLoad` (18.2.2)
    #[test]
    fn a_file_that_asks_to_be_calculated() {
        let data = "<sheetData><row r=\"1\"><c r=\"B1\"><f>1+1</f><v>9</v></c></row></sheetData>";
        let bytes = file(data, "<calcPr calcId=\"1\" fullCalcOnLoad=\"1\"/>");
        let (mut book, _) = read_with(Cursor::new(&bytes), &ReadOptions::default()).unwrap();
        assert!(book.full_calc_on_load);
        book::calc::recalc_opened(&mut book);
        assert_eq!(book.sheets[0].value(Pos::new(0, 1)), Value::Number(2.0));
    }
}

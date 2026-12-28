//! docx の読み書きの試験。**往復で確かめる。**

use std::io::{Cursor, Read, Write};


use super::read::*;
use super::write::*;

#[cfg(test)]
mod round {

    /// **段落自身の `w:ind` は 0 でも指定**(2026-09-09)。読み手は言った印を立てる
    #[test]
    fn a_paragraphs_own_indent_is_marked_even_when_zero() {
        let xml = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:pPr><w:pStyle w:val="a3"/><w:ind w:leftChars="0"/></w:pPr><w:r><w:t>甲</w:t></w:r></w:p><w:p><w:pPr><w:pStyle w:val="a3"/></w:pPr><w:r><w:t>乙</w:t></w:r></w:p></w:body></w:document>"#;
        let (d, _) = crate::read::parse_document_xml(xml);
        let ps: Vec<&typeset::Paragraph> = d.paragraphs().collect();
        assert!(ps[0].indent_explicit && ps[0].left_twips == 0, "0 の指定が印にならない");
        assert!(!ps[1].indent_explicit, "言っていない段落に印が付いた");
    }

    /// **run の書体は字の種類で選ぶ**(2026-09-09)。和文を含む run は `w:eastAsia`
    /// (無ければ文書の既定)、半角だけの run は `w:ascii` / `w:hAnsi`。
    /// `w:hint="eastAsia"` の run は半角も和文の書体。右のインデントも読む
    #[test]
    fn a_run_font_follows_the_script_of_its_text() {
        let xml = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:pPr><w:ind w:right="420"/></w:pPr><w:r><w:rPr><w:rFonts w:hAnsi="Times New Roman"/></w:rPr><w:t>　なお、</w:t></w:r><w:r><w:rPr><w:rFonts w:hAnsi="Times New Roman"/></w:rPr><w:t>2024</w:t></w:r><w:r><w:rPr><w:rFonts w:hAnsi="Times New Roman" w:hint="eastAsia"/></w:rPr><w:t>(1)</w:t></w:r><w:r><w:rPr><w:rFonts w:ascii="Century" w:eastAsia="ＭＳ ゴシック"/></w:rPr><w:t>甲</w:t></w:r></w:p></w:body></w:document>"#;
        let (d, _) = crate::read::parse_document_xml(xml);
        let p = d.paragraphs().next().unwrap();
        let f: Vec<Option<&str>> = p.runs.iter().map(|r| r.font.as_deref()).collect();
        assert_eq!(f[0], None, "和文の run が欧文の書体になった");
        assert_eq!(f[1], Some("Times New Roman"), "半角だけの run は欧文の書体");
        assert_eq!(f[2], None, "hint=eastAsia の半角は和文の書体");
        assert_eq!(f[3], Some("ＭＳ ゴシック"), "eastAsia の指定が効いていない");
        assert_eq!(p.right_twips, 420, "右のインデントが読めていない");
        // **混ざる run は字の種類で切れる**: 「平成28年度」は 3 つ(和・欧・和)
        let xml2 = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:rPr><w:rFonts w:ascii="Century" w:eastAsia="ＭＳ 明朝" w:hAnsi="Century"/></w:rPr><w:t>平成28年度 A</w:t></w:r></w:p></w:body></w:document>"#;
        let (d2, _) = crate::read::parse_document_xml(xml2);
        let p2 = d2.paragraphs().next().unwrap();
        let rs: Vec<(String, Option<String>)> = p2.runs.iter().map(|r| (r.text.clone(), r.font.clone())).collect();
        assert_eq!(rs, vec![
            ("平成".into(), Some("ＭＳ 明朝".into())),
            ("28".into(), Some("Century".into())),
            ("年度 ".into(), Some("ＭＳ 明朝".into())),
            ("A".into(), Some("Century".into())),
        ], "字の種類で切れていない: {rs:?}");
    }

    /// **箇条書きの段の字下げは numbering.xml から**(2026-09-09)。段落自身の
    /// `w:ind` が無い `w:numPr` の段落は、段の `w:ind` を既定として持つ
    #[test]
    fn a_numbered_paragraph_takes_its_indent_from_the_numbering_level() {
        let num = r#"<w:numbering xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:abstractNum w:abstractNumId="0"><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/><w:pPr><w:ind w:left="420" w:hanging="420"/></w:pPr></w:lvl></w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num></w:numbering>"#;
        let table_block = crate::read_lists::num_indents(num);
        assert_eq!(table_block.get(&(1, 0)), Some(&(420, 420, false)), "段の字下げが引けない: {table_block:?}");
        let xml = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>建築物の名称</w:t></w:r></w:p><w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr><w:ind w:left="840" w:hanging="210"/></w:pPr><w:r><w:t>自分で言う</w:t></w:r></w:p></w:body></w:document>"#;
        let (d, _) = crate::read::parse_document_rels_num(xml, &Default::default(), &Default::default(), &Default::default(), &crate::read_lists::num_markers(num), &table_block);
        let ps: Vec<&typeset::Paragraph> = d.paragraphs().collect();
        assert_eq!((ps[0].left_twips, ps[0].first_line_twips), (420, -420), "段の字下げが段落に当たらない");
        assert_eq!((ps[1].left_twips, ps[1].first_line_twips), (840, -210), "段落自身の w:ind が負けた");
    }

    /// **The indent of the paragraph's own list level is not a deeper level.** A paragraph that says
    /// a part of its indent only (`w:ind w:leftChars="0"`) is saved with the level's indent in
    /// twips, and an item of the first level was `**` in AsciiDoc when the file was opened again
    #[test]
    fn the_indent_of_the_list_level_is_not_a_step_deeper() {
        let num = r#"<w:numbering xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:abstractNum w:abstractNumId="0"><w:lvl w:ilvl="0"><w:numFmt w:val="bullet"/><w:lvlText w:val="・"/><w:pPr><w:ind w:left="840" w:hanging="420"/></w:pPr></w:lvl></w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num></w:numbering>"#;
        let table_block = crate::read_lists::num_indents(num);
        let steps = |ind: &str| {
            let xml = format!(r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr>{ind}</w:pPr><w:r><w:t>項目</w:t></w:r></w:p></w:body></w:document>"#);
            let (d, _) = crate::read::parse_document_rels_num(&xml, &Default::default(), &Default::default(), &Default::default(), &crate::read_lists::num_markers(num), &table_block);
            let p = d.paragraphs().next().unwrap().clone();
            (p.indent, p.left_twips)
        };
        assert_eq!(steps(r#"<w:ind w:leftChars="0"/>"#), (0, 840));
        assert_eq!(steps(r#"<w:ind w:left="840" w:leftChars="0" w:hanging="420"/>"#), (0, 840), "the level's own indent");
        assert_eq!(steps(r#"<w:ind w:left="1260" w:hanging="420"/>"#), (0, 1260), "an indent of the paragraph's own is a place, not a level");
    }

    /// **`w:numId w:val="0"` is read as "numbering removed", and written
    /// back** (ECMA-376 17.9.19). Read as "no numbering" alone, the style's
    /// bullet came back, and a saved file lost the removal (2026-09-23)
    #[test]
    fn numbering_removed_by_num_id_zero_is_read_and_written_back() {
        let xml = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:pPr><w:pStyle w:val="TipTextBullet"/><w:numPr><w:ilvl w:val="0"/><w:numId w:val="0"/></w:numPr></w:pPr><w:r><w:t>Cash</w:t></w:r></w:p><w:p><w:pPr><w:pStyle w:val="TipTextBullet"/></w:pPr><w:r><w:t>Petty</w:t></w:r></w:p></w:body></w:document>"#;
        let (d, _) = crate::read::parse_document_xml(xml);
        let ps: Vec<&typeset::Paragraph> = d.paragraphs().collect();
        assert!(ps[0].list_off, "numId 0 を読んでいない");
        assert!(!ps[1].list_off, "numPr の無い段落まで番号を外した");
        let mut out = Vec::new();
        crate::write(&d, std::io::Cursor::new(&mut out)).expect("書けない");
        let (d2, _) = crate::read(std::io::Cursor::new(out)).expect("読み直せない");
        let ps2: Vec<&typeset::Paragraph> = d2.paragraphs().collect();
        assert!(ps2[0].list_off, "保存で numId 0 が消えた");
        assert!(!ps2[1].list_off);
    }

    /// A `w:gridCol` without `w` is a column of width zero (ECMA-376 Part 1,
    /// 17.4.16), so the grid keeps one column for each, and layout widens
    /// them to their content. Skipping them lost the grid (2026-10-15)
    #[test]
    fn a_grid_column_without_a_width_is_zero_wide() {
        let xml = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:tbl><w:tblGrid><w:gridCol/><w:gridCol/><w:gridCol w:w="2000"/></w:tblGrid><w:tr><w:tc><w:p><w:r><w:t>佐藤</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>鈴木</w:t></w:r></w:p></w:tc><w:tc><w:p/></w:tc></w:tr></w:tbl></w:body></w:document>"#;
        let (d, _) = crate::read::parse_document_xml(xml);
        let t = d.tables().next().expect("表がありません");
        assert_eq!(t.col_mm.len(), 3, "幅の無い列を数えていない: {:?}", t.col_mm);
        assert_eq!(t.col_mm[0], 0.0);
        assert_eq!(t.col_mm[1], 0.0);
        assert!((t.col_mm[2] - 2000.0 / 20.0 * 25.4 / 72.0).abs() < 0.01);
    }

    /// **A cell's own `w:vAlign` is told apart from none**, so a table
    /// style's band can give its alignment only where the cell is silent,
    /// and a stated "top" is written back (ECMA-376 17.7.6, 2026-09-23)
    #[test]
    fn a_cell_that_states_its_vertical_alignment_keeps_it_through_a_save() {
        let xml = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:tbl><w:tblGrid><w:gridCol w:w="2000"/><w:gridCol w:w="2000"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tcW w:w="2000" w:type="dxa"/><w:vAlign w:val="top"/></w:tcPr><w:p><w:r><w:t>top</w:t></w:r></w:p></w:tc><w:tc><w:tcPr><w:tcW w:w="2000" w:type="dxa"/></w:tcPr><w:p><w:r><w:t>none</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:body></w:document>"#;
        let (d, _) = crate::read::parse_document_xml(xml);
        let t = d.tables().next().expect("表がありません");
        assert!(t.rows[0][0].valign_explicit, "w:vAlign top を読んでいない");
        assert!(!t.rows[0][1].valign_explicit, "w:vAlign の無いセルを言ったことにした");
        let mut out = Vec::new();
        crate::write(&d, std::io::Cursor::new(&mut out)).expect("書けない");
        let (d2, _) = crate::read(std::io::Cursor::new(out)).expect("読み直せない");
        let t2 = d2.tables().next().expect("表がありません");
        assert!(t2.rows[0][0].valign_explicit, "保存で w:vAlign top が消えた");
        assert!(!t2.rows[0][1].valign_explicit);
    }

    /// **A paragraph's tab stops survive a save** (`w:tabs`, ECMA-376
    /// 17.3.1.38). They were never written, and the date of the Tokyo Hello
    /// Work resume, on a right stop at 7655 twips, moved next to the title
    /// after opening and saving (2026-09-23)
    #[test]
    fn tab_stops_survive_a_save() {
        let xml = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:pPr><w:tabs><w:tab w:val="right" w:pos="7655"/><w:tab w:val="left" w:leader="dot" w:pos="2000"/></w:tabs></w:pPr><w:r><w:t>a</w:t></w:r><w:r><w:tab/><w:t>b</w:t></w:r></w:p></w:body></w:document>"#;
        let (d, _) = crate::read::parse_document_xml(xml);
        let before_mm = d.paragraphs().next().unwrap().tab_stops.clone();
        assert_eq!(before_mm.len(), 2, "タブ位置を読めていない");
        let mut out = Vec::new();
        crate::write(&d, std::io::Cursor::new(&mut out)).expect("書けない");
        let (d2, _) = crate::read(std::io::Cursor::new(out)).expect("読み直せない");
        assert_eq!(d2.paragraphs().next().unwrap().tab_stops, before_mm, "保存でタブ位置が変わった");
    }

    /// **セルの塗りは空要素で書かれる**(`w:tcPr/w:shd`。ECMA-376 17.4.32)。
    /// `w:shd` は属性だけの要素なので、書く側は必ず `<w:shd …/>` の形にします。
    /// 拾う枝が開始要素の走査にしか無く、Word が作ったどの docx でもセルの
    /// 塗りが出ていませんでした(2026-09-03 から 2026-09-21 まで)
    #[test]
    fn a_cell_takes_the_fill_of_an_empty_shd() {
        let xml = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:tbl><w:tblGrid><w:gridCol w:w="2000"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tcW w:w="2000" w:type="dxa"/><w:shd w:val="clear" w:color="auto" w:fill="595959" w:themeFill="text1"/></w:tcPr><w:p><w:r><w:t>題</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:body></w:document>"#;
        let (d, _) = crate::read::parse_document_xml(xml);
        let t = d.tables().next().expect("表がありません");
        assert_eq!(t.rows[0][0].shade.as_deref(), Some("595959"), "セルの塗りが読めていない");
    }

    /// **`w:fill="auto"` is a fill the cell states: none** (ECMA-376
    /// 17.4.33). It must be told apart from a cell that says nothing, or a
    /// table style's band paints it (2026-09-23)
    #[test]
    fn a_cell_with_an_auto_fill_states_no_fill() {
        let xml = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:tbl><w:tblGrid><w:gridCol w:w="2000"/><w:gridCol w:w="2000"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tcW w:w="2000" w:type="dxa"/><w:shd w:val="clear" w:color="auto" w:fill="auto"/></w:tcPr><w:p/></w:tc><w:tc><w:tcPr><w:tcW w:w="2000" w:type="dxa"/></w:tcPr><w:p/></w:tc></w:tr></w:tbl></w:body></w:document>"#;
        let (d, _) = crate::read::parse_document_xml(xml);
        let t = d.tables().next().expect("表がありません");
        assert_eq!(t.rows[0][0].shade, None);
        assert!(t.rows[0][0].shade_explicit, "fill=auto を「言っていない」と読んだ");
        assert!(!t.rows[0][1].shade_explicit, "w:shd の無いセルを言ったことにした");
    }

    /// **A cell's fill survives a save**, "no fill" included (`w:tcPr/w:shd`,
    /// ECMA-376 17.4.33). The writer never wrote it, and opening a document
    /// and saving it took the colour out of every table (2026-09-23)
    #[test]
    fn a_cell_fill_survives_a_save() {
        let xml = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:tbl><w:tblGrid><w:gridCol w:w="2000"/><w:gridCol w:w="2000"/><w:gridCol w:w="2000"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tcW w:w="2000" w:type="dxa"/><w:shd w:val="clear" w:color="auto" w:fill="D1D1D1"/></w:tcPr><w:p><w:r><w:t>a</w:t></w:r></w:p></w:tc><w:tc><w:tcPr><w:tcW w:w="2000" w:type="dxa"/><w:shd w:val="clear" w:color="auto" w:fill="auto"/></w:tcPr><w:p/></w:tc><w:tc><w:tcPr><w:tcW w:w="2000" w:type="dxa"/></w:tcPr><w:p/></w:tc></w:tr></w:tbl></w:body></w:document>"#;
        let (d, _) = crate::read::parse_document_xml(xml);
        let mut out = Vec::new();
        crate::write(&d, std::io::Cursor::new(&mut out)).expect("書けない");
        let (d2, _) = crate::read(std::io::Cursor::new(out)).expect("読み直せない");
        let t = d2.tables().next().expect("表がありません");
        assert_eq!(t.rows[0][0].shade.as_deref(), Some("D1D1D1"), "保存でセルの塗りが消えた");
        assert!(t.rows[0][1].shade.is_none() && t.rows[0][1].shade_explicit, "保存で「塗らない」が消えた");
        assert!(t.rows[0][2].shade.is_none() && !t.rows[0][2].shade_explicit, "言っていないセルに塗りを書いた");
    }

    /// 同じ `w:shd` を閉じ札つきで書いた物も読めます(そう書く道具もあります)
    #[test]
    fn a_cell_takes_the_fill_of_a_shd_with_a_closing_tag() {
        let xml = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:tbl><w:tblGrid><w:gridCol w:w="2000"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tcW w:w="2000" w:type="dxa"/><w:shd w:val="clear" w:color="auto" w:fill="EAEAEA"></w:shd></w:tcPr><w:p><w:r><w:t>日付</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:body></w:document>"#;
        let (d, _) = crate::read::parse_document_xml(xml);
        let t = d.tables().next().expect("表がありません");
        assert_eq!(t.rows[0][0].shade.as_deref(), Some("EAEAEA"), "閉じ札つきの塗りが読めていない");
    }

    /// A cell of an AsciiDoc document that ends with a table gets a paragraph after it in the
    /// docx (Word reports a file without one as damaged)
    #[test]
    fn a_cell_that_ends_with_a_table_gets_a_paragraph_after_it() {
        let d = typeset::adoc::parse("[cols=\"1,1\"]\n|===\na|前\n\n!===\n!甲 !乙\n!===\n|右\n|===\n").unwrap();
        let x = crate::write::write_document_xml(&d);
        assert!(x.contains("甲") && x.contains("乙"), "{x}");
        assert!(!x.contains("</w:tbl></w:tc>"), "{x}");
    }

    /// The shares of the columns of an AsciiDoc table are the widths of the grid, for a table in a
    /// cell too
    #[test]
    fn the_column_shares_of_an_adoc_table_are_written_as_widths() {
        let d = typeset::adoc::parse("[cols=\"1,3\"]\n|===\n|左\na|\n[cols=\"2,1\"]\n!===\n!甲 !乙\n!===\n|===\n").unwrap();
        let x = crate::write::write_document_xml(&d);
        let w: Vec<f32> = x.split("<w:gridCol w:w=\"").skip(1).map(|s| s[..s.find('"').unwrap()].parse().unwrap()).collect();
        assert_eq!(w.len(), 4, "{x}");
        assert!((w[1] / w[0] - 3.0).abs() < 0.01 && (w[2] / w[3] - 2.0).abs() < 0.01, "{w:?}");
        assert!(w[2] + w[3] < w[1], "{w:?}");
        // Nothing said of the columns: equal ones over the width of the text
        let d = typeset::adoc::parse("|===\n|左 |右\n|===\n").unwrap();
        let x = crate::write::write_document_xml(&d);
        let w: Vec<f32> = x.split("<w:gridCol w:w=\"").skip(1).map(|s| s[..s.find('"').unwrap()].parse().unwrap()).collect();
        assert!(w.len() == 2 && w[0] == w[1] && w[0] > 4000.0, "{x}");
    }

    /// **入れ子の表は外側の表を壊さない**(2026-09-09、Opus Mac が切り分けた)。
    /// 外側のセルの結合は残り、中の表の段落は外側のセルの中に並ぶ
    #[test]
    fn a_nested_table_keeps_the_outer_cell_span() {
        let xml = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:tbl><w:tblGrid><w:gridCol w:w="1000"/><w:gridCol w:w="1000"/><w:gridCol w:w="1000"/></w:tblGrid><w:tr><w:trPr><w:trHeight w:val="600"/></w:trPr><w:tc><w:tcPr><w:tcW w:w="3000" w:type="dxa"/><w:gridSpan w:val="3"/></w:tcPr><w:p><w:r><w:t>外</w:t></w:r></w:p><w:tbl><w:tblGrid><w:gridCol w:w="500"/><w:gridCol w:w="500"/></w:tblGrid><w:tr><w:tc><w:p><w:r><w:t>内1</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>内2</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:p><w:r><w:t>後</w:t></w:r></w:p></w:tc></w:tr><w:tr><w:tc><w:p><w:r><w:t>甲</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>乙</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>丙</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:body></w:document>"#;
        let (d, _) = crate::read::parse_document_xml(xml);
        let ts: Vec<&typeset::Table> = d.tables().collect();
        assert_eq!(ts.len(), 1, "外側の表が 1 つだけ残るはず(中の表は外側のセルの中へ): {}", ts.len());
        let t = ts[0];
        assert_eq!(t.rows.len(), 2, "外側の行が落ちた");
        assert_eq!(t.rows[0][0].col_span, 3, "外側のセルの結合が消えた(中の表に上書きされた)");
        // 中の表は「表を持つ段落」として外側のセルの段落の列に入る(2026-09-09)
        let text: Vec<String> = t.rows[0][0].paragraphs.iter()
            .map(|p| p.runs.iter().map(|r| r.text.as_str()).collect::<String>()).collect();
        assert_eq!(text, vec!["外", "", "後"], "中の表の段落が外側のセルの中に並んでいない");
        let inner_xml = t.rows[0][0].paragraphs[1].nested.as_deref().expect("中の表が段落に無い");
        assert_eq!(inner_xml.rows.len(), 1);
        assert_eq!(inner_xml.rows[0].len(), 2, "中の表のセルが落ちた");
        let inside: Vec<String> = inner_xml.all_paragraphs().iter()
            .map(|p| p.runs.iter().map(|r| r.text.as_str()).collect::<String>()).collect();
        assert_eq!(inside, vec!["内1", "内2"]);
        assert!((t.row_mm[0] - 600.0 * 25.4 / 1440.0).abs() < 0.01, "外側の行の高さが消えた");
        assert_eq!(t.rows[1].len(), 3);
    }

    /// **行の頭の空の格子**(`w:trPr/w:gridBefore`)は、罫線の無い空のセルで
    /// 埋める(2026-09-09)。読まないとセルが細い列に入って1字ずつ折れる
    #[test]
    fn grid_before_leaves_empty_cells_at_the_start_of_the_row() {
        let xml = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:tbl><w:tblGrid><w:gridCol w:w="1000"/><w:gridCol w:w="1000"/><w:gridCol w:w="2000"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:gridSpan w:val="2"/></w:tcPr><w:p><w:r><w:t>甲</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>乙</w:t></w:r></w:p></w:tc></w:tr><w:tr><w:trPr><w:gridBefore w:val="2"/><w:wBefore w:w="2000" w:type="dxa"/></w:trPr><w:tc><w:tcPr><w:tcW w:w="2000" w:type="dxa"/></w:tcPr><w:p><w:r><w:t>丙</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:sectPr><w:pgMar w:top="680" w:header="851" w:footer="992"/></w:sectPr></w:body></w:document>"#;
        let (d, _) = crate::read::parse_document_xml(xml);
        let t = d.tables().next().expect("表が無い");
        assert_eq!(t.rows[1].len(), 2, "空のセルが足されていない");
        assert_eq!(t.rows[1][0].col_span, 2, "空のセルが 2 格子を占めない");
        assert!(t.rows[1][0].paragraphs.is_empty());
        assert_eq!(t.rows[1][0].borders.top, Some(false), "空のセルに罫線が付く");
        let text: String = t.rows[1][1].paragraphs.iter().flat_map(|p| p.runs.iter()).map(|r| r.text.as_str()).collect();
        assert_eq!(text, "丙");
        // ヘッダー・フッターの距離も用紙に入る
        let pg = d.page.unwrap();
        assert!((pg.header_mm - 851.0 * 25.4 / 1440.0).abs() < 0.01, "w:header が読めていない: {}", pg.header_mm);
        assert!((pg.footer_mm - 992.0 * 25.4 / 1440.0).abs() < 0.01);
    }

    /// The format of a section's page numbers (`w:pgNumType w:fmt`, ECMA-376
    /// 17.6.12)
    #[test]
    fn the_page_number_format_of_a_section_is_read() {
        let sect = |n: &str| format!(r#"<w:sectPr><w:pgSz w:w="11906" w:h="16838"/>{n}</w:sectPr>"#);
        let f = |n: &str| crate::read::parse_sect(&sect(n)).page_fmt;
        assert_eq!(f(r#"<w:pgNumType w:fmt="lowerRoman" w:start="1"/>"#), typeset::NoteNumFmt::LowerRoman);
        assert_eq!(f(r#"<w:pgNumType w:start="1"/>"#), typeset::NoteNumFmt::Decimal);
        assert_eq!(f(""), typeset::NoteNumFmt::Decimal);
    }

    /// The page borders of a section (`w:pgBorders`, ECMA-376 17.6.10)
    #[test]
    fn the_page_borders_of_a_section_are_read() {
        let sect = |b: &str| format!(r#"<w:sectPr><w:pgSz w:w="11906" w:h="16838"/>{b}</w:sectPr>"#);
        assert!(crate::read::parse_sect(&sect("")).borders.is_none());
        let b = crate::read::parse_sect(&sect(
            r#"<w:pgBorders w:offsetFrom="text" w:display="firstPage" w:zOrder="back"><w:top w:val="double" w:sz="6" w:space="4" w:color="FF0000"/><w:left w:val="decoArch" w:sz="24" w:space="24" w:color="B08A2E"/><w:bottom w:val="nil"/></w:pgBorders>"#,
        ))
        .borders
        .unwrap();
        assert!(b.from_text && b.back);
        assert_eq!(b.display, typeset::BorderDisplay::FirstPage);
        let t = b.sides[0].unwrap();
        assert_eq!((t.kind, t.art, t.width_pt, t.space_pt, t.rgb), (typeset::BorderKind::Double, false, 0.75, 4.0, Some((255, 0, 0))));
        // an art border: `w:sz` is in points
        let l = b.sides[1].unwrap();
        assert!(l.art && l.width_pt == 24.0 && l.rgb == Some((0xB0, 0x8A, 0x2E)));
        assert!(b.sides[2].is_none() && b.sides[3].is_none());
    }

    /// `snapToChars` is a character grid (ECMA-376 17.18.14), and in a vertical section its
    /// `w:linePitch` is the column pitch (Word's PDF of a Tochigi form); a horizontal one keeps
    /// its line pitch off
    #[test]
    fn snap_to_chars_is_a_character_grid_and_a_vertical_column_pitch() {
        let sect = |dir: &str| format!(r#"<w:sectPr><w:pgSz w:w="16838" w:h="11906" w:orient="landscape"/><w:pgMar w:top="1440" w:right="1700" w:bottom="1440" w:left="1700" w:header="0" w:footer="0" w:gutter="0"/>{dir}<w:docGrid w:type="snapToChars" w:linePitch="671" w:charSpace="49418"/></w:sectPr>"#);
        let v = crate::read::parse_sect(&sect(r#"<w:textDirection w:val="tbRl"/>"#));
        assert!(v.char_grid && (v.char_space_pt - 49418.0 / 4096.0).abs() < 0.001);
        assert!((v.line_pitch_pt - 33.55).abs() < 0.01, "pitch: {}", v.line_pitch_pt);
        let h = crate::read::parse_sect(&sect(""));
        assert!(h.char_grid);
        assert_eq!(h.line_pitch_pt, 0.0);
    }

    /// **行グリッドの行送りは sectPr の `w:docGrid` から読む**(2026-09-09)。
    /// `w:type` が `lines` / `linesAndChars` のときだけ効き、`default` は無し。
    /// 段落の `w:snapToGrid w:val="0"` は「合わせない」の印
    #[test]
    fn the_document_grid_pitch_is_read_from_the_section() {
        let raw = r#"<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1985" w:right="1701" w:bottom="1701" w:left="1701" w:header="851" w:footer="992" w:gutter="0"/><w:cols w:space="425"/><w:docGrid w:type="lines" w:linePitch="360"/></w:sectPr>"#;
        let pg = crate::read::parse_sect(raw);
        assert!((pg.line_pitch_pt - 18.0).abs() < 0.01, "360 twip = 18pt のはず: {}", pg.line_pitch_pt);
        let raw2 = raw.replace(r#"w:type="lines""#, r#"w:type="default""#);
        assert_eq!(crate::read::parse_sect(&raw2).line_pitch_pt, 0.0, "default はグリッド無し");
        let raw3 = raw.replace(r#"w:type="lines""#, r#"w:type="linesAndChars" w:charSpace="409""#);
        let pg3 = crate::read::parse_sect(&raw3);
        assert!((pg3.line_pitch_pt - 18.0).abs() < 0.01);
        // 文字グリッド: charSpace は 1/4096 pt
        assert!(pg3.char_grid && (pg3.char_space_pt - 409.0 / 4096.0).abs() < 0.001, "文字グリッドが読めていない: {} {}", pg3.char_grid, pg3.char_space_pt);
        assert!(!pg.char_grid, "lines だけの docGrid を文字グリッドにした");
        // 負の上余白は絶対値で持ち、固定の印が立つ(法務局の様式)
        let raw4 = raw.replace(r#"w:top="1985""#, r#"w:top="-1134""#);
        let pg4 = crate::read::parse_sect(&raw4);
        assert!((pg4.top_mm - 1134.0 * 25.4 / 1440.0).abs() < 0.01 && pg4.top_fixed, "負の余白: {} {}", pg4.top_mm, pg4.top_fixed);
        assert!(!pg.top_fixed);

        let xml = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:pPr><w:snapToGrid w:val="0"/><w:rPr><w:snapToGrid w:val="0"/></w:rPr></w:pPr><w:r><w:t>外す</w:t></w:r></w:p><w:p><w:pPr><w:rPr><w:snapToGrid w:val="0"/></w:rPr></w:pPr><w:r><w:t>字だけ</w:t></w:r></w:p><w:sectPr><w:docGrid w:type="lines" w:linePitch="360"/></w:sectPr></w:body></w:document>"#;
        let (d, _) = crate::read::parse_document_xml(xml);
        let ps: Vec<&typeset::Paragraph> = d.paragraphs().collect();
        assert!(ps[0].no_grid == Some(true), "段落の snapToGrid=0 が読めていない");
        assert!(ps[1].no_grid != Some(true), "run の snapToGrid を段落の物と取り違えた");
        assert!((d.page.unwrap().line_pitch_pt - 18.0).abs() < 0.01, "文書の用紙に行送りが無い");
    }

    /// **箇条書きの印は文書が決める。**
    ///
    /// 前は `numId` を 1 と 2 だけ決め打ちし、`numbering.xml` を見て
    /// いませんでした。内閣府の調査票は `○` を numId 3〜11 に散らして
    /// いて、9か所とも行頭文字で出ていました(2026-08-31)。
    /// The level's `w:rPr` gives the mark its own colour and size (Word's
    /// event brochure: pink 20pt bullets beside 12pt text)
    #[test]
    fn the_mark_takes_the_levels_colour_and_size() {
        let num = r#"<w:numbering xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
<w:abstractNum w:abstractNumId="12"><w:lvl w:ilvl="0"><w:numFmt w:val="bullet"/><w:lvlText w:val="•"/><w:pPr><w:ind w:left="360" w:hanging="360"/></w:pPr><w:rPr><w:color w:val="ED377A"/><w:sz w:val="40"/></w:rPr></w:lvl></w:abstractNum>
<w:num w:numId="3"><w:abstractNumId w:val="12"/></w:num>
</w:numbering>"#;
        let table_block = crate::read_lists::num_markers(num);
        let (_, _, look, _) = table_block.get(&(3, 0)).expect("no mark");
        assert_eq!(look, &crate::read_lists::MarkLook { color: Some("ED377A".into()), size_pt: Some(20.0), jc: 0.0 });
    }

    #[test]
    fn the_bullet_comes_from_the_numbering_part() {
        let num = r#"<w:numbering xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
<w:abstractNum w:abstractNumId="4"><w:lvl w:ilvl="0"><w:numFmt w:val="bullet"/><w:lvlText w:val="○"/></w:lvl></w:abstractNum>
<w:abstractNum w:abstractNumId="5"><w:lvl w:ilvl="0"><w:numFmt w:val="decimal"/><w:lvlText w:val="(%1)"/></w:lvl></w:abstractNum>
<w:num w:numId="7"><w:abstractNumId w:val="4"/></w:num>
<w:num w:numId="9"><w:abstractNumId w:val="5"/></w:num>
</w:numbering>"#;
        let table_block = crate::read_lists::num_markers(num);
        assert_eq!(table_block.get(&(7, 0)), Some(&("○".to_string(), false, crate::read_lists::MarkLook::default(), typeset::ListNumFmt::Decimal)), "行頭文字が引けない");
        assert_eq!(table_block.get(&(9, 0)), Some(&("(%1)".to_string(), true, crate::read_lists::MarkLook::default(), typeset::ListNumFmt::Decimal)), "番号の印が引けない");
        assert!(!table_block.contains_key(&(8, 0)), "無い numId に印が出た");
        // 印の `%1` は、その段の番号に置き替わります
        let mut p = typeset::Paragraph { list: typeset::ListKind::Number, ..Default::default() };
        p.list_text = Some("(%1)".into());
        assert_eq!(p.marker(2).as_deref(), Some("(3)"), "番号が入らない");
        p.list = typeset::ListKind::Bullet;
        p.list_text = Some("○".into());
        assert_eq!(p.marker(0).as_deref(), Some("○"), "印がそのまま出ない");
    }
    use super::*;
    use typeset::{Block, Cellbox, Document, Paragraph, Run, Table};

    fn para(s: &str) -> Paragraph {
        Paragraph { hidden_head: 0, line_drawn_pt: None, odf_empty_face: None, odf_empty_span: None, odf_label: None, odf_after_section: false, src: None, toc: false, list_off: false, style_id: None, raw_adoc: None, list_text: None, list_id: None, list_no_tab: false, list_color: None, list_size_pt: None, list_gap_pt: 0.0, list_font: None, list_bold: false, list_jc: 0.0, outline_num: false, list_fmt: None, no_grid: None, auto_space_de: None, auto_space_dn: None, flags: Default::default(), keep_lines: None, contextual_spacing: None, mark: None, list_level: None, indent_explicit: false, tabs_explicit: false, tab_clears: Vec::new(), frame_pr: None, cnf_style: None, border_explicit: false, auto_before: None, auto_after: None, before_explicit: false, after_explicit: false, nested: None, sdt_open: Vec::new(), sdt_close: 0, ind_chars: None, space_before_pt: 0.0, space_after_pt: 0.0,  align: Default::default(), style: Default::default(), comments: Vec::new(), bookmarks: Vec::new(), fields: Vec::new(), rev: Default::default(), dropcap: false, dropcap_odf: None, anchor_offs: Default::default(), anchors: Vec::new(), sect: None,
                    images: Vec::new(), page_break_before: false, column_break_before: false, keep_next: None, widow_control: None,
                    list: Default::default(), indent: 0, left_twips: 0, right_twips: 0, first_line_twips: 0, first_line_chars: None, align_explicit: false, tab_stops: Vec::new(), line_spacing: 1.0, line_explicit: false, line_pt: None, shade: None, boxed: false, border: Default::default(), images_new: Vec::new(), picture_swaps: Vec::new(), runs: vec![Run { text: s.to_string(), size_pt: Some(10.5), font: None, fmt: Default::default() }] }
    }
    fn doc(parts: &[&str]) -> Document {
        Document { odf_grid_squared: false, odf_pkg: None, list_defs: Default::default(), box_lists: Vec::new(), keep: None, html_keep: None, macro_parts: Vec::new(), hidden_sections: Default::default(), odf_compat: None, odf_source: false, odf_fonts: Vec::new(), outline_num: Vec::new(), odf_draw_defs: Vec::new(), font_east_stated: false, lang_asian: None, lang_default: Default::default(), odf_default: Default::default(), ind_default: Default::default(), align: None, no_html_auto_space: false, kern: None, page_start: None, wrap_trail_spaces: false, kinsoku_rules: Default::default(), balance_sbcs: false, font_latin: None, color: None, size_pt: None, theme_colors: Vec::new(), theme_line_pt: Vec::new(), space_after_pt: None, line_spacing: None, note_ids_taken: Vec::new(), template: None, attrs: Vec::new(), styles: Vec::new(), styles_new: Vec::new(),  footnote_fmt: Default::default(), endnote_fmt: Default::default(), font: None, page: None, sect_raw: None, footnotes: Vec::new(), header: Default::default(), footer: Default::default(), page_color: None, watermark: None, ink: Vec::new(), shapes: Vec::new(), track_author: None, hyphenate: false, compress_punct: false, sect_hf: Default::default(), title_pg: false, first_header: None, first_footer: None, even_odd: false, even_header: None, even_footer: None, protection: None, props: Default::default(), vertical: false, tracked_changes: false, docx_settings: Default::default(), blocks: parts.iter().map(|s| Block::Para(para(s))).collect(), text_boxes: Default::default(), box_reader: Default::default() }
    }
    fn round_trip(d: &Document) -> (Document, Report) {
        let mut buf = Cursor::new(Vec::new());
        write(d, &mut buf).expect("書けない");
        buf.set_position(0);
        read(buf).expect("読めない")
    }
    fn texts(d: &Document) -> Vec<String> {
        d.paragraphs().map(|p| p.runs.iter().map(|r| r.text.as_str()).collect()).collect()
    }

    #[test]
    fn a_japanese_paragraph_round_trips() {
        let d = doc(&[
            "サンプル商事株式会社 設備利用申込",
            "事業者名: 〇〇工務店",
            "「防火ドアは、特定防火設備です。」",
        ]);
        let (back, rep) = round_trip(&d);
        assert_eq!(texts(&back), vec![
            "サンプル商事株式会社 設備利用申込",
            "事業者名: 〇〇工務店",
            "「防火ドアは、特定防火設備です。」",
        ]);
        assert!(rep.is_lossless(), "未対応が出た: {:?}", rep.unsupported);
    }

    #[test]
    fn font_size_is_preserved() {
        let d = Document { odf_grid_squared: false, odf_pkg: None, list_defs: Default::default(), box_lists: Vec::new(), keep: None, html_keep: None, macro_parts: Vec::new(), hidden_sections: Default::default(), odf_compat: None, odf_source: false, odf_fonts: Vec::new(), outline_num: Vec::new(), odf_draw_defs: Vec::new(), font_east_stated: false, lang_asian: None, lang_default: Default::default(), odf_default: Default::default(), ind_default: Default::default(), align: None, no_html_auto_space: false, kern: None, page_start: None, wrap_trail_spaces: false, kinsoku_rules: Default::default(), balance_sbcs: false, font_latin: None, color: None, size_pt: None, theme_colors: Vec::new(), theme_line_pt: Vec::new(), space_after_pt: None, line_spacing: None, note_ids_taken: Vec::new(), template: None, attrs: Vec::new(), styles: Vec::new(), styles_new: Vec::new(),  footnote_fmt: Default::default(), endnote_fmt: Default::default(), font: None, page: None, sect_raw: None, footnotes: Vec::new(), header: Default::default(), footer: Default::default(), page_color: None, watermark: None, ink: Vec::new(), shapes: Vec::new(), track_author: None, hyphenate: false, compress_punct: false, sect_hf: Default::default(), title_pg: false, first_header: None, first_footer: None, even_odd: false, even_header: None, even_footer: None, protection: None, props: Default::default(), vertical: false, tracked_changes: false, docx_settings: Default::default(), blocks: vec![Block::Para(Paragraph { hidden_head: 0, line_drawn_pt: None, odf_empty_face: None, odf_empty_span: None, odf_label: None, odf_after_section: false, src: None, toc: false, list_off: false, style_id: None, raw_adoc: None, list_text: None, list_id: None, list_no_tab: false, list_color: None, list_size_pt: None, list_gap_pt: 0.0, list_font: None, list_bold: false, list_jc: 0.0, outline_num: false, list_fmt: None, no_grid: None, auto_space_de: None, auto_space_dn: None, flags: Default::default(), keep_lines: None, contextual_spacing: None, mark: None, list_level: None, indent_explicit: false, tabs_explicit: false, tab_clears: Vec::new(), frame_pr: None, cnf_style: None, border_explicit: false, auto_before: None, auto_after: None, before_explicit: false, after_explicit: false, nested: None, sdt_open: Vec::new(), sdt_close: 0, ind_chars: None, space_before_pt: 0.0, space_after_pt: 0.0,  align: Default::default(), style: Default::default(), comments: Vec::new(), bookmarks: Vec::new(), fields: Vec::new(), rev: Default::default(), dropcap: false, dropcap_odf: None, anchor_offs: Default::default(), anchors: Vec::new(), sect: None,
                    images: Vec::new(), page_break_before: false, column_break_before: false, keep_next: None, widow_control: None,
                    list: Default::default(), indent: 0, left_twips: 0, right_twips: 0, first_line_twips: 0, first_line_chars: None, align_explicit: false, tab_stops: Vec::new(), line_spacing: 1.0, line_explicit: false, line_pt: None, shade: None, boxed: false, border: Default::default(), images_new: Vec::new(), picture_swaps: Vec::new(), runs: vec![
            Run { text: "大見出し".into(), size_pt: Some(16.0), font: None, fmt: Default::default() },
            Run { text: "本文".into(), size_pt: Some(10.5), font: None, fmt: Default::default() },
        ]})], text_boxes: Default::default(), box_reader: Default::default() };
        let (back, _) = round_trip(&d);
        let runs = &back.paragraphs().next().unwrap().runs;
        assert_eq!(runs.len(), 2);
        assert_eq!(runs[0].size_pt, Some(16.0));
        assert_eq!(runs[1].size_pt, Some(10.5));
    }

    #[test]
    fn an_empty_paragraph_stays_empty() {
        let (back, _) = round_trip(&doc(&["一", "", "三"]));
        assert_eq!(texts(&back), vec!["一", "", "三"]);
    }

    #[test]
    fn leading_and_trailing_spaces_survive() {
        let (back, _) = round_trip(&doc(&["氏名　　:  山田 太郎 "]));
        assert_eq!(texts(&back)[0], "氏名　　:  山田 太郎 ");
    }

    #[test]
    fn xml_special_characters_survive() {
        let (back, _) = round_trip(&doc(&["A&B <タグ> \"引用\" 'アポ'"]));
        assert_eq!(texts(&back)[0], "A&B <タグ> \"引用\" 'アポ'");
    }

    #[test]
    fn line_breaks_inside_a_paragraph_are_preserved() {
        let d = Document { odf_grid_squared: false, odf_pkg: None, list_defs: Default::default(), box_lists: Vec::new(), keep: None, html_keep: None, macro_parts: Vec::new(), hidden_sections: Default::default(), odf_compat: None, odf_source: false, odf_fonts: Vec::new(), outline_num: Vec::new(), odf_draw_defs: Vec::new(), font_east_stated: false, lang_asian: None, lang_default: Default::default(), odf_default: Default::default(), ind_default: Default::default(), align: None, no_html_auto_space: false, kern: None, page_start: None, wrap_trail_spaces: false, kinsoku_rules: Default::default(), balance_sbcs: false, font_latin: None, color: None, size_pt: None, theme_colors: Vec::new(), theme_line_pt: Vec::new(), space_after_pt: None, line_spacing: None, note_ids_taken: Vec::new(), template: None, attrs: Vec::new(), styles: Vec::new(), styles_new: Vec::new(),  footnote_fmt: Default::default(), endnote_fmt: Default::default(), font: None, page: None, sect_raw: None, footnotes: Vec::new(), header: Default::default(), footer: Default::default(), page_color: None, watermark: None, ink: Vec::new(), shapes: Vec::new(), track_author: None, hyphenate: false, compress_punct: false, sect_hf: Default::default(), title_pg: false, first_header: None, first_footer: None, even_odd: false, even_header: None, even_footer: None, protection: None, props: Default::default(), vertical: false, tracked_changes: false, docx_settings: Default::default(), blocks: vec![Block::Para(Paragraph { hidden_head: 0, line_drawn_pt: None, odf_empty_face: None, odf_empty_span: None, odf_label: None, odf_after_section: false, src: None, toc: false, list_off: false, style_id: None, raw_adoc: None, list_text: None, list_id: None, list_no_tab: false, list_color: None, list_size_pt: None, list_gap_pt: 0.0, list_font: None, list_bold: false, list_jc: 0.0, outline_num: false, list_fmt: None, no_grid: None, auto_space_de: None, auto_space_dn: None, flags: Default::default(), keep_lines: None, contextual_spacing: None, mark: None, list_level: None, indent_explicit: false, tabs_explicit: false, tab_clears: Vec::new(), frame_pr: None, cnf_style: None, border_explicit: false, auto_before: None, auto_after: None, before_explicit: false, after_explicit: false, nested: None, sdt_open: Vec::new(), sdt_close: 0, ind_chars: None, space_before_pt: 0.0, space_after_pt: 0.0,  align: Default::default(), style: Default::default(), comments: Vec::new(), bookmarks: Vec::new(), fields: Vec::new(), rev: Default::default(), dropcap: false, dropcap_odf: None, anchor_offs: Default::default(), anchors: Vec::new(), sect: None,
                    images: Vec::new(), page_break_before: false, column_break_before: false, keep_next: None, widow_control: None,
                    list: Default::default(), indent: 0, left_twips: 0, right_twips: 0, first_line_twips: 0, first_line_chars: None, align_explicit: false, tab_stops: Vec::new(), line_spacing: 1.0, line_explicit: false, line_pt: None, shade: None, boxed: false, border: Default::default(), images_new: Vec::new(), picture_swaps: Vec::new(), runs: vec![
            Run { text: "一行目\n二行目".into(), size_pt: Some(10.5), font: None, fmt: Default::default() }]})], text_boxes: Default::default(), box_reader: Default::default() };
        let (back, _) = round_trip(&d);
        assert_eq!(texts(&back)[0], "一行目\n二行目");
    }

    // ---- 表: 日本の事務様式の本体(実物8件すべてに w:tbl があった) ----

    fn cell(s: &str) -> Cellbox {
        Cellbox { paragraphs: vec![para(s)], ..Default::default() }
    }

    #[test]
    fn tables_round_trip() {
        let d = Document { odf_grid_squared: false, odf_pkg: None, list_defs: Default::default(), box_lists: Vec::new(), keep: None, html_keep: None, macro_parts: Vec::new(), hidden_sections: Default::default(), odf_compat: None, odf_source: false, odf_fonts: Vec::new(), outline_num: Vec::new(), odf_draw_defs: Vec::new(), font_east_stated: false, lang_asian: None, lang_default: Default::default(), odf_default: Default::default(), ind_default: Default::default(), align: None, no_html_auto_space: false, kern: None, page_start: None, wrap_trail_spaces: false, kinsoku_rules: Default::default(), balance_sbcs: false, font_latin: None, color: None, size_pt: None, theme_colors: Vec::new(), theme_line_pt: Vec::new(), space_after_pt: None, line_spacing: None, note_ids_taken: Vec::new(), template: None, attrs: Vec::new(), styles: Vec::new(), styles_new: Vec::new(),  footnote_fmt: Default::default(), endnote_fmt: Default::default(), font: None, page: None, sect_raw: None, footnotes: Vec::new(), header: Default::default(), footer: Default::default(), page_color: None, watermark: None, ink: Vec::new(), shapes: Vec::new(), track_author: None, hyphenate: false, compress_punct: false, sect_hf: Default::default(), title_pg: false, first_header: None, first_footer: None, even_odd: false, even_header: None, even_footer: None, protection: None, props: Default::default(), vertical: false, tracked_changes: false, docx_settings: Default::default(), blocks: vec![
            Block::Para(para("(様式3) 会社概要")),
            Block::Table(Table { col_mm: vec![], rows: vec![
                vec![cell("会　社　名"), cell("サンプル商事株式会社")],
                vec![cell("所　在　地"), cell("見本県見本市見本町1-2-3")],
                vec![cell("資　本　金"), cell("3億1,400万円")],
            ],
        ..Default::default()
    }),
            Block::Para(para("以上")),
        ], text_boxes: Default::default(), box_reader: Default::default() };
        let (back, rep) = round_trip(&d);
        let t: Vec<&Table> = back.tables().collect();
        assert_eq!(t.len(), 1, "表が1つ戻る");
        assert_eq!(t[0].rows.len(), 3);
        assert_eq!(t[0].rows[1].len(), 2);
        let v: String = t[0].rows[1][1].paragraphs[0].runs.iter()
            .map(|r| r.text.as_str()).collect();
        assert_eq!(v, "見本県見本市見本町1-2-3");
        assert_eq!(texts(&back), vec!["(様式3) 会社概要", "以上"], "本文の順序も保たれる");
        assert!(rep.is_lossless(), "未対応: {:?}", rep.unsupported);
    }

    #[test]
    fn the_order_of_tables_and_body_text_is_preserved() {
        let d = Document { odf_grid_squared: false, odf_pkg: None, list_defs: Default::default(), box_lists: Vec::new(), keep: None, html_keep: None, macro_parts: Vec::new(), hidden_sections: Default::default(), odf_compat: None, odf_source: false, odf_fonts: Vec::new(), outline_num: Vec::new(), odf_draw_defs: Vec::new(), font_east_stated: false, lang_asian: None, lang_default: Default::default(), odf_default: Default::default(), ind_default: Default::default(), align: None, no_html_auto_space: false, kern: None, page_start: None, wrap_trail_spaces: false, kinsoku_rules: Default::default(), balance_sbcs: false, font_latin: None, color: None, size_pt: None, theme_colors: Vec::new(), theme_line_pt: Vec::new(), space_after_pt: None, line_spacing: None, note_ids_taken: Vec::new(), template: None, attrs: Vec::new(), styles: Vec::new(), styles_new: Vec::new(),  footnote_fmt: Default::default(), endnote_fmt: Default::default(), font: None, page: None, sect_raw: None, footnotes: Vec::new(), header: Default::default(), footer: Default::default(), page_color: None, watermark: None, ink: Vec::new(), shapes: Vec::new(), track_author: None, hyphenate: false, compress_punct: false, sect_hf: Default::default(), title_pg: false, first_header: None, first_footer: None, even_odd: false, even_header: None, even_footer: None, protection: None, props: Default::default(), vertical: false, tracked_changes: false, docx_settings: Default::default(), blocks: vec![
            Block::Para(para("前")),
            Block::Table(Table { col_mm: vec![], rows: vec![vec![cell("表1")]],
        ..Default::default()
    }),
            Block::Para(para("中")),
            Block::Table(Table { col_mm: vec![], rows: vec![vec![cell("表2")]],
        ..Default::default()
    }),
            Block::Para(para("後")),
        ], text_boxes: Default::default(), box_reader: Default::default() };
        let (back, _) = round_trip(&d);
        let kinds: Vec<&str> = back.blocks.iter().map(|b| match b {
            Block::Para(_) => "段落", Block::Table(_) => "表" }).collect();
        assert_eq!(kinds, vec!["段落", "表", "段落", "表", "段落"]);
    }

    #[test]
    fn an_empty_cell_still_holds_its_column() {
        // 事務様式は「記入欄が空の表」が本体。空セルが消えると様式が壊れる
        let d = Document { odf_grid_squared: false, odf_pkg: None, list_defs: Default::default(), box_lists: Vec::new(), keep: None, html_keep: None, macro_parts: Vec::new(), hidden_sections: Default::default(), odf_compat: None, odf_source: false, odf_fonts: Vec::new(), outline_num: Vec::new(), odf_draw_defs: Vec::new(), font_east_stated: false, lang_asian: None, lang_default: Default::default(), odf_default: Default::default(), ind_default: Default::default(), align: None, no_html_auto_space: false, kern: None, page_start: None, wrap_trail_spaces: false, kinsoku_rules: Default::default(), balance_sbcs: false, font_latin: None, color: None, size_pt: None, theme_colors: Vec::new(), theme_line_pt: Vec::new(), space_after_pt: None, line_spacing: None, note_ids_taken: Vec::new(), template: None, attrs: Vec::new(), styles: Vec::new(), styles_new: Vec::new(),  footnote_fmt: Default::default(), endnote_fmt: Default::default(), font: None, page: None, sect_raw: None, footnotes: Vec::new(), header: Default::default(), footer: Default::default(), page_color: None, watermark: None, ink: Vec::new(), shapes: Vec::new(), track_author: None, hyphenate: false, compress_punct: false, sect_hf: Default::default(), title_pg: false, first_header: None, first_footer: None, even_odd: false, even_header: None, even_footer: None, protection: None, props: Default::default(), vertical: false, tracked_changes: false, docx_settings: Default::default(), blocks: vec![Block::Table(Table { col_mm: vec![], rows: vec![
            vec![cell("氏名"), Cellbox::default()],
            vec![cell("所属"), Cellbox::default()],
        ],
        ..Default::default()
    })], text_boxes: Default::default(), box_reader: Default::default() };
        let (back, _) = round_trip(&d);
        let t: Vec<&Table> = back.tables().collect();
        assert_eq!(t[0].rows.len(), 2);
        assert_eq!(t[0].rows[0].len(), 2, "空セルが消えた");
        assert_eq!(t[0].rows[1].len(), 2, "空セルが消えた");
    }

    #[test]
    fn unreadable_elements_are_reported_not_silently_dropped() {
        let xml = r#"<?xml version="1.0"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture" xmlns:v="urn:schemas-microsoft-com:vml" xmlns:o="urn:schemas-microsoft-com:office:office"><w:body>
<w:p><w:r><w:t>前</w:t></w:r></w:p>
<w:p><w:r><w:drawing/></w:r></w:p>
<w:tbl><w:tr><w:tc><w:tcPr><w:gridSpan w:val="2"/></w:tcPr>
<w:p><w:r><w:t>結合セル</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
</w:body></w:document>"#;
        let (doc, rep) = parse_document_xml(xml);
        assert!(!rep.is_lossless());
        assert!(rep.unsupported.iter().any(|(n, _)| n.contains("drawing")),
            "画像の未対応が報告されていない: {:?}", rep.unsupported);
        // セル結合は読めるようになった。報告ではなくモデルに入る
        assert!(!rep.unsupported.iter().any(|(n, _)| n.contains("セル結合")),
            "読めるのに未対応と報告した: {:?}", rep.unsupported);
        let t: Vec<&Table> = doc.tables().collect();
        assert_eq!(t[0].rows[0][0].col_span, 2, "gridSpan が読めていない");
    }

    #[test]
    fn cell_merges_round_trip() {
        // 様式の見出しは結合で出来ている。往復で消えると枠がずれる
        let mut head = cell("会社概要");
        head.col_span = 2;
        let mut vstart = cell("所在地");
        vstart.v_merge = typeset::VMerge::Start;
        let mut vcont = Cellbox::default();
        vcont.v_merge = typeset::VMerge::Continue;
        let d = Document { odf_grid_squared: false, odf_pkg: None, list_defs: Default::default(), box_lists: Vec::new(), keep: None, html_keep: None, macro_parts: Vec::new(), hidden_sections: Default::default(), odf_compat: None, odf_source: false, odf_fonts: Vec::new(), outline_num: Vec::new(), odf_draw_defs: Vec::new(), font_east_stated: false, lang_asian: None, lang_default: Default::default(), odf_default: Default::default(), ind_default: Default::default(), align: None, no_html_auto_space: false, kern: None, page_start: None, wrap_trail_spaces: false, kinsoku_rules: Default::default(), balance_sbcs: false, font_latin: None, color: None, size_pt: None, theme_colors: Vec::new(), theme_line_pt: Vec::new(), space_after_pt: None, line_spacing: None, note_ids_taken: Vec::new(), template: None, attrs: Vec::new(), styles: Vec::new(), styles_new: Vec::new(),  footnote_fmt: Default::default(), endnote_fmt: Default::default(), font: None, page: None, sect_raw: None, footnotes: Vec::new(), header: Default::default(), footer: Default::default(), page_color: None, watermark: None, ink: Vec::new(), shapes: Vec::new(), track_author: None, hyphenate: false, compress_punct: false, sect_hf: Default::default(), title_pg: false, first_header: None, first_footer: None, even_odd: false, even_header: None, even_footer: None, protection: None, props: Default::default(), vertical: false, tracked_changes: false, docx_settings: Default::default(), blocks: vec![
            Block::Table(Table { col_mm: vec![], rows: vec![
                vec![head],
                vec![vstart, cell("本社")],
                vec![vcont, cell("工場")],
            ],
        ..Default::default()
    }),
        ], text_boxes: Default::default(), box_reader: Default::default() };
        let (back, rep) = round_trip(&d);
        assert!(rep.is_lossless(), "未対応: {:?}", rep.unsupported);
        let t: Vec<&Table> = back.tables().collect();
        assert_eq!(t[0].rows[0][0].col_span, 2, "gridSpan が往復しない");
        assert_eq!(t[0].rows[1][0].v_merge, typeset::VMerge::Start,
            "vMerge の始まりが往復しない");
        assert_eq!(t[0].rows[2][0].v_merge, typeset::VMerge::Continue,
            "vMerge の続きが往復しない");
        assert_eq!(t[0].rows[1][1].v_merge, typeset::VMerge::None,
            "結合していないセルに結合が付いた");
    }

    #[test]
    fn a_real_template_with_merges_reads_without_loss() {
        // 様式3(会社概要)は gridSpan 15 + vMerge 3 の結合入り
        let src = "/mnt/sdb/home/dev/ドキュメント/機構/yoryou-yoshiki/実施要領様式3_会社概要.docx";
        let Ok(bytes) = std::fs::read(src) else { return };
        let (doc, rep) = crate::read(Cursor::new(bytes)).expect("読めない");
        assert!(!rep.unsupported.iter().any(|(n, _)| n.contains("セル結合")),
            "実物のセル結合が未対応のまま: {:?}", rep.unsupported);
        let spans: usize = doc.tables()
            .flat_map(|t| t.rows.iter())
            .flat_map(|r| r.iter())
            .filter(|c| c.col_span > 1)
            .count();
        assert!(spans > 0, "実物の gridSpan がモデルに入っていない");
        // 往復しても結合が残る
        let mut buf = Cursor::new(Vec::new());
        crate::write(&doc, &mut buf).expect("書けない");
        buf.set_position(0);
        let (back, _) = crate::read(buf).expect("読み直せない");
        let spans2: usize = back.tables()
            .flat_map(|t| t.rows.iter())
            .flat_map(|r| r.iter())
            .filter(|c| c.col_span > 1)
            .count();
        assert_eq!(spans, spans2, "保存で結合が消えた");
    }
}

#[cfg(test)]
mod font_tests {
    use typeset::{Block, Document, Paragraph, Run};

    #[test]
    fn font_name_round_trips() {
        // **フォントは文書の設定。** 読んで捨てると、開き直したとき別の字になる
        let doc = Document { odf_grid_squared: false, odf_pkg: None, list_defs: Default::default(), box_lists: Vec::new(), keep: None, html_keep: None, macro_parts: Vec::new(), hidden_sections: Default::default(), odf_compat: None, odf_source: false, odf_fonts: Vec::new(), outline_num: Vec::new(), odf_draw_defs: Vec::new(), font_east_stated: false, lang_asian: None, lang_default: Default::default(), odf_default: Default::default(), ind_default: Default::default(), align: None, shapes: Vec::new(), no_html_auto_space: false, kern: None, page_start: None, wrap_trail_spaces: false, kinsoku_rules: Default::default(), balance_sbcs: false, font_latin: None, color: None, size_pt: None, theme_colors: Vec::new(), theme_line_pt: Vec::new(), space_after_pt: None, line_spacing: None, note_ids_taken: Vec::new(), template: None, attrs: Vec::new(), styles: Vec::new(), styles_new: Vec::new(),  footnote_fmt: Default::default(), endnote_fmt: Default::default(), footnotes: Vec::new(),
            font: None,
            page: None,
            sect_raw: None, header: Default::default(), footer: Default::default(), page_color: None, watermark: None, ink: Vec::new(), track_author: None, hyphenate: false, compress_punct: false, sect_hf: Default::default(), title_pg: false, first_header: None, first_footer: None, even_odd: false, even_header: None, even_footer: None, protection: None, props: Default::default(), vertical: false, tracked_changes: false, docx_settings: Default::default(),
            blocks: vec![Block::Para(Paragraph { hidden_head: 0, line_drawn_pt: None, odf_empty_face: None, odf_empty_span: None, odf_label: None, odf_after_section: false, src: None, toc: false, list_off: false, style_id: None, raw_adoc: None, list_text: None, list_id: None, list_no_tab: false, list_color: None, list_size_pt: None, list_gap_pt: 0.0, list_font: None, list_bold: false, list_jc: 0.0, outline_num: false, list_fmt: None, no_grid: None, auto_space_de: None, auto_space_dn: None, flags: Default::default(), keep_lines: None, contextual_spacing: None, mark: None, list_level: None, indent_explicit: false, tabs_explicit: false, tab_clears: Vec::new(), frame_pr: None, cnf_style: None, border_explicit: false, auto_before: None, auto_after: None, before_explicit: false, after_explicit: false, nested: None, sdt_open: Vec::new(), sdt_close: 0, ind_chars: None, line_pt: None, line_explicit: false, first_line_chars: None, align_explicit: false, tab_stops: Vec::new(), space_before_pt: 0.0, space_after_pt: 0.0,  style: Default::default(), comments: Vec::new(), bookmarks: Vec::new(), fields: Vec::new(), rev: Default::default(), dropcap: false, dropcap_odf: None, anchor_offs: Default::default(), sect: None,
                align: Default::default(),
                anchors: Vec::new(),
                    images: Vec::new(),
                page_break_before: false, column_break_before: false, keep_next: None, widow_control: None,
                    list: Default::default(),
                indent: 0,
                left_twips: 0, right_twips: 0, first_line_twips: 0,
                line_spacing: 1.0,
                shade: None, boxed: false, border: Default::default(), images_new: Vec::new(), picture_swaps: Vec::new(), runs: vec![Run {
                    text: "サンプル商事".into(),
                    size_pt: Some(10.5),
                    font: Some("BIZ UDPゴシック".into()),
                    fmt: Default::default(),
                }],
            })], text_boxes: Default::default(), box_reader: Default::default() };
        let mut buf = Vec::new();
        crate::write(&doc, std::io::Cursor::new(&mut buf)).unwrap();
        let (back, _) = crate::read(std::io::Cursor::new(&buf)).unwrap();
        let run = back.paragraphs().next().unwrap().runs.first().unwrap();
        assert_eq!(run.font.as_deref(), Some("BIZ UDPゴシック"), "書体名が消えた");
    }

    #[test]
    fn the_japanese_font_is_read_from_eastasia() {
        // ascii しか見ないと、日本語の明朝指定を落とす
        let xml = r#"<w:document xmlns:w="x"><w:body><w:p><w:r><w:rPr>
            <w:rFonts w:ascii="Century" w:eastAsia="ＭＳ 明朝"/></w:rPr>
            <w:t>本文</w:t></w:r></w:p></w:body></w:document>"#;
        let doc = crate::parse_document_xml(xml).0;
        let run = doc.paragraphs().next().unwrap().runs.first().unwrap();
        assert_eq!(run.font.as_deref(), Some("ＭＳ 明朝"), "eastAsia を見ていない");
    }
}

#[cfg(test)]
mod fmt_tests {
    use typeset::{Align, Block, CharFormat, Document, Paragraph, Run};

    fn run(text: &str, fmt: CharFormat) -> Run {
        Run { text: text.into(), size_pt: Some(10.5), font: None, fmt }
    }

    fn roundtrip(doc: &Document) -> Document {
        let mut buf = Vec::new();
        crate::write(doc, std::io::Cursor::new(&mut buf)).unwrap();
        crate::read(std::io::Cursor::new(&buf)).unwrap().0
    }

    /// **左の字下げは、その段落だけの物。** `w:ind` の無い次の段落まで
    /// 付いたままになっていました(2026-09-08、Word と並べて見つけた。
    /// 「以上」と問い合わせの行が 20mm 右へずれていた)
    #[test]
    fn a_left_indent_does_not_leak_into_the_next_paragraph() {
        let mut a = Paragraph { runs: vec![run("日時", CharFormat::default())], ..Default::default() };
        a.left_twips = 1134;
        let b = Paragraph { runs: vec![run("以上", CharFormat::default())], ..Default::default() };
        let doc = Document { blocks: vec![Block::Para(a), Block::Para(b)], ..Default::default() };
        let back = roundtrip(&doc);
        let ps: Vec<&Paragraph> = back.paragraphs().collect();
        assert_eq!(ps[0].left_twips, 1134, "字下げが往復しない");
        assert_eq!(ps[1].left_twips, 0, "次の段落に字下げが残った");
    }

    /// **The numbering definition has the layout's indent and the schema's order.** The mark stands
    /// at the left edge of its level and the text two characters further (a hanging indent of 420
    /// twips, 17.9.23); the children of `w:lvl` come in the schema's order, or Word takes the
    /// file for a broken one
    #[test]
    fn the_numbering_definition_matches_the_layout_and_the_schema_order() {
        let x = crate::write::numbering_xml();
        let lvl0 = x.split("<w:lvl w:ilvl=\"0\">").nth(1).expect("level 0");
        assert!(lvl0.contains(r#"<w:ind w:left="420" w:hanging="420"/>"#), "level 0: mark at the edge, text two characters in");
        let lvl1 = x.split("<w:lvl w:ilvl=\"1\">").nth(1).expect("level 1");
        assert!(lvl1.contains(r#"<w:ind w:left="840" w:hanging="420"/>"#), "level 1 is two characters further");
        let (a, b, c) = (lvl0.find("<w:numFmt").unwrap(), lvl0.find("<w:lvlText").unwrap(), lvl0.find("<w:lvlJc").unwrap());
        assert!(a < b && b < c, "the children of w:lvl are not in the schema's order");
        assert!(!lvl0.contains("<w:suff"), "the tab after the mark is the default");
    }

    /// The items of one list, with a paragraph between them, name one `w:numId` when they are read
    /// back: the layout goes on with the number by it
    #[test]
    fn the_list_id_round_trips() {
        let mut a = Paragraph { runs: vec![run("一", CharFormat::default())], ..Default::default() };
        a.list = typeset::ListKind::Number;
        a.list_id = Some(5);
        let b = Paragraph { runs: vec![run("説明", CharFormat::default())], ..Default::default() };
        let mut c = Paragraph { runs: vec![run("二", CharFormat::default())], ..Default::default() };
        c.list = typeset::ListKind::Number;
        c.list_id = Some(5);
        let doc = Document { blocks: vec![Block::Para(a), Block::Para(b), Block::Para(c)], ..Default::default() };
        let back = roundtrip(&doc);
        let ps: Vec<&Paragraph> = back.paragraphs().collect();
        assert!(ps[0].list_id.is_some(), "an item without a list");
        assert_eq!(ps[0].list_id, ps[2].list_id, "the items of one list");
        assert_eq!(ps[1].list_id, None, "a paragraph that is no item");
    }

    #[test]
    fn bold_italic_and_underline_round_trip() {
        // 書き出すと `<w:b/>` などが並ぶので、読み戻した書式は
        // 「言った」印も立ちます(2026-09-01)
        let f = CharFormat {
            bold: true, italic: true, underline: true,
            explicit: typeset::Explicit { bold: true, italic: true, underline: true, strike: false, color: false, whole: false, asian: false },
            ..Default::default()
        };
        let d = Document { odf_grid_squared: false, odf_pkg: None, list_defs: Default::default(), box_lists: Vec::new(), keep: None, html_keep: None, macro_parts: Vec::new(), hidden_sections: Default::default(), odf_compat: None, odf_source: false, odf_fonts: Vec::new(), outline_num: Vec::new(), odf_draw_defs: Vec::new(), font_east_stated: false, lang_asian: None, lang_default: Default::default(), odf_default: Default::default(), ind_default: Default::default(), align: None, shapes: Vec::new(), no_html_auto_space: false, kern: None, page_start: None, wrap_trail_spaces: false, kinsoku_rules: Default::default(), balance_sbcs: false, font_latin: None, color: None, size_pt: None, theme_colors: Vec::new(), theme_line_pt: Vec::new(), space_after_pt: None, line_spacing: None, note_ids_taken: Vec::new(), template: None, attrs: Vec::new(), styles: Vec::new(), styles_new: Vec::new(),  footnote_fmt: Default::default(), endnote_fmt: Default::default(), footnotes: Vec::new(),
            font: None,
            page: None,
            sect_raw: None, header: Default::default(), footer: Default::default(), page_color: None, watermark: None, ink: Vec::new(), track_author: None, hyphenate: false, compress_punct: false, sect_hf: Default::default(), title_pg: false, first_header: None, first_footer: None, even_odd: false, even_header: None, even_footer: None, protection: None, props: Default::default(), vertical: false, tracked_changes: false, docx_settings: Default::default(),
            blocks: vec![Block::Para(Paragraph { hidden_head: 0, line_drawn_pt: None, odf_empty_face: None, odf_empty_span: None, odf_label: None, odf_after_section: false, src: None, toc: false, list_off: false, style_id: None, raw_adoc: None, list_text: None, list_id: None, list_no_tab: false, list_color: None, list_size_pt: None, list_gap_pt: 0.0, list_font: None, list_bold: false, list_jc: 0.0, outline_num: false, list_fmt: None, no_grid: None, auto_space_de: None, auto_space_dn: None, flags: Default::default(), keep_lines: None, contextual_spacing: None, mark: None, list_level: None, indent_explicit: false, tabs_explicit: false, tab_clears: Vec::new(), frame_pr: None, cnf_style: None, border_explicit: false, auto_before: None, auto_after: None, before_explicit: false, after_explicit: false, nested: None, sdt_open: Vec::new(), sdt_close: 0, ind_chars: None, space_before_pt: 0.0, space_after_pt: 0.0,  align: Align::Left, style: Default::default(), comments: Vec::new(), bookmarks: Vec::new(), fields: Vec::new(), rev: Default::default(), dropcap: false, dropcap_odf: None, anchor_offs: Default::default(), anchors: Vec::new(), sect: None,
                    images: Vec::new(), page_break_before: false, column_break_before: false, keep_next: None, widow_control: None,
                    list: Default::default(), indent: 0, left_twips: 0, right_twips: 0, first_line_twips: 0, first_line_chars: None, align_explicit: false, tab_stops: Vec::new(), line_spacing: 1.0, line_explicit: false, line_pt: None, shade: None, boxed: false, border: Default::default(), images_new: Vec::new(), picture_swaps: Vec::new(), runs: vec![run("見出し", f.clone())] })], text_boxes: Default::default(), box_reader: Default::default() };
        let back = roundtrip(&d);
        assert_eq!(back.paragraphs().next().unwrap().runs[0].fmt, f, "書式が消えた");
    }

    #[test]
    fn strikethrough_and_font_color_round_trip() {
        let f = CharFormat {
            strike: true, color: Some("FF0000".into()),
            explicit: typeset::Explicit { strike: true, color: true, ..Default::default() },
            ..Default::default()
        };
        let d = Document { odf_grid_squared: false, odf_pkg: None, list_defs: Default::default(), box_lists: Vec::new(), keep: None, html_keep: None, macro_parts: Vec::new(), hidden_sections: Default::default(), odf_compat: None, odf_source: false, odf_fonts: Vec::new(), outline_num: Vec::new(), odf_draw_defs: Vec::new(), font_east_stated: false, lang_asian: None, lang_default: Default::default(), odf_default: Default::default(), ind_default: Default::default(), align: None, shapes: Vec::new(), no_html_auto_space: false, kern: None, page_start: None, wrap_trail_spaces: false, kinsoku_rules: Default::default(), balance_sbcs: false, font_latin: None, color: None, size_pt: None, theme_colors: Vec::new(), theme_line_pt: Vec::new(), space_after_pt: None, line_spacing: None, note_ids_taken: Vec::new(), template: None, attrs: Vec::new(), styles: Vec::new(), styles_new: Vec::new(),  footnote_fmt: Default::default(), endnote_fmt: Default::default(), footnotes: Vec::new(),
            font: None,
            page: None,
            sect_raw: None, header: Default::default(), footer: Default::default(), page_color: None, watermark: None, ink: Vec::new(), track_author: None, hyphenate: false, compress_punct: false, sect_hf: Default::default(), title_pg: false, first_header: None, first_footer: None, even_odd: false, even_header: None, even_footer: None, protection: None, props: Default::default(), vertical: false, tracked_changes: false, docx_settings: Default::default(),
            blocks: vec![Block::Para(Paragraph { hidden_head: 0, line_drawn_pt: None, odf_empty_face: None, odf_empty_span: None, odf_label: None, odf_after_section: false, src: None, toc: false, list_off: false, style_id: None, raw_adoc: None, list_text: None, list_id: None, list_no_tab: false, list_color: None, list_size_pt: None, list_gap_pt: 0.0, list_font: None, list_bold: false, list_jc: 0.0, outline_num: false, list_fmt: None, no_grid: None, auto_space_de: None, auto_space_dn: None, flags: Default::default(), keep_lines: None, contextual_spacing: None, mark: None, list_level: None, indent_explicit: false, tabs_explicit: false, tab_clears: Vec::new(), frame_pr: None, cnf_style: None, border_explicit: false, auto_before: None, auto_after: None, before_explicit: false, after_explicit: false, nested: None, sdt_open: Vec::new(), sdt_close: 0, ind_chars: None, space_before_pt: 0.0, space_after_pt: 0.0,  align: Align::Left, style: Default::default(), comments: Vec::new(), bookmarks: Vec::new(), fields: Vec::new(), rev: Default::default(), dropcap: false, dropcap_odf: None, anchor_offs: Default::default(), anchors: Vec::new(), sect: None,
                    images: Vec::new(), page_break_before: false, column_break_before: false, keep_next: None, widow_control: None,
                    list: Default::default(), indent: 0, left_twips: 0, right_twips: 0, first_line_twips: 0, first_line_chars: None, align_explicit: false, tab_stops: Vec::new(), line_spacing: 1.0, line_explicit: false, line_pt: None, shade: None, boxed: false, border: Default::default(), images_new: Vec::new(), picture_swaps: Vec::new(), runs: vec![run("赤", f.clone())] })], text_boxes: Default::default(), box_reader: Default::default() };
        assert_eq!(roundtrip(&d).paragraphs().next().unwrap().runs[0].fmt, f);
    }

    #[test]
    fn centering_round_trips() {
        for a in [Align::Center, Align::Right, Align::Justify, Align::Left] {
            let d = Document { odf_grid_squared: false, odf_pkg: None, list_defs: Default::default(), box_lists: Vec::new(), keep: None, html_keep: None, macro_parts: Vec::new(), hidden_sections: Default::default(), odf_compat: None, odf_source: false, odf_fonts: Vec::new(), outline_num: Vec::new(), odf_draw_defs: Vec::new(), font_east_stated: false, lang_asian: None, lang_default: Default::default(), odf_default: Default::default(), ind_default: Default::default(), align: None, shapes: Vec::new(), no_html_auto_space: false, kern: None, page_start: None, wrap_trail_spaces: false, kinsoku_rules: Default::default(), balance_sbcs: false, font_latin: None, color: None, size_pt: None, theme_colors: Vec::new(), theme_line_pt: Vec::new(), space_after_pt: None, line_spacing: None, note_ids_taken: Vec::new(), template: None, attrs: Vec::new(), styles: Vec::new(), styles_new: Vec::new(),  footnote_fmt: Default::default(), endnote_fmt: Default::default(), footnotes: Vec::new(),
                font: None,
                page: None,
                sect_raw: None, header: Default::default(), footer: Default::default(), page_color: None, watermark: None, ink: Vec::new(), track_author: None, hyphenate: false, compress_punct: false, sect_hf: Default::default(), title_pg: false, first_header: None, first_footer: None, even_odd: false, even_header: None, even_footer: None, protection: None, props: Default::default(), vertical: false, tracked_changes: false, docx_settings: Default::default(),
                blocks: vec![Block::Para(Paragraph { hidden_head: 0, line_drawn_pt: None, odf_empty_face: None, odf_empty_span: None, odf_label: None, odf_after_section: false, src: None, toc: false, list_off: false, style_id: None, raw_adoc: None, list_text: None, list_id: None, list_no_tab: false, list_color: None, list_size_pt: None, list_gap_pt: 0.0, list_font: None, list_bold: false, list_jc: 0.0, outline_num: false, list_fmt: None, no_grid: None, auto_space_de: None, auto_space_dn: None, flags: Default::default(), keep_lines: None, contextual_spacing: None, mark: None, list_level: None, indent_explicit: false, tabs_explicit: false, tab_clears: Vec::new(), frame_pr: None, cnf_style: None, border_explicit: false, auto_before: None, auto_after: None, before_explicit: false, after_explicit: false, nested: None, sdt_open: Vec::new(), sdt_close: 0, ind_chars: None, line_pt: None, line_explicit: false, first_line_chars: None, align_explicit: false, tab_stops: Vec::new(), space_before_pt: 0.0, space_after_pt: 0.0,  style: Default::default(), comments: Vec::new(), bookmarks: Vec::new(), fields: Vec::new(), rev: Default::default(), dropcap: false, dropcap_odf: None, anchor_offs: Default::default(), sect: None,
                    align: a,
                    anchors: Vec::new(),
                    images: Vec::new(),
                    page_break_before: false, column_break_before: false, keep_next: None, widow_control: None,
                    list: Default::default(),
                    indent: 0,
                    left_twips: 0, right_twips: 0, first_line_twips: 0,
                    line_spacing: 1.0,
                    shade: None, boxed: false, border: Default::default(), images_new: Vec::new(), picture_swaps: Vec::new(), runs: vec![run("表題", CharFormat::default())],
                })], text_boxes: Default::default(), box_reader: Default::default() };
            assert_eq!(roundtrip(&d).paragraphs().next().unwrap().align, a, "{a:?} が消えた");
        }
    }

    #[test]
    fn an_explicitly_cleared_bold_stays_off() {
        // <w:b w:val="0"/> は「太字ではない」。有無だけで見ると間違える
        let xml = r#"<w:document xmlns:w="x"><w:body><w:p><w:r><w:rPr>
            <w:b w:val="0"/><w:i/></w:rPr><w:t>本文</w:t></w:r></w:p></w:body></w:document>"#;
        let doc = crate::parse_document_xml(xml).0;
        let f = &doc.paragraphs().next().unwrap().runs[0].fmt;
        assert!(!f.bold, "w:val=0 の太字を太字にした");
        assert!(f.italic, "斜体を落とした");
    }

    #[test]
    fn formats_do_not_mix_between_paragraphs() {
        // 前の段落の太字が次に漏れないこと
        let xml = r#"<w:document xmlns:w="x"><w:body>
            <w:p><w:pPr><w:jc w:val="center"/></w:pPr>
                <w:r><w:rPr><w:b/></w:rPr><w:t>表題</w:t></w:r></w:p>
            <w:p><w:r><w:t>本文</w:t></w:r></w:p>
        </w:body></w:document>"#;
        let doc = crate::parse_document_xml(xml).0;
        let ps: Vec<_> = doc.paragraphs().collect();
        assert!(ps[0].runs[0].fmt.bold);
        assert_eq!(ps[0].align, Align::Center);
        assert!(!ps[1].runs[0].fmt.bold, "太字が次の段落へ漏れた");
        assert_eq!(ps[1].align, Align::Left, "揃えが次の段落へ漏れた");
    }
}

#[cfg(test)]
mod para_tests {
    use typeset::{Align, Block, Document, ListKind, Paragraph, Run};

    fn para(list: ListKind, indent: u8, spacing: f32) -> Paragraph {
        Paragraph { hidden_head: 0, line_drawn_pt: None, odf_empty_face: None, odf_empty_span: None, odf_label: None, odf_after_section: false, src: None, toc: false, list_off: false, style_id: None, raw_adoc: None, list_text: None, list_id: None, list_no_tab: false, list_color: None, list_size_pt: None, list_gap_pt: 0.0, list_font: None, list_bold: false, list_jc: 0.0, outline_num: false, list_fmt: None, no_grid: None, auto_space_de: None, auto_space_dn: None, flags: Default::default(), keep_lines: None, contextual_spacing: None, mark: None, list_level: None, indent_explicit: false, tabs_explicit: false, tab_clears: Vec::new(), frame_pr: None, cnf_style: None, border_explicit: false, auto_before: None, auto_after: None, before_explicit: false, after_explicit: false, nested: None, sdt_open: Vec::new(), sdt_close: 0, ind_chars: None, line_pt: None, line_explicit: false, first_line_chars: None, align_explicit: false, tab_stops: Vec::new(), space_before_pt: 0.0, space_after_pt: 0.0,  style: Default::default(), comments: Vec::new(), bookmarks: Vec::new(), fields: Vec::new(), rev: Default::default(), dropcap: false, dropcap_odf: None, anchor_offs: Default::default(), sect: None,
            align: Align::Left,
            anchors: Vec::new(),
                    images: Vec::new(),
            page_break_before: false, column_break_before: false, keep_next: None, widow_control: None,
            list,
            indent,
            left_twips: 0, right_twips: 0, first_line_twips: 0,
            line_spacing: spacing,
            shade: None, boxed: false, border: Default::default(), images_new: Vec::new(), picture_swaps: Vec::new(),
            runs: vec![Run {
                text: "項目".into(), size_pt: Some(10.5), font: None, fmt: Default::default(),
            }],
        }
    }

    fn roundtrip(p: Paragraph) -> Paragraph {
        let d = Document { odf_grid_squared: false, odf_pkg: None, list_defs: Default::default(), box_lists: Vec::new(), keep: None, html_keep: None, macro_parts: Vec::new(), hidden_sections: Default::default(), odf_compat: None, odf_source: false, odf_fonts: Vec::new(), outline_num: Vec::new(), odf_draw_defs: Vec::new(), font_east_stated: false, lang_asian: None, lang_default: Default::default(), odf_default: Default::default(), ind_default: Default::default(), align: None, no_html_auto_space: false, kern: None, page_start: None, wrap_trail_spaces: false, kinsoku_rules: Default::default(), balance_sbcs: false, font_latin: None, color: None, size_pt: None, theme_colors: Vec::new(), theme_line_pt: Vec::new(), space_after_pt: None, line_spacing: None, note_ids_taken: Vec::new(), template: None, attrs: Vec::new(), styles: Vec::new(), styles_new: Vec::new(),  footnote_fmt: Default::default(), endnote_fmt: Default::default(), font: None, page: None, sect_raw: None, footnotes: Vec::new(), header: Default::default(), footer: Default::default(), page_color: None, watermark: None, ink: Vec::new(), shapes: Vec::new(), track_author: None, hyphenate: false, compress_punct: false, sect_hf: Default::default(), title_pg: false, first_header: None, first_footer: None, even_odd: false, even_header: None, even_footer: None, protection: None, props: Default::default(), vertical: false, tracked_changes: false, docx_settings: Default::default(), blocks: vec![Block::Para(p)], text_boxes: Default::default(), box_reader: Default::default() };
        let mut buf = Vec::new();
        crate::write(&d, std::io::Cursor::new(&mut buf)).unwrap();
        crate::read(std::io::Cursor::new(&buf)).unwrap().0.paragraphs().next().unwrap().clone()
    }

/// **段落の前後の空きが往復で消えない**(2026-08-15)。
    ///
    /// 前は `w:spacing` の `w:line` だけを読み書きしていたので、Word の文書を
    /// 開いて保存すると `w:before` / `w:after` が黙って消えていた。
    /// 帳票の余白は書いた人が決めた物なので、勝手に詰めてはいけない。
    #[test]
    fn paragraph_spacing_round_trips() {
        let mut p = Paragraph { hidden_head: 0, line_drawn_pt: None, odf_empty_face: None, odf_empty_span: None, odf_label: None, odf_after_section: false, src: None, toc: false, list_off: false, style_id: None, raw_adoc: None, list_text: None, list_id: None, list_no_tab: false, list_color: None, list_size_pt: None, list_gap_pt: 0.0, list_font: None, list_bold: false, list_jc: 0.0, outline_num: false, list_fmt: None, no_grid: None, auto_space_de: None, auto_space_dn: None, flags: Default::default(), keep_lines: None, contextual_spacing: None, mark: None, list_level: None, indent_explicit: false, tabs_explicit: false, tab_clears: Vec::new(), frame_pr: None, cnf_style: None, border_explicit: false, auto_before: None, auto_after: None, before_explicit: false, after_explicit: false, nested: None, sdt_open: Vec::new(), sdt_close: 0, ind_chars: None, space_before_pt: 12.0, space_after_pt: 6.0,
            align: Default::default(), style: Default::default(), comments: Vec::new(),
            bookmarks: Vec::new(), fields: Vec::new(), rev: Default::default(), anchors: Vec::new(), sect: None, images: Vec::new(),
            page_break_before: false, column_break_before: false, keep_next: None, widow_control: None, list: ListKind::None, indent: 0, left_twips: 0, right_twips: 0, first_line_twips: 0, first_line_chars: None, align_explicit: false, tab_stops: Vec::new(),
            line_spacing: 1.0, line_explicit: false, line_pt: None, shade: None, boxed: false, border: Default::default(), dropcap: false, dropcap_odf: None, anchor_offs: Default::default(),
            images_new: Vec::new(), picture_swaps: Vec::new(),
            runs: vec![Run { text: "間の空いた段落".into(), size_pt: Some(10.5),
                             font: None, fmt: Default::default() }] };
        p.line_spacing = 1.0;
        let q = roundtrip(p);
        assert_eq!(q.space_before_pt, 12.0, "保存で前の空きが消えた");
        assert_eq!(q.space_after_pt, 6.0, "保存で後の空きが消えた");
    }

    /// 空きが無い段落には `w:spacing` を書かない(要らない印を増やさない)
    #[test]
    fn a_paragraph_without_spacing_stays_plain() {
        let p = Paragraph { hidden_head: 0, line_drawn_pt: None, odf_empty_face: None, odf_empty_span: None, odf_label: None, odf_after_section: false, src: None, toc: false, list_off: false, style_id: None, raw_adoc: None, list_text: None, list_id: None, list_no_tab: false, list_color: None, list_size_pt: None, list_gap_pt: 0.0, list_font: None, list_bold: false, list_jc: 0.0, outline_num: false, list_fmt: None, no_grid: None, auto_space_de: None, auto_space_dn: None, flags: Default::default(), keep_lines: None, contextual_spacing: None, mark: None, list_level: None, indent_explicit: false, tabs_explicit: false, tab_clears: Vec::new(), frame_pr: None, cnf_style: None, border_explicit: false, auto_before: None, auto_after: None, before_explicit: false, after_explicit: false, nested: None, sdt_open: Vec::new(), sdt_close: 0, ind_chars: None, space_before_pt: 0.0, space_after_pt: 0.0,
            align: Default::default(), style: Default::default(), comments: Vec::new(),
            bookmarks: Vec::new(), fields: Vec::new(), rev: Default::default(), anchors: Vec::new(), sect: None, images: Vec::new(),
            page_break_before: false, column_break_before: false, keep_next: None, widow_control: None, list: ListKind::None, indent: 0, left_twips: 0, right_twips: 0, first_line_twips: 0, first_line_chars: None, align_explicit: false, tab_stops: Vec::new(),
            line_spacing: 1.0, line_explicit: false, line_pt: None, shade: None, boxed: false, border: Default::default(), dropcap: false, dropcap_odf: None, anchor_offs: Default::default(),
            images_new: Vec::new(), picture_swaps: Vec::new(),
            runs: vec![Run { text: "素の段落".into(), size_pt: Some(10.5),
                             font: None, fmt: Default::default() }] };
        let q = roundtrip(p);
        assert_eq!(q.space_before_pt, 0.0);
        assert_eq!(q.space_after_pt, 0.0);
    }

    #[test]
    fn bullet_lists_round_trip() {
        assert_eq!(roundtrip(para(ListKind::Bullet, 0, 1.0)).list, ListKind::Bullet);
        assert_eq!(roundtrip(para(ListKind::Number, 0, 1.0)).list, ListKind::Number);
        assert_eq!(roundtrip(para(ListKind::None, 0, 1.0)).list, ListKind::None);
    }

    #[test]
    fn the_first_line_indent_round_trips() {
        // 2026-08-13 に実測で踏んだ穴: 段落を触ると w:ind の firstLine が
        // 黙って落ちていた(左と寄せは残るのに)。twip の生値で往復すること
        for fl in [420i32, 210, -300] {
            let mut p = para(ListKind::None, 0, 1.0);
            p.first_line_twips = fl;
            assert_eq!(roundtrip(p).first_line_twips, fl, "firstLine {fl} が消えた");
        }
        // 左インデントと同居しても両方残る
        let mut p = para(ListKind::None, 2, 1.0);
        p.first_line_twips = 420;
        let r = roundtrip(p);
        assert_eq!((r.indent, r.first_line_twips), (2, 420), "同居で片方が消えた");
    }

    #[test]
    fn indent_round_trips() {
        for n in [1u8, 3, 8] {
            assert_eq!(roundtrip(para(ListKind::None, n, 1.0)).indent, n, "{n}段が消えた");
        }
    }

    /// **左インデントは twip のまま往復する。**
    ///
    /// 段数(`indent`)は全角2文字きざみなので、1文字(210 twip)が2文字に、
    /// 3文字(630)が4文字になっていました。内閣府の告知書で 123 か所ずれて
    /// いたのを 2026-08-30 に見つけました。開いて保存するだけで字下げが
    /// 動くので、往復でも見ます。
    #[test]
    fn the_left_indent_keeps_its_exact_twips() {
        for tw in [210i32, 220, 426, 440, 630, 840] {
            let mut p = para(ListKind::None, 0, 1.0);
            p.left_twips = tw;
            assert_eq!(roundtrip(p).left_twips, tw, "w:left {tw} が動いた");
        }
    }

    /// **他所のソフトのテキストボックスを読む。**
    ///
    /// 2026-08-30、内閣府の告知書で見つけました。窓口の欄が3つとも紙に
    /// 出ていませんでした。保存では原文のまま残るので、往復の試験では
    /// 気づけません。中の字は5行あり、**前は最初の1行しか読んで**
    /// いませんでした。
    /// A position given as a share of the page (`wp14:pctPosVOffset`,
    /// [MS-ODRAWXML]) is read as that share, inside `mc:Choice`, as Word's
    /// engagement card places its fold line at half the page's height
    #[test]
    fn a_position_share_of_the_page_is_read() {
        let a = concat!(
            r#"<w:drawing><wp:anchor distT="0" distB="0" distL="0" distR="0" simplePos="0" relativeHeight="1" behindDoc="0" locked="1" layoutInCell="1" allowOverlap="1">"#,
            r#"<wp:simplePos x="0" y="0"/><wp:positionH relativeFrom="page"><wp:align>left</wp:align></wp:positionH>"#,
            r#"<mc:AlternateContent><mc:Choice Requires="wp14"><wp:positionV relativeFrom="page">"#,
            r#"<wp14:pctPosVOffset>50000</wp14:pctPosVOffset></wp:positionV></mc:Choice>"#,
            r#"<mc:Fallback><wp:positionV relativeFrom="page"><wp:posOffset>5346065</wp:posOffset></wp:positionV></mc:Fallback></mc:AlternateContent>"#,
            r#"<wp:extent cx="7772400" cy="0"/><wp:wrapNone/><wp:docPr id="9" name="fold"/>"#,
            r#"<wps:wsp><wps:spPr><a:prstGeom prst="line"><a:avLst/></a:prstGeom></wps:spPr></wps:wsp></wp:anchor></w:drawing>"#,
        );
        let f = crate::foreign_shape(a).expect("shape not read");
        assert_eq!(f.y_pct, Some(0.5));
        assert_eq!((f.x_pct, f.v_from.as_str()), (None, "page"));
    }

    #[test]
    fn a_word_text_box_is_read_with_all_its_lines() {
        let a = concat!(
            r#"<w:drawing><wp:anchor><wp:positionH relativeFrom="column">"#,
            r#"<wp:posOffset>1893600</wp:posOffset></wp:positionH>"#,
            r#"<wp:positionV relativeFrom="paragraph">"#,
            r#"<wp:posOffset>18000</wp:posOffset></wp:positionV>"#,
            r#"<wp:extent cx="2088000" cy="1044000"/>"#,
            r#"<wp:docPr id="7" name="テキスト ボックス 7"/>"#,
            r#"<wps:wsp><wps:spPr><a:prstGeom prst="rect"><a:avLst/></a:prstGeom>"#,
            r#"</wps:spPr><wps:txbx><w:txbxContent>"#,
            r#"<w:p><w:r><w:t>＜相談窓口＞</w:t></w:r></w:p>"#,
            r#"<w:p><w:r><w:t>住所</w:t></w:r><w:r><w:t>と電話</w:t></w:r></w:p>"#,
            r#"<w:p><w:r><w:t>電子メール</w:t></w:r></w:p>"#,
            r#"</w:txbxContent></wps:txbx></wps:wsp></wp:anchor></w:drawing>"#,
        );
        let f = crate::foreign_shape(a).expect("他所の図形が読めない");
        assert_eq!((f.w_mm.round(), f.h_mm.round()), (58.0, 29.0), "大きさが違う");
        assert_eq!((f.h_from.as_str(), f.v_from.as_str()), ("column", "paragraph"));
        assert!((f.x_mm - 52.6).abs() < 0.1, "横のずれ {}", f.x_mm);
        assert!((f.y_mm - 0.5).abs() < 0.1, "縦のずれ {}", f.y_mm);
        assert_eq!(f.look.kind, "rect");
        assert_eq!(
            f.look.text.as_deref(),
            Some("＜相談窓口＞\n住所と電話\n電子メール"),
            "行が落ちている(前は最初の1行だけでした)"
        );
        // **箱の内側の余白**(`wps:bodyPr` の lIns など。EMU)。2026-09-09
        let ai = a.replace("</wps:txbx></wps:wsp>", r#"</wps:txbx><wps:bodyPr lIns="288000" tIns="0" rIns="36000" bIns="45720"/></wps:wsp>"#);
        let fi = crate::foreign_shape(&ai).expect("他所の図形が読めない");
        let (l, r, t, b) = fi.look.text_fmt.ins_mm;
        assert!((l - 8.0).abs() < 0.01 && (r - 1.0).abs() < 0.01 && t.abs() < 0.01 && (b - 1.27).abs() < 0.01, "余白が読めていない: {:?}", fi.look.text_fmt.ins_mm);
        // **0% は百分率で決めていない印**(2026-09-09)。Word は相対指定の無い
        // 図形にも `pctWidth 0` を書く。0 を大きさにすると幅 0 の箱になる
        let a0 = a.replace(
            "</wp:anchor>",
            r#"<wp14:sizeRelH relativeFrom="page"><wp14:pctWidth>0</wp14:pctWidth></wp14:sizeRelH><wp14:sizeRelV relativeFrom="page"><wp14:pctHeight>0</wp14:pctHeight></wp14:sizeRelV></wp:anchor>"#,
        );
        let f0 = crate::foreign_shape(&a0).expect("他所の図形が読めない");
        assert!(f0.w_pct.is_none() && f0.h_pct.is_none(), "0% を大きさにした: {:?}", f0.w_pct);
        let a9 = a0.replace("<wp14:pctWidth>0<", "<wp14:pctWidth>92000<");
        let f9 = crate::foreign_shape(&a9).expect("他所の図形が読めない");
        assert_eq!(f9.w_pct.as_ref().map(|(_, v)| (v * 100.0).round()), Some(92.0));
    }

    /// bodyPr/@anchor (ECMA-376 21.1.2.1.1; values of 20.1.10.60) sets where the text sits
    /// vertically in a text box: t is the default, ctr and b are read
    #[test]
    fn a_text_box_reads_its_vertical_anchor() {
        let box_ = |body: &str| {
            format!(
                concat!(
                    r#"<w:drawing><wp:anchor><wp:positionH relativeFrom="column"><wp:posOffset>0</wp:posOffset></wp:positionH>"#,
                    r#"<wp:positionV relativeFrom="paragraph"><wp:posOffset>0</wp:posOffset></wp:positionV>"#,
                    r#"<wp:extent cx="2088000" cy="1044000"/><wp:docPr id="7" name="x"/>"#,
                    r#"<wps:wsp><wps:spPr><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></wps:spPr>"#,
                    r#"<wps:txbx><w:txbxContent><w:p><w:r><w:t>A</w:t></w:r></w:p></w:txbxContent></wps:txbx>{}"#,
                    r#"</wps:wsp></wp:anchor></w:drawing>"#
                ),
                body
            )
        };
        let anchor = |body: &str| crate::foreign_shape(&box_(body)).unwrap().look.text_fmt.anchor;
        assert_eq!(anchor("<wps:bodyPr/>"), book::TextAnchor::Top);
        assert_eq!(anchor(r#"<wps:bodyPr anchor="t"/>"#), book::TextAnchor::Top);
        assert_eq!(anchor(r#"<wps:bodyPr lIns="0" anchor="ctr"/>"#), book::TextAnchor::Middle);
        assert_eq!(anchor(r#"<wps:bodyPr anchor="b" anchorCtr="1"/>"#), book::TextAnchor::Bottom);
    }

    /// A preset colour name (`a:prstClr`, ECMA-376 20.1.2.3.22) is a colour of a line
    #[test]
    fn a_preset_colour_is_read() {
        let c = crate::theme::dml_colour(r#"<a:solidFill><a:prstClr val="black"/></a:solidFill>"#, &[]);
        assert_eq!(c.as_deref().map(str::to_uppercase).as_deref(), Some("000000"));
    }

    /// bodyPr/@vert="eaVert" (ECMA-376 20.1.10.83) sets the upright flag, not the turned one
    #[test]
    fn a_text_box_reads_vert_ea_vert_as_upright() {
        let box_ = |body: &str| {
            format!(
                concat!(
                    r#"<w:drawing><wp:anchor><wp:positionH relativeFrom="column"><wp:posOffset>0</wp:posOffset></wp:positionH>"#,
                    r#"<wp:positionV relativeFrom="paragraph"><wp:posOffset>0</wp:posOffset></wp:positionV>"#,
                    r#"<wp:extent cx="2088000" cy="1044000"/><wp:docPr id="7" name="x"/>"#,
                    r#"<wps:wsp><wps:spPr><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></wps:spPr>"#,
                    r#"<wps:txbx><w:txbxContent><w:p><w:r><w:t>A</w:t></w:r></w:p></w:txbxContent></wps:txbx>{}"#,
                    r#"</wps:wsp></wp:anchor></w:drawing>"#
                ),
                body
            )
        };
        let fmt = |body: &str| crate::foreign_shape(&box_(body)).unwrap().look.text_fmt;
        assert!(fmt(r#"<wps:bodyPr vert="eaVert"/>"#).upright);
        assert!(!fmt(r#"<wps:bodyPr vert="eaVert"/>"#).vertical);
        assert!(!fmt(r#"<wps:bodyPr/>"#).upright);
        assert!(!fmt(r#"<wps:bodyPr vert="horz"/>"#).upright);
    }

    /// **段落の罫線は、引く辺ごとに読む。**
    ///
    /// 記入欄の下線はこれです。前は「囲みが付いている」という札1つで、
    /// 4辺の区別が無く、紙にも出していませんでした
    /// (2026-09-01 発注者「このラインはなんでできていますか」)。
    #[test]
    fn a_paragraph_border_keeps_which_side_it_draws() {
        let read_it = |bdr: &str| {
            let xml = format!(
                concat!(
                    r#"<w:document xmlns:w="x"><w:body><w:p><w:pPr>{}</w:pPr>"#,
                    r#"<w:r><w:t>記入欄</w:t></w:r></w:p></w:body></w:document>"#,
                ),
                bdr
            );
            let (d, _) = crate::parse_document_xml(&xml);
            let p = d.paragraphs().next().expect("段落が無い").clone();
            (p.boxed, p.border)
        };
        let (boxed, b) = read_it("");
        assert!(!boxed && !b.present(), "無い罫線を読んだ");
        let (boxed, b) = read_it(concat!(
            r#"<w:pBdr><w:bottom w:val="single" w:sz="4" w:space="1"/>"#,
            r#"<w:between w:val="single" w:sz="4" w:space="1"/></w:pBdr>"#,
        ));
        assert!(boxed, "囲みの札が立たない");
        assert_eq!(
            (b.top, b.bottom, b.left, b.right, b.between),
            (false, true, false, false, true),
            "引く辺が違う"
        );
        // `w:val="none"` は「引かない」— 囲みの札も立たない
        let (boxed, b) = read_it(r#"<w:pBdr><w:bottom w:val="none" w:sz="0"/></w:pBdr>"#);
        assert!(!b.bottom, "引かない指定を引くと読んだ");
        assert!(!boxed, "引く辺が無いのに囲みの札が立った");
        // **空の `<w:pBdr></w:pBdr>` は囲みではない**(ONLYOFFICE が全部の
        // 段落に書く。2026-09-08 に発注者の文書で全段落が枠に入った)
        let (boxed, b) = read_it("<w:pBdr></w:pBdr>");
        assert!(!boxed && !b.present(), "空の pBdr を囲みと読んだ");
    }

    /// **テキストボックスの書き方も読む。**
    ///
    /// 前は字だけを拾って `w:rPr` と `w:pPr` を捨てていたので、内閣府の
    /// 調査票の担当欄が 9pt の決め打ちで組まれ、行も詰まっていました
    /// (2026-09-01 発注者「テキストボックスのスタイルが読み込んで
    /// 反映していますか」)。
    #[test]
    fn a_text_box_carries_its_size_and_line_height() {
        let box_h = |inner_xml: &str| {
            let a = format!(
                concat!(
                    r#"<w:drawing><wp:anchor><wp:extent cx="2088000" cy="1044000"/>"#,
                    r#"<wps:wsp><wps:spPr><a:prstGeom prst="rect"><a:avLst/></a:prstGeom>"#,
                    r#"</wps:spPr><wps:txbx><w:txbxContent>{}"#,
                    r#"</w:txbxContent></wps:txbx></wps:wsp></wp:anchor></w:drawing>"#,
                ),
                inner_xml
            );
            crate::foreign_shape(&a).expect("他所の図形が読めない").look.text_fmt
        };
        // 何も言わない箱は、大きさも行の高さも None(描く側が既定を当てる)
        let f = box_h(r#"<w:p><w:r><w:t>あ</w:t></w:r></w:p>"#);
        assert_eq!((f.size_pt, f.line_pt), (None, None), "言っていない物を作った");
        // `w:sz` は 1/2 pt、`w:spacing w:line` の exact は twip の高さ
        let f = box_h(concat!(
            r#"<w:p><w:pPr><w:spacing w:line="283" w:lineRule="exact"/></w:pPr>"#,
            r#"<w:r><w:rPr><w:sz w:val="22"/></w:rPr><w:t>あ</w:t></w:r></w:p>"#,
        ));
        assert_eq!(f.size_pt, Some(11.0), "字の大きさを読んでいない");
        assert_eq!(f.line_pt, Some(14.15), "行の高さを読んでいない");
        // `auto` は倍率なので、高さとしては読まない
        let f = box_h(concat!(
            r#"<w:p><w:pPr><w:spacing w:line="360" w:lineRule="auto"/></w:pPr>"#,
            r#"<w:r><w:t>あ</w:t></w:r></w:p>"#,
        ));
        assert_eq!(f.line_pt, None, "倍率を高さとして読んだ");
    }

    /// **うちが書いた図形は、こちらの道では読まない。**
    /// `extract_shapes` が名前とページ番号ごと読むので、二重になります
    #[test]
    fn our_own_shapes_are_not_read_as_foreign() {
        let sp = typeset::DocShape {
            page: 1, x_mm: 20.0, y_mm: 30.0, w_mm: 40.0, h_mm: 25.0,
            look: book::SheetShape { kind: "rect".into(), ..Default::default() },
            z: 0, boxed: None };
        let a = crate::shape_anchor_run(&sp, 9000);
        assert!(crate::foreign_shape(&a).is_none(), "うちの図形を他所の物と読んだ");
    }

    /// **表の罫線は書いてあるとおりに引く。**
    ///
    /// 2026-08-30、内閣府の様式(document_4.docx)で見つけました。読み手が
    /// `w:tblBorders` も `w:tcBorders` も読まず、必ず四方に引いていたので、
    /// 下線だけの記入欄が枠だらけになっていました。
    ///
    /// **docx の既定は「引かない」**です。表もスタイルも何も言っていない表に、
    /// Word は罫線を引きません。四方に引くのは AsciiDoc の表の決めです。
    #[test]
    fn table_borders_are_read_as_written() {
        // 下と横内線だけの様式(記入欄によくある形)
        let xml = r#"<w:document xmlns:w="x"><w:body><w:tbl><w:tblPr><w:tblBorders>
            <w:bottom w:val="single" w:sz="4"/><w:insideH w:val="single" w:sz="4"/>
            </w:tblBorders></w:tblPr>
            <w:tr><w:tc><w:tcPr><w:tcBorders><w:bottom w:val="nil"/></w:tcBorders></w:tcPr>
            <w:p><w:r><w:t>名前</w:t></w:r></w:p></w:tc>
            <w:tc><w:p><w:r><w:t>値</w:t></w:r></w:p></w:tc></w:tr>
            </w:tbl></w:body></w:document>"#;
        let (doc, _) = crate::parse_document_xml(xml);
        let typeset::Block::Table(t) = &doc.blocks[0] else { panic!("表でない") };
        let b = t.borders;
        assert!(b.bottom && b.inside_h, "書いてある辺が落ちた");
        assert!(!b.top && !b.left && !b.right && !b.inside_v,
                "書いていない辺まで引いている: {b:?}");
        assert_eq!(t.rows[0][0].borders.bottom, Some(false), "セルの nil を読んでいない");
        assert_eq!(t.rows[0][1].borders.bottom, None, "言っていないセルが指定を持った");
    }

    /// **何も言っていない表には引かない**(docx の既定)
    #[test]
    fn a_table_that_says_nothing_gets_no_borders() {
        let xml = r#"<w:document xmlns:w="x"><w:body><w:tbl>
            <w:tr><w:tc><w:p><w:r><w:t>あ</w:t></w:r></w:p></w:tc></w:tr>
            </w:tbl></w:body></w:document>"#;
        let (doc, _) = crate::parse_document_xml(xml);
        let typeset::Block::Table(t) = &doc.blocks[0] else { panic!("表でない") };
        assert_eq!(t.borders, typeset::TableBorders::none_of(), "四方に引いている");
        assert!(t.style_borders_unset, "スタイルから補う印が付いていない");
    }

    /// **文字数での指定も読む。** 日本語の Word がよく使う書き方で、
    /// `w:leftChars="100"` は全角1文字(210 twip)です。Word は twip と
    /// 両方あるときこちらを優先します(2026-08-30)


    #[test]
    fn line_spacing_round_trips() {
        for s in [1.5f32, 2.0] {
            let got = roundtrip(para(ListKind::None, 0, s)).spacing();
            assert!((got - s).abs() < 0.01, "{s} 倍が {got} になった");
        }
    }

    #[test]
    fn a_default_paragraph_gets_no_extra_spec() {
        let d = Document { odf_grid_squared: false, odf_pkg: None, list_defs: Default::default(), box_lists: Vec::new(), keep: None, html_keep: None, macro_parts: Vec::new(), hidden_sections: Default::default(), odf_compat: None, odf_source: false, odf_fonts: Vec::new(), outline_num: Vec::new(), odf_draw_defs: Vec::new(), font_east_stated: false, lang_asian: None, lang_default: Default::default(), odf_default: Default::default(), ind_default: Default::default(), align: None, no_html_auto_space: false, kern: None, page_start: None, wrap_trail_spaces: false, kinsoku_rules: Default::default(), balance_sbcs: false, font_latin: None, color: None, size_pt: None, theme_colors: Vec::new(), theme_line_pt: Vec::new(), space_after_pt: None, line_spacing: None, note_ids_taken: Vec::new(), template: None, attrs: Vec::new(), styles: Vec::new(), styles_new: Vec::new(),  footnote_fmt: Default::default(), endnote_fmt: Default::default(), font: None, page: None, sect_raw: None, footnotes: Vec::new(), header: Default::default(), footer: Default::default(), page_color: None, watermark: None, ink: Vec::new(), shapes: Vec::new(), track_author: None, hyphenate: false, compress_punct: false, sect_hf: Default::default(), title_pg: false, first_header: None, first_footer: None, even_odd: false, even_header: None, even_footer: None, protection: None, props: Default::default(), vertical: false, tracked_changes: false, docx_settings: Default::default(), blocks: vec![Block::Para(para(ListKind::None, 0, 1.0))], text_boxes: Default::default(), box_reader: Default::default() };
        let mut buf = Vec::new();
        crate::write(&d, std::io::Cursor::new(&mut buf)).unwrap();
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(&buf)).unwrap();
        let mut s = String::new();
        use std::io::Read;
        z.by_name("word/document.xml").unwrap().read_to_string(&mut s).unwrap();
        // **行の高さだけは書きます**(2026-08-29)。書かないと開いた側が
        // 自分の既定を当て、同じ文書が別の頁数に折れます。それ以外は
        // 足しません — 頼まれていない飾りを書かないための試験です
        assert!(s.contains("w:lineRule=\"atLeast\""), "行の高さを書いていない");
        for unwanted in ["w:jc", "w:ind", "w:numPr", "w:pStyle", "w:before", "w:after"] {
            assert!(!s.contains(unwanted), "頼まれていない {unwanted} を書いた");
        }
    }

    #[test]
    fn zero_line_spacing_does_not_break() {
        // 0 や負が入っても本文が消えない
        let p = para(ListKind::None, 0, 0.0);
        assert_eq!(p.spacing(), 1.0);
        let p = para(ListKind::None, 0, -3.0);
        assert_eq!(p.spacing(), 1.0);
    }

    #[test]
    fn the_bullet_mark_is_rendered() {
        assert_eq!(para(ListKind::Bullet, 0, 1.0).marker(0).as_deref(), Some("・"));
        assert_eq!(para(ListKind::Number, 0, 1.0).marker(0).as_deref(), Some("1. "));
        assert_eq!(para(ListKind::Number, 0, 1.0).marker(4).as_deref(), Some("5. "));
        assert_eq!(para(ListKind::None, 0, 1.0).marker(0), None);
    }
}

#[cfg(test)]
mod break_round {
    use typeset::{Block, Document, Paragraph, Run};

    #[test]
    fn the_page_break_spec_round_trips() {
        let mut para = Paragraph::default();
        para.page_break_before = true;
        para.runs.push(Run {
            text: "二頁目".into(), size_pt: Some(10.5), font: None, fmt: Default::default() });
        let d = Document { odf_grid_squared: false, odf_pkg: None, list_defs: Default::default(), box_lists: Vec::new(), keep: None, html_keep: None, macro_parts: Vec::new(), hidden_sections: Default::default(), odf_compat: None, odf_source: false, odf_fonts: Vec::new(), outline_num: Vec::new(), odf_draw_defs: Vec::new(), font_east_stated: false, lang_asian: None, lang_default: Default::default(), odf_default: Default::default(), ind_default: Default::default(), align: None, no_html_auto_space: false, kern: None, page_start: None, wrap_trail_spaces: false, kinsoku_rules: Default::default(), balance_sbcs: false, font_latin: None, color: None, size_pt: None, theme_colors: Vec::new(), theme_line_pt: Vec::new(), space_after_pt: None, line_spacing: None, note_ids_taken: Vec::new(), template: None, attrs: Vec::new(), styles: Vec::new(), styles_new: Vec::new(),  footnote_fmt: Default::default(), endnote_fmt: Default::default(), font: None, page: None, sect_raw: None, footnotes: Vec::new(), header: Default::default(), footer: Default::default(), page_color: None, watermark: None, ink: Vec::new(), shapes: Vec::new(), track_author: None, hyphenate: false, compress_punct: false, sect_hf: Default::default(), title_pg: false, first_header: None, first_footer: None, even_odd: false, even_header: None, even_footer: None, protection: None, props: Default::default(), vertical: false, tracked_changes: false, docx_settings: Default::default(), blocks: vec![Block::Para(para)], text_boxes: Default::default(), box_reader: Default::default() };
        let mut buf = Vec::new();
        crate::write(&d, std::io::Cursor::new(&mut buf)).unwrap();
        let back = crate::read(std::io::Cursor::new(&buf)).unwrap().0;
        assert!(back.paragraphs().next().unwrap().page_break_before, "改ページが消えた");
    }
}

#[cfg(test)]
mod size_round {
    // 本家 python-docx が作る形(run に w:sz が無い)の再現。
    // 2026-08-13 まで、開いて保存するだけで w:sz val="21"(10.5pt)が
    // 書き込まれていた — 原本に無かった指定が増える穴
    #[test]
    fn an_unset_size_round_trips_unset() {
        let xml = r#"<w:document xmlns:w="x"><w:body>
            <w:p><w:r><w:t>大きさを指定していない字</w:t></w:r></w:p>
        </w:body></w:document>"#;
        let doc = crate::parse_document_xml(xml).0;
        assert_eq!(doc.paragraphs().next().unwrap().runs[0].size_pt, None,
            "読みで数が湧いた");
        let out = crate::write_document_xml(&doc);
        assert!(!out.contains("<w:sz "),
            "無指定の run に w:sz が書き込まれた(焼き付きの再発): {out}");
    }

    #[test]
    fn a_previous_runs_spec_does_not_bleed_into_the_next() {
        // 指定は run ごと。前の run の 14pt を引きずると、無指定の run が
        // 「14pt 指定」に化けて保存される(焼き付きと同じ形の穴)
        let xml = r#"<w:document xmlns:w="x"><w:body>
            <w:p><w:r><w:rPr><w:sz w:val="28"/></w:rPr><w:t>大きい</w:t></w:r><w:r><w:t>ふつう</w:t></w:r></w:p>
        </w:body></w:document>"#;
        let doc = crate::parse_document_xml(xml).0;
        let runs = &doc.paragraphs().next().unwrap().runs;
        assert_eq!(runs[0].size_pt, Some(14.0));
        assert_eq!(runs[1].size_pt, None, "前の run の指定が染みた");
    }
}

#[cfg(test)]
mod gridcol_round {
    #[test]
    fn column_widths_round_trip() {
        // 読んだ幅を捨てると、保存で表の形が変わる
        let xml = r#"<w:document xmlns:w="x"><w:body><w:tbl>
            <w:tblGrid><w:gridCol w:w="2268"/><w:gridCol w:w="4536"/></w:tblGrid>
            <w:tr><w:tc><w:p><w:r><w:t>a</w:t></w:r></w:p></w:tc>
                  <w:tc><w:p><w:r><w:t>b</w:t></w:r></w:p></w:tc></w:tr>
        </w:tbl></w:body></w:document>"#;
        let doc = crate::parse_document_xml(xml).0;
        let t = doc.tables().next().expect("表が無い");
        assert_eq!(t.col_mm.len(), 2, "gridCol を読めていない");
        // 2268 twip = 40mm
        assert!((t.col_mm[0] - 40.0).abs() < 0.1, "{}", t.col_mm[0]);
        assert!((t.col_mm[1] - 80.0).abs() < 0.1);

        let mut buf = Vec::new();
        crate::write(&doc, std::io::Cursor::new(&mut buf)).unwrap();
        let back = crate::read(std::io::Cursor::new(&buf)).unwrap().0;
        let bt = back.tables().next().unwrap();
        assert!((bt.col_mm[0] - 40.0).abs() < 0.2, "列幅が保存で変わった");
    }
}

#[cfg(test)]
mod row_height_tests {
    use std::io::{Cursor, Write};

    /// 行の高さの指定を持つ docx を作る(1 行目は固定、2 行目は下限)
    fn docx_with_rows() -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let o: zip::write::FileOptions<'_, ()> = Default::default();
        let mut put = |n: &str, d: &[u8]| {
            zip.start_file(n, o).unwrap();
            zip.write_all(d).unwrap();
        };
        put("[Content_Types].xml", br#"<Types xmlns="ct"><Default Extension="xml" ContentType="application/xml"/></Types>"#);
        put("_rels/.rels", br#"<Relationships xmlns="r"/>"#);
        put(
            "word/document.xml",
            br#"<w:document xmlns:w="x"><w:body><w:tbl>
<w:tr><w:trPr><w:trHeight w:hRule="exact" w:val="86"/></w:trPr><w:tc><w:p><w:r><w:t>a</w:t></w:r></w:p></w:tc></w:tr>
<w:tr><w:trPr><w:trHeight w:val="720"/></w:trPr><w:tc><w:p><w:r><w:t>b</w:t></w:r></w:p></w:tc></w:tr>
</w:tbl></w:body></w:document>"#,
        );
        put("word/styles.xml", br#"<w:styles xmlns:w="x"/>"#);
        zip.finish().unwrap().into_inner()
    }

    /// **固定の行は開いて保存しても固定のまま**(`w:trHeight w:hRule`、
    /// ECMA-376 17.4.80)。
    ///
    /// 書き手はいつも `atLeast` と書いていました。Word の請求書の型紙
    /// 0644da1f を開いて保存しただけで、4.3pt 固定の行が中身なりの
    /// 25.1pt に伸び、本文が 21pt 下がって 1 頁が 2 頁になりました
    /// (2026-09-21 発注者)。
    #[test]
    fn an_exact_row_height_survives_saving() {
        let src = docx_with_rows();
        let (doc, _) = crate::read(Cursor::new(&src)).unwrap();
        let t = doc.tables().next().expect("表が読めない");
        assert_eq!(t.row_exact, vec![true, false], "hRule が読めていない");
        let mut out = Vec::new();
        crate::write(&doc, Cursor::new(&mut out)).unwrap();
        let (back, _) = crate::read(Cursor::new(&out)).unwrap();
        let t2 = back.tables().next().expect("表が消えた");
        assert_eq!(t2.row_exact, vec![true, false], "固定の行が下限に化けた");
        assert_eq!(
            t2.row_mm.iter().map(|m| (m * 1440.0 / 25.4).round() as i32).collect::<Vec<_>>(),
            vec![86, 720],
            "行の高さが変わった"
        );
    }
}

mod preserve_tests {
    use typeset::Document;
    use std::io::{Cursor, Read, Write};

    /// スタイルと画像もどきの部品を持つ docx を作る
    fn docx_with_parts() -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let o: zip::write::FileOptions<'_, ()> = Default::default();
        let mut put = |n: &str, d: &[u8]| {
            zip.start_file(n, o).unwrap();
            zip.write_all(d).unwrap();
        };
        put("[Content_Types].xml", br#"<Types xmlns="ct"><Default Extension="xml" ContentType="application/xml"/></Types>"#);
        put("_rels/.rels", br#"<Relationships xmlns="r"/>"#);
        put("word/document.xml",
            br#"<w:document xmlns:w="x"><w:body><w:p><w:r><w:t>Logo included</w:t></w:r></w:p></w:body></w:document>"#);
        put("word/styles.xml", br#"<w:styles xmlns:w="x"/>"#);
        put("word/media/logo.png", b"\x89PNG-fake-bytes");
        zip.finish().unwrap().into_inner()
    }

    #[test]
    fn open_and_save_keeps_the_parts() {
        // 「保存したらロゴが消えた」を防ぐ
        let src = docx_with_parts();
        let (doc, _) = crate::read(Cursor::new(&src)).unwrap();
        let mut out = Vec::new();
        crate::write_with(&doc, Some(Cursor::new(&src)), Cursor::new(&mut out)).unwrap();
        let mut z = zip::ZipArchive::new(Cursor::new(&out)).unwrap();
        let names: Vec<String> = (0..z.len()).map(|i| z.by_index(i).unwrap().name().into()).collect();
        assert!(names.iter().any(|n| n == "word/media/logo.png"), "画像の実体が消えた: {names:?}");
        assert!(names.iter().any(|n| n == "word/styles.xml"), "スタイルが消えた: {names:?}");
        // 画像の中身も同じ
        let mut buf = Vec::new();
        z.by_name("word/media/logo.png").unwrap().read_to_end(&mut buf).unwrap();
        assert_eq!(buf, b"\x89PNG-fake-bytes");
        // 本文はこちらが書いたもの
        let mut s = String::new();
        z.by_name("word/document.xml").unwrap().read_to_string(&mut s).unwrap();
        assert!(s.contains("Logo included"), "本文が消えた");
    }

    #[test]
    fn the_body_is_not_written_twice() {
        let src = docx_with_parts();
        let (doc, _) = crate::read(Cursor::new(&src)).unwrap();
        let mut out = Vec::new();
        crate::write_with(&doc, Some(Cursor::new(&src)), Cursor::new(&mut out)).unwrap();
        let z = zip::ZipArchive::new(Cursor::new(&out)).unwrap();
        let n = (0..z.len())
            .filter(|i| {
                let mut z2 = zip::ZipArchive::new(Cursor::new(&out)).unwrap();
                z2.by_index(*i).map(|f| f.name() == "word/document.xml").unwrap_or(false)
            })
            .count();
        assert_eq!(n, 1, "document.xml が {n} 個ある");
    }

    #[test]
    fn with_no_original_a_minimal_form_is_written() {
        let doc = Document::plain("新規");
        let mut out = Vec::new();
        crate::write_with(&doc, None::<Cursor<Vec<u8>>>, Cursor::new(&mut out)).unwrap();
        assert_eq!(crate::read(Cursor::new(&out)).unwrap().0.body_text(), "新規");
    }
}

#[cfg(test)]
mod anchor_tests {
    #[test]
    fn the_images_source_comes_back_on_save() {
        // 理解はしないが、捨てない
        let xml = r#"<w:document xmlns:w="x"><w:body><w:p>
            <w:r><w:t>図は</w:t></w:r>
            <w:r><w:drawing><wp:inline><a:blip r:embed="rId5"/></wp:inline></w:drawing></w:r>
            <w:r><w:t>のとおり</w:t></w:r>
        </w:p></w:body></w:document>"#;
        let (doc, rep) = crate::parse_document_xml(xml);
        assert!(rep.unsupported.iter().any(|(n, _)| n.contains("画像")), "報告が無い");
        let p = doc.paragraphs().next().unwrap();
        assert_eq!(p.anchors.len(), 1, "原文を控えていない");
        assert!(p.anchors[0].contains("rId5"), "{}", p.anchors[0]);

        let out = crate::write_document_xml(&doc);
        assert!(out.contains("r:embed=\"rId5\""), "保存で画像の参照が消えた");
        assert!(out.contains("のとおり"), "本文が消えた");
    }

    #[test]
    fn text_inside_a_shape_does_not_leak_into_the_body() {
        // a:t の「飾り文字」が本文へ混ざっていた(t を接頭辞に関係なく拾っていた)
        let xml = r#"<w:document xmlns:w="x"><w:body><w:p>
            <w:r><w:t>本文</w:t></w:r>
            <w:r><w:drawing><a:t>飾り文字</a:t></w:drawing></w:r>
        </w:p></w:body></w:document>"#;
        let (doc, _) = crate::parse_document_xml(xml);
        assert_eq!(doc.body_text(), "本文", "図形の中の文字が本文へ漏れた: {:?}", doc.body_text());
    }

    // 数式(OMML)。**型紙は手で組む** — 自分の書き手で書いた文書で往復を
    // 確かめると、読めていない所は行きも帰りも同じように読めないので差が出ない。
    // 下の形はどちらも実物(pandoc / LibreOffice Writer)から写した
    #[test]
    fn equations_come_back_verbatim_on_save() {
        // pandoc の形: xmlns:m は root にあり、m:oMath は裸で来る
        let xml = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"><w:body><w:p>
            <w:r><w:t>式は</w:t></w:r>
            <m:oMath><m:sSup><m:e><m:r><m:t>a</m:t></m:r></m:e><m:sup><m:r><m:t>2</m:t></m:r></m:sup></m:sSup></m:oMath>
            <w:r><w:t>のとおり</w:t></w:r>
        </w:p></w:body></w:document>"#;
        let (doc, rep) = crate::parse_document_xml(xml);
        let p = doc.paragraphs().next().unwrap();
        assert_eq!(p.anchors.len(), 1, "数式の原文を控えていない");
        assert!(p.anchors[0].contains("<m:sSup>"), "{}", p.anchors[0]);
        // **中の字を本文へ混ぜない。** 混ぜると保存で数式ではなく平文になる
        // (`local()` が接頭辞を落とすので m:t が w:t の枝に落ちていた)
        assert_eq!(doc.body_text(), "式はのとおり",
            "数式の中の字が本文へ漏れた: {:?}", doc.body_text());
        assert!(rep.unsupported.iter().any(|(n, _)| n.contains("数式")), "報告が無い");

        let out = crate::write_document_xml(&doc);
        assert!(out.contains("<m:sSup>"), "保存で数式が消えた");
        assert!(out.contains("のとおり"), "本文が消えた");

        // 二度目の往復でも増えも減りもしない(控えを控え直さない)
        let (doc2, _) = crate::parse_document_xml(&out);
        let p2 = doc2.paragraphs().next().unwrap();
        assert_eq!(p2.anchors.len(), 1, "二度目で数式の控えが増減した");
        assert_eq!(doc2.body_text(), "式はのとおり", "二度目で本文が変わった");
    }

    #[test]
    fn an_equation_declaring_its_own_namespace_is_not_declared_twice() {
        // LibreOffice Writer の形: root に xmlns:m は**無く**、m:oMath が
        // 自分で宣言している。ここへ重ねて足すと属性が二重になり、
        // Word が開けない XML になる
        let xml = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p>
            <m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"><m:r><w:rPr><w:rFonts w:ascii="Cambria Math"/></w:rPr><m:t>x</m:t></m:r></m:oMath>
        </w:p></w:body></w:document>"#;
        let (doc, _) = crate::parse_document_xml(xml);
        let p = doc.paragraphs().next().unwrap();
        assert_eq!(p.anchors.len(), 1, "数式の原文を控えていない");
        assert_eq!(p.anchors[0].matches("xmlns:m=").count(), 1,
            "名前空間の宣言が二重になった: {}", p.anchors[0]);
        assert_eq!(doc.body_text(), "", "数式の中の字が本文へ漏れた: {:?}", doc.body_text());
        assert!(crate::write_document_xml(&doc).contains("Cambria Math"),
            "保存で数式が消えた");
    }

    #[test]
    fn an_equation_with_xml_space_is_kept() {
        // **実物で踏んだ穴。** `xml:` は XML の定めで最初から結びついていて、
        // どこにも宣言が無いのが正しい。それを「解決できない接頭辞」と数えて
        // いたので、LibreOffice Writer の数式(`<m:t xml:space="preserve">`)が
        // 4つとも丸ごと落ちていた。手で書いた文書では出ない形
        let xml = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p>
            <m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"><m:r><w:rPr><w:rFonts w:ascii="Cambria Math"/></w:rPr><m:t xml:space="preserve">a </m:t></m:r></m:oMath>
        </w:p></w:body></w:document>"#;
        let (doc, rep) = crate::parse_document_xml(xml);
        let p = doc.paragraphs().next().unwrap();
        assert_eq!(p.anchors.len(), 1, "xml:space で数式が落ちた: {:?}", rep.unsupported);
        // xml: を宣言し直してはいけない(それも壊れた XML になる)
        assert!(!p.anchors[0].contains("xmlns:xml="),
            "xml: を宣言してしまった: {}", p.anchors[0]);
        assert!(crate::write_document_xml(&doc).contains("xml:space"), "保存で数式が消えた");
    }

    #[test]
    fn equations_inside_table_cells_are_carried_over() {
        // 段落は本文にも**表のセルの中にも**ある。控えの受け渡しが本文の
        // 段落でしか働かないと、表の中の数式だけ静かに落ちる
        // (向こう(genoffice)の試験を読んでいて気付いた筋。2026-08-10)
        let xml = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"><w:body>
            <w:tbl><w:tr><w:tc><w:p>
                <w:r><w:t>面積</w:t></w:r>
                <m:oMath><m:r><m:t>πr2</m:t></m:r></m:oMath>
            </w:p></w:tc></w:tr></w:tbl>
        </w:body></w:document>"#;
        let (doc, _) = crate::parse_document_xml(xml);
        let t: Vec<&typeset::Table> = doc.tables().collect();
        let cell_para = &t[0].rows[0][0].paragraphs[0];
        assert_eq!(cell_para.anchors.len(), 1,
            "表のセルの中で数式を控えていない: {:?}", cell_para.anchors);
        let out = crate::write_document_xml(&doc);
        assert!(out.contains("πr2"), "保存で表の中の数式が消えた: {out}");
        assert_eq!(out.matches("<m:oMath").count(), 1, "数式が二重に出た: {out}");
    }

    #[test]
    fn two_equations_in_one_paragraph_both_survive() {
        // 向こうの試験にこの形がある(multiple oMath fragments in one paragraph)
        let xml = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"><w:body><w:p>
            <m:oMath><m:r><m:t>甲</m:t></m:r></m:oMath>
            <m:oMath><m:r><m:t>乙</m:t></m:r></m:oMath>
        </w:p></w:body></w:document>"#;
        let (doc, _) = crate::parse_document_xml(xml);
        let p = doc.paragraphs().next().unwrap();
        assert_eq!(p.anchors.len(), 2, "二つ目を落とした: {:?}", p.anchors);
        let out = crate::write_document_xml(&doc);
        assert_eq!(out.matches("<m:oMath").count(), 2, "数式の数が合わない: {out}");
        // 数式どうしの前後は入れ替わらない(段落の頭へ寄るのは全体として)
        assert!(out.find('甲') < out.find('乙'), "数式どうしの順が入れ替わった: {out}");
    }

    #[test]
    fn equations_inside_a_header_are_carried_over() {
        // ヘッダー・フッターは同じ読み手を別の root で通す。
        // 控えの受け渡しがそこでも働くか
        let xml = r#"<w:hdr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"><w:p>
            <m:oMath><m:r><m:t>丙</m:t></m:r></m:oMath>
        </w:p></w:hdr>"#;
        let (doc, _) = crate::parse_document_xml(xml);
        let p = doc.paragraphs().next().unwrap();
        assert_eq!(p.anchors.len(), 1, "ヘッダーで数式を控えていない: {:?}", p.anchors);
    }

    #[test]
    fn a_standalone_equation_is_not_stored_twice() {
        // m:oMathPara(独立した数式)の中には m:oMath が入っている。
        // 外側を丸ごと控えるので、中の oMath を別に控えてはいけない
        let xml = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"><w:body><w:p>
            <m:oMathPara><m:oMathParaPr><m:jc m:val="center"/></m:oMathParaPr><m:oMath><m:r><m:t>y</m:t></m:r></m:oMath></m:oMathPara>
        </w:p></w:body></w:document>"#;
        let (doc, _) = crate::parse_document_xml(xml);
        let p = doc.paragraphs().next().unwrap();
        assert_eq!(p.anchors.len(), 1, "控えの数が合わない: {:?}", p.anchors);
        let out = crate::write_document_xml(&doc);
        assert_eq!(out.matches("<m:oMath>").count(), 1, "数式が二重に出た: {out}");
        assert_eq!(out.matches("<m:oMathPara ").count(), 1, "独立の外側の要素が消えたか二重: {out}");
        // 書き手の root は xmlns:m を宣言しないので、控えが自分で持つ必要がある
        assert!(!out.contains("<w:document") || out.matches("xmlns:m=").count() == 1,
            "名前空間の宣言が足りないか二重: {out}");
    }

    #[test]
    fn an_equation_with_an_unknown_prefix_is_dropped_and_reported() {
        // 壊れた XML を書くより、落として帳簿に出す方がまし(画像と同じ作法)
        let xml = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"><w:body><w:p>
            <m:oMath><zz:mystery zz:val="1"/></m:oMath>
        </w:p></w:body></w:document>"#;
        let (doc, rep) = crate::parse_document_xml(xml);
        assert!(doc.paragraphs().next().unwrap().anchors.is_empty(), "壊れた控えを作った");
        assert!(rep.unsupported.iter().any(|(n, _)| n.contains("数式") && n.contains("失われる")),
            "落としたのに報告していない: {:?}", rep.unsupported);
    }

    #[test]
    fn typing_one_character_does_not_lose_the_image() {
        let xml = r#"<w:document xmlns:w="x"><w:body><w:p>
            <w:r><w:t>図</w:t></w:r>
            <w:r><w:drawing><a:blip r:embed="rId7"/></w:drawing></w:r>
        </w:p></w:body></w:document>"#;
        let (mut doc, _) = crate::parse_document_xml(xml);
        doc.set_body_text("図を直した");
        let out = crate::write_document_xml(&doc);
        assert!(out.contains("rId7"), "編集しただけで画像が消えた");
    }

    #[test]
    fn typing_one_character_does_not_lose_the_equation() {
        // 画像と同じ約束を数式にも。`officework.doc` から本文を書き換える
        // 人が居るので、**編集は控えを巻き添えにしない**
        let xml = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"><w:body><w:p>
            <w:r><w:t>式</w:t></w:r>
            <m:oMath><m:r><m:t>E=mc2</m:t></m:r></m:oMath>
        </w:p></w:body></w:document>"#;
        let (mut doc, _) = crate::parse_document_xml(xml);
        doc.set_body_text("式を直した");
        let out = crate::write_document_xml(&doc);
        assert!(out.contains("E=mc2"), "編集しただけで数式が消えた: {out}");
        // 段落を割っても、控えは前半に残って消えも増えもしない
        let (mut doc2, _) = crate::parse_document_xml(xml);
        doc2.set_body_text("上\n下");
        let out2 = crate::write_document_xml(&doc2);
        assert_eq!(out2.matches("<m:oMath").count(), 1,
            "段落を割ったら数式が消えたか二重になった: {out2}");
    }
}

#[cfg(test)]
mod vertalign_tests {
    use typeset::{Align, Block, CharFormat, Document, Paragraph, Run};

    fn doc_with(fmt: CharFormat) -> Document {
        Document { odf_grid_squared: false, odf_pkg: None, list_defs: Default::default(), box_lists: Vec::new(), keep: None, html_keep: None, macro_parts: Vec::new(), hidden_sections: Default::default(), odf_compat: None, odf_source: false, odf_fonts: Vec::new(), outline_num: Vec::new(), odf_draw_defs: Vec::new(), font_east_stated: false, lang_asian: None, lang_default: Default::default(), odf_default: Default::default(), ind_default: Default::default(), align: None, shapes: Vec::new(), no_html_auto_space: false, kern: None, page_start: None, wrap_trail_spaces: false, kinsoku_rules: Default::default(), balance_sbcs: false, font_latin: None, color: None, size_pt: None, theme_colors: Vec::new(), theme_line_pt: Vec::new(), space_after_pt: None, line_spacing: None, note_ids_taken: Vec::new(), template: None, attrs: Vec::new(), styles: Vec::new(), styles_new: Vec::new(),  footnote_fmt: Default::default(), endnote_fmt: Default::default(), footnotes: Vec::new(),
            font: None,
            page: None,
            sect_raw: None, header: Default::default(), footer: Default::default(), page_color: None, watermark: None, ink: Vec::new(), track_author: None, hyphenate: false, compress_punct: false, sect_hf: Default::default(), title_pg: false, first_header: None, first_footer: None, even_odd: false, even_header: None, even_footer: None, protection: None, props: Default::default(), vertical: false, tracked_changes: false, docx_settings: Default::default(),
            blocks: vec![Block::Para(Paragraph { style: Default::default(), comments: Vec::new(), bookmarks: Vec::new(), fields: Vec::new(), rev: Default::default(), dropcap: false, dropcap_odf: None, anchor_offs: Default::default(), sect: None,
                align: Align::Left,
                runs: vec![Run { text: "x2".into(), size_pt: Some(10.5), font: None, fmt }],
                ..Default::default()
            })], text_boxes: Default::default(), box_reader: Default::default() }
    }

    #[test]
    fn superscript_and_highlight_round_trip() {
        let f = CharFormat {
            superscript: true,
            highlight: Some("yellow".into()),
            ..Default::default()
        };
        let mut buf = Vec::new();
        crate::write(&doc_with(f.clone()), std::io::Cursor::new(&mut buf)).unwrap();
        let (back, _) = crate::read(std::io::Cursor::new(&buf)).unwrap();
        let got = &back.paragraphs().next().unwrap().runs[0].fmt;
        assert!(got.superscript, "上付きが消えた");
        assert_eq!(got.highlight.as_deref(), Some("yellow"), "蛍光ペンが消えた");
    }

    /// A highlight colour that is none of the 16 names of ST_HighlightColor (17.18.40) goes into the
    /// run's own shading (17.3.2.32) and no `w:highlight` with a colour the schema refuses is written
    #[test]
    fn a_highlight_outside_the_sixteen_names_is_written_as_shading() {
        let f = CharFormat { highlight: Some("FFAA00".into()), ..Default::default() };
        let mut buf = Vec::new();
        crate::write(&doc_with(f), std::io::Cursor::new(&mut buf)).unwrap();
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(&buf)).unwrap();
        let mut xml = String::new();
        std::io::Read::read_to_string(&mut z.by_name("word/document.xml").unwrap(), &mut xml).unwrap();
        assert!(!xml.contains("w:highlight"), "{xml}");
        assert!(xml.contains(r#"<w:shd w:val="clear" w:color="auto" w:fill="FFAA00"/>"#), "{xml}");
    }

    #[test]
    fn subscript_round_trips_too() {
        let f = CharFormat { subscript: true, ..Default::default() };
        let mut buf = Vec::new();
        crate::write(&doc_with(f.clone()), std::io::Cursor::new(&mut buf)).unwrap();
        let (back, _) = crate::read(std::io::Cursor::new(&buf)).unwrap();
        assert!(back.paragraphs().next().unwrap().runs[0].fmt.subscript);
    }
}

#[cfg(test)]
mod sect_tests {

    use crate::{parse_document_xml, write_document_xml};

    /// 途中で用紙の向きが変わる文書。**実物(LibreOffice Writer)の形**から写した
    fn two_sections() -> String {
        r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>
<w:p><w:r><w:t>縦の節の一つ目</w:t></w:r></w:p>
<w:p><w:pPr><w:sectPr><w:type w:val="nextPage"/><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:left="1134" w:right="1134" w:top="1134" w:bottom="1134"/></w:sectPr></w:pPr><w:r><w:t>縦の節の終わり</w:t></w:r></w:p>
<w:p><w:r><w:t>横の節</w:t></w:r></w:p>
<w:sectPr><w:type w:val="nextPage"/><w:pgSz w:orient="landscape" w:w="16838" w:h="11906"/><w:pgMar w:left="1701" w:right="1701" w:top="850" w:bottom="850"/></w:sectPr>
</w:body></w:document>"#.to_string()
    }

    #[test]
    fn a_mid_document_section_break_survives_saving() {
        // **前はここで消えていた。** 2つ目の sectPr が1つ目を上書きし、
        // 模型が節を1つしか持てなかったので、保存で区切りごと失われた
        let (doc, rep) = parse_document_xml(&two_sections());
        let ps: Vec<_> = doc.paragraphs().collect();
        assert!(ps[1].sect.is_some(), "途中の節を段落が持っていない");
        assert!(ps[0].sect.is_none() && ps[2].sect.is_none(),
            "関係の無い段落に節が付いた");
        assert!(doc.sect_raw.as_deref().is_some_and(|s| s.contains("landscape")),
            "最後の節が読めていない: {:?}", doc.sect_raw);
        assert!(rep.unsupported.iter().any(|(n, _)| n.contains("節の区切り")), "帳簿に出ていない");

        let out = write_document_xml(&doc);
        assert_eq!(out.matches("<w:sectPr").count(), 2, "節の数が変わった: {out}");
        assert!(out.contains(r#"w:w="11906""#), "途中の節の用紙が消えた");
        assert!(out.contains("landscape"), "最後の節の向きが消えた");
    }

    #[test]
    fn an_empty_paragraph_holding_only_a_break_survives() {
        // 区切り用の段落は中身が空なことがある。書き手は「既定のものは
        // 書かない」ので、**pPr を書く条件に節を入れ忘れると黙って消える**
        let xml = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>
<w:p><w:pPr><w:sectPr><w:pgSz w:w="11906" w:h="16838"/></w:sectPr></w:pPr></w:p>
<w:p><w:r><w:t>後ろ</w:t></w:r></w:p>
<w:sectPr><w:pgSz w:w="16838" w:h="11906"/></w:sectPr>
</w:body></w:document>"#;
        let (doc, _) = parse_document_xml(xml);
        let out = write_document_xml(&doc);
        assert_eq!(out.matches("<w:sectPr").count(), 2,
            "中身の無い段落の節が消えた: {out}");
    }

    #[test]
    fn sections_do_not_multiply_over_two_round_trips() {
        let (doc, _) = parse_document_xml(&two_sections());
        let once = write_document_xml(&doc);
        let (doc2, _) = parse_document_xml(&once);
        let twice = write_document_xml(&doc2);
        assert_eq!(twice.matches("<w:sectPr").count(), 2, "二度目で節が増減した: {twice}");
        assert_eq!(doc2.paragraphs().filter(|p| p.sect.is_some()).count(), 1,
            "二度目で途中の節の数が変わった");
    }


    #[test]
    fn reads_the_section_kind() {
        // docx の `w:type` は「その sectPr で終わる節の始め方」です。
        // 途中の区切りが改ページするかは、1つ後の sectPr(ここでは文書末)の
        // `w:type` で決まります。`w:type` が無ければ docx の既定は nextPage です
        let xml = |mid: &str, last: &str| format!(r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>
<w:p><w:pPr><w:sectPr>{mid}<w:pgSz w:w="11906" w:h="16838"/></w:sectPr></w:pPr><w:r><w:t>前</w:t></w:r></w:p>
<w:p><w:r><w:t>後</w:t></w:r></w:p>
<w:sectPr>{last}<w:pgSz w:w="11906" w:h="16838"/></w:sectPr>
</w:body></w:document>"#);
        let read_list = |mid: &str, last: &str| -> typeset::SectionBreak {
            let (d, _) = parse_document_xml(&xml(mid, last));
            let p = d.paragraphs().next().unwrap();
            p.sect.clone().unwrap()
        };
        let cont = r#"<w:type w:val="continuous"/>"#;
        let next = r#"<w:type w:val="nextPage"/>"#;
        assert!(read_list("", cont).continuous, "文書末の continuous を区切りに写せていない");
        assert!(!read_list("", next).continuous, "nextPage を continuous と読んだ");
        assert!(!read_list("", "").continuous, "type 無しの既定が nextPage になっていない");
        // 途中の sectPr の w:type は最初の節の始め方で、区切りには効かない。
        // 前はここを読んでいたので、Word の continuous が1つ前にずれていた
        assert!(!read_list(cont, "").continuous, "最初の節の w:type を区切りに写した");
        assert!(read_list(next, cont).continuous, "文書末の continuous より途中の nextPage を優先した");
        // 原文はどの種類でもそのまま持ち越す
        assert!(read_list(cont, "").raw.contains("continuous"), "原文から種類が落ちた");
    }

    /// Word が書く形の docx。3つの節で、2つ目だけが continuous です
    fn word_three_sections() -> String {
        r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><w:body>
<w:p w:rsidR="00A1"><w:r><w:t>1節</w:t></w:r></w:p>
<w:p w:rsidR="00A2"><w:pPr><w:sectPr w:rsidR="00A2" w:rsidSect="00B1"><w:headerReference w:type="default" r:id="rId8"/><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1985" w:right="1701" w:bottom="1701" w:left="1701" w:header="851" w:footer="992" w:gutter="0"/><w:cols w:space="425"/><w:docGrid w:type="lines" w:linePitch="360"/></w:sectPr></w:pPr></w:p>
<w:p w:rsidR="00A3"><w:r><w:t>2節</w:t></w:r></w:p>
<w:p w:rsidR="00A4"><w:pPr><w:sectPr w:rsidR="00A4" w:rsidSect="00B2"><w:type w:val="continuous"/><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1985" w:right="1701" w:bottom="1701" w:left="1701" w:header="851" w:footer="992" w:gutter="0"/><w:cols w:num="2" w:space="425"/><w:docGrid w:type="lines" w:linePitch="360"/></w:sectPr></w:pPr></w:p>
<w:p w:rsidR="00A5"><w:r><w:t>3節</w:t></w:r></w:p>
<w:sectPr w:rsidR="00A5" w:rsidSect="00B3"><w:type w:val="nextPage"/><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1985" w:right="1701" w:bottom="1701" w:left="1701" w:header="851" w:footer="992" w:gutter="0"/><w:cols w:space="425"/><w:docGrid w:type="lines" w:linePitch="360"/></w:sectPr>
</w:body></w:document>"#.to_string()
    }

    #[test]
    fn a_word_made_continuous_section_lands_on_the_right_break() {
        // Word の docx: 2節目が continuous(段組みを変えるだけの節)。
        // 模型では「1節目の終わりの区切りで改ページしない」になる
        let (doc, _) = parse_document_xml(&word_three_sections());
        let breaks: Vec<bool> = doc.paragraphs()
            .filter_map(|p| p.sect.as_ref().map(|s| s.continuous))
            .collect();
        assert_eq!(breaks, vec![true, false],
            "2節目の continuous が正しい区切りに付いていない");
        assert_eq!(doc.paragraphs().filter_map(|p| p.sect.as_ref()).nth(1).map(|s| s.page.columns),
            Some(2), "2節目の段組みが読めていない");
        // 書き戻しは原文と同じ意味。w:type の場所も数も変わらない
        let out = write_document_xml(&doc);
        assert_eq!(out.matches("<w:sectPr").count(), 3, "節の数が変わった: {out}");
        assert_eq!(out.matches(r#"<w:type w:val="continuous"/>"#).count(), 1,
            "continuous の数が変わった: {out}");
        let sects: Vec<&str> = out.split("<w:sectPr").skip(1).collect();
        assert!(!sects[0].contains("continuous"), "1節目に continuous が付いた");
        assert!(sects[1].contains(r#"<w:type w:val="continuous"/><w:pgSz"#),
            "2節目の continuous が動いた: {}", sects[1]);
        assert!(sects[2].contains(r#"<w:type w:val="nextPage"/>"#), "3節目の nextPage が消えた");
        // 読み直しても同じ
        let (doc2, _) = parse_document_xml(&out);
        let breaks2: Vec<bool> = doc2.paragraphs()
            .filter_map(|p| p.sect.as_ref().map(|s| s.continuous))
            .collect();
        assert_eq!(breaks2, vec![true, false], "読み直すと始め方が変わった");
    }

    #[test]
    fn a_continuous_second_section_round_trips_through_docx() {
        // 模型で「2つ目の節は続き」と作り、docx に書いて読み直す。
        // 書く側は continuous を2つ目の節の sectPr(=文書末)に付け、
        // 読む側はそれを1つ目の区切りに写す
        use typeset::{Block, Document, Paragraph, Run};
        let para = |s: &str| Paragraph {
            line_spacing: 1.0,
            runs: vec![Run { text: s.into(), size_pt: Some(10.5), font: None, fmt: Default::default() }],
            ..Default::default()
        };
        let page = typeset::PageSetup::default();
        let mut first = para("1節");
        first.sect = Some(typeset::SectionBreak {
            raw: crate::sect_xml(&page), page, continuous: true, hf: Default::default(),
        });
        let d = Document {
            blocks: vec![Block::Para(first), Block::Para(para("2節"))],
            page: Some(page),
            sect_raw: Some(crate::sect_xml(&page)),
            ..Default::default()
        };
        let round_trip = |d: &Document| -> Document {
            let mut buf = std::io::Cursor::new(Vec::new());
            crate::write(d, &mut buf).expect("書けない");
            buf.set_position(0);
            crate::read(buf).expect("読めない").0
        };
        let texts = |d: &Document| -> Vec<String> {
            d.paragraphs().map(|p| p.runs.iter().map(|r| r.text.as_str()).collect()).collect()
        };
        let out = write_document_xml(&d);
        let sects: Vec<&str> = out.split("<w:sectPr").skip(1).collect();
        assert_eq!(sects.len(), 2, "節が2つでない: {out}");
        assert!(!sects[0].contains("continuous"), "1節目の sectPr に continuous が付いた: {out}");
        assert!(sects[1].contains(r#"<w:type w:val="continuous"/><w:pgSz"#),
            "2節目の sectPr に continuous が無い: {out}");
        let d2 = round_trip(&d);
        let p0 = d2.paragraphs().next().unwrap();
        assert!(p0.sect.as_ref().is_some_and(|s| s.continuous),
            "読み直すと2節目が続きでなくなる");
        assert_eq!(texts(&d2), vec!["1節", "2節"]);
        // 続きをやめると、書く側は印を外す
        let mut d3 = d2.clone();
        if let Block::Para(p) = &mut d3.blocks[0] {
            p.sect.as_mut().unwrap().continuous = false;
        }
        let out3 = write_document_xml(&d3);
        assert!(!out3.contains("continuous"), "続きをやめても印が残る: {out3}");
        let (d4, _) = parse_document_xml(&out3);
        assert!(d4.paragraphs().next().unwrap().sect.as_ref().is_some_and(|s| !s.continuous));
    }

    #[test]
    fn the_section_start_mark_keeps_the_schema_order() {
        use crate::write::sect_with_start;
        // 置く位置は pgSz の前、headerReference の後
        let raw = r#"<w:sectPr w:rsidR="00A1"><w:headerReference w:type="default" r:id="rId8"/><w:pgSz w:w="11906" w:h="16838"/></w:sectPr>"#;
        let s = sect_with_start(raw, true);
        assert!(s.contains(r#"r:id="rId8"/><w:type w:val="continuous"/><w:pgSz"#), "{s}");
        assert_eq!(sect_with_start(&s, true), s, "続きのまま書き直すと変わる");
        assert_eq!(sect_with_start(&s, false), raw, "印を外すと元に戻らない");
        assert_eq!(sect_with_start(raw, false), raw, "印の無い原文が変わる");
        // 模型に無い種類(oddPage)は、改ページするなら残す
        let odd = r#"<w:sectPr><w:type w:val="oddPage"/><w:pgSz w:w="1" w:h="1"/></w:sectPr>"#;
        assert_eq!(sect_with_start(odd, false), odd, "oddPage が消えた");
        assert!(sect_with_start(odd, true).contains(r#"<w:type w:val="continuous"/><w:pgSz"#));
        // 空の sectPr でも壊れない
        assert_eq!(sect_with_start("<w:sectPr/>", true), r#"<w:sectPr><w:type w:val="continuous"/></w:sectPr>"#);
        assert_eq!(sect_with_start("<w:sectPr></w:sectPr>", true), r#"<w:sectPr><w:type w:val="continuous"/></w:sectPr>"#);
    }

    #[test]
    fn a_single_section_document_is_unchanged() {
        let xml = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>
<w:p><w:r><w:t>body</w:t></w:r></w:p>
<w:sectPr><w:pgSz w:w="11906" w:h="16838"/></w:sectPr>
</w:body></w:document>"#;
        let (doc, rep) = parse_document_xml(xml);
        assert!(doc.paragraphs().all(|p| p.sect.is_none()), "段落に節が付いた");
        assert!(!rep.unsupported.iter().any(|(n, _)| n.contains("節の区切り")),
            "節が1つなのに区切りを報告した: {:?}", rep.unsupported);
        assert_eq!(write_document_xml(&doc).matches("<w:sectPr").count(), 1);
    }
    #[test]
    fn paper_and_margins_read_and_come_back_on_save() {
        // sectPr を捨てると、保存で用紙設定とヘッダーの参照が消える
        let xml = r#"<w:document xmlns:w="x"><w:body>
            <w:p><w:r><w:t>本文</w:t></w:r></w:p>
            <w:sectPr><w:headerReference r:id="rId8"/>
              <w:pgSz w:w="16838" w:h="11906" w:orient="landscape"/>
              <w:pgMar w:top="1134" w:right="851" w:bottom="1134" w:left="851"/>
            </w:sectPr></w:body></w:document>"#;
        let (doc, _) = crate::parse_document_xml(xml);
        let pg = doc.page.expect("用紙を読めていない");
        // 16838 twip = 297mm(A4 横)
        assert!((pg.w_mm - 297.0).abs() < 0.5, "幅: {}", pg.w_mm);
        assert!((pg.h_mm - 210.0).abs() < 0.5, "高さ: {}", pg.h_mm);
        assert!((pg.left_mm - 15.0).abs() < 0.5, "左余白: {}", pg.left_mm);
        assert!((pg.top_mm - 20.0).abs() < 0.5, "上余白: {}", pg.top_mm);

        let out = crate::write_document_xml(&doc);
        assert!(out.contains("headerReference"), "ヘッダーの参照が消えた");
        assert!(out.contains("w:pgSz"), "用紙が消えた");
    }

    #[test]
    fn columns_are_read() {
        let xml = r#"<w:document xmlns:w="x"><w:body><w:p/>
            <w:sectPr><w:pgSz w:w="11906" w:h="16838"/>
              <w:cols w:num="2" w:space="425"/>
            </w:sectPr></w:body></w:document>"#;
        let (doc, _) = crate::parse_document_xml(xml);
        assert_eq!(doc.page.expect("用紙が無い").columns, 2, "段数が読めない");
    }

    #[test]
    fn a_document_without_paper_keeps_the_defaults() {
        let (doc, _) = crate::parse_document_xml(
            r#"<w:document xmlns:w="x"><w:body><w:p/></w:body></w:document>"#);
        assert!(doc.page.is_none());
        assert!(doc.sect_raw.is_none());
    }
}

#[cfg(test)]
mod shade_tests {
    use super::*;
    use typeset::{Block, Document, Paragraph, Run};

    #[test]
    fn paragraph_shading_and_border_round_trip() {
        let mut p = Paragraph { style: Default::default(), comments: Vec::new(), bookmarks: Vec::new(), fields: Vec::new(), rev: Default::default(), dropcap: false, dropcap_odf: None, anchor_offs: Default::default(), sect: None,
            line_spacing: 1.0,
            runs: vec![Run { text: "注意".into(), size_pt: Some(10.5), font: None,
                             fmt: Default::default() }],
            ..Default::default()
        };
        p.shade = Some("FFF2CC".into());
        p.boxed = true;
        let d = Document { odf_grid_squared: false, odf_pkg: None, list_defs: Default::default(), box_lists: Vec::new(), keep: None, html_keep: None, macro_parts: Vec::new(), hidden_sections: Default::default(), odf_compat: None, odf_source: false, odf_fonts: Vec::new(), outline_num: Vec::new(), odf_draw_defs: Vec::new(), font_east_stated: false, lang_asian: None, lang_default: Default::default(), odf_default: Default::default(), ind_default: Default::default(), align: None, no_html_auto_space: false, kern: None, page_start: None, wrap_trail_spaces: false, kinsoku_rules: Default::default(), balance_sbcs: false, font_latin: None, color: None, size_pt: None, theme_colors: Vec::new(), theme_line_pt: Vec::new(), space_after_pt: None, line_spacing: None, note_ids_taken: Vec::new(), template: None, attrs: Vec::new(), styles: Vec::new(), styles_new: Vec::new(),  footnote_fmt: Default::default(), endnote_fmt: Default::default(), font: None, page: None, sect_raw: None, footnotes: Vec::new(), header: Default::default(), footer: Default::default(), page_color: None, watermark: None, ink: Vec::new(), shapes: Vec::new(), track_author: None, hyphenate: false, compress_punct: false, sect_hf: Default::default(), title_pg: false, first_header: None, first_footer: None, even_odd: false, even_header: None, even_footer: None, protection: None, props: Default::default(), vertical: false, tracked_changes: false, docx_settings: Default::default(),
                           blocks: vec![Block::Para(p)], text_boxes: Default::default(), box_reader: Default::default() };
        let mut buf = Cursor::new(Vec::new());
        write(&d, &mut buf).expect("書けない");
        buf.set_position(0);
        let (back, rep) = read(buf).expect("読めない");
        assert!(rep.is_lossless(), "未対応: {:?}", rep.unsupported);
        let p = back.paragraphs().next().unwrap();
        assert_eq!(p.shade.as_deref(), Some("FFF2CC"), "背景色が往復しない");
        assert!(p.boxed, "囲み枠が往復しない");
    }
}

#[cfg(test)]
mod bookmark_model_tests {
    use super::*;
    use typeset::{Block, Document};

    #[test]
    fn bookmark_names_round_trip() {
        let mut d = Document::plain("表紙\n会社の説明\n終わり");
        if let Block::Para(p) = &mut d.blocks[1] {
            p.add_bookmark("会社名");
        }
        let mut buf = Cursor::new(Vec::new());
        write(&d, &mut buf).expect("書けない");
        buf.set_position(0);
        let (back, rep) = read(buf).expect("読めない");
        assert!(rep.is_lossless(), "未対応: {:?}", rep.unsupported);
        let bs: Vec<usize> = back.paragraphs().map(|p| p.bookmark_names().count()).collect();
        assert_eq!(bs, vec![0, 1, 0], "しおりの付き先がずれた");
        assert_eq!(back.paragraphs().nth(1).unwrap().bookmark_names().next(), Some("会社名"));
        // The range is the paragraph, from its head to its end
        assert_eq!(back.bookmark_text("会社名").as_deref(), Some("会社の説明"));
    }
}

#[cfg(test)]
mod ref_field_round_tests {
    use super::*;
    use typeset::{Document, RefField};

    #[test]
    fn cross_references_round_trip() {
        let mut d = Document::plain("仕様は3ページを見る");
        let s0 = "仕様は".len();
        let e0 = "仕様は3ページ".len();
        d.apply_field(s0..e0, Some(RefField { name: "様式".into(), page: true }));
        let mut buf = Cursor::new(Vec::new());
        write(&d, &mut buf).expect("書けない");
        buf.set_position(0);
        let (back, rep) = read(buf).expect("読めない");
        assert!(rep.is_lossless(), "未対応: {:?}", rep.unsupported);
        assert_eq!(back.body_text(), "仕様は3ページを見る", "見えている値が変わった");
        let f: Vec<_> = back.paragraphs().flat_map(|p| p.runs.iter())
            .filter_map(|r| r.fmt.field.clone().map(|f| (f, r.text.clone())))
            .collect();
        assert_eq!(f.len(), 1, "参照が往復しない");
        assert_eq!(f[0].0, RefField { name: "様式".into(), page: true });
        assert_eq!(f[0].1, "3ページ");
        // XML の上では Word のフィールド
        let out = write_document_xml(&d);
        assert!(out.contains("PAGEREF 様式"), "PAGEREF が無い: {out}");
    }

    #[test]
    fn reads_the_complex_field_form_word_writes() {
        let xml = r#"<w:document xmlns:w="x"><w:body><w:p>
            <w:r><w:t>結果は</w:t></w:r>
            <w:r><w:fldChar w:fldCharType="begin"/></w:r>
            <w:r><w:instrText xml:space="preserve"> REF 結論 \h </w:instrText></w:r>
            <w:r><w:fldChar w:fldCharType="separate"/></w:r>
            <w:r><w:t>別紙のとおり</w:t></w:r>
            <w:r><w:fldChar w:fldCharType="end"/></w:r>
            <w:r><w:t>。</w:t></w:r>
        </w:p></w:body></w:document>"#;
        let (doc, _) = parse_document_xml(xml);
        assert_eq!(doc.body_text(), "結果は別紙のとおり。", "見えている値が繋がらない");
        let f: Vec<_> = doc.paragraphs().flat_map(|p| p.runs.iter())
            .filter(|r| r.fmt.field.is_some()).collect();
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].text, "別紙のとおり");
        assert_eq!(f[0].fmt.field.as_ref().unwrap().name, "結論");
    }
}

#[cfg(test)]
mod merge_field_tests {
    use super::*;

    const WORD: &str = r#"<w:document xmlns:w="x"><w:body><w:p>
        <w:r><w:t>氏名:</w:t></w:r>
        <w:r><w:fldChar w:fldCharType="begin"/></w:r>
        <w:r><w:instrText xml:space="preserve"> MERGEFIELD 氏名 \* MERGEFORMAT </w:instrText></w:r>
        <w:r><w:fldChar w:fldCharType="separate"/></w:r>
        <w:r><w:t>«氏名»</w:t></w:r>
        <w:r><w:fldChar w:fldCharType="end"/></w:r>
        <w:r><w:t> 様 </w:t></w:r>
        <w:fldSimple w:instr=" MERGEFIELD &quot;住 所&quot; "><w:r><w:t>«住 所»</w:t></w:r></w:fldSimple>
    </w:p></w:body></w:document>"#;

    fn merges(doc: &typeset::Document) -> Vec<(String, String)> {
        doc.paragraphs()
            .flat_map(|p| p.runs.iter())
            .filter_map(|r| r.fmt.merge.clone().map(|m| (m, r.text.clone())))
            .collect()
    }

    /// **Word's mail merge fields are read as fields** (MERGEFIELD, ECMA-376
    /// 17.16.5.35), in the complex form and the simple one, with the text
    /// they show and the name, quotes and switches taken off
    #[test]
    fn reads_merge_fields() {
        let (doc, rep) = parse_document_xml(WORD);
        assert_eq!(doc.body_text(), "氏名:«氏名» 様 «住 所»");
        assert_eq!(merges(&doc), vec![("氏名".into(), "«氏名»".into()), ("住 所".into(), "«住 所»".into())]);
        assert!(!rep.unsupported.iter().any(|(n, _)| n.contains("MERGEFIELD")), "{:?}", rep.unsupported);
    }

    /// **A template opened and saved keeps its merge fields**
    #[test]
    fn merge_fields_round_trip() {
        let (doc, _) = parse_document_xml(WORD);
        let out = write_document_xml(&doc);
        assert!(out.contains("MERGEFIELD 氏名"), "{out}");
        // The quotes of a name with a space, escaped in the attribute
        assert!(out.contains("MERGEFIELD &quot;住 所&quot;"), "{out}");
        let (back, _) = parse_document_xml(&out);
        assert_eq!(merges(&back), merges(&doc));
    }
}

#[cfg(test)]
mod partial_fmt_tests {
    use super::*;
    use typeset::Document;

    #[test]
    fn partial_formatting_round_trips() {
        // 編集モデルが run 粒度になったので、段落の途中だけの太字が
        // docx に3つの run として入り、開き直しても残る
        let mut d = Document::plain("防火戸の仕様を確認");
        let s0 = "防火戸の".len();
        let e0 = "防火戸の仕様".len();
        d.apply_char_format(s0..e0, |f| f.bold = true);
        d.apply_size(s0..e0, |_| 14.0);
        let mut buf = Cursor::new(Vec::new());
        write(&d, &mut buf).expect("書けない");
        buf.set_position(0);
        let (back, rep) = read(buf).expect("読めない");
        assert!(rep.is_lossless(), "未対応: {:?}", rep.unsupported);
        let runs: Vec<_> = back.paragraphs().next().unwrap().runs.iter()
            .map(|r| (r.text.clone(), r.fmt.bold, r.size_pt))
            .collect();
        assert_eq!(runs, vec![
            // 無指定(None)は**無指定のまま**往復する。以前はここが
            // 10.5 だった — 読み書きの両端が数を焼き込んでいた証拠
            ("防火戸の".into(), false, None),
            ("仕様".into(), true, Some(14.0)),
            ("を確認".into(), false, None),
        ], "部分書式が往復しない");
    }
}

#[cfg(test)]
mod vertical_round_tests {
    use super::*;
    use typeset::Document;

    #[test]
    fn the_vertical_writing_flag_round_trips_and_clears() {
        let mut d = Document::plain("縦の検査");
        d.vertical = true;
        let mut buf = Vec::new();
        write(&d, Cursor::new(&mut buf)).unwrap();
        let (mut back, _) = read(Cursor::new(&buf)).unwrap();
        assert!(back.vertical, "縦書きが往復しない");
        back.vertical = false;
        let mut buf2 = Vec::new();
        write_with(&back, Some(Cursor::new(&buf)), Cursor::new(&mut buf2)).unwrap();
        let (b2, _) = read(Cursor::new(&buf2)).unwrap();
        assert!(!b2.vertical, "横に戻したのに縦のまま");
    }
}

#[cfg(test)]
mod sdt_round_tests {
    use super::*;
    use typeset::{Document, Sdt, SdtKind};

    #[test]
    fn form_fields_round_trip() {
        let mut d = Document::plain("氏名: 山田 太郎");
        d.apply_char_format(8..21, |f| {
            f.sdt = Some(Box::new(Sdt {
                kind: SdtKind::Text,
                alias: "氏名".into(),
                ..Default::default()
            }))
        });
        let mut buf = Vec::new();
        write(&d, Cursor::new(&mut buf)).unwrap();
        let (back, _) = read(Cursor::new(&buf)).unwrap();
        assert_eq!(back.body_text(), "氏名: 山田 太郎", "本文が変わった");
        let p = back.paragraphs().next().unwrap();
        let r = p.runs.iter().find(|r| r.fmt.sdt.is_some()).expect("欄が無い");
        let sd = r.fmt.sdt.as_ref().unwrap();
        assert_eq!(sd.alias, "氏名");
        assert_eq!(sd.kind, SdtKind::Text);
        assert_eq!(r.text, "山田 太郎", "欄の中身が違う: {}", r.text);
    }

    #[test]
    fn a_custom_kind_round_trips_with_its_kind_even_when_named() {
        // うちだけの種類(jo:email)+「名前」ボタンの名は、
        // w:tag「jo:email:連絡先」に合成して両立させる
        let mut d = Document::plain("宛先: 未記入");
        d.apply_char_format(8..17, |f| {
            f.sdt = Some(Box::new(Sdt {
                kind: SdtKind::Email,
                alias: "連絡先".into(),
                tag: "連絡先".into(),
                ..Default::default()
            }))
        });
        let mut buf = Vec::new();
        write(&d, Cursor::new(&mut buf)).unwrap();
        let (back, _) = read(Cursor::new(&buf)).unwrap();
        let p = back.paragraphs().next().unwrap();
        let r = p.runs.iter().find(|r| r.fmt.sdt.is_some()).expect("欄が無い");
        let sd = r.fmt.sdt.as_ref().unwrap();
        assert_eq!(sd.kind, SdtKind::Email, "種類が落ちた(印が消えた?)");
        assert_eq!(sd.tag, "連絡先", "名前が落ちた");
        // 名前の無い独自種類は、昔どおり印だけ(既存の文書を壊さない)
        let mut d2 = Document::plain("宛先: 未記入");
        d2.apply_char_format(8..17, |f| {
            f.sdt = Some(Box::new(Sdt { kind: SdtKind::Email, ..Default::default() }))
        });
        let mut buf2 = Vec::new();
        write(&d2, Cursor::new(&mut buf2)).unwrap();
        let (back2, _) = read(Cursor::new(&buf2)).unwrap();
        let p2 = back2.paragraphs().next().unwrap();
        let r2 = p2.runs.iter().find(|r| r.fmt.sdt.is_some()).expect("欄が無い");
        assert_eq!(r2.fmt.sdt.as_ref().unwrap().kind, SdtKind::Email);
        assert_eq!(r2.fmt.sdt.as_ref().unwrap().tag, "jo:email");
    }

    #[test]
    fn a_dropdown_field_round_trips_with_its_choices() {
        let mut d = Document::plain("色: 赤");
        d.apply_char_format(5..8, |f| {
            f.sdt = Some(Box::new(Sdt {
                kind: SdtKind::Dropdown,
                alias: "色".into(),
                items: vec!["赤".into(), "青".into()],
                ..Default::default()
            }))
        });
        let mut buf = Vec::new();
        write(&d, Cursor::new(&mut buf)).unwrap();
        let (back, _) = read(Cursor::new(&buf)).unwrap();
        let p = back.paragraphs().next().unwrap();
        let sd = p.runs.iter().find_map(|r| r.fmt.sdt.as_ref()).expect("欄が無い");
        assert_eq!(sd.kind, SdtKind::Dropdown);
        assert_eq!(sd.items, vec!["赤".to_string(), "青".to_string()]);
    }

    #[test]
    fn our_own_kinds_round_trip_via_a_mark() {
        let mut d = Document::plain("mail@example.jp");
        d.apply_char_format(0..15, |f| {
            f.sdt = Some(Box::new(Sdt { kind: SdtKind::Email, ..Default::default() }))
        });
        let mut buf = Vec::new();
        write(&d, Cursor::new(&mut buf)).unwrap();
        let (back, _) = read(Cursor::new(&buf)).unwrap();
        let p = back.paragraphs().next().unwrap();
        let sd = p.runs.iter().find_map(|r| r.fmt.sdt.as_ref()).expect("欄が無い");
        assert_eq!(sd.kind, SdtKind::Email);
    }
}

#[cfg(test)]
mod ruby_round_tests {
    use super::*;
    use typeset::Document;

    #[test]
    fn ruby_round_trips() {
        let mut d = Document::plain("組版の話");
        d.apply_char_format(0..6, |f| f.ruby = Some("くみはん".into()));
        let mut buf = Vec::new();
        write(&d, Cursor::new(&mut buf)).expect("書けない");
        let xml = {
            let mut z = zip::ZipArchive::new(Cursor::new(&buf)).unwrap();
            let mut s = String::new();
            use std::io::Read as _;
            z.by_name("word/document.xml").unwrap().read_to_string(&mut s).unwrap();
            s
        };
        assert!(xml.contains("<w:ruby>"), "w:ruby が無い");
        assert!(xml.contains("<w:rubyBase>"), "rubyBase が無い");
        let (back, _) = read(Cursor::new(&buf)).expect("読めない");
        assert_eq!(back.body_text(), "組版の話", "本文が変わった");
        let p = back.paragraphs().next().unwrap();
        let r = p.runs.iter().find(|r| r.text == "組版").expect("基底の run が無い");
        assert_eq!(r.fmt.ruby.as_deref(), Some("くみはん"), "読みが往復しない");
        assert!(
            p.runs.iter().any(|r| r.text.contains("の話") && r.fmt.ruby.is_none()),
            "ルビの無い字に読みが付いた"
        );
    }
}

#[cfg(test)]
mod props_round_tests {
    use super::*;
    use typeset::Document;

    #[test]
    fn document_properties_round_trip_and_clear_when_emptied() {
        let mut d = Document::plain("本文");
        d.props.creator = "山田 <太郎>".into();
        d.props.title = "検査の書".into();
        let mut first = Vec::new();
        write(&d, Cursor::new(&mut first)).expect("書けない");
        let (mut back, _) = read(Cursor::new(&first)).expect("読めない");
        assert_eq!(back.props.creator, "山田 <太郎>", "作成者が往復しない");
        assert_eq!(back.props.title, "検査の書");
        back.props.title = String::new();
        back.props.keywords = "様式,検査".into();
        let mut second = Vec::new();
        write_with(&back, Some(Cursor::new(&first)), Cursor::new(&mut second)).unwrap();
        let (b2, _) = read(Cursor::new(&second)).unwrap();
        assert_eq!(b2.props.title, "", "空にしたのに残っている");
        assert_eq!(b2.props.keywords, "様式,検査");
        assert_eq!(b2.props.creator, "山田 <太郎>", "触らない欄が消えた");
    }
}

#[cfg(test)]
mod protection_round_tests {
    use super::*;
    use typeset::Document;

    #[test]
    fn document_protection_round_trips_and_clears_when_removed() {
        let mut d = Document::plain("大事な様式");
        d.protection = Some("readOnly".into());
        let mut first = Vec::new();
        write(&d, Cursor::new(&mut first)).expect("書けない");
        let (mut back, _) = read(Cursor::new(&first)).expect("読めない");
        assert_eq!(back.protection.as_deref(), Some("readOnly"), "保護が往復しない");
        back.protection = None;
        let mut second = Vec::new();
        write_with(&back, Some(Cursor::new(&first)), Cursor::new(&mut second)).unwrap();
        let (back2, _) = read(Cursor::new(&second)).unwrap();
        assert_eq!(back2.protection, None, "解除したのに残っている");
    }
}

#[cfg(test)]
mod settings_round_tests {
    use super::*;
    use typeset::Document;

    fn settings_of(bytes: &[u8]) -> String {
        let mut z = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut s = String::new();
        std::io::Read::read_to_string(&mut z.by_name("word/settings.xml").unwrap(), &mut s).unwrap();
        s
    }

    /// 17.15.1.90 `w:trackRevisions` is read and written back; 17.15.1.29 `w:documentProtection`
    /// keeps the attributes of its password through a plain save
    #[test]
    fn track_revisions_and_the_password_of_the_protection_survive_a_save() {
        let mut d = Document::plain("x");
        d.protection = Some("trackedChanges".into());
        d.docx_settings.track_revisions = true;
        d.docx_settings.protection_pw = vec![
            ("w:cryptProviderType".into(), "rsaAES".into()),
            ("w:cryptAlgorithmClass".into(), "hash".into()),
            ("w:cryptAlgorithmType".into(), "typeAny".into()),
            ("w:cryptAlgorithmSid".into(), "14".into()),
            ("w:cryptSpinCount".into(), "100000".into()),
            ("w:hash".into(), "aGFzaA==".into()),
            ("w:salt".into(), "c2FsdA==".into()),
        ];
        let mut first = Vec::new();
        write(&d, Cursor::new(&mut first)).unwrap();
        let st = settings_of(&first);
        assert!(st.contains("<w:trackRevisions/>"), "{st}");
        assert!(st.contains(r#"w:hash="aGFzaA==""#) && st.contains(r#"w:salt="c2FsdA==""#) && st.contains(r#"w:cryptSpinCount="100000""#), "{st}");
        let (back, _) = read(Cursor::new(&first)).unwrap();
        assert!(back.docx_settings.track_revisions);
        assert_eq!(back.protection.as_deref(), Some("trackedChanges"));
        assert_eq!(back.docx_settings.protection_pw, d.docx_settings.protection_pw);
        // a plain save of what was read keeps both
        let mut second = Vec::new();
        write_with(&back, Some(Cursor::new(&first)), Cursor::new(&mut second)).unwrap();
        let st = settings_of(&second);
        assert!(st.contains("<w:trackRevisions/>") && st.contains(r#"w:hash="aGFzaA==""#), "{st}");
        assert_eq!(st.matches("<w:documentProtection").count(), 1, "{st}");
        // switched off: both go
        let mut off = back.clone();
        off.docx_settings.track_revisions = false;
        let mut third = Vec::new();
        write_with(&off, Some(Cursor::new(&second)), Cursor::new(&mut third)).unwrap();
        assert!(!settings_of(&third).contains("trackRevisions"));
    }
}

#[cfg(test)]
mod hyphenate_round_tests {
    use super::*;
    use typeset::Document;

    #[test]
    fn the_hyphenation_flag_round_trips() {
        let mut d = Document::plain("hyphenation flag");
        d.hyphenate = true;
        let mut buf = Cursor::new(Vec::new());
        write(&d, &mut buf).expect("書けない");
        buf.set_position(0);
        let (mut back, _) = read(buf).expect("読めない");
        assert!(back.hyphenate, "旗が往復しない");
        // 切って保存すれば設定からも消える
        back.hyphenate = false;
        let mut buf2 = Cursor::new(Vec::new());
        write(&back, &mut buf2).expect("書けない");
        buf2.set_position(0);
        let (back2, _) = read(buf2).expect("読めない");
        assert!(!back2.hyphenate, "切ったのに残っている");
    }
}

#[cfg(test)]
mod dropcap_round_tests {
    use super::*;
    use typeset::{Block, Document};

    #[test]
    fn drop_caps_round_trip() {
        let mut d = Document::plain("春はあけぼの。やうやう白くなりゆく山際。\n次の段落");
        if let Block::Para(p) = &mut d.blocks[0] {
            p.dropcap = true;
        }
        let mut buf = Cursor::new(Vec::new());
        write(&d, &mut buf).expect("書けない");
        buf.set_position(0);
        let (back, rep) = read(buf).expect("読めない");
        assert!(rep.is_lossless(), "未対応: {:?}", rep.unsupported);
        // 枠の段落と本文の段落は、読みで1つに合流する
        let ps: Vec<_> = back.paragraphs().collect();
        assert_eq!(ps.len(), 2, "段落の数が変わった");
        assert!(ps[0].dropcap, "ドロップキャップが消えた");
        let t: String = ps[0].runs.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(t, "春はあけぼの。やうやう白くなりゆく山際。", "本文が欠けた");
        // 頭の字の大きさは本文と同じに戻る(保存のたびに育たない)。
        // 本文が無指定なら頭も無指定 — 育ちようがない
        assert_eq!(ps[0].runs[0].size_pt, None, "頭の字の大きさが育った");
        assert!(!ps[1].dropcap);
        // XML の上では Word の作法(framePr の枠の段落)になっている
        let out = write_document_xml(&d);
        assert!(out.contains(r#"w:dropCap="drop""#), "framePr が無い: {out}");
    }
}

#[cfg(test)]
mod track_write_tests {
    use super::*;
    use typeset::{Document, RevKind, Revision};

    /// The changes the app records (an insertion and a deletion by one author)
    /// are written as `w:ins` and `w:del` with the author and the date, and
    /// read back as the same changes
    #[test]
    fn tracked_changes_become_ins_and_del() {
        let mut d = Document::plain("防火ドアの仕様");
        let ins = Revision::new(RevKind::Ins, "検査", Some("2026-10-31T01:02:03Z".into()), 0);
        let del = Revision::new(RevKind::Del, "検査", Some("2026-10-31T01:02:03Z".into()), 0);
        if let typeset::Block::Para(p) = &mut d.blocks[0] {
            p.mark_inserted("防火".len(), "防火ドア".len(), &ins);
            let look = p.runs[0].clone();
            p.push_deleted("防火".len(), del, "戸", &look);
        }
        let out = write_document_xml(&d);
        assert!(out.contains(r#" w:author="検査" w:date="2026-10-31T01:02:03Z"><w:r>"#) && out.contains("<w:ins w:id="), "w:ins is missing: {out}");
        assert!(out.contains("<w:delText"), "w:delText is missing: {out}");
        assert!(out.contains(r#"<w:del w:id="#), "w:del is missing: {out}");
        // Read again: the text is the accepted view, and the changes are held
        let (back, _) = parse_document_xml(&out);
        assert_eq!(back.body_text(), "防火ドアの仕様");
        let typeset::Block::Para(p) = &back.blocks[0] else { panic!() };
        assert_eq!(p.rev.deleted.len(), 1);
        assert_eq!(p.rev.deleted[0].text(), "戸");
        assert_eq!(p.rev.deleted[0].off, "防火".len());
        assert!(p.runs.iter().any(|r| r.text == "ドア" && r.fmt.rev.as_ref().is_some_and(|v| v.author == "検査")));
    }
}

#[cfg(test)]
mod ink_tests {
    use super::*;
    use typeset::{Block, Document, Stroke};

    #[test]
    fn pen_strokes_round_trip() {
        let mut d = Document::plain("本文");
        let st = Stroke {
            page: 2,
            highlighter: false,
            points: vec![(30.0, 40.0), (50.0, 60.5), (70.0, 55.0)],
        };
        let hl = Stroke {
            page: 0,
            highlighter: true,
            points: vec![(20.0, 25.0), (90.0, 25.0)],
        };
        // writer と同じ道: 図形を段落の控えに差し込んでから書く
        if let Block::Para(p) = &mut d.blocks[0] {
            p.anchors.push(ink_anchor_run(&st, 1));
            p.anchors.push(ink_anchor_run(&hl, 2));
        }
        let mut buf = Cursor::new(Vec::new());
        write(&d, &mut buf).expect("書けない");
        buf.set_position(0);
        let (back, _) = read(buf).expect("読めない");
        assert_eq!(back.ink.len(), 2, "筆の数が違う: {}", back.ink.len());
        let b0 = back.ink.iter().find(|s| !s.highlighter).expect("ペンが無い");
        assert_eq!(b0.page, 2, "ページ番号が消えた");
        assert_eq!(b0.points.len(), 3);
        for ((x, y), (wx, wy)) in b0.points.iter().zip(&st.points) {
            assert!((x - wx).abs() < 0.01 && (y - wy).abs() < 0.01,
                "座標がずれた: ({x},{y}) vs ({wx},{wy})");
        }
        assert!(back.ink.iter().any(|s| s.highlighter), "蛍光ペンの区別が消えた");
        // 控えには残っていない(二重にならない)
        assert!(back.paragraphs().next().unwrap().anchors.is_empty(),
            "筆が控えにも残っている");
    }
}

#[cfg(test)]
mod watermark_tests {
    use super::*;
    use typeset::Document;

    #[test]
    fn the_watermark_round_trips_without_duplicating() {
        let mut d = Document::plain("本文");
        d.watermark = Some("社外秘".into());
        let mut first = Vec::new();
        write(&d, Cursor::new(&mut first)).expect("書けない");
        let (back, _) = read(Cursor::new(&first)).expect("読めない");
        assert_eq!(back.watermark.as_deref(), Some("社外秘"), "透かしが往復しない");
        // もう一度保存しても、図形は1つのまま
        let mut second = Vec::new();
        write_with(&back, Some(Cursor::new(&first)), Cursor::new(&mut second)).unwrap();
        let mut z = zip::ZipArchive::new(Cursor::new(&second)).unwrap();
        let mut hx = String::new();
        z.by_name("word/johdr1.xml").unwrap().read_to_string(&mut hx).unwrap();
        assert_eq!(hx.matches("v:textpath").count(), 2,
            "図形が二重(shapetype+shape で2つが正: {})",
            hx.matches("v:textpath").count());
        let (back2, _) = read(Cursor::new(&second)).unwrap();
        assert_eq!(back2.watermark.as_deref(), Some("社外秘"));
    }

    #[test]
    fn removing_the_watermark_removes_the_shape() {
        let mut d = Document::plain("本文");
        d.watermark = Some("下書き".into());
        let mut first = Vec::new();
        write(&d, Cursor::new(&mut first)).unwrap();
        let (mut back, _) = read(Cursor::new(&first)).unwrap();
        back.watermark = None;
        let mut second = Vec::new();
        write_with(&back, Some(Cursor::new(&first)), Cursor::new(&mut second)).unwrap();
        let (back2, _) = read(Cursor::new(&second)).unwrap();
        assert_eq!(back2.watermark, None, "消したのに残っている");
    }
}

#[cfg(test)]
mod comment_tests {
    use super::*;
    use typeset::{Block, Comment, Document};

    #[test]
    fn paragraph_comments_round_trip() {
        let mut d = Document::plain("一\n二\n三");
        if let Block::Para(p) = &mut d.blocks[1] {
            p.comments.push(Comment {
                author: "検査".into(),
                text: "ここは要確認。\n二行目の注記".into(),
                date: Some("2026-12-05T09:05:00Z".into()),
                initials: Some("検".into()),
                ..Default::default()
            });
        }
        let mut buf = Cursor::new(Vec::new());
        write(&d, &mut buf).expect("書けない");
        buf.set_position(0);
        let (back, rep) = read(buf).expect("読めない");
        assert!(rep.is_lossless(), "未対応: {:?}", rep.unsupported);
        let cs: Vec<usize> = back.paragraphs().map(|p| p.comments.len()).collect();
        assert_eq!(cs, vec![0, 1, 0], "コメントの付き先がずれた");
        let c = &back.paragraphs().nth(1).unwrap().comments[0];
        assert_eq!(c.author, "検査", "書いた人が消えた");
        assert_eq!(c.text, "ここは要確認。\n二行目の注記", "本文が変わった");
        assert_eq!(c.date.as_deref(), Some("2026-12-05T09:05:00Z"), "日付が消えた");
        assert_eq!(c.initials.as_deref(), Some("検"));
    }

    #[test]
    fn a_non_breaking_hyphen_is_kept() {
        let d = Document::plain("a\u{2011}b");
        let xml = write_document_xml(&d);
        assert!(xml.contains("<w:noBreakHyphen/>"), "{xml}");
        let (back, _) = parse_document_xml(&xml);
        assert_eq!(back.body_text(), "a\u{2011}b");
        let word = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>x</w:t><w:noBreakHyphen/><w:t>y</w:t></w:r></w:p></w:body></w:document>"#;
        let (back, _) = parse_document_xml(word);
        assert_eq!(back.body_text(), "x\u{2011}y");
    }

    /// A docx with a comment and Word's comment extension part, as Word writes them
    fn docx_with_extension_part() -> Vec<u8> {
        use std::io::Write as _;
        let mut d = Document::plain("本文");
        if let Block::Para(p) = &mut d.blocks[0] {
            p.comments.push(Comment { author: "A".into(), text: "t".into(), date: Some("2024-12-17T10:45:00Z".into()), initials: None, ..Default::default() });
        }
        let mut first = Vec::new();
        write(&d, Cursor::new(&mut first)).unwrap();
        let mut zip_in = zip::ZipArchive::new(Cursor::new(first)).unwrap();
        let mut out = Vec::new();
        {
            let mut zw = zip::ZipWriter::new(Cursor::new(&mut out));
            let opts = zip::write::SimpleFileOptions::default();
            for i in 0..zip_in.len() {
                let mut f = zip_in.by_index(i).unwrap();
                let name = f.name().to_string();
                let mut buf = Vec::new();
                f.read_to_end(&mut buf).unwrap();
                let mut t = String::from_utf8_lossy(&buf).to_string();
                if name == "[Content_Types].xml" {
                    t = t.replace("</Types>", r#"<Override PartName="/word/commentsExtended.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.commentsExtended+xml"/></Types>"#);
                }
                if name == "word/_rels/document.xml.rels" {
                    t = t.replace("</Relationships>", r#"<Relationship Id="rIdEx" Type="http://schemas.microsoft.com/office/2011/relationships/commentsExtended" Target="commentsExtended.xml"/></Relationships>"#);
                }
                zw.start_file(name, opts).unwrap();
                zw.write_all(t.as_bytes()).unwrap();
            }
            zw.start_file("word/commentsExtended.xml", opts).unwrap();
            zw.write_all(b"<w15:commentsEx xmlns:w15=\"http://schemas.microsoft.com/office/word/2012/wordml\"/>").unwrap();
            zw.finish().unwrap();
        }
        out
    }

    #[test]
    fn the_comment_extension_parts_are_kept_while_the_paragraph_ids_they_point_at_are_written() {
        let orig = docx_with_extension_part();
        let (d, _) = read(Cursor::new(orig.clone())).unwrap();
        // Comments untouched: the part is kept
        let mut same = Vec::new();
        write_with(&d, Some(Cursor::new(orig.clone())), Cursor::new(&mut same)).unwrap();
        let z = zip::ZipArchive::new(Cursor::new(same)).unwrap();
        assert!(z.file_names().any(|n| n == "word/commentsExtended.xml"), "kept when untouched");
        // A comment added: the ids of the others are written again, so the part stays
        let mut d2 = d.clone();
        if let Block::Para(p) = &mut d2.blocks[0] {
            p.comments.push(Comment { author: "B".into(), text: "u".into(), ..Default::default() });
        }
        let mut changed = Vec::new();
        write_with(&d2, Some(Cursor::new(orig)), Cursor::new(&mut changed)).unwrap();
        let z = zip::ZipArchive::new(Cursor::new(changed)).unwrap();
        assert!(z.file_names().any(|n| n == "word/commentsExtended.xml"), "kept when a comment is added");
    }

    #[test]
    fn a_word_comment_date_is_written_as_it_was_read() {
        let xml = r#"<w:comments xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:comment w:id="0" w:author="相馬" w:date="2024-12-17T10:45:00Z" w:initials="相馬"><w:p><w:r><w:t>x</w:t></w:r></w:p></w:comment></w:comments>"#;
        let m = parse_comments(xml);
        let c = m.values().next().unwrap();
        assert_eq!(c.date.as_deref(), Some("2024-12-17T10:45:00Z"));
        let out = comments_xml(std::slice::from_ref(c));
        assert!(out.contains(r#"w:author="相馬" w:date="2024-12-17T10:45:00Z" w:initials="相馬""#), "{out}");
    }

    #[test]
    fn a_comment_date_with_no_zone_is_written_with_z() {
        let mk = |d: &str| Comment { author: "a".into(), text: "t".into(), date: Some(d.into()), initials: None, ..Default::default() };
        assert!(comments_xml(&[mk("2014-02-18T17:40:26")]).contains(r#"w:date="2014-02-18T17:40:26Z""#));
        assert!(comments_xml(&[mk("2015-08-18T01:04:36.833326485")]).contains(r#"w:date="2015-08-18T01:04:36Z""#));
        assert!(comments_xml(&[mk("2024-12-17T10:45:00+09:00")]).contains(r#"w:date="2024-12-17T10:45:00+09:00""#));
        assert!(!comments_xml(&[Comment::default()]).contains("w:date"));
    }

    #[test]
    fn saving_twice_does_not_duplicate_comments() {
        let mut d = Document::plain("本文");
        if let Block::Para(p) = &mut d.blocks[0] {
            p.comments.push(Comment { author: "私".into(), text: "注記".into(), ..Default::default() });
        }
        let mut first = Vec::new();
        write(&d, Cursor::new(&mut first)).unwrap();
        let (back, _) = read(Cursor::new(&first)).unwrap();
        let mut second = Vec::new();
        write_with(&back, Some(Cursor::new(&first)), Cursor::new(&mut second)).unwrap();
        let (back2, _) = read(Cursor::new(&second)).unwrap();
        assert_eq!(back2.paragraphs().next().unwrap().comments.len(), 1,
            "保存のたびにコメントが増える");
        let mut z = zip::ZipArchive::new(Cursor::new(&second)).unwrap();
        let mut rels = String::new();
        z.by_name("word/_rels/document.xml.rels").unwrap().read_to_string(&mut rels).unwrap();
        assert_eq!(rels.matches("comments.xml").count(), 1, "関係が二重: {rels}");
    }
}

#[cfg(test)]
mod page_color_tests {
    use super::*;
    use typeset::Document;

    #[test]
    fn page_color_round_trips_with_its_setting() {
        let mut d = Document::plain("本文");
        d.page_color = Some("E8F1F8".into());
        let mut buf = Cursor::new(Vec::new());
        write(&d, &mut buf).expect("書けない");
        buf.set_position(0);
        let (back, rep) = read(buf).expect("読めない");
        assert!(rep.is_lossless(), "未対応: {:?}", rep.unsupported);
        assert_eq!(back.page_color.as_deref(), Some("E8F1F8"), "色が往復しない");
        // 見せる設定(displayBackgroundShape)が settings に入っている
        let mut buf2 = Cursor::new(Vec::new());
        write(&back, &mut buf2).expect("書けない");
        buf2.set_position(0);
        let mut z = zip::ZipArchive::new(buf2).unwrap();
        let mut st = String::new();
        z.by_name("word/settings.xml").unwrap().read_to_string(&mut st).unwrap();
        assert_eq!(st.matches("displayBackgroundShape").count(), 1,
            "設定が無いか二重: {st}");
    }

    #[test]
    fn the_originals_settings_survive_with_their_other_entries() {
        // settings を丸ごと作り直すと、原本の設定(既定のタブ幅など)が消える
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let o: zip::write::FileOptions<'_, ()> = Default::default();
        let mut put = |n: &str, d: &[u8]| {
            zip.start_file(n, o).unwrap();
            zip.write_all(d).unwrap();
        };
        put("[Content_Types].xml", br#"<Types xmlns="ct"><Default Extension="xml" ContentType="application/xml"/></Types>"#);
        put("_rels/.rels", br#"<Relationships xmlns="r"/>"#);
        put("word/_rels/document.xml.rels", br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/settings" Target="settings.xml"/></Relationships>"#);
        put("word/document.xml", r#"<w:document xmlns:w="x"><w:body><w:p><w:r><w:t>本文</w:t></w:r></w:p></w:body></w:document>"#.as_bytes());
        put("word/settings.xml", r#"<w:settings xmlns:w="x"><w:defaultTabStop w:val="840"/></w:settings>"#.as_bytes());
        let src = zip.finish().unwrap().into_inner();
        let (mut doc, _) = crate::read(Cursor::new(&src)).unwrap();
        doc.page_color = Some("FFF7DC".into());
        let mut out = Vec::new();
        crate::write_with(&doc, Some(Cursor::new(&src)), Cursor::new(&mut out)).unwrap();
        let mut z = zip::ZipArchive::new(Cursor::new(&out)).unwrap();
        let mut st = String::new();
        z.by_name("word/settings.xml").unwrap().read_to_string(&mut st).unwrap();
        assert!(st.contains("defaultTabStop"), "原本の設定が消えた: {st}");
        assert!(st.contains("displayBackgroundShape"), "見せる設定が付かない: {st}");
    }
}

#[cfg(test)]
mod bookmark_tests {
    use super::*;

    #[test]
    fn bookmark_and_comment_marks_survive_saving() {
        // 実物の様式はしおりで記入欄を指すものがある。黙って捨てると
        // 相互参照・コメントのアンカーが壊れる
        let xml = r#"<w:document xmlns:w="x"><w:body><w:p>
            <w:bookmarkStart w:id="0" w:name="会社名"/>
            <w:r><w:t>サンプル商事</w:t></w:r>
            <w:bookmarkEnd w:id="0"/>
            <w:commentRangeStart w:id="3"/>
            <w:r><w:t>要確認の箇所</w:t></w:r>
            <w:commentRangeEnd w:id="3"/>
            <w:r><w:commentReference w:id="3"/></w:r>
        </w:p></w:body></w:document>"#;
        let (doc, rep) = parse_document_xml(xml);
        assert!(rep.unsupported.iter().any(|(n, _)| n.contains("しおり・コメント")),
            "黙って扱った: {:?}", rep.unsupported);
        let out = write_document_xml(&doc);
        assert!(out.contains(r#"w:name="会社名""#), "しおりが消えた: {out}");
        assert!(out.contains("bookmarkEnd"), "しおりの終わりが消えた");
        assert!(out.contains("commentRangeStart"), "コメントの範囲が消えた");
        assert!(out.contains("commentReference"), "コメントのアンカーが消えた");
        assert!(out.contains("サンプル商事") && out.contains("要確認の箇所"), "本文が消えた");
    }
}

#[cfg(test)]
mod list_level_tests {
    use super::*;
    use typeset::{Block, Document, ListKind};

    #[test]
    fn list_depth_round_trips() {
        let mut d = Document::plain("親\n子");
        for (i, ind) in [(0usize, 0u8), (1, 2)] {
            if let Block::Para(p) = &mut d.blocks[i] {
                p.list = ListKind::Bullet;
                p.indent = ind;
            }
        }
        let mut buf = Cursor::new(Vec::new());
        write(&d, &mut buf).expect("書けない");
        buf.set_position(0);
        let (back, _) = read(buf).expect("読めない");
        let inds: Vec<u8> = back.paragraphs().map(|p| p.indent).collect();
        assert_eq!(inds, vec![0, 2], "深さが往復しない");
    }

    /// **表の罫線は書いてあるとおりに引く。**
    ///
    /// 2026-08-30、内閣府の様式(document_4.docx)で見つけました。読み手が
    /// `w:tblBorders` も `w:tcBorders` も読まず、必ず四方に引いていたので、
    /// 下線だけの記入欄が枠だらけになっていました。
    ///
    /// **docx の既定は「引かない」**です。表もスタイルも何も言っていない表に、
    /// Word は罫線を引きません。四方に引くのは AsciiDoc の表の決めです。
    #[test]
    fn table_borders_are_read_as_written() {
        // 下と横内線だけの様式(記入欄によくある形)
        let xml = r#"<w:document xmlns:w="x"><w:body><w:tbl><w:tblPr><w:tblBorders>
            <w:bottom w:val="single" w:sz="4"/><w:insideH w:val="single" w:sz="4"/>
            </w:tblBorders></w:tblPr>
            <w:tr><w:tc><w:tcPr><w:tcBorders><w:bottom w:val="nil"/></w:tcBorders></w:tcPr>
            <w:p><w:r><w:t>名前</w:t></w:r></w:p></w:tc>
            <w:tc><w:p><w:r><w:t>値</w:t></w:r></w:p></w:tc></w:tr>
            </w:tbl></w:body></w:document>"#;
        let (doc, _) = parse_document_xml(xml);
        let typeset::Block::Table(t) = &doc.blocks[0] else { panic!("表でない") };
        let b = t.borders;
        assert!(b.bottom && b.inside_h, "書いてある辺が落ちた");
        assert!(!b.top && !b.left && !b.right && !b.inside_v,
                "書いていない辺まで引いている: {b:?}");
        assert_eq!(t.rows[0][0].borders.bottom, Some(false), "セルの nil を読んでいない");
        assert_eq!(t.rows[0][1].borders.bottom, None, "言っていないセルが指定を持った");
    }

    /// **何も言っていない表には引かない**(docx の既定)
    #[test]
    fn a_table_that_says_nothing_gets_no_borders() {
        let xml = r#"<w:document xmlns:w="x"><w:body><w:tbl>
            <w:tr><w:tc><w:p><w:r><w:t>あ</w:t></w:r></w:p></w:tc></w:tr>
            </w:tbl></w:body></w:document>"#;
        let (doc, _) = parse_document_xml(xml);
        let typeset::Block::Table(t) = &doc.blocks[0] else { panic!("表でない") };
        assert_eq!(t.borders, typeset::TableBorders::none_of(), "四方に引いている");
        assert!(t.style_borders_unset, "スタイルから補う印が付いていない");
    }

    /// **文字数での指定も読む。** 日本語の Word がよく使う書き方で、
    /// `w:leftChars="100"` は全角1文字(210 twip)です。twip と両方あるとき、
    /// Word は自分が文字数から解いて書き置いた twip の位置に置くので、twip を
    /// 採ります(2026-09-09、北陸地方整備局の注記表で測った。前は文字数を
    /// 採っていた)。文字数だけなら 10.5pt で解きます
    #[test]
    fn written_twips_win_over_a_character_based_indent() {
        let xml = r#"<w:document xmlns:w="x"><w:body><w:p><w:pPr>
            <w:ind w:left="777" w:leftChars="200"/>
            </w:pPr><w:r><w:t>字</w:t></w:r></w:p><w:p><w:pPr>
            <w:ind w:leftChars="200"/>
            </w:pPr><w:r><w:t>字</w:t></w:r></w:p></w:body></w:document>"#;
        let (doc, _) = parse_document_xml(xml);
        let mut it = doc.paragraphs();
        assert_eq!(it.next().unwrap().left_twips, 777, "twip があるのに文字数で解いた");
        assert_eq!(it.next().unwrap().left_twips, 420, "文字数の指定を読んでいない(2文字 = 420twip)");
    }

    #[test]
    fn a_list_without_ind_uses_ilvl_as_depth() {
        // Word のリストは w:ind を numbering.xml に置くので、段落側は ilvl だけのことが多い
        let xml = r#"<w:document xmlns:w="x"><w:body><w:p><w:pPr>
            <w:numPr><w:ilvl w:val="1"/><w:numId w:val="1"/></w:numPr>
            </w:pPr><w:r><w:t>子の項目</w:t></w:r></w:p></w:body></w:document>"#;
        let (doc, _) = parse_document_xml(xml);
        let p = doc.paragraphs().next().unwrap();
        assert_eq!(p.list, ListKind::Bullet);
        assert_eq!(p.indent, 1, "ilvl が深さに入らない");
    }

    #[test]
    fn tabs_round_trip() {
        // w:t の中に生のタブを書くと Word が潰す。要素(w:tab)で書く
        let d = Document::plain("項目\t値");
        let mut buf = Cursor::new(Vec::new());
        write(&d, &mut buf).expect("書けない");
        buf.set_position(0);
        let (back, _) = read(buf).expect("読めない");
        assert_eq!(back.body_text(), "項目\t値", "タブが消えた");
        // XML の上でも w:tab 要素になっている
        let mut buf2 = Cursor::new(Vec::new());
        write(&back, &mut buf2).expect("書けない");
        buf2.set_position(0);
        let mut z = zip::ZipArchive::new(buf2).unwrap();
        let mut s = String::new();
        z.by_name("word/document.xml").unwrap().read_to_string(&mut s).unwrap();
        assert!(s.contains("<w:tab/>"), "タブが要素になっていない");
        assert!(!s.contains("項目\t"), "w:t に生のタブが残った");
    }
}

#[cfg(test)]
mod style_tests {
    use super::*;
    use typeset::{Block, Document, ParaStyle};

    #[test]
    fn headings_and_toc_lines_round_trip() {
        let mut d = Document::plain("表題\n本文\n目次の行");
        if let Block::Para(p) = &mut d.blocks[0] { p.style = ParaStyle::Heading(1); }
        if let Block::Para(p) = &mut d.blocks[2] { p.style = ParaStyle::Toc(2); }
        let mut buf = Cursor::new(Vec::new());
        write(&d, &mut buf).expect("書けない");
        buf.set_position(0);
        let (back, rep) = read(buf).expect("読めない");
        assert!(rep.is_lossless(), "未対応: {:?}", rep.unsupported);
        let ps: Vec<ParaStyle> = back.paragraphs().map(|p| p.style).collect();
        assert_eq!(ps, vec![ParaStyle::Heading(1), ParaStyle::Body, ParaStyle::Toc(2)],
            "段落の役割が往復しない");
    }

    #[test]
    fn heading_6_round_trips() {
        let mut d = Document::plain("六\n五");
        if let Block::Para(p) = &mut d.blocks[0] { p.style = ParaStyle::Heading(6); }
        if let Block::Para(p) = &mut d.blocks[1] { p.style = ParaStyle::Heading(5); }
        let mut buf = Cursor::new(Vec::new());
        write(&d, &mut buf).expect("write");
        let bytes = buf.into_inner();
        let mut z = zip::ZipArchive::new(Cursor::new(bytes.clone())).unwrap();
        let mut xml = String::new();
        z.by_name("word/document.xml").unwrap().read_to_string(&mut xml).unwrap();
        assert!(xml.contains(r#"w:val="Heading6""#), "{xml}");
        let (back, _) = read(Cursor::new(bytes)).expect("read");
        let ps: Vec<ParaStyle> = back.paragraphs().map(|p| p.style).collect();
        assert_eq!(ps, vec![ParaStyle::Heading(6), ParaStyle::Heading(5)]);
    }

    #[test]
    fn headings_from_japanese_word_also_read() {
        // 日本語版 Word の見出し1は style id が「1」。**outlineLvl だけでは見出しにしない**
        // (Word は outlineLvl で書式を変えない。2026-09-09)
        let xml = r#"<w:document xmlns:w="x"><w:body>
            <w:p><w:pPr><w:pStyle w:val="1"/></w:pPr><w:r><w:t>甲</w:t></w:r></w:p>
            <w:p><w:pPr><w:outlineLvl w:val="1"/></w:pPr><w:r><w:t>乙</w:t></w:r></w:p>
            <w:p><w:pPr><w:pStyle w:val="af0"/></w:pPr><w:r><w:t>丙</w:t></w:r></w:p>
        </w:body></w:document>"#;
        let (doc, _) = parse_document_xml(xml);
        let ps: Vec<ParaStyle> = doc.paragraphs().map(|p| p.style).collect();
        assert_eq!(ps, vec![ParaStyle::Heading(1), ParaStyle::Body, ParaStyle::Body]);
    }
}

#[cfg(test)]
mod hf_tests {
    use super::*;
    use typeset::{Align, Document, Paragraph, Run, PAGE_MARK};

    fn para(s: &str) -> Paragraph {
        Paragraph { style: Default::default(), comments: Vec::new(), bookmarks: Vec::new(), fields: Vec::new(), rev: Default::default(), dropcap: false, dropcap_odf: None, anchor_offs: Default::default(), sect: None,
            line_spacing: 1.0,
            runs: vec![Run { text: s.into(), size_pt: Some(10.5), font: None,
                             fmt: Default::default() }],
            ..Default::default()
        }
    }

    #[test]
    fn headers_and_footers_round_trip() {
        let mut d = Document::plain("本文");
        d.header.paragraphs = vec![para("社外秘")];
        let mut f = para(&format!("- {PAGE_MARK} -"));
        f.align = Align::Center;
        d.footer.paragraphs = vec![f];
        let mut buf = Cursor::new(Vec::new());
        write(&d, &mut buf).expect("書けない");
        buf.set_position(0);
        let (back, rep) = read(buf).expect("読めない");
        assert!(rep.is_lossless(), "未対応: {:?}", rep.unsupported);
        assert_eq!(typeset::paras_text(&back.header.paragraphs), "社外秘",
            "ヘッダーが往復しない");
        let ftxt = typeset::paras_text(&back.footer.paragraphs);
        assert!(ftxt.contains(PAGE_MARK), "ページ番号の印が消えた: {ftxt:?}");
        assert_eq!(back.footer.paragraphs[0].align, Align::Center,
            "フッターの揃えが消えた");
        assert_eq!(back.header.part.as_deref(), Some("word/johdr1.xml"));
        assert_eq!(texts_of(&back), vec!["本文"], "本文が変わった");
    }

    fn texts_of(d: &Document) -> Vec<String> {
        d.paragraphs()
            .map(|p| p.runs.iter().map(|r| r.text.as_str()).collect())
            .collect()
    }

    #[test]
    fn a_page_number_in_a_complex_field_reads() {
        // Word は PAGE を fldChar(begin/instrText/separate/計算済み/end)で書く
        let xml = r#"<w:hdr xmlns:w="x"><w:p>
            <w:r><w:fldChar w:fldCharType="begin"/></w:r>
            <w:r><w:instrText xml:space="preserve"> PAGE </w:instrText></w:r>
            <w:r><w:fldChar w:fldCharType="separate"/></w:r>
            <w:r><w:t>7</w:t></w:r>
            <w:r><w:fldChar w:fldCharType="end"/></w:r>
        </w:p></w:hdr>"#;
        let (doc, _) = parse_document_xml(xml);
        let t = doc.body_text();
        assert!(!t.contains('7'), "計算済みの見た目(7)が本文へ漏れた: {t:?}");
        assert!(t.contains(PAGE_MARK), "PAGE が印にならない: {t:?}");
    }

    /// A field the layout does not work out is kept as it is: its instruction in
    /// the marks and the result it had in the text (it was reported and dropped
    /// before the fields were held, 2026-10-21)
    #[test]
    fn a_field_the_layout_does_not_work_out_shows_its_result() {
        let xml = r#"<w:document xmlns:w="x"><w:body><w:p>
            <w:fldSimple w:instr=" AUTHOR "><w:r><w:t>山田</w:t></w:r></w:fldSimple>
        </w:p></w:body></w:document>"#;
        let (doc, rep) = parse_document_xml(xml);
        assert!(doc.body_text().contains("山田"), "the cached result is shown");
        assert!(rep.unsupported.iter().all(|(n, _)| !n.contains("フィールド")), "{:?}", rep.unsupported);
        assert_eq!(doc.fields().len(), 1);
    }

    #[test]
    fn the_page_count_field_round_trips() {
        use typeset::PAGES_MARK;
        let mut d = Document::plain("本文");
        d.footer.paragraphs = vec![para(&format!("{PAGE_MARK} / {PAGES_MARK}"))];
        let mut buf = Cursor::new(Vec::new());
        write(&d, &mut buf).expect("書けない");
        buf.set_position(0);
        let (back, rep) = read(buf).expect("読めない");
        assert!(rep.is_lossless(), "未対応: {:?}", rep.unsupported);
        let t = typeset::paras_text(&back.footer.paragraphs);
        assert!(t.contains(PAGE_MARK) && t.contains(PAGES_MARK),
            "印が往復しない: {t:?}");
    }

    /// **関係の属性は、どの順で書いてあっても読む。**
    ///
    /// 前は `Id="` を見つけてから**その後ろ**で `Target="` を探していました。
    /// 内閣府の様式(document_4.docx)は `Type` `Target` `Id` の順なので、
    /// 次の関係の `Target` を拾って対応がずれ、**絵が3枚とも消えて**
    /// いました(2026-08-31 発注者「document_4 では、絵が消えている」)。
    #[test]
    fn a_relationship_is_read_whatever_order_its_attributes_come_in() {
        // 1×1 の PNG(絵の中身は問わないので、いちばん小さいもの)
        let png: &[u8] = &[
            0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48,
            0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00,
            0x00, 0x1F, 0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78,
            0x9C, 0x63, 0x00, 0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00,
            0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
        ];
        let make = |rel: &str| -> Vec<u8> {
            let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
            let o: zip::write::FileOptions<'_, ()> = Default::default();
            let mut put = |n: &str, d: &[u8]| {
                zip.start_file(n, o).unwrap();
                zip.write_all(d).unwrap();
            };
            put("[Content_Types].xml", br#"<Types xmlns="ct"><Default Extension="xml" ContentType="application/xml"/></Types>"#);
            put("_rels/.rels", br#"<Relationships xmlns="r"/>"#);
            put("word/_rels/document.xml.rels",
                format!(r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{rel}</Relationships>"#).as_bytes());
            put("word/media/image1.png", png);
            put("word/document.xml", r#"<w:document xmlns:w="x" xmlns:r="y" xmlns:wp="z" xmlns:a="w"><w:body><w:p><w:r><w:drawing><wp:inline><wp:extent cx="914400" cy="914400"/><a:blip r:embed="rId7"/></wp:inline></w:drawing></w:r></w:p></w:body></w:document>"#.as_bytes());
            zip.finish().unwrap().into_inner()
        };
        let e = |src: Vec<u8>| -> usize {
            let (d, _) = crate::read(Cursor::new(src)).unwrap();
            d.blocks
                .iter()
                .map(|b| match b {
                    typeset::Block::Para(p) => p.images.len(),
                    _ => 0,
                })
                .sum()
        };
        // よくある順(Id が先)
        let ordinary = r#"<Relationship Id="rId7" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/image1.png"/>"#;
        assert_eq!(e(make(ordinary)), 1, "よくある順で絵が読めない");
        // 内閣府の様式の順(Id が最後)。**2つ並べて、ずれが出る形にします**
        let cao = r#"<Relationship Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml" Id="rId1" /><Relationship Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/image1.png" Id="rId7" />"#;
        assert_eq!(e(make(cao)), 1, "Id が後ろにある書き方で絵が消えた");
    }

    /// 原本に header1.xml を持つ最小の docx
    fn docx_with_header(header_xml: &[u8]) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let o: zip::write::FileOptions<'_, ()> = Default::default();
        let mut put = |n: &str, d: &[u8]| {
            zip.start_file(n, o).unwrap();
            zip.write_all(d).unwrap();
        };
        put("[Content_Types].xml", br#"<Types xmlns="ct"><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/header1.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml"/></Types>"#);
        put("_rels/.rels", br#"<Relationships xmlns="r"/>"#);
        put("word/_rels/document.xml.rels", br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId9" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/header" Target="header1.xml"/></Relationships>"#);
        put("word/document.xml", r#"<w:document xmlns:w="x" xmlns:r="y"><w:body><w:p><w:r><w:t>本文</w:t></w:r></w:p><w:sectPr><w:headerReference w:type="default" r:id="rId9"/><w:pgSz w:w="11906" w:h="16838"/></w:sectPr></w:body></w:document>"#.as_bytes());
        put("word/header1.xml", header_xml);
        zip.finish().unwrap().into_inner()
    }

    #[test]
    fn writes_back_into_the_original_header_part() {
        let src = docx_with_header(
            r#"<w:hdr xmlns:w="x"><w:p><w:r><w:t>旧いヘッダー</w:t></w:r></w:p></w:hdr>"#.as_bytes());
        let (mut doc, _) = crate::read(Cursor::new(&src)).unwrap();
        assert_eq!(doc.header.part.as_deref(), Some("word/header1.xml"));
        assert_eq!(typeset::paras_text(&doc.header.paragraphs), "旧いヘッダー");
        typeset::set_paras_text(&mut doc.header.paragraphs, "新しいヘッダー");
        let mut out = Vec::new();
        crate::write_with(&doc, Some(Cursor::new(&src)), Cursor::new(&mut out)).unwrap();
        let z = zip::ZipArchive::new(Cursor::new(&out)).unwrap();
        let names: Vec<String> = {
            let mut z2 = zip::ZipArchive::new(Cursor::new(&out)).unwrap();
            (0..z2.len()).map(|i| z2.by_index(i).unwrap().name().to_string()).collect()
        };
        drop(z);
        assert_eq!(names.iter().filter(|n| *n == "word/header1.xml").count(), 1,
            "部品が二重になった: {names:?}");
        let mut z = zip::ZipArchive::new(Cursor::new(&out)).unwrap();
        let mut s = String::new();
        z.by_name("word/header1.xml").unwrap().read_to_string(&mut s).unwrap();
        assert!(s.contains("新しいヘッダー"), "部品に書き戻っていない: {s}");
        let mut rels = String::new();
        z.by_name("word/_rels/document.xml.rels").unwrap().read_to_string(&mut rels).unwrap();
        assert!(!rels.contains("rIdJOhdr"), "原本の参照に重ねて足した: {rels}");
        let (back, _) = crate::read(Cursor::new(&out)).unwrap();
        assert_eq!(typeset::paras_text(&back.header.paragraphs), "新しいヘッダー",
            "読み直すと消えている");
    }

    #[test]
    fn a_header_with_a_table_is_carried_over_untouched() {
        // A part that was not edited goes back as it was written, its table too
        let orig = r#"<w:hdr xmlns:w="x"><w:tbl><w:tr><w:tc><w:p><w:r><w:t>枠</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:hdr>"#.as_bytes();
        let src = docx_with_header(orig);
        let (doc, _) = crate::read(Cursor::new(&src)).unwrap();
        assert_eq!(typeset::paras_text(doc.header.paras_at(Some((0, 0, 0)))), "枠");
        assert!(matches!(doc.header.blocks.first(), Some(typeset::Block::Table(_))), "the header's table is not kept for printing");
        let mut out = Vec::new();
        crate::write_with(&doc, Some(Cursor::new(&src)), Cursor::new(&mut out)).unwrap();
        let mut z = zip::ZipArchive::new(Cursor::new(&out)).unwrap();
        let mut s = String::new();
        z.by_name("word/header1.xml").unwrap().read_to_string(&mut s).unwrap();
        assert_eq!(s.as_bytes(), orig, "触っていない部品が変わった");
    }

    /// **A header the document did not change is carried over as it was.**
    /// Filling a template changes the body only, yet the header was written
    /// again from the model, losing what the model does not hold (2 KB of a
    /// Word letter's header11.xml went, 2026-09-29); a changed one is written
    #[test]
    fn an_unchanged_header_is_carried_over_untouched() {
        let orig = r#"<w:hdr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:w14="x14" mc:Ignorable="w14" xmlns:mc="m"><w:p w14:paraId="1A2B3C4D"><w:pPr><w:pStyle w:val="Header"/></w:pPr><w:r><w:t>社外秘</w:t></w:r></w:p></w:hdr>"#.as_bytes();
        let src = docx_with_header(orig);
        let (mut doc, _) = crate::read(Cursor::new(&src)).unwrap();
        assert!(!doc.header.paragraphs.is_empty(), "the header is not read");
        // The body changes, the header does not
        if let Some(typeset::Block::Para(p)) = doc.blocks.first_mut() {
            p.runs = vec![Run { text: "山田 花子".into(), size_pt: None, font: None, fmt: Default::default() }];
        }
        let mut out = Vec::new();
        crate::write_with(&doc, Some(Cursor::new(&src)), Cursor::new(&mut out)).unwrap();
        let mut z = zip::ZipArchive::new(Cursor::new(&out)).unwrap();
        let mut s = String::new();
        z.by_name("word/header1.xml").unwrap().read_to_string(&mut s).unwrap();
        assert_eq!(s.as_bytes(), orig, "an unchanged header was written again");
        // A changed header is written
        doc.header.paragraphs = vec![para("部外秘")];
        let mut out = Vec::new();
        crate::write_with(&doc, Some(Cursor::new(&src)), Cursor::new(&mut out)).unwrap();
        let (back, _) = crate::read(Cursor::new(&out)).unwrap();
        assert_eq!(typeset::paras_text(&back.header.paragraphs), "部外秘");
    }

    /// **A relationship the original has is not added again**, however its
    /// target is written. Office writes `Target="/word/settings.xml"` and
    /// `Target="/docProps/core.xml"`; the check looked for the relative form
    /// only and added a second settings and a second core-properties
    /// relationship to a Word template (2026-09-29). Part 1 11.3.3: the
    /// settings part is the target of one relationship from the main document
    #[test]
    fn a_relationship_with_an_absolute_target_is_not_added_again() {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let o: zip::write::FileOptions<'_, ()> = Default::default();
        let mut put = |n: &str, d: &[u8]| {
            zip.start_file(n, o).unwrap();
            zip.write_all(d).unwrap();
        };
        put("[Content_Types].xml", br#"<Types xmlns="ct"><Default Extension="xml" ContentType="application/xml"/></Types>"#);
        put("_rels/.rels", br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="/word/document.xml" Id="rId1"/><Relationship Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties" Target="/docProps/core.xml" Id="rId2"/></Relationships>"#);
        put("docProps/core.xml", br#"<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>t</dc:title></cp:coreProperties>"#);
        put("word/_rels/document.xml.rels", br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/settings" Target="/word/settings.xml" Id="rId6"/></Relationships>"#);
        put("word/settings.xml", br#"<w:settings xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"/>"#);
        put("word/document.xml", r#"<w:document xmlns:w="x"><w:body><w:p><w:r><w:t>本文</w:t></w:r></w:p></w:body></w:document>"#.as_bytes());
        let src = zip.finish().unwrap().into_inner();
        let (mut doc, _) = crate::read(Cursor::new(&src)).unwrap();
        doc.page_color = Some("FFF2CC".into());
        let mut out = Vec::new();
        crate::write_with(&doc, Some(Cursor::new(&src)), Cursor::new(&mut out)).unwrap();
        let mut z = zip::ZipArchive::new(Cursor::new(&out)).unwrap();
        let mut read_part = |n: &str| {
            let mut s = String::new();
            z.by_name(n).unwrap().read_to_string(&mut s).unwrap();
            s
        };
        let root = read_part("_rels/.rels");
        let doc_rels = read_part("word/_rels/document.xml.rels");
        assert_eq!(root.matches("metadata/core-properties").count(), 1, "{root}");
        assert_eq!(doc_rels.matches("relationships/settings\"").count(), 1, "{doc_rels}");
    }

    #[test]
    fn saving_twice_does_not_duplicate_relations_or_parts() {
        let mut d = Document::plain("本文");
        d.footer.paragraphs = vec![para(&PAGE_MARK.to_string())];
        let mut first = Vec::new();
        crate::write(&d, Cursor::new(&mut first)).unwrap();
        // 開き直さず、同じモデルからもう一度保存(アプリの上書き保存と同じ形)
        let mut second = Vec::new();
        crate::write_with(&d, Some(Cursor::new(&first)), Cursor::new(&mut second)).unwrap();
        let mut z = zip::ZipArchive::new(Cursor::new(&second)).unwrap();
        let mut rels = String::new();
        z.by_name("word/_rels/document.xml.rels").unwrap().read_to_string(&mut rels).unwrap();
        assert_eq!(rels.matches("rIdJOftr").count(), 1, "関係が二重: {rels}");
        let (back, _) = crate::read(Cursor::new(&second)).unwrap();
        assert!(typeset::paras_text(&back.footer.paragraphs).contains(PAGE_MARK));
    }
}

#[cfg(test)]
mod image_insert_tests {
    use super::*;
    use typeset::{Block, Document, InlineImage, Paragraph, Run};

    fn png_bytes() -> Vec<u8> {
        // 中身は問わない(読み書きは実体を素通しする)。頭のPNG印だけ本物
        let mut v = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        v.extend_from_slice(&[1, 2, 3, 4, 5]);
        v
    }

    #[test]
    fn an_inserted_image_is_saved_as_a_part_and_reads_back() {
        let mut p = Paragraph { style: Default::default(), comments: Vec::new(), bookmarks: Vec::new(), fields: Vec::new(), rev: Default::default(), dropcap: false, dropcap_odf: None, anchor_offs: Default::default(), sect: None,
            line_spacing: 1.0,
            runs: vec![Run { text: "ロゴの下".into(), size_pt: Some(10.5), font: None,
                             fmt: Default::default() }],
            ..Default::default()
        };
        p.images_new.push(InlineImage { shape: None,
            bytes: std::sync::Arc::new(png_bytes()),
            w_mm: 50.0,
            h_mm: 30.0,
            tex: None, off: 0,
                    src: None,
                    fill: None,
            parts: Vec::new(),
            valign: Default::default(),
        });
        let d = Document { odf_grid_squared: false, odf_pkg: None, list_defs: Default::default(), box_lists: Vec::new(), keep: None, html_keep: None, macro_parts: Vec::new(), hidden_sections: Default::default(), odf_compat: None, odf_source: false, odf_fonts: Vec::new(), outline_num: Vec::new(), odf_draw_defs: Vec::new(), font_east_stated: false, lang_asian: None, lang_default: Default::default(), odf_default: Default::default(), ind_default: Default::default(), align: None, no_html_auto_space: false, kern: None, page_start: None, wrap_trail_spaces: false, kinsoku_rules: Default::default(), balance_sbcs: false, font_latin: None, color: None, size_pt: None, theme_colors: Vec::new(), theme_line_pt: Vec::new(), space_after_pt: None, line_spacing: None, note_ids_taken: Vec::new(), template: None, attrs: Vec::new(), styles: Vec::new(), styles_new: Vec::new(),  footnote_fmt: Default::default(), endnote_fmt: Default::default(), font: None, page: None, sect_raw: None, footnotes: Vec::new(), header: Default::default(), footer: Default::default(), page_color: None, watermark: None, ink: Vec::new(), shapes: Vec::new(), track_author: None, hyphenate: false, compress_punct: false, sect_hf: Default::default(), title_pg: false, first_header: None, first_footer: None, even_odd: false, even_header: None, even_footer: None, protection: None, props: Default::default(), vertical: false, tracked_changes: false, docx_settings: Default::default(),
                           blocks: vec![Block::Para(p)], text_boxes: Default::default(), box_reader: Default::default() };
        let mut buf = Cursor::new(Vec::new());
        write(&d, &mut buf).expect("書けない");
        let first = buf.into_inner();

        let (back, _) = read(Cursor::new(first.clone())).expect("読めない");
        let bp = back.paragraphs().next().unwrap();
        assert_eq!(bp.images.len(), 1, "挿した画像が読み直せない");
        assert_eq!(*bp.images[0].bytes, png_bytes(), "画像の実体が変わった");
        assert!((bp.images[0].w_mm - 50.0).abs() < 0.5, "大きさが変わった");
        assert!(bp.images_new.is_empty(), "読み直しで二重の持ち場に入った");

        // アプリの保存と同じ形(原本を渡す)でもう一往復しても、壊れず残る
        let mut buf2 = Cursor::new(Vec::new());
        write_with(&back, Some(Cursor::new(&first)), &mut buf2).expect("書けない");
        buf2.set_position(0);
        let (back2, _) = read(buf2).expect("読み直せない");
        assert_eq!(back2.paragraphs().next().unwrap().images.len(), 1,
            "二度目の保存で画像が消えた");
    }

    /// **数式は絵と原文の二枚組で往復する。** 絵は組んだ結果でしかないので、
    /// 原文(LaTeX)が戻らないと開き直したとき直せない(絵を消して打ち直しになる)。
    /// docx の画像の代替テキスト(wp:docPr descr)に積んで運ぶ —
    /// 渡した先の Word では絵として見え、こちらでは式として直せる
    #[test]
    fn equations_round_trip_with_their_source() {
        let formula = r"\frac{a+b}{2} < \sqrt{x^2} & \alpha";  // < と & も逃がせるか
        let mut p = Paragraph { line_spacing: 1.0, ..Default::default() };
        p.images_new.push(InlineImage { shape: None,
            bytes: std::sync::Arc::new(png_bytes()),
            w_mm: 12.0,
            h_mm: 8.0,
            tex: Some(formula.to_string()),
                    src: None, off: 0,
                    fill: None,
            parts: Vec::new(),
            valign: Default::default(),
        });
        let d = Document { blocks: vec![Block::Para(p)], ..Default::default() };
        let mut buf = Cursor::new(Vec::new());
        write(&d, &mut buf).expect("書けない");
        let first = buf.into_inner();

        let (back, _) = read(Cursor::new(first.clone())).expect("読めない");
        let im = &back.paragraphs().next().unwrap().images[0];
        assert_eq!(im.tex.as_deref(), Some(formula), "数式の原文が往復しない");

        // 原本を渡すもう一往復でも消えない(アプリの保存と同じ形)
        let mut buf2 = Cursor::new(Vec::new());
        write_with(&back, Some(Cursor::new(&first)), &mut buf2).expect("書けない");
        buf2.set_position(0);
        let (back2, _) = read(buf2).expect("読み直せない");
        assert_eq!(back2.paragraphs().next().unwrap().images[0].tex.as_deref(), Some(formula),
            "二度目の保存で数式の原文が消えた");
    }

    /// A picture of the file that was replaced (Replace Image) is saved with the new bytes, in the
    /// drawing it had (size and place stay), and the old bytes are not what reads back
    #[test]
    fn a_replaced_picture_of_a_file_is_saved_with_the_new_picture() {
        let mut p = Paragraph { line_spacing: 1.0, ..Default::default() };
        p.runs.push(Run { text: "before ".into(), size_pt: Some(10.5), font: None, fmt: Default::default() });
        p.images_new.push(InlineImage { shape: None,
            bytes: std::sync::Arc::new(png_bytes()), w_mm: 80.0, h_mm: 40.0, tex: None, src: None, off: 7,
            fill: None, parts: Vec::new(), valign: Default::default() });
        let d = Document { blocks: vec![Block::Para(p)], ..Default::default() };
        let mut buf = Cursor::new(Vec::new());
        write(&d, &mut buf).expect("not written");
        let first = buf.into_inner();
        let (mut back, _) = read(Cursor::new(first.clone())).expect("not read");
        let mut newer = png_bytes();
        newer.extend_from_slice(&[9, 9, 9]);
        assert!(back.replace_inline_picture(0, std::sync::Arc::new(newer.clone())));
        let mut buf2 = Cursor::new(Vec::new());
        write_with(&back, Some(Cursor::new(&first)), &mut buf2).expect("not written again");
        buf2.set_position(0);
        let (again, _) = read(buf2).expect("not read again");
        let im = &again.paragraphs().next().unwrap().images[0];
        assert_eq!(*im.bytes, newer, "the saved file still has the old picture");
        assert!((im.w_mm - 80.0).abs() < 0.01 && (im.h_mm - 40.0).abs() < 0.01, "size changed: {} {}", im.w_mm, im.h_mm);
    }

    /// **普通の画像を数式と読み違えない。** 人が書いた説明文が代替テキストに
    /// 入っていても、印が無ければ原文として拾わない
    #[test]
    fn an_image_with_a_caption_does_not_become_an_equation() {
        let mut media = std::collections::BTreeMap::new();
        media.insert("rId9".to_string(), std::sync::Arc::new(png_bytes()));
        let raw = |descr: &str| format!(
            r#"<wp:inline><wp:extent cx="360000" cy="180000"/><wp:docPr id="1" name="図1"{descr}/><a:blip r:embed="rId9"/></wp:inline>"#
        );
        // 印のある物だけが数式
        let im = crate::read::image_of(&raw(r#" descr="officework:tex:\frac{1}{2}""#), &media).unwrap();
        assert_eq!(im.tex.as_deref(), Some(r"\frac{1}{2}"), "印つきを拾えない");
        // 人の説明文は式ではない
        let im = crate::read::image_of(&raw(r#" descr="会社のロゴ""#), &media).unwrap();
        assert_eq!(im.tex, None, "人の説明文を数式の原文と読み違えた");
        // 代替テキストが無いのも当然 None
        let im = crate::read::image_of(&raw(""), &media).unwrap();
        assert_eq!(im.tex, None, "無いものを拾った");
    }

    /// An inline group is a drawn shape, and the pictures in it are kept with
    /// their boxes in the group (Word's event brochure: a pink circle with an
    /// icon in it)
    #[test]
    fn an_inline_group_keeps_its_shapes_and_its_pictures() {
        let mut media = std::collections::BTreeMap::new();
        media.insert("rId14".to_string(), std::sync::Arc::new(png_bytes()));
        let raw = concat!(
            r#"<w:drawing><wp:inline><wp:extent cx="485775" cy="485775"/><a:graphic><a:graphicData><wpg:wgp>"#,
            r#"<wpg:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="485775" cy="485775"/><a:chOff x="0" y="0"/><a:chExt cx="485775" cy="485775"/></a:xfrm></wpg:grpSpPr>"#,
            r#"<wps:wsp><wps:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="485775" cy="485775"/></a:xfrm><a:prstGeom prst="ellipse"/></wps:spPr></wps:wsp>"#,
            r#"<pic:pic><pic:blipFill><a:blip r:embed="rId14"/></pic:blipFill><pic:spPr><a:xfrm><a:off x="68580" y="60960"/><a:ext cx="371475" cy="371475"/></a:xfrm></pic:spPr></pic:pic>"#,
            r#"</wpg:wgp></a:graphicData></a:graphic></wp:inline></w:drawing>"#,
        );
        let im = crate::read::image_of(raw, &media).expect("not read");
        assert!(im.shape.is_some() && im.bytes.is_empty(), "read as one picture");
        assert_eq!(im.parts.len(), 1);
        let [x, y, w, h] = im.parts[0].1;
        assert!((x - 68580.0 / 485775.0).abs() < 1e-4 && (y - 60960.0 / 485775.0).abs() < 1e-4, "{:?}", im.parts[0].1);
        assert!((w - 371475.0 / 485775.0).abs() < 1e-4 && (h - w).abs() < 1e-4);
    }

    /// A page number field in a shape's text keeps the page mark, so each
    /// page prints its own number (the header box of Word's business report)
    #[test]
    fn a_page_number_field_in_a_shape_keeps_the_page_mark() {
        let a = concat!(
            r#"<wp:anchor><wp:extent cx="100" cy="100"/><a:graphic><a:graphicData><wps:wsp><wps:spPr><a:prstGeom prst="rect"/></wps:spPr>"#,
            r#"<wps:txbx><w:txbxContent><w:p><w:r><w:t xml:space="preserve">p. </w:t></w:r><w:r><w:fldChar w:fldCharType="begin"/></w:r>"#,
            r#"<w:r><w:instrText xml:space="preserve"> PAGE  \* Arabic  \* MERGEFORMAT </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r>"#,
            r#"<w:r><w:t>1</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r><w:r><w:t xml:space="preserve"> / </w:t></w:r>"#,
            r#"<w:fldSimple w:instr=" NUMPAGES "><w:r><w:t>9</w:t></w:r></w:fldSimple></w:p></w:txbxContent></wps:txbx></wps:wsp></a:graphicData></a:graphic></wp:anchor>"#,
        );
        let f = crate::foreign_shape(a).expect("not read");
        assert_eq!(f.look.text, Some(format!("p. {} / {}", typeset::PAGE_MARK, typeset::PAGES_MARK)));
    }

    /// A floating rectangle filled with a picture, alone in its anchor, is a
    /// floating picture (Word's event brochure puts its page-sized
    /// background behind the text this way)
    #[test]
    fn a_lone_shape_filled_with_a_picture_is_read_as_a_floating_picture() {
        let mut media = std::collections::BTreeMap::new();
        media.insert("rId10".to_string(), std::sync::Arc::new(png_bytes()));
        let raw = concat!(
            r#"<w:drawing><wp:anchor behindDoc="1"><wp:positionH relativeFrom="margin"><wp:align>left</wp:align></wp:positionH>"#,
            r#"<wp:positionV relativeFrom="margin"><wp:align>top</wp:align></wp:positionV><wp:extent cx="9601200" cy="7315200"/><wp:wrapNone/>"#,
            r#"<a:graphic><a:graphicData><wps:wsp><wps:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="9601200" cy="7315200"/></a:xfrm>"#,
            r#"<a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:blipFill><a:blip r:embed="rId10"/><a:stretch><a:fillRect/></a:stretch></a:blipFill>"#,
            r#"</wps:spPr></wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing>"#,
        );
        let im = crate::read::image_of(raw, &media).expect("not read as a picture");
        assert_eq!(im.off, usize::MAX, "not floating");
        assert!((im.w_mm - 266.7).abs() < 0.1 && (im.h_mm - 203.2).abs() < 0.1, "{} x {}", im.w_mm, im.h_mm);
        // A shape filled with a colour is not a picture
        let colour = raw.replace(r#"<a:blipFill><a:blip r:embed="rId10"/><a:stretch><a:fillRect/></a:stretch></a:blipFill>"#, r#"<a:solidFill><a:srgbClr val="1F1F50"/></a:solidFill>"#);
        assert!(crate::read::image_of(&colour, &media).is_none());
    }

}

#[cfg(test)]
mod footnote_report_tests {
    use super::*;

    /// 脚注の**印**は run に持ち、保存で原文どおりの位置へ返す。
    /// 脚注の**文章**(word/footnotes.xml)は原本のまま持ち越される部品なので
    /// 触らない — 落ちていたのは本文の印だけだった。
    /// 2026-08-10、genoffice の読み手と実物 27 枚を突き合わせて分かった穴。
    fn body(inner: &str) -> String {
        format!(
            r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{inner}</w:body></w:document>"#
        )
    }


    /// **仕切り線の定義は脚注ではない。** `word/footnotes.xml` の頭には
    /// `w:type="separator"` と `continuationSeparator` が必ず入っていて、
    /// これを数に入れると番号が2つずれる(実物2枚とも入っていた)
    #[test]
    fn the_separator_line_is_not_counted_as_a_footnote() {
        let xml = concat!(
            r#"<w:footnotes xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">"#,
            r#"<w:footnote w:type="separator" w:id="-1"><w:p><w:r><w:t>―</w:t></w:r></w:p></w:footnote>"#,
            r#"<w:footnote w:type="continuationSeparator" w:id="0"><w:p><w:r><w:t>―</w:t></w:r></w:p></w:footnote>"#,
            r#"<w:footnote w:id="20"><w:p><w:r><w:t>一つ目の脚注。</w:t></w:r></w:p></w:footnote>"#,
            r#"<w:footnote w:id="21"><w:p><w:r><w:t>二つ目の脚注。</w:t></w:r></w:p></w:footnote>"#,
            r#"</w:footnotes>"#,
        );
        let (notes, taken) = parse_notes(xml, false, &Default::default(), &Default::default());
        // 仕切りは注に数えないが、**id は取られている**ので控える
        assert!(taken.contains(&"-1".to_string()) && taken.contains(&"0".to_string()),
            "仕切り線の id を控えていない: {taken:?}");
        assert_eq!(notes.len(), 2, "仕切り線を脚注に数えた: {:?}",
            notes.iter().map(|n| n.id.clone()).collect::<Vec<_>>());
        assert_eq!(notes[0].id, "20");
        let t: String = notes[0].paragraphs.iter()
            .flat_map(|p| p.runs.iter().map(|r| r.text.as_str())).collect();
        assert_eq!(t, "一つ目の脚注。", "脚注の文章が読めていない");
        assert!(!notes[0].endnote);
    }

    #[test]
    fn footnote_marks_are_logged() {
        let xml = body(
            r#"<w:p><w:r><w:t>本文</w:t></w:r><w:r><w:footnoteReference w:id="1"/></w:r></w:p>"#,
        );
        let (doc, rep) = parse_document_xml(&xml);
        assert_eq!(doc.body_text(), "本文", "本文が変わった(印は字ではない)");
        let note = rep.unsupported.iter().find(|(n, _)| n.contains("脚注"))
            .map(|(n, _)| n.clone())
            .unwrap_or_else(|| panic!("脚注の印を黙って通した: {:?}", rep.unsupported));
        // **もう起きない損を帳簿が言い続けてはいけない**
        assert!(!note.contains("保存で失われる"),
            "もう起きない損を帳簿が言っている: {note}");
        assert!(write_document_xml(&doc).contains(r#"w:id="1""#), "保存で印が消えた");
    }


    /// **実物(pandoc / LibreOffice Writer)から写した形。** どちらも
    /// `<w:r><w:rPr><w:rStyle w:val="FootnoteReference"/></w:rPr>
    ///  <w:footnoteReference w:id="N"/></w:r>` で一致していた
    fn two_marks() -> String {
        body(concat!(
            r#"<w:p><w:r><w:t>本文の一つ目です</w:t></w:r>"#,
            r#"<w:r><w:rPr><w:rStyle w:val="FootnoteReference"/></w:rPr><w:footnoteReference w:id="20"/></w:r>"#,
            r#"<w:r><w:t>。同じ段落にもう一つ</w:t></w:r>"#,
            r#"<w:r><w:rPr><w:rStyle w:val="FootnoteReference"/></w:rPr><w:footnoteReference w:id="21"/></w:r>"#,
            r#"<w:r><w:t>。</w:t></w:r></w:p>"#,
        ))
    }

    /// 印は**元の位置**へ返る。段落の頭へ寄せてはいけない —
    /// 脚注は「どの語に付いた注か」が意味そのものなので、
    /// 数式で使った控え(anchors)の作法はここでは使えない
    #[test]
    fn footnote_marks_return_to_their_original_place() {
        let (doc, _) = parse_document_xml(&two_marks());
        let out = write_document_xml(&doc);
        let positions = |s: &str| out.find(s).unwrap_or_else(|| panic!("{s} が無い: {out}"));
        assert!(positions("本文の一つ目です") < positions(r#"w:id="20""#), "一つ目の印が前へ出た");
        assert!(positions(r#"w:id="20""#) < positions("同じ段落にもう一つ"), "一つ目の印が後ろへ流れた");
        assert!(positions("同じ段落にもう一つ") < positions(r#"w:id="21""#), "二つ目の印が前へ出た");
    }

    /// The mark of a note keeps what its run says and the character style of the file, whose id
    /// is `a6` or the like in a Japanese Word; bold was lost, and the style's id was replaced by
    /// one the file may not have. A size set for a paragraph that holds only a picture in the
    /// line goes to the run of the picture, which says how high the line is
    #[test]
    fn note_marks_and_picture_runs_keep_what_is_set_for_them() {
        let (mut doc, _) = parse_document_xml(concat!(
            r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>字</w:t></w:r>"#,
            r#"<w:r><w:rPr><w:rStyle w:val="a6"/><w:b/></w:rPr><w:footnoteReference w:id="2"/></w:r></w:p></w:body></w:document>"#));
        for p in doc.paragraphs_mut() {
            p.src = None;
        }
        let out = write_document_xml(&doc);
        assert!(out.contains(r#"<w:rStyle w:val="a6"/><w:b/>"#) && out.contains(r#"<w:footnoteReference w:id="2"/>"#), "{out}");
        let run = r#"<w:r><w:rPr><w:noProof/><w:lang w:val="ja-JP"/></w:rPr><w:drawing/></w:r>"#;
        assert_eq!(crate::write::sized_drawing(run, Some(9.0)), run.replace("<w:lang", r#"<w:sz w:val="18"/><w:lang"#));
        assert_eq!(crate::write::sized_drawing(run, None), run);
        let own = run.replace("<w:lang", r#"<w:sz w:val="24"/><w:lang"#);
        assert_eq!(crate::write::sized_drawing(&own, Some(12.0)), own);
    }

    /// **id は振り直さない。** 書き手ごとに番号の付け方が違い
    /// (pandoc は 20 番台、LibreOffice は 2 番台)、
    /// footnotes.xml 側と番号で繋がっているので、振り直すと切れる
    #[test]
    fn footnote_ids_come_back_verbatim() {
        let (doc, _) = parse_document_xml(&two_marks());
        let out = write_document_xml(&doc);
        assert!(out.contains(r#"w:id="20""#) && out.contains(r#"w:id="21""#),
            "id が変わった: {out}");
        assert_eq!(out.matches("<w:footnoteReference").count(), 2, "印の数が変わった");
    }

    /// 印の run は**字を持たない**。本文の字としては数えない
    #[test]
    fn a_mark_does_not_become_body_text() {
        let (doc, _) = parse_document_xml(&two_marks());
        assert_eq!(doc.body_text(), "本文の一つ目です。同じ段落にもう一つ。",
            "印が本文の字に混ざった: {:?}", doc.body_text());
        let p = doc.paragraphs().next().unwrap();
        assert_eq!(p.runs.iter().filter(|r| r.fmt.footnote.is_some()).count(), 2,
            "印の run が2つ無い");
    }

    /// 文末脚注は脚注と別の札で返る(混ぜると別物になる)
    #[test]
    fn endnotes_come_back_as_endnotes() {
        let xml = body(r#"<w:p><w:r><w:t>本文</w:t></w:r><w:r><w:endnoteReference w:id="7"/></w:r></w:p>"#);
        let (doc, _) = parse_document_xml(&xml);
        let p = doc.paragraphs().next().unwrap();
        assert!(p.runs.iter().any(|r| r.fmt.footnote.as_ref().is_some_and(|f| f.endnote)),
            "文末脚注の印になっていない");
        let out = write_document_xml(&doc);
        assert!(out.contains("<w:endnoteReference"), "脚注に化けた: {out}");
        assert!(!out.contains("<w:footnoteReference"), "脚注も出た: {out}");
    }

    /// 二度往復しても増えも減りもしない
    #[test]
    fn footnote_marks_are_stable_over_two_round_trips() {
        let (doc, _) = parse_document_xml(&two_marks());
        let once = write_document_xml(&doc);
        let (doc2, _) = parse_document_xml(&once);
        let twice = write_document_xml(&doc2);
        assert_eq!(twice.matches("<w:footnoteReference").count(), 2,
            "二度目で印が増減した: {twice}");
        assert_eq!(doc2.body_text(), "本文の一つ目です。同じ段落にもう一つ。");
    }

    /// id の無い印は指す先が引けない。**作り話をせず落として報告する**
    #[test]
    fn a_mark_without_an_id_is_dropped_and_reported() {
        let xml = body(r#"<w:p><w:r><w:t>本文</w:t></w:r><w:r><w:footnoteReference/></w:r></w:p>"#);
        let (doc, rep) = parse_document_xml(&xml);
        assert!(doc.paragraphs().next().unwrap().runs.iter()
            .all(|r| r.fmt.footnote.is_none()), "id が無いのに印を作った");
        assert!(rep.unsupported.iter().any(|(n, _)| n.contains("id が無く")),
            "落としたのに報告していない: {:?}", rep.unsupported);
    }

    #[test]
    fn endnote_marks_are_logged_too() {
        let xml = body(r#"<w:p><w:r><w:endnoteReference w:id="2"/></w:r></w:p>"#);
        let (_, rep) = parse_document_xml(&xml);
        assert!(
            rep.unsupported.iter().any(|(n, _)| n.contains("脚注")),
            "文末脚注の印を黙って落とした: {:?}",
            rep.unsupported
        );
    }

    /// 節が2つある文書。模型は1つしか持てないので、保存で片方が消える。
    /// **消えること自体は直せていない** — 黙って消さないことだけを守る。
    #[test]
    fn the_second_section_break_is_logged() {
        let sect = r#"<w:sectPr><w:pgSz w:w="11906" w:h="16838"/></w:sectPr>"#;
        let xml = body(&format!(
            r#"<w:p><w:pPr>{sect}</w:pPr></w:p><w:p><w:r><w:t>次の節</w:t></w:r></w:p>{sect}"#
        ));
        let (_, rep) = parse_document_xml(&xml);
        assert!(
            rep.unsupported.iter().any(|(n, _)| n.contains("節の区切り")),
            "2つ目の節を黙って捨てた: {:?}",
            rep.unsupported
        );
    }

    /// 数式は原文を控えて保存で返す。**組版はしないが、失いもしない。**
    /// 帳簿には出し続ける(読めてはいないので)が、
    /// **もう起きない損(平文になる)を書いてはいけない。**
    #[test]
    fn equations_are_logged() {
        let xml = body(
            r#"<w:p><m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"><m:r><m:t>E=mc</m:t></m:r></m:oMath></w:p>"#,
        );
        let (doc, rep) = parse_document_xml(&xml);
        let note = rep
            .unsupported
            .iter()
            .find(|(n, _)| n.contains("数式"))
            .map(|(n, _)| n.clone())
            .unwrap_or_else(|| panic!("数式を黙って通した: {:?}", rep.unsupported));
        assert!(
            !note.contains("平文"),
            "もう起きない損を帳簿が言い続けている: {note}"
        );
        assert!(
            write_document_xml(&doc).contains("E=mc"),
            "保存で数式が失われた"
        );
    }

    /// **空の段落 `<w:p/>`。** Word が中身の無い段落をこの形で書く。
    /// Start の枝にしか目が無いと丸ごと落ちる — xlsx の sheetView と同じ形の穴。
    /// 2026-08-10、他人の docx(ONLYOFFICE の試験文書)で 76 段落中 28 個がこれだった。
    #[test]
    fn an_empty_paragraph_reads_in_self_closing_form_too() {
        let xml = body(
            r#"<w:p><w:r><w:t>上</w:t></w:r></w:p><w:p/><w:p><w:r><w:t>下</w:t></w:r></w:p>"#,
        );
        let (doc, _) = parse_document_xml(&xml);
        assert_eq!(doc.paragraphs().count(), 3, "空行が落ちた(段落の番号がずれる)");
        assert_eq!(doc.body_text(), "上\n\n下", "空行が本文に出ない");
    }

    #[test]
    fn an_empty_paragraph_with_attributes_still_reads() {
        // Word は改訂の印を属性で付けたまま自己完結の形にする
        let xml = body(r#"<w:p w:rsidR="00A1"/><w:p><w:r><w:t>本文</w:t></w:r></w:p>"#);
        let (doc, _) = parse_document_xml(&xml);
        assert_eq!(doc.paragraphs().count(), 2, "属性が付くと見落とす");
    }

    #[test]
    fn an_empty_paragraph_inside_a_table_cell_reads() {
        let xml = body(
            r#"<w:tbl><w:tr><w:tc><w:p/><w:p><w:r><w:t>中</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"#,
        );
        let (doc, _) = parse_document_xml(&xml);
        let t = doc.tables().next().expect("表が無い");
        assert_eq!(t.rows[0][0].paragraphs.len(), 2, "セルの中の空行が落ちた");
    }

    /// 空の段落は**保存でも残る**(往復して数が変わらない)。
    #[test]
    fn an_empty_paragraph_survives_a_round_trip() {
        let xml = body(r#"<w:p><w:r><w:t>上</w:t></w:r></w:p><w:p/><w:p/><w:p><w:r><w:t>下</w:t></w:r></w:p>"#);
        let (doc, _) = parse_document_xml(&xml);
        let mut buf = Vec::new();
        write(&doc, Cursor::new(&mut buf)).unwrap();
        let (back, _) = read(Cursor::new(&buf)).unwrap();
        assert_eq!(back.paragraphs().count(), 4, "保存で空行が詰まった");
        assert_eq!(back.body_text(), "上\n\n\n下");
    }

    #[test]
    fn no_footnotes_leaves_the_log_empty() {
        let xml = body(
            r#"<w:p><w:r><w:t>ただの本文</w:t></w:r></w:p><w:sectPr><w:pgSz w:w="11906" w:h="16838"/></w:sectPr>"#,
        );
        let (_, rep) = parse_document_xml(&xml);
        assert!(rep.is_lossless(), "何も無いのに帳簿が立った: {:?}", rep.unsupported);
    }
}





#[cfg(test)]
mod note_fmt_tests {

    fn fmt(settings: &str) -> (typeset::NoteNumFmt, typeset::NoteNumFmt) {
        use std::io::{Cursor, Write};
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let o: zip::write::FileOptions<'_, ()> = Default::default();
        let mut put = |n: &str, d: &[u8]| {
            zip.start_file(n, o).unwrap();
            zip.write_all(d).unwrap();
        };
        put("[Content_Types].xml", br#"<Types xmlns="ct"/>"#);
        put("_rels/.rels", br#"<Relationships xmlns="r"/>"#);
        put("word/document.xml",
            r#"<w:document xmlns:w="x"><w:body><w:p><w:r><w:t>ほ</w:t></w:r></w:p></w:body></w:document>"#.as_bytes());
        let s = format!(r#"<w:settings xmlns:w="x">{settings}</w:settings>"#);
        put("word/settings.xml", s.as_bytes());
        let z = zip.finish().unwrap().into_inner();
        let (d, _) = crate::read(Cursor::new(z)).unwrap();
        (d.footnote_fmt, d.endnote_fmt)
    }

    /// **docx の既定を知っているのは読み手。** settings が黙っていれば
    /// 脚注は算用数字、**文末脚注はローマ数字の小文字**(Word も LibreOffice もそう)
    #[test]
    fn silent_settings_make_endnotes_roman() {
        let (f, e) = fmt("");
        assert_eq!(f, typeset::NoteNumFmt::Decimal);
        assert_eq!(e, typeset::NoteNumFmt::LowerRoman, "文末脚注の既定が算用数字になっている");
    }

    /// 実物(both-notes.docx)がこの形で書いていた
    #[test]
    fn reads_the_number_format_from_settings() {
        let (f, e) = fmt(concat!(
            r#"<w:footnotePr><w:numFmt w:val="decimal"/></w:footnotePr>"#,
            r#"<w:endnotePr><w:numFmt w:val="lowerRoman"/></w:endnotePr>"#,
        ));
        assert_eq!(f, typeset::NoteNumFmt::Decimal);
        assert_eq!(e, typeset::NoteNumFmt::LowerRoman);
    }

    /// **札の中の numFmt だけを見る。** 文書には他にも numFmt があるので、
    /// 範囲を切らずに探すと隣の設定を拾う
    #[test]
    fn does_not_pick_up_the_neighbouring_setting() {
        let (f, e) = fmt(concat!(
            r#"<w:footnotePr><w:numFmt w:val="upperLetter"/></w:footnotePr>"#,
            r#"<w:endnotePr><w:numFmt w:val="decimal"/></w:endnotePr>"#,
        ));
        assert_eq!(f, typeset::NoteNumFmt::UpperLetter, "脚注が隣を拾った");
        assert_eq!(e, typeset::NoteNumFmt::Decimal, "文末脚注が隣を拾った");
    }
}


/// 脚注を**新しく作る**(部品ごと書き出す)。
///
/// 読み込んだ注は原本の部品がそのまま持ち越されるので触らない。
/// 足したぶんだけ、`footnotes.xml`・`[Content_Types]` の宣言・
/// `document.xml.rels` の関係を用意する。**この3つは揃っていないと
/// Word が注を出さない**(部品だけあっても、宣言や関係が無ければ無視される)
#[cfg(test)]
mod add_note_tests {
    use std::io::{Cursor, Read, Write};

    /// 注を1つも持たない素の docx(手で組む。現物には依らせない)
    fn plain_docx() -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let o: zip::write::FileOptions<'_, ()> = Default::default();
        let mut put = |n: &str, d: &[u8]| {
            zip.start_file(n, o).unwrap();
            zip.write_all(d).unwrap();
        };
        put("[Content_Types].xml",
            br#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/></Types>"#);
        put("_rels/.rels", br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"/>"#);
        put("word/_rels/document.xml.rels",
            br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"/>"#);
        put("word/document.xml",
            r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>ほんぶん</w:t></w:r></w:p></w:body></w:document>"#.as_bytes());
        zip.finish().unwrap().into_inner()
    }

    fn parts(z: &[u8], name: &str) -> Option<String> {
        let mut a = zip::ZipArchive::new(Cursor::new(z.to_vec())).ok()?;
        let mut f = a.by_name(name).ok()?;
        let mut s = String::new();
        f.read_to_string(&mut s).ok()?;
        Some(s)
    }

    /// 脚注を足して保存する。**3つ揃って初めて Word が出す**
    #[test]
    fn adding_a_footnote_to_a_document_without_notes_creates_the_parts() {
        let src = plain_docx();
        let (mut doc, _) = crate::read(Cursor::new(&src)).unwrap();
        let body = typeset::Paragraph {
            runs: vec![typeset::Run { text: "足した脚注の文章。".into(), size_pt: Some(9.0),
                                      font: None, fmt: Default::default() }],
            line_spacing: 1.0,
            ..Default::default()
        };
        let fr = doc.add_footnote(false, vec![body]);
        // 本文の末尾に印を置く
        if let Some(typeset::Block::Para(p)) = doc.blocks.last_mut() {
            p.runs.push(typeset::Run {
                text: String::new(), size_pt: Some(10.5), font: None,
                fmt: typeset::CharFormat { footnote: Some(fr.clone()), ..Default::default() },
            });
        }
        let mut out = Vec::new();
        crate::write_with(&doc, Some(Cursor::new(&src)), Cursor::new(&mut out)).unwrap();

        // 1) 部品そのもの
        let fx = parts(&out, "word/footnotes.xml").expect("footnotes.xml が無い");
        assert!(fx.contains("足した脚注の文章。"), "脚注の文章が入っていない: {fx}");
        // **仕切り線が無いと Word は注を出さない**
        assert!(fx.contains(r#"w:type="separator""#), "仕切り線の定義が無い: {fx}");
        assert!(fx.contains(r#"w:type="continuationSeparator""#), "続きの仕切りが無い: {fx}");
        // 2) 宣言
        let ct = parts(&out, "[Content_Types].xml").unwrap();
        assert!(ct.contains("/word/footnotes.xml"), "宣言が無い: {ct}");
        // 3) 関係
        let rels = parts(&out, "word/_rels/document.xml.rels").unwrap();
        assert!(rels.contains("footnotes.xml"), "関係が無い: {rels}");
        // 本文の印
        let dx = parts(&out, "word/document.xml").unwrap();
        assert!(dx.contains("<w:footnoteReference"), "本文に印が無い: {dx}");

        // 読み直して戻ること
        let (back, _) = crate::read(Cursor::new(&out)).unwrap();
        assert_eq!(back.footnotes.len(), 1, "読み直せない");
        let t: String = back.footnotes[0].paragraphs.iter()
            .flat_map(|p| p.runs.iter().map(|r| r.text.as_str())).collect();
        assert_eq!(t, "足した脚注の文章。");
    }

    /// **既にある注を壊さない。** 原本の部品には仕切り線や、こちらが
    /// 模型に持っていない書式が入っている。丸ごと作り直すと失う
    #[test]
    fn adding_to_existing_footnotes_keeps_the_originals() {
        // 注を1つ持つ docx を組む
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let o: zip::write::FileOptions<'_, ()> = Default::default();
        {
            let mut put = |n: &str, d: &[u8]| {
                zip.start_file(n, o).unwrap();
                zip.write_all(d).unwrap();
            };
            put("[Content_Types].xml", br#"<Types xmlns="ct"/>"#);
            put("_rels/.rels", br#"<Relationships xmlns="r"/>"#);
            put("word/_rels/document.xml.rels", br#"<Relationships xmlns="r"/>"#);
            put("word/document.xml",
                r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>本</w:t></w:r><w:r><w:footnoteReference w:id="2"/></w:r></w:p></w:body></w:document>"#.as_bytes());
            put("word/footnotes.xml",
                concat!(
                    r#"<w:footnotes xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">"#,
                    r#"<w:footnote w:type="separator" w:id="-1"><w:p><w:r><w:separator/></w:r></w:p></w:footnote>"#,
                    r#"<w:footnote w:id="2"><w:p><w:r><w:t>もとからの脚注</w:t></w:r></w:p></w:footnote>"#,
                    r#"</w:footnotes>"#).as_bytes());
        }
        let src = zip.finish().unwrap().into_inner();

        let (mut doc, _) = crate::read(Cursor::new(&src)).unwrap();
        assert_eq!(doc.footnotes.len(), 1, "もとの注が読めていない");
        let fr = doc.add_footnote(false, vec![typeset::Paragraph {
            runs: vec![typeset::Run { text: "あとから足した".into(), size_pt: Some(9.0),
                                      font: None, fmt: Default::default() }],
            line_spacing: 1.0,
            ..Default::default()
        }]);
        // **id は取られている番号を避ける。** 仕切りが -1、もとの注が 2
        assert_ne!(fr.id, "2", "既にある注と同じ id を選んだ");
        assert_ne!(fr.id, "-1", "仕切り線と同じ id を選んだ");

        let mut out = Vec::new();
        crate::write_with(&doc, Some(Cursor::new(&src)), Cursor::new(&mut out)).unwrap();
        let fx = parts(&out, "word/footnotes.xml").unwrap();
        assert!(fx.contains("もとからの脚注"), "もとの注が消えた: {fx}");
        assert!(fx.contains("あとから足した"), "足した注が入っていない: {fx}");
        assert!(fx.contains(r#"w:type="separator""#), "仕切り線が消えた: {fx}");

        let (back, _) = crate::read(Cursor::new(&out)).unwrap();
        assert_eq!(back.footnotes.len(), 2, "読み直すと数が合わない");
    }

    /// 注を足していない文書は**部品を1バイトも触らない**(今までどおり)
    #[test]
    fn adding_nothing_leaves_the_parts_alone() {
        let src = plain_docx();
        let (doc, _) = crate::read(Cursor::new(&src)).unwrap();
        let mut out = Vec::new();
        crate::write_with(&doc, Some(Cursor::new(&src)), Cursor::new(&mut out)).unwrap();
        assert!(parts(&out, "word/footnotes.xml").is_none(),
            "注を足していないのに部品ができた");
        let ct = parts(&out, "[Content_Types].xml").unwrap();
        assert!(!ct.contains("footnotes.xml"), "要らない宣言が入った: {ct}");
    }
}

/// **テンプレートを docx に通す**(2026-08-18)。本文には見た目を焼き付けず、
/// `styles.xml` の側にスタイル定義として入れる。
#[cfg(test)]
mod through_template {
    use super::*;
    use typeset::{Block, Document, Paragraph, ParaStyle, Run};

    fn heading_doc() -> Document {
        let mut d = Document::plain("本文です");
        d.blocks.push(Block::Para(Paragraph {
            style: ParaStyle::Heading(1),
            runs: vec![Run { text: "章の題".into(), size_pt: None, font: None,
                             fmt: Default::default() }],
            ..Default::default()
        }));
        d.blocks.push(Block::Para(Paragraph {
            style_id: Some("註記".into()),
            runs: vec![Run { text: "気をつけて".into(), size_pt: None, font: None,
                             fmt: Default::default() }],
            ..Default::default()
        }));
        d
    }

    fn write_out(th: Option<&typeset::theme::Theme>) -> Vec<u8> {
        let mut out = Vec::new();
        crate::write_with_theme(&heading_doc(), None::<Cursor<Vec<u8>>>, th,
                                Cursor::new(&mut out)).unwrap();
        out
    }

    fn parts(zipbytes: &[u8], name: &str) -> Option<String> {
        let mut z = zip::ZipArchive::new(Cursor::new(zipbytes.to_vec())).ok()?;
        let mut f = z.by_name(name).ok()?;
        let mut s = String::new();
        f.read_to_string(&mut s).ok()?;
        Some(s)
    }

    #[test]
    fn the_heading_look_goes_into_the_style_definition() {
        let th = typeset::theme::default_theme();
        let s = parts(&write_out(Some(&th)), "word/styles.xml").unwrap();
        // 既定のテンプレートの「見出し1」は 16pt の太字
        assert!(s.contains(r#"w:styleId="Heading1""#), "見出し1 が Heading1 にならない: {s}");
        assert!(s.contains(r#"<w:sz w:val="32"/>"#), "16pt が入らない: {s}");
        assert!(s.contains(r#"<w:outlineLvl w:val="0"/>"#), "見出しの段が入らない: {s}");
        // Word の組み込みと同じ物だと見てもらうための名前
        assert!(s.contains(r#"<w:name w:val="heading 1"/>"#), "組み込みの名前でない: {s}");
    }

    #[test]
    fn the_user_name_becomes_the_style_name() {
        let th = typeset::theme::default_theme();
        let s = parts(&write_out(Some(&th)), "word/styles.xml").unwrap();
        // 「註記」は本家 AsciiDoc の書き方。役割の固定名ではないので日本語のまま
        assert!(s.contains(r#"w:styleId="註記""#), "註記 が styleId にならない: {s}");
        assert!(s.contains(r#"w:fill="FFF6E0""#), "註記の背景色が入らない: {s}");
    }

    #[test]
    fn the_look_is_not_baked_into_the_body() {
        let th = typeset::theme::default_theme();
        let d = parts(&write_out(Some(&th)), "word/document.xml").unwrap();
        // 見出しは pStyle で名乗るだけ。大きさも太字も本文の側には出さない
        assert!(d.contains(r#"w:val="Heading1""#), "pStyle が無い: {d}");
        assert!(!d.contains(r#"<w:sz w:val="32"/>"#), "本文に大きさが焼き付いた: {d}");
    }

    #[test]
    /// **テンプレートを渡さなくても、同梱の既定が入ります**(2026-08-26
    /// 発注者「初期設定ができていないのでは」)。前は最小の6スタイルだけで、
    /// 既定の書体も大きさも入っていませんでした。それでは開く機械ごとに
    /// 見た目が変わります。
    fn the_bundled_default_is_used_when_no_template_is_given() {
        // **言語を名乗ります。** 下で 10.5pt と ja-JP を直に見ているので、
        // 機械の設定まかせだと、言語を設定していない機械で落ちます
        // (2026-08-30 から、どれも無ければ en です)
        typeset::font::set_default_language("ja");
        let s = parts(&write_out(None), "word/styles.xml").unwrap();
        assert!(s.contains(r#"w:styleId="Heading1""#), "見出しが無い: {s}");
        assert!(s.contains("註記"), "同梱の既定のスタイルが入らない: {s}");
        // **書体と大きさが styles.xml に入っていること** — ここが穴でした
        assert!(s.contains("<w:docDefaults>"), "文書の既定が無い: {s}");
        assert!(s.contains(r#"<w:sz w:val="21"/>"#), "10.5pt が入らない: {s}");
        assert!(s.contains(r#"w:eastAsia="ja-JP""#), "言語が入らない: {s}");
        // **書体はテーマ参照**(名指しではない)。役ごとに変えるためです
        assert!(s.contains("minorEastAsia"), "本文がテーマを見ていない: {s}");
    }

    /// **タイトルはゴシック、本文は明朝、コードは等幅**(2026-08-26 発注者)。
    ///
    /// 一度は書体を1つだけ名指ししました。それでは役ごとに変えられません。
    /// Word も OnlyOffice もテーマ参照で書いていて、そちらが正しい形でした。
    #[test]
    fn the_three_roles_have_their_own_fonts() {
        typeset::font::set_default_language("ja");
        let out = write_out(None);
        let s = parts(&out, "word/styles.xml").unwrap();
        let t = parts(&out, "word/theme/theme1.xml").expect("テーマの部品が無い");

        // 役の参照
        assert!(s.contains("minorEastAsia"), "本文が minor を見ていない: {s}");
        for sid in ["Title", "Heading1"] {
            let i = s.find(&format!(r#"w:styleId="{sid}""#)).unwrap_or_else(|| panic!("{sid} が無い"));
            let j = s[i..].find("</w:style>").expect("閉じが無い");
            assert!(s[i..i + j].contains("majorEastAsia"), "{sid} が major を見ていない");
        }
        // テーマの中身 — タイトルはゴシック、本文は明朝
        let font_of = |role: &str| {
            let i = t.find(&format!("<a:{role}Font>")).expect("役が無い");
            let j = t[i..].find(&format!("</a:{role}Font>")).expect("閉じが無い");
            t[i..i + j].to_string()
        };
        assert!(font_of("major").contains("ゴシック"), "タイトルがゴシックでない");
        assert!(font_of("minor").contains("明朝"), "本文が明朝でない");
        // コードは等幅。スタイルが名指しします(役ではありません)
        let i = s.find(r#"w:styleId="等幅""#).expect("等幅が無い");
        let j = s[i..].find("</w:style>").expect("閉じが無い");
        assert!(s[i..i + j].contains("Mono"), "コードが等幅でない: {}", &s[i..i + j]);

        // **部品と関係が対で入っていること。** 片方だけだと Word が
        // テーマを解けず、役の分けが黙って効かなくなります
        let rels = parts(&out, "word/_rels/document.xml.rels").unwrap();
        assert!(rels.contains("theme/theme1.xml"), "テーマへの関係が無い: {rels}");
        let ct = parts(&out, "[Content_Types].xml").unwrap();
        assert!(ct.contains("/word/theme/theme1.xml"), "テーマが目録に無い: {ct}");
    }

    /// The font table goes with the theme: part, relationship and content type.
    /// Without the Mincho's Windows name in it, Word set the body in Yu Gothic.
    #[test]
    fn a_new_document_has_a_font_table_with_the_other_names() {
        typeset::font::set_default_language("ja");
        let out = write_out(None);
        let f = parts(&out, "word/fontTable.xml").expect("no font table");
        assert!(f.contains(r#"<w:altName w:val="BIZ UDP明朝 Medium"/>"#), "{f}");
        let rels = parts(&out, "word/_rels/document.xml.rels").unwrap();
        assert_eq!(rels.matches("/fontTable\"").count(), 1, "{rels}");
        let ct = parts(&out, "[Content_Types].xml").unwrap();
        assert!(ct.contains("/word/fontTable.xml"), "{ct}");

        // Saving it again keeps the one font table; it does not add a second
        let mut again = Vec::new();
        crate::write_with_theme(&heading_doc(), Some(Cursor::new(out.clone())), None,
                                Cursor::new(&mut again)).unwrap();
        assert!(parts(&again, "word/fontTable.xml").is_some(), "the font table was dropped");
        let rels = parts(&again, "word/_rels/document.xml.rels").unwrap();
        assert_eq!(rels.matches("/fontTable\"").count(), 1, "{rels}");
    }

    /// A template replaces the original's styles and theme: one of each in
    /// the zip, one relationship of each type, and the original's
    /// `styles2.xml` gone with its relationship and content type. Carrying
    /// the original's theme over as well put two `word/theme/theme1.xml` in
    /// the zip and the save failed (2026-10-12)
    #[test]
    fn a_template_replaces_the_original_styles_and_theme() {
        typeset::font::set_default_language("ja");
        let first = write_out(None);
        // Rename the styles part, as the Cabinet Office's document_4 has it
        let mut z = zip::ZipArchive::new(Cursor::new(first)).unwrap();
        let mut orig = Vec::new();
        {
            let mut w = zip::ZipWriter::new(Cursor::new(&mut orig));
            for i in 0..z.len() {
                let mut f = z.by_index(i).unwrap();
                let mut s = String::new();
                f.read_to_string(&mut s).unwrap();
                let name = f.name().replace("word/styles.xml", "word/styles2.xml");
                let s = s.replace("Target=\"styles.xml\"", "Target=\"styles2.xml\"")
                    .replace("/word/styles.xml\"", "/word/styles2.xml\"");
                w.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
                std::io::Write::write_all(&mut w, s.as_bytes()).unwrap();
            }
            w.finish().unwrap();
        }
        let mut out = Vec::new();
        crate::write_with_theme(&heading_doc(), Some(Cursor::new(orig)),
                                Some(&typeset::theme::default_theme()),
                                Cursor::new(&mut out)).expect("the save failed");
        let names: Vec<String> = {
            let z = zip::ZipArchive::new(Cursor::new(out.clone())).unwrap();
            z.file_names().map(String::from).collect()
        };
        assert_eq!(names.iter().filter(|n| *n == "word/theme/theme1.xml").count(), 1, "{names:?}");
        assert!(!names.iter().any(|n| n == "word/styles2.xml"), "{names:?}");
        let rels = parts(&out, "word/_rels/document.xml.rels").unwrap();
        assert_eq!(rels.matches("/styles\"").count(), 1, "{rels}");
        assert_eq!(rels.matches("/theme\"").count(), 1, "{rels}");
        assert!(rels.contains("Target=\"styles.xml\""), "{rels}");
        let ct = parts(&out, "[Content_Types].xml").unwrap();
        assert!(!ct.contains("styles2.xml"), "{ct}");
    }

    /// A paragraph's `w:autoSpaceDE` / `w:autoSpaceDN` is read and written
    /// back; a style's is inherited by a paragraph that does not say
    #[test]
    fn auto_space_is_read_inherited_and_written_back() {
        let mut d = typeset::Document::plain("2026年8月");
        if let Some(typeset::Block::Para(p)) = d.blocks.first_mut() {
            p.auto_space_de = Some(false);
            p.auto_space_dn = Some(false);
        }
        let mut out = Vec::new();
        crate::write(&d, Cursor::new(&mut out)).unwrap();
        let x = parts(&out, "word/document.xml").unwrap();
        assert!(x.contains(r#"<w:autoSpaceDE w:val="0"/><w:autoSpaceDN w:val="0"/>"#), "{x}");
        let (back, _) = crate::read(Cursor::new(out)).unwrap();
        let p = back.paragraphs().next().unwrap();
        assert_eq!((p.auto_space_de, p.auto_space_dn), (Some(false), Some(false)));
    }

    /// **用紙は必ず入ります。**
    ///
    /// 前は指定が無ければ `sectPr` ごと書かず、読む機械の既定に落ちて
    /// いました — 英語圏の Word なら Letter です。同じファイルが国に
    /// よって違う紙に組まれます。
    #[test]
    fn a_new_document_always_names_its_paper() {
        // **言語を名乗ります。** 用紙は言語で変わります(2026-08-30 から
        // アメリカ英語はレター)。名乗らないと、言語を替える試験と並んだ
        // ときだけ落ちます
        let _lock = typeset::font::lang_lock();
        typeset::font::set_default_language("ja");
        let d = parts(&write_out(None), "word/document.xml").unwrap();
        assert!(d.contains(r#"<w:pgSz w:w="11906" w:h="16838"/>"#), "A4 が入らない: {d}");
        // 余白 20mm = 1134 twip。教師(Word の空)の 25.4mm ではなく、
        // writer の決め済みの既定に揃えます
        assert!(d.contains(r#"w:left="1134""#), "余白 20mm が入らない: {d}");
    }

    /// 渡したテンプレートは、同梱の既定より強い
    #[test]
    fn a_given_template_wins_over_the_bundled_one() {
        let mut th = typeset::theme::default_theme();
        th.font = Some("ＭＳ 明朝".into());
        let s = parts(&write_out(Some(&th)), "word/styles.xml").unwrap();
        assert!(s.contains("ＭＳ 明朝"), "渡した書体が入らない: {s}");
        assert!(!s.contains("BIZ UD"), "既定の書体で上書きされた: {s}");
    }
}

#[cfg(test)]
mod default_font_tests {
    use std::io::{Cursor, Write};

    /// docDefaults を持つ最小の docx。styles と theme を差し替えられる
    fn docx(styles: &str, theme: Option<&str>) -> Vec<u8> {
        docx_set(styles, theme, None)
    }

    /// The same, with a settings.xml. `w:themeFontLang` lives there
    fn docx_set(styles: &str, theme: Option<&str>, settings: Option<&str>) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let o: zip::write::FileOptions<'_, ()> = Default::default();
        let mut put = |n: &str, d: &[u8]| {
            zip.start_file(n, o).unwrap();
            zip.write_all(d).unwrap();
        };
        put("[Content_Types].xml", br#"<Types xmlns="ct"><Default Extension="xml" ContentType="application/xml"/></Types>"#);
        put("_rels/.rels", br#"<Relationships xmlns="r"/>"#);
        put("word/document.xml", r#"<w:document xmlns:w="x"><w:body><w:p><w:r><w:t>本文</w:t></w:r></w:p></w:body></w:document>"#.as_bytes());
        put("word/styles.xml", styles.as_bytes());
        if let Some(t) = theme {
            put("word/theme/theme1.xml", t.as_bytes());
        }
        if let Some(t) = settings {
            put("word/settings.xml", t.as_bytes());
        }
        zip.finish().unwrap().into_inner()
    }

    /// python-docx の既定の形: rFonts はテーマ名だけで、直後に言語の指定が並ぶ
    const PYDOCX_STYLES: &str = r#"<w:styles xmlns:w="x"><w:docDefaults><w:rPrDefault><w:rPr>
        <w:rFonts w:asciiTheme="minorHAnsi" w:eastAsiaTheme="minorEastAsia" w:hAnsiTheme="minorHAnsi" w:cstheme="minorBidi"/>
        <w:sz w:val="22"/><w:lang w:val="en-US" w:eastAsia="en-US" w:bidi="ar-SA"/>
        </w:rPr></w:rPrDefault></w:docDefaults></w:styles>"#;

    #[test]
    fn the_en_us_language_is_not_mistaken_for_a_font() {
        // w:lang の w:eastAsia="en-US" を書体として拾っていた。
        // theme1.xml が無ければ書体は「指定なし」— en-US ではない
        let src = docx(PYDOCX_STYLES, None);
        let (doc, _) = crate::read(Cursor::new(&src)).unwrap();
        assert_eq!(doc.font, None, "言語の札を書体として読んだ: {:?}", doc.font);
    }

    /// A docx with the given styles and body, for the tests of the default language
    fn docx_with_body(styles: &str, body: &str) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let o: zip::write::FileOptions<'_, ()> = Default::default();
        let mut put = |n: &str, d: &[u8]| {
            zip.start_file(n, o).unwrap();
            zip.write_all(d).unwrap();
        };
        put("[Content_Types].xml", br#"<Types xmlns="ct"><Default Extension="xml" ContentType="application/xml"/></Types>"#);
        put("_rels/.rels", br#"<Relationships xmlns="r"/>"#);
        put("word/document.xml", format!(r#"<w:document xmlns:w="x"><w:body>{body}</w:body></w:document>"#).as_bytes());
        put("word/styles.xml", styles.as_bytes());
        zip.finish().unwrap().into_inner()
    }

    /// A step of the indent is an indent of the paragraph's own: it wins over the one of its style,
    /// on the page as in the saved file
    #[test]
    fn a_step_of_the_indent_wins_over_the_style() {
        let styles = r#"<w:style w:type="paragraph" w:styleId="a9"><w:name w:val="List Paragraph"/><w:pPr><w:ind w:left="840"/></w:pPr></w:style>"#;
        let mut d = crate::read(std::io::Cursor::new(docx_with_body(styles, r#"<w:p><w:pPr><w:pStyle w:val="a9"/></w:pPr><w:r><w:t>x</w:t></w:r></w:p>"#))).expect("not read").0;
        let shown = |d: &typeset::Document| typeset::theme::compose(d, &typeset::theme::default_theme()).paragraphs().next().unwrap().left_twips;
        assert_eq!(shown(&d), 840);
        d.paragraphs_mut().next().unwrap().indent = 1;
        assert_eq!(shown(&d), 420);
        let mut out = std::io::Cursor::new(Vec::new());
        crate::write(&d, &mut out).unwrap();
        assert_eq!(shown(&crate::read(std::io::Cursor::new(out.into_inner())).unwrap().0), 420);
    }

    /// An empty paragraph has the look of its mark (`w:pPr/w:rPr`): its list number shows it, and what
    /// is typed goes on in it. After Enter at the end of a heading the line spacing is the one of the
    /// style, and a link does not go on
    #[test]
    fn an_empty_paragraph_has_the_look_of_its_mark() {
        let styles = r#"<w:style w:type="paragraph" w:default="1" w:styleId="a"><w:name w:val="Normal"/></w:style><w:style w:type="paragraph" w:styleId="1"><w:name w:val="heading 1"/><w:next w:val="a"/></w:style><w:style w:type="character" w:styleId="L"><w:name w:val="Hyperlink"/><w:rPr><w:u w:val="single"/></w:rPr></w:style>"#;
        let body = r#"<w:p><w:pPr><w:rPr><w:b/><w:u w:val="single"/></w:rPr></w:pPr></w:p><w:p><w:pPr><w:pStyle w:val="1"/></w:pPr><w:r><w:t>head</w:t></w:r></w:p>"#;
        let mut d = crate::read(std::io::Cursor::new(docx_with_body(styles, body))).expect("not read").0;
        let empty = |d: &typeset::Document, k: usize| d.paragraphs().nth(k).unwrap().clone();
        let f = &empty(&d, 0).runs[0].fmt;
        assert!(f.bold && f.underline);
        // Enter behind the heading
        d.splice_text(5, 5, "\n");
        assert_eq!((empty(&d, 2).line_spacing, empty(&d, 2).style), (0.0, typeset::ParaStyle::Body));
        // Enter behind a link
        d.splice_text(6, 6, "link");
        for p in d.paragraphs_mut() {
            for r in p.runs.iter_mut().filter(|r| r.text == "link") {
                (r.fmt.link, r.fmt.style_id) = (Some("https://example.com/".into()), Some("L".into()));
            }
        }
        d.splice_text(10, 10, "\n");
        let f = &empty(&d, 3).runs[0].fmt;
        assert_eq!((&f.link, &f.style_id), (&None, &None));
    }

    /// The text of the first field result of a docx after the fields are updated at a Wednesday
    fn date_field_result(styles: &str, run_props: &str, para_props: &str) -> String {
        let body = format!(
            r#"<w:p>{para_props}<w:r><w:fldChar w:fldCharType="begin"/></w:r>
            <w:r><w:instrText xml:space="preserve"> DATE \@ "dddd" </w:instrText></w:r>
            <w:r><w:fldChar w:fldCharType="separate"/></w:r>
            <w:r>{run_props}<w:t>x</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r></w:p>"#
        );
        let (mut doc, _) = crate::read(Cursor::new(&docx_with_body(styles, &body))).unwrap();
        // 2026-11-04 is a Wednesday
        let now = typeset::FieldTime { year: 2026, month: 11, day: 4, hour: 9, minute: 0, second: 0, weekday: 3 };
        doc.update_fields(&now);
        let typeset::Block::Para(p) = &doc.blocks[0] else { panic!() };
        let sp = p.field_spans();
        p.text_between(sp[0].from, sp[0].to)
    }

    /// **The default language** (`w:docDefaults/w:rPrDefault/w:rPr/w:lang`, ECMA-376 17.3.2.20)
    /// reaches a run that says no language: the names of a date follow it
    #[test]
    fn the_default_language_gives_the_names_of_a_date() {
        let ja = |val: &str| format!(r#"<w:styles xmlns:w="x"><w:docDefaults><w:rPrDefault><w:rPr>
            <w:lang w:val="{val}" w:eastAsia="ja-JP" w:bidi="ar-SA"/></w:rPr></w:rPrDefault></w:docDefaults></w:styles>"#);
        let src = docx(&ja("ja-JP"), None);
        let (doc, _) = crate::read(Cursor::new(&src)).unwrap();
        assert_eq!(doc.lang_default.val.as_deref(), Some("ja-JP"));
        assert_eq!(doc.lang_default.east_asia.as_deref(), Some("ja-JP"));
        assert_eq!(doc.lang_default.bidi.as_deref(), Some("ar-SA"));
        assert_eq!(date_field_result(&ja("ja-JP"), "", ""), "水曜日");
        // A run states its language itself: it wins, `en-US` included
        assert_eq!(date_field_result(&ja("ja-JP"), r#"<w:rPr><w:lang w:val="en-US"/></w:rPr>"#, ""), "Wednesday");
        assert_eq!(date_field_result(&ja("en-US"), r#"<w:rPr><w:lang w:val="ja-JP"/></w:rPr>"#, ""), "水曜日");
        // The default of English is English
        assert_eq!(date_field_result(&ja("en-US"), "", ""), "Wednesday");
    }

    /// The language of a style comes before the default, and a character style before the
    /// paragraph style
    #[test]
    fn the_language_of_a_style_comes_before_the_default() {
        let styles = r#"<w:styles xmlns:w="x"><w:docDefaults><w:rPrDefault><w:rPr>
            <w:lang w:val="en-US"/></w:rPr></w:rPrDefault></w:docDefaults>
            <w:style w:type="paragraph" w:styleId="Jp"><w:name w:val="Jp"/><w:rPr><w:lang w:val="ja-JP"/></w:rPr></w:style>
            <w:style w:type="paragraph" w:styleId="Jp2"><w:name w:val="Jp2"/><w:basedOn w:val="Jp"/></w:style>
            <w:style w:type="character" w:styleId="En"><w:name w:val="En"/><w:rPr><w:lang w:val="en-GB"/></w:rPr></w:style>
            </w:styles>"#;
        let pj = r#"<w:pPr><w:pStyle w:val="Jp"/></w:pPr>"#;
        assert_eq!(date_field_result(styles, "", pj), "水曜日");
        // Through the style it is based on
        assert_eq!(date_field_result(styles, "", r#"<w:pPr><w:pStyle w:val="Jp2"/></w:pPr>"#), "水曜日");
        // A character style over the paragraph style
        assert_eq!(date_field_result(styles, r#"<w:rPr><w:rStyle w:val="En"/></w:rPr>"#, pj), "Wednesday");
        // And no style: the default
        assert_eq!(date_field_result(styles, "", ""), "Wednesday");
    }

    /// The default language of a docx is written again with the styles of a new file
    #[test]
    fn the_default_language_is_written() {
        let styles = r#"<w:styles xmlns:w="x"><w:docDefaults><w:rPrDefault><w:rPr>
            <w:lang w:val="ja-JP" w:eastAsia="ja-JP" w:bidi="ar-SA"/></w:rPr></w:rPrDefault></w:docDefaults></w:styles>"#;
        let (doc, _) = crate::read(Cursor::new(&docx(styles, None))).unwrap();
        // Without the file it came from, the styles are made again
        let mut out = Cursor::new(Vec::new());
        crate::write(&doc, &mut out).unwrap();
        let (back, _) = crate::read(Cursor::new(out.into_inner())).unwrap();
        assert_eq!(back.lang_default, doc.lang_default);
        // With the file, the styles are carried over
        let src = docx(styles, None);
        let mut out = Cursor::new(Vec::new());
        crate::write_with(&doc, Some(Cursor::new(&src)), &mut out).unwrap();
        let (back, _) = crate::read(Cursor::new(out.into_inner())).unwrap();
        assert_eq!(back.lang_default, doc.lang_default);
    }

    /// **文書の既定の字の色**(`w:docDefaults/w:rPrDefault/w:rPr/w:color`。
    /// ECMA-376 17.3.2.6)。どのスタイルも色を言わない run に届きます。
    /// Word の要旨の型紙は `595959` と書いていて、本文が黒で出ていました
    /// (2026-09-21)
    #[test]
    fn the_document_default_colour_is_read() {
        let styles = r#"<w:styles xmlns:w="x"><w:docDefaults><w:rPrDefault><w:rPr>
            <w:color w:val="595959" w:themeColor="text1" w:themeTint="A6"/><w:sz w:val="22"/>
            </w:rPr></w:rPrDefault></w:docDefaults></w:styles>"#;
        let src = docx(styles, None);
        let (doc, _) = crate::read(Cursor::new(&src)).unwrap();
        assert_eq!(doc.color.as_deref(), Some("595959"), "文書の既定の色が読めていない");
    }

    /// The document's default indents (`w:pPrDefault/w:pPr/w:ind`, ECMA-376
    /// 17.3.1.12). Word's non-fiction template indents the first line of
    /// every body paragraph by 36pt there (2026-10-17)
    #[test]
    fn the_document_default_indents_are_read() {
        let styles = r#"<w:styles xmlns:w="x"><w:docDefaults><w:pPrDefault><w:pPr>
            <w:spacing w:after="160"/><w:ind w:left="100" w:right="200" w:firstLine="720"/>
            </w:pPr></w:pPrDefault></w:docDefaults></w:styles>"#;
        let src = docx(styles, None);
        let (doc, _) = crate::read(Cursor::new(&src)).unwrap();
        assert_eq!(doc.ind_default.first_line_twips, Some(720));
        assert_eq!(doc.ind_default.left_twips, Some(100));
        assert_eq!(doc.ind_default.right_twips, Some(200));
        let styles = r#"<w:styles xmlns:w="x"><w:docDefaults><w:pPrDefault><w:pPr>
            <w:ind w:left="360" w:hanging="360"/></w:pPr></w:pPrDefault></w:docDefaults></w:styles>"#;
        let src = docx(styles, None);
        let (doc, _) = crate::read(Cursor::new(&src)).unwrap();
        assert_eq!(doc.ind_default.first_line_twips, Some(-360));
    }

    /// `w:val="auto"` は「色を言わない」ので持ち越しません
    #[test]
    fn an_auto_document_colour_is_not_kept() {
        let styles = r#"<w:styles xmlns:w="x"><w:docDefaults><w:rPrDefault><w:rPr>
            <w:color w:val="auto"/></w:rPr></w:rPrDefault></w:docDefaults></w:styles>"#;
        let src = docx(styles, None);
        let (doc, _) = crate::read(Cursor::new(&src)).unwrap();
        assert_eq!(doc.color, None, "auto を色として読んだ: {:?}", doc.color);
    }

    /// A style's `w:color w:val="auto"` is kept as the automatic colour, so
    /// it can stop the document's default (Word's engagement card)
    #[test]
    fn a_styles_auto_colour_is_read() {
        let styles = r#"<w:styles xmlns:w="x"><w:docDefaults><w:rPrDefault><w:rPr>
            <w:color w:val="FFFFFF"/></w:rPr></w:rPrDefault></w:docDefaults>
            <w:style w:type="paragraph" w:default="1" w:styleId="a2"><w:name w:val="Normal"/>
            <w:rPr><w:color w:val="auto"/></w:rPr></w:style></w:styles>"#;
        let src = docx(styles, None);
        let (doc, _) = crate::read(Cursor::new(&src)).unwrap();
        let s = doc.styles.iter().find(|s| s.id == "a2").expect("no Normal style");
        assert!(s.look.color_auto && s.look.color.is_none(), "{:?}", s.look);
    }

    #[test]
    fn theme_font_names_resolve_through_theme1() {
        let theme = r#"<a:theme xmlns:a="x"><a:fontScheme name="Office">
            <a:majorFont><a:latin typeface="Calibri Light"/><a:ea typeface=""/></a:majorFont>
            <a:minorFont><a:latin typeface="Calibri"/><a:ea typeface="游明朝"/></a:minorFont>
            </a:fontScheme></a:theme>"#;
        let src = docx(PYDOCX_STYLES, Some(theme));
        let (doc, _) = crate::read(Cursor::new(&src)).unwrap();
        assert_eq!(doc.font.as_deref(), Some("游明朝"), "テーマの日本語書体を引けない");
    }

    /// Office の既定のテーマは `<a:ea typeface=""/>` が空で、書体を
    /// `script="Jpan"` の表で持ちます
    const JPAN_THEME: &str = r#"<a:theme xmlns:a="x"><a:fontScheme name="Office">
            <a:minorFont><a:latin typeface="Cambria"/><a:ea typeface=""/><a:cs typeface=""/>
            <a:font script="Jpan" typeface="ＭＳ 明朝"/>
            </a:minorFont></a:fontScheme></a:theme>"#;

    #[test]
    fn the_japanese_font_also_resolves_via_the_script_table() {
        // どの `a:font` を取るかは `w:themeFontLang w:eastAsia` が言います
        // (ECMA-376 17.15.1.88)
        let set = r#"<w:settings xmlns:w="x"><w:themeFontLang w:val="en-US" w:eastAsia="ja-JP"/></w:settings>"#;
        let src = docx_set(PYDOCX_STYLES, Some(JPAN_THEME), Some(set));
        let (doc, _) = crate::read(Cursor::new(&src)).unwrap();
        assert_eq!(doc.font.as_deref(), Some("ＭＳ 明朝"), "Jpan の表を見ていない");
    }

    /// `w:themeFontLang` が東アジアの言語を言わない文書では、空の `<a:ea>` は
    /// `script="Jpan"` へ落ちません。Word の小冊子の型紙(`22568a97`)が
    /// この形で、Word は本文をぜんぶ欧文の書体で描きます(2026-09-21)
    #[test]
    fn without_an_east_asian_theme_language_the_script_table_is_not_used() {
        let set = r#"<w:settings xmlns:w="x"><w:themeFontLang w:val="en-US" w:bidi="ar-SA"/></w:settings>"#;
        let src = docx_set(PYDOCX_STYLES, Some(JPAN_THEME), Some(set));
        let (doc, _) = crate::read(Cursor::new(&src)).unwrap();
        assert_eq!(doc.font.as_deref(), Some("Cambria"), "東アジアの言語が無いのに Jpan を取った");
    }

    #[test]
    fn an_empty_theme_japanese_font_falls_back_to_latin() {
        let theme = r#"<a:theme xmlns:a="x"><a:fontScheme name="Office">
            <a:minorFont><a:latin typeface="Calibri"/><a:ea typeface=""/></a:minorFont>
            </a:fontScheme></a:theme>"#;
        let src = docx(PYDOCX_STYLES, Some(theme));
        let (doc, _) = crate::read(Cursor::new(&src)).unwrap();
        assert_eq!(doc.font.as_deref(), Some("Calibri"), "欧文の書体にも落ちない");
    }

    #[test]
    fn a_directly_written_font_still_reads() {
        let styles = r#"<w:styles xmlns:w="x"><w:docDefaults><w:rPrDefault><w:rPr>
            <w:rFonts w:ascii="Century" w:eastAsia="ＭＳ 明朝"/>
            <w:lang w:val="en-US" w:eastAsia="en-US"/>
            </w:rPr></w:rPrDefault></w:docDefaults></w:styles>"#;
        let src = docx(styles, None);
        let (doc, _) = crate::read(Cursor::new(&src)).unwrap();
        assert_eq!(doc.font.as_deref(), Some("ＭＳ 明朝"), "eastAsia の直書きが読めない");
    }
}

/// **自作スタイルは見た目を持てる**(2026-08-27。読み物のスタイルの回が
/// これ待ちでした)。前は名前だけで、字の色も大きさも持たせられません
/// でした。
#[cfg(test)]
mod own_style_look {
    use std::io::Cursor;

    fn write_out(doc: &typeset::Document) -> Vec<u8> {
        let mut buf = Cursor::new(Vec::new());
        crate::write(doc, &mut buf).expect("書けない");
        buf.into_inner()
    }

    fn styles_of(bytes: &[u8]) -> String {
        let mut z = zip::ZipArchive::new(Cursor::new(bytes.to_vec())).expect("zip でない");
        let mut f = z.by_name("word/styles.xml").expect("styles.xml が無い");
        let mut s = String::new();
        std::io::Read::read_to_string(&mut f, &mut s).expect("読めない");
        s
    }

    fn made(look: typeset::StyleLook) -> String {
        let mut d = typeset::Document::default();
        d.styles_new.push(typeset::StyleInfo {
            id: "注記".into(),
            name: "注記".into(),
            kind: "paragraph".into(),
            look,
            ..Default::default()
        });
        styles_of(&write_out(&d))
    }

    fn body_of(s: &str) -> String {
        let i = s.find(r#"w:styleId="注記""#).expect("自作スタイルが無い");
        let j = s[i..].find("</w:style>").expect("閉じが無い");
        s[i..i + j].to_string()
    }

    #[test]
    fn a_style_carries_its_look() {
        let s = made(typeset::StyleLook {
            bold: Some(true),
            color: Some("9C2B2B".into()),
            size_pt: Some(9.0),
            fill: Some("FFF0F0".into()),
            ..Default::default()
        });
        let b = body_of(&s);
        assert!(b.contains("<w:b/>"), "太字が入らない: {b}");
        assert!(b.contains(r#"<w:color w:val="9C2B2B"/>"#), "色が入らない: {b}");
        assert!(b.contains(r#"<w:sz w:val="18"/>"#), "9pt が入らない: {b}");
        assert!(b.contains(r#"w:fill="FFF0F0""#), "塗りが入らない: {b}");
    }

    /// **三択を守ります。** 言っていない物は書きません — 元になるスタイル
    /// から受け継ぐという意味です。`false` は「わざわざ切る」で別の意味です。
    #[test]
    fn saying_nothing_is_not_the_same_as_saying_off() {
        let quiet = body_of(&made(typeset::StyleLook::default()));
        assert!(!quiet.contains("<w:rPr>"), "何も言っていないのに rPr が出た: {quiet}");

        let off = body_of(&made(typeset::StyleLook { bold: Some(false), ..Default::default() }));
        assert!(off.contains(r#"<w:b w:val="0"/>"#), "切ったことが書かれない: {off}");
    }
}

/// **ページに貼り付く図形が docx を往復する。**
///
/// 2026-08-29 発注者「docx の図形をやって」。書いた物がそのまま読み戻せ
/// ないと、開いて直して保存するたびに形が痩せます。
#[test]
fn shapes_survive_a_round_trip() {
    let mut doc = typeset::adoc::parse("= 題\n\n本文です。\n").expect("読めない");
    doc.shapes = vec![typeset::DocShape {
        page: 0,
        x_mm: 25.0,
        y_mm: 80.0,
        w_mm: 40.0,
        h_mm: 25.0,
        look: book::SheetShape {
            kind: "roundRect".into(),
            fill: Some("DDE7F0".into()),
            line: Some("2E5A87".into()),
            line_w: 2.25,
            alpha: 0.5,
            rot: 20.0,
            shadow: true,
            text: Some("往復".into()),
            ..Default::default()
        },
        z: 0, boxed: None }];
    // 保存の前に、そのページの段落へ結び付けます(paper がやる仕事です)。
    // ここでは1ページ目なので、1つ目の段落へ手で入れます
    if let Some(typeset::Block::Para(p)) = doc.blocks.first_mut() {
        p.anchors.push(crate::shape_anchor_run(&doc.shapes[0].clone(), 9000));
    }
    let first_shape = doc.shapes[0].clone();
    doc.shapes.clear();

    let mut buf = std::io::Cursor::new(Vec::new());
    crate::write(&doc, &mut buf).expect("書けない");
    buf.set_position(0);
    let (closing_kind, _) = crate::read(buf).expect("読めない");

    assert_eq!(closing_kind.shapes.len(), 1, "図形が読み戻せていない");
    let a = &closing_kind.shapes[0];
    assert_eq!(a.page, first_shape.page);
    assert!((a.x_mm - first_shape.x_mm).abs() < 0.01, "x が違う: {}", a.x_mm);
    assert!((a.y_mm - first_shape.y_mm).abs() < 0.01, "y が違う: {}", a.y_mm);
    assert!((a.w_mm - first_shape.w_mm).abs() < 0.01, "幅が違う: {}", a.w_mm);
    assert_eq!(a.look.kind, first_shape.look.kind);
    assert_eq!(a.look.fill, first_shape.look.fill);
    assert_eq!(a.look.line, first_shape.look.line);
    assert!((a.look.line_w - first_shape.look.line_w).abs() < 0.01, "線の太さ");
    assert!((a.look.alpha - first_shape.look.alpha).abs() < 0.01, "濃さ");
    assert!((a.look.rot - first_shape.look.rot).abs() < 0.5, "回転");
    assert!(a.look.shadow, "影が消えた");
    // **タグごと拾わない。** `<w:txbxContent>` 自身が `<w:t` で始まるので、
    // 探し始める場所を間違えると `<w:p><w:r><w:t …>往復` が入ります
    assert_eq!(a.look.text.as_deref(), Some("往復"), "図形の中の文字");
}

#[cfg(test)]
mod check_field_tests {
    use super::*;
    use typeset::{Document, Sdt, SdtKind};

    fn doc_with(kind: SdtKind, text: &str) -> Document {
        let mut d = Document::plain(&format!("同意: {text}"));
        let end = "同意: ".len() + text.len();
        d.apply_char_format("同意: ".len()..end, |f| {
            f.sdt = Some(Box::new(Sdt { kind, alias: "同意".into(), ..Default::default() }))
        });
        d
    }

    /// チェックの欄は w14:checkbox で書き、開き直しても種類が残る。
    /// 入っているかは欄の字(☑)で決める
    #[test]
    fn a_checkbox_is_written_as_w14_checkbox_and_comes_back() {
        let d = doc_with(SdtKind::Checkbox, "☑");
        let out = write_document_xml(&d);
        assert!(out.contains("<w14:checkbox>"), "w14:checkbox が無い: {out}");
        assert!(out.contains(r#"<w14:checked w14:val="1"/>"#), "入の印が無い: {out}");
        assert!(out.contains(r#"xmlns:w14="#), "w14 の宣言が無い: {out}");
        assert!(out.contains(r#"mc:Ignorable="w14""#), "mc:Ignorable が無い: {out}");
        let off = write_document_xml(&doc_with(SdtKind::Checkbox, "☐"));
        assert!(off.contains(r#"<w14:checked w14:val="0"/>"#), "切の印が無い: {off}");

        let mut buf = Vec::new();
        write(&d, Cursor::new(&mut buf)).unwrap();
        let (back, _) = read(Cursor::new(&buf)).unwrap();
        let p = back.paragraphs().next().unwrap();
        let r = p.runs.iter().find(|r| r.fmt.sdt.is_some()).expect("欄が無い");
        assert_eq!(r.fmt.sdt.as_ref().unwrap().kind, SdtKind::Checkbox);
        assert_eq!(r.text, "☑", "欄の字が変わった");
    }

    /// ラジオは Word に無いので、w14:checkbox + tag「jo:radio」で書く。
    /// 読み戻すとラジオのまま(tag と checkbox のどちらが先でも)
    #[test]
    fn a_radio_button_round_trips_as_a_tagged_checkbox() {
        let d = doc_with(SdtKind::Radio, "☐");
        let out = write_document_xml(&d);
        assert!(out.contains(r#"<w:tag w:val="jo:radio"/>"#), "jo:radio の印が無い: {out}");
        assert!(out.contains("<w14:checkbox>"), "w14:checkbox が無い: {out}");
        let (back, _) = parse_document_xml(&out);
        let p = back.paragraphs().next().unwrap();
        let r = p.runs.iter().find(|r| r.fmt.sdt.is_some()).expect("欄が無い");
        assert_eq!(r.fmt.sdt.as_ref().unwrap().kind, SdtKind::Radio, "ラジオがチェックに化けた");
        // tag が checkbox より後に来る並びでも同じ
        let swapped = out.replace(
            r#"<w:tag w:val="jo:radio"/>"#, "",
        ).replace("</w14:checkbox>", r#"</w14:checkbox><w:tag w:val="jo:radio"/>"#);
        let (back2, _) = parse_document_xml(&swapped);
        let r2 = back2.paragraphs().next().unwrap().runs.iter()
            .find(|r| r.fmt.sdt.is_some()).cloned().expect("欄が無い");
        assert_eq!(r2.fmt.sdt.unwrap().kind, SdtKind::Radio);
    }
}

#[cfg(test)]
mod track_date_tests {


    /// UNIX 時刻から日時の字を組む計算(閏年をまたぐ値で見る)
    #[test]
    fn unix_seconds_become_iso_text() {
        assert_eq!(crate::write::iso_from_unix(0), "1970-01-01T00:00:00Z");
        assert_eq!(crate::write::iso_from_unix(1788352496), "2026-09-02T12:34:56Z");
        assert_eq!(crate::write::iso_from_unix(951782400), "2000-02-29T00:00:00Z");
    }
    // ---- OMML を LaTeX に読む(2026-09-02)-------------------------------
    //
    // 原文は LibreOffice に StarMath の式を docx へ書かせた物です。**手で
    // 書いた OMML では確かめません** — 属性の付き方も入れ子も本物と違い、
    // 通ったつもりで実物が落ちるからです。

    /// 数式1つ分の骨組みに、Word と同じ `w:rPr` を挟んだ字を作る
    fn m_r(t: &str) -> String {
        format!(
            r#"<m:r><w:rPr><w:rFonts w:ascii="Cambria Math" w:hAnsi="Cambria Math"/></w:rPr><m:t xml:space="preserve">{t}</m:t></m:r>"#
        )
    }

    #[test]
    fn omml_fractions_and_powers() {
        // 分数 (a+b)/c
        let x = format!(
            "<m:oMath><m:f><m:num>{}{}{}</m:num><m:den>{}</m:den></m:f></m:oMath>",
            m_r("a"), m_r("+"), m_r("b"), m_r("c")
        );
        assert_eq!(typeset::omml::to_latex(&x).as_deref(), Some("\\frac{a+b}{c}"));

        // 上付き a^2。1文字は中括弧で包まない
        let x = format!(
            "<m:oMath><m:sSup><m:e>{}</m:e><m:sup>{}</m:sup></m:sSup></m:oMath>",
            m_r("a"), m_r("2")
        );
        assert_eq!(typeset::omml::to_latex(&x).as_deref(), Some("a^2"));
    }

    #[test]
    fn omml_limits_of_a_sum() {
        // 総和。演算子は m:chr で来る
        let x = format!(
            "<m:oMath><m:nary><m:naryPr><m:chr m:val=\"∑\"/></m:naryPr><m:sub>{}{}{}</m:sub><m:sup>{}</m:sup><m:e>{}</m:e></m:nary></m:oMath>",
            m_r("i"), m_r("="), m_r("1"), m_r("n"), m_r("i")
        );
        assert_eq!(typeset::omml::to_latex(&x).as_deref(), Some("\\sum_{i=1}^ni"));
    }

    #[test]
    fn omml_brackets_come_from_the_properties() {
        let x = format!(
            "<m:oMath><m:d><m:dPr><m:begChr m:val=\"(\"/><m:endChr m:val=\")\"/></m:dPr><m:e><m:f><m:num>{}</m:num><m:den>{}</m:den></m:f></m:e></m:d></m:oMath>",
            m_r("a"), m_r("b")
        );
        assert_eq!(
            typeset::omml::to_latex(&x).as_deref(),
            Some("\\left( \\frac{a}{b} \\right)")
        );
    }

    /// 関数の名前は `m:fName` の底まで見る。`\lim` は中括弧で包まない —
    /// 包むと LaTeX が下付きを右へ回してしまう
    #[test]
    fn omml_names_of_functions() {
        let x = format!(
            "<m:oMath><m:func><m:fName><m:limLow><m:e>{}</m:e><m:lim>{}{}{}</m:lim></m:limLow></m:fName><m:e>{}</m:e></m:func></m:oMath>",
            m_r("lim"), m_r("x"), m_r("→"), m_r("0"), m_r("f")
        );
        assert_eq!(
            typeset::omml::to_latex(&x).as_deref(),
            Some("\\lim_{x\\to 0} f")
        );
    }

    /// `m:nor`(普通の字)は `\text{}` に入れる。入れないと日本語が組めない
    #[test]
    fn omml_japanese_becomes_text() {
        let x = format!(
            r#"<m:oMath><m:r><m:rPr><m:lit/><m:nor/></m:rPr><w:rPr><w:rFonts w:ascii="Cambria Math"/></w:rPr><m:t xml:space="preserve">面積</m:t></m:r>{}</m:oMath>"#,
            m_r("=")
        );
        assert_eq!(typeset::omml::to_latex(&x).as_deref(), Some("\\text{面積}="));

        // 印が無い日本語も組めないので `\text{}` へ。続く分はまとめる
        let x = format!("<m:oMath>{}</m:oMath>", m_r("面積"));
        assert_eq!(typeset::omml::to_latex(&x).as_deref(), Some("\\text{面積}"));
    }

    /// 読んだ docx の段落に、組める形(LaTeX)の数式が載る
    #[test]
    fn omml_is_read_into_the_paragraph() {
        let x = format!(
            "<w:p><w:r><w:t>面積は</w:t></w:r><m:oMath><m:sSup><m:e>{}</m:e><m:sup>{}</m:sup></m:sSup></m:oMath></w:p>",
            m_r("r"), m_r("2")
        );
        let xml = format!(
            r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"><w:body>{x}</w:body></w:document>"#
        );
        let (doc, _) = crate::parse_document_xml(&xml);
        let p = doc.paragraphs().next().unwrap();
        let im = p.images.iter().find(|i| i.tex.is_some()).expect("数式が載っていない");
        assert_eq!(im.tex.as_deref(), Some("r^2"));
        assert!(im.bytes.is_empty(), "読んだ時点で絵にしてはいけない");
        // 原文の控えも残る(保存で返すのはこちら)
        assert_eq!(p.anchors.len(), 1, "数式の原文を控えていない");
    }

}

/// **節ごとの頁番号の始まり**(`w:pgNumType w:start`、ECMA-376 17.6.12)
mod page_number_tests {
    use std::io::{Cursor, Write};

    /// 2 つの節を持つ docx。2 つめは番号を 0 から始める
    fn docx_with_two_sections() -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let o: zip::write::FileOptions<'_, ()> = Default::default();
        let mut put = |n: &str, d: &[u8]| {
            zip.start_file(n, o).unwrap();
            zip.write_all(d).unwrap();
        };
        put("[Content_Types].xml", br#"<Types xmlns="ct"><Default Extension="xml" ContentType="application/xml"/></Types>"#);
        put("_rels/.rels", br#"<Relationships xmlns="r"/>"#);
        put(
            "word/document.xml",
            br#"<w:document xmlns:w="x"><w:body>
<w:p><w:pPr><w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgNumType w:start="0"/></w:sectPr></w:pPr><w:r><w:t>cover</w:t></w:r></w:p>
<w:p><w:r><w:t>body</w:t></w:r></w:p>
<w:sectPr><w:pgSz w:w="11906" w:h="16838"/></w:sectPr>
</w:body></w:document>"#,
        );
        put("word/styles.xml", br#"<w:styles xmlns:w="x"/>"#);
        zip.finish().unwrap().into_inner()
    }

    #[test]
    fn a_section_can_say_which_number_its_first_page_carries() {
        let src = docx_with_two_sections();
        let (doc, _) = crate::read(Cursor::new(&src)).unwrap();
        let hf = doc.sect_hf.values().next().expect("節のヘッダーが読めない");
        assert_eq!(hf.page_start, Some(0), "w:pgNumType w:start が読めていない");
        assert_eq!(doc.page_start, None, "言っていない節に番号の始まりが付いた");
    }
}

/// **Bookmarks keep their exact places** (ECMA-376 17.13.6.1, 17.13.6.2) and
/// internal links keep their anchors (17.16.22).
///
/// The text a bookmark covers is compared before and after saving, which says
/// more than counting the elements.
#[cfg(test)]
mod bookmark_place_tests {
    use super::*;

    const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

    fn wrap(body: &str) -> String {
        format!(r#"<w:document xmlns:w="{W}"><w:body>{body}</w:body></w:document>"#)
    }

    /// The `word/document.xml` a document is saved as
    fn saved_xml(d: &typeset::Document) -> String {
        let mut buf = Cursor::new(Vec::new());
        crate::write(d, &mut buf).expect("write");
        let mut z = zip::ZipArchive::new(Cursor::new(buf.into_inner())).unwrap();
        let mut s = String::new();
        z.by_name("word/document.xml").unwrap().read_to_string(&mut s).unwrap();
        s
    }

    /// Reads a body, saves it, reads the saved XML again
    fn round(body: &str) -> (typeset::Document, String, typeset::Document) {
        let (d, _) = crate::read::parse_document_xml(&wrap(body));
        let xml = saved_xml(&d);
        let (d2, _) = crate::read::parse_document_xml(&xml);
        (d, xml, d2)
    }

    /// name → the text between the start and the end, with a newline at the
    /// end of each paragraph and a tab for `w:tab`; and the order the marks
    /// stand in, as "S:name" and "E:name"
    fn coverage(xml: &str) -> (std::collections::BTreeMap<String, String>, Vec<String>) {
        use quick_xml::events::Event;
        let mut r = quick_xml::Reader::from_str(xml);
        let mut open: Vec<(String, String, String)> = Vec::new(); // (id, name, text)
        let mut done = std::collections::BTreeMap::new();
        let mut order = Vec::new();
        let mut in_t = false;
        loop {
            match r.read_event() {
                Ok(Event::Eof) | Err(_) => break,
                Ok(Event::Start(e)) | Ok(Event::Empty(e)) => {
                    let n = e.local_name().as_ref().to_vec();
                    let at = |k: &str| e.attributes().flatten()
                        .find(|a| a.key.local_name().as_ref() == k.as_bytes())
                        .map(|a| String::from_utf8_lossy(&a.value).to_string());
                    match n.as_slice() {
                        b"bookmarkStart" => {
                            let name = at("name").unwrap();
                            order.push(format!("S:{name}"));
                            open.push((at("id").unwrap(), name, String::new()));
                        }
                        b"bookmarkEnd" => {
                            let id = at("id").unwrap();
                            if let Some(i) = open.iter().position(|o| o.0 == id) {
                                let (_, name, text) = open.remove(i);
                                order.push(format!("E:{name}"));
                                done.insert(name, text);
                            }
                        }
                        b"t" => in_t = true,
                        b"tab" => open.iter_mut().for_each(|o| o.2.push('\t')),
                        _ => {}
                    }
                }
                Ok(Event::Text(t)) if in_t => {
                    let s = t.unescape().unwrap_or_default().to_string();
                    open.iter_mut().for_each(|o| o.2.push_str(&s));
                }
                Ok(Event::End(e)) => match e.local_name().as_ref() {
                    b"t" => in_t = false,
                    b"p" => open.iter_mut().for_each(|o| o.2.push('\n')),
                    _ => {}
                },
                _ => {}
            }
        }
        (done, order)
    }

    fn check(body: &str, want: &[(&str, &str)]) -> (typeset::Document, String) {
        let (d, xml, d2) = round(body);
        let (before, order0) = coverage(&wrap(body));
        let (after, order1) = coverage(&xml);
        for (name, text) in want {
            assert_eq!(before.get(*name).map(String::as_str), Some(*text), "the fixture: {name}");
            assert_eq!(after.get(*name).map(String::as_str), Some(*text), "after saving: {name}\n{xml}");
        }
        assert_eq!(before, after, "the text the bookmarks cover changed\n{xml}");
        assert_eq!(order0, order1, "the marks changed their order\n{xml}");
        // Reading what was written gives the same marks
        let (again, order2) = coverage(&saved_xml(&d2));
        assert_eq!(again, before);
        assert_eq!(order2, order0);
        (d, xml)
    }

    #[test]
    fn a_bookmark_inside_a_run_keeps_its_exact_range() {
        let body = r#"<w:p><w:r><w:t>ab</w:t></w:r><w:bookmarkStart w:id="1" w:name="mid"/><w:r><w:t>cd</w:t></w:r><w:bookmarkEnd w:id="1"/><w:r><w:t>ef</w:t></w:r></w:p>"#;
        let (d, _) = check(body, &[("mid", "cd")]);
        let p = d.paragraphs().next().unwrap();
        // The marks stand at bytes 2 and 4, inside the paragraph
        let m: Vec<(bool, usize, typeset::MarkPlace)> = p.bookmarks.iter().map(|m| (m.start, m.off, m.place)).collect();
        assert_eq!(m, vec![(true, 2, typeset::MarkPlace::In), (false, 4, typeset::MarkPlace::In)]);
    }

    #[test]
    fn a_bookmark_inside_one_run_is_cut_out_of_it() {
        // The mark is in the middle of a run's text: it is made by the app, not by a file
        let mut d = typeset::Document::plain("abcdef");
        assert!(d.add_bookmark_range("mid", 2, 4));
        let xml = saved_xml(&d);
        let (cov, _) = coverage(&xml);
        assert_eq!(cov.get("mid").map(String::as_str), Some("cd"), "{xml}");
    }

    #[test]
    fn marks_between_paragraphs_stay_between_them() {
        // The heading anchor of Pandoc: the start before the paragraph, the end after it
        let body = r#"<w:bookmarkStart w:id="0" w:name="head"/><w:p><w:r><w:t>見出し</w:t></w:r></w:p><w:bookmarkEnd w:id="0"/><w:p><w:r><w:t>本文</w:t></w:r></w:p>"#;
        let (d, xml) = check(body, &[("head", "見出し\n")]);
        // Nothing went into the paragraph
        assert!(xml.contains("<w:bookmarkStart w:id=\"1\" w:name=\"head\"/><w:p>"), "{xml}");
        assert!(xml.contains("</w:p><w:bookmarkEnd w:id=\"1\"/>"), "{xml}");
        // The start is before the first paragraph, and the end, which waited for
        // the block after it, is before the second
        let ps: Vec<&typeset::Paragraph> = d.paragraphs().collect();
        assert_eq!((ps[0].bookmarks[0].start, ps[0].bookmarks[0].place), (true, typeset::MarkPlace::Before));
        assert_eq!((ps[1].bookmarks[0].start, ps[1].bookmarks[0].place), (false, typeset::MarkPlace::Before));
    }

    #[test]
    fn a_bookmark_over_several_paragraphs() {
        let body = r#"<w:p><w:r><w:t>一</w:t></w:r></w:p><w:p><w:r><w:t>二</w:t></w:r><w:bookmarkStart w:id="3" w:name="span"/><w:r><w:t>三</w:t></w:r></w:p><w:p><w:r><w:t>四</w:t></w:r></w:p><w:p><w:r><w:t>五</w:t></w:r><w:bookmarkEnd w:id="3"/><w:r><w:t>六</w:t></w:r></w:p>"#;
        let (d, _) = check(body, &[("span", "三\n四\n五")]);
        assert_eq!(d.bookmark_text("span").as_deref(), Some("三\n四\n五"));
    }

    #[test]
    fn the_hidden_bookmarks_are_kept_and_the_displaced_attribute_is_not_written() {
        let body = r#"<w:p><w:bookmarkStart w:id="0" w:name="_Toc1" w:displacedByCustomXml="next"/><w:r><w:t>a</w:t></w:r><w:bookmarkEnd w:id="0" w:displacedByCustomXml="prev"/></w:p><w:p><w:bookmarkStart w:id="1" w:name="_GoBack"/><w:bookmarkEnd w:id="1"/><w:r><w:t>b</w:t></w:r></w:p>"#;
        let (_, xml) = check(body, &[("_Toc1", "a"), ("_GoBack", "")]);
        // The block-level content control the attribute pointed at is not written either
        assert!(xml.contains(r#"w:name="_Toc1"/>"#), "{xml}");
        assert!(xml.contains(r#"<w:bookmarkEnd w:id="1"/>"#), "{xml}");
        assert!(!xml.contains("displacedByCustomXml"), "{xml}");
    }

    #[test]
    fn a_page_break_before_the_end_of_a_section_is_written_as_a_break_in_its_paragraph() {
        // A page break and then a paragraph that ends a continuous section, as the
        // Microsoft novel template has before each chapter. Word ignores
        // `w:pageBreakBefore` on the paragraph that holds the `w:sectPr` (checked with
        // Word 16.0.20527, 2026-11-04), so the break must stand in the paragraph itself
        let body = r#"<w:p><w:r><w:t>a</w:t></w:r></w:p><w:p><w:r><w:br w:type="page"/></w:r></w:p><w:p><w:pPr><w:sectPr><w:type w:val="continuous"/><w:pgSz w:w="11906" w:h="16838"/></w:sectPr></w:pPr></w:p><w:p><w:r><w:t>b</w:t></w:r></w:p>"#;
        let (d, xml, d2) = round(body);
        assert!(d.paragraphs().any(|p| p.page_break_before && p.sect.is_some()), "the fixture");
        let sect_para = &xml[xml.find("<w:sectPr").map(|i| xml[..i].rfind("<w:p>").unwrap()).unwrap()..];
        let sect_para = &sect_para[..sect_para.find("</w:p>").unwrap()];
        assert!(!sect_para.contains("pageBreakBefore"), "{sect_para}");
        assert!(sect_para.contains(r#"<w:br w:type="page"/>"#), "{sect_para}");
        // Read again, a page break in an empty paragraph starts the next paragraph on a
        // new page, as it does in a file from Word
        assert!(d2.paragraphs().any(|p| p.page_break_before), "{xml}");
    }

    #[test]
    fn marks_between_the_rows_and_the_cells_of_a_table() {
        // _GoBack at the end of a row, the end of a bookmark after the last row,
        // the start before the first paragraph of a cell
        let body = r#"<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w="1000"/><w:gridCol w:w="1000"/></w:tblGrid>
<w:tr><w:tc><w:tcPr/><w:bookmarkStart w:id="5" w:name="cellstart"/><w:p><w:r><w:t>あ</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>い</w:t></w:r></w:p></w:tc><w:bookmarkStart w:id="6" w:name="_GoBack"/><w:bookmarkEnd w:id="6"/></w:tr>
<w:tr><w:tc><w:p><w:r><w:t>う</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>え</w:t></w:r></w:p></w:tc></w:tr>
<w:bookmarkEnd w:id="5"/></w:tbl><w:p><w:r><w:t>after</w:t></w:r></w:p>"#.replace('\n', "");
        let (d, xml) = check(&body, &[("cellstart", "あ\nい\nう\nえ\n"), ("_GoBack", "")]);
        let t = d.tables().next().unwrap();
        assert_eq!(t.marks.len(), 3, "{:?}", t.marks);
        assert!(t.marks.iter().any(|m| m.at == typeset::TableAt::Cell(0, 2) && m.mark.name == "_GoBack"));
        assert!(t.marks.iter().any(|m| m.at == typeset::TableAt::Row(2) && !m.mark.start));
        assert!(xml.contains("</w:tc><w:bookmarkStart"), "{xml}");
    }

    #[test]
    fn a_column_bookmark_keeps_its_columns() {
        let body = r#"<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w="1000"/><w:gridCol w:w="1000"/></w:tblGrid>
<w:tr><w:tc><w:bookmarkStart w:id="0" w:name="col" w:colFirst="0" w:colLast="1"/><w:p><w:r><w:t>x</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>y</w:t></w:r></w:p></w:tc><w:bookmarkEnd w:id="0"/></w:tr></w:tbl>"#.replace('\n', "");
        let (_, xml) = check(&body, &[("col", "x\ny\n")]);
        assert!(xml.contains(r#"w:colFirst="0" w:colLast="1""#), "{xml}");
    }

    #[test]
    fn a_mark_before_an_empty_paragraph_stays_before_it() {
        // `<w:p/>` is an empty paragraph with nothing in it; the end of the bookmark is in front of it
        let body = r#"<w:p><w:bookmarkStart w:id="0" w:name="b"/><w:r><w:t>a</w:t></w:r></w:p><w:bookmarkEnd w:id="0"/><w:p/><w:p><w:r><w:t>c</w:t></w:r></w:p>"#;
        let (_, xml) = check(body, &[("b", "a\n")]);
        assert!(xml.contains("</w:p><w:bookmarkEnd w:id=\"1\"/><w:p>"), "{xml}");
    }

    #[test]
    fn a_bookmark_with_no_partner_is_not_written() {
        // The file is not valid: a start with no end, an end with no start.
        // Saving writes neither (Word would refuse the file)
        let body = r#"<w:p><w:bookmarkStart w:id="0" w:name="open"/><w:r><w:t>a</w:t></w:r></w:p><w:p><w:bookmarkEnd w:id="9"/><w:r><w:t>b</w:t></w:r></w:p>"#;
        let (_, xml, _) = round(body);
        assert!(!xml.contains("bookmark"), "{xml}");
    }

    #[test]
    fn internal_and_external_links_keep_their_attributes() {
        let body = r#"<w:p><w:hyperlink w:anchor="chapter3" w:tooltip="Go on" w:history="1"><w:r><w:t>to three</w:t></w:r></w:hyperlink><w:r><w:t> / </w:t></w:r><w:hyperlink w:anchor="x" w:docLocation="tbl" w:tgtFrame="_top"><w:r><w:t>two</w:t></w:r></w:hyperlink></w:p><w:p><w:bookmarkStart w:id="0" w:name="chapter3"/><w:r><w:t>Three</w:t></w:r><w:bookmarkEnd w:id="0"/></w:p>"#;
        let (d, xml, d2) = round(body);
        let p = d.paragraphs().next().unwrap();
        let a = p.runs[0].fmt.link_attrs.as_deref().expect("the anchor was not read");
        assert_eq!(a.anchor.as_deref(), Some("chapter3"));
        assert_eq!(a.tooltip.as_deref(), Some("Go on"));
        assert_eq!(a.history, Some(true));
        assert!(p.runs[0].fmt.link.is_none(), "an internal link has no target");
        assert!(xml.contains(r#"<w:hyperlink w:anchor="chapter3" w:tooltip="Go on" w:history="1"><w:r>"#), "{xml}");
        assert!(xml.contains(r#"w:anchor="x" w:docLocation="tbl" w:tgtFrame="_top""#), "{xml}");
        // The link and the text are the same after reading it again
        let q = d2.paragraphs().next().unwrap();
        assert_eq!(q.runs[0].fmt.link_attrs, p.runs[0].fmt.link_attrs);
        assert_eq!(q.runs.iter().map(|r| r.text.as_str()).collect::<String>(), "to three / two");
    }

    #[test]
    fn runs_with_one_target_share_one_hyperlink() {
        // Two runs of different looks inside one link are written inside one element
        let body = r#"<w:p><w:hyperlink w:anchor="a"><w:r><w:t>one</w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>two</w:t></w:r></w:hyperlink></w:p><w:p><w:bookmarkStart w:id="0" w:name="a"/><w:bookmarkEnd w:id="0"/></w:p>"#;
        let (_, xml, _) = round(body);
        assert_eq!(xml.matches("<w:hyperlink").count(), 1, "{xml}");
        assert_eq!(xml.matches("</w:hyperlink>").count(), 1, "{xml}");
    }

    #[test]
    fn the_kinsoku_settings_of_a_document_are_read() {
        let r = |x: &str| crate::read::kinsoku_rules_in(&format!("<w:settings xmlns:w=\"w\">{x}</w:settings>"));
        assert_eq!(r(""), typeset::KinsokuRules { spread_at_break: true, ..Default::default() });
        assert!(!r("<w:compat><w:doNotExpandShiftReturn/></w:compat>").spread_at_break);
        assert!(r("<w:compat><w:doNotExpandShiftReturn w:val=\"0\"/></w:compat>").spread_at_break);
        assert!(r("<w:strictFirstAndLastChars/>").strict);
        assert!(r("<w:strictFirstAndLastChars w:val=\"1\"/>").strict);
        assert!(!r("<w:strictFirstAndLastChars w:val=\"0\"/>").strict);
        let k = r("<w:noLineBreaksAfter w:lang=\"ko-KR\" w:val=\"$\"/>\
                   <w:noLineBreaksAfter w:lang=\"ja-JP\" w:val=\"$(\"/>\
                   <w:noLineBreaksBefore w:lang=\"ja-JP\" w:val=\"ー&amp;\"/>");
        assert_eq!(k.no_end.as_deref(), Some("$("));
        assert_eq!(k.no_start.as_deref(), Some("ー&"));
        assert!(k.bars_start('ー') && !k.bars_start('、'));
    }
}

/// Fields (ECMA-376 17.16): read into marks, written back as the file had them
#[cfg(test)]
mod field_tests {
    use super::*;
    use typeset::{Block, FieldPart};

    const W: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main""#;

    fn doc_of(body: &str) -> String {
        format!(r#"<w:document {W}><w:body>{body}</w:body></w:document>"#)
    }

    /// Read, write, read again; the XML that was written comes back too
    fn round(body: &str) -> (typeset::Document, String, typeset::Document) {
        let (d, _) = parse_document_xml(&doc_of(body));
        let out = write_document_xml(&d);
        let (d2, _) = parse_document_xml(&out);
        (d, out, d2)
    }

    fn unent(s: &str) -> String {
        s.replace("&quot;", "\"").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&")
    }

    /// The instruction of each field in the order the fields begin, taken
    /// from the XML as `Word` would read it
    fn instrs(xml: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut stack: Vec<usize> = Vec::new();
        let mut at = 0usize;
        loop {
            let a = xml[at..].find("<w:fldChar").map(|i| i + at);
            let b = xml[at..].find("<w:instrText").map(|i| i + at);
            let c = xml[at..].find("<w:fldSimple").map(|i| i + at);
            let next = [a, b, c].into_iter().flatten().min();
            let Some(i) = next else { break };
            let end = xml[i..].find('>').unwrap() + i;
            let tag = &xml[i..end];
            if Some(i) == c {
                let k = tag.find("w:instr=\"").unwrap() + 9;
                let e = tag[k..].find('"').unwrap() + k;
                out.push(unent(&tag[k..e]));
            } else if Some(i) == a {
                if tag.contains("\"begin\"") {
                    out.push(String::new());
                    stack.push(out.len() - 1);
                } else if tag.contains("\"end\"") {
                    stack.pop();
                }
            } else {
                let close = xml[end..].find("</w:instrText>").unwrap() + end;
                if let Some(&k) = stack.last() {
                    out[k].push_str(&unent(&xml[end + 1..close]));
                }
            }
            at = end;
        }
        out
    }

    #[test]
    fn a_complex_field_keeps_its_instruction_result_and_flags() {
        let body = r#"<w:p><w:r><w:t>日付は</w:t></w:r>
            <w:r><w:rPr><w:b/></w:rPr><w:fldChar w:fldCharType="begin" w:dirty="true" w:fldLock="1"/></w:r>
            <w:r><w:instrText xml:space="preserve"> DATE \@ "yyyy'年'M'月'd'日'" \* MERGEFORMAT </w:instrText></w:r>
            <w:r><w:fldChar w:fldCharType="separate"/></w:r>
            <w:r><w:rPr><w:b/><w:color w:val="FF0000"/></w:rPr><w:t>2026年10月21日</w:t></w:r>
            <w:r><w:fldChar w:fldCharType="end"/></w:r><w:r><w:t>です</w:t></w:r></w:p>"#;
        let (d, out, d2) = round(body);
        let Block::Para(p) = &d.blocks[0] else { panic!() };
        assert_eq!(p.fields.len(), 3);
        assert_eq!(p.fields[0].part, FieldPart::Begin);
        assert_eq!(p.fields[0].instr, r#" DATE \@ "yyyy'年'M'月'd'日'" \* MERGEFORMAT "#);
        assert!(p.fields[0].dirty && p.fields[0].locked);
        let sp = p.field_spans();
        assert_eq!(sp.len(), 1);
        assert_eq!(p.text_between(sp[0].from, sp[0].to), "2026年10月21日");
        // The result keeps its formatting
        let res = p.runs.iter().find(|r| r.text.contains("2026")).unwrap();
        assert!(res.fmt.bold && res.fmt.color.as_deref() == Some("FF0000"));
        assert_eq!(instrs(&out), vec![r#" DATE \@ "yyyy'年'M'月'd'日'" \* MERGEFORMAT "#.to_string()], "{out}");
        assert!(out.contains(r#"w:dirty="1""#) && out.contains(r#"w:fldLock="1""#), "{out}");
        assert!(out.contains("2026年10月21日") && out.contains("です"));
        // And once more
        assert_eq!(write_document_xml(&d2), out, "a second round changes the file");
    }

    #[test]
    fn a_simple_field_stays_simple() {
        let body = r#"<w:p><w:fldSimple w:instr=" PAGEREF _Toc1 \h "><w:r><w:t>3</w:t></w:r></w:fldSimple>
            <w:fldSimple w:instr=" DATE " w:dirty="true"><w:r><w:rPr><w:i/></w:rPr><w:t>2026/10/21</w:t></w:r></w:fldSimple></w:p>"#;
        let (d, out, _) = round(body);
        let Block::Para(p) = &d.blocks[0] else { panic!() };
        assert!(p.fields.iter().filter(|m| m.part == FieldPart::Begin).all(|m| m.simple));
        assert_eq!(out.matches("<w:fldSimple").count(), 2, "{out}");
        assert!(!out.contains("fldChar"), "a simple field became a complex one: {out}");
        assert_eq!(instrs(&out), vec![r#" PAGEREF _Toc1 \h "#.to_string(), " DATE ".to_string()]);
        assert!(out.contains(r#"w:dirty="1""#));
        // The result of DATE keeps its italic
        assert!(out.contains("<w:i/>") && out.contains("2026/10/21"), "{out}");
    }

    #[test]
    fn a_complex_pageref_stays_complex() {
        let body = r#"<w:p><w:r><w:fldChar w:fldCharType="begin"/></w:r>
            <w:r><w:instrText xml:space="preserve"> PAGEREF _Toc12 \h </w:instrText></w:r>
            <w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>4</w:t></w:r>
            <w:r><w:fldChar w:fldCharType="end"/></w:r></w:p>"#;
        let (d, out, _) = round(body);
        let Block::Para(p) = &d.blocks[0] else { panic!() };
        // The run the model has for a cross reference is still there
        assert_eq!(p.runs.iter().filter(|r| r.fmt.field.is_some()).count(), 1);
        assert!(!out.contains("fldSimple"), "{out}");
        assert_eq!(instrs(&out), vec![r#" PAGEREF _Toc12 \h "#.to_string()]);
        assert!(out.contains(">4<"), "{out}");
    }

    #[test]
    fn a_table_of_contents_spans_paragraphs_with_fields_inside() {
        let body = r#"<w:p><w:pPr><w:pStyle w:val="TOC1"/></w:pPr>
            <w:r><w:fldChar w:fldCharType="begin"/></w:r>
            <w:r><w:instrText xml:space="preserve"> TOC \o "1-3" \h \z \u </w:instrText></w:r>
            <w:r><w:fldChar w:fldCharType="separate"/></w:r>
            <w:hyperlink w:anchor="_Toc1"><w:r><w:t>第1章</w:t></w:r><w:r><w:tab/></w:r>
              <w:r><w:fldChar w:fldCharType="begin"/></w:r>
              <w:r><w:instrText xml:space="preserve"> PAGEREF _Toc1 \h </w:instrText></w:r>
              <w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>1</w:t></w:r>
              <w:r><w:fldChar w:fldCharType="end"/></w:r></w:hyperlink></w:p>
            <w:p><w:pPr><w:pStyle w:val="TOC1"/></w:pPr>
            <w:hyperlink w:anchor="_Toc2"><w:r><w:t>第2章</w:t></w:r><w:r><w:tab/></w:r>
              <w:r><w:fldChar w:fldCharType="begin"/></w:r>
              <w:r><w:instrText xml:space="preserve"> PAGEREF _Toc2 \h </w:instrText></w:r>
              <w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>5</w:t></w:r>
              <w:r><w:fldChar w:fldCharType="end"/></w:r></w:hyperlink></w:p>
            <w:p><w:r><w:fldChar w:fldCharType="end"/></w:r></w:p>"#;
        let (d, out, d2) = round(body);
        let paras: Vec<&typeset::Paragraph> = d.paragraphs().collect();
        assert_eq!(paras.len(), 3);
        assert!(paras[0].toc && paras[1].toc && !paras[2].toc, "the paragraphs of the result are marked");
        assert_eq!(paras[0].fields.iter().filter(|m| m.part == FieldPart::Begin).count(), 2);
        assert_eq!(paras[2].fields.len(), 1);
        assert_eq!(paras[2].fields[0].part, FieldPart::End);
        let want = vec![
            r#" TOC \o "1-3" \h \z \u "#.to_string(),
            r#" PAGEREF _Toc1 \h "#.to_string(),
            r#" PAGEREF _Toc2 \h "#.to_string(),
        ];
        assert_eq!(instrs(&out), want, "{out}");
        assert_eq!(out.matches(r#"w:fldCharType="begin""#).count(), 3);
        assert_eq!(out.matches(r#"w:fldCharType="separate""#).count(), 3);
        assert_eq!(out.matches(r#"w:fldCharType="end""#).count(), 3);
        // The entries are inside the hyperlinks as before
        assert_eq!(out.matches("<w:hyperlink").count(), 2, "{out}");
        assert_eq!(out.matches("</w:hyperlink>").count(), 2);
        assert_eq!(write_document_xml(&d2), out);
    }

    #[test]
    fn eq_distribute_keeps_the_heading_text() {
        // The text of the heading is inside the instruction (Word's form for
        // distributing a heading evenly). The field has no result
        let body = r#"<w:p><w:r><w:fldChar w:fldCharType="begin"/></w:r>
            <w:r><w:instrText>eq \o\ad(</w:instrText></w:r>
            <w:r><w:rPr><w:spacing w:val="-2"/></w:rPr><w:instrText>商号又は名称</w:instrText></w:r>
            <w:r><w:instrText>,</w:instrText></w:r>
            <w:r><w:instrText xml:space="preserve">　　　　　　 )</w:instrText></w:r>
            <w:r><w:fldChar w:fldCharType="end"/></w:r><w:r><w:t>：</w:t></w:r></w:p>"#;
        let (d, out, d2) = round(body);
        let Block::Para(p) = &d.blocks[0] else { panic!() };
        let text: String = p.runs.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(text, "商号又は名称：", "the heading text is the result of the field");
        assert_eq!(p.fields.len(), 2, "no separate: the file had no result");
        let kept = instrs(&out);
        assert_eq!(kept, vec!["eq \\o\\ad(商号又は名称,　　　　　　 )".to_string()], "{out}");
        assert!(!out.contains("separate"), "{out}");
        // The text outside stays text, and the run keeps its spacing
        assert!(out.contains("<w:t xml:space=\"preserve\">：</w:t>"), "{out}");
        assert!(out.contains(r#"<w:spacing w:val="-2"/>"#), "{out}");
        assert_eq!(write_document_xml(&d2), out);
        // Editing the heading changes the instruction
        let mut d3 = d.clone();
        let fr = d3.fields();
        assert_eq!(fr.len(), 1);
        let Block::Para(p3) = &mut d3.blocks[0] else { panic!() };
        p3.runs[0].text = "名称".to_string();
        let sp = p3.field_spans();
        p3.fields.iter_mut().for_each(|m| if m.part == FieldPart::End { m.off = sp[0].from + "名称".len() });
        let out3 = write_document_xml(&d3);
        assert_eq!(instrs(&out3), vec!["eq \\o\\ad(名称,　　　　　　 )".to_string()], "{out3}");
    }

    #[test]
    fn field_names_are_not_case_sensitive() {
        let body = r#"<w:p><w:r><w:fldChar w:fldCharType="begin"/></w:r>
            <w:r><w:instrText xml:space="preserve"> page </w:instrText></w:r>
            <w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>1</w:t></w:r>
            <w:r><w:fldChar w:fldCharType="end"/></w:r></w:p>"#;
        let (d, out, _) = round(body);
        let Block::Para(p) = &d.blocks[0] else { panic!() };
        assert!(p.runs.iter().any(|r| r.text.contains(typeset::PAGE_MARK)), "page is the page number");
        assert_eq!(instrs(&out), vec![" page ".to_string()]);
    }

    #[test]
    fn a_mail_merge_field_keeps_its_switches() {
        let body = r#"<w:p><w:fldSimple w:instr=" MERGEFIELD &quot;氏名&quot; \* MERGEFORMAT \b 様 "><w:r><w:t>«氏名»</w:t></w:r></w:fldSimple></w:p>"#;
        let (d, out, _) = round(body);
        let Block::Para(p) = &d.blocks[0] else { panic!() };
        assert_eq!(p.runs.iter().find(|r| r.fmt.merge.is_some()).unwrap().fmt.merge.as_deref(), Some("氏名"));
        assert_eq!(instrs(&out), vec![r#" MERGEFIELD "氏名" \* MERGEFORMAT \b 様 "#.to_string()]);
    }

    #[test]
    fn a_field_inside_the_instruction_of_another_is_kept_as_text() {
        let body = r#"<w:p><w:r><w:fldChar w:fldCharType="begin"/></w:r>
            <w:r><w:instrText xml:space="preserve"> IF </w:instrText></w:r>
            <w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText> MERGEFIELD a </w:instrText></w:r>
            <w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>5</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r>
            <w:r><w:instrText xml:space="preserve"> &gt; 3 "大" "小" </w:instrText></w:r>
            <w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>大</w:t></w:r>
            <w:r><w:fldChar w:fldCharType="end"/></w:r></w:p>"#;
        let (d, out, _) = round(body);
        let Block::Para(p) = &d.blocks[0] else { panic!() };
        let text: String = p.runs.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(text, "大", "the text of the inner field is not body text");
        assert_eq!(instrs(&out).len(), 1);
    }
}

/// A page shape written as DrawingML keeps its kind (nothing is turned into a rectangle)
#[cfg(test)]
mod doc_shape_kind_tests {
    fn sp(kind: &str, f: impl Fn(&mut book::SheetShape)) -> typeset::DocShape {
        let mut look = book::SheetShape { kind: kind.into(), fill: Some("99CCFF".into()), line: Some("0000FF".into()), ..Default::default() };
        f(&mut look);
        typeset::DocShape { page: 0, x_mm: 20.0, y_mm: 30.0, w_mm: 40.0, h_mm: 20.0, look, z: 0, boxed: None }
    }

    /// The shape as a docx holds it, read back by the reader
    fn through_docx(d: &typeset::DocShape) -> typeset::DocShape {
        let mut doc = typeset::Document::plain("x");
        if let Some(typeset::Block::Para(p)) = doc.blocks.get_mut(0) {
            p.anchors.push(crate::shape_anchor_run(d, 1));
        }
        let mut buf = std::io::Cursor::new(Vec::new());
        crate::write(&doc, &mut buf).expect("write");
        let (back, _) = crate::read(std::io::Cursor::new(buf.into_inner())).expect("read");
        assert_eq!(back.shapes.len(), 1, "{:?}", back.shapes);
        back.shapes[0].clone()
    }

    #[test]
    fn each_preset_kind_is_written_under_its_own_name() {
        for kind in ["rect", "ellipse", "roundRect", "diamond", "rightArrow", "line", "triangle", "star5", "wave", "bentArrow", "flowChartDelay"] {
            let d = sp(kind, |_| {});
            let x = crate::shape_anchor_xml(&d, 1);
            assert!(x.contains(&format!(r#"<a:prstGeom prst="{kind}">"#)), "{kind}: {x}");
            // and it is read as that kind
            let back = through_docx(&d);
            assert_eq!(back.look.kind, kind);
        }
    }

    #[test]
    fn a_gradient_fill_is_written_and_read_back() {
        let grad = book::Gradient { center: None, alphas: Vec::new(), degree_c: 4500, stops: vec![(0, "FF0000".into()), (250, "00FF00".into()), (1000, "0000FF".into())], path: None };
        let d = sp("ellipse", |l| l.fill_grad = Some(grad.clone()));
        let x = crate::shape_anchor_xml(&d, 1);
        assert!(x.contains(r#"<a:gs pos="25000"><a:srgbClr val="00FF00">"#) && x.contains(r#"<a:lin ang="2700000" scaled="0"/>"#) && !x.contains("<a:solidFill><a:srgbClr val=\"99CCFF\""), "{x}");
        assert_eq!(through_docx(&d).look.fill_grad, Some(grad));
        let round = book::Gradient { center: None, alphas: Vec::new(), degree_c: 0, stops: vec![(0, "FFFF00".into()), (1000, "800000".into())], path: Some("circle".into()) };
        let d = sp("rect", |l| l.fill_grad = Some(round.clone()));
        assert!(crate::shape_anchor_xml(&d, 1).contains(r#"<a:path path="circle"><a:fillToRect"#));
        assert_eq!(through_docx(&d).look.fill_grad, Some(round));
    }

    /// The start point of a gradient that follows the shape (`a:fillToRect`, ECMA-376 20.1.8.30)
    /// is the middle of the rectangle, and goes round with the gradient. The odt's `radial` and
    /// `square` are written as `circle` and `rect`
    #[test]
    fn the_centre_of_a_path_gradient_goes_round() {
        let off = book::Gradient { center: Some((250, 700)), alphas: Vec::new(), degree_c: 0, stops: vec![(0, "FFFF00".into()), (1000, "800000".into())], path: Some("rect".into()) };
        let d = sp("rect", |l| l.fill_grad = Some(off.clone()));
        let x = crate::shape_anchor_xml(&d, 1);
        assert!(x.contains(r#"<a:fillToRect l="25000" t="70000" r="75000" b="30000"/>"#), "{x}");
        assert_eq!(through_docx(&d).look.fill_grad, Some(off));
        let radial = book::Gradient { center: None, alphas: Vec::new(), degree_c: 0, stops: vec![(0, "FFFF00".into()), (1000, "800000".into())], path: Some("radial".into()) };
        let d = sp("rect", |l| l.fill_grad = Some(radial.clone()));
        assert!(crate::shape_anchor_xml(&d, 1).contains(r#"<a:path path="circle">"#));
        assert_eq!(through_docx(&d).look.fill_grad.and_then(|g| g.path).as_deref(), Some("circle"));
        // A mark of the odt reader is not written into a docx
        let mut doc = typeset::Document::plain("x");
        if let Some(typeset::Block::Para(p)) = doc.blocks.get_mut(0) {
            p.anchors.push(crate::shape_anchor_run(&d, 1).replace(r#"<a:path path="circle">"#, r#"<a:path path="circle" odf="radial">"#));
        }
        let mut buf = std::io::Cursor::new(Vec::new());
        crate::write(&doc, &mut buf).expect("write");
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(buf.into_inner())).unwrap();
        let mut xml = String::new();
        std::io::Read::read_to_string(&mut z.by_name("word/document.xml").unwrap(), &mut xml).unwrap();
        assert!(!xml.contains("odf=\"radial\"") && xml.contains(r#"<a:path path="circle">"#), "{xml}");
    }

    /// The transparency of a stop (`a:alpha`, ECMA-376 20.1.2.3.1) goes round with the gradient
    #[test]
    fn the_transparency_of_the_stops_is_written_and_read_back() {
        let grad = book::Gradient { center: None,
            degree_c: 0,
            stops: vec![(0, "FF0000".into()), (500, "00FF00".into()), (1000, "0000FF".into())],
            path: None,
            alphas: vec![100_000, 40_000, 0],
        };
        let d = sp("rect", |l| l.fill_grad = Some(grad.clone()));
        let x = crate::shape_anchor_xml(&d, 1);
        assert!(x.contains(r#"<a:gs pos="50000"><a:srgbClr val="00FF00"><a:alpha val="40000"/></a:srgbClr></a:gs>"#), "{x}");
        assert!(x.contains(r#"<a:gs pos="100000"><a:srgbClr val="0000FF"><a:alpha val="0"/></a:srgbClr></a:gs>"#), "{x}");
        // The opaque stop states nothing
        assert!(x.contains(r#"<a:gs pos="0"><a:srgbClr val="FF0000"></a:srgbClr></a:gs>"#), "{x}");
        assert_eq!(through_docx(&d).look.fill_grad, Some(grad));
        // A gradient of opaque stops carries no opacities
        let plain = book::Gradient { center: None, degree_c: 0, stops: vec![(0, "FF0000".into()), (1000, "0000FF".into())], path: None, alphas: Vec::new() };
        let d = sp("rect", |l| l.fill_grad = Some(plain.clone()));
        assert_eq!(through_docx(&d).look.fill_grad, Some(plain));
    }

    #[test]
    fn the_adjust_values_and_the_dash_are_written() {
        let d = sp("roundRect", |l| { l.adj = vec![("adj".into(), 50000.0)]; l.dash = Some("dash".into()) });
        let x = crate::shape_anchor_xml(&d, 1);
        assert!(x.contains(r#"<a:gd name="adj" fmla="val 50000"/>"#) && x.contains(r#"<a:prstDash val="dash"/>"#), "{x}");
        let back = through_docx(&d);
        assert_eq!(back.look.adj, vec![("adj".to_string(), 50000.0)]);
        assert_eq!(back.look.dash.as_deref(), Some("dash"));
    }

    #[test]
    fn a_curve_and_two_outlines_of_a_free_form_are_written_and_read_back() {
        let mut p0 = book::PathPoint::at(0.0, 1.0);
        p0.c_out = Some((0.0, 0.0));
        let mut p1 = book::PathPoint::at(1.0, 1.0);
        p1.c_in = Some((1.0, 0.0));
        let mut hole = vec![book::PathPoint::start_at(0.25, 0.25), book::PathPoint::at(0.5, 0.25), book::PathPoint::at(0.5, 0.5), book::PathPoint::at(0.25, 0.25)];
        let mut pts = vec![p0, p1, book::PathPoint::at(0.0, 1.0)];
        pts.append(&mut hole);
        let d = sp("path", |l| l.points = pts.clone());
        let x = crate::shape_anchor_xml(&d, 1);
        assert!(x.contains("<a:cubicBezTo>") && x.matches("<a:moveTo>").count() == 2 && x.matches("<a:close/>").count() == 2, "{x}");
        let back = through_docx(&d);
        assert_eq!(back.look.kind, "path");
        let got = &back.look.points;
        assert_eq!(got.len(), pts.len());
        assert!(got[0].c_out.is_some() && got[1].c_in.is_some(), "{got:?}");
        assert!(got[3].start);
        for (a, b) in got.iter().zip(&pts) {
            assert!((a.at.0 - b.at.0).abs() < 1e-3 && (a.at.1 - b.at.1).abs() < 1e-3, "{a:?} {b:?}");
        }
    }

    #[test]
    fn a_kind_that_cannot_be_written_is_known() {
        assert!(!crate::doc_shape_kind_lost(&sp("star5", |_| {}).look));
        assert!(!crate::doc_shape_kind_lost(&sp("", |_| {}).look));
        assert!(crate::doc_shape_kind_lost(&sp("noSuchKind", |_| {}).look));
    }
}

/// A picture that stands in the line is written where it stands in the text
#[cfg(test)]
mod inline_picture_place_tests {
    #[test]
    fn a_picture_in_the_line_is_written_in_its_place_in_the_text() {
        let mut doc = typeset::Document::plain("one two");
        let pic = r#"<w:r><w:drawing><wp:inline><wp:extent cx="360000" cy="360000"/><wp:docPr id="1" name="p"/><a:graphic><a:graphicData><pic:pic><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="360000" cy="360000"/></a:xfrm></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>"#;
        if let Some(typeset::Block::Para(p)) = doc.blocks.get_mut(0) {
            p.anchors.push(pic.to_string());
            p.images.push(typeset::InlineImage { shape: None, bytes: std::sync::Arc::new(vec![1]), w_mm: 10.0, h_mm: 10.0, tex: None, src: None, off: 3, fill: None, parts: Vec::new(), valign: Default::default() });
        }
        let mut buf = std::io::Cursor::new(Vec::new());
        crate::write(&doc, &mut buf).expect("write");
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(buf.into_inner())).expect("zip");
        let mut x = String::new();
        std::io::Read::read_to_string(&mut z.by_name("word/document.xml").expect("part"), &mut x).expect("text");
        let (a, d, b) = (x.find(">one<").expect("first word"), x.find("<wp:inline").expect("drawing"), x.find(">two<").or_else(|| x.find("> two<")).expect("second word"));
        assert!(a < d && d < b, "{x}");
    }
}

/// Different headers and footers for odd and even pages (`w:evenAndOddHeaders`, ECMA-376
/// 17.15.1.35, with `w:headerReference w:type="even"`): the reader keeps the even parts, the
/// setting is only read when it is not switched off, and an edited even header is written back to
/// its own part
mod even_odd_headers {
    use super::*;

    fn docx(setting: &str) -> Vec<u8> {
        let w = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#;
        let part = |tag: &str, t: &str| format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:{tag} {w}><w:p><w:r><w:t>{t}</w:t></w:r></w:p></w:{tag}>"#);
        let doc = format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document {w}><w:body><w:p><w:r><w:t>body</w:t></w:r></w:p><w:sectPr><w:headerReference w:type="default" r:id="r1"/><w:headerReference w:type="even" r:id="r2"/><w:footerReference w:type="default" r:id="r3"/><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1418" w:right="1134" w:bottom="1418" w:left="1134" w:header="567" w:footer="567" w:gutter="0"/></w:sectPr></w:body></w:document>"#
        );
        let rel = |id: &str, ty: &str, t: &str| format!(r#"<Relationship Id="{id}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/{ty}" Target="{t}"/>"#);
        let rels = format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{}{}{}{}</Relationships>"#,
            rel("r1", "header", "header1.xml"), rel("r2", "header", "header2.xml"), rel("r3", "footer", "footer1.xml"), rel("rS", "settings", "settings.xml")
        );
        let ct = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#;
        let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let o: zip::write::FileOptions<'_, ()> = zip::write::FileOptions::default();
        for (n, c) in [
            ("[Content_Types].xml", ct.to_string()),
            ("_rels/.rels", r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#.to_string()),
            ("word/document.xml", doc),
            ("word/_rels/document.xml.rels", rels),
            ("word/settings.xml", format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:settings {w}>{setting}</w:settings>"#)),
            ("word/header1.xml", part("hdr", "odd head")),
            ("word/header2.xml", part("hdr", "even head")),
            ("word/footer1.xml", part("ftr", "foot")),
        ] {
            z.start_file(n, o).expect("start");
            z.write_all(c.as_bytes()).expect("write");
        }
        z.finish().expect("finish").into_inner()
    }

    #[test]
    fn the_even_header_is_read_when_the_setting_is_on() {
        let (d, _) = crate::read(Cursor::new(docx("<w:evenAndOddHeaders/>"))).expect("docx");
        assert!(d.even_odd);
        assert_eq!(typeset::paras_text(&d.header.paragraphs), "odd head");
        assert_eq!(typeset::paras_text(&d.even_header.as_ref().expect("even header").paragraphs), "even head");
        // The footer names no even part: the pages show a blank one (17.10.2)
        assert!(d.even_footer.is_none());
    }

    #[test]
    fn the_setting_switched_off_or_missing_ignores_the_even_header() {
        for s in ["", r#"<w:evenAndOddHeaders w:val="0"/>"#, r#"<w:evenAndOddHeaders w:val="false"/>"#] {
            let (d, _) = crate::read(Cursor::new(docx(s))).expect("docx");
            assert!(!d.even_odd && d.even_header.is_none(), "{s}");
        }
    }

    #[test]
    fn an_edited_even_header_goes_back_to_its_own_part() {
        let (mut d, _) = crate::read(Cursor::new(docx("<w:evenAndOddHeaders/>"))).expect("docx");
        typeset::set_paras_text(&mut d.even_header.as_mut().expect("even").paragraphs, "even changed");
        let mut out = Cursor::new(Vec::new());
        crate::write_with(&d, Some(Cursor::new(docx("<w:evenAndOddHeaders/>"))), &mut out).expect("written");
        let (back, _) = crate::read(Cursor::new(out.into_inner())).expect("reread");
        assert!(back.even_odd);
        assert_eq!(typeset::paras_text(&back.even_header.as_ref().expect("even").paragraphs), "even changed");
        assert_eq!(typeset::paras_text(&back.header.paragraphs), "odd head");
    }

    /// A picture whose format cannot be told is kept as a part Word cannot open: the report says
    /// so. A picture of a known format makes no note.
    #[test]
    fn a_picture_of_an_unknown_format_is_reported_when_the_docx_is_written() {
        let pic = |bytes: Vec<u8>| {
            let mut p = typeset::Paragraph { line_spacing: 1.0, ..Default::default() };
            p.images_new.push(typeset::InlineImage { shape: None, bytes: std::sync::Arc::new(bytes), w_mm: 10.0, h_mm: 10.0,
                tex: None, src: None, off: 0, fill: None, parts: Vec::new(), valign: Default::default() });
            typeset::Document { blocks: vec![typeset::Block::Para(p)], ..Default::default() }
        };
        let mut buf = Cursor::new(Vec::new());
        let rep = crate::write_with_report(&pic(vec![1, 2, 3]), None::<Cursor<Vec<u8>>>, None, &mut buf).expect("write");
        assert!(rep.notes.iter().any(|n| n.contains("画像") && n.contains("保存で失われる")), "{:?}", rep.notes);
        let mut buf = Cursor::new(Vec::new());
        let rep = crate::write_with_report(&pic(book::image_format::BLANK_PNG.to_vec()), None::<Cursor<Vec<u8>>>, None, &mut buf).expect("write");
        assert!(rep.notes.is_empty(), "{:?}", rep.notes);
    }

    /// A picture put in with the app that left the line (the Wrapping list) is written as a
    /// `wp:anchor` with its picture as a part of the file; read again it is a floating picture, and
    /// turned back into the line it is written as `wp:inline` again
    #[test]
    fn a_picture_that_left_the_line_is_written_as_an_anchor_with_its_picture() {
        let mut p = plain_para("one two three");
        p.images_new.push(typeset::InlineImage { shape: None, bytes: std::sync::Arc::new(book::image_format::BLANK_PNG.to_vec()), w_mm: 20.0, h_mm: 10.0,
            tex: None, src: None, off: 4, fill: None, parts: Vec::new(), valign: Default::default() });
        let mut doc = typeset::Document { blocks: vec![typeset::Block::Para(p)], ..Default::default() };
        assert_eq!(doc.inline_to_anchor(0, typeset::WrapKind::Square), Some(0));
        let (_, parts, back) = written_parts(&doc);
        let x = &parts["word/document.xml"];
        assert!(x.contains("<wp:anchor") && x.contains("<wp:wrapSquare") && !x.contains("rIdodt") && !x.contains("<wp:inline"), "{x}");
        assert_eq!((back.drawings().len(), back.inline_drawings().len()), (1, 0));
        let Some(typeset::Block::Para(bp)) = back.blocks.first() else { panic!() };
        assert!(bp.images.iter().any(|i| i.off == usize::MAX && !i.bytes.is_empty()), "the floating picture has its bytes");
        // back into the line, written again
        let _ = back;
        assert_eq!(doc.anchor_to_inline(0), Some(0));
        let (_, parts, again) = written_parts(&doc);
        assert!(parts["word/document.xml"].contains("<wp:inline") && !parts["word/document.xml"].contains("<wp:anchor"), "{}", parts["word/document.xml"]);
        assert_eq!((again.drawings().len(), again.inline_drawings().len()), (0, 1));
    }

    fn plain_para(text: &str) -> typeset::Paragraph {
        typeset::Paragraph { line_spacing: 1.0, runs: vec![typeset::Run { text: text.to_string(), size_pt: None, font: None, fmt: typeset::CharFormat::default() }], ..Default::default() }
    }

    #[test]
    fn the_strict_level_is_written_and_a_docx_without_it_gains_none() {
        let strict = typeset::Document { kinsoku_rules: typeset::KinsokuRules::high(), blocks: vec![typeset::Block::Para(plain_para("ーっ"))], ..Default::default() };
        let (_, parts, back) = written_parts(&strict);
        assert!(parts.get("word/settings.xml").is_some_and(|s| s.contains("<w:strictFirstAndLastChars/>")));
        assert!(back.kinsoku_rules.strict);
        // A document that does not say it (the standard level) writes nothing, and reading it
        // and writing it again adds nothing
        let (_, parts, mut back) = written_parts(&typeset::Document { blocks: vec![typeset::Block::Para(plain_para("ーっ"))], ..Default::default() });
        assert!(parts.get("word/settings.xml").is_none_or(|s| !s.contains("strictFirstAndLastChars")));
        assert!(!back.kinsoku_rules.strict);
        let (_, parts2, again) = written_parts(&back);
        assert!(parts2.get("word/settings.xml").is_none_or(|s| !s.contains("strictFirstAndLastChars")));
        assert!(!again.kinsoku_rules.strict);
        // Switching a strict document back to the standard level removes the element
        let (_, _, mut s2) = written_parts(&strict);
        s2.kinsoku_rules.strict = false;
        let (_, parts3, back3) = written_parts(&s2);
        assert!(parts3.get("word/settings.xml").is_none_or(|s| !s.contains("strictFirstAndLastChars")));
        assert!(!back3.kinsoku_rules.strict);
        back.kinsoku_rules = Default::default();
    }

    fn written_parts(doc: &typeset::Document) -> (crate::WriteReport, std::collections::BTreeMap<String, String>, typeset::Document) {
        use std::io::Read;
        let mut buf = Cursor::new(Vec::new());
        let wrote = crate::write_with_report(doc, None::<Cursor<Vec<u8>>>, None, &mut buf).expect("written");
        let bytes = buf.into_inner();
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes.clone())).expect("zip");
        let mut parts = std::collections::BTreeMap::new();
        for i in 0..zip.len() {
            let mut f = zip.by_index(i).unwrap();
            let name = f.name().to_string();
            if name.ends_with(".xml") {
                let mut t = String::new();
                f.read_to_string(&mut t).unwrap();
                parts.insert(name, t);
            }
        }
        let (back, _) = crate::read(Cursor::new(bytes)).expect("reread");
        (wrote, parts, back)
    }

    /// What the model says about the settings is written, and read back as it was:
    /// the numbering of notes, the compression of punctuation, the characters that may not begin
    /// or end a line, and the compatibility flags
    #[test]
    fn the_settings_of_the_model_are_written_for_a_docx_made_new() {
        let doc = typeset::Document {
            blocks: vec![typeset::Block::Para(plain_para("本文"))],
            footnote_fmt: typeset::NoteNumFmt::UpperRoman,
            endnote_fmt: typeset::NoteNumFmt::Decimal,
            footnotes: vec![
                typeset::Footnote { id: "1".into(), endnote: false, ..Default::default() },
                typeset::Footnote { id: "2".into(), endnote: true, ..Default::default() },
            ],
            compress_punct: true,
            balance_sbcs: true,
            wrap_trail_spaces: true,
            no_html_auto_space: true,
            kinsoku_rules: typeset::KinsokuRules { strict: true, no_start: Some("、。".into()), no_end: Some("（「".into()), ..Default::default() },
            ..Default::default()
        };
        let (_, parts, back) = written_parts(&doc);
        let st = parts.get("word/settings.xml").expect("a settings part");
        assert_eq!(back.footnote_fmt, typeset::NoteNumFmt::UpperRoman, "{st}");
        assert_eq!(back.endnote_fmt, typeset::NoteNumFmt::Decimal, "{st}");
        assert!(back.compress_punct && back.balance_sbcs && back.wrap_trail_spaces && back.no_html_auto_space, "{st}");
        assert_eq!(back.kinsoku_rules.no_start.as_deref(), Some("、。"));
        assert_eq!(back.kinsoku_rules.no_end.as_deref(), Some("（「"));
        assert!(back.kinsoku_rules.strict);
        // The order of CT_Settings: strict, after, before, footnotePr, endnotePr, compat
        let at = |t: &str| st.find(t).unwrap_or_else(|| panic!("{t} in {st}"));
        assert!(at("<w:characterSpacingControl") < at("<w:strictFirstAndLastChars"));
        assert!(at("<w:strictFirstAndLastChars") < at("<w:noLineBreaksAfter"));
        assert!(at("<w:noLineBreaksAfter") < at("<w:noLineBreaksBefore"));
        assert!(at("<w:noLineBreaksBefore") < at("<w:footnotePr"));
        assert!(at("<w:footnotePr") < at("<w:endnotePr"));
        assert!(at("<w:endnotePr") < at("<w:compat>"));
        // Inside w:compat: balanceSingleByteDoubleByteWidth, wrapTrailSpaces, doNotUseHTMLParagraphAutoSpacing
        assert!(at("<w:balanceSingleByteDoubleByteWidth") < at("<w:wrapTrailSpaces"));
        assert!(at("<w:wrapTrailSpaces") < at("<w:doNotUseHTMLParagraphAutoSpacing"));
    }

    /// The settings of a package that already say it are not touched, and those of a new document
    /// with the defaults say only that it is one of Word 2013 or later (17.15.3.4) and that a line
    /// that ends with a break is not spread (17.15.3.5)
    #[test]
    fn settings_that_say_it_already_are_left_as_they_are() {
        let doc = typeset::Document { blocks: vec![typeset::Block::Para(plain_para("本文"))], ..Default::default() };
        let (_, parts, _) = written_parts(&doc);
        let st = &parts["word/settings.xml"];
        assert!(st.ends_with(r#"main"><w:compat><w:doNotExpandShiftReturn/><w:compatSetting w:name="compatibilityMode" w:uri="http://schemas.microsoft.com/office/word" w:val="15"/></w:compat></w:settings>"#), "{st}");
        let st = r#"<w:settings xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:characterSpacingControl w:val="compressPunctuation"/><w:compat><w:doNotExpandShiftReturn/><w:wrapTrailSpaces/></w:compat></w:settings>"#;
        let d = typeset::Document { compress_punct: true, wrap_trail_spaces: true, ..Default::default() };
        assert_eq!(crate::write_settings::with_model(st, &d), st);
        // A flag added to a `w:compat` that has others goes in its place
        let st2 = r#"<w:settings xmlns:w="x"><w:compat><w:noLeading/><w:wrapTrailSpaces/><w:useFELayout/></w:compat></w:settings>"#;
        let d = typeset::Document { balance_sbcs: true, wrap_trail_spaces: true, no_html_auto_space: true, ..Default::default() };
        let out = crate::write_settings::with_model(st2, &d);
        let at = |t: &str| out.find(t).unwrap_or_else(|| panic!("{t} in {out}"));
        assert!(at("<w:noLeading/>") < at("<w:balanceSingleByteDoubleByteWidth/>"));
        assert!(at("<w:wrapTrailSpaces/>") < at("<w:doNotUseHTMLParagraphAutoSpacing/>"));
        assert!(at("<w:doNotUseHTMLParagraphAutoSpacing/>") < at("<w:useFELayout/>"));
    }

    /// The grid of lines and characters and a margin that is fixed are written in the section of
    /// a docx made from a model, and read back
    #[test]
    fn the_grid_and_fixed_margins_are_written_in_a_made_section() {
        let mut doc = typeset::Document { blocks: vec![typeset::Block::Para(plain_para("本文"))], ..Default::default() };
        doc.header.paragraphs = vec![plain_para("head")];
        doc.page = Some(typeset::PageSetup { line_pitch_pt: 18.0, char_grid: true, char_space_pt: 1.5, top_fixed: true, ..Default::default() });
        let (_, parts, back) = written_parts(&doc);
        let x = parts.get("word/document.xml").unwrap();
        assert!(x.contains(r#"<w:docGrid w:type="linesAndChars" w:linePitch="360" w:charSpace="6144"/>"#), "{x}");
        assert!(x.contains(r#"w:top="-"#), "{x}");
        let pg = back.page.expect("page");
        assert!(pg.char_grid && pg.top_fixed && (pg.line_pitch_pt - 18.0).abs() < 0.01 && (pg.char_space_pt - 1.5).abs() < 0.01, "{pg:?}");
    }

    /// A list that states its own mark (`list_fmt`, `list_text`, the colour, size and face of the
    /// mark) gets a definition of its own in the numbering part, and the mark is read back
    #[test]
    fn a_list_with_its_own_mark_gets_its_own_numbering() {
        let mut a = plain_para("一");
        a.list = typeset::ListKind::Bullet;
        a.list_text = Some("○".into());
        a.list_color = Some("FF0000".into());
        a.list_size_pt = Some(14.0);
        a.list_bold = true;
        let mut b = plain_para("二");
        b.list = typeset::ListKind::Number;
        b.list_fmt = Some(typeset::ListNumFmt::UpperRoman);
        b.list_text = Some("(%1)".into());
        b.list_jc = 1.0;
        let mut c = plain_para("三");
        c.list = typeset::ListKind::Bullet;
        let doc = typeset::Document { blocks: vec![a, b, c].into_iter().map(typeset::Block::Para).collect(), ..Default::default() };
        let (_, parts, back) = written_parts(&doc);
        let n = parts.get("word/numbering.xml").expect("numbering");
        assert!(n.contains(r#"<w:abstractNum w:abstractNumId="3">"#) && n.contains(r#"<w:abstractNum w:abstractNumId="4">"#), "{n}");
        assert!(n.contains(r#"<w:lvlText w:val="○"/>"#) && n.contains(r#"<w:color w:val="FF0000"/>"#) && n.contains(r#"<w:sz w:val="28"/>"#), "{n}");
        assert!(n.contains(r#"<w:numFmt w:val="upperRoman"/>"#) && n.contains(r#"<w:lvlText w:val="(%1)"/>"#), "{n}");
        let d = parts.get("word/document.xml").unwrap();
        assert!(d.contains(r#"<w:numId w:val="3"/>"#) && d.contains(r#"<w:numId w:val="4"/>"#) && d.contains(r#"<w:numId w:val="1"/>"#), "{d}");
        let ps: Vec<_> = back.paragraphs().collect();
        assert_eq!(ps[0].list_text.as_deref(), Some("○"));
        assert_eq!(ps[0].list_color.as_deref(), Some("FF0000"));
        assert_eq!(ps[1].list_fmt, Some(typeset::ListNumFmt::UpperRoman));
        assert_eq!(ps[1].marker(0).as_deref(), Some("(I)"));
        assert_eq!((ps[0].list_jc, ps[1].list_jc), (0.0, 1.0));
    }

    /// The paragraph a preset of the gallery makes of an item: the one-level presets keep their
    /// mark in the paragraph, the multilevel ones name the preset in `list_id`
    fn preset_para(text: &str, preset: &typeset::ListPreset, instance: u32) -> typeset::Paragraph {
        let mut p = plain_para(text);
        let l0 = preset.level(0);
        match preset.kind {
            typeset::PresetKind::Bullet => {
                p.list = typeset::ListKind::Bullet;
                p.list_text = Some(l0.text.to_string());
                p.list_font = l0.screen_font().map(str::to_string);
            }
            typeset::PresetKind::Number => {
                p.list = typeset::ListKind::Number;
                p.list_fmt = Some(l0.fmt);
                p.list_text = Some(l0.text.to_string());
            }
            typeset::PresetKind::Multi | typeset::PresetKind::Pasted => {
                p.list = typeset::ListKind::Number;
                p.list_id = Some(typeset::preset_list_id(preset.id, instance));
            }
        }
        p
    }

    /// Each bullet of the gallery is written as `w:numFmt bullet` with its `w:lvlText` and the face
    /// of Euro-Office's library (ECMA-376 17.9.11, 17.3.2.26): a Symbol or Wingdings bullet is the
    /// private-use code of the face. The mark is read back as the character it looks like
    #[test]
    fn every_bullet_of_the_gallery_is_written_with_its_text_and_face() {
        for preset in typeset::presets_of(typeset::PresetKind::Bullet) {
            let doc = typeset::Document { blocks: vec![typeset::Block::Para(preset_para("項目", preset, 0))], ..Default::default() };
            let (_, parts, back) = written_parts(&doc);
            let n = parts.get("word/numbering.xml").expect("numbering");
            let l0 = preset.level(0);
            let lvl0 = n.split(r#"<w:abstractNum w:abstractNumId="3">"#).nth(1).and_then(|x| x.split("</w:lvl>").next()).expect("level 0");
            assert!(lvl0.contains(r#"<w:numFmt w:val="bullet"/>"#), "{lvl0}");
            assert!(lvl0.contains(&format!(r#"<w:lvlText w:val="{}"/>"#, l0.file_text)), "{} {lvl0}", preset.id);
            assert!(lvl0.contains(&format!(r#"w:ascii="{}""#, l0.font.unwrap())), "{} {lvl0}", preset.id);
            let ps: Vec<_> = back.paragraphs().collect();
            assert_eq!(ps[0].list, typeset::ListKind::Bullet);
            assert_eq!(ps[0].list_text.as_deref(), Some(l0.text), "preset {}", preset.id);
            assert_eq!(ps[0].list_preset_id(), Some(preset.id), "the tile of the read list");
        }
    }

    /// Each number of the gallery is written with the `w:numFmt` of ECMA-376 17.18.59 and the
    /// `w:lvlText` of Euro-Office's library, and read back as the same list
    #[test]
    fn every_number_of_the_gallery_is_written_with_its_format_and_text() {
        for preset in typeset::presets_of(typeset::PresetKind::Number) {
            let doc = typeset::Document {
                blocks: vec![preset_para("一", preset, 0), preset_para("二", preset, 0)].into_iter().map(typeset::Block::Para).collect(),
                ..Default::default()
            };
            let (_, parts, back) = written_parts(&doc);
            let n = parts.get("word/numbering.xml").expect("numbering");
            let l0 = preset.level(0);
            let lvl0 = n.split(r#"<w:abstractNum w:abstractNumId="3">"#).nth(1).and_then(|x| x.split("</w:lvl>").next()).expect("level 0");
            let fmt = match l0.fmt {
                typeset::ListNumFmt::UpperLetter => "upperLetter",
                typeset::ListNumFmt::LowerLetter => "lowerLetter",
                typeset::ListNumFmt::UpperRoman => "upperRoman",
                typeset::ListNumFmt::LowerRoman => "lowerRoman",
                _ => "decimal",
            };
            assert!(lvl0.contains(&format!(r#"<w:numFmt w:val="{fmt}"/>"#)), "{} {lvl0}", preset.id);
            assert!(lvl0.contains(&format!(r#"<w:lvlText w:val="{}"/>"#, l0.text)), "{} {lvl0}", preset.id);
            let ps: Vec<_> = back.paragraphs().collect();
            assert_eq!(ps[0].list_id, ps[1].list_id, "one list");
            assert_eq!(ps[0].list_fmt.unwrap_or_default(), l0.fmt);
            assert_eq!(ps[1].marker(1), Some(format!("{}{}", l0.fmt.text_of(2), &l0.text[2..]).replace("%1", "")), "preset {}", preset.id);
            assert_eq!(ps[0].list_preset_id(), Some(preset.id), "the tile of the read list");
        }
    }

    /// A multilevel preset is one `w:abstractNum` of nine levels with the mark, the indent and
    /// the alignment of each (17.9.1, 17.9.3, 17.9.7, 17.9.23). Two applications are two lists
    #[test]
    fn a_multilevel_preset_is_written_as_a_nine_level_definition() {
        for preset in typeset::presets_of(typeset::PresetKind::Multi) {
            let mut b = preset_para("下", preset, 0);
            b.indent = 1;
            let doc = typeset::Document {
                blocks: vec![preset_para("上", preset, 0), b, preset_para("別", preset, 1)].into_iter().map(typeset::Block::Para).collect(),
                ..Default::default()
            };
            let (_, parts, _back) = written_parts(&doc);
            let n = parts.get("word/numbering.xml").expect("numbering");
            let abs = n.split(r#"<w:abstractNum w:abstractNumId="3">"#).nth(1).and_then(|x| x.split("</w:abstractNum>").next()).expect("definition");
            assert!(abs.starts_with(r#"<w:multiLevelType w:val="multilevel"/>"#), "{abs}");
            assert_eq!(abs.matches("<w:lvl ").count(), 9, "nine levels");
            for lv in 0..9usize {
                let d = preset.level(lv);
                let one = abs.split(&format!(r#"<w:lvl w:ilvl="{lv}">"#)).nth(1).and_then(|x| x.split("</w:lvl>").next()).unwrap();
                assert!(one.contains(&format!(r#"<w:lvlText w:val="{}"/>"#, d.file_text)), "{} level {lv}: {one}", preset.id);
                assert!(one.contains(&format!(r#"<w:ind w:left="{}" w:hanging="{}"/>"#, d.left, d.hang)), "{} level {lv}: {one}", preset.id);
                assert!(one.contains(if d.right { r#"<w:lvlJc w:val="right"/>"# } else { r#"<w:lvlJc w:val="left"/>"# }), "{} level {lv}", preset.id);
            }
            let d = parts.get("word/document.xml").unwrap();
            assert!(d.contains(r#"<w:ilvl w:val="1"/><w:numId w:val="3"/>"#), "the level and the list: {d}");
            assert!(d.contains(r#"<w:numId w:val="4"/>"#), "the second application is another list: {d}");
            assert!(!d.contains(r#"w:left="420""#), "the level indent is the numbering's: {d}");
            assert!(n.contains(r#"<w:num w:numId="3"><w:abstractNumId w:val="3"/></w:num>"#) && n.contains(r#"<w:num w:numId="4">"#), "{n}");
        }
    }

    /// A package that has numbering of its own keeps it, and the lists the gallery adds are
    /// appended after its definitions with numbers that are free (17.9.17: abstract definitions
    /// come before the `w:num` elements)
    #[test]
    fn the_lists_of_the_gallery_are_added_to_the_numbering_the_package_has() {
        let mut a = plain_para("元");
        a.list = typeset::ListKind::Bullet;
        a.list_text = Some("○".into());
        let doc = typeset::Document { blocks: vec![typeset::Block::Para(a)], ..Default::default() };
        let mut buf = Cursor::new(Vec::new());
        crate::write_with_report(&doc, None::<Cursor<Vec<u8>>>, None, &mut buf).expect("first");
        let orig = buf.into_inner();
        let (mut back, _) = crate::read(Cursor::new(orig.clone())).expect("read");
        let old_id = back.paragraphs().next().unwrap().list_id;
        let multi = typeset::presets_of(typeset::PresetKind::Multi).next().unwrap();
        let bullet = typeset::presets_of(typeset::PresetKind::Bullet).nth(2).unwrap();
        let mut blocks = back.blocks.clone();
        blocks.push(typeset::Block::Para(preset_para("新1", multi, 0)));
        blocks.push(typeset::Block::Para(preset_para("新2", bullet, 0)));
        back.blocks = blocks;
        let mut out = Cursor::new(Vec::new());
        crate::write_with_report(&back, Some(Cursor::new(orig)), None, &mut out).expect("second");
        let bytes = out.into_inner();
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes.clone())).unwrap();
        let mut n = String::new();
        std::io::Read::read_to_string(&mut zip.by_name("word/numbering.xml").unwrap(), &mut n).unwrap();
        let mut d = String::new();
        std::io::Read::read_to_string(&mut zip.by_name("word/document.xml").unwrap(), &mut d).unwrap();
        // The original has numId 1 to 3 (two defaults and the list of "元")
        assert!(n.contains(r#"<w:abstractNum w:abstractNumId="3">"#) && n.contains(r#"<w:abstractNum w:abstractNumId="4">"#) && n.contains(r#"<w:abstractNum w:abstractNumId="5">"#), "{n}");
        assert_eq!(n.matches("<w:abstractNum ").count(), 5);
        assert_eq!(n.matches("<w:num ").count(), 5);
        let last_abs = n.rfind("</w:abstractNum>").unwrap();
        assert!(n.find("<w:num ").unwrap() > last_abs, "abstract definitions before numbers: {n}");
        assert!(d.contains(r#"<w:numId w:val="4"/>"#) && d.contains(r#"<w:numId w:val="5"/>"#), "{d}");
        let (again, _) = crate::read(Cursor::new(bytes)).expect("read again");
        let ps: Vec<_> = again.paragraphs().collect();
        assert_eq!(ps[0].list_id, old_id);
        assert_eq!(ps[2].list_text.as_deref(), Some("\u{25aa}"));
    }

    /// A drop cap of an odt keeps its lines, its letters, its distance and the face of its style
    #[test]
    fn a_drop_cap_of_an_odt_keeps_lines_letters_and_distance() {
        let mut p = plain_para("桜の花が咲く");
        p.dropcap = true;
        p.dropcap_odf = Some(typeset::DropCapOdf {
            lines: 3, length: 2, distance_mm: 2.0,
            style: Some(typeset::DropCapStyle { name: "Cap".into(), fmt: typeset::CharFormat { bold: true, ..Default::default() }, font: Some("Mincho".into()) }),
        });
        let doc = typeset::Document { blocks: vec![typeset::Block::Para(p)], ..Default::default() };
        let (rep, parts, _) = written_parts(&doc);
        let x = parts.get("word/document.xml").unwrap();
        assert!(x.contains(r#"w:dropCap="drop" w:lines="3" w:hSpace="113""#), "{x}");
        assert!(x.contains("<w:t xml:space=\"preserve\">桜の</w:t>") && x.contains("花が咲く") && !x.contains("桜の花"), "{x}");
        assert!(x.contains(r#"w:ascii="Mincho""#) && x.contains("<w:b/>"), "{x}");
        assert!(rep.notes.is_empty(), "{:?}", rep.notes);
    }

    /// What the docx has no element for is said in the notes: a hidden section, East Asian text set
    /// apart from the other text, the format of a drop cap's style beyond its face and weight
    #[test]
    fn what_the_docx_cannot_hold_is_reported() {
        let doc = typeset::Document {
            blocks: vec![typeset::Block::Para(plain_para("本文"))],
            hidden_sections: vec![typeset::HiddenSection { name: "S".into(), display: "none".into(), ..Default::default() }],
            ..Default::default()
        };
        let (rep, _, _) = written_parts(&doc);
        assert!(rep.notes.iter().any(|n| n.contains("非表示のセクション") && n.contains("保存で失われる")), "{:?}", rep.notes);
        let mut st = typeset::StyleInfo { id: "a".into(), name: "a".into(), kind: "paragraph".into(), ..Default::default() };
        st.look.size_pt = Some(10.5);
        st.look.size_asian_pt = Some(12.0);
        let doc = typeset::Document { blocks: vec![typeset::Block::Para(plain_para("本文"))], styles: vec![st], ..Default::default() };
        let (rep, _, _) = written_parts(&doc);
        assert!(rep.notes.iter().any(|n| n.contains("和文だけ別")), "{:?}", rep.notes);
        let mut p = plain_para("桜");
        p.dropcap = true;
        p.dropcap_odf = Some(typeset::DropCapOdf { lines: 2, length: 1, distance_mm: 0.0, style: Some(typeset::DropCapStyle { name: "C".into(), fmt: typeset::CharFormat { underline: true, ..Default::default() }, font: None }) });
        let doc = typeset::Document { blocks: vec![typeset::Block::Para(p)], ..Default::default() };
        let (rep, _, _) = written_parts(&doc);
        assert!(rep.notes.iter().any(|n| n.contains("ドロップキャップ")), "{:?}", rep.notes);
    }
}

/// `mc:AlternateContent` (ECMA-376 Part 3, 10.1 Markup Compatibility, `Choice` and `Fallback`):
/// the file holds one picture in two forms, and a save keeps it as one element
#[cfg(test)]
mod alternate_content_tests {
    const W: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:v="urn:schemas-microsoft-com:vml" xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape" xmlns:wpg="http://schemas.microsoft.com/office/word/2010/wordprocessingGroup""#;

    fn doc_xml(run: &str) -> String {
        format!(r#"<w:document {W}><w:body><w:p><w:r><w:t>前</w:t></w:r>{run}<w:r><w:t>後</w:t></w:r></w:p></w:body></w:document>"#)
    }

    const ALT: &str = concat!(
        r#"<w:r><mc:AlternateContent><mc:Choice Requires="wpg"><w:drawing><wp:anchor distT="0" distB="0" distL="0" distR="0" simplePos="0" relativeHeight="1" behindDoc="1" locked="0" layoutInCell="1" allowOverlap="1">"#,
        r#"<wp:simplePos x="0" y="0"/><wp:positionH relativeFrom="column"><wp:posOffset>0</wp:posOffset></wp:positionH><wp:positionV relativeFrom="paragraph"><wp:posOffset>0</wp:posOffset></wp:positionV>"#,
        r#"<wp:extent cx="3600000" cy="3600000"/><wp:wrapNone/><wp:docPr id="1" name="bg"/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic><pic:nvPicPr><pic:cNvPr id="1" name="bg"/><pic:cNvPicPr/></pic:nvPicPr>"#,
        r#"<pic:blipFill><a:blip r:embed="rId10"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="3600000" cy="3600000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:anchor></w:drawing></mc:Choice>"#,
        r##"<mc:Fallback><w:pict><v:shape id="p1" type="#_x0000_t75" style="position:absolute;width:283pt;height:283pt"><v:imagedata r:id="rId10"/></v:shape></w:pict></mc:Fallback></mc:AlternateContent></w:r>"##,
    );

    /// A picture written with its fallback is one picture: the drawing and the VML are inside
    /// one `mc:AlternateContent`, never two siblings (Word and LibreOffice draw both)
    #[test]
    fn a_picture_with_a_fallback_is_written_as_one_alternate_content() {
        let (doc, _) = crate::parse_document_xml(&doc_xml(ALT));
        let out = crate::write_document_xml(&doc);
        assert_eq!(out.matches("<mc:AlternateContent").count(), 1, "{out}");
        assert_eq!(out.matches("<mc:Choice").count(), 1, "{out}");
        assert_eq!(out.matches("<mc:Fallback").count(), 1, "{out}");
        assert_eq!(out.matches("<w:drawing").count(), 1, "{out}");
        assert_eq!(out.matches("<w:pict").count(), 1, "{out}");
        // The prefix `Requires` names is declared in scope
        assert!(out.contains("xmlns:wpg="), "{out}");
        // The saved file reads again to the same single picture
        let (doc2, _) = crate::parse_document_xml(&out);
        assert_eq!(doc2.paragraphs().next().unwrap().anchors.len(), 1);
        assert_eq!(crate::write_document_xml(&doc2).matches("<w:drawing").count(), 1);
        assert_eq!(doc2.body_text(), "前後");
    }
    /// A VML picture (`w:object` with `v:imagedata`) is written back as it was read, and no
    /// second, DrawingML copy of its picture is added beside it
    #[test]
    fn a_vml_picture_gets_no_second_copy_on_save() {
        let obj = r##"<w:r><w:object w:dxaOrig="2000" w:dyaOrig="1000"><v:shape id="s1" type="#_x0000_t75" style="width:100pt;height:50pt"><v:imagedata r:id="rId7"/></v:shape></w:object></w:r>"##;
        let mut media = std::collections::BTreeMap::new();
        media.insert("rId7".to_string(), std::sync::Arc::new(vec![0x89, b'P', b'N', b'G', 1, 2, 3]));
        let (doc, _) = crate::parse_document_with(&doc_xml(obj), &media);
        assert_eq!(doc.paragraphs().next().unwrap().images.len(), 1, "the picture is not read");
        let out = crate::write_document_xml(&doc);
        assert_eq!(out.matches("<w:object").count(), 1, "{out}");
        assert_eq!(out.matches("<wp:inline").count(), 0, "a second copy: {out}");
    }

    /// A prefix an element inside the Choice declares for itself does not cover the Fallback that
    /// uses it: the run still declares it (an unbound prefix makes the file unreadable)
    #[test]
    fn a_prefix_declared_inside_the_choice_is_still_declared_for_the_fallback() {
        let alt = concat!(
            r#"<w:r><mc:AlternateContent><mc:Choice Requires="wps"><w:drawing><wp:inline><wp:extent cx="100" cy="100"/>"#,
            r#"<wps:wsp><wps:cNvPr xmlns:vv="urn:schemas-microsoft-com:vml" xmlns:oo="urn:schemas-microsoft-com:office:office"/></wps:wsp></wp:inline></w:drawing></mc:Choice>"#,
            r#"<mc:Fallback><w:pict><vv:rect oo:spid="x"/></w:pict></mc:Fallback></mc:AlternateContent></w:r>"#,
        );
        // `vv` and `oo` are made up: the root declares them under other names than the reader knows
        let x = doc_xml(alt).replace("<w:document ", r#"<w:document xmlns:vv="urn:schemas-microsoft-com:vml" xmlns:oo="urn:schemas-microsoft-com:office:office" "#);
        let (doc, _) = crate::parse_document_xml(&x);
        let out = crate::write_document_xml(&doc);
        assert_eq!(out.matches("<mc:AlternateContent").count(), 1, "{out}");
        let r = out.find("<w:r ").unwrap();
        let head = &out[r..out[r..].find('>').unwrap() + r];
        assert!(head.contains("xmlns:vv=") && head.contains("xmlns:oo="), "{head}");
    }
}

/// Content controls (`w:sdt`, ECMA-376 17.5.2) that the model has no field for are written back
/// as the file had them
#[cfg(test)]
mod cs_props_tests {
    const W: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main""#;

    fn xml(rpr: &str) -> String {
        format!(r#"<w:document {W}><w:body><w:p><w:r><w:rPr>{rpr}</w:rPr><w:t>نص</w:t></w:r></w:p></w:body></w:document>"#)
    }

    /// The complex script font, size and weight of a run (an Arabic or Hebrew document) come back
    #[test]
    fn complex_script_properties_are_written_back() {
        let x = xml(r#"<w:rFonts w:ascii="Arial" w:hAnsi="Arial" w:cs="Tahoma"/><w:b/><w:bCs/><w:i w:val="0"/><w:iCs w:val="0"/><w:sz w:val="20"/><w:szCs w:val="28"/><w:rtl/>"#);
        let (doc, _) = crate::parse_document_xml(&x);
        let out = crate::write_document_xml(&doc);
        for k in [r#"w:cs="Tahoma""#, "<w:bCs/>", r#"<w:iCs w:val="0"/>"#, r#"<w:szCs w:val="28"/>"#, "<w:rtl/>"] {
            assert!(out.contains(k), "{k} is lost: {out}");
        }
        // Written again, read again: the same
        let (doc2, _) = crate::parse_document_xml(&out);
        assert_eq!(crate::write_document_xml(&doc2).matches("Cs").count(), out.matches("Cs").count());
    }

    /// A size the app changed goes to the complex script size too, as Word does
    #[test]
    fn a_changed_size_changes_the_complex_script_size() {
        let (mut doc, _) = crate::parse_document_xml(&xml(r#"<w:sz w:val="20"/><w:szCs w:val="20"/>"#));
        for b in doc.blocks.iter_mut() {
            if let typeset::Block::Para(p) = b {
                for r in p.runs.iter_mut() {
                    r.size_pt = Some(14.0);
                }
            }
        }
        let out = crate::write_document_xml(&doc);
        assert!(out.contains(r#"<w:sz w:val="28"/>"#) && out.contains(r#"<w:szCs w:val="28"/>"#), "{out}");
    }
}

#[cfg(test)]
mod ind_chars_tests {
    const W: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main""#;

    fn xml(ind: &str) -> String {
        format!(r#"<w:document {W}><w:body><w:p><w:pPr><w:ind {ind}/></w:pPr><w:r><w:t>字</w:t></w:r></w:p></w:body></w:document>"#)
    }

    /// The indents in characters (ECMA-376 17.3.1.12) come back with the twips Word wrote
    #[test]
    fn character_unit_indents_are_written_back() {
        for ind in [
            r#"w:left="420" w:leftChars="200" w:right="210" w:rightChars="100" w:firstLine="210" w:firstLineChars="100""#,
            r#"w:left="420" w:leftChars="200" w:hanging="210" w:hangingChars="100""#,
            r#"w:leftChars="150" w:rightChars="50""#,
        ] {
            let (doc, _) = crate::parse_document_xml(&xml(ind));
            let out = crate::write_document_xml(&doc);
            for a in ind.split(' ').filter(|a| a.contains("Chars")) {
                assert!(out.contains(a), "{a} is lost from {ind}: {out}");
            }
            // And the file written reads again to the same indents
            let (doc2, _) = crate::parse_document_xml(&out);
            let out2 = crate::write_document_xml(&doc2);
            for a in ind.split(' ').filter(|a| a.contains("Chars")) {
                assert!(out2.contains(a), "{a} is lost the second time: {out2}");
            }
        }
    }

    /// A 0 the file states puts the style's indent away, and it is still stated after a save
    #[test]
    fn a_stated_zero_indent_is_written_back() {
        let (doc, _) = crate::parse_document_xml(&xml(r#"w:left="0" w:right="0""#));
        let out = crate::write_document_xml(&doc);
        assert!(out.contains(r#"w:left="0""#) && out.contains(r#"w:right="0""#), "{out}");
    }

    /// An indent the app changed is written from the model: the characters would take over it
    #[test]
    fn a_changed_indent_drops_the_characters() {
        let (mut doc, _) = crate::parse_document_xml(&xml(r#"w:left="420" w:leftChars="200""#));
        for b in doc.blocks.iter_mut() {
            if let typeset::Block::Para(p) = b {
                p.left_twips = 840;
            }
        }
        let out = crate::write_document_xml(&doc);
        assert!(out.contains(r#"w:left="840""#) && !out.contains("leftChars"), "{out}");
    }
}

#[cfg(test)]
mod sdt_keep_tests {
    const W: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:w15="http://schemas.microsoft.com/office/word/2012/wordml" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml""#;

    fn xml(body: &str) -> String {
        format!(r#"<w:document {W}><w:body>{body}</w:body></w:document>"#)
    }

    /// A control with a placeholder, an id, a data binding and a lock, over two runs, and a control
    /// in a control
    #[test]
    fn a_run_level_control_with_a_placeholder_is_written_back() {
        let x = xml(concat!(
            r#"<w:p><w:r><w:t>前</w:t></w:r>"#,
            r#"<w:sdt><w:sdtPr><w:id w:val="123"/><w:placeholder><w:docPart w:val="DefaultPlaceholder_1"/></w:placeholder><w:showingPlcHdr/><w15:appearance w15:val="hidden"/>"#,
            r#"<w:lock w:val="sdtLocked"/><w:dataBinding w:prefixMappings="" w:xpath="/a/b" w:storeItemID="{X}"/><w:text/></w:sdtPr><w:sdtEndPr><w:rPr><w:b/></w:rPr></w:sdtEndPr>"#,
            r#"<w:sdtContent><w:r><w:rPr><w:rStyle w:val="PlaceholderText"/></w:rPr><w:t>ここに入力</w:t></w:r><w:r><w:rPr><w:i/></w:rPr><w:t>続き</w:t></w:r></w:sdtContent></w:sdt>"#,
            r#"<w:r><w:t>後</w:t></w:r>"#,
            r#"<w:sdt><w:sdtPr><w:id w:val="1"/></w:sdtPr><w:sdtContent><w:r><w:t>外</w:t></w:r>"#,
            r#"<w:sdt><w:sdtPr><w:id w:val="2"/><w:richText/></w:sdtPr><w:sdtContent><w:r><w:t>内</w:t></w:r></w:sdtContent></w:sdt>"#,
            r#"<w:r><w:t>外2</w:t></w:r></w:sdtContent></w:sdt></w:p>"#,
        ));
        let (doc, _) = crate::parse_document_xml(&x);
        assert_eq!(doc.body_text(), "前ここに入力続き後外内外2");
        let out = crate::write_document_xml(&doc);
        assert_eq!(out.matches("<w:sdt>").count(), 3, "{out}");
        assert_eq!(out.matches("</w:sdt>").count(), 3, "{out}");
        for k in ["<w:showingPlcHdr/>", "w:docPart w:val=\"DefaultPlaceholder_1\"", "<w:lock w:val=\"sdtLocked\"/>", "<w:dataBinding", "w15:appearance", "<w:sdtEndPr>", "<w:richText/>", r#"<w:id w:val="123"/>"#, r#"<w:id w:val="2"/>"#] {
            assert!(out.contains(k), "{k} is lost: {out}");
        }
        // The runs of the first control are in one control, and the text is in the same order
        let first = out.find("<w:sdt>").unwrap();
        let end = out[first..].find("</w:sdt>").unwrap() + first;
        assert!(out[first..end].contains("ここに入力") && out[first..end].contains("続き"), "{out}");
        // The saved file reads again to the same controls
        let (doc2, _) = crate::parse_document_xml(&out);
        assert_eq!(crate::write_document_xml(&doc2).matches("<w:sdt>").count(), 3);
        assert_eq!(doc2.body_text(), doc.body_text());
    }

    /// A control around cells (in a `w:tr`) or around rows (in a `w:tbl`) is written around them
    /// again, one control over several cells, and one that is a field of the app (a check box)
    #[test]
    fn a_control_around_cells_or_rows_is_written_back() {
        let x = xml(concat!(
            r#"<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w="2000"/><w:gridCol w:w="2000"/><w:gridCol w:w="2000"/></w:tblGrid>"#,
            r#"<w:tr><w:tc><w:p><w:r><w:t>a</w:t></w:r></w:p></w:tc>"#,
            r#"<w:sdt><w:sdtPr><w:id w:val="31"/><w:tag w:val="cells"/></w:sdtPr><w:sdtContent>"#,
            r#"<w:tc><w:p><w:r><w:t>b</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>c</w:t></w:r></w:p></w:tc></w:sdtContent></w:sdt></w:tr>"#,
            r#"<w:sdt><w:sdtPr><w:id w:val="32"/><w:tag w:val="rows"/></w:sdtPr><w:sdtContent>"#,
            r#"<w:tr><w:tc><w:p><w:r><w:t>d</w:t></w:r></w:p></w:tc>"#,
            r#"<w:sdt><w:sdtPr><w:id w:val="33"/><w14:checkbox><w14:checked w14:val="0"/></w14:checkbox></w:sdtPr><w:sdtContent>"#,
            r#"<w:tc><w:p><w:r><w:t>☐</w:t></w:r></w:p></w:tc></w:sdtContent></w:sdt><w:tc><w:p/></w:tc></w:tr>"#,
            r#"<w:tr><w:tc><w:p><w:r><w:t>g</w:t></w:r></w:p></w:tc><w:tc><w:p/></w:tc><w:tc><w:p/></w:tc></w:tr>"#,
            r#"</w:sdtContent></w:sdt></w:tbl>"#,
        ));
        let (doc, _) = crate::parse_document_xml(&x);
        let out = crate::write_document_xml(&doc);
        assert_eq!(out.matches("<w:sdt>").count(), 3, "{out}");
        assert_eq!(out.matches("</w:sdt>").count(), 3, "{out}");
        assert!(out.contains(r#"w:val="cells""#) && out.contains(r#"w:val="rows""#) && out.contains("w14:checkbox"), "{out}");
        // The control of cells sits in the row around the cells b and c, not around the row
        let cells = out.find("cells").unwrap();
        let tr = out[..cells].rfind("<w:tr>").unwrap();
        assert!(!out[tr..cells].contains("</w:tr>"), "the control left its row: {out}");
        let end = out[cells..].find("</w:sdt>").unwrap() + cells;
        assert!(out[cells..end].contains(">b<") && out[cells..end].contains(">c<") && !out[cells..end].contains("</w:tr>"), "{out}");
        // The control of rows holds both rows it held
        let rows = out.find("rows").unwrap();
        let end = out[rows..].find("g</w:t>").unwrap() + rows;
        assert!(out[rows..end].contains(">d<"), "{out}");
        assert!(out[end..].find("</w:tr></w:sdtContent></w:sdt></w:tbl>").is_some(), "{out}");
        // Reading what was written gives the same
        let (doc2, _) = crate::parse_document_xml(&out);
        assert_eq!(crate::write_document_xml(&doc2).matches("<w:sdt>").count(), 3);
        assert_eq!(doc2.body_text(), doc.body_text());
    }

    /// A row that is deleted takes its control's start with it; the end is not written twice
    #[test]
    fn the_control_of_a_deleted_row_is_not_ended_twice() {
        let x = xml(concat!(
            r#"<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w="2000"/></w:tblGrid>"#,
            r#"<w:sdt><w:sdtPr><w:id w:val="32"/></w:sdtPr><w:sdtContent>"#,
            r#"<w:tr><w:tc><w:p><w:r><w:t>d</w:t></w:r></w:p></w:tc></w:tr>"#,
            r#"<w:tr><w:tc><w:p><w:r><w:t>g</w:t></w:r></w:p></w:tc></w:tr>"#,
            r#"</w:sdtContent></w:sdt></w:tbl>"#,
        ));
        let (mut doc, _) = crate::parse_document_xml(&x);
        for b in doc.blocks.iter_mut() {
            if let typeset::Block::Table(t) = b {
                t.rows.remove(0);
            }
        }
        let out = crate::write_document_xml(&doc);
        assert_eq!(out.matches("<w:sdt>").count(), out.matches("</w:sdt>").count(), "{out}");
    }

    /// A control that holds only a picture (`w:picture`) is written around the drawing again
    #[test]
    fn a_picture_control_is_written_around_its_drawing() {
        let x = xml(concat!(
            r#"<w:p><w:r><w:t>前</w:t></w:r><w:sdt><w:sdtPr><w:id w:val="5"/><w:picture/></w:sdtPr><w:sdtContent>"#,
            r#"<w:r><w:drawing><wp:inline xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"><wp:extent cx="100" cy="100"/><wp:docPr id="1" name="p"/></wp:inline></w:drawing></w:r>"#,
            r#"</w:sdtContent></w:sdt></w:p>"#,
        ));
        let (doc, _) = crate::parse_document_xml(&x);
        let out = crate::write_document_xml(&doc);
        assert_eq!(out.matches("<w:sdt>").count(), 1, "{out}");
        assert!(out.contains("<w:picture/>") && out.contains("wp:inline"), "{out}");
        let s = out.find("<w:sdt>").unwrap();
        let e = out.find("</w:sdt>").unwrap();
        assert!(out[s..e].contains("wp:inline"), "the drawing is outside the control: {out}");
        let (doc2, _) = crate::parse_document_xml(&out);
        assert_eq!(crate::write_document_xml(&doc2).matches("<w:sdt>").count(), 1);
    }

    /// A control the app edited (its name changed) is written from the model, not from the file
    #[test]
    fn an_edited_control_is_written_from_the_model() {
        let x = xml(r#"<w:p><w:sdt><w:sdtPr><w:alias w:val="氏名"/><w:tag w:val="n"/><w:showingPlcHdr/><w:text/></w:sdtPr><w:sdtContent><w:r><w:t>甲</w:t></w:r></w:sdtContent></w:sdt></w:p>"#);
        let (mut doc, _) = crate::parse_document_xml(&x);
        let out = crate::write_document_xml(&doc);
        assert!(out.contains("showingPlcHdr"), "{out}");
        for b in doc.blocks.iter_mut() {
            if let typeset::Block::Para(p) = b {
                for r in p.runs.iter_mut() {
                    r.fmt.sdt.as_deref_mut().unwrap().alias = "名前".into();
                }
            }
        }
        let out = crate::write_document_xml(&doc);
        assert!(out.contains("名前") && !out.contains("氏名"), "{out}");
        assert_eq!(out.matches("<w:sdt>").count(), 1, "{out}");
    }
    /// A control that holds paragraphs (a cover page, a rich text block) is written around the
    /// paragraphs it held, in the body and in a cell
    #[test]
    fn a_block_level_control_is_written_around_its_paragraphs() {
        let x = xml(concat!(
            r#"<w:p><w:r><w:t>前</w:t></w:r></w:p>"#,
            r#"<w:sdt><w:sdtPr><w:id w:val="7"/><w:docPartObj><w:docPartGallery w:val="Cover Pages"/><w:docPartUnique/></w:docPartObj></w:sdtPr>"#,
            r#"<w:sdtContent><w:p><w:r><w:t>表紙1</w:t></w:r></w:p><w:p><w:r><w:t>表紙2</w:t></w:r></w:p></w:sdtContent></w:sdt>"#,
            r#"<w:p><w:r><w:t>後</w:t></w:r></w:p>"#,
            r#"<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w="4000"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tcW w:w="4000" w:type="dxa"/></w:tcPr>"#,
            r#"<w:sdt><w:sdtPr><w:alias w:val="欄名"/><w:tag w:val="t8"/><w:id w:val="8"/><w:richText/></w:sdtPr><w:sdtContent><w:p><w:r><w:t>欄</w:t></w:r></w:p></w:sdtContent></w:sdt>"#,
            r#"</w:tc></w:tr></w:tbl>"#,
        ));
        let (doc, _) = crate::parse_document_xml(&x);
        let out = crate::write_document_xml(&doc);
        assert_eq!(out.matches("<w:sdt>").count(), 2, "{out}");
        assert_eq!(out.matches("</w:sdt>").count(), 2, "{out}");
        assert!(out.contains("w:docPartGallery w:val=\"Cover Pages\""), "{out}");
        assert!(out.contains("<w:richText/>") && out.matches("欄名").count() == 1, "{out}");
        let a = out.find("<w:sdt>").unwrap();
        let b = out.find("</w:sdt>").unwrap();
        assert!(out[a..b].contains("表紙1") && out[a..b].contains("表紙2"), "{out}");
        assert!(!out[a..b].contains("後"), "{out}");
        // The second one is inside the cell
        let c = out.rfind("<w:sdt>").unwrap();
        assert!(out[..c].rfind("<w:tc>").is_some() && out[c..].find("</w:tc>").unwrap() > out[c..].find("</w:sdt>").unwrap(), "{out}");
        // Read again: the same
        let (doc2, _) = crate::parse_document_xml(&out);
        assert_eq!(crate::write_document_xml(&doc2).matches("<w:sdt>").count(), 2);
    }

    /// A paragraph that took the start or the end of a control away (deleted, joined) leaves no
    /// end without a start in the file
    #[test]
    fn a_control_whose_start_is_gone_is_not_ended_twice() {
        let x = xml(r#"<w:sdt><w:sdtPr><w:id w:val="7"/></w:sdtPr><w:sdtContent><w:p><w:r><w:t>一</w:t></w:r></w:p><w:p><w:r><w:t>二</w:t></w:r></w:p></w:sdtContent></w:sdt>"#);
        let (mut doc, _) = crate::parse_document_xml(&x);
        // The first paragraph is deleted: its start goes with it
        doc.blocks.remove(0);
        let out = crate::write_document_xml(&doc);
        assert_eq!(out.matches("<w:sdt>").count(), out.matches("</w:sdt>").count(), "{out}");
        // The last paragraph is deleted: the end goes with it, and the body ends the control
        let (mut doc, _) = crate::parse_document_xml(&x);
        doc.blocks.pop();
        let out = crate::write_document_xml(&doc);
        assert_eq!(out.matches("<w:sdt>").count(), 1, "{out}");
        assert_eq!(out.matches("</w:sdt>").count(), 1, "{out}");
    }
}

/// A tab stop a paragraph takes away from its style (`w:tab w:val="clear"`) is written back
#[cfg(test)]
mod tab_clear_tests {
    #[test]
    fn a_cleared_tab_stop_is_written_back() {
        let x = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:pPr><w:tabs><w:tab w:val="clear" w:pos="4252"/><w:tab w:val="right" w:pos="9000"/><w:tab w:val="clear" w:pos="8504"/></w:tabs></w:pPr><w:r><w:t>甲</w:t></w:r></w:p></w:body></w:document>"#;
        let (doc, _) = crate::parse_document_xml(x);
        let p = doc.paragraphs().next().unwrap();
        assert_eq!(p.tab_clears, vec![4252, 8504]);
        assert_eq!(p.tab_stops.len(), 1);
        let out = crate::write_document_xml(&doc);
        let a = out.find("<w:tabs>").expect(&out);
        let tabs = &out[a..out.find("</w:tabs>").unwrap()];
        let pos: Vec<&str> = tabs.split("w:pos=\"").skip(1).map(|r| r.split('"').next().unwrap()).collect();
        assert_eq!(pos, ["9000", "4252", "8504"], "{out}");
        assert!(tabs.contains(r#"<w:tab w:val="clear" w:pos="4252"/>"#), "{out}");
    }
}

/// A paragraph in a positioned frame keeps its `w:framePr` (ECMA-376 17.3.1.11)
#[cfg(test)]
mod frame_pr_tests {
    #[test]
    fn a_positioned_frame_is_written_back() {
        let x = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:pPr><w:keepNext/><w:framePr w:w="2000" w:h="900" w:hRule="exact" w:hSpace="180" w:wrap="around" w:vAnchor="page" w:hAnchor="page" w:x="1000" w:y="2000"/><w:widowControl w:val="0"/></w:pPr><w:r><w:t>枠</w:t></w:r></w:p><w:p><w:pPr><w:framePr w:dropCap="drop" w:lines="2"/></w:pPr><w:r><w:t>桜の花</w:t></w:r></w:p><w:p><w:r><w:t>外</w:t></w:r></w:p></w:body></w:document>"#;
        let (doc, _) = crate::parse_document_xml(x);
        let ps: Vec<_> = doc.paragraphs().collect();
        assert!(ps[0].frame_pr.is_some());
        assert!(ps.iter().skip(1).all(|p| p.frame_pr.is_none()), "a drop cap or a plain paragraph has a frame");
        let out = crate::write_document_xml(&doc);
        let a = out.find("<w:framePr w:w=\"2000\"").expect(&out);
        assert!(out[a..].starts_with("<w:framePr w:w=\"2000\" w:h=\"900\" w:hRule=\"exact\" w:hSpace=\"180\" w:wrap=\"around\" w:vAnchor=\"page\" w:hAnchor=\"page\" w:x=\"1000\" w:y=\"2000\"/><w:widowControl"), "{out}");
        assert_eq!(out.matches("<w:framePr").count(), 2, "{out}");
    }
}

/// A run that does not snap to the document grid keeps saying so (`w:snapToGrid`, 17.3.2.34)
#[cfg(test)]
mod run_snap_tests {
    #[test]
    fn a_run_that_does_not_snap_to_the_grid_is_written_back() {
        let x = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:pPr><w:rPr><w:snapToGrid w:val="0"/></w:rPr></w:pPr><w:r><w:rPr><w:snapToGrid w:val="0"/></w:rPr><w:t>甲</w:t></w:r><w:r><w:t>乙</w:t></w:r></w:p></w:body></w:document>"#;
        let (doc, _) = crate::parse_document_xml(x);
        let p = doc.paragraphs().next().unwrap();
        assert!(p.runs[0].fmt.no_snap && !p.runs[1].fmt.no_snap, "{:?}", p.runs);
        let out = crate::write_document_xml(&doc);
        // The run's and the paragraph mark's
        assert_eq!(out.matches("<w:snapToGrid w:val=\"0\"/>").count(), 2, "{out}");
        let (doc2, _) = crate::parse_document_xml(&out);
        assert!(doc2.paragraphs().next().unwrap().runs[0].fmt.no_snap);
    }
}

/// `w:rFonts w:hint="eastAsia"` of a run is written back (17.3.2.26)
#[cfg(test)]
mod font_hint_tests {
    #[test]
    fn the_east_asian_hint_of_a_run_is_written_back() {
        let x = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:rPr><w:rFonts w:hint="eastAsia"/></w:rPr><w:t>(このテキスト) 例</w:t></w:r><w:r><w:t>plain</w:t></w:r></w:p></w:body></w:document>"#;
        let (doc, _) = crate::parse_document_xml(x);
        let out = crate::write_document_xml(&doc);
        assert_eq!(out.matches("w:hint=\"eastAsia\"").count(), 1, "{out}");
        let (doc2, _) = crate::parse_document_xml(&out);
        let p = doc2.paragraphs().next().unwrap();
        assert!(p.runs[0].fmt.hint_ea && !p.runs.last().unwrap().fmt.hint_ea, "{:?}", p.runs);
    }
}

#[cfg(test)]
mod save_loss_round3_tests {
    const NS: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main""#;
    fn rt(body: &str) -> String {
        let x = format!(r#"<w:document {NS}><w:body>{body}</w:body></w:document>"#);
        let (doc, _) = crate::parse_document_xml(&x);
        crate::write_document_xml(&doc)
    }

    #[test]
    fn widow_control_in_an_empty_cell_paragraph_is_kept() {
        let out = rt(r#"<w:tbl><w:tblGrid><w:gridCol w:w="2000"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tcW w:w="2000" w:type="dxa"/></w:tcPr><w:p><w:pPr><w:widowControl/><w:jc w:val="left"/><w:rPr><w:sz w:val="18"/></w:rPr></w:pPr></w:p></w:tc></w:tr></w:tbl><w:p><w:pPr><w:widowControl/></w:pPr></w:p><w:p><w:pPr><w:widowControl w:val="0"/></w:pPr><w:r><w:t>x</w:t></w:r></w:p><w:p><w:pPr><w:widowControl/><w:jc w:val="left"/><w:rPr><w:rFonts w:asciiTheme="majorEastAsia" w:hAnsiTheme="majorEastAsia" w:cstheme="minorBidi"/><w:sz w:val="20"/></w:rPr></w:pPr></w:p><w:p><w:pPr><w:widowControl/><w:snapToGrid w:val="0"/><w:jc w:val="left"/><w:rPr><w:szCs w:val="22"/></w:rPr></w:pPr></w:p>"#);
        assert_eq!(out.matches("<w:widowControl").count(), 5, "{out}");
        assert_eq!(out.matches("<w:snapToGrid").count(), 1, "{out}");
    }
}

/// Round trip of the docx files of a list (`OW_RT_LIST`, one path a line) into `OW_RT_DIR/<n>.docx`,
/// to look at what the writer keeps without the whole app; run with `--ignored`
#[cfg(test)]
#[test]
#[ignore]
fn roundtrip_list_for_a_look() {
    let (Ok(l), Ok(d)) = (std::env::var("OW_RT_LIST"), std::env::var("OW_RT_DIR")) else { return };
    std::fs::create_dir_all(&d).unwrap();
    for (n, i) in std::fs::read_to_string(l).unwrap().lines().filter(|l| !l.trim().is_empty()).enumerate() {
        let Ok(f) = std::fs::File::open(i) else { continue };
        let Ok((doc, _)) = crate::read(f) else { continue };
        let dst = std::fs::File::create(format!("{d}/{n:03}.docx")).unwrap();
        let _ = crate::write_with(&doc, Some(std::fs::File::open(i).unwrap()), dst);
    }
}

#[cfg(test)]
mod drawing_run_rpr_tests {
    /// A run that holds only a drawing keeps its own run properties (ECMA-376 17.3.2.28)
    #[test]
    fn a_drawing_run_keeps_its_run_properties() {
        let x = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><w:body><w:p><w:r><w:rPr><w:noProof/><w:lang w:val="en-US"/></w:rPr><w:drawing><wp:inline><wp:extent cx="914400" cy="914400"/><wp:docPr id="1" name="x"/><a:graphic/></wp:inline></w:drawing></w:r></w:p></w:body></w:document>"#;
        let (doc, _) = crate::parse_document_xml(x);
        let out = crate::write_document_xml(&doc);
        assert!(out.contains(r#"<w:rPr><w:noProof/><w:lang w:val="en-US"/></w:rPr><w:drawing>"#), "{out}");
        assert_eq!(out.matches("<w:drawing>").count(), 1, "{out}");
    }
}

#[cfg(test)]
mod ruby_kept_tests {
    /// The `w:rubyPr` and the run properties of the ruby text are written back as read
    #[test]
    fn a_ruby_keeps_its_alignment_and_fonts() {
        let x = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:ruby><w:rubyPr><w:rubyAlign w:val="distributeSpace"/><w:hps w:val="11"/><w:hpsRaise w:val="20"/><w:hpsBaseText w:val="22"/><w:lid w:val="ja-JP"/></w:rubyPr><w:rt><w:r><w:rPr><w:rFonts w:ascii="ＭＳ 明朝" w:eastAsia="ＭＳ 明朝" w:hAnsi="ＭＳ 明朝"/><w:sz w:val="11"/></w:rPr><w:t>ふりがな</w:t></w:r></w:rt><w:rubyBase><w:r><w:t>氏名</w:t></w:r></w:rubyBase></w:ruby></w:r></w:p></w:body></w:document>"#;
        let (doc, _) = crate::parse_document_xml(x);
        let out = crate::write_document_xml(&doc);
        assert!(out.contains(r#"<w:rubyAlign w:val="distributeSpace"/>"#), "{out}");
        assert!(out.contains(r#"<w:rPr><w:rFonts w:ascii="ＭＳ 明朝" w:eastAsia="ＭＳ 明朝" w:hAnsi="ＭＳ 明朝"/><w:sz w:val="11"/></w:rPr><w:t xml:space="preserve">ふりがな</w:t>"#), "{out}");
    }
}

#[cfg(test)]
mod run_flags_tests {
    const NS: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main""#;
    fn rt(body: &str) -> String {
        let x = format!(r#"<w:document {NS}><w:body>{body}</w:body></w:document>"#);
        crate::write_document_xml(&crate::parse_document_xml(&x).0)
    }

    /// `w:noProof` and `w:webHidden` of a run are written again, in the order of CT_RPr
    #[test]
    fn no_proof_and_web_hidden_are_kept() {
        let out = rt(r#"<w:p><w:r><w:rPr><w:noProof/><w:webHidden/><w:color w:val="FF0000"/></w:rPr><w:t>x</w:t></w:r><w:r><w:rPr><w:noProof w:val="0"/></w:rPr><w:t>y</w:t></w:r></w:p>"#);
        assert!(out.contains(r#"<w:rPr><w:noProof/><w:webHidden/><w:color w:val="FF0000"/></w:rPr>"#), "{out}");
        // The second run says "off" on purpose, which a style may override: written as read
        assert!(out.contains(r#"<w:rPr><w:noProof w:val="0"/></w:rPr>"#), "{out}");
    }

    /// An empty run (run properties and nothing else) is not written: it has no content for the
    /// properties to apply to (ECMA-376 17.3.2), while a bookmark next to it stays
    #[test]
    fn an_empty_run_is_dropped_and_its_bookmark_stays() {
        let out = rt(r#"<w:p><w:bookmarkStart w:id="1" w:name="m"/><w:r><w:rPr><w:rtl/><w:snapToGrid w:val="0"/></w:rPr></w:r><w:bookmarkEnd w:id="1"/><w:r><w:t>x</w:t></w:r></w:p>"#);
        assert!(out.contains(r#"w:name="m""#) && out.contains("<w:t"), "{out}");
        assert!(!out.contains("<w:rtl"), "{out}");
    }
}

#[cfg(test)]
mod rpr_raw_tests {
    const NS: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml""#;
    fn rt(body: &str) -> String {
        let x = format!(r#"<w:document {NS}><w:body>{body}</w:body></w:document>"#);
        crate::write_document_xml(&crate::parse_document_xml(&x).0)
    }

    /// The colour of an underline, and its theme colour, are written again (ECMA-376 17.3.2.40)
    #[test]
    fn an_underline_keeps_its_colour() {
        let out = rt(r#"<w:p><w:r><w:rPr><w:u w:val="double" w:color="FF0000" w:themeColor="accent2" w:themeShade="BF"/></w:rPr><w:t>x</w:t></w:r></w:p>"#);
        assert!(out.contains(r#"<w:u w:val="double" w:color="FF0000" w:themeColor="accent2" w:themeShade="BF"/>"#), "{out}");
    }

    /// Explicit values that override a style, and properties with no field, are written as read
    #[test]
    fn explicit_off_values_and_unmodelled_properties_are_kept() {
        let out = rt(r#"<w:p><w:r><w:rPr><w:caps w:val="0"/><w:smallCaps w:val="0"/><w:noProof w:val="0"/><w:spacing w:val="0"/><w:position w:val="9"/><w:highlight w:val="none"/><w:bdr w:val="single" w:sz="4" w:space="0" w:color="auto"/><w:cs/><w14:ligatures w14:val="none"/></w:rPr><w:t>x</w:t></w:r></w:p>"#);
        let want = [r#"<w:caps w:val="0"/>"#, r#"<w:smallCaps w:val="0"/>"#, r#"<w:noProof w:val="0"/>"#, r#"<w:spacing w:val="0"/>"#,
            r#"<w:position w:val="9"/>"#, r#"<w:highlight w:val="none"/>"#, r#"<w:bdr w:val="single" w:sz="4" w:space="0" w:color="auto"/>"#,
            r#"<w:cs/>"#, r#"<w14:ligatures w14:val="none"/>"#];
        let mut at = 0;
        for x in want {
            let i = out[at..].find(x).unwrap_or_else(|| panic!("{x} not found in order in {out}"));
            at += i + x.len();
        }
    }
}

#[cfg(test)]
mod mark_rpr_tests {
    const NS: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main""#;
    fn rt(body: &str) -> String {
        let x = format!(r#"<w:document {NS}><w:body>{body}</w:body></w:document>"#);
        let (doc, _) = crate::parse_document_xml(&x);
        crate::write_document_xml(&doc)
    }

    /// The paragraph mark's run properties (`w:pPr/w:rPr`, ECMA-376 17.3.1.29) are written again
    #[test]
    fn the_run_properties_of_a_paragraph_mark_are_kept() {
        let out = rt(r#"<w:p><w:pPr><w:rPr><w:snapToGrid w:val="0"/><w:b/><w:color w:val="FF0000" w:themeColor="accent1"/></w:rPr></w:pPr><w:r><w:t>x</w:t></w:r></w:p><w:p><w:pPr><w:rPr><w:rFonts w:ascii="Georgia" w:hAnsi="Georgia"/><w:sz w:val="16"/><w:i/></w:rPr></w:pPr></w:p>"#);
        assert!(out.contains(r#"<w:rPr><w:snapToGrid w:val="0"/><w:b/><w:color w:val="FF0000" w:themeColor="accent1"/></w:rPr></w:pPr>"#), "{out}");
        assert!(out.contains(r#"<w:rPr><w:rFonts w:ascii="Georgia" w:hAnsi="Georgia"/><w:sz w:val="16"/><w:i/></w:rPr></w:pPr>"#), "{out}");
        assert_eq!(out.matches("<w:rFonts").count(), 1, "{out}");
    }

    /// A change of the run properties of a paragraph is not the paragraph mark's
    #[test]
    fn a_change_record_inside_the_mark_is_not_taken_for_its_properties() {
        let out = rt(r#"<w:p><w:pPr><w:rPr><w:b/><w:rPrChange w:id="1" w:author="a" w:date="2026-01-01T00:00:00Z"><w:rPr><w:snapToGrid w:val="0"/></w:rPr></w:rPrChange></w:rPr></w:pPr><w:r><w:t>x</w:t></w:r></w:p>"#);
        assert_eq!(out.matches("<w:snapToGrid").count(), 1, "{out}");
        assert_eq!(out.matches("<w:b/>").count(), 1, "{out}");
    }
}

#[cfg(test)]
mod eq_field_tests {
    /// `EQ \o\ad(\s\up11(ruby),base)` of a phonetic guide is written back as it was read
    #[test]
    fn an_eq_field_with_a_switch_in_its_argument_is_written_back_as_it_is() {
        let x = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>戸籍の</w:t></w:r><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText>eq \o\ad(\s\up11(</w:instrText></w:r><w:r><w:rPr><w:sz w:val="12"/></w:rPr><w:instrText>ふひょう</w:instrText></w:r><w:r><w:instrText>),附票)</w:instrText></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r><w:r><w:t>の写し</w:t></w:r></w:p></w:body></w:document>"#;
        let (doc, _) = crate::parse_document_xml(x);
        let out = crate::write_document_xml(&doc);
        let instr: String = out.split("<w:instrText").skip(1).map(|r| r.split_once('>').unwrap().1.split("</w:instrText>").next().unwrap()).collect();
        assert_eq!(instr, r"eq \o\ad(\s\up11(ふひょう),附票)", "{out}");
    }
}

#[cfg(test)]
mod theme_colour_tests {
    const NS: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main""#;
    fn read(body: &str) -> typeset::Document {
        crate::parse_document_xml(&format!(r#"<w:document {NS}><w:body>{body}</w:body></w:document>"#)).0
    }

    /// A run keeps its theme colour (ECMA-376 17.3.2.6) until the app changes the colour
    #[test]
    fn a_theme_colour_of_a_run_is_kept_while_its_colour_is_unchanged() {
        let mut doc = read(r#"<w:p><w:r><w:rPr><w:color w:val="984806" w:themeColor="accent6" w:themeShade="80"/></w:rPr><w:t>a</w:t></w:r><w:r><w:rPr><w:color w:val="auto" w:themeColor="text1"/></w:rPr><w:t>b</w:t></w:r><w:r><w:rPr><w:color w:val="FF0000"/></w:rPr><w:t>c</w:t></w:r></w:p>"#);
        let out = crate::write_document_xml(&doc);
        assert!(out.contains(r#"<w:color w:val="984806" w:themeColor="accent6" w:themeShade="80"/>"#), "{out}");
        assert!(out.contains(r#"<w:color w:val="auto" w:themeColor="text1"/>"#), "{out}");
        assert!(out.contains(r#"<w:color w:val="FF0000"/>"#), "{out}");
        // The app sets another colour: the theme goes
        for b in doc.blocks.iter_mut() {
            if let typeset::Block::Para(p) = b {
                for r in p.runs.iter_mut() {
                    if r.text == "a" {
                        r.fmt.color = Some("00FF00".into());
                    }
                }
            }
        }
        let out = crate::write_document_xml(&doc);
        assert!(out.contains(r#"<w:color w:val="00FF00"/>"#), "{out}");
        assert_eq!(out.matches("themeColor").count(), 1, "{out}");
    }

    /// A cell keeps the theme fill and the pattern of its `w:shd` (17.4.33)
    #[test]
    fn a_cell_keeps_its_theme_fill_and_pattern() {
        let out = {
            let doc = read(r#"<w:tbl><w:tblGrid><w:gridCol w:w="2000"/><w:gridCol w:w="2000"/><w:gridCol w:w="2000"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:shd w:val="clear" w:color="auto" w:fill="DBE5F1" w:themeFill="accent1" w:themeFillTint="33"/></w:tcPr><w:p/></w:tc><w:tc><w:tcPr><w:shd w:val="pct25" w:color="000000" w:fill="auto"/></w:tcPr><w:p/></w:tc><w:tc><w:tcPr><w:shd w:val="clear" w:color="auto" w:fill="FFFF00"/></w:tcPr><w:p/></w:tc></w:tr></w:tbl>"#);
            crate::write_document_xml(&doc)
        };
        assert!(out.contains(r#"<w:shd w:val="clear" w:color="auto" w:themeFill="accent1" w:themeFillTint="33" w:fill="DBE5F1"/>"#), "{out}");
        assert!(out.contains(r#"<w:shd w:val="pct25" w:color="000000" w:fill="auto"/>"#), "{out}");
        assert!(out.contains(r#"<w:shd w:val="clear" w:color="auto" w:fill="FFFF00"/>"#), "{out}");
    }
}

#[cfg(test)]
mod sym_tests {
    /// A symbol (`w:sym`, ECMA-376 17.3.3.30) is read as its character and written again
    #[test]
    fn a_symbol_is_kept() {
        let x = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>a</w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:sym w:font="Symbol" w:char="F0D6"/></w:r></w:p></w:body></w:document>"#;
        let (doc, _) = crate::parse_document_xml(x);
        let p = doc.paragraphs().next().unwrap();
        assert!(p.runs.iter().any(|r| r.text == "\u{F0D6}" && r.fmt.sym_font.as_deref() == Some("Symbol")), "{:?}", p.runs);
        let out = crate::write_document_xml(&doc);
        assert_eq!(out.matches(r#"<w:sym w:font="Symbol" w:char="F0D6"/>"#).count(), 1, "{out}");
        assert!(!out.contains('\u{F0D6}'), "{out}");
    }
}

#[cfg(test)]
mod block_sdt_tests {
    const NS: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main""#;
    fn rt(body: &str) -> String {
        let x = format!(r#"<w:document {NS}><w:body>{body}</w:body></w:document>"#);
        let (doc, _) = crate::parse_document_xml(&x);
        crate::write_document_xml(&doc)
    }

    /// A control around paragraphs is kept when its first paragraph stands in a frame (17.3.1.11)
    #[test]
    fn a_table_of_contents_control_with_a_framed_first_paragraph_is_kept() {
        let out = rt(r#"<w:sdt><w:sdtPr><w:id w:val="5"/><w:docPartObj><w:docPartGallery w:val="Table of Contents"/><w:docPartUnique/></w:docPartObj></w:sdtPr><w:sdtContent><w:p><w:pPr><w:pStyle w:val="a9"/><w:framePr w:wrap="around" w:y="1279"/></w:pPr><w:r><w:t>目次</w:t></w:r></w:p><w:p><w:r><w:t>章</w:t></w:r></w:p></w:sdtContent></w:sdt>"#);
        assert_eq!(out.matches("<w:sdt>").count(), 1, "{out}");
        assert!(out.contains("Table of Contents"), "{out}");
    }
}

#[cfg(test)]
#[test]
#[ignore]
fn sdt_file_for_a_look() {
    let Ok(i) = std::env::var("OW_XML_IN") else { return };
    let (doc, _) = crate::parse_document_xml(&std::fs::read_to_string(i).unwrap());
    println!("{}", crate::write_document_xml(&doc));
}

#[cfg(test)]
mod block_sdt_inline_tests {
    /// A control around paragraphs is kept when a paragraph of it holds a control of its own (17.5.2.34)
    #[test]
    fn a_block_control_with_a_control_inside_a_paragraph_is_kept() {
        let x = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:sdt><w:sdtPr><w:id w:val="1"/><w:docPartObj><w:docPartGallery w:val="Table of Contents"/></w:docPartObj></w:sdtPr><w:sdtContent><w:p><w:sdt><w:sdtPr><w:id w:val="2"/><w:temporary/></w:sdtPr><w:sdtContent><w:r><w:t>in</w:t></w:r></w:sdtContent></w:sdt><w:r><w:t>1</w:t></w:r></w:p></w:sdtContent></w:sdt></w:body></w:document>"#;
        let (doc, _) = crate::parse_document_xml(x);
        let out = crate::write_document_xml(&doc);
        assert_eq!(out.matches("<w:sdt>").count(), 2, "{out}");
        assert!(out.contains("Table of Contents"), "{out}");
    }
}

#[cfg(test)]
mod cell_width_tests {
    /// The preferred width of a cell (`w:tcW`, ECMA-376 17.4.72) is written as the file stated it
    /// while the grid still gives the cell the width it gave then
    #[test]
    fn a_stated_cell_width_is_written_back_while_the_grid_is_unchanged() {
        let x = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:tbl><w:tblPr><w:tblW w:w="5000" w:type="pct"/><w:tblLayout w:type="fixed"/></w:tblPr><w:tblGrid><w:gridCol w:w="2920"/><w:gridCol w:w="5824"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tcW w:w="2721" w:type="dxa"/></w:tcPr><w:p/></w:tc><w:tc><w:tcPr><w:tcW w:w="5428" w:type="dxa"/></w:tcPr><w:p/></w:tc></w:tr></w:tbl></w:body></w:document>"#;
        let (mut doc, _) = crate::parse_document_xml(x);
        let out = crate::write_document_xml(&doc);
        assert!(out.contains(r#"<w:tcW w:w="2721" w:type="dxa"/>"#) && out.contains(r#"<w:tcW w:w="5428" w:type="dxa"/>"#), "{out}");
        // The app changes a column: the width comes from the grid
        for b in doc.blocks.iter_mut() {
            if let typeset::Block::Table(t) = b {
                t.col_mm[0] += 10.0;
            }
        }
        let out = crate::write_document_xml(&doc);
        assert!(!out.contains(r#"<w:tcW w:w="2721""#), "{out}");
        assert!(out.contains(r#"<w:tcW w:w="5428" w:type="dxa"/>"#), "{out}");
    }
}

#[cfg(test)]
mod line_multiple_tests {
    /// A line spacing of 7.2 lines (`w:line="1733"`, auto) is not cut at 5 lines (ECMA-376 17.3.1.33)
    #[test]
    fn a_large_line_multiple_is_kept() {
        let x = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:pPr><w:spacing w:line="1733" w:lineRule="auto"/></w:pPr><w:r><w:t>x</w:t></w:r></w:p></w:body></w:document>"#;
        let (doc, _) = crate::parse_document_xml(x);
        let out = crate::write_document_xml(&doc);
        assert!(out.contains(r#"w:line="1733""#), "{out}");
    }
}

#[cfg(test)]
mod value_keep_tests {
    const W: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main""#;

    fn xml(body: &str) -> String {
        format!(r#"<w:document {W}><w:body>{body}</w:body></w:document>"#)
    }

    fn para(ppr: &str) -> String {
        xml(&format!(r#"<w:p><w:pPr>{ppr}</w:pPr><w:r><w:t>字</w:t></w:r></w:p>"#))
    }

    fn saved(x: &str) -> String {
        let (doc, _) = crate::parse_document_xml(x);
        crate::write_document_xml(&doc)
    }

    /// When the file states both the twips and the characters, the twips are the position Word
    /// worked out and are kept as they were (a hanging indent of 240 next to 100 hundredths
    /// of a character, a right indent of 441 next to 210)
    #[test]
    fn indent_twips_beat_the_characters_on_every_side() {
        let out = saved(&para(r#"<w:ind w:left="240" w:right="441" w:rightChars="210" w:hanging="240" w:hangingChars="100"/>"#));
        for a in [r#"w:left="240""#, r#"w:right="441""#, r#"w:rightChars="210""#, r#"w:hanging="240""#, r#"w:hangingChars="100""#] {
            assert!(out.contains(a), "{a} is changed: {out}");
        }
    }

    /// `<w:ind/>` says nothing, and it is not turned into a 0 that puts the style's indent away
    #[test]
    fn an_empty_indent_stays_empty() {
        let out = saved(&para(r#"<w:ind/>"#));
        assert!(out.contains("<w:ind/>") && !out.contains(r#"w:firstLine="0""#), "{out}");
    }

    /// `w:beforeLines` and `w:afterLines` stay while the space is unchanged, and go with a space the
    /// app changed (Word takes the lines over the twips)
    #[test]
    fn spacing_in_lines_is_written_back_while_the_space_is_unchanged() {
        let x = para(r#"<w:spacing w:before="148" w:beforeLines="100" w:after="74" w:afterLines="50" w:line="318" w:lineRule="exact"/>"#);
        let out = saved(&x);
        assert!(out.contains(r#"w:beforeLines="100""#) && out.contains(r#"w:afterLines="50""#), "{out}");
        let (mut doc, _) = crate::parse_document_xml(&x);
        for b in doc.blocks.iter_mut() {
            if let typeset::Block::Para(p) = b {
                p.space_before_pt = 12.0;
            }
        }
        let out = crate::write_document_xml(&doc);
        assert!(out.contains(r#"w:before="240""#) && !out.contains("Lines"), "{out}");
    }

    /// The theme fill and the pattern of a paragraph's `w:shd`, also one with no fill of its own
    #[test]
    fn a_paragraph_shading_keeps_its_theme_fill() {
        let out = saved(&para(r#"<w:shd w:val="clear" w:color="auto" w:fill="D9D9D9" w:themeFill="background1" w:themeFillShade="D9"/>"#));
        assert!(out.contains(r#"w:themeFill="background1""#) && out.contains(r#"w:themeFillShade="D9""#) && out.contains(r#"w:fill="D9D9D9""#), "{out}");
        let out = saved(&para(r#"<w:shd w:val="clear" w:color="auto" w:fill="auto" w:themeFill="accent1"/>"#));
        assert!(out.contains(r#"w:themeFill="accent1""#), "{out}");
    }

    /// The flags the app does not use are written again, in the order of CT_PPrBase
    #[test]
    fn paragraph_flags_the_app_does_not_use_are_written_back() {
        let out = saved(&para(concat!(
            r#"<w:suppressLineNumbers w:val="false"/><w:suppressAutoHyphens w:val="0"/><w:adjustRightInd w:val="0"/>"#,
            r#"<w:jc w:val="center"/><w:textAlignment w:val="baseline"/>"#)));
        assert!(out.contains(
            r#"<w:suppressLineNumbers w:val="0"/><w:suppressAutoHyphens w:val="0"/><w:adjustRightInd w:val="0"/>"#), "{out}");
        assert!(out.contains(r#"<w:jc w:val="center"/><w:textAlignment w:val="baseline"/>"#), "{out}");
    }

    /// A row height whose rule the file left out is `auto` (17.4.80) and is not written as `atLeast`
    #[test]
    fn a_row_height_rule_is_written_as_the_file_stated_it() {
        let row = |h: &str| format!(r#"<w:tr><w:trPr><w:trHeight {h}/></w:trPr><w:tc><w:tcPr><w:tcW w:w="2000" w:type="dxa"/></w:tcPr><w:p/></w:tc></w:tr>"#);
        let out = saved(&xml(&format!(
            r#"<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w="2000"/></w:tblGrid>{}{}{}{}</w:tbl><w:p/>"#,
            row(r#"w:val="5760""#), row(r#"w:val="5760" w:hRule="auto""#),
            row(r#"w:val="5760" w:hRule="atLeast""#), row(r#"w:val="5760" w:hRule="exact""#))));
        assert_eq!(out.matches(r#"<w:trHeight w:val="5760"/>"#).count(), 1, "{out}");
        assert_eq!(out.matches(r#"w:hRule="auto""#).count(), 1, "{out}");
        assert_eq!(out.matches(r#"w:hRule="atLeast""#).count(), 1, "{out}");
        assert_eq!(out.matches(r#"w:hRule="exact""#).count(), 1, "{out}");
    }

    /// The exceptions a row makes to the table's properties (`w:tblPrEx`, 17.4.61) come back as the
    /// first child of the row
    #[test]
    fn the_exceptions_of_a_row_are_written_back() {
        let out = saved(&xml(concat!(
            r#"<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w="2000"/></w:tblGrid>"#,
            r#"<w:tr><w:tblPrEx><w:tblCellMar><w:top w:w="576" w:type="dxa"/><w:left w:w="0" w:type="dxa"/></w:tblCellMar></w:tblPrEx>"#,
            r#"<w:trPr><w:cantSplit/></w:trPr><w:tc><w:tcPr><w:tcW w:w="2000" w:type="dxa"/></w:tcPr><w:p/></w:tc></w:tr></w:tbl><w:p/>"#)));
        assert!(out.contains(r#"<w:tr><w:tblPrEx><w:tblCellMar><w:top w:w="576" w:type="dxa"/><w:left w:w="0" w:type="dxa"/></w:tblCellMar></w:tblPrEx><w:trPr>"#), "{out}");
        assert_eq!(out.matches("<w:tblPrEx>").count(), 1, "{out}");
    }

    /// Only the sides of `w:tblCellMar` the file named are written: the others come from the style
    #[test]
    fn table_cell_margins_keep_the_sides_the_file_named() {
        let out = saved(&xml(concat!(
            r#"<w:tbl><w:tblPr><w:tblCellMar><w:left w:w="0" w:type="dxa"/><w:right w:w="0" w:type="dxa"/></w:tblCellMar></w:tblPr>"#,
            r#"<w:tblGrid><w:gridCol w:w="2000"/></w:tblGrid>"#,
            r#"<w:tr><w:tc><w:tcPr><w:tcW w:w="2000" w:type="dxa"/></w:tcPr><w:p/></w:tc></w:tr></w:tbl><w:p/>"#)));
        assert!(out.contains(r#"<w:tblCellMar><w:left w:w="0" w:type="dxa"/><w:right w:w="0" w:type="dxa"/></w:tblCellMar>"#), "{out}");
    }

    /// The shading of a table, the alignment of a row, a table indent of 0 and the shading of a run
    #[test]
    fn table_row_and_run_properties_are_written_back() {
        let out = saved(&xml(concat!(
            r#"<w:tbl><w:tblPr><w:tblInd w:w="0" w:type="dxa"/><w:shd w:val="clear" w:color="auto" w:fill="FFFFFF" w:themeFill="background1"/></w:tblPr>"#,
            r#"<w:tblGrid><w:gridCol w:w="2000"/></w:tblGrid>"#,
            r#"<w:tr><w:trPr><w:jc w:val="center"/></w:trPr><w:tc><w:tcPr><w:tcW w:w="2000" w:type="dxa"/></w:tcPr>"#,
            r#"<w:p><w:r><w:rPr><w:shd w:val="clear" w:color="auto" w:fill="FFFF00"/></w:rPr><w:t>字</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:p/>"#)));
        assert!(out.contains(r#"<w:tblInd w:w="0" w:type="dxa"/>"#), "{out}");
        assert!(out.contains(r#"<w:shd w:val="clear" w:color="auto" w:fill="FFFFFF" w:themeFill="background1"/>"#), "{out}");
        assert!(out.contains(r#"<w:trPr><w:jc w:val="center"/></w:trPr>"#), "{out}");
        assert!(out.contains(r#"<w:rPr><w:shd w:val="clear" w:color="auto" w:fill="FFFF00"/></w:rPr>"#), "{out}");
        // The shading of the table stands before the layout and the margins (CT_TblPrBase)
        let tbl = &out[out.find("<w:tblPr>").unwrap()..out.find("</w:tblPr>").unwrap()];
        assert!(tbl.find("w:tblInd").unwrap() < tbl.find("w:shd").unwrap(), "{tbl}");
    }
}

#[cfg(test)]
mod small_line_multiple_tests {
    /// A line spacing under half a line (`w:line="24"` is 0.1 line) is kept as the file wrote it
    #[test]
    fn a_small_line_multiple_is_not_raised() {
        let x = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:pPr><w:spacing w:line="24" w:lineRule="auto"/></w:pPr><w:r><w:t>字</w:t></w:r></w:p></w:body></w:document>"#;
        let (doc, _) = crate::parse_document_xml(x);
        let out = crate::write_document_xml(&doc);
        assert!(out.contains(r#"w:line="24""#), "{out}");
    }
}

#[cfg(test)]
mod round5_tests {
    const NS: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main""#;
    fn rt(body: &str) -> String {
        let x = format!(r#"<w:document {NS}><w:body>{body}</w:body></w:document>"#);
        let (doc, _) = crate::parse_document_xml(&x);
        crate::write_document_xml(&doc)
    }

    /// A run with `w:hint="eastAsia"` and no `w:eastAsia` keeps all its font slots on saving, and
    /// its Latin text keeps the Latin face (ECMA-376 17.3.2.26)
    #[test]
    fn all_font_slots_of_a_run_are_kept() {
        let body = r#"<w:p><w:r><w:rPr><w:rFonts w:ascii="Meiryo UI" w:hAnsi="Meiryo UI" w:hint="eastAsia"/></w:rPr><w:t>ABC 123</w:t></w:r></w:p><w:p><w:r><w:rPr><w:rFonts w:asciiTheme="minorHAnsi" w:eastAsiaTheme="minorEastAsia" w:hAnsiTheme="minorHAnsi" w:cstheme="minorBidi"/></w:rPr><w:t>x</w:t></w:r></w:p><w:p><w:r><w:rPr><w:rFonts w:ascii="Arial" w:hAnsi="Arial" w:eastAsia="MS Mincho" w:cs="Times New Roman"/></w:rPr><w:t>y</w:t></w:r></w:p>"#;
        let x = format!(r#"<w:document {NS}><w:body>{body}</w:body></w:document>"#);
        let (doc, _) = crate::parse_document_xml(&x);
        let p = doc.paragraphs().next().unwrap();
        assert_eq!(p.runs[0].font.as_deref(), Some("Meiryo UI"), "{:?}", p.runs);
        let out = crate::write_document_xml(&doc);
        for a in [r#"w:ascii="Meiryo UI""#, r#"w:hAnsi="Meiryo UI""#, r#"w:hint="eastAsia""#, r#"w:asciiTheme="minorHAnsi""#,
                  r#"w:eastAsiaTheme="minorEastAsia""#, r#"w:cstheme="minorBidi""#, r#"w:cs="Times New Roman""#, r#"w:eastAsia="MS Mincho""#] {
            assert!(out.contains(a), "{a} {out}");
        }
    }

    /// The runs of a saved run whose face the app changed follow the app's way of writing
    #[test]
    fn a_changed_face_replaces_the_kept_slots() {
        let x = format!(r#"<w:document {NS}><w:body><w:p><w:r><w:rPr><w:rFonts w:ascii="Arial" w:hAnsi="Arial" w:eastAsia="MS Mincho"/></w:rPr><w:t>y</w:t></w:r></w:p></w:body></w:document>"#);
        let (mut doc, _) = crate::parse_document_xml(&x);
        for b in doc.blocks.iter_mut() {
            if let typeset::Block::Para(p) = b { for r in p.runs.iter_mut() { r.font = Some("Georgia".into()); } }
        }
        let out = crate::write_document_xml(&doc);
        assert!(out.contains(r#"w:ascii="Georgia""#) && !out.contains("Arial") && !out.contains("MS Mincho"), "{out}");
    }

    /// `w:lang w:eastAsia` and `w:bidi` of a run are written again
    #[test]
    fn the_other_languages_of_a_run_are_kept() {
        let out = rt(r#"<w:p><w:r><w:rPr><w:lang w:val="en-US" w:eastAsia="ja-JP" w:bidi="ar-SA"/></w:rPr><w:t>x</w:t></w:r></w:p>"#);
        assert!(out.contains(r#"w:eastAsia="ja-JP""#) && out.contains(r#"w:bidi="ar-SA""#), "{out}");
    }

    /// An empty `<w:ind/>` says nothing, so the style's indent stays
    #[test]
    fn an_empty_indent_leaves_the_style_alone() {
        let x = format!(r#"<w:document {NS}><w:body><w:p><w:pPr><w:ind/></w:pPr><w:r><w:t>a</w:t></w:r></w:p><w:p><w:pPr><w:ind w:left="0"/></w:pPr><w:r><w:t>b</w:t></w:r></w:p></w:body></w:document>"#);
        let (d, _) = crate::parse_document_xml(&x);
        let ps: Vec<&typeset::Paragraph> = d.paragraphs().collect();
        assert!(!ps[0].indent_explicit, "an empty w:ind counted as a zero indent");
        assert!(ps[1].indent_explicit);
    }
}

#[cfg(test)]
mod cnf_cant_split_w14_tests {
    const NS: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml""#;
    fn rt(body: &str) -> String {
        let x = format!(r#"<w:document {NS}><w:body>{body}</w:body></w:document>"#);
        crate::write_document_xml(&crate::parse_document_xml(&x).0)
    }

    /// `w:cantSplit w:val="0"` of a row overrides the table style (ECMA-376 17.4.6, 17.7.2), so it is
    /// written again; `w:cnfStyle` of a row, a cell and a paragraph (17.4.7, 17.3.1.8) as well
    #[test]
    fn row_cant_split_off_and_cnf_style_are_kept() {
        let out = rt(r#"<w:tbl><w:tblGrid><w:gridCol w:w="2000"/></w:tblGrid><w:tr><w:trPr><w:cnfStyle w:val="100000000000" w:firstRow="1"/><w:cantSplit w:val="0"/></w:trPr><w:tc><w:tcPr><w:cnfStyle w:val="001000000000" w:firstColumn="1"/><w:tcW w:w="2000" w:type="dxa"/></w:tcPr><w:p><w:pPr><w:pStyle w:val="a"/><w:cnfStyle w:val="000100000000" w:oddHBand="1"/></w:pPr><w:r><w:t>x</w:t></w:r></w:p></w:tc></w:tr><w:tr><w:trPr><w:cantSplit/></w:trPr><w:tc><w:p><w:r><w:t>y</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:p/>"#);
        assert!(out.contains(r#"<w:cantSplit w:val="0"/>"#), "{out}");
        assert!(out.contains(r#"<w:trPr><w:cnfStyle w:val="100000000000" w:firstRow="1"/>"#), "{out}");
        assert!(out.contains(r#"<w:tcPr><w:cnfStyle w:val="001000000000" w:firstColumn="1"/><w:tcW"#), "{out}");
        assert!(out.contains(r#"<w:cnfStyle w:val="000100000000" w:oddHBand="1"/></w:pPr>"#), "{out}");
        // A row that cannot split is written once, as before
        assert_eq!(out.matches("<w:cantSplit").count(), 2, "{out}");
        // And the written file reads to the same again
        let again = rt(&out[out.find("<w:tbl>").unwrap()..out.rfind("</w:body>").unwrap()]);
        assert_eq!(again.matches("<w:cnfStyle").count(), 3, "{again}");
    }

    /// The text effects of Word 2010 are kept as whole elements, after the base properties
    #[test]
    fn w14_text_effects_are_kept() {
        let out = rt(r#"<w:p><w:r><w:rPr><w:b/><w14:textOutline w14:w="9525" w14:cap="flat" w14:cmpd="sng" w14:algn="ctr"><w14:solidFill><w14:srgbClr w14:val="FF0000"/></w14:solidFill><w14:prstDash w14:val="solid"/><w14:round/></w14:textOutline><w14:textFill><w14:solidFill><w14:schemeClr w14:val="accent1"><w14:lumMod w14:val="75000"/></w14:schemeClr></w14:solidFill></w14:textFill><w14:scene3d><w14:camera w14:prst="orthographicFront"/><w14:lightRig w14:rig="threePt" w14:dir="t"/></w14:scene3d></w:rPr><w:t>x</w:t></w:r></w:p>"#);
        for x in [r#"<w14:textOutline w14:w="9525" w14:cap="flat" w14:cmpd="sng" w14:algn="ctr"><w14:solidFill><w14:srgbClr w14:val="FF0000"/></w14:solidFill><w14:prstDash w14:val="solid"/><w14:round/></w14:textOutline>"#,
            r#"<w14:textFill><w14:solidFill><w14:schemeClr w14:val="accent1"><w14:lumMod w14:val="75000"/></w14:schemeClr></w14:solidFill></w14:textFill>"#,
            r#"<w14:scene3d><w14:camera w14:prst="orthographicFront"/><w14:lightRig w14:rig="threePt" w14:dir="t"/></w14:scene3d>"#] {
            assert!(out.contains(x), "{x} is lost: {out}");
        }
        assert!(out.find("<w:b/>").unwrap() < out.find("<w14:textOutline").unwrap(), "{out}");
        assert_eq!(out.matches("<w14:textOutline").count(), 1, "{out}");
    }
}

#[cfg(test)]
mod toggle_mark_ruby_tests {
    const NS: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml""#;
    fn parse(body: &str) -> typeset::Document {
        crate::parse_document_xml(&format!(r#"<w:document {NS}><w:body>{body}</w:body></w:document>"#)).0
    }

    /// Every spelling of ST_OnOff (ECMA-376 22.9.2.7: true, false, on, off, 0, 1) reads as it says,
    /// and an explicit off is written back as off
    #[test]
    fn on_off_spellings_of_toggle_properties() {
        for (v, on) in [("true", true), ("on", true), ("1", true), ("false", false), ("off", false), ("0", false)] {
            let d = parse(&format!(r#"<w:p><w:r><w:rPr><w:b w:val="{v}"/><w:bCs w:val="{v}"/><w:i w:val="{v}"/><w:iCs w:val="{v}"/><w:strike w:val="{v}"/><w:caps w:val="{v}"/></w:rPr><w:t>x</w:t></w:r></w:p>"#));
            let typeset::Block::Para(p) = &d.blocks[0] else { panic!() };
            let f = &p.runs[0].fmt;
            assert_eq!((f.bold, f.italic, f.strike, f.caps), (on, on, on, on), "w:val={v}");
            let cs = f.cs.as_deref().unwrap();
            assert_eq!((cs.bold, cs.italic), (Some(on), Some(on)), "w:val={v}");
            let out = crate::write_document_xml(&d);
            if on {
                assert!(out.contains("<w:b/><w:bCs/><w:i/><w:iCs/><w:strike/>"), "w:val={v}: {out}");
            } else {
                assert!(out.contains(r#"<w:b w:val="0"/><w:bCs w:val="0"/><w:i w:val="0"/><w:iCs w:val="0"/><w:strike w:val="0"/>"#), "w:val={v}: {out}");
                assert!(out.contains(r#"<w:caps w:val="false"/>"#) || out.contains(r#"<w:caps w:val="0"/>"#) || out.contains(&format!(r#"<w:caps w:val="{v}"/>"#)), "w:val={v}: {out}");
            }
        }
    }

    /// The paragraph mark's run properties are kept whole, with the `w14:` effects and the flags
    #[test]
    fn paragraph_mark_run_properties_are_kept() {
        let d = parse(r#"<w:p><w:pPr><w:rPr><w:webHidden/><w:vanish/><w:rtl/><w:cs/><w:rFonts w:ascii="A" w:hAnsi="A" w:hint="eastAsia"/><w14:ligatures w14:val="standardContextual"/><w14:textOutline w14:w="9525"><w14:solidFill><w14:srgbClr w14:val="FF0000"/></w14:solidFill></w14:textOutline><w14:textFill><w14:noFill/></w14:textFill></w:rPr></w:pPr></w:p>"#);
        let out = crate::write_document_xml(&d);
        for x in ["<w:webHidden/>", "<w:vanish/>", "<w:rtl/>", "<w:cs/>", r#"w:hint="eastAsia""#, r#"<w14:ligatures w14:val="standardContextual"/>"#,
            r#"<w14:textOutline w14:w="9525"><w14:solidFill><w14:srgbClr w14:val="FF0000"/></w14:solidFill></w14:textOutline>"#,
            "<w14:textFill><w14:noFill/></w14:textFill>"] {
            assert!(out.contains(x), "{x} is lost: {out}");
        }
        assert_eq!(out.matches("<w14:srgbClr").count(), 1, "{out}");
    }

    /// The face and the hint of the base run of a ruby are kept
    #[test]
    fn ruby_base_run_keeps_its_fonts_and_hint() {
        let d = parse(r#"<w:p><w:r><w:ruby><w:rubyPr><w:rubyAlign w:val="center"/></w:rubyPr><w:rt><w:r><w:t>びゆう</w:t></w:r></w:rt><w:rubyBase><w:r><w:rPr><w:rFonts w:ascii="ＭＳ 明朝" w:hAnsi="ＭＳ 明朝" w:hint="eastAsia"/></w:rPr><w:t>謬</w:t></w:r></w:rubyBase></w:ruby></w:r></w:p>"#);
        let out = crate::write_document_xml(&d);
        assert!(out.contains(r#"<w:rubyBase><w:r><w:rPr><w:rFonts w:ascii="ＭＳ 明朝" w:hAnsi="ＭＳ 明朝" w:hint="eastAsia"/></w:rPr>"#), "{out}");
    }
}

#[cfg(test)]
mod comment_order_tests {
    use super::*;
    use typeset::{Block, Comment, Document};
    use std::io::Cursor;

    /// A docx whose body and comments part are given, made from one the writer wrote
    fn docx(body: &str, comments: &str) -> Vec<u8> {
        let mut d = Document::plain("x");
        if let Block::Para(p) = &mut d.blocks[0] {
            p.comments.push(Comment { author: "A".into(), text: "t".into(), ..Default::default() });
        }
        let mut first = Vec::new();
        write(&d, Cursor::new(&mut first)).unwrap();
        let mut zip_in = zip::ZipArchive::new(Cursor::new(first)).unwrap();
        let mut out = Vec::new();
        {
            let mut zw = zip::ZipWriter::new(Cursor::new(&mut out));
            let opts = zip::write::SimpleFileOptions::default();
            for i in 0..zip_in.len() {
                let mut f = zip_in.by_index(i).unwrap();
                let name = f.name().to_string();
                let mut buf = Vec::new();
                f.read_to_end(&mut buf).unwrap();
                zw.start_file(name.clone(), opts).unwrap();
                match name.as_str() {
                    "word/document.xml" => zw.write_all(body.as_bytes()).unwrap(),
                    "word/comments.xml" => zw.write_all(comments.as_bytes()).unwrap(),
                    _ => zw.write_all(&buf).unwrap(),
                }
            }
            zw.finish().unwrap();
        }
        out
    }

    fn order(bytes: &[u8]) -> Vec<String> {
        let (d, _) = read(Cursor::new(bytes.to_vec())).unwrap();
        d.paragraphs().flat_map(|p| p.comments.iter().map(|c| c.text.clone())).collect()
    }

    /// 17.13.4.2: Euro-Office nests a reply in its parent (`start parent, start reply, end reply,
    /// reference reply, end parent, reference parent`) while comments.xml lists the parent first.
    /// The order of the file is kept: the parent stays first, at every save
    #[test]
    fn two_comments_on_one_range_keep_the_order_of_comments_xml() {
        const W: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main""#;
        let body = format!(r#"<w:document {W}><w:body><w:p><w:commentRangeStart w:id="2"/><w:commentRangeStart w:id="3"/><w:r><w:t>text</w:t></w:r><w:commentRangeEnd w:id="3"/><w:r><w:commentReference w:id="3"/></w:r><w:commentRangeEnd w:id="2"/><w:r><w:commentReference w:id="2"/></w:r></w:p></w:body></w:document>"#);
        let cm = |id: u8, t: &str| format!(r#"<w:comment w:id="{id}" w:author="A"><w:p><w:r><w:t>{t}</w:t></w:r></w:p></w:comment>"#);
        let comments = format!(r#"<w:comments {W}>{}{}</w:comments>"#, cm(2, "parent"), cm(3, "reply"));
        let mut cur = docx(&body, &comments);
        for round in 0..3 {
            assert_eq!(order(&cur), ["parent", "reply"], "round {round}");
            let (d, _) = read(Cursor::new(cur.clone())).unwrap();
            let mut out = Vec::new();
            write_with(&d, Some(Cursor::new(cur.clone())), Cursor::new(&mut out)).unwrap();
            cur = out;
        }
    }
}

#[cfg(test)]
mod untouched_paragraph_tests {
    use std::io::{Cursor, Read};

    fn saved_body(src: &[u8]) -> String {
        let (doc, _) = crate::read(Cursor::new(src)).unwrap();
        let mut out = Cursor::new(Vec::new());
        crate::write_with(&doc, Some(Cursor::new(src)), &mut out).unwrap();
        let mut z = zip::ZipArchive::new(Cursor::new(out.into_inner())).unwrap();
        let mut s = String::new();
        z.by_name("word/document.xml").unwrap().read_to_string(&mut s).unwrap();
        s
    }

    /// A paragraph that was not edited comes back as it was read (17.3.1.26 `w:pPr`,
    /// 17.3.1.20 `w:outlineLvl`, 17.3.2.28 `w:rPr`): a heading whose level comes from its style
    /// gets no `w:outlineLvl`, and a run without properties gets no empty `w:rPr`
    #[test]
    fn a_paragraph_that_was_not_edited_is_written_as_it_was_read() {
        let body = r#"<w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Title</w:t></w:r></w:p><w:p><w:r><w:t>plain</w:t></w:r></w:p>"#;
        let styles = r#"<w:styles xmlns:w="x"><w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:pPr><w:outlineLvl w:val="0"/></w:pPr></w:style></w:styles>"#;
        let src = {
            use std::io::Write;
            let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
            let o: zip::write::FileOptions<'_, ()> = Default::default();
            let mut put = |n: &str, d: &[u8]| {
                zip.start_file(n, o).unwrap();
                zip.write_all(d).unwrap();
            };
            put("[Content_Types].xml", br#"<Types xmlns="ct"><Default Extension="xml" ContentType="application/xml"/></Types>"#);
            put("_rels/.rels", br#"<Relationships xmlns="r"/>"#);
            put("word/document.xml", format!(r#"<w:document xmlns:w="x"><w:body>{body}</w:body></w:document>"#).as_bytes());
            put("word/styles.xml", styles.as_bytes());
            zip.finish().unwrap().into_inner()
        };
        let out = saved_body(&src);
        assert!(!out.contains("<w:outlineLvl"), "outlineLvl was added");
        assert!(!out.contains("<w:rPr></w:rPr>") && !out.contains("<w:rPr/>"), "empty rPr was added");
    }

    const W14: &str = "http://schemas.microsoft.com/office/word/2010/wordml";
    const W15: &str = "http://schemas.microsoft.com/office/word/2012/wordml";

    /// A docx whose body is the given XML, with the root declaring the namespaces Euro-Office's root does
    fn docx_of(body: &str) -> Vec<u8> {
        use std::io::Write;
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let o: zip::write::FileOptions<'_, ()> = Default::default();
        let mut put = |n: &str, d: &[u8]| {
            zip.start_file(n, o).unwrap();
            zip.write_all(d).unwrap();
        };
        put("[Content_Types].xml", br#"<Types xmlns="ct"><Default Extension="xml" ContentType="application/xml"/></Types>"#);
        put("_rels/.rels", br#"<Relationships xmlns="r"/>"#);
        put("word/document.xml", format!(
            r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:w14="{W14}" xmlns:w15="{W15}" mc:Ignorable="w14 w15" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"><w:body>{body}</w:body></w:document>"#).as_bytes());
        zip.finish().unwrap().into_inner()
    }

    const PARAS: [&str; 4] = [
        r#"<w:p w14:paraId="6ACD19DD" w15:x="1"><w:pPr><w:pBdr></w:pBdr><w:spacing /><w:ind /><w:rPr></w:rPr></w:pPr><w:r><w:rPr><w:b w:val="false"/></w:rPr><w:t>one</w:t></w:r><w:r></w:r></w:p>"#,
        r#"<w:p><w:pPr><w:jc w:val="center"/></w:pPr><w:r><w:rPr><w:i w:val="0"/><w:sz w:val="24"/></w:rPr><w:t xml:space="preserve">two </w:t></w:r></w:p>"#,
        r#"<w:p><w:r><w:t>three</w:t></w:r></w:p>"#,
        r#"<w:p><w:pPr></w:pPr><w:r><w:t>four</w:t></w:r></w:p>"#,
    ];
    const TABLE: &str = r#"<w:tbl><w:tblPr><w:tblW w:w="0" w:type="auto" /></w:tblPr><w:tblGrid><w:gridCol w:w="2000" /></w:tblGrid><w:tr><w:tc><w:tcPr><w:tcW w:w="2000" w:type="dxa" /></w:tcPr><w:p><w:pPr><w:spacing /></w:pPr><w:r><w:t>cell a</w:t></w:r></w:p><w:p><w:r><w:t>cell b</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"#;

    fn body() -> String {
        format!("{}{}{}{}{TABLE}", PARAS[0], PARAS[1], PARAS[2], PARAS[3])
    }

    fn saved_doc(doc: &typeset::Document, src: &[u8]) -> String {
        let mut out = Cursor::new(Vec::new());
        crate::write_with(doc, Some(Cursor::new(src)), &mut out).unwrap();
        let mut z = zip::ZipArchive::new(Cursor::new(out.into_inner())).unwrap();
        let mut s = String::new();
        z.by_name("word/document.xml").unwrap().read_to_string(&mut s).unwrap();
        s
    }

    /// Every paragraph and table that was not edited is written byte for byte (17.3.1.22, 17.4.38):
    /// the order of attributes, empty `w:spacing`, `w:rPr` and `w:pPr`, `w:val="false"`, and an
    /// attribute of a namespace that only the original root declares
    #[test]
    fn paragraphs_and_tables_that_were_not_edited_are_written_byte_for_byte() {
        let src = docx_of(&body());
        let (doc, _) = crate::read(Cursor::new(&src)).unwrap();
        let out = saved_doc(&doc, &src);
        assert!(out.contains(&body()), "{out}");
        // the namespaces of the paragraphs are declared in the root, and stay ignorable
        let root = &out[..out.find("<w:body>").unwrap()];
        assert!(root.contains(&format!(r#"xmlns:w15="{W15}""#)), "{root}");
        assert!(root.contains("w15") && root.contains("mc:Ignorable=\"w14 w15\""), "{root}");
    }

    /// The same when paragraphs before were added and deleted, and when one paragraph was edited:
    /// the edited one is written from the model, the others as they were
    #[test]
    fn untouched_paragraphs_stay_byte_for_byte_when_others_are_added_deleted_or_edited() {
        let src = docx_of(&body());
        let (mut doc, _) = crate::read(Cursor::new(&src)).unwrap();
        // delete the first, edit the third, add one in front of the second
        doc.blocks.remove(0);
        if let typeset::Block::Para(p) = &mut doc.blocks[1] {
            p.runs[0].text.push('!');
        }
        doc.blocks.insert(1, typeset::Block::Para(typeset::Paragraph { runs: vec![typeset::Run { text: "new".into(), size_pt: None, font: None, fmt: Default::default() }], ..Default::default() }));
        let out = saved_doc(&doc, &src);
        assert!(!out.contains(PARAS[0]));
        assert!(out.contains(PARAS[1]) && out.contains(PARAS[3]) && out.contains(TABLE), "{out}");
        assert!(!out.contains(PARAS[2]) && out.contains("three!"), "{out}");
        assert!(out.contains("new"));
    }

    /// A table with one cell edited is written from the model, but its other paragraphs stay as they were
    #[test]
    fn the_untouched_paragraphs_of_an_edited_table_stay_as_they_were() {
        let src = docx_of(&body());
        let (mut doc, _) = crate::read(Cursor::new(&src)).unwrap();
        let t = doc.blocks.iter_mut().find_map(|b| if let typeset::Block::Table(t) = b { Some(t) } else { None }).unwrap();
        t.rows[0][0].paragraphs[1].runs[0].text.push('?');
        let out = saved_doc(&doc, &src);
        assert!(out.contains("cell b?") && !out.contains(TABLE), "{out}");
        assert!(out.contains(r#"<w:p><w:pPr><w:spacing /></w:pPr><w:r><w:t>cell a</w:t></w:r></w:p>"#), "{out}");
        assert!(out.contains(PARAS[0]) && out.contains(PARAS[3]));
    }

    /// Bytes read from another package name relationships that this package does not have: they
    /// are written from the model
    #[test]
    fn a_paragraph_read_from_another_file_is_written_from_the_model() {
        let src = docx_of(&body());
        let other = docx_of(&format!("{}{}", PARAS[3], PARAS[2]));
        let (mut doc, _) = crate::read(Cursor::new(&src)).unwrap();
        let (od, _) = crate::read(Cursor::new(&other)).unwrap();
        doc.blocks.push(od.blocks[0].clone());
        let out = saved_doc(&doc, &src);
        // the paragraph of the other file is in the file, not in the bytes it had there
        assert_eq!(out.matches(PARAS[3]).count(), 1, "{out}");
    }
}

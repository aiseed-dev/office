//! K0 の目視検証: typeset が組んだ紙面を、座標そのままに A4 PDF へ写す。
//! 画面もこれと同じことをする(別の面に写すだけ)。
//!
//!   cargo run -p typeset --example page -- 出力.pdf

use typeset::{layout, Block, Document, Frame, Metrics, Paragraph, Run};
use printpdf::*;
use std::fs::File;
use std::io::BufWriter;

const MARGIN: f32 = 20.0;

/// 本文のフォント。同梱せず、システムから探す
fn font_data() -> &'static [u8] {
    static FONT: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    FONT.get_or_init(|| {
        let (fam, _) = typeset::font::for_document(None).expect("日本語フォントが要る");
        typeset::font::load(fam).expect("読めない")
    })
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let out = std::env::args().nth(1).unwrap_or_else(|| "page.pdf".into());
    let m = Metrics::new(font_data()).map_err(|e| e.to_string())?;

    let doc = Document { odf_grid_squared: false, odf_pkg: None, list_defs: Default::default(), box_lists: Vec::new(), keep: None, html_keep: None, macro_parts: Vec::new(), hidden_sections: Default::default(), odf_compat: None, odf_source: false, odf_fonts: Vec::new(), outline_num: Vec::new(), odf_draw_defs: Vec::new(), font_east_stated: false, lang_asian: None, lang_default: Default::default(), odf_default: Default::default(), ind_default: Default::default(), align: None, no_html_auto_space: false, kern: None, page_start: None, wrap_trail_spaces: false, kinsoku_rules: Default::default(), balance_sbcs: false, font_latin: None, color: None, theme_colors: Vec::new(), theme_line_pt: Vec::new(), space_after_pt: None, line_spacing: None, note_ids_taken: Vec::new(), template: None, attrs: Vec::new(), styles: Vec::new(), styles_new: Vec::new(),  footnotes: Vec::new(), footnote_fmt: Default::default(), endnote_fmt: Default::default(),
        font: None,
        size_pt: None,
        page: None,
        sect_raw: None, header: Default::default(), footer: Default::default(), page_color: None, watermark: None, ink: Vec::new(), shapes: Vec::new(), track_author: None, hyphenate: false, compress_punct: false, sect_hf: Default::default(), title_pg: false, first_header: None, first_footer: None, even_odd: false, even_header: None, even_footer: None, protection: None, props: Default::default(), vertical: false, tracked_changes: false, docx_settings: Default::default(),
        blocks: vec![
            Block::Para(Paragraph { hidden_head: 0, line_drawn_pt: None, odf_empty_face: None, odf_empty_span: None, odf_label: None, odf_after_section: false, src: None, toc: false, list_off: false, style_id: None, raw_adoc: None, list_text: None, list_id: None, list_no_tab: false, list_color: None, list_size_pt: None, list_gap_pt: 0.0, list_font: None, list_bold: false, list_jc: 0.0, outline_num: false, list_fmt: None, no_grid: None, auto_space_de: None, auto_space_dn: None, flags: Default::default(), keep_lines: None, contextual_spacing: None, mark: None, list_level: None, indent_explicit: false, tabs_explicit: false, tab_clears: Vec::new(), frame_pr: None, cnf_style: None, border_explicit: false, auto_before: None, auto_after: None, before_explicit: false, after_explicit: false, nested: None, sdt_open: Vec::new(), sdt_close: 0, ind_chars: None, space_before_pt: 0.0, space_after_pt: 0.0,  align: Default::default(), style: Default::default(), comments: Vec::new(), bookmarks: Vec::new(), fields: Vec::new(), rev: Default::default(), dropcap: false, dropcap_odf: None, anchor_offs: Default::default(), anchors: Vec::new(), sect: None,
                    images: Vec::new(), page_break_before: false, column_break_before: false, keep_next: None, widow_control: None,
                    list: Default::default(), indent: 0, left_twips: 0, right_twips: 0, first_line_twips: 0, first_line_chars: None, align_explicit: false, tab_stops: Vec::new(), line_spacing: 1.0, line_explicit: false, line_pt: None, shade: None, boxed: false, border: Default::default(), images_new: Vec::new(), picture_swaps: Vec::new(), runs: vec![Run {
                fmt: Default::default(),
                font: None,
                text: "Japanese-Office 組版エンジン(K0)".into(), size_pt: Some(16.0) }] }),
            Block::Para(Paragraph { hidden_head: 0, line_drawn_pt: None, odf_empty_face: None, odf_empty_span: None, odf_label: None, odf_after_section: false, src: None, toc: false, list_off: false, style_id: None, raw_adoc: None, list_text: None, list_id: None, list_no_tab: false, list_color: None, list_size_pt: None, list_gap_pt: 0.0, list_font: None, list_bold: false, list_jc: 0.0, outline_num: false, list_fmt: None, no_grid: None, auto_space_de: None, auto_space_dn: None, flags: Default::default(), keep_lines: None, contextual_spacing: None, mark: None, list_level: None, indent_explicit: false, tabs_explicit: false, tab_clears: Vec::new(), frame_pr: None, cnf_style: None, border_explicit: false, auto_before: None, auto_after: None, before_explicit: false, after_explicit: false, nested: None, sdt_open: Vec::new(), sdt_close: 0, ind_chars: None, space_before_pt: 0.0, space_after_pt: 0.0,  align: Default::default(), style: Default::default(), comments: Vec::new(), bookmarks: Vec::new(), fields: Vec::new(), rev: Default::default(), dropcap: false, dropcap_odf: None, anchor_offs: Default::default(), anchors: Vec::new(), sect: None,
                    images: Vec::new(), page_break_before: false, column_break_before: false, keep_next: None, widow_control: None,
                    list: Default::default(), indent: 0, left_twips: 0, right_twips: 0, first_line_twips: 0, first_line_chars: None, align_explicit: false, tab_stops: Vec::new(), line_spacing: 1.0, line_explicit: false, line_pt: None, shade: None, boxed: false, border: Default::default(), images_new: Vec::new(), picture_swaps: Vec::new(), runs: vec![Run { font: None, fmt: Default::default(), text: "".into(), size_pt: Some(10.5) }] }),
            Block::Para(Paragraph { hidden_head: 0, line_drawn_pt: None, odf_empty_face: None, odf_empty_span: None, odf_label: None, odf_after_section: false, src: None, toc: false, list_off: false, style_id: None, raw_adoc: None, list_text: None, list_id: None, list_no_tab: false, list_color: None, list_size_pt: None, list_gap_pt: 0.0, list_font: None, list_bold: false, list_jc: 0.0, outline_num: false, list_fmt: None, no_grid: None, auto_space_de: None, auto_space_dn: None, flags: Default::default(), keep_lines: None, contextual_spacing: None, mark: None, list_level: None, indent_explicit: false, tabs_explicit: false, tab_clears: Vec::new(), frame_pr: None, cnf_style: None, border_explicit: false, auto_before: None, auto_after: None, before_explicit: false, after_explicit: false, nested: None, sdt_open: Vec::new(), sdt_close: 0, ind_chars: None, space_before_pt: 0.0, space_after_pt: 0.0,  align: Default::default(), style: Default::default(), comments: Vec::new(), bookmarks: Vec::new(), fields: Vec::new(), rev: Default::default(), dropcap: false, dropcap_odf: None, anchor_offs: Default::default(), anchors: Vec::new(), sect: None,
                    images: Vec::new(), page_break_before: false, column_break_before: false, keep_next: None, widow_control: None,
                    list: Default::default(), indent: 0, left_twips: 0, right_twips: 0, first_line_twips: 0, first_line_chars: None, align_explicit: false, tab_stops: Vec::new(), line_spacing: 1.0, line_explicit: false, line_pt: None, shade: None, boxed: false, border: Default::default(), images_new: Vec::new(), picture_swaps: Vec::new(), runs: vec![Run { font: None, fmt: Default::default(), text:
                "日本の事務の実態は、文書ではなく様式です。その様式の定義をテキストにして、\
                 記入用の帳票・検証・データベースを全部そこから派生させます。\
                 「原本はテキスト。」と、私たちは Rust で書きます。".into(),
                size_pt: Some(10.5) }] }),
            Block::Para(Paragraph { hidden_head: 0, line_drawn_pt: None, odf_empty_face: None, odf_empty_span: None, odf_label: None, odf_after_section: false, src: None, toc: false, list_off: false, style_id: None, raw_adoc: None, list_text: None, list_id: None, list_no_tab: false, list_color: None, list_size_pt: None, list_gap_pt: 0.0, list_font: None, list_bold: false, list_jc: 0.0, outline_num: false, list_fmt: None, no_grid: None, auto_space_de: None, auto_space_dn: None, flags: Default::default(), keep_lines: None, contextual_spacing: None, mark: None, list_level: None, indent_explicit: false, tabs_explicit: false, tab_clears: Vec::new(), frame_pr: None, cnf_style: None, border_explicit: false, auto_before: None, auto_after: None, before_explicit: false, after_explicit: false, nested: None, sdt_open: Vec::new(), sdt_close: 0, ind_chars: None, space_before_pt: 0.0, space_after_pt: 0.0,  align: Default::default(), style: Default::default(), comments: Vec::new(), bookmarks: Vec::new(), fields: Vec::new(), rev: Default::default(), dropcap: false, dropcap_odf: None, anchor_offs: Default::default(), anchors: Vec::new(), sect: None,
                    images: Vec::new(), page_break_before: false, column_break_before: false, keep_next: None, widow_control: None,
                    list: Default::default(), indent: 0, left_twips: 0, right_twips: 0, first_line_twips: 0, first_line_chars: None, align_explicit: false, tab_stops: Vec::new(), line_spacing: 1.0, line_explicit: false, line_pt: None, shade: None, boxed: false, border: Default::default(), images_new: Vec::new(), picture_swaps: Vec::new(), runs: vec![Run { font: None, fmt: Default::default(), text:
                "この紙面は typeset が実フォントの字幅で組んだ座標を、そのまま PDF に\
                 写したものです。行頭に句読点(、や。)や閉じ括弧が来ないこと、\
                 行末に開き括弧(「や()が残らないこと、英単語 Rust や TypeScript が\
                 行の途中で割れないことを、テストと目視の両方で確かめます。".into(),
                size_pt: Some(10.5) }] }),
            Block::Para(Paragraph { hidden_head: 0, line_drawn_pt: None, odf_empty_face: None, odf_empty_span: None, odf_label: None, odf_after_section: false, src: None, toc: false, list_off: false, style_id: None, raw_adoc: None, list_text: None, list_id: None, list_no_tab: false, list_color: None, list_size_pt: None, list_gap_pt: 0.0, list_font: None, list_bold: false, list_jc: 0.0, outline_num: false, list_fmt: None, no_grid: None, auto_space_de: None, auto_space_dn: None, flags: Default::default(), keep_lines: None, contextual_spacing: None, mark: None, list_level: None, indent_explicit: false, tabs_explicit: false, tab_clears: Vec::new(), frame_pr: None, cnf_style: None, border_explicit: false, auto_before: None, auto_after: None, before_explicit: false, after_explicit: false, nested: None, sdt_open: Vec::new(), sdt_close: 0, ind_chars: None, space_before_pt: 0.0, space_after_pt: 0.0,  align: Default::default(), style: Default::default(), comments: Vec::new(), bookmarks: Vec::new(), fields: Vec::new(), rev: Default::default(), dropcap: false, dropcap_odf: None, anchor_offs: Default::default(), anchors: Vec::new(), sect: None,
                    images: Vec::new(), page_break_before: false, column_break_before: false, keep_next: None, widow_control: None,
                    list: Default::default(), indent: 0, left_twips: 0, right_twips: 0, first_line_twips: 0, first_line_chars: None, align_explicit: false, tab_stops: Vec::new(), line_spacing: 1.0, line_explicit: false, line_pt: None, shade: None, boxed: false, border: Default::default(), images_new: Vec::new(), picture_swaps: Vec::new(), runs: vec![Run { font: None, fmt: Default::default(), text:
                "禁則の検査: あいうえおかきくけこ、さしすせそ。「たちつてと」と\
                 (なにぬねの)!? 数字 2026 年 8 月 2 日、単位 25.4mm/72pt。".into(),
                size_pt: Some(10.5) }] }),
        ], text_boxes: Default::default(), box_reader: Default::default() };

    let frame = Frame { measure_mm: 210.0 - 2.0 * MARGIN, line_height_mm: 6.4, y0_mm: 24.0};
    let sheet = layout(&doc, &m, &frame);

    let (pdf, page, layer) = PdfDocument::new("typeset K0", Mm(210.0), Mm(297.0), "L1");
    let font = pdf.add_external_font(std::io::Cursor::new(font_data()))?;
    let l = pdf.get_page(page).get_layer(layer);

    for line in &sheet.lines {
        // 1行は同一サイズ(v0)。行内の字は同じベースラインに並ぶ
        let size = line.cells[0].size_pt;
        let x = MARGIN + line.cells[0].x_mm;
        let y = 297.0 - line.y_mm;
        l.use_text(line.text(), size, Mm(x), Mm(y), &font);
    }
    // 版面の枠(検証用: 行がこの中に収まっているか)
    let rect = [
        (MARGIN, 297.0 - 14.0), (210.0 - MARGIN, 297.0 - 14.0),
        (210.0 - MARGIN, 40.0), (MARGIN, 40.0),
    ];
    l.set_outline_thickness(0.3);
    l.add_line(printpdf::Line {
        points: rect.iter().map(|(x, y)| (Point::new(Mm(*x), Mm(*y)), false)).collect(),
        is_closed: true,
    });

    pdf.save(&mut BufWriter::new(File::create(&out)?))?;
    eprintln!("{} 行を印字: {}", sheet.lines.len(), out);
    Ok(())
}

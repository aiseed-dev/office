//! 組版の試験。

use super::doc::*;
use super::layout::*;
use crate::font;
use crate::list_preset::*;

#[cfg(test)]
/// The Japanese default face, chosen without the process-wide language (see
/// [`test_font`]). Same shape as `font::for_document(None)`.
#[cfg(test)]
pub(crate) fn test_family() -> Result<(&'static crate::font::Family, bool), String> {
    crate::font::default_family("ja")
        .map(|f| (f, true))
        .ok_or_else(|| "a Japanese font is needed".to_string())
}

/// The default font for the tests: the Japanese one, chosen without looking
/// at the process-wide language and without taking `lang_lock`, so it cannot
/// meet the tests that change the language.
#[cfg(test)]
pub(crate) fn test_font() -> Vec<u8> {
    // Choose once and read once: with 31 callers, reading the font on every
    // call costs tens of MB each, and reading inside a lock took the suite
    // from 2.4 seconds to 3 minutes 20 seconds (2026-08-28).
    //
    // The font is chosen for "ja" directly (`default_family`), which does not
    // depend on the process-wide language. It must not take `lang_lock` here:
    // a test that holds the lock and calls this function while another thread
    // is inside this initializer waiting for the lock is a deadlock. A
    // multi-crate `cargo test -p typeset -p ooxml -p writer` hung that way for
    // 13 hours (2026-11-04): 19 threads waited on this OnceLock and the
    // initializer waited on the lock held by one of them.
    static FONT: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    FONT.get_or_init(|| {
        let f = crate::font::default_family("ja").expect("a Japanese font is needed");
        crate::font::load(f).expect("cannot read the font")
    })
    .clone()
}

mod basic {
    use super::*;

    fn font() -> Vec<u8> {
        // **同梱しない。** システムのフォントを使う
        super::test_font()
    }

    fn sheet_of(text: &str, measure: f32) -> Sheet {
        let data = font();
        let m = Metrics::new(&data).unwrap();
        let doc = Document::plain(text);
        layout(&doc, &m, &Frame { measure_mm: measure, line_height_mm: 6.0, y0_mm: 20.0})
    }

    const SAMPLE: &str = "日本の事務の実態は、文書ではなく様式です。その様式の定義をテキストにして、記入用の帳票・検証・データベースを全部そこから派生させます。「原本はテキスト。」と、私たちは Rust で書きます。";

    #[test]
    fn the_extent_of_a_form_field_can_be_read() {
        // 「氏名: 」(8バイト)+ 欄「山田　太郎」(15バイト)= 8..23
        let mut d = Document::plain("氏名: 山田　太郎\n次の行");
        d.apply_char_format(8..23, |f| {
            f.sdt = Some(Box::new(Sdt { tag: "氏名".into(), ..Default::default() }))
        });
        // 太字で run を割っても、欄は一つに繋がって返る
        d.apply_char_format(8..14, |f| f.bold = true);
        assert_eq!(d.sdt_range_at(12), Some(8..23), "割れた run が繋がらない");
        assert_eq!(d.sdt_range_at(23), Some(8..23), "欄の直後(直前の字の慣習)");
        assert_eq!(d.sdt_range_at(3), None, "欄の外");
        assert_eq!(d.sdt_range_at(26), None, "次の段落");
    }

    #[test]
    fn no_punctuation_or_closing_bracket_starts_a_line() {
        for measure in [30.0, 40.0, 55.0, 70.0, 90.0] {
            let s = sheet_of(SAMPLE, measure);
            for l in &s.lines {
                let c = l.cells[0].ch;
                assert!(!KinsokuRules::default().bars_start(c),
                    "行長{measure}mm で行頭が「{c}」: {}", l.text());
            }
        }
    }

    #[test]
    fn no_opening_bracket_is_left_at_the_line_end() {
        for measure in [30.0, 40.0, 55.0, 70.0, 90.0] {
            let s = sheet_of(SAMPLE, measure);
            for l in &s.lines {
                let c = l.cells.last().unwrap().ch;
                assert!(!KinsokuRules::default().bars_end(c),
                    "行長{measure}mm で行末が「{c}」: {}", l.text());
            }
        }
    }

    #[test]
    fn latin_words_do_not_break_mid_line() {
        for measure in [30.0, 40.0, 55.0, 70.0] {
            let s = sheet_of(SAMPLE, measure);
            let joined: Vec<String> = s.lines.iter().map(|l| l.text()).collect();
            // "Rust" がどこかの行に丸ごとある(行またぎで割れていない)
            assert!(joined.iter().any(|t| t.contains("Rust")),
                "行長{measure}mm で Rust が割れた: {joined:?}");
        }
    }

    /// **行長を超えてよいのは、行頭に置けない字1つぶんだけ。**
    ///
    /// 句読点や閉じ括弧は行の頭に来られません。手前の字を次の行へ送り出す
    /// (追い出す)と1行に入る字が減るので、その1字だけ行末からはみ出させます
    /// (追い込み。2026-09-01)。内閣府の調査票は、元の PDF がこの組み方です。
    /// **それ以外の超過は駄目です。**
    #[test]
    fn only_a_line_start_kinsoku_may_overhang() {
        for measure in [40.0, 55.0, 70.0] {
            let s = sheet_of(SAMPLE, measure);
            for l in &s.lines {
                if l.width_mm() <= measure + 0.1 {
                    continue;
                }
                let end_at = l.cells.last().expect("空の行が超過している");
                assert!(KinsokuRules::default().bars_start(end_at.ch),
                    "行長{measure}mm を超過: {:.2}mm 「{}」", l.width_mm(), l.text());
                assert!(l.width_mm() - end_at.w_mm <= measure + 0.1,
                    "はみ出しが1字を超えた: {:.2}mm 「{}」", l.width_mm(), l.text());
            }
        }
    }

    #[test]
    fn not_a_single_character_is_lost() {
        let want: String = SAMPLE.chars().filter(|c| *c != ' ').collect();
        let s = sheet_of(SAMPLE, 55.0);
        let got: String = s.lines.iter().flat_map(|l| l.cells.iter())
            .map(|c| c.ch).filter(|c| *c != ' ').collect();
        assert_eq!(got, want);
    }

    #[test]
    fn layout_uses_the_real_font_widths() {
        let data = font();
        let m = Metrics::new(&data).unwrap();
        let zen = m.advance_mm('あ', 10.5);
        let han = m.advance_mm('i', 10.5);
        assert!(zen > 3.0 && zen < 4.5, "全角の送りが不自然: {zen}mm");
        assert!(han < zen * 0.6, "半角が全角より十分細くない: {han}mm vs {zen}mm");
    }
}

#[cfg(test)]
mod format_tests {
    use super::*;

    fn doc(text: &str) -> Document {
        Document::plain(text)
    }

    #[test]
    fn typing_does_not_clear_the_format() {
        // 以前は set_body_text が段落を作り直していたので、打つたびに太字が消えた
        let mut d = doc("表題\n本文");
        d.apply_char_format(0..2, |f| f.bold = true);
        d.apply_align(0..2, Align::Center);
        // 1文字打った、のつもり
        d.set_body_text("表題あ\n本文");
        let p = d.paragraphs().next().unwrap();
        assert!(p.runs[0].fmt.bold, "太字が消えた");
        assert_eq!(p.align, Align::Center, "揃えが消えた");
    }

    #[test]
    fn adding_paragraphs_keeps_the_earlier_format() {
        let mut d = doc("表題");
        d.apply_char_format(0..2, |f| f.bold = true);
        d.set_body_text("表題\n新しい段落");
        let ps: Vec<_> = d.paragraphs().collect();
        assert!(ps[0].runs[0].fmt.bold);
        assert!(!ps[1].runs[0].fmt.bold, "新しい段落まで太字になった");
    }

    #[test]
    fn applies_only_to_the_selected_paragraphs() {
        let mut d = doc("一行目\n二行目\n三行目");
        // 「二行目」は 4..7(一行目=9バイト+改行)
        let start = "一行目\n".len();
        d.apply_char_format(start..start + 3, |f| f.bold = true);
        let ps: Vec<_> = d.paragraphs().collect();
        assert!(!ps[0].runs[0].fmt.bold, "上の段落まで太字になった");
        assert!(ps[1].runs[0].fmt.bold, "選んだ段落が太字にならない");
        assert!(!ps[2].runs[0].fmt.bold, "下の段落まで太字になった");
    }

    #[test]
    fn a_selection_spanning_several_paragraphs() {
        let mut d = doc("一行目\n二行目\n三行目");
        let end = "一行目\n二行目".len();
        d.apply_align(0..end, Align::Center);
        let ps: Vec<_> = d.paragraphs().collect();
        assert_eq!(ps[0].align, Align::Center);
        assert_eq!(ps[1].align, Align::Center);
        assert_eq!(ps[2].align, Align::Left, "選んでいない段落まで動いた");
    }

    #[test]
    fn a_selection_starting_at_a_paragraph_end_does_not_underflow() {
        // `run_from` used to compute `pos - at` for a start one before the next paragraph,
        // which panics in a debug build and wraps in a release build.
        let d = doc("First bullet\nSecond bullet\n\nTab\t\nLast");
        for pos in 0..=60 {
            let _ = d.char_format_at(pos..pos + 1);
        }
        let end_of_second = "First bullet\nSecond bullet".len();
        let _ = d.char_format_at(end_of_second..end_of_second + 1);
    }

    #[test]
    fn reads_the_current_format() {
        // ボタンを押した状態に見せるために要る
        let mut d = doc("表題\n本文");
        d.apply_char_format(0..2, |f| f.bold = true);
        d.apply_align(0..2, Align::Right);
        assert!(d.char_format_at(0..2).bold);
        assert_eq!(d.align_at(0..2), Align::Right);
        let second = "表題\n".len();
        assert!(!d.char_format_at(second..second).bold, "別の段落の書式を返した");
    }

    #[test]
    fn the_table_is_not_lost() {
        let mut d = doc("本文");
        d.blocks.push(Block::Table(Table { col_mm: vec![], rows: vec![vec![Cellbox::default()]],
        ..Default::default()
    }));
        d.set_body_text("本文を直した");
        assert_eq!(d.tables().count(), 1, "表が消えた");
    }
}

/// `StatedWidth` (ECMA-376 17.4.87, 17.18.90): a width in any of the forms a file may use
#[cfg(test)]
mod stated_width_tests {
    use super::*;

    #[test]
    fn a_width_is_read_in_twips_percent_or_a_unit() {
        let w = |k: Option<&str>, v: &str| StatedWidth::from_docx(k, Some(v));
        assert_eq!(w(Some("dxa"), "9072"), StatedWidth { kind: WidthKind::Dxa, w: 9072 });
        assert_eq!(w(None, "720"), StatedWidth { kind: WidthKind::Dxa, w: 720 });
        assert_eq!(w(Some("pct"), "5000"), StatedWidth { kind: WidthKind::Pct, w: 5000 });
        assert_eq!(w(Some("pct"), "50%"), StatedWidth { kind: WidthKind::Pct, w: 2500 });
        assert_eq!(w(Some("dxa"), "1in").w, 1440);
        assert_eq!(w(Some("dxa"), "2.54cm").w, 1440);
        assert_eq!(w(Some("dxa"), "36pt").w, 720);
        assert_eq!(w(Some("auto"), "0"), StatedWidth { kind: WidthKind::Auto, w: 0 });
        assert_eq!(StatedWidth::from_docx(Some("nil"), None).type_name(), "nil");
    }

    #[test]
    fn the_values_of_the_text_direction_have_two_spellings() {
        for (a, b) in [("tbRl", "rl"), ("btLr", "lr"), ("lrTb", "tb"), ("tbRlV", "rlV"), ("lrTbV", "tbV"), ("tbLrV", "lrV")] {
            assert_eq!(TextDir::from_docx(a), TextDir::from_docx(b), "{a} {b}");
            assert_eq!(TextDir::from_docx(a).unwrap().as_docx(), a);
        }
    }
}

/// The line breaking flags of a paragraph (ECMA-376 17.3.1.16 `w:kinsoku`,
/// 17.3.1.21 `w:overflowPunct`, 17.3.1.45 `w:wordWrap`) and `w:fitText`
/// (17.3.2.14)
#[cfg(test)]
mod flags_tests {
    use super::*;

    fn lines(text: &str, flags: ParaFlags, measure_chars: f32) -> Vec<String> {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let mut d = Document::plain(text);
        if let Block::Para(p) = &mut d.blocks[0] {
            p.flags = flags;
        }
        // One full-width character is as wide as the first cell says
        let one = layout(&Document::plain("あ"), &m, &Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0 })
            .lines[0].cells[0].w_mm;
        let s = layout(&d, &m, &Frame { measure_mm: one * measure_chars + 0.2, line_height_mm: 6.0, y0_mm: 20.0 });
        s.lines.iter().filter(|l| l.from_body).map(|l| l.text()).collect()
    }

    const TEXT: &str = "あいうえおかきくけこ。さしす";

    #[test]
    fn a_closing_mark_hangs_by_default() {
        // Ten characters fit; the mark is the eleventh and stands past the end of the line
        let l = lines(TEXT, ParaFlags::default(), 10.0);
        assert_eq!(l[0], "あいうえおかきくけこ。", "{l:?}");
    }

    #[test]
    fn without_overflow_the_character_before_the_mark_goes_with_it() {
        let l = lines(TEXT, ParaFlags { overflow_punct: Some(false), ..Default::default() }, 10.0);
        assert_eq!(l[0], "あいうえおかきくけ", "{l:?}");
        assert!(l[1].starts_with("こ。"), "{l:?}");
    }

    #[test]
    fn without_the_rules_a_mark_may_begin_a_line() {
        let off = ParaFlags { overflow_punct: Some(false), kinsoku: Some(false), ..Default::default() };
        let l = lines(TEXT, off, 10.0);
        assert_eq!(l[0], "あいうえおかきくけこ", "{l:?}");
        assert!(l[1].starts_with("。"), "{l:?}");
        // With the rules on and a mark that may hang, an opening bracket is still kept off the line's end
        let l = lines("あいうえおかきくけ（さし", ParaFlags::default(), 10.0);
        assert_eq!(l[0], "あいうえおかきくけ", "{l:?}");
        let l = lines("あいうえおかきくけ（さし", ParaFlags { kinsoku: Some(false), ..Default::default() }, 10.0);
        assert_eq!(l[0], "あいうえおかきくけ（", "{l:?}");
    }

    #[test]
    fn a_word_breaks_between_letters_only_when_word_wrap_is_off() {
        // (a word longer than a whole line breaks with it on as well)
        let text = "あいうえabcdef";
        let on = lines(text, ParaFlags::default(), 6.0);
        assert_eq!(on, ["あいうえ", "abcdef"]);
        let off = lines(text, ParaFlags { word_wrap: Some(false), ..Default::default() }, 6.0);
        assert!(off[0].starts_with("あいうえab") && off.concat() == text, "{off:?}");
    }

    #[test]
    fn eq_distribute_spreads_the_heading_over_the_width_of_its_pad() {
        use crate::field::{FieldMark, FieldPart};
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        // EQ \o\ad(氏名, six full-width spaces) : two characters over six
        let mut d = Document::plain("氏名：");
        let pad: String = "\u{3000}".repeat(6);
        if let Block::Para(p) = &mut d.blocks[0] {
            let mut b = FieldMark::new(FieldPart::Begin, "f1", 0);
            b.instr = format!("eq \\o\\ad(氏名,{pad})");
            p.fields = vec![b, FieldMark::new(FieldPart::End, "f1", "氏名".len())];
        }
        let pt = d.base_pt();
        let s = layout(&d, &m, &Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0 });
        let cells = &s.lines[0].cells;
        assert_eq!(cells.len(), 3, "{cells:?}");
        let want = 6.0 * m.advance_mm('\u{3000}', pt);
        let got = cells[2].x_mm - cells[0].x_mm;
        assert!((got - want).abs() < 0.01, "the colon starts {got} mm after the heading; the pad is {want} mm");
        // A pad narrower than the text leaves the text as it is
        let mut d2 = Document::plain("氏名：");
        if let Block::Para(p) = &mut d2.blocks[0] {
            let mut b = FieldMark::new(FieldPart::Begin, "f1", 0);
            b.instr = "eq \\o\\ad(氏名,　)".to_string();
            p.fields = vec![b, FieldMark::new(FieldPart::End, "f1", "氏名".len())];
        }
        let s2 = layout(&d2, &m, &Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0 });
        let plain = layout(&Document::plain("氏名："), &m, &Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0 });
        assert!((s2.lines[0].cells[2].x_mm - plain.lines[0].cells[2].x_mm).abs() < 0.01);
    }

    /// With a character grid the pad of `EQ \o\ad` takes the grid's space
    /// for each of its characters, and so does the text that is spread:
    /// Word 16.0.20527 (2026-11-04) gave 78.0pt for six full-width spaces at
    /// 12pt and charSpace 4096, and the second character of a two-character
    /// heading stood 13pt + (78 - 26) pt after the first
    #[test]
    fn eq_distribute_counts_the_space_of_the_character_grid() {
        use crate::field::{FieldMark, FieldPart};
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let mut d = Document::plain("氏名：");
        let pad: String = "\u{3000}".repeat(6);
        if let Block::Para(p) = &mut d.blocks[0] {
            let mut b = FieldMark::new(FieldPart::Begin, "f1", 0);
            b.instr = format!("eq \\o\\ad(氏名,{pad})");
            p.fields = vec![b, FieldMark::new(FieldPart::End, "f1", "氏名".len())];
        }
        let grid = 1.0 * 25.4 / 72.0;
        d.page = Some(PageSetup { char_grid: true, char_space_pt: 1.0, ..Default::default() });
        let pt = d.base_pt();
        let s = layout(&d, &m, &Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0 });
        let cells = &s.lines[0].cells;
        assert_eq!(cells.len(), 3, "{cells:?}");
        let each = m.advance_mm('\u{3000}', pt) + grid;
        let got = cells[2].x_mm - cells[0].x_mm;
        assert!((got - 6.0 * each).abs() < 0.01, "the colon starts {got} mm after the heading; the pad is {} mm", 6.0 * each);
        // The last character of the heading stands at the right edge of the pad
        let last = cells[1].x_mm + m.advance_mm('氏', pt) + grid - cells[0].x_mm;
        assert!((last - 6.0 * each).abs() < 0.01, "{last}");
    }

    #[test]
    fn fit_text_spreads_the_characters_over_the_width() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let mut d = Document::plain("均等");
        let ft = FitText { width_twips: 1200, id: Some(7) };
        if let Block::Para(p) = &mut d.blocks[0] {
            p.runs[0].fmt.fit_text = Some(ft);
        }
        let s = layout(&d, &m, &Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0 });
        let cells = &s.lines[0].cells;
        assert_eq!(cells.len(), 2);
        let mm = 1200.0 / 20.0 * 25.4 / 72.0;
        let total = cells[1].x_mm + cells[1].w_mm - cells[0].x_mm;
        assert!((total - mm).abs() < 0.01, "{total} against {mm}");
        // Word's way: the last character stands at the right edge and the
        // space is only between the characters, none after the last one
        let right = cells[1].x_mm + cells[1].w_mm;
        assert!((right - cells[0].x_mm - mm).abs() < 0.01, "the last character ends at the right edge");
        assert!(cells[1].kern_mm.abs() < 1e-6, "no space after the last character");
        assert!(cells[0].kern_mm > 0.0, "the space is after the first");
        // Three characters share the space equally: extra = (width - natural) / 2
        let mut d3 = Document::plain("均等割");
        if let Block::Para(p) = &mut d3.blocks[0] {
            p.runs[0].fmt.fit_text = Some(FitText { width_twips: 1800, id: Some(8) });
        }
        let s3 = layout(&d3, &m, &Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0 });
        let c3 = &s3.lines[0].cells;
        let w3 = c3[2].w_mm; // the last one has no extra
        let target3 = 1800.0 / 20.0 * 25.4 / 72.0;
        let extra = (target3 - 3.0 * w3) / 2.0;
        assert!((c3[1].x_mm - c3[0].x_mm - (w3 + extra)).abs() < 0.01);
        assert!((c3[2].x_mm - c3[1].x_mm - (w3 + extra)).abs() < 0.01);
        assert!((c3[2].x_mm + c3[2].w_mm - c3[0].x_mm - target3).abs() < 0.01);
        // One character stands at the left edge and the text after it starts
        // at the end of the width
        let mut d1 = Document::plain("均");
        if let Block::Para(p) = &mut d1.blocks[0] {
            p.runs[0].fmt.fit_text = Some(FitText { width_twips: 1200, id: Some(9) });
            let mut r2 = p.runs[0].clone();
            r2.text = "後".into();
            r2.fmt.fit_text = None;
            p.runs.push(r2);
        }
        let s1 = layout(&d1, &m, &Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0 });
        let c1 = &s1.lines[0].cells;
        assert!((c1[1].x_mm - c1[0].x_mm - mm).abs() < 0.01, "{} against {mm}", c1[1].x_mm - c1[0].x_mm);
        // Two runs with one id are fit together into one width
        let mut d = Document::plain("均");
        if let Block::Para(p) = &mut d.blocks[0] {
            p.runs[0].fmt.fit_text = Some(ft);
            let mut r2 = p.runs[0].clone();
            r2.text = "等".into();
            r2.fmt.bold = true;
            p.runs.push(r2);
        }
        let s = layout(&d, &m, &Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0 });
        let cells = &s.lines[0].cells;
        let total = cells[1].x_mm + cells[1].w_mm - cells[0].x_mm;
        assert!((total - mm).abs() < 0.01, "{total} against {mm}");
    }
}

#[cfg(test)]
mod align_tests {
    use super::*;

    fn sheet(text: &str, a: Align) -> Sheet {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let mut d = Document::plain(text);
        d.apply_align(0..text.len(), a);
        layout(&d, &m, &Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0})
    }

    #[test]
    fn centering_leaves_equal_space_on_both_sides() {
        let s = sheet("表題", Align::Center);
        let line = &s.lines[0];
        let left = line.cells[0].x_mm;
        let right = 100.0 - (line.cells.last().unwrap().x_mm + line.cells.last().unwrap().w_mm);
        assert!((left - right).abs() < 0.01, "左 {left}mm / 右 {right}mm");
        assert!(left > 1.0, "中央に寄っていない");
    }

    #[test]
    fn right_alignment_reaches_the_line_end() {
        let s = sheet("表題", Align::Right);
        let last = s.lines[0].cells.last().unwrap();
        assert!((last.x_mm + last.w_mm - 100.0).abs() < 0.01, "右端に着いていない");
    }

    #[test]
    fn left_alignment_starts_at_zero() {
        assert_eq!(sheet("表題", Align::Left).lines[0].cells[0].x_mm, 0.0);
    }

    #[test]
    fn the_format_reaches_the_characters() {
        // 画面と紙が同じものを見るので、片方だけ太字になることが起きない
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let mut d = Document::plain("太字");
        d.apply_char_format(0..6, |f| f.bold = true);
        let s = layout(&d, &m, &Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0});
        assert!(s.lines[0].cells.iter().all(|c| c.fmt.bold), "字に書式が届いていない");
    }
}

#[cfg(test)]
mod size_tests {
    use super::*;

    #[test]
    fn typing_does_not_reset_the_size() {
        let mut d = Document::plain("表題\n本文");
        d.apply_size(0..2, |s| s + 6.0);
        d.set_body_text("表題あ\n本文");
        assert_eq!(d.size_at(0..2), Some(16.5), "大きさが既定に戻った");
        let second = "表題あ\n".len();
        assert_eq!(d.size_at(second..second), Some(10.5), "他の段落まで変わった");
    }

    #[test]
    fn does_not_grow_without_bound() {
        // 0pt にすると本文が消えて、原因が分からなくなる
        let mut d = Document::plain("本文");
        for _ in 0..100 { d.apply_size(0..2, |s| s - 10.0) }
        assert!(d.size_at(0..2).unwrap() >= 4.0, "小さくしすぎた");
        for _ in 0..100 { d.apply_size(0..2, |s| s * 2.0) }
        assert!(d.size_at(0..2).unwrap() <= 400.0, "大きくしすぎた");
    }

    #[test]
    fn a_font_can_be_applied_to_a_paragraph() {
        let mut d = Document::plain("表題\n本文");
        d.apply_font(0..2, Some("BIZ UDPゴシック".into()));
        assert_eq!(d.paragraphs().next().unwrap().runs[0].font.as_deref(), Some("BIZ UDPゴシック"));
        assert_eq!(d.paragraphs().nth(1).unwrap().runs[0].font, None, "他の段落まで変わった");
    }
}

#[cfg(test)]
mod list_tests {
    use super::*;

    fn sheet(setup: impl Fn(&mut Document)) -> Sheet {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let mut d = Document::plain("一つ目\n二つ目\n三つ目");
        setup(&mut d);
        layout(&d, &m, &Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0})
    }

    fn text(s: &Sheet, i: usize) -> String {
        s.lines.get(i).map(|l| l.text()).unwrap_or_default()
    }

    #[test]
    fn the_bullet_mark_renders_before_the_text() {
        let s = sheet(|d| {
            for b in &mut d.blocks {
                if let Block::Para(p) = b { p.list = ListKind::Bullet }
            }
        });
        assert!(text(&s, 0).starts_with('・'), "印が出ていない: {:?}", text(&s, 0));
    }

    #[test]
    fn paragraph_numbers_run_in_sequence() {
        let s = sheet(|d| {
            for b in &mut d.blocks {
                if let Block::Para(p) = b { p.list = ListKind::Number }
            }
        });
        assert!(text(&s, 0).starts_with("1."), "{:?}", text(&s, 0));
        assert!(text(&s, 1).starts_with("2."), "{:?}", text(&s, 1));
        assert!(text(&s, 2).starts_with("3."), "{:?}", text(&s, 2));
    }

    /// A bullet of a symbol face that is kept as the file has it (an odt) is shown as the character
    /// it looks like, in the face of the text
    #[test]
    fn a_bullet_of_a_symbol_face_is_shown_as_a_character_of_the_text() {
        let marks = |code: char, face: &str| {
            let mut p = Document::plain("text").paragraphs().next().unwrap().clone();
            p.list = ListKind::Bullet;
            p.list_text = Some(code.to_string());
            p.list_font = Some(face.into());
            p.runs[0].font = Some("Body Face".into());
            let (mk, font) = crate::layout::mark_look(&p, p.list_text.as_deref().unwrap());
            (mk.to_string(), font)
        };
        let body = Some("Body Face".to_string());
        assert_eq!(marks('\u{f0b7}', "Symbol"), ("•".into(), body.clone()));
        assert_eq!(marks('\u{f0fc}', "Wingdings"), ("✓".into(), body));
        // A character of its own keeps the face the level names
        assert_eq!(marks('※', "Mark Face"), ("※".into(), Some("Mark Face".into())));
    }

    #[test]
    fn marker_and_number_shape_change_with_the_level() {
        let mut p = Paragraph { list: ListKind::Bullet, ..Default::default() };
        assert_eq!(p.marker(0).as_deref(), Some("・"));
        p.indent = 1;
        assert_eq!(p.marker(0).as_deref(), Some("○"), "レベル2の印が変わらない");
        p.list = ListKind::Number;
        assert_eq!(p.marker(2).as_deref(), Some("(3) "), "レベル2の番号の形が違う");
    }

    /// **箇条書きの後の番号付きは1から。** 別のリストなので続けて数えない
    /// (2026-08-18、見本を実機で開いて「3.」から始まっているのを見つけた)。
    #[test]
    fn a_change_of_kind_restarts_the_numbering() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let mut d = Document::plain("あ\nい\n一つ目\n二つ目");
        for (i, kind) in [
            (0usize, ListKind::Bullet),
            (1, ListKind::Bullet),
            (2, ListKind::Number),
            (3, ListKind::Number),
        ] {
            if let Block::Para(p) = &mut d.blocks[i] {
                p.list = kind;
            }
        }
        let s = layout(&d, &m, &Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0});
        let texts: Vec<String> = s.lines.iter().map(|l| l.text()).collect();
        assert!(texts[2].starts_with("1."), "番号が1から始まらない: {:?}", texts);
        assert!(texts[3].starts_with("2."), "2番目が違う: {:?}", texts);
    }

    /// **項目は印を左に出し、本文を 2 字ぶら下げる**(Word の日本語の既定
    /// `w:ind w:left="420" w:hanging="420"`。2026-09-11 発注者「項目には字下げが必要」)。
    /// 折り返した行も本文の位置に揃う。印が 2 字より短くても本文は 2 字の所から
    #[test]
    fn list_items_hang_two_characters_below_the_marker() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let mut d = Document::plain("あ\nいろはにほへとちりぬるをわかよたれそつねならむ\n普通\n");
        for (i, b) in d.blocks.iter_mut().enumerate() {
            if let Block::Para(p) = b { if i != 2 { p.list = ListKind::Number; } }
        }
        let s = layout(&d, &m, &Frame { measure_mm: 40.0, line_height_mm: 6.0, y0_mm: 20.0});
        let l0 = &s.lines[0];
        let em2 = l0.cells[0].size_pt * 25.4 / 72.0 * 2.0;
        assert!(l0.cells[0].x_mm.abs() < 0.01, "印は左の余白から: {:?}", l0.text());
        let main_text = l0.cells.iter().find(|c| c.ch == 'あ').unwrap();
        assert!((main_text.x_mm - em2).abs() < 0.05, "本文は 2 字の所から: {} vs {em2}", main_text.x_mm);
        // 2 つ目の項目は折り返す。2 行目の頭も本文の位置
        let l1 = &s.lines[1];
        assert!(l1.text().starts_with("2."), "2 番目の番号: {:?}", l1.text());
        let l2 = &s.lines[2];
        assert!(!l2.text().starts_with('3'), "折り返しの行に番号は付かない: {:?}", l2.text());
        assert!((l2.cells[0].x_mm - em2).abs() < 0.05, "折り返しも 2 字の所から: {}", l2.cells[0].x_mm);
        // 普通の段落は左の余白から
        let l3 = s.lines.iter().find(|l| l.text().starts_with("普通")).unwrap();
        assert!(l3.cells[0].x_mm.abs() < 0.01, "普通の段落は余白から: {}", l3.cells[0].x_mm);
        // 行は印のセルの数を知っている。キャレットは印を飛ばして本文に立つ
        // 「1. 」の 3 セルと、本文を 2 字の所まで送るタブの 1 セル
        // (`w:suff` の既定。ECMA-376 17.9.28)
        assert_eq!(l0.head, 4, "「1. 」の 3 セルとタブ: {:?}", l0.text());
        assert!((l0.x_at(0) - em2).abs() < 0.05, "項目の頭のキャレットは本文の位置: {}", l0.x_at(0));
        assert_eq!(l2.head, 0, "折り返しの行に印は無い");
        // 空の項目: 印だけの行。本文は無いので byte_end は行頭、キャレットは印の右
        let l4 = s.lines.last().unwrap();
        assert_eq!(l4.head, l4.cells.len(), "空の項目は印のセルだけ: {:?}", l4.text());
        assert_eq!(l4.byte_end(), l4.byte0, "空の項目に本文のバイトは無い");
        assert!((l4.x_at(0) - em2).abs() < 0.05, "空の項目のキャレットも本文の位置: {}", l4.x_at(0));
    }

    /// **行の箱の中で、字は底に寄る**(OOXML §17.3.1.33 の `atLeast` の決め。
    /// Word の PDF で測ると、箱が高い見出しほどベースラインが下がる。2026-09-08)。
    /// `y_mm`(箱の物差し)は変えず、描くときの下がり `dip_mm` に出る
    #[test]
    fn text_sits_at_the_bottom_of_a_tall_line_box() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let mut d = Document::plain("見出し\n本文の行\n行間の広い段落");
        if let Block::Para(p) = &mut d.blocks[0] { p.style = ParaStyle::Heading(1); }
        if let Block::Para(p) = &mut d.blocks[2] { p.line_spacing = 1.5; }
        let s = layout(&d, &m, &Frame { measure_mm: 100.0, line_height_mm: 6.4, y0_mm: 20.0});
        let dip: Vec<f32> = s.lines.iter().map(|l| l.dip_mm).collect();
        assert!(dip[1] > 0.0, "本文の行も箱の底に寄る(11pt で約 1.3mm): {dip:?}");
        assert!(dip[0] > dip[1] + 1.5, "見出し(箱 1.5 倍)は本文より下がる: {dip:?}");
        // 倍率の余りは下に置く — 単段の本文と同じ所に字が来る
        assert!((dip[2] - dip[1]).abs() < 0.3, "行間 1.5 の字が下がった: {dip:?}");
    }

    /// **半角の送りの代替**(2026-09-09 発注者「Mac 用の IPA フォントの代替を作って」)。
    /// ＭＳ 明朝の字送りの合う書体が無い機械では、半角を 0.5em で測る。
    /// 名前の印は描く側で外せる
    #[test]
    fn half_width_advances_can_be_replaced_for_ms_fonts() {
        let data = test_font();
        let mut m = Metrics::new(&data).unwrap();
        let old_one = m.advance_mm(' ', 10.0);
        m.set_half_width(Some(0.5));
        assert!((m.advance_mm(' ', 10.0) - 5.0 * 25.4 / 72.0).abs() < 0.001, "半角の空白が 0.5em でない");
        assert!((m.advance_mm('A', 10.0) - 5.0 * 25.4 / 72.0).abs() < 0.001);
        assert_eq!(m.advance_mm('あ', 10.0), Metrics::new(&data).unwrap().advance_mm('あ', 10.0), "全角まで変わった");
        m.set_half_width(None);
        assert_eq!(m.advance_mm(' ', 10.0), old_one);
        // run の書体は名前の印で差し替える
        let na = crate::font::half_width_name("Hiragino Mincho ProN", 0.5);
        let others = vec![(na.clone(), data.clone())];
        let m2 = Metrics::with_fonts(&data, &others).unwrap();
        assert!((m2.advance_for(Some(&na), '1', 12.0) - 6.0 * 25.4 / 72.0).abs() < 0.001, "印の付いた書体で半角が 0.5em でない");
        assert_eq!(crate::font::split_half_width(&na), ("Hiragino Mincho ProN", Some(0.5)));
        assert_eq!(crate::font::split_half_width("Hiragino Sans"), ("Hiragino Sans", None));
        // ＭＳ 明朝は、字送りの合う書体が無い機械でだけ代替が出る。Ｐ明朝は出ない
        let comes_out = crate::font::half_width_em("ＭＳ 明朝").is_some();
        // (IPAex明朝 is proportional, so it is not a face of the same advances: only IPA明朝 and Ume)
        let present = crate::font::substitute("ＭＳ 明朝").is_some_and(|f| {
            let n = f.name.to_lowercase();
            (n.contains("ipa") && !n.contains("ipaex")) || f.name.contains("梅") || n.contains("ume")
        });
        assert_eq!(comes_out, !present, "字送りの合う書体の有無と代替の出方が合わない");
        assert!(crate::font::half_width_em("ＭＳ Ｐ明朝").is_none());
        assert!(crate::font::half_width_em("游明朝").is_none());
    }

    /// **右のインデントは行長を縮める**(docx の `w:ind w:right`。2026-09-09)
    #[test]
    fn a_right_indent_shortens_the_line() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let frame = Frame { measure_mm: 60.0, line_height_mm: 6.0, y0_mm: 20.0};
        let mut d = Document::plain("あいうえおかきくけこさしすせそたちつてとなにぬねの");
        let n0 = layout(&d, &m, &frame).lines.len();
        if let Block::Para(p) = &mut d.blocks[0] { p.right_twips = 1440; } // 25.4mm
        let n1 = layout(&d, &m, &frame).lines.len();
        assert!(n1 > n0, "右のインデントで行が増えない: {n0} → {n1}");
    }

    /// **ヘッダーが本文を押し下げる**(2026-09-09、Word の PDF で測った)。
    /// 本文の頭は「上の余白」と「ヘッダーの距離 + ヘッダーの高さ」の高い方
    #[test]
    fn a_header_pushes_the_body_down_when_the_margin_is_short() {
        let mut pg = PageSetup { top_mm: 12.0, header_mm: 15.0, ..Default::default() };
        let mut hf = HeadFoot::default();
        assert_eq!(hf_push_mm(&hf, &pg, None, None, 10.5, false, &|_| HfStyle::default()), 12.0, "ヘッダーが無いのに押した");
        hf.paragraphs.push(Paragraph::default());
        let pressed = hf_push_mm(&hf, &pg, None, None, 10.5, false, &|_| HfStyle::default());
        let height_of = 10.5 * 1.292 * 25.4 / 72.0;
        assert!((pressed - (15.0 + height_of)).abs() < 0.05, "距離 + 高さになっていない: {pressed}");
        // 余白のほうが広ければ余白のまま
        pg.top_mm = 35.0;
        assert_eq!(hf_push_mm(&hf, &pg, None, None, 10.5, false, &|_| HfStyle::default()), 35.0);
    }

    /// **A footer paragraph is as tall as its spacing and its line**
    /// (`w:spacing`, ECMA-376 17.3.1.33), with what its style says. The
    /// footer of the business plan e22e6b47 is one `Footer` paragraph at
    /// 9pt that takes 8pt before from `Normal`; counting the line alone let
    /// the body run 3.8pt into it (2026-09-23).
    #[test]
    fn a_footer_paragraph_counts_its_spacing_and_line_spacing() {
        let pg = PageSetup { bottom_mm: 36.0 * PT_TO_MM, footer_mm: 21.6 * PT_TO_MM, ..Default::default() };
        let mut hf = HeadFoot::default();
        hf.paragraphs.push(Paragraph {
            runs: vec![Run { text: "BUSINESS PLAN".into(), size_pt: None, font: None, fmt: Default::default() }],
            style_id: Some("Footer".into()),
            ..Default::default()
        });
        let sty = |_: Option<&str>| HfStyle {
            size_pt: Some(9.0),
            para: StyleParaLook { space_before_pt: Some(8.0), space_after_pt: Some(0.0), line_spacing: Some(1.0), ..Default::default() },
            ..Default::default()
        };
        let bottom_y = hf_push_mm(&hf, &pg, Some("x"), Some("x"), 10.0, true, &sty) / PT_TO_MM;
        // 21.6 + 8 + 9 × the face's line height; the face here is the
        // engine's fallback, so compare with the same number
        let row_text = 9.0 * crate::font::line_em(Some("x")).unwrap_or(1.22);
        assert!((bottom_y - (21.6 + 8.0 + row_text)).abs() < 0.05, "前の空きを数えていない: {bottom_y}pt");
        // Without the style the paragraph is the line alone, and the margin wins
        let pushed_bare = hf_push_mm(&hf, &pg, Some("x"), Some("x"), 10.0, true, &|_| HfStyle { size_pt: Some(9.0), ..Default::default() }) / PT_TO_MM;
        assert!((pushed_bare - 36.0).abs() < 0.05, "スタイルが無いのに押した: {pushed_bare}pt");
    }

    /// **An odt's header is as tall as LibreOffice 25.2 makes it** (measured): the space before
    /// and the line of every paragraph, the space after of every paragraph but the last, the
    /// lines but the last scaled by the proportional spacing and the last one natural (below
    /// 100% every line is scaled). One 9pt paragraph with 6pt after at 108% is 10.5pt, two are
    /// 27.8pt, two at 150% with 6pt before and after 44.3pt
    #[test]
    fn the_header_of_an_odt_is_as_tall_as_libreoffice_makes_it() {
        let pg = PageSetup { top_mm: 20.0, header_mm: 20.0, bottom_mm: 20.0, footer_mm: 20.0, ..Default::default() };
        let hf_of = |n: usize, before: f32, after: f32, ls: f32| {
            let mut hf = HeadFoot::default();
            for _ in 0..n {
                hf.paragraphs.push(Paragraph {
                    runs: vec![Run { text: "x".into(), size_pt: Some(9.0), font: Some("DejaVu Sans".into()), fmt: Default::default() }],
                    space_before_pt: before,
                    before_explicit: true,
                    space_after_pt: after,
                    after_explicit: true,
                    line_spacing: ls,
                    ..Default::default()
                });
            }
            hf
        };
        let sty = |_: Option<&str>| HfStyle { odf: true, ..Default::default() };
        let em = crate::font::line_em(Some("DejaVu Sans")).unwrap_or(1.164);
        let nat = 9.0 * em;
        let h = |hf: &HeadFoot| (hf_push_mm(hf, &pg, None, None, 12.0, false, &sty) - 20.0) / PT_TO_MM;
        assert!((h(&hf_of(1, 0.0, 6.0, 1.08)) - nat).abs() < 0.05);
        assert!((h(&hf_of(2, 0.0, 6.0, 1.08)) - (nat * 1.08 + 6.0 + nat)).abs() < 0.05);
        assert!((h(&hf_of(1, 6.0, 6.0, 1.08)) - (6.0 + nat)).abs() < 0.05);
        assert!((h(&hf_of(2, 6.0, 6.0, 1.5)) - (6.0 + nat * 1.5 + 6.0 + 6.0 + nat)).abs() < 0.05);
        assert!((h(&hf_of(2, 0.0, 0.0, 0.8)) - 2.0 * nat * 0.8).abs() < 0.05);
    }

    /// **A header that holds nothing takes no room, and neither does a
    /// header that is not there.** This is this engine's rule, and it
    /// differs from Word on purpose (decided 2026-09-23).
    ///
    /// Word starts the body lower than the top margin in some documents
    /// that have no header part at all: the business plan e22e6b47 by
    /// 47.4pt below the header distance, the cover letters e93a3c0c and
    /// 1907b7c8 by 45.3pt and 24.0pt. It does not do so in others
    /// (c7ca83d5, 65dc06b1, and every one of 16 templates whose top margin
    /// is not larger than the header distance), and no setting in the files
    /// tells the two groups apart. The engine starts the body at the top
    /// margin whenever there is no header to make room for; the measurements
    /// are in docs/design/word-templates.ja.adoc.
    #[test]
    fn an_empty_header_takes_no_room() {
        let pg = PageSetup { top_mm: 12.0, header_mm: 18.0, ..Default::default() };
        let empty_hf = HeadFoot::default();
        assert_eq!(hf_push_mm(&empty_hf, &pg, None, None, 10.5, false, &|_| HfStyle::default()), 12.0,
            "何も持たないヘッダーが本文を押した");
        assert_eq!(hf_push_mm(&empty_hf, &pg, None, None, 10.5, true, &|_| HfStyle::default()), pg.bottom_mm,
            "何も持たないフッターが本文を押した");
    }

    /// **段落自身の `w:ind` はスタイルの字下げに負けない**(2026-09-09)。
    /// `w:ind w:leftChars="0"` の箇条書きが List Paragraph の 4 字下げを受けていた
    #[test]
    fn a_paragraphs_own_indent_beats_the_style() {
        let mut d = Document::plain("甲\n乙");
        d.styles.push(StyleInfo {
            id: "a3".into(), name: "List Paragraph".into(), kind: "paragraph".into(),
            para: StyleParaLook { indent: Some(2), ..Default::default() },
            ..Default::default()
        });
        for (i, b) in d.blocks.iter_mut().enumerate() {
            if let Block::Para(p) = b {
                p.style_id = Some("a3".into());
                p.indent_explicit = i == 0;
            }
        }
        let t = crate::theme::default_theme();
        let c = crate::theme::compose(&d, &t);
        let ps: Vec<&Paragraph> = c.paragraphs().collect();
        assert_eq!(ps[0].indent, 0, "自分で 0 と言った段落にスタイルの字下げが付いた");
        assert_eq!(ps[1].indent, 2, "言っていない段落はスタイルの字下げ");
    }

    /// **A style's `auto` colour stops the document's default colour**
    /// (ECMA-376 17.3.2.6). Word's engagement card has a white
    /// `w:docDefaults` colour and a Normal style that says `auto`; its Title,
    /// based on Normal, prints black (2026-10-16). A style that states
    /// nothing still takes the default
    #[test]
    fn a_styles_auto_colour_stops_the_documents_default() {
        let mut d = Document::plain("題\n本文");
        d.color = Some("FFFFFF".into());
        d.styles.push(StyleInfo {
            id: "a2".into(), name: "Normal".into(), kind: "paragraph".into(),
            look: StyleLook { color_auto: true, ..Default::default() },
            ..Default::default()
        });
        d.styles.push(StyleInfo {
            id: "ad".into(), name: "Title".into(), kind: "paragraph".into(),
            based_on: Some("a2".into()),
            look: StyleLook { size_pt: Some(28.0), ..Default::default() },
            ..Default::default()
        });
        d.styles.push(StyleInfo {
            id: "x".into(), name: "Plain".into(), kind: "paragraph".into(),
            ..Default::default()
        });
        for (i, b) in d.blocks.iter_mut().enumerate() {
            if let Block::Para(p) = b {
                p.style_id = Some(if i == 0 { "ad" } else { "x" }.into());
            }
        }
        let c = crate::theme::compose(&d, &crate::theme::default_theme());
        let ps: Vec<&Paragraph> = c.paragraphs().collect();
        assert_eq!(ps[0].runs[0].fmt.color, None, "the Title took the document's white");
        assert_eq!(ps[1].runs[0].fmt.color.as_deref(), Some("FFFFFF"), "a style without a colour lost the default");
    }

    /// **`w:numId w:val="0"` takes the style's numbering away** (ECMA-376
    /// 17.9.19), and with it the indent the numbering level brings. The
    /// style's own `w:ind` still counts (numbering sits below the paragraph
    /// styles, 17.7.2). The balance sheet of the business plan e22e6b47 has
    /// "Cash" in a `TipTextBullet` paragraph that writes numId 0, and Word
    /// draws it without the bullet and without the hanging indent
    /// (2026-09-23).
    #[test]
    fn a_paragraph_that_removes_numbering_takes_neither_mark_nor_its_indent() {
        let mut d = Document::plain("bullet\nno bullet");
        d.styles.push(StyleInfo {
            id: "TipTextBullet".into(), name: "Tip Text Bullet".into(), kind: "paragraph".into(),
            para: StyleParaLook {
                list: Some(ListKind::Bullet),
                list_text: Some("\u{2022}".into()),
                list_left_twips: Some(360),
                list_first_twips: Some(-360),
                list_indent: Some(1),
                right_twips: Some(576),
                ..Default::default()
            },
            ..Default::default()
        });
        for (i, b) in d.blocks.iter_mut().enumerate() {
            if let Block::Para(p) = b {
                p.style_id = Some("TipTextBullet".into());
                p.list_off = i == 1;
            }
        }
        let c = crate::theme::compose(&d, &crate::theme::default_theme());
        let ps: Vec<&Paragraph> = c.paragraphs().collect();
        assert_eq!(ps[0].list, ListKind::Bullet, "スタイルの行頭文字が付かない");
        assert_eq!((ps[0].left_twips, ps[0].first_line_twips), (360, -360), "番号の段の字下げが付かない");
        assert_eq!(ps[1].list, ListKind::None, "numId 0 の段落に行頭文字が付いた");
        assert_eq!((ps[1].left_twips, ps[1].first_line_twips), (0, 0), "numId 0 の段落に番号の段の字下げが付いた");
        assert_eq!(ps[1].right_twips, 576, "スタイル自身の w:ind まで消えた");
    }

    /// **A page break at the top of a page adds no page.** The paragraph
    /// that ends a section holds the `w:br w:type="page"` itself; the reader
    /// hands the break to the next paragraph, and the section break had
    /// started that page already (2026-10-17)
    #[test]
    fn a_page_break_right_after_a_section_break_adds_no_blank_page() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let mut d = Document::plain("front\n\nchapter\nmore");
        let pg = PageSetup::default();
        if let Block::Para(p) = &mut d.blocks[1] {
            p.sect = Some(SectionBreak { raw: String::new(), page: pg, continuous: false, hf: Default::default() });
        }
        if let Block::Para(p) = &mut d.blocks[2] {
            p.page_break_before = true;
        }
        let s = layout(&d, &m, &Frame { measure_mm: pg.measure_mm(), line_height_mm: 6.4, y0_mm: 0.0 });
        assert_eq!(s.breaks.len(), 1, "one page break makes one new page: {:?}", s.breaks);
    }

    /// **A right tab with a leader whose stop lies past the right margin
    /// puts the page number at the margin, on the same line.** The `TOC 2`
    /// style of Word's non-fiction template has its stop at 9350 twips on a
    /// 9026 twip line. The leader ended exactly at the margin, the page
    /// number rounded over it by a hair and went to a line of its own, for
    /// four of the five entries (2026-10-17).
    #[test]
    fn a_leader_to_a_tab_past_the_margin_keeps_the_page_number_on_the_line() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let mut p = Paragraph::default();
        for t in ["第 2 章:章タイトルをここに挿入", "\t", "5"] {
            p.runs.push(Run { text: t.into(), size_pt: Some(12.0), font: None, fmt: Default::default() });
        }
        p.left_twips = 720;
        p.first_line_twips = 720;
        p.tab_stops = vec![TabStop { twips: 9350, kind: TabKind::Right, leader: Some('.') }];
        let mut d = Document::default();
        d.push_para(p);
        let measure = (11906.0 - 2.0 * 1440.0) * 25.4 / 1440.0;
        for w in [measure, measure - 0.003, measure + 0.007, 150.0, 140.3] {
            let s = layout(&d, &m, &Frame { measure_mm: w, line_height_mm: 6.4, y0_mm: 0.0 });
            assert_eq!(s.lines.len(), 1, "the page number left the line at {w}mm: {:?}",
                       s.lines.iter().map(|l| l.text()).collect::<Vec<_>>());
        }
    }

    /// **The document's default indents are the lowest layer** (ECMA-376
    /// 17.7.2): they reach a paragraph that no style and no numbering level
    /// gives an indent, and a style that states 0 stops them. Word's
    /// non-fiction template has `w:firstLine="720"` in `w:pPrDefault`, and
    /// `Title` states `w:firstLine="0"` (2026-10-17)
    #[test]
    fn the_document_default_indent_is_the_lowest_layer() {
        let mut d = Document::plain("body\ntitle\nbullet");
        d.ind_default = StyleParaLook { first_line_twips: Some(720), ..Default::default() };
        d.styles.push(StyleInfo { id: "N".into(), kind: "paragraph".into(), default: true, ..Default::default() });
        d.styles.push(StyleInfo {
            id: "T".into(), kind: "paragraph".into(),
            para: StyleParaLook { first_line_twips: Some(0), ..Default::default() },
            ..Default::default()
        });
        d.styles.push(StyleInfo {
            id: "B".into(), kind: "paragraph".into(),
            para: StyleParaLook {
                list: Some(ListKind::Bullet), list_left_twips: Some(360), list_first_twips: Some(-360),
                ..Default::default()
            },
            ..Default::default()
        });
        let ids = [None, Some("T"), Some("B")];
        for (b, id) in d.blocks.iter_mut().zip(ids) {
            if let Block::Para(p) = b {
                p.style_id = id.map(|s| s.to_string());
            }
        }
        let c = crate::theme::compose(&d, &crate::theme::default_theme());
        let ps: Vec<&Paragraph> = c.paragraphs().collect();
        assert_eq!(ps[0].first_line_twips, 720, "the default indent does not reach an unstyled paragraph");
        assert_eq!(ps[1].first_line_twips, 0, "a style's own 0 did not stop the default");
        assert_eq!(ps[2].first_line_twips, -360, "the default beat the numbering level");
    }

    /// **A table style's band centres the cells that state no `w:vAlign`**
    /// (ECMA-376 17.7.6, 17.4.84). The `FinancialTable` style of the business
    /// plan e22e6b47 does this for its header row; a cell that states its
    /// own alignment keeps it (2026-09-23).
    #[test]
    fn a_table_style_band_gives_its_vertical_alignment_to_cells_that_state_none() {
        let cell = |explicit: bool| Cellbox {
            paragraphs: vec![Paragraph {
                runs: vec![Run { text: "a".into(), size_pt: None, font: None, fmt: Default::default() }],
                ..Default::default()
            }],
            valign_explicit: explicit,
            ..Default::default()
        };
        let mut d = Document::plain("");
        d.blocks = vec![Block::Table(Table {
            rows: vec![vec![cell(false), cell(true)], vec![cell(false), cell(false)]],
            style: Some("Fin".into()),
            look: TblLook { first_row: true, ..Default::default() },
            ..Default::default()
        })];
        d.styles.push(StyleInfo {
            id: "Fin".into(), name: "Financial Table".into(), kind: "table".into(),
            table: TableStyleLook {
                first_row: TableCond { v_align: Some(book::VAlign::Middle), ..Default::default() },
                ..Default::default()
            },
            ..Default::default()
        });
        let c = crate::theme::compose(&d, &crate::theme::default_theme());
        let t = c.tables().next().expect("表が無い");
        assert_eq!(t.rows[0][0].valign, book::VAlign::Middle, "見出しの行が中央に揃わない");
        assert_eq!(t.rows[0][1].valign, book::VAlign::Top, "自分で上と言ったセルまで中央にした");
        assert_eq!(t.rows[1][0].valign, book::VAlign::Top, "見出しでない行まで中央にした");
    }

    /// **A slash breaks the way Unicode says, not the way Word does**
    /// (UAX #14; decided 2026-09-23). A line may break after "/", never
    /// before it (LB13), and not between digits (LB25). Word keeps the
    /// business plan's "licenses/permits" whole; this engine breaks it after
    /// the slash when the line is full.
    /// A run with `w:kern` closes up a pair the face kerns, by the face's
    /// kerning; without it, or under its size, the pair keeps its advances
    #[test]
    fn kerning_closes_up_a_pair_the_face_kerns() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let face = ttf_parser::Face::parse(&data, 0).unwrap();
        let Some(pair) = ["AV", "To", "Te", "Wa", "Yo", "とを", "った", "、「"].into_iter().find(|p| {
            let c: Vec<char> = p.chars().collect();
            crate::font::kern_em(&face, c[0], c[1]) != 0.0
        }) else {
            return; // this machine's face kerns none of them
        };
        let c: Vec<char> = pair.chars().collect();
        let width = |kern: Option<f32>| -> (f32, usize) {
            let mut p = Paragraph::default();
            p.runs.push(Run { text: pair.into(), size_pt: Some(12.0), font: None,
                              fmt: CharFormat { kern, ..Default::default() } });
            let (toks, kerns) = tokenize(&p, &m, &mut NoteCount::default(), 10.0, 0.0);
            let w = toks.iter().map(|t| match t {
                Tok::Word(cs, ..) => cs.iter().map(|(_, w, _)| *w).sum(),
                Tok::One(_, w, ..) | Tok::Space(_, w, ..) => *w,
            }).sum();
            (w, kerns.len())
        };
        let want = crate::font::kern_em(&face, c[0], c[1]) * 12.0 * 25.4 / 72.0;
        let (plain, n0) = width(None);
        let (kerned, n1) = width(Some(1.0));
        assert_eq!((n0, n1), (0, 1), "{pair}");
        assert!((kerned - plain - want).abs() < 1e-4, "{pair}: {plain} → {kerned}, kern {want}");
        let (big_only, n2) = width(Some(14.0));
        assert!(n2 == 0 && (big_only - plain).abs() < 1e-6, "kerned under its size");
    }

    /// The space between East Asian text and Latin letters is a quarter of the size
    /// of the character on its left for docx, a fifth for ODF (LibreOffice), and
    /// the ODF one is not counted where a line ends
    #[test]
    fn the_space_between_japanese_and_latin_text_follows_the_source() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let mut p = Paragraph::default();
        p.runs.push(Run { text: "日本語ABC".into(), size_pt: Some(20.0), font: None, fmt: Default::default() });
        let gap = |odf: bool| -> f32 {
            let (_, kerns, gaps) = tokenize_odf(&p, &m, &mut NoteCount::default(), 10.0, 0.0, odf);
            assert_eq!(gaps.len(), usize::from(odf));
            kerns.values().sum::<f32>()
        };
        assert!((gap(false) - 20.0 * 0.25 * 25.4 / 72.0).abs() < 1e-4);
        assert!((gap(true) - 20.0 * 0.2 * 25.4 / 72.0).abs() < 1e-4);
        // none for an ASCII sign or a bracket
        p.runs[0].text = "日本語(ABC".into();
        let (_, kerns, _) = tokenize_odf(&p, &m, &mut NoteCount::default(), 10.0, 0.0, true);
        assert!(kerns.is_empty());
    }

    #[test]
    fn a_slash_lets_the_line_break_after_it_as_unicode_says() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let words = |t: &str| -> Vec<String> {
            let mut p = Paragraph::default();
            p.runs.push(Run { text: t.into(), size_pt: Some(10.0), font: None, fmt: Default::default() });
            tokenize(&p, &m, &mut NoteCount::default(), 10.0, 0.0).0
                .iter()
                .map(|t| match t {
                    Tok::Word(cs, ..) => cs.iter().map(|(c, ..)| *c).collect(),
                    Tok::One(c, ..) | Tok::Space(c, ..) => c.to_string(),
                })
                .collect()
        };
        assert_eq!(words("licenses/permits"), vec!["licenses/", "permits"], "斜線の後で切れる所が無い");
        assert_eq!(words("1/2"), vec!["1/2"], "数の間の斜線で切れる");
        assert_eq!(words("2026/09/23"), vec!["2026/09/23"], "日付の斜線で切れる");
        assert_eq!(words("http://a"), vec!["http://", "a"], "続いた斜線の間で切れる");
    }

    /// **A cell that states "no fill" is not painted by the table style's
    /// bands** (`w:shd w:fill="auto"`, ECMA-376 17.4.33 and 17.7.2). The
    /// balance sheet of the business plan e22e6b47 keeps its gap column
    /// white this way (2026-09-23).
    #[test]
    fn a_cell_that_states_no_fill_stays_unpainted_by_the_bands() {
        let cell = |explicit: bool| Cellbox {
            paragraphs: vec![Paragraph::default()],
            shade_explicit: explicit,
            ..Default::default()
        };
        let mut d = Document::plain("");
        d.blocks = vec![Block::Table(Table {
            rows: vec![vec![cell(false), cell(true)], vec![cell(false), cell(true)]],
            style: Some("Fin".into()),
            look: TblLook { first_row: true, ..Default::default() },
            ..Default::default()
        })];
        d.styles.push(StyleInfo {
            id: "Fin".into(), name: "Financial Table".into(), kind: "table".into(),
            table: TableStyleLook {
                first_row: TableCond { shade: Some("000000".into()), ..Default::default() },
                band1_h: TableCond { shade: Some("D1D1D1".into()), ..Default::default() },
                ..Default::default()
            },
            ..Default::default()
        });
        let c = crate::theme::compose(&d, &crate::theme::default_theme());
        let t = c.tables().next().expect("表が無い");
        assert_eq!(t.rows[0][0].shade.as_deref(), Some("000000"), "見出しの行が塗られない");
        assert_eq!(t.rows[1][0].shade.as_deref(), Some("D1D1D1"), "帯が塗られない");
        assert_eq!(t.rows[0][1].shade, None, "塗らないと言ったセルを見出しの色で塗った");
        assert_eq!(t.rows[1][1].shade, None, "塗らないと言ったセルを帯の色で塗った");
    }

    /// **A bold italic run: the bold italic face, then the italic face,
    /// then the bold face** (decided 2026-09-23). The drawn italic
    /// letters keep more of the look than a slanted bold face; bold is then
    /// made by thickening the outline.
    #[test]
    fn a_bold_italic_run_looks_for_the_italic_face_before_the_bold_one() {
        let face_data = |bold: bool, italic: bool| crate::font::Family {
            name: "Fam".into(), ascii: "Fam".into(), path: Default::default(), index: 0,
            japanese: false, han: false, hangul: false, cyrillic: false, latin: true, vietnamese: false,
            regular: !bold && !italic, bold, italic, group: "Fam".into(),
            weight: if bold { 700 } else { 400 },
        };
        let (ordinary, is_bold, slanted, bold_slanted) = (face_data(false, false), face_data(true, false), face_data(false, true), face_data(true, true));
        let select = |all: Vec<&crate::font::Family>| {
            crate::font::choose_face(all, &ordinary, true, true).map(|f| (f.bold, f.italic))
        };
        assert_eq!(select(vec![&ordinary, &is_bold, &slanted, &bold_slanted]), Some((true, true)), "太字の斜体の顔を選ばない");
        assert_eq!(select(vec![&ordinary, &is_bold, &slanted]), Some((false, true)), "斜体の顔より太字の顔を先に選んだ");
        assert_eq!(select(vec![&ordinary, &is_bold]), Some((true, false)), "斜体が無いとき太字の顔を選ばない(Univers)");
        assert_eq!(select(vec![&ordinary]), None, "無い顔を選んだ");
        // One of the two alone is looked for as before
        assert_eq!(crate::font::choose_face(vec![&ordinary, &is_bold], &ordinary, false, true), None, "斜体だけの run が太字の顔を選んだ");
    }

    /// **Paragraphs added to a cell's text take the last paragraph's look**
    /// (2026-09-23), as Enter does in Word.
    #[test]
    fn paragraphs_added_to_a_cell_take_the_look_of_the_last_one() {
        let mut paras = vec![Paragraph {
            runs: vec![Run { text: "a".into(), size_pt: Some(14.0), font: Some("ＭＳ 明朝".into()), fmt: Default::default() }],
            left_twips: 100,
            ..Default::default()
        }];
        set_paras_text(&mut paras, "one\ntwo\nthree");
        assert_eq!(paras.len(), 3);
        for p in &paras {
            assert_eq!(p.left_twips, 100, "増えた段落が字下げを失った");
            assert_eq!(p.runs[0].size_pt, Some(14.0), "増えた段落が字の大きさを失った");
            assert_eq!(p.runs[0].font.as_deref(), Some("ＭＳ 明朝"), "増えた段落が書体を失った");
        }
        assert_eq!(paras[2].runs[0].text, "three");
    }

    /// **The character grid** (`w:docGrid w:type="linesAndChars"`). Every
    /// character, a half-width one too, takes its natural width plus the
    /// space of `w:charSpace`, whatever the size (Word 16.0.20527 gave 8.0pt
    /// for a 6pt letter and 14.0pt for a 12pt one at 8192, 2026-11-04). A
    /// negative top margin is kept as its absolute value and the header does
    /// not push it
    #[test]
    fn full_width_characters_sit_on_the_character_grid() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let mut p = Paragraph::default();
        // The grid alone: no automatic space between "あ" and "a"
        p.auto_space_de = Some(false);
        p.runs.push(Run { text: "あa".into(), size_pt: Some(10.0), font: None, fmt: Default::default() });
        let blank = 0.5 * 25.4 / 72.0;
        let natural_h = |t: &str, pt: f32| -> f32 {
            let mut q = Paragraph::default();
            q.runs.push(Run { text: t.into(), size_pt: Some(pt), font: None, fmt: Default::default() });
            match &tokenize(&q, &m, &mut NoteCount::default(), 10.0, 0.0).0[0] {
                Tok::One(_, w, ..) | Tok::Space(_, w, ..) => *w,
                Tok::Word(cs, ..) => cs.iter().map(|(_, w, _)| *w).sum(),
            }
        };
        let toks = tokenize(&p, &m, &mut NoteCount::default(), 10.0, blank).0;
        let w: Vec<f32> = toks.iter().map(|t| match t {
            Tok::One(_, w, ..) | Tok::Space(_, w, ..) => *w,
            Tok::Word(cs, ..) => cs.iter().map(|(_, w, _)| *w).sum(),
        }).collect();
        assert!((w[0] - (natural_h("あ", 10.0) + blank)).abs() < 0.001, "全角に空きが足されていない: {w:?}");
        assert!((w[1] - (natural_h("a", 10.0) + blank)).abs() < 0.001, "half-width letter takes the grid space too: {w:?}");
        // 大きい字も足す空きは同じ(升の倍数には切り上げない)
        let mut big = Paragraph::default();
        big.runs.push(Run { text: "訴".into(), size_pt: Some(18.0), font: None, fmt: Default::default() });
        let toks = tokenize(&big, &m, &mut NoteCount::default(), 10.0, blank).0;
        if let Tok::One(_, w0, ..) = &toks[0] {
            assert!((w0 - (natural_h("訴", 18.0) + blank)).abs() < 0.001, "18pt の字の送りが自然の幅 + 空きでない: {w0}");
        }
        // 負の空きは詰まる
        let toks = tokenize(&p, &m, &mut NoteCount::default(), 10.0, -blank).0;
        if let Tok::One(_, w0, ..) = &toks[0] { assert!(*w0 < natural_h("あ", 10.0), "負の charSpace で詰まらない"); }
        // 合わせない段落はそのまま
        p.no_grid = Some(true);
        let toks = tokenize(&p, &m, &mut NoteCount::default(), 10.0, blank).0;
        if let Tok::One(_, w0, ..) = &toks[0] { assert!((w0 - natural_h("あ", 10.0)).abs() < 0.001, "snapToGrid=0 なのに空きが付いた"); }
        // 負の余白は固定: ヘッダーがあっても押さない
        let pg = PageSetup { top_mm: 20.0, top_fixed: true, header_mm: 15.0, ..Default::default() };
        let mut hf = HeadFoot::default();
        hf.paragraphs.push(Paragraph::default());
        assert_eq!(hf_push_mm(&hf, &pg, None, None, 10.5, false, &|_| HfStyle::default()), 20.0, "固定の余白を押した");
    }

    /// **句読点の詰め**(Word の compressPunctuation。2026-09-09)。行長を少し
    /// 超える字は、約物の空きを詰めて行に留める。詰めても入らなければ折る。
    /// 詰めた分だけ後ろの字が左へ寄り、開く括弧は自分が左へ寄る
    #[test]
    fn punctuation_is_compressed_to_keep_a_character_on_the_line() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let mut p = Paragraph::default();
        p.runs.push(Run { text: "あ、い（う）えお".into(), size_pt: Some(10.0), font: None, fmt: Default::default() });
        let w = m.advance_for(None, 'あ', 10.0);
        // 8字ぶんより少し短い行長。詰め無しでは7字で折れる
        let measure = w * 8.0 - w * 0.5;
        let none_of = break_para(&p, &m, measure, None, false, &mut NoteCount::default(), 10.0, false, 0.0, false, &KinsokuRules::default());
        assert_eq!(none_of.len(), 2, "詰め無しで1行に入った: {:?}", none_of.iter().map(|l| l.len()).collect::<Vec<_>>());
        let on_the_way = break_para(&p, &m, measure, None, false, &mut NoteCount::default(), 10.0, true, 0.0, false, &KinsokuRules::default());
        assert_eq!(on_the_way.len(), 1, "詰めれば入るのに折った: {:?}", on_the_way.iter().map(|l| l.len()).collect::<Vec<_>>());
        // 3つの約物で w/4 ずつ = 0.75w まで詰められる。足りない 0.5w を同じ割合で
        let mut cells = on_the_way.into_iter().next().unwrap();
        let sum = squeeze_line(&mut cells, measure, true);
        line_up(&mut cells, 0.0, 0.0);
        assert!((sum - measure).abs() < 0.01, "詰めた後の幅が行長と違う: {sum} / {measure}");
        // 「（」は自分が左へ寄る(x が前の字の右端より左)
        let i = cells.iter().position(|c| c.ch == '（').unwrap();
        assert!(cells[i].x_mm < cells[i - 1].x_mm + w - 0.01, "開く括弧が左へ寄っていない");
        // 詰めても入らない量なら折る
        let unseen = break_para(&p, &m, w * 8.0 - w * 1.0, None, false, &mut NoteCount::default(), 10.0, true, 0.0, false, &KinsokuRules::default());
        assert_eq!(unseen.len(), 2, "詰められる量を超えて1行に押し込んだ");
    }

    /// **行グリッド**(docx の `w:docGrid w:linePitch`、2026-09-09)。Word は行の
    /// 高さをグリッドの行送りの整数倍に切り上げる。`exact` の段落と
    /// `w:snapToGrid w:val="0"` の段落は合わせない
    #[test]
    fn lines_snap_up_to_the_document_grid() {
        let frame = Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0};
        let mut p = Paragraph::default();
        // 8pt なら書体の自然な高さは 18pt に届かない(既定の書体は 1.75 倍の行送り)
        p.runs.push(Run { text: "あ".into(), size_pt: Some(8.0), font: None, fmt: Default::default() });
        let pitch = 18.0; // 360 twip
        let single = 18.0 * 25.4 / 72.0;
        let none_of = lh_of(&p, &frame, 10.5, None, 0.0);
        assert!(none_of < single, "グリッド無しで 18pt を超えている: {none_of}");
        let present = lh_of(&p, &frame, 10.5, None, pitch);
        assert!((present - single).abs() < 0.01, "1行送り(18pt)に切り上がっていない: {present}");
        // 行送りを超える高さは2行分(書体の無い試験なので切り上げだけを見る)
        let two_of = grid_up(single + 0.1, pitch);
        assert!((two_of - single * 2.0).abs() < 0.01, "2行分に切り上がっていない: {two_of}");
        assert!((grid_up(single, pitch) - single).abs() < 0.01, "ちょうど1行が2行になった");
        // 合わせない段落はそのまま
        p.no_grid = Some(true);
        assert_eq!(lh_of(&p, &frame, 10.5, None, pitch), lh_of(&p, &frame, 10.5, None, 0.0));
        // exact はグリッドを見ない
        p.no_grid = Some(false);
        p.line_pt = Some((13.0, true));
        assert!((lh_of(&p, &frame, 10.5, None, pitch) - 13.0 * 25.4 / 72.0).abs() < 0.01);
        // atLeast は下限を当てるだけで、グリッドには合わせない(Word の PDF で確かめた。
        // 19.3pt のグリッドで「最小 20.6pt」の行は 20.6pt のまま)
        p.line_pt = Some((20.0, false));
        assert!((lh_of(&p, &frame, 10.5, None, pitch) - 20.0 * 25.4 / 72.0).abs() < 0.01);
        // atLeast で値が 0 なら、グリッドに合わせず自然な高さ(Word の PDF で確かめた)
        p.line_pt = Some((0.0, false));
        assert_eq!(lh_of(&p, &frame, 10.5, None, pitch), lh_of(&p, &frame, 10.5, None, 0.0), "atLeast 0 が升に合った");
    }

    /// **文書の頭の段落にも前の空きを置く**(2026-09-09、Word の PDF と
    /// 並べて見つけた)。Word は1頁目の頭でも見出しの前の空きを置きます。
    /// 前は1行目だけ空けていなかったので、操作手順書と議事録の見出しが
    /// Word より 9.9pt 上にありました
    #[test]
    fn the_first_paragraph_keeps_its_space_before() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let frame = Frame { measure_mm: 100.0, line_height_mm: 6.4, y0_mm: 20.0};
        let plain = layout(&Document::plain("本文"), &m, &frame);
        let mut d = Document::plain("見出し");
        if let Block::Para(p) = &mut d.blocks[0] {
            p.style = ParaStyle::Heading(1);
            p.space_before_pt = 9.9;
        }
        let head = layout(&d, &m, &frame);
        let sa = head.lines[0].y_mm - plain.lines[0].y_mm;
        assert!((sa - 9.9 * 25.4 / 72.0).abs() < 0.05, "頭の見出しの前の空きが違う: {sa}mm");
    }

    /// **docx の番号付きは、間に普通の段落を挟んでも続く。** 同じ `numId` の
    /// 段落は1つの箇条書きです(Word の約束。手順書の「1. 2. 3.」の間の説明文)。
    /// AsciiDoc の箇条書き(`list_id` なし)は今までどおり数え直します
    /// (2026-09-08、Word と並べて見つけた。1. 1. 1. と出ていた)
    #[test]
    fn a_docx_list_keeps_counting_across_a_plain_paragraph() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let mut d = Document::plain("一\n説明\n二\n三");
        for i in [0usize, 2, 3] {
            if let Block::Para(p) = &mut d.blocks[i] {
                p.list = ListKind::Number;
                p.list_id = Some(2);
            }
        }
        let s = layout(&d, &m, &Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0});
        let texts: Vec<String> = s.lines.iter().map(|l| l.text()).collect();
        assert!(texts[2].starts_with("2."), "段落を挟むと数え直した: {:?}", texts);
        assert!(texts[3].starts_with("3."), "{:?}", texts);

        // 別の numId なら別の箇条書き。1 から
        if let Block::Para(p) = &mut d.blocks[3] { p.list_id = Some(5); }
        let s = layout(&d, &m, &Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0});
        let texts: Vec<String> = s.lines.iter().map(|l| l.text()).collect();
        assert!(texts[3].starts_with("1."), "別の numId が続いた: {:?}", texts);

        // AsciiDoc(numId なし)は、段落を挟むと数え直す
        for i in [0usize, 2, 3] {
            if let Block::Para(p) = &mut d.blocks[i] { p.list_id = None; }
        }
        let s = layout(&d, &m, &Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0});
        let texts: Vec<String> = s.lines.iter().map(|l| l.text()).collect();
        assert!(texts[2].starts_with("1."), "AsciiDoc の数え直しが消えた: {:?}", texts);
    }

    #[test]
    fn deep_numbering_restarts_when_a_shallow_level_advances() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let mut d = Document::plain("一\n一の一\n一の二\n二\n二の一");
        for (i, ind) in [(0usize, 0u8), (1, 1), (2, 1), (3, 0), (4, 1)] {
            if let Block::Para(p) = &mut d.blocks[i] {
                p.list = ListKind::Number;
                p.indent = ind;
            }
        }
        let s = layout(&d, &m, &Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0});
        let texts: Vec<String> = s.lines.iter().map(|l| l.text()).collect();
        assert!(texts[1].starts_with("(1) "), "{:?}", texts[1]);
        assert!(texts[2].starts_with("(2) "), "{:?}", texts[2]);
        assert!(texts[3].starts_with("2. "), "{:?}", texts[3]);
        assert!(texts[4].starts_with("(1) "), "深い数えが振り出しに戻らない: {:?}", texts[4]);
    }

    /// A docx list is one `w:num`: its counters go on across a heading, a page break and
    /// other paragraphs (ECMA-376 17.9.3). A list without a `list_id` restarts after a heading.
    #[test]
    fn a_docx_list_keeps_counting_across_a_heading_and_a_page_break() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let frame = Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0 };
        let build = |id: Option<u32>| {
            let mut d = Document::plain("a\nb\nChapter\nbody\nc\nd");
            for (i, num) in [(0usize, true), (1, true), (4, true), (5, true)] {
                if let Block::Para(p) = &mut d.blocks[i] {
                    if num {
                        p.list = ListKind::Number;
                        p.list_id = id;
                    }
                }
            }
            if let Block::Para(p) = &mut d.blocks[2] {
                p.style = ParaStyle::Heading(1);
                p.page_break_before = true;
            }
            // A bullet list of another `w:num` between the two parts
            if let (Some(_), Block::Para(p)) = (id, &mut d.blocks[3]) {
                p.list = ListKind::Bullet;
                p.list_id = Some(6);
            }
            layout(&d, &m, &frame)
        };
        let texts = |s: &Sheet| s.lines.iter().map(|l| l.text()).collect::<Vec<_>>();
        let with_id = texts(&build(Some(5)));
        assert!(with_id[4].starts_with("3."), "{:?}", with_id);
        assert!(with_id[5].starts_with("4."), "{:?}", with_id);
        let without = texts(&build(None));
        assert!(without[4].starts_with("1."), "{:?}", without);
    }

    #[test]
    fn the_mark_does_not_rewrite_the_text() {
        // 編集中の文字位置とずれると、カーソルが合わなくなる
        let mut d = Document::plain("一つ目");
        if let Block::Para(p) = &mut d.blocks[0] { p.list = ListKind::Bullet }
        assert_eq!(d.body_text(), "一つ目", "本文に印が混ざった");
    }

    #[test]
    fn indenting_moves_text_right() {
        let plain = sheet(|_| {});
        let ind = sheet(|d| {
            for b in &mut d.blocks {
                if let Block::Para(p) = b { p.indent = 2 }
            }
        });
        assert!(ind.lines[0].cells[0].x_mm > plain.lines[0].cells[0].x_mm + 5.0,
                "インデントが効いていない");
    }

    #[test]
    fn line_spacing_separates_the_lines() {
        let plain = sheet(|_| {});
        let wide = sheet(|d| {
            for b in &mut d.blocks {
                if let Block::Para(p) = b { p.line_spacing = 2.0 }
            }
        });
        let gap = |s: &Sheet| s.lines[1].y_mm - s.lines[0].y_mm;
        assert!((gap(&wide) - gap(&plain) * 2.0).abs() < 0.1,
                "行間が倍になっていない: {} → {}", gap(&plain), gap(&wide));
    }

    #[test]
    fn indenting_shortens_the_line_length() {
        // 右端がはみ出さないこと
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let long = "あ".repeat(60);
        let mut d = Document::plain(&long);
        if let Block::Para(p) = &mut d.blocks[0] { p.indent = 3 }
        let s = layout(&d, &m, &Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0});
        for l in &s.lines {
            let right = l.cells.last().map(|c| c.x_mm + c.w_mm).unwrap_or(0.0);
            assert!(right <= 100.5, "行長を超えた: {right}mm");
        }
    }
}

#[cfg(test)]
mod vertical_tests {
    use super::*;

    #[test]
    fn folding_a_vertical_page_moves_the_anchors_with_their_lines() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let mut d = Document::plain("一行目の文。\n二行目。");
        d.vertical = true;
        let pg = PageSetup::default();
        let y0 = pg.top_mm + 4.0;
        let measure = pg.h_mm - pg.top_mm - pg.bottom_mm;
        let mut sheet = layout(&d, &m,
            &Frame { measure_mm: measure, line_height_mm: 6.0, y0_mm: y0});
        // one anchor in the first column, one in the second
        sheet.anchors_at.push(("a".into(), 0.0, y0));
        let second = sheet.lines[1].y_mm;
        sheet.anchors_at.push(("b".into(), 0.0, second));
        fold_vertical(&mut sheet, &pg, y0, 6.0);
        let right = pg.w_mm - pg.right_mm;
        // x is the right edge of the column, counted from the left margin
        assert!((sheet.anchors_at[0].1 - (right - pg.left_mm)).abs() < 0.01);
        assert!((sheet.anchors_at[1].1 - (right - sheet.vert_w[0] - pg.left_mm)).abs() < 0.01);
        // y is the top of the page's text area plus the line's base offset
        assert!((sheet.anchors_at[0].2 - (pg.top_mm + BASE_UP_MM)).abs() < 0.01);
    }

    /// A body line of the horizontal layout: `y` from the top of the body, `lh` its height.
    fn body_line(y: f32) -> Line {
        Line {
            cells: Vec::new().into(), y_mm: y, from_body: true, x0_mm: 0.0, para0: 0,
            keep_next: false, keep_lines: false, widow: true, byte0: 0, cell: None,
            dip_mm: 0.0, foot_mm: None, before_mm: 0.0, head: 0,
        }
    }

    #[test]
    fn a_column_is_as_wide_as_its_line_height_and_breaks_the_page_by_widths() {
        let pg = PageSetup::default();
        let y0 = pg.top_mm + BASE_UP_MM;
        let usable = pg.w_mm - pg.left_mm - pg.right_mm;
        // a tall title, then lines of 10 mm, until the page is full
        let mut sheet = Sheet::default();
        let mut y = y0;
        let mut heights = vec![30.0f32];
        let n = ((usable - 30.0) / 10.0).floor() as usize + 2;
        heights.extend(std::iter::repeat_n(10.0, n));
        for h in &heights {
            sheet.lines.push(body_line(y));
            sheet.vert_lh.push((y, *h));
            y += *h;
        }
        fold_vertical(&mut sheet, &pg, y0, 6.4);
        let right = pg.w_mm - pg.right_mm;
        // the title column is 30 mm wide at the right margin; the next one is 10 mm wide next to it
        assert!((sheet.vert_w[0] - 30.0).abs() < 0.01);
        assert!((sheet.vert_x[0] - (right - 30.0)).abs() < 0.01);
        assert!((sheet.vert_w[1] - 10.0).abs() < 0.01);
        assert!((sheet.vert_x[1] - (right - 40.0)).abs() < 0.01);
        // the page holds the columns whose widths add up to the usable width, no more
        let fit = 1 + ((usable - 30.0) / 10.0).floor() as usize;
        let page_of = |i: usize| (sheet.lines[i].y_mm / pg.h_mm).floor() as usize;
        assert_eq!(page_of(fit - 1), 0);
        assert_eq!(page_of(fit), 1);
        // and the first column of the next page is at the right margin again
        assert!((sheet.vert_x[fit] - (right - 10.0)).abs() < 0.01);
        assert!(sheet.vert_x[fit - 1] >= pg.left_mm - 0.01);
    }

    #[test]
    fn vertical_writing_runs_right_to_left_and_top_to_bottom() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let mut d = Document::plain("一行目の文。\n二行目。");
        d.vertical = true;
        let pg = PageSetup::default();
        let y0 = pg.top_mm + 4.0;
        let measure = pg.h_mm - pg.top_mm - pg.bottom_mm;
        let mut sheet = layout(&d, &m,
            &Frame { measure_mm: measure, line_height_mm: 6.0, y0_mm: y0});
        fold_vertical(&mut sheet, &pg, y0, 6.0);
        assert!(sheet.vertical);
        assert_eq!(sheet.vert_x.len(), sheet.lines.len());
        // 1列目は右端の近く、2列目はその左
        let right = pg.w_mm - pg.right_mm;
        assert!((sheet.vert_x[0] - (right - sheet.vert_w[0])).abs() < 0.5,
            "1列目が右端に無い: {}", sheet.vert_x[0]);
        assert!(sheet.vert_x[1] < sheet.vert_x[0], "2列目が左に来ていない");
        // 字は上から下(Cell.x_mm が増える)
        let cs = &sheet.lines[0].cells;
        assert!(cs[0].x_mm < cs[1].x_mm, "字が上から下に並んでいない");
        // 約物が縦用に置き換わる
        assert!(cs.iter().any(|c| c.ch == '︒'), "句点が縦用でない");
    }

    /// A vertical column of Yu Mincho is 1.714 em wide, not the 1.5 em of a horizontal line
    /// (Word's PDFs of the motenashio certificates); another face keeps its horizontal height
    #[test]
    fn a_vertical_column_of_yu_mincho_is_as_wide_as_word_makes_it() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let width = |font: &str| {
            let mut d = Document::plain("");
            d.blocks.clear();
            d.blocks.push(Block::Para(Paragraph {
                runs: vec![Run { text: "あいうえお".into(), size_pt: Some(24.0), font: Some(font.into()), fmt: Default::default() }],
                ..Default::default()
            }));
            d.vertical = true;
            let pg = PageSetup::default();
            let y0 = pg.top_mm;
            let mut sheet = layout(&d, &m, &Frame { measure_mm: pg.h_mm - pg.top_mm - pg.bottom_mm, line_height_mm: 6.0, y0_mm: y0 });
            fold_vertical(&mut sheet, &pg, y0, 6.0);
            sheet.vert_w[0]
        };
        let yu_gothic = width("游明朝");
        assert!((yu_gothic - 24.0 * 1.714 * PT_TO_MM).abs() < 0.01, "{yu_gothic}");
        assert!((width("ＭＳ 明朝") - 24.0 * 1.292 * PT_TO_MM).abs() < 0.01);
    }
}

#[cfg(test)]
mod ruby_tests {
    use super::*;

    #[test]
    fn the_ruby_line_sits_above_the_base_at_half_size() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let mut d = Document::plain("組版の話");
        // 「組版」にだけルビを振る
        d.apply_char_format(0..6, |f| f.ruby = Some("くみはん".into()));
        let sheet = layout(&d, &m,
            &Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0});
        let body: Vec<&Line> = sheet.lines.iter().filter(|l| l.from_body).collect();
        let ruby: Vec<&Line> = sheet.lines.iter().filter(|l| !l.from_body).collect();
        assert_eq!(body.len(), 1);
        assert_eq!(ruby.len(), 1, "ルビの行が無い");
        assert_eq!(ruby[0].text(), "くみはん");
        assert!(ruby[0].y_mm < body[0].y_mm, "ルビが基底より下にある");
        assert!((ruby[0].cells[0].size_pt - 5.25).abs() < 0.01, "半分の大きさでない");
        let bx0 = body[0].cells[0].x_mm;
        let bx1 = body[0].cells[1].x_mm + body[0].cells[1].w_mm;
        let rx0 = ruby[0].cells[0].x_mm;
        let rlast = ruby[0].cells.last().unwrap();
        let rx1 = rlast.x_mm + rlast.w_mm;
        let (bc, rc) = ((bx0 + bx1) / 2.0, (rx0 + rx1) / 2.0);
        assert!((bc - rc).abs() < 1.0, "ルビが基底の中央に来ていない: {bc} vs {rc}");
    }
}

#[cfg(test)]
mod distribute_tests {
    use super::*;

    #[test]
    fn distributed_alignment_stretches_the_last_line_too() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let mut d = Document::plain("氏名");
        if let Some(Block::Para(p)) = d.blocks.first_mut() {
            p.align = Align::Distribute;
        }
        let sheet = layout(&d, &m,
            &Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0});
        let line = &sheet.lines[0];
        let last = line.cells.last().unwrap();
        assert!(
            (last.x_mm + last.w_mm - 100.0).abs() < 0.5,
            "右端に届いていない: {}",
            last.x_mm + last.w_mm
        );
        assert!(line.cells[0].x_mm < 0.5, "左端から始まっていない");
    }
}

#[cfg(test)]
mod table_layout_tests {
    use super::*;

    fn doc_with_table() -> Document {
        let cell = |s: &str| Cellbox {
            paragraphs: vec![Paragraph {
                runs: vec![Run {
                    text: s.into(), size_pt: Some(10.5), font: None, fmt: Default::default() }],
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut d = Document::plain("前の本文");
        d.blocks.push(Block::Table(Table {
            col_mm: vec![],
            rows: vec![
                vec![cell("品名"), cell("金額")],
                vec![cell("防火戸"), cell("120,000")],
            ],
        ..Default::default()
    }));
        d
    }

    fn sheet() -> Sheet {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        layout(&doc_with_table(), &m,
               &Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0})
    }

    /// The baseline of a Hiragino Sans W3 line sits where Word puts it:
    /// 1.03 em below the line's top at single spacing, 0.9 times that at
    /// 0.9 lines
    #[test]
    fn a_hiragino_line_puts_its_baseline_where_word_does() {
        let frame = Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0 };
        let below_top_pt = |spacing: f32| {
            let para = Paragraph { line_spacing: spacing, ..Default::default() };
            let dip = crate::layout::dip_of(&para, &frame, 12.0, Some("Hiragino Sans W3"), 12.0, 0.0);
            (dip + crate::layout::BASE_UP_MM) * 72.0 / 25.4
        };
        let (one, less) = (below_top_pt(1.0), below_top_pt(0.9));
        assert!((one - 12.36).abs() < 0.01, "single: {one}");
        assert!((less - 12.36 * 0.9).abs() < 0.01, "0.9 lines: {less}");
    }

    /// An ODF line stands on the baseline of the faces its characters are set in, not of the face
    /// the paragraph style names (LibreOffice 25.2, checked 2026-11-11 with a title in a missing
    /// face that it sets in DejaVu Serif); a docx's line keeps the face of the style
    #[test]
    fn an_odf_line_takes_its_baseline_from_the_face_of_its_characters() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let frame = Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0 };
        let dip = |odf: bool, style_font: &str, run_font: &str| {
            let mut d = Document::plain("");
            d.odf_source = odf;
            d.font = Some(style_font.into());
            d.blocks = vec![Block::Para(Paragraph {
                runs: vec![Run { text: "字".into(), size_pt: Some(40.0), font: Some(run_font.into()), fmt: Default::default() }],
                ..Default::default()
            })];
            let s = layout(&d, &m, &frame);
            s.lines.iter().find(|l| l.text().contains('字')).expect("no line").dip_mm
        };
        // Hiragino Sans W3 has its own table (ascent 1.03em); the style's face has none
        let (hira, other) = ("Hiragino Sans W3", "Liberation Serif");
        if crate::font::line_ascent_em(Some(other)).is_none_or(|a| (a - 1.03).abs() < 0.02) {
            return;
        }
        assert!((dip(true, other, hira) - dip(true, hira, hira)).abs() < 0.001);
        assert!((dip(false, other, hira) - dip(false, hira, hira)).abs() > 0.1);
    }

    /// A table's own bottom edge (`w:tblBorders`) is drawn and laid out at
    /// its own width and colour
    #[test]
    fn a_tables_own_edge_has_its_width_and_colour() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let frame = Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0 };
        let with = |pt: f32| {
            let mut d = doc_with_table();
            if let Block::Table(t) = &mut d.blocks[1] {
                t.borders = TableBorders { bottom: true, ..TableBorders::none_of() };
                t.borders.pt[2] = pt;
                t.borders.rgb[2] = Some([0x9A, 0x92, 0xBF]);
            }
            d.push_para(Paragraph {
                runs: vec![Run { text: "後".into(), size_pt: Some(10.5), font: None, fmt: Default::default() }],
                ..Default::default()
            });
            layout(&d, &m, &frame)
        };
        let (thin, thick) = (with(0.0), with(2.25));
        let y = |s: &Sheet| s.lines.iter().find(|l| l.text().contains('後')).unwrap().y_mm;
        let grew = y(&thick) - y(&thin);
        assert!((grew - (2.25 - 0.5) * 25.4 / 72.0).abs() < 0.01, "grew {grew}mm");
        let rule = thick.rules.iter().max_by(|a, b| a.at[1].total_cmp(&b.at[1])).unwrap();
        assert_eq!((rule.pt, rule.rgb), (2.25, Some([0x9A, 0x92, 0xBF])));
    }

    /// A right-aligned line in a cell ends at the paragraph's right indent,
    /// not at the cell's edge
    #[test]
    fn a_right_aligned_cell_line_ends_at_the_right_indent() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let frame = Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0 };
        let end = |right_twips: i32| {
            let mut d = doc_with_table();
            if let Block::Table(t) = &mut d.blocks[1] {
                let p = &mut t.rows[0][1].paragraphs[0];
                p.align = Align::Right;
                p.right_twips = right_twips;
            }
            let s = layout(&d, &m, &frame);
            let l = s.lines.iter().find(|l| l.text().contains("金額")).unwrap();
            l.cells.iter().map(|c| c.x_mm + c.w_mm).fold(0.0f32, f32::max)
        };
        let moved = end(0) - end(567);
        assert!((moved - 10.0).abs() < 0.01, "moved {moved}mm for a 10mm right indent");
    }

    /// A thick bottom border on the last row makes the table taller by its
    /// width and is drawn under the row's content, so the paragraph after
    /// the table starts under the rule
    #[test]
    fn the_last_rows_bottom_border_takes_its_width_below_the_row() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let frame = Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0 };
        let with = |pt: Option<f32>| {
            let mut d = doc_with_table();
            if let Block::Table(t) = &mut d.blocks[1] {
                t.borders = TableBorders { top: false, left: false, bottom: false, right: false, inside_h: false, inside_v: false, ..TableBorders::none_of() };
                if let Some(pt) = pt {
                    for c in t.rows.last_mut().unwrap() {
                        c.borders.bottom = Some(true);
                        c.borders.bottom_pt = pt;
                    }
                }
            }
            d.push_para(Paragraph {
                runs: vec![Run { text: "後の本文".into(), size_pt: Some(10.5), font: None, fmt: Default::default() }],
                ..Default::default()
            });
            layout(&d, &m, &frame)
        };
        let (plain, thick) = (with(None), with(Some(4.5)));
        let y = |s: &Sheet| s.lines.iter().find(|l| l.text().contains("後の本文")).unwrap().y_mm;
        let grew = y(&thick) - y(&plain);
        assert!((grew - 4.5 * 25.4 / 72.0).abs() < 0.01, "the table grew {grew}mm");
        // The rule's centre is half its width under the last row's content
        let rule = thick.rules.iter().max_by(|a, b| a.at[1].total_cmp(&b.at[1])).unwrap();
        let body_top = y(&thick) - crate::layout::BASE_UP_MM;
        assert!(rule.at[1] < body_top, "the rule is not above the next paragraph");
        assert!((body_top - rule.at[1] - 4.5 / 2.0 * 25.4 / 72.0).abs() < 0.5, "rule at {} for body at {body_top}", rule.at[1]);
    }

    /// A rule makes a row taller by its width, but not a row with an exact height
    #[test]
    fn a_row_with_an_exact_height_does_not_grow_by_its_rule() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let frame = Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0 };
        let height = |exact: bool| {
            let mut d = doc_with_table();
            if let Block::Table(t) = &mut d.blocks[1] {
                t.borders = TableBorders::default();
                t.row_mm = vec![15.0; t.rows.len()];
                t.row_exact = vec![exact; t.rows.len()];
            }
            let s = layout(&d, &m, &frame);
            let top = |r: usize| s.cell_boxes.iter().find(|b| b.row == r).unwrap().top_mm;
            top(1) - top(0)
        };
        assert!((height(true) - 15.0).abs() < 0.001);
        assert!((height(false) - 15.0 - 0.5 * 25.4 / 72.0).abs() < 0.001);
    }

    /// A page break before a paragraph of a table starts its row on a new page: the first row when a
    /// break stands before the table, and any other row too. A table at the top makes no empty page
    #[test]
    fn a_page_break_in_a_table_starts_the_row_on_a_new_page() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let frame = Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0 };
        let with = |row: usize, alone: bool| {
            let mut d = doc_with_table();
            if let Block::Table(t) = &mut d.blocks[1] {
                t.rows[row][0].paragraphs[0].page_break_before = true;
            }
            if alone {
                d.blocks.remove(0);
            }
            let s = layout(&d, &m, &frame);
            let top = s.lines.iter().filter(|l| l.cell.is_some_and(|c| c.1 == row)).map(|l| l.y_mm).fold(f32::MAX, f32::min);
            (s.breaks, top)
        };
        for row in 0..2 {
            let (breaks, top) = with(row, false);
            assert_eq!(breaks, [top]);
        }
        assert!(with(0, true).0.is_empty());
    }

    /// When the cell above says "no border" and the cell below says "border", or the other way
    /// round, the line is drawn with the pen of the one that has it (ECMA-376 17.4.66, rule 5)
    #[test]
    fn no_border_of_one_cell_gives_way_to_the_border_of_the_other() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let frame = Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0 };
        let with = |above: Option<bool>, below: Option<bool>, table: bool| {
            let mut d = doc_with_table();
            if let Block::Table(t) = &mut d.blocks[1] {
                t.borders = TableBorders { inside_h: table, ..TableBorders::none_of() };
                let pen = |on: bool| on.then(|| BorderPen::plain(2.25, 0.0, None));
                for (r, side, say) in [(0, 2, above), (1, 0, below)] {
                    for c in &mut t.rows[r] {
                        if let Some(on) = say {
                            c.borders.put_side(side, pen(on));
                        }
                    }
                }
            }
            let s = layout(&d, &m, &frame);
            s.rules.iter().filter(|r| r.at[1] == r.at[3]).map(|r| r.pt).collect::<Vec<_>>()
        };
        let (yes, no) = (Some(true), Some(false));
        for (above, below) in [(yes, no), (no, yes), (yes, None), (None, yes)] {
            assert_eq!(with(above, below, false), [2.25], "{above:?} {below:?}");
        }
        for (above, below) in [(no, no), (no, None), (None, no)] {
            assert!(with(above, below, true).is_empty(), "{above:?} {below:?}: the word of a cell wins over the table's");
        }
        assert_eq!(with(None, None, true).len(), 1);
    }

    /// A picture alone in a centred cell paragraph sits in the middle of
    /// the cell, and a right-aligned picture with text ends at the cell's
    /// right edge (the picture and the text are aligned as one block)
    #[test]
    fn a_picture_in_a_cell_follows_the_paragraphs_alignment() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let frame = Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0 };
        let pic = || crate::InlineImage { shape: None,
            bytes: std::sync::Arc::new(vec![0x89, b'P', b'N', b'G']),
            w_mm: 4.0, h_mm: 4.0, tex: None, src: None, off: 0, fill: None, parts: Vec::new(), valign: Default::default() };
        let cell = |align: Align, text: &str| Cellbox {
            paragraphs: vec![Paragraph {
                runs: vec![Run { text: text.into(), size_pt: Some(10.5), font: None, fmt: Default::default() }],
                align,
                images_new: vec![pic()],
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut d = Document::plain("前の本文");
        d.blocks.push(Block::Table(Table {
            col_mm: vec![50.0, 50.0],
            rows: vec![vec![cell(Align::Center, ""), cell(Align::Right, "字")]],
            ..Default::default()
        }));
        let s = layout(&d, &m, &frame);
        assert_eq!(s.images.len(), 2, "{:?}", s.images.iter().map(|i| i.1).collect::<Vec<_>>());
        let mut xs: Vec<[f32; 4]> = s.images.iter().map(|i| i.1).collect();
        xs.sort_by(|a, b| a[0].total_cmp(&b[0]));
        // The first cell spans 0..50mm less its padding: the picture's
        // middle is near 25mm
        let mid = xs[0][0] + xs[0][2] / 2.0;
        assert!((mid - 25.0).abs() < 1.5, "not centred: {:?}", xs[0]);
        // The text of the second cell ends at the cell's right edge, not a
        // picture's width past it
        let line = s.lines.iter().find(|l| l.text().contains('字')).expect("no text line");
        let end = line.cells.last().map(|c| c.x_mm + c.w_mm).unwrap();
        assert!(end <= 100.0 + 0.01, "text runs past the cell: {end}");
        assert!(xs[1][0] + 4.0 <= end + 0.01, "picture is not before the text");
    }

    /// An ODF line of a picture alone under a proportional spacing of less than 100% is the
    /// picture's height times the factor (LibreOffice 25.2, checked 2026-11-11); a docx's takes 0.2 of a
    /// text line off at 0.8 (Word 16.0 build 20625, 2026-12-11, `grid_picture_tests`)
    #[test]
    fn an_odf_picture_line_shrinks_with_the_proportional_spacing() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let frame = Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0 };
        let text_y = |odf: bool, spacing: f32| {
            let pic = crate::InlineImage { shape: None,
                bytes: std::sync::Arc::new(vec![0x89, b'P', b'N', b'G']),
                w_mm: 20.0, h_mm: 20.0, tex: None, src: None, off: 0, fill: None, parts: Vec::new(), valign: Default::default() };
            let mut d = Document::plain("後の本文");
            d.odf_source = odf;
            d.blocks.insert(0, Block::Para(Paragraph { images_new: vec![pic], line_spacing: spacing, ..Default::default() }));
            let s = layout(&d, &m, &frame);
            s.lines.iter().find(|l| l.text().contains('後')).expect("no text line").y_mm
        };
        let full = text_y(true, 0.0);
        assert!((full - text_y(true, 0.8) - 4.0).abs() < 0.05, "{full} {}", text_y(true, 0.8));
        assert!((full - text_y(true, 0.5) - 10.0).abs() < 0.05);
        assert!((text_y(false, 0.0) - text_y(false, 0.8) - 0.2 * 6.0).abs() < 0.05);
    }

    /// The pictures inside an inline drawn shape go with the shape: the page draws them with its
    /// shapes, in the order of the file
    #[test]
    fn the_pictures_in_an_inline_shape_go_with_the_shape() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let frame = Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0 };
        let mut p = Paragraph::default();
        p.images_new.push(crate::InlineImage { shape: Some("<wp:inline/>".into()),
            bytes: std::sync::Arc::new(Vec::new()),
            w_mm: 20.0, h_mm: 20.0, tex: None, src: None, off: 0, fill: None,
            parts: vec![(std::sync::Arc::new(vec![1]), [0.25, 0.5, 0.5, 0.25])], valign: Default::default(), });
        let mut d = Document::default();
        d.push_para(p);
        let s = layout(&d, &m, &frame);
        let (_, sb, parts) = s.inline_shapes.first().expect("no shape");
        assert!((sb[2] - 20.0).abs() < 0.01 && (sb[3] - 20.0).abs() < 0.01, "{sb:?}");
        assert!(s.images.is_empty() && parts.len() == 1 && parts[0].1 == [0.25, 0.5, 0.5, 0.25], "{parts:?}");
    }

    /// A picture wider than its cell keeps its own size, as Word draws it:
    /// the ring photo of Word's engagement card runs over the cell's right
    /// edge (2026-10-16)
    #[test]
    fn a_picture_wider_than_its_cell_keeps_its_size() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let frame = Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0 };
        let cell = Cellbox {
            paragraphs: vec![Paragraph {
                images_new: vec![crate::InlineImage { shape: None,
                    bytes: std::sync::Arc::new(vec![0x89, b'P', b'N', b'G']),
                    w_mm: 60.0, h_mm: 30.0, tex: None, src: None, off: 0, fill: None, parts: Vec::new(), valign: Default::default() }],
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut d = Document::plain("前の本文");
        d.blocks.push(Block::Table(Table { col_mm: vec![50.0], rows: vec![vec![cell]], ..Default::default() }));
        let s = layout(&d, &m, &frame);
        let (_, r, fill) = s.images.first().expect("no picture");
        // Drawn at 60 x 30mm and cut at the cell's right edge (Word cuts the
        // balloon photo of its balloon card there)
        // The paper side draws the picture over the fill rectangle (l, t, r, b
        // of the shown box) and cuts it to the box
        let [l, t, rr, b] = fill.expect("the picture is not cut");
        let (w, h) = (r[2] * (1.0 - l - rr), r[3] * (1.0 - t - b));
        assert!((w - 60.0).abs() < 0.01 && (h - 30.0).abs() < 0.01, "the picture was resized: {w} x {h}");
        // The cell is 50mm wide from the frame's left edge
        assert!((r[0] + r[2] - 50.0).abs() < 0.01, "not cut at the cell's right edge: {r:?}");
    }

    /// **`atLeast` のセルは字を箱の底に置く**(2026-09-09)。本文と同じ
    /// OOXML の決め(ECMA-376 §17.3.1.33)です。議事録の表(行 18.15pt の
    /// `atLeast`、11pt の字)で、Word のベースラインはうちより 5.5pt 下に
    /// ありました。言っていないセルは今までどおり書体の上がりです
    #[test]
    fn cell_text_sits_at_the_bottom_of_a_declared_line_box() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let frame = Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0};
        let base = |d: &Document| -> f32 {
            let s = layout(d, &m, &frame);
            s.lines.iter().find(|l| l.text().contains("品名")).expect("セルが無い").y_mm
        };
        let mut d = doc_with_table();
        let lower = base(&d);
        let mut at = |pt: f32| -> f32 {
            if let Block::Table(t) = &mut d.blocks[1] {
                t.rows[0][0].paragraphs[0].line_pt = Some((pt, false));
            }
            base(&d)
        };
        // 箱を 20pt から 30pt にすると、字はそのぶん(10pt)そっくり下がる。
        // 箱の上に字を置く置き方なら動かない
        let (a, b) = (at(20.0), at(30.0));
        assert!(((b - a) - 10.0 * 25.4 / 72.0).abs() < 0.05, "字が箱の底に寄っていない: {a} → {b}");
        // 30pt の箱では、書体の上がりに置くよりはっきり下にある
        assert!(b - lower > 3.0, "箱の底に寄っていない: {lower} → {b}");
    }

    /// **`exact` のセルは、腰が箱の 4/5 の所に来る**(2026-09-20、Word の
    /// PDF で測りました)。ECMA-376 §17.3.1.33 は高さを固定するとだけ書いて
    /// いて、その中のどこに字を置くかは書いていません。Word の入場券の型紙の
    /// `Title`(25pt の箱に 28pt の字)は 20.04pt、`Subtitle`(20pt の箱に
    /// 23pt の字)は 16.04pt でした。行の箱は動きません(高さは固定なので、
    /// 頁を割る所が見る `y_mm` はそのままで、字の下がり `dip_mm` だけが動く)
    #[test]
    fn cell_text_in_an_exact_line_sits_four_fifths_down() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let frame = Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0};
        let base = |d: &Document| -> f32 {
            let s = layout(d, &m, &frame);
            let l = s.lines.iter().find(|l| l.text().contains("品名")).expect("セルが無い");
            l.y_mm + l.dip_mm
        };
        let mut d = doc_with_table();
        let mut at = |pt: f32| -> f32 {
            if let Block::Table(t) = &mut d.blocks[1] {
                t.rows[0][0].paragraphs[0].line_pt = Some((pt, true));
            }
            base(&d)
        };
        // 箱を 20pt から 30pt にすると、腰は 10pt の 4/5 = 8pt 下がる
        let (a, b) = (at(20.0), at(30.0));
        assert!(
            ((b - a) - 8.0 * 25.4 / 72.0).abs() < 0.05,
            "腰が箱の 4/5 に無い: {a} → {b}"
        );
    }

    /// **docx の番号は表のセルをまたいで続く**(2026-09-09)。同じ numId は続き、
    /// 別の numId は 1 から。AsciiDoc の箇条書き(numId なし)はセルごと
    #[test]
    fn numbering_continues_across_table_cells_per_num_id() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let frame = Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0};
        let cell = |s: &str, id: Option<u32>| Cellbox {
            paragraphs: vec![Paragraph {
                runs: vec![Run { text: s.into(), size_pt: Some(10.0), font: None, fmt: Default::default() }],
                list: ListKind::Number,
                list_id: id,
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut d = Document::plain("前");
        d.blocks.push(Block::Table(Table {
            col_mm: vec![50.0, 50.0],
            rows: vec![
                vec![cell("甲", Some(1)), cell("乙", Some(1))],
                vec![cell("丙", Some(1)), cell("丁", Some(2))],
            ],
            ..Default::default()
        }));
        let s = layout(&d, &m, &frame);
        let text = |t: &str| s.lines.iter().find(|l| l.text().contains(t)).unwrap().text();
        assert!(text("甲").starts_with("1."), "{}", text("甲"));
        assert!(text("乙").starts_with("2."), "同じ numId が別のセルで続いていない: {}", text("乙"));
        assert!(text("丙").starts_with("3."), "{}", text("丙"));
        assert!(text("丁").starts_with("1."), "別の numId が 1 から始まらない: {}", text("丁"));
    }

    /// **固定の行(`hRule="exact"`)は中身が多くても伸びない。縦に結合したセルの
    /// 中身は結合した行の全体に配り、足りない分だけ最後の行が伸びる**
    /// (2026-09-09、Opus Mac が厚労省の研究費様式で切り分けた)
    #[test]
    fn exact_rows_stay_and_merged_content_spreads_over_its_rows() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let frame = Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0};
        let cell = |s: &str| Cellbox {
            paragraphs: vec![Paragraph {
                runs: vec![Run { text: s.into(), size_pt: Some(10.0), font: None, fmt: Default::default() }],
                ..Default::default()
            }],
            ..Default::default()
        };
        let long_text = "あいうえおかきくけこさしすせそたちつてとなにぬねのはひふへほまみむめもやゆよらりるれろわをん";
        let mut inner_xml = cell(long_text);
        inner_xml.v_merge = VMerge::Start;
        let mut run_on = cell("");
        run_on.v_merge = VMerge::Continue;
        let mut d = Document::plain("前");
        d.blocks.push(Block::Table(Table {
            col_mm: vec![30.0, 70.0],
            rows: vec![
                vec![inner_xml, cell("一")],
                vec![run_on.clone(), cell("二")],
                vec![run_on, cell("三")],
            ],
            row_mm: vec![6.0, 6.0, 6.0],
            row_exact: vec![true, true, false],
            ..Default::default()
        }));
        let s = layout(&d, &m, &frame);
        let y = |t: &str| s.lines.iter().find(|l| l.text().contains(t)).unwrap().y_mm;
        // An exact row is 6mm with its rule, and the words of the merged cell do not make it taller
        assert!((y("二") - y("一") - 6.0).abs() < 0.05, "the first exact row is {}mm", y("二") - y("一"));
        assert!((y("三") - y("二") - 6.0).abs() < 0.05, "the second exact row is {}mm", y("三") - y("二"));
        // 結合したセルの中身(3 行以上)は 3 行の合計に入らない分だけ最後の行を伸ばす
        let bottom = s.rules.iter().map(|r| r.at[3].max(r.at[1])).fold(0.0f32, f32::max);
        let top = s.rules.iter().map(|r| r.at[1].min(r.at[3])).fold(f32::MAX, f32::min);
        let lines_in = s.lines.iter().filter(|l| l.cell.is_some() && l.cells.first().is_some_and(|c| long_text.contains(c.ch))).count();
        assert!(lines_in >= 3, "結合したセルの中身が折れていない: {lines_in}");
        assert!(bottom - top > 18.0 + 1.0, "最後の行が中身のぶん伸びていない: {}", bottom - top);
    }

    /// A quarter of the size goes between East Asian text and half-width
    /// letters or digits, none next to symbols, and none when the paragraph
    /// turns it off (`w:autoSpaceDN w:val="0"`). Measured in Word, 2026-10-12
    #[test]
    fn east_asian_text_and_digits_get_a_quarter_em_between() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let frame = Frame { measure_mm: 150.0, line_height_mm: 6.0, y0_mm: 20.0};
        let gaps = |text: &str, dn: Option<bool>| -> Vec<(char, f32)> {
            let mut d = Document::plain("");
            d.blocks.push(Block::Para(Paragraph {
                runs: vec![Run { text: text.into(), size_pt: Some(10.0), font: None, fmt: Default::default() }],
                auto_space_dn: dn,
                ..Default::default()
            }));
            let s = layout(&d, &m, &frame);
            let cs: Vec<&Cell> = s.lines.iter().flat_map(|l| l.cells.iter()).collect();
            cs.windows(2)
                .map(|w| (w[0].ch, w[1].x_mm - w[0].x_mm - m.advance_mm(w[0].ch, 10.0)))
                .filter(|(_, g)| g.abs() > 0.01)
                .collect()
        };
        let q = 0.25 * 10.0 * 25.4 / 72.0;
        let g = gaps("2026年8月", None);
        assert_eq!(g.len(), 3, "{g:?}");
        assert!(g.iter().all(|(_, x)| (x - q).abs() < 0.01), "{g:?}");
        assert!(gaps("3%増", None).is_empty());
        assert!(gaps("１回", None).is_empty());
        assert_eq!(gaps("A社", None).len(), 1);
        assert!(gaps("2026年8月", Some(false)).is_empty());
    }

    /// A superscript or subscript run is set at Word's smaller size, and the
    /// PDF and the screen move it by `raised_rise_mm` (2026-10-12)
    #[test]
    fn superscript_and_subscript_are_set_smaller() {
        assert_eq!(raised_size_pt(10.5, true), 6.5);
        assert_eq!(raised_size_pt(12.0, true), 7.0);
        assert_eq!(raised_size_pt(10.5, false), 7.0);
        assert_eq!(raised_size_pt(12.0, false), 8.0);
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let frame = Frame { measure_mm: 150.0, line_height_mm: 6.0, y0_mm: 20.0};
        let run = |t: &str, sup: bool, sub: bool| {
            let mut fmt = CharFormat::default();
            fmt.superscript = sup;
            fmt.subscript = sub;
            Run { text: t.into(), size_pt: Some(10.5), font: None, fmt }
        };
        let mut d = Document::plain("");
        d.blocks.push(Block::Para(Paragraph {
            runs: vec![run("m", false, false), run("2", true, false), run("H", false, false), run("2", false, true)],
            ..Default::default()
        }));
        let s = layout(&d, &m, &frame);
        let cells: Vec<&Cell> = s.lines.iter().flat_map(|l| l.cells.iter()).filter(|c| c.ch == '2').collect();
        assert_eq!(cells.len(), 2);
        let east_asian = m.covers(None, '日');
        for c in cells {
            assert_eq!(c.size_pt, raised_size_pt(10.5, east_asian), "{c:?}");
        }
        let up = CharFormat { superscript: true, ..Default::default() };
        let down = CharFormat { subscript: true, ..Default::default() };
        assert!(raised_rise_mm(&up, 6.5) > 1.3 && raised_rise_mm(&down, 6.5) < -0.5);
    }

    /// Zero-width grid columns of an autofit table take their content's width
    /// (ECMA-376 Part 1, 17.4.16 and 17.18.87). officework writes
    /// `<w:gridCol w:w="0"/>` for a column whose width was not set; Word sets
    /// those columns as wide as their text, and here they stayed at zero with
    /// one letter to a line (the test minutes, 2026-10-12)
    #[test]
    fn zero_width_columns_of_an_autofit_table_take_their_content() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let frame = Frame { measure_mm: 150.0, line_height_mm: 6.0, y0_mm: 20.0};
        let cell = |s: &str| Cellbox {
            paragraphs: vec![Paragraph {
                runs: vec![Run { text: s.into(), size_pt: Some(10.5), font: None, fmt: Default::default() }],
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut wide = cell("玄関ドアのカタログ改善");
        wide.col_span = 3;
        let table = |fixed: bool| Table {
            col_mm: vec![22.0, 0.0, 0.0, 0.0],
            rows: vec![
                vec![cell("件名"), wide.clone()],
                vec![cell("日時"), cell("2026-08-26 10:00"), cell("場所"), cell("第2会議室")],
            ],
            fixed_layout: fixed,
            ..Default::default()
        };
        let mut d = Document::plain("前");
        d.blocks.push(Block::Table(table(false)));
        let s = layout(&d, &m, &frame);
        for t in ["玄関ドアのカタログ改善", "2026-08-26 10:00", "第2会議室"] {
            assert!(s.lines.iter().any(|l| l.text().contains(t)), "{t} was broken across lines");
        }
        let right = s.lines.iter().flat_map(|l| l.cells.iter()).map(|c| c.x_mm + c.w_mm).fold(0.0f32, f32::max);
        assert!(right <= 150.0 + 0.01, "the table went past the page: {right}");

        // A fixed-layout table keeps the widths it states (17.18.87, Fixed)
        let mut d = Document::plain("前");
        d.blocks.push(Block::Table(table(true)));
        let s = layout(&d, &m, &frame);
        assert!(!s.lines.iter().any(|l| l.text().contains("第2会議室")), "a fixed table was widened");
    }

    /// A grid of zero-width columns only (`w:gridCol` without `w` in every
    /// column) of an autofit table takes its content's widths too, as Word
    /// sets the circular's name table; an equal share spread it over the
    /// page (2026-10-15)
    #[test]
    fn an_all_zero_grid_of_an_autofit_table_takes_its_content() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let frame = Frame { measure_mm: 150.0, line_height_mm: 6.0, y0_mm: 20.0};
        let cell = |s: &str| Cellbox {
            paragraphs: vec![Paragraph {
                runs: vec![Run { text: s.into(), size_pt: Some(10.5), font: None, fmt: Default::default() }],
                ..Default::default()
            }],
            ..Default::default()
        };
        let names = ["佐藤", "鈴木", "高橋", "田中", "伊藤"];
        let table = Table {
            col_mm: vec![0.0; 5],
            rows: vec![names.iter().map(|n| cell(n)).collect()],
            ..Default::default()
        };
        let mut d = Document::plain("前");
        d.blocks.push(Block::Table(table));
        let s = layout(&d, &m, &frame);
        let last = s.lines.iter().flat_map(|l| l.cells.iter())
            .filter(|c| c.ch == '藤').map(|c| c.x_mm).fold(0.0f32, f32::max);
        assert!(last > 0.0 && last < 80.0, "the table was spread over the page: 伊藤 at {last}mm");
    }

    /// **表の行の送りは、行の高さに罫線の太さ(0.5pt)を足した物**
    /// (2026-09-09、Word の PDF で測った。続き30)
    #[test]
    fn a_table_row_is_taller_by_the_border_width() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let frame = Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0};
        let mut d = doc_with_table();
        if let Block::Table(t) = &mut d.blocks[1] {
            t.row_mm = vec![8.0, 8.0];
        }
        let s = layout(&d, &m, &frame);
        let y = |t: &str| s.lines.iter().find(|l| l.text().contains(t)).unwrap().y_mm;
        let step_of = y("防火戸") - y("品名");
        assert!((step_of - (8.0 + 0.5 * 25.4 / 72.0)).abs() < 0.01, "行の送りが 8mm + 0.5pt でない: {step_of}");
        // 罫線を引かない表は足さない
        if let Block::Table(t) = &mut d.blocks[1] {
            t.borders = TableBorders { top: false, left: false, bottom: false, right: false, inside_h: false, inside_v: false, ..TableBorders::none_of() };
        }
        let s = layout(&d, &m, &frame);
        let y = |t: &str| s.lines.iter().find(|l| l.text().contains(t)).unwrap().y_mm;
        assert!((y("防火戸") - y("品名") - 8.0).abs() < 0.01, "罫線の無い表に太さを足した");
    }

    /// **A cell with `w:hideMark` leaves its end-of-cell mark out of the row
    /// height** (ECMA-376 17.4.21): an empty row takes no height, a row with
    /// text takes the height of the text
    #[test]
    fn hide_mark_takes_the_empty_paragraph_out_of_the_row_height() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let frame = Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0 };
        let cell = |s: &str, hide: bool| Cellbox {
            paragraphs: vec![Paragraph {
                runs: vec![Run { text: s.into(), size_pt: Some(10.5), font: None, fmt: Default::default() }],
                ..Default::default()
            }],
            hide_mark: hide,
            ..Default::default()
        };
        let gap = |hide: bool, first: &str| {
            let mut d = Document::plain("前");
            d.blocks.push(Block::Table(Table {
                col_mm: vec![50.0],
                rows: vec![vec![cell(first, hide)], vec![cell("次の行", false)]],
                ..Default::default()
            }));
            let s = layout(&d, &m, &frame);
            let y = |t: &str| s.lines.iter().find(|l| l.text().contains(t)).map(|l| l.y_mm);
            (y("前").unwrap(), y("次の行").unwrap())
        };
        let (_, plain) = gap(false, "");
        let (_, hidden) = gap(true, "");
        assert!(plain - hidden > 3.0, "the empty row did not collapse: {plain} against {hidden}");
        // A cell with text keeps its height whatever hideMark says
        let (_, with_text) = gap(true, "字");
        let (_, with_text_plain) = gap(false, "字");
        assert!((with_text - with_text_plain).abs() < 0.01, "{with_text} against {with_text_plain}");
    }

    /// A stated cell direction stacks the characters like the flag of the
    /// paragraphs does (the layout reads the cell too)
    #[test]
    fn a_cell_text_direction_makes_the_text_vertical() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let frame = Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0 };
        let height = |dir: Option<TextDir>| {
            let mut d = Document::plain("前");
            d.blocks.push(Block::Table(Table {
                col_mm: vec![30.0],
                rows: vec![vec![Cellbox {
                    paragraphs: vec![Paragraph {
                        runs: vec![Run { text: "受付欄".into(), size_pt: Some(10.5), font: None, fmt: Default::default() }],
                        ..Default::default()
                    }],
                    text_dir: dir,
                    ..Default::default()
                }]],
                ..Default::default()
            }));
            let s = layout(&d, &m, &frame);
            let ys: Vec<f32> = s.lines.iter().filter(|l| !l.from_body).map(|l| l.y_mm).collect();
            ys.len()
        };
        assert_eq!(height(Some(TextDir::LrTb)), 1);
        assert_eq!(height(None), 1);
        assert_eq!(height(Some(TextDir::TbRl)), 3, "three characters in a column");
        // btLr is not laid out yet: it stays horizontal
        assert_eq!(height(Some(TextDir::BtLr)), 1);
    }

    /// A vertical cell breaks its text at the row height and puts the columns from
    /// the right edge to the left; each character is centred across its column and
    /// the paragraph's left indent is the offset from the top
    #[test]
    fn vertical_cell_columns_run_right_to_left_and_wrap_at_the_row_height() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let frame = Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0 };
        let mut d = Document::plain("前");
        d.blocks.push(Block::Table(Table {
            col_mm: vec![60.0],
            row_mm: vec![30.0],
            row_exact: vec![true],
            rows: vec![vec![Cellbox {
                paragraphs: vec![Paragraph {
                    runs: vec![Run { text: "あいうえおかきくけこ".into(), size_pt: Some(14.0), font: None, fmt: Default::default() }],
                    left_twips: 567,
                    ..Default::default()
                }],
                text_dir: Some(TextDir::TbRlV),
                ..Default::default()
            }]],
            ..Default::default()
        }));
        let s = layout(&d, &m, &frame);
        let g = |ch: char| s.lines.iter().filter(|l| !l.from_body).flat_map(|l| l.cells.iter().map(move |c| (c, l.y_mm)))
            .find(|(c, _)| c.ch == ch).map(|(c, y)| (c.x_mm, y)).unwrap();
        let (x_a, y_a) = g('あ');
        let (x_o, y_o) = g('え');
        let (x_k, y_k) = g('お');
        assert!((x_a - x_o).abs() < 0.01, "same column: {x_a} {x_o}");
        assert!(y_o > y_a + 10.0, "characters run down: {y_a} {y_o}");
        assert!(x_k < x_a - 3.0, "the next column is to the left: {x_a} {x_k}");
        // the 1cm left indent is the offset from the top, the same for both columns
        assert!((y_k - y_a).abs() < 0.01, "columns start at the same height: {y_a} {y_k}");
        // the row does not grow: it is exact
        let top = s.lines.iter().find(|l| l.from_body).map(|l| l.y_mm).unwrap();
        assert!(y_o < top + 60.0);
    }

    #[test]
    fn table_contents_reach_the_page() {
        let s = sheet();
        let all: String = s.lines.iter().map(|l| l.text()).collect();
        assert!(all.contains("品名"), "表のセルが描かれていない");
        assert!(all.contains("防火戸"));
    }

    #[test]
    fn table_rows_do_not_come_from_the_body_text() {
        // カーソルの位置合わせを壊さないための区別
        let s = sheet();
        let body: Vec<&Line> = s.lines.iter().filter(|l| l.from_body).collect();
        assert_eq!(body.len(), 1, "本文の行数が違う: {}", body.len());
        assert!(body[0].text().contains("前の本文"));
        assert!(s.lines.iter().any(|l| !l.from_body), "表の行が無い");
    }

    /// A paragraph's bottom rule stands under the last line's box, `w:space` and half its
    /// width below it (ECMA-376 17.3.1.7 `bottom`, 17.3.4 `space`), and the top rule above
    /// the first line, so the first line moves down by the space and the width of the top rule and the next paragraph by those of the bottom one.
    #[test]
    fn a_paragraph_rule_stands_clear_of_the_text() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let frame = Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0 };
        let build = |top: bool, bottom: bool| {
            let mut d = Document::plain("Title\nafter");
            if let Block::Para(p) = &mut d.blocks[0] {
                p.runs[0].size_pt = Some(26.0);
                p.border = ParaBorder { top, bottom, space_pt: 4.0, w_pt: 0.5, ..Default::default() };
            }
            layout(&d, &m, &frame)
        };
        let plain = build(false, false);
        let ruled = build(true, true);
        let (title, after) = (&ruled.lines[0], &ruled.lines[1]);
        let baseline = title.y_mm + title.dip_mm;
        let size_mm = 26.0 * PT_TO_MM;
        let rules: Vec<f32> = ruled.rules.iter().filter(|r| r.at[1] == r.at[3]).map(|r| r.at[1]).collect();
        assert_eq!(rules.len(), 2, "{rules:?}");
        let (up, down) = (rules[0].min(rules[1]), rules[0].max(rules[1]));
        // Below the glyphs, not through them: at least a descent under the baseline, plus the space
        assert!(down >= baseline + 0.15 * size_mm + 4.0 * PT_TO_MM, "bottom rule {down} baseline {baseline}");
        assert!(up <= title.y_mm - 4.0 + 1.0, "top rule {up} first line {}", title.y_mm);
        // The next paragraph moves down by the bottom rule (space + width)
        let moved = (after.y_mm - ruled.lines[0].y_mm) - (plain.lines[1].y_mm - plain.lines[0].y_mm);
        assert!((moved - 4.5 * PT_TO_MM).abs() < 0.01, "moved {moved}");
        assert!((title.y_mm - plain.lines[0].y_mm - 4.5 * PT_TO_MM).abs() < 0.01, "title moved {}", title.y_mm - plain.lines[0].y_mm);
    }

    /// Paragraphs that follow each other with the same borders and indents are one box: the top
    /// rule over the first, the bottom rule under the last, the side lines through the space
    /// between them, and a line between them only when `w:between` says so (ECMA-376 17.3.1.24,
    /// 17.3.1.7). A page break before a paragraph, or other indents, start a new box.
    #[test]
    fn paragraphs_with_the_same_borders_are_one_box() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let frame = Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0 };
        let pen = BorderPen::parse("single", Some("4"), Some("0"), Some("auto"));
        let boxed = |d: &mut Document, i: usize, between: bool| {
            if let Block::Para(p) = &mut d.blocks[i] {
                p.border = ParaBorder { top: true, bottom: true, left: true, right: true, between, space_pt: 0.0, w_pt: 0.5, ..Default::default() };
                p.border.pens = [pen, pen, pen, pen, if between { pen } else { None }];
            }
        };
        let count = |s: &Sheet| {
            let h = s.rules.iter().filter(|r| r.at[1] == r.at[3]).count();
            let v: Vec<_> = s.rules.iter().filter(|r| r.at[0] == r.at[2]).collect();
            (h, v.len(), v.iter().map(|r| r.at[3] - r.at[1]).fold(0.0f32, f32::max))
        };
        let mut d = Document::plain("one\ntwo\nthree");
        for i in 0..3 {
            boxed(&mut d, i, false);
        }
        let s = layout(&d, &m, &frame);
        let (h, _, _) = count(&s);
        assert_eq!(h, 2, "one top and one bottom line");
        // the left line is one run of pieces that meet, through the space between the paragraphs
        let mut left: Vec<[f32; 4]> = s.rules.iter().filter(|r| r.at[0] == r.at[2] && r.at[0] < 0.0).map(|r| r.at).collect();
        left.sort_by(|a, b| a[1].total_cmp(&b[1]));
        assert_eq!(left.len(), 3);
        assert!(left.windows(2).all(|w| (w[0][3] - w[1][1]).abs() < 0.001), "{left:?}");
        let tops: Vec<f32> = s.rules.iter().filter(|r| r.at[1] == r.at[3]).map(|r| r.at[1]).collect();
        let (up, down) = (tops[0].min(tops[1]), tops[0].max(tops[1]));
        assert!((left[0][1] - up).abs() < 0.3 && (left[2][3] - down).abs() < 0.3, "{left:?} {up} {down}");
        // `between` draws a line between the paragraphs
        let mut d = Document::plain("one\ntwo\nthree");
        for i in 0..3 {
            boxed(&mut d, i, true);
        }
        assert_eq!(count(&layout(&d, &m, &frame)).0, 4);
        // The left line stands 0.5 mm and its width away from the text
        let s = layout(&d, &m, &frame);
        let left = s.rules.iter().filter(|r| r.at[0] == r.at[2]).map(|r| r.at[0]).fold(f32::MAX, f32::min);
        assert!((left - (-0.5 - 0.5 * PT_TO_MM / 2.0)).abs() < 0.01, "left line at {left}");
        // A paragraph with other indents, or after a page break, is a box of its own
        let mut d = Document::plain("one\ntwo\nthree");
        for i in 0..3 {
            boxed(&mut d, i, false);
        }
        if let Block::Para(p) = &mut d.blocks[2] {
            p.left_twips = 720;
        }
        assert_eq!(count(&layout(&d, &m, &frame)).0, 4);
        if let Block::Para(p) = &mut d.blocks[2] {
            p.left_twips = 0;
            p.page_break_before = true;
        }
        assert_eq!(count(&layout(&d, &m, &frame)).0, 4);
    }

    /// A dotted, dashed or double pen of a paragraph border is drawn as that (ECMA-376 17.18.2):
    /// the rule carries the break-up of the line, a double line is two rules, and a side
    /// that changed leaves the pens of the others
    #[test]
    fn the_pens_of_a_paragraph_border_are_drawn_as_they_are() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let frame = Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0 };
        let mut d = Document::plain("Title\nafter");
        let pen = |v: &str, c: &str| BorderPen::parse(v, Some("8"), Some("2"), Some(c));
        if let Block::Para(p) = &mut d.blocks[0] {
            p.border = ParaBorder { top: true, bottom: true, space_pt: 2.0, w_pt: 1.0, ..Default::default() };
            p.border.pens = [pen("dotted", "FF0000"), None, pen("double", "0000FF"), None, None];
        }
        let sheet = layout(&d, &m, &frame);
        let top: Vec<_> = sheet.rules.iter().filter(|r| r.dash == 1 && r.rgb == Some([255, 0, 0])).collect();
        assert_eq!(top.len(), 1, "{:?}", sheet.rules);
        let bottom: Vec<_> = sheet.rules.iter().filter(|r| r.dash == 0 && r.rgb == Some([0, 0, 255])).collect();
        assert_eq!(bottom.len(), 2, "a double line is two lines: {:?}", sheet.rules);
        // Taking the top off keeps the double bottom pen
        if let Block::Para(p) = &mut d.blocks[0] {
            p.border.put_side(0, None);
            p.border.put_side(1, BorderPen::parse("single", Some("4"), Some("0"), Some("00FF00")));
            assert_eq!(p.border.pens[2], pen("double", "0000FF"));
            assert!(p.border.pens_to_write().is_some(), "the pens still agree with the sides");
        }
    }

    #[test]
    fn borders_are_drawn() {
        let s = sheet();
        // 2行の表: 横線3本 + 縦線(3本×2行) = 9本
        assert_eq!(s.rules.len(), 9, "罫線の数が違う: {}", s.rules.len());
        // 横線は行長いっぱい
        let h: Vec<_> = s.rules.iter().filter(|r| r.at[1] == r.at[3]).collect();
        assert_eq!(h.len(), 3);
        assert!(h.iter().all(|r| (r.at[2] - r.at[0] - 100.0).abs() < 0.01));
    }

    #[test]
    fn wraps_inside_a_cell() {
        let cell = |s: &str| Cellbox {
            paragraphs: vec![Paragraph {
                runs: vec![Run {
                    text: s.into(), size_pt: Some(10.5), font: None, fmt: Default::default() }],
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut d = Document { odf_grid_squared: false, odf_pkg: None, list_defs: Default::default(), box_lists: Vec::new(), keep: None, html_keep: None, macro_parts: Vec::new(), hidden_sections: Default::default(), odf_compat: None, odf_source: false, odf_fonts: Vec::new(), outline_num: Vec::new(), odf_draw_defs: Vec::new(), font_east_stated: false, lang_asian: None, lang_default: Default::default(), odf_default: Default::default(), ind_default: Default::default(), align: None, no_html_auto_space: false, kern: None, page_start: None, wrap_trail_spaces: false, kinsoku_rules: Default::default(), balance_sbcs: false, font_latin: None, color: None, note_ids_taken: Vec::new(), template: None, theme_colors: Vec::new(), theme_line_pt: Vec::new(), space_after_pt: None, line_spacing: None, attrs: Vec::new(), styles: Vec::new(), styles_new: Vec::new(),  footnote_fmt: Default::default(), size_pt: None, endnote_fmt: Default::default(), font: None, page: None, sect_raw: None, footnotes: Vec::new(), header: Default::default(), footer: Default::default(), page_color: None, watermark: None, ink: Vec::new(), shapes: Vec::new(), track_author: None, hyphenate: false, compress_punct: false, sect_hf: Default::default(), title_pg: false, first_header: None, first_footer: None, even_odd: false, even_header: None, even_footer: None, protection: None, props: Default::default(), vertical: false, tracked_changes: false, docx_settings: Default::default(), blocks: vec![], text_boxes: Default::default(), box_reader: Default::default() };
        d.blocks.push(Block::Table(Table {
            col_mm: vec![],
            rows: vec![vec![cell(&"あ".repeat(30)), cell("短い")]],
        ..Default::default()
    }));
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let s = layout(&d, &m, &Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0});
        // 50mm の列に 30文字(約110mm)は3行になる
        let cell_lines = s.lines.iter().filter(|l| !l.from_body).count();
        assert!(cell_lines >= 3, "セルの中で折り返していない: {cell_lines} 行");
        // 右のセルにはみ出さない
        for l in s.lines.iter().filter(|l| !l.from_body) {
            if l.text().starts_with('あ') {
                let right = l.cells.last().map(|c| c.x_mm + c.w_mm).unwrap_or(0.0);
                assert!(right <= 50.0 + 0.5, "隣のセルへはみ出した: {right}mm");
            }
        }
    }
}

#[cfg(test)]
mod merge_layout_tests {
    use super::*;

    fn cell(s: &str) -> Cellbox {
        Cellbox {
            paragraphs: vec![Paragraph {
                runs: vec![Run {
                    text: s.into(), size_pt: Some(10.5), font: None, fmt: Default::default() }],
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    fn sheet_of(rows: Vec<Vec<Cellbox>>) -> Sheet {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let d = Document { odf_grid_squared: false, odf_pkg: None, list_defs: Default::default(), box_lists: Vec::new(), keep: None, html_keep: None, macro_parts: Vec::new(), hidden_sections: Default::default(), odf_compat: None, odf_source: false, odf_fonts: Vec::new(), outline_num: Vec::new(), odf_draw_defs: Vec::new(), font_east_stated: false, lang_asian: None, lang_default: Default::default(), odf_default: Default::default(), ind_default: Default::default(), align: None, no_html_auto_space: false, kern: None, page_start: None, wrap_trail_spaces: false, kinsoku_rules: Default::default(), balance_sbcs: false, font_latin: None, color: None, shapes: Vec::new(), note_ids_taken: Vec::new(), template: None, theme_colors: Vec::new(), theme_line_pt: Vec::new(), space_after_pt: None, line_spacing: None, attrs: Vec::new(), styles: Vec::new(), styles_new: Vec::new(),  footnote_fmt: Default::default(), size_pt: None, endnote_fmt: Default::default(),
            font: None, page: None, sect_raw: None, footnotes: Vec::new(), header: Default::default(), footer: Default::default(), page_color: None, watermark: None, ink: Vec::new(), track_author: None, hyphenate: false, compress_punct: false, sect_hf: Default::default(), title_pg: false, first_header: None, first_footer: None, even_odd: false, even_header: None, even_footer: None, protection: None, props: Default::default(), vertical: false, tracked_changes: false, docx_settings: Default::default(),
            blocks: vec![Block::Table(Table { col_mm: vec![], rows,
        ..Default::default()
    })], text_boxes: Default::default(), box_reader: Default::default() };
        layout(&d, &m, &Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0})
    }

    #[test]
    fn a_horizontal_merge_spans_columns() {
        // 1行目: 見出しが2列ぶん。2行目: 普通の2列
        let mut head = cell("見出し");
        head.col_span = 2;
        let s = sheet_of(vec![
            vec![head],
            vec![cell("左"), cell("右")],
        ]);
        let b0 = s.cell_boxes.iter().find(|b| b.row == 0 && b.col == 0).unwrap();
        assert!((b0.w_mm - 100.0).abs() < 0.01, "結合したのに幅が広がらない: {}", b0.w_mm);
        // 結合の中(x=50)を縦線が横切らない(1行目の帯だけを見る)
        let mid_crosses = s.rules.iter().any(|r| {
            r.at[0] == r.at[2] && (r.at[0] - 50.0).abs() < 0.01 && r.at[1] < b0.top_mm + b0.h_mm - 0.1
                && r.at[3] > b0.top_mm + 0.1
        });
        assert!(!mid_crosses, "結合の中を縦線が横切った");
        // 2行目には x=50 の縦線がある
        let b1 = s.cell_boxes.iter().find(|b| b.row == 1 && b.col == 1).unwrap();
        assert!((b1.x_mm - 50.0).abs() < 0.01, "2行目の右セルの位置が違う: {}", b1.x_mm);
    }

    /// In a column of an exact height the glyph is not centred: its centre is
    /// `0.773 * height - 0.325 * size` from the right edge (Word's PDF of hyoshojo_tate_a4)
    #[test]
    fn a_glyph_in_an_exact_vertical_column_stands_by_word_s_rule() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let frame = Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0 };
        let centre = |line_pt: Option<(f32, bool)>| {
            let mut d = Document::plain("前");
            d.blocks.push(Block::Table(Table {
                col_mm: vec![60.0],
                row_mm: vec![30.0],
                row_exact: vec![true],
                rows: vec![vec![Cellbox {
                    paragraphs: vec![Paragraph {
                        runs: vec![Run { text: "あ".into(), size_pt: Some(14.0), font: None, fmt: Default::default() }],
                        line_pt,
                        ..Default::default()
                    }],
                    text_dir: Some(TextDir::TbRl),
                    ..Default::default()
                }]],
                ..Default::default()
            }));
            let s = layout(&d, &m, &frame);
            let c = s.lines.iter().filter(|l| !l.from_body).flat_map(|l| l.cells.iter()).find(|c| c.ch == 'あ').unwrap();
            c.x_mm + 14.0 * PT_TO_MM / 2.0
        };
        // The same right edge: only the exact height changes where the glyph stands
        let (a, b) = (centre(Some((20.0, true))), centre(Some((30.0, true))));
        assert!(((a - b) - 0.773 * 10.0 * PT_TO_MM).abs() < 0.01, "{a} {b}");
    }

    #[test]
    fn a_vertical_merge_spans_rows() {
        let mut start = cell("項目");
        start.v_merge = VMerge::Start;
        let mut cont = cell("");
        cont.v_merge = VMerge::Continue;
        let s = sheet_of(vec![
            vec![start, cell("1行目")],
            vec![cont, cell("2行目")],
        ]);
        // 呑まれたセルには当たり判定が無く、始まりのセルが2行ぶんに延びる
        assert!(s.cell_boxes.iter().all(|b| !(b.row == 1 && b.col == 0)),
            "呑まれたセルに当たり判定が残っている");
        let b0 = s.cell_boxes.iter().find(|b| b.row == 0 && b.col == 0).unwrap();
        let b1 = s.cell_boxes.iter().find(|b| b.row == 1 && b.col == 1).unwrap();
        let merged_bottom = b0.top_mm + b0.h_mm;
        let row1_bottom = b1.top_mm + b1.h_mm;
        assert!((merged_bottom - row1_bottom).abs() < 0.01,
            "結合が2行目の下端まで延びていない: {merged_bottom} vs {row1_bottom}");
        // 行の境の横線が、結合の中(左半分)を横切らない
        let boundary = b1.top_mm;
        for r in s.rules.iter().filter(|r| r.at[1] == r.at[3] && (r.at[1] - boundary).abs() < 0.01) {
            assert!(r.at[0] >= 50.0 - 0.01,
                "結合の中を横線が横切った: x {}..{}", r.at[0], r.at[2]);
        }
    }
}

#[cfg(test)]
mod gridcol_tests {
    use super::*;

    fn cell(s: &str) -> Cellbox {
        Cellbox {
            paragraphs: vec![Paragraph {
                runs: vec![Run {
                    text: s.into(), size_pt: Some(10.5), font: None, fmt: Default::default() }],
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    fn rules_of(col_mm: Vec<f32>) -> Vec<crate::doc::Rule> {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let d = Document { odf_grid_squared: false, odf_pkg: None, list_defs: Default::default(), box_lists: Vec::new(), keep: None, html_keep: None, macro_parts: Vec::new(), hidden_sections: Default::default(), odf_compat: None, odf_source: false, odf_fonts: Vec::new(), outline_num: Vec::new(), odf_draw_defs: Vec::new(), font_east_stated: false, lang_asian: None, lang_default: Default::default(), odf_default: Default::default(), ind_default: Default::default(), align: None, no_html_auto_space: false, kern: None, page_start: None, wrap_trail_spaces: false, kinsoku_rules: Default::default(), balance_sbcs: false, font_latin: None, color: None, shapes: Vec::new(), note_ids_taken: Vec::new(), template: None, theme_colors: Vec::new(), theme_line_pt: Vec::new(), space_after_pt: None, line_spacing: None, attrs: Vec::new(), styles: Vec::new(), styles_new: Vec::new(),  footnote_fmt: Default::default(), size_pt: None, endnote_fmt: Default::default(),
            font: None,
            page: None,
            sect_raw: None, footnotes: Vec::new(), header: Default::default(), footer: Default::default(), page_color: None, watermark: None, ink: Vec::new(), track_author: None, hyphenate: false, compress_punct: false, sect_hf: Default::default(), title_pg: false, first_header: None, first_footer: None, even_odd: false, even_header: None, even_footer: None, protection: None, props: Default::default(), vertical: false, tracked_changes: false, docx_settings: Default::default(),
            blocks: vec![Block::Table(Table {
                col_mm,
                rows: vec![vec![cell("項目"), cell("値")]],
        ..Default::default()
    })], text_boxes: Default::default(), box_reader: Default::default() };
        layout(&d, &m, &Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0}).rules
    }

    #[test]
    fn column_width_specs_take_effect() {
        // 30mm + 70mm の2列。縦線が 0, 30, 100 に立つ
        let rules = rules_of(vec![30.0, 70.0]);
        let mut vx: Vec<f32> = rules.iter().filter(|r| r.at[0] == r.at[2]).map(|r| r.at[0]).collect();
        vx.sort_by(f32::total_cmp);
        vx.dedup_by(|a, b| (*a - *b).abs() < 0.01);
        assert_eq!(vx.len(), 3, "{vx:?}");
        assert!((vx[1] - 30.0).abs() < 0.01, "指定した列幅で立っていない: {vx:?}");
    }

    #[test]
    fn specs_over_the_line_length_shrink_proportionally() {
        // 120+80=200mm を 100mm に。比率 3:2 のまま 60/40 になる
        let rules = rules_of(vec![120.0, 80.0]);
        let mut vx: Vec<f32> = rules.iter().filter(|r| r.at[0] == r.at[2]).map(|r| r.at[0]).collect();
        vx.sort_by(f32::total_cmp);
        vx.dedup_by(|a, b| (*a - *b).abs() < 0.01);
        assert!((vx[1] - 60.0).abs() < 0.1, "比率が守られていない: {vx:?}");
        assert!((vx[2] - 100.0).abs() < 0.1, "右へはみ出した: {vx:?}");
    }
}

#[cfg(test)]
mod empty_line_tests {
    use super::*;

    #[test]
    fn an_empty_paragraph_still_holds_a_line() {
        // 持たないと、後ろの行のバイト勘定がずれてカーソルが合わなくなる
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let d = Document::plain("一行目\n\n三行目");
        let s = layout(&d, &m, &Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0});
        let body: Vec<&Line> = s.lines.iter().filter(|l| l.from_body).collect();
        assert_eq!(body.len(), 3, "空行が消えた: {} 行", body.len());
        assert!(body[1].cells.is_empty());
        // 3行目は2行ぶん下にある
        assert!((body[2].y_mm - body[0].y_mm - 12.0).abs() < 0.01);
    }
}

#[cfg(test)]
mod byte0_tests {
    use super::*;

    fn lines(text: &str, measure: f32) -> Vec<Line> {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let d = Document::plain(text);
        layout(&d, &m, &Frame { measure_mm: measure, line_height_mm: 6.0, y0_mm: 20.0})
            .lines
    }

    #[test]
    fn wrapping_keeps_line_byte_positions_matching_the_text() {
        let _lang = crate::font::lang_lock();
        // 「行の文字数 + 1」で数えると、折り返した行の数だけずれていた
        let text = "あ".repeat(40); // 100mm に入らないので折り返す
        let ls = lines(&text, 100.0);
        assert!(ls.len() >= 2, "折り返していない");
        for l in &ls {
            // byte0 の位置の字が、その行の先頭の字と一致する
            let head = text[l.byte0..].chars().next().unwrap();
            assert_eq!(head, l.cells[0].ch, "byte0 がずれている");
        }
        // 連結すると本文に戻る(空白落ちのない文)
        let total: usize = ls.iter().map(|l| l.byte_end() - l.byte0).sum();
        assert_eq!(total, text.len());
    }

    #[test]
    fn dropped_whitespace_does_not_shift_positions() {
        // 行末で捨てた空白のぶん、次の行の byte0 が進んでいること
        let text = format!("{} {}", "a".repeat(40), "b".repeat(40));
        let ls = lines(&text, 60.0);
        assert!(ls.len() >= 2);
        let l2 = &ls[1];
        let head = text[l2.byte0..].chars().next().unwrap();
        assert_eq!(head, l2.cells[0].ch, "落ちた空白の勘定が入っていない");
    }

    /// **全角スペースの字下げが、全角の幅で出る。**
    ///
    /// 2026-08-30、内閣府の告知書で見つけました。日本の書類は `w:ind` を
    /// 使わず全角スペースで字下げすることが多く、この文書も宛名の前に9字
    /// 置いていました。2つの穴が重なっていました。
    ///
    /// . 段落の1行目の頭の空白まで「行頭の空白」として捨てていた
    /// . 捨てずに残しても、セルには**半角スペースを入れて**いた。紙に
    ///   出すときは字を繋げて1つの塊で書くので、送りが書体の半角の幅
    ///   (12pt に対して 3.48pt)になり、9字で 76.7pt ずれていました
    #[test]
    fn an_ideographic_space_indents_by_its_full_width() {
        let ls = lines("\u{3000}\u{3000}\u{3000}様", 100.0);
        let cs = &ls[0].cells;
        assert_eq!(cs.len(), 4, "字下げの空白が落ちた: {cs:?}");
        assert_eq!(cs[0].ch, '\u{3000}', "半角スペースに置き替わっている");
        // 「様」が全角3つぶん右に居ること(幅は書体で決まるので、字の幅で見る)
        let zen = cs[3].w_mm;
        assert!((cs[3].x_mm - zen * 3.0).abs() < 0.05,
                "字下げが全角3つぶんでない: x={} 全角={}", cs[3].x_mm, zen);
        // 折り返した行の頭の空白は、今までどおり捨てる
        let ls = lines("あああ ええええ", 12.0);
        assert!(ls.len() >= 2, "折り返していない");
        assert_ne!(ls[1].cells[0].ch, ' ', "折り返した行の頭に空白が残った");
    }

    #[test]
    fn still_matches_across_paragraphs() {
        let text = "一つ目\n二つ目の段落\n三";
        let ls = lines(text, 100.0);
        for l in &ls {
            if l.cells.is_empty() { continue }
            let head = text[l.byte0..].chars().next().unwrap();
            assert_eq!(head, l.cells[0].ch);
        }
    }

    #[test]
    fn the_bullet_mark_is_not_counted_in_byte_positions() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let mut d = Document::plain("項目");
        if let Block::Para(p) = &mut d.blocks[0] { p.list = ListKind::Bullet }
        let s = layout(&d, &m, &Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0});
        let l = &s.lines[0];
        assert_eq!(l.byte0, 0);
        // 印(・)ぶんが byte_end に乗っていない
        assert_eq!(l.byte_end(), "項目".len(), "印が本文のバイトに混ざった");
    }
}

#[cfg(test)]
mod run_edit_tests {
    use super::*;

    fn bold_spans(d: &Document) -> Vec<(String, bool)> {
        d.paragraphs()
            .flat_map(|p| p.runs.iter())
            .map(|r| (r.text.clone(), r.fmt.bold))
            .collect()
    }

    #[test]
    fn bold_can_cover_only_part_of_a_paragraph() {
        let mut d = Document::plain("防火戸の仕様を確認");
        let s = "防火戸の".len();
        let e = "防火戸の仕様".len();
        d.apply_char_format(s..e, |f| f.bold = true);
        assert_eq!(
            bold_spans(&d),
            vec![
                ("防火戸の".into(), false),
                ("仕様".into(), true),
                ("を確認".into(), false)
            ],
            "選択の字だけが太字になっていない"
        );
    }

    #[test]
    fn partial_formatting_survives_typing() {
        let mut d = Document::plain("防火戸の仕様を確認");
        let s = "防火戸の".len();
        let e = "防火戸の仕様".len();
        d.apply_char_format(s..e, |f| f.bold = true);
        // 「仕様」の後ろに「書」を打った(1回の編集 = 1箇所の置き換え)
        d.set_body_text("防火戸の仕様書を確認");
        assert_eq!(
            bold_spans(&d),
            vec![
                ("防火戸の".into(), false),
                ("仕様書".into(), true),
                ("を確認".into(), false)
            ],
            "太字の中に打った字が太字にならない・境が流された"
        );
        // 頭に打っても境は動かない
        d.set_body_text("この防火戸の仕様書を確認");
        assert_eq!(bold_spans(&d)[1], ("仕様書".into(), true), "頭への挿入で境がずれた");
    }

    #[test]
    fn clearing_inside_the_selection_keeps_the_boundaries() {
        let mut d = Document::plain("あいうえお");
        d.apply_char_format(3..12, |f| f.bold = true); // いうえ
        d.set_body_text("あいえお"); // 「う」を消した
        assert_eq!(
            bold_spans(&d),
            vec![("あ".into(), false), ("いえ".into(), true), ("お".into(), false)],
            "削除で境が流された"
        );
    }

    #[test]
    fn pressing_enter_mid_document_does_not_shift_later_properties() {
        // 旧方式(段落番号で写す)の持病: 段落の増減で下の段落の性質がずれた
        let mut d = Document::plain("一\n二\n三");
        let start = "一\n二".len();
        d.apply_align(start + 1..start + 1, Align::Center); // 「三」を中央に
        if let Block::Para(p) = &mut d.blocks[2] {
            p.shade = Some("FFF2CC".into());
        }
        // 「二」の後ろで Enter
        d.set_body_text("一\n二\n\n三");
        let ps: Vec<&Paragraph> = d.paragraphs().collect();
        assert_eq!(ps.len(), 4);
        assert_eq!(ps[3].align, Align::Center, "下の段落の揃えがずれた");
        assert_eq!(ps[3].shade.as_deref(), Some("FFF2CC"), "下の段落の帯がずれた");
        // 割った両方が段落の性質を持つ(Word と同じ)。下へ「ずれる」のとは違う
        assert_eq!(ps[2].shade.as_deref(), Some("FFF2CC"));
        // undo(= 逆向きの1回の編集)でも戻る
        d.set_body_text("一\n二\n三");
        let ps: Vec<&Paragraph> = d.paragraphs().collect();
        assert_eq!(ps[2].align, Align::Center, "undo で揃えが消えた");
    }

    #[test]
    fn editing_does_not_move_the_table() {
        // 旧方式は打鍵のたびに表が末尾へ動いていた
        let mut d = Document::plain("前\n後");
        d.blocks.insert(1, Block::Table(Table {
            col_mm: vec![],
            rows: vec![vec![Cellbox::default()]],
        ..Default::default()
    }));
        d.set_body_text("前に足す\n後");
        let kinds: Vec<&str> = d.blocks.iter().map(|b| match b {
            Block::Para(_) => "段落",
            Block::Table(_) => "表",
        }).collect();
        assert_eq!(kinds, vec!["段落", "表", "段落"], "表が動いた: {kinds:?}");
    }

    #[test]
    fn merging_paragraphs_keeps_the_first_ones_properties() {
        let mut d = Document::plain("一\n二");
        d.apply_align(0..0, Align::Center);
        // 「一」と「二」の間の改行を消した
        d.set_body_text("一二");
        let ps: Vec<&Paragraph> = d.paragraphs().collect();
        assert_eq!(ps.len(), 1);
        assert_eq!(ps[0].align, Align::Center, "合流で頭の性質が消えた");
        assert_eq!(ps[0].runs[0].text, "一二");
    }

    #[test]
    fn size_and_font_apply_only_to_the_selection() {
        let mut d = Document::plain("見出しと本文");
        d.apply_size(0.."見出し".len(), |_| 16.0);
        d.apply_font(0.."見出し".len(), Some("ゴシック".into()));
        let runs: Vec<&Run> = d.paragraphs().flat_map(|p| p.runs.iter()).collect();
        assert_eq!(runs.len(), 2);
        assert_eq!(runs[0].size_pt, Some(16.0));
        assert_eq!(runs[0].font.as_deref(), Some("ゴシック"));
        assert_eq!(runs[1].size_pt, None, "選択の外まで変わった");
        assert_eq!(runs[1].font, None);
    }

    #[test]
    fn reads_the_format_at_the_caret() {
        let mut d = Document::plain("あ太字い");
        d.apply_char_format(3..9, |f| f.bold = true);
        assert!(!d.char_format_at(0..0).bold, "頭で太字と言った");
        assert!(d.char_format_at(9..9).bold, "太字の直後で太字と言わない");
        assert!(!d.char_format_at(12..12).bold, "太字の外で太字と言った");
    }
}

#[cfg(test)]
mod ref_field_tests {
    use super::*;

    fn field_doc() -> Document {
        let mut d = Document::plain("仕様は3ページを見る");
        let s = "仕様は".len();
        let e = "仕様は3ページ".len();
        d.apply_field(s..e, Some(RefField { name: "様式".into(), page: false }));
        d
    }

    #[test]
    fn a_reference_survives_editing_and_typing_around_it() {
        let mut d = field_doc();
        // 参照の前に打つ
        d.set_body_text("この仕様は3ページを見る");
        let f: Vec<_> = d.paragraphs().flat_map(|p| p.runs.iter())
            .filter(|r| r.fmt.field.is_some())
            .map(|r| r.text.clone())
            .collect();
        assert_eq!(f, vec!["3ページ"], "参照が前の打鍵で壊れた");
        // 参照の直後に打っても、参照は伸びない
        let e = "この仕様は3ページ".len();
        let mut t = d.body_text();
        t.insert(e, '目');
        d.set_body_text(&t);
        let f: Vec<_> = d.paragraphs().flat_map(|p| p.runs.iter())
            .filter(|r| r.fmt.field.is_some())
            .map(|r| r.text.clone())
            .collect();
        assert_eq!(f, vec!["3ページ"], "打った字が参照に呑まれた");
    }

    #[test]
    fn editing_inside_a_reference_turns_it_into_plain_text() {
        let mut d = field_doc();
        // 「3ページ」の中の「ペ」を消した
        d.set_body_text("仕様は3ージを見る");
        assert!(d.paragraphs().flat_map(|p| p.runs.iter())
            .all(|r| r.fmt.field.is_none()),
            "壊れた参照が参照のまま残った");
        assert_eq!(d.body_text(), "仕様は3ージを見る", "本文まで変わった");
    }

    /// Two references in two paragraphs: only the one the range touches is
    /// worked out again (F9 on a selection or at the caret)
    #[test]
    fn only_the_references_in_the_range_are_recalculated() {
        let mut d = Document::plain("");
        let mk = |text: &str, name: &str| {
            let mut p = Paragraph {
                runs: vec![Run { text: text.into(), size_pt: None, font: None, fmt: Default::default() }],
                ..Default::default()
            };
            p.runs[0].fmt.field = Some(RefField { name: name.into(), page: true });
            Block::Para(p)
        };
        d.blocks = vec![mk("3", "a"), mk("4", "b")];
        // the caret at the end of the first result touches it, not the second
        assert_eq!(d.body_text(), "3\n4");
        let n = d.refresh_fields_in(Some(1..1), |_, _| Some("9".into()));
        assert_eq!(n, 1);
        assert_eq!(d.body_text(), "9\n4");
        // a range over both
        assert_eq!(d.refresh_fields_in(Some(0..3), |_, _| Some("7".into())), 2);
        assert_eq!(d.body_text(), "7\n7");
        // a range between them touches none
        let mut d2 = Document::plain("");
        d2.blocks = vec![mk("3", "a"), mk("", "x"), mk("4", "b")];
        d2.blocks[1] = Block::Para(Paragraph::default());
        assert_eq!(d2.refresh_fields_in(Some(2..2), |_, _| Some("1".into())), 0);
    }

    #[test]
    fn a_field_is_found_at_the_caret() {
        let d = field_doc(); // "仕様は" + a reference of 4 bytes... + "を見る"
        let (s, e) = ("仕様は".len(), "仕様は3ページ".len());
        assert!(d.field_in(s..s), "the caret at the start of the result");
        assert!(d.field_in(e..e), "the caret at the end of the result");
        assert!(d.field_in(s + 1..s + 1), "the caret inside the result");
        assert!(!d.field_in(0..0), "the caret before the result");
        assert!(!d.field_in(e + 1..e + 1), "the caret after the result");
        assert!(d.field_in(0..d.body_text().len()), "a selection over the result");
    }

    #[test]
    fn a_line_of_a_table_of_contents_is_a_field() {
        let mut d = Document::plain("本文\n目次の行");
        d.blocks = d
            .blocks
            .into_iter()
            .enumerate()
            .map(|(i, b)| match b {
                Block::Para(mut p) if i == 1 => {
                    p.style = ParaStyle::Toc(1);
                    Block::Para(p)
                }
                b => b,
            })
            .collect();
        assert!(!d.field_in(0..0));
        assert!(d.field_in("本文\n".len() + 3..("本文\n".len() + 3)));
        // The result of a `TOC` field of a docx is marked, not styled
        let mut d = Document::plain("本文\n目次の行");
        if let Block::Para(p) = &mut d.blocks[1] {
            p.toc = true;
        }
        assert!(d.field_in("本文\n".len() + 3..("本文\n".len() + 3)));
        assert!(!d.field_in(0..0));
    }

    #[test]
    fn a_references_value_can_be_recalculated() {
        let mut d = field_doc();
        let n = d.refresh_fields(|name, page| {
            assert_eq!(name, "様式");
            assert!(!page);
            Some("5ページ".into())
        });
        assert_eq!(n, 1);
        assert_eq!(d.body_text(), "仕様は5ページを見る");
        // 同じ値ならもう数えない
        assert_eq!(d.refresh_fields(|_, _| Some("5ページ".into())), 0);
    }

    #[test]
    fn bolding_over_a_reference_keeps_the_reference() {
        let mut d = field_doc();
        d.apply_char_format(0..d.body_text().len(), |f| f.bold = true);
        let r: Vec<_> = d.paragraphs().flat_map(|p| p.runs.iter())
            .filter(|r| r.fmt.field.is_some()).collect();
        assert_eq!(r.len(), 1, "太字で参照が消えた");
        assert!(r[0].fmt.bold);
    }
}

#[cfg(test)]
mod hyphen_tests {
    use super::*;

    #[test]
    fn english_words_break_at_syllables_with_a_hyphen() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let text = "The quick information hyphenation representation communication demonstration";
        let mut d = Document::plain(text);
        d.hyphenate = true;
        let s = layout(&d, &m, &Frame { measure_mm: 45.0, line_height_mm: 6.0, y0_mm: 20.0});
        let joined: Vec<String> = s.lines.iter().map(|l| l.text()).collect();
        assert!(joined.iter().any(|l| l.ends_with('-')),
            "no line ends with a hyphen: {joined:?}");
        // A space at the end of a line hangs into the margin (as in Word), so
        // the measure is checked without it
        for l in &s.lines {
            let hang: f32 = l.cells.iter().rev().take_while(|c| c.ch == ' ').map(|c| c.w_mm).sum();
            let w = l.width_mm() - hang;
            assert!(w <= 45.1, "line longer than the measure: {w} {:?}", l.text());
        }
        // Apart from the hyphens, no character is lost
        let got: String = s.lines.iter().flat_map(|l| l.cells.iter())
            .map(|c| c.ch).filter(|c| *c != '-' && *c != ' ').collect();
        let want: String = text.chars().filter(|c| *c != ' ').collect();
        assert_eq!(got, want, "hyphenation lost characters");
    }

    #[test]
    fn no_split_means_no_change() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let d = Document::plain("The quick information hyphenation");
        let s = layout(&d, &m, &Frame { measure_mm: 45.0, line_height_mm: 6.0, y0_mm: 20.0});
        assert!(s.lines.iter().all(|l| !l.text().ends_with('-')),
            "設定していないのに折った");
    }
}

#[cfg(test)]
mod dropcap_tests {
    use super::*;

    #[test]
    fn the_first_character_is_large_and_the_rest_is_set_narrow() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let mut d = Document::plain(&format!("春{}", "はあけぼの。".repeat(8)));
        if let Block::Para(p) = &mut d.blocks[0] {
            p.dropcap = true;
        }
        let s = layout(&d, &m, &Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0});
        let cap = &s.lines[0];
        assert_eq!(cap.text(), "春");
        assert!(cap.cells[0].size_pt > 25.0, "頭の字が大きくない: {}", cap.cells[0].size_pt);
        // 本文は頭の字の右から始まり、バイト位置は「春」の後ろから
        let body = &s.lines[1];
        assert!(body.cells[0].x_mm > cap.cells[0].w_mm - 0.5, "本文が頭の字に重なる");
        assert_eq!(body.byte0, "春".len(), "バイト勘定がずれた");
        // 文字は一つも失われない
        let got: String = s.lines.iter().flat_map(|l| l.cells.iter()).map(|c| c.ch).collect();
        assert_eq!(got.chars().count(), format!("春{}", "はあけぼの。".repeat(8)).chars().count());
    }
}

#[cfg(test)]
mod dropcap_odf_tests {
    use super::*;

    /// An odt's drop cap (`style:drop-cap`): the capital covers its lines, stands on the baseline
    /// of the last of them, and only those lines are set narrow
    #[test]
    fn a_drop_cap_of_three_lines_narrows_three_lines_only() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let text = format!("春{}", "はあけぼの。".repeat(30));
        let mut d = Document::plain(&text);
        if let Block::Para(p) = &mut d.blocks[0] {
            p.dropcap = true;
            p.dropcap_odf = Some(DropCapOdf { lines: 3, length: 1, distance_mm: 2.0, style: None });
        }
        let s = layout(&d, &m, &Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0 });
        let cap = &s.lines[0];
        assert_eq!(cap.text(), "春");
        // Three lines high: the size grows with the number of lines
        assert!(cap.cells[0].size_pt > 30.0, "{}", cap.cells[0].size_pt);
        let body: Vec<&Line> = s.lines.iter().skip(1).collect();
        assert!(body.len() > 4);
        // The cap stands on the baseline of the third line
        assert!((cap.y_mm + cap.dip_mm - (body[2].y_mm + body[2].dip_mm)).abs() < 0.01, "{} {}", cap.y_mm, body[2].y_mm);
        // The first three lines begin right of the capital, the rest at the margin
        let (x0, x3) = (body[0].cells[0].x_mm, body[3].cells[0].x_mm);
        assert!(x0 > cap.cells[0].w_mm + 1.9, "{x0}");
        assert!(x3 < 0.5, "{x3}");
        assert!(body[2].cells[0].x_mm > cap.cells[0].w_mm, "the third line is narrow too");
        // The lines before the margin are as wide as the room allows: a line past the third
        // holds more letters than one beside the capital
        assert!(body[3].cells.len() > body[0].cells.len(), "{} {}", body[3].cells.len(), body[0].cells.len());
        let got: usize = s.lines.iter().map(|l| l.cells.len()).sum();
        assert_eq!(got, text.chars().count());
    }

    /// A paragraph with fewer lines than the drop cap covers gets a capital that covers the
    /// lines there are, and the paragraph is no higher for it (LibreOffice 25.2); with one line
    /// the capital is the size of the text and only set apart by the distance
    #[test]
    fn a_short_paragraph_shrinks_its_drop_cap() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let cap = |text: &str, lines: u8| -> (Vec<Line>, f32) {
            let mut d = Document::plain(&format!("{text}\nafter"));
            if let Block::Para(p) = &mut d.blocks[0] {
                p.dropcap = true;
                p.dropcap_odf = Some(DropCapOdf { lines, length: 1, distance_mm: 2.0, style: None });
            }
            let s = layout(&d, &m, &Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0 });
            let after = s.lines.iter().find(|l| l.text() == "after").expect("the paragraph after").y_mm;
            (s.lines, after)
        };
        let long = format!("春{}", "はあけぼの。".repeat(30));
        // Two lines under a cap of four: the capital covers two lines, as high as a cap of two
        let two = "春はあけぼの。やうやう白くなりゆく山ぎは、少しあかりて、紫だちたる";
        let (lines4, after4) = cap(two, 4);
        let (lines2, after2) = cap(two, 2);
        let text_lines = |ls: &[Line]| ls.iter().filter(|l| l.from_body && l.text() != "after").count() - 1;
        assert_eq!(text_lines(&lines4), 2, "the case this test is for does not arise");
        let size = |ls: &[Line]| ls[0].cells[0].size_pt;
        assert!(size(&lines4) < size(&cap(&long, 4).0), "the capital did not shrink");
        assert!((size(&lines4) - size(&lines2)).abs() < 0.01, "{} {}", size(&lines4), size(&lines2));
        assert!((after4 - after2).abs() < 0.01, "{after4} {after2}");
        // A paragraph of one line: the capital is the size of the text
        let (one, _) = cap("春", 3);
        assert!(one[0].cells[0].size_pt < 14.0, "{}", one[0].cells[0].size_pt);
    }

    #[test]
    fn a_drop_cap_takes_the_letters_it_asks_for() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let mut d = Document::plain(&format!("春夏{}", "はあけぼの。".repeat(10)));
        if let Block::Para(p) = &mut d.blocks[0] {
            p.dropcap = true;
            p.dropcap_odf = Some(DropCapOdf { lines: 2, length: 2, distance_mm: 0.0, style: None });
        }
        let s = layout(&d, &m, &Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0 });
        assert_eq!(s.lines[0].text(), "春夏");
        assert_eq!(s.lines[1].byte0, "春夏".len());
    }
}

#[cfg(test)]
mod column_tests {
    use super::*;

    fn folded(n_lines: usize, cols: u8) -> Sheet {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let text = (1..=n_lines).map(|i| format!("{i} 行目")).collect::<Vec<_>>().join("\n");
        let d = Document::plain(&text);
        let pg = PageSetup { columns: cols, ..Default::default() };
        let mut s = layout(&d, &m, &Frame {
            measure_mm: pg.column_measure_mm(),
            line_height_mm: 6.4,
            y0_mm: 24.0
        });
        crate::fold_columns(&mut s, &pg, 24.0);
        s
    }

    fn with_column_break(cols: u8) -> Sheet {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let mut d = Document::plain("one\ntwo\nthree");
        if let Block::Para(p) = &mut d.blocks[1] {
            p.column_break_before = true;
        }
        let pg = PageSetup { columns: cols, ..Default::default() };
        let mut s = layout(&d, &m, &Frame { measure_mm: pg.column_measure_mm(), line_height_mm: 6.4, y0_mm: 24.0 });
        crate::fold_columns_at(&mut s, &pg, 24.0, &crate::column_break_paras(&d));
        s
    }

    /// A document of `n` one-line paragraphs in two columns; `change` alters the blocks
    fn two_columns(n: usize, change: impl Fn(&mut Vec<Block>)) -> (Sheet, PageSetup) {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let mut d = Document::plain(&(0..n).map(|i| format!("p{i}")).collect::<Vec<_>>().join("\n"));
        change(&mut d.blocks);
        let pg = PageSetup { columns: 2, ..Default::default() };
        d.page = Some(pg);
        let mut s = layout(&d, &m, &Frame { measure_mm: pg.column_measure_mm(), line_height_mm: 6.4, y0_mm: 24.0 });
        crate::fold_columns_at(&mut s, &pg, 24.0, &crate::column_break_paras(&d));
        (s, pg)
    }

    fn place_of(s: &Sheet, t: &str) -> (bool, f32) {
        let l = s.lines.iter().find(|l| l.text().trim_end() == t).unwrap_or_else(|| panic!("no line {t}: {:?}", s.lines.iter().map(|l| l.text()).collect::<Vec<_>>()));
        (l.cells[0].x_mm > 60.0, l.y_mm)
    }

    /// The rules of the foot of a page hold at the foot of a column: a heading goes to the next
    /// column with the paragraph it stays with (`w:keepNext`), and a paragraph leaves no single
    /// line behind (`w:widowControl`, ECMA-376 17.3.1.15 and 17.3.1.44)
    #[test]
    fn a_heading_does_not_stay_alone_at_the_foot_of_a_column() {
        let (plain, _) = two_columns(70, |_| ());
        let last = plain.lines.iter().rposition(|l| l.cells[0].x_mm < 60.0 && l.y_mm < 290.0).unwrap();
        let (s, _) = two_columns(70, |b| {
            if let Block::Para(p) = &mut b[last] {
                p.keep_next = Some(true);
            }
        });
        assert!(!place_of(&s, &format!("p{}", last - 1)).0);
        assert_eq!(place_of(&s, &format!("p{last}")), (true, 24.0), "the heading starts the next column");
        // Two lines, the first of which would end the column
        let two = |b: &mut Vec<Block>, widow: bool| {
            if let Block::Para(p) = &mut b[last] {
                p.runs[0].text = "one\ntwo".into();
                p.widow_control = Some(widow);
            }
        };
        assert!(place_of(&two_columns(70, |b| two(b, true)).0, "one").0, "both lines go");
        assert!(!place_of(&two_columns(70, |b| two(b, false)).0, "one").0, "the first line stays");
    }

    /// A table row goes to the next column whole, and its rules with it
    #[test]
    fn a_table_row_is_not_divided_between_columns() {
        for before in 24..34 {
            let (s, pg) = two_columns(before, |b| {
                let cell = |t: &str| Cellbox { paragraphs: vec![Paragraph { runs: vec![Run { text: t.into(), size_pt: None, font: None, fmt: Default::default() }], ..Default::default() }], ..Default::default() };
                b.push(Block::Table(Table { rows: (0..6).map(|_| vec![cell("a"), cell("b\nc\nd")]).collect(), ..Default::default() }));
            });
            for r in 0..6 {
                let ys: Vec<(bool, f32)> = s.lines.iter().filter(|l| matches!(l.cell, Some((_, row, _)) if row == r)).map(|l| (l.x0_mm > 60.0, l.y_mm)).collect();
                assert!(ys.iter().all(|y| y.0 == ys[0].0), "row {r} after {before} paragraphs: {ys:?}");
            }
            assert!(s.lines.iter().all(|l| l.y_mm < pg.h_mm), "all on one page");
            assert!(s.rules.iter().all(|r| r.at[1].max(r.at[3]) <= pg.h_mm - pg.bottom_mm + 0.5), "{before}: a rule below the column");
        }
    }

    #[test]
    fn a_column_break_starts_the_paragraph_in_the_next_column() {
        let s = with_column_break(2);
        let pg = PageSetup { columns: 2, ..Default::default() };
        let x = |i: usize| s.lines[i].cells[0].x_mm;
        // "one" in the left column; "two" at the top of the right column; "three" follows it
        assert!(x(0) < pg.column_measure_mm());
        assert!(x(1) >= pg.column_measure_mm(), "{}", x(1));
        assert!((s.lines[1].y_mm - s.lines[0].y_mm).abs() < 0.01);
        assert!(x(2) >= pg.column_measure_mm());
        assert!(s.lines[2].y_mm > s.lines[1].y_mm);
    }

    /// `w:cols` (ECMA-376 17.6.4, 17.6.3) is read as it is written and written back as it is read
    #[test]
    fn the_columns_of_a_section_are_read_and_written_as_they_are() {
        let read = |x: &str| PageSetup::columns_of(x);
        assert_eq!(read("<w:sectPr/>").0, 1);
        let (n, c) = read(r#"<w:sectPr><w:cols w:num="3" w:space="709" w:sep="1"/></w:sectPr>"#);
        assert_eq!(n, 3);
        assert!(c.sep && (c.gap_mm - 12.5).abs() < 0.01, "{c:?}");
        let (n, c) = read(r#"<w:cols w:num="2" w:equalWidth="0"><w:col w:w="2640" w:space="720"/><w:col w:w="6000"/></w:cols>"#);
        assert_eq!(n, 2);
        assert!((c.widths_mm[0] - 46.57).abs() < 0.01 && (c.gaps_mm[0] - 12.7).abs() < 0.01 && (c.widths_mm[1] - 105.83).abs() < 0.01, "{c:?}");
        // equalWidth true: the col elements are ignored (17.6.4 example)
        let (n, c) = read(r#"<w:cols w:num="3" w:space="1440" w:equalWidth="1"><w:col w:w="2880" w:space="2880"/><w:col w:w="2880" w:space="1440"/><w:col w:w="2880"/></w:cols>"#);
        assert_eq!((n, c.widths_mm[0]), (3, 0.0));
        for xml in [
            r#"<w:cols w:num="2" w:space="425"/>"#,
            r#"<w:cols w:num="3" w:space="709" w:sep="1"/>"#,
            r#"<w:cols w:num="2" w:sep="1" w:equalWidth="0"><w:col w:w="2640" w:space="720"/><w:col w:w="6000"/></w:cols>"#,
        ] {
            let (n, spec) = read(xml);
            let pg = PageSetup { columns: n, col_spec: spec, ..Default::default() };
            assert_eq!(pg.cols_xml(), xml);
        }
        assert_eq!(PageSetup::default().cols_xml(), "");
    }

    /// Columns of different width: the text of each column is set at its own width, the next
    /// column starts after the first and the space it has, and a line stands in the middle of
    /// that space when `w:sep` is on
    #[test]
    fn columns_of_different_width_have_their_own_measure_and_a_line_between() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let text = (1..=60).map(|i| format!("{i} 行目")).collect::<Vec<_>>().join("\n");
        let mut d = Document::plain(&text);
        let mut spec = ColumnSpec::NONE;
        spec.widths_mm[..2].copy_from_slice(&[50.0, 100.0]);
        spec.gaps_mm[0] = 10.0;
        spec.sep = true;
        let pg = PageSetup { columns: 2, col_spec: spec, ..Default::default() };
        d.page = Some(pg);
        let mut s = layout(&d, &m, &Frame { measure_mm: 50.0, line_height_mm: 6.4, y0_mm: 24.0 });
        crate::fold_columns_at(&mut s, &pg, 24.0, &crate::column_break_paras(&d));
        let right: Vec<&Line> = s.lines.iter().filter(|l| l.cells[0].x_mm >= 59.0).collect();
        assert!(!right.is_empty(), "no line in the second column");
        assert!(right.iter().all(|l| (l.cells[0].x_mm - 60.0).abs() < 0.01), "the second column starts at 50 + 10 mm");
        // A paragraph that starts in the second column is set at its width (100 mm), not the
        // first column's (50 mm)
        let mut long = Document::plain(&"word ".repeat(0));
        long.blocks.clear();
        for _ in 0..40 {
            let mut p = Paragraph::default();
            p.runs.push(Run { text: "the quick brown fox jumps over the lazy dog and then keeps running over the hills".into(), size_pt: Some(10.5), font: None, fmt: Default::default() });
            long.blocks.push(Block::Para(p));
        }
        long.page = Some(pg);
        let mut s2 = layout(&long, &m, &Frame { measure_mm: 50.0, line_height_mm: 6.4, y0_mm: 24.0 });
        crate::fold_columns_at(&mut s2, &pg, 24.0, &crate::column_break_paras(&long));
        // The space at a line's end may stand past the margin; how far depends on the font
        let wide = |l: &Line| l.cells.iter().rfind(|c| c.ch != ' ').map_or(0.0, |c| c.x_mm + c.w_mm) - l.cells[0].x_mm;
        let left_max = s2.lines.iter().filter(|l| l.cells[0].x_mm < 59.0).map(wide).fold(0.0f32, f32::max);
        let right_max = s2.lines.iter().filter(|l| l.cells[0].x_mm >= 59.0).map(wide).fold(0.0f32, f32::max);
        assert!(left_max <= 50.5, "first column {left_max}");
        assert!(right_max > 60.0, "second column {right_max}");
        let sep: Vec<&Rule> = s.rules.iter().filter(|r| r.at[0] == r.at[2]).collect();
        assert_eq!(sep.len(), 1, "{:?}", s.rules);
        assert!((sep[0].at[0] - 55.0).abs() < 0.01, "in the middle of the 10 mm space: {}", sep[0].at[0]);
    }

    /// Each section is folded into the columns of its own (ECMA-376 17.6.4): a one-column
    /// section, then a continuous section of two columns, then one column again. The columns
    /// of the middle section are balanced (17.6.22), each as high as the text needs, and the
    /// last section goes on below them, in the full width.
    #[test]
    fn each_section_has_its_own_columns() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let one = PageSetup::default();
        let two = PageSetup { columns: 2, ..one };
        let mut d = Document::plain("head\nm1\nm2\nm3\nm4\nm5\nm6\ntail");
        let ends = |pg: PageSetup| Some(SectionBreak { raw: String::new(), page: pg, continuous: true, hf: Default::default() });
        if let Block::Para(p) = &mut d.blocks[0] {
            p.sect = ends(one);
        }
        if let Block::Para(p) = &mut d.blocks[6] {
            p.sect = ends(two);
        }
        d.page = Some(one);
        let frame = Frame { measure_mm: one.measure_mm(), line_height_mm: 6.0, y0_mm: 24.0 };
        let mut s = layout(&d, &m, &frame);
        crate::fold_columns_at(&mut s, &one, 24.0, &crate::column_break_paras(&d));
        let at = |t: &str| s.lines.iter().find(|l| l.text() == t).map(|l| (l.cells[0].x_mm, l.y_mm)).unwrap();
        let col2 = one.column_x(1).max(two.column_x(1));
        assert!(col2 > 50.0);
        // the first section is in the full width, the six lines of the second in two columns of three
        assert!(at("head").0 < 1.0);
        assert!(at("m1").0 < 1.0 && at("m3").0 < 1.0, "{:?} {:?}", at("m1"), at("m3"));
        assert!((at("m4").0 - col2).abs() < 0.5 && (at("m6").0 - col2).abs() < 0.5, "{:?}", at("m4"));
        assert!((at("m4").1 - at("m1").1).abs() < 0.01, "the columns start at the same height");
        // the last section starts below the tallest column, in the first column
        assert!(at("tail").0 < 1.0 && at("tail").1 > at("m3").1, "{:?} {:?}", at("tail"), at("m3"));
        assert!(s.breaks.is_empty(), "all in one page: {:?}", s.breaks);
    }

    /// The line between balanced columns (`w:sep`, ECMA-376 17.6.4) runs from the top of the first
    /// line of the columns to the foot of the tallest column: it does not reach the text of the
    /// section that follows
    #[test]
    fn the_line_between_balanced_columns_has_the_height_of_the_columns() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let one = PageSetup::default();
        let mut spec = ColumnSpec::NONE;
        spec.sep = true;
        let two = PageSetup { columns: 2, col_spec: spec, ..one };
        let mut d = Document::plain("head\nm1\nm2\nm3\nm4\nm5\nm6\ntail");
        let ends = |pg: PageSetup| Some(SectionBreak { raw: String::new(), page: pg, continuous: true, hf: Default::default() });
        if let Block::Para(p) = &mut d.blocks[0] {
            p.sect = ends(one);
        }
        if let Block::Para(p) = &mut d.blocks[6] {
            p.sect = ends(two);
        }
        d.page = Some(one);
        let frame = Frame { measure_mm: one.measure_mm(), line_height_mm: 6.0, y0_mm: 24.0 };
        let mut s = layout(&d, &m, &frame);
        crate::fold_columns_at(&mut s, &one, 24.0, &crate::column_break_paras(&d));
        let y = |t: &str| s.lines.iter().find(|l| l.text() == t).map(|l| l.y_mm).unwrap();
        let sep: Vec<&Rule> = s.rules.iter().filter(|r| r.at[0] == r.at[2]).collect();
        assert_eq!(sep.len(), 1, "{:?}", s.rules);
        // the top of the first line of the columns (the lines hold their baseline)
        assert!((sep[0].at[1] - (y("m1") - BASE_UP_MM)).abs() < 0.01, "top {} / m1 {}", sep[0].at[1], y("m1"));
        // the foot of the columns: below the last line of the tallest column, above the text that follows
        assert!(sep[0].at[3] > y("m3") && sep[0].at[3] <= y("tail") - BASE_UP_MM + 0.01, "end {} / m3 {} / tail {}", sep[0].at[3], y("m3"), y("tail"));
    }

    /// A paragraph that runs over from a column into one of another width is set again at the
    /// width of the column it goes on in (`w:equalWidth="0"`, ECMA-376 17.6.4): the lines after
    /// the column's end are as wide as the next column, and the next page starts at the first
    /// column's width again
    #[test]
    fn a_paragraph_is_set_again_at_the_width_of_the_next_column() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let mut spec = ColumnSpec::NONE;
        spec.widths_mm[..2].copy_from_slice(&[50.0, 100.0]);
        spec.gaps_mm[0] = 10.0;
        let pg = PageSetup { columns: 2, col_spec: spec, ..Default::default() };
        let mut d = Document::plain("");
        d.blocks.clear();
        let mut p = Paragraph::default();
        p.runs.push(Run { text: "the quick brown fox jumps over the lazy dog and then keeps running over the hills ".repeat(260), size_pt: Some(10.5), font: None, fmt: Default::default() });
        d.blocks.push(Block::Para(p));
        d.page = Some(pg);
        let mut s = layout(&d, &m, &Frame { measure_mm: 50.0, line_height_mm: 6.4, y0_mm: 24.0 });
        crate::fold_columns_at(&mut s, &pg, 24.0, &crate::column_break_paras(&d));
        // The space at a line's end may stand past the margin; how far depends on the font
        let wide = |l: &Line| l.cells.iter().rfind(|c| c.ch != ' ').map_or(0.0, |c| c.x_mm + c.w_mm) - l.cells[0].x_mm;
        let x0 = |l: &Line| l.cells[0].x_mm;
        let pages = s.breaks.len() + 1;
        let in_page = |l: &Line| s.breaks.iter().filter(|b| **b <= l.y_mm).count();
        assert!(pages >= 6, "one paragraph over many pages: {:?}", s.breaks);
        for pgn in 0..pages {
            let left_max = s.lines.iter().filter(|l| in_page(l) == pgn && x0(l) < 59.0).map(wide).fold(0.0f32, f32::max);
            let right_max = s.lines.iter().filter(|l| in_page(l) == pgn && x0(l) >= 59.0).map(wide).fold(0.0f32, f32::max);
            assert!(left_max <= 50.5, "page {pgn}, first column {left_max}");
            // (the last page may end in its first column)
            assert!((right_max > 60.0 || pgn + 1 == pages) && right_max <= 100.5, "page {pgn}, second column {right_max}");
        }
    }

    /// The same in a continuous section that begins below the title: the first page's columns are
    /// shorter by the title, and the text is wrapped at the width of the column it ends up in
    #[test]
    fn a_paragraph_in_a_section_below_a_title_is_set_at_the_width_of_each_column() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let one = PageSetup::default();
        let mut spec = ColumnSpec::NONE;
        spec.widths_mm[..2].copy_from_slice(&[50.0, 100.0]);
        spec.gaps_mm[0] = 10.0;
        let two = PageSetup { columns: 2, col_spec: spec, ..one };
        let mut d = Document::plain("");
        d.blocks.clear();
        let mut p = Paragraph::default();
        p.runs.push(Run { text: "Title".into(), size_pt: Some(10.5), font: None, fmt: Default::default() });
        d.blocks.push(Block::Para(p));
        if let Block::Para(p) = &mut d.blocks[0] {
            p.sect = Some(SectionBreak { raw: String::new(), page: one, continuous: true, hf: Default::default() });
        }
        let mut p = Paragraph::default();
        p.runs.push(Run { text: "the quick brown fox jumps over the lazy dog and then keeps running over the hills ".repeat(60), size_pt: Some(10.5), font: None, fmt: Default::default() });
        d.blocks.push(Block::Para(p));
        d.page = Some(two);
        let mut s = layout(&d, &m, &Frame { measure_mm: 50.0, line_height_mm: 6.4, y0_mm: 24.0 });
        crate::fold_columns_at(&mut s, &two, 24.0, &crate::column_break_paras(&d));
        // The space at a line's end may stand past the margin; how far depends on the font
        let wide = |l: &Line| l.cells.iter().rfind(|c| c.ch != ' ').map_or(0.0, |c| c.x_mm + c.w_mm) - l.cells[0].x_mm;
        let body: Vec<&Line> = s.lines.iter().filter(|l| !l.cells.is_empty() && l.text() != "Title").collect();
        assert!(body.len() > 40);
        // (the paragraph's own last line is short whatever the column)
        for l in &body[..body.len() - 1] {
            if l.cells[0].x_mm < 59.0 {
                assert!(wide(l) <= 50.5, "{} at y {}: {}", l.text(), l.y_mm, wide(l));
            } else {
                assert!(wide(l) > 55.0, "narrow line in the wide column: {} at y {}: {}", l.text(), l.y_mm, wide(l));
            }
        }
    }

    /// The line numbers of a section (ECMA-376 17.6.8) are counted from `start + 1` over the lines
    /// of the body, left out for a paragraph with `w:suppressLineNumbers` (17.3.1.35) and for
    /// tables, shown at every `countBy`, restarted on each page or section, and stand left of
    /// the text by the distance
    #[test]
    fn line_numbers_are_counted_and_placed() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let shown = |s: &Sheet| -> Vec<(String, f32, f32)> {
            s.lines.iter().filter(|l| !l.from_body && l.para0 == usize::MAX && l.cell.is_none())
                .map(|l| (l.cells.iter().map(|c| c.ch).collect::<String>(), l.cells[0].x_mm, l.y_mm)).collect()
        };
        let build = |ln: LineNum, setup: &dyn Fn(&mut Document), breaks: &[usize]| {
            let mut d = Document::plain("one\ntwo\nthree\nfour\nfive");
            setup(&mut d);
            let pg = PageSetup { line_num: ln, ..Default::default() };
            d.page = Some(pg);
            let mut s = layout(&d, &m, &Frame { measure_mm: pg.column_measure_mm(), line_height_mm: 6.4, y0_mm: 24.0 });
            for b in breaks {
                s.breaks.push(s.lines[*b].y_mm);
            }
            crate::fold_columns_at(&mut s, &pg, 24.0, &crate::column_break_paras(&d));
            number_lines(&mut s, &d, &m, &pg, &[]);
            s
        };
        let on = LineNum { count_by: 1, ..LineNum::NONE };
        let s = build(on, &|_| {}, &[]);
        let v = shown(&s);
        assert_eq!(v.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), ["1", "2", "3", "4", "5"]);
        // On the baseline of its line, 360 twips (6.35 mm) and its own width left of the text
        assert!((v[0].2 - s.lines[0].y_mm).abs() < 0.001);
        assert!(v[0].1 < -6.35 && v[0].1 > -9.0, "{}", v[0].1);
        // Nothing without countBy, and without numbering the sheet has no extra line
        assert!(shown(&build(LineNum::NONE, &|_| {}, &[])).is_empty());
        // Start 3 in the file is 4 for the first line; every second line is shown
        let s = build(LineNum { count_by: 2, start: 3, ..LineNum::NONE }, &|_| {}, &[]);
        assert_eq!(shown(&s).iter().map(|x| x.0.clone()).collect::<Vec<_>>(), ["4", "6", "8"]);
        // A paragraph that is suppressed is not counted
        let s = build(on, &|d| { if let Block::Para(p) = &mut d.blocks[1] { p.flags.suppress_line_numbers = Some(true); } }, &[]);
        assert_eq!(shown(&s).iter().map(|x| x.0.clone()).collect::<Vec<_>>(), ["1", "2", "3", "4"]);
        // The default restarts on each page: a page starting at the third line
        let s = build(on, &|_| {}, &[2]);
        assert_eq!(shown(&s).iter().map(|x| x.0.clone()).collect::<Vec<_>>(), ["1", "2", "1", "2", "3"]);
        // Continuous goes on over the page
        let s = build(LineNum { restart: 2, ..on }, &|_| {}, &[2]);
        assert_eq!(shown(&s).iter().map(|x| x.0.clone()).collect::<Vec<_>>(), ["1", "2", "3", "4", "5"]);
    }

    /// `w:lnNumType` is read and written as the file has it
    #[test]
    fn line_numbering_is_read_and_written_as_it_is() {
        for xml in [
            r#"<w:lnNumType w:countBy="1"/>"#,
            r#"<w:lnNumType w:countBy="5" w:start="2" w:distance="720" w:restart="newSection"/>"#,
            r#"<w:lnNumType w:countBy="2" w:restart="continuous"/>"#,
        ] {
            assert_eq!(LineNum::of(xml).xml(), xml);
        }
        // Without countBy there is no numbering (17.6.8)
        assert_eq!(LineNum::of(r#"<w:lnNumType w:distance="360"/>"#), LineNum::NONE);
        assert_eq!(LineNum::of("<w:sectPr/>"), LineNum::NONE);
        assert!((LineNum::NONE.distance(1) - 6.35).abs() < 0.01 && (LineNum::NONE.distance(2) - 3.175).abs() < 0.01);
    }

    #[test]
    fn a_column_break_in_a_vertical_document_starts_a_new_page() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let mut d = Document::plain("one\ntwo\nthree");
        d.vertical = true;
        if let Block::Para(p) = &mut d.blocks[1] {
            p.column_break_before = true;
        }
        let s = layout(&d, &m, &Frame { measure_mm: 150.0, line_height_mm: 6.4, y0_mm: 24.0 });
        assert_eq!(s.breaks.len(), 1, "{:?}", s.breaks);
    }

    #[test]
    fn a_column_break_in_one_column_starts_a_new_page() {
        let s = with_column_break(1);
        assert_eq!(s.breaks.len(), 1, "{:?}", s.breaks);
        assert!((s.breaks[0] - s.lines[1].y_mm).abs() < 0.01);
    }

    #[test]
    fn two_column_layout_continues_into_the_right_column() {
        // A4 の1段は約40行。60行なら 1ページ目の左40行 + 右20行
        let s = folded(60, 2);
        let pg = PageSetup { columns: 2, ..Default::default() };
        let left: Vec<&Line> = s.lines.iter()
            .filter(|l| l.cells[0].x_mm < pg.column_measure_mm()).collect();
        let right: Vec<&Line> = s.lines.iter()
            .filter(|l| l.cells[0].x_mm >= pg.column_measure_mm()).collect();
        assert!(!right.is_empty(), "右の段に何も行かない");
        assert!(left.len() > right.len(), "左から詰まっていない");
        // 右の段の頭は左の段の頭と同じ高さ(ページの頭)
        assert!((right[0].y_mm - s.lines[0].y_mm).abs() < 0.01,
            "右の段がページの頭から始まらない: {} vs {}", right[0].y_mm, s.lines[0].y_mm);
        // ページは1枚に収まる(60行 = 2段ぶん以内)
        assert!(s.breaks.is_empty(), "1ページに収まるのに頁が割れた");
    }

    #[test]
    fn two_columns_overflow_to_the_next_page() {
        let s = folded(100, 2);
        assert!(!s.breaks.is_empty(), "2段×1ページを超えたのに頁が割れない");
        let pg = PageSetup::default();
        let last = s.lines.last().unwrap();
        assert!(last.y_mm > pg.h_mm, "2ページ目の座標が積み上がっていない");
        // どの行も段の中に収まる(x が紙からはみ出さない)
        for l in &s.lines {
            let right = l.cells.last().map(|c| c.x_mm + c.w_mm).unwrap_or(0.0);
            assert!(right <= pg.measure_mm() + 0.5, "段からはみ出した: {right}mm");
        }
    }

    #[test]
    fn a_single_column_changes_nothing() {
        let a = folded(30, 1);
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let text = (1..=30).map(|i| format!("{i} 行目")).collect::<Vec<_>>().join("\n");
        let d = Document::plain(&text);
        let b = layout(&d, &m, &Frame {
            measure_mm: PageSetup::default().column_measure_mm(),
            line_height_mm: 6.4,
            y0_mm: 24.0
        });
        assert_eq!(a.lines.len(), b.lines.len());
        for (x, y) in a.lines.iter().zip(&b.lines) {
            assert!((x.y_mm - y.y_mm).abs() < 0.001, "1段なのに動いた");
        }
    }
}

#[cfg(test)]
mod hf_layout_tests {
    use super::*;

    fn metrics() -> Vec<u8> {
        test_font()
    }

    fn hf(text: &str) -> HeadFoot {
        HeadFoot {
            paragraphs: Document::plain(text).paragraphs().cloned().collect(),
            part: None,
            anchors: Vec::new(),
            anchor_para: Vec::new(),
            blocks: Vec::new(),
        }
    }

    /// A picture standing on the first line of a header starts at the
    /// header's distance from the top, not above the paper (the page number
    /// box of Word's business report, 16.5mm tall, at a distance of 0)
    #[test]
    fn a_tall_picture_in_a_header_starts_at_the_header_distance() {
        let data = metrics();
        let m = Metrics::new(&data).unwrap();
        let pg = PageSetup { header_mm: 0.0, ..PageSetup::default() };
        let mut p = Paragraph::default();
        p.images_new.push(crate::InlineImage { shape: Some("<wp:inline/>".into()),
            bytes: std::sync::Arc::new(Vec::new()), w_mm: 37.6, h_mm: 16.5, tex: None, src: None,
            off: 0, fill: None, parts: Vec::new(), valign: Default::default() });
        let mut f = hf("");
        f.blocks = vec![Block::Table(Table { col_mm: vec![pg.measure_mm()], rows: vec![vec![Cellbox { paragraphs: vec![p], ..Default::default() }]], ..Default::default() })];
        let s = layout_hf_sheet(&f, &m, &pg, 1, 1, false, DEFAULT_PT, None).expect("not laid out");
        let (_, r, _) = s.inline_shapes.first().expect("no shape");
        assert!(r[1] >= -0.01, "the box rises above the paper: {r:?}");
        assert!(r[1] < 3.0, "the box is not at the top: {r:?}");
    }

    /// A footer table keeps what its cells draw: the black band of Word's
    /// business report is the shading of its footer table's cell, under
    /// the white website text, at the foot of the paper
    #[test]
    fn a_footer_table_keeps_its_cell_shading() {
        let data = metrics();
        let m = Metrics::new(&data).unwrap();
        let pg = PageSetup::default();
        let cell = Cellbox {
            paragraphs: vec![Paragraph {
                runs: vec![Run { text: "www".into(), size_pt: None, font: None, fmt: Default::default() }],
                ..Default::default()
            }],
            shade: Some("161718".into()),
            ..Default::default()
        };
        let mut f = hf("");
        f.blocks = vec![Block::Table(Table { col_mm: vec![pg.measure_mm()], rows: vec![vec![cell]], ..Default::default() })];
        let s = layout_hf_sheet(&f, &m, &pg, 1, 1, true, DEFAULT_PT, None).expect("not laid out");
        let (band, c) = s.fills.first().expect("the cell's shading is lost");
        assert_eq!(c, "161718");
        let line = s.lines.iter().find(|l| l.text().contains("www")).expect("no text");
        assert!(band[1] <= line.y_mm && line.y_mm <= band[1] + band[3], "the band is not behind the text: {band:?} {}", line.y_mm);
        assert!(band[1] > pg.h_mm / 2.0 && band[1] + band[3] <= pg.h_mm, "the band is not at the foot of the paper: {band:?}");
        // A part without blocks has nothing more than its lines
        assert!(layout_hf_sheet(&hf("足"), &m, &pg, 1, 1, true, DEFAULT_PT, None).is_none());
    }

    /// ASCII text in a header or footer that names no face takes the
    /// document's Latin default, not the East Asian default (ECMA-376
    /// 17.3.2.26, 17.7.2). Word's business report names only `w:eastAsia`
    /// in its styles; its docDefaults give the theme's minor Latin face
    #[test]
    fn ascii_in_a_footer_takes_the_latin_default() {
        let data = metrics();
        let m = Metrics::new(&data).unwrap();
        let pg = PageSetup::default();
        let old_one = Document {
            font: Some("MS Mincho".into()),
            font_latin: Some("Microsoft Sans Serif".into()),
            ..Default::default()
        };
        let face_of = |f: &HeadFoot, word: &str| {
            let lines = layout_hf_with(f, &m, &pg, 6.4, 1, 1, true, DEFAULT_PT, Some(&old_one));
            let l = lines.iter().find(|l| l.text().contains(word)).expect("no text");
            l.cells.iter().find(|c| word.starts_with(c.ch)).expect("no cell").font.clone()
        };
        // The paragraph path
        assert_eq!(face_of(&hf("www"), "www").as_deref(), Some("Microsoft Sans Serif"));
        // The table path
        let cell = Cellbox {
            paragraphs: vec![Paragraph {
                runs: vec![Run { text: "www".into(), size_pt: None, font: None, fmt: Default::default() }],
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut f = hf("");
        f.blocks = vec![Block::Table(Table { col_mm: vec![pg.measure_mm()], rows: vec![vec![cell]], ..Default::default() })];
        assert_eq!(face_of(&f, "www").as_deref(), Some("Microsoft Sans Serif"));
    }

    /// A section whose `w:pgNumType` names a format prints its page numbers
    /// in it (ECMA-376 17.6.12): the front matter of Word's non-fiction
    /// template reads i, ii, iii, iv
    #[test]
    fn the_page_number_takes_the_format_of_the_section() {
        let data = metrics();
        let m = Metrics::new(&data).unwrap();
        let pg = PageSetup { page_fmt: NoteNumFmt::LowerRoman, ..PageSetup::default() };
        let f = hf(&PAGE_MARK.to_string());
        assert_eq!(layout_hf(&f, &m, &pg, 6.4, 4, 9, true, DEFAULT_PT)[0].text(), "iv");
        let mut b = hf("");
        b.blocks = vec![Block::Table(Table {
            col_mm: vec![pg.measure_mm()],
            rows: vec![vec![Cellbox { paragraphs: hf(&PAGE_MARK.to_string()).paragraphs, ..Default::default() }]],
            ..Default::default()
        })];
        let s = layout_hf_sheet(&b, &m, &pg, 3, 9, true, DEFAULT_PT, None).expect("not laid out");
        assert_eq!(s.lines[0].text(), "iii");
    }

    #[test]
    fn the_page_number_field_becomes_the_number() {
        let data = metrics();
        let m = Metrics::new(&data).unwrap();
        let pg = PageSetup::default();
        let f = hf(&format!("- {PAGE_MARK} -"));
        assert_eq!(layout_hf(&f, &m, &pg, 6.4, 1, 9, true, DEFAULT_PT)[0].text(), "- 1 -");
        assert_eq!(layout_hf(&f, &m, &pg, 6.4, 12, 9, true, DEFAULT_PT)[0].text(), "- 12 -");
    }

    #[test]
    fn header_goes_in_the_top_margin_footer_in_the_bottom() {
        let data = metrics();
        let m = Metrics::new(&data).unwrap();
        let pg = PageSetup::default();
        let h = layout_hf(&hf("頭"), &m, &pg, 6.4, 1, 1, false, DEFAULT_PT);
        assert!(h[0].y_mm < pg.top_mm, "ヘッダーが本文域に食い込む: {}", h[0].y_mm);
        assert!(h[0].y_mm > 0.0);
        let f = layout_hf(&hf("足"), &m, &pg, 6.4, 1, 1, true, DEFAULT_PT);
        assert!(f[0].y_mm > pg.h_mm - pg.bottom_mm,
            "フッターが本文域に食い込む: {}", f[0].y_mm);
        assert!(f[0].y_mm < pg.h_mm, "紙の外に出た: {}", f[0].y_mm);
    }

    #[test]
    fn footer_centering_works() {
        let data = metrics();
        let m = Metrics::new(&data).unwrap();
        let pg = PageSetup::default();
        let mut f = hf(&PAGE_MARK.to_string());
        f.paragraphs[0].align = Align::Center;
        let lines = layout_hf(&f, &m, &pg, 6.4, 1, 9, true, DEFAULT_PT);
        assert!(lines[0].cells[0].x_mm > pg.measure_mm() * 0.3,
            "中央に寄っていない: {}", lines[0].cells[0].x_mm);
    }

    #[test]
    fn the_page_count_field_becomes_the_total() {
        let data = metrics();
        let m = Metrics::new(&data).unwrap();
        let pg = PageSetup::default();
        let f = hf(&format!("{PAGE_MARK} / {PAGES_MARK}"));
        assert_eq!(layout_hf(&f, &m, &pg, 6.4, 2, 7, true, DEFAULT_PT)[0].text(), "2 / 7");
    }

    #[test]
    fn nothing_renders_when_there_is_nothing() {
        let data = metrics();
        let m = Metrics::new(&data).unwrap();
        assert!(layout_hf(&HeadFoot::default(), &m, &PageSetup::default(), 6.4, 1, 1, false,
                          DEFAULT_PT)
            .is_empty());
    }

    #[test]
    fn converting_to_plain_text_and_back_keeps_the_format() {
        // パネルでの編集は paras_text / set_paras_text を通る
        let mut ps: Vec<Paragraph> =
            Document::plain("社外秘").paragraphs().cloned().collect();
        ps[0].align = Align::Right;
        ps[0].runs[0].fmt.bold = true;
        set_paras_text(&mut ps, "社外秘・控");
        assert_eq!(paras_text(&ps), "社外秘・控");
        assert_eq!(ps[0].align, Align::Right, "揃えが消えた");
        assert!(ps[0].runs[0].fmt.bold, "太字が消えた");
    }
}

#[cfg(test)]
mod shade_carry_tests {
    use super::*;

    #[test]
    fn editing_keeps_the_paragraph_band_and_border() {
        // set_body_text は段落をまるごと写すので、新しい性質も自動で残る
        let mut d = Document::plain("見出し\n本文");
        if let Block::Para(p) = &mut d.blocks[0] {
            p.shade = Some("DEEAF6".into());
            p.boxed = true;
        }
        d.set_body_text("見出しに追記\n本文");
        let p = d.paragraphs().next().unwrap();
        assert_eq!(p.shade.as_deref(), Some("DEEAF6"), "1文字打つだけで帯が消えた");
        assert!(p.boxed, "枠が消えた");
    }
}

/// 節が途中で変わる文書の組版。**`w:sectPr` は節の「終わり」に置かれる**ので、
/// どの段落がどの節かを1つ取り違えると全部ずれる。そこを釘で打つ試験。
#[cfg(test)]
mod section_layout_tests {
    use super::*;

    fn paper(w: f32, h: f32) -> PageSetup {
        PageSetup { w_mm: w, h_mm: h, left_mm: 20.0, right_mm: 20.0,
                    top_mm: 20.0, bottom_mm: 20.0, columns: 1, line_pitch_pt: 0.0, header_mm: 15.0, footer_mm: 17.5, char_grid: false, char_space_pt: 0.0, top_fixed: false, bottom_fixed: false, first_top_mm: None, first_bottom_mm: None, even_top_mm: None, even_bottom_mm: None, page_fmt: Default::default(), header_gap_mm: 0.0, footer_gap_mm: 0.0, gap_gives: [false; 2], borders: None, col_spec: ColumnSpec::NONE, line_num: LineNum::NONE }
    }

    fn tab(text: &str, sect: Option<PageSetup>) -> Block {
        tab_c(text, sect, false)
    }

    /// 節の種類まで指定する版(continuous = 改ページしない)
    fn tab_c(text: &str, sect: Option<PageSetup>, continuous: bool) -> Block {
        Block::Para(Paragraph {
            runs: vec![Run { text: text.into(), size_pt: Some(10.5), font: None,
                             fmt: Default::default() }],
            line_spacing: 1.0,
            sect: sect.map(|page| SectionBreak { raw: String::new(), page, continuous, hf: Default::default() }),
            ..Default::default()
        })
    }

    /// **真ん中だけ横向きの3節。** 節の境目の手前の段落と、最後の節
    /// (`Document::page` から来るほう)が要注意 — 発注者 2026-08-10
    fn three_sections() -> Document {
        let vertical = paper(210.0, 297.0);
        let sideways = paper(297.0, 210.0);
        Document {
            // 最後の節は Document::page が持つ(docx がそう書く)
            page: Some(vertical),
            blocks: vec![
                tab("第一節の本文", None),
                tab("第一節の終わり", Some(vertical)),   // ここまでが縦
                tab("第二節の本文", None),
                tab("第二節の終わり", Some(sideways)),   // ここまでが横
                tab("第三節の本文", None),          // ここは Document::page = 縦
            ],
            ..Default::default()
        }
    }

    #[test]
    fn the_last_paragraph_belongs_to_its_own_section() {
        let geo = section_geometry(&three_sections());
        let w: Vec<f32> = geo.iter().map(|g| g.w_mm).collect();
        // **1つずれていないか。** 節末の段落(添字1・3)は自分の節の紙で組む
        assert_eq!(w, vec![210.0, 210.0, 297.0, 297.0, 210.0],
            "節の割り当てがずれている: {w:?}");
    }

    #[test]
    fn a_new_section_changes_the_line_length() {
        let d = three_sections();
        let geo = section_geometry(&d);
        // 横の節は紙が広いぶん行長も広い(折り返しがやり直しになる所)
        assert!(geo[2].column_measure_mm() > geo[0].column_measure_mm() + 50.0,
            "横の節で行長が広がっていない: {} / {}",
            geo[2].column_measure_mm(), geo[0].column_measure_mm());
    }


    #[test]
    fn continuous_sections_do_not_split_pages() {
        // 段組みを変えるためだけの節が実物には多い。そこで改ページすると
        // **見た目が大きく変わる**(2026-08-10、pyoffice の指摘)
        let vertical = paper(210.0, 297.0);
        let d = Document {
            page: Some(vertical),
            blocks: vec![
                tab_c("一段の所", Some(vertical), true),   // continuous: 紙は同じ
                tab("二段の所", None),
            ],
            ..Default::default()
        };
        let s = layout_for_test(&d);
        assert!(s.breaks.is_empty(), "continuous で頁を割った: {:?}", s.breaks);
        // 紙が変わらないので、節ごとの紙も増えない(先頭の1つだけ)
        assert_eq!(s.sect_pages.len(), 1, "紙が変わらないのに増えた: {:?}", s.sect_pages);
    }

    #[test]
    fn continuous_still_splits_when_the_paper_size_differs() {
        // 1枚の紙は1つの大きさしか取れない。continuous でも従えない所
        let d = Document {
            page: Some(paper(297.0, 210.0)),                 // 横
            blocks: vec![
                tab_c("縦の所", Some(paper(210.0, 297.0)), true), // continuous だが縦→横
                tab("横の所", None),
            ],
            ..Default::default()
        };
        let s = layout_for_test(&d);
        assert_eq!(s.breaks.len(), 1, "紙が変わるのに割らなかった: {:?}", s.breaks);
        assert_eq!(s.sect_pages.len(), 2, "紙の切り替えが無い: {:?}", s.sect_pages);
    }

    #[test]
    fn nextpage_sections_still_split() {
        let vertical = paper(210.0, 297.0);
        let d = Document {
            page: Some(vertical),
            blocks: vec![tab_c("前", Some(vertical), false), tab("後", None)],
            ..Default::default()
        };
        assert_eq!(layout_for_test(&d).breaks.len(), 1, "nextPage で割らなかった");
    }

    /// A table kept in another file has no rows; laying it out must not panic
    #[test]
    fn an_external_table_without_rows_is_laid_out() {
        let d = crate::adoc::parse("前です。\n\n.売上\ntable::a.parquet[]\n\n後です。\n").unwrap();
        let _ = layout_for_test(&d);
    }

    /// The title of a table (`.題` before `|===`) is drawn above the table, as a block
    /// title is, and is not a line of the body text
    #[test]
    fn the_title_of_a_table_is_drawn_above_it() {
        let d = crate::adoc::parse("前です。\n\n.売上\n|===\n|あ |い\n\n|う |え\n|===\n\n後です。\n").unwrap();
        assert_eq!(d.tables().next().unwrap().title.as_deref(), Some("売上"));
        // As the window and the print do, with the template's styles on it
        let d = crate::theme::compose(&d, &crate::theme::default_theme());
        let s = layout_for_test(&d);
        let title = s.lines.iter().find(|l| l.text() == "売上").expect("the title is not drawn");
        assert!(!title.from_body && title.cell.is_none() && title.para0 == usize::MAX - 1 && title.keep_next);
        let first_row = s.lines.iter().filter(|l| l.cell == Some((0, 0, 0))).map(|l| l.y_mm).fold(f32::MAX, f32::min);
        assert!(title.y_mm < first_row, "title {} first row {}", title.y_mm, first_row);
        // The title looks as a block title before another block does
        let other = layout_for_test(&crate::theme::compose(&crate::adoc::parse(".売上\n\nふつう。\n").unwrap(), &crate::theme::default_theme()));
        let other = other.lines.iter().find(|l| l.text() == "売上").unwrap();
        let look = |l: &Line| l.cells.iter().map(|c| (c.fmt.bold, c.size_pt, c.fmt.color.clone())).collect::<Vec<_>>();
        assert_eq!(look(title), look(other));
        assert!(title.cells.iter().all(|c| c.fmt.bold), "a block title is bold");
        // The body lines and the cells are where they were: no body line holds the title and the
        // byte offsets of the text after the table do not count it
        let body: Vec<String> = s.lines.iter().filter(|l| l.from_body).map(|l| l.text()).collect();
        assert_eq!(body, vec!["前です。".to_string(), "後です。".to_string()]);
        let after = s.lines.iter().find(|l| l.text() == "後です。").unwrap();
        assert_eq!(after.byte0, "前です。\n".len());
        // A table without a title has no such line, and the table starts at the same place
        let d0 = crate::adoc::parse("前です。\n\n|===\n|あ |い\n\n|う |え\n|===\n\n後です。\n").unwrap();
        let s0 = layout_for_test(&d0);
        let first0 = s0.lines.iter().filter(|l| l.cell == Some((0, 0, 0))).map(|l| l.y_mm).fold(f32::MAX, f32::min);
        assert!(first_row > first0);
        let after0 = s0.lines.iter().find(|l| l.text() == "後です。").unwrap();
        assert_eq!(after0.byte0, after.byte0);
    }

    /// A `table::` table has its title above it too, with and without rows, and a vertical
    /// document does not stumble on it
    #[test]
    fn the_title_of_an_external_table_is_drawn_above_it() {
        let mut d = crate::adoc::parse("前です。\n\n.売上\ntable::a.parquet[]\n\n後です。\n").unwrap();
        let s = layout_for_test(&d);
        assert!(s.lines.iter().any(|l| l.text() == "売上" && !l.from_body));
        d.vertical = true;
        let s = layout_for_test(&d);
        assert!(s.lines.iter().any(|l| l.text() == "売上"));
    }

    /// 試験用に組む(フォントは実体を使う)
    fn layout_for_test(d: &Document) -> Sheet {
        let (fam, _) = crate::tests::test_family().unwrap();
        let data = font::load(fam).unwrap();
        let m = Metrics::new(&data).unwrap();
        layout(d, &m, &Frame { measure_mm: 170.0, line_height_mm: 6.4, y0_mm: 20.0})
    }

    /// **表は自分の節の行長で組む**(`w:pgMar`、ECMA-376 17.6.11)。
    ///
    /// 事業計画書の型紙 `e22e6b47` は、表紙の節の左右の余白が 54pt、本文の
    /// 節が 72pt です。表は文書の行長で組んでいたので、本文の表が 7% 広く、
    /// 中の字も Word より右から始まっていました(2026-09-22)
    #[test]
    fn a_table_is_as_wide_as_its_own_section() {
        let wide_paper = paper(210.0, 297.0);                       // 余白 20mm
        let mut narrow_paper = wide_paper;
        narrow_paper.left_mm = 40.0;
        narrow_paper.right_mm = 40.0;
        let table_block = Block::Table(Table {
            col_mm: vec![80.0, 80.0],
            rows: vec![vec![
                Cellbox { paragraphs: vec![Paragraph {
                    runs: vec![Run { text: "左".into(), size_pt: Some(10.5), font: None,
                                     fmt: Default::default() }],
                    line_spacing: 1.0, ..Default::default() }], ..Default::default() },
                Cellbox { paragraphs: vec![Paragraph {
                    runs: vec![Run { text: "右".into(), size_pt: Some(10.5), font: None,
                                     fmt: Default::default() }],
                    line_spacing: 1.0, ..Default::default() }], ..Default::default() },
            ]],
            ..Default::default()
        });
        let d = Document {
            page: Some(narrow_paper),
            blocks: vec![tab("広い節", Some(wide_paper)), table_block],
            ..Default::default()
        };
        let s = layout_for_test(&d);
        let right_cell = s.cell_boxes.iter().find(|b| b.col == 1).expect("2 列目が無い");
        let total_w = right_cell.x_mm + right_cell.w_mm;
        // 狭い節の行長は 210 - 40 - 40 = 130mm。160mm の表はそこまで縮む
        assert!((total_w - 130.0).abs() < 1.0,
            "表が自分の節の行長に収まっていない: {total_w}mm");
    }

    /// **A table as wide as `w:tblW w:type="pct"` says, over 100% too.**
    ///
    /// `pct` is in fiftieths of a percent (ECMA-376 17.18.107), and nothing
    /// limits it to 100%. The business plan e22e6b47 puts its tip text in
    /// tables of `w:w="5014"` (100.28%) whose grid adds up to the same
    /// 469.3pt. Held to 100%, the text cell was 1.24pt narrower than Word's,
    /// and lines broke one word early (2026-09-23).
    #[test]
    fn a_table_takes_the_percentage_it_states_even_past_100() {
        let table_block = |pct: f32| Block::Table(Table {
            col_mm: vec![10.0, 160.0],
            width_pct: Some(pct),
            rows: vec![vec![
                Cellbox { paragraphs: vec![Paragraph {
                    runs: vec![Run { text: "a".into(), size_pt: Some(10.5), font: None, fmt: Default::default() }],
                    line_spacing: 1.0, ..Default::default() }], ..Default::default() },
                Cellbox { paragraphs: vec![Paragraph {
                    runs: vec![Run { text: "b".into(), size_pt: Some(10.5), font: None, fmt: Default::default() }],
                    line_spacing: 1.0, ..Default::default() }], ..Default::default() },
            ]],
            ..Default::default()
        });
        // 210mm paper with 20mm margins: the text is 170mm wide
        for (pct, want) in [(100.28f32, 170.0 * 1.0028), (50.0, 85.0)] {
            let d = Document { page: Some(paper(210.0, 297.0)), blocks: vec![table_block(pct)], ..Default::default() };
            let s = layout_for_test(&d);
            let right_cell = s.cell_boxes.iter().find(|b| b.col == 1).expect("2 列目が無い");
            let left_cell = s.cell_boxes.iter().find(|b| b.col == 0).expect("1 列目が無い");
            let total_w = right_cell.x_mm + right_cell.w_mm - left_cell.x_mm;
            assert!((total_w - want).abs() < 0.05, "{pct}% の表が {total_w}mm になった({want}mm のはず)");
        }
    }

    #[test]
    fn a_single_section_still_carries_nothing() {
        let d = Document {
            page: Some(paper(210.0, 297.0)),
            blocks: vec![tab("本文", None)],
            ..Default::default()
        };
        assert!(section_geometry(&d).is_empty(), "節が1つなのに節ごとの紙を作った");
    }
}

#[cfg(test)]
mod footnote_mark_tests {
    use super::*;

    /// **字を持たない run は均しで落とされる。** 脚注の印はそこに乗るので、
    /// 守っていないと「読めているのに、編集や組版を一度通っただけで消える」
    /// という形になる(2026-08-10)
    #[test]
    fn justifying_keeps_the_footnote_mark() {
        let mark = |id: &str| Run {
            text: String::new(), size_pt: Some(10.5), font: None,
            fmt: CharFormat {
                footnote: Some(FootnoteRef { id: id.into(), endnote: false }),
                ..Default::default()
            },
        };
        let text = |t: &str| Run {
            text: t.into(), size_pt: Some(10.5), font: None, fmt: CharFormat::default(),
        };
        let mut runs = vec![text("本文"), mark("20"), text("の続き"), mark("21")];
        normalize_runs(&mut runs);
        assert_eq!(runs.iter().filter(|r| r.fmt.footnote.is_some()).count(), 2,
            "印が落ちた: {runs:?}");
        // 印を挟んだ字どうしは繋げない(繋ぐと印が字の外へ出る)
        let order: Vec<&str> = runs.iter()
            .map(|r| if r.fmt.footnote.is_some() { "印" } else { r.text.as_str() })
            .collect();
        assert_eq!(order, vec!["本文", "印", "の続き", "印"], "並びが変わった");
    }

    /// 印の付いていない空の run は今までどおり落とす(増やさない)
    #[test]
    fn an_empty_run_with_no_mark_is_still_dropped() {
        let mut runs = vec![
            Run { text: "あ".into(), size_pt: Some(10.5), font: None, fmt: CharFormat::default() },
            Run { text: String::new(), size_pt: Some(10.5), font: None, fmt: CharFormat::default() },
        ];
        normalize_runs(&mut runs);
        assert_eq!(runs.len(), 1, "空の run が残った: {runs:?}");
    }
}

#[cfg(test)]
mod footnote_layout_tests {
    use super::*;

    fn build(d: &Document) -> Sheet {
        let (fam, _) = crate::tests::test_family().unwrap();
        let data = font::load(fam).unwrap();
        let m = Metrics::new(&data).unwrap();
        layout(d, &m, &Frame { measure_mm: 170.0, line_height_mm: 6.4, y0_mm: 20.0})
    }

    fn mark(id: &str) -> Run {
        Run { text: String::new(), size_pt: Some(10.5), font: None,
              fmt: CharFormat {
                  footnote: Some(FootnoteRef { id: id.into(), endnote: false }),
                  ..Default::default() } }
    }
    fn text(t: &str) -> Run {
        Run { text: t.into(), size_pt: Some(10.5), font: None, fmt: CharFormat::default() }
    }
    fn tab(runs: Vec<Run>) -> Block {
        Block::Para(Paragraph { runs, line_spacing: 1.0, ..Default::default() })
    }
    fn tail_mark(id: &str) -> Run {
        Run { text: String::new(), size_pt: Some(10.5), font: None,
              fmt: CharFormat {
                  footnote: Some(FootnoteRef { id: id.into(), endnote: true }),
                  ..Default::default() } }
    }
    fn note(id: &str, endnote: bool, t: &str) -> Footnote {
        Footnote { added: false, edited: false, id: id.into(), endnote,
                   paragraphs: vec![Paragraph { runs: vec![text(t)], line_spacing: 1.0,
                                                ..Default::default() }] }
    }

    /// **脚注と文末脚注は id が衝突する。** docx は `footnotes.xml` と
    /// `endnotes.xml` を別々に番号付けするので、どちらも 1・2・3… から始まる。
    /// id だけで引くと、印に別の注の文章が付く(2026-08-10 に踏んだ)
    #[test]
    fn colliding_footnote_and_endnote_ids_are_not_confused() {
        let d = Document {
            blocks: vec![tab(vec![text("あ"), mark("2"), text("い"), tail_mark("2")])],
            footnotes: vec![
                note("2", false, "これは脚注"),
                note("2", true, "これは文末脚注"),
            ],
            ..Default::default()
        };
        let s = build(&d);
        // **紙の下に来るのは脚注だけ。** 文末脚注は文書の末尾へ回るので
        // ここには入らない(2026-08-11 に置き場を分けた)
        assert_eq!(s.notes.len(), 1, "紙の下に文末脚注まで来た");
        let sentence = |n: &NoteBlock| -> String {
            n.lines.iter().flat_map(|l| l.cells.iter()).map(|c| c.ch).collect()
        };
        assert!(sentence(&s.notes[0]).contains("これは脚注"),
            "脚注の印に別の注が付いた: {:?}", sentence(&s.notes[0]));
        let full_text: String = s.lines.iter()
            .flat_map(|l| l.cells.iter()).map(|c| c.ch).collect();
        assert!(full_text.contains("これは文末脚注"), "文末脚注が末尾に出ていない");
        assert!(!full_text.contains("これは脚注"), "脚注まで本文へ流れた");
    }

    /// **番号は出てくる順**。docx の id は書き手ごとにばらばら
    /// (LibreOffice は 2・3・4、pandoc は 20・21・22)なので、
    /// id をそのまま出すと 2 から始まる脚注になってしまう
    #[test]
    fn footnote_numbers_follow_the_order_of_appearance() {
        let d = Document {
            blocks: vec![
                tab(vec![text("あ"), mark("20"), text("い"), mark("21")]),
                tab(vec![text("う"), mark("22")]),
            ],
            ..Default::default()
        };
        let s = build(&d);
        let sup: String = s.lines.iter()
            .flat_map(|l| l.cells.iter())
            .filter(|c| c.fmt.superscript)
            .map(|c| c.ch)
            .collect();
        assert_eq!(sup, "123", "番号が出てくる順でない: {sup:?}");
    }

    /// 印は**本文の字ではない**。カーソルが本文とずれないよう、
    /// 番号を出しても後ろの字のバイト位置は動かない
    #[test]
    fn showing_numbers_does_not_move_text_byte_positions() {
        let d = Document {
            blocks: vec![tab(vec![text("あい"), mark("2"), text("うえ")])],
            ..Default::default()
        };
        let s = build(&d);
        let body: Vec<(char, usize)> = s.lines[0].cells.iter()
            .filter(|c| !c.fmt.superscript)
            .map(|c| (c.ch, c.off))
            .collect();
        // あ=0 い=3 う=6 え=9(いずれも3バイト)。印は挟まっても動かさない
        assert_eq!(body, vec![('あ', 0), ('い', 3), ('う', 6), ('え', 9)],
            "印のせいで本文のバイト位置がずれた: {body:?}");
    }

    /// 番号は上付きで、本文より小さい
    #[test]
    fn the_number_is_superscript_and_small() {
        let d = Document {
            blocks: vec![tab(vec![text("あ"), mark("2")])],
            ..Default::default()
        };
        let s = build(&d);
        let c = s.lines[0].cells.iter().find(|c| c.fmt.superscript).expect("番号が無い");
        assert_eq!(c.ch, '1');
        assert!(c.size_pt < 10.5, "本文と同じ大きさ: {}", c.size_pt);
        assert!(c.fmt.footnote.is_some(), "番号が脚注の印を持っていない");
    }

    /// 表のセルの中の印も同じ流れで数える(番号が飛ばない)
    #[test]
    fn marks_inside_a_table_are_counted_in_the_same_run() {
        let cell = |runs: Vec<Run>| Cellbox {
            paragraphs: vec![Paragraph { runs, line_spacing: 1.0, ..Default::default() }],
            ..Default::default()
        };
        let d = Document {
            blocks: vec![
                tab(vec![text("前"), mark("2")]),
                Block::Table(Table {
                    col_mm: vec![80.0],
                    rows: vec![vec![cell(vec![text("表"), mark("3")])]],
        ..Default::default()
    }),
                tab(vec![text("後"), mark("4")]),
            ],
            ..Default::default()
        };
        let s = build(&d);
        let sup: String = s.lines.iter()
            .flat_map(|l| l.cells.iter())
            .filter(|c| c.fmt.superscript)
            .map(|c| c.ch)
            .collect();
        assert_eq!(sup, "123", "表を挟むと番号が飛ぶ: {sup:?}");
    }
}


#[cfg(test)]
mod endnote_tests {
    use crate::*;

    fn build(d: &Document) -> Sheet {
        let (fam, _) = crate::tests::test_family().unwrap();
        let data = font::load(fam).unwrap();
        let m = Metrics::new(&data).unwrap();
        layout(d, &m, &Frame { measure_mm: 170.0, line_height_mm: 6.4, y0_mm: 20.0})
    }
    fn mark(id: &str, endnote: bool) -> Run {
        Run { text: String::new(), size_pt: Some(10.5), font: None,
              fmt: CharFormat { footnote: Some(FootnoteRef { id: id.into(), endnote }),
                                ..Default::default() } }
    }
    fn text(t: &str) -> Run {
        Run { text: t.into(), size_pt: Some(10.5), font: None, fmt: CharFormat::default() }
    }
    fn tab(runs: Vec<Run>) -> Block {
        Block::Para(Paragraph { runs, line_spacing: 1.0, ..Default::default() })
    }
    fn note(id: &str, endnote: bool, t: &str) -> Footnote {
        Footnote { added: false, edited: false, id: id.into(), endnote,
                   paragraphs: vec![Paragraph { runs: vec![text(t)], line_spacing: 1.0,
                                                ..Default::default() }] }
    }

    /// **id は必ず衝突する。** docx は footnotes.xml と endnotes.xml を
    /// 別々に番号付けするので、両方を含む文書ではどちらも 1・2・3… になる。
    /// 実物(both-notes.docx)は脚注 2・3 と文末脚注 2・3 だった
    fn mixed_kinds() -> Document {
        Document {
            blocks: vec![tab(vec![text("あ"), mark("2", false), text("い"), mark("2", true)])],
            footnotes: vec![
                note("2", false, "脚注のほう"),
                note("2", true, "文末脚注のほう"),
            ],
            endnote_fmt: NoteNumFmt::LowerRoman,
            ..Default::default()
        }
    }

    #[test]
    fn the_same_id_does_not_confuse_footnote_and_endnote() {
        let s = build(&mixed_kinds());
        let below: Vec<String> = s.notes.iter()
            .map(|n| n.lines.iter().flat_map(|l| l.cells.iter()).map(|c| c.ch).collect())
            .collect();
        assert_eq!(below.len(), 1, "紙の下に文末脚注まで出た: {below:?}");
        assert!(below[0].contains("脚注のほう"), "紙の下が取り違えている: {below:?}");
        let full_text: String = s.lines.iter()
            .flat_map(|l| l.cells.iter()).map(|c| c.ch).collect();
        assert!(full_text.contains("文末脚注のほう"), "文末脚注が出ていない: {full_text:?}");
    }

    /// **番号は別々に数える。** 1本の連番にすると
    /// 脚注が「1・3」文末脚注が「2・4」と飛んで見える
    #[test]
    fn footnotes_and_endnotes_are_separate々counts_as() {
        let d = Document {
            blocks: vec![tab(vec![
                text("あ"), mark("2", false), mark("2", true),
                text("い"), mark("3", false), mark("3", true),
            ])],
            footnotes: vec![
                note("2", false, "脚1"), note("3", false, "脚2"),
                note("2", true, "文末1"), note("3", true, "文末2"),
            ],
            endnote_fmt: NoteNumFmt::LowerRoman,
            ..Default::default()
        };
        let s = build(&d);
        let mark_text: String = s.lines[0].cells.iter()
            .filter(|c| c.fmt.superscript).map(|c| c.ch).collect();
        // 脚注 1・2(算用数字)と 文末脚注 i・ii(ローマ数字)が交互に出る
        assert_eq!(mark_text, "1i2ii", "番号の振り方が違う: {mark_text:?}");
    }

    /// 文末脚注は**紙の下ではなく文書の末尾**。置き場が違う
    #[test]
    fn endnotes_flow_after_the_body() {
        let s = build(&mixed_kinds());
        assert!(s.notes.iter().all(|n| !n.lines.is_empty()), "紙の下が空");
        // 本文の最後の行より下に、文末脚注の行が来る
        let body_bottom = s.lines.iter()
            .filter(|l| l.cells.iter().any(|c| c.ch == 'あ' || c.ch == 'い'))
            .map(|l| l.y_mm).fold(0.0f32, f32::max);
        let sentence_end_head = s.lines.iter()
            .filter(|l| l.cells.iter().map(|c| c.ch).collect::<String>().contains("文末脚注のほう"))
            .map(|l| l.y_mm).fold(f32::MAX, f32::min);
        assert!(sentence_end_head > body_bottom,
            "文末脚注が本文より上に来た: 本文の底={body_bottom} 文末={sentence_end_head}");
    }

    #[test]
    fn renders_the_number_format_as_text() {
        assert_eq!(NoteNumFmt::Decimal.label(4), "4");
        assert_eq!(NoteNumFmt::LowerRoman.label(4), "iv");
        assert_eq!(NoteNumFmt::UpperRoman.label(9), "IX");
        assert_eq!(NoteNumFmt::LowerLetter.label(1), "a");
        assert_eq!(NoteNumFmt::UpperLetter.label(27), "AA");
        // 知らない書式は算用数字に落とす(知った顔をしない)
        assert_eq!(NoteNumFmt::from_docx("chicago"), NoteNumFmt::Decimal);
        assert_eq!(NoteNumFmt::from_docx("lowerRoman"), NoteNumFmt::LowerRoman);
    }
}


/// 選んだ字を脚注にする(`make_footnote`)。
///
/// 空の注を作って別の窓で打たせる形にはしていない — 注を打つ場所を
/// まだ持っていないので、**持っていない物を持っている顔をしない**。
#[cfg(test)]
mod make_footnote_tests {
    use crate::*;

    fn doc(text: &str) -> Document {
        Document::plain(text)
    }

    #[test]
    fn the_selected_text_moves_into_the_note_leaving_a_mark() {
        let mut d = doc("あいうえお");
        // 「いう」を脚注にする(あ=0..3、いう=3..9)
        let fr = d.make_footnote(3..9, false).expect("脚注にできなかった");
        assert_eq!(d.body_text(), "あえお", "字が本文から抜けていない");
        assert_eq!(d.footnotes.len(), 1, "注が作られていない");
        let t: String = d.footnotes[0].paragraphs.iter()
            .flat_map(|p| p.runs.iter().map(|r| r.text.as_str())).collect();
        assert_eq!(t, "いう", "注の中身が違う");
        assert!(d.footnotes[0].added, "足した注の印が立っていない");
        // 跡に**字を持たない印の run**が残る
        let p = d.paragraphs().next().unwrap();
        let mark = p.runs.iter().find(|r| r.fmt.footnote.is_some()).expect("印が無い");
        assert!(mark.text.is_empty(), "印の run が字を持っている");
        assert_eq!(mark.fmt.footnote.as_ref().unwrap(), &fr);
    }

    #[test]
    fn the_mark_stays_where_it_was_placed() {
        let mut d = doc("あいうえお");
        d.make_footnote(3..9, false).unwrap();
        let p = d.paragraphs().next().unwrap();
        // 「あ」の後ろ、「え」の前
        let mut seen = String::new();
        let mut at = None;
        for r in &p.runs {
            if r.fmt.footnote.is_some() {
                at = Some(seen.clone());
            }
            seen.push_str(&r.text);
        }
        assert_eq!(at.as_deref(), Some("あ"), "印の位置が違う: {at:?}");
    }

    /// **段落をまたぐ範囲は受けない。** どう畳むかに正解が無いので、
    /// 決められないことを黙って決めない
    #[test]
    fn a_range_spanning_paragraphs_is_refused() {
        let mut d = doc("あい\nうえ");
        let before = d.body_text();
        assert!(d.make_footnote(3..12, false).is_none(), "またぐ範囲を受けてしまった");
        assert_eq!(d.body_text(), before, "断ったのに本文が変わった");
        assert!(d.footnotes.is_empty(), "断ったのに注ができた");
    }

    #[test]
    fn an_empty_range_is_refused() {
        let mut d = doc("あいう");
        assert!(d.make_footnote(3..3, false).is_none(), "空の範囲を受けてしまった");
        assert!(d.footnotes.is_empty());
    }

    /// 二つ作っても id がぶつからない
    #[test]
    fn two_instances_do_not_collide_on_ids() {
        let mut d = doc("あいうえおかきくけこ");
        let a = d.make_footnote(0..3, false).unwrap();
        let b = d.make_footnote(6..9, false).unwrap();
        assert_ne!(a.id, b.id, "同じ id を二度使った");
        assert_eq!(d.footnotes.len(), 2);
    }

    /// 組むと、注が紙の下に出て番号が振られる
    #[test]
    fn the_created_note_appears_at_the_bottom_of_the_page() {
        let mut d = doc("あいうえお");
        d.make_footnote(3..9, false).unwrap();
        let (fam, _) = crate::tests::test_family().unwrap();
        let data = font::load(fam).unwrap();
        let m = Metrics::new(&data).unwrap();
        let s = layout(&d, &m, &Frame { measure_mm: 170.0, line_height_mm: 6.4, y0_mm: 20.0});
        assert_eq!(s.notes.len(), 1, "紙の下に出ていない");
        let t: String = s.notes[0].lines.iter()
            .flat_map(|l| l.cells.iter()).map(|c| c.ch).collect();
        assert!(t.contains("いう"), "注の中身が出ていない: {t:?}");
        assert!(t.starts_with('1'), "番号が振られていない: {t:?}");
    }
}


/// 印刷モードの折り方(`fold_print`)。
///
/// **編集の画面は切れ目の無い巻物**で、頁の間隔は紙の高さより詰まっている
/// (実測で紙 297mm に対し間隔 260mm — 余白ぶん)。だから紙の絵を後ろに
/// 敷くだけでは重なる。中身を折り直して初めてページが見える。
#[cfg(test)]
mod fold_print_tests {
    use crate::*;

    fn paper(w: f32, h: f32) -> PageSetup {
        PageSetup { w_mm: w, h_mm: h, left_mm: 20.0, right_mm: 20.0,
                    top_mm: 20.0, bottom_mm: 20.0, columns: 1, line_pitch_pt: 0.0, header_mm: 15.0, footer_mm: 17.5, char_grid: false, char_space_pt: 0.0, top_fixed: false, bottom_fixed: false, first_top_mm: None, first_bottom_mm: None, even_top_mm: None, even_bottom_mm: None, page_fmt: Default::default(), header_gap_mm: 0.0, footer_gap_mm: 0.0, gap_gives: [false; 2], borders: None, col_spec: ColumnSpec::NONE, line_num: LineNum::NONE }
    }
    fn line(y: f32) -> Line {
        Line { cells: vec![Cell { kern_mm: 0.0, ch: 'あ', x_mm: 0.0, w_mm: 4.0, size_pt: 10.5,
                                  off: 0, fmt: Default::default(), font: None }].into(),
               y_mm: y, from_body: true, x0_mm: 0.0, para0: 0, keep_next: false, keep_lines: false, widow: false, byte0: 0, cell: None, dip_mm: 0.0, foot_mm: None, before_mm: 0.0, head: 0 }
    }

    #[test]
    fn stacks_by_paper_height_per_page() {
        let mut s = Sheet { lines: vec![line(20.0), line(270.0), line(530.0)], ..Default::default() };
        // 巻物では 260mm 間隔でも、折れば紙の高さ(+隙間)で積まれる
        let tops = fold_print(&mut s, &[paper(210.0, 297.0); 3], &[0.0, 260.0, 522.0],
                               &[f32::NEG_INFINITY, 270.0, 530.0], 8.0);
        assert_eq!(tops, vec![0.0, 305.0, 610.0], "頁の上端が紙の高さで積まれていない");
        assert_eq!(s.lines[0].y_mm, 20.0, "1頁目の中の位置がずれた");
        assert_eq!(s.lines[1].y_mm, 305.0 + 10.0, "2頁目の中の位置がずれた");
        assert_eq!(s.lines[2].y_mm, 610.0 + 8.0, "3頁目の中の位置がずれた");
    }

    /// **頁ごとに紙が違ってよい。** 節で縦から横に変わる文書がこれ
    #[test]
    fn paper_height_may_differ_per_page() {
        let mut s = Sheet { lines: vec![line(20.0), line(270.0)], ..Default::default() };
        let tops = fold_print(&mut s, &[paper(210.0, 297.0), paper(297.0, 210.0)],
                              &[0.0, 260.0], &[f32::NEG_INFINITY, 270.0], 8.0);
        assert_eq!(tops, vec![0.0, 305.0], "縦の紙の高さで積んでいない");
        assert_eq!(s.lines[1].y_mm, 315.0);
    }

    /// 1頁だけの文書は中身を動かさない(折る必要が無い)
    #[test]
    fn a_single_page_is_left_alone() {
        let mut s = Sheet { lines: vec![line(20.0), line(100.0)], ..Default::default() };
        let tops = fold_print(&mut s, &[paper(210.0, 297.0)], &[0.0], &[f32::NEG_INFINITY], 8.0);
        assert_eq!(tops, vec![0.0]);
        assert_eq!(s.lines[0].y_mm, 20.0);
        assert_eq!(s.lines[1].y_mm, 100.0);
    }

    /// 脚注の**印のある行**も一緒に折る。折らないと、紙の下に出す位置が
    /// 巻物のままになって別の頁に出る
    #[test]
    fn the_footnote_mark_is_laid_out_with_the_text() {
        let mut s = Sheet {
            lines: vec![line(20.0), line(270.0)],
            notes: vec![NoteBlock { no: 1, at_y: 270.0, h_mm: 5.0, ..Default::default() }],
            ..Default::default()
        };
        fold_print(&mut s, &[paper(210.0, 297.0); 2], &[0.0, 260.0],
                   &[f32::NEG_INFINITY, 270.0], 8.0);
        assert_eq!(s.notes[0].at_y, 315.0, "脚注の目印が巻物のまま");
    }

    /// **頁は「その頁の最初の行」で分ける** — 紙の上端(offsets)は最初の行より
    /// 余白ぶん上にあるので、境に使うと**前の頁の末尾が次の頁へ化ける**。
    /// 巻物は空きを詰めて流れるので、上端は前の頁の終わりより手前に来る
    /// (2026-08-17、発表の組み方で踏んだ)
    #[test]
    fn pages_split_at_the_first_line_not_the_paper_top() {
        // 1頁目は 20 と 270、2頁目は 280 から。2頁目の紙の上端は 260 で、
        // 270 の行より**上**にある
        let mut s = Sheet { lines: vec![line(20.0), line(270.0), line(280.0)], ..Default::default() };
        let tops = fold_print(&mut s, &[paper(210.0, 297.0); 2], &[0.0, 260.0],
                              &[f32::NEG_INFINITY, 280.0], 8.0);
        assert_eq!(s.lines[1].y_mm, 270.0, "1頁目の末尾が次の頁へ化けた");
        assert_eq!(s.lines[2].y_mm, tops[1] + 20.0, "2頁目の頭がずれた");
    }

    /// 折ったら**頁の切れ目**もその位置に置き直す(紙に写す側が見る)
    #[test]
    fn moves_the_break() {
        let mut s = Sheet { lines: vec![line(20.0), line(270.0)], ..Default::default() };
        fold_print(&mut s, &[paper(210.0, 297.0); 2], &[0.0, 260.0],
                   &[f32::NEG_INFINITY, 270.0], 8.0);
        assert_eq!(s.breaks, vec![305.0], "切れ目が折った後の位置になっていない");
    }
}

#[cfg(test)]
mod fill_tests {
    use crate::{adoc, fill};
    use std::collections::BTreeMap;

    fn line(items: &[(&str, &str)]) -> BTreeMap<String, String> {
        items.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    const TMPL_OF: &str = "= 請求書\n\n\
        {{宛名}} 御中\n\n\
        |===\n\
        | 品名 | 数量\n\
        | {{明細.品名}} | {{明細.数量}}\n\
        |===\n\n\
        合計 {{合計}} 円\n";

    /// **空のデータで通すと、穴の名前が全部出て、本文は変わらない。**
    ///
    /// MCP の `doc_merge_fields`(2026-08-21 の C-2)がこの性質に頼って
    /// います。穴の名前を並べる関数は無いので、空のデータで1度通して
    /// `unknown` を読み、返ってきた文書は捨てます。
    ///
    /// *埋まらない穴をそのまま残す*作りをやめると、道具が黙って壊れます。
    /// 表の群の行はデータが無いと消えるので、**返り値は使いません**が、
    /// 元の文書が変わらないことも合わせて見ます。
    #[test]
    fn empty_data_reveals_every_field_name() {
        let d = adoc::parse(TMPL_OF).expect("雛形が読めない");
        let from = d.paragraphs().count();
        let (_, rep) = fill::fill(&d, &fill::Data::new());
        // **表の群は、列ごとではなく群の名前で出ます**(「明細.品名」では
        // なく「明細」)。行を増やす仕掛けなので、埋めるときも群の単位です
        for name in ["宛名", "合計", "明細"] {
            assert!(rep.unknown.iter().any(|x| x == name), "{name} が出ていない: {:?}", rep.unknown);
        }
        // 同じ名前は1度だけ(道具はこれをそのまま一覧に出します)
        let mut order = rep.unknown.clone();
        order.sort();
        let src_count = order.len();
        order.dedup();
        assert_eq!(order.len(), src_count, "同じ名前が2度出ている: {:?}", rep.unknown);
        // 元の文書は触られていない
        assert_eq!(d.paragraphs().count(), from, "元の文書が変わっている");
        let text: String = d
            .paragraphs()
            .flat_map(|p| p.runs.iter())
            .map(|r| r.text.as_str())
            .collect();
        assert!(text.contains("{{宛名}}"), "穴が消えている: {text}");
    }

    /// **明細の行がデータの数だけ増える。** ここが帳票の芯です。
    #[test]
    fn detail_rows_grow() {
        let d = adoc::parse(TMPL_OF).expect("雛形が読めない");
        let mut data = fill::Data::new();
        data.set("宛名", "みほん商事").set("合計", "3,000");
        data.push_row("明細", line(&[("品名", "鉛筆"), ("数量", "10")]));
        data.push_row("明細", line(&[("品名", "消しゴム"), ("数量", "5")]));
        data.push_row("明細", line(&[("品名", "定規"), ("数量", "2")]));

        let (out, rep) = fill::fill(&d, &data);
        let t = out.tables().next().expect("表が無い");
        // 見出しの1行 + 明細3行
        assert_eq!(t.rows.len(), 4, "行が増えていない: {}", t.rows.len());
        let text = |r: usize, c: usize| -> String {
            t.rows[r][c].paragraphs.iter()
                .flat_map(|p| p.runs.iter()).map(|x| x.text.as_str()).collect()
        };
        assert_eq!(text(1, 0), "鉛筆");
        assert_eq!(text(3, 1), "2");
        assert_eq!(rep.expanded.get("明細"), Some(&3));
        assert!(rep.unknown.is_empty(), "分からない名前があった: {:?}", rep.unknown);

        // 表の外も差し込まれる
        let body: String = out.paragraphs().flat_map(|p| p.runs.iter())
            .map(|r| r.text.as_str()).collect();
        assert!(body.contains("みほん商事 御中"), "宛名が入っていない: {body}");
        assert!(body.contains("合計 3,000 円"), "合計が入っていない: {body}");
    }

    /// **分からない名前を黙って空にしない。** 空にすると「金額が空欄の
    /// 請求書」が黙って出来上がります。
    #[test]
    fn unknown_names_are_kept_and_reported() {
        let d = adoc::parse(TMPL_OF).expect("雛形が読めない");
        let mut data = fill::Data::new();
        data.set("宛名", "みほん商事"); // 合計を入れ忘れた
        data.push_row("明細", line(&[("品名", "鉛筆"), ("数量", "10")]));

        let (out, rep) = fill::fill(&d, &data);
        let body: String = out.paragraphs().flat_map(|p| p.runs.iter())
            .map(|r| r.text.as_str()).collect();
        assert!(body.contains("{{合計}}"), "空にしてしまった: {body}");
        assert_eq!(rep.unknown, vec!["合計".to_string()]);
        assert!(rep.summary().contains("合計"), "報告に出ていない: {}", rep.summary());
    }

    /// データが1行も無いときは、明細の行が消えます(見出しは残る)。
    #[test]
    fn an_empty_detail_list_produces_no_rows() {
        let d = adoc::parse(TMPL_OF).expect("雛形が読めない");
        let mut data = fill::Data::new();
        data.set("宛名", "-").set("合計", "0");
        data.rows.insert("明細".into(), vec![]);
        let (out, rep) = fill::fill(&d, &data);
        assert_eq!(out.tables().next().unwrap().rows.len(), 1, "見出しだけ残るはず");
        assert_eq!(rep.expanded.get("明細"), Some(&0));
    }

    /// CSV 1枚で、1つだけの値と明細の両方をまかないます。
    #[test]
    fn reads_from_csv() {
        let src = "宛名,品名,数量\nみほん商事,鉛筆,10\nみほん商事,消しゴム,5\n";
        let d = fill::from_csv(src, "明細");
        assert_eq!(d.values.get("宛名"), Some(&"みほん商事".to_string()));
        assert_eq!(d.rows["明細"].len(), 2);
        assert_eq!(d.rows["明細"][1]["品名"], "消しゴム");
    }

    /// 囲みの中の改行とカンマを読み違えないこと。
    #[test]
    fn reads_csv_quoting() {
        let src = "品名,備考\n\"鉛筆, HB\",\"1行目\n2行目\"\n";
        let d = fill::from_csv(src, "明細");
        assert_eq!(d.rows["明細"][0]["品名"], "鉛筆, HB");
        assert_eq!(d.rows["明細"][0]["備考"], "1行目\n2行目");
    }

    /// 差し込む所を見つけられること(画面から使うときの判断に要ります)。
    #[test]
    fn counts_the_merge_fields() {
        let d = adoc::parse(TMPL_OF).expect("雛形が読めない");
        assert_eq!(fill::groups(&d), vec!["明細".to_string()]);
        let plain = adoc::parse("= 題\n\nただの本文。\n").unwrap();
        assert!(fill::groups(&plain).is_empty(), "無い所を有ると言った");
    }

    /// **A template can be used any number of times** (the original is not changed).
    #[test]
    fn the_template_is_not_modified() {
        let d = adoc::parse(TMPL_OF).expect("雛形が読めない");
        let mut data = fill::Data::new();
        data.set("宛名", "一回目").set("合計", "1");
        data.push_row("明細", line(&[("品名", "あ"), ("数量", "1")]));
        let before = adoc::write(&d);
        let _ = fill::fill(&d, &data);
        // 表の書き方は読むときに空白を許し、書くときは詰めるので、
        // 元の字ではなく**書き出した字どうし**で比べます
        assert_eq!(adoc::write(&d), before, "雛形が書き換わった");
        // 2回目も同じ結果になること
        let (a, _) = fill::fill(&d, &data);
        let (b, _) = fill::fill(&d, &data);
        assert_eq!(adoc::write(&a), adoc::write(&b), "2回目が違う");
    }
}

#[cfg(test)]
mod indent_tests {
    use super::*;
    use crate::theme;

    /// **1行目の字下げが紙面に出る。** 日本語の本文は1字下げるのが普通です。
    /// テンプレートに `字下げ = 1` と書くと、その段落の1行目だけが下がります
    /// (2026-08-18。それまで模型は値を持つだけで、紙面では使っていませんでした)。
    #[test]
    fn indents_only_the_first_line() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let doc = crate::adoc::parse(
            "あいうえおかきくけこさしすせそたちつてとなにぬねのはひふへほまみむめも
",
        )
        .unwrap();
        let th = theme::parse("[文書]\n大きさ = 10.5\n\n[スタイル.本文]\n字下げ = 1\n").unwrap();
        let c = theme::compose(&doc, &th);
        // 10.5pt の1字 = 210 twips
        let p0 = c.paragraphs().next().unwrap();
        assert_eq!(p0.first_line_twips, 210, "合成で字下げが乗らない");

        let s = layout(&c, &m, &Frame { measure_mm: 60.0, line_height_mm: 6.0, y0_mm: 20.0});
        assert!(s.lines.len() >= 2, "2行以上に折れていない");
        // 1行目は下がり、2行目は下がらない
        let head = |i: usize| s.lines[i].cells[0].x_mm;
        let text = 10.5 * 25.4 / 72.0;
        assert!((head(0) - head(1) - text).abs() < 0.2,
                "1行目だけが1字ぶん下がっていない: {} と {}", head(0), head(1));
    }

    /// **行の後ろの覚え書きを落とす。** TOML の普通の書き方で、これが読めないと
    /// 手引きに載せた見本がそのまま落ちます(2026-08-18 に踏みました)。
    #[test]
    fn drops_the_trailing_note_on_a_line() {
        let th = theme::parse(
            "[組み方]\n横幅 = \"可変\"     # 窓の幅で組む\n\n\
             [スタイル.本文]\n字下げ = 1   # 1字下げ\n色 = \"C0392B\"\n",
        )
        .expect("覚え書きつきが読めない");
        assert!(th.setting.fluid, "横幅の指定が読めていない");
        assert_eq!(th.style("本文").unwrap().first_line_chars, Some(1.0));
        // 囲みの中の # は字として残る
        let th2 = theme::parse("[スタイル.本文]\n色 = \"#C0392B\"\n").unwrap();
        assert_eq!(th2.style("本文").unwrap().color.as_deref(), Some("#C0392B"));
    }

    /// **字下げは Web にも出る。** テンプレートの鍵は、通る道が全部揃って
    /// いないと「効かない」だけが残ります(2026-08-18、条件を当てて見つけた —
    /// 字下げは紙には出るのに CSS に出ていませんでした)。
    #[test]
    fn the_indent_reaches_the_css() {
        let th = theme::parse("[スタイル.本文]\n字下げ = 1\n").unwrap();
        let css = crate::html_write::css(&th, false);
        assert!(css.contains("text-indent:1em"), "CSS に字下げが出ていない:\n{css}");
    }

    /// 書いた物を読み直すと同じになる(テンプレートの往復)。
    #[test]
    fn the_indent_round_trips() {
        let th = theme::parse("[スタイル.本文]\n字下げ = 1\n").unwrap();
        let back = theme::parse(&theme::write(&th)).unwrap();
        assert_eq!(back.style("本文").unwrap().first_line_chars, Some(1.0));
    }
}

#[cfg(test)]
mod title_tests {
    use crate::{adoc, html_write, theme};

    /// **表題が紙面に出る。** 2026-08-18 まで文書の情報にしか入らず、
    /// 開くと題名が消えて見えていました。
    #[test]
    fn the_title_becomes_a_body_paragraph() {
        let src = "= 月次報告\n:template: 型\n\n== まとめ\n\n本文です。\n";
        let d = adoc::parse(src).expect("読めない");
        assert_eq!(adoc::write(&d), src, "往復していない");
        // 文書の情報にも入る(docx の往復に要る)
        assert_eq!(d.props.title, "月次報告");
        // 本文の先頭の段落にもなる
        let ps: Vec<_> = d.paragraphs().collect();
        assert_eq!(ps[0].style, crate::doc::ParaStyle::Title);
        assert_eq!(ps[0].runs[0].text, "月次報告");
        // テンプレートの「表題」が当たる(既定は 20pt の太字)
        let c = theme::compose(&d, &theme::default_theme());
        let t = c.paragraphs().next().unwrap();
        assert_eq!(t.runs[0].size_pt, Some(20.0), "表題に書式が当たらない");
        assert!(t.runs[0].fmt.bold);
        // HTML では h1.title(2回出ない)
        let h = html_write::body(&d);
        assert_eq!(h.matches("<h1").count(), 1, "h1 が2つある:\n{h}");
        assert!(h.contains("<h1 class=\"title\">月次報告</h1>"), "{h}");
    }

    /// docx から来た文書(表題の段落が無く、文書の情報にだけ題名がある)でも
    /// HTML には題名が出る。
    #[test]
    fn a_title_that_only_exists_in_the_metadata_still_shows() {
        let mut d = crate::doc::Document::plain("本文だけ。");
        d.props.title = "受け取った文書".into();
        let h = html_write::body(&d);
        assert!(h.contains("<h1 class=\"title\">受け取った文書</h1>"), "{h}");
    }
}

#[cfg(test)]
mod fill_reference_tests {
    use crate::{adoc, fill};

    /// **差し込みは本家の `{member}` で書けます**(2026-08-18)。
    /// AsciiDoc は属性の参照を `{member}` と書くので、そちらに寄せました。
    /// 前からの `{{member}}` も受け続けます(手引きと見本がその形で出ています)。
    #[test]
    fn mail_merge_accepts_the_vendor_notation() {
        for src in ["請求先: {宛名} 様\n", "請求先: {{宛名}} 様\n"] {
            let d = adoc::parse(src).expect("読めない");
            let mut data = fill::Data::new();
            data.set("宛名", "山田太郎");
            let (out, rep) = fill::fill(&d, &data);
            let text: String = out
                .paragraphs()
                .flat_map(|p| p.runs.iter())
                .map(|r| r.text.as_str())
                .collect();
            assert_eq!(text, "請求先: 山田太郎 様", "差し込めていない: {src:?}");
            assert!(rep.unknown.is_empty(), "分からない名前が出た: {rep:?}");
        }
    }

    /// **普通の文の中括弧は差し込みの穴にしません。** 名前に空白が入る物は
    /// 穴ではない、と見ます(`{ x + y }` のような字を巻き込まないため)。
    #[test]
    fn braces_containing_a_space_are_not_fields() {
        let d = adoc::parse("式は { x + y } です。\n").expect("読めない");
        let (out, rep) = fill::fill(&d, &fill::Data::new());
        let text: String = out
            .paragraphs()
            .flat_map(|p| p.runs.iter())
            .map(|r| r.text.as_str())
            .collect();
        assert_eq!(text, "式は { x + y } です。");
        assert!(rep.unknown.is_empty(), "普通の文を穴と見た: {rep:?}");
    }
}

#[cfg(test)]
mod adoc_reference_tests {
    use crate::adoc;

    /// **表のセルは次の行に続く**(本家の作法)。2026-08-18 まで断っていたので、
    /// 本家の手引き 176 枚のうち 11 枚が開けませんでした。
    #[test]
    fn a_table_cell_continues_on_the_next_line() {
        // 1行目のセルの数が桁の数(ここでは2桁)。以降は流れで切られる
        let src = "|===\n|あ |い\n|一つ目のセル\nその続きの行\n|二つ目\n|===\n";
        let d = adoc::parse(src).expect("読めない");
        let t = d.tables().next().expect("表が無い");
        let text = |r: usize, c: usize| -> String {
            t.rows[r][c].paragraphs.iter().flat_map(|p| p.runs.iter())
                .map(|x| x.text.as_str()).collect()
        };
        assert_eq!(t.rows.len(), 2, "2行にならない: {:?}", t.rows.len());
        assert_eq!(text(1, 0), "一つ目のセルその続きの行", "続きの行が繋がっていない");
        assert_eq!(text(1, 1), "二つ目", "1行に1セルずつ書いた分が流れていない");
    }

    /// **セルの指定を読み飛ばす**(`h|` 見出し・`^|` 中央・`a|` など)。
    /// 効かせるのは結合だけで、残りは指定として捨てます。
    #[test]
    fn skips_cell_specs() {
        let d = adoc::parse("|===\nh|見出し ^|中央 a|中身\n|===\n").expect("読めない");
        let t = d.tables().next().expect("表が無い");
        assert_eq!(t.rows[0].len(), 3, "セルが3つに割れていない");
        let text: String = t.rows[0][0].paragraphs.iter().flat_map(|p| p.runs.iter())
            .map(|x| x.text.as_str()).collect();
        assert_eq!(text, "見出し", "指定が字に混ざった");
    }

    /// **文書の頭は空行までが頭。** 著者の行で打ち切ると、その後ろの属性が
    /// 本文に落ちて、書き戻しで消えます(2026-08-18 に本家の README で発覚)。
    #[test]
    fn the_head_runs_to_the_blank_line() {
        let src = "= 題\n著者 <mail>\n// 覚え書き\n:idprefix:\n:idseparator: -\n\n本文。\n";
        let d = adoc::parse(src).expect("読めない");
        assert_eq!(adoc::write(&d), src, "頭が往復していない");
        assert_eq!(d.paragraphs().count(), 2, "頭が本文に落ちた");
    }

    /// **行を継ぐときの空白。** 日本語は入れず、英語は入れます。
    #[test]
    fn the_joint_space_is_dropped_only_for_japanese() {
        let d = adoc::parse("plain CSS.\nThe build minifies it.\n").expect("読めない");
        let text: String = d.paragraphs().flat_map(|p| p.runs.iter())
            .map(|r| r.text.as_str()).collect();
        assert_eq!(text, "plain CSS. The build minifies it.", "英語の語がくっついた");
        let d2 = adoc::parse("日本語の文を\n行で折った。\n").expect("読めない");
        let text2: String = d2.paragraphs().flat_map(|p| p.runs.iter())
            .map(|r| r.text.as_str()).collect();
        assert_eq!(text2, "日本語の文を行で折った。", "日本語に空白が入った");
    }
}

#[cfg(test)]
mod adoc_notes_tests {
    use crate::adoc;

    /// **表に取り込んだ `[cols=]` は帳簿に出さない**(2026-08-19)。
    ///
    /// 桁の割合は表の物として読んでいるので、「読み飛ばした」と言うと嘘に
    /// なります。表の題(`.題`)と同じ作法です。実機で calc に `.adoc` を
    /// 開かせたとき、下の帳簿に「塊の指定」が出ていて気づきました。
    #[test]
    fn column_specs_absorbed_into_the_table_are_not_logged() {
        let (d, ledger) = adoc::parse_full(
            ".売上\n[cols=\"1,1\"]\n|===\n|月 |額\n\n|4月 |100\n|===\n",
        )
        .expect("読めない");
        assert!(!ledger.iter().any(|x| x.contains("ブロックの指定")), "取り込んだのに帳簿に出た: {ledger:?}");
        let t = d.tables().next().expect("表が無い");
        assert_eq!(t.col_ratio, vec![1.0, 1.0], "桁の割合を取り込んでいない");

        // 表と関係のない `[…]` は、いままでどおり帳簿に出る
        let (_, ledger2) = adoc::parse_full("[source,python]\n----\nx = 1\n----\n").expect("読めない");
        assert!(ledger2.iter().any(|x| x.contains("ブロックの指定")), "{ledger2:?}");
    }

    /// **本家にあってうちに無い書き方は、帳簿に出す。**
    ///
    /// 字は本文として残りますが、意味は落ちています。2026-08-18 まで8つ試して
    /// 8つとも黙って本文に化けていました(手引きには「読めないと言う」と
    /// 書いてあったので、文書のほうが嘘でした)。
    #[test]
    fn unsupported_notation_is_logged() {
        // **コードブロックは 2026-09-03 に種類が分かるようになりました。** 帳簿には
        // 出ず、中身に「コードブロック」の名前が付きます(ここでは逆を確かめます)
        let (d, notes) = adoc::parse_full("----\nlet x = 1;\n----\n").expect("読めない");
        assert!(notes.is_empty(), "種類の分かる塊が帳簿に出た: {notes:?}");
        assert!(d.paragraphs().any(|p| p.style_id.as_deref() == Some("コードブロック")));
        for (what, src) in [
            ("ブロックの題", ".表の題\n\nふつうの段落。\n"),
            ("取り込み", "include::別の.adoc[]\n"),
            ("属性の参照", "宛名は {宛名} です。\n"),
            // **見出し4・5 は 2026-08-18 に読めるようになりました。**
            // ここには置きません(帳簿に出ないのが正しい)
            ("ブロックの指定", "[source,python]\n----\nprint(1)\n----\n"),
            ("チェックの箇条書き", "* [x] 済み\n"),
        ] {
            let (_, notes) = adoc::parse_full(src).expect("読めない");
            assert!(!notes.is_empty(), "{what}を黙って本文に化けさせた");
        }
    }

    /// **うちの書き方では帳簿に何も出ない。** 毎回出ると、本当に落ちたときに
    /// 気づけなくなります。
    #[test]
    fn our_own_notation_leaves_the_log_empty() {
        let src = "= 題\n:template: 型\n\n== 見出し\n\n本文と*強調*。\
                   ruby:漢字[かんじ]。footnote:[注]\n\n* あ\n* い\n\n\
                   . 一\n. 二\n\n____\n引用。\n____\n\n<<<\n\n\
                   |===\n2+|見出し\n|あ |い\n|===\n\nstem:[x^2]\n\n\
                   image::images/図1.png[]\n\nfield:名前[お名前]\n\n\
                   宛名は {{宛名}} です。\n";
        let (_, notes) = adoc::parse_full(src).expect("読めない");
        assert!(notes.is_empty(), "うちの書き方で帳簿が出た: {notes:?}");
    }
}

#[cfg(test)]
mod adoc_dropped_tests {
    use crate::adoc;
    use crate::doc::{CharFormat, Document, Paragraph, Run};

    /// **adoc で保存すると消える物を、消える前に数える。**
    ///
    /// 消すこと自体は決めたとおりですが、黙って消すと、人は開き直したときに
    /// 初めて気づきます(2026-08-17)。
    #[test]
    fn counts_and_reports_what_is_lost() {
        let mut d = Document::default();
        let mut p = Paragraph::default();
        p.runs.push(Run {
            text: "色つき".into(),
            size_pt: Some(16.0),
            font: None,
            fmt: CharFormat { color: Some("FF0000".into()), ..Default::default() },
        });
        p.align = crate::doc::Align::Center;
        d.push_para(p);
        d.watermark = Some("社外秘".into());
        d.header.paragraphs.push(Paragraph::default());
        d.header.paragraphs[0].runs.push(Run {
            text: "ヘッダーの字".into(),
            size_pt: None,
            font: None,
            fmt: CharFormat::default(),
        });

        let got = adoc::dropped(&d);
        for what in ["文字の色", "字の大きさ", "段落の揃え", "透かし", "ヘッダー"] {
            assert!(got.contains(&what), "「{what}」が挙がっていない: {got:?}");
        }
    }

    /// 意味だけの文書では**何も消えません。** ここが空でないと、毎回
    /// 「消えました」と出て、本当に消える時に気づけなくなります。
    #[test]
    fn a_semantics_only_document_loses_nothing() {
        let src = "= 題\n\n== 章\n\n本文と*強調*。\n\n* あ\n* い\n";
        let d = adoc::parse(src).expect("読めない");
        assert!(adoc::dropped(&d).is_empty(), "何も無いのに挙がった: {:?}", adoc::dropped(&d));
    }
}

#[cfg(test)]
mod html_write_tests {
    use crate::{adoc, html_write, theme};

    fn doc(src: &str) -> crate::doc::Document {
        adoc::parse(src).expect("adoc が読めない")
    }

    /// **本文は意味だけ。** 見た目は CSS の側に出て、HTML には入りません。
    #[test]
    fn the_look_goes_to_css_the_text_to_html() {
        // 前後が字なので二重の印(本家は `*ここ*が` を強調として読みません)
        let d = doc("= 題\n\n== 章の名前\n\n本文です。**ここ**が大事。\n");
        let th = theme::parse("[スタイル.見出し1]\n大きさ = 20\n太字 = true\n").unwrap();
        let p = html_write::page(&d, &th);

        // 意味はタグで出る
        assert!(p.html.contains("<h2>章の名前</h2>"), "題名があるので h2 のはず:\n{}", p.html);
        assert_eq!(p.html.matches("<h1").count(), 1, "h1 が2つ以上ある:\n{}", p.html);
        assert!(p.html.contains("<strong>ここ</strong>"), "強調が strong になっていない");
        // 見た目は HTML に入らない
        assert!(!p.html.contains("font-size:20pt\""), "見た目が本文に埋まった");
        // 見た目は CSS に出る
        assert!(p.css.contains("h2 {"), "見出し1 の規則が h2 に当たっていない:\n{}", p.css);
        assert!(p.css.contains("font-size:20pt"), "大きさが CSS に出ていない");
    }

    /// **テンプレートを替えると CSS だけが変わる。** これが「同じ本文で
    /// Web にも帳票にもなる」の根拠です。
    #[test]
    fn changing_the_template_leaves_the_text() {
        let d = doc("= 題\n\n本文です。\n");
        let web = theme::parse("[組み方]\n横幅 = \"可変\"\n区切り = \"なし\"\n").unwrap();
        let paper = theme::parse("[スタイル.本文]\n大きさ = 10.5\n").unwrap();
        let a = html_write::page(&d, &web);
        let b = html_write::page(&d, &paper);
        assert_eq!(html_write::body(&d), html_write::body(&d), "本文が安定しない");
        assert_ne!(a.css, b.css, "テンプレートを替えても CSS が同じ");
        assert!(a.css.contains("max-width"), "横幅可変が効いていない:\n{}", a.css);
    }

    /// 箇条書きは `ul` / `ol` にまとめます(HTML の入れ物の作法)。
    #[test]
    fn bullets_are_wrapped_together() {
        let d = doc("= 題\n\n* あ\n* い\n* う\n");
        let h = html_write::body(&d);
        assert_eq!(h.matches("<ul>").count(), 1, "ul が1つでない:\n{h}");
        assert_eq!(h.matches("<li>").count(), 3, "項目が3つでない:\n{h}");
    }

    /// 出来た HTML が**形として正しい**か(閉じ忘れ・入れ子の乱れが無いか)。
    #[test]
    fn the_produced_html_is_well_formed() {
        let d = doc("= 題\n\n== 章\n\n本文。*強調*と_斜体_。\n\n* あ\n* い\n\n____\n引用です。\n____\n");
        let th = theme::parse("[スタイル.見出し1]\n大きさ = 18\n").unwrap();
        let p = html_write::page(&d, &th);
        // 開いた数と閉じた数が合うこと
        for tag in ["h1", "h2", "p", "ul", "li", "strong", "em", "blockquote", "style", "body"] {
            let open = p.html.matches(&format!("<{tag}")).count();
            let close = p.html.matches(&format!("</{tag}>")).count();
            assert_eq!(open, close, "{tag} の開閉が合わない({open} 対 {close}):\n{}", p.html);
        }
        assert!(p.html.starts_with("<!DOCTYPE html>"), "宣言が無い");
    }

    /// **記入欄が adoc で往復する。** 意味だけの本文に書けなければ、
    /// アプリの形にできません(2026-08-17)。
    #[test]
    fn form_fields_round_trip_through_adoc() {
        use crate::{adoc, doc::SdtKind as K};
        let src = "= 申し込み\n\n\
                   field:name[お名前]\n\n\
                   field:addr[ご住所,複数行]\n\n\
                   field:kind[参加区分,選ぶ:一般|学生]\n\n\
                   field:day[希望日,日付]\n";
        let d = adoc::parse(src).expect("読めない");
        let got: Vec<_> = html_write::fields(&d)
            .into_iter()
            .map(|s| (s.tag, s.alias, s.kind, s.items))
            .collect();
        assert_eq!(
            got,
            vec![
                ("name".into(), "お名前".into(), K::Text, vec![]),
                ("addr".into(), "ご住所".into(), K::Complex, vec![]),
                ("kind".into(), "参加区分".into(), K::Dropdown,
                 vec!["一般".to_string(), "学生".to_string()]),
                ("day".into(), "希望日".into(), K::Date, vec![]),
            ]
        );
        // 書き戻すと元の字に戻る
        assert_eq!(adoc::write(&d), src, "往復していない");
    }

    /// A form field that is filled in is written as its text, in AsciiDoc and in HTML; one that is
    /// blank or shows its hint is written as a field, once also when the hint is in several runs
    #[test]
    fn a_filled_form_field_is_written_as_its_text() {
        use crate::doc::{CharFormat, Document, Paragraph, Run, Sdt, SdtKind as K, SdtRaw};
        use crate::adoc;
        let run = |t: &str, sdt: Option<(K, &str)>, hint: bool| Run {
            text: t.into(),
            size_pt: None,
            font: None,
            fmt: CharFormat {
                sdt: sdt.map(|(kind, a)| Box::new(Sdt { kind, alias: a.into(), tag: a.into(), items: vec!["甲".into(), "乙".into()] })),
                sdt_raw: hint.then(|| std::sync::Arc::new(SdtRaw { uid: 7, pr: "<w:sdtPr><w:showingPlcHdr/></w:sdtPr>".into(), end_pr: None, snapshot: None, outer: None, block: false, holds: 0 })),
                ..Default::default()
            },
        };
        let mut d = Document::default();
        for runs in [
            vec![run("申請者: ", None, false), run("山田", Some((K::Text, "氏名")), false), run("花子", Some((K::Text, "氏名")), false), run(" 様", None, false)],
            vec![run("住所: ", None, false), run("ここに", Some((K::Text, "住所")), true), run("入力", Some((K::Text, "住所")), true)],
            vec![run("電話: ", None, false), run("    ", Some((K::Phone, "電話")), false)],
            vec![run("区分: ", None, false), run("乙", Some((K::Dropdown, "区分")), false)],
            vec![run("☐", Some((K::Checkbox, "同意")), false), run("☑", Some((K::Checkbox, "確認")), false)],
        ] {
            d.blocks.push(crate::Block::Para(Paragraph { runs, ..Default::default() }));
        }
        let src = adoc::write(&d);
        let want = ["申請者: 山田花子 様", "住所: field:住所[住所]", "電話: field:電話[電話,電話]", "区分: 乙", "field:同意[同意,チェック]☑"];
        assert_eq!(src.lines().filter(|l| !l.is_empty()).collect::<Vec<_>>(), want, "{src}");
        let html = html_write::body(&d);
        assert!(html.contains("山田花子 様") && html.contains("区分: 乙"), "{html}");
        assert_eq!(html.matches("name=\"住所\"").count(), 1, "{html}");
        assert_eq!(adoc::write(&adoc::parse(&src).unwrap()), src);
    }

    /// **ラベル付きリストの値に入れた記入欄が消えない**(2026-08-18)。
    /// 申込用紙は「氏名:: field:氏名[お名前]」の形で書くので、ここが
    /// 落ちると用紙が空になる
    #[test]
    fn form_fields_in_labeled_list_values_survive() {
        let (doc, _) = crate::adoc::parse_full(
            "= 申込\n\n氏名:: field:氏名[お名前]\n人数:: field:人数[人数]\n",
        )
        .expect("読めない");
        let html = crate::html_write::body(&doc);
        assert!(html.contains("<dl>"), "ラベル付きリストになっていない: {html}");
        assert!(html.contains("name=\"氏名\""), "記入欄が消えた: {html}");
        assert!(html.contains("name=\"人数\""), "記入欄が消えた: {html}");
        assert_eq!(crate::html_write::fields(&doc).len(), 2);
    }

    /// **記入欄は form になる**(アプリビルダーの土台)。
    #[test]
    fn form_fields_become_a_form() {
        use crate::doc::{CharFormat, Document, Paragraph, Run, Sdt, SdtKind};
        let mut d = Document::default();
        let mut p = Paragraph::default();
        for (alias, tag, kind, items) in [
            ("お名前", "name", SdtKind::Text, vec![]),
            ("ご住所", "addr", SdtKind::Complex, vec![]),
            ("参加区分", "kind", SdtKind::Dropdown, vec!["一般".to_string(), "学生".to_string()]),
            ("希望日", "date", SdtKind::Date, vec![]),
        ] {
            p.runs.push(Run {
                text: String::new(),
                size_pt: None,
                font: None,
                fmt: CharFormat {
                    sdt: Some(Box::new(Sdt {
                        kind,
                        alias: alias.into(),
                        tag: tag.into(),
                        items,
                    })),
                    ..Default::default()
                },
            });
        }
        d.push_para(p);

        // 送り先があれば form で包む
        let th = theme::parse(
            "[送り先]\n宛先 = \"https://例.jp/受付\"\n送り方 = \"post\"\nボタン = \"申し込む\"\n",
        )
        .unwrap();
        let h = html_write::page(&d, &th).html;
        assert!(h.contains("<form action=\"https://例.jp/受付\" method=\"post\">"), "form が無い:\n{h}");
        assert!(h.contains("name=\"name\""), "名前の欄が無い");
        assert!(h.contains("<textarea"), "複数行の欄が無い");
        assert!(h.contains("<select"), "選ぶ欄が無い");
        assert!(h.contains("type=\"date\""), "日付の欄が無い");
        assert!(h.contains("申し込む</button>"), "送るボタンが無い");

        // **送り先が無ければ包まない。** 押しても何も起きない form は出さない
        let plain = theme::parse("[スタイル.本文]\n大きさ = 11\n").unwrap();
        let h2 = html_write::page(&d, &plain).html;
        assert!(!h2.contains("<form"), "送り先が無いのに form を出した:\n{h2}");
        assert!(h2.contains("name=\"name\""), "欄そのものは出るはず");
    }

    /// **adoc に書けるものは HTML にも出る。**
    ///
    /// 発注者 2026-08-17「AsciiDoc の文法とリボンのボタンと HTML/CSS を
    /// 合わせていくものでしょう」。片方にしか無い書き方があると、書いた人は
    /// 書き出して初めて消えたことに気づきます。ここが見張りです。
    ///
    /// 意味の単位を1つ足したら、この表にも1行足してください。
    #[test]
    fn what_adoc_can_write_also_reaches_html() {
        let src = "= 題\n\n\
                   [[しるし]]\n== 章\n\n\
                   本文と<<しるし>>への参照。\nfootnote:[注の文章]\n\n\
                   <<<\n\n\
                   改ページの後。\n\n\
                   image::images/図1.png[]\n\n\
                   stem:[x^2]\n\n\
                   ruby:漢字[かんじ]と https://例.jp[リンク]。\n\n\
                   x^2^ と H~2~O。\n\n\
                   |===\n\
                   2+|左右で1つ\n\
                   .2+|上下で1つ |ふつう\n\
                   |下の行\n\
                   |===\n";
        let d = doc(src);
        assert_eq!(adoc::write(&d), src, "adoc の往復が崩れた");
        let h = html_write::body(&d);

        for (what, mark) in [
            ("しおり", "id=\"しるし\""),
            ("相互参照", "href=\"#しるし\""),
            ("脚注の印", "href=\"#fn1\""),
            ("脚注の文章", "注の文章"),
            ("改ページ", "class=\"pagebreak\""),
            ("画像", "<img src=\"images/図1.png\""),
            ("数式", "data-tex=\"x^2\""),
            ("ルビ", "<ruby>漢字<rt>かんじ</rt></ruby>"),
            ("リンク", "href=\"https://例.jp\""),
            ("上付き", "<sup>2</sup>"),
            ("下付き", "<sub>2</sub>"),
            ("横の結合", "colspan=\"2\""),
            ("縦の結合", "rowspan=\"2\""),
        ] {
            assert!(h.contains(mark), "{what}が HTML に出ていない({mark}):\n{h}");
        }
        // 縦結合の続きのセルは書かない(rowspan が占めるので、書くと桁が増える)
        assert_eq!(h.matches("<td").count(), 4, "セルの数が合わない:\n{h}");
    }

    /// 画像の中身は**HTML に埋め込まず、別のファイルとして返します。**
    #[test]
    fn images_come_back_as_separate_files() {
        use crate::doc::{Document, InlineImage, Paragraph};
        let mut d = Document::default();
        let mut p = Paragraph::default();
        p.images_new.push(InlineImage { shape: None,
            bytes: std::sync::Arc::new(vec![0xFF, 0xD8, 1, 2, 3]), // jpeg の頭
            w_mm: 40.0,
            h_mm: 30.0,
            tex: None,
            src: None,
            off: 0,
            fill: None,
            parts: Vec::new(), valign: Default::default(),
        });
        d.push_para(p);
        let page = html_write::page(&d, &theme::default_theme());
        assert_eq!(page.assets.len(), 1, "画像が返ってこない");
        assert_eq!(page.assets[0].0, "images/図1.jpg", "拡張子を中身から見ていない");
        assert!(page.html.contains("src=\"images/図1.jpg\""), "本文が参照していない:\n{}", page.html);
        assert!(!page.html.contains("base64"), "画像を埋め込んだ");
    }

    /// A picture is written only into the folder of the page, and a link that runs a script is
    /// left out
    #[test]
    fn a_page_writes_nothing_outside_its_folder_and_runs_no_script() {
        let dir = std::path::Path::new("/site");
        let at = |rel: &str| html_write::asset_place(dir, rel);
        assert_eq!(at("images/図1.png"), Some(dir.join("images/図1.png")));
        assert_eq!(at("./a.png"), Some(dir.join("a.png")));
        for rel in ["", ".", "..", "../a.png", "a/../../b.png", "/tmp/a.png"] {
            assert_eq!(at(rel), None, "{rel}");
        }
        let html = |href: &str| {
            let mut d = crate::doc::Document::plain("押す");
            if let crate::doc::Block::Para(p) = &mut d.blocks[0] {
                p.runs[0].fmt.link = Some(href.into());
            }
            html_write::body(&d)
        };
        for href in ["https://example.com/a?b=javascript:c", "mailto:a@example.com", "../a.html", "#章", "a/b:c.html", "slack://x", "data.html"] {
            assert!(html(href).contains("<a href="), "{href}");
        }
        for href in ["javascript:alert(1)", " JavaScript:alert(1)", "java\nscript:alert(1)", "\u{1}vbscript:x", "data:text/html,<script>"] {
            let h = html(href);
            assert!(!h.contains("<a ") && h.contains("押す"), "{href}: {h}");
        }
    }

    /// **目次は nav にまとめます**(2026-08-18)。前は普通の段落として並び、
    /// Web では本文と見分けが付きませんでした。
    #[test]
    fn the_table_of_contents_is_wrapped_in_nav() {
        use crate::doc::{Document, Paragraph, ParaStyle, Run};
        let mut d = Document::default();
        let mut line = |style: ParaStyle, text: &str| {
            let mut p = Paragraph { style, line_spacing: 1.0, ..Default::default() };
            p.runs.push(Run {
                text: text.into(),
                size_pt: None,
                font: None,
                fmt: Default::default(),
            });
            d.push_para(p);
        };
        line(ParaStyle::Toc(1), "はじめに … 1");
        line(ParaStyle::Toc(2), "その1 … 2");
        line(ParaStyle::Body, "本文です。");
        let h = html_write::body(&d);
        assert_eq!(h.matches("<nav class=\"toc\">").count(), 1, "nav が1つでない:\n{h}");
        assert_eq!(h.matches("</nav>").count(), 1, "nav の閉じが1つでない:\n{h}");
        assert!(h.contains("class=\"toc1\""), "段の深さが class に出ていない:\n{h}");
        // 本文は nav の外
        let after = h.split("</nav>").nth(1).unwrap_or("");
        assert!(after.contains("本文です。"), "本文が nav の中に入った:\n{h}");
    }

    /// 逃がし忘れると、本文の `<` でページが壊れます。
    #[test]
    fn escapes_special_characters() {
        let d = doc("= 題\n\n1 < 2 & 3 > 0\n");
        let h = html_write::body(&d);
        assert!(h.contains("1 &lt; 2 &amp; 3 &gt; 0"), "逃がせていない:\n{h}");
    }
}

#[cfg(test)]
mod char_format_tests {
    use crate::doc::{CharFormat, Document, Paragraph, Run};

    fn paras(runs: &[(&str, bool)]) -> Document {
        let mut d = Document::default();
        let mut p = Paragraph::default();
        for (s, bold) in runs {
            p.runs.push(Run {
                text: (*s).into(),
                size_pt: None,
                font: None,
                fmt: CharFormat { bold: *bold, ..Default::default() },
            });
        }
        d.push_para(p);
        d
    }

    /// **選んだ字の書式を返す。** ここが1つ手前を見ていたせいで、太字の語を
    /// 選んで太字のボタンを押しても外れなかった(2026-08-17 発注者
    /// 「書式設定が戻せない」)。
    #[test]
    fn with_a_selection_the_selected_texts_format_is_used() {
        // 「ここは」は普通、「大事」は太字(どちらも 9 バイトと 6 バイト)
        let d = paras(&[("ここは", false), ("大事", true), ("なところ。", false)]);
        assert!(d.char_format_at(9..15).bold, "選んだ字が太字なのに拾えていない");
        assert!(!d.char_format_at(0..9).bold, "普通の字を太字と言った");
    }

    /// カーソルが1点のときは今までどおり**直前の字**を見る
    /// (打つとその書式が続く、という慣習)。
    #[test]
    fn a_caret_with_no_selection_looks_at_the_char_before() {
        let d = paras(&[("ここは", false), ("大事", true), ("なところ。", false)]);
        assert!(!d.char_format_at(9..9).bold, "境目の手前は普通の字のはず");
        assert!(d.char_format_at(15..15).bold, "太字の直後は太字を継ぐはず");
    }
}

#[cfg(test)]
mod heading_tests {
    use super::*;

    fn font() -> Vec<u8> {
        super::test_font()
    }

    /// **見出しは見出しに見える**(2026-08-15)。
    ///
    /// 前は `ParaStyle::Heading` を組版が一度も見ておらず、docx の見出しが
    /// 本文と同じ大きさ・太さで組まれていた(実機で報告書.docx を開いて
    /// 気づいた)。読み書きは前から正しかったので、直したのは見えだけ。
    #[test]
    fn headings_are_laid_out_larger_and_bolder_than_the_body() {
        let data = font();
        let m = Metrics::new(&data).unwrap();
        let frame = Frame { measure_mm: 120.0, line_height_mm: 6.0, y0_mm: 20.0};
        let mk = |style: ParaStyle| {
            let mut d = Document::plain("");
            d.blocks = vec![Block::Para(Paragraph {
                runs: vec![Run { text: "見出し".into(), size_pt: None, font: None,
                                 fmt: Default::default() }],
                style,
                ..Default::default()
            })];
            d
        };
        let body = layout(&mk(ParaStyle::Body), &m, &frame);
        let h1 = layout(&mk(ParaStyle::Heading(1)), &m, &frame);
        let h2 = layout(&mk(ParaStyle::Heading(2)), &m, &frame);

        let size = |s: &Sheet| s.lines[0].cells[0].size_pt;
        assert!(size(&h1) > size(&body), "H1 が本文より大きくない");
        assert!(size(&h2) > size(&body), "H2 が本文より大きくない");
        assert!(size(&h1) > size(&h2), "H1 が H2 より大きくない");
        assert!(h1.lines[0].cells[0].fmt.bold, "見出しが太字でない");
        assert!(!body.lines[0].cells[0].fmt.bold, "本文まで太字になった");
    }

    /// **run が自分で大きさを言っていればそちらが勝つ**(docx の作法)。
    /// 04_月次報告.docx は見出しの run に `w:sz` を持っており、Word でも
    /// その大きさで出る
    #[test]
    fn a_runs_size_beats_the_heading() {
        let data = font();
        let m = Metrics::new(&data).unwrap();
        let frame = Frame { measure_mm: 120.0, line_height_mm: 6.0, y0_mm: 20.0};
        let mut d = Document::plain("");
        d.blocks = vec![Block::Para(Paragraph {
            runs: vec![Run { text: "見出し".into(), size_pt: Some(9.0), font: None,
                             fmt: Default::default() }],
            style: ParaStyle::Heading(1),
            ..Default::default()
        })];
        let s = layout(&d, &m, &frame);
        assert_eq!(s.lines[0].cells[0].size_pt, 9.0, "run の指定が負けた");
        // 大きさは run が勝つが、太字は見出しの見え方として掛かる
        assert!(s.lines[0].cells[0].fmt.bold, "見出しの太字が効いていない");
    }

    /// 行の高さも見出しに追従する。**しないと次の行と重なる**
    #[test]
    fn a_heading_line_follows_in_height_too() {
        let frame = Frame { measure_mm: 120.0, line_height_mm: 6.0, y0_mm: 20.0};
        let p = |style: ParaStyle| Paragraph { style, ..Default::default() };
        assert!(lh_of(&p(ParaStyle::Heading(1)), &frame, 10.5, None, 0.0) > lh_of(&p(ParaStyle::Body), &frame, 10.5, None, 0.0),
                "H1 の行が本文と同じ高さ(重なる)");
        assert_eq!(lh_of(&p(ParaStyle::Body), &frame, 10.5, None, 0.0), 6.0, "本文の高さが変わった");
    }
/// **塊の種類ごとに、正しい要素で出るか。**
///
/// 2026-08-25 まで、コード以外の塊も全部 `<pre><code>` に落ちていました。
/// 例も傍注も註記も、Web ではコードに見えていたということです。
/// 横の区切り線は印の字がそのまま出ていました。
#[test]
fn blocks_render_as_one_element_per_kind() {
    let stroke = "\u{27}\u{27}\u{27}";      // 横の区切り線の印
    let sample = format!(
        "= 題\n\nNOTE: 註記。\n\nWARNING: 警告。\n\n\
         [source,python]\n----\nprint(1)\n----\n\n\
         ....\n字のまま\n....\n\n====\n例。\n====\n\n\
         ****\n傍注。\n****\n\n{stroke}\n");
    let d = crate::adoc::parse(&sample).expect("読めない");
    let h = crate::html_write::body(&d);
    // **開きのタグそのもので見ます。** `class="example"` だけ見ると、
    // `<pre><code class="example">` でも通ってしまいます
    for (what, mark) in [
        ("註記", "<aside class=\"admonition note\""),
        ("警告", "<aside class=\"admonition warning\""),
        ("コード", "<code class=\"language-python\">"),
        ("字のまま", "字のまま"),
        ("例", "<div class=\"example\""),
        ("傍注", "<aside class=\"sidebar\""),
        ("横の区切り線", "<hr"),
    ] {
        assert!(h.contains(mark), "{what} が {mark} で出ていません:\n{h}");
    }
    // **`pre` はコードと字のままの2つだけ。** 例も傍注も文章です
    assert_eq!(h.matches("<pre").count(), 2, "pre が多すぎます:\n{h}");
    assert_eq!(h.matches("<code").count(), 1, "コード以外まで code になっています:\n{h}");
    // 印の字が本文に漏れていないこと
    assert!(!h.contains("****"), "傍注の印が本文に出ています:\n{h}");
    assert!(!h.contains("===="), "例の印が本文に出ています:\n{h}");
}

/// **CSS を外しても見た目が残るか**(2026-08-25 発注者
/// 「CSS がなくてもフレットやフラッターのように全部指定するように」)。
///
/// 本文だけを他所へ貼っても、註記が註記に見える必要があります。
#[test]
fn blocks_carry_their_own_look() {
    let d = crate::adoc::parse("= 題\n\nWARNING: 危ない。\n\n----\nprint(1)\n----\n")
        .expect("読めない");
    let h = crate::html_write::body(&d);
    assert!(h.contains("border-left:4px solid"), "註記に線がありません:\n{h}");
    assert!(h.contains("monospace"), "コードが等幅になっていません:\n{h}");
}

/// **そのまま通すブロックは逃がさない。** 生の HTML を書くための塊なので、
/// 逃がすと `<details>` のような Web の仕掛けが使えません。
#[test]
fn passthrough_blocks_are_not_escaped() {
    let d = crate::adoc::parse(
        "= 題\n\n++++\n<details><summary>開く</summary>中身</details>\n++++\n")
        .expect("読めない");
    let h = crate::html_write::body(&d);
    assert!(h.contains("<details>"), "生の HTML が逃がされています:\n{h}");
}

/// **多段のリストが、入れ子で出るか。**
///
/// 2026-08-25 まで、`**` で深くした段が Web では平らに並んでいました。
/// 模型は `indent` で段を持っているのに、書き出しが捨てていました。
#[test]
fn nested_lists_render_nested() {
    let d = crate::adoc::parse("= 題\n\n* 1段目\n** 2段目\n*** 3段目\n* また1段目\n")
        .expect("読めない");
    let h = crate::html_write::body(&d);
    assert_eq!(h.matches("<ul").count(), 3, "段の数だけ ul が要ります:\n{h}");
    assert_eq!(h.matches("</ul>").count(), 3, "開いた分だけ閉じていません:\n{h}");
    // **深い段は親の項目の中**。`</li>` の前に `<ul` が来ます
    let i = h.find("1段目").expect("1段目が無い");
    let behind = &h[i..];
    let j = behind.find("<ul").expect("入れ子の ul が無い");
    let k = behind.find("</li>").expect("項目の閉じが無い");
    assert!(j < k, "深い段が親の項目の外に出ています:\n{h}");
}

/// 番号付きも同じように入れ子になるか。
#[test]
fn nested_ordered_lists_render_nested() {
    let d = crate::adoc::parse("= 題\n\n. 番号1\n.. 番号2\n").expect("読めない");
    let h = crate::html_write::body(&d);
    assert_eq!(h.matches("<ol").count(), 2, "段の数だけ ol が要ります:\n{h}");
    assert_eq!(h.matches("</ol>").count(), 2, "開いた分だけ閉じていません:\n{h}");
}

/// **作業のリスト**(`* [ ]` / `* [x]`)がチェックボックスで出るか。
///
/// 前は本文の段落になり、印の `* [ ]` がそのままページに出ていました。
#[test]
fn task_lists_render_as_checkboxes() {
    let d = crate::adoc::parse("= 題\n\n* [ ] まだの作業\n* [x] 済んだ作業\n")
        .expect("読めない");
    let h = crate::html_write::body(&d);
    assert!(h.contains("<input type=\"checkbox\" disabled"), "空の箱がありません:\n{h}");
    assert!(h.contains("<input type=\"checkbox\" checked disabled"), "済みの箱がありません:\n{h}");
    assert!(h.contains("まだの作業"), "本文が消えています:\n{h}");
    assert!(!h.contains("[ ]"), "印の字がページに出ています:\n{h}");
    assert!(!h.contains("[x]"), "印の字がページに出ています:\n{h}");
    // **点は出しません。** 箱と点が二重になります
    assert!(h.contains("list-style:none"), "点を消していません:\n{h}");
}

/// **事務の様式の番号**(1 →(1)→ ア →(ア))。
///
/// 役所の文書はこの順です。Word の日本語の既定も同じで、
/// 2026-08-25 まで3段目が `1)` でした。
#[test]
fn numbers_follow_the_template_order() {
    let mut p = crate::Paragraph { list: crate::ListKind::Number, ..Default::default() };
    p.indent = 0;
    assert_eq!(p.marker(0).as_deref(), Some("1. "));
    p.indent = 1;
    assert_eq!(p.marker(0).as_deref(), Some("(1) "));
    p.indent = 2;
    assert_eq!(p.marker(0).as_deref(), Some("ア "), "3段目はカタカナ");
    assert_eq!(p.marker(2).as_deref(), Some("ウ "));
    p.indent = 3;
    assert_eq!(p.marker(0).as_deref(), Some("(ア) "), "4段目は括弧つきのカタカナ");
    // 五十音を使い切っても番号が消えないこと
    p.indent = 2;
    assert_eq!(p.marker(45).as_deref(), Some("ア1 "), "45 を超えたら数を足す");
}

/// **番号の付け方の指定**(`[loweralpha]` `[start=5]`)。
///
/// 前は読み捨てられ、しかも*指定の行でリストが切れず*、
/// 指定の違うリストが1つに繋がっていました。
#[test]
fn the_numbering_style_spec_takes_effect() {
    let d = crate::adoc::parse(
        "= 題\n\n[loweralpha]\n. あ\n. い\n\n[upperroman]\n. 一\n\n[start=5]\n. 五\n")
        .expect("読めない");
    let h = crate::html_write::body(&d);
    assert!(h.contains("<ol type=\"a\">"), "小文字の英字になっていません:\n{h}");
    assert!(h.contains("<ol type=\"I\">"), "大文字のローマ数字になっていません:\n{h}");
    assert!(h.contains("start=\"5\""), "始めの数が効いていません:\n{h}");
    // **指定ごとに別のリスト**。3つに切れているはず
    assert_eq!(h.matches("<ol").count(), 3, "指定の行でリストが切れていません:\n{h}");
}

/// HTML の番号も、紙と同じ段の並びにするか。
#[test]
fn nested_numbering_renders_in_the_same_order_as_paper() {
    let d = crate::adoc::parse("= 題\n\n. 1段\n.. 2段\n... 3段\n").expect("読めない");
    let h = crate::html_write::body(&d);
    assert!(h.contains("list-style-type:katakana"), "3段目がカタカナになっていません:\n{h}");
}

/// **問答形式**(`[qanda]`)。手続きの案内は問いと答えで書きます。
///
/// 2026-08-25 まで、指定は読み捨てられて普通の用語の一覧になっていました。
#[test]
fn qanda_renders_as_question_and_answer() {
    let d = crate::adoc::parse(
        "= 題\n\n[qanda]\n申請はいつまでですか:: 3月31日までです。\n\
         手数料はいくらですか:: 300円です。\n")
        .expect("読めない");
    let h = crate::html_write::body(&d);
    assert!(h.contains("<ol class=\"qanda\">"), "問答の一覧になっていません:\n{h}");
    assert!(!h.contains("<dl>"), "用語の一覧のまま出ています:\n{h}");
    assert!(h.contains("申請はいつまでですか"), "問いが消えています:\n{h}");
    assert!(h.contains("3月31日までです。"), "答えが消えています:\n{h}");
    // **問いは太く。** CSS を外しても問いと答えが見分けられること
    assert!(h.contains("font-weight:600"), "問いが太くありません:\n{h}");
}

/// **空行で切れた2つの一覧が、1つに繋がらないか。**
///
/// 印が無かったころは、書き戻しで空行が消えて別々の一覧が呑まれ、
/// HTML でも1つの `dl` になっていました。
#[test]
fn lists_separated_by_a_blank_line_are_distinct々becomes() {
    let from = "= 題\n\n[qanda]\n問い:: 答え\n\n用語:: 普通の説明\n";
    let d = crate::adoc::parse(from).expect("読めない");
    // **書き戻しで空行が残ること**(ここが本体)
    assert_eq!(crate::adoc::write(&d), from, "書き戻しで空行が消えています");
    let h = crate::html_write::body(&d);
    assert!(h.contains("<ol class=\"qanda\">"), "問答が出ていません:\n{h}");
    assert!(h.contains("<dl>"), "後ろの用語の一覧が出ていません:\n{h}");
    // 内輪の印が字に漏れていないこと
    assert!(!h.contains("説明のリストの始め"), "内輪の印がページに出ています:\n{h}");
}

/// **紙の上の塊と註記**(2026-08-25)。
///
/// 手引きは「コードブロックは等幅」「註記は種類が分かる」と書いてあるのに、
/// 紙の側は 3つとも外れていました。
///
/// * `[source,python]` と `----` が本文としてそのまま印刷される
/// * `NOTE: ` の印が読むときに外れるので、紙では普通の段落に見える
/// * コードが本文と同じ書体で組まれる
#[test]
fn blocks_and_admonitions_are_distinguishable_on_paper_too() {
    let d = crate::adoc::parse(
        "= 題\n\nNOTE: 気をつけて。\n\n[source,python]\n----\nprint(1)\n----\n\n普通の段落。\n")
        .expect("読めない");
    let (fam, _) = crate::tests::test_family().expect("フォントが無い");
    let data = crate::font::load(fam).expect("読めない");
    let m = crate::Metrics::new(&data).expect("読めない");
    let sheet = crate::layout(
        &d, &m, &crate::Frame { measure_mm: 160.0, line_height_mm: 6.0, y0_mm: 20.0});
    let line: Vec<String> = sheet.lines.iter()
        .map(|l| l.cells.iter().map(|c| c.ch).collect::<String>())
        .filter(|t| !t.trim().is_empty())
        .collect();
    let all = line.join("\n");
    // **印の行は紙に出しません**
    assert!(!all.contains("----"), "塊の印が印刷されています:\n{all}");
    assert!(!all.contains("[source"), "塊の指定が印刷されています:\n{all}");
    // **註記は種類が分かること**
    assert!(all.contains("メモ"), "註記の見出しがありません:\n{all}");
    // **等幅の書体が入っているのに探していない、を捕まえます。**
    // 「機械に無いから」で素通りすると、探す所を壊しても気づけません
    let is_set = ["Noto Sans Mono CJK JP", "Noto Sans Mono", "DejaVu Sans Mono",
                      "Liberation Mono", "IPAGothic", "MS Gothic", "BIZ UDGothic",
                      "Osaka-Mono", "Courier New"]
        .iter()
        .any(|n| crate::font::for_document(Some(n)).is_ok_and(|(_, genuine)| genuine));
    assert_eq!(is_set, crate::font::monospace().is_some(),
               "等幅の書体が入っているのに monospace() が見つけていません");
    // **コードは等幅**(この機械に等幅の書体があるときだけ見ます)
    if crate::font::monospace().is_some() {
        let code_line = sheet.lines.iter()
            .find(|l| l.cells.iter().map(|c| c.ch).collect::<String>().contains("print"))
            .expect("コードの行がありません");
        assert!(code_line.cells[0].font.is_some(), "コードが本文と同じ書体です");
    }
}

/// **作業のリストが紙でもチェックボックスで出るか**(2026-08-25)。
///
/// HTML だけ直して紙を見ていなかったので、`* [ ]` の印がそのまま
/// 印刷されていました。記入欄と同じ ☐ / ☑ で出します。
#[test]
fn task_lists_render_as_boxes_on_paper_too() {
    let d = crate::adoc::parse("= 題\n\n* [ ] やること\n* [x] 済んだこと\n")
        .expect("読めない");
    let (fam, _) = crate::tests::test_family().expect("フォントが無い");
    let data = crate::font::load(fam).expect("読めない");
    let m = crate::Metrics::new(&data).expect("読めない");
    let sheet = crate::layout(
        &d, &m, &crate::Frame { measure_mm: 160.0, line_height_mm: 6.0, y0_mm: 20.0});
    let all: String = sheet.lines.iter()
        .map(|l| l.cells.iter().map(|c| c.ch).collect::<String>())
        .collect::<Vec<_>>().join("\n");
    assert!(all.contains("☐ やること"), "空の箱が出ていません:\n{all}");
    assert!(all.contains("☑ 済んだこと"), "済みの箱が出ていません:\n{all}");
    assert!(!all.contains("[ ]"), "印の字が印刷されています:\n{all}");
    assert!(!all.contains("[x]"), "印の字が印刷されています:\n{all}");
    // **書き戻しは元のまま。** 紙の見た目のために字を変えていないこと
    assert_eq!(crate::adoc::write(&d), "= 題\n\n* [ ] やること\n* [x] 済んだこと\n");

    // **段も効くこと。** `**` なら1段下がって組まれます
    let d2 = crate::adoc::parse("= 題\n\n* [ ] 親\n** [ ] 子\n").expect("読めない");
    let s2 = crate::layout(
        &d2, &m, &crate::Frame { measure_mm: 160.0, line_height_mm: 6.0, y0_mm: 20.0});
    let search_for = |text: &str| -> f32 {
        s2.lines.iter()
            .find(|l| l.cells.iter().map(|c| c.ch).collect::<String>().contains(text))
            .map(|l| l.cells[0].x_mm)
            .unwrap_or_else(|| panic!("{text} の行がありません"))
    };
    assert!(search_for("子") > search_for("親"), "2段目が下がっていません");

    // **`-` の書き方**(Markdown)も作業のリストです
    let d3 = crate::adoc::parse("= 題\n\n- [ ] 別の書き方\n").expect("読めない");
    let h = crate::html_write::body(&d3);
    assert!(h.contains("type=\"checkbox\""), "- の書き方が箱になっていません:\n{h}");
    assert!(!h.contains("- [ ]"), "印の字が残っています:\n{h}");
}

/// **多段の作業のリスト**(2026-08-25)。
///
/// 読み手が1段目しか拾っておらず、`** [ ]` は普通の箇条書きになって
/// `[ ]` が字として残っていました。
#[test]
fn nested_task_lists_also_render_as_boxes() {
    let from = "= 題\n\n* [ ] 親\n** [x] 子\n";
    let d = crate::adoc::parse(from).expect("読めない");
    assert_eq!(crate::adoc::write(&d), from, "書き戻しで字が変わっています");
    let h = crate::html_write::body(&d);
    assert_eq!(h.matches("type=\"checkbox\"").count(), 2, "箱が2つ要ります:\n{h}");
    assert_eq!(h.matches("<ul").count(), 2, "入れ子になっていません:\n{h}");
    assert!(!h.contains("[ ]") && !h.contains("[x]"), "印の字が残っています:\n{h}");
}

}

/// **段落とセルの背景色が紙面に落ちる**(2026-08-27 発注者「セルの塗りが
/// どうして文書にないのですか」)。
///
/// 模型は前から持っていて、画面も塗っていました。**組む所で落としていた**
/// ので、紙と PDF に出ていません。註記の帯も見出しの背景も印刷で消えます。
#[cfg(test)]
mod document_colour_tests {
    /// **文書の既定の字の色は、どのスタイルも色を言わない run に届きます**
    /// (docx の `w:docDefaults`。ECMA-376 17.3.2.6)。表のセルの中も同じです
    #[test]
    fn the_document_default_colour_reaches_runs_without_one() {
        let mut d = crate::Document::plain("本文");
        d.color = Some("595959".into());
        let mut cell = crate::Cellbox::default();
        cell.paragraphs = crate::Document::plain("セル").paragraphs().cloned().collect();
        d.blocks.push(crate::Block::Table(crate::Table {
            rows: vec![vec![cell]],
            ..Default::default()
        }));
        let c = crate::theme::compose(&d, &crate::theme::default_theme());
        let p0 = c.paragraphs().next().expect("段落");
        assert_eq!(p0.runs[0].fmt.color.as_deref(), Some("595959"), "本文に既定の色が届かない");
        let t = c.tables().next().expect("表");
        assert_eq!(t.rows[0][0].paragraphs[0].runs[0].fmt.color.as_deref(), Some("595959"),
                   "セルの中に既定の色が届かない");
    }

    /// run が自分で色を言っていれば、そちらが勝ちます
    #[test]
    fn a_run_that_names_its_colour_keeps_it() {
        let mut d = crate::Document::plain("本文");
        d.color = Some("595959".into());
        if let Some(crate::Block::Para(p)) = d.blocks.first_mut() {
            p.runs[0].fmt.color = Some("C7433F".into());
        }
        let c = crate::theme::compose(&d, &crate::theme::default_theme());
        let p0 = c.paragraphs().next().expect("段落");
        assert_eq!(p0.runs[0].fmt.color.as_deref(), Some("C7433F"), "run の色が既定に負けた");
    }
}

mod shade_tests {
    #[test]
    fn a_paragraph_shade_reaches_the_page() {
        let mut d = crate::adoc::parse("NOTE: 註記です。\n").expect("読めない");
        let t = crate::theme::default_theme();
        d = crate::theme::compose(&d, &t);
        let m = crate::Metrics::new(&[]).ok();
        let _ = m;
        let f = crate::font::default_family("ja").expect("書体");
        let bytes = crate::font::load(f).expect("読めない");
        let m = crate::Metrics::new(&bytes).expect("測れない");
        let s = crate::layout(
            &d,
            &m,
            &crate::Frame { measure_mm: 170.0, line_height_mm: crate::LINE_MM, y0_mm: 24.0},
        );
        assert!(!s.fills.is_empty(), "註記の帯が紙面に落ちていない");
        assert_eq!(s.fills[0].1, "FFF6E0", "既定のテンプレートの色でない");
    }

    /// **セルの塗り**も同じ道です
    #[test]
    fn a_cell_shade_reaches_the_page() {
        let mut d = crate::Document::default();
        let mut cell = crate::Cellbox::default();
        let mut p = crate::Document::plain("見出し").paragraphs().next().cloned().expect("段落");
        p.shade = Some("4472C4".into());
        cell.paragraphs = vec![p];
        d.blocks.push(crate::Block::Table(crate::Table {
            rows: vec![vec![cell]],
            ..Default::default()
        }));
        let f = crate::font::default_family("ja").expect("書体");
        let bytes = crate::font::load(f).expect("読めない");
        let m = crate::Metrics::new(&bytes).expect("測れない");
        let s = crate::layout(
            &d,
            &m,
            &crate::Frame { measure_mm: 170.0, line_height_mm: crate::LINE_MM, y0_mm: 24.0},
        );
        assert!(
            s.fills.iter().any(|(_, c)| c == "4472C4"),
            "セルの塗りが紙面に落ちていない: {:?}",
            s.fills
        );
    }

    /// **セルの中の揃えと、行の高さの下限。**
    ///
    /// 内閣府の調査票の表は、見出しのセルが中央揃え・チェックのセルが縦の
    /// 中央揃え・行が `w:trHeight` で高さを言っています。組む所がどれも
    /// 見ていなかったので、字が左上に寄り、行も低いままでした
    /// (2026-09-01 発注者「調査項目、内容は中央揃え」)。
    #[test]
    fn a_table_cell_follows_its_alignment_and_row_height() {
        use crate::doc::{Align, Block, Cellbox, Document, Paragraph, Run, Table};
        use crate::{layout, Frame, Metrics};
        let grid_step = |t: &str, aligned: Align, v: book::VAlign| Cellbox {
            paragraphs: vec![Paragraph {
                align: aligned,
                runs: vec![Run { text: t.into(), size_pt: None, font: None,
                                 fmt: Default::default() }],
                ..Default::default()
            }],
            valign: v,
            ..Default::default()
        };
        let mut t = Table {
            rows: vec![vec![
                grid_step("左", Align::Left, book::VAlign::Top),
                grid_step("中", Align::Center, book::VAlign::Middle),
            ]],
            col_mm: vec![60.0, 60.0],
            ..Default::default()
        };
        let draw = |t: &Table| {
            let mut d = Document::default();
            d.blocks = vec![Block::Table(t.clone())];
            let f = crate::font::default_family("ja").expect("書体");
            let bytes = crate::font::load(f).expect("読めない");
            let m = Metrics::new(&bytes).expect("測れない");
            layout(&d, &m, &Frame { measure_mm: 130.0, line_height_mm: 6.0, y0_mm: 20.0})
        };
        let x_of = |t: &Table, glyph: char| {
            draw(t).lines.iter().flat_map(|l| l.cells.clone())
                .find(|c| c.ch == glyph).map(|c| c.x_mm).expect("字が無い")
        };
        // **同じセルを左揃えにしたときより右に来る**のが中央揃えです
        let right_cell = x_of(&t, '中');
        let mut left_cell = t.clone();
        left_cell.rows[0][1].paragraphs[0].align = Align::Left;
        let left_x = x_of(&left_cell, '中');
        assert!(right_cell > left_x + 20.0,
            "中央揃えが効いていない: 左 {left_x} / 中央 {right_cell}");
        let s = draw(&t);
        // 行の高さを言えば、その分だけ縦の中央が下がる
        let y0 = s.lines.iter().find(|l| l.cells.iter().any(|c| c.ch == '中'))
            .map(|l| l.y_mm).expect("行が無い");
        t.row_mm = vec![40.0];
        let s2 = draw(&t);
        let y1 = s2.lines.iter().find(|l| l.cells.iter().any(|c| c.ch == '中'))
            .map(|l| l.y_mm).expect("行が無い");
        assert!(y1 > y0 + 10.0, "行の高さか縦の揃えが効いていない: {y0} {y1}");
    }

}

#[cfg(test)]
mod leading_pictures_tests {
    use crate::{layout, Frame, Metrics};

    /// **頭の絵は前の行の字に食い込みません。** 行間 1.5 の段落に 10mm の
    /// 絵(数式)を置くと、前の段落が行間 1.0 のとき、絵の上端が前の
    /// ベースラインより 3mm 上に出ていました(2026-09-02、writer の画面)
    #[test]
    fn a_head_image_does_not_climb_into_the_previous_line() {
        let Ok((fam, _)) = crate::tests::test_family() else { return };
        let na = fam.name.clone();
        let Ok(data) = crate::font::load(fam) else { return };
        let m = Metrics::new(&data).unwrap();
        for ls in [1.0f32, 1.15, 1.5, 2.0] {
            let mut d = crate::Document::default();
            let mut t1 = crate::Paragraph::default();
            t1.line_spacing = 1.0;
            t1.runs.push(crate::Run { text: "一行目の字です。".into(), size_pt: None, font: None, fmt: Default::default() });
            d.push_para(t1);
            let mut p = crate::Paragraph::default();
            p.line_spacing = ls;
            p.images_new.push(crate::InlineImage { shape: None,
                bytes: std::sync::Arc::new(vec![1]), w_mm: 20.0, h_mm: 10.0, tex: Some("x".into()), src: None, off: 0,
                fill: None,
                parts: Vec::new(), valign: Default::default(),
            });
            d.push_para(p);
            let frame = Frame { measure_mm: 150.0, line_height_mm: 6.4, y0_mm: 24.0};
            let s = layout(&d, &m, &frame);
            let space_above = s.lines[0].y_mm;
            let (_, r, _) = &s.images[0];
            // **ベースラインより下、では足りません。** 前の行の字の足が
            // そこまで伸びています。書体の足の深さを空けます
            // (2026-09-02。`1 - line_ascent_em` が 0 になっていて、絵の上端が
            // ちょうどベースラインに乗り、画面で字に重なっていました)
            let foot = crate::font::line_foot_em(Some(&na))
                .map(|e| e * d.base_pt() * 25.4 / 72.0)
                .expect("足の深さが引けない");
            assert!(foot > 0.1, "足の深さが 0 に近い: {foot}");
            assert!(r[1] >= space_above + foot - 0.01,
                "行間 {ls}: 絵の上端 {:.2} が前の行の字の足({:.2})に食い込む",
                r[1], space_above + foot);
            assert!(r[1] - space_above < 4.0, "行間 {ls}: 絵の上が空きすぎ({:.2})", r[1] - space_above);
            // A picture alone in its paragraph is a line box of the picture's
            // height: the line's y is BASE_UP_MM below the picture's top, as for
            // any line box (Word's PDF of sample/事業のご報告.docx: the text after
            // a chart starts at the picture's bottom, 2026-09-20)
            assert!((r[1] + crate::BASE_UP_MM - s.lines[1].y_mm).abs() < 0.01, "行間 {ls}: 絵の上端が行の箱の上に無い");
        }
    }
}

#[cfg(test)]
mod mid_image_tests {
    use crate::{layout, Frame, Metrics};

    fn pic(off: usize, w: f32, h: f32) -> crate::InlineImage {
        crate::InlineImage { shape: None, bytes: std::sync::Arc::new(vec![1]), w_mm: w, h_mm: h,
            tex: None, src: None, off, fill: None, parts: Vec::new(), valign: Default::default() }
    }

    fn para(text: &str, imgs: Vec<crate::InlineImage>) -> crate::Paragraph {
        let mut p = crate::Paragraph::default();
        p.runs.push(crate::Run { text: text.into(), size_pt: None, font: None, fmt: Default::default() });
        p.images_new = imgs;
        p
    }

    /// **A picture in the middle of a paragraph stands in the line** at its
    /// place in the text, with its bottom on the baseline, and the line grows
    /// to it (ECMA-376 20.4.2.8; Word). It used to be drawn below the paragraph.
    #[test]
    fn a_picture_in_the_text_stands_in_the_line() {
        let Ok((fam, _)) = crate::tests::test_family() else { return };
        let Ok(data) = crate::font::load(fam) else { return };
        let m = Metrics::new(&data).unwrap();
        let frame = Frame { measure_mm: 150.0, line_height_mm: 6.4, y0_mm: 24.0 };
        let mut d = crate::Document::default();
        // "あいう" is 9 bytes: the picture stands between う and え
        d.push_para(para("あいうえお", vec![pic(9, 12.0, 15.0)]));
        d.push_para(para("次の段落", vec![]));
        let s = layout(&d, &m, &frame);
        assert_eq!(s.images.len(), 1);
        let (_, r, _) = &s.images[0];
        let l0 = &s.lines[0];
        let u = &l0.cells[2];
        // right after う, before え, and the next letter moved right by its width
        assert!((r[0] - (u.x_mm + u.w_mm - 12.0)).abs() < 0.01, "x {} cell {} {}", r[0], u.x_mm, u.w_mm);
        let e = &l0.cells[3];
        assert!((e.x_mm - (r[0] + 12.0)).abs() < 0.01, "え at {} picture ends {}", e.x_mm, r[0] + 12.0);
        // bottom on the baseline
        assert!((r[1] + r[3] - (l0.y_mm + l0.dip_mm)).abs() < 0.01, "bottom {} baseline {}", r[1] + r[3], l0.y_mm + l0.dip_mm);
        // the next paragraph is not below a picture put under the paragraph
        let gap = s.lines[1].y_mm - l0.y_mm;
        assert!(gap < 15.0, "next line {gap}mm below: the picture was put under the paragraph");
    }

    /// The width counts when the line breaks: the picture pushes the letters
    /// after it to the next line
    #[test]
    fn a_picture_in_the_text_takes_room_in_the_line() {
        let Ok((fam, _)) = crate::tests::test_family() else { return };
        let Ok(data) = crate::font::load(fam) else { return };
        let m = Metrics::new(&data).unwrap();
        let frame = Frame { measure_mm: 50.0, line_height_mm: 6.4, y0_mm: 24.0 };
        let mut d = crate::Document::default();
        d.push_para(para("あいうえおかきくけこ", vec![pic(15, 30.0, 8.0)]));
        let s = layout(&d, &m, &frame);
        let ys: std::collections::BTreeSet<i64> = s.lines.iter().map(|l| (l.y_mm * 10.0) as i64).collect();
        assert!(ys.len() >= 2, "the picture takes no room: {} lines", ys.len());
        let (_, r, _) = &s.images[0];
        assert!(r[0] + r[2] <= 50.0 + 0.5, "picture ends at {}", r[0] + r[2]);
    }

    /// Inside a table cell it stands in the line as well
    #[test]
    fn a_picture_in_the_text_of_a_cell_stands_in_the_line() {
        let Ok((fam, _)) = crate::tests::test_family() else { return };
        let Ok(data) = crate::font::load(fam) else { return };
        let m = Metrics::new(&data).unwrap();
        let frame = Frame { measure_mm: 150.0, line_height_mm: 6.4, y0_mm: 24.0 };
        let mut d = crate::Document::default();
        let mut t = crate::Table::default();
        let mut c = crate::Cellbox::default();
        c.paragraphs.push(para("あいうえお", vec![pic(9, 10.0, 12.0)]));
        t.rows = vec![vec![c]];
        t.col_mm = vec![80.0];
        t.row_mm = vec![0.0];
        d.blocks.push(crate::Block::Table(t));
        let s = layout(&d, &m, &frame);
        assert_eq!(s.images.len(), 1);
        let (_, r, _) = &s.images[0];
        let l = s.lines.iter().find(|l| l.cells.len() == 5).expect("line");
        assert!((r[0] - (l.cells[2].x_mm + l.cells[2].w_mm - 10.0)).abs() < 0.01);
        assert!((r[1] + r[3] - (l.y_mm + l.dip_mm)).abs() < 0.01, "bottom {} baseline {}", r[1] + r[3], l.y_mm + l.dip_mm);
        assert!((l.cells[3].x_mm - (r[0] + 10.0)).abs() < 0.01);
    }

    fn font() -> Option<Vec<u8>> {
        let (fam, _) = crate::tests::test_family().ok()?;
        crate::font::load(fam).ok().map(|d| d.to_vec())
    }

    /// **`style:vertical-pos` of a picture anchored as a character**
    /// (LibreOffice 25.2's PDF): `middle` and `bottom` relative to the
    /// baseline centre the picture on it or hang it below, relative to the
    /// line `top` puts the picture's top at the top of the line, and
    /// `from-top` puts the top at an offset from the baseline.
    #[test]
    fn a_picture_in_the_line_follows_its_vertical_position() {
        let Some(data) = font() else { return };
        let m = Metrics::new(&data).unwrap();
        let frame = Frame { measure_mm: 150.0, line_height_mm: 6.4, y0_mm: 24.0 };
        use crate::ImgVAlign as V;
        let top_of = |v: V| {
            let mut im = pic(9, 10.0, 8.0);
            im.valign = v;
            let mut d = crate::Document::default();
            d.push_para(para("あいうえお", vec![im]));
            d.push_para(para("次", vec![]));
            let s = layout(&d, &m, &frame);
            let l0 = &s.lines[0];
            (s.images[0].1[1], l0.y_mm + l0.dip_mm)
        };
        let (t, base) = top_of(V::Baseline);
        assert!((t - (base - 8.0)).abs() < 0.01);
        let (t, base) = top_of(V::BaselineMiddle);
        assert!((t - (base - 4.0)).abs() < 0.01, "{t} {base}");
        let (t, base) = top_of(V::BaselineBottom);
        assert!((t - base).abs() < 0.01);
        let (t, base) = top_of(V::FromBaseline(-3.0));
        assert!((t - (base - 3.0)).abs() < 0.01);
        // aligned to the line: the top of the picture is the top of the text
        let (t, base) = top_of(V::LineTop);
        assert!(t < base && t > base - 8.0, "line top {t} baseline {base}");
        // a picture that hangs below the baseline lengthens the line
        let gap = |v: V| {
            let mut im = pic(9, 10.0, 12.0);
            im.valign = v;
            let mut d = crate::Document::default();
            d.push_para(para("あいうえお", vec![im]));
            d.push_para(para("次", vec![]));
            let s = layout(&d, &m, &frame);
            s.lines[1].y_mm - s.lines[0].y_mm
        };
        assert!(gap(V::BaselineBottom) > gap(V::Baseline) + 3.0);
    }

    /// A picture right after a line break stands at the start of the next
    /// line, and the text after it follows it (it used to be drawn below the
    /// paragraph)
    #[test]
    fn a_picture_after_a_line_break_starts_the_next_line() {
        let Some(data) = font() else { return };
        let m = Metrics::new(&data).unwrap();
        let frame = Frame { measure_mm: 150.0, line_height_mm: 6.4, y0_mm: 24.0 };
        let mut d = crate::Document::default();
        // "あい\n" is 7 bytes
        d.push_para(para("あい\nうえお", vec![pic(7, 12.0, 10.0)]));
        d.push_para(para("次", vec![]));
        let s = layout(&d, &m, &frame);
        assert_eq!(s.images.len(), 1);
        let (_, r, _) = &s.images[0];
        let l1 = s.lines.iter().find(|l| l.cells.iter().any(|c| c.ch == 'う')).expect("line of う");
        let u = l1.cells.iter().find(|c| c.ch == 'う').unwrap();
        assert!((r[0] - l1.x0_mm).abs() < 0.01, "picture at {} line starts {}", r[0], l1.x0_mm);
        assert!((u.x_mm - (r[0] + 12.0)).abs() < 0.01, "う at {} picture ends {}", u.x_mm, r[0] + 12.0);
        assert!((r[1] + r[3] - (l1.y_mm + l1.dip_mm)).abs() < 0.01);
    }

    /// A paragraph with a dropped capital keeps its pictures in the lines
    #[test]
    fn a_picture_in_a_paragraph_with_a_drop_cap_stands_in_the_line() {
        let Some(data) = font() else { return };
        let m = Metrics::new(&data).unwrap();
        let frame = Frame { measure_mm: 150.0, line_height_mm: 6.4, y0_mm: 24.0 };
        let mut d = crate::Document::default();
        let mut p = para("あいうえおかきくけこ", vec![pic(12, 10.0, 8.0)]);
        p.dropcap = true;
        d.push_para(p);
        d.push_para(para("次", vec![]));
        let s = layout(&d, &m, &frame);
        assert_eq!(s.images.len(), 1);
        let (_, r, _) = &s.images[0];
        let l = s.lines.iter().find(|l| l.cells.iter().any(|c| c.ch == 'え')).expect("line");
        let e = l.cells.iter().find(|c| c.ch == 'え').unwrap();
        // right after え (the capital あ takes its own line)
        let u = l.cells.iter().find(|c| c.ch == 'う').unwrap();
        assert!((r[0] - (u.x_mm + u.w_mm)).abs() < 0.01 || (r[0] - (e.x_mm - 10.0)).abs() < 0.01 || r[0] > u.x_mm, "x {} う {} え {}", r[0], u.x_mm, e.x_mm);
        assert!((r[1] + r[3] - (l.y_mm + l.dip_mm)).abs() < 0.01);
    }
}

#[cfg(test)]
mod block_kind_tests {
    use crate::{adoc, html_write, theme};

    /// コードブロックの言語は `<code class="language-…">` に付く。覚え書きのブロックは Web に出ない
    #[test]
    fn code_language_and_hidden_comments_in_html() {
        let d = adoc::parse("[source,python]\n----\nprint(1)\n----\n\n////\n見えない\n////\n\n----\nplain\n----\n").unwrap();
        let h = html_write::body(&d);
        assert!(h.contains("<code class=\"language-python\">print(1)"), "言語が付いていない:\n{h}");
        assert!(!h.contains("見えない"), "覚え書きが Web に出た:\n{h}");
        assert!(h.contains("<code>plain"), "言語の無い塊に class が付いた:\n{h}");
    }

    /// 塊の背景は、合成 → 組版 で紙の塗り(`fills`)になる。覚え書きは行にならない
    #[test]
    fn block_shading_reaches_the_sheet_and_comments_do_not() {
        use crate::{layout, Frame, Metrics};
        let Ok((fam, _)) = crate::tests::test_family() else { return };
        let Ok(data) = crate::font::load(fam) else { return };
        let m = Metrics::new(&data).unwrap();
        let d = adoc::parse("前の段落。\n\n[source,python]\n----\nprint(1)\n----\n\n////\n見えない\n////\n\n後の段落。\n").unwrap();
        let d = theme::compose(&d, &theme::default_theme());
        let code = d.paragraphs().find(|p| p.style_id.as_deref() == Some("コードブロック")).unwrap();
        assert_eq!(code.shade.as_deref(), Some("F4F6F8"), "合成で背景が付かない");
        let s = layout(&d, &m, &Frame { measure_mm: 150.0, line_height_mm: 6.4, y0_mm: 24.0});
        assert!(s.fills.iter().any(|(_, c)| c == "F4F6F8"), "塗りが紙面に無い: {:?}", s.fills);
        let shown: Vec<String> = s.lines.iter().map(|l| l.cells.iter().map(|c| c.ch).collect()).collect();
        assert!(!shown.iter().any(|t| t.contains("見えない")), "覚え書きが行になった: {shown:?}");
        assert_eq!(shown.iter().filter(|t| !t.is_empty()).count(), 3, "行の数: {shown:?}");
    }

    /// ブロックの題は title の div、字下げの段落は pre(HTML)
    #[test]
    fn block_titles_and_literal_paragraphs_in_html() {
        let d = adoc::parse(".題です\n----\nx\n----\n\n  字下げ\n").unwrap();
        let h = html_write::body(&d);
        assert!(h.contains("<div class=\"title\"") && h.contains(">題です</div>"), "題が div になっていない:\n{h}");
        assert!(!h.contains(".題です"), "題の `.` が出ている:\n{h}");
        assert!(h.contains("<pre") && h.contains("  字下げ</pre>"), "字下げが pre でない:\n{h}");
    }

    /// 既定のテンプレートは塊の種類ごとのスタイルを持つ(読み手が付ける名前と同じ)
    #[test]
    fn the_default_template_styles_every_block_kind() {
        let th = theme::default_theme();
        for n in ["コードブロック", "字のまま出すブロック", "例のブロック", "サイドバー", "詩のブロック", "註記のブロック", "警告のブロック", "そのまま通すブロック"] {
            assert!(th.style(n).is_some(), "{n} のスタイルが既定に無い");
        }
        assert!(th.style("コードブロック").unwrap().shade.is_some(), "コードブロックに背景が無い");
    }
}

/// The space between two paragraphs (ECMA-376 17.3.1.33 `w:spacing`,
/// 17.15.1.44 `w:doNotUseHTMLParagraphAutoSpacing`).
mod space_between_tests {
    use super::*;

    /// Lay out two paragraphs (18pt after, 6pt before) and return the
    /// distance between their baselines
    fn gap_between(no_html: bool) -> f32 {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let box_h = |text: &str| Paragraph {
            runs: vec![Run { text: text.into(), size_pt: Some(10.0), font: None, fmt: Default::default() }],
            ..Default::default()
        };
        let mut upper = box_h("うえ");
        upper.space_after_pt = 18.0;
        let mut low_y = box_h("した");
        low_y.space_before_pt = 6.0;
        let d = Document {
            no_html_auto_space: no_html,
            blocks: vec![Block::Para(upper), Block::Para(low_y)],
            ..Default::default()
        };
        let s = layout(&d, &m, &Frame { measure_mm: 100.0, line_height_mm: 6.0, y0_mm: 20.0 });
        assert_eq!(s.lines.len(), 2, "2 行にならない");
        s.lines[1].y_mm - s.lines[0].y_mm
    }

    #[test]
    fn the_larger_of_the_two_spaces_is_the_space_between() {
        // HTML spacing (no such setting): 18pt and 6pt overlap into 18pt
        let html = gap_between(false);
        // The old Word spacing (`w:doNotUseHTMLParagraphAutoSpacing`): 24pt
        let as_before = gap_between(true);
        let sa = as_before - html;
        assert!((sa - 6.0 * 25.4 / 72.0).abs() < 0.01,
            "重ねる側と足す側の差が「前の空き」6pt にならない: {sa}mm");
    }
}

/// **A fill goes where its cell goes when the sheet is folded into pages.**
///
/// The screen stacks the pages with the paper's full height and a gap
/// (`fold_print`), shows two side by side (`fold_pages`), and a document in
/// columns is folded into them (`fold_columns`). Each moved the lines, the
/// rules and the cell boxes, and none moved `sheet.fills`. The business plan
/// e22e6b47 showed the black and grey rows of its financial tables behind
/// the text of "Market analysis", pages before the tables (2026-09-23).
#[cfg(test)]
mod fold_fill_tests {
    use crate::*;

    fn sheet_with_a_shaded_cell(top: f32) -> Sheet {
        let mut s = Sheet::default();
        s.cell_boxes.push(CellBox { table: 0, row: 0, col: 0, x_mm: 10.0, top_mm: top, w_mm: 50.0, h_mm: 8.0, pad_below_mm: 0.0, pad_above_mm: 0.0 });
        s.fills.push(([10.0, top, 50.0, 8.0], "D1D1D1".into()));
        s
    }

    fn follows(s: &Sheet) {
        let (b, (at, _)) = (&s.cell_boxes[0], &s.fills[0]);
        assert!(
            (at[1] - b.top_mm).abs() < 0.01 && (at[0] - b.x_mm).abs() < 0.01,
            "塗り ({}, {}) がセル ({}, {}) から離れた",
            at[0], at[1], b.x_mm, b.top_mm
        );
    }

    fn two_pages() -> (Vec<f32>, Vec<f32>) {
        // 2 pages in the flow: the second one starts at 250mm, and the
        // shaded cell sits on it
        (vec![0.0, 230.0], vec![f32::NEG_INFINITY, 250.0])
    }

    #[test]
    fn a_fill_follows_its_cell_when_the_pages_are_stacked() {
        let pg = PageSetup::default();
        let (offsets, starts) = two_pages();
        let mut s = sheet_with_a_shaded_cell(260.0);
        fold_print(&mut s, &[pg, pg], &offsets, &starts, 8.0);
        follows(&s);
    }

    #[test]
    fn a_fill_follows_its_cell_when_two_pages_stand_side_by_side() {
        let pg = PageSetup::default();
        let (offsets, starts) = two_pages();
        let mut s = sheet_with_a_shaded_cell(260.0);
        fold_pages(&mut s, &pg, &offsets, &starts, 2, 8.0);
        follows(&s);
    }

    #[test]
    fn a_fill_follows_its_cell_into_the_second_column() {
        let mut pg = PageSetup::default();
        pg.columns = 2;
        // Enough lines to run past the first column, so the cell lands in
        // the second one and moves to the right
        let mut s = sheet_with_a_shaded_cell(330.0);
        for k in 0..80 {
            let y = 24.0 + k as f32 * 5.0;
            s.lines.push(Line {
                cells: vec![Cell { kern_mm: 0.0, ch: 'a', x_mm: 0.0, w_mm: 2.0, size_pt: 10.5, off: 0, fmt: Default::default(), font: None }].into(),
                y_mm: y, from_body: true, x0_mm: 0.0, para0: 0, keep_next: false, keep_lines: false, widow: false, byte0: 0,
                cell: None, dip_mm: 0.0, foot_mm: None, before_mm: 0.0, head: 0,
            });
        }
        crate::fold_columns(&mut s, &pg, 24.0);
        assert!(s.cell_boxes[0].x_mm > 20.0, "セルが 2 段目へ移っていない(試験の前提が崩れた): {:?}", s.cell_boxes[0]);
        follows(&s);
    }
}

/// **The unit of a column width follows the face the file names**, counted
/// in the platform's pixels ([`book::ColBasis`]). MS P Gothic is not on this
/// machine (only inside Office), and Hiragino's digits would make every table
/// 10% wider (2026-09-09); the table in `font.rs` holds the faces Office
/// ships. The Mac counts points, Windows 96 dpi pixels.
#[cfg(test)]
mod digit_width_tests {
    #[test]
    fn the_column_unit_follows_the_font_the_file_names() {
        for (na, pt, mac, win) in [
            ("ＭＳ Ｐゴシック", 11.0, 6.0, 7.0),
            ("ＭＳ ゴシック", 11.0, 6.0, 7.0),
            ("ＭＳ 明朝", 11.0, 6.0, 7.0),
            ("MS PGothic", 11.0, 6.0, 7.0),
            ("ＭＳ 明朝", 10.5, 5.0, 7.0),
            ("游ゴシック", 11.0, 6.0, 8.0),
            ("Yu Gothic", 11.0, 6.0, 8.0),
            ("メイリオ", 11.0, 7.0, 9.0),
            ("Calibri", 11.0, 6.0, 7.0),
        ] {
            let em = crate::font::digit_em_named(na).expect("引けない");
            let m = book::ColBasis::new(book::Platform::Mac, em * pt).mdw;
            let w = book::ColBasis::new(book::Platform::Windows, em * pt).mdw;
            assert_eq!((m, w), (mac, win), "{na} {pt}pt は Mac {mac}pt・Windows {win}px のはず");
        }
    }
}

/// **Editing around a bookmark** (the marks follow the text; ECMA-376 17.13.6).
///
/// The rules, as the tests say them: text typed strictly inside a bookmark
/// stays inside; text typed at the place where it starts or ends stays outside;
/// text deleted shortens it; deleting all of its text removes it, both marks,
/// wherever they are.
#[cfg(test)]
mod bookmark_edit_tests {
    use super::*;
    use crate::bookmark::*;

    /// "ab[cd]ef" and "gh" as two paragraphs, the bookmark `bm` over "cd"
    fn doc() -> Document {
        let mut d = Document::plain("abcdef\ngh");
        assert!(d.add_bookmark_range("bm", 2, 4));
        d
    }

    fn text(d: &Document, name: &str) -> Option<String> {
        d.bookmark_text(name)
    }

    #[test]
    fn text_typed_inside_stays_inside() {
        let mut d = doc();
        d.splice_text(3, 3, "XY");
        assert_eq!(d.body_text(), "abcXYdef\ngh");
        assert_eq!(text(&d, "bm").as_deref(), Some("cXYd"));
    }

    #[test]
    fn text_typed_at_the_edges_stays_outside() {
        let mut d = doc();
        d.splice_text(2, 2, "X");
        assert_eq!(d.body_text(), "abXcdef\ngh");
        assert_eq!(text(&d, "bm").as_deref(), Some("cd"), "typed at the start");
        d.splice_text(5, 5, "Y");
        assert_eq!(d.body_text(), "abXcdYef\ngh");
        assert_eq!(text(&d, "bm").as_deref(), Some("cd"), "typed at the end");
    }

    #[test]
    fn deleting_a_part_shortens_it_and_deleting_all_removes_it() {
        let mut d = doc();
        d.splice_text(3, 4, "");
        assert_eq!(text(&d, "bm").as_deref(), Some("c"));
        d.splice_text(2, 3, "");
        assert_eq!(d.body_text(), "abef\ngh");
        assert!(!d.has_bookmark("bm"), "the bookmark is left though its text is gone");
        // Neither mark is left in the paragraph
        assert!(d.paragraphs().all(|p| p.bookmarks.is_empty()));
    }

    #[test]
    fn deleting_a_wider_part_removes_it_too() {
        let mut d = doc();
        d.splice_text(1, 5, "Z");
        assert_eq!(d.body_text(), "aZf\ngh");
        assert!(!d.has_bookmark("bm"));
    }

    #[test]
    fn a_collapsed_bookmark_keeps_its_place_and_the_text_goes_after_it() {
        let mut d = Document::plain("abcd");
        assert!(d.add_bookmark_range("here", 2, 2));
        d.splice_text(2, 2, "XY");
        assert_eq!(d.bookmark_range("here"), Some(2..2));
        // A collapsed bookmark at the edge of a deleted part has lost nothing
        d.splice_text(0, 2, "");
        assert_eq!(d.bookmark_range("here"), Some(0..0));
        // Deleting the part around it removes it
        let mut d = Document::plain("abcd");
        assert!(d.add_bookmark_range("here", 2, 2));
        d.splice_text(1, 3, "");
        assert!(!d.has_bookmark("here"));
    }

    #[test]
    fn a_bookmark_over_paragraphs_follows_a_split_and_a_join() {
        let mut d = Document::plain("one\ntwo\nthree");
        // From "wo" to "th"
        assert!(d.add_bookmark_range("span", 5, 10));
        assert_eq!(text(&d, "span").as_deref(), Some("wo\nth"));
        // A paragraph break typed inside it stays inside
        d.splice_text(6, 6, "\n");
        assert_eq!(d.body_text(), "one\ntw\no\nthree");
        assert_eq!(text(&d, "span").as_deref(), Some("w\no\nth"));
        // Taking the break away again joins the paragraphs and the range is as it was
        d.splice_text(6, 7, "");
        assert_eq!(d.body_text(), "one\ntwo\nthree");
        assert_eq!(text(&d, "span").as_deref(), Some("wo\nth"));
        // Joining the paragraphs where the bookmark starts and where it ends
        d.splice_text(7, 8, "");
        assert_eq!(d.body_text(), "one\ntwothree");
        assert_eq!(text(&d, "span").as_deref(), Some("woth"));
        // Deleting all of its text removes it
        d.splice_text(5, 9, "");
        assert_eq!(d.body_text(), "one\ntree");
        assert!(!d.has_bookmark("span"), "all its text is gone");
    }

    #[test]
    fn deleting_whole_paragraphs_removes_the_bookmark_inside_them() {
        let mut d = Document::plain("one\ntwo\nthree");
        assert!(d.add_bookmark_range("mid", 4, 7));
        d.splice_text(3, 7, "");
        assert_eq!(d.body_text(), "one\nthree");
        assert!(!d.has_bookmark("mid"));
        assert!(d.paragraphs().all(|p| p.bookmarks.is_empty()));
    }

    #[test]
    fn marks_between_paragraphs_and_in_cells_follow_the_text() {
        // A mark before a paragraph (the heading anchor) moves with the paragraph's head
        let mut d = Document::plain("head\nbody");
        if let Block::Para(p) = &mut d.blocks[0] {
            p.bookmarks.push(BookmarkMark { start: true, id: "0".into(), name: "h".into(), off: 0,
                place: MarkPlace::Before, col_first: None, col_last: None, displaced: None, kind: crate::RangeKind::Bookmark });
        }
        if let Block::Para(p) = &mut d.blocks[1] {
            p.bookmarks.push(BookmarkMark { start: false, id: "0".into(), name: String::new(), off: 0,
                place: MarkPlace::Before, col_first: None, col_last: None, displaced: None, kind: crate::RangeKind::Bookmark });
        }
        assert_eq!(text(&d, "h").as_deref(), Some("head\n"));
        // Text typed at the head of the first paragraph goes inside: the mark is
        // before the paragraph, outside its text
        d.splice_text(0, 0, "X");
        assert_eq!(text(&d, "h").as_deref(), Some("head\n"), "the text typed at the start is outside");
        let p = d.paragraphs().next().unwrap();
        assert_eq!(p.bookmarks[0].off, 1);
        // Typing at the head of the second paragraph keeps the end before the paragraph's text
        d.splice_text(6, 6, "Y");
        assert_eq!(d.body_text(), "Xhead\nYbody");
        assert_eq!(text(&d, "h").as_deref(), Some("head\n"));
    }

    #[test]
    fn a_cell_keeps_its_marks_when_its_text_is_set() {
        let mut ps = vec![
            Paragraph { runs: vec![Run { text: "abcdef".into(), size_pt: None, font: None, fmt: Default::default() }], ..Default::default() },
            Paragraph { runs: vec![Run { text: "gh".into(), size_pt: None, font: None, fmt: Default::default() }], ..Default::default() },
        ];
        // "cd" of the first, to the start of the second
        let [s, e] = BookmarkMark::pair("c", 0);
        ps[0].bookmarks = vec![BookmarkMark { off: 2, ..s }];
        ps[1].bookmarks = vec![BookmarkMark { off: 1, ..e }];
        set_paras_text(&mut ps, "abcXdef\ngh");
        let r = |ps: &[Paragraph]| -> String {
            let t = paras_text(ps);
            let st = ps[0].bookmarks[0].off;
            let en = ps[0].text_len() + 1 + ps[1].bookmarks[0].off;
            t[st..en].to_string()
        };
        assert_eq!(r(&ps), "cXdef\ng", "the text typed inside the range is inside");
        // Deleting the paragraph break and the text up to the "g": what is left
        // of the range is the "g"
        set_paras_text(&mut ps, "abgh");
        assert_eq!(ps.len(), 1);
        assert_eq!((ps[0].bookmarks[0].off, ps[0].bookmarks[1].off), (2, 3));
        // Deleting the whole range removes the bookmark, wherever its two ends were
        set_paras_text(&mut ps, "ah");
        assert!(ps[0].bookmarks.is_empty());
    }

    #[test]
    fn table_marks_follow_the_rows_and_columns() {
        let mk = |at| TableMark { at, mark: BookmarkMark { start: true, id: "1".into(), name: "n".into(), off: 0,
            place: MarkPlace::In, col_first: None, col_last: None, displaced: None, kind: crate::RangeKind::Bookmark } };
        let mut t = Table::default();
        t.marks = vec![mk(TableAt::Row(1)), mk(TableAt::Cell(1, 2)), mk(TableAt::Cell(0, 0)), mk(TableAt::Row(3))];
        t.marks_row_inserted(1);
        let ats: Vec<TableAt> = t.marks.iter().map(|m| m.at).collect();
        assert_eq!(ats, vec![TableAt::Row(2), TableAt::Cell(2, 2), TableAt::Cell(0, 0), TableAt::Row(4)]);
        t.marks_row_removed(2);
        let ats: Vec<TableAt> = t.marks.iter().map(|m| m.at).collect();
        // The mark inside the removed row is gone; the ones between rows stay between the rows that are left
        assert_eq!(ats, vec![TableAt::Row(2), TableAt::Cell(0, 0), TableAt::Row(3)]);
        t.marks_col_inserted(0);
        assert_eq!(t.marks[1].at, TableAt::Cell(0, 1));
        t.marks_col_removed(0);
        assert_eq!(t.marks[1].at, TableAt::Cell(0, 0));
    }

    #[test]
    fn a_bookmark_is_added_over_a_range_and_removed_by_name() {
        let mut d = Document::plain("one\ntwo");
        assert!(d.add_bookmark_range("a", 1, 6));
        assert!(!d.add_bookmark_range("a", 0, 1), "the name is taken");
        assert_eq!(d.bookmark_names(), vec!["a".to_string()]);
        assert_eq!(text(&d, "a").as_deref(), Some("ne\ntw"));
        assert!(d.remove_bookmark("a"));
        assert!(!d.remove_bookmark("a"));
        assert!(d.paragraphs().all(|p| p.bookmarks.is_empty()));
    }

    /// ECMA-376 17.3.1.16 lists the characters of the standard setting for
    /// Japanese by code point. The lists in the engine have to be the same
    /// characters, no more and no less.
    #[test]
    fn the_standard_kinsoku_lists_are_ecma_376s() {
        let start: [u32; 51] = [
            0x21, 0x25, 0x29, 0x2C, 0x2E, 0x3A, 0x3B, 0x3F, 0x5D, 0x7D, 0xA2, 0xB0, 0x2019, 0x201D,
            0x2030, 0x2032, 0x2033, 0x2103, 0x3001, 0x3002, 0x3005, 0x3009, 0x300B, 0x300D, 0x300F,
            0x3011, 0x3015, 0x309B, 0x309C, 0x309D, 0x309E, 0x30FB, 0x30FD, 0x30FE, 0xFF01, 0xFF05,
            0xFF09, 0xFF0C, 0xFF0E, 0xFF1A, 0xFF1B, 0xFF1F, 0xFF3D, 0xFF5D, 0xFF61, 0xFF63, 0xFF64,
            0xFF65, 0xFF9E, 0xFF9F, 0xFFE0,
        ];
        let got: Vec<u32> = KINSOKU_NO_START.chars().map(|c| c as u32).collect();
        assert_eq!(got, start);
        let end: [u32; 22] = [
            0x24, 0x28, 0x5B, 0x5C, 0x7B, 0xA3, 0xA5, 0x2018, 0x201C, 0x3008, 0x300A, 0x300C, 0x300E,
            0x3010, 0x3014, 0xFF04, 0xFF08, 0xFF3B, 0xFF5B, 0xFF62, 0xFFE1, 0xFFE5,
        ];
        let got: Vec<u32> = KINSOKU_NO_END.chars().map(|c| c as u32).collect();
        assert_eq!(got, end);
        // the strict setting adds the small kana, ヵ, ヶ, ー and the half width ones
        let strict: std::collections::BTreeSet<u32> = KINSOKU_NO_START_STRICT.chars().map(|c| c as u32).collect();
        let standard: std::collections::BTreeSet<u32> = start.iter().copied().collect();
        assert!(standard.is_subset(&strict));
        let added: Vec<u32> = strict.difference(&standard).copied().collect();
        assert_eq!(added.len(), 33);
        for c in "ぁぃぅぇぉっゃゅょゎァィゥェォッャュョヮヵヶーｧｨｩｪｫｬｭｮｯｰ".chars() {
            assert!(strict.contains(&(c as u32)), "{c}");
        }
    }

    #[test]
    fn small_kana_and_the_long_vowel_mark_may_begin_a_line_by_default() {
        let std = KinsokuRules::default();
        for c in "ぁぃっゃょァィッャュョヵヶー…〜".chars() {
            assert!(!std.bars_start(c), "{c}");
        }
        for c in "、。々）」』】〕！？・゛゜ゝゞヽヾ".chars() {
            assert!(std.bars_start(c), "{c}");
        }
        for c in "（「『【〔〈《([{$".chars() {
            assert!(std.bars_end(c), "{c}");
        }
        let strict = KinsokuRules { strict: true, ..Default::default() };
        for c in "ぁぃっゃょァィッャュョヵヶー".chars() {
            assert!(strict.bars_start(c), "{c}");
        }
        // custom lists replace the default ones
        let own = KinsokuRules { no_start: Some("あ".into()), no_end: Some("い".into()), ..Default::default() };
        assert!(own.bars_start('あ') && !own.bars_start('、'));
        assert!(own.bars_end('い') && !own.bars_end('「'));
    }

    /// **ODF text takes LibreOffice's Japanese lists** (`ja_JP.xml` of the
    /// LibreOffice source, master, read 2026-11-03), verbatim: the lists equal
    /// ECMA-376's strict ones except for ¢ and £ in place of ￠ and ￡
    #[test]
    fn the_odf_kinsoku_lists_are_libreoffices() {
        let odf = KinsokuRules::odf();
        assert_eq!(
            odf.no_start.as_deref(),
            Some("!%),.:;?]}¢°’”‰′″℃、。々〉》」』】〕ぁぃぅぇぉっゃゅょゎ゛゜ゝゞァィゥェォッャュョヮヵヶ・ーヽヾ！％），．：；？］｝｡｣､･ｧｨｩｪｫｬｭｮｯｰﾞﾟ¢")
        );
        assert_eq!(odf.no_end.as_deref(), Some("$([¥{£‘“〈《「『【〔＄（［｛｢£￥"));
        // only 、。，． hang past the end of a line
        for c in "、。，．".chars() {
            assert!(odf.hangs(c), "{c}");
        }
        for c in "」）ー！？".chars() {
            assert!(odf.bars_start(c) && !odf.hangs(c), "{c}");
        }
        // 〜 … ‥ are not in the list, UAX #14 keeps them from beginning a line
        assert!(!odf.bars_start('〜') && odf.uax14_joins(None, '川', '〜'));
        assert!(odf.uax14_joins(None, '川', '…') && odf.uax14_joins(None, '川', '‥'));
        // an opening quotation mark or a prefix sign is not left at the end
        assert!(odf.uax14_joins(None, '‘', '川') && odf.uax14_joins(None, '€', '川'));
        // the ordinary break between two ideographs stays
        assert!(!odf.uax14_joins(None, '川', '山'));
        // the docx setting has no UAX #14
        assert!(!KinsokuRules::default().uax14_joins(None, '川', '〜'));
        // a hyphen between digits may end a line, after a letter it may not
        // (LibreOffice's rule i#83229); a number sign after a space stays with it
        assert!(!odf.uax14_joins(Some('4'), '-', '5') && !odf.uax14_joins(Some('4'), '-', '-'));
        assert!(odf.uax14_joins(Some('b'), '-', '5') && odf.uax14_joins(None, '-', '5'));
        assert!(odf.uax14_joins(Some('b'), ' ', '%') && odf.uax14_joins(Some('b'), ' ', '℃'));
        // a hyphen after a space begins a word and takes it along; after a letter it still may end a line
        assert!(odf.uax14_joins(Some(' '), '-', 'G') && !odf.uax14_joins(Some('b'), '-', 'G'));
        assert!(!odf.uax14_joins(Some('b'), ' ', 'a'));
    }

    /// With UAX #14 on, a character that may not begin a line takes the
    /// character before it to the next line, also when the list is off
    /// (`style:line-break="normal"`); the hanging 、 stays on the line
    #[test]
    fn odf_lines_break_by_the_lists_and_uax14() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let w = m.advance_for(None, 'あ', 10.0);
        let line_lens = |text: &str, kin: &KinsokuRules, kinsoku: bool, hang: bool| -> Vec<usize> {
            let mut p = Paragraph::default();
            p.runs.push(Run { text: text.into(), size_pt: Some(10.0), font: None, fmt: Default::default() });
            p.flags.kinsoku = Some(kinsoku);
            p.flags.overflow_punct = Some(hang);
            break_para(&p, &m, w * 4.0 + 0.1, None, false, &mut NoteCount::default(), 10.0, false, 0.0, false, kin)
                .iter().map(|l| l.len()).collect()
        };
        let odf = KinsokuRules::odf();
        // the fifth character begins the second line unless it may not
        assert_eq!(line_lens("あいうえお", &odf, true, true), vec![4, 1]);
        assert_eq!(line_lens("あいうえ…お", &odf, true, true), vec![3, 3], "… may not begin a line");
        assert_eq!(line_lens("あいうえ〜お", &odf, false, true), vec![3, 3], "UAX #14 holds with the list off");
        assert_eq!(line_lens("あいうえぁお", &odf, true, true), vec![3, 3], "small kana is in the list");
        assert_eq!(line_lens("あいうえ」お", &odf, true, true), vec![3, 3], "」 does not hang");
        assert_eq!(line_lens("あいうえ、お", &odf, true, true), vec![5, 1], "、 hangs");
        assert_eq!(line_lens("あいうえ、お", &odf, true, false), vec![3, 3], "simple wrap: 、 does not hang");
        assert_eq!(line_lens("あいう「えお", &odf, true, true), vec![3, 3], "「 is not left at the end");
        // docx lists are untouched: 〜 and … may begin a line there
        let docx = KinsokuRules::default();
        assert_eq!(line_lens("あいうえ…お", &docx, true, true), vec![4, 2]);
    }

    /// A word longer than a line ends each line where it is full, in docx and in ODF text, and
    /// so does a row of signs that ODF text does not break between
    #[test]
    fn a_word_longer_than_a_line_goes_on_to_the_next_lines() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let w = m.advance_for(None, 'a', 10.0);
        let lines = |text: &str, unit: f32, kin: &KinsokuRules| -> Vec<String> {
            let mut p = Paragraph::default();
            p.runs.push(Run { text: text.into(), size_pt: Some(10.0), font: None, fmt: Default::default() });
            break_para(&p, &m, unit * 4.0 + 0.1, None, false, &mut NoteCount::default(), 10.0, false, 0.0, false, kin)
                .iter().map(|l| l.iter().map(|c| c.ch).collect()).collect()
        };
        for kin in [KinsokuRules::default(), KinsokuRules::odf()] {
            assert_eq!(lines("aaaaaaaaaa", w, &kin), ["aaaa", "aaaa", "aa"]);
            assert_eq!(lines("a aaaaaaaaaa a", w, &kin), ["a ", "aaaa", "aaaa", "aa a"]);
            assert_eq!(lines("(aaaaaa", w, &kin).concat(), "(aaaaaa");
            assert!(lines("(aaaaaa", w, &kin)[0].len() > 1, "a bracket does not stand alone");
        }
        let o = m.advance_for(None, '○', 10.0);
        assert_eq!(lines("○○○○○○○○○○", o, &KinsokuRules::odf()), ["○○○○", "○○○○", "○○"]);
    }

    fn lines_of(p: &Paragraph, m: &Metrics, measure: f32, text_of: f32) -> Vec<String> {
        break_para(p, m, measure, None, false, &mut NoteCount::default(), 10.0, false, text_of, false, &KinsokuRules::odf())
            .iter().map(|l| l.iter().map(|c| c.ch).collect()).collect()
    }

    fn para_of(text: &str) -> Paragraph {
        let mut p = Paragraph::default();
        p.runs.push(Run { text: text.into(), size_pt: Some(10.0), font: None, fmt: Default::default() });
        p
    }

    /// Where a line of ODF text ends in a word with slashes, as LibreOffice 26.8.3.1 has it
    #[test]
    fn odf_lines_break_at_slashes_only_without_a_space() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let at = |text: &str, fits: &str| -> Vec<String> {
            let w: f32 = fits.chars().map(|c| m.advance_for(None, c, 10.0)).sum();
            lines_of(&para_of(text), &m, w + 0.1, 0.0)
        };
        // No space on the line: after the slash
        assert_eq!(at("文文文one/two", "文文文one/t")[0], "文文文one/");
        assert_eq!(at("文文（ab/cd/ef）", "文文（ab/cd/e")[0], "文文（ab/cd/");
        // A space on the line: the word goes on as a whole, with the ideograph before it
        assert_eq!(at("文 文文文one/two", "文 文文文one/t")[0], "文 文文");
        assert_eq!(at("aaaa bb/cc", "aaaa bb/c")[0], "aaaa ");
        assert_eq!(at("aaaa /usr/bin", "aaaa /usr/b")[0], "aaaa ");
        // Between ideographs before the slash, never between digits
        assert_eq!(at("山山山/天", "山山山/")[0], "山山山");
        assert_eq!(at("文文文1/2", "文文文1/")[0], "文文文");
    }

    /// The text after a tab may stand between the right indent and the margin when the tab stop
    /// does: the page numbers of a table of contents whose entries have a right indent
    #[test]
    fn a_tab_stop_right_of_the_right_indent_is_kept() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let mut p = para_of("ab\t12");
        p.right_twips = 567; // 10mm
        p.tab_stops = vec![crate::TabStop { twips: 3402, kind: crate::TabKind::Right, leader: None }]; // 60mm
        let line = break_para(&p, &m, 50.0, None, false, &mut NoteCount::default(), 10.0, false, 0.0, false, &KinsokuRules::default());
        assert_eq!(line.len(), 1);
        let end: f32 = line[0].iter().map(|c| c.w_mm).sum();
        assert!((end - 60.0).abs() < 0.1, "{end}");
        // The text of the entry itself still ends at the indent
        p.runs[0].text = "ab ".repeat(40) + "\t12";
        let lines = break_para(&p, &m, 50.0, None, false, &mut NoteCount::default(), 10.0, false, 0.0, false, &KinsokuRules::default());
        assert!(lines[..lines.len() - 1].iter().all(|l| l.iter().map(|c| c.w_mm).sum::<f32>() < 51.0));
    }

    /// The letter spacing of East Asian text does not count for the end of a line on the
    /// character grid of an odt
    #[test]
    fn letter_spacing_does_not_move_the_line_end_on_the_character_grid_of_an_odt() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let w = m.advance_for(None, 'あ', 10.0);
        let lens = |spacing: f32, text_of: f32| -> usize {
            let mut p = para_of(&"あ".repeat(30));
            p.runs[0].fmt.spacing_pt = spacing;
            lines_of(&p, &m, w * 10.0 + 0.1, text_of)[0].chars().count()
        };
        let doc = crate::Document { odf_source: true, ..Default::default() };
        let _rules = crate::font::line_rules(&doc);
        assert_eq!((lens(0.0, 0.001), lens(-1.0, 0.001), lens(2.0, 0.001)), (10, 10, 10));
        assert!(lens(-1.0, 0.0) > 10 && lens(2.0, 0.0) < 10, "without the grid it counts");
    }
}

#[cfg(test)]
mod field_model_tests {
    use crate::*;

    fn para(text: &str) -> Paragraph {
        Paragraph {
            runs: vec![Run { text: text.into(), size_pt: None, font: None, fmt: Default::default() }],
            ..Default::default()
        }
    }

    /// A paragraph "前[結果]後" with a field round the result
    fn with_field() -> Paragraph {
        let mut p = para("前結果後");
        p.add_field(" PAGE ", "前".len(), "前結果".len());
        p
    }

    #[test]
    fn an_instruction_is_taken_apart() {
        let f = FieldInstr::parse(r#" TOC \o "1-3" \h \z \u \t "見出し 1,1" "#);
        assert_eq!(f.name, "TOC");
        assert!(f.args.is_empty());
        assert_eq!(f.arg_of("o"), Some("1-3"));
        assert!(f.has("h") && f.has("z") && f.has("u"));
        assert_eq!(f.arg_of("t"), Some("見出し 1,1"));
        let d = FieldInstr::parse(r#"date \@ "yyyy年M月d日" \* MERGEFORMAT"#);
        assert_eq!(d.name, "DATE", "field type names are case-insensitive");
        assert_eq!(d.arg_of("@"), Some("yyyy年M月d日"));
        assert_eq!(d.arg_of("*"), Some("MERGEFORMAT"));
        let r = FieldInstr::parse(" PAGEREF _Toc123 \\h ");
        assert_eq!(r.args, vec!["_Toc123".to_string()]);
        // A quote inside quotes and a backslash
        let q = FieldInstr::parse(r#"INCLUDETEXT "E:\\ReadMe.txt" "a\"b""#);
        assert_eq!(q.args, vec![r"E:\ReadMe.txt".to_string(), "a\"b".to_string()]);
    }

    #[test]
    fn eq_distribute_is_taken_apart_and_put_together() {
        let i = "eq \\o\\ad(商号又は名称,　　　　　　 )";
        let e = EqDistribute::parse(i).unwrap();
        assert_eq!(e.text, "商号又は名称");
        assert_eq!(e.pad.chars().filter(|c| *c == '\u{3000}').count(), 6);
        assert_eq!(e.with_text("商号又は名称"), i);
        assert_eq!(e.with_text("名称"), "eq \\o\\ad(名称,　　　　　　 )");
        // An escaped comma stays in the text
        let e2 = EqDistribute::parse("EQ \\o\\ad(あ\\,い,　　)").unwrap();
        assert_eq!(e2.text, "あ,い");
        // A phonetic guide with a switch inside its argument is no plain text
        assert!(EqDistribute::parse("eq \\o\\ad(\\s\\up11(ふひょう),附票)").is_none());
        // Other EQ forms are not this one
        assert!(EqDistribute::parse("eq \\f(1,2)").is_none());
        assert!(EqDistribute::parse(" PAGE ").is_none());
    }

    #[test]
    fn field_marks_follow_the_text_typed_before_and_after() {
        let mut d = Document::plain("");
        d.blocks = vec![Block::Para(with_field())];
        d.splice_text(0, 0, "あ");
        let Block::Para(p) = &d.blocks[0] else { panic!() };
        let sp = p.field_spans();
        assert_eq!(sp.len(), 1);
        assert_eq!(p.text_between(sp[0].from, sp[0].to), "結果");
        let n = p.text_len();
        d.splice_text(n, n, "い");
        let Block::Para(p) = &d.blocks[0] else { panic!() };
        let sp = p.field_spans();
        assert_eq!(p.text_between(sp[0].from, sp[0].to), "結果");
    }

    #[test]
    fn text_typed_at_the_edge_of_the_result_stays_outside() {
        let mut d = Document::plain("");
        d.blocks = vec![Block::Para(with_field())];
        // Right after the result
        let at = "前結果".len();
        d.splice_text(at, at, "X");
        let Block::Para(p) = &d.blocks[0] else { panic!() };
        let sp = p.field_spans();
        assert_eq!(p.text_between(sp[0].from, sp[0].to), "結果");
        // Right before it
        let at = "前".len();
        d.splice_text(at, at, "Y");
        let Block::Para(p) = &d.blocks[0] else { panic!() };
        let sp = p.field_spans();
        assert_eq!(p.text_between(sp[0].from, sp[0].to), "結果");
    }

    #[test]
    fn deleting_the_whole_result_removes_the_field_and_part_of_it_shrinks_it() {
        let mut d = Document::plain("");
        d.blocks = vec![Block::Para(with_field())];
        let a = "前".len();
        d.splice_text(a, a + "結".len(), "");
        let Block::Para(p) = &d.blocks[0] else { panic!() };
        let sp = p.field_spans();
        assert_eq!(p.text_between(sp[0].from, sp[0].to), "果", "part of the result is gone, the field stays");
        let a = "前".len();
        d.splice_text(a, a + "果".len(), "");
        let Block::Para(p) = &d.blocks[0] else { panic!() };
        assert!(p.fields.is_empty(), "the whole result was deleted: {:?}", p.fields);
    }

    #[test]
    fn a_field_may_span_paragraphs_and_goes_when_all_of_it_is_deleted() {
        let mut p1 = para("目次");
        let mut p2 = para("項目\t3");
        let mut b = FieldMark::new(FieldPart::Begin, "t", 0);
        b.instr = " TOC \\o \"1-3\" ".into();
        p1.fields = vec![b, FieldMark::new(FieldPart::Separate, "t", 0)];
        p2.fields = vec![FieldMark::new(FieldPart::End, "t", p2.text_len())];
        let mut d = Document::plain("");
        d.blocks = vec![Block::Para(p1), Block::Para(p2), Block::Para(para("本文"))];
        // Typing in the middle of the first paragraph keeps both ends
        d.splice_text(3, 3, "X");
        assert_eq!(d.fields().len(), 0, "the field is not in one paragraph");
        let all: usize = d.paragraphs().map(|p| p.fields.len()).sum();
        assert_eq!(all, 3);
        // Deleting from the start of the first to the end of the second takes the field with it
        let end = d.body_text().find("\n本文").unwrap();
        d.splice_text(0, end, "");
        let all: usize = d.paragraphs().map(|p| p.fields.len()).sum();
        assert_eq!(all, 0);
    }

    #[test]
    fn a_result_that_is_worked_out_again_keeps_its_field() {
        let mut p = with_field();
        let id = p.fields[0].id.clone();
        assert!(p.set_field_result(&id, "12"));
        let sp = p.field_spans();
        assert_eq!(p.text_between(sp[0].from, sp[0].to), "12");
        assert_eq!(p.runs.iter().map(|r| r.text.as_str()).collect::<String>(), "前12後");
        // refresh_fields on a cross reference run keeps the marks too
        let mut q = para("p.");
        q.runs.push(Run {
            text: "3".into(), size_pt: None, font: None,
            fmt: CharFormat { field: Some(RefField { name: "a".into(), page: true }), ..Default::default() },
        });
        q.add_field(" PAGEREF a \\h ", 2, 3);
        let mut d = Document::plain("");
        d.blocks = vec![Block::Para(q)];
        assert_eq!(d.refresh_fields(|_, _| Some("11".into())), 1);
        let Block::Para(q) = &d.blocks[0] else { panic!() };
        let sp = q.field_spans();
        assert_eq!(sp.len(), 1, "the field survives its refresh");
        assert_eq!(q.text_between(sp[0].from, sp[0].to), "11");
    }

    #[test]
    fn a_filled_mail_merge_field_goes_and_the_others_stay() {
        let mut p = para("宛先：");
        p.runs.push(Run {
            text: "«氏名»".into(), size_pt: None, font: None,
            fmt: CharFormat { merge: Some("氏名".into()), ..Default::default() },
        });
        p.runs.push(Run { text: "様 ".into(), size_pt: None, font: None, fmt: Default::default() });
        p.runs.push(Run { text: "1".into(), size_pt: None, font: None, fmt: Default::default() });
        let a = "宛先：".len();
        let b = a + "«氏名»".len();
        p.add_field(" MERGEFIELD 氏名 ", a, b);
        let c = b + "様 ".len();
        p.add_field(" PAGE ", c, c + 1);
        let mut d = Document::plain("");
        d.blocks = vec![Block::Para(p)];
        let mut data = fill::Data::default();
        data.values.insert("氏名".into(), "山田太郎".into());
        let (out, _) = fill::fill(&d, &data);
        let Block::Para(p) = &out.blocks[0] else { panic!() };
        let sp = p.field_spans();
        assert_eq!(sp.len(), 1, "{:?}", p.fields);
        assert_eq!(sp[0].instr, " PAGE ");
        assert_eq!(p.text_between(sp[0].from, sp[0].to), "1");
    }
}

#[cfg(test)]
mod field_update_tests {
    use crate::*;

    /// Tuesday, January 3, 2006, 17:28:34: the moment of the examples of ECMA-376 17.16.4.1
    fn spec_time() -> FieldTime {
        FieldTime { year: 2006, month: 1, day: 3, hour: 17, minute: 28, second: 34, weekday: 2 }
    }

    #[test]
    fn the_pictures_of_the_standard_give_the_results_of_its_examples() {
        let t = spec_time();
        for (pic, want) in [
            ("M/d/yyyy", "1/3/2006"),
            ("dddd, MMMM dd, yyyy", "Tuesday, January 03, 2006"),
            ("MMMM d, yyyy", "January 3, 2006"),
            ("M/d/yy", "1/3/06"),
            ("yyyy-MM-dd", "2006-01-03"),
            ("d-MMM-yy", "3-Jan-06"),
            ("M.d.yyyy", "1.3.2006"),
            ("MMM. d, yy", "Jan. 3, 06"),
            ("d MMMM yyyy", "3 January 2006"),
            ("MMMM yy", "January 06"),
            ("MMM-yy", "Jan-06"),
            ("M/d/yyyy h:mm am/pm", "1/3/2006 5:28 PM"),
            ("M/d/yyyy h:mm:ss am/pm", "1/3/2006 5:28:34 PM"),
            ("h:mm am/pm", "5:28 PM"),
            ("h:mm:ss am/pm", "5:28:34 PM"),
            ("HH:mm", "17:28"),
            ("'Today is 'HH:mm:ss", "Today is 17:28:34"),
        ] {
            assert_eq!(date_picture(pic, &t), want, "picture {pic}");
        }
    }

    #[test]
    fn japanese_pictures_give_the_era_and_the_weekday() {
        let t = FieldTime { year: 2026, month: 10, day: 21, hour: 9, minute: 5, second: 0, weekday: 3 };
        assert_eq!(date_picture("ggge年M月d日", &t), "令和8年10月21日");
        assert_eq!(date_picture("gge年", &t), "令8年");
        assert_eq!(date_picture("ge.ee.dd", &t), "R8.08.21");
        assert_eq!(date_picture("yyyy年M月d日(aaa)", &t), "2026年10月21日(水)");
        // Word reads `aaaa` as `aaa` and a letter `a` (Word 16.0.20527, 2026-11-04)
        assert_eq!(date_picture("aaaa", &t), "水a");
        assert_eq!(date_picture("dddd", &t), "Wednesday");
        assert_eq!(date_picture("O月A日", &t), "十月二十一日");
        // 1989-01-07 is the last day of Showa; the next day is Heisei 1
        let s = FieldTime { year: 1989, month: 1, day: 7, ..t };
        let h = FieldTime { year: 1989, month: 1, day: 8, ..t };
        assert_eq!(date_picture("ggge", &s), "昭和64");
        assert_eq!(date_picture("ggge", &h), "平成1");
        // The first year of an era in front of 年 is 元, in every item of the year
        // (Word 16.0.20527, 2026-11-04; the rest is in tests/word_date_pictures.rs)
        assert_eq!(date_picture("ggge年M月d日", &h), "平成元年1月8日");
        assert_eq!(date_picture("gge年", &h), "平元年");
        assert_eq!(date_picture("E年", &h), "元年");
        assert_eq!(date_picture("E年", &s), "六十四年");
        assert_eq!(date_picture("EE", &s), "一九八九");
        assert_eq!(date_picture("H:mm", &t), "9:05");
    }

    #[test]
    fn a_clock_is_taken_apart() {
        // 2006-01-03 17:28:34 UTC
        let t = FieldTime::from_local_secs(1136309314);
        assert_eq!(t, spec_time());
    }

    fn field_para(prefix: &str, instr: &str, result: &str) -> Paragraph {
        let mut p = Paragraph {
            runs: vec![Run { text: format!("{prefix}{result}"), size_pt: None, font: None, fmt: Default::default() }],
            ..Default::default()
        };
        p.add_field(instr, prefix.len(), prefix.len() + result.len());
        p
    }

    #[test]
    fn date_and_time_fields_take_the_moment() {
        let mut d = Document::plain("");
        d.blocks = vec![
            Block::Para(field_para("日付：", r#" DATE \@ "yyyy'年'M'月'd'日'" \* MERGEFORMAT "#, "2000年1月1日")),
            Block::Para(field_para("", r#" TIME \@ "HH:mm" "#, "00:00")),
            Block::Para(field_para("", r#" DATE "#, "x")),
        ];
        let n = d.update_fields(&spec_time());
        assert_eq!(n, 3);
        let t: Vec<String> = d.paragraphs().map(|p| p.runs.iter().map(|r| r.text.as_str()).collect()).collect();
        assert_eq!(t, vec!["日付：2006年1月3日", "17:28", "2006/1/3"]);
        // Nothing changes the second time
        assert_eq!(d.update_fields(&spec_time()), 0);
    }

    /// The names of the weekday, the month and the half of the day follow
    /// the language of the run that holds the result (Word 16.0.20527,
    /// 2026-11-04; `tests/word_date_pictures.rs` holds all of its answers)
    #[test]
    fn date_names_follow_the_language_of_the_result() {
        let pic = r#" DATE \@ "MMM MMMM ddd dddd h am/pm" "#;
        let mut ja = field_para("", pic, "x");
        ja.runs[0].fmt.lang = Some("ja-JP".into());
        let mut en = field_para("", pic, "x");
        en.runs[0].fmt.lang = Some("en-GB".into());
        let plain = field_para("", pic, "x");
        let mut d = Document::plain("");
        d.blocks = vec![Block::Para(ja), Block::Para(en), Block::Para(plain)];
        d.update_fields(&spec_time());
        let t: Vec<String> = d.paragraphs().map(|p| p.runs.iter().map(|r| r.text.as_str()).collect()).collect();
        assert_eq!(t, vec![
            "1 1月 火 火曜日 5 午後",
            "Jan January Tue Tuesday 5 PM",
            "Jan January Tue Tuesday 5 PM",
        ]);
    }

    /// A `REF` shows the text of its bookmark in the case the `\*` switch
    /// names; a switch the model does not work out leaves the result as it is
    /// (Word 16.0.20527, 2026-11-04: `REF target \* Upper` gave
    /// `THE TARGET ON PAGE 2`)
    #[test]
    fn a_ref_field_shows_the_text_of_its_bookmark() {
        let mut target = Paragraph {
            runs: vec![Run { text: "the target on page 2".into(), size_pt: None, font: None, fmt: Default::default() }],
            ..Default::default()
        };
        target.add_bookmark("target");
        let mut d = Document::plain("");
        d.blocks = vec![
            Block::Para(field_para("a: ", " REF target \\h ", "STALE")),
            Block::Para(field_para("b: ", " REF target \\* Upper ", "STALE")),
            Block::Para(field_para("c: ", " REF target \\* FirstCap ", "STALE")),
            Block::Para(field_para("d: ", " REF target \\n ", "STALE")),
            Block::Para(field_para("e: ", " REF nowhere ", "STALE")),
            Block::Para(target),
        ];
        d.update_fields(&spec_time());
        let t: Vec<String> = d.paragraphs().map(|p| p.runs.iter().map(|r| r.text.as_str()).collect()).collect();
        assert_eq!(t[..5], [
            "a: the target on page 2",
            "b: THE TARGET ON PAGE 2",
            "c: The target on page 2",
            "d: STALE",
            "e: STALE",
        ]);
    }

    /// The print works `DATE`, `TIME`, `SEQ` and `REF` out again and leaves
    /// the document information as the file holds it (Word 16.0.20527,
    /// 2026-11-04: a `TITLE` of `STALE` was printed as it was)
    #[test]
    fn the_print_leaves_the_document_information() {
        let mut d = Document::plain("");
        d.props.title = "Real Title".into();
        d.props.creator = "Real Author".into();
        d.blocks = vec![
            Block::Para(field_para("", " TITLE ", "STALE")),
            Block::Para(field_para("", " AUTHOR ", "STALE")),
            Block::Para(field_para("", " SEQ F ", "99")),
            Block::Para(field_para("", r#" DATE \@ "yyyy" "#, "2000")),
        ];
        let mut f = d.clone();
        assert_eq!(f.update_fields(&spec_time()), 4);
        let t: Vec<String> = f.paragraphs().map(|p| p.runs.iter().map(|r| r.text.as_str()).collect()).collect();
        assert_eq!(t, vec!["Real Title", "Real Author", "1", "2006"]);
        assert_eq!(d.update_fields_for_print(&spec_time()), 2);
        let t: Vec<String> = d.paragraphs().map(|p| p.runs.iter().map(|r| r.text.as_str()).collect()).collect();
        assert_eq!(t, vec!["STALE", "STALE", "1", "2006"]);
    }

    #[test]
    fn a_locked_field_is_left_as_it_is() {
        let mut p = field_para("", " DATE ", "古い");
        p.fields[0].locked = true;
        let mut d = Document::plain("");
        d.blocks = vec![Block::Para(p)];
        assert_eq!(d.update_fields(&spec_time()), 0);
        assert_eq!(d.body_text(), "古い");
    }

    #[test]
    fn sequence_fields_count_by_identifier() {
        let mut d = Document::plain("");
        d.blocks = vec![
            Block::Para(field_para("図", r#" SEQ 図 \* ARABIC "#, "9")),
            Block::Para(field_para("表", r#" SEQ 表 "#, "9")),
            Block::Para(field_para("図", r#" SEQ 図 \* ARABIC "#, "9")),
            Block::Para(field_para("図", r#" SEQ 図 \c "#, "9")),
            Block::Para(field_para("図", r#" SEQ 図 \r 10 "#, "9")),
            Block::Para(field_para("表", r#" SEQ 表 \* roman "#, "9")),
            Block::Para(field_para("", r#" SEQ 図 \h "#, "9")),
        ];
        d.update_fields(&spec_time());
        let t: Vec<String> = d.paragraphs().map(|p| p.runs.iter().map(|r| r.text.as_str()).collect()).collect();
        assert_eq!(t, vec!["図1", "表1", "図2", "図2", "図10", "表ii", ""]);
    }

    #[test]
    fn a_sequence_starts_again_after_a_heading() {
        let mut h = Paragraph {
            runs: vec![Run { text: "章".into(), size_pt: None, font: None, fmt: Default::default() }],
            style: ParaStyle::Heading(1),
            ..Default::default()
        };
        h.style = ParaStyle::Heading(1);
        let mut d = Document::plain("");
        d.blocks = vec![
            Block::Para(field_para("", r#" SEQ 図 \s 1 "#, "0")),
            Block::Para(field_para("", r#" SEQ 図 \s 1 "#, "0")),
            Block::Para(h),
            Block::Para(field_para("", r#" SEQ 図 \s 1 "#, "0")),
        ];
        d.update_fields(&spec_time());
        let t: Vec<String> = d.paragraphs().map(|p| p.runs.iter().map(|r| r.text.as_str()).collect()).collect();
        assert_eq!(t, vec!["1", "2", "章", "1"]);
    }

    #[test]
    fn a_range_limits_the_fields_worked_out_from_their_instruction() {
        let mut d = Document::plain("");
        d.blocks = vec![
            Block::Para(field_para("", r#" SEQ 図 "#, "9")),
            Block::Para(field_para("", r#" SEQ 図 "#, "9")),
            Block::Para(field_para("", r#" SEQ 図 "#, "9")),
        ];
        // only the second paragraph is worked out, and it still counts as the
        // second of the sequence
        assert_eq!(d.update_fields_in(&spec_time(), Some(1..2)), 1);
        let t: Vec<String> = d.paragraphs().map(|p| p.runs.iter().map(|r| r.text.as_str()).collect()).collect();
        assert_eq!(t, vec!["9", "2", "9"]);
    }

    #[test]
    fn property_fields_take_the_properties() {
        let mut d = Document::plain("");
        d.props.creator = "山田".into();
        d.props.title = "報告書".into();
        d.blocks = vec![
            Block::Para(field_para("", " AUTHOR ", "x")),
            Block::Para(field_para("", " TITLE ", "x")),
            Block::Para(field_para("", r#" TITLE "別の題" "#, "x")),
        ];
        d.update_fields(&spec_time());
        let t: Vec<String> = d.paragraphs().map(|p| p.runs.iter().map(|r| r.text.as_str()).collect()).collect();
        assert_eq!(t, vec!["山田", "報告書", "x"], "a field that sets the property is not worked out");
    }
}

/// Tracked changes in the model (ECMA-376 17.13.5): how the text is seen, how
/// the layout draws the changes, and what editing does to them
mod revision_tests {
    use super::*;
    use crate::{RevKind, Revision};

    fn rev(kind: RevKind, author: &str, no: usize) -> Revision {
        Revision::new(kind, author, Some("2026-10-31T00:00:00Z".into()), no)
    }

    /// "abcdef" with "XY" deleted between "abc" and "def"
    fn with_deleted() -> Document {
        let mut d = Document::plain("abcdef");
        if let Block::Para(p) = &mut d.blocks[0] {
            let look = p.runs[0].clone();
            p.push_deleted(3, rev(RevKind::Del, "A", 0), "XY", &look);
        }
        d
    }

    fn spans(d: &Document) -> Vec<(usize, String)> {
        d.paragraphs().flat_map(|p| p.rev.deleted.iter().map(|s| (s.off, s.text()))).collect()
    }

    #[test]
    fn deleted_text_is_not_part_of_the_text() {
        let d = with_deleted();
        assert_eq!(d.body_text(), "abcdef");
        assert_eq!(spans(&d), vec![(3, "XY".to_string())]);
        assert!(d.paragraphs().next().unwrap().has_revisions());
    }

    #[test]
    fn text_typed_at_the_place_of_a_deletion_goes_after_it() {
        let mut d = with_deleted();
        d.set_body_text("abcZdef");
        assert_eq!(spans(&d), vec![(3, "XY".to_string())], "the deletion stays in front of the typed text");
        // Typed before the place: the deletion moves with the text
        let mut d = with_deleted();
        d.set_body_text("0abcdef");
        assert_eq!(spans(&d), vec![(4, "XY".to_string())]);
        // Typed after
        let mut d = with_deleted();
        d.set_body_text("abcdef!");
        assert_eq!(spans(&d), vec![(3, "XY".to_string())]);
    }

    #[test]
    fn deleting_text_around_a_deletion_keeps_it_unless_it_lies_inside() {
        // The part deleted ends at the place: kept
        let mut d = with_deleted();
        d.set_body_text("def");
        assert_eq!(spans(&d), vec![(0, "XY".to_string())]);
        // The part deleted starts at the place: kept
        let mut d = with_deleted();
        d.set_body_text("abc");
        assert_eq!(spans(&d), vec![(3, "XY".to_string())]);
        // The place lies inside the part deleted: the deleted text goes with it
        let mut d = with_deleted();
        d.set_body_text("aef");
        assert!(spans(&d).is_empty(), "{:?}", spans(&d));
        // Text replaced across the place
        let mut d = with_deleted();
        d.set_body_text("a--ef");
        assert!(spans(&d).is_empty());
    }

    #[test]
    fn splitting_and_joining_paragraphs_carry_the_deletion() {
        let mut d = with_deleted();
        d.set_body_text("ab\ncdef");
        let ps: Vec<_> = d.paragraphs().collect();
        assert!(ps[0].rev.deleted.is_empty());
        assert_eq!((ps[1].rev.deleted[0].off, ps[1].rev.deleted[0].text()), (1, "XY".to_string()));
        // Joined again
        d.set_body_text("abcdef");
        assert_eq!(spans(&d), vec![(3, "XY".to_string())]);
        assert_eq!(d.paragraphs().count(), 1);
    }

    /// "ab" + inserted "CD" + "ef"
    fn with_inserted() -> Document {
        let mut d = Document::plain("abCDef");
        if let Block::Para(p) = &mut d.blocks[0] {
            p.mark_inserted(2, 4, &rev(RevKind::Ins, "A", 0));
        }
        d
    }

    fn inserted_text(d: &Document) -> String {
        d.paragraphs().next().unwrap().runs.iter()
            .filter(|r| r.fmt.rev.is_some()).map(|r| r.text.as_str()).collect()
    }

    #[test]
    fn text_typed_inside_an_insertion_is_part_of_it() {
        assert_eq!(inserted_text(&with_inserted()), "CD");
        // Between C and D
        let mut d = with_inserted();
        d.set_body_text("abCxDef");
        assert_eq!(inserted_text(&d), "CxD");
        // At the end of the insertion (after the last inserted character)
        let mut d = with_inserted();
        d.set_body_text("abCDxef");
        assert_eq!(inserted_text(&d), "CDx");
        // At the start: the character before is not inserted, so neither is the new one
        let mut d = with_inserted();
        d.set_body_text("abxCDef");
        assert_eq!(inserted_text(&d), "CD");
        // Outside, further on
        let mut d = with_inserted();
        d.set_body_text("abCDefg");
        assert_eq!(inserted_text(&d), "CD");
        // Deleting a part of it shrinks it
        let mut d = with_inserted();
        d.set_body_text("abCef");
        assert_eq!(inserted_text(&d), "C");
    }

    #[test]
    fn typed_text_does_not_take_the_old_properties_of_a_reformatted_run() {
        let mut d = Document::plain("abc");
        if let Block::Para(p) = &mut d.blocks[0] {
            let mut r = rev(RevKind::RPrChange, "A", 0);
            r.inner = "<w:rPr><w:i/></w:rPr>".into();
            p.runs[0].fmt.rpr_change = Some(std::sync::Arc::new(r));
        }
        d.set_body_text("abcd");
        let p = d.paragraphs().next().unwrap();
        let last = p.runs.last().unwrap();
        assert!(last.text.contains('d') && last.fmt.rpr_change.is_none(), "{:?}", p.runs.iter().map(|r| (&r.text, r.fmt.rpr_change.is_some())).collect::<Vec<_>>());
    }

    fn sheet(d: &Document) -> Sheet {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        layout(d, &m, &Frame { measure_mm: 120.0, line_height_mm: 6.0, y0_mm: 20.0 })
    }

    #[test]
    fn the_layout_draws_inserted_text_underlined_and_deleted_text_struck_through() {
        let mut d = with_deleted();
        if let Block::Para(p) = &mut d.blocks[0] {
            p.mark_inserted(0, 1, &rev(RevKind::Ins, "B", 1));
        }
        let s = sheet(&d);
        let l = &s.lines[0];
        assert_eq!(l.text(), "abcXYdef");
        let colour_of = |i: usize| l.cells[i].fmt.color.clone();
        // "a" is inserted by the second author: underlined, in its colour
        assert!(l.cells[0].fmt.underline && !l.cells[0].fmt.strike);
        assert_eq!(colour_of(0).as_deref(), Some(crate::REV_PALETTE[1]));
        // "b" is plain
        assert!(!l.cells[1].fmt.underline && colour_of(1).is_none());
        // "XY" is deleted: struck through, in the first author's colour
        for i in [3, 4] {
            assert!(l.cells[i].fmt.strike && !l.cells[i].fmt.underline);
            assert!(l.cells[i].fmt.is_deleted_text());
            assert_eq!(colour_of(i).as_deref(), Some(crate::REV_PALETTE[0]));
        }
        // The deleted text takes no room in the text: the cells have the offset of the next character
        assert_eq!((l.cells[3].off, l.cells[4].off, l.cells[5].off), (3, 3, 3));
        assert_eq!(l.byte_end() - l.byte0, "abcdef".len(), "the line is as long as the text");
        // The caret at 3 stands at "d", after the deleted text
        assert_eq!(l.x_at(3), l.cells[5].x_mm);
        // And the line has a change bar in the margin
        assert!(s.rules.iter().any(|r| r.at[0] == -crate::REV_BAR_MM && r.at[2] == -crate::REV_BAR_MM), "{:?}", s.rules);
    }

    #[test]
    fn a_document_without_changes_is_laid_out_without_a_bar_or_a_colour() {
        let d = Document::plain("abcdef");
        let s = sheet(&d);
        assert!(s.rules.is_empty());
        assert!(s.lines[0].cells.iter().all(|c| c.fmt.color.is_none() && !c.fmt.underline && !c.fmt.strike));
    }

    #[test]
    fn deleted_text_at_the_end_of_a_paragraph_and_a_paragraph_that_is_all_deleted() {
        let mut d = Document::plain("abc");
        if let Block::Para(p) = &mut d.blocks[0] {
            let look = p.runs[0].clone();
            p.push_deleted(3, rev(RevKind::Del, "A", 0), "gone", &look);
        }
        let s = sheet(&d);
        assert_eq!(s.lines[0].text(), "abcgone");
        assert_eq!(s.lines[0].byte_end() - s.lines[0].byte0, 3);
        // The caret at the end of the text stands after the deleted text
        let l = &s.lines[0];
        assert!((l.x_at(3) - (l.cells.last().unwrap().x_mm + l.cells.last().unwrap().w_mm)).abs() < 0.01);
        // A paragraph with nothing but deleted text and a deleted mark
        let mut d = Document::plain("");
        if let Block::Para(p) = &mut d.blocks[0] {
            let look = p.runs[0].clone();
            p.push_deleted(0, rev(RevKind::Del, "A", 0), "whole", &look);
            p.rev.mark.push(rev(RevKind::Del, "A", 0));
        }
        let s = sheet(&d);
        assert_eq!(s.lines[0].text(), "whole");
        assert_eq!(s.lines[0].byte_end(), s.lines[0].byte0);
    }

    #[test]
    fn rows_and_cells_carry_their_revisions() {
        use crate::{TableRev, TableRevAt as At};
        let mut t = Table::default();
        for at in [At::Row(0), At::Row(1), At::Cell(0, 0), At::Cell(1, 2), At::Table] {
            t.revs.push(TableRev { at, rev: rev(RevKind::Ins, "A", 0) });
        }
        t.revs_row_inserted(1);
        let ats: Vec<_> = t.revs.iter().map(|r| r.at).collect();
        assert_eq!(ats, vec![At::Row(0), At::Row(2), At::Cell(0, 0), At::Cell(2, 2), At::Table]);
        t.revs_row_removed(0);
        assert_eq!(t.revs.iter().map(|r| r.at).collect::<Vec<_>>(), vec![At::Row(1), At::Cell(1, 2), At::Table]);
        t.revs_col_removed(2);
        assert_eq!(t.revs.iter().map(|r| r.at).collect::<Vec<_>>(), vec![At::Row(1), At::Table]);
    }

    #[test]
    fn the_authors_are_numbered_in_the_order_they_appear() {
        let mut d = Document::plain("abc");
        assert_eq!(d.rev_author_no("Newcomer"), 0);
        if let Block::Para(p) = &mut d.blocks[0] {
            p.mark_inserted(0, 1, &rev(RevKind::Ins, "First", 0));
            let look = p.runs[0].clone();
            p.push_deleted(2, rev(RevKind::Del, "Second", 1), "x", &look);
        }
        assert_eq!(d.rev_authors(), ["First", "Second"]);
        assert_eq!(d.rev_author_no("Second"), 1);
        assert_eq!(d.rev_author_no("Third"), 2);
    }
}

/// The hidden sections of an odt keep their place between the same blocks while the body is edited
#[cfg(test)]
mod hidden_section_edit_tests {
    use super::super::doc::*;

    /// Four paragraphs "a".."d" with a section before "b" (at 1), one before "d" (at 3)
    /// and one at the end (at 4)
    fn doc() -> Document {
        let mut d = Document::plain("a\nb\nc\nd");
        d.hidden_sections = [1usize, 3, 4].iter().map(|&at| HiddenSection { at, name: format!("S{at}"), ..Default::default() }).collect();
        d
    }

    fn ats(d: &Document) -> Vec<usize> {
        d.hidden_sections.iter().map(|h| h.at).collect()
    }

    /// The text of each body paragraph, with `[S]` where a hidden section stands
    fn shape(d: &Document) -> String {
        let mut out = String::new();
        for (i, b) in d.blocks.iter().enumerate() {
            for h in d.hidden_sections.iter().filter(|h| h.at == i) {
                out.push_str(&format!("[{}]", h.name));
            }
            if let Block::Para(p) = b {
                out.push_str(&p.runs.iter().map(|r| r.text.as_str()).collect::<String>());
            }
        }
        for h in d.hidden_sections.iter().filter(|h| h.at >= d.blocks.len()) {
            out.push_str(&format!("[{}]", h.name));
        }
        out
    }

    #[test]
    fn typing_in_a_paragraph_does_not_move_a_section() {
        let mut d = doc();
        d.splice_text(0, 0, "xx");
        assert_eq!(shape(&d), "xxa[S1]bc[S3]d[S4]");
    }

    #[test]
    fn pressing_enter_before_a_section_moves_it_down_one() {
        let mut d = doc();
        // "a" becomes "a" and "" (Enter at the end of "a"): the section stood after "a" and
        // goes after the new paragraph, before "b"
        d.splice_text(1, 1, "\n");
        assert_eq!(d.blocks.len(), 5);
        assert_eq!(shape(&d), "a[S1]bc[S3]d[S4]");
        assert_eq!(ats(&d), vec![2, 4, 5]);
    }

    #[test]
    fn joining_paragraphs_over_a_section_leaves_it_after_the_joined_one() {
        let mut d = doc();
        // delete the break between "a" and "b": the section stood between them
        d.splice_text(1, 2, "");
        assert_eq!(d.blocks.len(), 3);
        assert_eq!(shape(&d), "ab[S1]c[S3]d[S4]");
    }

    #[test]
    fn blocks_put_in_or_taken_out_before_a_section_move_it() {
        let mut d = doc();
        d.insert_block(0, Block::Para(Paragraph::default()));
        assert_eq!(ats(&d), vec![2, 4, 5]);
        let _ = d.remove_block(0);
        assert_eq!(ats(&d), vec![1, 3, 4]);
        d.remove_block(2);
        assert_eq!(ats(&d), vec![1, 2, 3]);
        // a block put in where a section stands goes before the block the section stands before
        let mut d = doc();
        d.insert_block(1, Block::Para(Paragraph::default()));
        assert_eq!(ats(&d), vec![2, 4, 5]);
        // appended at the end: the end section stays at the end
        let mut d = doc();
        d.insert_block(4, Block::Para(Paragraph::default()));
        assert_eq!(ats(&d)[2], 5);
    }

    #[test]
    fn the_block_api_moves_the_sections_too() {
        let mut d = doc();
        crate::blocks::insert(&mut d, 0, "new\n").expect("insert");
        assert_eq!(ats(&d), vec![2, 4, 5]);
        // replace "b" and "c" (blocks 2 and 3 now) by one block
        crate::blocks::replace(&mut d, 2, 3, "bc\n", None).expect("replace");
        assert_eq!(d.blocks.len(), 4);
        // S1 stood before "b" (at 2: the start of the replaced range stays), S3 stood before "d"
        assert_eq!(ats(&d), vec![2, 3, 4]);
        crate::blocks::delete(&mut d, 0, 0, None).expect("delete");
        assert_eq!(ats(&d), vec![1, 2, 3]);
    }
}

#[test]
fn a_picture_is_named_by_its_own_format() {
    let svg = b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>";
    assert_eq!(crate::adoc::image_ext(svg), "svg");
    assert_eq!(crate::adoc::image_ext(&[0xFF, 0xD8, 0xFF]), "jpg");
    assert_eq!(crate::adoc::image_ext(b"GIF89a\x01\x00"), "gif");
    assert_eq!(crate::adoc::image_ext(b"II*\x00\x08\x00\x00\x00"), "tiff");
    assert_eq!(crate::adoc::image_ext(b"RIFF\x10\x00\x00\x00WEBPVP8 "), "webp");
    assert_eq!(crate::adoc::image_ext(b"unknown"), "png");
}

/// **Lines that hold a drawing, on a document grid and off it.** The numbers are from Word 16.0
/// build 20625 (Windows, 2026-12-11): `tools/word_grid_samples.py` makes docx files of one
/// drawing in a paragraph of MS Mincho 10.5pt (a text line of 13.62pt) at heights 10 to 240pt
/// and Word's PDFs give the line height and where the drawing stands. See
/// [`crate::layout::picture_line`].
#[cfg(test)]
mod grid_picture_tests {
    use super::*;
    use crate::layout::{picture_line, picture_text_line};

    const MM: f32 = 25.4 / 72.0;
    const TEXT: f32 = 13.62 * MM;

    fn close(a: f32, pt: f32, what: &str) {
        assert!((a / MM - pt).abs() < 0.05, "{what}: {} pt, Word {pt} pt", a / MM);
    }

    fn line(p: &Paragraph, h_pt: f32, pitch: f32) -> (f32, f32) {
        let (l, t) = picture_line(p, h_pt * MM, TEXT, pitch).expect("a rule");
        (l / MM, t / MM)
    }

    #[test]
    fn a_drawing_alone_fills_whole_grid_lines_and_stands_in_the_middle() {
        let p = Paragraph::default();
        // (height, line, distance of the drawing from the top of the line) at 18pt pitch
        for (h, l, off) in [(10.0, 18.0, 4.0), (14.0, 18.0, 2.0), (17.0, 18.0, 0.5), (18.0, 18.0, 0.0),
                            (19.0, 36.0, 8.5), (36.0, 36.0, 0.0), (50.0, 54.0, 2.0), (100.0, 108.0, 4.0),
                            (101.0, 108.0, 3.5), (240.0, 252.0, 6.0)] {
            let (got_l, got_off) = line(&p, h, 18.0);
            assert!((got_l - l).abs() < 0.05 && (got_off - off).abs() < 0.05, "{h}pt: {got_l} {got_off}, Word {l} {off}");
        }
        // 292 twips = 14.6pt
        for (h, l, off) in [(10.0, 14.6, 2.3), (14.0, 14.6, 0.3), (17.0, 29.2, 6.1), (36.0, 43.8, 3.9),
                            (50.0, 58.4, 4.2), (100.0, 102.2, 1.1), (240.0, 248.2, 4.1)] {
            let (got_l, got_off) = line(&p, h, 14.6);
            assert!((got_l - l).abs() < 0.05 && (got_off - off).abs() < 0.1, "{h}pt at 14.6: {got_l} {got_off}, Word {l} {off}");
        }
    }

    #[test]
    fn a_multiple_and_at_least_keep_the_grid_and_exact_does_not() {
        let mut p = Paragraph::default();
        p.line_spacing = 1.5;
        assert_eq!(p.spacing(), 1.5);
        for (h, l) in [(14.0, 27.0), (50.0, 54.0), (100.0, 108.0)] {
            let (got_l, off) = line(&p, h, 18.0);
            assert!((got_l - l).abs() < 0.05 && (off - (l - h) / 2.0).abs() < 0.05, "x1.5 {h}pt: {got_l} {off}");
        }
        p.line_spacing = 0.8;
        for (h, l) in [(14.0, 18.0), (50.0, 54.0), (100.0, 108.0)] {
            assert!((line(&p, h, 18.0).0 - l).abs() < 0.05, "x0.8 {h}pt");
        }
        // at least 20pt: the rounded height, or 20pt, the extra above the drawing
        p.line_spacing = 1.0;
        p.line_pt = Some((20.0, false));
        let (l, off) = line(&p, 14.0, 18.0);
        assert!((l - 20.0).abs() < 0.05 && (off - 4.0).abs() < 0.05, "atLeast 20, 14pt: {l} {off}");
        let (l, off) = line(&p, 50.0, 18.0);
        assert!((l - 54.0).abs() < 0.05 && (off - 2.0).abs() < 0.05, "atLeast 20, 50pt: {l} {off}");
        // at least 0 does not snap
        p.line_pt = Some((0.0, false));
        close(picture_line(&p, 14.0 * MM, TEXT, 18.0).unwrap().0, 14.0, "atLeast 0, 14pt");
        // exact 20pt: 20pt whatever the drawing, its bottom 16pt below the top, grid or not
        p.line_pt = Some((20.0, true));
        for pitch in [18.0, 0.0] {
            for (h, off) in [(14.0, 2.0), (50.0, -34.0), (100.0, -84.0)] {
                let (l, o) = line(&p, h, pitch);
                assert!((l - 20.0).abs() < 0.05 && (o - off).abs() < 0.05, "exact {h}pt pitch {pitch}: {l} {o}");
            }
        }
        // w:snapToGrid off: no grid
        p.line_pt = None;
        p.no_grid = Some(true);
        for h in [14.0, 50.0, 100.0] {
            let (l, off) = line(&p, h, 18.0);
            assert!((l - h).abs() < 0.05 && off.abs() < 0.05, "snapToGrid off {h}pt: {l} {off}");
        }
    }

    #[test]
    fn without_a_grid_a_low_drawing_stands_at_the_bottom_of_the_text_line() {
        let mut p = Paragraph::default();
        let (l, off) = line(&p, 10.0, 0.0);
        assert!((l - 13.62).abs() < 0.05 && (off - 3.62).abs() < 0.05, "10pt: {l} {off}");
        let (l, off) = line(&p, 100.0, 0.0);
        assert!((l - 100.0).abs() < 0.05 && off.abs() < 0.05, "100pt: {l} {off}");
        // a multiple adds (factor - 1) text lines: 14pt gives 20.82pt at 1.5, 11.34pt at 0.8
        p.line_spacing = 1.5;
        let (l, off) = line(&p, 14.0, 0.0);
        assert!((l - 20.82).abs() < 0.1 && off.abs() < 0.05, "x1.5: {l} {off}");
        p.line_spacing = 0.8;
        let (l, off) = line(&p, 14.0, 0.0);
        assert!((l - 11.28).abs() < 0.1 && (off - (l - 14.0)).abs() < 0.05, "x0.8: {l} {off}");
    }

    #[test]
    fn a_line_of_a_drawing_and_text_rounds_up_to_the_pitch_and_centres_its_content() {
        let p = Paragraph::default();
        // MS Mincho 10.5pt: the line of a 14pt, 50pt and 100pt picture beside text is the
        // picture plus 3.1pt below the baseline
        for (pitch, natural, l, off) in [(18.0, 17.1, 18.0, 0.45), (18.0, 53.1, 54.0, 0.45), (18.0, 103.1, 108.0, 2.45),
                                         (14.6, 17.1, 29.2, 6.05), (14.6, 53.1, 58.4, 2.65), (14.6, 103.1, 116.8, 6.85)] {
            let (got_l, got_off) = picture_text_line(&p, natural * MM, pitch);
            assert!((got_l / MM - l).abs() < 0.05 && (got_off / MM - off).abs() < 0.05, "{natural} at {pitch}: {} {}", got_l / MM, got_off / MM);
        }
    }

    /// `wp:effectExtent` above and below counts in the line (Word 16.0 build 20625, 2026-12-11):
    /// 100pt with 4.5pt below is 104.5pt, 108pt at 18pt pitch, the drawing 1.75pt from the top;
    /// 180pt with 4.5pt below is 198pt with the drawing 6.75pt from the top; with 4.5pt above
    /// the drawing stands 4.5pt lower
    #[test]
    fn the_effect_extent_of_a_drawing_counts_in_its_line() {
        let Ok((fam, _)) = crate::tests::test_family() else { return };
        let Ok(data) = crate::font::load(fam) else { return };
        let m = Metrics::new(&data).unwrap();
        let frame = Frame { measure_mm: 150.0, line_height_mm: 13.62 * MM, y0_mm: 24.0 };
        let page = PageSetup { w_mm: 210.0, h_mm: 297.0, left_mm: 20.0, right_mm: 20.0, top_mm: 20.0, bottom_mm: 20.0,
            columns: 1, line_pitch_pt: 18.0, header_mm: 15.0, footer_mm: 17.5, char_grid: false, char_space_pt: 0.0,
            top_fixed: false, bottom_fixed: false, first_top_mm: None, first_bottom_mm: None, even_top_mm: None,
            even_bottom_mm: None, page_fmt: Default::default(), header_gap_mm: 0.0, footer_gap_mm: 0.0, gap_gives: [false; 2], borders: None, col_spec: ColumnSpec::NONE, line_num: LineNum::NONE };
        for (h, t, b, l_pt, off_pt) in [(100.0f32, 0.0f32, 4.5f32, 108.0f32, 1.75f32), (180.0, 0.0, 4.5, 198.0, 6.75),
                                        (100.0, 4.5, 0.0, 108.0, 6.25), (100.0, 1.5, 4.5, 108.0, 2.5)] {
            let mut d = Document::default();
            d.page = Some(page);
            let mut p = Paragraph::default();
            p.images_new.push(crate::InlineImage { shape: None, bytes: std::sync::Arc::new(vec![1]), w_mm: 30.0, h_mm: h * MM,
                tex: None, src: None, off: 0, fill: None, parts: Vec::new(),
                valign: crate::ImgVAlign::Effect { top_mm: t * MM, bottom_mm: b * MM } });
            d.push_para(p);
            d.push_para(Paragraph { runs: vec![Run { text: "次".into(), size_pt: Some(10.5), font: None, fmt: Default::default() }],
                ..Default::default() });
            let s = layout(&d, &m, &frame);
            let next = s.lines.iter().find(|l| l.text().contains('次')).expect("next line").y_mm;
            let from_top = (s.lines[0].y_mm - 24.0) / MM;
            assert!((from_top - off_pt).abs() < 0.1, "{h}+{t}+{b}: drawing {from_top} pt from the top, Word {off_pt}");
            assert!(((next - 24.0) / MM - l_pt).abs() < 0.1, "{h}+{t}+{b}: line {} pt, Word {l_pt}", (next - 24.0) / MM);
        }
    }

    /// The whole path: a 100pt drawing alone in a paragraph on an 18pt grid is a 108pt line
    /// with the drawing 4pt below its top, and the next paragraph starts 108pt later
    #[test]
    fn a_picture_paragraph_on_a_grid_is_laid_to_words_numbers() {
        let Ok((fam, _)) = crate::tests::test_family() else { return };
        let Ok(data) = crate::font::load(fam) else { return };
        let m = Metrics::new(&data).unwrap();
        // the text line of MS Mincho 10.5pt in Word: 13.62pt
        let frame = Frame { measure_mm: 150.0, line_height_mm: 13.62 * MM, y0_mm: 24.0 };
        let page = PageSetup { w_mm: 210.0, h_mm: 297.0, left_mm: 20.0, right_mm: 20.0, top_mm: 20.0, bottom_mm: 20.0,
            columns: 1, line_pitch_pt: 18.0, header_mm: 15.0, footer_mm: 17.5, char_grid: false, char_space_pt: 0.0,
            top_fixed: false, bottom_fixed: false, first_top_mm: None, first_bottom_mm: None, even_top_mm: None,
            even_bottom_mm: None, page_fmt: Default::default(), header_gap_mm: 0.0, footer_gap_mm: 0.0, gap_gives: [false; 2], borders: None, col_spec: ColumnSpec::NONE, line_num: LineNum::NONE };
        for (h_pt, l_pt, off_pt) in [(100.0f32, 108.0f32, 4.0f32), (240.0, 252.0, 6.0), (14.0, 18.0, 2.0)] {
            let mut d = Document::default();
            d.page = Some(page);
            let mut p = Paragraph::default();
            p.images_new.push(crate::InlineImage { shape: None, bytes: std::sync::Arc::new(vec![1]), w_mm: 30.0, h_mm: h_pt * MM,
                tex: None, src: None, off: 0, fill: None, parts: Vec::new(), valign: Default::default() });
            d.push_para(p);
            d.push_para(Paragraph { runs: vec![Run { text: "次".into(), size_pt: Some(10.5), font: None, fmt: Default::default() }],
                ..Default::default() });
            let s = layout(&d, &m, &frame);
            // The line is recorded at the drawing's top (the pager finds the drawing by it)
            let top = s.images[0].1[1];
            assert!((top - (s.lines[0].y_mm - crate::BASE_UP_MM)).abs() < 0.01, "{h_pt}pt: the line is not at the drawing's top");
            let next = s.lines.iter().find(|l| l.text().contains('次')).expect("next line").y_mm;
            // the line began `off_pt` above the drawing, and the next one is `l_pt` below that
            assert!(((next - s.lines[0].y_mm) / MM + off_pt - l_pt).abs() < 0.1, "{h_pt}pt: line {} pt, Word {l_pt}", (next - s.lines[0].y_mm) / MM + off_pt);
            assert!((s.lines[0].y_mm - 24.0) / MM - off_pt < 0.1 && (s.lines[0].y_mm - 24.0) / MM - off_pt > -0.1, "{h_pt}pt: drawing {} pt below the line top, Word {off_pt}", (s.lines[0].y_mm - 24.0) / MM);
        }
    }
}

/// **Text wraps around floating drawings** (Word 16.0 build 20625, Windows 11, 2026-12-11; the
/// numbers are in `wrap.rs` and DESIGN.adoc). A paragraph of English text beside a picture that
/// leaves 24 pt on the right takes one word of 17 pt into it and moves the other lines under
/// the picture, where a word of 24.4 pt does not fit.
#[cfg(test)]
mod wrap_layout_tests {
    use crate::{DrawingEdit, WrapKind};
    use super::*;

    const PT: f32 = 25.4 / 72.0;

    fn lay(text: &str, anchor: &str, measure_pt: f32) -> Sheet {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let frame = Frame { measure_mm: measure_pt * PT, line_height_mm: 13.625 * PT, y0_mm: 20.0 };
        let mut d = Document::plain(text);
        if let Some(Block::Para(p)) = d.blocks.first_mut() {
            p.anchors.push(anchor.to_string());
        }
        d.page = Some(PageSetup { w_mm: 210.0, h_mm: 297.0, left_mm: 25.4, right_mm: 25.4, top_mm: 25.4, bottom_mm: 25.4, ..Default::default() });
        layout(&d, &m, &frame)
    }

    fn pic(h_off_pt: f32, w: f32, h: f32, wrap: &str) -> String {
        let e = |v: f32| (v * 12700.0) as i64;
        format!(
            "<w:r><w:drawing><wp:anchor distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\" simplePos=\"0\" behindDoc=\"0\"><wp:simplePos x=\"0\" y=\"0\"/>\
             <wp:positionH relativeFrom=\"column\"><wp:posOffset>{}</wp:posOffset></wp:positionH>\
             <wp:positionV relativeFrom=\"paragraph\"><wp:posOffset>0</wp:posOffset></wp:positionV>\
             <wp:extent cx=\"{}\" cy=\"{}\"/><wp:effectExtent l=\"0\" t=\"0\" r=\"0\" b=\"0\"/>{wrap}<wp:docPr id=\"1\" name=\"p\"/></wp:anchor></w:drawing></w:r>",
            e(h_off_pt), e(w), e(h))
    }

    /// The x of each line of the sheet that starts with the same y, in pt
    fn rows(s: &Sheet) -> Vec<(f32, f32, usize)> {
        s.lines.iter().filter(|l| l.from_body && !l.cells.is_empty())
            .map(|l| (l.y_mm / PT, l.x0_mm / PT, l.cells.len())).collect()
    }

    /// No two lines of the body stand on each other: lines at the same height must not share
    /// any x. Returns the first pair that does
    fn overlapping(s: &Sheet) -> Option<String> {
        let ls: Vec<_> = s.lines.iter().filter(|l| l.from_body && !l.cells.is_empty()).collect();
        for (i, a) in ls.iter().enumerate() {
            for b in &ls[i + 1..] {
                if (a.y_mm - b.y_mm).abs() < 1.0 {
                    let (a0, a1) = (a.x0_mm, a.x0_mm + a.cells.iter().map(|c| c.w_mm).sum::<f32>());
                    let (b0, b1) = (b.x0_mm, b.x0_mm + b.cells.iter().map(|c| c.w_mm).sum::<f32>());
                    if a0 < b1 - 0.5 && b0 < a1 - 0.5 {
                        return Some(format!("y {} x {a0}..{a1} and {b0}..{b1}: {:?} / {:?}", a.y_mm, a.text(), b.text()));
                    }
                }
            }
        }
        None
    }

    fn inline_picture_para(kind: WrapKind, x_mm: f32) -> (Document, Sheet) {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let frame = Frame { measure_mm: 451.3 * PT, line_height_mm: 13.625 * PT, y0_mm: 20.0 };
        let text = format!("before  after the picture {}", "some more words here ".repeat(14));
        let mut d = Document::plain(&text);
        if let Some(Block::Para(p)) = d.blocks.first_mut() {
            p.images_new.push(InlineImage { shape: None, bytes: std::sync::Arc::new(vec![1, 2, 3]), w_mm: 40.0, h_mm: 24.0,
                tex: None, src: None, off: 7, fill: None, parts: Vec::new(), valign: Default::default() });
        }
        d.page = Some(PageSetup { w_mm: 210.0, h_mm: 297.0, left_mm: 25.4, right_mm: 25.4, top_mm: 25.4, bottom_mm: 25.4, ..Default::default() });
        assert_eq!(d.inline_to_anchor(0, kind), Some(0));
        // as the Wrapping list does: the picture stays where it was in the line
        assert!(d.edit_drawing(0, &DrawingEdit { x_mm: Some(x_mm), y_mm: Some(0.0), ..Default::default() }));
        let s = layout(&d, &m, &frame);
        (d, s)
    }

    /// A picture that left its line through the Wrapping list leaves the lines of its own
    /// paragraph one below the other
    #[test]
    fn the_lines_of_a_paragraph_do_not_overlap_when_its_inline_picture_floats() {
        // x: at the left margin, in a strip too narrow for the word before it (11 mm), in the
        // middle, and near the right margin
        for kind in [WrapKind::Square, WrapKind::Tight, WrapKind::Through, WrapKind::TopAndBottom] {
            for x in [0.0, 11.0, 30.0, 100.0, 150.0] {
                let (_, s) = inline_picture_para(kind, x);
                let r = rows(&s);
                assert_eq!(overlapping(&s), None, "{kind:?} at {x} mm: {r:?}");
                // the lines of the paragraph go down the page: no line stands above the one before
                let ys: Vec<f32> = r.iter().map(|l| l.0).collect();
                assert!(ys.windows(2).all(|w| w[1] >= w[0] - 0.01), "{kind:?} at {x} mm: {r:?}");
            }
        }
    }

    #[test]
    fn lines_beside_a_picture_are_set_in_the_stretches_beside_it() {
        let kana: String = "あいうえおかきくけこさしすせそたちつてとなにぬねのはひふへほまみむめもやゆよらりるれろわをん".repeat(8);
        let s = lay(&kana, &pic(165.0, 120.0, 80.0, "<wp:wrapSquare wrapText=\"bothSides\"/>"), 451.3);
        let r = rows(&s);
        // Word: 15 characters of 10.5 pt on each side of the picture, six rows; then the whole width
        assert!(r.len() > 14, "{r:?}");
        for k in 0..6 {
            let (l, rt) = (r[2 * k], r[2 * k + 1]);
            assert!((l.0 - rt.0).abs() < 0.01, "one row: {l:?} {rt:?}");
            assert!(l.1.abs() < 0.2 && (rt.1 - 285.0).abs() < 0.5, "x {l:?} {rt:?}");
            assert!(l.2 >= 14 && l.2 <= 16 && rt.2 >= 14 && rt.2 <= 16, "characters {l:?} {rt:?}");
        }
        assert!(r[12].2 > 30, "{:?}", r[12]);
    }

    #[test]
    fn a_picture_counted_from_a_line_hangs_from_the_line_that_holds_the_anchor() {
        let kana: String = "あいうえおかきくけこさしすせそたちつてとなにぬねのはひふへほまみむめもやゆよらりるれろわをん".repeat(8);
        let a = pic(165.0, 120.0, 80.0, "<wp:wrapSquare wrapText=\"bothSides\"/>")
            .replace("relativeFrom=\"paragraph\"><wp:posOffset>0<", "relativeFrom=\"line\"><wp:posOffset>381000<");
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let frame = Frame { measure_mm: 451.3 * PT, line_height_mm: 13.625 * PT, y0_mm: 20.0 };
        let mut d = Document::plain(&kana);
        if let Some(Block::Para(p)) = d.blocks.first_mut() {
            // the anchor stands after the 100th character, in the third line
            p.anchors.push(a.clone());
            p.anchor_offs.insert(a, 300);
        }
        d.page = Some(PageSetup { w_mm: 210.0, h_mm: 297.0, left_mm: 25.4, right_mm: 25.4, top_mm: 25.4, bottom_mm: 25.4, ..Default::default() });
        let r = rows(&layout(&d, &m, &frame));
        let first = r[0].0;
        let narrow = r.iter().position(|x| x.2 < 30).expect("a narrowed row");
        // the picture top is 30 pt under the top of the third line (line 2), so the first
        // narrowed line is the one whose box reaches it: line 4, not line 2 as from the first line
        let lines = (r[narrow].0 - first) / 13.625;
        assert!((lines - 4.0).abs() < 0.1, "{lines} {r:?}");
    }

    /// ODF 1.3 20.393 `style:wrap="none"` with 20.387 `style:vertical-rel="char"` (LibreOffice 26.8.3.1,
    /// tdf146597): a drawing that reaches up over the line that holds its anchor does not move that
    /// line or the lines above it; the lines below it still move under it
    #[test]
    fn an_odf_drawing_with_no_wrap_counted_from_a_line_leaves_the_anchor_line_where_it_is() {
        let kana: String = "あいうえおかきくけこさしすせそたちつてとなにぬねのはひふへほまみむめもやゆよらりるれろわをん".repeat(8);
        let a = pic(0.0, 120.0, 80.0, "<wp:wrapTopAndBottom/>")
            .replace("relativeFrom=\"paragraph\"><wp:posOffset>0<", "relativeFrom=\"line\"><wp:posOffset>-254000<");
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let frame = Frame { measure_mm: 451.3 * PT, line_height_mm: 13.625 * PT, y0_mm: 20.0 };
        let mut d = Document::plain(&kana);
        d.odf_source = true;
        if let Some(Block::Para(p)) = d.blocks.first_mut() {
            // the anchor stands in the third line
            p.anchors.push(a.clone());
            p.anchor_offs.insert(a, 300);
        }
        d.page = Some(PageSetup { w_mm: 210.0, h_mm: 297.0, left_mm: 25.4, right_mm: 25.4, top_mm: 25.4, bottom_mm: 25.4, ..Default::default() });
        let r = rows(&layout(&d, &m, &frame));
        let step = r[1].0 - r[0].0;
        assert!((step - 13.625).abs() < 0.1, "{r:?}");
        assert!((r[2].0 - r[0].0 - 2.0 * step).abs() < 0.1, "the anchor line stays: {r:?}");
        assert!(r[3].0 - r[2].0 > 60.0, "the next line moves under the drawing: {r:?}");
    }

    /// A 120 x `h` pt picture beside the text, counted from `from` and aligned by `al`
    fn aligned_pic(from: &str, al: &str, h: f32) -> String {
        pic(0.0, 120.0, h, "<wp:wrapSquare wrapText=\"bothSides\"/>")
            .replace("relativeFrom=\"paragraph\"><wp:posOffset>0</wp:posOffset>", &format!("relativeFrom=\"{from}\"><wp:align>{al}</wp:align>"))
    }

    /// The text rows from the first, and the number of the first row that a picture narrows
    fn narrowed_from(kana: &str, a: &str, at_byte: Option<usize>, odf: bool) -> (usize, usize) {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let frame = Frame { measure_mm: 451.3 * PT, line_height_mm: 13.625 * PT, y0_mm: 20.0 };
        let mut d = Document::plain(kana);
        d.odf_source = odf;
        if let Some(Block::Para(p)) = d.blocks.first_mut() {
            p.anchors.push(a.to_string());
            if let Some(o) = at_byte {
                p.anchor_offs.insert(a.to_string(), o);
            }
        }
        d.page = Some(PageSetup { w_mm: 210.0, h_mm: 297.0, left_mm: 25.4, right_mm: 25.4, top_mm: 25.4, bottom_mm: 25.4, ..Default::default() });
        let r = rows(&layout(&d, &m, &frame));
        let first = r.iter().position(|x| x.2 < 40).expect("a narrowed row");
        let n = r[first..].iter().take_while(|x| x.2 < 40 && x.1 > 1.0).count();
        (((r[first].0 - r[0].0) / 13.625).round() as usize, n)
    }

    /// Word 16.0 (2026-12-11): a drawing counted from its paragraph ignores `wp:align`
    #[test]
    fn a_drawing_counted_from_its_paragraph_stands_at_its_top_whatever_the_alignment() {
        let kana: String = "あいうえおかきくけこさしすせそたちつてとなにぬねのはひふへほまみむめもやゆよらりるれろわをん".repeat(8);
        for al in ["top", "center", "bottom"] {
            assert_eq!(narrowed_from(&kana, &aligned_pic("paragraph", al, 80.0), None, false).0, 0, "{al}");
        }
    }

    /// Word 16.0 (2026-12-11): a drawing counted from its line is aligned on the box of the line
    /// that holds the anchor (the anchor is in the 4th line, rows 0 to 3 are above it)
    #[test]
    fn a_drawing_counted_from_its_line_is_aligned_on_the_box_of_that_line() {
        let kana: String = "あいうえおかきくけこさしすせそたちつてとなにぬねのはひふへほまみむめもやゆよらりるれろわをん".repeat(8);
        // 30 pt high; the line is 13.625 pt: `top` starts at the line (3), `center` 8.2 pt up (a row above, 2), and
        // `bottom` 16.4 pt up (the rows 1 and 2 meet it, from 1)
        let at = Some(450);
        assert_eq!(narrowed_from(&kana, &aligned_pic("line", "top", 30.0), at, false).0, 3);
        assert_eq!(narrowed_from(&kana, &aligned_pic("line", "center", 30.0), at, false).0, 2);
        assert_eq!(narrowed_from(&kana, &aligned_pic("line", "bottom", 30.0), at, false).0, 1);
        assert_eq!(narrowed_from(&kana, &aligned_pic("line", "inside", 30.0), at, false).0, 1);
        // the lower edge is the line's: the picture meets lines 1 to 3 (not the one below it)
        assert_eq!(narrowed_from(&kana, &aligned_pic("line", "bottom", 30.0), at, false).1, 3);
        // 80 pt high would reach above the body: it starts at the top of the body, line 0
        assert_eq!(narrowed_from(&kana, &aligned_pic("line", "bottom", 80.0), at, false).0, 0);
    }

    /// LibreOffice 26.8.3.1 (2026-12-11): a drawing counted from its paragraph is aligned on the
    /// height of the paragraph after its text wrapped. A 30 pt picture in the middle of the
    /// paragraph meets the rows around the middle, not the first rows
    #[test]
    fn an_odf_drawing_is_aligned_on_the_height_of_its_paragraph() {
        let kana: String = "あいうえおかきくけこさしすせそたちつてとなにぬねのはひふへほまみむめもやゆよらりるれろわをん".repeat(8);
        let top = narrowed_from(&kana, &aligned_pic("paragraph", "top", 30.0), None, true);
        assert_eq!(top.0, 0);
        let mid = narrowed_from(&kana, &aligned_pic("paragraph", "center", 30.0), None, true);
        let bottom = narrowed_from(&kana, &aligned_pic("paragraph", "bottom", 30.0), None, true);
        // the paragraph is 9 rows; the picture is 2.2 rows high
        assert!(mid.0 >= 3 && mid.0 <= 4, "{mid:?}");
        assert!(bottom.0 > mid.0 && bottom.0 >= 6, "{bottom:?}");
    }

    #[test]
    fn top_and_bottom_puts_the_text_under_the_picture() {
        let kana: String = "あいうえお".repeat(40);
        let s = lay(&kana, &pic(0.0, 120.0, 80.0, "<wp:wrapTopAndBottom/>"), 451.3);
        let r = rows(&s);
        // the first line stands where the picture ends, +0.125 pt (Word's PDF: 165.75 under 165.625)
        let top = r[0].0 - 4.0 / PT;
        assert!((top - (20.0 / PT - 4.0 / PT + 80.0)).abs() < 1.0, "{r:?}");
    }

    #[test]
    fn a_word_wider_than_the_stretch_beside_a_picture_goes_under_it() {
        // 18 pt are left of the picture (the least Word uses), and no word of this text is that short
        let text = "internationalization ".repeat(12);
        let s = lay(&text, &pic(0.0, 433.3, 60.0, "<wp:wrapSquare wrapText=\"bothSides\"/>"), 451.3);
        let r = rows(&s);
        // the first line is under the picture (its top 16 mm + 60 pt, 0.125 pt more), at the left edge
        assert!(r[0].1 < 1.0, "{r:?}");
        let top = r[0].0 - 4.0 / PT;
        assert!((top - (16.0 / PT + 60.0)).abs() < 1.0, "{r:?}");
    }

    /// The word that starts the next line is checked against that line's stretch too
    #[test]
    fn the_word_after_a_line_that_closed_beside_a_picture_is_checked_too() {
        // 40 pt left: the first words fit, a long word that cannot go on the next line's 40 pt
        // moves that line under the picture
        let text = "ab cd ef internationalization internationalization internationalization ".repeat(4);
        let s = lay(&text, &pic(0.0, 411.3, 100.0, "<wp:wrapSquare wrapText=\"bothSides\"/>"), 451.3);
        let r = rows(&s);
        // How many short words fit in the 40 pt depends on the widths of the font, so the first
        // lines may be one or two. They hold only the short words; from the line that starts with
        // the long word on, the lines are under the picture (full width: starts at the left edge)
        let beside = r.iter().take_while(|l| l.1 > 400.0).count();
        assert!(beside >= 1 && beside < r.len(), "{r:?}");
        assert!(r[..beside].iter().all(|l| l.2 < 10), "the long word was set beside the picture: {r:?}");
        assert!(r[beside..].iter().all(|l| l.1 < 1.0), "{r:?}");
    }

    /// A float reaches up over the lines of the paragraph above its anchor. Word 16.0
    /// (`en_pic_tb_mid`): a picture with distT 5 whose top is the top of the anchor paragraph
    /// pushes the line above it under the picture (13.625 pt line, the picture 80 pt high with
    /// distB 11); with distT 0 the line stays (`pic_tb_full`)
    #[test]
    fn a_picture_reaches_up_over_the_line_above_its_anchor() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let frame = Frame { measure_mm: 451.3 * PT, line_height_mm: 13.625 * PT, y0_mm: 20.0 };
        let run = |dist_t: f32| {
            let mut d = Document::plain("あいう\nかきく");
            if let Some(Block::Para(p)) = d.blocks.get_mut(1) {
                let a = pic(165.0, 120.0, 80.0, "<wp:wrapTopAndBottom/>").replace("distT=\"0\"", &format!("distT=\"{}\"", (dist_t * 12700.0) as i64))
                    .replace("distB=\"0\"", &format!("distB=\"{}\"", (11.0 * 12700.0) as i64));
                p.anchors.push(a);
            }
            d.page = Some(PageSetup { w_mm: 210.0, h_mm: 297.0, left_mm: 25.4, right_mm: 25.4, top_mm: 25.4, bottom_mm: 25.4, ..Default::default() });
            rows(&layout(&d, &m, &frame))
        };
        let stay = run(0.0);
        let moved = run(5.0);
        assert_eq!(stay.len(), 2);
        // (the anchor paragraph's own line is under the picture either way)
        assert!((stay[0].0 - 20.0 / PT).abs() < 0.3, "{stay:?}");
        // the first line is under the picture: its top is the picture's foot + distB (+ 0.125 pt)
        assert!(moved[0].0 - stay[0].0 > 80.0 + 11.0 - 1.0, "{moved:?} {stay:?}");
    }

    /// A wrapped picture counted from its paragraph that does not fit above the bottom margin
    /// starts the next page together with its paragraph (Word 16.0, `bottom3_sq_h70` stays and
    /// `bottom3_sq_h80` moves; 45 lines of 13.625 pt come before the paragraph)
    #[test]
    fn a_picture_that_does_not_fit_above_the_bottom_margin_takes_its_paragraph_to_the_next_page() {
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let frame = Frame { measure_mm: 451.3 * PT, line_height_mm: 13.625 * PT, y0_mm: 20.0 };
        let run = |h: f32| {
            let mut d = Document::plain(&format!("{}あいう", "あ\n".repeat(45)));
            if let Some(Block::Para(p)) = d.blocks.last_mut() {
                p.anchors.push(pic(0.0, 120.0, h, "<wp:wrapSquare wrapText=\"bothSides\"/>"));
            }
            d.page = Some(PageSetup { w_mm: 210.0, h_mm: 297.0, left_mm: 25.4, right_mm: 25.4, top_mm: 25.4, bottom_mm: 25.4, ..Default::default() });
            layout(&d, &m, &frame).breaks.len()
        };
        assert_eq!(run(20.0), 0);
        assert_eq!(run(400.0), 1);
    }

    /// Word counts a picture's `column` position from the column's edge, not from the indent of
    /// the paragraph (`ind_left_mid`: indent 30 pt, picture at 165 pt: the picture is at 165 pt)
    #[test]
    fn a_column_position_ignores_the_paragraph_indent() {
        let kana: String = "あいうえおかきくけこさしすせそたちつてとなにぬねのはひふへほ".repeat(8);
        let data = test_font();
        let m = Metrics::new(&data).unwrap();
        let frame = Frame { measure_mm: 451.3 * PT, line_height_mm: 13.625 * PT, y0_mm: 20.0 };
        let mut d = Document::plain(&kana);
        if let Some(Block::Para(p)) = d.blocks.first_mut() {
            p.anchors.push(pic(165.0, 120.0, 80.0, "<wp:wrapSquare wrapText=\"bothSides\"/>"));
            p.left_twips = 600;
        }
        d.page = Some(PageSetup { w_mm: 210.0, h_mm: 297.0, left_mm: 25.4, right_mm: 25.4, top_mm: 25.4, bottom_mm: 25.4, ..Default::default() });
        let s = layout(&d, &m, &frame);
        // the right stretch starts at the picture's right edge 285 pt
        let r = rows(&s);
        assert!(r.iter().any(|x| (x.1 - 285.0).abs() < 0.5), "{r:?}");
        // and the anchor is handed on at the column's edge
        assert!(s.anchors_at[0].1.abs() < 0.01, "{:?}", s.anchors_at[0].1);
    }
}

/// The mark of a multilevel preset counts each level in the format of that level: Euro-Office's
/// "Article I." and "Section I.01" (ECMA-376 17.9.11: `%1` is the number of level 1 in its own
/// `w:numFmt`), and a level that was not used yet counts as its first
#[test]
fn a_multilevel_preset_marks_each_level_in_its_own_format() {
    let article = presets_of(PresetKind::Multi).find(|p| p.levels[0].text == "Article %1.").expect("Article preset");
    assert_eq!(article.mark(&[2], 0).as_deref(), Some("Article II."));
    assert_eq!(article.mark(&[2, 3], 1).as_deref(), Some("Section II.03"));
    assert_eq!(article.mark(&[0, 0], 1).as_deref(), Some("Section I.01"), "unused levels count as the first");
    let chapter = presets_of(PresetKind::Multi).find(|p| p.levels[0].text == "Chapter %1").expect("Chapter preset");
    assert_eq!(chapter.mark(&[4], 0).as_deref(), Some("Chapter 4"));
    assert_eq!(chapter.mark(&[4, 1], 1), None, "a level with no format shows no mark");
    // The multilevel decimal preset: 1. / 1.1. / 1.1.1.
    let dec = presets_of(PresetKind::Multi).find(|p| p.levels[2].text == "%1.%2.%3.").expect("1.1.1. preset");
    assert_eq!(dec.mark(&[3, 2, 5], 2).as_deref(), Some("3.2.5."));
    // The list id of an application names the preset and the instance
    let id = preset_list_id(article.id, 7);
    assert_eq!(preset_of_list_id(id).map(|(p, i)| (p.id, i)), Some((article.id, 7)));
    assert!(preset_of_list_id(5).is_none(), "an id of a file is not a preset");
}

#[test]
fn adoc_and_markdown_documents_use_the_high_kinsoku_level() {
    // Small kana and ー are usually not placed at the start of a line (2026-12-22)
    let a = crate::adoc::parse("ーっ\n").expect("adoc");
    assert!(a.kinsoku_rules.strict);
    assert!(crate::md_doc::read("ーっ\n").kinsoku_rules.strict);
    // The plain default stays the standard level, which is what a docx without the setting means
    assert!(!Document::default().kinsoku_rules.strict);
    assert!(KinsokuRules::high().bars_start('ー') && KinsokuRules::high().bars_start('っ'));
    assert!(!KinsokuRules::default().bars_start('ー'));
}

#[cfg(test)]
mod replace_keeps_look_tests {
    use super::*;

    /// Typing over a selection gives the new text the look of the first replaced character
    /// (Euro-Office), not of the character before the selection.
    #[test]
    fn text_typed_over_a_selection_takes_the_look_of_the_replaced_text() {
        let mut d = Document::plain("abのcd");
        d.apply_char_format(2..5, |f| f.bold = true);
        d.apply_size(2..5, |_| 13.0);
        d.set_body_text("ab13cd");
        let r = d.run_at_pos(4).unwrap();
        assert!(r.fmt.bold, "bold lost");
        assert_eq!(r.size_pt, Some(13.0));
        // a plain insertion still takes the look of the character before it
        let mut d = Document::plain("abcd");
        d.apply_char_format(0..2, |f| f.bold = true);
        d.set_body_text("abXcd");
        assert!(d.run_at_pos(3).unwrap().fmt.bold);
    }

    #[test]
    fn visit_and_apply_runs_work_on_any_paragraph_list() {
        let mut paras = vec![Paragraph::default(), Paragraph::default()];
        set_paras_text(&mut paras, "abc\ndef");
        apply_runs_in(paras.iter_mut(), 2..5, &|r| r.fmt.bold = true);
        let mut seen = Vec::new();
        visit_runs_in(paras.iter(), 0..7, &mut |r| seen.push((r.text.clone(), r.fmt.bold)));
        assert_eq!(seen, vec![("ab".into(), false), ("c".into(), true), ("d".into(), true), ("ef".into(), false)]);
    }
}

#[cfg(test)]
mod fragment_tests {
    use super::*;

    #[test]
    fn a_copied_piece_keeps_its_runs_and_paragraph_format_when_pasted() {
        let mut src = Document::plain("one two\nthree");
        src.apply_char_format(4..7, |f| f.bold = true);
        src.apply_size(4..7, |_| 20.0);
        src.apply_para(8..13, |p| p.align = Align::Center);
        let frag = src.fragment(4..13);
        assert_eq!(frag.text(), "two\nthree");
        assert!(!frag.starts_at_head && frag.ends_at_tail);
        // paste into another document at 3 (text first, as the editor does)
        let mut dst = Document::plain("abcdef");
        dst.set_body_text("abctwo\nthreedef");
        dst.paste_fragment(3, &frag, false);
        let first = dst.paragraphs().next().unwrap();
        assert_eq!(first.runs.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(), ["abc", "two"]);
        assert!(first.runs[1].fmt.bold && first.runs[1].size_pt == Some(20.0));
        assert_eq!(first.align, Align::Left, "the first paragraph goes on in its own paragraph");
        let second = dst.paragraphs().nth(1).unwrap();
        assert_eq!(second.align, Align::Center);
        assert_eq!(second.runs.iter().map(|r| r.text.as_str()).collect::<String>(), "threedef");
    }

    /// A line break inside a copied paragraph is one again, and the paragraph stays one
    #[test]
    fn a_line_break_in_a_copied_paragraph_does_not_split_it() {
        let mut src = Document::plain("onetwo\nthree");
        src.insert_line_break(3);
        src.apply_para(0..3, |p| p.align = Align::Center);
        let frag = src.fragment(0..13);
        assert_eq!((frag.text().as_str(), frag.paras.len()), ("one\ntwo\nthree", 2));
        let mut dst = Document::plain("ab\nend");
        // (the text goes in first, split at each line feed)
        dst.set_body_text("one\ntwo\nthreeab\nend");
        dst.join_line_breaks(0, &frag);
        dst.paste_fragment(0, &frag, false);
        let got: Vec<String> = dst.paragraphs().map(|p| p.runs.iter().map(|r| r.text.as_str()).collect()).collect();
        assert_eq!(got, ["one\ntwo", "threeab", "end"]);
        assert_eq!(dst.paragraphs().next().unwrap().align, Align::Center);
        // another text there: nothing is joined
        let mut other = Document::plain("one\nTWO\nthree");
        other.join_line_breaks(0, &frag);
        assert_eq!(other.paragraphs().count(), 3);
        // in a cell
        let mut cell: Vec<Paragraph> = Document::plain("one\ntwo\nthree").paragraphs().cloned().collect();
        join_line_breaks(&mut cell, 0, &frag);
        assert_eq!(cell.len(), 2);
    }

    /// Paragraphs pasted at a paragraph with a picture and no text leave no empty paragraph, and
    /// the picture stays
    #[test]
    fn a_picture_alone_in_its_paragraph_stays_when_paragraphs_are_pasted_there() {
        let mut d = Document::plain("a\n\nb");
        d.paragraphs_mut().nth(1).unwrap().images_new.push(InlineImage { bytes: Default::default(), shape: None, w_mm: 5.0, h_mm: 5.0, tex: None, src: None, off: 0, fill: None, parts: Vec::new(), valign: Default::default() });
        let blocks: Vec<Block> = Document::plain("x\ny").blocks;
        d.paste_range(2, &blocks).unwrap();
        assert_eq!(d.body_text(), "a\nx\ny\nb");
        assert_eq!(d.paragraphs().map(|p| p.images_new.len()).sum::<usize>(), 1);
    }

    #[test]
    fn a_piece_whose_text_differs_is_left_alone() {
        let mut src = Document::plain("xyz");
        src.apply_char_format(0..3, |f| f.bold = true);
        let frag = src.fragment(0..3);
        let mut dst = Document::plain("abc");
        dst.paste_fragment(0, &frag, false);
        assert!(!dst.run_at_pos(2).unwrap().fmt.bold);
    }
}

#[cfg(test)]
mod floating_picture_copy_tests {
    use crate::{fragment_in, InlineImage, Paragraph, Run};

    fn floating() -> InlineImage {
        InlineImage { shape: None, bytes: std::sync::Arc::new(vec![1]), w_mm: 20.0, h_mm: 10.0, tex: None, src: None,
            off: usize::MAX, fill: None, parts: Vec::new(), valign: Default::default() }
    }

    /// A picture that floats (it has no place in the text) comes along when the copy begins at the
    /// start of its paragraph, whether the whole text or only its head is selected
    #[test]
    fn a_floating_picture_is_copied_with_its_paragraph() {
        let mut p = Paragraph::default();
        p.runs.push(Run { text: "abc def".into(), size_pt: None, font: None, fmt: Default::default() });
        p.images.push(floating());
        let whole = fragment_in([&p], 0..7);
        assert_eq!(whole.paras[0].images_new.len(), 1, "whole paragraph");
        let part = fragment_in([&p], 4..7);
        assert_eq!(part.paras[0].images_new.len(), 0, "a part from the middle does not take it");
        let head = fragment_in([&p], 0..3);
        assert_eq!(head.paras[0].images_new.len(), 1, "the head of the paragraph");
    }
}

/// The heights of the lines of an odt (LibreOffice 26.8.3.1, 2026-12-26)
#[cfg(test)]
mod odf_line_tests {
    use crate::font::{self, empty_line_em, line_rules, no_line_height, line_em};
    use crate::layout::lh_of;
    use crate::{layout, Align, Block, Document, Frame, Metrics, PageSetup, Paragraph, Run};

    const MM: f32 = 25.4 / 72.0;
    const FRAME: Frame = Frame { measure_mm: 150.0, line_height_mm: 6.0, y0_mm: 20.0 };

    fn odt(settings: &[&str]) -> Document {
        let on = |n: &&str| (n.to_string(), "boolean".to_string(), "true".to_string());
        Document { odf_source: true, odf_compat: Some(settings.iter().map(on).collect()), ..Default::default() }
    }

    /// `MsWordCompGridMetrics` makes the lines of East Asian faces 1.27 times as high; an empty
    /// paragraph and a face without kanji keep their height, and so does every other document
    #[test]
    fn the_grid_setting_makes_japanese_lines_higher() {
        let (ja, _) = font::for_text(None, "漢字".chars()).expect("a Japanese font");
        let name = Some(ja.name.as_str());
        let plain = { let _r = line_rules(&odt(&[])); line_em(name).unwrap() };
        {
            let _r = line_rules(&odt(&["MsWordCompGridMetrics"]));
            assert!((line_em(name).unwrap() - plain * 1.27).abs() < 1e-4);
            assert!((empty_line_em(name).unwrap() - plain).abs() < 1e-4);
            let latin = font::list().iter().find(|f| f.regular && f.latin && !f.han && font::letters_of(&f.name).is_some_and(|l| !l.has('漢')));
            if let Some(f) = latin {
                assert_eq!(line_em(Some(&f.name)), empty_line_em(Some(&f.name)));
            }
            // A docx laid out in between keeps Word's heights
            let _w = line_rules(&Document::default());
            assert!(!font::odf_lines());
        }
        assert!(!font::odf_lines());
    }

    /// LibreOffice counts in twentieths of a point: the height of the face goes to the nearest one
    /// and the 0.27 that is added to it to the one below
    #[test]
    fn a_line_is_a_whole_number_of_twentieths_high() {
        let (ja, _) = font::for_text(None, "漢字".chars()).expect("a Japanese font");
        let name = Some(ja.name.as_str());
        assert_eq!(font::odf_line_pt(name, 10.0, false), None, "a docx has no such rule");
        let _r = line_rules(&odt(&["MsWordCompGridMetrics"]));
        let em = empty_line_em(name).unwrap();
        for pt in [5.0, 7.5, 9.0, 10.5, 12.0, 16.0] {
            let plain = font::odf_line_pt(name, pt, true).unwrap() * 20.0;
            assert!((plain - plain.round()).abs() < 1e-3 && (plain - em * pt * 20.0).abs() < 0.64, "{pt}pt: {plain}");
            let line = font::odf_line_pt(name, pt, false).unwrap() * 20.0;
            assert!((line - (plain + (plain * 0.27 + 0.001).floor())).abs() < 1e-2, "{pt}pt: {line} over {plain}");
        }
    }

    /// Heights measured in LibreOffice 26.8.3.1 (2026-12-26), in twentieths of a point: of a line
    /// of an odt that adds to the lines of kanji faces, and of one in a Western face
    #[test]
    fn the_heights_of_lines_are_the_measured_ones() {
        let _r = line_rules(&odt(&["MsWordCompGridMetrics"]));
        for (name, pt, empty, twips) in [
            ("Noto Serif CJK JP", 10.0, false, 364.0),
            ("Noto Serif CJK JP", 10.0, true, 287.0),
            ("Noto Serif CJK JP", 10.5, false, 383.0),
            ("Noto Serif CJK JP", 14.0, true, 402.0),
            ("Noto Sans CJK JP", 15.0, true, 434.0),
            ("DejaVu Sans", 12.0, false, 280.0),
            ("Liberation Serif", 10.0, false, 231.0),
        ] {
            // (a machine without the face says nothing)
            if font::resolve(name).is_none_or(|f| f.name != name) {
                continue;
            }
            let got = font::odf_line_pt(Some(name), pt, empty).unwrap() * 20.0;
            assert!((got - twips).abs() < 0.05, "{name} {pt}pt: {got}, not {twips}");
        }
    }

    /// The marks of the page numbers are Western, as the digits that stand for them
    #[test]
    fn a_page_number_alone_is_western() {
        for c in [crate::PAGE_MARK, crate::PAGES_MARK] {
            assert_eq!(font::odf_script(c), Some(false));
        }
    }

    fn para(text: &str, face: &str, pt: f32) -> Paragraph {
        Paragraph { runs: vec![Run { text: text.into(), size_pt: Some(pt), font: Some(face.into()), fmt: Default::default() }], ..Default::default() }
    }

    /// The line grid of an odt (`style:layout-grid-mode`): the height of the face without the
    /// addition, up to the grid, times a spacing over 100%
    #[test]
    fn lines_of_an_odt_go_up_to_the_grid() {
        let (ja, _) = font::for_text(None, "漢字".chars()).expect("a Japanese font");
        let _r = line_rules(&odt(&["MsWordCompGridMetrics"]));
        let lh = |p: &Paragraph, pitch: f32| lh_of(p, &FRAME, 10.5, None, pitch) / MM;
        let natural = font::odf_line_pt(Some(&ja.name), 10.5, true).unwrap();
        let mut p = para("漢字", &ja.name, 10.5);
        // The addition of 0.27 does not push a line over the grid
        assert!((lh(&p, natural + 0.5) - (natural + 0.5)).abs() < 0.02);
        assert!((lh(&p, natural - 0.5) - 2.0 * (natural - 0.5)).abs() < 0.02);
        p.line_spacing = 1.5;
        assert!((lh(&p, 18.0) - 27.0).abs() < 0.02, "150%");
        p.line_spacing = 0.8;
        assert!((lh(&p, 18.0) - 18.0).abs() < 0.02, "80% changes nothing");
        p.line_spacing = 0.0;
        for (at, exact, want) in [(20.0, true, 20.0), (39.0, false, 39.0), (12.0, false, 18.0), (0.0, false, natural)] {
            p.line_pt = Some((at, exact));
            assert!((lh(&p, 18.0) - want).abs() < 0.02, "{at} {exact}: {}", lh(&p, 18.0));
        }
        p.line_pt = None;
        p.no_grid = Some(true);
        assert_eq!(lh(&p, 18.0), lh(&p, 0.0));
        // An empty paragraph is one step high, whatever its face; justified it is formatted
        let mut e = para("", &ja.name, 40.0);
        assert!((lh(&e, 18.0) - 18.0).abs() < 0.02);
        e.align = Align::Justify;
        assert!(lh(&e, 18.0) > 18.0 * 1.9);
    }

    /// The cells of each line of one paragraph of an odt, `pt` points wide
    /// An empty paragraph with an empty span is as high as a line of the span's Western face and
    /// size, however it is aligned, and a spacing over 100% adds its share of the paragraph's own
    /// Western line, not of the height (LibreOffice 26.8.3.1)
    #[test]
    fn an_empty_span_and_a_spacing_give_an_empty_paragraph_its_height() {
        let (ja, _) = font::for_text(None, "漢字".chars()).expect("a Japanese font");
        let (latin, _) = font::for_text(None, "abc".chars()).expect("a font");
        let _r = line_rules(&odt(&[]));
        let lh = |p: &Paragraph, pitch: f32| lh_of(p, &FRAME, 10.5, None, pitch) / MM;
        let line = |pt: f32| font::odf_line_pt(Some(&latin.name), pt, true).unwrap();
        let mut p = para("", &ja.name, 12.0);
        p.odf_empty_face = Some(latin.name.clone());
        let own = lh(&p, 0.0);
        for align in [Align::Left, Align::Center, Align::Justify] {
            p.align = align;
            p.odf_empty_span = Some((Some(latin.name.clone()), 20.0));
            assert!((lh(&p, 0.0) - line(20.0)).abs() < 0.03, "{align:?}: {} {}", lh(&p, 0.0), line(20.0));
            // (on the line grid it goes up to the next step)
            assert!((lh(&p, 18.0) - (line(20.0) / 18.0).ceil() * 18.0).abs() < 0.03, "{align:?}");
        }
        p.line_spacing = 1.5;
        assert!((lh(&p, 0.0) - line(20.0) - line(12.0) / 2.0).abs() < 0.03, "{}", lh(&p, 0.0));
        p.odf_empty_span = None;
        p.align = Align::Left;
        p.line_spacing = 1.0;
        let left = lh(&p, 0.0);
        p.line_spacing = 2.0;
        assert!((lh(&p, 0.0) - left - line(12.0)).abs() < 0.03, "{} {left} {own}", lh(&p, 0.0));
        // Under 100% it is formatted, and as high as its mark: the East Asian face, spread
        p.line_spacing = 0.9;
        let mark = font::odf_line_pt(Some(&ja.name), 12.0, true).unwrap();
        assert!((lh(&p, 0.0) - mark * 0.9).abs() < 0.03, "{} {mark}", lh(&p, 0.0));
        // A paragraph with a space in it is a line of text: its whole height is spread
        let mut p = para(" ", &latin.name, 12.0);
        let one = lh(&p, 0.0);
        p.line_spacing = 2.0;
        assert!((lh(&p, 0.0) - one * 2.0).abs() < 0.1);
    }

    /// The widest line at the edge of a row moves the text of every cell of the row, the covered
    /// cells count with the lines of their own, and the line below a merged cell counts at the end
    /// of its first row (LibreOffice 26.8.3.1)
    #[test]
    fn the_lines_of_a_row_move_all_its_cells() {
        use crate::{CellBorders, Cellbox, Table, TableBorders, VMerge};
        let line = |pt: f32| (pt > 0.0).then_some(true);
        let cell = |top: f32, bottom: f32| Cellbox {
            paragraphs: vec![Paragraph { line_pt: Some((15.0, true)), ..para("a", "x", 10.0) }],
            borders: CellBorders { top: line(top), top_pt: top, bottom: line(bottom), bottom_pt: bottom, ..Default::default() },
            mar_mm: Some([0.0; 4]),
            ..Default::default()
        };
        let merged = |c: Cellbox| Cellbox { v_merge: VMerge::Start, ..c };
        let covered = |r: Option<[f32; 2]>| Cellbox { v_merge: VMerge::Continue, covered_rules_pt: r, ..cell(0.0, 0.0) };
        // The tops of the text of the second column, from the first line on, in points, and where
        // the table ends
        let tops = |left: [Cellbox; 3], valign: book::VAlign| -> Vec<i32> {
            let rows = left.into_iter().map(|c| vec![c, Cellbox { valign, ..cell(0.0, 0.0) }]).collect();
            let table = Table { rows, borders: TableBorders::none_of(), ..Default::default() };
            let mut d = odt(&[]);
            d.blocks = vec![Block::Table(table), Block::Para(Paragraph { line_pt: Some((15.0, true)), ..para("b", "x", 10.0) })];
            let data = font::load(font::for_text(None, "abc".chars()).expect("a font").0).expect("the font file");
            let s = layout(&d, &Metrics::new(&data).expect("metrics"), &FRAME);
            let at = |l: &crate::Line| (l.y_mm / MM).round() as i32;
            let first = s.lines.iter().map(at).min().unwrap();
            s.lines.iter().filter(|l| l.cell.is_none_or(|c| c.2 == 1)).map(|l| at(l) - first).collect()
        };
        let top = book::VAlign::Top;
        assert_eq!(tops([cell(0.0, 0.0), cell(3.0, 0.0), cell(0.0, 0.0)], top), [0, 18, 33, 48]);
        assert_eq!(tops([cell(0.0, 0.0), cell(3.0, 0.0), cell(0.0, 0.0)], book::VAlign::Middle), [0, 18, 33, 48]);
        assert_eq!(tops([cell(0.0, 1.0), cell(3.0, 0.0), cell(0.0, 3.0)], top), [0, 18, 33, 51]);
        assert_eq!(tops([merged(cell(0.0, 3.0)), covered(None), covered(None)], top), [0, 18, 33, 48]);
        assert_eq!(tops([merged(cell(0.0, 0.0)), covered(Some([3.0, 0.0])), covered(None)], top), [0, 18, 33, 48]);
        assert_eq!(tops([merged(cell(0.0, 0.0)), covered(None), covered(Some([0.0, 3.0]))], top), [0, 15, 30, 48]);
    }

    /// The last row of a merged cell takes the height its text lacks, and none does when the height
    /// of that row is fixed (LibreOffice 26.8.3.1; Word spreads it over the rows)
    #[test]
    fn the_last_row_of_a_merged_cell_of_an_odt_grows() {
        use crate::{Cellbox, Table, TableBorders, VMerge};
        let line = || Paragraph { line_pt: Some((15.0, true)), ..para("a", "x", 10.0) };
        let cell = |lines: usize, v_merge: VMerge| Cellbox { paragraphs: vec![line(); lines], mar_mm: Some([0.0; 4]), v_merge, ..Default::default() };
        let data = font::load(font::for_text(None, "abc".chars()).expect("a font").0).expect("the font file");
        let m = Metrics::new(&data).expect("metrics");
        // The heights of three rows; a cell of `lines` lines spans them, a second one the last two
        let rows = |odf: bool, lines: usize, second: usize, fixed: bool| -> Vec<i32> {
            let v = |k: usize| if k == 0 { VMerge::Start } else { VMerge::Continue };
            let rows = (0..3)
                .map(|k| {
                    let two = if k == 0 { cell(1, VMerge::None) } else { cell(if k == 1 { second } else { 1 }, v(k - 1)) };
                    vec![cell(if k == 0 { lines } else { 1 }, v(k)), two, cell(1, VMerge::None)]
                })
                .collect();
            let table = Table { rows, borders: TableBorders::none_of(), row_mm: vec![0.0, 0.0, 15.0 * MM], row_exact: vec![false, false, fixed], ..Default::default() };
            let d = Document { odf_source: odf, blocks: vec![Block::Table(table)], ..Default::default() };
            let s = layout(&d, &m, &FRAME);
            (0..3).map(|k| (s.cell_boxes.iter().find(|b| b.row == k && b.col == 2).unwrap().h_mm / MM).round() as i32).collect()
        };
        assert_eq!(rows(true, 6, 1, false), [15, 15, 60]);
        assert_eq!(rows(true, 6, 5, false), [15, 15, 60]);
        assert_eq!(rows(true, 6, 1, true), [15, 15, 15]);
        assert_eq!(rows(false, 6, 1, false), [30, 30, 30]);
    }

    /// Four rows of a stated height, as LibreOffice 26.8.3.1 sets them (2026-12-26): a fixed height
    /// holds the line and the padding above the text, a least height does not, the line below the
    /// row above is no reason to grow, and the padding below comes on top of both
    #[test]
    fn the_stated_height_of_a_row_of_an_odt() {
        use crate::{CellBorders, Cellbox, Table, TableBorders};
        let data = font::load(font::for_text(None, "abc".chars()).expect("a font").0).expect("the font file");
        let m = Metrics::new(&data).expect("metrics");
        let small = || Paragraph { line_pt: Some((4.0, true)), ..para("a", "x", 3.0) };
        // The height of the table in points, with 5mm rows (14.15pt after the rounding)
        let high = |fixed: bool, top: f32, bottom: f32, pad: [f32; 2]| -> f32 {
            let line = |pt: f32| Some(pt > 0.0);
            let cell = || Cellbox {
                paragraphs: vec![small()],
                borders: CellBorders { top: line(top), top_pt: top, bottom: line(bottom), bottom_pt: bottom, ..Default::default() },
                mar_mm: Some([pad[0] * MM, 0.0, pad[1] * MM, 0.0]),
                ..Default::default()
            };
            let table = Table { rows: (0..4).map(|_| vec![cell()]).collect(), borders: TableBorders::none_of(), row_mm: vec![5.0; 4], row_exact: vec![fixed; 4], ..Default::default() };
            let mut d = odt(&[]);
            let mark = |t: &str| Block::Para(Paragraph { line_pt: Some((15.0, true)), ..para(t, "x", 10.0) });
            d.blocks = vec![mark("b"), Block::Table(table), mark("c")];
            let s = layout(&d, &m, &FRAME);
            let y = |c: char| s.lines.iter().find(|l| l.cells.first().is_some_and(|x| x.ch == c)).map(|l| l.y_mm / MM).unwrap();
            y('c') - y('b') - 15.0
        };
        let is = |v: f32, want: f32| assert!((v - want).abs() < 0.12, "{v} {want}");
        is(high(true, 0.0, 0.0, [0.0; 2]), 56.6);
        is(high(true, 3.0, 0.0, [5.65, 0.0]), 56.6);
        is(high(true, 3.0, 3.0, [0.0; 2]), 59.6);
        is(high(true, 0.0, 0.0, [0.0, 5.65]), 79.2);
        is(high(false, 3.0, 0.0, [0.0; 2]), 68.6);
        is(high(false, 0.0, 3.0, [0.0; 2]), 59.6);
        is(high(false, 3.0, 0.0, [0.0, 5.65]), 91.2);
        is(high(false, 0.0, 0.0, [5.65, 5.65]), 101.8);
    }

    /// The empty paragraph that held a floating table has a line of its own in an odt (it stands
    /// beside the table in a docx and takes no room)
    #[test]
    fn the_empty_paragraph_after_a_floating_table_takes_a_line_in_an_odt() {
        use crate::{Cellbox, Table};
        let data = font::load(font::for_text(None, "abc".chars()).expect("a font").0).expect("the font file");
        let m = Metrics::new(&data).expect("metrics");
        let line = |t: &str| Paragraph { line_pt: Some((15.0, true)), ..para(t, "x", 10.0) };
        let below = |odf: bool, held: bool| -> f32 {
            let table = Table { rows: vec![vec![Cellbox { paragraphs: vec![line("t")], ..Default::default() }]], float_y_mm: Some(0.0), ..Default::default() };
            let mut blocks = vec![Block::Table(table)];
            blocks.extend(held.then(|| Block::Para(line(""))));
            blocks.push(Block::Para(line("c")));
            let d = Document { odf_source: odf, blocks, ..Default::default() };
            let s = layout(&d, &m, &FRAME);
            s.lines.iter().find(|l| l.cells.first().is_some_and(|x| x.ch == 'c')).map(|l| l.y_mm / MM).unwrap()
        };
        assert!((below(true, true) - below(true, false) - 15.0).abs() < 0.05, "{} {}", below(true, true), below(true, false));
        assert!((below(false, true) - below(false, false)).abs() < 0.05);
    }

    /// An empty paragraph under a drawing, one behind the text too, is as high as its mark
    /// (LibreOffice 26.8.3.1): in the body before and after the anchor, and in a table cell; not on
    /// the next page, and not beside a drawing in the margin
    #[test]
    fn a_drawing_over_an_empty_paragraph_makes_it_as_high_as_its_mark() {
        use crate::{Cellbox, Table, TableBorders};
        let (ja, _) = font::for_text(None, "漢字".chars()).expect("a Japanese font");
        let (latin, _) = font::for_text(None, "abc".chars()).expect("a font");
        let _r = line_rules(&odt(&[]));
        let pt = |face: &str| font::odf_line_pt(Some(face), 12.0, true);
        let high = pt(&ja.name).unwrap();
        // (a Western face of another height; a machine without one has nothing to tell apart)
        let Some((west, low)) = ["Liberation Serif", "DejaVu Sans", "Times New Roman", "Arial"].into_iter().filter_map(|f| Some((f, pt(f)?))).find(|(_, h)| (h - high).abs() > 0.5) else { return };
        let bare = || Paragraph { odf_empty_face: Some(west.to_string()), ..para("", &ja.name, 12.0) };
        let mark = |t: &str| Paragraph { line_pt: Some((15.0, true)), ..para(t, &latin.name, 10.0) };
        // (a drawing from the left of the paper `w` mm wide, over the whole height of the page)
        let anchor = |w: f32| {
            let emu = |mm: f32| (mm * 36000.0) as i64;
            format!("<w:drawing><wp:anchor distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\" behindDoc=\"1\"><wp:positionH relativeFrom=\"page\"><wp:posOffset>0</wp:posOffset></wp:positionH><wp:positionV relativeFrom=\"page\"><wp:posOffset>0</wp:posOffset></wp:positionV><wp:extent cx=\"{}\" cy=\"{}\"/><wp:wrapNone/></wp:anchor></w:drawing>", emu(w), emu(297.0))
        };
        let data = font::load(font::for_text(None, "abc".chars()).expect("a font").0).expect("the font file");
        let m = Metrics::new(&data).expect("metrics");
        let heights = |w: Option<f32>| -> Vec<f32> {
            let mut held = mark("c");
            held.anchors = w.map(anchor).into_iter().collect();
            let table = Table { rows: vec![vec![Cellbox { paragraphs: vec![bare(), mark("t")], mar_mm: Some([0.0; 4]), ..Default::default() }]], borders: TableBorders::none_of(), ..Default::default() };
            let far = Paragraph { page_break_before: true, ..mark("f") };
            let blocks = vec![mark("a"), bare(), mark("b"), held, bare(), mark("d")].into_iter().map(Block::Para).chain([Block::Table(table), Block::Para(far), Block::Para(bare()), Block::Para(mark("g"))]).collect();
            let d = Document { odf_source: true, page: Some(PageSetup::default()), blocks, ..Default::default() };
            let s = layout(&d, &m, &FRAME);
            let y = |c: char| s.lines.iter().find(|l| l.cells.first().is_some_and(|x| x.ch == c)).map(|l| (l.y_mm + l.dip_mm) / MM).unwrap();
            vec![y('b') - y('a') - 15.0, y('d') - y('c') - 15.0, y('t') - y('d') - 15.0, y('g') - y('f') - 15.0]
        };
        let is = |v: Vec<f32>, want: [f32; 4]| assert!(v.iter().zip(want).all(|(a, b)| (a - b).abs() < 0.2), "{v:?} {want:?}");
        is(heights(None), [low; 4]);
        is(heights(Some(5.0)), [low; 4]);
        is(heights(Some(210.0)), [high, high, high, low]);
    }

    /// The letters of a table cell of an odt stand as far below the top of their line as those of
    /// the body do: under a spacing of 75% at 80% of the line, with several faces at the largest
    /// ascent of the line
    #[test]
    fn the_letters_of_a_cell_stand_as_in_the_body() {
        use crate::{Cellbox, Table, TableBorders};
        let (ja, _) = font::for_text(None, "漢字".chars()).expect("a Japanese font");
        let data = font::load(ja).expect("the font file");
        let m = Metrics::new(&data).expect("metrics");
        for spacing in [0.75, 1.0, 1.5] {
            let mut p = para("a", &ja.name, 8.0);
            p.runs.push(para("漢", &ja.name, 16.0).runs.remove(0));
            p.line_spacing = spacing;
            let cell = Cellbox { paragraphs: vec![p.clone()], mar_mm: Some([0.0; 4]), ..Default::default() };
            let table = Table { rows: vec![vec![cell]], borders: TableBorders::none_of(), ..Default::default() };
            let at = |b: Block| {
                let mut d = odt(&[]);
                d.blocks = vec![b];
                let s = layout(&d, &m, &FRAME);
                (s.lines[0].y_mm, s.lines[0].dip_mm)
            };
            let (body, cell) = (at(Block::Para(p)), at(Block::Table(table)));
            assert!((body.0 - cell.0).abs() < 0.01 && (body.1 - cell.1).abs() < 0.01, "{spacing}: {body:?} {cell:?}");
        }
    }

    fn odt_lines(d: &mut Document, p: Paragraph, pt: f32) -> Vec<Vec<crate::Cell>> {
        let data = font::load(font::for_text(None, "漢字".chars()).expect("a Japanese font").0).expect("the font file");
        let m = Metrics::new(&data).expect("metrics");
        d.blocks = vec![Block::Para(p)];
        let frame = Frame { measure_mm: pt * MM, ..FRAME };
        layout(d, &m, &frame).lines.iter().map(|l| l.cells.to_vec()).collect()
    }

    fn widths_of_spaces(line: &[crate::Cell]) -> Vec<f32> {
        line.iter().filter(|c| c.ch == ' ').map(|c| (c.w_mm / MM * 100.0).round() / 100.0).collect()
    }

    /// `BalanceSpacesAndIdeographicSpaces`: a space of an odt is half an em wide but between two
    /// characters of one Western word
    #[test]
    fn spaces_of_an_odt_are_half_an_em_wide() {
        let Some(latin) = font::list().iter().find(|f| f.regular && f.latin && !f.han) else { return };
        let face = latin.name.as_str();
        let mut on = odt(&["BalanceSpacesAndIdeographicSpaces"]);
        let natural = widths_of_spaces(&odt_lines(&mut odt(&[]), para("a b", face, 12.0), 400.0)[0])[0];
        assert!((natural - 6.0).abs() > 0.3, "the face tells the two apart: {natural}");
        for (text, want) in [("a b", vec![natural]), ("a  b", vec![6.0, 6.0]), ("漢 b", vec![6.0]), ("漢 字", vec![6.0]), ("a b  c", vec![natural, 6.0, 6.0])] {
            let got = widths_of_spaces(&odt_lines(&mut on, para(text, face, 12.0), 400.0)[0]);
            assert!(got.len() == want.len() && got.iter().zip(&want).all(|(a, b)| (a - b).abs() < 0.02), "{text:?}: {got:?} {want:?}");
        }
        // Two looks: the space at the edge is wide
        let mut p = para("a ", face, 12.0);
        let mut r = p.runs[0].clone();
        r.text = "b".into();
        r.fmt.bold = true;
        p.runs.push(r);
        assert_eq!(widths_of_spaces(&odt_lines(&mut on, p, 400.0)[0]), [6.0]);
    }

    /// `JustifyLinesWithShrinking`: a justified line takes one more character when its spaces can
    /// give the room, and the line then ends at the margin
    #[test]
    fn the_spaces_of_a_justified_line_of_an_odt_shrink() {
        let (ja, _) = font::for_text(None, "漢字".chars()).expect("a Japanese font");
        let mut p = para("重要 経済 安保護活用法基盤情報国際対策", &ja.name, 12.0);
        p.align = Align::Justify;
        let sets = ["BalanceSpacesAndIdeographicSpaces", "JustifyLinesWithShrinking"];
        let count = |settings: &[&str], p: &Paragraph, pt: f32| odt_lines(&mut odt(settings), p.clone(), pt)[0].iter().filter(|c| c.ch != ' ').count();
        // Ten characters and two spaces of 6pt are 132pt: half of the spaces (6pt) may go
        assert_eq!((count(&sets, &p, 132.5), count(&sets, &p, 126.5), count(&sets, &p, 125.0)), (10, 10, 9));
        assert_eq!(count(&sets[..1], &p, 126.5), 9);
        let line = &odt_lines(&mut odt(&sets), p.clone(), 126.5)[0];
        let end = line.last().unwrap();
        assert!(((end.x_mm + end.w_mm - line[0].x_mm) / MM - 126.5).abs() < 0.1, "{}", (end.x_mm + end.w_mm) / MM);
        p.align = Align::Left;
        assert_eq!(count(&sets, &p, 126.5), 9);
    }

    /// The room of a justified line of an odt goes to the spaces and between East Asian
    /// characters, not into the Western words
    #[test]
    fn western_words_of_a_justified_odt_line_stay_together() {
        let (ja, _) = font::for_text(None, "漢字".chars()).expect("a Japanese font");
        let mut p = para("重要abc経済安保護活用法基盤情報国際対策", &ja.name, 12.0);
        p.align = Align::Justify;
        let line = &odt_lines(&mut odt(&[]), p, 130.0)[0];
        let gap = |i: usize| (line[i + 1].x_mm - line[i].x_mm - line[i].w_mm) / MM;
        let at = line.iter().position(|c| c.ch == 'a').unwrap();
        assert!(gap(at).abs() < 0.01 && gap(at + 1).abs() < 0.01, "{} {}", gap(at), gap(at + 1));
        assert!(gap(0) > 0.1 && (gap(0) - gap(at + 2)).abs() < 0.1, "{} {}", gap(0), gap(at + 2));
    }

    /// A superscript of an odt is 58% of the size and keeps the top of the line
    #[test]
    fn a_superscript_of_an_odt_is_58_percent() {
        let (ja, _) = font::for_text(None, "漢字".chars()).expect("a Japanese font");
        let mut p = para("注", &ja.name, 20.0);
        let mut r = p.runs[0].clone();
        r.fmt.superscript = true;
        p.runs.push(r.clone());
        r.fmt.superscript = false;
        r.fmt.subscript = true;
        p.runs.push(r);
        let line = &odt_lines(&mut odt(&[]), p, 400.0)[0];
        assert!((line[1].size_pt - 11.6).abs() < 0.01 && (line[2].size_pt - 11.6).abs() < 0.01);
        let (up, down) = (line[1].fmt.rise_pt.unwrap(), line[2].fmt.rise_pt.unwrap());
        assert!(up > 5.0 && down < -0.5 && line[0].fmt.rise_pt.is_none(), "{up} {down}");
    }

    /// The spaces after a line break in the paragraph were typed there
    #[test]
    fn spaces_after_a_line_break_stay() {
        let (ja, _) = font::for_text(None, "漢字".chars()).expect("a Japanese font");
        for mut d in [odt(&[]), Document::default()] {
            let lines = odt_lines(&mut d, para("重要\n  経済", &ja.name, 12.0), 400.0);
            assert_eq!(lines[1].iter().filter(|c| c.ch == ' ').count(), 2);
        }
    }

    /// The number of a page number field is a piece of its own: the spaces beside it are wide
    #[test]
    fn spaces_beside_a_page_number_of_an_odt_are_wide() {
        let Some(latin) = font::list().iter().find(|f| f.regular && f.latin && !f.han) else { return };
        let data = font::load(latin).expect("the font file");
        let m = Metrics::new(&data).expect("metrics");
        let blocks = [Block::Para(para(&format!("- {} -", crate::PAGE_MARK), &latin.name, 12.0))];
        let d = odt(&["BalanceSpacesAndIdeographicSpaces"]);
        let s = crate::layout::layout_text_box(&blocks, &m, 100.0, 12.0, Some(&d), "12", "20");
        let line = s.lines[0].cells.to_vec();
        assert_eq!(line.iter().map(|c| c.ch).collect::<String>(), "- 12 -");
        assert_eq!(widths_of_spaces(&line), [6.0, 6.0]);
    }

    /// An empty paragraph that LibreOffice does not format is as high as the Western face
    #[test]
    fn an_empty_paragraph_has_the_height_of_the_western_face() {
        let (ja, _) = font::for_text(None, "漢字".chars()).expect("a Japanese font");
        let Some(latin) = font::list().iter().find(|f| f.regular && f.latin && !f.han) else { return };
        let _r = line_rules(&odt(&["MsWordCompGridMetrics"]));
        let high = |name: &str| font::odf_line_pt(Some(name), 10.0, true).unwrap();
        let mut p = para("", &ja.name, 10.0);
        p.odf_empty_face = Some(latin.name.clone());
        let lh = |p: &Paragraph| lh_of(p, &FRAME, 10.5, None, 0.0) / MM;
        assert!((lh(&p) - high(&latin.name)).abs() < 0.02);
        p.align = Align::Justify;
        assert!((lh(&p) - high(&ja.name)).abs() < 0.02);
    }

    fn baselines(paras: Vec<Paragraph>, squared: bool) -> Vec<f32> {
        let data = font::load(font::for_text(None, "漢字".chars()).expect("a Japanese font").0).expect("the font file");
        let m = Metrics::new(&data).expect("metrics");
        let mut d = odt(&["MsWordCompGridMetrics"]);
        d.odf_grid_squared = squared;
        d.page = Some(PageSetup { line_pitch_pt: 18.0, ..Default::default() });
        d.blocks = paras.into_iter().map(Block::Para).collect();
        layout(&d, &m, &FRAME).lines.iter().map(|l| l.y_mm / MM).collect()
    }

    /// The last line of a paragraph on the grid keeps only the part over 100% of its own height;
    /// in squared mode the next paragraph starts on the grid again
    #[test]
    fn paragraphs_start_on_the_grid_in_squared_mode_only() {
        let (ja, _) = font::for_text(None, "漢字".chars()).expect("a Japanese font");
        let natural = { let _r = line_rules(&odt(&[])); font::odf_line_pt(Some(&ja.name), 10.5, true).unwrap() };
        let one = || para("漢", &ja.name, 10.5);
        let mut half = one();
        half.line_spacing = 1.5;
        let mut after = one();
        after.space_before_pt = 5.0;
        let y = baselines(vec![one(), half.clone(), one(), after.clone(), one()], false);
        let want = [18.0, 18.0 + 0.5 * natural, 23.0, 18.0];
        for (k, w) in want.iter().enumerate() {
            assert!((y[k + 1] - y[k] - w).abs() < 0.05, "line {k}: {} for {w}", y[k + 1] - y[k]);
        }
        let y = baselines(vec![one(), half, one(), after, one()], true);
        for (k, w) in [18.0, 36.0, 36.0, 18.0].iter().enumerate() {
            assert!((y[k + 1] - y[k] - w).abs() < 0.05, "squared, line {k}: {} for {w}", y[k + 1] - y[k]);
        }
    }

    /// A break at the end of a paragraph is followed by an empty line as high as the mark, and each
    /// line is as high as the faces in it
    #[test]
    fn a_break_at_the_end_leaves_an_empty_line() {
        let (ja, _) = font::for_text(None, "漢字".chars()).expect("a Japanese font");
        let one = || para("漢", &ja.name, 10.0);
        let mut p = para("漢\n", &ja.name, 20.0);
        p.mark = Some(Box::new(Run { text: String::new(), ..one().runs[0].clone() }));
        p.line_pt = None;
        let mut mixed = para("漢\n", &ja.name, 20.0);
        mixed.runs.push(one().runs[0].clone());
        let y = |d: &[Paragraph]| {
            let data = font::load(ja).expect("the font file");
            let m = Metrics::new(&data).expect("metrics");
            let mut doc = odt(&["MsWordCompGridMetrics"]);
            doc.blocks = d.iter().cloned().map(Block::Para).collect();
            layout(&doc, &m, &FRAME)
        };
        let high = { let _r = line_rules(&odt(&["MsWordCompGridMetrics"])); |pt: f32| font::odf_line_pt(Some(&ja.name), pt, false) };
        let _r = line_rules(&odt(&["MsWordCompGridMetrics"]));
        let mark = font::odf_line_pt(Some(&ja.name), 10.0, true).unwrap();
        let big = high(20.0).unwrap();
        for (d, small) in [(vec![p, one()], mark), (vec![mixed, one()], high(10.0).unwrap())] {
            let s = y(&d);
            assert_eq!(s.lines.len(), 3);
            assert!(((s.lines[2].y_mm - s.lines[0].y_mm) / MM - big - small).abs() < 0.05, "{} for {}", (s.lines[2].y_mm - s.lines[0].y_mm) / MM, big + small);
            assert_eq!(s.lines[1].byte0, "漢\n".len(), "the caret after the break stands in the new line");
        }
    }

    /// A line that ends with a break in a justified paragraph is spread only when the document says so
    #[test]
    fn a_line_that_ends_with_a_break_is_spread_by_the_setting() {
        let (ja, _) = font::for_text(None, "漢字".chars()).expect("a Japanese font");
        let data = font::load(ja).expect("the font file");
        let m = Metrics::new(&data).expect("metrics");
        let mut p = para("漢字\n漢", &ja.name, 10.0);
        p.align = Align::Justify;
        for (spread, want) in [(false, 10.0 * MM), (true, FRAME.measure_mm - 10.0 * MM)] {
            let mut d = Document { blocks: vec![Block::Para(p.clone())], ..Default::default() };
            d.kinsoku_rules.spread_at_break = spread;
            let s = layout(&d, &m, &FRAME);
            assert!((s.lines[0].cells[1].x_mm - want).abs() < 0.1, "{} for {want}", s.lines[0].cells[1].x_mm);
        }
    }

    /// Spaces and tabs give a line no height when the file says so
    #[test]
    fn blanks_do_not_count_for_the_line_when_the_file_says_so() {
        assert!(no_line_height("") && !no_line_height("\u{3000}"));
        let _r = line_rules(&odt(&["IgnoreTabsAndBlanksForLineCalculation"]));
        assert!(no_line_height("\u{3000}\t ") && !no_line_height(" a"));
    }
}

/// The tables inside cells have a number each, also in different cells of one table and two deep
#[test]
fn every_table_inside_cells_has_its_own_number() {
    let first = usize::MAX / 2;
    let mut all = std::collections::HashSet::new();
    for body in 0..40 {
        for n in 1..=100 {
            let inside = crate::layout::nested_table_no(body, n);
            assert!(inside >= first && all.insert(inside), "{body} {n}");
            for k in 1..=3 {
                let deeper = crate::layout::nested_table_no(inside, k);
                assert!(deeper >= first && all.insert(deeper), "{body} {n} {k}");
            }
        }
    }
}

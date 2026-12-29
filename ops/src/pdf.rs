//! **PDF を作る — アプリが動いていなくても。**
//!
//! 2026-08-27 発注者「エンジンで pdf をつくるところまで」「共通エンジンに
//! 組み込む」「マクロで使えるようにして」。
//!
//! これまで PDF を作れたのは動いているアプリだけでした。[`crate::Host`] の
//! `to_pdf` を実装しているのが `calc` だけだったからです。組む所も紙にする
//! 所もエンジンに在ったのに、**その2つを繋ぐ道がアプリの中にしか無い**、
//! という形でした。
//!
//! ここはその道を操作の言葉の側に置いた物です。マクロからも、Python の口
//! からも、アプリの画面からも、**同じ1本**を通ります。
//!
//! # openpyxl にも python-docx にも無い
//!
//! 本家は PDF を作れません(別のソフトを呼ぶしかありません)。こちらは
//! 組版のエンジンを持っているので、**そのまま紙にできます**。

use std::path::Path;

/// **文書を PDF にする。**
///
/// テンプレートを渡すと見た目を合成してから組みます(渡さなければ同梱の
/// 既定)。行の高さも段組みもエンジンの1つを見るので、**画面で開いた紙面と
/// 同じ物**が出ます。
pub fn doc(
    d: &typeset::Document,
    theme: Option<&typeset::theme::Theme>,
    to: &Path,
) -> Result<(), String> {
    // **書けてから置き替えます。** 途中で落ちても元の PDF が残ります
    typeset::atomic::save(to, |f| paper::doc_to_pdf(d, theme, f))
}

/// **ブックを1つの PDF にする。** 頁番号はブック通しです。
///
/// 見えないシート(hidden)は刷りません — 画面と同じです。
/// 返りは切れた列の数の合計で、0 でなければ紙からはみ出しています。
pub fn book(b: &book::Book, to: &Path) -> Result<u32, String> {
    let sheets = printed_sheets(b)?;
    let fonts = book_faces(b)?;
    let mut cut = 0;
    typeset::atomic::save(to, |f| {
        cut = paper::grid::book_to_pdf_fonts(&sheets, &fonts, f)?;
        Ok(())
    })?;
    Ok(cut)
}

/// **The pages of a book as its PDF prints them**, with the fonts they name
/// by number and the first sheet's paper (width, height in mm): for a
/// screen that shows a workbook as its pages (docs/design/template-merge.ja.adoc)
#[allow(clippy::type_complexity)]
pub fn book_pages(b: &book::Book) -> Result<(Vec<paper::pdfw::Leaf>, Vec<(String, Vec<u8>)>, (f32, f32)), String> {
    let sheets = printed_sheets(b)?;
    let fonts = book_faces(b)?;
    let leaves = paper::grid::book_leaves_fonts(&sheets, &fonts, &[])?;
    let first = sheets[0].1;
    Ok((leaves, fonts, (first.width_mm, first.height_mm)))
}

/// The fonts a book prints with, read: the names and the bytes that
/// [`paper::grid::book_to_pdf_pages`] and [`paper::grid::book_leaves_fonts`] take
pub fn book_faces(b: &book::Book) -> Result<Vec<(String, Vec<u8>)>, String> {
    Ok(book_fonts(b)?
        .into_iter()
        .filter_map(|(the_name, fam)| typeset::font::load(fam).ok().map(|d| (the_name, d)))
        .collect())
}

/// The sheets a book prints (the hidden ones are left out), each with its
/// paper and print setup.
pub(crate) fn printed_sheets(
    b: &book::Book,
) -> Result<Vec<(&book::Sheet, paper::Paper, paper::grid::PrintSetup)>, String> {
    let sheets: Vec<(&book::Sheet, paper::Paper, paper::grid::PrintSetup)> = b
        .sheets
        .iter()
        .filter(|s| !s.hidden)
        .map(|s| (s, paper_of(s), setup_of(s, b)))
        .collect();
    if sheets.is_empty() {
        return Err("刷るシートがありません(全部隠れています)".into());
    }
    Ok(sheets)
}

/// **The fonts a book is set in**, as (the name cells use, the face on this
/// machine). The first has no name: it is the face every character of the
/// book can be set in, for cells that name none and characters a named
/// face lacks.
pub(crate) fn book_fonts(
    b: &book::Book,
) -> Result<Vec<(String, &'static typeset::font::Family)>, String> {
    // **セルが名指しした書体を集めて渡します**(2026-08-31。Fable の指摘2)。
    // 前は1本しか埋められず、明朝のセルもゴシックのセルも同じ書体で出ていました。
    // 機械に無い書体は置き替えます(`for_document` が系統を保ちます)
    let mut fonts: Vec<(String, &'static typeset::font::Family)> =
        vec![("".into(), crate::book_family(b)?)];
    // The default font may be one that cannot set the book's Japanese
    // (Cambria is replaced by Caladea, which has no kana). The first face is
    // then a Japanese one, and the half-width letters keep the default's own
    // face as LibreOffice draws them: "M-2026-001" in Caladea beside the
    // Japanese in another face (2026-10-17)
    if let Some((want, _)) = b.default_font.as_ref().filter(|(n, _)| !n.is_empty()) {
        if let Ok((named, _)) = typeset::font::for_document(Some(want)) {
            if named.name != fonts[0].1.name {
                fonts.push((paper::grid::HALF_WIDTH_MARK.to_string(), named));
            }
        }
    }
    let mut looked: std::collections::BTreeSet<String> = Default::default();
    for s in &b.sheets {
        // Cells, rich text runs, and the text in shapes (text boxes)
        let name_list = s.cells.values().filter_map(|c| c.fmt.font.clone())
            .chain(s.rich_runs.values().flatten().filter_map(|r| r.font.clone()))
            .chain(s.data.iter().flat_map(|d| (0..d.cols()).filter_map(|c| d.format(c).and_then(|f| f.font.clone()))))
            .chain(s.shapes.iter().chain(s.shapes_new.iter()).flat_map(|sp| {
                sp.text_fmt.font.clone().into_iter()
                    .chain(sp.rich().unwrap_or(&[]).iter().flat_map(|p| p.runs.iter()).filter_map(|r| r.font.clone()))
            }));
        for the_name in name_list {
            if !looked.insert(the_name.clone()) {
                continue;
            }
            if let Ok((fam, _)) = typeset::font::for_document(Some(&the_name)) {
                fonts.push((the_name.clone(), fam));
            }
            // **半角だけ別の書体で組む書体**(ＭＳ Ｐ明朝など)は、もう1本
            // 足します(2026-08-31 発注者)。名前の後ろに印を付けて分けます —
            // 紙の側がその印で引きます
            if let Some(fam) = typeset::font::half_width_stand_in(&the_name) {
                fonts.push((format!("{the_name}{}", paper::grid::HALF_WIDTH_MARK), fam));
            }
        }
    }
    for (the_name, looks) in styled_text(b) {
        for (bold, italic) in looks {
            for the_name in [the_name.clone(), format!("{the_name}{}", paper::grid::HALF_WIDTH_MARK)] {
                let Some(fam) = fonts.iter().find(|(n, _)| *n == the_name).map(|f| f.1) else { continue };
                let face = typeset::font::face_for_weight(&fam.name, bold, italic);
                // (the faces of a family may all have its name)
                if let Some(face) = face.filter(|f| f.bold || f.italic) {
                    fonts.push((typeset::font::weight_name(&the_name, bold, italic), face));
                }
            }
        }
    }
    // The text of a shape is set in the bold and italic faces of its families: the layout
    // measures a run in the face the list holds for it (`paper::grid::face_advance_in`)
    if let Some(f) = crate::shape_family(b) {
        fonts.push((paper::grid::SHAPE_FACE.to_string(), f));
    }
    let default = b.default_font.as_ref().map(|(n, _)| n.clone()).filter(|n| !n.is_empty());
    for sp in b.sheets.iter().flat_map(|s| s.shapes.iter().chain(s.shapes_new.iter())) {
        for r in sp.paras_or_plain().iter().flat_map(|p| p.runs.iter()) {
            let l = book::RunLook::of(&sp.text_fmt, r);
            let Some(the_name) = l.font.or_else(|| default.clone()) else { continue };
            let Ok((fam, _)) = typeset::font::for_document(Some(&the_name)) else { continue };
            for (n, f) in [(the_name.clone(), Some(fam)),
                           (typeset::font::weight_name(&the_name, l.bold, l.italic),
                            typeset::font::face_for_weight(&fam.name, l.bold, l.italic))] {
                if let Some(f) = f.filter(|_| !fonts.iter().any(|(x, _)| *x == n)) {
                    fonts.push((n, f));
                }
            }
        }
    }
    Ok(fonts)
}

/// The fonts that cells name (empty: the default font) with the bold and italic looks their text
/// has: of the cell, of its runs, and bold where a table style or a rule can make it bold
fn styled_text(b: &book::Book) -> std::collections::BTreeMap<String, std::collections::BTreeSet<(bool, bool)>> {
    let mut found: std::collections::BTreeMap<String, std::collections::BTreeSet<(bool, bool)>> = Default::default();
    let mut add = |the_name: Option<&str>, look: (bool, bool)| {
        if look != (false, false) {
            let the_name = the_name.unwrap_or("");
            match found.get_mut(the_name) {
                Some(l) => { l.insert(look); }
                None => { found.insert(the_name.to_string(), [look].into()); }
            }
        }
    };
    for s in b.sheets.iter().filter(|s| !s.hidden) {
        let edges = [&s.header, &s.footer, &s.header_first, &s.footer_first, &s.header_even, &s.footer_even];
        if edges.into_iter().flatten().any(|t| ["&B", "bold", "Bold", "太字"].iter().any(|m| t.contains(m))) {
            add(None, (true, false));
        }
        let made_bold = !s.tables.is_empty() || s.cond.iter().any(|r| r.look.bold == Some(true));
        for (p, c) in s.cells.iter().filter(|(_, c)| !c.value.is_empty()) {
            let f = &c.fmt;
            add(f.font.as_deref(), (f.bold, f.italic));
            if made_bold {
                add(f.font.as_deref(), (true, f.italic));
            }
            for r in s.rich_runs.get(p).into_iter().flatten() {
                add(r.font.as_deref().or(f.font.as_deref()), (r.bold.unwrap_or(f.bold), r.italic.unwrap_or(f.italic)));
            }
        }
        for f in s.data.iter().flat_map(|d| (0..d.cols()).filter_map(|c| d.format(c))) {
            add(f.font.as_deref(), (f.bold, f.italic));
            add(f.font.as_deref(), (true, f.italic));
        }
    }
    found
}

/// シートの紙の設定。**シートごとに効きます**(1冊に縦と横が混ざってよい)
pub(crate) fn paper_of(s: &book::Sheet) -> paper::Paper {
    // 用紙の番号は Excel の決め(ECMA-376 第1部 `ST_PaperSize`)。9 = A4。
    //
    // **12 と 13 は JIS の B です**(2026-09-09)。仕様書は 12 を
    // 「B4 (JIS) 257mm × 364mm」、13 を「B5 (JIS) 182mm × 257mm」と書いて
    // います。前は ISO の B4(250×353)と B5(176×250)を入れていたので、
    // 岐阜労働局の様式(001823803.xlsx)で Excel の 1032×729pt に対して
    // 1001×709pt の紙になり、1枚に入る行が減って紙が増えていました
    let (w, h) = match s.paper_size.unwrap_or(9) {
        8 => (297.0, 420.0),
        11 => (148.0, 210.0),
        12 => (257.0, 364.0),
        13 => (182.0, 257.0),
        1 => (215.9, 279.4),
        5 => (215.9, 355.6),
        _ => (210.0, 297.0),
    };
    let (w, h) = if s.landscape { (h, w) } else { (w, h) };
    // **上下も渡します**(2026-08-30)。前は左だけ渡していて、頁割りが
    // それを上下にも使っていました。上下と左右が違う設定の表では、
    // 2頁目からの本文の頭がずれます
    let (l, _r, t, b) = s.margins_mm.unwrap_or((20.0, 20.0, 20.0, 20.0));
    paper::Paper { width_mm: w, height_mm: h, margin_mm: l, top_mm: t, bottom_mm: b, first_top_mm: None, first_bottom_mm: None, even_top_mm: None, even_bottom_mm: None }
}


/// The print setup of a sheet: its print areas and margins, and the
/// workbook's date system, column-width conversion and default size
pub(crate) fn setup_of(s: &book::Sheet, b: &book::Book) -> paper::grid::PrintSetup {
    let at = b.sheets.iter().position(|x| x.name == s.name);
    paper::grid::PrintSetup {
        areas: s.print_areas.clone(),
        margins_mm: s.margins_mm,
        date1904: b.date1904,
        col_basis: b.col_basis,
        default_pt: default_pt_of(b),
        theme: b.theme.clone(),
        cell_styles: b.cell_style_list(),
        sparklines: at.map(|i| b.sparklines(i)).unwrap_or_default(),
        cond: at.map(|i| b.cond_ready(i, &|_| true)),
        default_font: b.default_font.as_ref().map(|(n, _)| n.clone()).unwrap_or_default(),
        as_libreoffice: b.print_as_libreoffice,
    }
}

/// **大きさを言っていないセルの字の大きさ(pt)。** ブックの標準の書体の
/// 大きさ。無ければ `book::DEFAULT_CELL_PT`
pub(crate) fn default_pt_of(b: &book::Book) -> f32 {
    b.default_font.as_ref().map(|(_, pt)| *pt).filter(|p| *p > 0.0).unwrap_or(book::DEFAULT_CELL_PT)
}



#[cfg(test)]
mod tests {
    /// **用紙の番号 12・13 は JIS の B。**
    ///
    /// ECMA-376 は 12 を「B4 (JIS) 257mm × 364mm」、13 を
    /// 「B5 (JIS) 182mm × 257mm」と決めています。ISO の B4(250×353)を
    /// 入れていたので、岐阜労働局の様式(001823803.xlsx)で Excel より
    /// 紙が 3cm 小さく、1枚に入る行が減っていました(2026-09-09)。
    #[test]
    fn paper_twelve_and_thirteen_are_the_jis_b_sizes() {
        let mut s = book::Sheet::default();
        for (no, w, h) in [(12u32, 257.0, 364.0), (13, 182.0, 257.0), (9, 210.0, 297.0)] {
            s.paper_size = Some(no);
            let p = super::paper_of(&s);
            assert!((p.width_mm - w).abs() < 0.1 && (p.height_mm - h).abs() < 0.1,
                    "用紙 {no} は {w}×{h}mm のはずが {}×{}mm", p.width_mm, p.height_mm);
        }
    }

    /// A bold cell, a bold run and a bold footer are printed in the bold face of their family
    #[test]
    fn bold_text_brings_the_bold_face() {
        let mut b = book::Book::new();
        let faces = |b: &book::Book| super::book_fonts(b).unwrap().into_iter().filter(|(n, _)| n.contains("weight=bold")).map(|f| f.1.bold).collect::<Vec<_>>();
        b.sheets[0].set(book::Pos::new(0, 0), book::Cell::input("見出し"));
        assert!(faces(&b).is_empty());
        let plain = b.clone();
        // A machine without a bold Japanese face has nothing to add
        let family = super::book_fonts(&b).unwrap()[0].1;
        if !typeset::font::face_for_weight(&family.name, true, false).is_some_and(|f| f.bold) {
            return;
        }
        b.sheets[0].cells.get_mut(&book::Pos::new(0, 0)).unwrap().fmt.bold = true;
        assert_eq!(faces(&b), [true]);
        let mut b = plain.clone();
        b.sheets[0].rich_runs.insert(book::Pos::new(0, 0), vec![book::RichRun { text: "見出し".into(), bold: Some(true), ..Default::default() }]);
        assert_eq!(faces(&b), [true]);
        let mut b = plain;
        b.sheets[0].footer = Some("&C&\"-,Bold\"&P".into());
        assert_eq!(faces(&b), [true]);
    }

    /// **アプリが動いていなくても文書が PDF になる。**
    #[test]
    fn a_document_becomes_a_pdf_without_the_app() {
        let d = typeset::adoc::parse("= 請求書\n\n合計は 1,200 円です。\n").expect("読めない");
        let to = std::env::temp_dir().join("ops_pdf_doc.pdf");
        super::doc(&d, None, &to).expect("PDF が出ない");
        let bytes = std::fs::read(&to).expect("置けていない");
        assert!(bytes.starts_with(b"%PDF"), "PDF になっていない");
        let _ = std::fs::remove_file(&to);
    }

    /// **ブックも1つの PDF になる。** openpyxl には無い所です
    #[test]
    fn a_workbook_becomes_one_pdf() {
        let mut b = book::Book::new();
        b.sheets[0].name = "見積".into();
        for (at, v) in [("A1", "品名"), ("B1", "金額"), ("A2", "ボールペン"), ("B2", "1200")] {
            let p = book::Pos::parse(at).expect("番地");
            b.sheets[0].set(p, book::Cell {
                value: book::Value::Text(v.into()),
                ..Default::default()
            });
        }
        let to = std::env::temp_dir().join("ops_pdf_book.pdf");
        let cut = super::book(&b, &to).expect("PDF が出ない");
        assert_eq!(cut, 0, "紙からはみ出した列がある");
        assert!(std::fs::read(&to).expect("置けていない").starts_with(b"%PDF"));
        let _ = std::fs::remove_file(&to);
    }

    /// The text of a shape prints in the faces its runs name, and a Japanese run in a book whose
    /// cells are all Latin still has a face that can set it
    #[test]
    fn the_runs_of_a_shape_print_in_their_own_faces() {
        let mut b = book::Book::new();
        b.default_font = Some(("Calibri".into(), 11.0));
        b.sheets[0].name = "Sheet1".into();
        b.sheets[0].set(book::Pos::new(0, 0), book::Cell { value: book::Value::Text("cell".into()), ..Default::default() });
        let run = |t: &str, bold: bool, font: Option<&str>| book::RichRun {
            text: t.into(), bold: Some(bold), font: font.map(str::to_string), ..Default::default()
        };
        let mut sp = book::SheetShape { kind: "rect".into(), width_px: 400.0, height_px: 80.0, ..Default::default() };
        sp.text_fmt.font = Some("Calibri".into());
        sp.set_paras(vec![book::ShapePara {
            runs: vec![run("Bold ", true, None), run("plain 混在 ", false, None), run("下線", false, Some("MS Mincho"))],
            ..Default::default()
        }]);
        b.sheets[0].shapes_new.push(sp);
        let (leaves, fonts, _) = super::book_pages(&b).unwrap();
        assert!(fonts.iter().any(|(n, _)| n == "MS Mincho"), "{:?}", fonts.iter().map(|f| &f.0).collect::<Vec<_>>());
        let faces = paper::raster::Faces::new(&fonts.iter().map(|f| f.1.as_slice()).collect::<Vec<_>>());
        let mut seen = String::new();
        let mut end = 0.0f32;
        for p in leaves[0].pieces.iter().filter(|p| p.text != "cell") {
            let em: f32 = p.text.chars()
                .map(|c| faces.advance_em(p.font as usize, c, p.kana_palt).unwrap_or_else(|| panic!("{c} is not in {:?}", fonts[p.font as usize].0)))
                .sum();
            // The width the layout counted is the width the face draws
            assert!((em * p.size_pt * 25.4 / 72.0 - p.w_mm).abs() < 0.05, "{:?}: {} {}", p.text, em * p.size_pt * 25.4 / 72.0, p.w_mm);
            assert!(p.x_mm >= end - 0.01, "{:?} overlaps", p.text);
            end = p.x_mm + p.w_mm;
            seen.push_str(&p.text);
        }
        assert_eq!(seen, "Bold plain 混在 下線");
    }

    /// 全部隠れていたら断る(黙って空の PDF を出さない)
    #[test]
    fn a_book_with_everything_hidden_is_refused() {
        let mut b = book::Book::new();
        b.sheets[0].hidden = true;
        let to = std::env::temp_dir().join("ops_pdf_hidden.pdf");
        assert!(super::book(&b, &to).is_err(), "隠れているのに刷った");
    }
}

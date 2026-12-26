//! 紙面を紙へ写す — 印刷と PDF 出力。
//!
//! **組版はやり直さない。** 画面に出しているのと同じ [`typeset::Sheet`] を、
//! 座標そのままで PDF の面に置く。だから**画面と紙が必ず一致する**
//! (別々に組み直すと、そこで食い違いが生まれる)。
//!
//! engine 側に置かないのは、engine を PDF から独立させておくため。

pub mod advance;
pub mod timing;
pub mod drawlist;
pub mod grid;
/// 低い層で PDF を書く(使った字だけ埋める)。**まだ並べて動かす段**
pub mod pdfw;
pub mod pgborder;
/// Sending a PDF to the printers of the operating system (CUPS: lpstat and lp)
pub mod spool;
/// WMF(Windows メタファイル)の図を、紙の道に直す係
pub mod svg;
pub mod svm;
pub mod wmf;
/// Text watermarks: Word's VML text path shape, placed and fitted
pub mod watermark;
/// 紙面を絵にする(画面の下絵・回帰検査・PNG 書き出し)。
/// **`--features raster` のときだけ**入ります — 絵にする裏(vello)は
/// 荷物が大きく、ファイルを触るだけの人には要らないためです
#[cfg(feature = "raster")]
pub mod raster;

use std::io::{BufWriter, Write};

use ooxml::group::{group_leaves, group_xf, xf_num, xfrm_turn, GroupXf};
use typeset::{CharFormat, Sheet};
use printpdf::*;

/// ページ全体の飾り(色・透かし)。文書の設定から来る。
#[derive(Debug, Clone, Default)]
pub struct PageDress {
    /// ページの色(0.0〜1.0 の RGB)
    pub bg: Option<(f32, f32, f32)>,
    /// 透かし(斜めの薄い字)
    pub watermark: Option<String>,
    /// 手描きの線(ページ固定)。蛍光ペンは文字の下、ペンは上に描く
    pub ink: Vec<typeset::Stroke>,
    /// **ページに貼り付く図形。** 形を作るのは表を刷るときと同じ
    /// [`grid`] の1本なので、文書と表で図形の形が食い違いません
    pub shapes: Vec<typeset::DocShape>,
    /// The list of faces, in the order the pages' text pieces number them
    /// (the names of [`resolve_run_fonts`], the body face first). A shape's
    /// text names its face; without the list every shape is drawn in the
    /// body face
    pub fonts: Vec<String>,
    /// Only these pages (0 based) get their content (text, header and footer); the other
    /// pages are made empty at their size. `None`: every page. The screen makes the pages it
    /// shows this way, so that a key in a long document does not make the whole of it
    pub only: Option<std::collections::BTreeSet<usize>>,
}

/// 紙の大きさ(mm)。既定は A4 縦。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Paper {
    pub width_mm: f32,
    pub height_mm: f32,
    /// 左の余白。紙面の x はここからの相対
    pub margin_mm: f32,
    /// 上の余白。**2頁目からの本文の頭がここに来ます**
    pub top_mm: f32,
    /// 下の余白。ここまで来たら頁を折ります
    pub bottom_mm: f32,
    /// Margins of a section's first page under `w:titlePg` (see
    /// `PageSetup::first_top_mm`); `None` means the same as the other pages
    pub first_top_mm: Option<f32>,
    pub first_bottom_mm: Option<f32>,
    /// The same for the even pages when the odd and the even pages differ
    /// (`PageSetup::even_top_mm`)
    pub even_top_mm: Option<f32>,
    pub even_bottom_mm: Option<f32>,
}

impl Default for Paper {
    fn default() -> Self {
        Paper { width_mm: 210.0, height_mm: 297.0, margin_mm: 20.0, top_mm: 20.0, bottom_mm: 20.0,
                first_top_mm: None, first_bottom_mm: None, even_top_mm: None, even_bottom_mm: None }
    }
}

impl Paper {
    /// 上下の余白が左と同じ紙。**試験と、余白を1つしか持たない呼び出し**に
    /// 使います。docx から来た文書は4つとも別なので、そちらは
    /// [`from_page`](Paper::from_page) を通します
    pub fn hitoshii(width_mm: f32, height_mm: f32, margin_mm: f32) -> Paper {
        Paper { width_mm, height_mm, margin_mm, top_mm: margin_mm, bottom_mm: margin_mm,
                first_top_mm: None, first_bottom_mm: None, even_top_mm: None, even_bottom_mm: None }
    }

    /// 紙の設定から。**上下と左右を別に持ちます**(2026-08-30)。
    ///
    /// 前は余白を1つしか持たず、頁割りが左の余白を上下にも使っていました。
    /// 内閣府の告知書(左右 25mm・上下 30mm)で、**2頁目から本文が
    /// 25mm の高さで始まり**、1頁に2行余分に入っていました。13頁の文書が
    /// 11頁になります。
    pub fn from_page(pg: &typeset::PageSetup) -> Paper {
        Paper {
            width_mm: pg.w_mm,
            height_mm: pg.h_mm,
            margin_mm: pg.left_mm,
            top_mm: pg.top_mm,
            bottom_mm: pg.bottom_mm,
            first_top_mm: pg.first_top_mm,
            first_bottom_mm: pg.first_bottom_mm,
            even_top_mm: pg.even_top_mm,
            even_bottom_mm: pg.even_bottom_mm,
        }
    }
}

/// 紙面を PDF にする。
///
/// `font_data` は画面に使っているのと**同じフォントの実体**を渡すこと。
/// 別のものを渡すと字幅が変わり、画面と紙がずれる。
pub fn to_pdf<W: Write>(
    sheet: &Sheet,
    font_data: &[u8],
    paper: Paper,
    out: W,
) -> Result<(), String> {
    to_pdf_with(sheet, font_data, paper, &PageDress::default(), |_| Vec::new(), out)
}

/// 紙面を PDF にする(ページごとの飾りつき)。
///
/// `page_decor(k)` は k ページ目(1始まり)に置く行 — ヘッダー・フッター。
/// 行の y はページ上端からの mm、x は左余白からの mm
/// ([`typeset::layout_hf`] がこの形で返す)。
/// ページ番号は組む側が字にして寄越すので、ここでは**置くだけ**。
/// `dress` はページの色と透かし。画面と同じものを紙にも出す。
pub fn to_pdf_with<W: Write, F: Fn(usize) -> Vec<typeset::Line>>(
    sheet: &Sheet,
    font_data: &[u8],
    paper: Paper,
    dress: &PageDress,
    page_decor: F,
    out: W,
) -> Result<(), String> {
    // **1ページ目の紙は最初の節のもの。** 呼ぶ側が渡してくる `paper` は
    // 文書の用紙(= docx では**最後の節**)なので、途中で向きが変わる文書では
    // これをそのまま使うと1ページ目だけ紙が違う、という形で狂う
    let paper1 = sheet
        .setup_at(0.0)
        .map(|pg| Paper::from_page(&pg))
        .unwrap_or(paper);
    let (doc, page, layer) = PdfDocument::new(
        "office",
        Mm(paper1.width_mm),
        Mm(paper1.height_mm),
        "本文",
    );
    let font = doc
        .add_external_font(std::io::Cursor::new(font_data))
        .map_err(|e| e.to_string())?;
    let l = doc.get_page(page).get_layer(layer);
    // ページの色と透かし。文字より先に敷き、文字の色(fill)は黒へ戻す
    let ink_polyline = |l: &PdfLayerReference, st: &typeset::Stroke| {
        if st.points.len() < 2 {
            return;
        }
        let pts: Vec<(Point, bool)> = st
            .points
            .iter()
            .map(|(x, y)| (Point::new(Mm(*x), Mm(paper.height_mm - *y)), false))
            .collect();
        let (w_pt, (r, g, b)) = if st.highlighter {
            (3.0 * 72.0 / 25.4, (1.0, 0.92, 0.45))
        } else {
            (0.45 * 72.0 / 25.4, (0.11, 0.23, 0.32))
        };
        l.set_outline_color(Color::Rgb(Rgb::new(r, g, b, None)));
        l.set_outline_thickness(w_pt);
        l.add_line(Line { points: pts, is_closed: false });
        l.set_outline_color(Color::Rgb(Rgb::new(0.0, 0.0, 0.0, None)));
        l.set_outline_thickness(1.0);
    };
    let paint_bg = |l: &PdfLayerReference, page: usize| {
        if let Some((r, g, b)) = dress.bg {
            l.set_fill_color(Color::Rgb(Rgb::new(r, g, b, None)));
            l.add_rect(Rect::new(Mm(0.0), Mm(0.0), Mm(paper.width_mm), Mm(paper.height_mm)));
            l.set_fill_color(Color::Rgb(Rgb::new(0.0, 0.0, 0.0, None)));
        }
        if let Some(text) = dress.watermark.as_deref().filter(|t| !t.is_empty()) {
            // 紙の対角線に沿った薄い字。大きさは文字数から(紙に収まる程度)
            let n = text.chars().count().max(1) as f32;
            let pt = (520.0 / n).clamp(36.0, 120.0);
            let em_mm = pt * 25.4 / 72.0;
            let w_mm = em_mm * n; // 全角=1em の見積り
            let k = std::f32::consts::FRAC_1_SQRT_2; // cos45°
            let (cx, cy) = (paper.width_mm / 2.0, paper.height_mm / 2.0);
            let (x0, y0) = (cx - w_mm / 2.0 * k, cy - w_mm / 2.0 * k - em_mm * 0.35);
            l.set_fill_color(Color::Rgb(Rgb::new(0.85, 0.85, 0.85, None)));
            l.begin_text_section();
            l.set_font(&font, pt);
            l.set_text_matrix(TextMatrix::TranslateRotate(
                Mm(x0).into_pt(),
                Mm(y0).into_pt(),
                45.0,
            ));
            l.write_text(text, &font);
            l.end_text_section();
            l.set_fill_color(Color::Rgb(Rgb::new(0.0, 0.0, 0.0, None)));
        }
        // 蛍光ペンは文字より先(下)に敷く
        for st in dress.ink.iter().filter(|s| s.highlighter && s.page == page) {
            ink_polyline(l, st);
        }
    };
    paint_bg(&l, 0);
    // ページごとの描き先を控えておく(罫線を後から同じ頁割りで引くため)
    let mut layers: Vec<PdfLayerReference> = vec![l.clone()];

    // **改ページの計算は paginate に一本化。** 目次のページ番号も
    // 同じ関数から出るので、紙と番号が食い違わない
    let pg = paginate_full(sheet, paper);
    let Pagination { pages, offsets, papers, .. } = &pg;
    for (i, line) in sheet.lines.iter().enumerate() {
        if line.cells.is_empty() {
            continue;
        }
        let k = pages[i];
        while layers.len() < k {
            // **ページごとに紙の大きさが違いうる**(節が途中で変わる文書)。
            // 節が1つなら papers はどれも同じなので、今までと変わらない
            let pp = papers.get(layers.len()).copied().unwrap_or(paper);
            let (np, nl) = doc.add_page(
                Mm(pp.width_mm),
                Mm(pp.height_mm),
                format!("本文 {}", layers.len() + 1),
            );
            let nl = doc.get_page(np).get_layer(nl);
            paint_bg(&nl, layers.len());
            layers.push(nl);
        }
        let l = &layers[k - 1];
        // **裏返しはそのページの紙の高さで。** 節で紙が変わる文書では、
        // 文書の紙(= 最後の節)で裏返すと、向きの違うページで字が
        // 紙の外へ出る(縦 297 と横 210 なら 87mm ずれる)
        let pp = papers.get(k - 1).copied().unwrap_or(paper);
        let y_roll = line.y_mm - offsets[k - 1];
        // PDF の原点は左下。紙面の y は上からなので裏返す
        let y = pp.height_mm - y_roll;
        if sheet.vertical && sheet.vert_w.get(i).copied().unwrap_or(0.0) >= 0.0 {
            // 縦書き: 1字ずつ、列の x(絶対 mm)に正立で置く。
            // 字の腰は「上からの距離 + だいたいの上がり」で合わせる
            let colx = sheet.vert_x.get(i).copied().unwrap_or(0.0);
            let colw = sheet.vert_w.get(i).copied().unwrap_or(0.0);
            for c in &line.cells {
                let em = c.size_pt * 0.3528;
                let cy = pp.height_mm - (y_roll + c.x_mm + em * 0.85);
                let txt = c.ch.to_string();
                let colx = if colw > 0.0 { colx + (colw - em) / 2.0 } else { colx };
                l.use_text(&txt, c.size_pt, Mm(colx), Mm(cy), &font);
                if c.fmt.bold {
                    l.use_text(&txt, c.size_pt, Mm(colx + 0.12), Mm(cy), &font);
                }
            }
            continue;
        }
        // **同じ書式の連なり**ごとに打つ(部分書式)。書体の実体は1つなので、
        // 大きさと飾りだけが変わる(太字は少しずらして二度打つ合成 —
        // 太字の実体を持っていないものを持っている顔をしない)
        let mut i = 0usize;
        while i < line.cells.len() {
            let c0 = &line.cells[i];
            let mut j = i + 1;
            while j < line.cells.len()
                && line.cells[j].fmt == c0.fmt
                && line.cells[j].size_pt == c0.size_pt
                // 均等割付などで字間が広がった行は、x が飛んだら切る
                && (line.cells[j].x_mm
                    - line.cells[j - 1].x_mm
                    - line.cells[j - 1].w_mm)
                    .abs()
                    < 0.05
            {
                j += 1;
            }
            let seg = &line.cells[i..j];
            let text: String = seg.iter().map(|c| c.ch).collect();
            let w: f32 = seg.iter().map(|c| c.w_mm).sum();
            let x = pp.margin_mm + c0.x_mm;
            l.use_text(&text, c0.size_pt, Mm(x), Mm(y), &font);
            if c0.fmt.bold {
                l.use_text(&text, c0.size_pt, Mm(x + 0.12), Mm(y), &font);
            }
            rule(l, &c0.fmt, x, y, w, c0.size_pt);
            i = j;
        }
    }

    // **頁割りは本文と同じ物を使う**([`page_at`])。以前ここは
    // 「どの頁も同じ高さ」と決め打ちした近似を**別に持っていた**ので、
    // 本文とずれることがあった(2026-08-10 に一本化)
    let page_of = |y: f32| -> usize { pg.page_at(y) };
    // 画像。行と同じ頁割りで置く
    {
        for (bytes, [x, top, w_mm, h_mm], _) in &sheet.images {
            let k = page_of(*top);
            if k >= layers.len() {
                continue;
            }
            let off = offsets[k];
            let pp = papers.get(k).copied().unwrap_or(paper);
            // 復号できない画像は飛ばして続ける(1枚のために紙全体を失敗させない)
            let Ok(im) = ::image::load_from_memory(bytes) else { continue };
            // 透過つき(RGBA)は printpdf 0.7 が正しく埋め込めないので RGB に落とす
            let im = ::image::DynamicImage::ImageRgb8(im.to_rgb8());
            let xobj = printpdf::ImageXObject::from_dynamic_image(&im);
            let pdf_im = printpdf::Image::from(xobj);
            // 目標の mm に合わせて拡縮(printpdf は px と dpi から実寸を出す)
            let (pw, ph) = (im.width() as f32, im.height() as f32);
            let dpi = 300.0;
            let natural_w = pw / dpi * 25.4;
            let natural_h = ph / dpi * 25.4;
            pdf_im.add_to_layer(layers[k].clone(), printpdf::ImageTransform {
                translate_x: Some(Mm(pp.margin_mm + x)),
                translate_y: Some(Mm(pp.height_mm - (top - off) - h_mm)),
                scale_x: Some(w_mm / natural_w),
                scale_y: Some(h_mm / natural_h),
                dpi: Some(dpi),
                ..Default::default()
            });
        }
    }

    // 表の罫線。行と同じ頁割りで引く(頁をまたぐ縦線は窓で切る)
    {
        for r in &sheet.rules {
            let [x1, y1, x2, y2] = r.at;
            // **頁をまたぐ縦線は、またいだ頁ぜんぶに引く**(2026-09-09)。表の行が
            // 頁の境で割れる(Word と同じ)ようになったので、続きの頁にも縦の
            // 罫線が要る。前は最初の頁だけに引いて窓で切っていた
            let k0 = page_of(y1.min(y2));
            let k1 = page_of(y1.max(y2)).min(layers.len().saturating_sub(1));
            if k0 >= layers.len() {
                continue;
            }
            for k in k0..=k1.max(k0) {
                let off = offsets[k];
                let pp = papers.get(k).copied().unwrap_or(paper);
                let bottom = pp.height_mm - pp.margin_mm;
                let l = &layers[k];
                let (ry1, ry2) = (
                    pp.height_mm - (y1 - off).clamp(pp.margin_mm, bottom),
                    pp.height_mm - (y2 - off).clamp(pp.margin_mm, bottom),
                );
                l.add_line(Line {
                    points: vec![
                        (Point::new(Mm(pp.margin_mm + x1), Mm(ry1)), false),
                        (Point::new(Mm(pp.margin_mm + x2), Mm(ry2)), false),
                    ],
                    is_closed: false,
                });
            }
        }
    }
    // 脚注。**紙の下**に、仕切り線を挟んで置く。
    // どの頁に載るかは頁割りが決めている(脚注の高さぶん本文の底が上がる)
    for (k, l) in layers.iter().enumerate() {
        let idx = match pg.notes.get(k) {
            Some(v) if !v.is_empty() => v,
            _ => continue,
        };
        let pp = papers.get(k).copied().unwrap_or(paper);
        // They stand on the bottom margin. The origin of a PDF is the lower left corner
        let places = sheet.note_places(idx);
        for (x, up, w) in &places.seps {
            let (x, y) = (pp.margin_mm + x, pp.bottom_mm + up);
            l.add_line(Line {
                points: vec![(Point::new(Mm(x), Mm(y)), false), (Point::new(Mm(x + w / 3.0), Mm(y)), false)],
                is_closed: false,
            });
        }
        for (i, up) in &places.notes {
            let nb = &sheet.notes[*i];
            for nl in &nb.lines {
                // nl.y_mm は脚注の中の相対(上から下へ)。紙の上では下から数える
                let y = pp.bottom_mm + up - nl.y_mm;
                let mut a = 0usize;
                while a < nl.cells.len() {
                    let c0 = &nl.cells[a];
                    let mut b = a + 1;
                    while b < nl.cells.len()
                        && nl.cells[b].fmt == c0.fmt
                        && nl.cells[b].size_pt == c0.size_pt
                    {
                        b += 1;
                    }
                    let seg = &nl.cells[a..b];
                    let text: String = seg.iter().map(|c| c.ch).collect();
                    let x = pp.margin_mm + nb.x_mm + c0.x_mm;
                    l.use_text(&text, c0.size_pt, Mm(x), Mm(y), &font);
                    if c0.fmt.bold {
                        l.use_text(&text, c0.size_pt, Mm(x + 0.12), Mm(y), &font);
                    }
                    a = b;
                }
            }
        }
    }

    // ペン(手描きの線)は文字の上に描く
    for (k, l) in layers.iter().enumerate() {
        for st in dress.ink.iter().filter(|s| !s.highlighter && s.page == k) {
            ink_polyline(l, st);
        }
    }
    // ページごとの飾り(ヘッダー・フッター)。y はページ上端からの絶対位置
    for (k, l) in layers.iter().enumerate() {
        for line in page_decor(k + 1) {
            if line.cells.is_empty() {
                continue;
            }
            let text = line.text();
            let pt = line.cells[0].size_pt;
            let x = paper.margin_mm + line.cells[0].x_mm;
            let y = paper.height_mm - line.y_mm;
            l.use_text(&text, pt, Mm(x), Mm(y), &font);
            if line.cells[0].fmt.bold {
                l.use_text(&text, pt, Mm(x + 0.12), Mm(y), &font);
            }
        }
    }
    doc.save(&mut BufWriter::new(out)).map_err(|e| e.to_string())
}

/// 巻物(紙面)をページに折る。
/// 返り値: 各行が載るページ(1始まり。行の並びは `sheet.lines` の順)と、
/// ページごとの繰り上げ量(そのページの先頭が巻物のどの高さか)。
/// `to_pdf` もこれを使うので、**目次のページ番号と紙が必ず一致する**。
pub fn paginate(sheet: &Sheet, paper: Paper) -> (Vec<usize>, Vec<f32>) {
    let p = paginate_full(sheet, paper);
    (p.pages, p.offsets)
}

/// 頁割りの答え一式。[`paginate_full`] が返す。
#[derive(Debug, Clone, Default)]
pub struct Pagination {
    /// 行ごとの頁(**1始まり**。並びは `sheet.lines` の順)
    pub pages: Vec<usize>,
    /// 頁ごとの繰り上げ量(その頁の先頭が巻物のどの高さか)
    pub offsets: Vec<f32>,
    /// 頁ごとの紙。節で紙が変わる文書では頁ごとに違う
    pub papers: Vec<Paper>,
    /// 頁ごとに載る脚注(`sheet.notes` の添字)。**脚注は紙の下を占める**ので、
    /// その高さぶん本文の底が上がる — 頁割りと切り離せない
    pub notes: Vec<Vec<usize>>,
    /// **その頁の頭で繰り返す表の見出しの高さ(mm)。** 0 なら繰り返さない。
    ///
    /// 表が頁をまたぐとき、次の頁の頭に見出しの行を写します。その高さぶん
    /// 本文の頭が下がるので、**頁割りが数えないと重なります**
    /// (2026-08-27 に実物で重ねてしまった)。脚注が本文の底を上げるのと
    /// 同じ形です。
    pub header_h: Vec<f32>,
    /// 頁ごとの**切れ目**(その頁に載る最初の行の巻物 y)。
    /// `offsets` は余白を引いた後の値で**前の頁の裾と重なる**ので、
    /// 「この y はどの頁か」を引くのにそのまま使うと1頁ずれる。
    /// 引くときは必ずこちら([`Pagination::page_at`])
    pub starts: Vec<f32>,
    /// `starts` as they were in the unbroken roll. [`Pagination::folded`] leaves them, since the
    /// heights the sections start at (`Sheet::sect_pages`, `Sheet::num_sects`) are not folded
    pub roll: Vec<f32>,
}

/// The paper and the margins of each page: those of the page's section, `page` in a document of
/// one section
pub fn page_setups(sheet: &typeset::Sheet, page: typeset::PageSetup, pg: &Pagination) -> Vec<typeset::PageSetup> {
    let n = pg.offsets.len().max(1);
    (0..n).map(|k| sheet.setup_at(pg.roll.get(k).copied().unwrap_or(0.0).max(0.0)).unwrap_or(page)).collect()
}

/// Where a drawing that starts below its page stands: page `k` and the place `y` on it, carried
/// over to the next page for as long as there is one. Past the last page it is held at the foot
/// of the text area; the last value tells so
fn carry_over(setups: &[typeset::PageSetup], mut k: usize, mut y: f32, h_mm: f32) -> (usize, f32, bool) {
    for _ in 0..8 {
        let p = &setups[k];
        if y < p.h_mm {
            break;
        }
        let Some(next) = setups.get(k + 1) else {
            return (k, (p.h_mm - p.bottom_mm - h_mm).max(p.top_mm), true);
        };
        y -= (p.h_mm - p.bottom_mm - next.top_mm).max(1.0);
        k += 1;
    }
    (k, y, false)
}

/// How far down the pages from `k0` to `k1` carry a drawing over ([`carry_over`])
fn carried(setups: &[typeset::PageSetup], k0: usize, k1: usize) -> f32 {
    (k0..k1).map(|k| (setups[k].h_mm - setups[k].bottom_mm - setups[k + 1].top_mm).max(1.0)).sum()
}

impl Pagination {
    /// The same pages for the sheet after [`typeset::fold_print`] has put them under each other at
    /// `tops`. A folded sheet must not be paginated again: the pages come out at other places (a
    /// document of 35 pages gave 36, and every drawing after that page was shown one page off)
    pub fn folded(&self, tops: &[f32]) -> Pagination {
        let mut out = self.clone();
        for (k, top) in tops.iter().enumerate().take(self.offsets.len()) {
            if let (true, Some(st)) = (k > 0, out.starts.get_mut(k)) {
                *st += top - self.offsets[k];
            }
            out.offsets[k] = *top;
        }
        out
    }

    /// 巻物の高さ `y` が載る頁(**0始まり** — `layers` の添字と同じ)。
    /// **画像も罫線もこれを使う** — 本文と同じ表を引くので必ず一致する。
    pub fn page_at(&self, y: f32) -> usize {
        let mut k = 0usize;
        for (j, st) in self.starts.iter().enumerate() {
            if y >= *st - 0.01 {
                k = j;
            } else {
                break;
            }
        }
        k
    }
}

/// The paper of one page: its own first-page or even-page margins when the section gives
/// that page its own header and footer (`first` is the first page of a section, `number` the
/// number the page carries; the first page counts in the odd and even sequence all the same)
fn paper_of_page(p: Paper, first: bool, number: i32) -> Paper {
    if first && (p.first_top_mm.is_some() || p.first_bottom_mm.is_some()) {
        Paper { top_mm: p.first_top_mm.unwrap_or(p.top_mm), bottom_mm: p.first_bottom_mm.unwrap_or(p.bottom_mm), ..p }
    } else if number.rem_euclid(2) == 0 && (p.even_top_mm.is_some() || p.even_bottom_mm.is_some()) {
        Paper { top_mm: p.even_top_mm.unwrap_or(p.top_mm), bottom_mm: p.even_bottom_mm.unwrap_or(p.bottom_mm), ..p }
    } else {
        p
    }
}

/// [`paginate`] と同じ折り方をして、**頁ごとの紙と切れ目**も返す。
///
/// 節が途中で変わる文書は、**ページごとに紙の大きさが違う**(縦の節のあとに
/// 横の節、など)。`sheet.sect_pages` が空(節が1つ)なら、どのページも
/// 渡された `paper` のままなので、今までと1ミリも変わらない。
pub fn paginate_full(sheet: &Sheet, paper: Paper) -> Pagination {
    // その高さに効いている紙。節が無ければ呼ぶ側の紙をそのまま使う
    let paper_at = |y: f32| -> Paper {
        match sheet.setup_at(y) {
            Some(pg) => Paper::from_page(&pg),
            None => paper,
        }
    };
    // **繰り返す見出しの高さ。** その表の見出しの行が占める高さです
    let head_h = |t: usize| -> f32 {
        let ys: Vec<f32> = sheet
            .lines
            .iter()
            .filter(|l| matches!(l.cell, Some((tn, 0, _)) if tn == t))
            .map(|l| l.y_mm)
            .collect();
        // LibreOffice repeats the row as it is, so it takes the height of its box
        if sheet.odf_source {
            let edges = |row: usize| sheet.cell_boxes.iter().filter(move |b| b.table == t && b.row == row);
            let top = edges(0).map(|b| b.top_mm).reduce(f32::min);
            let next = edges(1).map(|b| b.top_mm).reduce(f32::min).or_else(|| edges(0).map(|b| b.top_mm + b.h_mm).reduce(f32::max));
            if let (Some(a), Some(b)) = (top, next) {
                return b - a;
            }
        }
        match (ys.iter().cloned().fold(f32::MAX, f32::min), ys.iter().cloned().fold(0.0, f32::max)) {
            (lo, hi) if lo <= hi => hi - lo + LINE_GUESS_MM,
            _ => 0.0,
        }
    };
    // **表の行は頁の境で割ります**(2026-09-09、Word と同じ。`w:cantSplit` は
    // まだ読まない)。前は「紙 1 枚に入る行は丸ごと次の紙へ送る」だったので、
    // 様式の大きな記入欄が入り切らない頁が余った(省力化の事業計画書は 9 頁が
    // 11 頁)。組む所はセルごとに行を並べるので、**y の順で**紙に振る。並びの
    // 順で振ると、同じ表の行でも先のセルが前の紙・後のセルが次の紙になり、
    // 罫線は表の行の位置で引くので字だけが次の紙へ動く(2026-09-01 発注者
    // 「罫線が前ページ、内容がこちらのページと別れてしまっている」)
    // **A row that fits on a page goes to the next page whole.** Word only
    // breaks a row across pages when the row cannot fit on a page of its
    // own; one that fits and does not reach the bottom margin moves. The
    // business plan e22e6b47 has a 160pt row under its "Interior" heading
    // and 156pt left on the page, and Word carries both to the next page
    // (2026-09-22). A row taller than the page is broken as before, which
    // is what the large fill-in boxes of the Japanese forms need
    // (2026-09-09; `w:cantSplit`, ECMA-376 17.4.6, says so outright and is
    // already in `keep_rows`).
    //
    // 行の上端と下端は**セルの箱**(`cell_boxes`)で見る。字の行で見ると、指定の
    // 高さで中身より高い行(下に空きのある記入欄)の下端が分からない
    let waku: std::collections::HashMap<(usize, usize), (f32, f32)> = {
        let mut m: std::collections::HashMap<(usize, usize), (f32, f32)> = Default::default();
        for cb in &sheet.cell_boxes {
            let e = m.entry((cb.table, cb.row)).or_insert((cb.top_mm, cb.top_mm + cb.h_mm));
            e.0 = e.0.min(cb.top_mm);
            e.1 = e.1.max(cb.top_mm + cb.h_mm);
        }
        // The box of a merged cell reaches over the rows below. The pages break between those rows
        // too, so a row ends where the next one begins
        let tops: std::collections::HashMap<(usize, usize), f32> = m.iter().map(|(k, v)| (*k, v.0)).collect();
        for ((t, r), v) in &mut m {
            if let Some(&next) = tops.get(&(*t, r + 1)) {
                v.1 = v.1.min(next.max(v.0));
            }
        }
        m
    };
    // The row a line stands in: a line of a merged cell may stand beside a row further down
    let row_at = |line: &typeset::Line| -> Option<(usize, usize)> {
        let (t, ri, _) = line.cell?;
        let top = line.y_mm - typeset::BASE_UP_MM;
        let mut r = ri;
        while waku.get(&(t, r)).is_some_and(|b| top >= b.1 - 0.01) && waku.contains_key(&(t, r + 1)) {
            r += 1;
        }
        Some((t, r))
    };
    // The room above the text of a cell (its padding, and in an odt the line above its row)
    let cell_above = |c: Option<(usize, usize, usize)>| -> f32 {
        sheet.cell_boxes.iter().find(|b| Some((b.table, b.row, b.col)) == c).map_or(0.0, |b| b.pad_above_mm)
    };
    // How far down the text of the rows of [`typeset::Sheet::roomy_rows`] reaches, tables inside
    // them too
    let text_foot: std::collections::HashMap<(usize, usize), f32> = sheet
        .roomy_rows
        .iter()
        .filter_map(|k| {
            let (a, b) = *waku.get(k)?;
            let inside = |l: &&typeset::Line| l.cell.is_some_and(|c| (c.0, c.1) == *k || c.0 >= usize::MAX / 2 && l.y_mm > a && l.y_mm < b);
            Some((*k, sheet.lines.iter().filter(inside).map(|l| l.y_mm + typeset::foot_mm(sheet, l)).fold(a, f32::max)))
        })
        .collect();
    let break_line = |j: usize| sheet.odf_source && sheet.lines[j].cells.is_empty() && sheet.lines[j].foot_mm.is_some_and(|f| f < 0.0);
    let mut pages = vec![0usize; sheet.lines.len()];
    let mut order: Vec<usize> = (0..sheet.lines.len()).collect();
    order.sort_by(|&a, &b| {
        sheet.lines[a]
            .y_mm
            .partial_cmp(&sheet.lines[b].y_mm)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.cmp(&b))
    });
    let line_in_columns = |y: f32| -> bool {
        match sheet.num_sects.iter().rfind(|s| s.at <= y + 0.01) {
            Some(s) => s.page.cols() > 1,
            None => !sheet.folded_pages.is_empty(),
        }
    };
    let mut header_h = vec![0.0f32];
    // The first page of a section under `w:titlePg` has its own header and
    // footer heights: Word's memo template has none there, and its body runs
    // to the bottom margin on page 1 while page 2 keeps room for the page
    // number (2026-09-19)
    let sect_no = |y: f32| -> usize { sheet.sect_pages.iter().filter(|(at, _)| y >= *at - 0.01).count() };
    // **The number each page carries**, worked out page by page as the pages are made: the
    // even pages of a section that differs its odd and even pages have a body of their own
    // (`Paper::even_top_mm`), and Word and LibreOffice decide odd and even by the printed
    // number of the page, as `hf_part_of` does for the header that is shown
    let num_sect_of = |y: f32| -> Option<usize> { sheet.num_sects.iter().rposition(|s| s.at <= y + 0.01) };
    let start_of = |si: Option<usize>| -> Option<i32> {
        match si {
            Some(i) => sheet.num_sects[i].start,
            None => sheet.page_start,
        }
    };
    let mut num_sec_now = num_sect_of(0.0);
    let mut num_now: i32 = start_of(num_sec_now).unwrap_or(1);
    let mut sect_now = sect_no(0.0);
    let kami1 = paper_of_page(paper_at(0.0), true, num_now);
    let mut papers = vec![kami1];
    // **The first page uses the first page's top margin.**
    //
    // The layout puts the body at the section's plain top margin, so a
    // first page whose own header pushes further down starts too high.
    // A page's origin is `offsets[k]`, and the body of that page sits
    // `top_mm` below it, so moving the origin up by the difference moves
    // the body down by the same amount. The page break below then sees
    // the shorter page.
    //
    // Word's ticket template has `w:titlePg` and only a `first` header
    // (`w:headerReference w:type="first"`, header33.xml in the Header
    // style, `w:sz w:val="22"`), with `w:pgMar w:header="144"`. Word
    // starts the body 20.1pt down; we started at the plain 7.2pt margin
    // and the whole of page 1 sat 2.1pt high (2026-09-20, ECMA-376
    // 17.6.11)
    let mut offsets = vec![paper_at(0.0).top_mm - kami1.top_mm];
    // 頁ごとの脚注と、その高さ。**脚注が増えるとその頁の本文の底が上がる**
    let mut notes: Vec<Vec<usize>> = vec![Vec::new()];
    let mut note_h = 0.0f32;
    // 頁の切れ目 = その頁に載る最初の行の y。1頁目は巻物の頭から
    let mut starts = vec![f32::NEG_INFINITY];
    // 明示の改ページ(文書側の指定)。高さ超過とは別に、ここでも頁を割る
    let mut breaks = sheet.breaks.iter().copied().peekable();
    // An empty line that carries a picture (the picture's bottom sits on
    // its baseline) is as tall as the picture and breaks pages like text.
    // Word puts a pie chart that does not fit on the next page; we drew it
    // over the bottom margin (2026-09-20, sample/事業のご報告.docx)
    // (bottom, top) of every picture, in sheet mm
    let gazou_soko: Vec<(f32, f32)> = sheet
        .images
        .iter()
        .map(|(_, r, _)| (r[1] + r[3], r[1]))
        .chain(sheet.inline_shapes.iter().map(|(_, r, _)| (r[1] + r[3], r[1])))
        .collect();
    for (oi, &li) in order.iter().enumerate() {
        let line = &sheet.lines[li];
        // **改ページを背負った空行は、新しい頁の1行目になる**(Word と同じ。
        // 2026-09-09、Word の PDF と並べて見つけた)。前は空行を全部いまの頁に
        // 残し、改ページを次の字のある行まで持ち越していたので、改ページだけの
        // 段落(`w:pageBreakBefore` の空の段落)の次の見出しが頁の頭に来て、
        // Word より 1 行(18pt)上にあった
        let kaipeji_koko = breaks.peek().is_some_and(|&b| line.y_mm >= b - 0.01);
        // the box of a picture standing in this line (its top is the line
        // box's top, BASE_UP_MM above the line's y): (top, bottom)
        let gazou_hako: Option<(f32, f32)> = gazou_soko
            .iter()
            .filter(|(_, t)| (t - (line.y_mm - typeset::BASE_UP_MM)).abs() < 0.6)
            .fold(None, |m: Option<(f32, f32)>, (b, t)| {
                Some(m.map_or((*t, *b), |(mt, mb)| (mt.min(*t), mb.max(*b))))
            });
        // An empty line in a table cell is judged by its row's box like any
        // other: a row that moves to the next page whole goes with all its
        // cells. The empty cells of the first row of a table in Word's event
        // brochure stayed on page 1 while the rest of the row moved, and the
        // `w:keepNext` paragraph before the table stayed with them, taking
        // the page 2 background it anchors to page 1 (2026-10-16)
        //
        // An empty paragraph of the body takes a line on its page like any other: many documents
        // send a text to the next page with empty paragraphs, and those that do not fit stand at
        // the top of the next page (Word, LibreOffice). Only an empty line that is no paragraph
        // of the body (in a frame, say) stays where it is
        if line.cells.is_empty() && !kaipeji_koko && gazou_hako.is_none() && line.cell.is_none() && line.para0 == usize::MAX {
            pages[li] = offsets.len();
            continue;
        }
        // **改ページは1行につき1つだけ引き取ります**(2026-09-01 発注者
        // 「告知書がおかしいのは7ページ。重複している」)。
        //
        // 前はその行までに溜まった改ページを全部まとめて1回の紙送りに
        // していました。改ページが2つ続く文書(空の段落で1つ、次の段落で
        // もう1つ)では2枚ぶんが1枚に潰れ、内閣府の告知書は法令の抄が
        // 前の紙の字に重なって出ていました。Word は続けて2枚送ります
        // その行までに溜まった改ページの数。**数のぶんだけ紙を送ります**
        let mut kaisu = 0usize;
        let mut last_break = None;
        while let Some(&b) = breaks.peek() {
            if line.y_mm >= b - 0.01 {
                last_break = breaks.next();
                kaisu += 1;
            } else {
                break;
            }
        }
        let forced = kaisu > 0;
        // この行に付いている脚注(まだこの頁に数えていないもの)
        let mine: Vec<usize> = sheet.notes.iter().enumerate()
            .filter(|(i, n)| (n.at_y - line.y_mm).abs() < 0.01
                && !notes.last().unwrap().contains(i))
            .map(|(i, _)| i)
            .collect();
        // (The fold into columns has kept the room of the notes that stand in a column)
        let add: f32 = mine.iter().map(|i| &sheet.notes[*i]).filter(|n| n.col.is_none()).map(|n| n.h_mm).sum();

        // **いま居るページの紙**で高さを測る。縦の節と横の節では
        // 1ページに入る行数がそもそも違う
        let cur = *papers.last().unwrap();
        let y_roll = line.y_mm - offsets.last().unwrap();
        // 脚注のぶん、本文に使える底が上がる(仕切りの隙間も見る)
        let reserve = if note_h + add > 0.0 { note_h + add + NOTE_GAP_MM } else { 0.0 };
        // **いまの頁で繰り返している見出し**のぶんも底が上がります
        let hh = *header_h.last().unwrap();
        // **行の箱ごと入る分しか置きません。** ベースラインだけで見ると、
        // 字の足(箱の下 2.4mm)が余白へはみ出します(2026-08-29 に測りました)
        // **足は字の大きさなり**(2026-09-09)。前は 2.4mm の決め打ちで、12pt の行
        // (足 3.4pt = 1.2mm)を Word より 1 行早く次の頁へ送っていた(裁判所の
        // 訴状)。字の無い行(表の空のセルなど)は今までどおり
        let asi = typeset::foot_mm(sheet, line);
        // **下の余白は下の余白で見ます**(2026-08-30)。前は左の余白を
        // 上下にも使っていました
        let soko = cur.height_mm - cur.bottom_mm - reserve - hh - asi;
        let hako = line
            .cell
            // An ODF row breaks between the lines of its cells (LibreOffice's "allow row to
            // break across pages"), so its lines are judged one by one, unless the row stays
            // whole (`keep_rows`). After a hard page break the row is placed by its box as before
            .and_then(|_| row_at(line))
            .filter(|k| {
                forced || !sheet.odf_source || sheet.keep_rows.contains(k) || text_foot.get(k).is_some_and(|f| f - offsets.last().unwrap() <= soko + asi)
            })
            .and_then(|k| waku.get(&k))
            .copied()
            // A hard page break before a table whose first line to be placed is in a table inside
            // a cell (a cell centred in its row, say): the page starts at the top of the outer row
            // that holds it, not at the top of the row inside (LibreOffice 25.2)
            .map(|(a, b)| {
                if forced && sheet.odf_source && line.cell.is_some_and(|c| c.0 >= usize::MAX / 2) {
                    waku.iter()
                        .filter(|(k, &(oa, ob))| k.0 < usize::MAX / 2 && oa <= a + 0.01 && ob >= b - 0.01)
                        .map(|(_, &r)| r)
                        .fold((a, b), |m, r| if r.0 < m.0 { r } else { m })
                } else {
                    (a, b)
                }
            })
            // (An ODF line in a table cell is judged by its own bottom, and a line of a picture
            // by its y, which is the picture's bottom; the box of a picture in a neighbouring
            // cell must not take a line of this cell with it)
            .or(if sheet.odf_source && line.cell.is_some() { None } else { gazou_hako })
            .filter(|(a, b)| b - a < soko - cur.top_mm)
            // A page break that falls inside this row's box (the table starts a page of its own)
            // is the next line's to take: the row is then judged on the page it will have
            .filter(|(_, b)| !breaks.peek().is_some_and(|&bk| bk > line.y_mm && bk <= *b));
        // An ODF row that stays whole (`fo:keep-together` "always") and is taller than a page
        // starts a page of its own when the page already holds something, and is broken from
        // there (LibreOffice 25.2.3.2: the row begins at the top of the next page)
        let tall_top: Option<f32> = match line.cell {
            // (A table inside a cell is numbered from `usize::MAX / 2`; only the tables of the body start pages)
            Some((t, ri, _)) if sheet.odf_source && !forced && t < usize::MAX / 2 && sheet.keep_rows.contains(&(t, ri)) => {
                let in_row = |j: usize| matches!(sheet.lines[j].cell, Some((tt, rr, _)) if tt == t && rr == ri);
                match waku.get(&(t, ri)) {
                    Some(&(a, b))
                        if b - a >= soko - cur.top_mm
                            && !order[..oi].iter().any(|&j| in_row(j))
                            // A row with a table inside it breaks between that table's rows
                            && !sheet.lines.iter().any(|k| k.cell.is_some_and(|c| c.0 >= usize::MAX / 2) && k.y_mm > a && k.y_mm < b)
                            && order[..oi].iter().any(|&j| pages[j] == offsets.len() && sheet.lines[j].y_mm < a && !break_line(j)) =>
                    {
                        Some(a)
                    }
                    _ => None,
                }
            }
            _ => None,
        };
        // 箱の下端は字の足を含まないので、足の分(asi)を引いて同じ物差しに乗せる
        let mite = match hako {
            Some((_, b)) => b - offsets.last().unwrap() - asi,
            None => y_roll,
        };
        // The pages of columns were cut by the fold (`typeset::fold_columns_at`)
        let folded = sheet.folded_pages.iter().any(|(a, b)| line.y_mm >= a - 0.01 && line.y_mm < b - 0.01);
        if forced || (!folded && (tall_top.is_some() || mite > soko)) {
            // 次のページへ。行の紙面上の高さは(余白ぶんを除いて)そのまま続ける
            let si = sect_no(line.y_mm);
            let first_here = si != sect_now;
            sect_now = si;
            let base_next = paper_at(line.y_mm);
            // **見出しを繰り返す表の途中なら、その高さぶん頭を下げます。**
            // 数えないと、繰り返した見出しが次の行と重なります
            let repeat = match line.cell {
                // (not above a page of columns: the heading would push all of them down)
                Some((t, ri, _)) if ri > 0 && sheet.header_tables.contains(&t) && !(folded && line_in_columns(line.y_mm)) => head_h(t),
                _ => 0.0,
            };
            // **次の頁の頭は上の余白**です(同上)。左の余白を使っていたので、
            // 上下と左右が違う文書では2頁目から本文の頭がずれていました
            // 1頁目の頭は `doc_to_sheet` が `top_mm + BASE_UP_MM` に置きます。
            // **続きの頁も同じ高さに揃えます** — 足さないと、2頁目からだけ
            // 1行の腰のぶん(4mm)高く始まります
            // **表の行なら、その行の上端を紙の頭に合わせます**(2026-09-01)。
            //
            // `sheet.lines` はセルごとに並ぶので、y の順ではありません。頁を
            // 変えた行を基準にすると、同じ行でもそれより上にあるセルの行が
            // 上の余白へ出ます。内閣府の調査票の3枚目は、見出しのセルが
            // 余白の外に 28pt 出ていました
            // 箱の上端を紙の頭に置く(行の y はベースラインなので、その分を足す)
            // A line carrying a picture starts at the picture's top, so the
            // picture lands at the new page's top margin (2026-09-20)
            // **1 行だけを頁の境に残さない**(`w:widowControl`、ECMA-376
            // 17.3.1.44。Word の既定は入)と、**次の段落と同じ頁に置く**
            // (`w:keepNext`、17.3.1.15)。この頁の終わりに残る行を、境の
            // 手前から引き下ろします。明示の改ページは動かしません。
            //
            // Word の事業計画の型紙 8989d4b5 は、EXECUTIVE SUMMARY の
            // 見出し(`Heading1` が `w:keepNext`)と、その次の段落の 1 行目を
            // 3 頁目の終わりに置かず、まとめて 4 頁目へ送ります
            // (2026-09-21 発注者)
            let ima_page = offsets.len();
            let mut hiku: Vec<usize> = Vec::new();
            if !forced && line.para0 != usize::MAX {
                // この頁に載っている行(後ろから)。表のセルの行も見ます —
                // Word の事業計画の型紙 e22e6b47 は本文をほとんど表に入れて
                // いて、見出しと次の段落も同じセルの中です(2026-09-21)
                let mae: Vec<usize> = order[..oi]
                    .iter()
                    .rev()
                    .copied()
                    .take_while(|&j| pages[j] == ima_page && sheet.lines[j].para0 != usize::MAX)
                    .collect();
                // **同じ番号でもセルが違えば別の段落**です
                let onaji = |j: usize| {
                    sheet.lines[j].para0 == line.para0 && sheet.lines[j].cell == line.cell
                };
                // 孤児 — この段落の 1 行目だけが頁の終わりに残る
                if line.widow && mae.first().copied().is_some_and(onaji) {
                    let kazu = mae.iter().take_while(|&&j| onaji(j)).count();
                    if kazu == 1 {
                        hiku.push(mae[0]);
                    }
                }
                // 寡婦 — この段落の最後の 1 行だけが次の頁に来る
                let ato = order[oi + 1..].iter().take_while(|&&j| onaji(j)).count();
                if line.widow && ato == 0 && hiku.is_empty() {
                    let kazu = mae.iter().take_while(|&&j| onaji(j)).count();
                    if kazu >= 2 {
                        hiku.push(mae[0]);
                        // **Taking one line down must not leave the first line
                        // alone** at the foot of the page, which is the other
                        // half of the same rule (ECMA-376 17.3.1.44). With two
                        // lines of the paragraph here, both go. The business
                        // plan e22e6b47 had "Long-term Liabilities—Notes,
                        // contract" alone at the foot of a page and its other
                        // two lines on the next, where Word sends the whole
                        // paragraph (2026-09-23). A page holding nothing else
                        // keeps them, or it would be left empty
                        if kazu == 2 && mae.len() > 2 {
                            hiku.push(mae[1]);
                        }
                    }
                }
                // `w:keepLines` (ECMA-376 17.3.1.14) — all the lines of the paragraph
                // that breaks here go to the next page together, unless they
                // are all the page holds
                if line.keep_lines && mae.first().copied().is_some_and(onaji) {
                    let kumi: Vec<usize> = mae.iter().copied().take_while(|&j| onaji(j)).collect();
                    if kumi.len() < mae.len() {
                        for j in kumi {
                            if !hiku.contains(&j) {
                                hiku.push(j);
                            }
                        }
                    }
                }
                // `w:keepNext` — 境の手前の段落が次と離れない
                for _ in 0..8 {
                    // (the line that stands for a page break of an odt is nothing on the page)
                    let nokori: Vec<usize> =
                        mae.iter().copied().filter(|&j| !hiku.contains(&j) && !break_line(j)).collect();
                    let Some(&sue) = nokori.first() else { break };
                    // In a table of an odt it is the last row that keeps with the next one, not the
                    // lowest line: a merged cell of an earlier row may reach further down
                    let row_of = |j: usize| sheet.lines[j].cell.filter(|c| sheet.odf_source && c.0 < usize::MAX / 2).map(|c| (c.0, c.1));
                    let sue = match row_of(sue) {
                        Some((t, _)) => nokori.iter().copied().filter(|&j| row_of(j).is_some_and(|r| r.0 == t)).max_by_key(|&j| row_of(j)).unwrap_or(sue),
                        None => sue,
                    };
                    if !sheet.lines[sue].keep_next {
                        break;
                    }
                    let (p0, ce) = (sheet.lines[sue].para0, sheet.lines[sue].cell);
                    let kumi: Vec<usize> = match ce.filter(|_| sheet.odf_source) {
                        // (a row of an odt goes with all its cells)
                        Some((t, r, _)) => nokori.iter().copied().filter(|&j| sheet.lines[j].cell.is_some_and(|c| (c.0, c.1) == (t, r))).collect(),
                        None => nokori
                            .iter()
                            .copied()
                            .take_while(|&j| sheet.lines[j].para0 == p0 && sheet.lines[j].cell == ce)
                            .collect(),
                    };
                    // 頁が空になるまでは引かない
                    if kumi.len() >= nokori.len() {
                        break;
                    }
                    hiku.extend(kumi);
                }
            }
            // **An ODF row moves to the next page whole when the first line of any of its
            // cells does not fit** (LibreOffice, "allow row to break across pages", checked on
            // small odt files: a cell whose first line is too tall for the page's foot takes the
            // lines that the other cells already put there with it, whatever the order in which
            // the cells' lines come). A row that has this page to itself is broken as it is.
            if sheet.odf_source && !forced {
                if let Some((t, ri, _)) = line.cell {
                    let in_row = |j: usize| matches!(sheet.lines[j].cell, Some((tt, rr, _)) if tt == t && rr == ri);
                    let col_of = |j: usize| sheet.lines[j].cell.map(|c| c.2);
                    let page_lines: Vec<usize> = order[..oi].iter().copied().filter(|&j| pages[j] == ima_page).collect();
                    let placed: Vec<usize> = page_lines.iter().copied().filter(|&j| in_row(j)).collect();
                    if !placed.is_empty() && placed.len() < page_lines.len() {
                        let here: std::collections::BTreeSet<_> = placed.iter().map(|&j| col_of(j)).collect();
                        // Does the line stand below the page's foot, as `mite > soko` says
                        // of the line being placed? (The y of a line of a picture alone is the
                        // bottom of the picture, which stands on the baseline.)
                        let over = |j: usize| {
                            let l = &sheet.lines[j];
                            l.y_mm + typeset::foot_mm(sheet, l) > cur.height_mm - cur.bottom_mm - reserve - hh + offsets.last().unwrap()
                        };
                        // The first line of each cell that has none on this page: the one of its first
                        // paragraph (a picture alone in its line is a line like the others, and it
                        // stands lower than the text that follows it in `y`, so `order` is not the
                        // order of the cell)
                        let mut firsts: Vec<(Option<usize>, usize)> = Vec::new();
                        let mut seen = std::collections::BTreeSet::new();
                        for c in order.iter().filter(|&&j| in_row(j)).map(|&j| col_of(j)) {
                            if here.contains(&c) || !seen.insert(c) {
                                continue;
                            }
                            let first = (0..sheet.lines.len())
                                .filter(|&j| in_row(j) && col_of(j) == c)
                                .min_by(|&x, &y| {
                                    let (a, b) = (&sheet.lines[x], &sheet.lines[y]);
                                    (a.para0, a.byte0).cmp(&(b.para0, b.byte0)).then(a.y_mm.total_cmp(&b.y_mm))
                                });
                            // (An empty paragraph has to fit too: MEASURED on LibreOffice 26.8.3.1,
                            // 2026-12-26, with one of 70pt beside eight lines of text)
                            if let Some(j) = first.filter(|&j| !sheet.lines[j].cells.is_empty() || sheet.lines[j].para0 != usize::MAX || typeset::picture_alone(sheet, &sheet.lines[j])) {
                                firsts.push((c, j));
                            }
                        }
                        if firsts.iter().any(|&(_, j)| over(j)) {
                            for j in placed {
                                if !hiku.contains(&j) {
                                    hiku.push(j);
                                }
                            }
                        }
                    }
                }
            }
            // **A page keeps the space the paragraph at its top asks for**
            // (`w:spacing w:before`, ECMA-376 17.3.1.33), whether the page
            // was broken by hand or filled up by itself. Word's business
            // plan e22e6b47 prints the 8pt above the `Heading 1` that opens
            // its body section and the 6pt above every `Heading 2` that
            // opens a page of its own; without them our text sat 8pt and
            // 6pt high (2026-09-22)
            let mut atama = hako.map(|(a, _)| a).or(tall_top).map(|a| a + typeset::BASE_UP_MM).unwrap_or(line.y_mm);
            // **The space belongs to the paragraph that starts the page**,
            // which is the line pulled down to keep a paragraph whole when
            // there is one, not the line whose overflow broke the page
            // (the lines of table cells carry it for a row that goes on, below)
            let before = |l: &typeset::Line| if l.cell.is_some() { 0.0 } else { l.before_mm };
            let mut mae = before(line);
            for &j in &hiku {
                if sheet.lines[j].y_mm < atama {
                    atama = sheet.lines[j].y_mm;
                    mae = before(&sheet.lines[j]);
                }
            }
            // LibreOffice keeps that space only after a break the file states (`HasParaSpaceAtPages`):
            // a page that was full begins with the text itself
            if sheet.odf_source && !forced {
                mae = 0.0;
            }
            // The page begins with the top of the row when the row begins there, and with the line
            // above the row and the padding of the cell when the row goes on from the page before
            // (MEASURED on LibreOffice 26.8.3.1, 2026-12-26, with lines of 0.5pt to 3pt and
            // paddings of 0pt and 1.5pt)
            let mut row_top = None;
            if sheet.odf_source && !forced && hako.is_none() && tall_top.is_none() {
                let head = hiku.iter().copied().fold(li, |a, j| if sheet.lines[j].y_mm < sheet.lines[a].y_mm { j } else { a });
                if let Some((t, ri, _)) = sheet.lines[head].cell.filter(|c| c.0 < usize::MAX / 2) {
                    let in_row = |j: usize| matches!(sheet.lines[j].cell, Some((tt, rr, _)) if tt == t && rr == ri);
                    if order[..oi].iter().any(|&j| in_row(j) && !hiku.contains(&j)) {
                        atama -= cell_above(sheet.lines[head].cell);
                        // (and with the space above the paragraph, also when the paragraph itself
                        // goes on from the page before)
                        mae = sheet.lines[head].before_mm;
                    } else if let Some(&(a, _)) = waku.get(&(t, ri)) {
                        row_top = Some(a);
                        atama = a + typeset::BASE_UP_MM;
                    }
                }
            }
            // A page that the fold into columns made starts where the fold put its top, whichever
            // column holds the highest line
            if let (true, true, Some(b)) = (folded, forced, last_break) {
                atama = b;
                mae = 0.0;
            }
            // **改ページが続いた分は、白い紙を挟みます。** まとめて1回に
            // すると2枚ぶんが1枚に潰れます
            let tsukaeru = (base_next.height_mm - base_next.top_mm - base_next.bottom_mm).max(1.0);
            // The number of the first page made here: a section that restarts the numbering
            // starts it again; the others go on
            let page_sec = num_sect_of(atama.min(line.y_mm));
            let first_number = if page_sec != num_sec_now {
                start_of(page_sec).unwrap_or(num_now + 1)
            } else {
                num_now + 1
            };
            num_sec_now = page_sec;
            let n_pages = kaisu.max(1);
            let mut next = base_next;
            for (j, number) in (first_number..).enumerate().take(n_pages) {
                next = paper_of_page(base_next, first_here && j == 0, number);
                num_now = number;
                if j + 1 < n_pages {
                    let zure = tsukaeru * (n_pages - 1 - j) as f32;
                    offsets.push(atama - next.top_mm - typeset::BASE_UP_MM - zure);
                    header_h.push(0.0);
                    papers.push(next);
                    starts.push(atama - zure);
                    notes.push(Vec::new());
                }
            }
            offsets.push(atama - next.top_mm - typeset::BASE_UP_MM - repeat - mae);
            header_h.push(repeat);
            papers.push(next);
            // **The page starts at the highest thing that moved to it**, not
            // at the line that ran over. A heading pulled down by
            // `w:keepNext` (ECMA-376 17.3.1.15) and the top of a table row
            // that moves whole both sit above that line, and everything that
            // finds its page by `starts` (the screen's pages, the pictures,
            // the rules) put them on the page before. The business plan
            // e22e6b47 drew "Company ownership/legal entity" and the arrow of
            // the row under it below the footer of the page before
            // (2026-09-23)
            let mut kiri = line.y_mm;
            if let Some(a) = hako.map(|(a, _)| a).or(tall_top).or(row_top) {
                kiri = kiri.min(a);
            }
            for &j in &hiku {
                kiri = kiri.min(sheet.lines[j].y_mm);
            }
            starts.push(kiri);
            // 行が次の頁へ動けば、**その行に付いた脚注も一緒に動く**
            let mut here = Vec::new();
            for &j in &hiku {
                let y = sheet.lines[j].y_mm;
                notes.last_mut().unwrap().retain(|&i| {
                    let goes = (sheet.notes[i].at_y - y).abs() < 0.01;
                    if goes {
                        here.push(i);
                    }
                    !goes
                });
            }
            here.sort_unstable();
            note_h = add + here.iter().map(|&i| &sheet.notes[i]).filter(|n| n.col.is_none()).map(|n| n.h_mm).sum::<f32>();
            here.extend(mine.iter().copied());
            notes.push(here);
            // 引き下ろした行を新しい頁へ移す
            for j in hiku {
                pages[j] = offsets.len();
            }
        } else {
            notes.last_mut().unwrap().extend(mine.iter().copied());
            note_h += add;
        }
        pages[li] = offsets.len();
    }
    let roll = starts.clone();
    Pagination { pages, offsets, papers, starts, roll, notes, header_h }
}

/// **A row of an odt that is higher than its text and breaks over pages ends where LibreOffice ends
/// it.** The whole foot of the page before counts as height of the row, so the rest of the row is
/// its height less that, and at least as high as the text that is left (MEASURED on LibreOffice
/// 26.8.3.1, 2026-12-26). The continuous sheet has the row in one piece, so its foot is moved
fn close_split_rows(sheet: &mut Sheet, page: &typeset::PageSetup) {
    if !sheet.odf_source || !sheet.folded_pages.is_empty() {
        return;
    }
    for (t, r) in sheet.roomy_rows.clone() {
        // (A table inside a cell breaks with the row that holds it)
        if t >= usize::MAX / 2 {
            continue;
        }
        let boxes = |row: usize| sheet.cell_boxes.iter().filter(move |b| b.table == t && b.row == row);
        let Some(top) = boxes(r).map(|b| b.top_mm).reduce(f32::min) else { continue };
        let Some(bottom) = boxes(r + 1).map(|b| b.top_mm).reduce(f32::min).or(boxes(r).map(|b| b.top_mm + b.h_mm).reduce(f32::max)) else { continue };
        let pg = paginate_full(sheet, Paper::from_page(page));
        // (A cell merged downwards has lines beside the rows below, and those of the rows above
        // may reach into this one)
        let inside = |l: &typeset::Line| l.cell.is_some_and(|c| c.0 == t || c.0 >= usize::MAX / 2) && l.y_mm > top && l.y_mm < bottom;
        let mine: Vec<usize> = (0..sheet.lines.len()).filter(|&i| inside(&sheet.lines[i])).collect();
        let on = |i: &usize| pg.pages[*i].max(1) - 1;
        let (Some(first), Some(last)) = (mine.iter().map(on).min(), mine.iter().map(on).max()) else { continue };
        if first == last {
            continue;
        }
        let body = |k: usize| pg.papers[k].top_mm + pg.header_h[k];
        // (A row that went to the next page whole begins at the top of that page)
        if top > pg.offsets[last] + body(last) - 0.05 {
            continue;
        }
        let foot = |k: usize| {
            let notes: f32 = pg.notes[k].iter().map(|&i| sheet.notes[i].h_mm).sum();
            pg.papers[k].height_mm - pg.papers[k].bottom_mm - if notes > 0.0 { notes + NOTE_GAP_MM } else { 0.0 }
        };
        let used: f32 = (first..last).map(|k| foot(k) - if k == first { top - pg.offsets[k] } else { body(k) }).sum();
        let text = mine.iter().map(|&i| sheet.lines[i].y_mm + typeset::foot_mm(sheet, &sheet.lines[i])).fold(top, f32::max);
        let rest = bottom - top - used;
        if rest <= 0.0 {
            continue;
        }
        let by = (rest - (bottom - pg.offsets[last] - body(last))).max(text - bottom);
        if by.abs() > 0.02 {
            sheet.stretch(bottom, by);
        }
    }
}

/// **The dash pattern (mm) of a dotted or dashed border**, as [`typeset::Rule::dash`] names it
/// (ECMA-376 17.18.2); `None` is a solid line. The unit is the width of the line, at least
/// 0.25 mm, so that a thin dotted line still shows its dots
pub fn dash_pattern(kind: u8, width_mm: f32) -> Option<Vec<f32>> {
    if kind > typeset::ODF_DASH {
        // LibreOffice's lengths, the same for lines of 0.5pt and 1pt (MEASURED on 26.8.3.1,
        // 2026-12-26; kinds 3 and 4 were in no file and are not measured)
        let pt = |v: &[f32]| Some(v.iter().map(|x| x * 25.4 / 72.0).collect());
        return match kind - typeset::ODF_DASH {
            1 => pt(&[0.5, 1.0]),
            2 => pt(&[8.0, 2.5]),
            3 => pt(&[8.0, 2.5, 2.5, 2.5]),
            4 => pt(&[8.0, 2.5, 2.5, 2.5, 2.5, 2.5]),
            5 => pt(&[3.0, 1.0]),
            _ => None,
        };
    }
    let u = width_mm.max(0.25);
    match kind {
        1 => Some(vec![u, 2.0 * u]),
        2 => Some(vec![4.0 * u, 2.0 * u]),
        3 => Some(vec![4.0 * u, 2.0 * u, u, 2.0 * u]),
        4 => Some(vec![4.0 * u, 2.0 * u, u, 2.0 * u, u, 2.0 * u]),
        5 => Some(vec![4.0 * u, u]),
        _ => None,
    }
}

/// **The page (0 based) of each rule that closes a table**, by the number of the rule: the page
/// the last row of the table ends on. A rule is put on a page by its height, and the text after a
/// table that fills its page begins the next one, so the bottom of such a table was drawn above
/// that text. A rule another table begins at is left out
pub fn table_ends(sheet: &Sheet, pn: &Pagination) -> std::collections::HashMap<usize, usize> {
    use std::collections::HashMap;
    #[derive(Clone, Copy)]
    struct Edge {
        row: usize,
        bottom: f32,
        x: (f32, f32),
    }
    let mut end: HashMap<usize, Edge> = HashMap::new();
    for b in &sheet.cell_boxes {
        let e = end.entry(b.table).or_insert(Edge { row: b.row, bottom: b.top_mm + b.h_mm, x: (b.x_mm, b.x_mm + b.w_mm) });
        e.row = e.row.max(b.row);
        e.bottom = e.bottom.max(b.top_mm + b.h_mm);
        e.x = (e.x.0.min(b.x_mm), e.x.1.max(b.x_mm + b.w_mm));
    }
    let mut page: HashMap<usize, usize> = HashMap::new();
    for (i, line) in sheet.lines.iter().enumerate() {
        let Some((t, r, _)) = line.cell else { continue };
        if end.get(&t).is_some_and(|e| e.row == r) {
            let k = pn.pages.get(i).copied().unwrap_or(1).max(1) - 1;
            let p = page.entry(t).or_insert(k);
            *p = (*p).max(k);
        }
    }
    let mut out = HashMap::new();
    let last = pn.offsets.len().saturating_sub(1);
    for (t, e) in &end {
        let Some(&k) = page.get(t).filter(|k| **k < last) else { continue };
        // 1 mm is more than the lines of a double or triple border spread
        let near = |y: f32| (y - e.bottom).abs() < 1.0;
        if sheet.cell_boxes.iter().any(|b| b.table != *t && near(b.top_mm)) {
            continue;
        }
        for (i, r) in sheet.rules.iter().enumerate() {
            let inside = r.at[0].min(r.at[2]) >= e.x.0 - 0.6 && r.at[0].max(r.at[2]) <= e.x.1 + 0.6;
            // (a rule under the first line of the next page is on that page)
            if inside && near(r.at[1]) && near(r.at[3]) && pn.starts.get(k + 1).is_none_or(|y| r.at[1] < y + 1.0) {
                out.insert(i, k);
            }
        }
    }
    out
}

/// **The rule that closes a table fragment at the foot of a page.** When a table breaks between
/// two rows, the horizontal rule between them is the top of the fragment on the next page and
/// the bottom of the fragment on the page before (Word and LibreOffice draw both). The layout
/// gives that rule once, at the row boundary, and the pagination puts it on the next page, so
/// the page before ended with an open edge.
///
/// Returns `(page, rule)` for the copy that belongs to the page before, `page` being 0 based and
/// the rule's y measured from the top of that page's paper (not the scroll). The PDF and the
/// screen both take their rules from here. A row that is cut between its own lines is no break
/// between rows and gets none.
pub fn split_edges(sheet: &Sheet, pn: &Pagination) -> Vec<(usize, typeset::Rule)> {
    use std::collections::HashMap;
    // (table, row) -> (first page, last page) of the lines of its cells, 0 based
    let mut span: HashMap<(usize, usize), (usize, usize)> = HashMap::new();
    for (i, line) in sheet.lines.iter().enumerate() {
        let Some((t, r, _)) = line.cell else { continue };
        let k = pn.pages.get(i).copied().unwrap_or(1).max(1) - 1;
        let e = span.entry((t, r)).or_insert((k, k));
        e.0 = e.0.min(k);
        e.1 = e.1.max(k);
    }
    // (table, row) -> top of the row, and the table's left and right edges
    let mut top: HashMap<(usize, usize), f32> = HashMap::new();
    let mut side: HashMap<usize, (f32, f32)> = HashMap::new();
    for b in &sheet.cell_boxes {
        let t = top.entry((b.table, b.row)).or_insert(b.top_mm);
        *t = t.min(b.top_mm);
        let s = side.entry(b.table).or_insert((b.x_mm, b.x_mm + b.w_mm));
        s.0 = s.0.min(b.x_mm);
        s.1 = s.1.max(b.x_mm + b.w_mm);
    }
    let mut out = Vec::new();
    for (&(t, r), &(first, _)) in &span {
        if r == 0 {
            continue;
        }
        let Some(&(_, before)) = span.get(&(t, r - 1)) else { continue };
        // the rows are on different pages and the row before ends on the page before
        if before >= first || first == 0 {
            continue;
        }
        let (Some(&y), Some(&(x0, x1))) = (top.get(&(t, r)), side.get(&t)) else { continue };
        let off = pn.offsets.get(before).copied().unwrap_or(0.0);
        for rule in &sheet.rules {
            let horizontal = (rule.at[1] - rule.at[3]).abs() < 0.01;
            // 1 mm is more than the lines of a double or triple border spread, and less than a row
            if horizontal && (rule.at[1] - y).abs() < 1.0 && rule.at[0].min(rule.at[2]) >= x0 - 0.6 && rule.at[0].max(rule.at[2]) <= x1 + 0.6 {
                let mut copy = *rule;
                copy.at[1] -= off;
                copy.at[3] -= off;
                out.push((before, copy));
            }
        }
    }
    out
}

/// 見出しの行1行ぶんの見当(mm)。**行の高さは紙面が持っていない**ので、
/// 繰り返す高さを測るときの下駄にします
const LINE_GUESS_MM: f32 = 7.0;

pub use typeset::NOTE_GAP_MM;

/// 下線と取り消し線。フォントが持っていないので線として引く。
fn rule(l: &PdfLayerReference, f: &CharFormat, x: f32, y: f32, w: f32, pt: f32) {
    let em = pt * 25.4 / 72.0;
    for (on, dy) in [(f.underline, -em * 0.18), (f.strike, em * 0.28)] {
        if !on {
            continue;
        }
        l.add_line(Line {
            points: vec![
                (Point::new(Mm(x), Mm(y + dy)), false),
                (Point::new(Mm(x + w), Mm(y + dy)), false),
            ],
            is_closed: false,
        });
    }
}

#[cfg(test)]
mod tests {

    /// A table row that does not fit at the foot of a page moves whole,
    /// its empty cells included (the first row of a table in Word's event
    /// brochure, whose empty cells stayed behind)
    #[test]
    fn an_empty_cell_moves_with_its_row() {
        let para = |t: &str| typeset::Paragraph {
            runs: vec![typeset::Run { text: t.into(), size_pt: None, font: None, fmt: Default::default() }],
            ..Default::default()
        };
        let mut d = typeset::Document::default();
        for _ in 0..34 {
            d.push_para(para("本文です。"));
        }
        let cell = |t: &str| typeset::Cellbox { paragraphs: vec![para(t)], ..Default::default() };
        d.blocks.push(typeset::Block::Table(typeset::Table {
            col_mm: vec![40.0, 40.0],
            rows: vec![vec![cell(""), cell("字")]],
            row_mm: vec![45.0],
            row_exact: vec![true],
            ..Default::default()
        }));
        let (sheet, page, _) = doc_to_sheet(&d, None).expect("not laid out");
        let pg = paginate_full(&sheet, Paper::from_page(&page));
        let of = |c: usize| {
            let i = sheet.lines.iter().position(|l| l.cell.is_some_and(|(_, _, cc)| cc == c)).expect("no cell line");
            pg.pages[i]
        };
        assert!(of(1) > 1, "the case this test is for does not arise: the row fits on page 1");
        assert_eq!(of(0), of(1), "the empty cell stayed behind its row");
    }

    /// A hard page break before a table whose centred cell holds a table: the page starts at the
    /// top of the outer row, so that the row is not moved up by the height of what is above the
    /// table inside the cell (LibreOffice 25.2, `6418b60a`: the contents page of a business plan).
    /// The file has a paragraph, then a table that starts a page, whose row is 24.9cm high: a
    /// picture 24.8cm high in the left cell, a table and six lines in the right cell, centred
    #[test]
    fn a_page_break_before_a_table_with_a_table_in_a_centred_cell_starts_at_the_outer_row() {
        let bytes = include_bytes!("../../odt/testdata/centred-nested-after-break.odt");
        let (d, _) = odt::read(std::io::Cursor::new(&bytes[..])).expect("not read");
        let (sheet, page, _) = doc_to_sheet(&d, None).expect("not laid out");
        let pg = paginate_full(&sheet, Paper::from_page(&page));
        let at = |t: &str| {
            let i = sheet.lines.iter().position(|l| l.cells.iter().map(|x| x.ch).collect::<String>() == t).expect("no such line");
            (pg.pages[i], (sheet.lines[i].y_mm - pg.offsets[pg.pages[i] - 1]) / 25.4 * 72.0)
        };
        let (page_no, y) = at("Heading");
        // LibreOffice 25.2.3.2 puts the heading of the nested table at 372.0 - 12 (top of the
        // line) on page 2; the row starts at the top margin, so the content sits in the middle
        assert_eq!(page_no, 2);
        assert!((y - 372.0).abs() < 12.0, "the nested table is at {y}pt");
    }

    /// An empty line of an odt table cell needs less room below its baseline than a docx line box
    #[test]
    fn an_empty_line_of_an_odt_cell_needs_the_foot_of_a_line_of_text() {
        assert!((typeset::empty_foot_mm(true) - 1.19).abs() < 0.01);
        assert!(typeset::empty_foot_mm(false) > 2.0);
    }

    /// A table in a document with `n_before` plain lines in front of it, laid out and paginated;
    /// the result is the page of every line of every cell, as (cell, text, page)
    fn rows_on_pages(odf: bool, n_before: usize, keep: bool, cells: &[(usize, Option<f32>)]) -> Vec<(usize, String, usize)> {
        let para = |t: &str, size: Option<f32>| typeset::Paragraph {
            runs: vec![typeset::Run { text: t.into(), size_pt: size, font: None, fmt: Default::default() }],
            ..Default::default()
        };
        let mut d = typeset::Document::default();
        d.odf_source = odf;
        d.font = Some("Liberation Serif".into());
        for _ in 0..n_before {
            d.push_para(para("body", None));
        }
        // Each cell is (number of lines, size of its first line)
        let cellbox = |c: usize, n: usize, size: Option<f32>| typeset::Cellbox {
            paragraphs: (0..n).map(|i| para(&format!("c{c}l{i}"), if i == 0 { size } else { None })).collect(),
            ..Default::default()
        };
        d.blocks.push(typeset::Block::Table(typeset::Table {
            col_mm: vec![40.0; cells.len()],
            rows: vec![cells.iter().enumerate().map(|(c, (n, sz))| cellbox(c, *n, *sz)).collect()],
            row_mm: vec![0.0],
            row_exact: vec![false],
            row_keep: vec![keep],
            ..Default::default()
        }));
        let (sheet, page, _) = doc_to_sheet(&d, None).expect("not laid out");
        let pg = paginate_full(&sheet, Paper::from_page(&page));
        let mut out = Vec::new();
        for (i, l) in sheet.lines.iter().enumerate() {
            if let Some((_, _, c)) = l.cell {
                let t: String = l.cells.iter().map(|x| x.ch).collect();
                if !t.is_empty() {
                    out.push((c, t, pg.pages[i]));
                }
            }
        }
        out
    }

    /// The number of lines in front of a table that leaves room for `room` lines on the page
    fn lines_before(room: usize) -> usize {
        let one = rows_on_pages(true, 0, false, &[(1, None)]);
        assert_eq!(one[0].2, 1);
        // The page holds `per_page` plain lines (found by laying out, not assumed)
        let mut d = typeset::Document::default();
        d.font = Some("Liberation Serif".into());
        for _ in 0..200 {
            d.push_para(typeset::Paragraph {
                runs: vec![typeset::Run { text: "body".into(), size_pt: None, font: None, fmt: Default::default() }],
                ..Default::default()
            });
        }
        let (sheet, page, _) = doc_to_sheet(&d, None).expect("not laid out");
        let pg = paginate_full(&sheet, Paper::from_page(&page));
        let per_page = pg.pages.iter().filter(|&&p| p == 1).count();
        per_page - room
    }

    /// An ODF row breaks between the lines of its cells, as LibreOffice does when "allow row to
    /// break across pages" is on; the same row in a docx that fits a page goes to the next one
    #[test]
    fn an_odf_row_breaks_between_lines_and_a_docx_row_moves_whole() {
        let n = lines_before(3);
        let odf = rows_on_pages(true, n, false, &[(8, None), (8, None)]);
        assert!(odf.iter().any(|(_, _, p)| *p == 1) && odf.iter().any(|(_, _, p)| *p == 2), "{odf:?}");
        // Both cells give the same lines to the first page
        let on1 = |c: usize| odf.iter().filter(|(cc, _, p)| *cc == c && *p == 1).count();
        assert_eq!(on1(0), on1(1));
        let docx = rows_on_pages(false, n, false, &[(8, None), (8, None)]);
        assert!(docx.iter().all(|(_, _, p)| *p == 2), "{docx:?}");
    }

    /// Pages break between the rows beside a cell that is merged over them. The rows that fit stay,
    /// and the lines of the merged cell go with the row they stand beside
    #[test]
    fn a_page_breaks_between_the_rows_beside_a_merged_cell() {
        let para = |t: String| typeset::Paragraph {
            runs: vec![typeset::Run { text: t, size_pt: None, font: None, fmt: Default::default() }],
            ..Default::default()
        };
        let mut d = typeset::Document { font: Some("Liberation Serif".into()), ..Default::default() };
        for _ in 0..lines_before(6) {
            d.push_para(para("body".into()));
        }
        // Four rows of two lines beside one cell of eight lines
        let row = |r: usize| {
            let merged = typeset::Cellbox {
                paragraphs: if r == 0 { (0..8).map(|i| para(format!("m{i}"))).collect() } else { vec![para(String::new())] },
                v_merge: if r == 0 { typeset::VMerge::Start } else { typeset::VMerge::Continue },
                ..Default::default()
            };
            vec![merged, typeset::Cellbox { paragraphs: (0..2).map(|i| para(format!("r{r}l{i}"))).collect(), ..Default::default() }]
        };
        d.blocks.push(typeset::Block::Table(typeset::Table { col_mm: vec![40.0; 2], rows: (0..4).map(row).collect(), row_mm: vec![0.0; 4], ..Default::default() }));
        let (sheet, page, _) = doc_to_sheet(&d, None).expect("not laid out");
        let pg = paginate_full(&sheet, Paper::from_page(&page));
        let page_of = |t: &str| sheet.lines.iter().position(|l| l.text() == t).map(|i| pg.pages[i]).unwrap();
        assert_eq!((page_of("r0l0"), page_of("m0")), (1, 1));
        assert_eq!((page_of("r3l1"), page_of("m7")), (2, 2));
        for r in 0..4 {
            assert_eq!(page_of(&format!("r{r}l0")), page_of(&format!("r{r}l1")), "row {r} is whole");
            assert_eq!(page_of(&format!("m{}", 2 * r + 1)), page_of(&format!("r{r}l1")), "the merged cell beside row {r}");
        }
    }

    /// `fo:keep-together="always"` keeps an ODF row whole
    #[test]
    fn an_odf_row_that_keeps_together_moves_whole() {
        let n = lines_before(3);
        let rows = rows_on_pages(true, n, true, &[(8, None), (8, None)]);
        assert!(rows.iter().all(|(_, _, p)| *p == 2), "{rows:?}");
    }

    /// A row taller than a page, kept together, starts at the top of a page; one that may break
    /// begins where it is (LibreOffice 25.2.3.2)
    #[test]
    fn a_kept_row_taller_than_a_page_starts_a_page() {
        let n = lines_before(5);
        let kept = rows_on_pages(true, n, true, &[(70, None), (3, None)]);
        assert!(kept.iter().filter(|(c, _, _)| *c == 0).map(|(_, _, p)| *p).min() == Some(2), "{kept:?}");
        let loose = rows_on_pages(true, n, false, &[(70, None), (3, None)]);
        assert!(loose.iter().filter(|(c, _, _)| *c == 0).map(|(_, _, p)| *p).min() == Some(1), "{loose:?}");
    }

    /// When the first line of one cell does not fit at the foot of the page, the lines that the
    /// other cells already put there go to the next page with it (LibreOffice 25.2.3.2, whichever
    /// of the cells comes first)
    #[test]
    fn a_first_line_that_does_not_fit_takes_the_row_to_the_next_page() {
        // The first line of cell 1 is tall and does not fit in the room of one line; cell 0
        // has lines that would
        for tall in [1usize, 0] {
            let mut cells = [(3usize, None), (3usize, None)];
            cells[tall] = (2, Some(28.0));
            let n = lines_before(1);
            let rows = rows_on_pages(true, n, false, &cells);
            assert!(rows.iter().all(|(_, _, p)| *p == 2), "tall cell {tall}: {rows:?}");
        }
        // The first lines all fit and only the later ones do not: the row breaks between lines
        let n = lines_before(3);
        let rows = rows_on_pages(true, n, false, &[(6, None), (6, None)]);
        assert!(rows.iter().any(|(_, _, p)| *p == 1) && rows.iter().any(|(_, _, p)| *p == 2), "{rows:?}");
    }

    /// An ODF table of one row, laid out and paginated: the page of every line of text, as
    /// (cell, text, page). `row` sets the row's `keep` and fixed height (mm, 0 for none)
    fn odf_row_pages(n_before: usize, keep: bool, fixed_mm: f32, cells: Vec<typeset::Cellbox>) -> Vec<(usize, String, usize)> {
        let mut d = typeset::Document::default();
        d.odf_source = true;
        // A named face: a line's box comes from the face's ascent and descent
        d.font = Some("Liberation Serif".into());
        for _ in 0..n_before {
            d.push_para(typeset::Paragraph {
                runs: vec![typeset::Run { text: "body".into(), size_pt: None, font: None, fmt: Default::default() }],
                ..Default::default()
            });
        }
        d.blocks.push(typeset::Block::Table(typeset::Table {
            col_mm: vec![40.0; cells.len()],
            rows: vec![cells],
            row_mm: vec![fixed_mm],
            row_exact: vec![fixed_mm > 0.0],
            row_keep: vec![keep],
            ..Default::default()
        }));
        let (sheet, page, _) = doc_to_sheet(&d, None).expect("not laid out");
        let pg = paginate_full(&sheet, Paper::from_page(&page));
        let mut out = Vec::new();
        for (i, l) in sheet.lines.iter().enumerate() {
            if let Some((_, _, c)) = l.cell {
                let t: String = l.cells.iter().map(|x| x.ch).collect();
                if !t.is_empty() {
                    out.push((c, t, pg.pages[i]));
                }
            }
        }
        out
    }

    fn text_cell(c: usize, lines: usize, first_pt: Option<f32>) -> typeset::Cellbox {
        let para = |t: String, size: Option<f32>| typeset::Paragraph {
            runs: vec![typeset::Run { text: t, size_pt: size, font: None, fmt: Default::default() }],
            ..Default::default()
        };
        typeset::Cellbox {
            paragraphs: (0..lines).map(|i| para(format!("c{c}l{i}"), if i == 0 { first_pt } else { None })).collect(),
            ..Default::default()
        }
    }

    /// A cell that starts with a picture alone in its line (`mm` high), then `lines` lines of text
    fn picture_cell(c: usize, mm: f32, lines: usize) -> typeset::Cellbox {
        let img = ::image::RgbImage::from_pixel(4, 4, ::image::Rgb([200, 30, 30]));
        let mut buf = std::io::Cursor::new(Vec::new());
        ::image::DynamicImage::ImageRgb8(img).write_to(&mut buf, ::image::ImageFormat::Png).unwrap();
        let mut cell = text_cell(c, lines, None);
        cell.paragraphs.insert(
            0,
            typeset::Paragraph {
                images: vec![typeset::InlineImage {
                    shape: None,
                    bytes: std::sync::Arc::new(buf.into_inner()),
                    w_mm: mm,
                    h_mm: mm,
                    tex: None,
                    src: None,
                    off: 0,
                    fill: None,
                    parts: Vec::new(),
                    valign: Default::default(),
                }],
                ..Default::default()
            },
        );
        cell
    }

    /// A line is judged by the bottom of its box, which is the face's ascent and descent below its
    /// top: a first line of 40pt does not fit in the room that its baseline plus 0.28 em would
    /// have fitted in, so the row goes to the next page with the other cell's lines
    /// (LibreOffice 25.2.3.2, `a2_49`); with more room it stays and breaks between lines
    #[test]
    fn a_large_first_line_is_judged_by_its_whole_box() {
        let n = lines_before(2);
        let rows = odf_row_pages(n, false, 0.0, vec![text_cell(0, 3, None), text_cell(1, 2, Some(40.0))]);
        assert!(rows.iter().all(|(_, _, p)| *p == 2), "{rows:?}");
        let n = lines_before(8);
        let rows = odf_row_pages(n, false, 0.0, vec![text_cell(0, 3, None), text_cell(1, 2, Some(40.0))]);
        assert!(rows.iter().any(|(c, _, p)| *c == 1 && *p == 1), "{rows:?}");
    }

    /// A picture alone in the first line of a cell is a line like any other: when it does not fit,
    /// the lines that the other cell put on the page go with it (LibreOffice 25.2.3.2, `p_47` and
    /// `p_50`); when it fits, the row breaks after it (`p_46`)
    #[test]
    fn a_picture_alone_in_a_line_counts_as_the_first_line_of_its_cell() {
        let n = lines_before(3);
        let rows = odf_row_pages(n, false, 0.0, vec![text_cell(0, 3, None), picture_cell(1, 30.0, 2)]);
        assert!(rows.iter().all(|(_, _, p)| *p == 2), "{rows:?}");
        let n = lines_before(12);
        let rows = odf_row_pages(n, false, 0.0, vec![text_cell(0, 3, None), picture_cell(1, 30.0, 2)]);
        assert!(rows.iter().any(|(c, _, p)| *c == 0 && *p == 1), "{rows:?}");
    }

    /// A line that holds nothing but a low shape is as high as the shape with its margins; with
    /// the setting of the documents that come from Word it is at least as high as the text would
    /// be (LibreOffice 26.8.3.1, 2026-12-26), in the body and in a cell
    #[test]
    fn a_low_shape_alone_in_a_line_of_an_odt_keeps_the_height_of_the_text_only_with_the_setting() {
        let shape = |h: f32| typeset::InlineImage {
            bytes: Default::default(), shape: Some("<w:r/>".into()), w_mm: 20.0, h_mm: h, tex: None, src: None, off: 0, fill: None,
            parts: Vec::new(), valign: typeset::ImgVAlign::Margins { top_mm: 1.0, bottom_mm: 1.0 },
        };
        let para = |text: &str, images: Vec<typeset::InlineImage>| typeset::Paragraph {
            runs: vec![typeset::Run { text: text.into(), size_pt: None, font: None, fmt: Default::default() }],
            images,
            ..Default::default()
        };
        // The distance between the texts around the shape
        let gap = |h: f32, set: bool, cell: bool| {
            let mut d = typeset::Document::default();
            d.odf_source = true;
            d.font = Some("Liberation Serif".into());
            d.size_pt = Some(20.0);
            if set {
                d.odf_compat = Some(vec![("IgnoreTabsAndBlanksForLineCalculation".into(), "boolean".into(), "true".into())]);
            }
            let ps = vec![para("a", Vec::new()), para("", vec![shape(h)]), para("b", Vec::new())];
            if cell {
                d.blocks.push(typeset::Block::Table(typeset::Table {
                    col_mm: vec![100.0],
                    rows: vec![vec![typeset::Cellbox { paragraphs: ps, ..Default::default() }]],
                    ..Default::default()
                }));
            } else {
                ps.into_iter().for_each(|p| d.push_para(p));
            }
            let (sheet, _, _) = doc_to_sheet(&d, None).expect("not laid out");
            let y = |c: char| sheet.lines.iter().find(|l| l.cells.iter().any(|x| x.ch == c)).expect("line").y_mm;
            y('b') - y('a')
        };
        for cell in [false, true] {
            let (low, none) = (gap(3.0, true, cell), gap(3.0, false, cell));
            // (without the setting a line of 5mm between two of text)
            assert!((low - none - (gap(3.0, false, cell) - 10.0)).abs() < 1.0 && low > none + 2.0, "cell {cell}: {low} {none}");
            // A taller one is the same with and without it, and its margins count
            let (tall, tall_none) = (gap(30.0, true, cell), gap(30.0, false, cell));
            assert!((tall - tall_none).abs() < 0.01 && (tall_none - none - 27.0).abs() < 0.05, "cell {cell}: {tall} {tall_none} {none}");
        }
    }

    /// A row with a fixed height is not split: it goes whole to the next page when it does not
    /// fit (LibreOffice 25.2.3.2, SwRowFrame::IsRowSplitAllowed), and a row of the same cells
    /// with a minimum height is split between lines
    #[test]
    fn a_row_of_a_fixed_height_goes_whole_to_the_next_page() {
        let n = lines_before(4);
        let cells = || vec![text_cell(0, 6, None), text_cell(1, 6, None)];
        let fixed = odf_row_pages(n, false, 60.0, cells());
        assert!(fixed.iter().all(|(_, _, p)| *p == 2), "{fixed:?}");
        let loose = odf_row_pages(n, false, 0.0, cells());
        assert!(loose.iter().any(|(_, _, p)| *p == 1) && loose.iter().any(|(_, _, p)| *p == 2), "{loose:?}");
    }

    /// The print works a `REF` out again and leaves the document information
    /// as the file holds it (Word 16.0.20527, 2026-11-04: with the saved
    /// results `STALE` it printed the bookmark's text for `REF` and `STALE`
    /// for `TITLE`)
    #[test]
    fn the_print_works_a_ref_out_and_leaves_the_title() {
        let field = |prefix: &str, instr: &str| {
            let mut p = typeset::Paragraph {
                runs: vec![typeset::Run { text: format!("{prefix}STALE"), size_pt: None, font: None, fmt: Default::default() }],
                ..Default::default()
            };
            p.add_field(instr, prefix.len(), prefix.len() + 5);
            p
        };
        let mut target = typeset::Paragraph {
            runs: vec![typeset::Run { text: "the target".into(), size_pt: None, font: None, fmt: Default::default() }],
            ..Default::default()
        };
        target.add_bookmark("target");
        let mut d = typeset::Document::default();
        d.props.title = "Real Title".into();
        d.push_para(field("REF: ", " REF target \\h "));
        d.push_para(field("TITLE: ", " TITLE "));
        d.push_para(target);
        let (shown, _, _) = doc_laid(&d, None).expect("not laid out");
        let text = shown.body_text();
        assert!(text.contains("REF: the target"), "{text}");
        assert!(text.contains("TITLE: STALE"), "{text}");
        // The document the caller holds is not touched
        assert!(d.body_text().contains("REF: STALE"));
    }

    /// Shape text that names no colour takes the colour of the style's
    /// `a:fontRef`; a colour of its own wins
    #[test]
    fn shape_text_takes_the_font_colour_of_its_style() {
        let mut d = typeset::Document::plain("x");
        d.theme_colors = ["000000", "FFFFFF", "44546A", "E7E6E6", "4472C4", "ED7D31", "A5A5A5", "FFC000",
                          "5B9BD5", "70AD47", "0563C1", "954F72"].iter().map(|c| c.to_string()).collect();
        let xml = |rpr: &str| format!(
            r#"<wp:anchor><wp:extent cx="100" cy="100"/><a:graphic><a:graphicData><wps:wsp><wps:spPr><a:prstGeom prst="rect"/></wps:spPr><wps:style><a:fontRef idx="minor"><a:schemeClr val="lt1"/></a:fontRef></wps:style><wps:txbx><w:txbxContent><w:p><w:r>{rpr}<w:t>2</w:t></w:r></w:p></w:txbxContent></wps:txbx></wps:wsp></a:graphicData></a:graphic></wp:anchor>"#);
        let style = |x: &str| {
            let mut f = ooxml::foreign_shape_with(x, &d.theme_colors, &[]).expect("not read");
            shape_text_style(&d, x, f.font_ref.as_deref(), &mut f.look);
            f.look.text_fmt.color
        };
        assert_eq!(style(&xml("")).as_deref(), Some("FFFFFF"));
        assert_eq!(style(&xml(r#"<w:rPr><w:color w:val="C00000"/></w:rPr>"#)).as_deref(), Some("C00000"));
    }

    /// ASCII text in a shape takes the Latin face of the style chain and, when
    /// no style names one, the document's Latin default; the `w:eastAsia`
    /// face of the style is for East Asian text only (ECMA-376 17.3.2.26)
    #[test]
    fn ascii_shape_text_takes_the_latin_default_face() {
        let xml = |t: &str| format!(
            r#"<wp:anchor><wp:extent cx="100" cy="100"/><a:graphic><a:graphicData><wps:wsp><wps:spPr><a:prstGeom prst="rect"/></wps:spPr><wps:txbx><w:txbxContent><w:p><w:r><w:t>{t}</w:t></w:r></w:p></w:txbxContent></wps:txbx></wps:wsp></a:graphicData></a:graphic></wp:anchor>"#);
        let mut d = typeset::Document::plain("x");
        d.font = Some("MS Mincho".into());
        d.font_latin = Some("Microsoft Sans Serif".into());
        // The default style names only the East Asian face, as `Normal` does
        // in Word's business report
        d.styles.push(typeset::StyleInfo {
            id: "Normal".into(),
            kind: "paragraph".into(),
            default: true,
            look: typeset::StyleLook { font: Some("Meiryo UI".into()), ..Default::default() },
            ..Default::default()
        });
        let face = |t: &str| {
            let x = xml(t);
            let mut f = ooxml::foreign_shape_with(&x, &d.theme_colors, &[]).expect("not read");
            shape_text_style(&d, &x, f.font_ref.as_deref(), &mut f.look);
            f.look.text_fmt.font
        };
        assert_eq!(face("2").as_deref(), Some("Microsoft Sans Serif"));
        assert_eq!(face("箇").as_deref(), Some("Meiryo UI"));
    }

    /// A footer run that names no face takes the document's Latin default,
    /// and the PDF draws it in that face, not in the body's: the name has to
    /// reach the list of faces (Word's business report prints its footer in
    /// Microsoft Sans Serif and the body in MS Mincho)
    #[test]
    fn a_footer_is_drawn_in_the_latin_default_face() {
        let mut d = typeset::Document::plain("本文");
        d.font = Some("MS Mincho".into());
        d.font_latin = Some("Microsoft Sans Serif".into());
        d.footer = typeset::HeadFoot {
            paragraphs: typeset::Document::plain("www").paragraphs().cloned().collect(),
            ..Default::default()
        };
        let body = typeset::font::for_document(Some("MS Mincho")).unwrap().0.name.clone();
        let latin = typeset::font::for_document(Some("Microsoft Sans Serif")).unwrap().0.name.clone();
        let p = doc_pages(&d, None).expect("not laid out");
        let piece = p.leaves[0].pieces.iter().find(|x| x.text == "w").expect("the footer is not drawn");
        let drawn = p.fonts.get(piece.font as usize).map(|(n, _)| n.clone()).unwrap_or_default();
        assert!(drawn.starts_with(&latin), "the footer is drawn in {drawn}, not {latin}");
        if latin != body {
            assert_ne!(piece.font, 0, "the footer is drawn in the body face");
        }
    }

    /// A text box anchor for the tests: `content` is the inside of its `w:txbxContent`
    fn box_anchor(content: &str, body_pr: &str, cx: u32, cy: u32) -> String {
        format!(
            r#"<w:drawing><wp:anchor behindDoc="0" relativeHeight="251659264"><wp:positionH relativeFrom="column"><wp:posOffset>720000</wp:posOffset></wp:positionH><wp:positionV relativeFrom="paragraph"><wp:posOffset>360000</wp:posOffset></wp:positionV><wp:extent cx="{cx}" cy="{cy}"/><a:graphic><a:graphicData><wps:wsp><wps:spPr><a:prstGeom prst="rect"/><a:solidFill><a:srgbClr val="FFFFCC"/></a:solidFill></wps:spPr><wps:txbx><w:txbxContent>{content}</w:txbxContent></wps:txbx>{body_pr}</wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing>"#
        )
    }

    /// The document of one paragraph that anchors `anchor`, written and read again as a docx
    fn docx_with_anchor(anchor: String) -> typeset::Document {
        let mut d = typeset::Document::plain("本文");
        let Some(typeset::Block::Para(p)) = d.blocks.first_mut() else { panic!("no paragraph") };
        p.anchors.push(anchor);
        let mut buf = std::io::Cursor::new(Vec::new());
        ooxml::write(&d, &mut buf).expect("docx not written");
        ooxml::read(std::io::Cursor::new(buf.into_inner())).expect("docx not read").0
    }

    /// **The content of a text box is laid out as the body is** (ECMA-376 17.3.1, 17.4): a table
    /// puts its cells side by side, a centred paragraph is centred, and the text of the box
    /// starts inside the box's insets (21.1.2.1.1)
    #[test]
    fn a_text_box_is_laid_out_as_paragraphs_and_tables() {
        let content = r#"<w:p><w:r><w:t>UPPER</w:t></w:r></w:p><w:p><w:pPr><w:jc w:val="center"/></w:pPr><w:r><w:rPr><w:b/><w:color w:val="FF0000"/></w:rPr><w:t>MIDDLE</w:t></w:r></w:p><w:tbl><w:tblPr><w:tblW w:w="0" w:type="auto"/><w:tblBorders><w:top w:val="single" w:sz="8" w:color="000000"/><w:left w:val="single" w:sz="8" w:color="000000"/><w:bottom w:val="single" w:sz="8" w:color="000000"/><w:right w:val="single" w:sz="8" w:color="000000"/><w:insideH w:val="single" w:sz="8" w:color="000000"/><w:insideV w:val="single" w:sz="8" w:color="000000"/></w:tblBorders></w:tblPr><w:tblGrid><w:gridCol w:w="1500"/><w:gridCol w:w="1500"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tcW w:w="1500" w:type="dxa"/><w:shd w:val="clear" w:color="auto" w:fill="CCCCFF"/></w:tcPr><w:p><w:r><w:t>CELLA</w:t></w:r></w:p></w:tc><w:tc><w:tcPr><w:tcW w:w="1500" w:type="dxa"/></w:tcPr><w:p><w:r><w:t>CELLB</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"#;
        let d = docx_with_anchor(box_anchor(content, "<wps:bodyPr/>", 2_400_000, 1_500_000));
        assert!(!d.text_boxes.is_empty(), "the reader kept no blocks of the box");
        let p = super::doc_pages(&d, None).expect("no pages");
        let at = |t: &str| p.leaves[0].pieces.iter().find(|x| x.text == t).map(|x| (x.x_mm, x.y_mm));
        let first = |w: &str| at(&w.chars().next().unwrap().to_string()).unwrap_or_else(|| panic!("{w} is not drawn"));
        let (ux, uy) = first("UPPER");
        let (mx, my) = first("MIDDLE");
        let (cax, cay) = at("A").expect("CELLA is not drawn");
        let (cbx, cby) = at("B").expect("CELLB is not drawn");
        assert!(my < uy, "MIDDLE is not below UPPER");
        assert!(mx > ux + 5.0, "a centred paragraph starts at {mx}, UPPER at {ux}");
        assert!(cay < my, "the table is not below the paragraphs");
        assert!((cay - cby).abs() < 0.01, "the two cells are not on one row: {cay} {cby}");
        assert!(cbx > cax + 10.0, "the second cell is not beside the first: {cax} {cbx}");
        // the table's rules and the shading of its cell are drawn, over the box's own fill
        assert!(p.leaves[0].rules.len() >= 4, "{} rules", p.leaves[0].rules.len());
        assert!(p.leaves[0].fills.iter().any(|f| f.rgb.2 > 0.99 && f.rgb.0 < 0.81), "no cell shading");
    }

    /// An odt with this body, these automatic styles and this footer on an A4 page of 2cm margins
    fn odt_with(body: &str, auto: &str, footer: &str) -> typeset::Document {
        odt_with_files(body, auto, footer, &[])
    }

    /// [`odt_with`] with these files in the package too
    fn odt_with_files(body: &str, auto: &str, footer: &str, files: &[(&str, &[u8])]) -> typeset::Document {
        odt_with_styles(body, auto, footer, "", files)
    }

    /// An odt that defines these named styles too
    fn odt_with_styles(body: &str, auto: &str, footer: &str, named: &str, files: &[(&str, &[u8])]) -> typeset::Document {
        use std::io::Write;
        let ns = r#"xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0""#;
        let content = format!(r#"<office:document-content {ns}><office:automatic-styles>{auto}</office:automatic-styles><office:body><office:text>{body}</office:text></office:body></office:document-content>"#);
        let styles = format!(r#"<office:document-styles {ns}><office:styles>{named}</office:styles><office:automatic-styles>{auto}<style:page-layout style:name="pm1"><style:page-layout-properties fo:page-width="21cm" fo:page-height="29.7cm" fo:margin-top="2cm" fo:margin-bottom="2cm" fo:margin-left="2cm" fo:margin-right="2cm"/></style:page-layout></office:automatic-styles><office:master-styles><style:master-page style:name="Standard" style:page-layout-name="pm1"><style:footer><text:p>{footer}</text:p></style:footer></style:master-page></office:master-styles></office:document-styles>"#);
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let opt = zip::write::SimpleFileOptions::default();
        for (n, t) in [("mimetype", "application/vnd.oasis.opendocument.text"), ("content.xml", content.as_str()), ("styles.xml", styles.as_str())] {
            z.start_file(n, opt).unwrap();
            z.write_all(t.as_bytes()).unwrap();
        }
        for (n, b) in files {
            z.start_file(*n, opt).unwrap();
            z.write_all(b).unwrap();
        }
        let bytes = z.finish().unwrap().into_inner();
        odt::read(std::io::Cursor::new(bytes)).expect("odt not read").0
    }

    /// One box stands round neighbouring runs of the same border, a border takes room in an odt,
    /// and an underline is drawn with the kind and the colour of the run
    #[test]
    fn borders_and_underlines_of_text_are_drawn_as_the_file_says() {
        let auto = r##"<style:style style:name="P" style:family="paragraph"><style:text-properties fo:font-size="12pt"/></style:style><style:style style:name="B" style:family="text"><style:text-properties fo:border="0.5pt solid #ff0000" fo:padding="1pt"/></style:style><style:style style:name="C" style:family="text"><style:text-properties fo:border="0.5pt solid #ff0000" fo:padding="1pt" fo:color="#0000ff"/></style:style><style:style style:name="U" style:family="text"><style:text-properties style:text-underline-style="dash" style:text-underline-color="#00ff00"/></style:style>"##;
        let leaf = |a: &str, b: &str| {
            let d = odt_with(&format!(r#"<text:p text:style-name="P">a<text:span text:style-name="{a}">bb</text:span><text:span text:style-name="{b}">cc</text:span>d</text:p>"#), auto, "");
            doc_pages(&d, None).unwrap().leaves.remove(0)
        };
        let end = |l: &pdfw::Leaf| l.pieces.iter().map(|p| p.x_mm + p.w_mm).fold(0.0, f32::max);
        let plain = leaf("P", "P");
        let boxed = leaf("B", "C");
        let red = boxed.rules.iter().filter(|r| r.rgb.0 > 0.99 && r.rgb.1 < 0.01).count();
        assert_eq!((plain.rules.len(), red), (0, 4));
        // (0.5pt of line and 1pt of padding at both ends)
        assert!((end(&boxed) - end(&plain) - 3.0 * 25.4 / 72.0).abs() < 0.05, "{} {}", end(&boxed), end(&plain));
        let lined = leaf("U", "P");
        let p = lined.pieces.iter().find(|p| p.deco.is_some()).expect("no look");
        let l = pdfw::text_lines(p, (0.1, 0.05));
        assert_eq!((l.len(), l[0].dash.len(), l[0].rgb), (1, 2, Some((0.0, 1.0, 0.0))));
    }

    /// The styles of a frame at the place it states (`fr`), and centred on the page (`mid`)
    const FRAME_STYLES: &str = r##"<style:style style:name="fr" style:family="graphic"><style:graphic-properties style:wrap="none" style:horizontal-pos="from-left" style:horizontal-rel="paragraph" style:vertical-pos="from-top" style:vertical-rel="paragraph" fo:padding="0cm" fo:border="0.5pt solid #ff0000"/></style:style><style:style style:name="mid" style:family="graphic"><style:graphic-properties style:wrap="run-through" style:horizontal-pos="center" style:horizontal-rel="page" style:vertical-pos="from-top" style:vertical-rel="page" fo:padding="0cm" fo:border="none"/></style:style>"##;

    /// A frame of an odt that states only its least height (`fo:min-height`) is as high as what is
    /// in it, a table included, and the text goes round it at that height. It was taken as 0 high
    /// and nothing in it was drawn
    #[test]
    fn a_frame_of_an_odt_is_as_high_as_its_text_and_its_table() {
        let row = |t: &str| format!("<table:table-row><table:table-cell><text:p>{t}</text:p></table:table-cell></table:table-row>");
        let text: String = (0..6).map(|i| format!("<text:p>P{i}</text:p>")).collect();
        let table = format!("<table:table><table:table-column/>{}</table:table>", ["Q", "R", "S", "T", "U"].map(row).concat());
        let of = |inner: &str| {
            let d = odt_with(&format!(r#"<text:p><draw:frame draw:style-name="fr" text:anchor-type="paragraph" svg:x="0cm" svg:y="0cm" svg:width="8cm"><draw:text-box fo:min-height="0cm">{inner}</draw:text-box></draw:frame>Z</text:p>"#), FRAME_STYLES, "");
            let p = super::doc_pages(&d, None).expect("no pages");
            let ys = |t: &str| p.leaves[0].pieces.iter().filter(|x| x.text == t).map(|x| x.y_mm).collect::<Vec<_>>();
            let after = ys("Z");
            assert_eq!(after.len(), 1);
            (ys("P").len(), ys("U").first().copied(), ys("P").iter().copied().fold(f32::MAX, f32::min), after[0])
        };
        let (lines, _, lowest, after) = of(&text);
        assert_eq!(lines, 6);
        assert!(after < lowest - 2.0, "the text after the frame is at {after}, its last line at {lowest}");
        let (_, last_row, _, after) = of(&table);
        let last_row = last_row.expect("the last row of the table is not drawn");
        assert!(after < last_row - 2.0, "the text after the frame is at {after}, the last row at {last_row}");
        // A stated height that is more than the text needs stays
        let d = odt_with(r#"<text:p><draw:frame draw:style-name="fr" text:anchor-type="paragraph" svg:x="0cm" svg:y="0cm" svg:width="8cm"><draw:text-box fo:min-height="5cm"><text:p>a</text:p></draw:text-box></draw:frame>Z</text:p>"#, FRAME_STYLES, "");
        let sheet = doc_to_sheet(&d, None).expect("not laid out").0;
        let size = sheet.box_sizes.values().next().expect("no box size");
        assert!((size.h_mm - 50.0).abs() < 0.01 && size.w_mm.is_none(), "{size:?}");
    }

    /// A frame in the footer that states only its least width (`fo:min-width`) is as wide as its
    /// line, on each page with that page's number: LibreOffice writes the page number of a docx so
    #[test]
    fn a_frame_in_the_footer_of_an_odt_is_drawn_as_wide_as_its_page_number() {
        let body: String = (0..12).map(|i| format!(r#"<text:p text:style-name="{}">x</text:p>"#, if i == 0 { "Standard" } else { "Pb" })).collect();
        let auto = format!(r#"{FRAME_STYLES}<style:style style:name="Pb" style:family="paragraph"><style:paragraph-properties fo:break-before="page"/></style:style>"#);
        let footer = r#"<draw:frame draw:style-name="mid" text:anchor-type="paragraph" svg:y="28cm"><draw:text-box fo:min-height="0cm" fo:min-width="0.041cm"><text:p>- <text:page-number text:select-page="current">1</text:page-number> -</text:p></draw:text-box></draw:frame>"#;
        let d = odt_with(&body, &auto, footer);
        assert_eq!((d.footer.anchors.len(), d.footer.anchor_para.len()), (1, 1));
        let p = super::doc_pages(&d, None).expect("no pages");
        assert_eq!(p.leaves.len(), 12);
        for (k, leaf) in p.leaves.iter().enumerate() {
            let foot: Vec<_> = leaf.pieces.iter().filter(|x| x.y_mm < 25.0 && !x.text.trim().is_empty()).collect();
            let text: String = foot.iter().map(|x| x.text.as_str()).collect();
            assert_eq!(text.replace(' ', ""), format!("-{}-", k + 1));
            assert!(foot.iter().all(|x| (x.y_mm - foot[0].y_mm).abs() < 0.01), "page {}: more than one line", k + 1);
            let left = foot.iter().map(|x| x.x_mm).fold(f32::MAX, f32::min);
            assert!((95.0..105.0).contains(&left), "page {}: starts at {left}, not in the middle", k + 1);
        }
    }

    /// The styles of the tests of a page's foot: lines of 1cm, 25 of which fill a page of 25.7cm
    const FOOT_STYLES: &str = r##"<style:style style:name="L" style:family="paragraph"><style:paragraph-properties fo:line-height="1cm"/></style:style><style:style style:name="E" style:family="paragraph"><style:paragraph-properties fo:line-height="0.8cm"/></style:style><style:style style:name="Sp" style:family="paragraph"><style:paragraph-properties fo:line-height="1cm" fo:margin-top="0.5cm"/></style:style><style:style style:name="Pb" style:family="paragraph"><style:paragraph-properties fo:line-height="1cm" fo:margin-top="0.5cm" fo:break-before="page"/></style:style><style:style style:name="Co" style:family="table-column"><style:table-column-properties style:column-width="5cm"/></style:style><style:style style:name="Ro" style:family="table-row"><style:table-row-properties style:row-height="1.4cm"/></style:style><style:style style:name="Ce" style:family="table-cell"><style:table-cell-properties fo:border="1pt solid #000000"/></style:style>"##;

    fn foot_doc(lines: usize, rest: &str) -> typeset::Document {
        let mut d = odt_with(&format!("{}{rest}", r#"<text:p text:style-name="L">x</text:p>"#.repeat(lines)), FOOT_STYLES, "");
        d.footer = Default::default();
        d
    }

    /// The row at the top of a page keeps the line above it and the padding of its cells, also when
    /// it goes on from the page before (LibreOffice 26.8.3.1)
    #[test]
    fn a_row_at_the_top_of_a_page_of_an_odt_keeps_its_line_and_padding() {
        // The height above the page's foot of the first text of the second page, with the cell style `cell`
        let top = |cell: &str, rows: usize, lines: usize| {
            let auto = format!(r##"{FOOT_STYLES}<style:style style:name="C" style:family="table-cell"><style:table-cell-properties {cell}/></style:style>"##);
            let text = r#"<text:p text:style-name="L">x</text:p>"#.repeat(lines);
            let row = format!(r#"<table:table-row><table:table-cell table:style-name="C" office:value-type="string">{text}</table:table-cell></table:table-row>"#);
            let mut d = odt_with(&format!("<table:table><table:table-column/>{}</table:table>", row.repeat(rows)), &auto, "");
            d.footer = Default::default();
            let p = super::doc_pages(&d, None).expect("no pages");
            assert!(p.leaves.len() > 1);
            p.leaves[1].pieces[0].y_mm
        };
        let plain = |rows, lines| top(r#"fo:padding="0cm" fo:border="none""#, rows, lines);
        for (rows, lines) in [(40, 1), (1, 40), (8, 5)] {
            let was = plain(rows, lines);
            let pad = was - top(r#"fo:padding="0.2cm" fo:border="none""#, rows, lines);
            assert!((pad - 2.0).abs() < 0.03, "{rows} rows of {lines}: {pad}");
            let line = was - top(r##"fo:padding="0cm" fo:border="3pt solid #000000""##, rows, lines);
            assert!((line - 3.0 * 25.4 / 72.0).abs() < 0.03, "{rows} rows of {lines}: {line}");
        }
    }

    /// The space above a paragraph counts at the top of a page after a stated break, not where the
    /// page before was full (LibreOffice 26.8.3.1)
    #[test]
    fn a_full_page_of_an_odt_goes_on_without_the_space_above_the_paragraph() {
        let top = |rest: &str| {
            let p = super::doc_pages(&foot_doc(25, rest), None).expect("no pages");
            assert_eq!(p.leaves.len(), 2);
            p.leaves[0].pieces[0].y_mm - p.leaves[1].pieces[0].y_mm
        };
        let full = top(r#"<text:p text:style-name="Sp">y</text:p>"#);
        assert!(full.abs() < 0.05, "{full}");
        let stated = top(r#"<text:p text:style-name="Pb">y</text:p>"#);
        assert!((stated - 5.0).abs() < 0.05, "{stated}");
    }

    /// An empty paragraph of an odt goes to the next page when its whole line does not fit
    #[test]
    fn an_empty_paragraph_of_an_odt_needs_the_room_of_its_line() {
        let pages = |empty: &str| super::doc_pages(&foot_doc(25, &format!(r#"{empty}<text:p text:style-name="Pb">y</text:p>"#)), None).expect("no pages").leaves.len();
        assert_eq!((pages(""), pages(r#"<text:p text:style-name="E"/>"#)), (2, 3));
    }

    /// The bottom rule of a table that fills its page stands on that page
    #[test]
    fn the_bottom_rule_of_a_table_stays_on_its_page() {
        let table = r#"<table:table><table:table-column table:style-name="Co"/><table:table-row table:style-name="Ro"><table:table-cell table:style-name="Ce"><text:p>t</text:p></table:table-cell></table:table-row></table:table><text:p text:style-name="L">y</text:p>"#;
        let p = super::doc_pages(&foot_doc(24, table), None).expect("no pages");
        assert_eq!(p.leaves.len(), 2);
        let flat = |k: usize| p.leaves[k].rules.iter().filter(|r| (r.y1_mm - r.y2_mm).abs() < 0.01).count();
        assert_eq!((flat(0), flat(1)), (2, 0));
    }

    /// A cell that goes on over three pages has its upright borders and its fill on each of them,
    /// inside the margins, and is closed at the foot and at the top of each
    #[test]
    fn a_cell_over_pages_has_its_borders_and_its_fill_on_each_page() {
        let auto = r##"<style:style style:name="Gr" style:family="table-cell"><style:table-cell-properties fo:border="1pt solid #000000" fo:background-color="#dddddd"/></style:style>"##;
        let lines = r#"<text:p text:style-name="L">x</text:p>"#.repeat(60);
        let body = format!(r#"<table:table><table:table-column table:style-name="Co"/><table:table-row><table:table-cell table:style-name="Gr">{lines}</table:table-cell></table:table-row></table:table><text:p>y</text:p>"#);
        let mut d = odt_with(&body, &format!("{FOOT_STYLES}{auto}"), "");
        d.footer = Default::default();
        let p = super::doc_pages(&d, None).expect("no pages");
        assert_eq!(p.leaves.len(), 3);
        for (k, leaf) in p.leaves.iter().enumerate() {
            let inside = |y: f32| (19.9..=277.1).contains(&y);
            let upright: Vec<_> = leaf.rules.iter().filter(|r| (r.x1_mm - r.x2_mm).abs() < 0.01).collect();
            let flat = leaf.rules.iter().filter(|r| (r.y1_mm - r.y2_mm).abs() < 0.01).count();
            assert_eq!((upright.len(), flat, leaf.fills.len()), (2, 2, 1), "page {}", k + 1);
            assert!(leaf.rules.iter().all(|r| inside(r.y1_mm) && inside(r.y2_mm)), "page {}: {:?}", k + 1, leaf.rules.iter().map(|r| (r.y1_mm, r.y2_mm)).collect::<Vec<_>>());
            let high = (upright[0].y1_mm - upright[0].y2_mm).abs();
            let f = &leaf.fills[0];
            assert!(inside(f.y_mm) && inside(f.y_mm + f.h_mm) && (f.h_mm - high).abs() < 0.5, "page {}: {} {high}", k + 1, f.h_mm);
            assert!(k == 2 || high > 250.0, "page {}: {high}", k + 1);
        }
    }

    /// The header row repeated on a page stands above the row that goes on there, not over it
    #[test]
    fn a_repeated_header_stands_above_a_row_that_goes_on() {
        let row = |t: &str, n: usize| format!(r#"<table:table-row><table:table-cell table:style-name="Ce">{}</table:table-cell></table:table-row>"#, format!(r#"<text:p text:style-name="L">{t}</text:p>"#).repeat(n));
        let body = format!(r#"<table:table><table:table-column table:style-name="Co"/><table:table-header-rows>{}</table:table-header-rows>{}{}</table:table>"#, row("h", 1), row("a", 30), row("b", 2));
        let mut d = odt_with(&body, FOOT_STYLES, "");
        d.footer = Default::default();
        let p = super::doc_pages(&d, None).expect("no pages");
        let ys = |t: &str| p.leaves[1].pieces.iter().filter(|x| x.text == t).map(|x| x.y_mm).collect::<Vec<_>>();
        let (h, a, b) = (ys("h"), ys("a"), ys("b"));
        assert_eq!((h.len(), b.len()), (1, 2));
        // (it is as high as on the first page, 10mm and its line of 1pt)
        let gap = h[0] - a.iter().copied().fold(0.0, f32::max);
        assert!((gap - 10.35).abs() < 0.1, "{gap}");
        assert!(!a.is_empty() && a.iter().all(|y| *y < h[0] - 4.0) && b.iter().all(|y| *y < h[0] - 4.0), "{h:?} {a:?} {b:?}");
    }

    /// The text of the pages of an odt with `before` lines of 1cm and then a table of `rows`, each
    /// a row style and its cells; the page holds 25.7cm. Each is (page, text, mm below the page's top)
    fn table_on_pages(before: usize, rows: &[(&str, &[&str])], keeps: bool) -> Vec<(usize, String, f32)> {
        let auto = r##"<style:style style:name="Rh" style:family="table-row"><style:table-row-properties style:min-row-height="5cm"/></style:style><style:style style:name="Cn" style:family="table-cell"><style:table-cell-properties fo:padding="0cm" fo:border="none"/></style:style><style:style style:name="K" style:family="paragraph"><style:paragraph-properties fo:line-height="1cm" fo:keep-with-next="always"/></style:style><style:style style:name="B" style:family="paragraph"><style:paragraph-properties fo:line-height="2cm"/></style:style><style:style style:name="W" style:family="paragraph"><style:paragraph-properties fo:line-height="1cm" fo:widows="2" fo:orphans="2"/></style:style>"##;
        let row = |(st, cells): &(&str, &[&str])| {
            let cells: String = cells.iter().map(|c| format!(r#"<table:table-cell table:style-name="Cn">{c}</table:table-cell>"#)).collect();
            format!(r#"<table:table-row table:style-name="{st}">{cells}</table:table-row>"#)
        };
        let body = format!(
            r#"{}<table:table><table:table-column table:style-name="Co" table:number-columns-repeated="{}"/>{}</table:table><text:p text:style-name="L">after</text:p>"#,
            r#"<text:p text:style-name="L">x</text:p>"#.repeat(before),
            rows[0].1.len(),
            rows.iter().map(row).collect::<String>()
        );
        let mut d = odt_with(&body, &format!("{FOOT_STYLES}{auto}"), "");
        d.footer = Default::default();
        d.odf_compat = keeps.then(|| vec![("TableRowKeep".into(), "boolean".into(), "true".into())]);
        let p = super::doc_pages(&d, None).expect("no pages");
        let all = p.leaves.iter().enumerate();
        all.flat_map(|(k, l)| l.pieces.iter().filter(|x| x.text != "x").map(move |x| (k, x.text.to_string(), 297.0 - x.y_mm))).collect()
    }

    /// The words on the pages of an odt: the page, the text and its height above the page's foot (mm)
    fn words_on_pages(body: &str, auto: &str, compat: &[&str]) -> Vec<(usize, String, f32)> {
        let mut d = odt_with(body, &format!("{FOOT_STYLES}{auto}"), "");
        d.footer = Default::default();
        d.odf_compat = Some(compat.iter().map(|n| (n.to_string(), "boolean".into(), "true".into())).collect());
        let p = super::doc_pages(&d, None).expect("no pages");
        p.leaves.iter().enumerate().flat_map(|(k, l)| l.pieces.iter().map(move |x| (k, x.text.trim().to_string(), x.y_mm))).filter(|x| !x.1.is_empty()).collect()
    }

    /// A Latin face of this computer: a line goes by its face only when the file names one
    fn latin_face() -> String {
        typeset::font::for_text(None, "abc".chars()).expect("a font").0.name.clone()
    }

    /// Where the word `w` stands
    fn word_at(all: &[(usize, String, f32)], w: &str) -> (usize, f32) {
        let x = all.iter().find(|x| x.1.contains(w)).unwrap_or_else(|| panic!("no {w}: {all:?}"));
        (x.0, x.2)
    }

    /// The space above the first paragraph of a page falls away after a page break when the odt says
    /// `TabOverSpacing` without `TabOverMargin` (LibreOffice 26.8.3.1)
    #[test]
    fn a_paragraph_after_a_page_break_of_an_odt_starts_at_the_top() {
        let body = r#"<text:p text:style-name="L">a</text:p><text:p text:style-name="Pb">b</text:p>"#;
        let at = |compat: &[&str]| word_at(&words_on_pages(body, "", compat), "b");
        let (off, on, both) = (at(&[]), at(&["TabOverSpacing"]), at(&["TabOverSpacing", "TabOverMargin"]));
        assert_eq!((off.0, on.0, both.0), (1, 1, 1));
        assert!((on.1 - off.1 - 5.0).abs() < 0.05 && (both.1 - off.1).abs() < 0.05, "{off:?} {on:?} {both:?}");
    }

    /// An empty paragraph that does not fit on its page takes one of its own before a new page style
    #[test]
    fn an_empty_paragraph_before_a_new_page_style_of_an_odt_takes_its_page() {
        let auto = r#"<style:style style:name="M" style:family="paragraph" style:master-page-name="Standard"><style:paragraph-properties fo:line-height="1cm"/></style:style>"#;
        let page = |lines: usize| {
            let body = format!(r#"{}<text:p text:style-name="L"/><text:p text:style-name="M">new</text:p>"#, r#"<text:p text:style-name="L">x</text:p>"#.repeat(lines));
            word_at(&words_on_pages(&body, auto, &[]), "new").0
        };
        assert_eq!((page(24), page(25)), (1, 2));
    }

    /// Blanks count neither for the height of their line nor for its baseline
    #[test]
    fn a_blank_of_another_size_does_not_move_the_lines_of_an_odt() {
        let auto = format!(r#"<style:style style:name="T" style:family="paragraph"><style:text-properties style:font-name="{0}" fo:font-size="10pt"/></style:style><style:style style:name="Big" style:family="text"><style:text-properties style:font-name="{0}" fo:font-size="30pt" style:font-size-asian="30pt"/></style:style>"#, latin_face());
        let step = |blank: &str| {
            let body = format!(r#"<text:p text:style-name="T">one</text:p><text:p text:style-name="T">two{blank}end</text:p><text:p text:style-name="T">three</text:p>"#);
            let all = words_on_pages(&body, &auto, &["IgnoreTabsAndBlanksForLineCalculation"]);
            (word_at(&all, "one").1 - word_at(&all, "two").1, word_at(&all, "one").1 - word_at(&all, "three").1)
        };
        let (plain, big) = (step(" "), step(r#"<text:span text:style-name="Big"> </text:span>"#));
        assert!((plain.0 - big.0).abs() < 0.05 && (plain.1 - big.1).abs() < 0.05, "{plain:?} {big:?}");
    }

    /// What a spacing over 100% adds stands above the line it belongs to
    #[test]
    fn the_added_part_of_a_spacing_stands_above_the_line_of_an_odt() {
        let auto = format!(r#"<style:style style:name="S1" style:family="paragraph"><style:paragraph-properties fo:line-height="100%"/><style:text-properties style:font-name="{0}" fo:font-size="10pt"/></style:style><style:style style:name="S2" style:family="paragraph"><style:paragraph-properties fo:line-height="200%"/><style:text-properties style:font-name="{0}" fo:font-size="10pt"/></style:style><style:style style:name="Big" style:family="text"><style:text-properties style:font-name="{0}" fo:font-size="30pt"/></style:style>"#, latin_face());
        let steps = |st: &str| {
            let all = words_on_pages(&format!(r#"<text:p text:style-name="{st}">one<text:line-break/><text:span text:style-name="Big">two</text:span><text:line-break/>three</text:p>"#), &auto, &[]);
            let y = |w| word_at(&all, w).1;
            (y("one") - y("two"), y("two") - y("three"))
        };
        let (single, double) = (steps("S1"), steps("S2"));
        let (to_big, to_small) = (double.0 - single.0, double.1 - single.1);
        assert!((to_big / to_small - 3.0).abs() < 0.1, "{single:?} {double:?}");
    }

    /// The first lines of a text at many widths (the right margin grows by 0.3mm)
    fn first_lines(text: &str, lang: &str) -> Vec<(String, String)> {
        (0..90)
            .map(|k| {
                let auto = format!(r#"<style:style style:name="N" style:family="paragraph"><style:paragraph-properties fo:margin-right="{}cm"/><style:text-properties fo:font-size="10pt" fo:language="{lang}"/></style:style>"#, 11.0 + k as f32 * 0.03);
                let d = odt_with(&format!(r#"<text:p text:style-name="N">{text}</text:p>"#), &auto, "");
                let l = super::doc_pages(&d, None).expect("no pages").sheet.lines;
                let t = |i: usize| l.get(i).map(|l| l.cells.iter().map(|c| c.ch).collect::<String>()).unwrap_or_default();
                (t(0), t(1))
            })
            .collect()
    }

    /// One letter of a word stays on the line in Western text marked Japanese, and never two
    #[test]
    fn one_letter_of_a_word_stays_on_the_line_in_text_marked_japanese() {
        let text = "Aliquam erat volutpat varius semper";
        let cut = |lang: &str| {
            first_lines(text, lang).iter().filter_map(|(a, _)| {
                let last = a.trim_end().rsplit(' ').next().unwrap_or("").to_string();
                (!text.split(' ').any(|w| w == last)).then_some(last)
            }).collect::<Vec<_>>()
        };
        let (ja, en) = (cut("ja"), cut("en"));
        assert!(!ja.is_empty() && ja.iter().all(|w| w.chars().count() == 1), "{ja:?}");
        assert!(en.is_empty(), "{en:?}");
    }

    /// A line may break between a letter and a full-width opening bracket, and where a blank is what
    /// no longer fits it breaks after the blanks, also before a closing bracket
    #[test]
    fn lines_of_an_odt_break_before_brackets_as_in_libreoffice() {
        assert!(first_lines("一二三四五六七八九十一二abcdef（注）", "en").iter().any(|(a, b)| a.ends_with("abcdef") && b.starts_with('（')));
        let blanks = first_lines(&format!("理由：{}）", "\u{3000}".repeat(40)), "en");
        assert!(blanks.iter().all(|(a, b)| a.starts_with("理由：") && b == "）"), "{:?}", blanks[0]);
    }

    /// The empty paragraph between a table and the end of its cell takes no room
    #[test]
    fn an_empty_paragraph_after_a_table_in_a_cell_of_an_odt_takes_no_room() {
        let auto = r#"<style:style style:name="Cn" style:family="table-cell"><style:table-cell-properties fo:padding="0cm" fo:border="none"/></style:style>"#;
        let after = |end: &str| {
            let table = |inner: &str| format!(r#"<table:table><table:table-column table:style-name="Co"/><table:table-row><table:table-cell table:style-name="Cn">{inner}</table:table-cell></table:table-row></table:table>"#);
            let body = format!(r#"{}<text:p text:style-name="L">after</text:p>"#, table(&format!(r#"{}{end}"#, table(r#"<text:p text:style-name="L">in</text:p>"#))));
            let all = words_on_pages(&body, auto, &[]);
            word_at(&all, "in").1 - word_at(&all, "after").1
        };
        let none = after(r#"<text:p text:style-name="Sp"/>"#);
        assert!((none - 10.0).abs() < 0.1, "{none}");
        assert!((after(r#"<text:p text:style-name="L"/><text:p text:style-name="L"/>"#) - 30.0).abs() < 0.1);
        assert!((after(r#"<text:p text:style-name="L"><text:bookmark text:name="b"/></text:p>"#) - 20.0).abs() < 0.1);
    }

    /// A number aligned right ends where one aligned left begins, and the text stays where it is
    #[test]
    fn a_list_number_aligned_right_ends_at_its_place() {
        let at = |jc: &str| {
            let auto = format!(r#"<text:list-style style:name="Ls"><text:list-level-style-number text:level="1" style:num-suffix="." style:num-format="I"><style:list-level-properties text:list-level-position-and-space-mode="label-alignment" {jc}><style:list-level-label-alignment text:label-followed-by="listtab" fo:text-indent="-1cm" fo:margin-left="4cm"/></style:list-level-properties></text:list-level-style-number></text:list-style>"#);
            let d = odt_with(r#"<text:list text:style-name="Ls"><text:list-item><text:p>text</text:p></text:list-item></text:list>"#, &auto, "");
            let p = super::doc_pages(&d, None).unwrap().leaves.remove(0).pieces;
            let find = |w: &str| p.iter().find(|x| x.text.contains(w)).map(|x| (x.x_mm, x.w_mm)).unwrap_or_else(|| panic!("no {w}"));
            (find("I."), find("text").0)
        };
        let ((left, w), text) = at("");
        let ((right, _), text2) = at(r#"fo:text-align="end""#);
        let ((mid, _), text3) = at(r#"fo:text-align="center""#);
        assert!((left - 50.0).abs() < 0.05 && (right + w - 50.0).abs() < 0.05 && (mid + w / 2.0 - 50.0).abs() < 0.05, "{left} {right} {mid} {w}");
        assert!((text - 60.0).abs() < 0.05 && (text2 - text).abs() < 0.01 && (text3 - text).abs() < 0.01);
    }

    /// Each line of a paragraph's border keeps its own distance to the text
    #[test]
    fn the_bottom_line_of_a_paragraph_keeps_its_own_distance() {
        let next = |pad: &str| {
            let auto = format!(r#"<style:style style:name="H" style:family="paragraph"><style:paragraph-properties fo:line-height="1cm" fo:border-bottom="1pt solid #000000" fo:border-top="none" {pad}/></style:style>"#);
            let all = words_on_pages(r#"<text:p text:style-name="H">head</text:p><text:p text:style-name="L">text</text:p>"#, &auto, &[]);
            word_at(&all, "head").1 - word_at(&all, "text").1
        };
        let plain = next(r#"fo:padding="0cm""#);
        assert!((next(r#"fo:padding-top="0cm" fo:padding-bottom="10pt""#) - plain - 10.0 * 25.4 / 72.0).abs() < 0.05);
        assert!((next(r#"fo:padding-top="10pt" fo:padding-bottom="0cm""#) - plain).abs() < 0.05);
    }

    /// So does the empty paragraph after a table of contents or a section in a cell
    #[test]
    fn an_empty_paragraph_after_a_section_in_a_cell_of_an_odt_takes_no_room() {
        let auto = r#"<style:style style:name="Cn" style:family="table-cell"><style:table-cell-properties fo:padding="0cm" fo:border="none"/></style:style>"#;
        let after = |inner: &str| {
            let body = format!(r#"<table:table><table:table-column table:style-name="Co"/><table:table-row><table:table-cell table:style-name="Cn">{inner}</table:table-cell></table:table-row></table:table><text:p text:style-name="L">after</text:p>"#);
            let all = words_on_pages(&body, auto, &[]);
            word_at(&all, "in").1 - word_at(&all, "after").1
        };
        let line = r#"<text:p text:style-name="L">in</text:p>"#;
        let index = format!(r#"<text:table-of-content text:name="t"><text:index-body>{line}</text:index-body></text:table-of-content>"#);
        let empty = r#"<text:p text:style-name="L"/>"#;
        assert!((after(&format!("{index}{empty}")) - 10.0).abs() < 0.1);
        assert!((after(&format!(r#"<text:section text:name="s">{line}</text:section>{empty}"#)) - 10.0).abs() < 0.1);
        assert!((after(&format!("{index}{empty}{empty}")) - 30.0).abs() < 0.1);
        assert!((after(&format!("{line}{empty}")) - 20.0).abs() < 0.1);
    }

    /// An odt whose footer is made of these paragraphs
    fn odt_with_footer(foot: &str, auto: &str) -> typeset::Document {
        let mut d = odt_with("<text:p>body</text:p>", auto, "");
        let blocks = odt_with(foot, auto, "").blocks;
        let paragraphs = blocks.iter().filter_map(|b| if let typeset::Block::Para(p) = b { Some(p.clone()) } else { None }).collect();
        d.footer = typeset::HeadFoot { blocks, paragraphs, ..Default::default() };
        d
    }

    /// The space below the last paragraph of a footer lifts it when the odt says
    /// `HeaderSpacingBelowLastPara`, with what a line spacing over 100% adds
    #[test]
    fn the_space_below_the_last_paragraph_of_a_footer_goes_by_the_setting() {
        let face = latin_face();
        let auto = format!(r#"<style:font-face style:name="F" svg:font-family="{face}"/><style:style style:name="Ft" style:family="paragraph"><style:paragraph-properties fo:margin-bottom="3cm" fo:line-height="200%"/><style:text-properties style:font-name="F" fo:font-size="20pt"/></style:style>"#);
        let at = |on: bool| {
            let mut d = odt_with_footer(r#"<text:p text:style-name="Ft">foot</text:p>"#, &auto);
            d.odf_compat = Some(vec![("HeaderSpacingBelowLastPara".into(), "boolean".into(), on.to_string())]);
            let p = super::doc_pages(&d, None).unwrap().leaves.remove(0).pieces;
            p.iter().find(|x| x.text.starts_with('f')).expect("no footer").y_mm
        };
        let up = at(true) - at(false);
        assert!((up - 30.0 - 20.0 * 1.15 * 25.4 / 72.0).abs() < 0.05, "{up}");
    }

    /// The footer of the first page stands in the room of its own height, not in that of the others
    #[test]
    fn the_footer_of_a_first_page_does_not_go_by_the_others() {
        let line = r#"<text:p text:style-name="L">foot</text:p>"#;
        let foot = |lines: usize| odt_with_footer(&line.repeat(lines), FOOT_STYLES);
        let at = |d: &typeset::Document| {
            let p = super::doc_pages(d, None).unwrap().leaves.remove(0).pieces;
            p.iter().find(|x| x.text.starts_with('f')).expect("no footer").y_mm
        };
        let alone = foot(1);
        let mut both = foot(8);
        (both.title_pg, both.first_footer) = (true, Some(alone.footer.clone()));
        assert!((at(&both) - at(&alone)).abs() < 0.05, "{} {}", at(&both), at(&alone));
    }

    /// A right tab stop past the edge of the text keeps its place in an odt with `TabOverSpacing` or
    /// `TabOverMargin`, up to the edge of the page's frame with the first of them
    #[test]
    fn a_right_tab_stop_of_an_odt_can_stand_in_the_margin() {
        let end = |cm: f32, compat: &str| {
            let auto = format!(r#"<style:style style:name="T" style:family="paragraph"><style:paragraph-properties><style:tab-stops><style:tab-stop style:position="{cm}cm" style:type="right"/></style:tab-stops></style:paragraph-properties></style:style>"#);
            let mut d = odt_with(r#"<text:p text:style-name="T">a<text:tab/>12</text:p>"#, &auto, "");
            d.odf_compat = Some(vec![(compat.into(), "boolean".into(), "true".into())]);
            let p = super::doc_pages(&d, None).unwrap().leaves.remove(0).pieces;
            p.iter().find(|x| x.text.contains("12")).map(|x| x.x_mm + x.w_mm).expect("no number")
        };
        assert!((end(18.0, "TabOverSpacing") - end(17.0, "TabOverSpacing") - 10.0).abs() < 0.05);
        assert!((end(18.0, "TabOverMargin") - end(18.0, "TabOverSpacing")).abs() < 0.05);
        assert!((end(18.0, "Other") - end(17.0, "Other")).abs() < 0.05);
    }

    /// The drawings in the text of a box belong to the box
    #[test]
    fn a_box_with_two_pictures_in_its_text_is_one_drawing() {
        let pic = r#"<wp:inline a="1"><pic:pic/></wp:inline>"#;
        let float = r#"<wp:anchor a="2"><pic:pic/></wp:anchor>"#;
        let box_ = format!(r#"<wp:anchor a="0"><wps:wsp>{pic}text{float}</wps:wsp></wp:anchor>"#);
        assert_eq!(super::split_anchors_1(&box_), vec![box_.clone()]);
        let two = format!("<w:r>{box_}{pic}</w:r>");
        assert_eq!(super::split_anchors_1(&two), vec![box_, pic.to_string()]);
        assert!(typeset::wrap::outer_drawings("<wp:anchor a><wp:inline></wp:inline>").is_empty());
    }

    /// The pictures in the text of a frame are drawn: one in the line where the line puts it, a
    /// floating one at the corner of its cell
    #[test]
    fn the_pictures_in_a_table_of_a_frame_are_drawn() {
        let png = super::image_tests::png();
        let auto = r#"<style:style style:name="Cn" style:family="table-cell"><style:table-cell-properties fo:padding="0cm" fo:border="none"/></style:style><style:style style:name="Top" style:family="graphic"><style:graphic-properties style:wrap="run-through" style:run-through="background" style:horizontal-pos="left" style:horizontal-rel="page-content" style:vertical-pos="top" style:vertical-rel="page-content"/></style:style>"#;
        let pic = |anchor: &str, style: &str| format!(r#"<draw:frame draw:style-name="{style}" text:anchor-type="{anchor}" svg:width="3cm" svg:height="2cm"><draw:image xlink:href="Pictures/a.png"/></draw:frame>"#);
        let cell = |inner: &str| format!(r#"<table:table-cell table:style-name="Cn"><text:p text:style-name="L">in</text:p><text:p>{inner}</text:p></table:table-cell>"#);
        let body = format!(
            r#"<text:p text:style-name="L"><draw:frame draw:style-name="fr" text:anchor-type="paragraph" svg:x="1cm" svg:y="0cm" svg:width="12cm"><draw:text-box fo:min-height="0cm"><table:table><table:table-column table:style-name="Co"/><table:table-column table:style-name="Co"/><table:table-row>{}{}</table:table-row></table:table></draw:text-box></draw:frame></text:p>"#,
            cell(&pic("as-char", "x")), cell(&pic("char", "Top"))
        );
        let d = odt_with_files(&body, &format!("{FRAME_STYLES}{FOOT_STYLES}{auto}"), "", &[("Pictures/a.png", &png)]);
        let leaf = super::doc_pages(&d, None).unwrap().leaves.remove(0);
        let mut at: Vec<[f32; 4]> = leaf.images.iter().map(|i| [i.x_mm, 297.0 - i.y_mm - i.h_mm, i.w_mm, i.h_mm]).collect();
        at.sort_by(|a, b| a[0].total_cmp(&b[0]));
        // (a line of 1cm stands above the picture in the line)
        let to = [[30.0, 30.0, 30.0, 20.0], [80.0, 20.0, 30.0, 20.0]];
        assert_eq!(at.len(), 2, "{at:?}");
        assert!(at.iter().flatten().zip(to.iter().flatten()).all(|(a, b)| (a - b).abs() < 0.3), "{at:?}");
        assert_eq!(leaf.pieces.iter().filter(|p| p.text.starts_with('i')).count(), 2);
    }

    /// A picture and a blank in a line of an odt with a spacing under 100%: the whole line is
    /// squeezed, and the picture goes over its top
    #[test]
    fn a_line_with_a_picture_and_text_of_an_odt_is_squeezed_whole() {
        let png = super::image_tests::png();
        let auto = r#"<style:style style:name="Sq" style:family="paragraph"><style:paragraph-properties fo:line-height="50%"/></style:style>"#;
        let at = |text: &str| {
            let body = format!(r#"<text:p text:style-name="L">top</text:p><text:p text:style-name="Sq">{text}<draw:frame text:anchor-type="as-char" svg:width="3cm" svg:height="4cm"><draw:image xlink:href="Pictures/a.png"/></draw:frame></text:p><text:p text:style-name="L">zz</text:p>"#);
            let d = odt_with_files(&body, &format!("{FOOT_STYLES}{auto}"), "", &[("Pictures/a.png", &png)]);
            let leaf = super::doc_pages(&d, None).unwrap().leaves.remove(0);
            let y = |c: char| 297.0 - leaf.pieces.iter().find(|p| p.text.starts_with(c)).expect("no text").y_mm;
            (y('z') - y('t'), 297.0 - leaf.images[0].y_mm - leaf.images[0].h_mm)
        };
        let (alone, with) = (at(""), at("a"));
        // (10mm of the first line and half of 40mm)
        assert!((alone.0 - 30.0).abs() < 0.1, "{alone:?}");
        // The descent of the letter is squeezed with the picture, and the baseline is at 80%
        let (longer, lower) = (with.0 - alone.0, with.1 - alone.1);
        assert!(longer > 0.3 && longer < 1.0 && (lower - longer * 0.8).abs() < 0.02, "{alone:?} {with:?}");
    }

    /// The template does not make a heading of an odt bold whose style is not, and the list mark
    /// looks as the paragraph's style says, not as the first word of the text
    #[test]
    fn the_look_of_a_heading_and_of_a_list_mark_of_an_odt_is_the_files() {
        let face = latin_face();
        let named = format!(r#"<style:font-face style:name="F" svg:font-family="{face}"/><style:style style:name="Standard" style:family="paragraph"><style:text-properties style:font-name="F" fo:font-size="12pt"/></style:style><style:style style:name="Heading_20_2" style:family="paragraph" style:parent-style-name="Standard"/>"#);
        let auto = r#"<style:style style:name="B" style:family="text"><style:text-properties fo:font-weight="bold" style:font-weight-asian="bold" fo:font-size="20pt" style:text-underline-style="solid"/></style:style><text:list-style style:name="L1"><text:list-level-style-number text:level="1" style:num-suffix="." style:num-format="1"><style:list-level-properties text:list-level-position-and-space-mode="label-alignment"><style:list-level-label-alignment text:label-followed-by="listtab" fo:text-indent="-1cm" fo:margin-left="1cm"/></style:list-level-properties></text:list-level-style-number></text:list-style>"#;
        let body = r#"<text:h text:style-name="Heading_20_2" text:outline-level="2">head</text:h><text:list text:style-name="L1"><text:list-item><text:p text:style-name="Standard"><text:span text:style-name="B">item</text:span></text:p></text:list-item></text:list>"#;
        let mut d = odt_with_styles(body, auto, "", &named, &[]);
        let looks = |d: &typeset::Document| -> Vec<(char, bool, f32, bool)> {
            let leaf = super::doc_pages(d, None).unwrap().leaves.remove(0);
            leaf.pieces.iter().filter_map(|p| p.text.chars().next().map(|c| (c, p.bold, p.size_pt, p.underline))).collect()
        };
        let got = looks(&d);
        let of = |v: &[(char, bool, f32, bool)], c: char| *v.iter().find(|x| x.0 == c).unwrap_or_else(|| panic!("no {c} in {v:?}"));
        assert_eq!(of(&got, 'h'), ('h', false, 12.0, false));
        assert_eq!(of(&got, '1'), ('1', false, 12.0, false));
        assert_eq!(of(&got, 'i'), ('i', true, 20.0, true));
        // (a style that the file does not have is the template's)
        d.styles.retain(|s| s.id != "Heading_20_2");
        assert!(of(&looks(&d), 'h').1);
    }

    const ROW_LINES: &str = r#"<text:p text:style-name="L">a</text:p><text:p text:style-name="L">b</text:p>"#;

    /// A row of an odt with a least height goes to the next page whole when only its text would
    /// fit, and breaks between its lines when the text does not fit either; its rest is then as
    /// high as the height leaves (LibreOffice 26.8.3.1)
    #[test]
    fn a_row_of_an_odt_with_a_least_height_moves_or_breaks() {
        let at = |before: usize| {
            let t = table_on_pages(before, &[("Rh", &[ROW_LINES])], false);
            let find = |s: &str| t.iter().find(|x| x.1 == s).map(|x| (x.0, x.2)).unwrap();
            (find("a"), find("b"), find("after"))
        };
        let (a, b, after) = at(22);
        assert_eq!((a.0, b.0, after.0), (1, 1, 1));
        assert!((after.1 - a.1 - 50.0).abs() < 0.1, "{a:?} {after:?}");
        let (a, b, after) = at(24);
        assert_eq!((a.0, b.0, after.0), (0, 1, 1));
        // 17mm of the 50mm stand on the first page
        assert!((after.1 - b.1 - 33.0).abs() < 0.1, "{b:?} {after:?}");
    }

    /// A row of an odt breaks only where the first line of each cell fits, an empty one too
    #[test]
    fn a_high_empty_first_line_takes_the_row_of_an_odt_to_the_next_page() {
        let page = |first: &str| table_on_pages(24, &[("", &[first, ROW_LINES])], false).iter().find(|x| x.1 == "a").unwrap().0;
        assert_eq!((page(r#"<text:p text:style-name="L"/>"#), page(r#"<text:p text:style-name="B"/>"#)), (0, 1));
    }

    /// The cells of an odt have no widow and orphan control: one line stays alone on the page
    #[test]
    fn a_paragraph_in_a_cell_of_an_odt_leaves_a_single_line() {
        let text = format!(r#"<text:p text:style-name="W">{}</text:p>"#, "あ".repeat(30));
        let t = table_on_pages(24, &[("", &[&text])], false);
        assert_eq!(t.iter().filter(|x| x.0 == 0).count(), 1, "{t:?}");
    }

    /// Under `TableRowKeep` a row whose first paragraph keeps with the next one goes to the next
    /// page with the next row
    #[test]
    fn a_row_of_an_odt_that_keeps_with_the_next_goes_with_it() {
        let k = r#"<text:p text:style-name="K">k</text:p>"#;
        let l = r#"<text:p text:style-name="L">l</text:p>"#;
        let page = |keeps: bool| table_on_pages(24, &[("", &[k, l]), ("", &[l, l])], keeps).iter().filter(|x| x.0 == 0).count();
        assert_eq!((page(false), page(true)), (2, 0));
    }

    /// Inside a cell a paragraph keeps the space above it at the head of a page
    #[test]
    fn a_row_that_goes_on_keeps_the_space_above_its_paragraph() {
        let head = |style: &str| {
            let text = format!(r#"<text:p text:style-name="{style}">t</text:p>"#).repeat(30);
            table_on_pages(0, &[("", &[&text])], false).iter().find(|x| x.0 == 1).unwrap().2
        };
        let more = head("Sp") - head("L");
        assert!((more - 5.0).abs() < 0.05, "{more}");
    }

    /// The text of an odt's footer starts under the space at the footer's top, not at its foot
    #[test]
    fn the_text_of_a_footer_starts_at_the_top_of_the_footer() {
        let foot = |bottom: f32, text: &str| {
            let mut d = odt_with("<text:p>x</text:p>", FOOT_STYLES, "");
            d.footer.blocks = odt_with(text, FOOT_STYLES, "").blocks;
            let pg = d.page.as_mut().expect("page");
            (pg.footer_mm, pg.bottom_mm, pg.footer_gap_mm) = (20.0, bottom, 3.0);
            let p = super::doc_pages(&d, None).expect("no pages");
            297.0 - p.leaves[0].pieces.iter().find(|x| x.text == "f").expect("no footer").y_mm
        };
        let one = r#"<text:p text:style-name="L">f</text:p>"#;
        // a footer of 30mm begins 50mm above the edge; its text 3mm below that, in a line of 10mm
        let tall = foot(50.0, one);
        assert!((250.0..260.0).contains(&tall), "{tall}");
        // a footer no taller than its text ends at the margin
        let low = foot(20.0, one);
        assert!((267.0..277.0).contains(&low), "{low}");
        assert!((foot(20.0, &format!(r#"{one}<text:p text:style-name="L"/>"#)) - (low - 10.0)).abs() < 0.05);
    }

    /// The line of a shape inside a text box is not the border of the box, and a box with a
    /// picture in its text is a text box, not a picture
    #[test]
    fn what_stands_in_a_text_box_does_not_give_the_box_its_look() {
        let inner = box_anchor("<w:p><w:r><w:t>IN</w:t></w:r></w:p>", "<wps:bodyPr/>", 600_000, 300_000)
            .replace("</wps:spPr>", r#"<a:ln w="38100"><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill></a:ln></wps:spPr>"#);
        let outer = |content: &str| box_anchor(content, "<wps:bodyPr/>", 2_400_000, 1_500_000);
        assert!(!super::holds_picture(&outer(r#"<w:p><w:r><w:drawing><wp:inline><a:graphic><a:graphicData><pic:pic/></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"#)));
        assert!(super::holds_picture(r#"<w:drawing><wp:anchor><a:graphic><a:graphicData><pic:pic/></a:graphicData></a:graphic></wp:anchor></w:drawing>"#));
        let look = |x: &str| ooxml::foreign_shape(x).expect("not a shape").look;
        assert_eq!(look(&outer(&format!("<w:p>{inner}</w:p>"))).line, look(&outer("<w:p/>")).line);
        assert_ne!(look(&inner).line, look(&outer("<w:p/>")).line);
    }

    /// Superscript and subscript of a text box (`w:vertAlign`, ECMA-376 17.3.2.42) are drawn raised
    /// and lowered, smaller than the letters beside them
    #[test]
    fn a_text_box_draws_superscript_and_subscript_runs() {
        let content = r#"<w:p><w:r><w:t>mc</w:t></w:r><w:r><w:rPr><w:vertAlign w:val="superscript"/></w:rPr><w:t>UP</w:t></w:r><w:r><w:rPr><w:vertAlign w:val="subscript"/></w:rPr><w:t>DN</w:t></w:r></w:p>"#;
        let d = docx_with_anchor(box_anchor(content, "<wps:bodyPr/>", 2_400_000, 1_500_000));
        let p = super::doc_pages(&d, None).expect("no pages");
        let at = |t: &str| p.leaves[0].pieces.iter().find(|x| x.text == t).map(|x| (x.y_mm, x.size_pt));
        let (cy, cs) = at("c").expect("c");
        let (uy, us) = at("U").expect("U");
        let (dy, ds) = at("D").expect("D");
        assert!(uy > cy + 0.5 && us < cs, "raised: {uy} {us} against {cy} {cs}");
        assert!(dy < cy - 0.2 && ds < cs, "lowered: {dy} {ds} against {cy} {cs}");
    }

    /// Text that does not fit in the box is not drawn outside it (as Word clips it)
    #[test]
    fn text_that_does_not_fit_in_a_text_box_is_not_drawn_below_it() {
        let content: String = (0..12).map(|i| format!("<w:p><w:r><w:t>LINE{i}</w:t></w:r></w:p>")).collect();
        let d = docx_with_anchor(box_anchor(&content, "<wps:bodyPr/>", 2_400_000, 720_000));
        let p = super::doc_pages(&d, None).expect("no pages");
        let ys: Vec<f32> = p.leaves[0].pieces.iter().filter(|x| x.text == "L").map(|x| x.y_mm).collect();
        assert!(!ys.is_empty() && ys.len() < 12, "{} of 12 lines drawn", ys.len());
        let top = ys.iter().cloned().fold(f32::MIN, f32::max);
        let low = ys.iter().cloned().fold(f32::MAX, f32::min);
        assert!(top - low < 20.0, "the drawn lines span {} mm of a 20 mm box", top - low);
    }

    /// Anchors on the same side of the text are drawn in the order of their
    /// `relativeHeight` (ECMA-376 20.4.2.3), and every anchor behind the
    /// text stays below every one in front of it
    #[test]
    fn anchors_are_drawn_in_the_order_of_their_relative_height() {
        let one = |rh: u64, behind: u8| format!(
            r#"<w:drawing><wp:anchor relativeHeight="{rh}" behindDoc="{behind}"><wp:extent cx="10" cy="10"/><a:graphic><a:graphicData><wps:wsp><wps:spPr><a:prstGeom prst="rect"/></wps:spPr></wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing>"#);
        let page = typeset::PageSetup::default();
        let z = |x: String| split_anchors_z(&x, &page)[0].1;
        let (photo, panel) = (z(one(251667456, 1)), z(one(251669504, 1)));
        assert!(panel > photo, "the higher one is not above: {panel} {photo}");
        assert!(z(one(251659264, 0)) > panel, "an anchor in front of the text is below one behind it");
        assert!(z(one(3, 0)) > z(one(2, 0)), "small values lost their order");
        // The drawings of an odt count up by one, below the first step of Word
        assert!(z(one(251658242, 0)) > z(one(251658241, 0)) && z(one(251659264, 0)) > z(one(251658240 + 1023, 0)));
        // Those of one height in one paragraph are drawn in the order of the file, each side of
        // the text on its own
        let (a, b, c) = (one(7, 1), one(7, 0), one(8, 1));
        let all = [(0, a.as_str()), (0, a.as_str()), (0, b.as_str()), (0, c.as_str()), (0, a.as_str()), (1, a.as_str())];
        assert_eq!(same_height_order(all.into_iter()), [0, 1, 0, 0, 2, 0]);
    }

    /// A shape anchored to a paragraph near the foot of a page that ends
    /// early at a page break stays on that paragraph's page. The page after
    /// starts its scroll measure above that paragraph, and the shape was put
    /// there (the cover of Word's business report, 2026-10-16)
    #[test]
    fn a_shape_stays_on_its_paragraphs_page_before_a_page_break() {
        let para = |t: &str| typeset::Paragraph {
            runs: vec![typeset::Run { text: t.into(), size_pt: None, font: None, fmt: Default::default() }],
            ..Default::default()
        };
        let mut d = typeset::Document::default();
        for _ in 0..28 {
            d.push_para(para("本文です。"));
        }
        let mut ikari = para("錨");
        ikari.anchors.push(r#"<w:drawing><wp:anchor><wp:positionH relativeFrom="column"><wp:posOffset>0</wp:posOffset></wp:positionH>
<wp:positionV relativeFrom="page"><wp:posOffset>720000</wp:posOffset></wp:positionV>
<wp:extent cx="1800000" cy="720000"/><a:graphic><a:graphicData><wps:wsp><wps:spPr>
<a:prstGeom prst="rect"/><a:solidFill><a:srgbClr val="A4063E"/></a:solidFill></wps:spPr></wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing>"#.into());
        d.push_para(ikari);
        let mut next = para("次の頁");
        next.page_break_before = true;
        d.push_para(next);
        let (sheet, page, _) = doc_to_sheet(&d, None).expect("not laid out");
        let pg = paginate_full(&sheet, Paper::from_page(&page));
        let (_, _, y) = sheet.anchors_at[0];
        assert_eq!(pg.page_at(y), 0, "the anchoring paragraph is not on page 1");
        assert!(pg.offsets.get(1).is_some_and(|o| *o <= y), "the case this test is for does not arise: {:?} {y}", pg.offsets);
        let v = foreign_shapes(&d, &sheet, page);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].page, 0, "the shape went to the next page");
    }

    /// SmartArt Word has laid out is drawn from its drawing part ([MS-ODRAWXML] 2.1.3): one
    /// shape per `dsp:sp`, inside the frame of the graphic, with its fill and its text. A
    /// floating one and one in the line draw the same shapes; one without a drawing part
    /// draws nothing
    #[test]
    fn a_smartart_is_drawn_from_its_drawing_part() {
        const DSP: &str = r#"<dsp:drawing><dsp:spTree><dsp:nvGrpSpPr/><dsp:grpSpPr/>
<dsp:sp modelId="{A}"><dsp:nvSpPr/><dsp:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="1800000" cy="900000"/></a:xfrm><a:prstGeom prst="roundRect"><a:avLst/></a:prstGeom><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill></dsp:spPr>
<dsp:txBody><a:bodyPr/><a:p><a:r><a:rPr sz="1800"/><a:t>Plan</a:t></a:r></a:p></dsp:txBody></dsp:sp>
<dsp:sp modelId="{B}"><dsp:nvSpPr/><dsp:spPr><a:xfrm><a:off x="1800000" y="0"/><a:ext cx="1800000" cy="900000"/></a:xfrm><a:prstGeom prst="rightArrow"><a:avLst/></a:prstGeom><a:solidFill><a:srgbClr val="0000FF"/></a:solidFill></dsp:spPr></dsp:sp>
</dsp:spTree></dsp:drawing>"#;
        let graphic = r#"<a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/diagram"><dgm:relIds r:dm="rId7" r:lo="rId8" r:qs="rId9" r:cs="rId10"/></a:graphicData></a:graphic>"#;
        let floating = format!(r#"<w:drawing><wp:anchor><wp:positionH relativeFrom="page"><wp:posOffset>720000</wp:posOffset></wp:positionH>
<wp:positionV relativeFrom="paragraph"><wp:posOffset>0</wp:posOffset></wp:positionV><wp:extent cx="3600000" cy="900000"/><wp:wrapNone/><wp:docPr id="1" name="d"/>{graphic}</wp:anchor></w:drawing>"#);
        let inline = format!(r#"<w:drawing><wp:inline><wp:extent cx="3600000" cy="900000"/><wp:docPr id="1" name="d"/>{graphic}</wp:inline></w:drawing>"#);
        let image = |raw: &str, off: usize| {
            let shape = ooxml::diagram_display(raw, DSP).expect("no display copy");
            typeset::InlineImage { bytes: std::sync::Arc::new(Vec::new()), w_mm: 100.0, h_mm: 25.0, tex: None, src: None, off, shape: Some(shape), fill: None, parts: Vec::new(), valign: Default::default() }
        };
        let doc_with = |raw: &str, img: Option<typeset::InlineImage>| {
            let mut d = typeset::Document::default();
            let mut p = typeset::Paragraph {
                runs: vec![typeset::Run { text: "x".into(), size_pt: None, font: None, fmt: Default::default() }],
                ..Default::default()
            };
            p.anchors.push(raw.into());
            p.images.extend(img);
            d.push_para(p);
            d
        };
        let drawn = |d: &typeset::Document| {
            let (sheet, page, _) = doc_to_sheet(d, None).expect("not laid out");
            foreign_shapes(d, &sheet, page)
        };
        for (raw, off) in [(&floating, usize::MAX), (&inline, 0)] {
            let v = drawn(&doc_with(raw, Some(image(raw, off))));
            assert_eq!(v.len(), 2, "{v:?}");
            assert_eq!((v[0].look.kind.as_str(), v[0].look.fill.as_deref()), ("roundRect", Some("FF0000")));
            assert_eq!((v[1].look.kind.as_str(), v[1].look.fill.as_deref()), ("rightArrow", Some("0000FF")));
            assert_eq!(v[0].look.text.as_deref(), Some("Plan"));
            assert!((v[0].w_mm - 50.0).abs() < 0.1 && (v[1].w_mm - 50.0).abs() < 0.1, "{v:?}");
            // the second shape is right of the first by its own width, on the same line
            assert!((v[1].x_mm - v[0].x_mm - 50.0).abs() < 0.1 && (v[1].y_mm - v[0].y_mm).abs() < 0.1, "{v:?}");
        }
        // the floating one starts 20mm from the page's left edge
        let v = drawn(&doc_with(&floating, Some(image(&floating, usize::MAX))));
        assert!((v[0].x_mm - 20.0).abs() < 0.1, "{v:?}");
        // without a drawing part there is nothing to draw, and nothing fails
        for raw in [&floating, &inline] {
            assert!(drawn(&doc_with(raw, None)).is_empty());
        }
    }

    /// The text colour of a SmartArt shape comes from the style of that shape. A connector
    /// writes `<a:fontRef idx="minor"/>` without a colour, and in a drawing part it comes
    /// before the boxes: the first style of the group was read for all of them, and its end tag
    /// was taken from the next shape, so the text of an organisation chart was dark where Word
    /// draws it white (Word 16.0 build 20625, 2026-12-11)
    #[test]
    fn a_smartart_box_takes_the_text_colour_of_its_own_style() {
        const DSP: &str = r#"<dsp:drawing><dsp:spTree><dsp:nvGrpSpPr/><dsp:grpSpPr/>
<dsp:sp modelId="{C}"><dsp:nvSpPr/><dsp:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="100000" cy="900000"/></a:xfrm><a:custGeom><a:pathLst><a:path w="100" h="100"><a:moveTo><a:pt x="0" y="0"/></a:moveTo><a:lnTo><a:pt x="0" y="100"/></a:lnTo></a:path></a:pathLst></a:custGeom></dsp:spPr>
<dsp:style><a:lnRef idx="2"><a:scrgbClr r="0" g="0" b="0"/></a:lnRef><a:fontRef idx="minor"/></dsp:style></dsp:sp>
<dsp:sp modelId="{A}"><dsp:nvSpPr/><dsp:spPr><a:xfrm><a:off x="200000" y="0"/><a:ext cx="1800000" cy="900000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:solidFill><a:srgbClr val="156082"/></a:solidFill></dsp:spPr>
<dsp:style><a:lnRef idx="2"><a:scrgbClr r="0" g="0" b="0"/></a:lnRef><a:fontRef idx="minor"><a:schemeClr val="lt1"/></a:fontRef></dsp:style>
<dsp:txBody><a:bodyPr/><a:p><a:r><a:rPr sz="2800"/><a:t>Boss</a:t></a:r></a:p></dsp:txBody></dsp:sp>
</dsp:spTree></dsp:drawing>"#;
        let graphic = r#"<a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/diagram"><dgm:relIds r:dm="rId7" r:lo="rId8" r:qs="rId9" r:cs="rId10"/></a:graphicData></a:graphic>"#;
        let inline = format!(r#"<w:drawing><wp:inline><wp:extent cx="3600000" cy="900000"/><wp:docPr id="1" name="d"/>{graphic}</wp:inline></w:drawing>"#);
        let shape = ooxml::diagram_display(&inline, DSP).expect("no display copy");
        let mut d = typeset::Document::default();
        let mut p = typeset::Paragraph::default();
        p.anchors.push(inline.clone());
        p.images.push(typeset::InlineImage { bytes: std::sync::Arc::new(Vec::new()), w_mm: 100.0, h_mm: 25.0, tex: None, src: None, off: 0, shape: Some(shape), fill: None, parts: Vec::new(), valign: Default::default() });
        d.push_para(p);
        let (sheet, page, _) = doc_to_sheet(&d, None).expect("not laid out");
        let looks: Vec<(Option<String>, Option<String>)> = sheet
            .inline_shapes
            .iter()
            .flat_map(|(xml, ..)| ooxml::foreign_shapes_in(xml, &[], &[]))
            .map(|f| (f.look.text, f.font_ref))
            .collect();
        let _ = page;
        let boss = looks.iter().find(|(t, _)| t.as_deref() == Some("Boss")).expect("no box");
        assert_eq!(boss.1.as_deref(), Some("FFFFFF"), "{looks:?}");
        assert!(looks.iter().any(|(t, c)| t.is_none() && c.is_none()), "the connector has no colour: {looks:?}");
    }

    /// Text art that Word saved as VML (`v:shape` with `v:textpath`, ECMA-376 Part 4 19.1.2.23)
    /// is drawn as plain letters in its box, from the position in its style (19.1.2.19): the
    /// WordArt of Word's file is 1 in from the left of the page and 640 pt from its top. The
    /// letters have the colour of the outline when the shape has one
    #[test]
    fn a_vml_text_art_is_drawn_as_plain_letters_in_its_box() {
        let pict = r##"<w:r><w:pict><v:shapetype id="_x0000_t136" o:spt="136"><v:textpath on="t" fitshape="t"/></v:shapetype><v:shape id="s1" type="#_x0000_t136" style="position:absolute;margin-left:1in;margin-top:640pt;width:3in;height:36pt;mso-position-horizontal:absolute;mso-position-horizontal-relative:page;mso-position-vertical:absolute;mso-position-vertical-relative:page"><v:textpath style="font-family:&quot;MS Gothic&quot;;font-weight:bold" string="ワードアート"/></v:shape></w:pict></w:r>"##;
        let mut d = typeset::Document::default();
        let mut p = typeset::Paragraph {
            runs: vec![typeset::Run { text: "本文".into(), size_pt: None, font: None, fmt: Default::default() }],
            ..Default::default()
        };
        p.anchors.push(pict.into());
        d.push_para(p);
        let (sheet, page, _) = doc_to_sheet(&d, None).expect("not laid out");
        let v = foreign_shapes(&d, &sheet, page);
        assert_eq!(v.len(), 1, "{v:?}");
        let pt = |mm: f32| mm * 72.0 / 25.4;
        assert_eq!(v[0].look.text.as_deref(), Some("ワードアート"));
        assert!((pt(v[0].x_mm) - 72.0).abs() < 0.1 && (pt(v[0].y_mm) - 640.0).abs() < 0.1, "{v:?}");
        assert!((pt(v[0].w_mm) - 216.0).abs() < 0.1 && (pt(v[0].h_mm) - 36.0).abs() < 0.1, "{v:?}");
        assert_eq!(v[0].look.text_fmt.color.as_deref(), Some("000000"));
        assert!(v[0].look.text_fmt.bold && v[0].look.fill.is_none() && v[0].look.line.is_none(), "{v:?}");
        // the size is the shared rule for text art: 6 full-width letters, bold, 216 x 36 pt
        let want = book::fontwork_size_pt("ワードアート", 216.0 * 25.4 / 72.0, 36.0 * 25.4 / 72.0, true);
        assert!((v[0].look.text_fmt.size_pt.unwrap_or(0.0) - want).abs() < 0.6, "{v:?} {want}");
    }

    /// A picture wider than its cell is shown up to the edge of the cell, and its frame has the
    /// whole width: a corner pulled on the shown part would have changed its proportions
    #[test]
    fn the_frame_of_a_picture_cut_at_its_cell_has_the_whole_width() {
        for text in ["", "ab"] {
            let mut p = typeset::Paragraph::default();
            if !text.is_empty() {
                p.runs = vec![typeset::Run { text: text.into(), size_pt: None, font: None, fmt: Default::default() }];
            }
            p.images.push(typeset::InlineImage { bytes: std::sync::Arc::new(vec![1]), w_mm: 80.0, h_mm: 20.0, tex: None, src: None, off: text.len(), shape: None, fill: None, parts: Vec::new(), valign: Default::default() });
            let mut t = typeset::Table { rows: vec![vec![typeset::Cellbox { paragraphs: vec![p], ..Default::default() }, Default::default()]], ..Default::default() };
            t.col_mm = vec![50.0, 50.0];
            let mut d = typeset::Document::default();
            d.blocks.push(typeset::Block::Table(t));
            let (sheet, _, _) = doc_to_sheet(&d, None).expect("not laid out");
            let shown = sheet.images[0].1;
            assert!(shown[2] < 50.1 && sheet.images[0].2.is_some_and(|f| f[2] < 0.0), "{text:?} {shown:?}");
            let b = &inline_boxes(&d, &sheet)[0];
            assert!((b.w_mm - 80.0).abs() < 0.01 && (b.h_mm - 20.0).abs() < 0.01, "{text:?} {b:?}");
        }
    }

    /// A drawing that stands alone in its line is a whole word for the general rule (a word that
    /// does not fit beside a floating drawing goes below it), and stays a test of its own because
    /// such a line is placed by the drawing's width, not by text. A floating SmartArt with square
    /// wrapping keeps a drawing in the line below it when
    /// that drawing does not fit beside it (ECMA-376 20.4.2.17 wrapSquare), as Word does with
    /// the inline SmartArt of its file (Word 16.0 build 20625, 2026-12-11: the float is 213 pt
    /// wide at 299.7 pt from the column and the inline one 360 pt wide, which moves below). One
    /// that fits to the left stays where it is
    #[test]
    fn an_inline_drawing_that_does_not_fit_beside_a_floating_smartart_moves_below_it() {
        let float = r#"<w:drawing><wp:anchor distT="0" distB="0" distL="114300" distR="114300"><wp:simplePos x="0" y="0"/><wp:positionH relativeFrom="column"><wp:posOffset>3806190</wp:posOffset></wp:positionH><wp:positionV relativeFrom="paragraph"><wp:posOffset>758825</wp:posOffset></wp:positionV><wp:extent cx="2540000" cy="1143000"/><wp:effectExtent l="38100" t="0" r="50800" b="0"/><wp:wrapSquare wrapText="bothSides"/><wp:docPr id="1" name="f"/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/diagram"><dgm:relIds r:dm="rId4"/></a:graphicData></a:graphic></wp:anchor></w:drawing>"#;
        let inline_of = |w_mm: f32| typeset::InlineImage { bytes: std::sync::Arc::new(Vec::new()), w_mm, h_mm: 35.0, tex: None, src: None, off: 0, shape: Some("<x/>".into()), fill: None, parts: Vec::new(), valign: Default::default() };
        let laid = |w_mm: f32| {
            let mut d = typeset::Document::default();
            let mut p = typeset::Paragraph {
                runs: vec![typeset::Run { text: "SmartArt".into(), size_pt: None, font: None, fmt: Default::default() }],
                ..Default::default()
            };
            p.anchors.push(float.into());
            d.push_para(p);
            let mut q = typeset::Paragraph::default();
            q.images.push(inline_of(w_mm));
            d.push_para(q);
            let (sheet, _, _) = doc_to_sheet(&d, None).expect("not laid out");
            let (_, _, y) = sheet.anchors_at[0];
            (sheet.inline_shapes[0].1[1], y)
        };
        // the float's box: from 59.75 pt under its line, 90 pt high, no effect below
        let (top, y) = laid(127.0);
        let bottom = y - typeset::BASE_UP_MM + (59.75 + 90.0) * 25.4 / 72.0;
        assert!((top - bottom).abs() < 0.05, "the drawing is at {top} mm, the float ends at {bottom} mm");
        // 60 mm wide: it ends before the float's left edge (299.7 - 3 - 9 pt = 101 mm), so it stays
        let (top, y) = laid(60.0);
        assert!(top < y + 20.0, "a drawing that fits beside the float moved to {top} mm (line at {y})");
    }

    /// The general rule behind the test above (Word 16.0 build 20625, 2026-12-11, 186 samples; see
    /// DESIGN.adoc): the lines of text beside the same floating SmartArt are set left of it only,
    /// since the stretch right of it is under 18 pt, and the lines below its lower edge have the
    /// whole width again
    #[test]
    fn text_lines_beside_a_floating_smartart_are_set_left_of_it() {
        let float = r#"<w:drawing><wp:anchor distT="0" distB="0" distL="114300" distR="114300"><wp:simplePos x="0" y="0"/><wp:positionH relativeFrom="column"><wp:posOffset>3806190</wp:posOffset></wp:positionH><wp:positionV relativeFrom="paragraph"><wp:posOffset>0</wp:posOffset></wp:positionV><wp:extent cx="2540000" cy="1143000"/><wp:effectExtent l="38100" t="0" r="50800" b="0"/><wp:wrapSquare wrapText="bothSides"/><wp:docPr id="1" name="f"/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/diagram"><dgm:relIds r:dm="rId4"/></a:graphicData></a:graphic></wp:anchor></w:drawing>"#;
        let mut d = typeset::Document::default();
        let mut p = typeset::Paragraph {
            runs: vec![typeset::Run { text: "あいうえおかきくけこさしすせそたちつてと".repeat(30), size_pt: None, font: None, fmt: Default::default() }],
            ..Default::default()
        };
        p.anchors.push(float.into());
        d.push_para(p);
        let (sheet, _, _) = doc_to_sheet(&d, None).expect("not laid out");
        let (_, _, y0) = sheet.anchors_at[0];
        let top = y0 - typeset::BASE_UP_MM;
        let bottom = top + 90.0 * 25.4 / 72.0;
        // the float's left edge: 299.7 pt, less the effect extent 3 pt and distL 9 pt
        let edge = (299.7 - 3.0 - 9.0) * 25.4 / 72.0;
        let right = |l: &typeset::Line| l.cells.iter().map(|c| c.x_mm + c.w_mm).fold(0.0f32, f32::max);
        let beside: Vec<&typeset::Line> = sheet.lines.iter().filter(|l| l.y_mm - typeset::BASE_UP_MM + 0.01 < bottom && !l.cells.is_empty()).collect();
        assert!(beside.len() >= 4, "{} lines beside the float", beside.len());
        for l in &beside {
            assert!(right(l) <= edge + 0.2, "a line reaches {} mm, the float starts at {edge} mm", right(l));
        }
        let below = sheet.lines.iter().find(|l| l.y_mm - typeset::BASE_UP_MM > bottom + 0.1).expect("a line below the float");
        assert!(right(below) > edge + 20.0, "the line below reaches only {} mm", right(below));
    }

    /// The shapes of the header are drawn on the pages that show their part, and a page is odd
    /// or even by the number it prints: a document that starts at page 2 shows its even header
    /// on its first page (ECMA-376 17.15.1.35), for the shapes as for the text
    #[test]
    fn the_shapes_of_the_header_follow_the_printed_number() {
        let para = |t: &str| typeset::Paragraph {
            runs: vec![typeset::Run { text: t.into(), size_pt: None, font: None, fmt: Default::default() }],
            ..Default::default()
        };
        let shape = |rgb: &str| format!(r#"<w:drawing><wp:anchor><wp:positionH relativeFrom="column"><wp:posOffset>0</wp:posOffset></wp:positionH>
<wp:positionV relativeFrom="paragraph"><wp:posOffset>0</wp:posOffset></wp:positionV>
<wp:extent cx="720000" cy="360000"/><a:graphic><a:graphicData><wps:wsp><wps:spPr>
<a:prstGeom prst="rect"/><a:solidFill><a:srgbClr val="{rgb}"/></a:solidFill></wps:spPr></wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing>"#);
        let hf = |rgb: &str| {
            let mut p = para("頭");
            p.anchors.push(shape(rgb));
            typeset::HeadFoot { paragraphs: vec![p], anchors: vec![shape(rgb)], ..Default::default() }
        };
        let mut d = typeset::Document::default();
        for _ in 0..120 {
            d.push_para(para("本文です。"));
        }
        d.header = hf("FF0000");
        d.even_odd = true;
        d.even_header = Some(hf("0000FF"));
        let colours = |d: &typeset::Document| -> Vec<(usize, Option<String>)> {
            let (sheet, page, _) = doc_to_sheet(d, None).expect("not laid out");
            let mut v: Vec<(usize, Option<String>)> = foreign_shapes(d, &sheet, page)
                .into_iter()
                .map(|s| (s.page, s.look.fill.clone()))
                .collect();
            v.sort();
            v
        };
        let v = colours(&d);
        assert!(v.len() >= 3, "{v:?}");
        let fill = |k: usize| v.iter().find(|(p, _)| *p == k).and_then(|(_, f)| f.clone()).unwrap_or_default();
        assert_eq!((fill(0), fill(1), fill(2)), (fill(0), fill(1), fill(0)));
        assert_ne!(fill(0), fill(1));
        let (odd_first, even_first) = (fill(0), fill(1));
        // Starting at page 2 swaps them
        d.page_start = Some(2);
        let v = colours(&d);
        let fill = |k: usize| v.iter().find(|(p, _)| *p == k).and_then(|(_, f)| f.clone()).unwrap_or_default();
        assert_eq!((fill(0), fill(1)), (even_first, odd_first));
    }

    /// A square-wrapped rectangle of 120 x 40 pt whose vertical position counts from `from`, aligned by `al`
    fn aligned_box(from: &str, al: &str) -> String {
        format!(r#"<w:drawing><wp:anchor distT="0" distB="0" distL="0" distR="0"><wp:simplePos x="0" y="0"/><wp:positionH relativeFrom="column"><wp:posOffset>0</wp:posOffset></wp:positionH>
<wp:positionV relativeFrom="{from}"><wp:align>{al}</wp:align></wp:positionV>
<wp:extent cx="1524000" cy="508000"/><wp:effectExtent l="0" t="0" r="0" b="0"/><wp:wrapSquare wrapText="bothSides"/><wp:docPr id="1" name="b"/><a:graphic><a:graphicData><wps:wsp><wps:spPr>
<a:prstGeom prst="rect"/><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill></wps:spPr></wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing>"#)
    }

    /// The top of the rectangle of [`aligned_box`] on the page, and the top of its paragraph's
    /// first line (page mm), for a document of `lines` lines in which the third paragraph has it
    fn aligned_box_at(from: &str, al: &str, odf: bool, at: Option<usize>) -> (f32, f32, typeset::Sheet) {
        let mut d = typeset::Document::default();
        d.odf_source = odf;
        for k in 0..3 {
            let mut p = typeset::Paragraph {
                runs: vec![typeset::Run { text: "あいうえおかきくけこさしすせそたちつてと".repeat(if k == 1 { 12 } else { 1 }), size_pt: None, font: None, fmt: Default::default() }],
                ..Default::default()
            };
            if k == 1 {
                let a = aligned_box(from, al);
                p.anchors.push(a.clone());
                if let Some(o) = at {
                    p.anchor_offs.insert(a, o);
                }
            }
            d.push_para(p);
        }
        let (sheet, page, _) = doc_to_sheet(&d, None).expect("not laid out");
        let shapes = foreign_shapes(&d, &sheet, page);
        assert_eq!(shapes.len(), 1);
        let (_, _, y) = sheet.anchors_at[0];
        (shapes[0].y_mm, y - typeset::BASE_UP_MM, sheet)
    }

    /// Word 16.0 (2026-12-11, `valign_paragraph_*`): the alignment of a drawing counted from its
    /// paragraph is ignored, so a drawing aligned `bottom` stands at the top of its paragraph
    #[test]
    fn a_shape_counted_from_its_paragraph_ignores_its_alignment() {
        for al in ["top", "center", "bottom", "inside", "outside"] {
            let (y, para_top, _) = aligned_box_at("paragraph", al, false, None);
            assert!((y - para_top).abs() < 0.05, "{al}: the shape is at {y} mm, the paragraph at {para_top} mm");
        }
    }

    /// Word 16.0 (2026-12-11, `valign_line_*`): the box of the line that holds the anchor; the
    /// anchor is in the 2nd line of the paragraph here (the first run's line, before the text wrapped)
    #[test]
    fn a_shape_counted_from_its_line_is_aligned_on_that_line() {
        let first = aligned_box_at("line", "top", false, None).0;
        let (top, top0, s) = aligned_box_at("line", "top", false, Some(3 * 20 * 4));
        let lh = s.anchor_line_h.values().next().copied().expect("the height of the line");
        assert!(lh > 3.0 && lh < 8.0, "{lh}");
        // the line that holds the anchor is not the first one
        assert!((top - top0).abs() < 0.05 && top > first + lh - 0.1, "{top} {top0} {first}");
        let h = 40.0 * 25.4 / 72.0;
        let bottom = aligned_box_at("line", "bottom", false, Some(3 * 20 * 4)).0;
        let center = aligned_box_at("line", "center", false, Some(3 * 20 * 4)).0;
        assert!((center - (top + (lh - h) / 2.0)).abs() < 0.1, "{center} {top}");
        // the lower edge of the box is the line's, 0.03 mm over it; and not above the body
        assert!((bottom - (top + lh - h - 0.03)).abs() < 0.1 || bottom >= 25.0, "{bottom} {top}");
    }

    /// LibreOffice 26.8.3.1 (2026-12-11): aligned on the height of the paragraph after its text
    /// wrapped, which the sheet keeps for the drawing; and a drawing counted from its paragraph
    /// stays above the bottom edge of the page
    #[test]
    fn an_odf_shape_is_aligned_on_the_height_of_its_paragraph() {
        let h = 40.0 * 25.4 / 72.0;
        let (top, para_top, _) = aligned_box_at("paragraph", "top", true, None);
        assert!((top - para_top).abs() < 0.05);
        let (mid, _, s) = aligned_box_at("paragraph", "center", true, None);
        let ph = s.anchor_para_h.values().next().copied().expect("the paragraph's height");
        assert!(ph > 20.0, "{ph}");
        assert!((mid - (para_top + (ph - h) / 2.0)).abs() < 0.05, "{mid} {para_top} {ph}");
        let (bottom, para_top, s) = aligned_box_at("paragraph", "bottom", true, None);
        let ph = s.anchor_para_h.values().next().copied().expect("the paragraph's height");
        assert!((bottom - (para_top + ph - h - 0.03)).abs() < 0.05, "{bottom} {para_top} {ph}");
    }

    /// **紙に入らない図形は次の紙へ送る。**
    ///
    /// 錨の段落が紙の下の方にあると、そこからのずれを足した位置が紙の外に
    /// 出ます。前はそのまま置いていたので、内閣府の調査票の窓口の欄2つが
    /// 305mm(A4 は 297mm)に来て、紙に出ていませんでした(2026-08-31)。
    #[test]
    fn a_shape_that_does_not_fit_moves_to_the_next_page() {
        // 錨の段落を紙の下の方に置くため、本文を長くします
        let mut d = typeset::Document::default();
        for _ in 0..40 {
            d.push_para(typeset::Paragraph {
                runs: vec![typeset::Run {
                    text: "本文です。".into(),
                    size_pt: None,
                    font: None,
                    fmt: Default::default(),
                }],
                ..Default::default()
            });
        }
        // 最後の段落に、段落から 60mm 下という錨を付けます
        let a = r#"<w:drawing><wp:anchor><wp:positionH relativeFrom="column"><wp:posOffset>0</wp:posOffset></wp:positionH>
<wp:positionV relativeFrom="paragraph"><wp:posOffset>2160000</wp:posOffset></wp:positionV>
<wp:extent cx="1800000" cy="720000"/><a:graphic><a:graphicData><wps:wsp><wps:spPr>
<a:prstGeom prst="rect"/></wps:spPr><wps:txbx><w:txbxContent><w:p><w:r><w:t>窓口</w:t></w:r></w:p></w:txbxContent></wps:txbx>
</wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing>"#;
        if let Some(typeset::Block::Para(p)) = d.blocks.last_mut() {
            p.anchors.push(a.into());
        }
        let (sheet, page, _) = doc_to_sheet(&d, None).expect("組めない");
        let v = foreign_shapes(&d, &sheet, page);
        assert_eq!(v.len(), 1, "図形が置かれていない");
        assert!(
            v[0].y_mm + v[0].h_mm <= page.h_mm,
            "紙({}mm)から落ちている: y {}mm + 高さ {}mm",
            page.h_mm, v[0].y_mm, v[0].h_mm
        );
    }
    use typeset::{font, layout, Align, Document, Frame, Metrics};

    use super::*;

    fn sheet(text: &str, align: Align) -> (Sheet, Vec<u8>) {
        // 組む字が組める書体を選びます(上の `build` と同じ理由)
        let (fam, _) = font::for_text(None, text.chars()).unwrap();
        let data = font::load(fam).unwrap();
        let m = Metrics::new(&data).unwrap();
        let mut d = Document::plain(text);
        d.apply_align(0..text.len(), align);
        let s = layout(&d, &m, &Frame { measure_mm: 170.0, line_height_mm: 6.4, y0_mm: 24.0});
        (s, data)
    }

    fn pdf_of(text: &str, align: Align) -> Vec<u8> {
        let (s, data) = sheet(text, align);
        let mut buf = Vec::new();
        to_pdf(&s, &data, Paper::default(), &mut buf).unwrap();
        buf
    }


    /// **途中で用紙の向きが変わる文書。** engine が節ごとに行を組み、
    /// paper が節ごとの紙で折る — その2つが噛み合っているかを端から端まで見る。
    /// (紙の大きさが違えば1ページに入る行数も違うので、折り目もずれる)
    /// **本文より後ろの頁に置かれた図形のために紙を足す**(2026-09-09)
    #[test]
    fn a_shape_on_a_later_page_adds_the_page() {
        let (fam, _) = font::for_document(None).unwrap();
        let data = font::load(fam).unwrap();
        let m = Metrics::new(&data).unwrap();
        let d = Document::plain("一行だけ");
        let s = layout(&d, &m, &Frame { measure_mm: 170.0, line_height_mm: 6.4, y0_mm: 24.0});
        let page = typeset::PageSetup::default();
        assert_eq!(doc_leaves(&s, page).len(), 1);
        let mut dress = PageDress::default();
        dress.shapes.push(typeset::DocShape { page: 2, x_mm: 20.0, y_mm: 20.0, w_mm: 50.0, h_mm: 20.0, look: Default::default(), z: 0, boxed: None });
        let leaves = doc_leaves_with(&s, page, &dress);
        assert_eq!(leaves.len(), 3, "箱の頁まで紙が足されていない: {}", leaves.len());
    }

    /// A bold run in a face with no bold advances 0.02 em further per letter,
    /// as Word draws it; a face with its own bold keeps that face's widths
    #[test]
    fn a_thickened_bold_letter_advances_further() {
        let run = |font: &str| typeset::Run {
            text: "山田 花子".into(),
            size_pt: Some(18.0),
            font: Some(font.into()),
            fmt: typeset::CharFormat { bold: true, ..Default::default() },
        };
        let mut d = typeset::Document::plain("");
        d.push_para(typeset::Paragraph { runs: vec![run("Hiragino Sans W3"), run("Arial")], ..Default::default() });
        // Only where this machine has Hiragino itself
        let hiragino = typeset::font::for_document(Some("Hiragino Sans W3"))
            .is_ok_and(|(f, _)| f.name.contains("Hiragino") || f.name.contains("ヒラギノ"));
        resolve_run_fonts(&mut d);
        let runs = &d.paragraphs().last().unwrap().runs;
        if hiragino {
            assert!((runs[0].fmt.spacing_pt - 0.36).abs() < 1e-4, "{}", runs[0].fmt.spacing_pt);
            // A space keeps its width: the run is cut there
            assert_eq!(runs[1].text, " ");
            assert_eq!(runs[1].fmt.spacing_pt, 0.0);
            assert_eq!(runs[2].text, "花子");
            assert!((runs[2].fmt.spacing_pt - 0.36).abs() < 1e-4);
        }
        if typeset::font::face_for_weight("Arial", true, false).is_some() {
            assert_eq!(runs.last().unwrap().fmt.spacing_pt, 0.0);
        }
        // A full-width space keeps its width as well (Word for Mac, measured
        // 2026-09-30: 36.00pt at 36pt, the kana beside it 36.72pt)
        let mut d = typeset::Document::plain("");
        let mut r = run("Hiragino Sans W3");
        r.text = "あ\u{3000}\u{3000}い".into();
        d.push_para(typeset::Paragraph { runs: vec![r], ..Default::default() });
        resolve_run_fonts(&mut d);
        let runs = &d.paragraphs().last().unwrap().runs;
        if hiragino {
            let texts: Vec<(&str, f32)> = runs.iter().map(|r| (r.text.as_str(), r.fmt.spacing_pt)).collect();
            assert_eq!(texts.len(), 3, "{texts:?}");
            assert_eq!(texts[1], ("\u{3000}\u{3000}", 0.0));
            assert!((texts[0].1 - 0.36).abs() < 1e-4 && (texts[2].1 - 0.36).abs() < 1e-4, "{texts:?}");
        }
    }

    /// Every child of a group in the line is drawn, fitted into the box the
    /// layout gave the group
    #[test]
    fn every_child_of_an_inline_group_is_drawn() {
        let xml = concat!(
            r#"<wp:inline><wp:extent cx="360000" cy="360000"/><wp:docPr id="1" name="g"/>"#,
            r#"<a:graphic><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingGroup"><wpg:wgp>"#,
            r#"<wpg:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="360000" cy="360000"/><a:chOff x="0" y="0"/><a:chExt cx="100" cy="100"/></a:xfrm></wpg:grpSpPr>"#,
            r#"<wps:wsp><wps:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="100" cy="50"/></a:xfrm><a:prstGeom prst="rect"/></wps:spPr></wps:wsp>"#,
            r#"<wps:wsp><wps:spPr><a:xfrm><a:off x="0" y="50"/><a:ext cx="100" cy="50"/></a:xfrm><a:prstGeom prst="rect"/></wps:spPr></wps:wsp>"#,
            r#"</wpg:wgp></a:graphicData></a:graphic></wp:inline>"#);
        let d = typeset::Document::plain("x");
        let mut sheet = typeset::Sheet::default();
        sheet.inline_shapes.push((xml.to_string(), [10.0, 20.0, 10.0, 10.0], Vec::new()));
        let page = typeset::PageSetup::default();
        let v = foreign_shapes(&d, &sheet, page);
        assert_eq!(v.len(), 2, "children drawn: {}", v.len());
        assert!((v[1].y_mm - v[0].y_mm - 5.0).abs() < 0.01, "{} {}", v[0].y_mm, v[1].y_mm);
        assert!((v[1].h_mm - 5.0).abs() < 0.01);
    }

    /// A group sized as a share of the page grows its children and the gaps
    /// between them with it, not only its own box
    #[test]
    fn a_group_sized_by_the_page_grows_its_children() {
        let a = concat!(
            r#"<w:drawing><wp:anchor><wp:positionH relativeFrom="page"><wp:posOffset>0</wp:posOffset></wp:positionH>"#,
            r#"<wp:positionV relativeFrom="page"><wp:posOffset>0</wp:posOffset></wp:positionV>"#,
            r#"<wp:extent cx="3600000" cy="3600000"/><wp:docPr id="1" name="g"/>"#,
            r#"<a:graphic><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingGroup"><wpg:wgp>"#,
            r#"<wpg:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="3600000" cy="3600000"/><a:chOff x="0" y="0"/><a:chExt cx="1000" cy="1000"/></a:xfrm></wpg:grpSpPr>"#,
            r#"<wps:wsp><wps:spPr><a:xfrm><a:off x="500" y="500"/><a:ext cx="500" cy="500"/></a:xfrm><a:prstGeom prst="rect"/></wps:spPr></wps:wsp>"#,
            r#"</wpg:wgp></a:graphicData></a:graphic>"#,
            r#"<wp14:sizeRelH relativeFrom="page"><wp14:pctWidth>100000</wp14:pctWidth></wp14:sizeRelH>"#,
            r#"</wp:anchor></w:drawing>"#);
        let page = typeset::PageSetup::default();
        let parts = split_anchors(a, &page);
        let f = ooxml::foreign_shape(&parts[0]).expect("child not read");
        // 100mm wide on paper as wide as the page: the child is half the
        // page wide and starts half way across. The height is not a share
        assert!((f.x_mm - page.w_mm / 2.0).abs() < 0.1, "x {}", f.x_mm);
        assert!((f.w_mm - page.w_mm / 2.0).abs() < 0.1, "w {}", f.w_mm);
        assert!((f.y_mm - 50.0).abs() < 0.1, "y {}", f.y_mm);
        assert!((f.h_mm - 50.0).abs() < 0.1, "h {}", f.h_mm);
    }

    /// **グループの子を 1 つずつ描く**(2026-09-09)。子の位置はグループの座標に写す
    /// A cropped picture (`a:srcRect`) is drawn larger than its box, so the
    /// part it keeps fills the box, and is cut to the box
    #[test]
    fn a_cropped_picture_fills_its_box_with_the_part_it_keeps() {
        let part = r#"<pic:blipFill><a:blip/><a:srcRect l="10000" r="10000"/><a:stretch/></pic:blipFill>"#;
        let (at, clip) = fill_rect(part, [10.0, 20.0, 80.0, 40.0]);
        assert!((at[2] - 100.0).abs() < 1e-3 && (at[0] - 0.0).abs() < 1e-3, "{at:?}");
        assert_eq!((at[1], at[3]), (20.0, 40.0));
        assert_eq!(clip, Some([10.0, 20.0, 80.0, 40.0]));
        // Nothing cropped and nothing stretched: drawn as it is, uncut
        assert_eq!(fill_rect("<pic:blipFill/>", [1.0, 2.0, 3.0, 4.0]), ([1.0, 2.0, 3.0, 4.0], None));
    }

    /// A floating picture's own `a:xfrm` turn is read (Word's business card
    /// template turns its yellow half circle by 180 degrees)
    #[test]
    fn a_pictures_turn_is_read() {
        let a = r#"<wp:anchor><pic:pic><pic:blipFill/><pic:spPr bwMode="auto"><a:xfrm rot="10800000" flipV="1"><a:off x="0" y="0"/><a:ext cx="10" cy="10"/></a:xfrm></pic:spPr></pic:pic></wp:anchor>"#;
        assert_eq!(pic_turn(a), typeset::Turn { deg: 180.0, flip_h: false, flip_v: true });
        assert!(pic_turn("<wp:anchor><pic:pic><pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/></a:xfrm></pic:spPr></pic:pic></wp:anchor>").is_none());
    }

    /// A group that is turned or flipped takes its shapes round its centre and turns them too, in
    /// the line and floating, and so does a group in a group
    #[test]
    fn the_shapes_of_a_turned_group_go_round_its_centre() {
        let sp = r#"<wps:wsp><wps:spPr><a:xfrm rot="600000"><a:off x="0" y="0"/><a:ext cx="20" cy="20"/></a:xfrm><a:prstGeom prst="rect"/><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill></wps:spPr></wps:wsp>"#;
        let graphic = |xfrm: &str, body: &str| format!(r#"<a:graphic><a:graphicData><wpg:wgp><wpg:grpSpPr><a:xfrm{xfrm}><a:off x="0" y="0"/><a:ext cx="720000" cy="720000"/><a:chOff x="0" y="0"/><a:chExt cx="100" cy="100"/></a:xfrm></wpg:grpSpPr>{body}</wpg:wgp></a:graphicData></a:graphic>"#);
        let nested = format!(r#"<wpg:grpSp><wpg:grpSpPr><a:xfrm rot="10800000"><a:off x="0" y="0"/><a:ext cx="50" cy="50"/><a:chOff x="0" y="0"/><a:chExt cx="100" cy="100"/></a:xfrm></wpg:grpSpPr>{sp}</wpg:grpSp>"#);
        let doc = typeset::Document::default();
        let page = typeset::PageSetup { left_mm: 0.0, ..Default::default() };
        for (xfrm, body, x, y, rot, flip) in [
            ("", sp, 0.0, 0.0, 10.0, false),
            (r#" rot="5400000""#, sp, 16.0, 0.0, 100.0, false),
            (r#" flipH="1""#, sp, 16.0, 0.0, 350.0, true),
            (r#" rot="5400000" flipH="1""#, sp, 16.0, 16.0, 80.0, true),
            (r#" rot="5400000""#, nested.as_str(), 10.0, 8.0, 280.0, false),
        ] {
            let g = graphic(xfrm, body);
            let line = format!(r#"<w:drawing><wp:inline distT="0"><wp:extent cx="720000" cy="720000"/>{g}</wp:inline></w:drawing>"#);
            let s = &inline_shape_parts(&doc, &(line, [0.0, 0.0, 20.0, 20.0], Vec::new()), &page, 0, 0.0)[0];
            let float = format!(r#"<w:drawing><wp:anchor behindDoc="0"><wp:positionH relativeFrom="page"><wp:posOffset>0</wp:posOffset></wp:positionH><wp:positionV relativeFrom="page"><wp:posOffset>0</wp:posOffset></wp:positionV><wp:extent cx="720000" cy="720000"/>{g}</wp:anchor></w:drawing>"#);
            let f = ooxml::foreign_shape_with(&split_anchors(&float, &page)[0], &[], &[]).unwrap();
            for (at, look) in [((s.x_mm, s.y_mm), &s.look), ((f.x_mm, f.y_mm), &f.look)] {
                assert!((at.0 - x).abs() < 0.01 && (at.1 - y).abs() < 0.01, "{xfrm}: {at:?}");
                assert!((look.rot - rot).abs() < 0.01 && look.flip_h == flip, "{xfrm}: {} {}", look.rot, look.flip_h);
            }
        }
    }

    /// The pictures of a group in the line are drawn between its shapes, in the order of the file:
    /// a shape after a photo lies over it
    #[test]
    fn the_photos_of_a_group_in_the_line_keep_their_place_among_its_shapes() {
        let xfrm = r#"<a:xfrm><a:off x="0" y="0"/><a:ext cx="100" cy="100"/></a:xfrm>"#;
        let photo = r#"<a:blipFill><a:blip r:embed="rId1"/><a:stretch><a:fillRect/></a:stretch></a:blipFill>"#;
        let sp = |fill: &str| format!(r#"<wps:wsp><wps:spPr>{xfrm}<a:prstGeom prst="ellipse"/>{fill}</wps:spPr></wps:wsp>"#);
        let pic = format!(r#"<pic:pic><pic:blipFill><a:blip r:embed="rId2"/></pic:blipFill><pic:spPr>{xfrm}</pic:spPr></pic:pic>"#);
        let plain = sp(r#"<a:solidFill><a:srgbClr val="FF0000"/></a:solidFill>"#);
        let line = format!(
            r#"<w:drawing><wp:inline distT="0"><wp:extent cx="720000" cy="720000"/><a:graphic><a:graphicData><wpg:wgp><wpg:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="720000" cy="720000"/><a:chOff x="0" y="0"/><a:chExt cx="100" cy="100"/></a:xfrm></wpg:grpSpPr>{}{plain}{pic}{plain}</wpg:wgp></a:graphicData></a:graphic></wp:inline></w:drawing>"#,
            sp(photo)
        );
        let part = |b: u8| (std::sync::Arc::new(vec![b]), [0.0, 0.0, 1.0, 1.0]);
        let v = inline_shape_parts(&typeset::Document::default(), &(line, [0.0, 0.0, 20.0, 20.0], vec![part(1), part(2)]), &typeset::PageSetup::default(), 0, 0.0);
        let got: Vec<(i32, &str, Option<u8>)> = v.iter().map(|s| (s.z, s.look.kind.as_str(), s.look.photo.as_ref().map(|p| p.bytes[0]))).collect();
        assert_eq!(got, [(1, "ellipse", Some(1)), (2, "ellipse", None), (3, "rect", Some(2)), (4, "ellipse", None)]);
        assert!(v.iter().all(|s| (s.w_mm - 20.0).abs() < 0.01 && (s.h_mm - 20.0).abs() < 0.01));
    }

    /// The carrying over to the next page goes by the margins of the two pages
    #[test]
    fn a_drawing_below_its_page_is_carried_over_by_the_margins_of_the_two_pages() {
        let a = typeset::PageSetup { h_mm: 297.0, top_mm: 25.0, bottom_mm: 20.0, ..Default::default() };
        let b = typeset::PageSetup { h_mm: 210.0, top_mm: 15.0, bottom_mm: 10.0, ..a };
        assert_eq!(carry_over(&[a, b], 0, 296.0, 10.0), (0, 296.0, false));
        assert_eq!(carry_over(&[a, b], 0, 300.0, 10.0), (1, 38.0, false));
        assert_eq!(carry_over(&[a, b], 0, 500.0, 10.0), (1, 190.0, true));
        assert_eq!(carried(&[a, b], 0, 1), 262.0);
    }

    /// An anchoring paragraph whose line lies below its page's text area is
    /// on the next page, at its top (the page 2 background of Word's
    /// thank-you card); one inside the text area stays where it is
    #[test]
    fn an_anchoring_paragraph_below_the_text_area_is_on_the_next_page() {
        let paper = Paper { width_mm: 297.0, height_mm: 210.0, margin_mm: 12.7, top_mm: 12.7, bottom_mm: 12.7, ..Paper::default() };
        let pg = Pagination {
            pages: Vec::new(),
            offsets: vec![0.0, 185.0],
            papers: vec![paper, paper],
            notes: vec![Vec::new(), Vec::new()],
            header_h: vec![0.0, 0.0],
            starts: vec![17.0, 202.0],
            roll: vec![17.0, 202.0],
        };
        assert_eq!(anchor_page(&pg, 150.0), (0, 0.0));
        let (k, soko) = anchor_page(&pg, 198.6);
        assert_eq!(k, 1, "the paragraph below the text area stayed on page 1");
        assert!((198.6 - soko - typeset::BASE_UP_MM - 12.7).abs() < 0.01, "not at the top of page 2: {soko}");
    }

    /// A group placed by alignment (`wp:align` right of the page) opens into
    /// children placed by distance: each keeps its place inside the group,
    /// and the vertical distance stays the group's (the background of
    /// Word's thank-you card)
    #[test]
    fn a_group_aligned_to_the_right_opens_by_distance() {
        let page = typeset::PageSetup { w_mm: 297.0, ..Default::default() };
        let a = concat!(
            r#"<w:drawing><wp:anchor behindDoc="1"><wp:positionH relativeFrom="page"><wp:align>right</wp:align></wp:positionH>"#,
            r#"<wp:positionV relativeFrom="paragraph"><wp:posOffset>-457200</wp:posOffset></wp:positionV><wp:extent cx="3600000" cy="1800000"/>"#,
            r#"<a:graphic><a:graphicData><wpg:wgp><wpg:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="3600000" cy="1800000"/><a:chOff x="0" y="0"/><a:chExt cx="3600000" cy="1800000"/></a:xfrm></wpg:grpSpPr>"#,
            r#"<wps:wsp><wps:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="360000" cy="360000"/></a:xfrm><a:prstGeom prst="rect"/></wps:spPr></wps:wsp>"#,
            r#"<wps:wsp><wps:spPr><a:xfrm><a:off x="3240000" y="0"/><a:ext cx="360000" cy="360000"/></a:xfrm><a:prstGeom prst="rect"/></wps:spPr></wps:wsp>"#,
            r#"</wpg:wgp></a:graphicData></a:graphic></wp:anchor></w:drawing>"#,
        );
        let kora = split_anchors(a, &page);
        assert_eq!(kora.len(), 2);
        let pos = |x: &str, name: &str| -> f32 {
            let (s, e) = anchor_pos_span(x, name).expect("no position");
            let t = &x[s..e];
            assert!(!t.contains("<wp:align>"), "a child is still placed by alignment: {t}");
            t.trim_start_matches("<wp:posOffset>").trim_end_matches("</wp:posOffset>").parse().expect(t)
        };
        // The group (100mm wide) ends at the page's right edge
        let left = (297.0 - 100.0) * 36000.0;
        assert!((pos(&kora[0], "positionH") - left).abs() < 2.0, "{}", pos(&kora[0], "positionH"));
        assert!((pos(&kora[1], "positionH") - (left + 3240000.0)).abs() < 2.0);
        assert!((pos(&kora[0], "positionV") + 457200.0).abs() < 2.0, "the vertical distance was overwritten");
    }

    /// A group of thousands of shapes (a flyer's vector background) opens in a moment: the
    /// children were found by looking for each kind of child from the last one on, so a kind that
    /// was not in the group (a picture) was looked for to the end of the text at every child, and
    /// a group of 5,000 shapes took 20 seconds, once for each time the document was laid out
    #[test]
    fn a_group_of_thousands_of_shapes_opens_quickly() {
        let mut a = String::from(concat!(
            r#"<w:drawing><wp:anchor><wp:positionH relativeFrom="column"><wp:posOffset>0</wp:posOffset></wp:positionH>"#,
            r#"<wp:positionV relativeFrom="paragraph"><wp:posOffset>0</wp:posOffset></wp:positionV>"#,
            r#"<wp:extent cx="7200000" cy="1080000"/><wp:docPr id="1" name="g"/>"#,
            r#"<a:graphic><a:graphicData><wpg:wgp>"#,
            r#"<wpg:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="7200000" cy="1080000"/><a:chOff x="0" y="0"/><a:chExt cx="7200000" cy="1080000"/></a:xfrm></wpg:grpSpPr>"#,
        ));
        let pad = "<a:pt x=\"1\" y=\"2\"/>".repeat(60);
        for i in 0..4000 {
            a.push_str(&format!(
                r#"<wps:wsp><wps:spPr><a:xfrm><a:off x="{}" y="0"/><a:ext cx="1000" cy="1000"/></a:xfrm><a:custGeom><a:pathLst><a:path>{pad}</a:path></a:pathLst></a:custGeom></wps:spPr></wps:wsp>"#,
                i * 1000
            ));
        }
        a.push_str("</wpg:wgp></a:graphicData></a:graphic></wp:anchor></w:drawing>");
        let t = std::time::Instant::now();
        let kora = split_anchors(&a, &typeset::PageSetup::default());
        assert_eq!(kora.len(), 4000);
        assert!(t.elapsed().as_secs_f32() < 5.0, "took {:?}", t.elapsed());
    }

    #[test]
    fn a_group_opens_into_its_children() {
        let a = concat!(
            r#"<w:drawing><wp:anchor><wp:positionH relativeFrom="column"><wp:posOffset>360000</wp:posOffset></wp:positionH>"#,
            r#"<wp:positionV relativeFrom="paragraph"><wp:posOffset>0</wp:posOffset></wp:positionV>"#,
            r#"<wp:extent cx="7200000" cy="1080000"/><wp:docPr id="1" name="g"/>"#,
            r#"<a:graphic><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingGroup"><wpg:wgp>"#,
            r#"<wpg:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="7200000" cy="1080000"/><a:chOff x="0" y="100"/><a:chExt cx="7200000" cy="1080000"/></a:xfrm></wpg:grpSpPr>"#,
            r#"<wps:wsp><wps:spPr><a:xfrm><a:off x="0" y="100"/><a:ext cx="3600000" cy="360000"/></a:xfrm><a:prstGeom prst="rect"/></wps:spPr><wps:txbx><w:txbxContent><w:p><w:r><w:t>甲</w:t></w:r></w:p></w:txbxContent></wps:txbx></wps:wsp>"#,
            r#"<wps:wsp><wps:spPr><a:xfrm><a:off x="3600000" y="720100"/><a:ext cx="3600000" cy="360000"/></a:xfrm><a:prstGeom prst="rect"/></wps:spPr><wps:txbx><w:txbxContent><w:p><w:r><w:t>乙</w:t></w:r></w:p></w:txbxContent></wps:txbx></wps:wsp>"#,
            r#"</wpg:wgp></a:graphicData></a:graphic></wp:anchor></w:drawing>"#);
        let parts = split_anchors(a, &typeset::PageSetup::default());
        assert_eq!(parts.len(), 2, "子が 2 つに開いていない: {}", parts.len());
        let f: Vec<_> = parts.iter().map(|p| ooxml::foreign_shape(p).expect("子が読めない")).collect();
        assert_eq!(f[0].look.text.as_deref(), Some("甲"));
        assert_eq!(f[1].look.text.as_deref(), Some("乙"));
        assert!((f[0].x_mm - 10.0).abs() < 0.1, "1 つ目の x: {}", f[0].x_mm);
        assert!((f[1].x_mm - 110.0).abs() < 0.1, "2 つ目の x(グループの座標に写す): {}", f[1].x_mm);
        assert!((f[1].y_mm - 20.0).abs() < 0.1, "2 つ目の y(chOff を引く): {}", f[1].y_mm);
        assert!((f[0].w_mm - 100.0).abs() < 0.1);
    }

    /// **1 つの run の 2 つ以上の図形を全部読む**(2026-09-09)
    #[test]
    fn every_anchor_in_a_run_is_read() {
        let one = |name: &str| format!(concat!(
            r#"<w:drawing><wp:anchor><wp:positionH relativeFrom="column"><wp:posOffset>0</wp:posOffset></wp:positionH>"#,
            r#"<wp:positionV relativeFrom="paragraph"><wp:posOffset>0</wp:posOffset></wp:positionV>"#,
            r#"<wp:extent cx="720000" cy="360000"/><wp:docPr id="1" name="{}"/>"#,
            r#"<wps:wsp><wps:spPr><a:prstGeom prst="rect"/></wps:spPr><wps:txbx><w:txbxContent><w:p><w:r><w:t>{}</w:t></w:r></w:p></w:txbxContent></wps:txbx></wps:wsp></wp:anchor></w:drawing>"#), name, name);
        let raw = format!("<w:r>{}{}{}</w:r>", one("一"), one("二"), one("三"));
        let parts = split_anchors(&raw, &typeset::PageSetup::default());
        assert_eq!(parts.len(), 3, "3 つに切れていない: {}", parts.len());
        let texts: Vec<Option<String>> = parts.iter().map(|p| ooxml::foreign_shape(p).and_then(|f| f.look.text)).collect();
        assert_eq!(texts, vec![Some("一".into()), Some("二".into()), Some("三".into())]);
        assert_eq!(split_anchors("<w:pict>x</w:pict>", &typeset::PageSetup::default()).len(), 1, "wp: の無い控えはそのまま");
    }

    /// **節ごとにヘッダーが替わる**(2026-09-09)。JST の計画書は 13 の節が別々の
    /// ヘッダーを持ち、前は最後の節の物を全頁に出していた。`w:titlePg` の節は
    /// 先頭頁に「先頭頁だけ」の物(無ければ空)を出す
    #[test]
    fn each_section_gets_its_own_header() {
        use typeset::{Block, HeadFoot, PageSetup, Paragraph, Run, SectionHf};
        let (fam, _) = font::for_document(None).unwrap();
        let data = font::load(fam).unwrap();
        let m = Metrics::new(&data).unwrap();
        let paper = PageSetup::default();
        let para = |t: &str| Paragraph {
            runs: vec![Run { text: t.into(), size_pt: None, font: None, fmt: Default::default() }],
            line_spacing: 1.0,
            ..Default::default()
        };
        let hf = |t: &str| HeadFoot { paragraphs: vec![para(t)], ..Default::default() };
        let owari = |t: &str| {
            let mut p = para(t);
            p.sect = Some(typeset::SectionBreak { raw: String::new(), page: paper, continuous: false, hf: Default::default() });
            Block::Para(p)
        };
        let mut d = Document {
            page: Some(paper),
            header: hf("三"),
            blocks: vec![owari("一の節"), owari("二の節"), Block::Para(para("三の節"))],
            ..Default::default()
        };
        d.sect_hf.insert(0, SectionHf { header: hf("一"), ..Default::default() });
        d.sect_hf.insert(1, SectionHf { header: hf("二"), title_pg: true, ..Default::default() });
        let s = layout(&d, &m, &Frame { measure_mm: 170.0, line_height_mm: 6.4, y0_mm: 24.0});
        assert_eq!(s.sect_hfs.len(), 3, "節ごとのヘッダーが揃っていない");
        let lines = doc_hf_lines(&d, &data, &s, paper).unwrap();
        let text = |k: usize| -> String { lines(k).iter().map(|l| l.text()).collect::<Vec<_>>().join("|") };
        // page numbers are 1-based, as the PDF writer asks for them
        assert_eq!(text(1), "一", "1 頁目は最初の節のヘッダー: {}", text(1));
        assert_eq!(text(2), "", "titlePg の節の先頭頁は空のはず: {}", text(2));
        assert_eq!(text(3), "三", "最後の節は文書のヘッダー: {}", text(3));
        // The labels of the header while it is edited: the number of the section (there are
        // three), and "first page" for the first page of the section that has its own
        let pn = paginate_full(&s, Paper::from_page(&paper));
        let kinds = page_hf_kinds(&d, &s, &pn.starts, typeset::NoteNumFmt::Decimal);
        assert_eq!(kinds.len(), 3);
        assert_eq!(kinds.iter().map(|k| k.section).collect::<Vec<_>>(), vec![Some(1), Some(2), Some(3)]);
        assert_eq!(kinds.iter().map(|k| k.first).collect::<Vec<_>>(), vec![false, true, false]);
    }

    /// The even pages show the even header and the odd ones the default one
    /// (ECMA-376 17.15.1.35); the first page keeps its own part under `w:titlePg` and still
    /// counts, so page 2 is even
    #[test]
    fn even_pages_show_the_even_header() {
        use typeset::{HeadFoot, PageSetup, Paragraph, Run};
        let (fam, _) = font::for_document(None).unwrap();
        let data = font::load(fam).unwrap();
        let m = Metrics::new(&data).unwrap();
        let hf = |t: &str| HeadFoot {
            paragraphs: vec![Paragraph {
                runs: vec![Run { text: t.into(), size_pt: None, font: None, fmt: Default::default() }],
                line_spacing: 1.0,
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut d = Document::plain(&vec!["行"; 140].join("\n"));
        d.header = hf("奇");
        d.even_odd = true;
        d.even_header = Some(hf("偶"));
        let paper = PageSetup::default();
        let s = layout(&d, &m, &Frame { measure_mm: 170.0, line_height_mm: 6.4, y0_mm: 24.0 });
        let pn = paginate_full(&s, Paper::from_page(&paper));
        assert!(pn.starts.len() >= 3, "{} pages", pn.starts.len());
        let lines = doc_hf_lines(&d, &data, &s, paper).unwrap();
        let text = |k: usize| -> String { lines(k).iter().map(|l| l.text()).collect::<Vec<_>>().join("|") };
        assert_eq!((text(1), text(2), text(3)), ("奇".into(), "偶".into(), "奇".into()));
        let kinds = page_hf_kinds(&d, &s, &pn.starts, typeset::NoteNumFmt::Decimal);
        assert_eq!(kinds[0].even, Some(false));
        assert_eq!(kinds[1].even, Some(true));
        assert_eq!(kinds[1].part, HfPart::Even);
        // A first page of its own wins, and the pages after it go on from page 2
        let mut d2 = d.clone();
        d2.title_pg = true;
        d2.first_header = Some(hf("頭"));
        let lines = doc_hf_lines(&d2, &data, &s, paper).unwrap();
        let text = |k: usize| -> String { lines(k).iter().map(|l| l.text()).collect::<Vec<_>>().join("|") };
        assert_eq!((text(1), text(2), text(3)), ("頭".into(), "偶".into(), "奇".into()));
        let kinds = page_hf_kinds(&d2, &s, &pn.starts, typeset::NoteNumFmt::Decimal);
        assert_eq!((kinds[0].first, kinds[0].even), (true, None));
        // The off setting shows the default header on every page, whatever the even part holds
        let mut d3 = d.clone();
        d3.even_odd = false;
        let lines = doc_hf_lines(&d3, &data, &s, paper).unwrap();
        assert_eq!(lines(2).iter().map(|l| l.text()).collect::<Vec<_>>().join("|"), "奇");
    }

    /// **A header shape anchored to its paragraph starts below the paragraphs before it**
    /// (`relativeFrom="paragraph"`, ECMA-376 20.4.2.11): the height of the first `n` header
    /// paragraphs is what the shape is pushed down by.
    #[test]
    fn paragraphs_above_a_header_anchor_push_it_down() {
        use typeset::{HeadFoot, Paragraph, Run};
        let para = Paragraph {
            runs: vec![Run { text: "見出し".into(), size_pt: None, font: None, fmt: Default::default() }],
            line_spacing: 1.0,
            ..Default::default()
        };
        let hf = HeadFoot { paragraphs: vec![para.clone(), para.clone(), para.clone(), para], ..Default::default() };
        let d = Document::plain("x");
        let h = |n| hf_paras_above_mm(&d, &hf, n);
        assert_eq!(h(0), 0.0);
        assert!(h(1) > 3.0, "{}", h(1));
        assert!((h(3) - 3.0 * h(1)).abs() < 0.01, "{} {}", h(3), h(1));
    }

    /// A taller header on the even pages pushes the body of the even pages only, and the odd
    /// pages go on with the height of their own header (ECMA-376 17.6.11); the page's number
    /// decides which is which, also where a section restarts the numbering
    #[test]
    fn a_taller_even_header_pushes_only_the_even_pages() {
        use typeset::{HeadFoot, Paragraph, Run};
        let para = |t: &str| Paragraph {
            runs: vec![Run { text: t.into(), size_pt: None, font: None, fmt: Default::default() }],
            line_spacing: 1.0,
            ..Default::default()
        };
        let hf = |n: usize| HeadFoot { paragraphs: (0..n).map(|i| para(&format!("見出し{i}"))).collect(), ..Default::default() };
        let mut d = Document::plain(&vec!["行"; 160].join("\n"));
        d.header = hf(1);
        d.even_odd = true;
        d.even_header = Some(hf(9));
        let (sheet, page, _) = doc_to_sheet(&d, None).expect("not laid out");
        let (top, even_top) = (page.top_mm, page.even_top_mm.expect("the even part pushes"));
        assert!(even_top > top + 20.0, "{top} {even_top}");
        let pn = paginate_full(&sheet, Paper::from_page(&page));
        assert!(pn.papers.len() >= 4, "{} pages", pn.papers.len());
        let tops: Vec<f32> = pn.papers.iter().map(|p| p.top_mm).collect();
        assert_eq!(tops[0], top);
        assert_eq!(tops[1], even_top);
        assert_eq!(tops[2], top);
        assert_eq!(tops[3], even_top);
        // The first page of a document that starts at page 2 is an even page
        d.page_start = Some(2);
        let (sheet, page, _) = doc_to_sheet(&d, None).expect("not laid out");
        let pn = paginate_full(&sheet, Paper::from_page(&page));
        assert_eq!(pn.papers[0].top_mm, even_top);
        assert_eq!(pn.papers[1].top_mm, top);
        // Without the setting every page keeps the default part's height
        d.even_odd = false;
        let (sheet, page, _) = doc_to_sheet(&d, None).expect("not laid out");
        assert!(page.even_top_mm.is_none());
        let pn = paginate_full(&sheet, Paper::from_page(&page));
        assert!(pn.papers.iter().all(|p| p.top_mm == top));
    }

    #[test]
    fn paper_size_changes_per_section() {
        use typeset::{Block, PageSetup, Paragraph, Run};
        let (fam, _) = font::for_document(None).unwrap();
        let data = font::load(fam).unwrap();
        let m = Metrics::new(&data).unwrap();
        let paper = |w: f32, h: f32| PageSetup {
            w_mm: w, h_mm: h, left_mm: 20.0, right_mm: 20.0,
            top_mm: 20.0, bottom_mm: 20.0, columns: 1, line_pitch_pt: 0.0, header_mm: 15.0, footer_mm: 17.5, char_grid: false, char_space_pt: 0.0, top_fixed: false, bottom_fixed: false, first_top_mm: None, first_bottom_mm: None, even_top_mm: None, even_bottom_mm: None, page_fmt: Default::default(), header_gap_mm: 0.0, footer_gap_mm: 0.0, gap_gives: [false; 2], borders: None, col_spec: typeset::ColumnSpec::NONE, line_num: typeset::LineNum::NONE };
        let tab = |t: &str, sect: Option<PageSetup>| Block::Para(Paragraph {
            runs: vec![Run { text: t.into(), size_pt: None, font: None, fmt: Default::default() }],
            line_spacing: 1.0,
            sect: sect.map(|page| typeset::SectionBreak {
                raw: String::new(), page, continuous: false, hf: Default::default() }),
            ..Default::default()
        });
        let d = Document {
            page: Some(paper(210.0, 297.0)),          // 最後の節 = 縦
            blocks: vec![
                tab("縦の節の本文", None),
                tab("縦の節の終わり", Some(paper(210.0, 297.0))),
                tab("横の節の本文", Some(paper(297.0, 210.0))),
                tab("また縦の節", None),
            ],
            ..Default::default()
        };
        let s = layout(&d, &m, &Frame { measure_mm: 170.0, line_height_mm: 6.4, y0_mm: 24.0});
        assert_eq!(s.sect_pages.len(), 3, "節ごとの紙が揃っていない: {:?}", s.sect_pages);

        let papers = paginate_full(&s, Paper::default()).papers;
        let widths: Vec<f32> = papers.iter().map(|p| p.width_mm).collect();
        // 縦 → 横 → 縦。**節の切れ目で必ず頁が割れる**ので3ページ以上になる
        assert!(papers.len() >= 3, "節の切れ目で頁が割れていない: {widths:?}");
        assert_eq!(widths[0], 210.0, "1ページ目が最初の節の紙になっていない: {widths:?}");
        assert!(widths.contains(&297.0), "横の節の紙が出ていない: {widths:?}");
        assert_eq!(*widths.last().unwrap(), 210.0, "最後の節が縦に戻っていない: {widths:?}");

        // PDF にしても落ちない(ページごとに大きさが違う紙を作る)
        let mut buf = Vec::new();
        to_pdf(&s, &data, Paper::default(), &mut buf).unwrap();
        assert_eq!(&buf[..5], b"%PDF-");
    }

    /// A section of one column that goes on below columns is cut at the foot of its pages, and
    /// the pages of the columns are taken as the fold made them
    #[test]
    fn one_column_goes_on_below_two_and_is_cut_at_the_foot_of_the_page() {
        let one = typeset::PageSetup::default();
        let two = typeset::PageSetup { columns: 2, ..one };
        let mut d = typeset::Document::plain(&(0..260).map(|i| format!("p{i}")).collect::<Vec<_>>().join("\n"));
        let ends = |page| Some(typeset::SectionBreak { raw: String::new(), page, continuous: true, hf: Default::default() });
        for (i, page) in [(50, one), (170, two)] {
            if let typeset::Block::Para(p) = &mut d.blocks[i] {
                p.sect = ends(page);
            }
        }
        d.page = Some(one);
        let (s, page, _) = doc_to_sheet(&d, None).unwrap();
        let pn = paginate_full(&s, Paper::from_page(&page));
        let mut last = (0usize, 0.0f32, 0.0f32);
        for (l, &p) in s.lines.iter().zip(&pn.pages).filter(|(l, _)| !l.cells.is_empty()) {
            let (x, y) = (l.cells[0].x_mm, l.y_mm - pn.offsets[p - 1]);
            assert!(y > page.top_mm && y < page.h_mm - page.bottom_mm, "{} at {y} on page {p}", l.text());
            assert!((p, x > 60.0) > (last.0, last.1 > 60.0) || (p == last.0 && y > last.2) || (p == last.0 && x < last.1), "{} is out of order", l.text());
            last = (p, x, y);
        }
        // Every page but the last is filled: its text reaches the foot
        for p in 1..*pn.pages.iter().max().unwrap() {
            let low = s.lines.iter().zip(&pn.pages).filter(|(_, &q)| q == p).map(|(l, _)| l.y_mm - pn.offsets[p - 1]).fold(0.0f32, f32::max);
            assert!(low > page.h_mm - page.bottom_mm - 12.0, "page {p} ends at {low}");
        }
    }

    /// Empty paragraphs take their lines at the top of the next page too. The empty paragraph that
    /// only ends a section makes no page
    #[test]
    fn empty_paragraphs_go_on_to_the_next_page() {
        let page = typeset::PageSetup::default();
        let place = |empty: usize| {
            let mut d = typeset::Document::plain(&format!("top{}end", "\n".repeat(empty + 1)));
            d.page = Some(page);
            let (s, page, _) = doc_to_sheet(&d, None).unwrap();
            let pn = paginate_full(&s, Paper::from_page(&page));
            let i = s.lines.iter().position(|l| l.text() == "end").unwrap();
            (pn.pages[i], s.lines[i].y_mm - pn.offsets[pn.pages[i] - 1])
        };
        let first = (1..80).find(|&n| place(n).0 == 2).unwrap();
        let step = place(1).1 - place(0).1;
        assert!((place(first + 5).1 - place(first).1 - 5.0 * step).abs() < 0.05, "{:?} {:?}", place(first), place(first + 5));
        assert_eq!(place(first + 5).0, 2);
        // a page full of text, and the paragraph that ends the section
        let mut d = typeset::Document::plain(&format!("{}\nnext", "a\n".repeat(first)));
        if let typeset::Block::Para(p) = &mut d.blocks[first] {
            p.sect = Some(typeset::SectionBreak { raw: String::new(), page, continuous: false, hf: Default::default() });
        }
        d.page = Some(page);
        let (s, page, _) = doc_to_sheet(&d, None).unwrap();
        assert_eq!(paginate_full(&s, Paper::from_page(&page)).offsets.len(), 2);
    }

    /// **A continuous section that restarts the numbering** (`w:pgNumType
    /// w:start`, ECMA-376 17.6.12) gives its number to the page it starts in:
    /// "the page number that appears on the first page of the section". The
    /// roman pages of a front matter end with it, as in Word's contents
    /// template b1c069f4 (2026-10-21)
    #[test]
    fn a_continuous_section_that_restarts_numbers_the_page_it_starts_in() {
        use typeset::{Block, NoteNumFmt, PageSetup, Paragraph, Run, SectionHf};
        let (fam, _) = font::for_document(None).unwrap();
        let data = font::load(fam).unwrap();
        let m = Metrics::new(&data).unwrap();
        let page = |fmt: NoteNumFmt| PageSetup {
            w_mm: 210.0, h_mm: 297.0, left_mm: 20.0, right_mm: 20.0,
            top_mm: 20.0, bottom_mm: 20.0, columns: 1, line_pitch_pt: 0.0, header_mm: 15.0, footer_mm: 17.5, char_grid: false, char_space_pt: 0.0, top_fixed: false, bottom_fixed: false, first_top_mm: None, first_bottom_mm: None, even_top_mm: None, even_bottom_mm: None, page_fmt: fmt, header_gap_mm: 0.0, footer_gap_mm: 0.0, gap_gives: [false; 2], borders: None, col_spec: typeset::ColumnSpec::NONE, line_num: typeset::LineNum::NONE };
        let para = |t: &str, sect: Option<(PageSetup, bool)>| Block::Para(Paragraph {
            runs: vec![Run { text: t.into(), size_pt: None, font: None, fmt: Default::default() }],
            line_spacing: 1.0,
            sect: sect.map(|(page, continuous)| typeset::SectionBreak { raw: String::new(), page, continuous, hf: Default::default() }),
            ..Default::default()
        });
        let mut d = Document {
            page: Some(page(NoteNumFmt::Decimal)),
            page_start: Some(1),
            blocks: vec![
                para("表紙", Some((page(NoteNumFmt::LowerRoman), false))),
                // About one and a half pages
                para(&"あ".repeat(2700), Some((page(NoteNumFmt::LowerRoman), true))),
                para(&"い".repeat(4500), None),
            ],
            ..Default::default()
        };
        d.sect_hf.insert(0, SectionHf::default());
        d.sect_hf.insert(1, SectionHf::default());
        let s = layout(&d, &m, &Frame { measure_mm: 170.0, line_height_mm: 6.4, y0_mm: 24.0 });
        assert_eq!(s.num_sects.len(), 3, "{:?}", s.num_sects);
        let pn = paginate_full(&s, Paper::default());
        let nums = page_numbers(&d, &s.num_sects, &pn.starts, pn.offsets.len(), NoteNumFmt::Decimal);
        let label: Vec<String> = nums.iter().map(|(n, f)| f.label(*n)).collect();
        // The cover is i, the front matter's first page ii; the third sheet holds the end of the
        // front matter and the start of the section that restarts, so it is 1
        assert!(label.len() >= 4, "{label:?}");
        assert_eq!(&label[..4], &["i", "ii", "1", "2"], "{label:?}");
    }

    /// The date of a `DATE` field is today's when the document is printed, and
    /// the document itself keeps the result it had
    #[test]
    fn a_date_field_is_worked_out_again_when_printed() {
        use typeset::{Block, Paragraph, Run};
        let mut p = Paragraph {
            runs: vec![Run { text: "2000".into(), size_pt: None, font: None, fmt: Default::default() }],
            ..Default::default()
        };
        p.add_field(r#" DATE \@ "yyyy" "#, 0, 4);
        let d = Document { blocks: vec![Block::Para(p)], ..Default::default() };
        let year = typeset::FieldTime::now().year.to_string();
        let (shown, _, _) = doc_laid(&d, None).unwrap();
        assert_eq!(shown.body_text(), year);
        assert_eq!(d.body_text(), "2000", "the file's own result is not touched");
    }

    #[test]
    fn single_section_keeps_the_old_layout() {
        let (s, _) = sheet("いろはにほへと。".repeat(200).as_str(), Align::Left);
        assert!(s.sect_pages.is_empty(), "節が1つなのに節ごとの紙を持った");
        let (pages, offsets) = paginate(&s, Paper::default());
        let pf = paginate_full(&s, Paper::default());
        let (p2, o2, papers) = (pf.pages, pf.offsets, pf.papers);
        assert_eq!(pages, p2);
        assert_eq!(offsets, o2);
        assert!(papers.iter().all(|p| p.width_mm == 210.0), "紙が勝手に変わった");
    }


    /// **A three-line paragraph is never split one and two, or two and one**
    /// (`w:widowControl`, ECMA-376 17.3.1.44, on unless the file turns it off).
    /// Moving the last line down to keep it company must not leave the first
    /// line alone; the business plan e22e6b47 did that at the foot of a page
    /// (2026-09-23).
    #[test]
    fn a_three_line_paragraph_moves_whole_rather_than_leave_one_line() {
        let run = |t: &str| typeset::Run { text: t.into(), size_pt: None, font: None, fmt: Default::default() };
        let nagai = "word ".repeat(45);
        let mut moved = 0;
        for n in 20..80 {
            let mut d = typeset::Document::plain(&vec!["line"; n].join("\n"));
            d.blocks.push(typeset::Block::Para(typeset::Paragraph { runs: vec![run(&nagai)], ..Default::default() }));
            let laid = layout_doc(&d, &DocOpts::default(), &[]).expect("組めない");
            let pn = paginate_full(&laid.sheet, Paper::from_page(&laid.page));
            let s = &laid.sheet;
            let ps: Vec<usize> = s
                .lines
                .iter()
                .enumerate()
                .filter(|(_, l)| l.cells.iter().map(|c| c.ch).collect::<String>().starts_with("word"))
                .map(|(i, _)| pn.pages[i])
                .collect();
            assert_eq!(ps.len(), 3, "{n} 行: 段落が 3 行になっていない(試験の前提が崩れた): {ps:?}");
            assert!(ps.iter().all(|p| *p == ps[0]), "{n} 行: 3 行の段落が頁で分かれた: {ps:?}");
            let mae = s.lines.iter().enumerate().filter(|(_, l)| l.cells.iter().map(|c| c.ch).collect::<String>() == "line").map(|(i, _)| pn.pages[i]).max().unwrap();
            if ps[0] > mae {
                moved += 1;
            }
        }
        assert!(moved > 0, "段落が頁の境に来る場合を作れなかった(試験の前提が崩れた)");
    }

    /// **`w:keepLines` keeps all the lines of a paragraph on one page**
    /// (ECMA-376 17.3.1.14), also when the widow control is off, which would
    /// let the paragraph split between its lines
    #[test]
    fn keep_lines_keeps_a_paragraph_on_one_page() {
        let run = |t: &str| typeset::Run { text: t.into(), size_pt: None, font: None, fmt: Default::default() };
        let nagai = "word ".repeat(45);
        let pages_of = |n: usize, keep: Option<bool>| {
            let mut d = typeset::Document::plain(&vec!["line"; n].join("\n"));
            d.blocks.push(typeset::Block::Para(typeset::Paragraph {
                runs: vec![run(&nagai)],
                widow_control: Some(false),
                keep_lines: keep,
                ..Default::default()
            }));
            let laid = layout_doc(&d, &DocOpts::default(), &[]).expect("組めない");
            let pn = paginate_full(&laid.sheet, Paper::from_page(&laid.page));
            laid.sheet
                .lines
                .iter()
                .enumerate()
                .filter(|(_, l)| l.cells.iter().map(|c| c.ch).collect::<String>().starts_with("word"))
                .map(|(i, _)| pn.pages[i])
                .collect::<Vec<usize>>()
        };
        let mut split_without = 0;
        let mut moved = 0;
        for n in 20..80 {
            let free = pages_of(n, None);
            assert_eq!(free.len(), 3, "{n}: the paragraph is not three lines");
            if free.iter().any(|p| *p != free[0]) {
                split_without += 1;
                let kept = pages_of(n, Some(true));
                assert!(kept.iter().all(|p| *p == kept[0]), "{n}: kept lines were split: {kept:?}");
                if kept[0] > free[0] {
                    moved += 1;
                }
            }
        }
        assert!(split_without > 0 && moved == split_without, "no split to repair: {split_without} {moved}");
    }

    /// **見出しを `w:keepNext` で次の頁へ送ったら、その頁は見出しから
    /// 始まる。**
    ///
    /// 見出しの次が表の行で、行ごと次の頁へ移るとき、見出しも一緒に移ります
    /// (ECMA-376 17.3.1.15)。頁の切れ目(`starts`)があふれた行のまま
    /// だと、切れ目で頁を引く画面・絵・罫線は、見出しと行の上の方を前の頁に
    /// 置きます。型紙 e22e6b47 は「Company ownership/legal entity」と
    /// ▶ を前の頁のフッターの下に描いていました(2026-09-23)。
    #[test]
    fn a_heading_kept_with_the_next_row_starts_the_new_page() {
        let run = |t: &str| typeset::Run { text: t.into(), size_pt: None, font: None, fmt: Default::default() };
        let mut hit = 0;
        for n in 20..70 {
            let mut d = typeset::Document::plain(&vec!["line"; n].join("\n"));
            d.blocks.push(typeset::Block::Para(typeset::Paragraph {
                runs: vec![run("Heading")],
                keep_next: Some(true),
                ..Default::default()
            }));
            let cell = typeset::Cellbox {
                paragraphs: vec![typeset::Paragraph { runs: vec![run("row one")], ..Default::default() },
                                 typeset::Paragraph { runs: vec![run("row two")], ..Default::default() },
                                 typeset::Paragraph { runs: vec![run("row three")], ..Default::default() }],
                ..Default::default()
            };
            d.blocks.push(typeset::Block::Table(typeset::Table {
                col_mm: vec![],
                rows: vec![vec![cell]],
                ..Default::default()
            }));
            let laid = layout_doc(&d, &DocOpts::default(), &[]).expect("組めない");
            let pn = paginate_full(&laid.sheet, Paper::from_page(&laid.page));
            let s = &laid.sheet;
            let mi = s.lines.iter().position(|l| l.cells.iter().map(|c| c.ch).collect::<String>() == "Heading").unwrap();
            let ri = s.lines.iter().position(|l| l.cells.iter().map(|c| c.ch).collect::<String>() == "row one").unwrap();
            // 見出しが行と一緒に次の頁へ送られた回だけを見る
            if pn.pages[mi] < 2 || pn.pages[mi] != pn.pages[ri] || pn.pages[mi - 1] == pn.pages[mi] {
                continue;
            }
            hit += 1;
            let k = pn.pages[mi] - 1;
            assert_eq!(
                pn.page_at(s.lines[mi].y_mm), k,
                "{n} 行: 見出しは {} 頁目に割り当てたのに、切れ目 {:?} では前の頁になる",
                pn.pages[mi], pn.starts
            );
            let top = s.cell_boxes.iter().map(|b| b.top_mm).fold(f32::INFINITY, f32::min);
            assert_eq!(pn.page_at(top), k, "{n} 行: 行の上端が前の頁に残る");
        }
        assert!(hit > 0, "見出しが行と一緒に送られる場合を 1 つも作れなかった(試験の前提が崩れた)");
    }

    /// **The title of a table stays with the table's first row.** A title alone at the foot of
    /// a page goes to the next page with the row (the title paragraph is kept with the next).
    #[test]
    fn the_title_of_a_table_is_never_left_alone_at_the_foot_of_a_page() {
        let run = |t: &str| typeset::Run { text: t.into(), size_pt: None, font: None, fmt: Default::default() };
        let mut moved = 0;
        for n in 20..70 {
            let mut d = typeset::Document::plain(&vec!["line"; n].join("\n"));
            let cell = typeset::Cellbox {
                paragraphs: vec![typeset::Paragraph { runs: vec![run("row one")], ..Default::default() },
                                 typeset::Paragraph { runs: vec![run("row two")], ..Default::default() }],
                ..Default::default()
            };
            d.blocks.push(typeset::Block::Table(typeset::Table {
                col_mm: vec![],
                title: Some("TableTitle".into()),
                rows: vec![vec![cell]],
                ..Default::default()
            }));
            let laid = layout_doc(&d, &DocOpts::default(), &[]).expect("composes");
            let pn = paginate_full(&laid.sheet, Paper::from_page(&laid.page));
            let s = &laid.sheet;
            let text = |l: &typeset::Line| l.cells.iter().map(|c| c.ch).collect::<String>();
            let ti = s.lines.iter().position(|l| text(l) == "TableTitle").expect("the title is drawn");
            let ri = s.lines.iter().position(|l| text(l) == "row one").unwrap();
            assert_eq!(pn.pages[ti], pn.pages[ri], "{n} lines: the title is on another page than the first row");
            if pn.pages[ti] >= 2 && pn.pages[ti - 1] != pn.pages[ti] {
                moved += 1;
            }
        }
        assert!(moved > 0, "no case where the title starts a page");
    }

    /// **紙の外へ字が出ないか。** 節で紙が変わるとき、文書の紙(最後の節)で
    /// 裏返すと、向きの違うページで字が紙からはみ出す(縦297と横210で87mmずれる)。
    /// ページの大きさだけを見る試験では通ってしまうので、**中身の座標**を見る
    #[test]
    fn text_stays_inside_paper_across_sections() {
        use typeset::{Block, PageSetup, Paragraph, Run};
        let (fam, _) = font::for_document(None).unwrap();
        let data = font::load(fam).unwrap();
        let m = Metrics::new(&data).unwrap();
        let paper = |w: f32, h: f32| PageSetup {
            w_mm: w, h_mm: h, left_mm: 20.0, right_mm: 20.0,
            top_mm: 20.0, bottom_mm: 20.0, columns: 1, line_pitch_pt: 0.0, header_mm: 15.0, footer_mm: 17.5, char_grid: false, char_space_pt: 0.0, top_fixed: false, bottom_fixed: false, first_top_mm: None, first_bottom_mm: None, even_top_mm: None, even_bottom_mm: None, page_fmt: Default::default(), header_gap_mm: 0.0, footer_gap_mm: 0.0, gap_gives: [false; 2], borders: None, col_spec: typeset::ColumnSpec::NONE, line_num: typeset::LineNum::NONE };
        let tab = |t: &str, sect: Option<PageSetup>| Block::Para(Paragraph {
            runs: vec![Run { text: t.into(), size_pt: None, font: None, fmt: Default::default() }],
            line_spacing: 1.0,
            sect: sect.map(|page| typeset::SectionBreak {
                raw: String::new(), page, continuous: false, hf: Default::default() }),
            ..Default::default()
        });
        let d = Document {
            page: Some(paper(210.0, 297.0)),
            blocks: vec![
                tab("縦の節。", Some(paper(210.0, 297.0))),
                tab("横の節。ここは紙が低い(210mm)ので、裏返しを間違えると外へ出る。", None),
            ],
            ..Default::default()
        };
        // 2つ目の節は Document::page(縦)なので、横は1つ目…ではない。
        // 節末に紙を置いた1段目が縦、残りが最後の節。ここでは横紙を最後に置く
        let d = Document { page: Some(paper(297.0, 210.0)), ..d };
        let s = layout(&d, &m, &Frame { measure_mm: 170.0, line_height_mm: 6.4, y0_mm: 24.0});
        let pf = paginate_full(&s, Paper::default());
        let (pages, offsets, papers) = (pf.pages, pf.offsets, pf.papers);
        for (i, line) in s.lines.iter().enumerate() {
            if line.cells.is_empty() { continue }
            let k = pages[i];
            let pp = papers[k - 1];
            let y = pp.height_mm - (line.y_mm - offsets[k - 1]);
            assert!(y >= 0.0 && y <= pp.height_mm,
                "{k}ページ目({}x{})で字が紙の外: y={y}", pp.width_mm, pp.height_mm);
            let right = pp.margin_mm + line.cells.last().unwrap().x_mm
                + line.cells.last().unwrap().w_mm;
            assert!(right <= pp.width_mm + 0.5,
                "{k}ページ目で字が右へはみ出した: {right}mm > {}mm", pp.width_mm);
        }
    }


    /// **1ページ目だけ紙が違う**という壊れ方。節ごとの紙を「上の余白から」
    /// 置くと、その手前を引いたときに節が無いと読めて、1ページ目が
    /// 最後の節の紙で刷られる。実物の2節 docx を PDF まで通して見つけた
    #[test]
    fn first_page_uses_the_first_sections_paper() {
        use typeset::{Block, PageSetup, Paragraph, Run};
        let (fam, _) = font::for_document(None).unwrap();
        let data = font::load(fam).unwrap();
        let m = Metrics::new(&data).unwrap();
        let paper = |w: f32, h: f32| PageSetup {
            w_mm: w, h_mm: h, left_mm: 20.0, right_mm: 20.0,
            top_mm: 20.0, bottom_mm: 20.0, columns: 1, line_pitch_pt: 0.0, header_mm: 15.0, footer_mm: 17.5, char_grid: false, char_space_pt: 0.0, top_fixed: false, bottom_fixed: false, first_top_mm: None, first_bottom_mm: None, even_top_mm: None, even_bottom_mm: None, page_fmt: Default::default(), header_gap_mm: 0.0, footer_gap_mm: 0.0, gap_gives: [false; 2], borders: None, col_spec: typeset::ColumnSpec::NONE, line_num: typeset::LineNum::NONE };
        let tab = |t: &str, sect: Option<PageSetup>| Block::Para(Paragraph {
            runs: vec![Run { text: t.into(), size_pt: None, font: None, fmt: Default::default() }],
            line_spacing: 1.0,
            sect: sect.map(|page| typeset::SectionBreak {
                raw: String::new(), page, continuous: false, hf: Default::default() }),
            ..Default::default()
        });
        let d = Document {
            page: Some(paper(297.0, 210.0)),                  // 最後の節 = 横
            blocks: vec![
                tab("縦の節", Some(paper(210.0, 297.0))),       // 最初の節 = 縦
                tab("横の節", None),
            ],
            ..Default::default()
        };
        // 上の余白より上を引いても、最初の節が返らねばならない
        let s = layout(&d, &m, &Frame { measure_mm: 170.0, line_height_mm: 6.4, y0_mm: 20.0});
        assert_eq!(s.setup_at(0.0).map(|g| (g.w_mm, g.h_mm)), Some((210.0, 297.0)),
            "巻物の頭で最初の節が引けない: {:?}", s.sect_pages);

        let page_of = Paper::hitoshii(297.0, 210.0, 20.0 );
        let papers = paginate_full(&s, page_of).papers;
        assert_eq!((papers[0].width_mm, papers[0].height_mm), (210.0, 297.0),
            "1ページ目が最後の節の紙で刷られた");
    }


    /// **画像・罫線の頁割りが本文とずれない。**
    ///
    /// ここは長らく本文とは別に「どの頁も同じ高さ」と決め打ちした近似を
    /// 持っていた。同じ y に居る本文の行と同じ頁に来ることを直接見る —
    /// 「PDF が出来た」だけを見る試験はこのずれを通してしまう
    /// (DESIGN.md「緑は『正しい』ではなく『この物差しでは差が出ない』」)
    /// **上下の余白が左右と違う文書でも、どの頁も同じ高さで始まる。**
    ///
    /// 2026-08-30、内閣府の告知書(左右 25mm・上下 30mm)で見つけました。
    /// `Paper` が余白を1つしか持たず、頁割りが**左の余白を上下にも**
    /// 使っていたので、2頁目からの本文が 25mm の高さで始まり、1頁に
    /// 2行余分に入っていました。13頁の文書が 11頁になります。
    #[test]
    fn every_page_starts_at_the_top_margin() {
        let pg = typeset::PageSetup {
            w_mm: 210.0, h_mm: 297.0,
            left_mm: 25.0, right_mm: 25.0, top_mm: 30.0, bottom_mm: 30.0,
            columns: 1, line_pitch_pt: 0.0, header_mm: 15.0, footer_mm: 17.5, char_grid: false, char_space_pt: 0.0, top_fixed: false, bottom_fixed: false, first_top_mm: None, first_bottom_mm: None, even_top_mm: None, even_bottom_mm: None, page_fmt: Default::default(), header_gap_mm: 0.0, footer_gap_mm: 0.0, gap_gives: [false; 2], borders: None, col_spec: typeset::ColumnSpec::NONE, line_num: typeset::LineNum::NONE };
        // 助手の `sheet` は固定の枠で組むので、ここは紙の設定に合わせて
        // 自分で組みます(1頁目の頭も `top_mm + BASE_UP_MM` になります)
        let (fam, _) = font::for_text(None, "いろは".chars()).unwrap();
        let data = font::load(fam).unwrap();
        let m = Metrics::new(&data).unwrap();
        let d = Document::plain(&"いろはにほへとちりぬるを。".repeat(400));
        let s = layout(&d, &m, &Frame {
            measure_mm: pg.column_measure_mm(),
            line_height_mm: typeset::LINE_MM,
            y0_mm: pg.top_mm + typeset::BASE_UP_MM
        });
        let pg2 = paginate_full(&s, Paper::from_page(&pg));
        assert!(pg2.offsets.len() >= 3, "頁が足りず試験にならない");
        // 各頁の1行目が、紙の上から見て同じ高さに来ること
        let mut atama: Vec<f32> = Vec::new();
        for (k, _) in pg2.offsets.iter().enumerate() {
            let i = pg2.pages.iter().position(|p| *p == k + 1).expect("頁が空");
            atama.push(s.lines[i].y_mm - pg2.offsets[k]);
        }
        for (k, y) in atama.iter().enumerate().skip(1) {
            assert!((y - atama[0]).abs() < 0.05,
                    "{} 頁目の頭が1頁目とずれた: {y} / {}", k + 1, atama[0]);
        }
        // その高さは**上の余白**(左の 25mm ではない)
        assert!((atama[0] - (pg.top_mm + typeset::BASE_UP_MM)).abs() < 0.05,
                "頭が上の余白から始まっていない: {}", atama[0]);
    }

    #[test]
    fn image_and_border_pagination_matches_the_text() {
        let (s, _) = sheet(&"いろはにほへとちりぬるを。".repeat(400), Align::Left);
        let pg = paginate_full(&s, Paper::default());
        assert!(pg.offsets.len() >= 3, "頁が足りず試験にならない: {}", pg.offsets.len());
        for (i, line) in s.lines.iter().enumerate() {
            if line.cells.is_empty() { continue }
            assert_eq!(pg.page_at(line.y_mm), pg.pages[i] - 1,
                "行 {i}(y={})の頁が本文とずれた", line.y_mm);
        }
    }

    /// 節で紙が変わる文書でも同じ。**紙の高さが頁ごとに違う**ので、
    /// 「どの頁も同じ高さ」の近似はここで必ず外れる
    #[test]
    fn image_and_border_pagination_matches_the_text_across_sections() {
        use typeset::{Block, PageSetup, Paragraph, Run};
        let (fam, _) = font::for_document(None).unwrap();
        let data = font::load(fam).unwrap();
        let m = Metrics::new(&data).unwrap();
        let paper = |w: f32, h: f32| PageSetup {
            w_mm: w, h_mm: h, left_mm: 20.0, right_mm: 20.0,
            top_mm: 20.0, bottom_mm: 20.0, columns: 1, line_pitch_pt: 0.0, header_mm: 15.0, footer_mm: 17.5, char_grid: false, char_space_pt: 0.0, top_fixed: false, bottom_fixed: false, first_top_mm: None, first_bottom_mm: None, even_top_mm: None, even_bottom_mm: None, page_fmt: Default::default(), header_gap_mm: 0.0, footer_gap_mm: 0.0, gap_gives: [false; 2], borders: None, col_spec: typeset::ColumnSpec::NONE, line_num: typeset::LineNum::NONE };
        let tab = |t: &str, sect: Option<PageSetup>| Block::Para(Paragraph {
            runs: vec![Run { text: t.into(), size_pt: None, font: None, fmt: Default::default() }],
            line_spacing: 1.0,
            sect: sect.map(|page| typeset::SectionBreak {
                raw: String::new(), page, continuous: false, hf: Default::default() }),
            ..Default::default()
        });
        let long_text = "いろはにほへとちりぬるを。".repeat(120);
        let d = Document {
            page: Some(paper(297.0, 210.0)),                       // 最後の節 = 横
            blocks: vec![
                tab(&long_text, Some(paper(210.0, 297.0))),              // 縦の節
                tab(&long_text, None),                                  // 横の節
            ],
            ..Default::default()
        };
        let s = layout(&d, &m, &Frame { measure_mm: 170.0, line_height_mm: 6.4, y0_mm: 20.0});
        let pg = paginate_full(&s, Paper::default());
        assert!(pg.papers.iter().any(|q| q.width_mm == 297.0), "横の紙が出ていない");
        for (i, line) in s.lines.iter().enumerate() {
            if line.cells.is_empty() { continue }
            assert_eq!(pg.page_at(line.y_mm), pg.pages[i] - 1,
                "行 {i}(y={})の頁が本文とずれた", line.y_mm);
        }
    }

    #[test]
    fn becomes_pdf() {
        let b = pdf_of("日本語の書類を紙にする。", Align::Left);
        assert_eq!(&b[..5], b"%PDF-", "PDF になっていない");
        assert!(b.len() > 1000, "中身が薄すぎる: {} バイト", b.len());
    }

    #[test]
    fn built_from_the_same_layout_as_the_screen() {
        // 組み直さないので、行数は紙面のまま
        let (s, data) = sheet("一行目\n二行目\n三行目", Align::Left);
        assert_eq!(s.lines.len(), 3);
        let mut buf = Vec::new();
        to_pdf(&s, &data, Paper::default(), &mut buf).unwrap();
        assert_eq!(&buf[..5], b"%PDF-");
    }

    #[test]
    fn centering_reaches_paper() {
        // 揃えは紙面の x に入っているので、PDF 側で作り直さない
        let (left, _) = sheet("表題", Align::Left);
        let (center, _) = sheet("表題", Align::Center);
        assert!(
            center.lines[0].cells[0].x_mm > left.lines[0].cells[0].x_mm,
            "中央揃えが紙面に出ていない"
        );
    }

    #[test]
    fn empty_layout_does_not_panic() {
        let (fam, _) = font::for_document(None).unwrap();
        let data = font::load(fam).unwrap();
        let mut buf = Vec::new();
        to_pdf(&Sheet::default(), &data, Paper::default(), &mut buf).unwrap();
        assert_eq!(&buf[..5], b"%PDF-");
    }
}

#[cfg(test)]
mod page_tests {
    use typeset::{font, layout, Document, Frame, Metrics};

    use super::*;

    fn pages(n_lines: usize) -> usize {
        let (fam, _) = font::for_document(None).unwrap();
        let data = font::load(fam).unwrap();
        let m = Metrics::new(&data).unwrap();
        let text = vec!["行"; n_lines].join("\n");
        let d = Document::plain(&text);
        let s = layout(&d, &m, &Frame { measure_mm: 170.0, line_height_mm: 6.4, y0_mm: 24.0});
        let mut buf = Vec::new();
        to_pdf(&s, &data, Paper::default(), &mut buf).unwrap();
        // ページ数は PDF の /Count に書かれている
        let hay = String::from_utf8_lossy(&buf).to_string();
        let i = hay.find("/Count ").expect("/Count が無い") + 7;
        hay[i..].chars().take_while(|c| c.is_ascii_digit())
            .collect::<String>().parse().unwrap()
    }

    #[test]
    fn long_document_spans_pages() {
        // A4 で本文が入るのは 40行くらい。100行が1ページに収まっていたら
        // それは「下へ黙ってはみ出している」ということ
        assert_eq!(pages(10), 1, "10行で複数ページになった");
        let p100 = pages(100);
        assert!(p100 >= 3, "100行が {p100} ページにしかならない(はみ出している)");
    }

    #[test]
    fn page_count_matches_line_count() {
        // A4(y0=24, 下余白20)に入るのは約40行。100行なら3ページ
        let n = pages(100);
        assert!((3..=4).contains(&n), "100行が {n} ページ(40行/頁の見当と合わない)");
        assert!(pages(300) >= 8, "300行が {} ページ", pages(300));
    }
}

#[cfg(test)]
mod hf_tests {
    use typeset::{font, layout, layout_hf, Document, Frame, HeadFoot, Metrics, PageSetup,
                  PAGE_MARK};

    use super::*;

    /// **文書のヘッダーとフッターが、頁ごとの行として紙に渡る。** 前は
    /// `doc_to_pdf` が空の閉包を渡していて、PDF に頭も足も無かった
    /// (2026-09-08、Word と並べて見つけた)
    #[test]
    fn the_documents_header_and_footer_are_laid_out_for_each_page() {
        let mut d = Document::plain(&vec!["行"; 100].join("\n"));
        let hf = |t: &str| HeadFoot {
            paragraphs: Document::plain(t).paragraphs().cloned().collect(),
            part: None,
            anchors: Vec::new(),
            anchor_para: Vec::new(),
            blocks: Vec::new(),
        };
        d.header = hf("頭の字");
        d.footer = hf(&format!("足 {PAGE_MARK}"));
        let (dd, laid, _) = doc_laid(&d, None).expect("組めない");
        let lines = doc_hf_lines(&dd, &laid.font, &laid.sheet, laid.page).expect("頭と足が組めない");
        let p1: Vec<String> = lines(1).iter().map(|l| l.text()).collect();
        assert!(p1.iter().any(|t| t.contains("頭の字")), "1頁目にヘッダーが無い: {p1:?}");
        assert!(p1.iter().any(|t| t.contains("足 1")), "1頁目のフッターに頁番号が無い: {p1:?}");
        let p2: Vec<String> = lines(2).iter().map(|l| l.text()).collect();
        assert!(p2.iter().any(|t| t.contains("足 2")), "2頁目の番号が違う: {p2:?}");
    }

    /// A table of a header whose rows state no height is as tall as its text, and the body starts
    /// below it (it started on top of the paragraph under the table)
    #[test]
    fn the_body_starts_below_a_table_of_the_header() {
        let mut d = Document::plain("body");
        let cell = || typeset::Cellbox { paragraphs: vec![Document::plain("x").paragraphs().next().unwrap().clone()], ..Default::default() };
        let table = |row_mm: Vec<f32>| typeset::Table { col_mm: vec![60.0], rows: (0..6).map(|_| vec![cell()]).collect(), row_mm, ..Default::default() };
        let mut top = |t: typeset::Table| {
            d.header.blocks = vec![typeset::Block::Table(t), Document::plain("under").blocks.remove(0)];
            d.header.paragraphs = Document::plain("under").paragraphs().cloned().collect();
            let (dd, laid, _) = doc_laid(&d, None).unwrap();
            let under = doc_hf_lines(&dd, &laid.font, &laid.sheet, laid.page).unwrap()(1).iter().find(|l| l.text().contains("under")).unwrap().y_mm;
            let body = laid.sheet.lines.iter().find(|l| l.from_body).unwrap().y_mm;
            (under, body)
        };
        let (under, body) = top(table(Vec::new()));
        assert!(body > under + 3.0, "the body at {body} is on the line at {under}");
        // stated heights are counted as before
        let (_, tall) = top(table(vec![12.0; 6]));
        assert!(tall > body + 10.0, "{tall} {body}");
    }

    #[test]
    fn page_numbers_on_every_page_without_changing_the_count() {
        let (fam, _) = font::for_document(None).unwrap();
        let data = font::load(fam).unwrap();
        let m = Metrics::new(&data).unwrap();
        let text = vec!["行"; 100].join("\n");
        let d = Document::plain(&text);
        let s = layout(&d, &m, &Frame { measure_mm: 170.0, line_height_mm: 6.4, y0_mm: 24.0});
        let pg = PageSetup::default();
        let hf = HeadFoot {
            paragraphs: Document::plain(&PAGE_MARK.to_string())
                .paragraphs().cloned().collect(),
            part: None,
            anchors: Vec::new(),
            anchor_para: Vec::new(),
            blocks: Vec::new(),
        };
        let mut buf = Vec::new();
        to_pdf_with(&s, &data, Paper::default(), &PageDress::default(),
            |k| layout_hf(&hf, &m, &pg, 6.4, k, 9, true, typeset::DEFAULT_PT), &mut buf).unwrap();
        assert_eq!(&buf[..5], b"%PDF-");
        // ページ数は本文で決まる(飾りで増えない)
        let hay = String::from_utf8_lossy(&buf).to_string();
        let i = hay.find("/Count ").unwrap() + 7;
        let n: usize = hay[i..].chars().take_while(|c| c.is_ascii_digit())
            .collect::<String>().parse().unwrap();
        assert!((3..=4).contains(&n), "{n} ページ");
    }
}

#[cfg(test)]
mod body_page_number_tests {
    use super::*;

    /// A `PAGE` field in the body prints the number of the page that holds its line, and
    /// `NUMPAGES` the number of pages (print and PDF take the pages from `doc_pages`)
    #[test]
    fn a_page_field_in_the_body_prints_its_page() {
        let line = format!("{}行{}", typeset::PAGE_MARK, typeset::PAGES_MARK);
        let text = vec![line; 100].join("\n");
        let d = typeset::Document::plain(&text);
        let got = doc_pages(&d, None).unwrap();
        let pages = got.leaves.len();
        assert!(pages >= 3, "{pages}");
        let pn = paginate_full(&got.sheet, got.paper);
        let mut seen = std::collections::BTreeSet::new();
        for (i, l) in got.sheet.lines.iter().enumerate() {
            let t: String = l.cells.iter().map(|c| c.ch).collect();
            assert_eq!(t, format!("{}行{}", pn.pages[i], pages), "{t:?}");
            seen.insert(pn.pages[i]);
        }
        assert_eq!(seen.len(), pages);
    }
}

#[cfg(test)]
mod break_tests {
    use typeset::{font, layout, Block, Document, Frame, Metrics};

    use super::*;

    #[test]
    fn page_break_splits_pages() {
        let (fam, _) = font::for_document(None).unwrap();
        let data = font::load(fam).unwrap();
        let m = Metrics::new(&data).unwrap();
        let mut d = Document::plain("一頁目\n二頁目");
        if let Block::Para(p) = &mut d.blocks[1] {
            p.page_break_before = true;
        }
        let s = layout(&d, &m, &Frame { measure_mm: 170.0, line_height_mm: 6.4, y0_mm: 24.0});
        assert_eq!(s.breaks.len(), 1, "改ページが紙面に伝わっていない");
        let mut buf = Vec::new();
        to_pdf(&s, &data, Paper::default(), &mut buf).unwrap();
        let hay = String::from_utf8_lossy(&buf).to_string();
        let i = hay.find("/Count ").unwrap() + 7;
        let n: usize = hay[i..].chars().take_while(|c| c.is_ascii_digit())
            .collect::<String>().parse().unwrap();
        assert_eq!(n, 2, "2行の文書が改ページで2頁にならず {n} 頁");
    }

    /// **改ページだけの空の段落は、新しい頁の1行目になる**(Word と同じ。
    /// 2026-09-09)。次の見出しは、その空行の1行ぶん下に来る
    #[test]
    fn an_empty_paragraph_with_a_page_break_opens_the_next_page() {
        let (fam, _) = font::for_document(None).unwrap();
        let data = font::load(fam).unwrap();
        let m = Metrics::new(&data).unwrap();
        let mut d = Document::plain("一頁目\n\n二頁目の見出し");
        if let Block::Para(p) = &mut d.blocks[1] {
            p.page_break_before = true;
        }
        let s = layout(&d, &m, &Frame { measure_mm: 170.0, line_height_mm: 6.4, y0_mm: 24.0});
        let pn = paginate_full(&s, Paper::default());
        assert_eq!(pn.pages, vec![1, 2, 2], "空行が新しい頁の頭に来ていない: {:?}", pn.pages);
        // 見出しは空行の1行ぶん下(2頁目の1行目ではない)
        let top1 = s.lines[1].y_mm - pn.offsets[1];
        let top2 = s.lines[2].y_mm - pn.offsets[1];
        assert!(top2 - top1 > 5.0, "見出しが空行と同じ高さ: {top1} {top2}");
    }

    #[test]
    fn leading_page_break_adds_no_page() {
        // 1段落目に改ページが付いていても、空の1頁目を作らない
        let (fam, _) = font::for_document(None).unwrap();
        let data = font::load(fam).unwrap();
        let m = Metrics::new(&data).unwrap();
        let mut d = Document::plain("本文");
        if let Block::Para(p) = &mut d.blocks[0] {
            p.page_break_before = true;
        }
        let s = layout(&d, &m, &Frame { measure_mm: 170.0, line_height_mm: 6.4, y0_mm: 24.0});
        assert!(s.breaks.is_empty(), "先頭で頁を割った");
    }
}

#[cfg(test)]
mod image_tests {
    use typeset::{font, layout, Document, Frame, InlineImage, Metrics};

    use super::*;

    /// 本物の PNG をその場で作る(手打ちのバイト列は CRC を壊しやすい)
    pub(super) fn png() -> Vec<u8> {
        let img = ::image::RgbImage::from_pixel(4, 4, ::image::Rgb([200, 30, 30]));
        let mut buf = std::io::Cursor::new(Vec::new());
        ::image::DynamicImage::ImageRgb8(img)
            .write_to(&mut buf, ::image::ImageFormat::Png)
            .unwrap();
        buf.into_inner()
    }

    /// A floating picture anchored to a paragraph just before a page break
    /// keeps the page of its paragraph, though its sheet y also falls in the
    /// next page's range (the logo of the cover of Word's business report)
    #[test]
    fn a_floating_picture_keeps_its_paragraphs_page() {
        let para = |t: &str| typeset::Paragraph {
            runs: vec![typeset::Run { text: t.into(), size_pt: None, font: None, fmt: Default::default() }],
            ..Default::default()
        };
        let mut d = Document::default();
        d.push_para(para("表紙"));
        let a = r#"<w:drawing><wp:anchor behindDoc="0"><wp:positionH relativeFrom="column"><wp:posOffset>0</wp:posOffset></wp:positionH>
<wp:positionV relativeFrom="paragraph"><wp:posOffset>7804150</wp:posOffset></wp:positionV><wp:extent cx="1573530" cy="683260"/><wp:wrapNone/>
<a:graphic><a:graphicData><pic:pic><pic:blipFill><a:blip r:embed="rId9"/></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="1573530" cy="683260"/></a:xfrm><a:prstGeom prst="rect"/></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:anchor></w:drawing>"#;
        let mut ikari = para("");
        ikari.anchors.push(a.into());
        ikari.images.push(InlineImage { bytes: std::sync::Arc::new(png()), shape: Some(a.into()),
            w_mm: 43.7, h_mm: 19.0, tex: None, src: None, off: usize::MAX, fill: None, parts: Vec::new(), valign: Default::default() });
        d.push_para(ikari);
        let mut next = para("次の頁");
        next.page_break_before = true;
        d.push_para(next);
        let (mut sheet, page, _) = doc_to_sheet(&d, None).expect("not laid out");
        anchored_pictures(&d, &mut sheet, page);
        let f = sheet.float_images.first().expect("the picture is not placed");
        assert_eq!(f.page, Some(0), "the picture is not on its paragraph's page");
    }

    #[test]
    fn image_is_embedded_in_paper() {
        let (fam, _) = font::for_document(None).unwrap();
        let data = font::load(fam).unwrap();
        let m = Metrics::new(&data).unwrap();
        let mut d = Document::plain("写真の前\n写真の後");
        if let typeset::Block::Para(p) = &mut d.blocks[0] {
            p.images.push(InlineImage { shape: None,
                bytes: std::sync::Arc::new(png()),
                w_mm: 40.0,
                h_mm: 30.0,
                tex: None,
                src: None,
                off: 0,
                fill: None,
                parts: Vec::new(), valign: Default::default(),
            });
        }
        let s = layout(&d, &m, &Frame { measure_mm: 170.0, line_height_mm: 6.4, y0_mm: 24.0});
        assert_eq!(s.images.len(), 1, "紙面に画像が無い");
        let mut buf = Vec::new();
        to_pdf(&s, &data, Paper::default(), &mut buf).unwrap();
        let hay = String::from_utf8_lossy(&buf);
        // 画像は XObject として埋まる
        assert!(hay.contains("/XObject"), "PDF に画像が埋まっていない");
    }

    #[test]
    fn broken_image_skipped_and_paper_still_made() {
        // 1枚のために紙全体を失敗させない
        let (fam, _) = font::for_document(None).unwrap();
        let data = font::load(fam).unwrap();
        let m = Metrics::new(&data).unwrap();
        let mut d = Document::plain("本文");
        if let typeset::Block::Para(p) = &mut d.blocks[0] {
            p.images.push(InlineImage { shape: None,
                bytes: std::sync::Arc::new(b"not an image".to_vec()),
                w_mm: 40.0,
                h_mm: 30.0,
                tex: None,
                src: None,
                off: 0,
                fill: None,
                parts: Vec::new(), valign: Default::default(),
            });
        }
        let s = layout(&d, &m, &Frame { measure_mm: 170.0, line_height_mm: 6.4, y0_mm: 24.0});
        let mut buf = Vec::new();
        to_pdf(&s, &data, Paper::default(), &mut buf).unwrap();
        assert_eq!(&buf[..5], b"%PDF-");
    }
}



#[cfg(test)]
mod footnote_area_tests {
    use super::*;
    use typeset::{font, layout, Block, CharFormat, Document, FootnoteRef, Footnote,
                  Frame, Metrics, Paragraph, Run};

    fn build(d: &Document) -> Sheet {
        // **文中の字が組める書体を選びます。** 既定の言語は機械の設定に
        // よるので(2026-08-30 から en が落ち先)、`for_document(None)` だと
        // 言語を設定していない機械で仮名の無い書体が返り、行が0本になります
        let (fam, _) = font::for_text(None, d.chars()).unwrap();
        let data = font::load(fam).unwrap();
        let m = Metrics::new(&data).unwrap();
        layout(d, &m, &Frame { measure_mm: 170.0, line_height_mm: 6.4, y0_mm: 20.0})
    }
    fn mark(id: &str) -> Run {
        Run { text: String::new(), size_pt: None, font: None,
              fmt: CharFormat { footnote: Some(FootnoteRef { id: id.into(), endnote: false }),
                                ..Default::default() } }
    }
    fn text(t: &str) -> Run {
        Run { text: t.into(), size_pt: None, font: None, fmt: CharFormat::default() }
    }
    fn tab(runs: Vec<Run>) -> Block {
        Block::Para(Paragraph { runs, line_spacing: 1.0, ..Default::default() })
    }
    fn note(id: &str, t: &str) -> Footnote {
        Footnote { added: false, edited: false, id: id.into(), endnote: false,
                   paragraphs: vec![Paragraph { runs: vec![text(t)], line_spacing: 1.0,
                                                ..Default::default() }] }
    }

    /// **脚注は本文に使える高さを削る。** 削っていないと、脚注の上に
    /// 本文が重なって刷られる
    #[test]
    fn footnotes_raise_the_text_bottom() {
        let long_text = "いろはにほへとちりぬるを。".repeat(200);
        let none_of = Document {
            blocks: vec![tab(vec![text(&long_text)])],
            ..Default::default()
        };
        let some_of = Document {
            blocks: vec![tab(vec![mark("9"), text(&long_text)])],
            footnotes: vec![note("9", &"脚注の文章。".repeat(20))],
            ..Default::default()
        };
        let (s1, s2) = (build(&none_of), build(&some_of));
        let p1 = paginate_full(&s1, Paper::default());
        let p2 = paginate_full(&s2, Paper::default());
        assert!(!s2.notes.is_empty(), "脚注が組まれていない");
        let first_page = |p: &Pagination| p.pages.iter().filter(|k| **k == 1).count();
        assert!(first_page(&p2) < first_page(&p1),
            "脚注があるのに1頁目の本文の行数が減っていない: {} / {}",
            first_page(&p2), first_page(&p1));
    }

    /// The pages the screen and the PDF are drawn from hold the footnotes and their separator
    #[test]
    fn footnotes_are_on_the_page_leaves() {
        let d = Document {
            blocks: vec![tab(vec![text("body"), mark("9")])],
            footnotes: vec![note("9", "xyz")],
            ..Default::default()
        };
        let mut s = build(&d);
        let font = font::load(font::for_text(None, d.chars()).unwrap().0).unwrap();
        let page = typeset::PageSetup::default();
        let leaves = leaves_of(&d, &mut s, page, &["x"], &font, None, None).unwrap();
        let letters: String = leaves[0].pieces.iter().map(|p| p.text.as_str()).collect();
        assert!(letters.contains("xyz"), "no footnote on the page: {letters:?}");
        let y = leaves[0].pieces.iter().find(|p| p.text == "x").unwrap().y_mm;
        assert!(y > 0.0 && y < page.h_mm / 3.0, "the note is not at the foot: {y}");
        assert!(!leaves[0].rules.is_empty(), "no separator");
    }

    /// **字が紙の中に収まる。** 「脚注が出た」だけを見る試験は、
    /// 紙の外へ出ていても緑になる(DESIGN.md の教訓)
    #[test]
    fn footnote_text_stays_inside_paper() {
        let long_text = "いろはにほへとちりぬるを。".repeat(200);
        let d = Document {
            blocks: vec![tab(vec![mark("9"), text(&long_text)])],
            footnotes: vec![note("9", "脚注の文章。")],
            ..Default::default()
        };
        let s = build(&d);
        let pg = paginate_full(&s, Paper::default());
        let mut seen = 0usize;
        for (k, idx) in pg.notes.iter().enumerate() {
            if idx.is_empty() { continue }
            let pp = pg.papers.get(k).copied().unwrap_or(Paper::default());
            let total: f32 = idx.iter().map(|i| s.notes[*i].h_mm).sum();
            let top = pp.margin_mm + total;
            let mut up = 0.0f32;
            for i in idx {
                let nb = &s.notes[*i];
                for nl in &nb.lines {
                    let y = top - up - nl.y_mm;
                    assert!(y > 0.0 && y < pp.height_mm,
                        "脚注の字が紙の外: y={y} 紙の高さ={}", pp.height_mm);
                    // 下余白より上、かつ本文の底より下に居る
                    assert!(y <= top + 0.01, "脚注が本文の側へ食い込んだ: y={y} top={top}");
                    seen += 1;
                }
                up += nb.h_mm;
            }
        }
        assert!(seen > 0, "脚注の行を1つも見ていない(試験になっていない)");
    }

    /// 脚注は**印のある頁**に出る。印が2頁目なら脚注も2頁目
    #[test]
    fn footnote_appears_on_the_page_with_its_mark() {
        let long_text = "いろはにほへとちりぬるを。".repeat(200);
        let d = Document {
            blocks: vec![
                tab(vec![text(&long_text)]),
                tab(vec![text("後ろの段落"), mark("9")]),
            ],
            footnotes: vec![note("9", "後ろの脚注。")],
            ..Default::default()
        };
        let s = build(&d);
        let pg = paginate_full(&s, Paper::default());
        assert!(pg.offsets.len() >= 2, "頁が足りず試験にならない");
        let placed: Vec<usize> = pg.notes.iter().enumerate()
            .filter(|(_, v)| !v.is_empty()).map(|(k, _)| k).collect();
        assert_eq!(placed.len(), 1, "脚注が複数の頁に出た: {placed:?}");
        // 印のある行の頁と一致するか
        let at_y = s.notes[0].at_y;
        let mark_page = pg.page_at(at_y);
        assert_eq!(placed[0], mark_page, "脚注が印と違う頁に出た");
        assert!(mark_page > 0, "この試験は2頁目に印が来る形を見ている");
    }

    /// 脚注が無ければ今までどおり(頁割りは1ミリも変わらない)
    #[test]
    fn no_footnotes_no_pagination_change() {
        let long_text = "いろはにほへとちりぬるを。".repeat(200);
        let d = Document { blocks: vec![tab(vec![text(&long_text)])], ..Default::default() };
        let s = build(&d);
        assert!(s.notes.is_empty(), "脚注が無いのに組んだ");
        let pg = paginate_full(&s, Paper::default());
        assert!(pg.notes.iter().all(|v| v.is_empty()), "脚注が無いのに頁に付いた");
    }
}


/// 試験のための読み(adoc → 文書)。**本体では使いません**
#[cfg(test)]
pub(crate) fn super_parse(src: &str) -> typeset::Document {
    typeset::adoc::parse(src).expect("読めない")
}

/// **文書から PDF を1手で作る**(2026-08-27 発注者「エンジンで pdf を
/// つくるところまで」)。
///
/// これまで PDF を作れたのは画面(writer)だけでした。組む所と紙にする所は
/// エンジンに在ったのに、**その2つを繋ぐ入り口が無かった**ので、Python から
/// PDF を作るには動いているアプリを呼ぶしかありませんでした。
///
/// テンプレートを渡すと、見た目を合成してから組みます(渡さなければ同梱の
/// 既定)。**画面と同じ字幅で組みます** — 書体の実体を読んで渡すので、
/// 画面と紙がずれません。
///
/// # 例
///
/// ```no_run
/// let doc = typeset::adoc::parse("= 題\n\n本文です。\n").unwrap();
/// let f = std::fs::File::create("out.pdf").unwrap();
/// paper::doc_to_pdf(&doc, None, f).unwrap();
/// ```
pub fn doc_to_pdf<W: Write>(
    doc: &typeset::Document,
    theme: Option<&typeset::theme::Theme>,
    out: W,
) -> Result<(), String> {
    // The same pages as the draw list ([`doc_pages`]): pictures, shapes that
    // stick to a page, other programs' text boxes, headers and footers. The
    // low-level writer embeds only the characters used (2026-08-27)
    let p = doc_pages(doc, theme)?;
    let datas: Vec<&[u8]> = p.fonts.iter().map(|(_, d)| d.as_slice()).collect();
    pdfw::write_pages_fonts(&p.leaves, p.paper.width_mm, p.paper.height_mm, &datas, out)
}

/// A document laid out as the PDF lays it out, kept as pages.
pub struct DocPages {
    /// The pages as the draw list takes them
    pub leaves: Vec<pdfw::Leaf>,
    /// The fonts the pages' text names by number
    pub fonts: Vec<(String, Vec<u8>)>,
    /// The laid-out lines, to ask where text went ([`pdfw::text_spots`])
    pub sheet: typeset::Sheet,
    pub paper: Paper,
}

/// **A document's pages without writing a PDF**: pictures, shapes that stick
/// to a page, other programs' text boxes (kept as their original text, so
/// placed here), headers and footers laid out as on screen (2026-09-08).
/// [`doc_to_pdf`] writes these same pages.
pub fn doc_pages(doc: &typeset::Document, theme: Option<&typeset::theme::Theme>) -> Result<DocPages, String> {
    let (d, laid, fonts) = doc_laid(doc, theme)?;
    let (mut sheet, page) = (laid.sheet, laid.page);
    let names: Vec<&str> = fonts.iter().map(|(n, _)| n.as_str()).collect();
    let leaves = leaves_of(&d, &mut sheet, page, &names, &laid.font, None, None)?;
    Ok(DocPages { leaves, fonts, sheet, paper: Paper::from_page(&page) })
}

/// **What a document's pages are made from**, after layout and before the
/// pages are cut: the composed document, the laid-out sheet as the paper
/// side counts it (not stacked for the screen), the page, the body face (its
/// family name and bytes) and the run faces the layout resolved.
///
/// The document screen keeps one of these from its last layout and makes its
/// pages from it with [`page_leaves`], so the screen shows the same pages the
/// PDF prints (docs/design/display-as-picture.ja.adoc). The faces are shared or moved,
/// not copied: a layout runs on every keystroke
#[derive(Clone, Default)]
pub struct PageSource {
    pub doc: typeset::Document,
    pub sheet: typeset::Sheet,
    pub page: typeset::PageSetup,
    pub family: String,
    pub font: std::sync::Arc<Vec<u8>>,
    pub run_fonts: Vec<(String, Vec<u8>)>,
    /// The page colour (0 to 1 RGB). When set, it wins over the document's
    /// own `page_color`; when `None`, the pages take the document's (the
    /// writer lays out a copy without it and sets this from the dress)
    pub bg: Option<(f32, f32, f32)>,
    /// The pagination of `sheet`, with the paper it was made at, when the caller has it already
    /// (the pages take it instead of paginating once more). It must be the one of this `sheet`
    pub pagination: Option<(Paper, std::sync::Arc<Pagination>)>,
}

impl PageSource {
    /// The faces by name, the body face first: the numbers a page's text
    /// pieces carry index this list
    pub fn font_names(&self) -> Vec<&str> {
        std::iter::once(self.family.as_str()).chain(self.run_fonts.iter().map(|(n, _)| n.as_str())).collect()
    }

    /// The number in [`Self::font_names`] of the face the paper draws the text of a shape in
    pub fn shape_face(&self, font: Option<&str>, bold: bool, italic: bool, text: &str) -> usize {
        let name = font.map(str::to_string).or_else(|| shape_default_face(&self.doc, text));
        let Some(n) = name else { return 0 };
        let balance = self.doc.balance_sbcs;
        let resolved = face_pick(&n, bold, italic, balance).map(|(_, r, _)| r).unwrap_or(n);
        self.font_names().iter().position(|x| *x == resolved).unwrap_or(0)
    }

    /// The faces' bytes in the same order, to draw the pages
    pub fn font_bytes(&self) -> Vec<&[u8]> {
        std::iter::once(self.font.as_slice()).chain(self.run_fonts.iter().map(|(_, b)| b.as_slice())).collect()
    }
}

#[cfg(feature = "raster")]
impl PageSource {
    /// The faces made ready to draw this layout's pages
    /// ([`raster::egaku_faces`]), once per layout rather than once per page: the
    /// body face is shared, the run faces are copied once
    pub fn faces(&self) -> raster::Faces {
        let mut v = vec![self.font.clone()];
        v.extend(self.run_fonts.iter().map(|(_, b)| std::sync::Arc::new(b.clone())));
        raster::Faces::shared(v)
    }
}

/// The pages of a [`PageSource`], made the way [`doc_pages`] makes them
pub fn page_leaves(src: &PageSource) -> Result<Vec<pdfw::Leaf>, String> {
    page_leaves_only(src, None)
}

/// [`page_leaves`] that fills only the pages in `only` (0 based); the others are empty leaves
/// of their size. `None` fills all of them
pub fn page_leaves_only(src: &PageSource, only: Option<&std::collections::BTreeSet<usize>>) -> Result<Vec<pdfw::Leaf>, String> {
    let mut sheet = src.sheet.clone();
    let mut leaves = leaves_of(&src.doc, &mut sheet, src.page, &src.font_names(), &src.font, only, src.pagination.as_ref())?;
    if src.bg.is_some() {
        for leaf in &mut leaves {
            leaf.bg = src.bg;
        }
    }
    Ok(leaves)
}

/// The steps after layout that turn a laid-out document into pages: floating
/// pictures placed by their anchors, the document's and other programs'
/// drawings, headers and footers, then the pages themselves. The one routine
/// behind the PDF, the PNG and the screen's page pictures
fn leaves_of(
    d: &typeset::Document,
    sheet: &mut typeset::Sheet,
    page: typeset::PageSetup,
    names: &[&str],
    font: &[u8],
    only: Option<&std::collections::BTreeSet<usize>>,
    given: Option<&(Paper, std::sync::Arc<Pagination>)>,
) -> Result<Vec<pdfw::Leaf>, String> {
    let mut lap = timing::Lap::new("leaves_of");
    // The pagination is made once: the steps below do not move a line
    let made;
    let pn: &Pagination = match given {
        Some((at, g)) if *at == Paper::from_page(&page) => g,
        _ => {
            made = paginate_full(sheet, Paper::from_page(&page));
            &made
        }
    };
    lap.mark("paginate");
    // The page number and the page count fields of the body
    put_page_numbers(d, sheet, pn, page.page_fmt);
    anchored_pictures_pg(d, sheet, page, pn);
    let mut shapes = d.shapes.clone();
    shapes.extend(foreign_shapes_pg(d, sheet, page, pn));
    // The page colour comes with the composed document (`w:background`,
    // ECMA-376 17.2.1, or the template's page colour), so the PDF, the PNG
    // and the pages of the code screen are painted as the writer's PDF is
    let bg = d.page_color.as_deref().and_then(grid::hex_rgb);
    // **What the header and footer tables draw besides their lines**: the
    // shapes go with the page's shapes, the fills, rules and pictures onto
    // the page once it is made
    lap.mark("shapes");
    let hf_sheets = doc_hf_sheets_pn(d, font, sheet, page, pn)?;
    lap.mark("doc_hf_sheets");
    let n_pages = pn.offsets.len().max(1);
    let mut hf_draw: Vec<(usize, typeset::Sheet, typeset::PageSetup)> = Vec::new();
    let mut bangou: Vec<(String, usize)> = Vec::new();
    for k in 0..n_pages {
        if only.is_some_and(|o| !o.contains(&k)) {
            bangou.push((String::new(), 0));
            continue;
        }
        let (head, foot, pg, printed, total) = hf_sheets(k + 1);
        // The page number of a section is printed in its own format
        // (`w:pgNumType w:fmt`, ECMA-376 17.6.12)
        bangou.push((pg.page_fmt.label(printed), total));
        for s in [head, foot].into_iter().flatten() {
            for shape in &s.inline_shapes {
                shapes.extend(inline_shape_parts(d, shape, &pg, k, 0.0));
            }
            hf_draw.push((k, s, pg));
        }
    }
    // **The text boxes of a file are laid out as the body is**, at the inner width of the box,
    // and their lines, rules and fills go onto the page of the box
    let mut box_draw: Vec<(usize, typeset::Sheet, Vec<typeset::Line>, typeset::PageSetup, i32)> = Vec::new();
    {
        let any = shapes.iter().any(|s| s.boxed.is_some());
        if any {
            let run_fonts = hf_measure_fonts(d);
            let base_pt = d.style_pt(None).unwrap_or(d.base_pt());
            let m = typeset::Metrics::with_fonts(font, &run_fonts)?;
            let mut k = 0;
            // (the drawings in a box come after the others, and can be boxes themselves)
            while k < shapes.len() {
                let mut in_box: Vec<typeset::DocShape> = Vec::new();
                let sh = &mut shapes[k];
                k += 1;
                let Some(blocks) = sh.boxed.clone() else { continue };
                // The text is drawn from the blocks, not from the plain text of the shape
                sh.look.text = None;
                sh.look.paras = None;
                if only.is_some_and(|o| !o.contains(&sh.page)) {
                    continue;
                }
                let (num, tot) = bangou.get(sh.page).cloned().unwrap_or_default();
                let left = pn.papers.get(sh.page).map_or(page.left_mm, |p| p.margin_mm);
                let hp = pn.papers.get(sh.page).map_or(page.h_mm, |p| p.height_mm);
                let (s, lines) = text_box_parts(d, &m, base_pt, sh, &blocks, &num, tot, left);
                let pg = typeset::PageSetup { left_mm: left, h_mm: hp, ..page };
                // Over the box's own fill (the same `z` draws later what was added later)
                // The drawings in the lines of the box stand on it
                for shape in &s.inline_shapes {
                    in_box.extend(inline_shape_parts(d, shape, &pg, sh.page, 0.0).into_iter().map(|s| typeset::DocShape { z: s.z + sh.z + 1, ..s }));
                }
                in_box.extend(floats_in_box(d, &s, &blocks, sh, &pg));
                box_draw.push((sh.page, s, lines, pg, sh.z + 1));
                shapes.append(&mut in_box);
            }
        }
    }
    // A page number field in a shape's text prints the number of the page
    // the shape is on
    for sh in &mut shapes {
        if let (Some(t), Some((n, total))) = (sh.look.text.as_mut(), bangou.get(sh.page)) {
            if t.contains(typeset::PAGE_MARK) || t.contains(typeset::PAGES_MARK) {
                *t = t.replace(typeset::PAGE_MARK, n).replace(typeset::PAGES_MARK, &total.to_string());
            }
        }
    }
    // The names the layout left in headers, footers and shapes are the
    // ones the document wrote, or the style chain's; the list of faces
    // holds the names they resolve to ([`face_pick`])
    let balance = d.balance_sbcs;
    let cache = std::cell::RefCell::new(std::collections::BTreeMap::<(String, bool, bool), String>::new());
    let named = |n: &str, bold: bool, italic: bool| -> String {
        cache
            .borrow_mut()
            .entry((n.to_string(), bold, italic))
            .or_insert_with(|| face_pick(n, bold, italic, balance).map(|(_, r, _)| r).unwrap_or_else(|| n.to_string()))
            .clone()
    };
    for sh in &mut shapes {
        if let (Some(text), Some(paras)) = (sh.look.text.clone(), sh.look.paras.as_mut()) {
            // each run is drawn in the face of its own name and weight
            let dflt = shape_default_face(d, &text);
            let tf = sh.look.text_fmt.clone();
            for r in paras.iter_mut().flat_map(|p| p.runs.iter_mut()) {
                let l = book::RunLook::of(&tf, r);
                if let Some(n) = l.font.or_else(|| dflt.clone()) {
                    r.font = Some(named(&n, l.bold, l.italic));
                }
            }
        }
        if let Some(text) = sh.look.text.as_deref() {
            let dflt = shape_default_face(d, text);
            let tf = &mut sh.look.text_fmt;
            if let Some(n) = tf.font.take().or(dflt) {
                tf.font = Some(named(&n, tf.bold, false));
            }
        }
    }
    let dress = PageDress {
        bg,
        watermark: d.watermark.clone(),
        shapes,
        fonts: names.iter().map(|n| n.to_string()).collect(),
        only: only.cloned(),
        ..Default::default()
    };
    lap.mark("dress");
    let hf = doc_hf_lines_pn(d, font, sheet, page, pn)?;
    lap.mark("doc_hf_lines");
    let hf = |k: usize| {
        let mut lines = hf(k);
        for l in &mut lines {
            for c in &mut l.cells {
                if let Some(n) = c.font.take() {
                    c.font = Some(named(&n, c.fmt.bold, c.fmt.italic));
                }
            }
        }
        lines
    };
    let paper = Paper::from_page(&page);
    // The same numbering as font_index_of: the face's place in the list
    let font_of = |name: Option<&str>| -> u8 {
        name.and_then(|n| names.iter().position(|x| *x == n)).map(|i| i.min(255) as u8).unwrap_or(0)
    };
    let wm = watermark::vml_of(d);
    let (mut leaves, _lost) = pdfw::sheet_leaves_wm_pn(sheet, paper, &dress, hf, &font_of, wm.as_ref(), Some(page), Some(pn));
    lap.mark("sheet_leaves");
    for (k, s, pg) in hf_draw {
        if let Some(leaf) = leaves.get_mut(k) {
            pdfw::hf_onto(leaf, &s, &pg);
        }
    }
    for (k, s, mut lines, pg, z) in box_draw {
        let Some(leaf) = leaves.get_mut(k) else { continue };
        for c in lines.iter_mut().flat_map(|l| l.cells.iter_mut()) {
            if let Some(n) = c.font.take() {
                c.font = Some(named(&n, c.fmt.bold, c.fmt.italic));
            }
        }
        pdfw::hf_onto_z(leaf, &s, &pg, z);
        pdfw::lines_onto(leaf, &lines, pg.left_mm, pg.h_mm, &font_of, z);
    }
    footnotes_onto(&mut leaves, sheet, pn, paper, only, &font_of, &named);
    Ok(leaves)
}

/// Puts the footnotes of each page above its bottom margin, under a separator a third of the
/// text width long. The pagination has already kept that space free of body lines
fn footnotes_onto(
    leaves: &mut [pdfw::Leaf],
    sheet: &typeset::Sheet,
    pn: &Pagination,
    paper: Paper,
    only: Option<&std::collections::BTreeSet<usize>>,
    font_of: &dyn Fn(Option<&str>) -> u8,
    named: &dyn Fn(&str, bool, bool) -> String,
) {
    for (k, leaf) in leaves.iter_mut().enumerate() {
        let Some(idx) = pn.notes.get(k).filter(|v| !v.is_empty()) else { continue };
        if only.is_some_and(|o| !o.contains(&k)) {
            continue;
        }
        let pp = pn.papers.get(k).copied().unwrap_or(paper);
        let places = sheet.note_places(idx);
        for (x, up, w) in &places.seps {
            let (x, y) = (pp.margin_mm + x, pp.bottom_mm + up);
            leaf.rules.push(pdfw::Rule {
                x1_mm: x,
                y1_mm: y,
                x2_mm: x + w / 3.0,
                y2_mm: y,
                w_mm: 0.2,
                rgb: (0.0, 0.0, 0.0),
                ..Default::default()
            });
        }
        for (i, up) in &places.notes {
            let note = &sheet.notes[*i];
            let mut lines = note.lines.clone();
            for line in &mut lines {
                line.y_mm += pp.height_mm - pp.bottom_mm - up;
                for c in &mut line.cells {
                    if let Some(n) = c.font.take() {
                        c.font = Some(named(&n, c.fmt.bold, c.fmt.italic));
                    }
                }
            }
            pdfw::lines_onto(leaf, &lines, pp.margin_mm + note.x_mm, pp.height_mm, font_of, 0);
        }
    }
}

/// **頁ごとのヘッダーとフッターの行を組む閉包。** `k` は 1 始まりの頁。
/// 総頁は紙と同じ折り方([`paginate_full`])で数えます。画面の
/// `refresh_hf` と同じ関数([`typeset::layout_hf`])を同じ物差しで呼ぶので、
/// 頭と足の位置は画面と紙で同じになります(2026-09-08)。
/// **Fill in the page a cross reference points at** (`PAGEREF`, ECMA-376
/// 17.16.5.45).
///
/// Word works the field out again every time it prints, which is why the
/// number stored in the file can differ from the one on Word's page: the
/// contents of the business plan e22e6b47 holds 1 where Word prints 2
/// (2026-09-22). The run keeps the bookmark it points at, so the page it
/// landed on is looked up and written into the run's text.
///
/// Returns true when a number changed, so the caller lays the document out
/// again with the new text.
fn fill_page_refs(
    d: &mut typeset::Document,
    sheet: &typeset::Sheet,
    pn: &Pagination,
    printed: &[String],
) -> bool {
    let labels = bookmark_page_labels(d, sheet, pn, printed);
    let mut kawatta = false;
    for b in d.blocks.iter_mut() {
        let typeset::Block::Para(p) = b else { continue };
        for r in p.runs.iter_mut() {
            let Some(f) = r.fmt.field.as_ref().filter(|f| f.page) else { continue };
            let Some(moji) = labels.get(&f.name) else { continue };
            if r.text != *moji {
                r.text = moji.clone();
                kawatta = true;
            }
        }
    }
    kawatta
}

/// **The number printed on the page of each bookmark** (the text a `PAGEREF`
/// shows), by the bookmark's name. `printed` holds the number of every page in
/// its format ([`page_numbers`]).
fn bookmark_page_labels(
    d: &typeset::Document,
    sheet: &typeset::Sheet,
    pn: &Pagination,
    printed: &[String],
) -> std::collections::BTreeMap<String, String> {
    // The place of each bookmark: the byte where its start mark stands, counted
    // as `Line::byte0` counts (the paragraphs joined by a newline)
    let mut shiori: std::collections::BTreeMap<String, usize> = Default::default();
    let mut at = 0usize;
    for b in &d.blocks {
        let typeset::Block::Para(p) = b else { continue };
        let len = p.text_len();
        // A mark that stands between two paragraphs (the `_Toc` anchor of a heading
        // is written so) is at the head of the paragraph it is before, or at the end
        // of the one it is after: the offset of the mark says so
        for m in p.bookmarks.iter().filter(|m| m.start && m.is_bookmark()) {
            shiori.entry(m.name.clone()).or_insert(at + m.off.min(len));
        }
        at += len + 1;
    }
    // The page of the line that holds a byte (from 1)
    let mut kami: Vec<(usize, usize, usize)> = Vec::new();
    for (i, l) in sheet.lines.iter().enumerate() {
        if l.para0 == usize::MAX || !l.from_body {
            continue;
        }
        let k = pn.pages.get(i).copied().unwrap_or(1);
        kami.push((l.byte0, l.byte_end(), k));
    }
    let page_of = |pos: usize| -> Option<usize> {
        // The first line that holds the byte; the paragraph end belongs to its last line
        kami.iter()
            .find(|(b0, b1, _)| *b0 <= pos && pos <= *b1)
            .or_else(|| kami.iter().rev().find(|(b0, _, _)| *b0 <= pos))
            .map(|(_, _, k)| *k)
    };
    shiori
        .into_iter()
        .filter_map(|(name, byte0)| {
            let k = page_of(byte0)?;
            Some((name, printed.get(k.saturating_sub(1)).cloned().unwrap_or_else(|| k.to_string())))
        })
        .collect()
}

/// **The page number and the number of pages in the body** (a `PAGE` or `NUMPAGES` field, ECMA-376
/// 17.16.5.43 and 17.16.5.39), put into the lines of the sheet: each mark is replaced by the
/// characters of the number that its page prints (in the format of the page's section). The
/// characters after the mark on the line move aside by the difference in width.
///
/// Returns the lines as they were, to be put back with [`restore_page_numbers`] before the
/// numbers are worked out again (the pages may have changed)
pub fn put_page_numbers(
    doc: &typeset::Document,
    sheet: &mut typeset::Sheet,
    pn: &Pagination,
    default_fmt: typeset::NoteNumFmt,
) -> Vec<(usize, typeset::Cells)> {
    let is_mark = |c: &typeset::Cell| c.ch == typeset::PAGE_MARK || c.ch == typeset::PAGES_MARK;
    if !sheet.lines.iter().any(|l| l.cells.iter().any(is_mark)) {
        return Vec::new();
    }
    let total = pn.offsets.len().max(1);
    let printed = page_numbers(doc, &sheet.num_sects, &pn.starts, total, default_fmt);
    let mut saved = Vec::new();
    for (i, line) in sheet.lines.iter_mut().enumerate() {
        if !line.cells.iter().any(is_mark) {
            continue;
        }
        let k = pn.pages.get(i).copied().unwrap_or(1).saturating_sub(1);
        let (num, fmt) = printed.get(k).copied().unwrap_or((k + 1, default_fmt));
        saved.push((i, line.cells.clone()));
        let mut out: Vec<typeset::Cell> = Vec::new();
        let mut shift = 0.0f32;
        for c in line.cells.clone().into_vec() {
            if !is_mark(&c) {
                let mut c = c;
                c.x_mm += shift;
                out.push(c);
                continue;
            }
            let text = if c.ch == typeset::PAGE_MARK { fmt.label(num) } else { total.to_string() };
            let digit_mm = c.size_pt * 0.5 * 25.4 / 72.0;
            let mut x = c.x_mm + shift;
            for d in text.chars() {
                out.push(typeset::Cell { ch: d, x_mm: x, w_mm: digit_mm, ..c.clone() });
                x += digit_mm;
            }
            shift += text.chars().count() as f32 * digit_mm - c.w_mm;
        }
        line.cells = out.into();
    }
    saved
}

/// Put the lines back as [`put_page_numbers`] found them
pub fn restore_page_numbers(sheet: &mut typeset::Sheet, saved: Vec<(usize, typeset::Cells)>) {
    for (i, cells) in saved {
        if let Some(l) = sheet.lines.get_mut(i) {
            l.cells = cells;
        }
    }
}

/// **The number each sheet prints, and its format** (`w:pgNumType`,
/// ECMA-376 17.6.12).
///
/// A section that names a start (`w:start`) gives that number to the first
/// page that starts in it, and one that does not carries on from the page
/// before ("numbering continues from the highest page number in the previous
/// section"). A section that goes on in the same page as the one before it
/// (`w:type="continuous"`) is the same: "the page number that appears on the
/// first page of the section" is that of the page it starts in. Word's
/// contents template b1c069f4 has a continuous section that restarts at 1
/// and starts just below the top of the first chapter's page; Word prints 1
/// on that page (checked against its PDF, 2026-10-21).
///
/// The business plan e22e6b47 starts its contents section at 0, and Word
/// prints 1 on the third sheet where the count says 3 (2026-09-22).
///
/// `starts` is the height where each page starts; `num_sects`
/// ([`typeset::Sheet::num_sects`]) is empty for a document of one section,
/// whose first page takes `w:start` of the body's section.
pub fn page_numbers(
    doc: &typeset::Document,
    num_sects: &[typeset::NumSect],
    starts: &[f32],
    total: usize,
    default_fmt: typeset::NoteNumFmt,
) -> Vec<(usize, typeset::NoteNumFmt)> {
    // The page each section starts in. One that begins a page of its own is in
    // the first page whose first line is at or after the break (`starts` is the
    // place of each page's first line, a little below the break); one that goes
    // on in the page is in the page that holds its place
    let tops: Vec<f32> = starts.iter().map(|st| st.max(0.0)).collect();
    let sect_page: Vec<Option<usize>> = num_sects
        .iter()
        .map(|s| {
            if s.new_page {
                tops.iter().position(|st| *st >= s.at - 0.01)
            } else {
                tops.iter().rposition(|st| *st <= s.at + 0.01)
            }
        })
        .collect();
    // The section of a page is the last one that has started by it
    let sect_at = |idx: usize| -> Option<usize> {
        sect_page.iter().rposition(|p| p.is_some_and(|p| p <= idx))
    };
    let mut out = Vec::with_capacity(total);
    let mut n: i32 = 1;
    for idx in 0..total {
        let si = sect_at(idx);
        let atama = idx == 0 || sect_at(idx - 1) != si;
        let start = match si {
            Some(i) => num_sects[i].start,
            None => doc.page_start,
        };
        n = match (atama, start) {
            (true, Some(v)) => v,
            (true, None) if idx == 0 => 1,
            _ => n + 1,
        };
        let fmt = si.map(|i| num_sects[i].fmt).unwrap_or(default_fmt);
        out.push((n.max(0) as usize, fmt));
    }
    out
}

pub fn doc_hf_pairs<'a>(
    doc: &'a typeset::Document,
    font: &'a [u8],
    sheet: &typeset::Sheet,
    page: typeset::PageSetup,
) -> Result<impl Fn(usize) -> (Vec<typeset::Line>, Vec<typeset::Line>) + 'a, String> {
    let pn = paginate_full(sheet, Paper::from_page(&page));
    doc_hf_pairs_pn(doc, font, sheet, page, &pn)
}

/// [`doc_hf_pairs`] with the pagination of `sheet` at `Paper::from_page(&page)` already made
pub fn doc_hf_pairs_pn<'a>(
    doc: &'a typeset::Document,
    font: &'a [u8],
    sheet: &typeset::Sheet,
    page: typeset::PageSetup,
    pn: &Pagination,
) -> Result<impl Fn(usize) -> (Vec<typeset::Line>, Vec<typeset::Line>) + 'a, String> {
    doc_hf_with(doc, font, sheet, page, pn, move |head, foot, pg, k, total, m, base_pt| {
        (
            typeset::layout_hf_with(head, m, pg, typeset::LINE_MM, k, total, false, base_pt, Some(doc)),
            typeset::layout_hf_with(foot, m, pg, typeset::LINE_MM, k, total, true, base_pt, Some(doc)),
        )
    })
}

/// The header and the footer of page `k` (from 1) as [`doc_hf_pairs_pn`] gives them, with the cell
/// each line stands in and the boxes of the cells
#[allow(clippy::type_complexity)]
pub fn doc_hf_cells_pn<'a>(
    doc: &'a typeset::Document,
    font: &'a [u8],
    sheet: &typeset::Sheet,
    page: typeset::PageSetup,
    pn: &Pagination,
) -> Result<impl Fn(usize) -> [(Vec<typeset::Line>, Vec<typeset::CellBox>); 2] + 'a, String> {
    doc_hf_with(doc, font, sheet, page, pn, move |head, foot, pg, k, total, m, base_pt| {
        [(head, false), (foot, true)].map(|(h, footer)| typeset::hf_lines_and_cells(h, m, pg, k, total, footer, base_pt, Some(doc)))
    })
}

/// The header and the footer of page `k` (from 1) laid out with all they
/// draw ([`typeset::layout_hf_sheet`]), with the page's setup, its printed
/// number and the page count; `None` for a part without blocks, whose
/// lines are all it draws
#[allow(clippy::type_complexity)]
pub fn doc_hf_sheets<'a>(
    doc: &'a typeset::Document,
    font: &'a [u8],
    sheet: &typeset::Sheet,
    page: typeset::PageSetup,
) -> Result<impl Fn(usize) -> (Option<typeset::Sheet>, Option<typeset::Sheet>, typeset::PageSetup, usize, usize) + 'a, String> {
    let pn = paginate_full(sheet, Paper::from_page(&page));
    doc_hf_sheets_pn(doc, font, sheet, page, &pn)
}

/// [`doc_hf_sheets`] with the pagination of `sheet` at `Paper::from_page(&page)` already made
#[allow(clippy::type_complexity)]
pub fn doc_hf_sheets_pn<'a>(
    doc: &'a typeset::Document,
    font: &'a [u8],
    sheet: &typeset::Sheet,
    page: typeset::PageSetup,
    pn: &Pagination,
) -> Result<impl Fn(usize) -> (Option<typeset::Sheet>, Option<typeset::Sheet>, typeset::PageSetup, usize, usize) + 'a, String> {
    doc_hf_with(doc, font, sheet, page, pn, move |head, foot, pg, k, total, m, base_pt| {
        (
            typeset::layout_hf_sheet(head, m, pg, k, total, false, base_pt, Some(doc)),
            typeset::layout_hf_sheet(foot, m, pg, k, total, true, base_pt, Some(doc)),
            *pg,
            k,
            total,
        )
    })
}

/// **The faces a header or a footer is measured with**, besides the document's.
///
/// A header run carries the name the document gave it ("Cambria") and is
/// drawn afterwards in the face that name resolves to ("Caladea"). The layout
/// looks a name up in this list, and a name it does not hold is measured in
/// the document's own face, so the text was measured in the fixed-width
/// Japanese face and drawn letter-spaced. Each face is listed under the name
/// the run carries; the plain face goes first because the layout does not
/// tell bold from plain when it looks a name up.
fn hf_measure_fonts(doc: &typeset::Document) -> std::rc::Rc<Vec<(String, Vec<u8>)>> {
    // The faces are read from disk and copied: the same list of names gives the same faces,
    // so the last answers are kept (a key in a long document asks for them several times)
    type Key = (Vec<(String, bool, bool)>, bool);
    thread_local! {
        static KEPT: std::cell::RefCell<Vec<(Key, std::rc::Rc<Vec<(String, Vec<u8>)>>)>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    let mut wanted = typeset::hf_faces(doc);
    wanted.extend(text_box_faces(doc));
    wanted.sort_by_key(|(_, b, i)| *b || *i);
    let key: Key = (wanted.clone(), doc.balance_sbcs);
    if let Some(hit) = KEPT.with(|k| k.borrow().iter().find(|(kk, _)| *kk == key).map(|(_, v)| v.clone())) {
        return hit;
    }
    let made = std::rc::Rc::new(hf_measure_fonts_made(wanted, doc.balance_sbcs));
    KEPT.with(|k| {
        let mut k = k.borrow_mut();
        if k.len() >= 4 {
            k.remove(0);
        }
        k.push((key, made.clone()));
    });
    made
}

fn hf_measure_fonts_made(wanted: Vec<(String, bool, bool)>, balance_sbcs: bool) -> Vec<(String, Vec<u8>)> {
    let mut out: Vec<(String, Vec<u8>)> = Vec::new();
    for (name, bold, italic) in wanted {
        if out.iter().any(|(n, _)| *n == name) {
            continue;
        }
        let Some((hon, resolved, _)) = face_pick(&name, bold, italic, balance_sbcs) else { continue };
        // A face measured at a fixed half-width pitch keeps the document's own face
        // for measuring, as before
        if typeset::font::split_hankaku(&resolved).1.is_some() {
            continue;
        }
        if let Ok(bytes) = typeset::font::load(hon) {
            out.push((name, bytes));
        }
    }
    out
}

/// Pick the header and footer of each page (its section's, the first-page
/// ones under `w:titlePg`) and hand them to `f` with the page's setup, its
/// printed number, the page count, the metrics and the base size
#[allow(clippy::type_complexity)]
fn doc_hf_with<'a, T>(
    doc: &'a typeset::Document,
    font: &'a [u8],
    sheet: &typeset::Sheet,
    page: typeset::PageSetup,
    pn: &Pagination,
    f: impl Fn(&typeset::HeadFoot, &typeset::HeadFoot, &typeset::PageSetup, usize, usize, &typeset::Metrics, f32) -> T + 'a,
) -> Result<impl Fn(usize) -> T + 'a, String> {
    typeset::Metrics::new(font)?;
    let run_fonts = hf_measure_fonts(doc);
    let total = pn.offsets.len().max(1);
    let base_pt = doc.style_pt(None).unwrap_or(doc.base_pt());
    // **その頁の節のヘッダー・フッター**(2026-09-09)。頁の頭の高さ(`starts`)が
    // どの節に入るかで引く。節の先頭の頁で `w:titlePg` なら「先頭頁だけ」の物
    // (無ければ空)。節が1つなら文書の物
    let starts = pn.starts.clone();
    let sect_pages = sheet.sect_pages.clone();
    let sect_hfs = sheet.sect_hfs.clone();
    let sect_ys: Vec<f32> = sect_pages.iter().map(|(at, _)| *at).collect();
    let sect_of = move |k: usize| -> Option<usize> {
        let y = starts.get(k).copied().unwrap_or(f32::NEG_INFINITY);
        let mut hit = None;
        for (i, at) in sect_ys.iter().enumerate() {
            if *at <= y.max(0.0) {
                hit = Some(i);
            }
        }
        hit
    };
    // `k` is the printed page number, 1-based, as `sheet_to_pdf_fonts` calls
    // it (`page_decor(k + 1)`); the section lookups below index pages from
    // 0. Until 2026-09-19 they took `k` as 0-based, so the first page was
    // never the "first page" of `w:titlePg` and got the default footer,
    // and every section boundary was seen one page late
    let printed = page_numbers(doc, &sheet.num_sects, &pn.starts, total, page.page_fmt);
    Ok(move |k: usize| {
        let idx = k.saturating_sub(1);
        let si = sect_of(idx);
        let (k, page_fmt) = printed.get(idx).copied().unwrap_or((k, page.page_fmt));
        let atama = idx == 0 || sect_of(idx.saturating_sub(1)) != si;
        let mut pg = si.and_then(|i| sect_pages.get(i)).map(|(_, p)| *p).unwrap_or(page);
        // The number is printed in the format of the section the page starts in,
        // which may be a continuous section that has no paper of its own
        pg.page_fmt = page_fmt;
        let sect = si.and_then(|i| sect_hfs.get(i)).and_then(|h| h.as_ref());
        let (title_pg, even_odd) = match sect {
            Some(h) => (h.title_pg, h.even_odd),
            None => (doc.title_pg, doc.even_odd),
        };
        let part = hf_part_of(title_pg, even_odd, atama, k);
        // (The footer stands in the room its own page leaves it, not in that of the other pages)
        pg.bottom_mm = match part {
            HfPart::First => pg.first_bottom_mm,
            HfPart::Even => pg.even_bottom_mm,
            HfPart::Default => None,
        }
        .unwrap_or(pg.bottom_mm);
        let (head, foot) = hf_of_part(doc, sect, part);
        // (Parsing a face reads its table directory only, so this is made for
        // each page rather than held beside the faces it borrows)
        let m = typeset::Metrics::with_fonts(font, &run_fonts).expect("the main face was parsed above");
        f(head, foot, &pg, k, total, &m, base_pt)
    })
}

pub use typeset::HfPart;

/// The part a page shows. `atama` is whether the page is the first of its section and `printed`
/// its printed number (counted from the number the section starts at, ECMA-376 17.15.1.35). The
/// first page keeps its own part, and counts in the odd and even sequence all the same
pub fn hf_part_of(title_pg: bool, even_odd: bool, atama: bool, printed: usize) -> HfPart {
    if atama && title_pg {
        HfPart::First
    } else if even_odd && printed.is_multiple_of(2) {
        HfPart::Even
    } else {
        HfPart::Default
    }
}

/// The header and the footer for `part` of a section (`None`: the last section, held by the
/// document). A missing first-page or even-page part is empty
/// (ECMA-376 17.10.5: a blank part is made when nothing is inherited)
pub fn hf_of_part<'a>(
    doc: &'a typeset::Document,
    sect: Option<&'a typeset::SectionHf>,
    part: HfPart,
) -> (&'a typeset::HeadFoot, &'a typeset::HeadFoot) {
    static KARA: std::sync::OnceLock<typeset::HeadFoot> = std::sync::OnceLock::new();
    let kara = KARA.get_or_init(typeset::HeadFoot::default);
    let (h, f, fh, ff, eh, ef) = match sect {
        Some(s) => (&s.header, &s.footer, &s.first_header, &s.first_footer, &s.even_header, &s.even_footer),
        None => (&doc.header, &doc.footer, &doc.first_header, &doc.first_footer, &doc.even_header, &doc.even_footer),
    };
    match part {
        HfPart::First => (fh.as_ref().unwrap_or(kara), ff.as_ref().unwrap_or(kara)),
        HfPart::Even => (eh.as_ref().unwrap_or(kara), ef.as_ref().unwrap_or(kara)),
        HfPart::Default => (h, f),
    }
}

/// **What the header and the footer of a page are**, for the label shown while they are
/// edited. Euro-Office (`CGraphics.DrawHeaderEdit`) names the number of the section when the
/// document has more than one, and "First Page" when the page is the first of a section that
/// gives its first page a header of its own (`w:titlePg`)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HfKind {
    /// The number of the page's section, counted from 1; `None` when the document has one section
    pub section: Option<usize>,
    /// The first page of a section that has a first-page header and footer
    pub first: bool,
    /// `Some(true)` on an even page and `Some(false)` on an odd page when the page's section
    /// keeps different odd and even headers; `None` otherwise
    pub even: Option<bool>,
    /// Which part the page shows
    pub part: HfPart,
    /// The key in [`typeset::Document::sect_hf`] of the page's section, when it has a part of its
    /// own (`None`: the part the document itself holds)
    pub key: Option<usize>,
    /// The number the page prints (counted from the number its section starts at). The pages
    /// are odd or even by this number, for the header that is shown and for the drawings in it
    pub printed: usize,
}

impl HfKind {
    /// Whether the page shows `part` of the section whose key in [`typeset::Document::sect_hf`]
    /// is `key` (`None`: the part the document itself holds). The single rule that tells which
    /// part a page shows is [`hf_part_of`]; this asks its answer
    pub fn shows(&self, key: Option<usize>, part: HfPart) -> bool {
        self.key == key && self.part == part
    }

    /// Whether the page is a right-hand (odd) page: Word and LibreOffice mirror the positions
    /// of a drawing by the printed number
    pub fn left_hand(&self) -> bool {
        self.printed.is_multiple_of(2)
    }
}

/// The [`HfKind`] of every page. `starts` is the top of each page in the roll, as
/// [`paginate_full`] gives it
pub fn page_hf_kinds(doc: &typeset::Document, sheet: &typeset::Sheet, starts: &[f32], page_fmt: typeset::NoteNumFmt) -> Vec<HfKind> {
    let sect_ys: Vec<f32> = sheet.sect_pages.iter().map(|(at, _)| *at).collect();
    let sect_of = |k: usize| -> Option<usize> {
        let y = starts.get(k).copied().unwrap_or(f32::NEG_INFINITY);
        let mut hit = None;
        for (i, at) in sect_ys.iter().enumerate() {
            if *at <= y.max(0.0) {
                hit = Some(i);
            }
        }
        hit
    };
    let total = starts.len().max(1);
    let printed = page_numbers(doc, &sheet.num_sects, starts, total, page_fmt);
    (0..total)
        .map(|k| {
            let si = sect_of(k);
            let atama = k == 0 || sect_of(k - 1) != si;
            let sect = si.and_then(|i| sheet.sect_hfs.get(i)).and_then(|h| h.as_ref());
            let (title_pg, even_odd) = match sect {
                Some(h) => (h.title_pg, h.even_odd),
                None => (doc.title_pg, doc.even_odd),
            };
            let n = printed.get(k).map_or(k + 1, |p| p.0);
            let part = hf_part_of(title_pg, even_odd, atama, n);
            HfKind {
                section: (sect_ys.len() > 1).then(|| si.unwrap_or(0) + 1),
                first: part == HfPart::First,
                even: (even_odd && part != HfPart::First).then_some(part == HfPart::Even),
                part,
                key: sect.and_then(|_| si.and_then(|i| sheet.sect_hf_keys.get(i)).copied().flatten()),
                printed: n,
            }
        })
        .collect()
}

/// [`doc_hf_pairs`] の、頭と足を 1 本に繋いだ形。PDF の `page_decor` が
/// この形を取ります
pub fn doc_hf_lines<'a>(
    doc: &'a typeset::Document,
    font: &'a [u8],
    sheet: &typeset::Sheet,
    page: typeset::PageSetup,
) -> Result<impl Fn(usize) -> Vec<typeset::Line> + 'a, String> {
    let pn = paginate_full(sheet, Paper::from_page(&page));
    doc_hf_lines_pn(doc, font, sheet, page, &pn)
}

/// [`doc_hf_lines`] with the pagination of `sheet` at `Paper::from_page(&page)` already made
pub fn doc_hf_lines_pn<'a>(
    doc: &'a typeset::Document,
    font: &'a [u8],
    sheet: &typeset::Sheet,
    page: typeset::PageSetup,
    pn: &Pagination,
) -> Result<impl Fn(usize) -> Vec<typeset::Line> + 'a, String> {
    let futatsu = doc_hf_pairs_pn(doc, font, sheet, page, pn)?;
    Ok(move |k: usize| {
        let (mut head, foot) = futatsu(k);
        head.extend(foot);
        head
    })
}

/// **文書の紙面を全部取り出す。** PDF は書きません。
///
/// 絵にする道([`raster`])と回帰検査の入り口です。**PDF と同じ組み方**を
/// 通るので、絵と紙が食い違いません。
///
/// `page` は [`doc_to_sheet`] が返した紙の設定をそのまま渡します。
pub fn doc_leaves(sheet: &typeset::Sheet, page: typeset::PageSetup) -> Vec<pdfw::Leaf> {
    doc_leaves_with(sheet, page, &PageDress::default())
}

/// 紙の飾り(透かし・ページに貼り付く図形)も渡して紙面を組む
pub fn doc_leaves_with(
    sheet: &typeset::Sheet,
    page: typeset::PageSetup,
    dress: &PageDress,
) -> Vec<pdfw::Leaf> {
    let paper = Paper::from_page(&page);
    let (pages, _lost) = pdfw::sheet_leaves_wm(sheet, paper, dress, |_| Vec::new(), &|_| 0, None, Some(page));
    pages
}

/// [`doc_leaves_with`] の、run の書体の番号を付ける形(PNG が書体を何本も
/// 持てるように。2026-09-08)
pub fn doc_leaves_fonts(
    sheet: &typeset::Sheet,
    page: typeset::PageSetup,
    dress: &PageDress,
    fonts: &[(String, Vec<u8>)],
) -> Vec<pdfw::Leaf> {
    let paper = Paper::from_page(&page);
    let font_of = font_index_of(fonts);
    let (pages, _lost) = pdfw::sheet_leaves_wm(sheet, paper, dress, |_| Vec::new(), &font_of, None, Some(page));
    pages
}

/// 文書の紙面を1枚だけ取り出す。`k` は0から数えた頁です
pub fn doc_leaf(sheet: &typeset::Sheet, page: typeset::PageSetup, k: usize) -> Option<pdfw::Leaf> {
    doc_leaves(sheet, page).into_iter().nth(k)
}

/// **The number printed on the page of each bookmark** (what a `PAGEREF`
/// shows), by name: the document is composed with `theme` (the default one when
/// `None`) and laid out as the paper does, with the numbers of its sections
/// (`w:pgNumType`, ECMA-376 17.6.12)
pub fn page_labels(
    doc: &typeset::Document,
    theme: Option<&typeset::theme::Theme>,
) -> Result<std::collections::BTreeMap<String, String>, String> {
    let mut composed = compose_doc(doc, theme);
    let run_fonts = resolve_run_fonts(&mut composed);
    let opts = DocOpts { page_labels: true, ..Default::default() };
    layout_doc(&composed, &opts, &run_fonts).map(|l| l.page_labels)
}

/// 文書を紙面に組む。**PDF と画面が同じ道を通る**ための1本です。
///
/// 返りは(組んだ紙面, 紙の設定, 書体の実体)。
pub fn doc_to_sheet(
    doc: &typeset::Document,
    theme: Option<&typeset::theme::Theme>,
) -> Result<(typeset::Sheet, typeset::PageSetup, Vec<u8>), String> {
    let (_d, laid, _fonts) = doc_laid(doc, theme)?;
    Ok((laid.sheet, laid.page, laid.font.to_vec()))
}

/// **合成 → run の書体の解決 → 組み**を1つに。返りは(表示用の写し, 組んだ物,
/// 埋める書体の一覧)。書体の1本目は既定(測った物)で、run の書体が続く。
/// PDF と PNG はこれを通り、画面(writer)は同じ3つを自分の順で呼ぶ
pub fn doc_laid(
    doc: &typeset::Document,
    theme: Option<&typeset::theme::Theme>,
) -> Result<(typeset::Document, LaidDoc, Vec<(String, Vec<u8>)>), String> {
    let mut d = compose_doc(doc, theme);
    // **The fields that need no layout are worked out again**, as Word does
    // when it prints: the date and the time are today's, the sequence numbers
    // count again, a `REF` shows the text its bookmark has now (ECMA-376
    // 17.16.5.13, 17.16.5.65, 17.16.5.56, 17.16.5.50). The document information
    // (`TITLE`, `AUTHOR`, ...) is left as the file holds it: Word 16.0.20527
    // printed `STALE` for a `TITLE` whose document title was another (2026-11-04).
    // This is on the printed copy only; the screen shows the results the file
    // holds, so the text it edits keeps its length
    d.update_fields_for_print(&typeset::FieldTime::now());
    let mut fonts = resolve_run_fonts(&mut d);
    let laid = layout_doc(&d, &DocOpts::default(), &fonts)?;
    fonts.insert(0, (laid.family.clone(), laid.font.to_vec()));
    Ok((d, laid, fonts))
}

/// 埋める書体の一覧から、セルの書体の名前 → 番号を引く閉包
pub fn font_index_of(fonts: &[(String, Vec<u8>)]) -> impl Fn(Option<&str>) -> u8 + '_ {
    move |name: Option<&str>| {
        name.and_then(|n| fonts.iter().position(|(x, _)| x == n)).map(|i| i.min(255) as u8).unwrap_or(0)
    }
}

/// **組みの前の支度。** テンプレートを合成し、数式を絵にします。
/// 画面(writer)も紙(PDF / PNG)もここを通ります(2026-09-08 発注者
/// 「画面と PDF はできるだけ共通ルーチンを使って」)。返りは表示用の写しで、
/// 元の文書は触りません
pub fn compose_doc(doc: &typeset::Document, theme: Option<&typeset::theme::Theme>) -> typeset::Document {
    // **見た目はテンプレートが決めます。** 渡されなければ同梱の既定です
    let fallback;
    let t = match theme {
        Some(t) => t,
        None => {
            fallback = typeset::theme::default_theme();
            &fallback
        }
    };
    // **`compose` です。`compose_page` ではありません。**
    // `compose_page` は紙の設定と飾りだけで、段落にスタイルを着せません。
    // 間違えると註記の帯も見出しの背景も出ません(2026-08-27 に実物で
    // 気づいた — 試験は緑でした)
    let mut d = typeset::theme::compose(doc, t);
    // **数式を絵にします。** docx の数式(OMML)は読むときに LaTeX へ直して
    // 置いてあるだけなので、ここで組まないと紙に何も出ません。
    // 中の日本語のために、文書の書体のファイルを渡します
    {
        let na = d.font.clone().or_else(|| t.font.clone());
        let moji = typeset::font::for_document(na.as_deref())
            .ok()
            .and_then(|(f, _)| typeset::font::load_arc(f).ok());
        typeset::math::kumu_bunsho(&mut d, moji.as_ref().map(|a| a.as_slice()));
    }
    // **SVG pictures are drawn as pictures** (the document keeps the SVG)
    svg::rasterize_document(&mut d);
    d
}

/// **The face a name, a weight and a slant resolve to on this machine**:
/// the face that is embedded, the name it goes by in the list of faces
/// ([`resolve_run_fonts`]) and whether bold is made by thickening the
/// outline (no bold face). `None` when no face can be loaded.
fn face_pick(
    name: &str,
    bold: bool,
    italic: bool,
    balance: bool,
) -> Option<(&'static typeset::font::Family, String, bool)> {
    let (name, line) = match name.find(typeset::font::LINE_MARK) {
        Some(i) => name.split_at(i),
        None => (name, ""),
    };
    let (fam, _) = typeset::font::for_document(Some(name)).ok()?;
    // その太さ・傾きの顔があれば、その顔で測り、その顔を埋めます
    let kao = typeset::font::face_for_weight(&fam.name, bold, italic);
    let hon = kao.unwrap_or(fam);
    // 字送りの合う書体が無ければ、名前に半角の送りの印を付けて登録する
    // (`Metrics` が半角を 0.5em で測る。描く側は印を外して描く)。
    // The compat flag balanceSingleByteDoubleByteWidth does the same
    // for any East Asian font: Word advances ASCII by 0.5em there
    let em = typeset::font::hankaku_em(name).or(if balance && fam.japanese { Some(0.5) } else { None });
    let resolved = match kao {
        Some(_) => typeset::font::weight_name(&fam.name, bold, italic),
        None => fam.name.clone(),
    };
    let resolved = match em {
        Some(em) => typeset::font::hankaku_name(&resolved, em),
        None => resolved,
    };
    let resolved = resolved + line;
    // Bold with no bold face: the outline is thickened
    let thickened = bold && !kao.is_some_and(|k| k.bold);
    Some((hon, resolved, thickened))
}

/// **A face an odt names and this machine lacks is changed to the face LibreOffice draws it
/// in** (2026-11-05): [`typeset::font::odf_stand_in`] picks it by the family type and the pitch
/// the document declares for the face and by the language of the run. The copy being printed or
/// shown takes the name of that face, so that its widths and its line height are measured where
/// the letters are drawn, as the face of any other run is; the document that is saved keeps the
/// name it had. A run with East Asian letters takes the declaration of the East Asian slot and
/// the Asian language, and a run of Western letters those of the Western slot (2026-11-11:
/// LibreOffice 25.2.3.2 draws a missing `ＭＳ Ｐ明朝` and `ＭＳ ゴシック` in the Noto CJK faces,
/// with line heights of 15.2pt at 10.5pt, where the Ume faces gave 13.6pt).
fn odf_stand_ins(d: &mut typeset::Document) {
    use std::collections::HashMap;
    if d.odf_fonts.is_empty() {
        return;
    }
    let decls = d.odf_fonts.clone();
    let base = d.base_pt();
    let mut cache: HashMap<(String, Option<String>, bool), Option<String>> = HashMap::new();
    let mut swap = |name: &mut Option<String>, text: &str, lang: Option<&String>, asian_mark: bool| {
        let Some(n) = name.clone() else { return };
        // A run with no text (the mark of an empty paragraph) has the slot its mark was read in
        // (and one with text what its characters are in LibreOffice)
        let ea = asian_mark || typeset::font::east_asian_text(text, false);
        let hit = cache.entry((n.clone(), lang.cloned(), ea)).or_insert_with(|| {
            // (One declaration can be named in both slots)
            let decl = decls.iter().find(|f| f.family == n && f.asian == ea).or_else(|| decls.iter().find(|f| f.family == n))?;
            // An East Asian run that states no language is set as Japanese
            let lang = lang.map(|l| l.as_str()).or(if ea { Some("ja-JP") } else { None });
            typeset::font::odf_stand_in(&n, &decl.generic, &decl.pitch, lang).map(|f| f.name.clone())
        });
        if let Some(h) = hit {
            *name = Some(h.clone());
        }
    };
    // The letters an East Asian run's own face has not are drawn in another face
    // ([`typeset::font::odf_letters_from`]): they become runs of their own in this copy
    let mut has: HashMap<(String, char), bool> = HashMap::new();
    let mut lend = |r: typeset::Run, named: Option<String>, out: &mut Vec<typeset::Run>| {
        let own = r.fmt.footnote.is_some() || r.fmt.field.is_some() || !typeset::font::east_asian_text(&r.text, false);
        let (Some(named), Some(face), false) = (named, r.font.clone(), own) else { return out.push(r) };
        let Some(fam) = typeset::font::resolve(&face).filter(|f| !f.japanese) else { return out.push(r) };
        let mut lacks = |c: char| {
            !c.is_control() && !*has.entry((face.clone(), c)).or_insert_with(|| typeset::font::covers(fam, std::iter::once(c)))
        };
        let decl = decls.iter().find(|f| f.family == named && f.asian).or_else(|| decls.iter().find(|f| f.family == named));
        let from = typeset::font::odf_letters_from(&named, decl.map_or("", |d| d.generic.as_str()), r.fmt.lang.as_deref());
        let Some(from) = from else { return out.push(r) };
        let mut start = 0;
        let mut now = None;
        let mut cut = |a: usize, b: usize, lent: bool| {
            if a < b {
                let font = if lent { Some(format!("{}{}{face}", from.name, typeset::font::LINE_MARK)) } else { r.font.clone() };
                out.push(typeset::Run { text: r.text[a..b].to_string(), font, ..r.clone() });
            }
        };
        for (i, c) in r.text.char_indices() {
            let l = lacks(c);
            if now.is_some_and(|n| n != l) {
                cut(start, i, !l);
                start = i;
            }
            now = Some(l);
        }
        cut(start, r.text.len(), now == Some(true));
    };
    let own_face = d.font.clone().filter(|f| !f.is_empty());
    let mut para = |p: &mut typeset::Paragraph| {
        let mut runs = Vec::with_capacity(p.runs.len());
        for mut r in std::mem::take(&mut p.runs) {
            let lang = r.fmt.lang.clone();
            // (The text of a shape comes by way of WordprocessingML, whose slots leave a no-break
            // space to the Western face even in East Asian text)
            let weak = !r.text.is_empty() && r.text.chars().all(|c| typeset::font::odf_script(c).is_none());
            let asian = r.fmt.itta.asian || r.fmt.hint_ea && weak;
            // East Asian text whose face has no name (a declaration with an empty `svg:font-family`)
            // is set in the East Asian face of the default style (MEASURED on LibreOffice
            // 26.8.3.1, 2026-12-26)
            if r.font.is_none() && !r.text.is_empty() && (asian || typeset::font::east_asian_text(&r.text, false)) {
                r.font = own_face.clone();
            }
            let named = r.font.clone();
            // LibreOffice closes letters up by a sixth of their size at most (MEASURED on
            // 26.8.3.1, 2026-12-26: -3pt at 10pt and 12pt gave -1.6pt and -2pt)
            r.fmt.spacing_pt = r.fmt.spacing_pt.max(-r.size_pt.unwrap_or(base) / 6.0);
            swap(&mut r.font, &r.text.clone(), lang.as_ref(), asian);
            if let Some(k) = r.fmt.odf_control.as_mut() {
                let k = std::sync::Arc::make_mut(k);
                for (face, _) in [&mut k.start, &mut k.end].into_iter().flatten() {
                    swap(face, "", lang.as_ref(), true);
                }
            }
            lend(r, named, &mut runs);
        }
        p.runs = runs;
        // (The language is not told apart here: the mark's is the East Asian one)
        swap(&mut p.odf_empty_face, "", None, false);
        if let Some((face, _)) = p.odf_empty_span.as_mut() {
            swap(face, "", None, false);
        }
        for m in p.odf_label.iter_mut().flat_map(|l| l.iter_mut()) {
            let (lang, asian) = (m.fmt.lang.clone(), m.fmt.itta.asian);
            swap(&mut m.font, if asian { "①" } else { "1" }, lang.as_ref(), asian);
        }
        if p.odf_label.is_some() && p.list_font.as_deref().is_some_and(|f| !typeset::symbol_face(f)) {
            swap(&mut p.list_font, "1", None, false);
        }
        if let Some(m) = p.mark.as_mut() {
            let lang = m.fmt.lang.clone();
            let asian = m.fmt.itta.asian;
            swap(&mut m.font, "", lang.as_ref(), asian);
        }
        if let Some(dc) = p.dropcap_odf.as_mut().and_then(|x| x.style.as_mut()) {
            let lang = dc.fmt.lang.clone();
            swap(&mut dc.font, "A", lang.as_ref(), false);
        }
    };
    let blocks = |bs: &mut Vec<typeset::Block>, para: &mut dyn FnMut(&mut typeset::Paragraph)| {
        for b in bs.iter_mut() {
            match b {
                typeset::Block::Para(p) => para(p),
                typeset::Block::Table(t) => t.for_each_paragraph_mut(para),
            }
        }
    };
    blocks(&mut d.blocks, &mut para);
    let part = |h: &mut typeset::HeadFoot, para: &mut dyn FnMut(&mut typeset::Paragraph)| {
        h.paragraphs.iter_mut().for_each(&mut *para);
        blocks(&mut h.blocks, para);
    };
    part(&mut d.header, &mut para);
    part(&mut d.footer, &mut para);
    for h in [&mut d.first_header, &mut d.first_footer, &mut d.even_header, &mut d.even_footer].into_iter().flatten() {
        part(h, &mut para);
    }
    for h in d.sect_hf.values_mut() {
        part(&mut h.header, &mut para);
        part(&mut h.footer, &mut para);
        for x in [&mut h.first_header, &mut h.first_footer, &mut h.even_header, &mut h.even_footer].into_iter().flatten() {
            part(x, &mut para);
        }
    }
    for f in d.footnotes.iter_mut() {
        f.paragraphs.iter_mut().for_each(&mut para);
    }
    // (The text of the shapes and frames that are drawn as shapes)
    for b in d.text_boxes.values_mut() {
        blocks(std::sync::Arc::make_mut(b), &mut para);
    }
}

/// **A task list item (`* [ ] text`) gets its box from a face that has one** (2026-11-24).
/// The layout turns the marks into U+2610 or U+2611 in the face of the text, and a Japanese face
/// often has neither, so the box was not drawn on the screen or in the PDF. Here the item is
/// rewritten in the printing copy: a first run holds the box in a face that has it, and the text
/// follows, so that the layout finds no marks left to change.
fn task_marks(d: &mut typeset::Document) {
    let Some(face) = typeset::font::symbol_face() else { return };
    let mut one = |p: &mut typeset::Paragraph| {
        let Some(mark) = typeset::take_task_mark(p) else { return };
        let mut fmt = p.runs.first().map(|r| r.fmt.clone()).unwrap_or_default();
        fmt.bold = false;
        fmt.italic = false;
        p.runs.insert(0, typeset::Run { text: mark.to_string(), size_pt: p.runs.first().and_then(|r| r.size_pt), font: Some(face.to_string()), fmt });
    };
    for b in d.blocks.iter_mut() {
        match b {
            typeset::Block::Para(p) => one(p),
            typeset::Block::Table(t) => t.for_each_paragraph_mut(&mut one),
        }
    }
}

/// **A check box in the text (U+2610, U+2611: a check box or radio field, a typed box) is drawn in a
/// face that has it.** The face of the text often has neither, and the screen draws a line with a
/// missing letter in another face as a whole, so the line looked different and its width was not
/// the width the layout had worked out (a click put the caret 1-2 letters too far left). In the
/// printing copy each box stands in a run of its own, with the face of the symbol; the letters
/// around it keep the face of the text, and the text is the same
fn box_faces(d: &mut typeset::Document) {
    let Some(face) = typeset::font::symbol_face() else { return };
    let is_box = |c: char| c == '\u{2610}' || c == '\u{2611}';
    let mut one = |p: &mut typeset::Paragraph| {
        if !p.runs.iter().any(|r| r.text.chars().any(is_box) && r.font.as_deref() != Some(face)) {
            return;
        }
        let mut runs = Vec::with_capacity(p.runs.len() + 2);
        for r in std::mem::take(&mut p.runs) {
            if r.font.as_deref() == Some(face) || !r.text.chars().any(is_box) || r.fmt.footnote.is_some() || r.fmt.field.is_some() {
                runs.push(r);
                continue;
            }
            let mut start = 0;
            for (i, c) in r.text.char_indices() {
                if !is_box(c) {
                    continue;
                }
                if start < i {
                    runs.push(typeset::Run { text: r.text[start..i].to_string(), ..r.clone() });
                }
                let mut fmt = r.fmt.clone();
                fmt.bold = false;
                fmt.italic = false;
                runs.push(typeset::Run { text: c.to_string(), size_pt: r.size_pt, font: Some(face.to_string()), fmt });
                start = i + c.len_utf8();
            }
            if start < r.text.len() {
                runs.push(typeset::Run { text: r.text[start..].to_string(), ..r });
            }
        }
        p.runs = runs;
    };
    for b in d.blocks.iter_mut() {
        match b {
            typeset::Block::Para(p) => one(p),
            typeset::Block::Table(t) => t.for_each_paragraph_mut(&mut one),
        }
    }
}

/// **run が名乗った書体を、この機械にある書体の名前に解決します**(2026-09-08)。
/// 置き替えの決め方は typeset::font の1か所(`for_document`)で、画面はその
/// 名前で描き、紙はその名前の書体を埋めます。前は画面が gpui に選ばせ、紙は
/// 1本で出していて、同じ文書が別の書体になっていました。
/// 返りは解決した書体(名前, 実体)の一覧(重複なし。文書の既定の書体は含まない)
pub fn resolve_run_fonts(d: &mut typeset::Document) -> Vec<(String, Vec<u8>)> {
    resolve_run_fonts_in(d, None)
}

/// [`resolve_run_fonts`] for some blocks of a document whose faces are known already: the
/// faces of the headers, footers and shapes are left out, and so are the faces named in
/// `known` (their bytes are not read again). Returns the faces that are not in `known`
pub fn resolve_run_fonts_blocks(d: &mut typeset::Document, known: &[(String, Vec<u8>)]) -> Vec<(String, Vec<u8>)> {
    resolve_run_fonts_in(d, Some(known))
}

fn resolve_run_fonts_in(d: &mut typeset::Document, known: Option<&[(String, Vec<u8>)]>) -> Vec<(String, Vec<u8>)> {
    use std::collections::BTreeMap;
    if d.odf_source {
        odf_stand_ins(d);
    }
    task_marks(d);
    box_faces(d);
    // **The key holds the weight.** A run names a family, not a face, so a
    // bold run and a plain one of the same family used to resolve to the
    // same face; the print then drew the bold one by stroking the regular
    // outline, which is both thinner and narrower than the real bold face.
    // Word's ticket template writes "ADMIT ONE" in the `Title` style, which
    // says `<w:b/>`, and Word's PDF draws it in BookmanOldStyle-Bold
    // (2026-09-20)
    let mut cache: BTreeMap<(String, bool, bool), Option<(String, &'static typeset::font::Family, bool)>> = BTreeMap::new();
    let mut out: Vec<(String, Vec<u8>)> = Vec::new();
    let balance = d.balance_sbcs;
    let base = d.base_pt();
    // Returns the extra advance (pt) of a thickened bold letter, 0 otherwise
    let mut fix = |r: &mut typeset::Run| -> f32 {
        let Some(name) = r.font.clone() else { return 0.0 };
        let (futoi, nanameta) = (r.fmt.bold, r.fmt.italic);
        let hit = cache.entry((name.clone(), futoi, nanameta)).or_insert_with(|| {
            let (hon, resolved, thickened) = face_pick(&name, futoi, nanameta, balance)?;
            // A face that cannot be read is left out, as it always was
            typeset::font::load_arc(hon).ok()?;
            Some((resolved, hon, thickened))
        });
        if let Some((resolved, hon, thickened)) = hit {
            if !out.iter().any(|(n, _)| n == resolved) && !known.is_some_and(|k| k.iter().any(|(n, _)| n == resolved)) {
                if let Ok(bytes) = typeset::font::load(hon) {
                    out.push((resolved.clone(), bytes));
                }
            }
            r.font = Some(resolved.clone());
            // **A thickened bold letter advances 0.02 em further.** ECMA-376
            // leaves how bold is made to the application (17.3.2.1). Word
            // for Mac, drawing bold in a face with no bold (Hiragino Sans
            // W3, Hiragino Mincho ProN W3, MS Mincho, MS Gothic, Century),
            // advances every letter by 0.02 em more: 36.72pt at 36pt, 18.36pt
            // at 18pt, 10.71pt at 10.5pt; a half-width space keeps its width,
            // and faces with a bold face keep that face's widths
            // (2026-09-29). The full-width space (U+3000) keeps its width
            // too: 36.00pt at 36pt in Hiragino Sans W3 bold, beside 36.72pt
            // for the kana around it (2026-09-30)
            if *thickened {
                return 0.02 * r.size_pt.unwrap_or(base);
            }
        }
        0.0
    };
    // The extra advance is laid out as character spacing on this printing
    // copy, so the saved document keeps what it said. A run is cut at its
    // spaces, half-width and full-width, so that they keep their own width
    let mut widen = |p: &mut typeset::Paragraph| {
        let mut runs = Vec::with_capacity(p.runs.len());
        for mut r in std::mem::take(&mut p.runs) {
            let extra = fix(&mut r);
            if extra == 0.0 || r.fmt.footnote.is_some() {
                runs.push(r);
                continue;
            }
            let space = |c: char| c == ' ' || c == '\u{3000}';
            let mut from = 0;
            let text = r.text.clone();
            let mut cut = |to: usize, is_space: bool, runs: &mut Vec<typeset::Run>| {
                if to > from {
                    let mut piece = r.clone();
                    piece.text = text[from..to].to_string();
                    if !is_space {
                        piece.fmt.spacing_pt += extra;
                    }
                    runs.push(piece);
                    from = to;
                }
            };
            let mut prev: Option<bool> = None;
            for (i, c) in text.char_indices() {
                let now = space(c);
                if prev.is_some_and(|p| p != now) {
                    cut(i, prev.unwrap(), &mut runs);
                }
                prev = Some(now);
            }
            cut(text.len(), prev.unwrap_or(false), &mut runs);
        }
        p.runs = runs;
        // The faces of the list mark of an odt
        if let Some(l) = p.odf_label.as_mut() {
            for r in l.iter_mut() {
                r.fmt.bold |= p.list_bold;
                fix(r);
            }
            if let Some(f) = p.list_font.take_if(|f| !typeset::symbol_face(f)) {
                let mut tmp = typeset::Run { font: Some(f), ..l[0].clone() };
                fix(&mut tmp);
                p.list_font = tmp.font;
            }
        }
        // The face of the capital of an odt's drop cap, from its character style, is resolved
        // like the face of a run
        if let Some(st) = p.dropcap_odf.as_mut().and_then(|d| d.style.as_mut()) {
            let mut tmp = typeset::Run { text: String::new(), size_pt: None, font: st.font.clone(), fmt: st.fmt.clone() };
            fix(&mut tmp);
            st.font = tmp.font;
        }
    };
    // **書体の無い run は、段落のスタイル(無ければ Normal)の書体を持つ**(2026-09-09)。
    // 前は文書の既定(テーマの游明朝)で描き、測りは Normal の ＭＳ 明朝だったので、
    // 半角の幅と ⑦ の幅が Word と違い、折れる所がずれた(岐阜労働局の様式)。
    // Word の重ね順は docDefaults < スタイル < run。文書の既定と同じ名前なら触らない
    let kitei = d.font.clone();
    // スタイル名 → 書体の表を先に引く(段落を書き替えながら文書を引けないため)
    // (和文の書体, 欧文の書体)。run の字の種類で使い分ける(和文を含む run は和文)
    let mut hyou: BTreeMap<Option<String>, (Option<String>, Option<String>)> = BTreeMap::new();
    let ids: Vec<Option<String>> = d
        .paragraphs()
        .map(|p| p.style_id.clone())
        .chain(d.tables().flat_map(|t| t.all_paragraphs().into_iter().map(|p| p.style_id.clone())))
        .collect();
    for id in ids {
        hyou.entry(id.clone()).or_insert_with(|| {
            (
                d.style_font(id.as_deref()).filter(|na| Some(na) != kitei.as_ref()),
                d.style_font_latin(id.as_deref()).filter(|na| Some(na) != kitei.as_ref()),
            )
        });
    }
    let kitei_latin = d.font_latin.clone();
    let ateru = |p: &mut typeset::Paragraph| {
        // A run with no face of its own and both kinds of character is cut
        // into East Asian and Latin pieces, as the reader cuts a run that
        // names its faces (ECMA-376 17.3.2.26: the face follows the
        // character's block). This is the layout copy, so the saved runs
        // stay whole
        typeset::cut_mixed_runs(p);
        let (ea, latin) = hyou.get(&p.style_id).cloned().unwrap_or((None, None));
        for r in p.runs.iter_mut() {
            if r.font.is_some() || r.text.is_empty() {
                continue;
            }
            // Only the East Asian blocks take the style's `w:eastAsia`
            // face; the rest take its `w:ascii` / `w:hAnsi` one, else the
            // document's own Latin default (`docDefaults`), not the East
            // Asian default that `doc.font` holds
            if r.fmt.itta.asian || typeset::font::east_asian_text(&r.text, false) {
                r.font = ea.clone();
            } else {
                r.font = latin.clone().or_else(|| kitei_latin.clone());
            }
        }
    };
    for b in d.blocks.iter_mut() {
        match b {
            typeset::Block::Para(p) => ateru(p),
            typeset::Block::Table(t) => t.for_each_paragraph_mut(&mut |p| ateru(p)),
        }
    }
    for b in d.blocks.iter_mut() {
        match b {
            typeset::Block::Para(p) => widen(p),
            typeset::Block::Table(t) => t.for_each_paragraph_mut(&mut |p| widen(p)),
        }
    }
    // **The faces of the headers, footers and shapes are put in the list as
    // well.** They are known only once a part is laid out, and a name that
    // is not in the list is drawn in the document's face: the footer and the
    // page number of Word's business report named Microsoft Sans Serif (the
    // document's Latin default) and were printed in the Mincho face
    // (2026-10-17). `leaves_of` turns each name into the same entry by
    // [`face_pick`].
    let mut wanted = if known.is_some() { Vec::new() } else { typeset::hf_faces(d) };
    if known.is_none() {
        wanted.extend(shape_faces(d));
        wanted.extend(text_box_faces(d));
    }
    for (name, bold, italic) in wanted {
        if let Some((hon, resolved, _)) = face_pick(&name, bold, italic, balance) {
            if !out.iter().any(|(n, _)| *n == resolved) {
                if let Ok(bytes) = typeset::font::load(hon) {
                    out.push((resolved, bytes));
                }
            }
        }
    }
    out
}

/// The faces the text of the document's shapes names, as (name, bold,
/// italic): the floating and inline shapes of the body, of table cells and of
/// the headers and footers, read the way `foreign_shapes` reads them
fn shape_faces(d: &typeset::Document) -> Vec<(String, bool, bool)> {
    let page = d.page.unwrap_or_default();
    let mut xmls: Vec<String> = Vec::new();
    let from_para = |p: &typeset::Paragraph, v: &mut Vec<String>| {
        for a in &p.anchors {
            v.extend(split_anchors(a, &page));
        }
        v.extend(p.images_new.iter().filter_map(|i| i.shape.clone()));
    };
    for b in &d.blocks {
        match b {
            typeset::Block::Para(p) => from_para(p, &mut xmls),
            typeset::Block::Table(t) => t.all_paragraphs().into_iter().for_each(|p| from_para(p, &mut xmls)),
        }
    }
    let mut parts: Vec<&typeset::HeadFoot> = vec![&d.header, &d.footer];
    parts.extend(d.first_header.iter().chain(d.first_footer.iter()));
    parts.extend(d.even_header.iter().chain(d.even_footer.iter()));
    for h in d.sect_hf.values() {
        parts.extend([&h.header, &h.footer]);
        parts.extend(h.first_header.iter().chain(h.first_footer.iter()));
        parts.extend(h.even_header.iter().chain(h.even_footer.iter()));
    }
    for hf in parts {
        for a in &hf.anchors {
            xmls.extend(split_anchors(a, &page));
        }
        for p in &hf.paragraphs {
            from_para(p, &mut xmls);
        }
        for b in &hf.blocks {
            match b {
                typeset::Block::Para(p) => from_para(p, &mut xmls),
                typeset::Block::Table(t) => t.all_paragraphs().into_iter().for_each(|p| from_para(p, &mut xmls)),
            }
        }
    }
    let mut out: Vec<(String, bool, bool)> = Vec::new();
    for x in xmls {
        if !x.contains("<w:txbxContent") {
            continue;
        }
        for mut f in ooxml::foreign_shapes_in(&x, &d.theme_colors, &d.theme_line_pt) {
            shape_text_style(d, &x, f.font_ref.as_deref(), &mut f.look);
            let name = f.look.text_fmt.font.clone().or_else(|| d.font.clone());
            if let (Some(n), Some(_)) = (name, f.look.text.as_ref()) {
                let k = (n, f.look.text_fmt.bold, false);
                if !out.contains(&k) {
                    out.push(k);
                }
            }
            // The faces of the runs that name their own
            if let (Some(_), Some(t)) = (f.look.rich(), f.look.text.as_deref()) {
                for k in shape_run_faces(d, &f.look, t) {
                    if !out.contains(&k) {
                        out.push(k);
                    }
                }
            }
        }
    }
    // The shapes the editor made, with the faces of their runs
    for sp in &d.shapes {
        let Some(text) = sp.look.text.as_deref() else { continue };
        for (font, bold, italic) in shape_run_faces(d, &sp.look, text) {
            let k = (font, bold, italic);
            if !out.contains(&k) {
                out.push(k);
            }
        }
    }
    out
}

/// The faces (name, bold, italic) the runs of an editor shape ask for
fn shape_run_faces(d: &typeset::Document, look: &book::SheetShape, text: &str) -> Vec<(String, bool, bool)> {
    let paras = match look.rich() {
        Some(p) => p.to_vec(),
        None => book::plain_paras(text),
    };
    let dflt = shape_default_face(d, text);
    let mut out = Vec::new();
    for r in paras.iter().flat_map(|p| p.runs.iter()) {
        let l = book::RunLook::of(&look.text_fmt, r);
        if let Some(n) = l.font.or_else(|| dflt.clone()) {
            out.push((n, l.bold, l.italic));
        }
    }
    if out.is_empty() {
        if let Some(n) = look.text_fmt.font.clone().or(dflt) {
            out.push((n, look.text_fmt.bold, false));
        }
    }
    out
}

/// The face the text of a shape takes when the shape names none: ASCII text the document's Latin
/// default and East Asian text the document's own, as for a paragraph of the body
fn shape_default_face(d: &typeset::Document, text: &str) -> Option<String> {
    let latin = (!typeset::font::east_asian_text(text, false)).then(|| d.font_latin.clone()).flatten();
    latin.or_else(|| d.font.clone())
}

/// [`layout_doc`] の指定。画面の都合はここで渡し、別の関数は作らない
#[derive(Debug, Clone, Default)]
pub struct DocOpts {
    /// 行長を紙からでなく、これにする(画面の「横幅 = 可変」)
    pub measure_mm: Option<f32>,
    /// 紙の設定を文書のものでなく、これにする(画面が持っている用紙)
    pub page: Option<typeset::PageSetup>,
    /// 頁や段に折らない(画面の「区切り = なし」。1本の流れ)
    pub endless: bool,
    /// Work out the page number printed on the page of every bookmark
    /// ([`LaidDoc::page_labels`]) even when the document holds no `PAGEREF`
    pub page_labels: bool,
}

/// 組んだ結果
pub struct LaidDoc {
    pub sheet: typeset::Sheet,
    pub page: typeset::PageSetup,
    /// 測るのに使った書体の実体(画面の Metrics もこれから作る)
    pub font: std::sync::Arc<Vec<u8>>,
    pub family: String,
    /// The number printed on the page of each bookmark, in the format of its
    /// section, by name. Filled when the document holds a `PAGEREF` or the
    /// options ask for it ([`DocOpts::page_labels`]); empty otherwise
    pub page_labels: std::collections::BTreeMap<String, String>,
}

/// **文書を組む本体。** 書体を選び、行に組み、縦書き・段組みは紙の座標へ折る。
/// 画面も PDF も PNG もここ1つ(writer の `Look::lay_once` と PDF の
/// `doc_to_sheet` に同じ手順が2つあったのを寄せた。2026-09-08)
pub fn layout_doc(d: &typeset::Document, opts: &DocOpts, run_fonts: &[(String, Vec<u8>)]) -> Result<LaidDoc, String> {
    layout_doc_memo(d, opts, run_fonts, None).map(|(l, _)| l)
}

/// [`layout_doc`] that puts in again the lines of the blocks `reuse` names (the blocks that are
/// the same as in the layout the memo was made by, with the same options and fonts), and returns
/// the memo of this layout for the next one
pub fn layout_doc_memo(
    d: &typeset::Document,
    opts: &DocOpts,
    run_fonts: &[(String, Vec<u8>)],
    reuse: Option<(typeset::Reuse, &str)>,
) -> Result<(LaidDoc, typeset::LayoutMemo), String> {
    // 書体は**文書が名乗った物**が先(合成でテンプレートの物が入っている)。
    // 文中の字も渡します — 選んだ書体がその字を持っていないと、
    // PDF ではその字だけ消え、画面では幅を測り違えます(2026-08-30・2026-09-08)。
    //
    // **名乗らなければ本文の書体(明朝・セリフ)です**(2026-08-31)。
    let mut lap = timing::Lap::new("layout_doc");
    let want = d.font.clone().or_else(|| {
        typeset::font::default_generic(
            &typeset::font::default_language(),
            typeset::font::Generic::Serif,
        )
        .map(|f| f.name.clone())
    });
    // The scripts of each block: the blocks the layout keeps from the last one have theirs
    let masks: Vec<u8> = d
        .blocks
        .iter()
        .enumerate()
        .map(|(i, b)| {
            reuse
                .as_ref()
                .and_then(|(r, _)| r.old_index(i).and_then(|o| r.memo.scripts.get(o).copied()))
                .unwrap_or_else(|| typeset::font::script_mask(b.texts()))
        })
        .collect();
    let (family, _) = typeset::font::for_mask(want.as_deref(), masks.iter().fold(0u8, |a, m| a | m))?;
    lap.mark("for_text");
    // The lines of an earlier layout were measured in its face
    let reuse = reuse.filter(|(_, f)| *f == family.name).map(|(r, _)| r);
    let bytes = typeset::font::load_arc(family)?;
    lap.mark("load");
    // run の書体でも測る(`resolve_run_fonts` が解決した名前と実体)
    let mut m = typeset::Metrics::with_fonts(&bytes, run_fonts)?;
    // 主の書体がＭＳ 明朝などで、字送りの合う書体が無い機械なら、半角を 0.5em で測る
    m.set_hankaku(want.as_deref().and_then(typeset::font::hankaku_em));
    lap.mark("fonts+metrics");

    let mut page = opts.page.or(d.page).unwrap_or_default();
    // **1 頁目は最初の節の用紙で始める**(2026-09-09)。`d.page` は最後の節
    // (文書の末尾の sectPr)なので、節ごとに余白が違う文書では 1 頁目の頭が
    // 最後の節の余白から始まっていた(法務局の記載例は最初の節の上余白が
    // 10mm、最後の節が 21mm で、1 頁目の字が全部 31pt 下にあった)
    if opts.page.is_none() {
        if let Some(first) = typeset::section_geometry(d).first() {
            page = *first;
        }
    }
    // **ヘッダー・フッターが本文を押す**(2026-09-09)。Word は本文の頭を
    // 「上の余白」と「ヘッダーの距離 + ヘッダーの高さ」の高い方に置く
    // (フッターも同じ)。余白の値そのものを置き替えて、組みも頁割りも
    // 押した後の余白で行う
    // 字の大きさの既定は「標準」スタイル(無ければ docDefaults)。裁判所の
    // 様式は docDefaults 10pt・標準 12pt で、ヘッダーは 12pt で組まれる
    let base_pt = d.style_pt(None).unwrap_or(d.base_pt());
    // the size a header or footer paragraph's style gives
    // What the paragraph style gives a header or footer paragraph: its size,
    // and its spacing and line spacing with `w:basedOn` followed and the
    // document defaults (`w:docDefaults/w:pPrDefault`) under them. A
    // paragraph that names no style takes the default paragraph style
    let sty = hf_style_fn(d);
    let raw = page;
    // An odt's header or footer is measured with the styles under its paragraphs
    let push = |hf: &typeset::HeadFoot, pg: &typeset::PageSetup, footer: bool| -> f32 {
        if d.vertical {
            return if footer { pg.bottom_mm } else { pg.top_mm };
        }
        let _rules = typeset::font::line_rules(d);
        let tall = typeset::hf_with_table_heights(hf, &m, pg, footer, base_pt, d);
        let hf = tall.as_ref().unwrap_or(hf);
        if d.odf_source && !hf.blocks.is_empty() {
            typeset::hf_push_mm(&typeset::hf_composed(hf, base_pt, d), pg, d.font.as_deref(), d.font_latin.as_deref(), base_pt, footer, &sty)
        } else {
            typeset::hf_push_mm(hf, pg, d.font.as_deref(), d.font_latin.as_deref(), base_pt, footer, &sty)
        }
    };
    // **Page 1 is pushed by the first section's header, not the last one's.**
    //
    // `Document::header` comes from the sectPr at the end of the body, which
    // belongs to the last section. The page geometry above already takes the
    // first section's; the header and footer have to follow it, or page 1 is
    // laid out against a part it does not show (ECMA-376 17.10.5). Word's
    // ticket template gives its first section a `default` header
    // (header21.xml) and, under `w:titlePg`, a `first` one (header33.xml,
    // the `Header` style at `w:sz w:val="22"`), while the last section names
    // neither. We started page 1 at the plain 18pt margin instead of Word's
    // 20.1pt, and the whole page sat 2.1pt high (2026-09-20)
    let kara = typeset::HeadFoot::default();
    let sect0 = if opts.page.is_none() { typeset::section_hf_at(d, 0) } else { None };
    let (hd, ft) = match &sect0 {
        Some(s) => (&s.header, &s.footer),
        None => (&d.header, &d.footer),
    };
    page.top_mm = push(hd, &raw, false);
    page.bottom_mm = push(ft, &raw, true);
    let (title_pg, fh, ff) = match &sect0 {
        Some(s) => (s.title_pg, s.first_header.as_ref(), s.first_footer.as_ref()),
        None => (d.title_pg, d.first_header.as_ref(), d.first_footer.as_ref()),
    };
    if title_pg {
        page.first_top_mm = Some(push(fh.unwrap_or(&kara), &raw, false));
        page.first_bottom_mm = Some(push(ff.unwrap_or(&kara), &raw, true));
    }
    // The even pages of a section that differs its odd and even pages are pushed by the even
    // part, page by page (ECMA-376 17.6.11: the body starts below the header of its page)
    let (even_odd, eh, ef) = match &sect0 {
        Some(s) => (s.even_odd, s.even_header.as_ref(), s.even_footer.as_ref()),
        None => (d.even_odd, d.even_header.as_ref(), d.even_footer.as_ref()),
    };
    if even_odd {
        page.even_top_mm = Some(push(eh.unwrap_or(&kara), &raw, false));
        page.even_bottom_mm = Some(push(ef.unwrap_or(&kara), &raw, true));
    }
    // **行送りはエンジンの1つを見ます**(画面と紙と PDF で同じ)
    let line_mm = typeset::LINE_MM;
    let y0 = page.top_mm + typeset::BASE_UP_MM;
    let kumu = |doc: &typeset::Document, reuse: Option<typeset::Reuse>| -> (typeset::Sheet, typeset::LayoutMemo) {
        let mut sheet;
        let mut memo = typeset::LayoutMemo::default();
        if doc.vertical {
            // Vertical: lay out at the usable height of the paper, then fold into columns
            let measure = (page.h_mm - page.top_mm - page.bottom_mm).max(20.0);
            sheet = typeset::layout(doc, &m, &typeset::Frame { measure_mm: measure, line_height_mm: line_mm, y0_mm: y0});
            if !opts.endless {
                typeset::fold_vertical(&mut sheet, &page, y0, line_mm);
            }
        } else {
            let measure = opts.measure_mm.unwrap_or_else(|| page.column_measure_mm());
            let mut lap = timing::Lap::new("kumu");
            (sheet, memo) = typeset::layout_memo(doc, &m, &typeset::Frame { measure_mm: measure, line_height_mm: line_mm, y0_mm: y0}, reuse);
            lap.mark("layout");
            if !opts.endless {
                typeset::fold_columns_at(&mut sheet, &page, y0, &typeset::column_break_paras(doc));
            }
            lap.mark("fold_columns");
        }
        (sheet, memo)
    };
    // The papers of the sections are pushed by the headers and footers of the section too: the
    // pagination takes the top and the foot of the body from them
    let finish = |sheet: &mut typeset::Sheet| {
        let hfs = sheet.sect_hfs.clone();
        for (i, (_, pg)) in sheet.sect_pages.iter_mut().enumerate() {
            let (h, f) = match hfs.get(i).and_then(|x| x.as_ref()) {
                Some(s) => (&s.header, &s.footer),
                None => (&d.header, &d.footer),
            };
            let raw = *pg;
            pg.top_mm = push(h, &raw, false);
            pg.bottom_mm = push(f, &raw, true);
            let (title_pg, fh, ff) = match hfs.get(i).and_then(|x| x.as_ref()) {
                Some(s) => (s.title_pg, s.first_header.as_ref(), s.first_footer.as_ref()),
                None => (d.title_pg, d.first_header.as_ref(), d.first_footer.as_ref()),
            };
            if title_pg {
                pg.first_top_mm = Some(push(fh.unwrap_or(&kara), &raw, false));
                pg.first_bottom_mm = Some(push(ff.unwrap_or(&kara), &raw, true));
            }
            let (even_odd, eh, ef) = match hfs.get(i).and_then(|x| x.as_ref()) {
                Some(s) => (s.even_odd, s.even_header.as_ref(), s.even_footer.as_ref()),
                None => (d.even_odd, d.even_header.as_ref(), d.even_footer.as_ref()),
            };
            if even_odd {
                pg.even_top_mm = Some(push(eh.unwrap_or(&kara), &raw, false));
                pg.even_bottom_mm = Some(push(ef.unwrap_or(&kara), &raw, true));
            }
        }
        if !opts.endless && !d.vertical {
            close_split_rows(sheet, &page);
        }
    };
    let (mut sheet, mut memo) = kumu(d, reuse);
    lap.mark("layout+fold");
    finish(&mut sheet);
    // **A cross reference to a page is worked out again here** (`PAGEREF`,
    // ECMA-376 17.16.5.45), the way Word does when it prints. The contents
    // of a document is a list of them, and the numbers the file holds are
    // the ones from whenever it was last printed. Laying the document out
    // once gives the pages, and the second pass carries the new numbers
    let page_ref = d.blocks.iter().any(|b| match b {
        typeset::Block::Para(p) => p.runs.iter().any(|r| r.fmt.field.as_ref().is_some_and(|f| f.page)),
        _ => false,
    });
    let mut page_labels = std::collections::BTreeMap::new();
    if (page_ref || opts.page_labels) && !opts.endless {
        let pn = paginate_full(&sheet, Paper::from_page(&page));
        let printed: Vec<String> = page_numbers(d, &sheet.num_sects, &pn.starts, pn.offsets.len().max(1), page.page_fmt)
            .into_iter()
            .map(|(n, f)| f.label(n))
            .collect();
        page_labels = bookmark_page_labels(d, &sheet, &pn, &printed);
        let mut d2 = d.clone();
        if page_ref && fill_page_refs(&mut d2, &sheet, &pn, &printed) {
            sheet = kumu(&d2, None).0;
            finish(&mut sheet);
            // The lines are not the ones the records were made from
            memo = typeset::LayoutMemo::default();
        }
    }
    // The line numbers (`w:lnNumType`) restart on pages, so they are put in once the pages are
    // known, with the pushes of the headers and footers in
    if !opts.endless && typeset::has_line_numbers(d) {
        let pages = paginate(&sheet, Paper::from_page(&page)).0;
        typeset::number_lines(&mut sheet, d, &m, &page, &pages);
    }
    lap.mark("rest");
    memo.scripts = masks;
    Ok((LaidDoc { sheet, page, font: bytes, family: family.name.clone(), page_labels }, memo))
}

#[cfg(test)]
mod doc_pdf_tests {
    /// Japanese text of an odt in a face without Japanese letters is drawn in another face, on
    /// lines as high as those of its own; letters are closed up by a sixth of their size at most
    #[test]
    fn a_face_without_japanese_letters_is_lent_them_on_its_own_lines() {
        let Some(own) = typeset::font::resolve("Carlito").filter(|f| !f.japanese) else { return };
        let Some(from) = typeset::font::odf_letters_from("Carlito", "swiss", None) else { return };
        let mut d = typeset::Document::plain("abc日本def");
        d.odf_source = true;
        d.odf_fonts = vec![typeset::FontDecl { family: "Carlito".into(), asian: false, generic: "swiss".into(), pitch: String::new() }];
        let typeset::Block::Para(p) = &mut d.blocks[0] else { panic!() };
        p.runs[0].font = Some("Carlito".into());
        p.runs[0].size_pt = Some(12.0);
        p.runs[0].fmt.spacing_pt = -3.0;
        super::odf_stand_ins(&mut d);
        let typeset::Block::Para(p) = &d.blocks[0] else { panic!() };
        let got: Vec<_> = p.runs.iter().map(|r| (r.text.as_str(), r.font.clone().unwrap(), r.fmt.spacing_pt)).collect();
        let lent = format!("{}#line=Carlito", from.name);
        assert_eq!(got, [("abc", "Carlito".to_string(), -2.0), ("日本", lent.clone(), -2.0), ("def", "Carlito".to_string(), -2.0)]);
        assert_eq!(typeset::font::okuri_em(Some(&lent)), typeset::font::okuri_em(Some(&own.name)));
    }

    /// **An odt's face that this machine lacks is drawn in the face LibreOffice stands in for
    /// it**, chosen by the family type, the pitch and the language the document declares. The
    /// printed copy takes the name; the document keeps its own. A docx goes the old way
    #[test]
    fn an_absent_odt_face_takes_the_stand_in_of_its_declaration() {
        let decl = |g: &str, p: &str| typeset::FontDecl { family: "Zzyzx Absent".into(), asian: false, generic: g.into(), pitch: p.into() };
        let make = |g: &str, p: &str, lang: Option<&str>, odf: bool| {
            let mut d = typeset::Document::plain("The quick brown fox");
            d.odf_source = odf;
            d.odf_fonts = vec![decl(g, p)];
            if let typeset::Block::Para(para) = &mut d.blocks[0] {
                for r in para.runs.iter_mut() {
                    r.font = Some("Zzyzx Absent".into());
                    r.fmt.lang = lang.map(String::from);
                }
            }
            d
        };
        let face_of = |d: &typeset::Document| match &d.blocks[0] {
            typeset::Block::Para(p) => p.runs[0].font.clone(),
            _ => None,
        };
        for (g, p, lang) in [("roman", "", None), ("swiss", "", None), ("roman", "fixed", None), ("swiss", "", Some("ja-JP")), ("roman", "", Some("ja-JP"))] {
            let want = typeset::font::odf_stand_in("Zzyzx Absent", g, p, lang).map(|f| f.name.clone());
            let doc = make(g, p, lang, true);
            let mut copy = doc.clone();
            let fonts = super::resolve_run_fonts(&mut copy);
            if let Some(w) = want {
                assert_eq!(face_of(&copy), Some(w.clone()), "{g} {p} {lang:?}");
                // The face is in the list the layout measures with
                assert!(fonts.iter().any(|(n, _)| *n == w), "{g} {p} {lang:?}: {w} is not listed");
            }
            // The document being saved is not touched
            assert_eq!(face_of(&doc).as_deref(), Some("Zzyzx Absent"));
        }
        // Not an odt: the name is resolved the usual way, whatever the declaration says. The
        // language is the same on both sides: it takes part in the usual way (on Windows a
        // Japanese run goes to the Japanese default face)
        let usual = {
            let mut c = make("roman", "", Some("ja-JP"), false);
            super::resolve_run_fonts(&mut c);
            face_of(&c)
        };
        let mut c = make("swiss", "fixed", Some("ja-JP"), false);
        super::resolve_run_fonts(&mut c);
        assert_eq!(face_of(&c), usual);
    }

    /// **A run that mixes Japanese and Latin text, with no face of its own,
    /// takes the East Asian default for the Japanese and the Latin default for
    /// the rest** (ECMA-376 17.3.2.26). It all took the East Asian face, so
    /// English words were drawn in the fixed-width Latin glyphs of a Japanese
    /// face. Only the layout copy is cut; the document keeps one run.
    #[test]
    fn a_mixed_run_takes_the_latin_face_for_latin_words() {
        let mut doc = typeset::Document::plain("本文の段落です。This is a body paragraph. 日本語です。");
        doc.font = Some("ＭＳ 明朝".into());
        doc.font_latin = Some("Cambria".into());
        let mut copy = doc.clone();
        super::resolve_run_fonts(&mut copy);
        let typeset::Block::Para(p) = &copy.blocks[0] else { panic!("no paragraph") };
        let texts: Vec<_> = p.runs.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(texts.concat(), "本文の段落です。This is a body paragraph. 日本語です。");
        let latin = p.runs.iter().find(|r| r.text.starts_with("This")).expect("no Latin piece");
        let jp = p.runs.iter().find(|r| r.text.starts_with('本')).expect("no Japanese piece");
        assert_ne!(latin.font, jp.font, "Latin and Japanese share a face: {texts:?}");
        assert!(latin.font.as_deref().is_some_and(|f| !f.contains("明朝")), "{:?}", latin.font);
        // The document being saved keeps its single run
        let typeset::Block::Para(o) = &doc.blocks[0] else { panic!() };
        assert_eq!(o.runs.len(), 1);
    }

    /// **A letter typed into a run is drawn in the face it has after saving** (ECMA-376 17.3.2.26):
    /// the run names one face for Latin text and one for Japanese, and the model holds the face of
    /// the piece it was read as. The letter took the document's Latin default until the file was
    /// opened again
    #[test]
    fn a_typed_letter_takes_the_face_the_run_names_for_it() {
        let faces = |d: &typeset::Document| -> Vec<(char, Option<String>)> {
            let mut copy = typeset::theme::compose(d, &typeset::theme::default_theme());
            super::resolve_run_fonts(&mut copy);
            let typeset::Block::Para(p) = &copy.blocks[0] else { panic!("no paragraph") };
            p.runs.iter().flat_map(|r| r.text.chars().map(|c| (c, r.font.clone())).collect::<Vec<_>>()).collect()
        };
        let kept = |attrs: &[(&str, &str)]| Some(Box::new(typeset::KeptAttrs { attrs: attrs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(), at: None }));
        for (text, font, hint, attrs) in [
            // A Latin letter in the Japanese piece, whose Japanese face is the document's
            ("安全q規則", None, true, vec![("w:ascii", "ＭＳ 明朝"), ("w:hAnsi", "ＭＳ 明朝"), ("w:hint", "eastAsia")]),
            // Both faces named
            ("安全q規則", Some("ＭＳ ゴシック"), false, vec![("w:ascii", "Arial"), ("w:hAnsi", "Arial"), ("w:eastAsia", "ＭＳ ゴシック")]),
            // Japanese in the Latin piece
            ("ab規則", Some("Arial"), false, vec![("w:ascii", "Arial"), ("w:hAnsi", "Arial"), ("w:eastAsia", "ＭＳ ゴシック")]),
            // A face chosen after the file was read stays
            ("安全q規則", Some("Georgia"), false, vec![("w:ascii", "Arial"), ("w:hAnsi", "Arial"), ("w:eastAsia", "ＭＳ ゴシック")]),
        ] {
            let mut doc = typeset::Document::plain(text);
            doc.font = Some("ＭＳ 明朝".into());
            doc.font_latin = Some("Century".into());
            let Some(typeset::Block::Para(p)) = doc.blocks.first_mut() else { panic!() };
            p.runs[0].font = font.map(str::to_string);
            p.runs[0].fmt.hint_ea = hint;
            p.runs[0].fmt.fonts_kept = kept(&attrs);
            let mut buf = std::io::Cursor::new(Vec::new());
            ooxml::write(&doc, &mut buf).expect("docx not written");
            let mut again = ooxml::read(std::io::Cursor::new(buf.into_inner())).expect("docx not read").0;
            (again.font, again.font_latin) = (doc.font.clone(), doc.font_latin.clone());
            assert_eq!(faces(&doc), faces(&again), "{text} {font:?}");
        }
    }

    /// Enter at the end of a paragraph gives an empty one that is as high as when the file is opened
    /// again: its mark takes the face the hint decides (17.3.2.26), and no raised letter makes it
    /// lower. A link ends with its paragraph; the empty item after it kept the address
    #[test]
    fn an_empty_paragraph_after_enter_is_as_in_the_saved_file() {
        let kept = |attrs: &[(&str, &str)]| Some(Box::new(typeset::KeptAttrs { attrs: attrs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(), at: None }));
        for (hint, raised) in [(true, false), (false, false), (true, true)] {
            let mut doc = typeset::Document::plain("Aa");
            (doc.font, doc.font_latin) = (Some("ＭＳ 明朝".into()), Some("Century".into()));
            let Some(typeset::Block::Para(p)) = doc.blocks.first_mut() else { panic!() };
            p.runs[0].font = Some("Arial".into());
            p.runs[0].fmt.hint_ea = hint;
            p.runs[0].fmt.superscript = raised;
            let faces = [("w:ascii", "Arial"), ("w:hAnsi", "Arial"), ("w:hint", "eastAsia")];
            p.runs[0].fmt.fonts_kept = kept(&faces[..if hint { 3 } else { 2 }]);
            p.runs[0].fmt.link = Some("https://example.com/".into());
            doc.splice_text(2, 2, "\n");
            assert_eq!(doc.paragraphs().nth(1).unwrap().runs[0].fmt.link, None);
            let mut buf = std::io::Cursor::new(Vec::new());
            ooxml::write(&doc, &mut buf).expect("docx not written");
            let mut again = ooxml::read(std::io::Cursor::new(buf.into_inner())).expect("docx not read").0;
            (again.font, again.font_latin) = (doc.font.clone(), doc.font_latin.clone());
            let line = |d: &typeset::Document| {
                let mut copy = typeset::theme::compose(d, &typeset::theme::default_theme());
                super::resolve_run_fonts(&mut copy);
                let r = copy.paragraphs().nth(1).unwrap().runs[0].clone();
                (r.font, r.size_pt, r.fmt.superscript)
            };
            assert_eq!(line(&doc), line(&again), "hint {hint}, raised {raised}");
        }
    }

    /// **A heading that names a Latin face and an East Asian face takes each
    /// for its own characters** (ECMA-376 17.3.2.26). Word's Heading 1 names
    /// `majorHAnsi` (Calibri) and `majorEastAsia`; "Heading 1 見出し1" was drawn
    /// whole in the East Asian face because the style put it on the whole run
    /// while the document was composed.
    #[test]
    fn a_heading_draws_its_latin_words_in_the_styles_latin_face() {
        let mut doc = typeset::Document::plain("Heading 1 見出し1");
        doc.font = Some("ＭＳ 明朝".into());
        doc.font_latin = Some("Cambria".into());
        let mut st = typeset::StyleInfo::default();
        st.id = "Heading1".into();
        st.name = "heading 1".into();
        st.kind = "paragraph".into();
        st.look.font = Some("ＭＳ ゴシック".into());
        st.look.font_latin = Some("Calibri".into());
        doc.styles.push(st);
        if let typeset::Block::Para(p) = &mut doc.blocks[0] {
            p.style_id = Some("Heading1".into());
        }
        let mut copy = super::compose_doc(&doc, None);
        let fonts = super::resolve_run_fonts(&mut copy);
        let typeset::Block::Para(p) = &copy.blocks[0] else { panic!("no paragraph") };
        let latin = p.runs.iter().find(|r| r.text.starts_with("Heading")).expect("no Latin piece");
        let jp = p.runs.iter().find(|r| r.text.starts_with('見')).expect("no Japanese piece");
        assert_ne!(latin.font, jp.font, "{:?}", p.runs.iter().map(|r| (&r.text, &r.font)).collect::<Vec<_>>());
        let name = latin.font.clone().unwrap_or_default();
        // Without Carlito or Calibri on the machine (a CI runner has neither),
        // the Latin piece cannot be drawn in that face; the difference from the
        // Japanese piece checked above is all that can be asserted then.
        if typeset::font::resolve("Carlito").is_none() && typeset::font::resolve("Calibri").is_none() {
            eprintln!("Carlito and Calibri are not installed; the face name is not compared");
            return;
        }
        assert!(name.starts_with("Carlito") || name.starts_with("Calibri"), "Latin face is {name}");
        assert!(fonts.iter().any(|(n, _)| *n == name), "{name} is not in the list of faces");
    }

    /// **A header run is measured in the face it is drawn in.** The run names
    /// "Cambria", which this machine draws with Caladea; the layout looked the
    /// name up in the list of faces, did not find it, and measured the text in
    /// the document's fixed-width Japanese face, so "Header text" was drawn
    /// letter-spaced. The advance of each letter must be Caladea's.
    #[test]
    fn a_header_run_is_measured_in_the_face_it_is_drawn_in() {
        let mut doc = typeset::Document::plain("Body");
        doc.font = Some("ＭＳ 明朝".into());
        doc.font_latin = Some("Cambria".into());
        let mut p = typeset::Paragraph::default();
        p.runs.push(typeset::Run { text: "Header text".into(), size_pt: Some(11.0), font: Some("Cambria".into()), fmt: Default::default() });
        doc.header.paragraphs.push(p);
        let (d, laid, fonts) = super::doc_laid(&doc, None).expect("not laid out");
        let Some((_, caladea)) = fonts.iter().find(|(n, _)| n == "Caladea") else {
            eprintln!("Caladea is not installed; nothing to compare");
            return;
        };
        let m = typeset::Metrics::new(caladea).expect("Caladea not parsed");
        let lines = super::doc_hf_lines(&d, &laid.font, &laid.sheet, laid.page).expect("no header lines")(1);
        let cells: Vec<_> = lines.iter().flat_map(|l| l.cells.iter()).filter(|c| c.ch != ' ' || true).collect();
        let text: String = cells.iter().map(|c| c.ch).collect();
        assert!(text.contains("Header text"), "{text}");
        for w in cells.windows(2) {
            let want = m.advance_mm(w[0].ch, 11.0);
            let got = w[1].x_mm - w[0].x_mm;
            assert!((got - want).abs() < 0.02, "advance of {:?} is {got} mm, Caladea's is {want} mm", w[0].ch);
        }
    }

    /// Italic letters are a stretch of their own next to upright ones of the same face, and the
    /// letters a Latin face lacks are a stretch of their own, as wide as they are drawn
    #[test]
    fn a_stretch_of_text_ends_where_the_slant_or_the_drawn_face_changes() {
        let run = |text: &str, italic: bool, font: Option<&str>| {
            let mut r = typeset::Run { text: text.into(), size_pt: Some(10.0), font: font.map(str::to_string), fmt: Default::default() };
            r.fmt.italic = italic;
            r
        };
        let texts = |runs: Vec<typeset::Run>| -> Vec<(String, bool, f32)> {
            let mut doc = typeset::Document::plain("");
            doc.blocks = vec![typeset::Block::Para(typeset::Paragraph { runs, ..Default::default() })];
            let p = super::doc_pages(&doc, None).expect("no pages");
            p.leaves[0].pieces.iter().map(|q| (q.text.clone(), q.italic, q.w_mm)).collect()
        };
        let got = texts(vec![run("立つ", false, None), run("傾く", true, None)]);
        assert_eq!(got.iter().map(|q| (q.0.as_str(), q.1)).collect::<Vec<_>>(), [("立つ", false), ("傾く", true)]);
        // A Latin face of this machine that has no kanji
        let Some(latin) = typeset::font::list().iter().find(|f| f.regular && f.latin && !f.han && typeset::font::letters_of(&f.name).is_some_and(|l| l.has('A') && !l.has('漢'))) else {
            eprintln!("no Latin face on this machine");
            return;
        };
        let got = texts(vec![run("AB漢字", false, Some(&latin.name))]);
        let kanji = got.iter().find(|q| q.0.contains('漢')).expect("the kanji");
        assert_eq!(kanji.0, "漢字", "{got:?}");
        assert!((kanji.2 - 2.0 * 10.0 * 25.4 / 72.0).abs() < 0.05, "two full widths are wanted: {got:?}");
    }

    /// **A docx's page colour reaches every page** (`w:background`, ECMA-376
    /// 17.2.1): the pages the PDF, the PNG and the code screen are made from
    /// carried no colour, so only the writer's own PDF was painted
    #[test]
    fn a_docx_page_colour_reaches_the_pages() {
        let mut doc = typeset::Document::plain("一頁目\n本文です。");
        doc.page_color = Some("FFF2CC".into());
        let mut buf = std::io::Cursor::new(Vec::new());
        ooxml::write(&doc, &mut buf).expect("docx not written");
        let xml = {
            let (d, _) = ooxml::read(std::io::Cursor::new(buf.get_ref().clone())).expect("docx not read");
            d
        };
        assert_eq!(xml.page_color.as_deref(), Some("FFF2CC"), "w:background was not read back");
        let p = super::doc_pages(&xml, None).expect("no pages");
        let want = (0xFF as f32 / 255.0, 0xF2 as f32 / 255.0, 0xCC as f32 / 255.0);
        assert!(!p.leaves.is_empty());
        for leaf in &p.leaves {
            assert_eq!(leaf.bg, Some(want), "a page without the page colour");
        }
        // A colour the caller sets wins over the document's
        let (d, laid, fonts) = super::doc_laid(&xml, None).expect("not laid out");
        let src = super::PageSource {
            doc: d,
            sheet: laid.sheet,
            page: laid.page,
            family: laid.family,
            font: laid.font.clone(),
            run_fonts: fonts[1..].to_vec(),
            bg: Some((0.0, 0.5, 1.0)),
            pagination: None,
        };
        let leaves = super::page_leaves(&src).expect("no pages");
        assert!(leaves.iter().all(|l| l.bg == Some((0.0, 0.5, 1.0))));
        // And a document without one stays white
        let plain = super::doc_pages(&typeset::Document::plain("本文"), None).expect("no pages");
        assert!(plain.leaves.iter().all(|l| l.bg.is_none()));
    }

    /// **文書から PDF が1手で出る。**
    #[test]
    fn a_document_becomes_a_pdf_in_one_step() {
        let doc = typeset::adoc::parse("= 四月の売上\n\n本文です。\n\n== まとめ\n\n終わり。\n")
            .expect("読めない");
        let mut buf = Vec::new();
        super::doc_to_pdf(&doc, None, std::io::Cursor::new(&mut buf)).expect("PDF が出ない");
        assert!(buf.starts_with(b"%PDF"), "PDF になっていない");
        assert!(buf.len() > 1000, "中身が薄すぎる: {} バイト", buf.len());
    }

    /// **本文は明朝・セリフで組む。**
    ///
    /// 書体を名乗らない文書は、同梱の既定テンプレートも書体を書かないので、
    /// 機械の既定(ゴシック・サンセリフ)に落ちていました。docx で保存した
    /// 同じ文書は明朝で出るので、**同じ文書が形式で違う顔**になっていました。
    #[test]
    fn the_body_is_set_in_a_serif_face() {
        let _lock = typeset::font::lang_lock();
        typeset::font::set_default_language("ja");
        let doc = typeset::adoc::parse("= 見本\n\n本文です。\n").expect("読めない");
        let (_sheet, _page, bytes) =
            crate::doc_to_sheet(&doc, None).expect("組めない");
        let serif = typeset::font::default_generic("ja", typeset::font::Generic::Serif)
            .expect("この機械に明朝がありません");
        let hoshii = typeset::font::load(serif).expect("読めない");
        assert_eq!(
            bytes.len(),
            hoshii.len(),
            "本文が明朝で組まれていません(選ばれたのは {} ではない何か)",
            serif.name
        );
    }

    /// 空の文書でも落ちない(紙が1枚出る)
    #[test]
    fn an_empty_document_still_makes_a_page() {
        let doc = typeset::Document::default();
        let mut buf = Vec::new();
        super::doc_to_pdf(&doc, None, std::io::Cursor::new(&mut buf)).expect("PDF が出ない");
        assert!(buf.starts_with(b"%PDF"));
    }
}

// (下の2つの説明は、関数が別の場所へ移った後に残っていた物です。
//  clippy の empty_line_after_doc_comments で見つけたので、普通の注釈にします)
// **ページごとの「先頭の段落」を出す。**
//
// docx の図形は「どの段落に留まるか」でページが決まります(紙からの mm は
// 持てても、何ページ目かは持てません)。だから、そのページに載っている
// 段落へ結び付けないと違うページに出ます。
//
// 返りは(ページ番号(0始まり)→ 段落の番号, 段落の番号 → 塊の番号)。
//
// 2026-08-29 に writer の中から出しました。画面と同じ答えを Python の
// 保存からも使うためです — **別に書くとページが食い違います**。
// **他所のソフトが作った図形を、紙の上の場所へ置き直す。**
//
// Word のテキストボックスは「この段落から下へ○mm」のような相対の位置で
// 書いてあるので、組んでみないと場所が決まりません。うちが書く図形は名前に
// ページ番号を持っているので、この道は通りません。
//
// 2026-08-30 に足しました。内閣府の告知書の窓口の欄が3つとも、紙にも画面にも
// 出ていませんでした(保存では原文のまま残っていたので、往復では気づけません)。

/// How a floating picture is turned: the `a:xfrm` of its `pic:spPr`
fn pic_turn(part: &str) -> typeset::Turn {
    part.find("<pic:spPr").map(|i| xfrm_turn(&part[i..])).unwrap_or_default()
}

/// **Opens a group (`wpg:wgp`) into one anchor per child** (2026-09-09. The
/// "consultation desk" of a Gifu notice has 6 children, and only the first
/// was drawn). A child's place is given in the `a:chOff` / `a:chExt`
/// coordinates, so it is mapped onto the group's `a:off` / `a:ext`, and each
/// child gets an anchor with its own distance (`wp:posOffset`) and size
/// (`wp:extent`). The child's content (`wps:wsp`, `pic:pic`) is kept as is.
///
/// A group sized as a share of the page or the margins (`wp14:sizeRelH` /
/// `sizeRelV`) is that size, not its `wp:extent`, so the children grow with
/// it. Word's letterhead is a Letter-sized group set to 100% of an A4 page,
/// and the header band came out 3mm shorter than Word draws it (2026-09-29).
///
/// A group inside a group composes: the inner group's `a:off` is in the
/// outer group's child coordinates, and its `a:chOff` / `a:chExt` name its
/// own. Reading only the outermost group put the two tickets of Word's
/// "Scroll banner every day card" on top of each other (2026-09-20)
fn open_group(anchor: &str, page: &typeset::PageSetup) -> Option<Vec<String>> {
    let gi = anchor.find("<wpg:wgp")?;
    let head_end = anchor.find("<a:graphic")?;
    let head = &anchor[..head_end];
    // グループの座標系
    let gp_i = anchor[gi..].find("<wpg:grpSpPr").map(|e| gi + e)?;
    let gp_e = anchor[gp_i..].find("</wpg:grpSpPr>").map(|e| gp_i + e)?;
    // a group that gives no box of its own says nothing about where its
    // children go, so the anchor is left whole
    let gp = &anchor[gp_i..gp_e];
    if xf_num(gp, "<a:ext", "cx").unwrap_or(0.0) <= 0.0
        || xf_num(gp, "<a:ext", "cy").unwrap_or(0.0) <= 0.0
    {
        return None;
    }
    // The group's real size over its `wp:extent`
    let (w_share, h_share) = ooxml::size_shares(anchor);
    let grow = |share: Option<(String, f32)>, ext: Option<f32>, tate: bool| -> f32 {
        match (share, ext.filter(|v| *v > 0.0)) {
            (Some(sh), Some(ext)) => anchor_size(Some(&sh), ext / 36000.0, page, tate) * 36000.0 / ext,
            _ => 1.0,
        }
    };
    let ax = grow(w_share, xf_num(head, "<wp:extent", "cx"), false);
    let ay = grow(h_share, xf_num(head, "<wp:extent", "cy"), true);
    // 錨の距離(EMU)。寄せ方(`wp:align`)で置いた錨は、寄せた先までの距離に
    // 直します
    let gw = xf_num(head, "<wp:extent", "cx").unwrap_or(0.0) * ax / 36000.0;
    let gh = xf_num(head, "<wp:extent", "cy").unwrap_or(0.0) * ay / 36000.0;
    let px = anchor_pos_emu(head, "positionH", gw, page, false)?;
    let py = anchor_pos_emu(head, "positionV", gh, page, true)?;
    let ne = GroupXf { ax, bx: px, ay, by: py, rot: Vec::new(), fill: String::new() };
    let xf = group_xf(&anchor[gp_i..gp_e], &ne);
    let mut leaves = Vec::new();
    group_leaves(&anchor[gp_e..], &xf, &mut leaves);
    let mut out = Vec::new();
    for ko in leaves {
        // 錨の頭の距離と大きさを子の物に書き替える。子は距離で置きます
        let mut h = head.to_string();
        for (name, v) in [("positionH", ko.x), ("positionV", ko.y)] {
            set_anchor_pos(&mut h, name, v);
        }
        if let Some(i) = h.find("<wp:extent ") {
            if let Some(e2) = h[i..].find("/>") {
                h.replace_range(
                    i..i + e2 + 2,
                    &format!(
                        r#"<wp:extent cx="{}" cy="{}"/>"#,
                        ko.w.round() as i64,
                        ko.h.round() as i64
                    ),
                );
            }
        }
        let uri = if ko.pic {
            "http://schemas.openxmlformats.org/drawingml/2006/picture"
        } else {
            "http://schemas.microsoft.com/office/word/2010/wordprocessingShape"
        };
        let xml = ko.xml;
        out.push(format!(
            "{h}<a:graphic><a:graphicData uri=\"{uri}\">{xml}</a:graphicData></a:graphic></wp:anchor></w:drawing>"
        ));
    }
    (!out.is_empty()).then_some(out)
}

/// The inside of an anchor's `<wp:positionH>` or `<wp:positionV>` (the
/// element whose name is `name`): (start, end) in `head`
fn anchor_pos_span(head: &str, name: &str) -> Option<(usize, usize)> {
    let i = head.find(&format!("<wp:{name}"))?;
    let s = head[i..].find('>')? + i + 1;
    let e = head[s..].find(&format!("</wp:{name}>"))? + s;
    Some((s, e))
}

/// **An anchor's distance from its base along one axis (EMU)**, read from
/// inside that axis's own element. A position given by alignment
/// (`wp:align`, ECMA-376 20.4.3.1) is turned into the distance it comes to
/// for a drawing `size_mm` long. The position was read from the first
/// `wp:posOffset` after `wp:positionH`, which for a group aligned to the
/// right of the page was the vertical one: every child of the background of
/// Word's thank-you card went to the right edge of the page (2026-10-17)
fn anchor_pos_emu(head: &str, name: &str, size_mm: f32, page: &typeset::PageSetup, tate: bool) -> Option<f32> {
    let (s, e) = anchor_pos_span(head, name)?;
    let naka = &head[s..e];
    let tag_text = |tag: &str| -> Option<&str> {
        let j = naka.find(tag)? + tag.len();
        naka[j..].find('<').map(|k| naka[j..j + k].trim())
    };
    if let Some(v) = tag_text("<wp:posOffset>").and_then(|v| v.parse::<f32>().ok()) {
        return Some(v);
    }
    let from = {
        let i = head.find(&format!("<wp:{name}"))?;
        let k = head[i..].find("relativeFrom=\"")? + i + 14;
        head[k..].find('"').map(|x| head[k..k + x].to_string())?
    };
    // a share of the base (`wp14:pctPosHOffset`, thousandths of a percent)
    for t in ["<wp14:pctPosHOffset>", "<wp14:pctPosVOffset>"] {
        if let Some(v) = tag_text(t).and_then(|v| v.parse::<f32>().ok()) {
            return Some(anchor_extent(&from, page, tate) * v / 100_000.0 * 36000.0);
        }
    }
    let yose = tag_text("<wp:align>")?;
    // the distance from the base's own start: the base starts at 0 here
    let moto = anchor_place_at(&from, 0.0, None, size_mm, page, tate, 0.0, false, 0.0);
    let at = anchor_place_at(&from, 0.0, Some(yose), size_mm, page, tate, 0.0, false, 0.0);
    Some((at - moto) * 36000.0)
}

/// Write `v` (EMU) as the distance of the axis `name` of an anchor head,
/// in place of whatever position the element held
fn set_anchor_pos(h: &mut String, name: &str, v: f32) {
    if let Some((s, e)) = anchor_pos_span(h, name) {
        h.replace_range(s..e, &format!("<wp:posOffset>{}</wp:posOffset>", v.round() as i64));
    }
}

/// 控えの原文を `<wp:anchor>` / `<wp:inline>` ごとに切る。1 つも無ければ原文のまま
/// (VML の `w:pict` などは読み手がそのまま見る)。グループは子ごとに開く
pub(crate) fn split_anchors(a: &str, page: &typeset::PageSetup) -> Vec<String> {
    split_anchors_z(a, page).into_iter().map(|(x, _)| x).collect()
}

/// The same, with each piece's place in the draw order.
///
/// A group draws its children in the order the file lists them, and that
/// order is the z order (ECMA-376 20.1.2.2.x). A group's children count
/// from 1 here; a drawing that is not a group's child gets 0 and keeps the
/// layer it had. Word's ticket template puts three stars after the scroll
/// picture of the same group, and the picture hid them (2026-09-20).
/// Anchors behind the text count from [`BEHIND`], and those in front of it
/// from [`pdfw::FRONT`], above the body's 0 (the body's fills and text).
pub(crate) fn split_anchors_z(a: &str, page: &typeset::PageSetup) -> Vec<(String, i32)> {
    let mut out = Vec::new();
    for x in split_anchors_1(a) {
        // An anchor behind the text (`behindDoc="1"`) goes under everything
        // the body draws, inline pictures included; every object not behind
        // the text is above every one that is (ECMA-376 Part 1 20.4.2.3,
        // behindDoc and relativeHeight). Word's restaurant brochure puts its
        // dark panels behind the text, and they hid the inline ramen photo
        // Among anchors on the same side of the text, a higher
        // `relativeHeight` is drawn above a lower one (20.4.2.3). The cover
        // of Word's business report puts its red panel above its photo, and
        // the photo hid it (2026-10-16)
        let base = if behind_doc(&x) { BEHIND } else { pdfw::FRONT } + relative_height_rank(&x) * 128;
        match open_group(&x, page) {
            Some(kora) => {
                for (i, ko) in kora.into_iter().enumerate() {
                    out.push((ko, base + i as i32 + 1));
                }
            }
            None => out.push((x, base)),
        }
    }
    out
}

/// **The page an anchoring paragraph is on**, and where that page starts
/// in sheet coordinates, for the paragraph's line at sheet `y`. The page is
/// looked up by the first line each page starts with
/// ([`Pagination::page_at`]): `offsets` overlaps the foot of the page
/// before, and a paragraph near the foot of a page that ends early at a page
/// break was taken for the next page (the cover of Word's business report,
/// 2026-10-16).
///
/// A paragraph whose line lies below the page's text area goes to the top
/// of the next page, as Word sends it. The pagination keeps an empty line on
/// the page it would run off, and the empty paragraph that anchors the page
/// 2 background of Word's thank-you card is one (2026-10-17)
fn anchor_page(pg: &Pagination, y: f32) -> (usize, f32) {
    let k = pg.page_at(y);
    let off = pg.offsets.get(k).copied().unwrap_or(0.0);
    if let (Some(p), Some(next)) = (pg.papers.get(k), pg.papers.get(k + 1)) {
        if y - off > p.height_mm - p.bottom_mm + 0.01 {
            return (k + 1, y - next.top_mm - typeset::BASE_UP_MM);
        }
    }
    (k, off)
}

/// The z an anchor behind the text starts from, far below the body's 0
const BEHIND: i32 = -1_000_000;

/// An anchor's `relativeHeight` as a small rank that keeps its order. Word
/// counts from 0x0F000000 in steps of 1024; other writers count 1, 2, 3.
/// The rank stays at 7700 or under, so 128 children of a group at each rank stay
/// clear of the side of the text the anchor is on ([`BEHIND`])
fn relative_height_rank(x: &str) -> i32 {
    let Some(i) = x.find("<wp:anchor") else { return 0 };
    let e = x[i..].find('>').map_or(x.len(), |e| i + e);
    let tag = &x[i..e];
    let Some(j) = tag.find("relativeHeight=\"") else { return 0 };
    let v = &tag[j + 16..];
    let Some(rh) = v.find('"').and_then(|k| v[..k].parse::<u64>().ok()) else { return 0 };
    // (a drawing of an odt counts up by 1 from Word's start, see `odt::anchor`)
    let rank = match rh.checked_sub(0x0F00_0000) {
        Some(d) if d < 1024 => d,
        Some(d) => 1023 + (d >> 10),
        None => rh,
    };
    rank.min(7700) as i32
}

/// **What each anchor adds to its z when others have the same height**: how many anchors of the
/// same paragraph, on the same side of the text and of the same `relativeHeight`, come before it.
/// The children of a group of an odt are such anchors, and are drawn in the order of the file, a
/// photo and a panel over it alike. `key` tells the paragraph
fn same_height_order<'a, K: std::hash::Hash + Eq>(anchors: impl Iterator<Item = (K, &'a str)>) -> Vec<i32> {
    let mut seen: std::collections::HashMap<(K, bool, i32), i32> = Default::default();
    anchors
        .map(|(key, a)| {
            if !a.contains("<wp:anchor") {
                return 0;
            }
            let n = seen.entry((key, behind_doc(a), relative_height_rank(a))).or_insert(0);
            *n += 1;
            (*n - 1).min(127)
        })
        .collect()
}

/// Is this anchor behind the text? (`wp:anchor behindDoc`, true or 1)
fn behind_doc(x: &str) -> bool {
    let Some(i) = x.find("<wp:anchor") else { return false };
    let e = x[i..].find('>').map_or(x.len(), |e| i + e);
    let tag = &x[i..e];
    tag.contains("behindDoc=\"1\"") || tag.contains("behindDoc=\"true\"")
}

/// Is this drawing a picture? A text box that has a picture in its text is not one
fn holds_picture(x: &str) -> bool {
    x.find("<pic:pic").is_some_and(|i| x.find("<wps:wsp").is_none_or(|w| i < w))
}

fn split_anchors_1(a: &str) -> Vec<String> {
    let out: Vec<String> = typeset::wrap::outer_drawings(a).into_iter().map(|r| a[r].to_string()).collect();
    if out.len() <= 1 {
        return vec![a.to_string()];
    }
    out
}

/// **錨の位置を解く**(docx の `wp:positionH` / `wp:positionV`)。
///
/// 位置は「基準(`relativeFrom`)」と「距離(`wp:posOffset`)または
/// 寄せ方(`wp:align`)」の組で書いてあります。基準ごとに原点と、
/// 寄せるときの幅が違います。ECMA-376 の `ST_RelFromH` / `ST_RelFromV` と、
/// LibreOffice の `GraphicHelpers.cxx`(`PositionHandler::lcl_attribute`)の
/// 対応がこの表です(2026-09-03 発注者「急ぎだけでやらずに全部やれ」)。
///
/// | 横の基準 | 原点 | 寄せる幅 |
/// |---|---|---|
/// | `page` | 紙の左端 | 紙の幅 |
/// | `margin` / `column` | 本文の左端 | 本文の幅 |
/// | `leftMargin` | 紙の左端 | 左の余白 |
/// | `rightMargin` | 本文の右端 | 右の余白 |
/// | `insideMargin` | 紙の左端 | 左の余白(見開きで左右が入れ替わる) |
/// | `outsideMargin` | 本文の右端 | 右の余白(同上) |
/// | `character` | 本文の左端 | 本文の幅 |
///
/// | 縦の基準 | 原点 | 寄せる幅 |
/// |---|---|---|
/// | `page` | 紙の上端 | 紙の高さ |
/// | `margin` | 本文の上端 | 本文の高さ |
/// | `topMargin` | 紙の上端 | 上の余白 |
/// | `bottomMargin` | 本文の下端 | 下の余白 |
/// | `paragraph` / `line` | その段落の上端 | 本文の高さ |
///
/// `kono` は段落の上端(mm)で、`paragraph` と `line` だけが使います。
/// `migi_page` は見開きの右の紙か(`inside` / `outside` が使います)。
fn anchor_place(
    from: &str,
    zure: f32,
    yose: Option<&str>,
    ookisa: f32,
    page: &typeset::PageSetup,
    tate: bool,
    kono: f32,
    migi_page: bool,
) -> f32 {
    anchor_place_at(from, zure, yose, ookisa, page, tate, kono, migi_page, page.left_mm)
}

/// Where a drawing `h` high stands in a box `room` high, by `wp:align` (the same as the layout's)
fn align_in(align: &str, room: f32, h: f32) -> f32 {
    match align {
        "center" => (room - h) / 2.0,
        "bottom" => room - h,
        _ => 0.0,
    }
}

/// The top of a drawing (page mm) of the anchor `a` in `sheet.anchors_at`, whose paragraph or
/// line starts at `y_para` on the page. It is [`anchor_place`] except for the rules that need what
/// the layout knows (the same numbers the layout wraps the text by):
///
/// * Word 16.0 (2026-12-11) ignores the alignment of a drawing counted from its paragraph: it
///   stands at the top of the paragraph. A drawing aligned on its line stands in the box of the
///   line that held the anchor before the text wrapped (`inside` and `outside` as `bottom`), and
///   not above the top of the body.
/// * LibreOffice 26.8.3.1 aligns on the height of the paragraph after its text wrapped, and moves
///   a drawing counted from its paragraph or line up only when it would cross the bottom edge of
///   the page (it may stand in the bottom margin).
#[allow(clippy::too_many_arguments)]
fn anchor_y(
    sheet: &typeset::Sheet,
    a: &str,
    from: &str,
    zure: f32,
    yose: Option<&str>,
    ookisa: f32,
    page: &typeset::PageSetup,
    y_para: f32,
    migi_page: bool,
) -> f32 {
    let y = match (from, yose) {
        ("paragraph", Some(al)) if sheet.odf_source => {
            let room = sheet.anchor_para_h.get(a).copied().unwrap_or(ookisa);
            // (the layout takes a drawing on the lower edge 0.03 mm up, `LINE_EDGE_MM`)
            y_para + align_in(al, room, ookisa) - if al == "bottom" { 0.03 } else { 0.0 }
        }
        ("paragraph", Some(_)) => y_para,
        ("line", Some(al)) if !sheet.odf_source && sheet.anchor_line_h.contains_key(a) => {
            let al = if matches!(al, "inside" | "outside") { "bottom" } else { al };
            // (the layout takes a drawing on the lower edge 0.03 mm up, `LINE_EDGE_MM`)
            let eps = if al == "bottom" { 0.03 } else { 0.0 };
            (y_para + align_in(al, sheet.anchor_line_h[a], ookisa) - eps).max(page.top_mm)
        }
        _ => anchor_place(from, zure, yose, ookisa, page, true, y_para, migi_page),
    };
    if sheet.odf_source && matches!(from, "paragraph" | "line") {
        y.min(page.h_mm - ookisa)
    } else {
        y
    }
}

/// The horizontal place of a drawing. On a vertical page (`w:textDirection` `tbRl`) a `column`
/// or `character` offset counts from the right edge of the anchor paragraph's column, which is
/// `kono_x`, and the drawing's left edge is that edge plus the offset (often negative).
/// ECMA-376 20.4.3.4 has no rule for `tbRl`; this follows Word as measured in its PDFs
/// (a box at offset 12.55 pt stood at the right text edge plus 12.55 pt; a box anchored in the
/// second paragraph, one line pitch left of the right edge, at that edge plus its 43.15 pt).
/// Everything else is [`anchor_place_at`].
#[allow(clippy::too_many_arguments)]
fn anchor_place_x(
    vertical_page: bool,
    from: &str,
    zure: f32,
    yose: Option<&str>,
    ookisa: f32,
    page: &typeset::PageSetup,
    kono: f32,
    migi_page: bool,
    kono_x: f32,
) -> f32 {
    if vertical_page && yose.is_none() && matches!(from, "column" | "character") {
        return kono_x + zure;
    }
    // `margin` and the rest count from the left margin; `kono_x` is the column's right edge here
    let kono_x = if vertical_page { page.left_mm } else { kono_x };
    anchor_place_at(from, zure, yose, ookisa, page, false, kono, migi_page, kono_x)
}

/// `kono_x` is where the paragraph's text starts (page mm): the left
/// margin in the body, the cell's text edge inside a table. `column` and
/// `character` count from there (2026-09-19)
#[allow(clippy::too_many_arguments)]
fn anchor_place_at(
    from: &str,
    zure: f32,
    yose: Option<&str>,
    ookisa: f32,
    page: &typeset::PageSetup,
    tate: bool,
    kono: f32,
    migi_page: bool,
    kono_x: f32,
) -> f32 {
    let (moto, haba) = if tate {
        let honbun = (page.h_mm - page.top_mm - page.bottom_mm).max(0.0);
        match from {
            "page" => (0.0, page.h_mm),
            "topMargin" => (0.0, page.top_mm),
            "bottomMargin" => (page.h_mm - page.bottom_mm, page.bottom_mm),
            // The inside margin is the top margin and the outside margin the bottom one (Word 16.0
            // puts a picture at offset 100 pt of `insideMargin` 100 pt below the top of the page)
            "insideMargin" => (0.0, page.top_mm),
            "outsideMargin" => (page.h_mm - page.bottom_mm, page.bottom_mm),
            "paragraph" | "line" => (kono, honbun),
            // "margin" と、知らない名前
            _ => (page.top_mm, honbun),
        }
    } else {
        let honbun = (page.w_mm - page.left_mm - page.right_mm).max(0.0);
        match from {
            "page" => (0.0, page.w_mm),
            "leftMargin" => (0.0, page.left_mm),
            "rightMargin" => (page.w_mm - page.right_mm, page.right_mm),
            // Word 16.0 (2026-12-11, margins not mirrored): a picture at offset 0 of `insideMargin`
            // and one of `outsideMargin` both stand at the left edge of the page, on page 1
            "insideMargin" | "outsideMargin" => (0.0, page.left_mm),
            // "margin" / "column" / "character" と、知らない名前
            _ => (kono_x, honbun),
        }
    };
    let Some(y) = yose else {
        // 寄せ方が無ければ、基準からの距離です。
        // Word moves a drawing that starts in the right margin and would stick out at the
        // page's right edge back in (Word 16.0, 2026-12-11: a 120 pt picture at `rightMargin`
        // offset 0 ends at the edge of the page)
        if !tate && from == "rightMargin" {
            return (moto + zure).min(page.w_mm - ookisa);
        }
        return moto + zure;
    };
    // 見開きの内・外は、右の紙で向きが逆になります
    let uchi = if migi_page { "right" } else { "left" };
    let soto = if migi_page { "left" } else { "right" };
    let y = match y {
        "inside" if !tate => uchi,
        "outside" if !tate => soto,
        "inside" if tate => "top",
        "outside" if tate => "bottom",
        other => other,
    };
    match y {
        "left" | "top" => moto,
        "right" | "bottom" => moto + haba - ookisa,
        "center" => moto + (haba - ookisa) / 2.0,
        _ => moto + zure,
    }
}


/// **紙や余白に対する百分率で決まる大きさ**(Word 2010 の `wp14:sizeRelH` /
/// `wp14:sizeRelV`)。`wp:extent` はそのときの控えで、こちらが本当の大きさです。
///
/// 基準は位置の側と同じ名前です([`anchor_place`] の表)。
fn anchor_size(
    pct: Option<&(String, f32)>,
    kitei: f32,
    page: &typeset::PageSetup,
    tate: bool,
) -> f32 {
    let Some((from, wari)) = pct else { return kitei };
    (anchor_extent(from, page, tate) * wari).max(0.1)
}

/// The width (or, `tate`, the height) of the base an anchored shape's size
/// or position share counts from
fn anchor_extent(from: &str, page: &typeset::PageSetup, tate: bool) -> f32 {
    if tate {
        match from {
            "page" => page.h_mm,
            "topMargin" => page.top_mm,
            "bottomMargin" => page.bottom_mm,
            _ => page.h_mm - page.top_mm - page.bottom_mm,
        }
    } else {
        match from {
            "page" => page.w_mm,
            "leftMargin" => page.left_mm,
            "rightMargin" => page.right_mm,
            _ => page.w_mm - page.left_mm - page.right_mm,
        }
    }
}

/// An anchored shape's offset from its base (mm): its share of the base
/// when it gives one (`wp14:pctPosHOffset`), else its distance
fn anchor_offset(from: &str, zure: f32, wari: Option<f32>, page: &typeset::PageSetup, tate: bool) -> f32 {
    wari.map(|w| anchor_extent(from, page, tate) * w).unwrap_or(zure)
}

/// **The fill rectangle of a stretched picture** (`a:stretch/a:fillRect`,
/// ECMA-376 20.1.8.30): each edge is an offset from the matching edge of the
/// shape's box, as a fraction of its width or height (ST_Percentage, 100000
/// is the whole; positive inset, negative outset). Returns the rectangle to
/// stretch the picture to and, when it differs from the box, the box to cut
/// it to. Word's restaurant brochure stretches its photos past their boxes
/// (`l="-31092" r="-20036"` on a 252.7 pt box gives 382.0 pt, as Word draws)
fn fill_rect(part: &str, bx: [f32; 4]) -> ([f32; 4], Option<[f32; 4]>) {
    let (at, clip) = stretch(bx, ooxml::fill_rect_of(part));
    crop(at, clip.unwrap_or(bx), ooxml::src_rect_of(part))
}

/// The rectangle the whole picture is drawn to so that the part `a:srcRect`
/// keeps (l, t, r, b) fills `at`, and the box to cut it to: `at` within the
/// shape's box `bx`
fn crop(at: [f32; 4], bx: [f32; 4], src: Option<[f32; 4]>) -> ([f32; 4], Option<[f32; 4]>) {
    let Some([l, t, r, b]) = src else {
        return (at, (at != bx).then_some(bx));
    };
    let (kw, kh) = (1.0 - l - r, 1.0 - t - b);
    if kw <= 0.0 || kh <= 0.0 {
        return (at, Some(bx));
    }
    let (w, h) = (at[2] / kw, at[3] / kh);
    let whole = [at[0] - l * w, at[1] - t * h, w, h];
    let (x0, y0) = (at[0].max(bx[0]), at[1].max(bx[1]));
    let (x1, y1) = ((at[0] + at[2]).min(bx[0] + bx[2]), (at[1] + at[3]).min(bx[1] + bx[3]));
    (whole, Some([x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0)]))
}

/// The rectangle a picture is stretched to from its box `[x, y, w, h]` (y
/// down) and the fill offsets (l, t, r, b), and the box to cut it to when
/// the two differ
pub(crate) fn stretch([x, y, w, h]: [f32; 4], fill: Option<[f32; 4]>) -> ([f32; 4], Option<[f32; 4]>) {
    match fill {
        Some([l, t, r, b]) => {
            ([x + w * l, y + h * t, w * (1.0 - l - r), h * (1.0 - t - b)], Some([x, y, w, h]))
        }
        None => ([x, y, w, h], None),
    }
}

/// Whether anything is drawn besides the lines: a floating drawing anchored in the body or in
/// a header or footer, or an inline drawing. A document with none has nothing for
/// [`anchored_pictures`], [`foreign_shapes`] and [`drawing_boxes`] to place, which they say
/// without paginating
pub fn has_drawn_extras(doc: &typeset::Document, sheet: &typeset::Sheet) -> bool {
    if !sheet.anchors_at.is_empty() || !sheet.inline_shapes.is_empty() {
        return true;
    }
    let parts = [&doc.header, &doc.footer]
        .into_iter()
        .chain(doc.first_header.iter())
        .chain(doc.first_footer.iter())
        .chain(doc.even_header.iter())
        .chain(doc.even_footer.iter());
    if parts.into_iter().any(|h| !h.anchors.is_empty()) {
        return true;
    }
    doc.sect_hf.values().any(|h| {
        [Some(&h.header), Some(&h.footer), h.first_header.as_ref(), h.first_footer.as_ref(), h.even_header.as_ref(), h.even_footer.as_ref()]
            .into_iter()
            .flatten()
            .any(|p| !p.anchors.is_empty())
    })
}

/// The floating pictures of the body and of its tables, with the drawing each belongs to
fn floating_pictures(doc: &typeset::Document) -> Vec<&typeset::InlineImage> {
    let cells = doc.tables().flat_map(|t| t.all_paragraphs());
    doc.paragraphs().chain(cells).flat_map(|p| p.images.iter()).filter(|im| im.off == usize::MAX && im.shape.is_some()).collect()
}

/// The picture of a drawing. A lone anchor comes back from `split_anchors` whole, wrapped in its
/// run, so the match is tried both ways
fn picture_of<'a>(pictures: &[&'a typeset::InlineImage], part: &str) -> Option<&'a typeset::InlineImage> {
    pictures.iter().copied().find(|im| im.shape.as_deref().is_some_and(|s| s.contains(part) || part.contains(s)))
}

/// The picture that fills the shape `part` (`a:blipFill` in `wps:spPr`, ECMA-376 20.1.8.14): it is
/// stretched to its fill rectangle and cut to the shape's outline
fn photo_fill(part: &str, bytes: &std::sync::Arc<Vec<u8>>) -> book::ShapePhoto {
    let whole = [0.0, 0.0, 1.0, 1.0];
    let (at, clip) = fill_rect(part, whole);
    book::ShapePhoto { bytes: bytes.clone(), at, clip, upright: part.contains("<a:blipFill rotWithShape=\"0\"") }
}

/// Place the floating pictures (`wp:anchor` with `wp:wrapNone`, kept by
/// the reader with `off == usize::MAX` and their anchor XML in `shape`) by
/// their anchors, into `sheet.float_images` (2026-09-20)
pub fn anchored_pictures(doc: &typeset::Document, sheet: &mut typeset::Sheet, page: typeset::PageSetup) {
    if !has_drawn_extras(doc, sheet) {
        return;
    }
    let pg = paginate_full(sheet, Paper::from_page(&page));
    anchored_pictures_pg(doc, sheet, page, &pg);
}

/// [`anchored_pictures`] with the pagination of `sheet` at `Paper::from_page(&page)` already made
pub fn anchored_pictures_pg(doc: &typeset::Document, sheet: &mut typeset::Sheet, page: typeset::PageSetup, pg: &Pagination) {
    if !has_drawn_extras(doc, sheet) {
        return;
    }
    // The page by the first line each page starts with ([`Pagination::page_at`]):
    // `offsets` overlaps the foot of the page before, and a paragraph near the
    // foot of a page that ends early at a page break was taken for the next
    // page. The cover of Word's business report anchors its red panel and
    // photo there, and they came out on page 2 (2026-10-16)
    let kami_no = |y: f32| -> (usize, f32) { anchor_page(pg, y) };
    let pictures = floating_pictures(doc);
    let mut out = Vec::new();
    let kinds = page_hf_kinds(doc, sheet, &pg.roll, page.page_fmt);
    let setups = page_setups(sheet, page, pg);
    hf_pictures(doc, pg, &kinds, &setups, &mut out);
    if pictures.is_empty() {
        sheet.float_images.extend(out);
        return;
    }
    let same = same_height_order(sheet.anchors_at.iter().map(|(a, x, y)| ((x.to_bits(), y.to_bits()), a.as_str())));
    for ((a, x_para, y_sheet), up) in sheet.anchors_at.iter().zip(same) {
        let (kami0, soko) = kami_no(*y_sheet);
        let page = setups[kami0];
        let y_para = y_sheet - soko - typeset::BASE_UP_MM - sheet.anchor_keep.get(a).copied().unwrap_or(0.0);
        let x_moto = page.left_mm + x_para;
        for (part, z) in split_anchors_z(a, &page).into_iter().map(|(x, z)| (x, z + up)) {
            // (a shape filled with a picture is drawn with the shapes, [`photo_fill`])
            if !part.contains("<wp:anchor") || !holds_picture(&part) {
                continue;
            }
            let Some(im) = picture_of(&pictures, &part) else { continue };
            let Some(f) = ooxml::foreign_shape_with(&part, &doc.theme_colors, &doc.theme_line_pt) else { continue };
            let migi = kinds.get(kami0).copied().unwrap_or_default().left_hand();
            let w_mm = anchor_size(f.w_pct.as_ref(), f.w_mm, &page, false);
            let h_mm = anchor_size(f.h_pct.as_ref(), f.h_mm, &page, true);
            let x = anchor_place_x(sheet.vertical, &f.h_from, anchor_offset(&f.h_from, f.x_mm, f.x_pct, &page, false), f.h_align.as_deref(), w_mm, &page, y_para, migi, x_moto);
            let y = anchor_y(sheet, a, &f.v_from, anchor_offset(&f.v_from, f.y_mm, f.y_pct, &page, true), f.v_align.as_deref(), h_mm, &page, y_para, migi);
            // sheet coordinates: x from the left margin, y continuous over pages
            let (at, clip) = fill_rect(&part, [x - page.left_mm, y + soko, w_mm, h_mm]);
            out.push(typeset::FloatImage {
                bytes: im.bytes.clone(), rect: at, z, clip, turn: pic_turn(&part), page: Some(kami0),
            });
        }
    }
    sheet.float_images.extend(out);
}

/// **A picture anchored in the header or the footer is drawn on every page.**
///
/// `w:headerReference` names a part that belongs to the whole section, so a
/// `wp:anchor` there repeats on each of the section's pages (ECMA-376
/// 17.10.5). The shapes of such a part were already placed by
/// [`foreign_shapes`]; a `pic:pic` was not, so the full-page picture of
/// Word's ATS resume template (`word/header11.xml`, `behindDoc="1"`,
/// `wp:extent cx="7773035" cy="10059035"`) never appeared (2026-09-21).
///
/// `wp:positionV relativeFrom="paragraph"` counts from the top of the
/// header's own first paragraph, which `w:pgMar w:header` puts below the
/// top edge of the page (ECMA-376 17.6.11); the footer's paragraph starts
/// `w:pgMar w:footer` above the bottom edge.
fn hf_pictures(
    doc: &typeset::Document,
    pg: &Pagination,
    kinds: &[HfKind],
    setups: &[typeset::PageSetup],
    out: &mut Vec<typeset::FloatImage>,
) {
    let kami_kazu = pg.offsets.len().max(1);
    // **The parts that hold pictures**, each with the section it belongs to (the key in
    // `doc.sect_hf`; `None` is the part the document itself holds) and which of its parts it is.
    // A page draws a part when it shows that part, which [`hf_part_of`] decides once for the
    // header text and the drawings alike (the first page of a section under `w:titlePg`, the
    // even pages by their printed number). With one section the parts live on the document, not
    // in `doc.sect_hf`: the full-page photo of Word's business report 7e53ee0d is a `pic:pic`
    // in the first page's header (2026-09-21)
    let mut parts: Vec<(&typeset::HeadFoot, bool, Option<usize>, HfPart)> = Vec::new();
    for (hf, footer, part) in [
        (Some(&doc.header), false, HfPart::Default), (Some(&doc.footer), true, HfPart::Default),
        (doc.first_header.as_ref(), false, HfPart::First), (doc.first_footer.as_ref(), true, HfPart::First),
        (doc.even_header.as_ref(), false, HfPart::Even), (doc.even_footer.as_ref(), true, HfPart::Even),
    ] {
        if let Some(hf) = hf {
            parts.push((hf, footer, None, part));
        }
    }
    for (key, h) in &doc.sect_hf {
        for (hf, footer, part) in [
            (Some(&h.header), false, HfPart::Default), (Some(&h.footer), true, HfPart::Default),
            (h.first_header.as_ref(), false, HfPart::First), (h.first_footer.as_ref(), true, HfPart::First),
            (h.even_header.as_ref(), false, HfPart::Even), (h.even_footer.as_ref(), true, HfPart::Even),
        ] {
            if let Some(hf) = hf {
                parts.push((hf, footer, Some(*key), part));
            }
        }
    }
    for (hf, footer, key, part_kind) in parts {
        if hf.anchors.is_empty() {
            continue;
        }
        let pictures: Vec<&typeset::InlineImage> = hf
            .paragraphs
            .iter()
            .flat_map(|p| p.images.iter())
            .filter(|im| im.off == usize::MAX && im.shape.is_some())
            .collect();
        if pictures.is_empty() {
            continue;
        }
        let page = setups[0];
        let same = same_height_order(hf.anchors.iter().enumerate().map(|(k, a)| (hf.anchor_para.get(k).copied(), a.as_str())));
        for (a, up) in hf.anchors.iter().zip(same) {
            for (part, z) in split_anchors_z(a, &page).into_iter().map(|(x, z)| (x, z + up)) {
                // (a shape filled with a picture is drawn with the shapes, [`photo_fill`])
                if !part.contains("<wp:anchor") || !holds_picture(&part) {
                    continue;
                }
                let Some(im) = picture_of(&pictures, &part) else { continue };
                let Some(f) = ooxml::foreign_shape_with(&part, &doc.theme_colors, &doc.theme_line_pt) else { continue };
                for k in 0..kami_kazu {
                    let kind = kinds.get(k).copied().unwrap_or_default();
                    if !kind.shows(key, part_kind) {
                        continue;
                    }
                    let migi = kind.left_hand();
                    let page = setups[k];
                    let kono = if footer { page.h_mm - page.footer_mm } else { page.header_mm };
                    let w_mm = anchor_size(f.w_pct.as_ref(), f.w_mm, &page, false);
                    let h_mm = anchor_size(f.h_pct.as_ref(), f.h_mm, &page, true);
                    let x = anchor_place(&f.h_from, anchor_offset(&f.h_from, f.x_mm, f.x_pct, &page, false), f.h_align.as_deref(), w_mm, &page, false, kono, migi);
                    let y = anchor_place(&f.v_from, anchor_offset(&f.v_from, f.y_mm, f.y_pct, &page, true), f.v_align.as_deref(), h_mm, &page, true, kono, migi);
                    let soko = pg.offsets.get(k).copied().unwrap_or(0.0);
                    let (at, clip) = fill_rect(&part, [x - page.left_mm, y + soko, w_mm, h_mm]);
                    out.push(typeset::FloatImage {
                        bytes: im.bytes.clone(), rect: at, z, clip, turn: pic_turn(&part), page: Some(k),
                    });
                }
            }
        }
    }
}

/// The content of a text box laid out at the inner width of the box (ECMA-376 21.1.2.1.1), and
/// how far down the text starts in the text area (0 for the top, half the room left for the
/// middle, all of it for the bottom: `a:bodyPr/@anchor`)
fn text_box_laid(
    d: &typeset::Document,
    m: &typeset::Metrics,
    base_pt: f32,
    sh: &typeset::DocShape,
    blocks: &[typeset::Block],
    num: &str,
    tot: usize,
) -> (typeset::Sheet, f32) {
    let (il, ir, it, ib) = sh.look.text_ins_mm(sh.w_mm, sh.h_mm);
    let inner_w = (sh.w_mm - il - ir).max(1.0);
    let laid = typeset::layout_text_box(blocks, m, inner_w, base_pt, Some(d), num, &tot.to_string());
    // The room the lines need, from the top of the area to the foot of the lowest line
    let used = typeset::wrap::text_box_used_mm(&laid);
    let room = (sh.h_mm - it - ib).max(0.0);
    let down = match sh.look.text_fmt.anchor {
        book::TextAnchor::Top => 0.0,
        book::TextAnchor::Middle => ((room - used) / 2.0).max(0.0),
        book::TextAnchor::Bottom => (room - used).max(0.0),
    };
    (laid, down)
}

/// **The lines of the text of a text box as the editor needs them**: the same lines the page
/// draws ([`text_box_parts`]), as a [`grid::ShapeTextLayout`] with a piece for each letter, in mm
/// from the top left corner of the box, and the text they spell: the paragraphs of the box, the
/// paragraphs of the cells of its tables included, in the order of the file, one line feed
/// between two (a line break in a paragraph is `typeset::BOX_BREAK`). A line whose place in that
/// text is not found is left out
pub fn text_box_layout(
    d: &typeset::Document,
    font: &[u8],
    sh: &typeset::DocShape,
    blocks: &[typeset::Block],
) -> Option<(grid::ShapeTextLayout, String)> {
    let run_fonts = hf_measure_fonts(d);
    let m = typeset::Metrics::with_fonts(font, &run_fonts).ok()?;
    let base_pt = d.style_pt(None).unwrap_or(d.base_pt());
    let (laid, down) = text_box_laid(d, &m, base_pt, sh, blocks, "1", 1);
    let (il, _ir, it, _ib) = sh.look.text_ins_mm(sh.w_mm, sh.h_mm);
    // Where each paragraph starts in the text: the paragraphs of the body part (by their place in
    // the text of the paragraphs that stand outside tables) and the cells (table, row, column)
    let mut text = String::new();
    let mut body_starts: Vec<(usize, usize)> = Vec::new();
    let mut cell_starts: std::collections::HashMap<(usize, usize, usize), usize> = Default::default();
    let mut body_at = 0usize;
    let mut tables = 0usize;
    let mut first = true;
    for b in blocks {
        match b {
            typeset::Block::Para(p) => {
                if !first {
                    text.push('\n');
                }
                first = false;
                let at = text.len();
                for r in &p.runs {
                    text.push_str(&r.text.replace('\n', "\u{b}"));
                }
                body_starts.push((body_at, at));
                body_at += p.runs.iter().map(|r| r.text.len()).sum::<usize>() + 1;
            }
            typeset::Block::Table(t) => {
                for (ri, row) in t.rows.iter().enumerate() {
                    for (ci, cell) in row.iter().enumerate() {
                        let mut start = None;
                        for p in &cell.paragraphs {
                            if !first {
                                text.push('\n');
                            }
                            first = false;
                            start.get_or_insert(text.len());
                            for r in &p.runs {
                                text.push_str(&r.text.replace('\n', "\u{b}"));
                            }
                        }
                        if let Some(st) = start {
                            cell_starts.insert((tables, ri, ci), st);
                        }
                    }
                }
                tables += 1;
            }
        }
    }
    let mut lines = Vec::new();
    for l in &laid.lines {
        let flat0 = match l.cell {
            Some(k) => cell_starts.get(&k).map(|s| s + l.byte0),
            None => body_starts.iter().rev().find(|(b, _)| *b <= l.byte0).map(|(b, f)| f + (l.byte0 - b)),
        };
        let Some(flat0) = flat0 else { continue };
        let body = l.body_cells();
        let Some(base_off) = body.iter().map(|c| c.off).min() else { continue };
        let base = it + down + typeset::BASE_UP_MM + l.y_mm + l.dip_mm;
        let pt = body.iter().map(|c| c.size_pt).fold(0.0f32, f32::max);
        let em = pt * 25.4 / 72.0;
        let mut segs = Vec::new();
        let mut line_text = String::new();
        for c in body {
            let at = flat0 + (c.off - base_off);
            let mut look = book::RunLook {
                bold: c.fmt.bold,
                italic: c.fmt.italic,
                underline: c.fmt.underline,
                strike: c.fmt.strike,
                size_pt: c.size_pt,
                color: c.fmt.color.clone(),
                font: c.font.clone(),
                sup: false,
                sub: false,
            };
            look.sup = c.fmt.superscript;
            look.sub = c.fmt.subscript;
            line_text.push(c.ch);
            segs.push(grid::ShapeTextSeg { byte0: at, text: c.ch.to_string(), x_mm: il + c.x_mm, w_mm: c.w_mm, look });
        }
        let Some(first_seg) = segs.first() else { continue };
        lines.push(grid::ShapeTextLine {
            byte0: flat0,
            text: line_text,
            x_mm: first_seg.x_mm,
            base_mm: base,
            w_mm: segs.iter().map(|s| s.w_mm).sum(),
            top_mm: base - em * 0.9,
            h_mm: em * 1.25,
            segs,
        });
    }
    let pt = d.base_pt();
    Some((grid::ShapeTextLayout { lines, line_mm: pt * 25.4 / 72.0 * 1.25, pt }, text))
}

/// **A text box of a file laid out and put in its place on its page**: the lines (x from the
/// left margin, y from the top of the paper, as a header's lines are) and the sheet of what
/// the cells of its tables draw. The text area is the box less the insets of
/// `a:bodyPr` (`lIns`, `tIns`, `rIns`, `bIns`, ECMA-376 21.1.2.1.1); the text starts at the top,
/// the middle or the bottom of it as `anchor` says. Lines that do not fit in the box are not
/// drawn
#[allow(clippy::too_many_arguments)]
fn text_box_parts(
    d: &typeset::Document,
    m: &typeset::Metrics,
    base_pt: f32,
    sh: &typeset::DocShape,
    blocks: &[typeset::Block],
    num: &str,
    tot: usize,
    left_mm: f32,
) -> (typeset::Sheet, Vec<typeset::Line>) {
    let (il, _ir, it, _ib) = sh.look.text_ins_mm(sh.w_mm, sh.h_mm);
    let (laid, down) = text_box_laid(d, m, base_pt, sh, blocks, num, tot);
    let (dx, dy) = (sh.x_mm + il - left_mm, sh.y_mm + it + down + typeset::BASE_UP_MM);
    let mut s = typeset::sheet_moved(laid, dx, dy);
    let bottom = sh.y_mm + sh.h_mm;
    s.lines.retain(|l| l.y_mm + l.dip_mm <= bottom + 0.01);
    s.rules.retain(|r| r.at[1].min(r.at[3]) <= bottom + 0.01);
    for r in &mut s.rules {
        r.at[1] = r.at[1].min(bottom);
        r.at[3] = r.at[3].min(bottom);
    }
    s.fills.retain(|(b, _)| b[1] < bottom);
    for (b, _) in &mut s.fills {
        b[3] = b[3].min(bottom - b[1]);
    }
    s.images.retain(|(_, b, _)| b[1] + b[3] <= bottom + 0.01);
    s.inline_shapes.retain(|(_, b, _)| b[1] + b[3] <= bottom + 0.01);
    let lines: Vec<typeset::Line> = std::mem::take(&mut s.lines)
        .into_iter()
        .map(|mut l| {
            l.from_body = false;
            l.cell = None;
            l
        })
        .collect();
    (s, lines)
}

/// **The floating drawings anchored in the text of a box**, placed on its page. What counts from
/// the page or its margins counts from the cell the anchor stands in, or from the box, as
/// LibreOffice does with a drawing that follows the text flow (measured on 26.8.3.1, 2026-12-26:
/// a picture at the top left of the "page text area" stands at the top left of its cell). `s` is the
/// sheet of the box in its place ([`text_box_parts`])
fn floats_in_box(d: &typeset::Document, s: &typeset::Sheet, blocks: &[typeset::Block], sh: &typeset::DocShape, pg: &typeset::PageSetup) -> Vec<typeset::DocShape> {
    let mut pictures: Vec<&typeset::InlineImage> = Vec::new();
    for b in blocks {
        match b {
            typeset::Block::Para(p) => pictures.extend(&p.images),
            typeset::Block::Table(t) => pictures.extend(t.all_paragraphs().into_iter().flat_map(|p| p.images.iter())),
        }
    }
    pictures.retain(|im| im.off == usize::MAX && im.shape.is_some());
    let side = |al: &str, room: f32, size: f32| align_in(if matches!(al, "right" | "outside") { "bottom" } else { al }, room, size);
    let mut out = Vec::new();
    for (a, x_para, y_sheet) in &s.anchors_at {
        let y_para = y_sheet - typeset::BASE_UP_MM;
        let cell = s
            .cell_boxes
            .iter()
            .filter(|c| (c.x_mm - 0.1..c.x_mm + c.w_mm).contains(x_para) && (c.top_mm - 0.1..c.top_mm + c.h_mm).contains(&y_para))
            .min_by(|p, q| (p.w_mm * p.h_mm).total_cmp(&(q.w_mm * q.h_mm)));
        let [x, y, w, h] = cell.map_or([sh.x_mm - pg.left_mm, sh.y_mm, sh.w_mm, sh.h_mm], |c| {
            let pad = (x_para - c.x_mm).max(0.0);
            [c.x_mm + pad, c.top_mm, c.w_mm - 2.0 * pad, c.h_mm]
        });
        for (part, z) in split_anchors_z(a, pg) {
            if !part.contains("<wp:anchor") {
                continue;
            }
            let photo = |look: &mut book::SheetShape| look.photo = picture_of(&pictures, &part).map(|im| photo_fill(&part, &im.bytes));
            let shapes = if holds_picture(&part) {
                let turn = pic_turn(&part);
                let mut look = book::SheetShape { kind: "rect".into(), rot: turn.deg, flip_h: turn.flip_h, flip_v: turn.flip_v, ..Default::default() };
                photo(&mut look);
                let f = ooxml::foreign_shape_with(&part, &d.theme_colors, &d.theme_line_pt).filter(|_| look.photo.is_some());
                f.into_iter().map(|f| ooxml::ForeignShape { look: look.clone(), txbx: None, ..f }).collect()
            } else {
                let mut fs = ooxml::foreign_shapes_in(&part, &d.theme_colors, &d.theme_line_pt);
                for f in &mut fs {
                    shape_text_style(d, &part, f.font_ref.as_deref(), &mut f.look);
                    if ooxml::shape_has_picture_fill(&part) {
                        photo(&mut f.look);
                    }
                }
                fs
            };
            for f in shapes {
                let x_mm = match f.h_align.as_deref() {
                    Some(al) => x + side(al, w, f.w_mm),
                    None if matches!(f.h_from.as_str(), "column" | "character") => x_para + f.x_mm,
                    None => x + f.x_mm,
                };
                let y_mm = match f.v_align.as_deref() {
                    Some(al) => y + side(al, h, f.h_mm),
                    None if matches!(f.v_from.as_str(), "paragraph" | "line") => y_para + f.y_mm,
                    None => y + f.y_mm,
                };
                out.push(typeset::DocShape {
                    page: sh.page, x_mm: pg.left_mm + x_mm + f.dx_mm, y_mm: y_mm + f.dy_mm, w_mm: f.w_mm, h_mm: f.h_mm,
                    z: sh.z + 1 + z.clamp(0, 127), boxed: boxed_of(d, &f), look: f.look,
                });
            }
        }
    }
    out
}

/// The faces the text boxes of a file are laid out in, as (name, bold, italic)
fn text_box_faces(d: &typeset::Document) -> Vec<(String, bool, bool)> {
    // The boxes are composed together: each little document copies the styles of the whole one,
    // and a drawing of hundreds of boxes took 130 ms, three times for every key
    let blocks: Vec<typeset::Block> = d.text_boxes.values().flat_map(|b| b.iter().cloned()).collect();
    if blocks.is_empty() {
        return Vec::new();
    }
    typeset::blocks_faces(d, &blocks)
}

/// The blocks a text box of a file draws, when the document read them
/// ([`typeset::Document::text_boxes`]): its text runs across and is not turned
fn boxed_of(d: &typeset::Document, f: &ooxml::ForeignShape) -> Option<std::sync::Arc<Vec<typeset::Block>>> {
    f.txbx.as_deref().and_then(|c| d.text_boxes.get(c)).cloned()
}

/// **A text box's paragraph takes its paragraph style, like a body one.**
///
/// `w:pStyle` inside `w:txbxContent` names a style in `styles.xml`, and the
/// style decides the size, the face, the weight, the colour, the alignment
/// and the line height the box does not decide itself (ECMA-376 17.3.1.27).
/// The reader only takes what the box writes out, so Word's ticket
/// template, whose box says nothing but `<w:pStyle w:val="Date"/>`, drew
/// "150220YY" in the document's 11pt instead of the style's 18pt bold
/// orange (2026-09-20).
///
/// The style the first `w:pStyle` of the box names applies, the same way
/// the reader takes the first `w:sz` of the box.
fn shape_text_style(doc: &typeset::Document, xml: &str, font_ref: Option<&str>, look: &mut book::SheetShape) {
    if look.text.is_none() {
        return;
    }
    let Some(i) = xml.find("<w:txbxContent>").map(|i| i + "<w:txbxContent>".len()) else {
        return;
    };
    let owari = xml[i..].find("</w:txbxContent>").map(|e| i + e).unwrap_or(xml.len());
    let naka = &xml[i..owari];
    let id = naka.find("<w:pStyle ").map(|j| &naka[j..]).and_then(|seg| {
        let e = seg.find('>')?;
        let k = seg[..e].find("w:val=\"")? + 7;
        seg[k..e].find('"').map(|x| seg[k..k + x].to_string())
    });
    // A paragraph that names no style takes the default paragraph style,
    // as in the body (ECMA-376 17.7.4.17). The page number in the header
    // box of Word's business report is 14pt from `Normal` (2026-10-16)
    let id = id.or_else(|| {
        doc.styles
            .iter()
            .chain(doc.styles_new.iter())
            .find(|s| s.default && s.kind == "paragraph")
            .map(|s| s.id.clone())
    });
    let matome = id.as_deref().and_then(|id| doc.style_matome(id));
    if let Some((lk, pl)) = &matome {
        let tf = &mut look.text_fmt;
        if tf.size_pt.is_none() {
            tf.size_pt = lk.size_pt;
        }
        if tf.font.is_none() {
            // The East Asian blocks take the style's `w:eastAsia` face,
            // the rest its `w:ascii` one (ECMA-376 17.3.2.26)
            let wabun = look
                .text
                .as_deref()
                .is_some_and(|t| typeset::font::east_asian_text(t, false));
            tf.font = if wabun { lk.font.clone() } else { latin_of_style(doc, lk.font_latin.clone(), lk.font.clone()) };
        }
        tf.bold |= lk.bold.unwrap_or(false);
        if tf.color.is_none() {
            tf.color = lk.color.clone();
        }
        if tf.line_pt.is_none() {
            tf.line_pt = pl.line_pt.map(|(v, _)| v);
        }
        if tf.align == book::HAlign::General {
            tf.align = match pl.align {
                Some(typeset::Align::Center) => book::HAlign::Center,
                Some(typeset::Align::Right) => book::HAlign::Right,
                Some(typeset::Align::Justify) => book::HAlign::Justify,
                Some(typeset::Align::Distribute) => book::HAlign::Distribute,
                _ => book::HAlign::General,
            };
        }
    }
    // Nothing in the style chain names a face: ASCII text takes the
    // document's Latin default, East Asian text the document's own
    if look.text_fmt.font.is_none() {
        let wabun = look
            .text
            .as_deref()
            .is_some_and(|t| typeset::font::east_asian_text(t, false));
        look.text_fmt.font = if wabun { None } else { doc.font_latin.clone() };
    }
    // The document default (`w:docDefaults/w:pPrDefault/w:jc`) is the last
    // layer, as it is for a body paragraph
    if look.text_fmt.align == book::HAlign::General {
        look.text_fmt.align = match doc.align {
            Some(typeset::Align::Center) => book::HAlign::Center,
            Some(typeset::Align::Right) => book::HAlign::Right,
            Some(typeset::Align::Justify) => book::HAlign::Justify,
            Some(typeset::Align::Distribute) => book::HAlign::Distribute,
            _ => book::HAlign::General,
        };
    }
    // **Text that names no colour takes the shape style's font colour**
    // (`wps:style/a:fontRef`, ECMA-376 20.1.4.1.17). Word draws the text of
    // the shapes it inserts in `lt1`, white: the page number in the header
    // box of its business report and the label in a circle of its event
    // brochure, which we drew black (2026-10-16)
    if look.text_fmt.color.is_none() {
        look.text_fmt.color = font_ref.map(str::to_string);
    }
}

/// The Latin face of text in a shape: the style chain's `w:ascii`, then
/// the document's own Latin default (`w:docDefaults`, or the theme face it
/// names), and only then the East Asian face, which ASCII text never takes
/// when a Latin face exists (ECMA-376 17.3.2.26, 17.7.2). The page number in
/// the header box of Word's business report was drawn in the substitute of
/// MS Mincho, the `w:eastAsia` default, where Word draws Microsoft Sans
/// Serif (2026-10-17)
fn latin_of_style(doc: &typeset::Document, latin: Option<String>, ea: Option<String>) -> Option<String> {
    latin.or_else(|| doc.font_latin.clone()).or(ea)
}

/// The display copies of the floating SmartArt of the document (made by the reader from the
/// drawing parts Word saved; see `ooxml::diagram_display`), body and table cells
fn diagram_copies(doc: &typeset::Document) -> Vec<&str> {
    let mut paras: Vec<&typeset::Paragraph> = doc.paragraphs().collect();
    for t in doc.tables() {
        paras.extend(t.all_paragraphs());
    }
    paras
        .into_iter()
        .flat_map(|p| p.images.iter())
        .filter(|im| im.off == usize::MAX)
        .filter_map(|im| im.shape.as_deref())
        .filter(|s| s.contains("name=\"jodiagram:"))
        .collect()
}

/// What a header or footer paragraph's style gives it: its size, and its spacing and
/// line spacing with `w:basedOn` followed and the document defaults
/// (`w:docDefaults/w:pPrDefault`) under them. A paragraph that names no style takes the
/// default paragraph style.
fn hf_style_fn(d: &typeset::Document) -> impl Fn(Option<&str>) -> typeset::HfStyle + '_ {
    let kitei_id = d
        .styles
        .iter()
        .chain(d.styles_new.iter())
        .find(|s| s.default && s.kind == "paragraph")
        .map(|s| s.id.clone());
    move |id: Option<&str>| {
        let mut para = id
            .or(kitei_id.as_deref())
            .and_then(|i| d.style_matome(i))
            .map(|(_, pl)| pl)
            .unwrap_or_default();
        para.space_after_pt = para.space_after_pt.or(d.space_after_pt);
        if para.line_spacing.is_none() && para.line_pt.is_none() {
            para.line_spacing = d.line_spacing;
        }
        typeset::HfStyle { size_pt: d.style_pt(id), para, odf: d.odf_source, odf_below: d.odf_space_below_header() }
    }
}

/// The height (mm) of the first `n` paragraphs of a header part: where its `n`-th paragraph
/// starts below the first one. A shape anchored `relativeFrom="paragraph"` counts from its own
/// paragraph (ECMA-376 20.4.2.11 `wp:positionV`), so the paragraphs above it push it down.
fn hf_paras_above_mm(doc: &typeset::Document, hf: &typeset::HeadFoot, n: usize) -> f32 {
    if n == 0 {
        return 0.0;
    }
    let mut cut = hf.clone();
    if cut.blocks.is_empty() {
        cut.paragraphs.truncate(n);
    } else {
        let mut seen = 0;
        let mut keep = 0;
        for (i, b) in cut.blocks.iter().enumerate() {
            if matches!(b, typeset::Block::Para(_)) {
                if seen == n {
                    break;
                }
                seen += 1;
            }
            keep = i + 1;
        }
        cut.blocks.truncate(keep);
    }
    if cut.paragraphs.is_empty() && cut.blocks.is_empty() {
        return 0.0;
    }
    // Measure with no margin, no header distance and no gap: what is left is the height
    let pg = typeset::PageSetup { top_mm: 0.0, header_mm: 0.0, header_gap_mm: 0.0, top_fixed: false, ..Default::default() };
    let base_pt = doc.style_pt(None).unwrap_or(doc.base_pt());
    let _rules = typeset::font::line_rules(doc);
    typeset::hf_push_mm(&cut, &pg, doc.font.as_deref(), doc.font_latin.as_deref(), base_pt, false, &hf_style_fn(doc))
}

pub fn foreign_shapes(
    doc: &typeset::Document,
    sheet: &typeset::Sheet,
    page: typeset::PageSetup,
) -> Vec<typeset::DocShape> {
    if !has_drawn_extras(doc, sheet) {
        return Vec::new();
    }
    let pg = paginate_full(sheet, Paper::from_page(&page));
    foreign_shapes_pg(doc, sheet, page, &pg)
}

/// [`foreign_shapes`] with the pagination of `sheet` at `Paper::from_page(&page)` already made
pub fn foreign_shapes_pg(
    doc: &typeset::Document,
    sheet: &typeset::Sheet,
    page: typeset::PageSetup,
    pg: &Pagination,
) -> Vec<typeset::DocShape> {
    if !has_drawn_extras(doc, sheet) {
        return Vec::new();
    }
    let mut out: Vec<typeset::DocShape> = Vec::new();
    let kami_kazu = pg.offsets.len().max(1);
    // the page a sheet y falls on, and where that page starts
    // The page by the first line each page starts with ([`Pagination::page_at`]):
    // `offsets` overlaps the foot of the page before, and a paragraph near the
    // foot of a page that ends early at a page break was taken for the next
    // page. The cover of Word's business report anchors its red panel and
    // photo there, and they came out on page 2 (2026-10-16)
    let kami_no = |y: f32| -> (usize, f32) { anchor_page(pg, y) };
    // **A section's own header and footer carry shapes too** (`w:sectPr`
    // `w:headerReference` / `w:footerReference`, ECMA-376 17.10.5). A file
    // whose only section names them leaves `doc.header` empty and fills
    // `doc.sect_hf`, and the shapes there were never drawn: the yellow bars
    // of Word's business report template 15d030a7 are a `wps:wsp` in
    // `word/header2.xml` and one in `word/footer1.xml` (2026-09-21)
    //
    // **`relativeFrom="paragraph"` counts from that part's own paragraph.**
    // A header's first paragraph starts `w:pgMar w:header` below the top of
    // the page and a footer's `w:pgMar w:footer` above the bottom
    // (ECMA-376 17.6.11), not at the body's top margin. The top bar of
    // 15d030a7 says -20.9pt and Word draws it at 0.70pt, which is
    // 21.6 - 20.9; measuring from the body margin put it at 195.10pt
    //
    // **The first page's own header and footer** (`w:headerReference
    // w:type="first"`, `w:titlePg`) belong to the document itself when the
    // file has one section, and `doc.sect_hf` is then empty. Word's
    // business report 7e53ee0d keeps its full-page photo in that header
    // and its teal band in that footer, and we drew neither (2026-09-21).
    // A first-page part is drawn on the first page alone, and the default
    // parts leave the first page to it.
    //
    // Each anchor comes with the section its part belongs to (`None`: the part the document
    // holds) and which part it is; a page draws the parts it shows ([`HfKind::shows`])
    let kinds = page_hf_kinds(doc, sheet, &pg.roll, page.page_fmt);
    // (the place of its paragraph: below the top of the header, or the foot of the page)
    let setups = page_setups(sheet, page, pg);
    let mut hf_anchors: Vec<(&String, Option<f32>, Option<usize>, HfPart, &typeset::HeadFoot)> = Vec::new();
    for (hf, footer, part) in [
        (Some(&doc.header), false, HfPart::Default), (Some(&doc.footer), true, HfPart::Default),
        (doc.first_header.as_ref(), false, HfPart::First), (doc.first_footer.as_ref(), true, HfPart::First),
        (doc.even_header.as_ref(), false, HfPart::Even), (doc.even_footer.as_ref(), true, HfPart::Even),
    ] {
        if let Some(hf) = hf {
            hf_anchors.extend(hf.anchors.iter().enumerate().map(|(k, a)| {
                (a, (!footer).then(|| hf_paras_above_mm(doc, hf, hf.anchor_para.get(k).copied().unwrap_or(0))), None, part, hf)
            }));
        }
    }
    for (key, h) in &doc.sect_hf {
        for (hf, footer, part) in [
            (Some(&h.header), false, HfPart::Default), (Some(&h.footer), true, HfPart::Default),
            (h.first_header.as_ref(), false, HfPart::First), (h.first_footer.as_ref(), true, HfPart::First),
            (h.even_header.as_ref(), false, HfPart::Even), (h.even_footer.as_ref(), true, HfPart::Even),
        ] {
            if let Some(hf) = hf {
                hf_anchors.extend(hf.anchors.iter().enumerate().map(|(k, a)| {
                    (a, (!footer).then(|| hf_paras_above_mm(doc, hf, hf.anchor_para.get(k).copied().unwrap_or(0))), Some(*key), part, hf)
                }));
            }
        }
    }
    // The printed number of the first page (a box with a page number is as wide as the number)
    let first_number = doc.page_start.map_or(1, |n| n.max(1) as usize);
    // Each drawing of a header keeps the z of its place in the file (a group's children
    // are drawn in order, so a later fill covers an earlier outline)
    let same = same_height_order(hf_anchors.iter().map(|(a, _, _, _, hf)| {
        let k = hf.anchors.iter().position(|x| std::ptr::eq(x, *a));
        ((std::ptr::from_ref(*hf), k.and_then(|k| hf.anchor_para.get(k).copied())), a.as_str())
    }));
    for (a, z_hf, above, key, part_kind, hf) in hf_anchors
        .into_iter()
        .zip(same)
        .flat_map(|((a, y0, key, part, hf), up)| split_anchors_z(a, &page).into_iter().map(move |(s, z)| (s, z + up, y0, key, part, hf)))
    {
        // (a drawing in the line of a header is placed by the layout of the header, `leaves_of`)
        if a.contains("<wp:inline") && !a.contains("<wp:anchor") {
            continue;
        }
        for mut f in ooxml::foreign_shapes_in(&a, &doc.theme_colors, &doc.theme_line_pt) {
            shape_text_style(doc, &a, f.font_ref.as_deref(), &mut f.look);
            if ooxml::shape_has_picture_fill(&a) {
                let pictures: Vec<&typeset::InlineImage> = hf.paragraphs.iter().flat_map(|p| p.images.iter()).filter(|im| im.off == usize::MAX).collect();
                f.look.photo = picture_of(&pictures, &a).map(|im| photo_fill(&a, &im.bytes));
            }
            for k in 0..kami_kazu {
                let kind = kinds.get(k).copied().unwrap_or_default();
                if !kind.shows(key, part_kind) {
                    continue;
                }
                let migi = kind.left_hand();
                let page = setups[k];
                let y_para = above.map_or(page.h_mm - page.footer_mm, |a| page.header_mm + a);
                let grown = sheet.box_sizes.get(&a);
                let w_mm = grown.and_then(|g| g.width_on(k + first_number)).unwrap_or_else(|| anchor_size(f.w_pct.as_ref(), f.w_mm, &page, false));
                let h_mm = grown.map_or_else(|| anchor_size(f.h_pct.as_ref(), f.h_mm, &page, true), |g| g.h_mm);
                let x = anchor_place(&f.h_from, anchor_offset(&f.h_from, f.x_mm, f.x_pct, &page, false), f.h_align.as_deref(),
                                     w_mm, &page, false, y_para, migi);
                let y = anchor_place(&f.v_from, anchor_offset(&f.v_from, f.y_mm, f.y_pct, &page, true), f.v_align.as_deref(),
                                     h_mm, &page, true, y_para, migi);
                out.push(typeset::DocShape {
                    page: k,
                    x_mm: x + f.dx_mm,
                    y_mm: y + f.dy_mm,
                    w_mm,
                    h_mm,
                    look: f.look.clone(),
                    z: z_hf,
                    boxed: boxed_of(doc, &f),
                });
            }
        }
    }
    // Floating drawings of the body and of table cells, from where the
    // layout put their paragraphs. Until 2026-09-19 only body paragraphs
    // were found (by byte offset), so a band anchored in a table cell,
    // as in Word's resume template, never appeared
    let diagrams = diagram_copies(doc);
    let pictures = floating_pictures(doc);
    let same = same_height_order(sheet.anchors_at.iter().map(|(a, x, y)| ((x.to_bits(), y.to_bits()), a.as_str())));
    for ((a, x_para, y_sheet), up) in sheet.anchors_at.iter().zip(same) {
        let (kami0, soko) = kami_no(*y_sheet);
        // (the margins of the page the paragraph is on: a section can have others)
        let page = setups[kami0];
        // `paragraph` counts from the top of the paragraph's first line
        // box; the recorded y is BASE_UP_MM below that (the line's y_mm)
        let y_para = y_sheet - soko - typeset::BASE_UP_MM - sheet.anchor_keep.get(a).copied().unwrap_or(0.0);
        let x_moto = page.left_mm + x_para;
        // A floating SmartArt is drawn from the shapes Word laid out: its graphic is
        // swapped for the group of shapes the reader made from the drawing part
        // Text art Word saved as a VML `w:pict` is drawn as plain letters from a display copy
        let swapped = ooxml::diagram_swap(a, &diagrams).or_else(|| ooxml::vml_text_art(a));
        for (part, z) in split_anchors_z(swapped.as_deref().unwrap_or(a), &page).into_iter().map(|(x, z)| (x, z + up)) {
            // an inline drawing is placed by the layout itself (a lone one
            // comes back whole from split_anchors, wrapped in its run)
            if (part.contains("<wp:inline") && !part.contains("<wp:anchor")) || holds_picture(&part) {
                continue; // a floating picture is placed by `anchored_pictures`
            }
            for mut f in ooxml::foreign_shapes_in(&part, &doc.theme_colors, &doc.theme_line_pt) {
                shape_text_style(doc, &part, f.font_ref.as_deref(), &mut f.look);
                if ooxml::shape_has_picture_fill(&part) {
                    f.look.photo = picture_of(&pictures, &part).map(|im| photo_fill(&part, &im.bytes));
                }
                if f.look.text_fmt.font.is_none() {
                    f.look.text_fmt.font = doc.font.clone();
                }
                let at_least_zero = part.contains("w:line=\"0\" w:lineRule=\"atLeast\"");
                if f.look.text_fmt.line_pt.is_none()
                    && page.line_pitch_pt > 0.0
                    && !doc.odf_source
                    && !at_least_zero
                    && !part.contains("<w:snapToGrid w:val=\"0\"")
                    && !part.contains("<w:snapToGrid w:val=\"false\"")
                {
                    let pt = f.look.text_fmt.size_pt.unwrap_or(doc.base_pt());
                    // A column of upright text in a vertical section is as wide as Yu Mincho's vertical
                    // line (1.714 em, whatever the face asked for: Word's fallback for a face it lacks),
                    // rounded up to whole grid pitches (wpst0000, Word 365 2026-12-16: 18, 24, 26, 32
                    // and 54 pt columns of 2, 3, 3, 3 and 6 pitches of 18.35 pt)
                    let em = if f.look.text_fmt.upright && sheet.vertical {
                        1.714
                    } else {
                        typeset::font::okuri_em(f.look.text_fmt.font.as_deref()).unwrap_or(1.292)
                    };
                    let sizen = pt * em * 25.4 / 72.0;
                    let masu = typeset::grid_up(sizen, page.line_pitch_pt);
                    f.look.text_fmt.line_pt = Some(masu * 72.0 / 25.4);
                    // (upright text runs its lines down the box: the extra pitch is across, not a top inset)
                    if !f.look.text_fmt.upright {
                        f.look.text_fmt.ins_mm.2 += (masu - sizen) / 2.0;
                    }
                }
                let migi = kinds.get(kami0).copied().unwrap_or_default().left_hand();
                let grown = sheet.box_sizes.get(a);
                let w_mm = grown.and_then(|g| g.width_on(kami0 + first_number)).unwrap_or_else(|| anchor_size(f.w_pct.as_ref(), f.w_mm, &page, false));
                let h_mm = grown.map_or_else(|| anchor_size(f.h_pct.as_ref(), f.h_mm, &page, true), |g| g.h_mm);
                let x = anchor_place_x(sheet.vertical, &f.h_from, anchor_offset(&f.h_from, f.x_mm, f.x_pct, &page, false), f.h_align.as_deref(),
                                       w_mm, &page, y_para, migi, x_moto) + f.dx_mm;
                let y = anchor_y(sheet, a, &f.v_from, anchor_offset(&f.v_from, f.y_mm, f.y_pct, &page, true), f.v_align.as_deref(),
                                     h_mm, &page, y_para, migi) + f.dy_mm;
                // A shape that starts below the page goes to the next one; a
                // page-high band that merely runs past the bottom stays and
                // is clipped, as Word does (2026-09-19).
                //
                // **A floating drawing never adds a page.** It can move onto
                // a page the text already made; past the last one it is held
                // at the bottom of that page. Word's ticket template anchors
                // a text box 494pt under the last paragraph, and opening a
                // third page for it made 3 pages where Word has 2
                // (2026-09-20)
                let (kami, y, _) = carry_over(&setups, kami0, y, h_mm);
                let boxed = boxed_of(doc, &f);
                out.push(typeset::DocShape {
                    page: kami,
                    x_mm: x,
                    y_mm: y,
                    w_mm,
                    h_mm,
                    look: f.look,
                    z,
                    boxed,
                });
            }
        }
    }
    // Drawn shapes in the line (rules under headings), placed by the layout.
    // Every child of an inline group is drawn inside the box the layout gave
    // the group. Only the first child was drawn before, and the envelope icon
    // of Word's letterhead (a group of two shapes) showed only its flap
    // (2026-09-29)
    for shape in &sheet.inline_shapes {
        let (kami, soko) = kami_no(shape.1[1]);
        out.extend(inline_shape_parts(doc, shape, &setups[kami], kami, soko));
    }
    out
}

/// **Where a drawing that stands on a paragraph is drawn**: a `wp:anchor` of the body or of a
/// table cell, a picture, a text box or a shape (the drawings of [`typeset::Document::drawings`]).
/// The screen picks, drags and deletes drawings by these boxes.
#[derive(Debug, Clone, PartialEq)]
pub struct DrawingBox {
    /// What the box is of: for [`BoxKind::Inline`] the box is in the coordinates of the sheet
    /// (x from the text area, y from the top of the roll) and the fields about the page and
    /// the origin are 0
    pub kind: BoxKind,
    /// The number of the drawing in [`typeset::Document::drawings`] (of
    /// [`typeset::Document::inline_drawings`] for an inline one)
    pub index: usize,
    /// The page it is on (from 0), and its place on that page (mm from the top left of the paper)
    pub page: usize,
    pub x_mm: f32,
    pub y_mm: f32,
    pub w_mm: f32,
    pub h_mm: f32,
    /// Where the box would stand with an offset of 0 and no alignment (the same page, mm): the
    /// origin its offset counts from. A new offset that puts the box at `x` is `x - origin_x_mm`
    pub origin_x_mm: f32,
    pub origin_y_mm: f32,
    /// It stands behind the text (`behindDoc`): a click on it picks the text, not the drawing
    pub behind: bool,
}

/// What a [`DrawingBox`] is the box of
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BoxKind {
    /// A drawing anchored to a paragraph (`wp:anchor`)
    #[default]
    Anchor,
    /// A picture or a drawing that stands in the line (`wp:inline`, a character of the text)
    Inline,
    /// The `n`-th shape of a group (`wpg:wgp`); the number of the box is the group's. It stands
    /// on the page like its group does
    Child(usize),
    /// A drawing of the header (`false`) or the footer (`true`) on the given page; the number
    /// of the box is that of its anchor among the anchors of the part
    HeadFoot(bool, usize),
}

/// The boxes of the drawings of the header or the footer that is edited, on each of the `pages`
/// pages that show it (the first page shows its own part when the document has one). The
/// drawings stand on every page, so there is a box on each. Only the default part of a document
/// of one section is given: with sections, the parts of the sections are not
pub fn hf_drawing_boxes(doc: &typeset::Document, setups: &[typeset::PageSetup], kinds: &[HfKind], footer: bool) -> Vec<DrawingBox> {
    if !doc.sect_hf.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (index, info) in doc.hf_drawings(footer) {
        let _ = info;
        let a = if footer { &doc.footer.anchors[index] } else { &doc.header.anchors[index] };
        let Some(f) = ooxml::foreign_shape_with(a, &doc.theme_colors, &doc.theme_line_pt) else { continue };
        for k in 0..kinds.len().max(1) {
            // The first page and the even pages have parts of their own, and the default part is
            // not drawn on them
            let kind = kinds.get(k).copied().unwrap_or_default();
            if kind.part != HfPart::Default {
                continue;
            }
            let migi = kind.left_hand();
            let Some(page) = setups.get(k).or(setups.last()).copied() else { continue };
            let y_para = if footer { page.h_mm - page.footer_mm } else { page.header_mm };
            let w_mm = anchor_size(f.w_pct.as_ref(), f.w_mm, &page, false);
            let h_mm = anchor_size(f.h_pct.as_ref(), f.h_mm, &page, true);
            let x = anchor_place(&f.h_from, anchor_offset(&f.h_from, f.x_mm, f.x_pct, &page, false), f.h_align.as_deref(), w_mm, &page, false, y_para, migi);
            let y = anchor_place(&f.v_from, anchor_offset(&f.v_from, f.y_mm, f.y_pct, &page, true), f.v_align.as_deref(), h_mm, &page, true, y_para, migi);
            let ox = anchor_place(&f.h_from, 0.0, None, w_mm, &page, false, y_para, migi);
            let oy = anchor_place(&f.v_from, 0.0, None, h_mm, &page, true, y_para, migi);
            out.push(DrawingBox { kind: BoxKind::HeadFoot(footer, k), index, page: k, x_mm: x, y_mm: y, w_mm, h_mm, origin_x_mm: ox, origin_y_mm: oy, behind: behind_doc(a) });
        }
    }
    out
}

/// The boxes of the inline drawings (pictures, shapes and groups that stand in the line), from
/// where the layout put them: x from the text area, y from the top of the roll, as the sheet
/// has them. The number is that of [`typeset::Document::inline_drawings`]. One the layout did
/// not place has no box
pub fn inline_boxes(doc: &typeset::Document, sheet: &typeset::Sheet) -> Vec<DrawingBox> {
    let mut used_img = vec![false; sheet.images.len()];
    let mut used_shape = vec![false; sheet.inline_shapes.len()];
    let mut out = Vec::new();
    for (index, info) in doc.inline_drawings().into_iter().enumerate() {
        let r = match &info.shape {
            Some(xml) => (0..sheet.inline_shapes.len()).find(|&k| !used_shape[k] && sheet.inline_shapes[k].0 == *xml).map(|k| {
                used_shape[k] = true;
                sheet.inline_shapes[k].1
            }),
            None => (0..sheet.images.len()).find(|&k| !used_img[k] && std::sync::Arc::ptr_eq(&sheet.images[k].0, &info.bytes)).map(|k| {
                used_img[k] = true;
                let (_, [x, y, w, h], fill) = sheet.images[k];
                // A picture that is cut at the edge of its cell has its whole width here: the
                // frame is what a handle changes, and the shown part has other proportions
                let cut = fill.is_some_and(|f| f[2] < 0.0) && (h - info.h_mm).abs() < 0.01 && w < info.w_mm;
                [x, y, if cut { info.w_mm } else { w }, h]
            }),
        };
        let Some([x, y, w, h]) = r else { continue };
        out.push(DrawingBox { kind: BoxKind::Inline, index, page: 0, x_mm: x, y_mm: y, w_mm: w, h_mm: h, origin_x_mm: 0.0, origin_y_mm: 0.0, behind: false });
    }
    out
}

/// The boxes of the drawings of the body, in the order of [`typeset::Document::drawings`]. A
/// drawing that is not drawn (its paragraph is not on a page, a shape the reader cannot size)
/// has no box
pub fn drawing_boxes(doc: &typeset::Document, sheet: &typeset::Sheet, page: typeset::PageSetup) -> Vec<DrawingBox> {
    if sheet.anchors_at.is_empty() {
        return Vec::new();
    }
    drawing_boxes_pg(doc, sheet, page, &paginate_full(sheet, Paper::from_page(&page)))
}

/// [`drawing_boxes`] with the pagination of `sheet` already made
pub fn drawing_boxes_pg(doc: &typeset::Document, sheet: &typeset::Sheet, page: typeset::PageSetup, pg: &Pagination) -> Vec<DrawingBox> {
    let kinds = page_hf_kinds(doc, sheet, &pg.roll, page.page_fmt);
    let setups = page_setups(sheet, page, pg);
    let mine = doc.drawing_anchors();
    let mut taken = vec![false; mine.len()];
    let mut out = Vec::new();
    for (a, x_para, y_sheet) in &sheet.anchors_at {
        let Some(index) = (0..mine.len()).find(|&i| !taken[i] && mine[i] == *a) else { continue };
        taken[index] = true;
        let (kami0, soko) = anchor_page(pg, *y_sheet);
        let page = setups[kami0];
        let y_para = y_sheet - soko - typeset::BASE_UP_MM - sheet.anchor_keep.get(a).copied().unwrap_or(0.0);
        let x_moto = page.left_mm + x_para;
        let Some(f) = ooxml::foreign_shape_with(a, &doc.theme_colors, &doc.theme_line_pt) else { continue };
        let migi = kinds.get(kami0).copied().unwrap_or_default().left_hand();
        let grown = sheet.box_sizes.get(a);
        let w_mm = grown.and_then(|g| g.width_on(kami0 + 1)).unwrap_or_else(|| anchor_size(f.w_pct.as_ref(), f.w_mm, &page, false));
        let h_mm = grown.map_or_else(|| anchor_size(f.h_pct.as_ref(), f.h_mm, &page, true), |g| g.h_mm);
        let x_off = anchor_offset(&f.h_from, f.x_mm, f.x_pct, &page, false);
        let y_off = anchor_offset(&f.v_from, f.y_mm, f.y_pct, &page, true);
        let x = anchor_place_x(sheet.vertical, &f.h_from, x_off, f.h_align.as_deref(), w_mm, &page, y_para, migi, x_moto);
        let y = anchor_y(sheet, a, &f.v_from, y_off, f.v_align.as_deref(), h_mm, &page, y_para, migi);
        let ox = anchor_place_x(sheet.vertical, &f.h_from, 0.0, None, w_mm, &page, y_para, migi, x_moto);
        let oy = anchor_place(&f.v_from, 0.0, None, h_mm, &page, true, y_para, migi);
        // The same carrying over to the next page as the shapes get ([`foreign_shapes`])
        // (when the box is held on the last page, the offsets still count from the same place, or a
        // drawing that was moved would be held where it was)
        let (kami, y_there, held) = carry_over(&setups, kami0, y, h_mm);
        let oy = if held { oy - carried(&setups, kami0, kami) } else { oy + y_there - y };
        let y = y_there;
        out.push(DrawingBox { kind: BoxKind::Anchor, index, page: kami, x_mm: x, y_mm: y, w_mm, h_mm, origin_x_mm: ox, origin_y_mm: oy, behind: behind_doc(a) });
    }
    out.sort_by_key(|b| b.index);
    out
}

/// The shapes of an inline drawing (a rule under a heading, an inline
/// group) placed in the box `[x, top, w, h]` the layout gave it, on page
/// `kami` whose sheet y starts at `soko`
fn inline_shape_parts(
    doc: &typeset::Document,
    (xml, [x, top, w, h], pictures): &typeset::InlineShape,
    page: &typeset::PageSetup,
    kami: usize,
    soko: f32,
) -> Vec<typeset::DocShape> {
    let (x, top, w, h) = (*x, *top, *w, *h);
    let mut out = Vec::new();
    // The pictures of the drawing, in the order of the file
    let mut pictures = pictures.iter();
    // One of them on its own, in the box the reader gave it
    let mut plain: Vec<(usize, typeset::DocShape)> = Vec::new();
    let mut put = |k: usize, (bytes, [fx, fy, fw, fh]): &(std::sync::Arc<Vec<u8>>, [f32; 4]), part: Option<&str>| {
        let turn = part.map(pic_turn).unwrap_or_default();
        let photo = match part {
            Some(part) => photo_fill(part, bytes),
            None => book::ShapePhoto { bytes: bytes.clone(), at: [0.0, 0.0, 1.0, 1.0], clip: None, upright: false },
        };
        let look = book::SheetShape {
            kind: "rect".into(), photo: Some(photo), rot: turn.deg, flip_h: turn.flip_h, flip_v: turn.flip_v, ..Default::default()
        };
        plain.push((k, typeset::DocShape {
            page: kami, x_mm: page.left_mm + x + fx * w, y_mm: top - soko + fy * h, w_mm: fw * w, h_mm: fh * h, look, z: 0, boxed: None,
        }));
    };
    // The shapes of a group are read as those of a floating one, from an anchor at the corner of
    // the box: with the groups in it, their turns and their flips
    let zero = |n: &str| format!(r#"<wp:position{n} relativeFrom="page"><wp:posOffset>0</wp:posOffset></wp:position{n}>"#);
    let opened = xml
        .find("<wp:inline")
        .filter(|_| xml.contains("<wpg:wgp"))
        .and_then(|i| xml[i..].find('>').map(|e| (i, i + e + 1)))
        .and_then(|(i, e)| open_group(&format!("{}<wp:anchor>{}{}{}", &xml[..i], zero("H"), zero("V"), &xml[e..]), page));
    let mut kora = Vec::new();
    match &opened {
        Some(parts) => {
            for (k, part) in parts.iter().enumerate() {
                if !part.contains("<wps:wsp") {
                    if let Some(p) = part.contains("<pic:pic").then(|| pictures.next()).flatten() {
                        put(k, p, Some(part));
                    }
                    continue;
                }
                let fill = ooxml::shape_has_picture_fill(part).then(|| pictures.next()).flatten();
                // (the pictures in the text of a shape come out as pictures of the group in a
                // docx; the ones of an odt stay in the text)
                if fill.is_none() {
                    let inner = part.split("<pic:pic").skip(1).filter(|p| !p.contains("r:embed=\"rIdodt")).count();
                    pictures.by_ref().take(inner).for_each(|p| put(k, p, None));
                }
                let Some(mut f) = ooxml::foreign_shape_with(part, &doc.theme_colors, &doc.theme_line_pt) else { continue };
                shape_text_style(doc, part, f.font_ref.as_deref(), &mut f.look);
                (f.dx_mm, f.dy_mm) = (f.x_mm, f.y_mm);
                f.look.photo = fill.map(|(bytes, _)| photo_fill(part, bytes));
                kora.push((k, f));
            }
        }
        None => {
            for mut f in ooxml::foreign_shapes_in(xml, &doc.theme_colors, &doc.theme_line_pt) {
                shape_text_style(doc, xml, f.font_ref.as_deref(), &mut f.look);
                kora.push((0, f));
            }
            // One shape in the line that a picture fills
            if let ([(_, f)], true) = (&mut kora[..], ooxml::shape_has_picture_fill(xml)) {
                f.look.photo = pictures.next().map(|(bytes, _)| photo_fill(xml, bytes));
            }
            pictures.by_ref().for_each(|p| put(1, p, None));
        }
    }
    // The group's own box as read, to fit the children into the layout's box
    let (gw, gh) = ooxml::foreign_shape_with(xml, &doc.theme_colors, &doc.theme_line_pt)
        .map(|g| (g.w_mm, g.h_mm))
        .unwrap_or((w, h));
    let (sx, sy) = (if gw > 0.0 { w / gw } else { 1.0 }, if gh > 0.0 { h / gh } else { 1.0 });
    let one = opened.is_none() && kora.len() == 1;
    for (k, f) in kora {
        let (w_mm, h_mm) = if one { (w, h) } else { (f.w_mm * sx, f.h_mm * sy) };
        let boxed = boxed_of(doc, &f);
        out.push((k, typeset::DocShape {
            page: kami,
            x_mm: page.left_mm + x + f.dx_mm * sx,
            y_mm: top - soko + f.dy_mm * sy,
            w_mm,
            h_mm,
            look: f.look,
            z: 0,
            boxed,
        }));
    }
    // The children of a group are drawn in the order of the file (ECMA-376 20.1.2.2.x)
    out.append(&mut plain);
    out.sort_by_key(|(k, _)| *k);
    let many = out.len() > 1;
    out.into_iter()
        .enumerate()
        .map(|(z, (_, mut sp))| {
            if many {
                sp.z = z as i32 + 1;
            }
            sp
        })
        .collect()
}

/// The paragraph a drawing of a page stands on in a docx: for each page a paragraph of the body
/// that begins there, else the first paragraph of a cell there, else the paragraph that goes on
/// there. A page with none of them (it is past the end) has the last one before it
pub struct PageHomes(std::collections::BTreeMap<usize, (u8, PageHome)>);

#[derive(Debug, Clone, Copy, PartialEq)]
enum PageHome {
    Block(usize),
    Cell(usize, usize, usize),
}

impl PageHomes {
    pub fn of(doc: &typeset::Document, sheet: &typeset::Sheet, page: typeset::PageSetup) -> PageHomes {
        Self::of_pages(doc, sheet, &paginate(sheet, Paper::from_page(&page)).0)
    }

    /// The same with the page of each line of `sheet` already known (from 1, [`Pagination::pages`])
    pub fn of_pages(doc: &typeset::Document, sheet: &typeset::Sheet, pages: &[usize]) -> PageHomes {
        let mut starts: Vec<(usize, usize)> = Vec::new();
        let mut at = 0usize;
        for (bi, b) in doc.blocks.iter().enumerate() {
            if let typeset::Block::Para(p) = b {
                starts.push((at, bi));
                at += p.runs.iter().map(|r| r.text.len()).sum::<usize>() + 1;
            }
        }
        let tables: Vec<usize> = doc.blocks.iter().enumerate().filter(|(_, b)| matches!(b, typeset::Block::Table(_))).map(|(i, _)| i).collect();
        let mut out: std::collections::BTreeMap<usize, (u8, PageHome)> = Default::default();
        for (l, pg) in sheet.lines.iter().zip(pages) {
            let home = match l.cell {
                Some((t, r, c)) => tables.get(t).map(|b| (1, PageHome::Cell(*b, r, c))),
                None if l.from_body => starts.iter().rev().find(|(s, _)| *s <= l.byte0).map(|(s, b)| (if *s == l.byte0 { 0 } else { 2 }, PageHome::Block(*b))),
                None => None,
            };
            let Some(home) = home else { continue };
            let e = out.entry(pg - 1).or_insert(home);
            if home.0 < e.0 {
                *e = home;
            }
        }
        PageHomes(out)
    }

    /// Puts the drawing `xml` (the run around a `wp:anchor` placed on the page) on the paragraph of
    /// its page. False when the document has no paragraph at all
    pub fn put(&self, doc: &mut typeset::Document, page: usize, xml: String) -> bool {
        let Some((_, (_, home))) = self.0.range(..=page).next_back().or_else(|| self.0.iter().next()) else { return false };
        match *home {
            PageHome::Block(b) => match doc.blocks.get_mut(b) {
                Some(typeset::Block::Para(p)) => p.anchors.push(xml),
                _ => return false,
            },
            PageHome::Cell(b, r, c) => {
                let Some(typeset::Block::Table(t)) = doc.blocks.get_mut(b) else { return false };
                let Some(p) = t.rows.get_mut(r).and_then(|x| x.get_mut(c)).and_then(|x| x.paragraphs.first_mut()) else { return false };
                // The place counts from the page, not from the cell (`layoutInCell`, 20.4.2.3)
                p.anchors.push(xml.replacen(r#"layoutInCell="1""#, r#"layoutInCell="0""#, 1));
            }
        }
        true
    }
}

/// **ページに貼り付く図形を、そのページの段落へ結び付ける。**
///
/// 保存の前に1度呼びます。返った写しを `ooxml::write*` へ渡すと、
/// 2ページ目以降の図形も正しいページに出ます。
///
/// 組み上がりが要るので、ここ(paper)に置いています。ooxml は組む所を
/// 知りません。
pub fn doc_with_shapes(doc: &typeset::Document) -> typeset::Document {
    if doc.shapes.is_empty() {
        return doc.clone();
    }
    let Ok((sheet, page, _)) = doc_to_sheet(doc, None) else { return doc.clone() };
    let homes = PageHomes::of(doc, &sheet, page);
    let mut out = doc.clone();
    let mut nokori: Vec<typeset::DocShape> = Vec::new();
    // Shapes that were grouped (on the same page) are written as one group
    let mut groups: std::collections::BTreeMap<(u32, usize), Vec<usize>> = Default::default();
    for (i, sp) in doc.shapes.iter().enumerate() {
        if sp.look.group != 0 {
            groups.entry((sp.look.group, sp.page)).or_default().push(i);
        }
    }
    groups.retain(|_, v| v.len() > 1);
    let in_group = |i: usize| groups.values().any(|v| v.contains(&i));
    for (i, sp) in doc.shapes.iter().enumerate() {
        if in_group(i) && groups.values().any(|v| v[0] != i && v.contains(&i)) {
            continue; // written with the first of its group
        }
        let xml = match groups.values().find(|v| v[0] == i) {
            Some(v) => ooxml::shape_group_anchor_run(&v.iter().map(|k| &doc.shapes[*k]).collect::<Vec<_>>(), 9000 + i),
            None => ooxml::shape_anchor_run(sp, 9000 + i),
        };
        if !homes.put(&mut out, sp.page, xml) {
            match groups.values().find(|v| v[0] == i) {
                Some(v) => nokori.extend(v.iter().map(|k| doc.shapes[*k].clone())),
                None => nokori.push(sp.clone()),
            }
        }
    }
    // 控えへ移した分は模型から外します(二重に書かないため)
    out.shapes = nokori;
    out
}

#[cfg(test)]
mod tbrl_anchor_tests {
    use super::*;

    /// On a vertical page, `column` and `character` count from the right edge of the anchor
    /// paragraph's column (`kono_x`), not from the left margin; `margin` still counts from the
    /// left margin
    #[test]
    fn a_column_offset_on_a_vertical_page_counts_from_the_right_edge() {
        let page = typeset::PageSetup::default();
        let right_edge = 200.0;
        let from = |v, f: &str, z| anchor_place_x(v, f, z, None, 30.0, &page, 0.0, false, right_edge);
        assert!((from(true, "column", -4.0) - 196.0).abs() < 1e-3);
        assert!((from(true, "character", 4.0) - 204.0).abs() < 1e-3);
        // a horizontal page keeps counting from the paragraph's text start
        assert!((from(false, "column", 4.0) - 204.0).abs() < 1e-3);
        // `margin` is unchanged on a vertical page
        assert!((from(true, "margin", 4.0) - (page.left_mm + 4.0)).abs() < 1e-3);
    }
}

#[cfg(test)]
mod drawing_box_tests {
    /// An anchor of a shape that is not one of ours (the name does not start with `joshape`), at
    /// `x` from the page and `y` from its paragraph
    fn anchor(x: f32, y: f32, w: f32, h: f32) -> String {
        let sp = typeset::DocShape {
            page: 0,
            x_mm: x,
            y_mm: y,
            w_mm: w,
            h_mm: h,
            look: book::SheetShape { kind: "rect".into(), fill: Some("99CCFF".into()), ..Default::default() },
            z: 0, boxed: None };
        ooxml::shape_anchor_run(&sp, 7)
            .replace("joshape7p0", "box7")
            .replace(r#"<wp:positionV relativeFrom="page">"#, r#"<wp:positionV relativeFrom="paragraph">"#)
    }

    fn laid(d: &typeset::Document) -> (typeset::Sheet, typeset::PageSetup) {
        let (sheet, page, _) = crate::doc_to_sheet(d, None).expect("layout");
        (sheet, page)
    }

    #[test]
    fn a_drawing_has_a_box_where_its_anchor_puts_it() {
        let mut d = typeset::Document::plain("one\ntwo\nthree");
        for (bi, (x, y)) in [(0, (30.0, 5.0)), (2, (40.0, 8.0))] {
            if let typeset::Block::Para(p) = &mut d.blocks[bi] {
                p.anchors.push(anchor(x, y, 20.0, 10.0));
            }
        }
        let (sheet, page) = laid(&d);
        let boxes = crate::drawing_boxes(&d, &sheet, page);
        assert_eq!(boxes.len(), 2, "{boxes:?}");
        assert_eq!((boxes[0].index, boxes[1].index), (0, 1));
        assert!((boxes[0].x_mm - 30.0).abs() < 0.01 && (boxes[0].w_mm - 20.0).abs() < 0.01, "{:?}", boxes[0]);
        // The vertical place counts from the paragraph: the third paragraph is lower than the first
        assert!(boxes[1].y_mm > boxes[0].y_mm + 5.0, "{boxes:?}");
        // The origin is where an offset of 0 puts it: the offset plus the origin is the place
        for (b, off) in boxes.iter().zip([5.0f32, 8.0]) {
            assert!((b.origin_y_mm + off - b.y_mm).abs() < 0.01, "{b:?}");
        }
        assert!((boxes[0].origin_x_mm - 0.0).abs() < 0.01, "the horizontal base is the page: {:?}", boxes[0]);
    }

    #[test]
    fn an_aligned_drawing_has_an_origin_without_the_alignment() {
        let mut d = typeset::Document::plain("one");
        if let typeset::Block::Para(p) = &mut d.blocks[0] {
            p.anchors.push(anchor(0.0, 0.0, 20.0, 10.0).replace("<wp:posOffset>0</wp:posOffset></wp:positionH>", "<wp:align>center</wp:align></wp:positionH>"));
        }
        let (sheet, page) = laid(&d);
        let b = &crate::drawing_boxes(&d, &sheet, page)[0];
        assert!((b.x_mm - (page.w_mm - 20.0) / 2.0).abs() < 0.01, "{b:?}");
        assert!((b.origin_x_mm - 0.0).abs() < 0.01, "{b:?}");
    }
}

#[cfg(test)]
mod memo_tests {
    use super::*;

    /// A long document of the kinds of blocks that carry state: headings, paragraphs of
    /// Japanese and Latin text, bulleted and numbered lists, tables, code, notes
    fn long_adoc(chapters: usize) -> String {
        let mut s = String::from("= 長い文書\n\n");
        for c in 0..chapters {
            s += &format!("== 第{}章 見出し\n\n", c + 1);
            for p in 0..6 {
                s += &format!(
                    "段落{c}-{p}です。日本語の文章がここに入り、行を折り返すだけの長さがあります。English words are mixed in to make the \
                     line longer than one line of the page, and then the sentence ends.\n\n"
                );
            }
            s += "* 項目その1\n* 項目その2\n** 入れ子の項目\n* 項目その3\n\n";
            s += ". 手順1\n. 手順2\n. 手順3\n\n";
            s += "|===\n|名前 |値\n\n|甲 |1\n|乙 |2\n|===\n\n";
            s += "NOTE: 註記の段落です。\n\n";
            s += "----\ncode line 1\ncode line 2\n----\n\n";
        }
        s
    }

    fn laid(d: &typeset::Document, reuse: Option<(typeset::Reuse, &str)>) -> (typeset::Document, LaidDoc, typeset::LayoutMemo) {
        let mut c = compose_doc(d, None);
        let fonts = resolve_run_fonts(&mut c);
        let opts = DocOpts { page: Some(typeset::PageSetup::default()), ..Default::default() };
        let (l, memo) = layout_doc_memo(&c, &opts, &fonts, reuse).expect("layout");
        (c, l, memo)
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.01
    }

    fn same_sheet(a: &typeset::Sheet, b: &typeset::Sheet) -> Result<(), String> {
        if a.lines.len() != b.lines.len() {
            return Err(format!("lines {} / {}", a.lines.len(), b.lines.len()));
        }
        for (i, (p, q)) in a.lines.iter().zip(&b.lines).enumerate() {
            let t = |l: &typeset::Line| l.cells.iter().map(|c| c.ch).collect::<String>();
            if t(p) != t(q) || !near(p.y_mm, q.y_mm) || p.byte0 != q.byte0 || p.para0 != q.para0 || p.from_body != q.from_body
                || p.cell != q.cell || p.keep_next != q.keep_next || p.keep_lines != q.keep_lines || p.widow != q.widow
                || !near(p.x0_mm, q.x0_mm) || !near(p.dip_mm, q.dip_mm) || !near(p.before_mm, q.before_mm) || p.head != q.head
            {
                return Err(format!("line {i}: {:?} at {} / {:?} at {}", t(p), p.y_mm, t(q), q.y_mm));
            }
            if p.cells.len() != q.cells.len() || p.cells.iter().zip(q.cells.iter()).any(|(c, d)| !near(c.x_mm, d.x_mm) || !near(c.w_mm, d.w_mm) || c.off != d.off || c.size_pt != d.size_pt) {
                return Err(format!("line {i}: cells differ"));
            }
        }
        let rules = |s: &typeset::Sheet| s.rules.iter().map(|r| (r.at.map(|v| (v * 100.0).round() as i32), r.pt.to_bits())).collect::<Vec<_>>();
        let close = |x: &Vec<([i32; 4], u32)>, y: &Vec<([i32; 4], u32)>| x.len() == y.len() && x.iter().zip(y).all(|(p, q)| p.1 == q.1 && p.0.iter().zip(&q.0).all(|(a, b)| (a - b).abs() <= 1));
        if !close(&rules(a), &rules(b)) {
            return Err("rules differ".into());
        }
        if a.fills.len() != b.fills.len() || a.fills.iter().zip(&b.fills).any(|(p, q)| p.1 != q.1 || p.0.iter().zip(&q.0).any(|(x, y)| !near(*x, *y))) {
            return Err("fills differ".into());
        }
        if a.cell_boxes.len() != b.cell_boxes.len()
            || a.cell_boxes.iter().zip(&b.cell_boxes).any(|(p, q)| (p.table, p.row, p.col) != (q.table, q.row, q.col) || !near(p.top_mm, q.top_mm) || !near(p.x_mm, q.x_mm) || !near(p.w_mm, q.w_mm) || !near(p.h_mm, q.h_mm))
        {
            return Err("cell boxes differ".into());
        }
        if a.breaks.len() != b.breaks.len() || a.breaks.iter().zip(&b.breaks).any(|(x, y)| !near(*x, *y)) {
            return Err("breaks differ".into());
        }
        if a.header_tables != b.header_tables || a.keep_rows != b.keep_rows || a.images.len() != b.images.len() || a.notes.len() != b.notes.len() {
            return Err("lists differ".into());
        }
        Ok(())
    }

    /// The blocks of `new` that equal the ones of `old` at the head and at the tail, one block
    /// less on each side (a block next to an edit may look at its neighbour)
    fn reuse_of<'a>(old: &typeset::Document, new: &typeset::Document, memo: &'a typeset::LayoutMemo) -> typeset::Reuse<'a> {
        let (o, n) = (&old.blocks, &new.blocks);
        let mut head = 0;
        while head < o.len().min(n.len()) && o[head] == n[head] {
            head += 1;
        }
        let mut tail = 0;
        while tail < o.len().min(n.len()) - head && o[o.len() - 1 - tail] == n[n.len() - 1 - tail] {
            tail += 1;
        }
        let head = head.saturating_sub(1);
        let tail = tail.saturating_sub(1);
        typeset::Reuse { memo, head, new_tail: n.len() - tail, old_tail: o.len() - tail }
    }

    /// Typing, Enter, Backspace that joins paragraphs, a list item, a table cell and a heading
    /// give the same sheet as a layout of the whole document, and most blocks are reused
    #[test]
    fn a_layout_that_reuses_the_blocks_equals_the_full_layout() {
        let src = long_adoc(25);
        let doc0 = typeset::adoc::parse(&src).expect("parse");
        let (mut c0, l0, mut memo0) = laid(&doc0, None);
        let total = doc0.blocks.len();
        assert!(memo0.reusable() > total / 2, "{} of {} blocks can be reused", memo0.reusable(), total);
        let mut doc = doc0.clone();
        let body = doc.body_text();
        let find = |needle: &str, nth: usize| body.match_indices(needle).nth(nth).map(|(i, _)| i).expect(needle);
        // (name, byte of the edit, bytes removed, text put in)
        let edits: Vec<(&str, usize, usize, &str)> = vec![
            ("type in a paragraph", find("段落10-2です", 0) + 3, 0, "あ"),
            ("type a Latin letter", find("English words", 40) + 5, 0, "x"),
            ("Enter in a paragraph", find("段落12-1です", 0) + 9, 0, "\n"),
            ("Backspace joining two paragraphs", find("段落14-3です", 0) - 1, 1, ""),
            ("type in a list item", find("項目その2", 7) + 3, 0, "い"),
            ("Enter in a list item", find("項目その2", 9) + 4, 0, "\n"),
            ("type in a numbered item", find("手順2", 5) + 1, 0, "う"),
            ("type in a heading", find("見出し", 12) + 3, 0, "え"),
            ("Enter at the end of a heading", find("見出し", 3) + 9, 0, "\n"),
            ("type in a note", find("註記の段落", 4) + 3, 0, "お"),
            ("type in a code line", find("code line 1", 6) + 4, 0, "k"),
            ("delete a paragraph", find("段落20-4です", 0), 120, ""),
        ];
        let mut reused_total = 0usize;
        let prev_family = l0.family.clone();
        for (name, at, del, put) in edits {
            let mut b = doc.body_text();
            // the body changes by one edit, as the writer's `set_body_text` takes it
            let at = at.min(b.len());
            let mut end = (at + del).min(b.len());
            while !b.is_char_boundary(end) {
                end += 1;
            }
            let mut at = at;
            while !b.is_char_boundary(at) {
                at -= 1;
            }
            b.replace_range(at..end, put);
            doc.set_body_text(&b);
            let mut c = compose_doc(&doc, None);
            let fonts = resolve_run_fonts(&mut c);
            let r = reuse_of(&c0, &c, &memo0);
            let (c1, l1, m1) = {
                let opts = DocOpts { page: Some(typeset::PageSetup::default()), ..Default::default() };
                let (l, m) = layout_doc_memo(&c, &opts, &fonts, Some((r, &prev_family))).expect("layout");
                (c, l, m)
            };
            let (_, full, _) = laid(&doc, None);
            same_sheet(&l1.sheet, &full.sheet).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(m1.replayed * 10 >= doc.blocks.len() * 9, "{name}: only {} of {} blocks were put in again", m1.replayed, doc.blocks.len());
            reused_total += m1.replayed;
            c0 = c1;
            memo0 = m1;
            let _ = &l0;
        }
        assert!(reused_total > 0);
    }
}

#[cfg(test)]
mod check_box_face_tests {
    use super::*;

    /// A check box (U+2610, U+2611) of a form field stands in its own run in a face that has it,
    /// and the letters around it keep the face of the text: the whole line was drawn in another
    /// face when the face of the text had no box, and the width of the line was not the width
    /// drawn, so a click on it put the caret too far left
    #[test]
    fn a_check_box_in_a_line_is_drawn_in_a_face_that_has_it_and_the_text_is_not() {
        let Some(face) = typeset::font::symbol_face() else { return };
        let mut d = typeset::Document::plain("Check: \u{2610}after \u{2611}!");
        if let typeset::Block::Para(p) = &mut d.blocks[0] {
            p.runs[0].font = Some("Zzyzx Text".into());
            p.runs[0].fmt.bold = true;
        }
        let before = d.body_text();
        resolve_run_fonts(&mut d);
        assert_eq!(d.body_text(), before, "the text is not changed");
        let p = d.paragraphs().next().unwrap();
        let boxes: Vec<_> = p.runs.iter().filter(|r| r.text.contains(['\u{2610}', '\u{2611}'])).collect();
        assert_eq!(boxes.len(), 2, "{:?}", p.runs.iter().map(|r| &r.text).collect::<Vec<_>>());
        for r in &boxes {
            assert_eq!(r.text.chars().count(), 1);
            assert_eq!(r.font.as_deref(), Some(face));
        }
        let rest: String = p.runs.iter().filter(|r| !r.text.contains(['\u{2610}', '\u{2611}'])).map(|r| r.text.as_str()).collect();
        assert_eq!(rest, "Check: after !");
        assert!(p.runs.iter().filter(|r| !r.text.contains(['\u{2610}', '\u{2611}'])).all(|r| r.font.as_deref() != Some(face)));
    }
}

#[cfg(test)]
mod group_save_tests {
    #[test]
    fn grouped_shapes_of_a_page_become_one_group_anchor() {
        let mut d = typeset::Document::plain("one\ntwo");
        let mk = |x: f32, group: u32| typeset::DocShape {
            page: 0, x_mm: x, y_mm: 40.0, w_mm: 20.0, h_mm: 10.0,
            look: book::SheetShape { kind: "rect".into(), group, ..Default::default() }, z: 0, boxed: None };
        d.shapes = vec![mk(30.0, 2), mk(60.0, 2), mk(100.0, 0)];
        let out = crate::doc_with_shapes(&d);
        assert!(out.shapes.is_empty());
        let a: Vec<String> = out.paragraphs().flat_map(|p| p.anchors.clone()).collect();
        assert_eq!(a.len(), 2, "{a:?}");
        assert_eq!(a.iter().filter(|x| x.contains("<wpg:wgp>")).count(), 1);
        assert_eq!(a.iter().filter(|x| x.contains("name=\"joshape")).count(), 1);
    }

    /// A page inside a long table has no paragraph of the body: the shape drawn there goes to a
    /// cell of that page, and comes back at its place with its empty lines
    #[test]
    fn a_shape_on_a_page_inside_a_table_is_saved() {
        let mut d = typeset::Document::plain("before\nafter");
        let cell = || typeset::Cellbox { paragraphs: vec![typeset::Document::plain("cell").paragraphs().next().unwrap().clone()], ..Default::default() };
        let t = typeset::Table { col_mm: vec![60.0], rows: (0..140).map(|_| vec![cell()]).collect(), ..Default::default() };
        d.blocks.insert(1, typeset::Block::Table(t));
        for page in [1usize, 9] {
            let look = book::SheetShape { kind: "rect".into(), text: Some("a\n\nb".into()), ..Default::default() };
            d.shapes = vec![typeset::DocShape { page, x_mm: 30.0, y_mm: 40.0, w_mm: 20.0, h_mm: 10.0, look, z: 0, boxed: None }];
            let out = crate::doc_with_shapes(&d);
            assert!(out.shapes.is_empty(), "page {page}: nothing writes these");
            let mut buf = std::io::Cursor::new(Vec::new());
            ooxml::write(&out, &mut buf).unwrap();
            buf.set_position(0);
            let (back, _) = ooxml::read(buf).unwrap();
            assert_eq!(back.shapes.len(), 1, "page {page}");
            let s = &back.shapes[0];
            assert!((s.x_mm - 30.0).abs() < 0.1 && (s.y_mm - 40.0).abs() < 0.1, "{} {}", s.x_mm, s.y_mm);
            assert_eq!(s.look.text.as_deref(), Some("a\n\nb"));
            assert!(matches!(back.blocks[1], typeset::Block::Table(_)));
        }
    }
}

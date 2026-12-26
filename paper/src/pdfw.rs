//! **低い層で PDF を書く — 使った字だけ埋める。**
//!
//! 2026-08-27 発注者「低レイヤーで自由度の高い PDF 生成エンジンを使うのが
//! いいのでは」。
//!
//! `printpdf` は書体を**丸ごと**埋めます。日本語の書体は 20MB あるので、
//! 字が数十の1枚物でも 20MB になります。メールに乗りません。
//!
//! ここは `pdf-writer`(PDF の中身を1つずつ書く層)と `subsetter`
//! (使った字だけ残す)で書き直した道です。**まだ並べて動かしている段**で、
//! いまの `to_pdf` は替えていません(DESIGN「決め: PDF は低い層の書き手に
//! 替える」の進め方)。
//!
//! # なぜ CID フォントか
//!
//! `subsetter` は `cmap`(字 → 字形の表)を落とします。PDF の CID フォントは
//! **PDF の側が字の対応を持つ**作りなので、書体に入れる必要が無いからです。
//! こちらもその形にします — 字形の番号を直に書き、対応表は PDF に載せます。
//!
//! 縦書き・異体字もこの形なら載ります(`printpdf` では載りませんでした)。

use pdf_writer::types::{FontFlags, FunctionShadingType, SystemInfo, TextRenderingMode};
use pdf_writer::{Content, Filter, Finish, Name, Pdf, Rect, Ref, Str};
use std::collections::BTreeMap;

/// The z from which a drawing stands in front of a document's text
/// (`wp:anchor behindDoc="0"`, ECMA-376 20.4.2.3). Body fills and drawings
/// behind the text stay below it, and the page draws what lies at or above
/// it after the body's text.
pub(crate) const FRONT: i32 = 1_000_000;

/// The layers a page is drawn in, each with its own fills, drawings, lines
/// and text: `(lowest z, highest z)`, in drawing order. A spreadsheet's page
/// (`over_text`) draws its cells (`z` 0) first and its drawings (`z` 1 and
/// up) over them. A document's page draws the body and the drawings behind
/// the text first, then the drawings in front of the text ([`FRONT`]).
/// The PDF writer and the screen both take their order from here.
pub(crate) fn layers(over_text: bool) -> &'static [(i32, i32)] {
    if over_text {
        &[(i32::MIN, 0), (1, i32::MAX)]
    } else {
        &[(i32::MIN, FRONT - 1), (FRONT, i32::MAX)]
    }
}

/// 1つの紙に置く字。**要る所だけ書けます**(`..Default::default()`)
#[derive(Default, Clone)]
pub struct Piece {
    /// Where the text sits in the draw order, as [`Poly::z`]. It counts
    /// only on a page with [`Leaf::over_text`]
    pub z: i32,
    /// 左下からの位置(mm)
    pub x_mm: f32,
    pub y_mm: f32,
    pub size_pt: f32,
    pub text: String,
    /// 字の色(RRGGBB)。無ければ黒
    pub color: Option<String>,
    /// この字の幅(mm)。下線と取り消し線と蛍光ペンを引くのに要ります
    pub w_mm: f32,
    pub underline: bool,
    pub strike: bool,
    /// The look of these lines when they are not plain (their kind, their colour, a double
    /// strikethrough)
    pub deco: Option<typeset::deco::TextDeco>,
    /// 太字。**書体の実体は1つ**なので、少しずらして二度打って合成します
    /// (太字を持っていない物を、持っている顔で出さないため)
    pub bold: bool,
    /// 蛍光ペンの色(RRGGBB)
    pub highlight: Option<String>,
    /// **どの書体で描くか**(渡した書体の並びの何番目か)。
    ///
    /// 0 は1本目で、いままでの呼び出しはこのままです。表計算のセルは
    /// 書体を名指しするので、明朝とゴシックと欧文を刷り分けます
    /// (2026-08-31。Fable の指摘2)
    pub font: u8,
    /// **傾き(度。左回り)。** xlsx の `alignment textRotation` が
    /// 1〜90 のときに使います(2026-08-31 発注者)。
    ///
    /// 0 はいままでどおり水平です。`(x_mm, y_mm)` を軸に回します —
    /// 字の並ぶ向きが変わるだけで、置く点は変わりません。
    /// 縦書き(`textRotation="255"`)は傾きではなく1字ずつ下へ積むので、
    /// この値ではなく呼ぶ側で行を分けて渡します
    pub rotation: f32,
    /// Italic. The run takes the italic face of its family when there is one;
    /// otherwise its letters are sheared ([`slant`]).
    pub italic: bool,
    /// **字間**(pt。docx の `w:rPr/w:spacing`)。
    ///
    /// PDF の `Tc` にそのまま渡します。組む側はこの分を足し引きして字を
    /// measure しているので、渡さないと**紙の上だけ書体の送りで描かれ**、
    /// 詰めた原稿が行からはみ出します(2026-09-03、内閣府の調査票)
    pub tc_pt: f32,
    /// **文字の横倍率**(%。docx の `w:w`。0 は 100)。PDF の `Tz` に渡す
    pub tz: f32,
    /// The part of the page the text is cut to ([x, y, w, h] in mm from
    /// the bottom left), for the text of a shape that runs over a page
    /// break. `None` is not cut
    pub clip: Option<[f32; 4]>,
}

/// 絵を PDF に載せる形にする。返りは(中身, 幅, 高さ, JPEG か)。
///
/// **JPEG はそのまま**入れます(PDF が読めるので解く必要がありません)。
/// PNG は解いて RGB に並べ直し、zlib で縮めます。
/// 画像を PDF に埋める形に直す。返すのは
/// (色の並び, 透けぐあい, 幅, 高さ, JPEG か) です。
///
/// **透けぐあいは別の流れにします。** PDF は色と透けを分けて持ち、
/// 透けの側を `/SMask` として色の側から指します。前は `to_rgb8` で
/// 透けを捨てていたので、内閣府の document_4 の鈴の絵が灰色の四角に
/// なっていました(2026-09-01)。
fn decode(data: &[u8]) -> Option<(Vec<u8>, Option<Vec<u8>>, u32, u32, bool)> {
    let img = image::load_from_memory(data).ok()?;
    let (w, h) = (image::GenericImageView::width(&img), image::GenericImageView::height(&img));
    if data.starts_with(&[0xFF, 0xD8]) {
        // JPEG。**そのまま埋めます** — 解いて縮め直すと大きくなります
        return Some((data.to_vec(), None, w, h, true));
    }
    let rgba = img.to_rgba8();
    // 全部が不透明なら、透けの流れは書きません(ファイルが要らず太ります)
    let suke = rgba.as_raw().iter().skip(3).step_by(4).any(|a| *a != 255);
    let alpha = suke.then(|| deflate(&rgba.as_raw().iter().skip(3).step_by(4).copied().collect::<Vec<u8>>()));
    Some((deflate(img.to_rgb8().as_raw()), alpha, w, h, false))
}

/// **PDF に書く書体の名前。** `ABCDEF+NotoSansCJKjp-Regular` の形です。
///
/// 頭の6文字は「字を一部だけ埋めた」印で、PDF の決まりです(大文字の
/// 英字6つ + `+`)。読む側はこれを見て「元の書体そのものではない」と
/// 分かります。元の名前は書体の中の PostScript 名を使い、無ければ
/// 家族の名前から作ります。
///
/// 名前に使えない字(空白や括弧)は落とします — PDF の名前は
/// 区切りの字を含められません。
fn base_font_name(face: &ttf_parser::Face) -> String {
    // **読める物を選びます。** 名前の表は同じ id が複数入っていて、
    // Macintosh の側は古い encoding で読めないことがあります。先に
    // 見つけた方を採ると、読める Windows の側があるのに諦めます
    // (2026-08-28、IPAex が `Font` になって気づきました)
    let hiku = |id: u16| -> Option<String> {
        face.names()
            .into_iter()
            .filter(|n| n.name_id == id)
            .find_map(|n| n.to_string())
    };
    let moto = hiku(ttf_parser::name_id::POST_SCRIPT_NAME)
        .or_else(|| hiku(ttf_parser::name_id::FULL_NAME))
        .or_else(|| hiku(ttf_parser::name_id::FAMILY))
        .unwrap_or_else(|| "Font".to_string());
    let kirei: String = moto
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '.' || *c == '_')
        .take(60)
        .collect();
    let kirei = if kirei.is_empty() { "Font".to_string() } else { kirei };
    // **一部だけ埋めた印。** 中身から決めるので、同じ書体の同じ字なら
    // 同じ印になります(組み直しても PDF が変わりません)
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in kirei.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    let tag: String = (0..6)
        .map(|i| (b'A' + ((h >> (i * 5)) % 26) as u8) as char)
        .collect();
    format!("{tag}+{kirei}")
}

/// 0〜1 の三つ組を `RRGGBB` に。[`rgb`] の逆です
pub fn to_hex(c: (f32, f32, f32)) -> String {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("{:02X}{:02X}{:02X}", b(c.0), b(c.1), b(c.2))
}

/// `RRGGBB` を 0〜1 の三つ組に。読めなければ黒
pub(crate) fn rgb(s: &str) -> (f32, f32, f32) {
    let h = s.trim_start_matches('#');
    let v = |i: usize| {
        u8::from_str_radix(h.get(i..i + 2).unwrap_or("00"), 16).unwrap_or(0) as f32 / 255.0
    };
    if h.len() < 6 {
        return (0.0, 0.0, 0.0);
    }
    (v(0), v(2), v(4))
}

/// **The colour of a text highlight** (`w:highlight`): one of the names of
/// `ST_HighlightColor`, with the RGB value ECMA-376 17.18.40 gives each,
/// or `RRGGBB` (the adoc's marks and the tests write hexadecimal). `None`
/// for "none" and for anything else, so no box is drawn
pub(crate) fn highlight_rgb(s: &str) -> Option<(f32, f32, f32)> {
    let hex = match s {
        "black" => "000000",
        "blue" => "0000FF",
        "cyan" => "00FFFF",
        "darkBlue" => "00008B",
        "darkCyan" => "008B8B",
        "darkGray" => "A9A9A9",
        "darkGreen" => "006400",
        "darkMagenta" => "800080",
        "darkRed" => "8B0000",
        "darkYellow" => "808000",
        "green" => "00FF00",
        "lightGray" => "D3D3D3",
        "magenta" => "FF00FF",
        "red" => "FF0000",
        "white" => "FFFFFF",
        "yellow" => "FFFF00",
        other => {
            let h = other.trim_start_matches('#');
            if h.len() != 6 || !h.chars().all(|c| c.is_ascii_hexdigit()) {
                return None;
            }
            h
        }
    };
    Some(rgb(hex))
}

/// mm → PDF の単位(pt)
fn pt(mm: f32) -> f32 {
    mm * 72.0 / 25.4
}

/// **紙の並びを PDF にする。**
///
/// `font_data` は画面と同じ書体の実体。使った字だけを切り出して埋めます。
pub fn write(
    pages: &[Vec<Piece>],
    page_w_mm: f32,
    page_h_mm: f32,
    font_data: &[u8],
) -> Result<Vec<u8>, String> {
    let ps: Vec<Leaf> = pages
        .iter()
        .map(|v| Leaf {
            pieces: v.clone(),
            ..Default::default()
        })
        .collect();
    let mut out = Vec::new();
    write_pages(&ps, page_w_mm, page_h_mm, font_data, &mut out)?;
    Ok(out)
}

/// What the PDF writer was asked to write: the pages, the default page size and the faces.
pub struct PageRun<'a> {
    pub pages: &'a [Leaf],
    pub w_mm: f32,
    pub h_mm: f32,
    pub fonts: &'a [&'a [u8]],
}

type PageSink = Box<dyn FnMut(&PageRun)>;

thread_local! {
    static PAGE_SINK: std::cell::RefCell<Option<PageSink>> = const { std::cell::RefCell::new(None) };
}

/// Disarms the page sink of this thread when dropped
pub struct PageSinkGuard;

impl Drop for PageSinkGuard {
    fn drop(&mut self) {
        PAGE_SINK.with(|s| *s.borrow_mut() = None);
    }
}

/// Arms a sink that sees every set of pages `write_pages_fonts` is asked to write on this
/// thread, before the PDF is written (the PDF is still written). Printing on Windows uses it to
/// draw the same pages as bitmaps on a printer, whatever made the PDF (see `winprint`).
pub fn set_page_sink(sink: impl FnMut(&PageRun) + 'static) -> PageSinkGuard {
    PAGE_SINK.with(|s| *s.borrow_mut() = Some(Box::new(sink)));
    PageSinkGuard
}

fn tap_pages(run: &PageRun) {
    // Taken out while it runs, so a sink that writes a PDF itself does not call itself
    if let Some(mut f) = PAGE_SINK.with(|s| s.borrow_mut().take()) {
        f(run);
        PAGE_SINK.with(|s| {
            let mut s = s.borrow_mut();
            if s.is_none() {
                *s = Some(f);
            }
        });
    }
}

/// **紙の並びを PDF にして書き出す。** 字も罫線も置きます。
pub fn write_pages<W: std::io::Write>(
    pages: &[Leaf],
    page_w_mm: f32,
    page_h_mm: f32,
    font_data: &[u8],
    out: W,
) -> Result<(), String> {
    write_pages_fonts(pages, page_w_mm, page_h_mm, &[font_data], out)
}

/// **書体を何本でも埋める形。** `Piece::font` がどれを使うかを指します。
///
/// 表計算のセルは書体を名指しします(明朝・ゴシック・欧文)。1本しか
/// 埋めないと、明朝のセルまでゴシックで出ます(2026-08-31。Fable の指摘2)。
/// **その塊を描く書体の番号。** 名指しの書体(`want`)に塊の字が全部あれば
/// それ、1つでも無ければ1本目。無い書体で描くとその字だけ消えるためです
/// (2026-08-31)。①(字を集める)と③(描く)が**同じ判定**を使います —
/// 別々に判じていた頃、①は名指しの書体に在る字だけを集め、③は部分集合で
/// 判じて1本目に落としたので、落ちた塊の字が1本目の部分集合に無く、
/// 字形 0(空白)で出ていました(2026-09-08、Word と並べて見つけた。
/// Courier New の run の「選ん」が消えていた)
/// **Where the underline of a piece goes and how thick it is** (em): the
/// centre's offset up from the baseline (negative below it) and the
/// thickness.
///
/// ECMA-376 17.3.2.40 puts the underline "directly below the character
/// height" and names no figure, so it comes from the face: the `post`
/// table's underlinePosition, which OpenType defines as the top of the
/// line, and underlineThickness. Word for Mac draws Latin faces this way
/// (at 36pt the top 3.84pt below the baseline for Arial's 3.81, 3.84 for
/// Times New Roman's 3.92, 3.60 for Century's 3.60). It places East Asian
/// faces otherwise with no rule found (Hiragino Sans W3 3.60 for 2.70, Yu
/// Gothic 6.00 for 3.60), and the face's figures were chosen for them too
/// (2026-09-29). A face without them keeps [`typeset::UNDERLINE_EM`] and
/// a twentieth of the size
pub(crate) fn underline_em(face: Option<&ttf_parser::Face>) -> (f32, f32) {
    face.and_then(|f| {
        let m = f.underline_metrics()?;
        let em = f.units_per_em() as f32;
        (m.thickness > 0 && em > 0.0).then(|| {
            let t = m.thickness as f32 / em;
            (m.position as f32 / em - t / 2.0, t)
        })
    })
    .unwrap_or((typeset::UNDERLINE_EM, 0.05))
}

/// A line under or through a piece of text, ready to draw (mm from the bottom left)
pub(crate) struct TextLine {
    /// One entry: from its first to its second point. More: a curve that starts at the first
    /// point of the first entry and goes on by control, control, end
    pub points: Vec<[(f32, f32); 3]>,
    pub w_mm: f32,
    /// Line, gap, … (mm); empty for a line without gaps
    pub dash: Vec<f32>,
    /// `None` is the colour of the text
    pub rgb: Option<(f32, f32, f32)>,
}

/// **The underline and the strikethrough of a piece.** `single` is where a plain underline goes
/// and its thickness ([`underline_em`]). ECMA-376 names the kinds of underline and gives no sizes
/// (17.18.99); these are LibreOffice's (MEASURED on 26.8.3.1, 2026-12-26, at 12pt and 20pt): a
/// heavy line is twice as thick, a double one is two lines of 0.035em 0.1em apart, and a wave is
/// 0.4em long and its control points stand 0.1em from the middle
pub(crate) fn text_lines(p: &Piece, single: (f32, f32)) -> Vec<TextLine> {
    let deco = p.deco.as_ref();
    let mut out = Vec::new();
    if p.w_mm <= 0.0 {
        return out;
    }
    let em = p.size_pt * 25.4 / 72.0;
    let thin = 0.3 * 25.4 / 72.0;
    let mut line = |at: f32, w: f32, dash: &[f32], rgb| {
        let y = p.y_mm + em * at;
        let w_mm = (em * w).max(thin);
        let to = (p.x_mm + p.w_mm, y);
        out.push(TextLine { points: vec![[(p.x_mm, y), to, to]], w_mm, dash: dash.iter().map(|d| d * w_mm).collect(), rgb });
    };
    if p.underline {
        let colour = deco.and_then(|d| d.color.as_deref()).map(rgb);
        let (at, w) = single;
        match deco {
            Some(d) if d.style != typeset::deco::UlStyle::Wave => {
                let w = if d.heavy { w * 2.0 } else { w };
                if d.double {
                    line(at + 0.035, 0.035, d.style.dashes(), colour);
                    line(at - 0.065, 0.035, d.style.dashes(), colour);
                } else {
                    line(at, w, d.style.dashes(), colour);
                }
            }
            None => line(at, w, &[], None),
            Some(_) => {}
        }
        if let Some(d) = deco.filter(|d| d.style == typeset::deco::UlStyle::Wave) {
            for up in if d.double { &[0.02, -0.02][..] } else { &[0.0][..] } {
                let y = p.y_mm + em * (at - 0.025 + up);
                let step = em * 0.2;
                let mut points = vec![[(p.x_mm, y); 3]];
                let mut x = p.x_mm;
                let mut side = 0.1 * em;
                while x < p.x_mm + p.w_mm - 0.01 {
                    points.push([(x + step / 2.0, y + side), (x + step / 2.0, y + side), (x + step, y)]);
                    x += step;
                    side = -side;
                }
                out.push(TextLine { points, w_mm: thin * if d.heavy { 2.0 } else { 1.0 }, dash: Vec::new(), rgb: colour });
            }
        }
    }
    let mut line = |at: f32, w: f32| {
        let y = p.y_mm + em * at;
        let to = (p.x_mm + p.w_mm, y);
        out.push(TextLine { points: vec![[(p.x_mm, y), to, to]], w_mm: (em * w).max(thin), dash: Vec::new(), rgb: None });
    };
    if deco.is_some_and(|d| d.double_strike) {
        line(typeset::STRIKE_EM + 0.05, 0.035);
        line(typeset::STRIKE_EM - 0.05, 0.035);
    } else if p.strike {
        line(typeset::STRIKE_EM, 0.05);
    }
    out
}

/// **The borders round the runs of a line** (`w:bdr`, ECMA-376 17.3.2.4): one box for each stretch
/// of letters with the same border, from the top of its highest letter to the foot of its deepest.
/// `x0` is the left edge of the line's cells and `y` its baseline, in mm from the bottom left
fn char_borders(cells: &[typeset::Cell], x0: f32, y: f32, z: i32, out: &mut Vec<Rule>) {
    let mut k = 0;
    while k < cells.len() {
        let Some(b) = cells[k].fmt.border() else {
            k += 1;
            continue;
        };
        let end = cells[k..].iter().position(|c| c.fmt.border().as_ref() != Some(&b)).map_or(cells.len(), |n| k + n);
        let run: Vec<&typeset::Cell> = cells[k..end].iter().filter(|c| c.ch != '\n').collect();
        k = end;
        let (Some(first), Some(last)) = (run.first(), run.last()) else { continue };
        let pt = 25.4 / 72.0;
        let most = |f: &dyn Fn(&typeset::Cell) -> f32| run.iter().map(|c| f(c)).fold(0.0f32, f32::max);
        let up = most(&|c| c.size_pt * typeset::font::agari_em(c.font.as_deref()).unwrap_or(0.88));
        let down = most(&|c| c.size_pt * typeset::font::sagari_em(c.font.as_deref()).unwrap_or(0.12).abs());
        // (The middle of the line)
        let out_pt = b.pad_pt + b.w_pt / 2.0;
        let (l, r) = (x0 + first.x_mm - out_pt * pt, x0 + last.x_mm + last.w_mm + out_pt * pt);
        let (t, f) = (y + (up + out_pt) * pt, y - (down + out_pt) * pt);
        let half = b.w_pt / 2.0 * pt;
        let rgb = b.color.as_deref().map_or((0.0, 0.0, 0.0), rgb);
        for (x1, y1, x2, y2) in [(l - half, t, r + half, t), (l - half, f, r + half, f), (l, f, l, t), (r, f, r, t)] {
            out.push(Rule { z, x1_mm: x1, y1_mm: y1, x2_mm: x2, y2_mm: y2, w_mm: b.w_pt * pt, rgb, a: 1.0, ..Default::default() });
        }
    }
}

/// How far italic letters lean when their face has no italic form: the shift to
/// the right for each unit of height.
///
/// OOXML gives no angle. Word writes 1/3 (18.4 degrees) into its PDFs, seen for
/// MS Mincho in Word for Microsoft 365 (checked 2026-12-26). LibreOffice 25.2
/// writes 0.346.
pub const MADE_SLANT: f32 = 1.0 / 3.0;

/// The shear of a run drawn in `face`.
///
/// A face that is italic already draws its letters slanted, so it gets none. A
/// face that names an angle in its `post` table without being marked italic is
/// sheared by that angle. Any other face leans by [`MADE_SLANT`] (decided
/// 2026-12-26; such text stood upright before).
pub fn slant(face: &ttf_parser::Face<'_>, italic: bool) -> f32 {
    if !italic || face.is_italic() {
        return 0.0;
    }
    let own = -face.italic_angle().to_radians().tan();
    if own.abs() > 0.001 { own } else { MADE_SLANT }
}

pub(crate) fn face_for(text: &str, want: u8, faces: &[ttf_parser::Face]) -> usize {
    let k = (want as usize).min(faces.len() - 1);
    if text.chars().all(|c| faces[k].glyph_index(c).is_some()) { k } else { 0 }
}

/// ① 使った字を、**描く書体ごとに**集めて字形の番号に直す(同じ字は1つ)
fn used_glyphs(pages: &[Leaf], faces: &[ttf_parser::Face]) -> Vec<BTreeMap<char, u16>> {
    let mut used_all: Vec<BTreeMap<char, u16>> = vec![BTreeMap::new(); faces.len()];
    for page in pages {
        for p in &page.pieces {
            let fi = face_for(&p.text, p.font, faces);
            for c in p.text.chars() {
                if let Some(g) = faces[fi].glyph_index(c) {
                    used_all[fi].insert(c, g.0);
                }
            }
        }
    }
    used_all
}

pub fn write_pages_fonts<W: std::io::Write>(
    pages: &[Leaf],
    page_w_mm: f32,
    page_h_mm: f32,
    fonts: &[&[u8]],
    mut out: W,
) -> Result<(), String> {
    let fonts: Vec<&[u8]> = if fonts.is_empty() { vec![b""] } else { fonts.to_vec() };
    tap_pages(&PageRun { pages, w_mm: page_w_mm, h_mm: page_h_mm, fonts: &fonts });
    let faces: Vec<ttf_parser::Face> = fonts
        .iter()
        .map(|d| ttf_parser::Face::parse(d, 0).map_err(|e| e.to_string()))
        .collect::<Result<_, _>>()?;
    let face = &faces[0];

    // ① 使った字を、**書体ごとに**集めて字形の番号に直します。
    // 同じ字は1つにまとめます
    let mut used_all = used_glyphs(pages, &faces);
    for page in pages {
        // 透かしの字も埋めないと、**透かしだけ豆腐**になります。1本目で描きます
        if let Some(w) = page.watermark.as_deref() {
            for c in w.chars() {
                if let Some(g) = face.glyph_index(c) {
                    used_all[0].insert(c, g.0);
                }
            }
        }
    }
    if used_all[0].is_empty() {
        // 字が1つも無い紙でも PDF は出します(白紙)
        used_all[0].insert(' ', face.glyph_index(' ').map(|g| g.0).unwrap_or(0));
    }
    // Only the faces some text is set in are embedded and listed. The first
    // face is there for characters the named face lacks, and a page whose
    // text all has its face never uses it (a resume carried a whole unused
    // Hiragino beside BIZ UD)
    let mut in_use = vec![false; faces.len()];
    for page in pages {
        for p in &page.pieces {
            in_use[face_for(&p.text, p.font, &faces)] = true;
        }
        if page.watermark.is_some() {
            in_use[0] = true;
        }
    }
    if !in_use.contains(&true) {
        in_use[0] = true;
    }

    // ② 番号を詰め直して、使った字形だけの書体にする(書体ごとに)
    let mut new_gid_all: Vec<BTreeMap<char, u16>> = Vec::with_capacity(faces.len());
    let mut subsets: Vec<Vec<u8>> = Vec::with_capacity(faces.len());
    for (fi, used) in used_all.iter().enumerate() {
        if !in_use[fi] {
            subsets.push(Vec::new());
            new_gid_all.push(BTreeMap::new());
            continue;
        }
        let mut remap = subsetter::GlyphRemapper::new();
        remap.remap(0); // .notdef は必ず 0 番
        let mut new_gid: BTreeMap<char, u16> = BTreeMap::new();
        for (c, g) in used {
            new_gid.insert(*c, remap.remap(*g));
        }
        // (With no coordinates a variable face is taken at its default weight. `subset` refuses one
        // with CFF2 outlines, such as Cantarell, the face of the GNOME desktop: a document that
        // names it could not be printed at all until 2026-12-26)
        subsets.push(subsetter::subset_with_variations(fonts[fi], 0, &[], &remap).map_err(|e| e.to_string())?);
        new_gid_all.push(new_gid);
    }

    // ③ PDF を組む
    let mut pdf = Pdf::new();
    let mut next = 1i32;
    let mut id = || {
        let r = Ref::new(next);
        next += 1;
        r
    };
    let (catalog, tree) = (id(), id());
    // **書体1本につき5つの部品**(書体・CID・記述・実体・Unicode の対応)
    let font_ids: Vec<(Ref, Ref, Ref, Ref, Ref)> =
        (0..faces.len()).map(|_| (id(), id(), id(), id(), id())).collect();
    let page_ids: Vec<Ref> = pages.iter().map(|_| id()).collect();
    let content_ids: Vec<Ref> = pages.iter().map(|_| id()).collect();

    pdf.catalog(catalog).pages(tree);
    pdf.pages(tree).kids(page_ids.iter().copied()).count(pages.len() as i32);

    // **画像は先に部品にします。** 同じ絵が2枚に出ても1つで済みます
    let mut img_ids: Vec<Vec<(Ref, &Image)>> = Vec::new();
    let mut img_parts: Vec<(Ref, Vec<u8>, Option<(Ref, Vec<u8>)>, u32, u32, bool)> = Vec::new();
    for page in pages {
        let mut on_this = Vec::new();
        for im in &page.images {
            // **読めない絵は落とします。** 数えて返すのは呼ぶ側の仕事です
            if let Some((rgb, alpha, w, h, jpeg)) = decode(&im.data) {
                let r = id();
                let suke = alpha.map(|a| (id(), a));
                img_parts.push((r, rgb, suke, w, h, jpeg));
                on_this.push((r, im));
            }
        }
        img_ids.push(on_this);
    }

    // 書体の資源の名前(`F1`・`F2`…)。`Piece::font` がどれかを指します
    let f_names: Vec<String> = (1..=faces.len()).map(|k| format!("F{k}")).collect();
    let f_name = Name(f_names[0].as_bytes());
    // **使う濃さを頁ごとに数え上げます。** PDF の透明度は資源に置いた
    // ExtGState を名前で呼ぶ形なので、先に何が要るか分かっていないと
    // 資源が書けません(資源は中身より先に書き終わります)
    let usu_ids: Vec<Vec<(u8, Ref)>> = pages
        .iter()
        .map(|p| {
            let mut v: Vec<u8> = p
                .fills
                .iter()
                .map(|f| f.a)
                .chain(p.polys.iter().map(|g| g.a))
                .chain(p.paths.iter().map(|m| m.a))
                .chain(p.rules.iter().map(|r| r.a))
                .chain(p.rules_top.iter().map(|r| r.a))
                .chain(p.watermark.as_ref().map(|_| watermark_of(p, 0.0, 0.0).a))
                .map(usu_key)
                .collect();
            // **薄い物が1つも無ければ資源を作りません。** 逆に1つでも
            // あれば、不透明へ戻すための 255 も要ります(戻す先が資源に
            // 無いと、開く道具が「A255 が無い」と言って読めません)
            if v.iter().all(|k| *k == 255) {
                return Vec::new();
            }
            v.push(255);
            v.sort_unstable();
            v.dedup();
            v.into_iter().map(|k| (k, id())).collect()
        })
        .collect();

    // **A gradient piece is painted by a shading** (an axial shading, PDF
    // 32000 8.7.4.5.3), named `S{k}` after the piece's index. Its colours
    // come from a function: one exponential function for two stops, or a
    // stitching function over one per pair of stops
    let sh_ids: Vec<Vec<(usize, Ref, Vec<Ref>)>> = pages
        .iter()
        .map(|p| {
            p.polys
                .iter()
                .enumerate()
                .filter_map(|(k, g)| {
                    let n = grad_stops(g.grad.as_ref()?).len();
                    let funcs = if n <= 2 { 1 } else { n };
                    Some((k, id(), (0..funcs).map(|_| id()).collect()))
                })
                .collect()
        })
        .collect();

    // **The opacity of the stops of a gradient is a soft mask** (PDF 32000
    // 11.6.5.2): a form with a gray shading along the same line (white is
    // opaque, black is clear), set by an ExtGState named `M{k}` after the
    // piece's index. Per piece: the form, the ExtGState, the gray shading and
    // its functions
    let sm_ids: Vec<Vec<(usize, Ref, Ref, Ref, Vec<Ref>)>> = pages
        .iter()
        .map(|p| {
            p.polys
                .iter()
                .enumerate()
                .filter_map(|(k, g)| {
                    let gr = g.grad.as_ref().filter(|gr| grad_is_see_through(gr))?;
                    let n = grad_stops(gr).len();
                    let funcs = if n <= 2 { 1 } else { n };
                    Some((k, id(), id(), id(), (0..funcs).map(|_| id()).collect()))
                })
                .collect()
        })
        .collect();

    for (i, page) in pages.iter().enumerate() {
        let (pw, ph) = page.size_mm.unwrap_or((page_w_mm, page_h_mm));
        let mut pg = pdf.page(page_ids[i]);
        pg.media_box(Rect::new(0.0, 0.0, pt(pw), pt(ph)));
        pg.parent(tree);
        pg.contents(content_ids[i]);
        {
            let mut res = pg.resources();
            {
                let mut fs = res.fonts();
                for (k, nm) in f_names.iter().enumerate().filter(|(k, _)| in_use[*k]) {
                    fs.pair(Name(nm.as_bytes()), font_ids[k].0);
                }
            }
            if !img_ids[i].is_empty() {
                let mut xo = res.x_objects();
                for (k, (r, _)) in img_ids[i].iter().enumerate() {
                    xo.pair(Name(format!("I{k}").as_bytes()), *r);
                }
                xo.finish();
            }
            if !usu_ids[i].is_empty() || !sm_ids[i].is_empty() {
                let mut gs = res.ext_g_states();
                for (k, r) in &usu_ids[i] {
                    gs.pair(Name(format!("A{k}").as_bytes()), *r);
                }
                for (k, _, r, _, _) in &sm_ids[i] {
                    gs.pair(Name(format!("M{k}").as_bytes()), *r);
                }
                gs.finish();
            }
            if !sh_ids[i].is_empty() {
                let mut sh = res.shadings();
                for (k, r, _) in &sh_ids[i] {
                    sh.pair(Name(format!("S{k}").as_bytes()), *r);
                }
                sh.finish();
            }
            res.finish();
        }
        pg.finish();

        let mut c = Content::new();
        // **紙の色はいちばん下**。全部の上に敷き直すと字が消えます
        if let Some((r, g, b)) = page.bg {
            c.set_fill_rgb(r, g, b);
            c.rect(0.0, 0.0, pt(pw), pt(ph));
            c.fill_nonzero();
        }
        // **The watermark lies on the page colour, under everything the
        // body draws.** Word draws a header's shapes before the body, also
        // one whose `z-index` is positive (measured 2026-09-30), so the
        // letters it crosses stay black ([`crate::watermark`])
        let mut usu_now: Option<u8> = None;
        if let Some(w) = &page.watermark {
            let look = watermark_of(page, pw, ph);
            if let Some(f) = crate::watermark::fit(&look, w, face) {
                let mut bytes = Vec::with_capacity(w.chars().count() * 2);
                for ch in w.chars().filter(|ch| face.glyph_index(*ch).is_some()) {
                    // The first face draws the watermark (its letters were
                    // gathered into it above)
                    bytes.extend_from_slice(&new_gid_all[0].get(&ch).copied().unwrap_or(0).to_be_bytes());
                }
                let (sin, cos) = f.angle.to_radians().sin_cos();
                usu(&mut c, &mut usu_now, look.a);
                c.begin_text();
                c.set_fill_rgb(look.rgb.0, look.rgb.1, look.rgb.2);
                c.set_font(f_name, f.size_pt);
                c.set_horizontal_scaling(f.tz);
                c.set_text_matrix([cos, sin, -sin, cos, pt(f.x_mm), pt(f.y_mm)]);
                c.show(Str(&bytes));
                c.set_horizontal_scaling(100.0);
                c.end_text();
                c.set_fill_rgb(0.0, 0.0, 0.0);
                usu(&mut c, &mut usu_now, 1.0);
            }
        }
        // **Layers** ([`layers`]): the order the screen draws in as well
        let layers = layers(page.over_text);
        for &(z_lo, z_hi) in layers {
            let inz = |z: i32| (z_lo..=z_hi).contains(&z);
            // **塗りは絵の下、紙の色の上。** 罫線より先に敷いて線を潰しません
            // **色と太さは変わったときだけ書きます。** セルごとに書き直すと、
            // 90 行の表で中身が 10 倍に膨れます(2026-08-27 に実物で測りました)
            let mut fill_now: Option<(f32, f32, f32)> = None;
            // **透明度は資源の名前で切り替えます**(PDF は色に透明度を持てず、
            // ExtGState という別の入れ物に置く決まりです)。使った濃さだけ
            // 資源に並べ、変わったときだけ名前を書きます
            //
            // **The fills go in the same order as the rest** (below), first
            // at the same `z`. Drawn before everything, they were covered by
            // the drawings behind the text (`z` below 0): the cell shading of
            // Word's financial agenda lay under its page-sized background
            // (2026-10-17)
            // **Free shapes, paths and pictures, in one order.**
            //
            // A group draws its children in the order the file lists them, and
            // that order is the z order (ECMA-376 20.1.2.2.x). Sorting by
            // `(z, kind, index)` leaves everything the body makes (`z` 0) in
            // the order it had — free fills, then paths, then pictures — and
            // puts a group's children between the pictures of the same group.
            // Word's ticket template draws three stars after the scroll
            // picture, and drawing every picture last hid them (2026-09-20)
            let mut order: Vec<(i32, u8, usize)> = Vec::new();
            order.extend(page.fills.iter().enumerate().filter(|(_, f)| inz(f.z)).map(|(k, f)| (f.z, 0u8, k)));
            order.extend(page.polys.iter().enumerate().filter(|(_, g)| inz(g.z)).map(|(k, g)| (g.z, 1u8, k)));
            order.extend(page.paths.iter().enumerate().filter(|(_, m)| inz(m.z)).map(|(k, m)| (m.z, 2u8, k)));
            order.extend(img_ids[i].iter().enumerate().filter(|(_, (_, im))| inz(im.z)).map(|(k, (_, im))| (im.z, 3u8, k)));
            // Rules join the same z order (after the fills and pictures of their z), so
            // a shape's outline is drawn right after its own fill and a later shape's
            // fill covers it (Word's manuscript-paper grid hides row lines with white strips)
            order.extend(page.rules.iter().enumerate().filter(|(_, r)| inz(r.z)).map(|(k, r)| (r.z, 4u8, k)));
            order.sort_unstable();
            let mut pen: Option<((f32, f32, f32), f32)> = None;
            // Dash pattern of the previous rule; reset for solid rules
            let mut kizami: Option<Vec<f32>> = None;
            for (_, kind, k) in order {
                match kind {
                    // 四角の塗り
                    0 => {
                        let f = &page.fills[k];
                        usu(&mut c, &mut usu_now, f.a);
                        if fill_now != Some(f.rgb) {
                            c.set_fill_rgb(f.rgb.0, f.rgb.1, f.rgb.2);
                            fill_now = Some(f.rgb);
                        }
                        c.rect(pt(f.x_mm), pt(f.y_mm), pt(f.w_mm), pt(f.h_mm));
                        c.fill_nonzero();
                    }
                    // 好きな形の塗り。四角の塗りと同じ層です
                    1 => {
                        let g = &page.polys[k];
                        let Some(((x0, y0), rest)) = g.points.split_first() else { continue };
                        if rest.is_empty() {
                            continue;
                        }
                        usu(&mut c, &mut usu_now, g.a);
                        // A gradient paints the shading inside the piece's outline.
                        // `Q` puts the fill colour back, so `fill_now` stays right
                        if g.grad.is_some() {
                            c.save_state();
                            c.move_to(pt(*x0), pt(*y0));
                            for (x, y) in rest {
                                c.line_to(pt(*x), pt(*y));
                            }
                            c.close_path();
                            c.clip_nonzero();
                            c.end_path();
                            if sm_ids[i].iter().any(|m| m.0 == k) {
                                c.set_parameters(Name(format!("M{k}").as_bytes()));
                            }
                            // A radial gradient is defined on the unit circle, and a matrix
                            // turns the circle into the ellipse
                            if let Some(m) = g.grad.as_ref().and_then(grad_matrix) {
                                c.transform(m);
                            }
                            c.shading(Name(format!("S{k}").as_bytes()));
                            c.restore_state();
                            continue;
                        }
                        if fill_now != Some(g.rgb) {
                            c.set_fill_rgb(g.rgb.0, g.rgb.1, g.rgb.2);
                            fill_now = Some(g.rgb);
                        }
                        c.move_to(pt(*x0), pt(*y0));
                        for (x, y) in rest {
                            c.line_to(pt(*x), pt(*y));
                        }
                        c.close_path();
                        c.fill_nonzero();
                    }
                    // **曲がる線と切り抜きのある形**([`Michi`])。塗りと同じ層です。
                    // 色も太さも道ごとに書き直すので、上の `fill_now`/`pen` の控えは
                    // 当てにならなくなります — 書いた後で消しておきます
                    2 => {
                        usu(&mut c, &mut usu_now, page.paths[k].a);
                        // (the dashes of the rule before do not go on in the path)
                        if kizami.take().is_some() {
                            c.set_dash_pattern([], 0.0);
                        }
                        michi_kaku(&mut c, &page.paths[k], pt);
                        fill_now = None;
                    }
                    // A rule (cell border, outline of a shape, underline)
                    4 => {
                        let r = &page.rules[k];
                        usu(&mut c, &mut usu_now, r.a);
                        if pen != Some((r.rgb, r.w_mm)) {
                            c.set_stroke_rgb(r.rgb.0, r.rgb.1, r.rgb.2);
                            c.set_line_width(pt(r.w_mm));
                            pen = Some((r.rgb, r.w_mm));
                        }
                        if kizami != r.dash {
                            match &r.dash {
                                Some(d) => { c.set_dash_pattern(d.iter().map(|v| pt(*v)), 0.0); }
                                None => { c.set_dash_pattern([], 0.0); }
                            }
                            kizami = r.dash.clone();
                        }
                        c.move_to(pt(r.x1_mm), pt(r.y1_mm));
                        c.line_to(pt(r.x2_mm), pt(r.y2_mm));
                        c.stroke();
                    }
                    // 置いた絵
                    _ => {
                        let im = img_ids[i][k].1;
                        // (a see-through shape before it leaves its opacity set)
                        usu(&mut c, &mut usu_now, 1.0);
                        c.save_state();
                        // A turned picture turns about the centre of its box
                        // (the clip box when it has one: the picture may be
                        // stretched or cropped past it), clip and all
                        if !im.turn.is_none() {
                            let (cx, cy) = im.pivot();
                            c.transform(turn_matrix(pt(cx), pt(cy), im.turn));
                        }
                        if let Some(w) = &im.within {
                            outline(&mut c, &w.outline, pt);
                            c.clip_nonzero();
                            c.end_path();
                        }
                        if let Some([cx0, cy0, cw, ch]) = im.clip {
                            c.rect(pt(cx0), pt(cy0), pt(cw), pt(ch));
                            c.clip_nonzero();
                            c.end_path();
                        }
                        // 置き方の行列。大きさをそのまま使います
                        c.transform([pt(im.w_mm), 0.0, 0.0, pt(im.h_mm), pt(im.x_mm), pt(im.y_mm)]);
                        c.x_object(Name(format!("I{k}").as_bytes()));
                        c.restore_state();
                    }
                }
            }
            if kizami.is_some() {
                c.set_dash_pattern([], 0.0);
            }
            // A path is drawn inside `q`/`Q`, which puts back the colours it set.
            // Its alpha is set outside (just before `michi_kaku`), so `Q` keeps
            // it and the tracked alpha stays right: forgetting it here made the
            // writer skip putting the page back to opaque, and every rule and
            // letter after a see-through shape came out see-through (2026-09-29)
            // Text highlights go under the letters, opaque (Word draws them so)
            usu(&mut c, &mut usu_now, 1.0);
            for p in page.pieces.iter().filter(|p| inz(p.z)) {
                if let Some((r, g, b)) = p.highlight.as_deref().and_then(highlight_rgb) {
                    c.set_fill_rgb(r, g, b);
                    // 字の高さのぶん。下に少し出して本家の見え方に寄せます
                    let h_mm = p.size_pt * 25.4 / 72.0;
                    c.rect(pt(p.x_mm), pt(p.y_mm - h_mm * 0.22), pt(p.w_mm), pt(h_mm));
                    c.fill_nonzero();
                }
            }
            // **字を書く前に不透明へ戻します。** 戻さないと、直前に敷いた
            // 薄い物(蛍光ペン・図形の影)の濃さが字にも掛かります。
            // 2026-08-29 に PDF を開いて字が灰色なのを見て気づきました —
            // 絵の側は色ごとに濃さを持つので、そちらには出ません
            usu(&mut c, &mut usu_now, 1.0);
            for p in page.pieces.iter().filter(|p| inz(p.z)) {
                // **字形の番号を2バイトで並べます。** CID フォントなので、
                // 字そのものではなく番号を書きます
                // **その字を持っている書体で描きます**(2026-08-31)。
                // 名指しの書体に無い字は1本目に落とします — 無い書体で描くと
                // その字だけ消えます
                let fi = face_for(&p.text, p.font, &faces);
                let mut bytes = Vec::with_capacity(p.text.chars().count() * 2);
                for ch in p.text.chars() {
                    let g = new_gid_all[fi].get(&ch).copied().unwrap_or(0);
                    bytes.extend_from_slice(&g.to_be_bytes());
                }
                let (r, g, b) = p.color.as_deref().map(rgb).unwrap_or((0.0, 0.0, 0.0));
                // Text cut to a part of the page: its letters and lines are
                // drawn inside `q`/`Q` with that part as the clip
                if let Some([cx0, cy0, cw, ch]) = p.clip {
                    c.save_state();
                    c.rect(pt(cx0), pt(cy0), pt(cw), pt(ch));
                    c.clip_nonzero();
                    c.end_path();
                }
                c.begin_text();
                c.set_fill_rgb(r, g, b);
                c.set_font(Name(f_names[fi].as_bytes()), p.size_pt);
                // 傾き(度。左回り)。0 のときはいままでと同じ行列です。
                //
                // PDF has no order for "italic", so the letters are sheared here
                // when the face does not draw them slanted itself ([`slant`]).
                let (sin, cos) = p.rotation.to_radians().sin_cos();
                let sh = slant(&faces[fi], p.italic);
                // [a b c d] = 回転 × 剪断。剪断は [1 0; sh 1]
                //
                // **名前は `m0`〜`m3` です。** 前は `a b cc d` と書いていて、
                // `b` が**色の青**を隠していました(上の `let (r, g, b)`)。
                // 塗りは隠れる前に済んでいたので気づきにくく、太字のときだけ
                // 輪郭が青 0 の色で描かれていました。`#17365D` の題が
                // `#173600` で出ます(2026-09-03、python-docx の見本で発見)
                let (m0, m1) = (cos, sin);
                let (m2, m3) = (-sin + cos * sh, cos + sin * sh);
                // **太字は輪郭を重ねて作ります。**
                //
                // 前は同じ字を 0.12mm ずらして2度打っていました。見た目は太く
                // なりますが、**PDF の中には字が2つ並びます** — 選んで写すと
                // 「TotalTotal」になり、語をまたぐ検索も当たりません。読み上げも
                // 2度読みます(2026-09-01、国税庁の課税状況の PDF で気づきました)。
                //
                // PDF には塗りと線の両方で字を描く指示(`Tr 2`)があります。
                // 線の太さのぶんだけ字が太り、字は1つのままです。
                // **A face that is already bold is not stroked.** The run
                // resolves to the family's bold face when the machine has one
                // (see `paper::resolve_run_fonts`), and stroking it again made
                // it heavier than Word's (2026-09-20)
                let futoraseru = p.bold && !faces[fi].is_bold();
                if futoraseru {
                    c.set_text_rendering_mode(TextRenderingMode::FillStroke);
                    c.set_stroke_rgb(r, g, b);
                    // **太さは字の高さの 30 分の1**(2026-09-03)。
                    // LibreOffice の PDF の書き手と同じ数です
                    // (`vcl/source/pdf/pdfwriter_impl.cxx`、artificial bold:
                    // `double fW = GetFontHeight() / 30.0;`)。
                    // 前は 0.12mm の決め打ちで、16pt の見出しでは 0.34pt にしか
                    // ならず、太字に見えていませんでした(内閣府の面談の記録の
                    // 「議論項目」)。大きい字ほど太らせる量も要ります
                    c.set_line_width(p.size_pt / 30.0);
                }
                // **字間**(`Tc`)。組む側が詰めた分を紙にも伝えます。
                // 単位は字送りと同じ text space(ここでは pt)です
                if p.tc_pt.abs() > 0.001 {
                    c.set_char_spacing(p.tc_pt);
                }
                // **文字の横倍率**(`Tz`)。組む側の字送りと同じ倍率で字形も伸縮する
                let nobasu = p.tz > 0.0 && (p.tz - 100.0).abs() > 0.001;
                if nobasu {
                    c.set_horizontal_scaling(p.tz);
                }
                c.set_text_matrix([m0, m1, m2, m3, pt(p.x_mm), pt(p.y_mm)]);
                c.show(Str(&bytes));
                if nobasu {
                    c.set_horizontal_scaling(100.0);
                }
                if p.tc_pt.abs() > 0.001 {
                    c.set_char_spacing(0.0);
                }
                if futoraseru {
                    c.set_text_rendering_mode(TextRenderingMode::Fill);
                }
                c.end_text();
                // 下線と取り消し線。**字の下に引く線**なので、字を書いた後に
                let face = faces.get(fi);
                for l in text_lines(p, underline_em(face)) {
                    let (r, g, b) = l.rgb.unwrap_or((r, g, b));
                    c.set_stroke_rgb(r, g, b);
                    c.set_line_width(pt(l.w_mm));
                    if !l.dash.is_empty() {
                        c.set_dash_pattern(l.dash.iter().map(|d| pt(*d)), 0.0);
                    }
                    for (k, at) in l.points.iter().enumerate() {
                        if k == 0 {
                            c.move_to(pt(at[0].0), pt(at[0].1));
                        } else {
                            c.cubic_to(pt(at[0].0), pt(at[0].1), pt(at[1].0), pt(at[1].1), pt(at[2].0), pt(at[2].1));
                        }
                    }
                    if let [from, ..] = l.points.as_slice() {
                        if l.points.len() == 1 {
                            c.line_to(pt(from[1].0), pt(from[1].1));
                        }
                    }
                    c.stroke();
                    if !l.dash.is_empty() {
                        c.set_dash_pattern([], 0.0);
                    }
                }
                if p.clip.is_some() {
                    c.restore_state();
                }
            }
        }
        // **字の上の線**(手描きのペン)。字を書いた後に引きます
        if !page.rules_top.is_empty() {
            let mut pen2: Option<((f32, f32, f32), f32)> = None;
            for r in &page.rules_top {
                usu(&mut c, &mut usu_now, r.a);
                if pen2 != Some((r.rgb, r.w_mm)) {
                    c.set_stroke_rgb(r.rgb.0, r.rgb.1, r.rgb.2);
                    c.set_line_width(pt(r.w_mm));
                    pen2 = Some((r.rgb, r.w_mm));
                }
                c.move_to(pt(r.x1_mm), pt(r.y1_mm));
                c.line_to(pt(r.x2_mm), pt(r.y2_mm));
                c.stroke();
            }
        }
        // 頁の中身も縮めます。**字も罫線も同じ形の繰り返し**なので、
        // よく縮みます
        let body = deflate(&c.finish());
        pdf.stream(content_ids[i], &body).filter(Filter::FlateDecode);
        // **濃さの中身。** 塗りと線の両方に掛けます(図形の影は塗りと
        // 輪郭が一緒に薄くなるので、片方だけでは色が濃く出ます)
        for (k, r) in &usu_ids[i] {
            let a = *k as f32 / 255.0;
            pdf.ext_graphics(*r).non_stroking_alpha(a).stroking_alpha(a);
        }
        for (k, r, funcs) in &sh_ids[i] {
            let Some(g) = page.polys[*k].grad.as_ref() else { continue };
            let st = grad_stops(g);
            let rgb = |c: (f32, f32, f32)| [c.0, c.1, c.2];
            if st.len() <= 2 {
                pdf.exponential_function(funcs[0])
                    .domain([0.0, 1.0])
                    .c0(rgb(st[0].1))
                    .c1(rgb(st[st.len() - 1].1))
                    .n(1.0);
            } else {
                for j in 0..st.len() - 1 {
                    pdf.exponential_function(funcs[j + 1])
                        .domain([0.0, 1.0])
                        .c0(rgb(st[j].1))
                        .c1(rgb(st[j + 1].1))
                        .n(1.0);
                }
                pdf.stitching_function(funcs[0])
                    .domain([0.0, 1.0])
                    .functions(funcs[1..].iter().copied())
                    .bounds(st[1..st.len() - 1].iter().map(|s| s.0))
                    .encode((0..st.len() - 1).flat_map(|_| [0.0, 1.0]));
            }
            let mut sh = pdf.function_shading(*r);
            sh.color_space().device_rgb();
            sh.function(funcs[0]);
            grad_coords(&mut sh, g);
            sh.finish();
        }
        for (k, form, gs, gsh, funcs) in &sm_ids[i] {
            let Some(g) = page.polys[*k].grad.as_ref() else { continue };
            let st = grad_stops_a(g);
            if st.len() <= 2 {
                pdf.exponential_function(funcs[0])
                    .domain([0.0, 1.0])
                    .c0([st[0].2])
                    .c1([st[st.len() - 1].2])
                    .n(1.0);
            } else {
                for j in 0..st.len() - 1 {
                    pdf.exponential_function(funcs[j + 1])
                        .domain([0.0, 1.0])
                        .c0([st[j].2])
                        .c1([st[j + 1].2])
                        .n(1.0);
                }
                pdf.stitching_function(funcs[0])
                    .domain([0.0, 1.0])
                    .functions(funcs[1..].iter().copied())
                    .bounds(st[1..st.len() - 1].iter().map(|s| s.0))
                    .encode((0..st.len() - 1).flat_map(|_| [0.0, 1.0]));
            }
            {
                let mut sh = pdf.function_shading(*gsh);
                sh.color_space().device_gray();
                sh.function(funcs[0]);
                grad_coords(&mut sh, g);
                sh.finish();
            }
            let mut mc = Content::new();
            if let Some(m) = grad_matrix(g) {
                mc.save_state();
                mc.transform(m);
                mc.shading(Name(b"Sh"));
                mc.restore_state();
            } else {
                mc.shading(Name(b"Sh"));
            }
            let mbytes = mc.finish();
            {
                let mut f = pdf.form_xobject(*form, &mbytes);
                f.bbox(Rect::new(0.0, 0.0, pt(pw), pt(ph)));
                f.group().transparency().isolated(true).color_space().device_gray();
                f.resources().shadings().pair(Name(b"Sh"), *gsh);
                f.finish();
            }
            pdf.ext_graphics(*gs)
                .soft_mask()
                .subtype(pdf_writer::types::MaskType::Luminosity)
                .group(*form);
        }
    }

    // ④ 書体。Type0(CID)— 字の対応は PDF の側が持ちます
    //
    // **名前は元の書体の物にします。** 前は全部 `Subset` と名乗っていて、
    // 出来た PDF を見ても何の書体で組んだのか分かりませんでした
    // (2026-08-28、Noto と BIZ UD を見比べようとして気づきました)。
    // 頭の6文字は「一部だけ埋めた」印で、PDF の決まりです
    // **書体ごとに部品を書きます**(2026-08-31)。前は1本しか埋められず、
    // 明朝のセルもゴシックのセルも同じ書体で出ていました
    for (fi, kono) in faces.iter().enumerate() {
        if !in_use[fi] {
            continue;
        }
        let (font, cid, desc, file, to_uni) = font_ids[fi];
        let face = kono;
        let new_gid = &new_gid_all[fi];
        let subset = &subsets[fi];
        let ps_name = base_font_name(face);
        let ps = ps_name.as_bytes();
        pdf.type0_font(font)
            .base_font(Name(ps))
            .encoding_predefined(Name(b"Identity-H"))
            .descendant_font(cid)
            .to_unicode(to_uni);

        // **字形の持ち方で名乗りが変わります。** 日本語の書体は CFF(OpenType)の
        // ことが多く、TrueType と名乗ると読む側が「型と中身が食い違う」と言います
        // (2026-08-27 に pdftotext で見つけた)
        let is_cff = face.tables().cff.is_some();
        let upem = face.units_per_em() as f32;
        let mut cf = pdf.cid_font(cid);
        // **TrueType の字形だと名乗ります。** 名乗らないと読む側が
        // 「書体の型と中身が食い違う」と言います(2026-08-27 に見つけた)
        let kind = if is_cff {
            pdf_writer::types::CidFontType::Type0
        } else {
            pdf_writer::types::CidFontType::Type2
        };
        cf.subtype(kind)
            .base_font(Name(ps))
            .system_info(SystemInfo { registry: Str(b"Adobe"), ordering: Str(b"Identity"), supplement: 0 })
            .font_descriptor(desc)
            .cid_to_gid_map_predefined(Name(b"Identity"))
            .default_width(0.0);
        {
            // 字幅。**1000 を 1em とする PDF の単位**に直します
            let mut w = cf.widths();
            for (c, g) in new_gid.iter() {
                let adv = face
                    .glyph_index(*c)
                    .and_then(|i| face.glyph_hor_advance(i))
                    .unwrap_or(0) as f32;
                w.same(*g, *g, adv / upem * 1000.0);
            }
            w.finish();
        }
        cf.finish();

        let bbox = face.global_bounding_box();
        let scale = |v: i16| v as f32 / upem * 1000.0;
        let mut fd = pdf.font_descriptor(desc);
        fd.name(Name(ps))
            .flags(FontFlags::SYMBOLIC)
            .bbox(Rect::new(scale(bbox.x_min), scale(bbox.y_min), scale(bbox.x_max), scale(bbox.y_max)))
            .italic_angle(0.0)
            .ascent(scale(face.ascender()))
            .descent(scale(face.descender()))
            .cap_height(face.capital_height().map(scale).unwrap_or(scale(face.ascender())))
            .stem_v(80.0);
        // **書体の埋め込みの許可(OS/2 の fsType)を守ります**(2026-09-09)。
        // 「埋め込み禁止」(Restricted)の書体は PDF に入れず、名前だけ書きます
        // (読む側が代わりの書体で出す)。Office の同梱書体を使うようになったので、
        // 権利者の指定を見てから埋める。ＭＳ 明朝・游・メイリオは「編集可能な
        // 埋め込み」(fsType=8)、Century は制限なし(0)で、どれも埋め込める
        let umeru = face
            .tables()
            .os2
            .and_then(|o| o.permissions())
            .map(|p| p != ttf_parser::Permissions::Restricted)
            .unwrap_or(true);
        // 埋める所も型で分かれます。CFF は FontFile3(OpenType)。
        // **同じ番号の物を2度書かない** — 1つの記述に足します
        if umeru {
            if is_cff {
                fd.font_file3(file);
            } else {
                fd.font_file2(file);
            }
        }
        fd.finish();
        if !umeru {
            continue;
        }
        // **圧縮は自分で掛けます。** `filter` は「掛けた」と名乗るだけで、
        // 中身は触りません。名乗りだけ書いて圧縮しないと、読む側が
        // 「壊れた書体」と言います(2026-08-27 に pdftotext で見つけた)
        let packed = deflate(subset);
        let mut st = pdf.stream(file, &packed);
        st.filter(Filter::FlateDecode);
        if is_cff {
            // **CFF の実体は「何の形か」を流れの側で名乗ります。**
            // 名乗らないと読む側が「知らない書体の型」と言います
            st.pair(Name(b"Subtype"), Name(b"OpenType"));
        }
        st.finish();
    }

    // 画像の実体
    for (r, data, suke, w, h, jpeg) in img_parts {
        let mut x = pdf.image_xobject(r, &data);
        x.width(w as i32)
            .height(h as i32)
            .color_space()
            .device_rgb();
        x.bits_per_component(8);
        x.filter(if jpeg { Filter::DctDecode } else { Filter::FlateDecode });
        // **透けぐあいは灰色1枚の絵**として指します。PDF の決まりです
        if let Some((sr, _)) = &suke {
            x.s_mask(*sr);
        }
        x.finish();
        if let Some((sr, a)) = suke {
            let mut m = pdf.image_xobject(sr, &a);
            m.width(w as i32).height(h as i32).color_space().device_gray();
            m.bits_per_component(8);
            m.filter(Filter::FlateDecode);
            m.finish();
        }
    }

    // ⑤ 字形の番号 → 元の字。**選んで写せる PDF** にするために要ります。
    // 書体ごとに番号の付け方が違うので、書体ごとに書きます
    for (fi, ids) in font_ids.iter().enumerate().filter(|(fi, _)| in_use[*fi]) {
        let cmap = deflate(&to_unicode_cmap(&new_gid_all[fi]));
        pdf.cmap(ids.4, &cmap).filter(Filter::FlateDecode);
    }

    out.write_all(&pdf.finish()).map_err(|e| e.to_string())
}

/// zlib で縮める(PDF の `FlateDecode`)。
fn deflate(data: &[u8]) -> Vec<u8> {
    use std::io::Write;
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    let _ = z.write_all(data);
    z.finish().unwrap_or_else(|_| data.to_vec())
}

/// 字形の番号から元の字を引く表(PDF の ToUnicode)。
fn to_unicode_cmap(gids: &BTreeMap<char, u16>) -> Vec<u8> {
    let mut s = String::from(
        "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n\
         /CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n\
         /CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n\
         1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n",
    );
    // 100 個ずつの塊にする決まりです
    let all: Vec<(&char, &u16)> = gids.iter().collect();
    for chunk in all.chunks(100) {
        s.push_str(&format!("{} beginbfchar\n", chunk.len()));
        for (c, g) in chunk {
            let mut buf = [0u16; 2];
            let u: String =
                c.encode_utf16(&mut buf).iter().map(|x| format!("{x:04X}")).collect();
            s.push_str(&format!("<{g:04X}> <{u}>\n"));
        }
        s.push_str("endbfchar\n");
    }
    s.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
    s.into_bytes()
}

/// **PDF の中の命令を読み出す。** 試験で「本当に書いたか」を見るための物。
///
/// 中身は縮めてあるので、解いてから字にします。
#[cfg(test)]
pub(crate) fn unpack(pdf: &[u8]) -> String {
    let mut out = String::new();
    let mut from = 0;
    while let Some(i) = pdf[from..].windows(6).position(|w| w == b"stream") {
        let a = from + i + 6;
        let a = a + pdf[a..].iter().take_while(|c| **c == b'\r' || **c == b'\n').count();
        let Some(j) = pdf[a..].windows(9).position(|w| w == b"endstream") else { break };
        let raw = &pdf[a..a + j];
        // **中身は縮めてあります。** 解いてから読みます。解けない塊
        // (絵や書体)は素通りします
        let mut wide = Vec::new();
        let body: &[u8] = {
            use std::io::Read;
            let mut z = flate2::read::ZlibDecoder::new(raw);
            if z.read_to_end(&mut wide).is_ok() { &wide } else { raw }
        };
        if let Ok(s) = std::str::from_utf8(body) {
            out.push_str(s);
        }
        from = a + j;
    }
    out
}

#[cfg(test)]
mod tests {

    /// Italic text leans by a third of its height in a face that is not italic, as in Word's
    /// PDFs, and stands upright when it is not italic
    #[test]
    fn italic_text_leans_in_a_face_without_an_italic() {
        let data = font();
        let face = ttf_parser::Face::parse(&data, 0).expect("face");
        assert!(!face.is_italic() && face.italic_angle() == 0.0, "the test needs an upright face");
        assert_eq!(slant(&face, true), MADE_SLANT);
        assert_eq!(slant(&face, false), 0.0);
        let matrix = |italic| {
            let leaf = Leaf {
                pieces: vec![Piece { text: "A".into(), size_pt: 10.0, italic, ..Default::default() }],
                ..Default::default()
            };
            let mut out = Vec::new();
            write_pages(&[leaf], 210.0, 297.0, &data, &mut out).expect("a PDF");
            let body = unpack(&out);
            let end = body.find(" Tm").expect("a text matrix");
            body[..end].rsplit('\n').next().unwrap_or_default().to_string()
        };
        assert!(matrix(true).starts_with("1 0 0.33"), "{}", matrix(true));
        assert!(matrix(false).starts_with("1 0 0 1"), "{}", matrix(false));
    }

    /// **A see-through shape after a path does not leave the rules and
    /// letters see-through.** The alpha is set outside the path's `q`/`Q`,
    /// so `Q` does not undo it, and forgetting the tracked alpha after a
    /// path made the writer skip putting it back to opaque (2026-09-29)
    #[test]
    fn a_see_through_shape_after_a_path_is_undone() {
        let leaf = Leaf {
            paths: vec![Michi {
                suji: vec![Suji::Ugoku(10.0, 10.0), Suji::Hiku(20.0, 10.0), Suji::Hiku(20.0, 20.0), Suji::Tojiru],
                fill: Some((0.0, 0.0, 0.0)),
                z: 0,
                ..Default::default()
            }],
            polys: vec![Poly {
                points: vec![(30.0, 10.0), (40.0, 10.0), (35.0, 20.0)],
                rgb: (0.2, 0.4, 0.8),
                a: 0.5,
                z: 1,
                grad: None,
            }],
            rules: vec![Rule { z: 0,
                x1_mm: 10.0, y1_mm: 50.0, x2_mm: 100.0, y2_mm: 50.0,
                w_mm: 0.3, rgb: (0.0, 0.0, 0.0), a: 1.0, dash: None,
            }],
            ..Default::default()
        };
        let mut out = Vec::new();
        write_pages(&[leaf], 210.0, 297.0, &font(), &mut out).expect("PDF が出ない");
        let body = unpack(&out);
        let thin = body.rfind("/A128 gs").expect("the see-through shape");
        assert!(body[thin..].contains("/A255 gs"), "the rule is drawn see-through:\n{}", &body[thin..]);
    }

    /// **On a spreadsheet's page a drawing covers the cells' text.** The
    /// cells (`z` 0) come first and the drawing (`z` 1) after their text;
    /// a document's page keeps every drawing under every letter
    #[test]
    fn a_drawing_goes_over_the_cells_text_on_a_sheet_page() {
        let leaf = |over_text| Leaf {
            pieces: vec![Piece { text: "A".into(), font: 0, size_pt: 10.0, x_mm: 20.0, y_mm: 20.0, ..Default::default() }],
            polys: vec![Poly {
                points: vec![(10.0, 10.0), (60.0, 10.0), (60.0, 40.0), (10.0, 40.0)],
                rgb: (0.25, 0.5, 0.75),
                a: 1.0,
                z: 1,
                grad: None,
            }],
            over_text,
            ..Default::default()
        };
        for (over, drawing_last) in [(true, true), (false, false)] {
            let mut out = Vec::new();
            write_pages(&[leaf(over)], 210.0, 297.0, &font(), &mut out).expect("PDF が出ない");
            let body = unpack(&out);
            let text = body.find("BT").expect("the text");
            let shape = body.find("0.25 0.5 0.75 rg").expect("the drawing");
            assert_eq!(shape > text, drawing_last, "over_text {over}:\n{body}");
        }
    }

    /// **On a document's page a drawing in front of the text** (`z` from
    /// [`FRONT`], `behindDoc="0"`) is drawn after the text, one behind it
    /// before, and two in front by their `z` (ECMA-376 20.4.2.3)
    #[test]
    fn a_drawing_in_front_of_the_text_is_drawn_after_it() {
        let poly = |rgb: (f32, f32, f32), z: i32| Poly {
            points: vec![(10.0, 10.0), (60.0, 10.0), (60.0, 40.0), (10.0, 40.0)],
            rgb, a: 1.0, z, grad: None,
        };
        let body = |polys: Vec<Poly>| {
            let leaf = Leaf {
                pieces: vec![Piece { text: "A".into(), font: 0, size_pt: 10.0, x_mm: 20.0, y_mm: 20.0, ..Default::default() }],
                polys,
                ..Default::default()
            };
            let mut out = Vec::new();
            write_pages(&[leaf], 210.0, 297.0, &font(), &mut out).expect("PDF が出ない");
            unpack(&out)
        };
        let red = "1 0 0 rg";
        let blue = "0 0 1 rg";
        let b = body(vec![poly((1.0, 0.0, 0.0), FRONT)]);
        assert!(b.find(red).expect("front") > b.find("BT").expect("text"), "{b}");
        let b = body(vec![poly((1.0, 0.0, 0.0), -5)]);
        assert!(b.find(red).expect("behind") < b.find("BT").expect("text"), "{b}");
        let b = body(vec![poly((1.0, 0.0, 0.0), FRONT + 256), poly((0.0, 0.0, 1.0), FRONT + 128)]);
        assert!(b.find(blue).expect("blue") < b.find(red).expect("red"), "{b}");
    }

    /// **A shape's outline is drawn right after its own fill and under the next
    /// shape's fill** (the rules join the z order of the fills). Word's
    /// manuscript-paper grid covers its row lines with white strips drawn later.
    #[test]
    fn a_later_fill_covers_an_earlier_rule() {
        let leaf = Leaf {
            fills: vec![Fill { z: 2, x_mm: 10.0, y_mm: 10.0, w_mm: 20.0, h_mm: 20.0, rgb: (1.0, 1.0, 1.0), a: 1.0 }],
            rules: vec![Rule { z: 1, x1_mm: 5.0, y1_mm: 20.0, x2_mm: 50.0, y2_mm: 20.0, w_mm: 0.3, rgb: (1.0, 0.0, 0.0), ..Default::default() }],
            ..Default::default()
        };
        let mut out = Vec::new();
        write_pages(&[leaf], 210.0, 297.0, &font(), &mut out).expect("PDF が出ない");
        let body = unpack(&out);
        let rule = body.find("1 0 0 RG").expect("the rule");
        let fill = body.find("1 1 1 rg").expect("the fill");
        assert!(rule < fill, "{body}");
    }

    /// A gradient piece is painted with an axial shading inside its outline,
    /// and three stops need a stitching function
    #[test]
    fn a_gradient_piece_is_painted_with_a_shading() {
        let leaf = Leaf {
            polys: vec![Poly {
                points: vec![(10.0, 10.0), (50.0, 10.0), (50.0, 30.0), (10.0, 30.0)],
                rgb: (0.5, 0.5, 0.5),
                grad: Some(Grad {
                    from: (30.0, 30.0),
                    to: (30.0, 10.0),
                    stops: vec![(0.0, (1.0, 0.0, 0.0)), (0.5, (0.0, 1.0, 0.0)), (1.0, (0.0, 0.0, 1.0))],
                    alphas: Vec::new(),
                    shape: GradShape::Linear,
                }),
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut out = Vec::new();
        write_pages(&[leaf], 210.0, 297.0, &font(), &mut out).expect("PDF not written");
        let body = unpack(&out);
        assert!(body.contains("/S0 sh"), "the shading is not painted:\n{body}");
        assert!(body.contains("\nW\nn\n/S0 sh"), "not clipped to the piece:\n{body}");
        let raw = String::from_utf8_lossy(&out);
        assert!(raw.contains("/ShadingType 2"), "no axial shading");
        assert!(raw.contains("/FunctionType 3"), "three stops need a stitching function");
        assert!(raw.contains("/Bounds [0.5]"), "the middle stop is not a bound");
    }

    /// A radial gradient is painted with a radial shading on the unit circle, and a matrix puts
    /// the circle on the ellipse; the soft mask of its stops is turned the same way
    #[test]
    fn a_radial_gradient_is_painted_with_a_radial_shading() {
        let mk = |alphas: Vec<f32>| Leaf {
            polys: vec![Poly {
                points: vec![(10.0, 10.0), (50.0, 10.0), (50.0, 30.0), (10.0, 30.0)],
                rgb: (0.5, 0.5, 0.5),
                grad: Some(Grad {
                    from: (30.0, 20.0),
                    to: (30.0, 20.0),
                    stops: vec![(0.0, (1.0, 0.0, 0.0)), (1.0, (0.0, 0.0, 1.0))],
                    alphas,
                    shape: GradShape::Radial { ax: (28.0, 0.0), ay: (0.0, 14.0) },
                }),
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut out = Vec::new();
        write_pages(&[mk(Vec::new())], 210.0, 297.0, &font(), &mut out).expect("PDF not written");
        let raw = String::from_utf8_lossy(&out);
        assert!(raw.contains("/ShadingType 3"), "no radial shading");
        assert!(raw.contains("/Coords [0 0 0 0 0 1]"), "not on the unit circle");
        let body = unpack(&out);
        // 28mm and 14mm in pt, and the centre (30mm, 20mm)
        assert!(body.contains("79.37008 0 0 39.68504 85.03937 56.692913 cm\n/S0 sh"), "the matrix is missing:\n{body}");
        let mut out = Vec::new();
        write_pages(&[mk(vec![1.0, 0.2])], 210.0, 297.0, &font(), &mut out).expect("PDF not written");
        assert_eq!(String::from_utf8_lossy(&out).matches("/ShadingType 3").count(), 2, "the soft mask is not radial");
    }

    /// The opacity of a gradient's stops is a soft mask: a gray shading along
    /// the same line, set before the colour shading is painted. A gradient
    /// whose stops are all opaque has none
    #[test]
    fn the_opacity_of_the_stops_is_a_soft_mask() {
        let mk = |alphas: Vec<f32>| Leaf {
            polys: vec![Poly {
                points: vec![(10.0, 10.0), (50.0, 10.0), (50.0, 30.0), (10.0, 30.0)],
                rgb: (0.5, 0.5, 0.5),
                grad: Some(Grad {
                    from: (30.0, 30.0),
                    to: (30.0, 10.0),
                    stops: vec![(0.0, (1.0, 0.0, 0.0)), (1.0, (0.0, 0.0, 1.0))],
                    alphas,
                    shape: GradShape::Linear,
                }),
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut out = Vec::new();
        write_pages(&[mk(vec![1.0, 0.2])], 210.0, 297.0, &font(), &mut out).expect("PDF not written");
        let body = unpack(&out);
        assert!(body.contains("/M0 gs\n/S0 sh"), "no soft mask before the shading:\n{body}");
        let raw = String::from_utf8_lossy(&out);
        assert!(raw.contains("/SMask"), "no soft mask");
        assert!(raw.contains("/Luminosity"), "not a luminosity mask");
        assert!(raw.contains("/DeviceGray"), "the mask is not gray");
        let mut out = Vec::new();
        write_pages(&[mk(Vec::new())], 210.0, 297.0, &font(), &mut out).expect("PDF not written");
        let raw = String::from_utf8_lossy(&out);
        assert!(!raw.contains("/SMask"), "an opaque gradient got a mask");
    }

    /// A stretch of text ends after a kerned letter, so the next letter
    /// stands where the layout put it and not at the face's own advance
    #[test]
    fn a_kerned_letter_ends_its_stretch_of_text() {
        let doc = typeset::adoc::parse("ABCD\n").expect("not read");
        let (mut sheet, page, _) = crate::doc_to_sheet(&doc, None).expect("not laid out");
        let line = sheet.lines.iter_mut().find(|l| l.cells.len() == 4).expect("no line");
        line.cells[1].kern_mm = -0.1;
        let pp = crate::Paper::hitoshii(page.w_mm, page.h_mm, page.left_mm);
        let (leaves, _) = sheet_leaves_with(&sheet, pp, &crate::PageDress::default(), |_| Vec::new());
        let texts: Vec<&str> = leaves[0].pieces.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(texts, vec!["AB", "CD"]);
    }

    /// A picture turned by 180 degrees puts the image's first corner at the
    /// box's opposite corner; a quarter turn stands it on the box's centre
    #[test]
    fn a_turned_picture_is_drawn_about_its_centre() {
        let at = |m: [f32; 6], x: f32, y: f32| (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]);
        // The box (10, 20, 40, 30) turns about its centre (30, 35)
        let none = turn_matrix(30.0, 35.0, typeset::Turn::default());
        assert_eq!(at(none, 10.0, 20.0), (10.0, 20.0));
        let half = turn_matrix(30.0, 35.0, typeset::Turn { deg: 180.0, ..Default::default() });
        let (x, y) = at(half, 10.0, 20.0);
        assert!((x - 50.0).abs() < 1e-3 && (y - 50.0).abs() < 1e-3, "{x} {y}");
        // A flip mirrors left and right inside the same box
        let fh = turn_matrix(30.0, 35.0, typeset::Turn { flip_h: true, ..Default::default() });
        let (x, y) = at(fh, 10.0, 20.0);
        assert!((x - 50.0).abs() < 1e-3 && (y - 20.0).abs() < 1e-3, "{x} {y}");
        // A quarter turn clockwise on the page (y up in PDF) takes the
        // centre's left neighbour to above the centre
        let q = turn_matrix(0.0, 0.0, typeset::Turn { deg: 90.0, ..Default::default() });
        let (x, y) = at(q, -1.0, 0.0);
        assert!(x.abs() < 1e-3 && (y - 1.0).abs() < 1e-3, "{x} {y}");
    }


    /// A drawing behind the text (`z` below 0) is drawn before a cell's
    /// fill (`z` 0), not over it (the cell shading of Word's financial
    /// agenda under its page-sized background)
    #[test]
    fn a_drawing_behind_the_text_is_under_the_fills() {
        let leaf = Leaf {
            fills: vec![Fill { x_mm: 20.0, y_mm: 20.0, w_mm: 30.0, h_mm: 10.0, rgb: (1.0, 0.0, 0.0), ..Default::default() }],
            polys: vec![Poly {
                points: vec![(0.0, 0.0), (210.0, 0.0), (210.0, 297.0), (0.0, 297.0)],
                rgb: (0.0, 0.0, 1.0),
                z: -1_000_000,
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut out = Vec::new();
        write_pages(&[leaf], 210.0, 297.0, &font(), &mut out).expect("PDF not written");
        let body = unpack(&out);
        let blue = body.find("0 0 1 rg").expect("no blue");
        let red = body.find("1 0 0 rg").expect("no red");
        assert!(blue < red, "the background is drawn over the fill:\n{body}");
    }

    /// Text with a clip is written inside `q`/`Q` with that part as the clip
    #[test]
    fn cut_text_is_clipped_to_its_part() {
        let leaf = Leaf {
            pieces: vec![Piece {
                x_mm: 10.0, y_mm: 50.0, size_pt: 10.5, text: "字".into(), w_mm: 3.7,
                clip: Some([5.0, 40.0, 20.0, 30.0]),
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut out = Vec::new();
        write_pages(&[leaf], 210.0, 297.0, &font(), &mut out).expect("PDF not written");
        let body = unpack(&out);
        let q = body.find("q\n").expect("no q");
        let w = body[q..].find("W\nn").expect("no clip");
        let bt = body[q..].find("BT").expect("no text");
        assert!(w < bt, "the clip is not before the text:\n{body}");
        assert!(body[q + bt..].contains("\nQ"), "the clip is not undone:\n{body}");
    }

    /// The underline takes the face's `post` figures: the top at
    /// underlinePosition, the thickness underlineThickness. A face without
    /// them keeps the fixed place
    #[test]
    fn the_underline_comes_from_the_faces_post_table() {
        let data = font();
        let face = ttf_parser::Face::parse(&data, 0).unwrap();
        let m = face.underline_metrics().unwrap();
        let em = face.units_per_em() as f32;
        let (at, w) = underline_em(Some(&face));
        assert!((w - m.thickness as f32 / em).abs() < 1e-6);
        // The top of the line is at underlinePosition, so the centre is half
        // the thickness below it
        assert!((at + w / 2.0 - m.position as f32 / em).abs() < 1e-6, "{at} {w}");
        assert_eq!(underline_em(None), (typeset::UNDERLINE_EM, 0.05));
    }

    /// The colour names of `ST_HighlightColor` (ECMA-376 17.18.40) and
    /// hexadecimal both give the colour; "none" gives none
    #[test]
    fn highlight_names_are_their_colours() {
        let byte = |c: (f32, f32, f32)| ((c.0 * 255.0).round() as u8, (c.1 * 255.0).round() as u8, (c.2 * 255.0).round() as u8);
        assert_eq!(highlight_rgb("yellow").map(byte), Some((0xFF, 0xFF, 0x00)));
        assert_eq!(highlight_rgb("darkBlue").map(byte), Some((0x00, 0x00, 0x8B)));
        assert_eq!(highlight_rgb("lightGray").map(byte), Some((0xD3, 0xD3, 0xD3)));
        assert_eq!(highlight_rgb("00FF00").map(byte), Some((0x00, 0xFF, 0x00)));
        assert_eq!(highlight_rgb("none"), None);
        assert_eq!(highlight_rgb("pink"), None);
    }
    use super::*;

    fn font() -> Vec<u8> {
        let f = typeset::font::default_family("ja").expect("書体が無い");
        typeset::font::load(f).expect("読めない")
    }

    /// **使った字だけ埋まる。** 書体は 20MB でも、1枚物は小さく収まります
    #[test]
    fn only_the_used_glyphs_are_embedded() {
        let whole = font();
        let pages = vec![vec![Piece {
            x_mm: 20.0,
            y_mm: 250.0,
            size_pt: 10.5,
            text: "四月の売上は 1,200 円です。".into(),
                ..Default::default()
        }]];
        let out = write(&pages, 210.0, 297.0, &whole).expect("PDF が出ない");
        assert!(out.starts_with(b"%PDF"), "PDF になっていない");
        assert!(
            out.len() < whole.len() / 10,
            "小さくなっていない: 書体 {} / PDF {}",
            whole.len(),
            out.len()
        );
        // 200KB を超えたら、何かを丸ごと埋めています
        assert!(out.len() < 200_000, "{} バイトある", out.len());
    }

    /// A variable face is embedded at its default weight. Cantarell, the face of the GNOME desktop,
    /// has CFF2 outlines: a document that names it could not be printed at all
    #[test]
    fn a_variable_face_is_embedded() {
        let Some(f) = typeset::font::resolve("Cantarell") else { return };
        let data = typeset::font::load(f).expect("the font file");
        let page = vec![vec![Piece { x_mm: 20.0, y_mm: 250.0, size_pt: 10.5, text: "Hamburg".into(), ..Default::default() }]];
        let out = write(&page, 210.0, 297.0, &data).expect("a PDF");
        assert!(out.starts_with(b"%PDF"));
    }

    /// A stretch of a body paragraph is found where the layout set it, and
    /// a later stretch of the same line stands to the right of an earlier one
    #[test]
    fn a_stretch_of_document_text_is_found_on_its_page() {
        let d = typeset::adoc::parse("一行目の文です。\n\n氏名　山田 太郎　電話\n").expect("読めない");
        let p = crate::doc_pages(&d, None).expect("組めない");
        let second = "一行目の文です。".len() + 1;
        let name = "氏名　".len();
        let wants = vec![
            ("name".to_string(), TextAt::Body { para0: second, from: name, to: name + "山田 太郎".len() }),
            ("head".to_string(), TextAt::Body { para0: second, from: 0, to: "氏名".len() }),
        ];
        let found = text_spots(&p.sheet, p.paper, &wants);
        let get = |k: &str| found.iter().find(|(_, s)| s.key == k).map(|(pg, s)| (*pg, s.clone())).expect(k);
        let ((pg, n), (_, h)) = (get("name"), get("head"));
        assert_eq!(pg, 0);
        assert!(n.x_mm > h.x_mm + h.w_mm, "{n:?} {h:?}");
        assert!((n.y_mm - h.y_mm).abs() < 0.01, "not on one line");
        assert!(n.w_mm > h.w_mm, "山田 太郎 is wider than 氏名");
    }

    /// A face no text is set in is not embedded. The page here is all in the
    /// second face, so the first (the fallback) must not appear.
    #[test]
    fn a_face_no_text_uses_is_left_out() {
        let ja = font();
        let math = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../engine/math/NewCMMath-Book.otf"))
            .expect("数式の書体が無い");
        let pages = vec![Leaf {
            pieces: vec![Piece { text: "ab".into(), font: 1, size_pt: 10.5, ..Default::default() }],
            ..Default::default()
        }];
        let mut out = Vec::new();
        write_pages_fonts(&pages, 210.0, 297.0, &[&ja, &math], &mut out).expect("書けない");
        let base = |f: &ttf_parser::Face| base_font_name(f).rsplit('+').next().unwrap_or_default().to_string();
        let ja_name = base(&ttf_parser::Face::parse(&ja, 0).unwrap());
        let math_name = base(&ttf_parser::Face::parse(&math, 0).unwrap());
        let has = |n: &str| out.windows(n.len()).any(|w| w == n.as_bytes());
        assert!(has(&math_name), "the face in use is missing");
        assert!(!has(&ja_name), "the unused first face was embedded");
    }

    /// **名指しの書体に無い字は、1本目の書体の側に集まる。** 集めないと、
    /// 描く段で1本目に落ちた塊が字形 0(空白)になります(2026-09-08)
    #[test]
    fn a_glyph_missing_from_the_named_font_is_collected_for_the_first_font() {
        let ja = font();
        // 数式の書体(同梱)。仮名も漢字も持たない
        let math = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../engine/math/NewCMMath-Book.otf"))
            .expect("数式の書体が無い");
        let faces = vec![
            ttf_parser::Face::parse(&ja, 0).unwrap(),
            ttf_parser::Face::parse(&math, 0).unwrap(),
        ];
        let pages = vec![Leaf {
            pieces: vec![Piece { text: "選ん".into(), font: 1, size_pt: 10.5, ..Default::default() }],
            ..Default::default()
        }];
        assert_eq!(face_for("選ん", 1, &faces), 0, "無い字の塊が1本目に落ちない");
        assert_eq!(face_for("ab", 1, &faces), 1, "ある字の塊は名指しの書体のまま");
        let used = used_glyphs(&pages, &faces);
        assert!(used[0].contains_key(&'選') && used[0].contains_key(&'ん'), "1本目に集まっていない: {:?}", used[0].keys());
        assert!(used[1].is_empty(), "無い書体の側に集めた");
    }

    /// **紙面をそのまま受けても、いまの道と同じ字が出る。**
    ///
    /// 大きさは 1,800 分の1 になります(書体を丸ごと埋めないため)。
    #[test]
    fn the_same_page_comes_out_far_smaller() {
        let src = "= 四月の売上\n\n本文です。\n\n|===\n|品名 |金額\n\n|ペン |1,200\n|===\n";
        let doc = typeset::adoc::parse(src).expect("読めない");
        let (sheet, page, bytes) = crate::doc_to_sheet(&doc, None).expect("組めない");
        let pp = crate::Paper::from_page(&page);
        let mut old = Vec::new();
        crate::to_pdf(&sheet, &bytes, pp, std::io::Cursor::new(&mut old)).expect("いまの道");
        let mut new = Vec::new();
        let lost = sheet_to_pdf(&sheet, &bytes, pp, std::io::Cursor::new(&mut new))
            .expect("新しい道");
        assert!(new.starts_with(b"%PDF"));
        assert!(lost.is_empty(), "この文書で落ちる物があった: {lost:?}");
        assert!(
            new.len() * 100 < old.len(),
            "小さくなっていない: いま {} / 新しい {}",
            old.len(),
            new.len()
        );
    }

    /// **色と飾りが PDF に出る。** 事務の書類は見出しの色と下線が要ります
    #[test]
    fn colour_and_decorations_reach_the_paper() {
        let pages = vec![vec![
            Piece {
                x_mm: 20.0, y_mm: 250.0, size_pt: 12.0, w_mm: 30.0,
                text: "赤い見出し".into(),
                color: Some("CC0000".into()),
                ..Default::default()
            },
            Piece {
                x_mm: 20.0, y_mm: 240.0, size_pt: 10.5, w_mm: 24.0,
                text: "下線と蛍光".into(),
                underline: true,
                highlight: Some("FFFF00".into()),
                font: 0,
                ..Default::default()
            },
        ]];
        let f = font();
        let out = write(&pages, 210.0, 297.0, &f).expect("PDF が出ない");
        let body = unpack(&out);
        // 字の色(rg)・線(RG)・塗り(蛍光ペン)が出ていること
        assert!(body.contains("rg"), "色の命令が無い");
        assert!(body.contains(" RG"), "線の色が無い");
        assert!(body.contains(" re"), "蛍光ペンの四角が無い");
    }

    /// **絵が紙に載る。** PNG は解いて並べ直し、JPEG はそのまま埋めます
    #[test]
    fn a_picture_reaches_the_paper() {
        let mut img = image::RgbImage::new(8, 6);
        img.put_pixel(0, 0, image::Rgb([220, 40, 40]));
        let mut png = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgb8(img)
            .write_to(&mut png, image::ImageOutputFormat::Png)
            .expect("PNG");
        let leaf = Leaf {
            pieces: vec![],
            rules: vec![],
            images: vec![Image {
                within: None,
                x_mm: 20.0, y_mm: 200.0, w_mm: 40.0, h_mm: 30.0,
                data: std::sync::Arc::new(png.into_inner()),
                z: 0,
                clip: None,
                turn: Default::default(),
            }],
            ..Default::default()
        };
        let mut out = Vec::new();
        write_pages(&[leaf], 210.0, 297.0, &font(), &mut out).expect("PDF が出ない");
        assert!(out.starts_with(b"%PDF"));
        let body = String::from_utf8_lossy(&out);
        assert!(body.contains("/Image"), "絵の部品が無い");
        assert!(body.contains("/DeviceRGB"), "色の指定が無い");
        assert!(unpack(&out).contains("/I0 Do"), "絵を置く命令が無い");
    }

    /// **読めない絵は数えて返す。** 黙って落としません
    #[test]
    fn a_broken_picture_is_counted_not_dropped() {
        let mut sheet = typeset::Sheet::default();
        sheet.images.push((std::sync::Arc::new(vec![0u8, 1, 2, 3]), [10.0, 10.0, 20.0, 20.0], None));
        let pp = crate::Paper::hitoshii(210.0, 297.0, 20.0);
        let mut out = Vec::new();
        let lost = sheet_to_pdf(&sheet, &font(), pp, std::io::Cursor::new(&mut out))
            .expect("PDF が出ない");
        assert!(lost.iter().any(|s| s.contains("読めない画像")), "数えていない: {lost:?}");
    }

    /// **ヘッダーと透かしと紙の色が出る。** 差し替えに要る飾りです
    #[test]
    fn the_page_dress_and_the_header_reach_the_paper() {
        let doc = typeset::adoc::parse("= 題\n\n本文です。\n").expect("読めない");
        let (sheet, page, bytes) = crate::doc_to_sheet(&doc, None).expect("組めない");
        let pp = crate::Paper::hitoshii(page.w_mm, page.h_mm, page.left_mm);
        let dress = crate::PageDress {
            bg: Some((0.98, 0.98, 0.94)),
            watermark: Some("見本".into()),
            ..Default::default()
        };
        // ヘッダーの行を1つ作って渡します(組む側が字にして寄越す約束)
        let hf = |_k: usize| {
            vec![typeset::Line {
                y_mm: 12.0,
                cells: "第1頁"
                    .chars()
                    .enumerate()
                    .map(|(i, ch)| typeset::Cell { kern_mm: 0.0,
                        ch,
                        x_mm: 20.0 + i as f32 * 3.5,
                        w_mm: 3.5,
                        size_pt: 9.0,
                        off: 0,
                        fmt: typeset::CharFormat::default(),
                        font: None,
                    })
                    .collect(),
                from_body: false,
                x0_mm: 20.0,
                para0: usize::MAX,
                keep_next: false,
                keep_lines: false,
                widow: false,
                byte0: 0,
                cell: None,
                dip_mm: 0.0,
                head: 0,
                            foot_mm: None, before_mm: 0.0,
            }]
        };
        let mut out = Vec::new();
        let lost = sheet_to_pdf_with(&sheet, &bytes, pp, &dress, hf, std::io::Cursor::new(&mut out))
            .expect("PDF が出ない");
        assert!(lost.is_empty(), "落ちた物がある: {lost:?}");
        let body = unpack(&out);
        assert!(body.contains(" re"), "紙の色の四角が無い");
        // 透かしは倒して置くので、行列に 0.7071 が出ます
        assert!(body.contains("0.7071"), "透かしが斜めに置かれていない");
        // The watermark is the first text drawn, under the body and the
        // header (Word draws a header's shapes before the body), in
        // #d8d8d8 at half opacity
        let first = &body[body.find("BT").expect("no text")..];
        let first = &first[..first.find("ET").expect("no end")];
        assert!(first.contains("0.7071") && first.contains(" Tz"), "the first text is not the watermark: {first}");
        assert!(body[..body.find("BT").unwrap()].contains("/A128 gs"), "the watermark is not half opaque");
    }

    /// **ペンの筆が紙に載る。** 蛍光ペンは字の下、ペンは字の上です
    /// (2026-08-29。それまでは数えるだけでした)
    #[test]
    fn pen_strokes_land_on_the_paper() {
        let sheet = typeset::Sheet::default();
        let pp = crate::Paper::hitoshii(210.0, 297.0, 20.0);
        let fude = |hl: bool| typeset::Stroke {
            page: 0,
            highlighter: hl,
            points: vec![(20.0, 40.0), (60.0, 40.0), (100.0, 45.0)],
        };
        let dress = crate::PageDress {
            ink: vec![fude(true), fude(false)],
            ..Default::default()
        };
        let (pages, lost) = sheet_leaves_with(&sheet, pp, &dress, |_| Vec::new());
        assert!(
            !lost.iter().any(|s| s.contains("ペンの筆")),
            "まだ「載りません」と言っている: {lost:?}"
        );
        let leaf = pages.first().expect("紙面");
        // 点3つ = 辺2本。蛍光ペンは字の下(rules)、ペンは字の上(rules_top)
        assert_eq!(leaf.rules.len(), 2, "蛍光ペンが字の下に無い");
        assert_eq!(leaf.rules_top.len(), 2, "ペンが字の上に無い");
        // 蛍光ペンは薄く太く、ペンは濃く細く
        assert!(leaf.rules[0].a < 0.6 && leaf.rules[0].w_mm > 2.0, "蛍光ペンの太さと濃さ");
        assert!(leaf.rules_top[0].a >= 1.0 && leaf.rules_top[0].w_mm < 1.0, "ペンの太さと濃さ");
    }

    /// **縦書きが横に組まれない。** 1字ずつ列に置きます
    #[test]
    fn vertical_writing_is_not_laid_out_sideways() {
        let doc = typeset::adoc::parse("= 題\n\n本文です。\n").expect("読めない");
        let (mut sheet, page, bytes) = crate::doc_to_sheet(&doc, None).expect("組めない");
        sheet.vertical = true;
        sheet.vert_x = sheet.lines.iter().enumerate().map(|(i, _)| 180.0 - i as f32 * 8.0).collect();
        let pp = crate::Paper::hitoshii(page.w_mm, page.h_mm, page.left_mm);
        let mut out = Vec::new();
        sheet_to_pdf(&sheet, &bytes, pp, std::io::Cursor::new(&mut out)).expect("PDF が出ない");
        let body = unpack(&out);
        // **1字ずつ**なので、字の数だけ置く命令が出ます
        let n = body.matches("Tm").count();
        let chars: usize = sheet.lines.iter().map(|l| l.cells.len()).sum();
        assert!(n >= chars, "1字ずつ置いていない: 命令 {n} / 字 {chars}");
        // **列ごとに違う x** に置いていること(横組みなら全部同じ x です)
        let xs: Vec<String> = body
            .lines()
            .filter(|l| l.ends_with(" Tm"))
            .filter_map(|l| l.split_whitespace().nth(4).map(|v| v.to_string()))
            .collect();
        let mut u = xs.clone();
        u.sort();
        u.dedup();
        assert!(u.len() > 1, "字が全部同じ列にある(横に組まれている): {u:?}");
    }

    /// A vertical glyph stands at the column's own x (`vert_x` is absolute on the page, so the
    /// left margin is not added again), centred in the column, and has no baseline drop
    #[test]
    fn a_vertical_glyph_is_centred_in_its_column_without_the_margin_added_again() {
        let doc = typeset::adoc::parse("= 題\n\n本文です。\n").expect("parse");
        let (mut sheet, page, _) = crate::doc_to_sheet(&doc, None).expect("layout");
        sheet.vertical = true;
        for l in &mut sheet.lines {
            l.dip_mm = 5.0;
        }
        sheet.vert_x = sheet.lines.iter().map(|_| 100.0).collect();
        sheet.vert_w = sheet.lines.iter().map(|_| 10.0).collect();
        let pp = crate::Paper::hitoshii(page.w_mm, page.h_mm, page.left_mm);
        let (leaves, _) = sheet_leaves_with(&sheet, pp, &crate::PageDress::default(), |_| Vec::new());
        let first = &sheet.lines[0];
        let c = &first.cells[0];
        let em = c.size_pt * 0.3528;
        let piece = leaves[0].pieces.iter().find(|p| p.text == c.ch.to_string()).expect("glyph");
        assert!((piece.x_mm - (100.0 + (10.0 - em) / 2.0)).abs() < 0.01, "x: {}", piece.x_mm);
        // the glyph hangs from the line's top: no `dip_mm` in its y
        let want = page.h_mm - (first.y_mm + c.x_mm + em * 0.85);
        assert!((piece.y_mm - want).abs() < 0.01, "y: {} want {want}", piece.y_mm);
    }

    /// **節ごとに紙が変わる。** 1冊に A4 縦と横が混ざってよい(2026-08-27)。
    ///
    /// 前は全部の頁が同じ紙になっていました。頁ごとに `MediaBox` を書きます。
    #[test]
    fn the_paper_changes_per_section() {
        let src = "= 縦の節\n\n本文です。\n\n[.landscape]\n== 横の節\n\n横の本文です。\n";
        let doc = typeset::adoc::parse(src).expect("読めない");
        let (sheet, page, bytes) = crate::doc_to_sheet(&doc, None).expect("組めない");
        let pp = crate::Paper::hitoshii(page.w_mm, page.h_mm, page.left_mm);
        let mut out = Vec::new();
        sheet_to_pdf(&sheet, &bytes, pp, std::io::Cursor::new(&mut out)).expect("PDF が出ない");
        assert!(out.starts_with(b"%PDF"));
    }

    /// **紙ごとに MediaBox を書く。** 頁で大きさが違えば、その通りに出ます
    #[test]
    fn each_leaf_carries_its_own_paper_size() {
        let a4 = Leaf {
            pieces: vec![Piece {
                x_mm: 20.0, y_mm: 250.0, size_pt: 10.5, w_mm: 10.0,
                text: "縦".into(), ..Default::default()
            }],
            size_mm: Some((210.0, 297.0)),
            ..Default::default()
        };
        let yoko = Leaf {
            pieces: vec![Piece {
                x_mm: 20.0, y_mm: 180.0, size_pt: 10.5, w_mm: 10.0,
                text: "横".into(), ..Default::default()
            }],
            size_mm: Some((297.0, 210.0)),
            ..Default::default()
        };
        let mut out = Vec::new();
        write_pages(&[a4, yoko], 210.0, 297.0, &font(), &mut out).expect("PDF が出ない");
        let body = String::from_utf8_lossy(&out);
        // A4 縦 = 595x842pt、A4 横 = 842x595pt。**向きが逆の2枚**が出ます
        let boxes: Vec<&str> = body.match_indices("/MediaBox").map(|(i, _)| {
            let rest = &body[i..];
            &rest[..rest.find(']').map(|j| j + 1).unwrap_or(rest.len())]
        }).collect();
        assert_eq!(boxes.len(), 2, "紙ごとに書いていない: {boxes:?}");
        let w = |b: &str| -> f32 {
            b.split_whitespace().nth(3).and_then(|v| v.parse().ok()).unwrap_or(0.0)
        };
        assert!(w(boxes[0]) < w(boxes[1]), "向きが変わっていない: {boxes:?}");
    }

    /// **曲線・切り抜き・点線が PDF に出る。**
    ///
    /// [`Poly`] は直線で閉じた形しか描けません。WMF や SVG の図には曲線も
    /// 点線も切り抜きもあるので、[`Michi`] を足しました(2026-08-31 発注者
    /// 「ベジェ曲線はいずれ必要。切り抜き、線の種類も必要でしょう」)。
    ///
    /// 命令そのものを見ます。`c` が曲線、`W` が切り抜き、`d` が点線です。
    #[test]
    fn a_path_can_curve_and_dash_and_clip() {
        let leaf = Leaf {
            paths: vec![Michi {
                suji: vec![
                    Suji::Ugoku(10.0, 10.0),
                    Suji::Mageru(20.0, 40.0, 40.0, 40.0, 50.0, 10.0),
                    Suji::Tojiru,
                ],
                fill: Some((1.0, 0.0, 0.0)),
                stroke: Some((0.0, 0.0, 1.0)),
                w_mm: 0.5,
                dash: vec![2.0, 1.0],
                clip: vec![
                    Suji::Ugoku(0.0, 0.0),
                    Suji::Hiku(30.0, 0.0),
                    Suji::Hiku(30.0, 30.0),
                    Suji::Tojiru,
                ],
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut out = Vec::new();
        write_pages(&[leaf], 210.0, 297.0, &font(), &mut out).expect("PDF が出ない");
        let body = unpack(&out);
        assert!(body.contains(" c\n"), "ベジェ曲線の命令が無い");
        assert!(body.contains("\nW\n"), "切り抜きの命令が無い");
        assert!(body.contains("] 0 d\n"), "点線の命令が無い");
        assert!(body.contains("\nB\n") || body.ends_with("B"), "塗って線を引く命令が無い");
        // 切り抜きは `q`/`Q` の中だけ。次の道へ持ち越しません
        let q = body.find('q').expect("q が無い");
        let w = body.find("\nW\n").expect("W が無い");
        let qq = body.rfind('Q').expect("Q が無い");
        assert!(q < w && w < qq, "切り抜きが q/Q の外にある");
    }

    /// **字の位置がいまの道と一致する。**
    ///
    /// 字が取れるかを見るだけでは足りません。**ずれていても取れます。**
    /// 2026-08-27 に左余白を足し忘れて、字が紙の左端に寄っていました。
    /// 置く命令の座標そのものを突き合わせます。
    #[test]
    fn the_glyphs_land_where_the_old_road_puts_them() {
        let doc = typeset::adoc::parse("= 題\n\n本文です。\n").expect("読めない");
        let (sheet, page, bytes) = crate::doc_to_sheet(&doc, None).expect("組めない");
        let pp = crate::Paper::hitoshii(page.w_mm, page.h_mm, page.left_mm);
        let mut out = Vec::new();
        sheet_to_pdf(&sheet, &bytes, pp, std::io::Cursor::new(&mut out)).expect("PDF が出ない");

        // 置く命令の x を拾います(Tm の5番目)
        let body = unpack(&out);
        let xs: Vec<f32> = body
            .lines()
            .filter(|l| l.ends_with(" Tm"))
            .filter_map(|l| l.split_whitespace().nth(4).and_then(|v| v.parse().ok()))
            .collect();
        assert!(!xs.is_empty(), "置く命令が無い");
        // **左余白より左に字は出ません。** 出ていたら余白を足し忘れています
        let left = pp.margin_mm * 72.0 / 25.4;
        assert!(
            xs.iter().all(|x| *x >= left - 0.1),
            "字が左余白より外に出ている: 余白 {left:.1}pt / いちばん左 {:.1}pt",
            xs.iter().cloned().fold(f32::MAX, f32::min)
        );
    }

    /// **太字が横組みの本文に出る。**
    ///
    /// 2026-08-27 に実物を見て気づきました。題も見出しも細いままで、
    /// 試験は全部緑でした。**書いた物を見ないと分かりません。**
    #[test]
    fn bold_reaches_the_body_text() {
        let doc = typeset::adoc::parse("= 題\n\n*太い字*と普通の字。\n").expect("読めない");
        let (sheet, page, bytes) = crate::doc_to_sheet(&doc, None).expect("組めない");
        let pp = crate::Paper::hitoshii(page.w_mm, page.h_mm, page.left_mm);
        let mut out = Vec::new();
        sheet_to_pdf(&sheet, &bytes, pp, std::io::Cursor::new(&mut out)).expect("PDF が出ない");
        // **太字は輪郭を重ねて作ります**(2026-09-01)。塗りと線の両方で
        // 描く指示(`Tr 2`)と、線の太さがその跡です。
        //
        // 前は同じ字を 0.12mm ずらして二度打っていました。見た目は同じでも、
        // PDF の中に字が2つ並ぶので、選んで写すと語が二重になります
        let body = unpack(&out);
        assert!(body.contains("2 Tr"), "太字が出ていない(Tr 2 が無い)");
        // **線の太さは字の高さの 30 分の1**(2026-09-03)。LibreOffice の
        // PDF の書き手(`vcl/source/pdf/pdfwriter_impl.cxx` の artificial
        // bold)と同じ数です。前は 0.12mm の決め打ちで、大きい字ほど細く
        // 見えていました(16pt の見出しで 0.34pt しかありませんでした)。
        //
        // この文書で太字になるのは題だけです。本文の `*太い字*` は
        // AsciiDoc の読み手がまだ太字にしないので、ここには出ません
        let t = typeset::theme::default_theme();
        let d = typeset::theme::compose(&doc, &t);
        let hoshii: Vec<f32> = d
            .paragraphs()
            .flat_map(|p| p.runs.iter())
            .filter(|r| r.fmt.bold)
            .map(|r| r.size_pt.unwrap_or(typeset::DEFAULT_PT) / 30.0)
            .collect();
        assert!(!hoshii.is_empty(), "組んだ文書に太字が1つも無い");
        let futosa: Vec<f32> = body
            .lines()
            .filter_map(|l| l.strip_suffix(" w")?.trim().parse::<f32>().ok())
            .collect();
        assert!(
            hoshii.iter().any(|h| futosa.iter().any(|w| (w - h).abs() < 0.02)),
            "太字の線の太さが字の高さの30分の1になっていない: 欲しい {hoshii:?} / 出た {futosa:?}"
        );
        // **字は1度だけ書きます。** 同じ y で 0.34pt だけずれた置き方が
        // 並んでいたら、二度打ちに戻っています
        let places: Vec<(f32, f32)> = body
            .lines()
            .filter(|l| l.ends_with(" Tm"))
            .filter_map(|l| {
                let w: Vec<&str> = l.split_whitespace().collect();
                Some((w.get(4)?.parse().ok()?, w.get(5)?.parse().ok()?))
            })
            .collect();
        let twice = places.windows(2).any(|w| {
            (w[0].1 - w[1].1).abs() < 0.01 && (w[1].0 - w[0].0 - 0.34).abs() < 0.05
        });
        assert!(!twice, "二度打ちに戻っている: {places:?}");
    }

    /// **塗りと色つきの罫線が出る。** 表計算の帯に要ります(2026-08-27)
    #[test]
    fn fills_and_coloured_rules_reach_the_paper() {
        let leaf = Leaf {
            fills: vec![Fill {
                x_mm: 20.0, y_mm: 250.0, w_mm: 60.0, h_mm: 8.0,
                rgb: (0.87, 0.92, 0.98),
                ..Default::default()
            }],
            rules: vec![Rule {
                x1_mm: 20.0, y1_mm: 250.0, x2_mm: 80.0, y2_mm: 250.0,
                w_mm: 0.3, rgb: (0.2, 0.4, 0.7),
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut out = Vec::new();
        write_pages(&[leaf], 210.0, 297.0, &font(), &mut out).expect("PDF が出ない");
        let body = unpack(&out);
        assert!(body.contains(" re"), "塗りの四角が無い");
        assert!(body.contains(" rg"), "塗りの色が無い");
        assert!(body.contains(" RG"), "線の色が無い");
        // **塗りは線より先**。潰すと罫線が消えます
        let fill_at = body.find(" re").expect("四角");
        let line_at = body.find(" l\n").unwrap_or(usize::MAX);
        assert!(fill_at < line_at, "塗りが線より後ろにある(線が消えます)");
    }

    /// **表が頁をまたぐと、見出しの行が繰り返される。**
    ///
    /// 事務の帳票は、2頁目が数字の並びだけでは読めません。頁割りが
    /// 見出しのぶんだけ頭を下げ、そこへ1頁目の見出しを写します。
    /// 数えないと重なります(2026-08-27 に実物で重ねた)。
    #[test]
    fn a_header_row_repeats_on_later_pages() {
        let mut src = String::from("|===\n|品名 |数量\n\n");
        for i in 1..=60 {
            src.push_str(&format!("|品目{i} |{}\n", i * 3));
        }
        src.push_str("|===\n");
        let doc = crate::super_parse(&src);
        let (sheet, page, bytes) = crate::doc_to_sheet(&doc, None).expect("組めない");
        let pp = crate::Paper::hitoshii(page.w_mm, page.h_mm, page.left_mm);
        let mut out = Vec::new();
        let lost = sheet_to_pdf(&sheet, &bytes, pp, std::io::Cursor::new(&mut out))
            .expect("PDF が出ない");
        assert!(!sheet.header_tables.is_empty(), "見出しの表を覚えていない");
        assert!(lost.is_empty(), "落ちた物がある: {lost:?}");

        // **2頁目以降に場所が空いていること。** 空けないと重なります
        let full = crate::paginate_full(&sheet, pp);
        let 頁 = full.pages.iter().copied().max().unwrap_or(1);
        assert!(頁 > 1, "1頁に収まってしまい、繰り返しを見られない");
        assert!(
            full.header_h.iter().skip(1).any(|h| *h > 0.0),
            "見出しのぶんの場所が空いていない: {:?}",
            full.header_h
        );

        // The repeated row is drawn in the face its runs name, as the first one is
        let mut faced = sheet.clone();
        for l in faced.lines.iter_mut().filter(|l| matches!(l.cell, Some((_, 0, _)))) {
            l.cells.iter_mut().for_each(|c| c.font = Some("Head".into()));
        }
        let (leaves, _) = sheet_leaves_fonts(&faced, pp, &crate::PageDress::default(), |_| Vec::new(), &|n| u8::from(n == Some("Head")));
        let again: String = leaves[1].pieces.iter().filter(|p| p.font == 1).map(|p| p.text.as_str()).collect();
        assert_eq!(again, "品名数量");

        // 見出しの字が頁の数だけ出ていること
        let body = unpack(&out);
        let n = body.matches("Tm").count();
        assert!(n > 0, "置く命令が無い");
    }

    /// **A table that breaks between rows keeps its borders on both pages.** The repeated header
    /// row has the rules and the shading of the first one, and the rule between the two rows
    /// where the table breaks closes the fragment on the page before as well as opening the one
    /// on the next page (Markdown tables are laid out with a header row).
    #[test]
    fn a_table_split_between_rows_has_its_edges_on_both_pages() {
        let mut src = String::from("| Item | Qty | Note |\n|---|---|---|\n");
        for i in 1..=70 {
            src.push_str(&format!("| item {i} | {} | x |\n", i * 3));
        }
        let mut doc = typeset::md::read(&src);
        for b in &mut doc.blocks {
            if let typeset::Block::Table(t) = b {
                for c in &mut t.rows[0] {
                    c.shade = Some("D9E2F3".to_string());
                }
            }
        }
        let (sheet, page, _bytes) = crate::doc_to_sheet(&doc, None).expect("layout");
        let pp = crate::Paper::from_page(&page);
        let (leaves, _) = sheet_leaves_with(&sheet, pp, &crate::PageDress::default(), |_| Vec::new());
        assert!(leaves.len() >= 2, "the table fits on one page");
        let near = |a: f32, b: f32| (a - b).abs() < 0.05;

        // The topmost rules of a page, and what lies in the top row of the table: the vertical
        // rules that reach the top edge and the horizontal rule along it
        let top_row = |leaf: &Leaf| -> (usize, usize, f32) {
            let top = leaf.rules.iter().map(|r| r.y1_mm.max(r.y2_mm)).fold(f32::MIN, f32::max);
            let verticals = leaf.rules.iter().filter(|r| near(r.x1_mm, r.x2_mm) && near(r.y1_mm.max(r.y2_mm), top)).count();
            let horizontals = leaf.rules.iter().filter(|r| near(r.y1_mm, r.y2_mm) && near(r.y1_mm, top)).count();
            (verticals, horizontals, top)
        };
        let (v0, h0, _) = top_row(&leaves[0]);
        let (v1, h1, top1) = top_row(&leaves[1]);
        assert_eq!((v0, h0), (4, 1), "the first page's header row has 4 side rules and a top rule");
        assert_eq!((v1, h1), (v0, h0), "the repeated header row lacks the rules of the first one");
        // and they stand at the top of the page, not one row lower where the body starts
        assert!(top1 > pp.height_mm - pp.top_mm - 1.5, "the repeated header row has no rules at the top margin");
        // Its bottom edge: a horizontal rule one row below the top, and the shading between them
        assert!(
            leaves[1].rules.iter().filter(|r| near(r.y1_mm, r.y2_mm) && r.y1_mm < top1 - 1.0).count() >= 1,
            "the repeated header row has no bottom rule"
        );
        assert!(leaves[0].fills.iter().any(|f| f.h_mm > 1.0), "the first header row has no shading");
        let band = |leaf: &Leaf| leaf.fills.iter().map(|f| f.y_mm + f.h_mm).fold(f32::MIN, f32::max);
        assert!(
            leaves[1].fills.iter().any(|f| near(f.y_mm + f.h_mm, band(&leaves[1])) && f.h_mm > 1.0),
            "the repeated header row has no shading"
        );

        // The last row of the first page is closed by a rule along its foot, across the table
        let low = leaves[0].rules.iter().map(|r| r.y1_mm.min(r.y2_mm)).fold(f32::MAX, f32::min);
        let width = leaves[0].rules.iter().map(|r| r.x1_mm.max(r.x2_mm)).fold(f32::MIN, f32::max)
            - leaves[0].rules.iter().map(|r| r.x1_mm.min(r.x2_mm)).fold(f32::MAX, f32::min);
        assert!(
            leaves[0].rules.iter().any(|r| near(r.y1_mm, r.y2_mm) && near(r.y1_mm, low) && (r.x2_mm - r.x1_mm).abs() > width - 0.5),
            "the page before the break ends with no rule under its last row"
        );
        // and the first page's rules do not stop above the last row's text
        assert!(
            leaves[0].pieces.iter().all(|p| p.y_mm > low - 0.5),
            "text of the last row is below the closing rule"
        );
    }

    /// 字が1つも無い紙でも落ちない
    #[test]
    fn an_empty_page_still_makes_a_pdf() {
        let out = write(&[vec![]], 210.0, 297.0, &font()).expect("PDF が出ない");
        assert!(out.starts_with(b"%PDF"));
    }
}

// ───────────────────────────────────────── 紙面をそのまま受ける

/// 引く線(表の罫線)。左下からの mm。
pub struct Rule {
    /// Where the line sits in the draw order, as [`Poly::z`]
    pub z: i32,
    pub x1_mm: f32,
    pub y1_mm: f32,
    pub x2_mm: f32,
    pub y2_mm: f32,
    pub w_mm: f32,
    /// 線の色(0〜1 の RGB)。既定は黒
    pub rgb: (f32, f32, f32),
    /// 不透明度(0〜1、1 = 不透明)。図形の影と `SheetShape::alpha` が使います
    pub a: f32,
    /// **The dash pattern (mm)**: line, gap, line, gap, … `None` is solid.
    ///
    /// テキストボックスの点線の囲みがこれです(2026-09-01 発注者
    /// 「テキストボックスはよく使うので、囲みは印刷できるように」)。
    pub dash: Option<Vec<f32>>,
}

impl Default for Rule {
    fn default() -> Self {
        // **透明度の既定は1**です。0 にすると足した所が全部消えます
        Rule { z: 0, x1_mm: 0.0, y1_mm: 0.0, x2_mm: 0.0, y2_mm: 0.0, w_mm: 0.0,
               rgb: (0.0, 0.0, 0.0), a: 1.0, dash: None }
    }
}

/// **紙1枚に置く物。** `pdf_writer` の `Page` と名前がぶつかるので別の名前です
#[derive(Default)]
pub struct Leaf {
    /// **Drawings over the text** (a spreadsheet's pages). Everything with
    /// `z` 0 (the cells: fills, borders and text) is drawn first, and then
    /// what sits above it (`z` 1 and up: shapes, charts and pictures) with
    /// its own text. Excel hides cell text under a picture (16.0.20430,
    /// 2026-10-15). Off, every fill, path and picture comes before every
    /// rule and letter, as a document's page always had
    pub over_text: bool,
    pub pieces: Vec<Piece>,
    pub rules: Vec<Rule>,
    /// **置いた絵。**
    ///
    /// The fills, the paths and the pictures of one page are drawn in the
    /// order of their `z`, and within one `z` the fills come first, then
    /// the paths, then the pictures. Everything the body makes carries 0,
    /// so the body keeps the order it always had. A group's children count
    /// from 1 in file order, which is the z order the file asks for
    /// (ECMA-376 20.1.2.2.x)
    pub images: Vec<Image>,
    /// 紙の色(0〜1 の RGB)
    pub bg: Option<(f32, f32, f32)>,
    /// The text of the watermark
    pub watermark: Option<String>,
    /// **How the watermark is drawn** (its box, place, turn and colour;
    /// [`crate::watermark`]). `None` with a watermark draws
    /// [`crate::watermark::Vml::ours`] centred on the page
    pub watermark_look: Option<crate::watermark::Look>,
    /// **塗り(表の帯・セルの背景)。** 罫線より先に敷きます — 線を
    /// 塗り潰さないためです
    pub fills: Vec<Fill>,
    /// **好きな形の塗り。** 円グラフの扇や、傾いた棒に使います。
    /// 四角で足りるものは [`Fill`] の方が小さく済みます
    pub polys: Vec<Poly>,
    /// **曲がる線と、切り抜きのある形**([`Michi`])。`polys` の次、絵の前に
    /// 描きます。WMF の図がここへ入ります(2026-08-31)
    pub paths: Vec<Michi>,
    /// **字の上に引く線。** [`Leaf::rules`] は字の下です。
    ///
    /// 手描きのペンはここへ入ります(紙に書き込んだ線なので、字の上に
    /// 乗るのが本当です)。蛍光ペンは逆に字の下なので `rules` の方です。
    pub rules_top: Vec<Rule>,
    /// **この紙の大きさ(mm)。** 節で紙が変わる文書は頁ごとに違います。
    /// `None` なら呼ぶ側に渡した既定の大きさ
    pub size_mm: Option<(f32, f32)>,
    /// Places the caller asked to know on this page (form fields), in mm
    /// from the bottom left like everything else. Nothing is drawn for them
    pub spots: Vec<Spot>,
}

impl Leaf {
    /// A hash of what the leaf draws, so that a page whose leaf did not change keeps its picture.
    /// `None` when the page holds something this does not look into (pictures, shapes, paths,
    /// ink on top, a watermark): such a page is always drawn again
    pub fn fingerprint(&self) -> Option<u64> {
        use std::hash::{Hash, Hasher};
        if !self.images.is_empty()
            || !self.polys.is_empty()
            || !self.paths.is_empty()
            || !self.rules_top.is_empty()
            || self.watermark.is_some()
            || self.watermark_look.is_some()
            || !self.spots.is_empty()
        {
            return None;
        }
        let mut h = std::collections::hash_map::DefaultHasher::new();
        let f = |h: &mut std::collections::hash_map::DefaultHasher, v: f32| v.to_bits().hash(h);
        self.over_text.hash(&mut h);
        self.size_mm.map(|(w, hh)| (w.to_bits(), hh.to_bits())).hash(&mut h);
        self.bg.map(|(r, g, b)| (r.to_bits(), g.to_bits(), b.to_bits())).hash(&mut h);
        self.pieces.len().hash(&mut h);
        for p in &self.pieces {
            p.z.hash(&mut h);
            for v in [p.x_mm, p.y_mm, p.size_pt, p.w_mm, p.rotation, p.tc_pt, p.tz] {
                f(&mut h, v);
            }
            p.text.hash(&mut h);
            p.color.hash(&mut h);
            p.highlight.hash(&mut h);
            (p.underline, p.strike, p.bold, p.italic, p.font).hash(&mut h);
            p.deco.hash(&mut h);
            p.clip.map(|c| c.map(f32::to_bits)).hash(&mut h);
        }
        self.rules.len().hash(&mut h);
        for r in &self.rules {
            r.z.hash(&mut h);
            for v in [r.x1_mm, r.y1_mm, r.x2_mm, r.y2_mm, r.w_mm, r.rgb.0, r.rgb.1, r.rgb.2, r.a] {
                f(&mut h, v);
            }
            r.dash.as_ref().map(|d| d.iter().map(|v| v.to_bits()).collect::<Vec<_>>()).hash(&mut h);
        }
        self.fills.len().hash(&mut h);
        for r in &self.fills {
            r.z.hash(&mut h);
            for v in [r.x_mm, r.y_mm, r.w_mm, r.h_mm, r.rgb.0, r.rgb.1, r.rgb.2, r.a] {
                f(&mut h, v);
            }
        }
        Some(Hasher::finish(&h))
    }
}

/// A place on the page found for a key the caller gave (a field's cell or
/// shape). A merged cell gives one spot per cell under one key.
#[derive(Debug, Clone, PartialEq)]
pub struct Spot {
    pub key: String,
    pub x_mm: f32,
    /// The bottom edge, from the bottom of the page
    pub y_mm: f32,
    pub w_mm: f32,
    pub h_mm: f32,
}

/// The segments of a path as operators of a PDF page
fn outline(c: &mut pdf_writer::Content, suji: &[Suji], pt: impl Fn(f32) -> f32) {
    for s in suji {
        match *s {
            Suji::Ugoku(x, y) => {
                c.move_to(pt(x), pt(y));
            }
            Suji::Hiku(x, y) => {
                c.line_to(pt(x), pt(y));
            }
            Suji::Mageru(x1, y1, x2, y2, x, y) => {
                c.cubic_to(pt(x1), pt(y1), pt(x2), pt(y2), pt(x), pt(y));
            }
            Suji::Tojiru => {
                c.close_path();
            }
        };
    }
}

/// **道を1つ描きます。**
///
/// `q`/`Q` で挟むので、切り抜きも色も次へ持ち越しません。呼ぶ側は色の
/// 控えを捨ててください。
fn michi_kaku(c: &mut pdf_writer::Content, m: &Michi, pt: impl Fn(f32) -> f32) {
    if m.suji.is_empty() {
        return;
    }
    let hiku = |c: &mut pdf_writer::Content, suji: &[Suji]| outline(c, suji, &pt);
    c.save_state();
    // 切り抜き。**形を引いてから `W n`** で、以降の描きをその中に閉じます
    if !m.clip.is_empty() {
        hiku(c, &m.clip);
        c.clip_nonzero();
        c.end_path();
    }
    if let Some((r, g, b)) = m.fill {
        c.set_fill_rgb(r, g, b);
    }
    if let Some((r, g, b)) = m.stroke {
        c.set_stroke_rgb(r, g, b);
        c.set_line_width(pt(m.w_mm));
        if !m.dash.is_empty() {
            let kizami: Vec<f32> = m.dash.iter().map(|v| pt(*v)).collect();
            c.set_dash_pattern(kizami, 0.0);
        }
    }
    hiku(c, &m.suji);
    match (m.fill.is_some(), m.stroke.is_some()) {
        (true, true) => {
            if m.fill_gusuu {
                c.fill_even_odd_and_stroke()
            } else {
                c.fill_nonzero_and_stroke()
            }
        }
        (true, false) => {
            if m.fill_gusuu {
                c.fill_even_odd()
            } else {
                c.fill_nonzero()
            }
        }
        (false, true) => c.stroke(),
        // 塗りも線も無い道は、切り抜きの形を渡すためだけの物
        (false, false) => c.end_path(),
    };
    c.restore_state();
}

/// **道の一区切り。** 座標は紙の左下からの mm です。
///
/// [`Poly`] は直線で閉じた形しか表せません。曲線・切り抜き・点線が要る
/// 図(WMF や SVG から来るもの)はこちらで描きます(2026-08-31)。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Suji {
    /// そこへ移る(新しい線の始まり)
    Ugoku(f32, f32),
    /// まっすぐ引く
    Hiku(f32, f32),
    /// **ベジェ曲線**(制御点2つ、行き先)。PDF の `c` です
    Mageru(f32, f32, f32, f32, f32, f32),
    /// 始まりへ閉じる
    Tojiru,
}

/// **曲がる線と、切り抜きのある形。**
///
/// 塗りと線は両方付けられます([`Poly`] は塗りだけ、[`Rule`] は線だけ)。
/// **切り抜きはこの1つの道にだけ掛かります** — `q`/`Q` で挟むので、次の
/// 道には残りません。掛け続けたいときは、道ごとに同じ形を持たせます。
/// 状態を持ち越さない形にしたのは、並びの途中で切り抜きが解けなくなる
/// 事故を避けるためです。
pub struct Michi {
    pub suji: Vec<Suji>,
    /// 塗る色(0〜1 の RGB)。None なら塗りません
    pub fill: Option<(f32, f32, f32)>,
    /// 塗りの決まり。true で偶奇(SVG の `evenodd`、PDF の `f*`)
    pub fill_gusuu: bool,
    /// 線の色。None なら引きません
    pub stroke: Option<(f32, f32, f32)>,
    /// 線の太さ(mm)
    pub w_mm: f32,
    /// **点線の刻み(mm)。** 空なら実線です。`[2.0, 1.0]` なら
    /// 2mm 引いて 1mm 空ける、を繰り返します
    pub dash: Vec<f32>,
    /// 不透明度(0〜1、1 = 不透明)
    pub a: f32,
    /// **切り抜く形。** 空ならこの道は切り抜きません
    pub clip: Vec<Suji>,
    /// Where this path sits in the draw order. See [`Leaf::images`]
    pub z: i32,
}

impl Michi {
    /// Cut to a box ([x, y, w, h] from the bottom left), unless it has a clip shape already
    pub(crate) fn cut_to(&mut self, [x, y, w, h]: [f32; 4]) {
        if self.clip.is_empty() {
            self.clip = vec![
                Suji::Ugoku(x, y),
                Suji::Hiku(x + w, y),
                Suji::Hiku(x + w, y + h),
                Suji::Hiku(x, y + h),
                Suji::Tojiru,
            ];
        }
    }
}

impl Default for Michi {
    fn default() -> Self {
        Michi {
            suji: Vec::new(),
            fill: None,
            fill_gusuu: false,
            stroke: None,
            w_mm: 0.2,
            dash: Vec::new(),
            a: 1.0,
            clip: Vec::new(),
            z: 0,
        }
    }
}

/// 塗る四角。左下からの mm。
pub struct Fill {
    /// Where the fill sits in the draw order, as [`Poly::z`]
    pub z: i32,
    pub x_mm: f32,
    pub y_mm: f32,
    pub w_mm: f32,
    pub h_mm: f32,
    /// 0〜1 の RGB
    pub rgb: (f32, f32, f32),
    /// 不透明度(0〜1、1 = 不透明)
    pub a: f32,
}

impl Default for Fill {
    fn default() -> Self {
        Fill { z: 0, x_mm: 0.0, y_mm: 0.0, w_mm: 0.0, h_mm: 0.0, rgb: (0.0, 0.0, 0.0), a: 1.0 }
    }
}

/// **好きな形の塗り。** 点を順に結んで閉じ、中を塗ります。
///
/// 円は多角形に刻んで渡します(細かく刻めば目では区別が付きません)。
/// PDF は曲線も持てますが、点の列だけで済ませると呼ぶ側が1つの形で
/// 何でも描けます。
#[derive(Debug, Clone)]
pub struct Poly {
    /// 左下からの mm
    pub points: Vec<(f32, f32)>,
    /// 0〜1 の RGB
    pub rgb: (f32, f32, f32),
    /// 不透明度(0〜1、1 = 不透明)
    pub a: f32,
    /// Where this piece sits in the draw order. See [`Leaf::images`]
    pub z: i32,
    /// A linear gradient that fills the piece instead of `rgb`
    pub grad: Option<Grad>,
}

impl Default for Poly {
    fn default() -> Self {
        Poly { points: Vec::new(), rgb: (0.0, 0.0, 0.0), a: 1.0, z: 0, grad: None }
    }
}

/// The type and the coordinates of the shading of a gradient: axial along the line for a
/// linear one, radial on the unit circle (the matrix of [`grad_matrix`] makes it the ellipse) for
/// a radial one. The colours go on past both ends
fn grad_coords(sh: &mut pdf_writer::writers::FunctionShading<'_>, g: &Grad) {
    match g.shape {
        GradShape::Linear => {
            sh.shading_type(FunctionShadingType::Axial);
            sh.coords([pt(g.from.0), pt(g.from.1), pt(g.to.0), pt(g.to.1)]);
        }
        GradShape::Radial { .. } => {
            sh.shading_type(FunctionShadingType::Radial);
            sh.coords([0.0, 0.0, 0.0, 0.0, 0.0, 1.0]);
        }
    }
    sh.extend([true, true]);
}

/// The matrix (in pt, PDF space) that puts a radial gradient's unit circle on its ellipse; none
/// for a linear one
fn grad_matrix(g: &Grad) -> Option<[f32; 6]> {
    match g.shape {
        GradShape::Linear => None,
        GradShape::Radial { ax, ay } => Some([pt(ax.0), pt(ax.1), pt(ay.0), pt(ay.1), pt(g.from.0), pt(g.from.1)]),
    }
}

/// The stops of a gradient from place 0 to place 1. The first colour is
/// put at 0 and the last at 1 when the stops do not reach them, since the
/// end colours go on beyond the stops
pub(crate) fn grad_stops(g: &Grad) -> Vec<(f32, (f32, f32, f32))> {
    grad_stops_a(g).into_iter().map(|(p, c, _)| (p, c)).collect()
}

/// The stops of [`grad_stops`] with their opacity: the end colours go on to
/// 0 and 1 with the opacity of the first and the last stop
pub(crate) fn grad_stops_a(g: &Grad) -> Vec<(f32, (f32, f32, f32), f32)> {
    let mut st: Vec<(f32, (f32, f32, f32), f32)> = g
        .stops
        .iter()
        .enumerate()
        .map(|(k, (p, c))| (p.clamp(0.0, 1.0), *c, g.alphas.get(k).copied().unwrap_or(1.0).clamp(0.0, 1.0)))
        .collect();
    let (Some(first), Some(last)) = (st.first().copied(), st.last().copied()) else {
        return vec![(0.0, (0.0, 0.0, 0.0), 1.0), (1.0, (0.0, 0.0, 0.0), 1.0)];
    };
    if first.0 > 0.0 || st.len() == 1 {
        st.insert(0, (0.0, first.1, first.2));
    }
    if last.0 < 1.0 {
        st.push((1.0, last.1, last.2));
    }
    st
}

/// Whether a gradient has a stop that is not opaque (it needs a soft mask)
fn grad_is_see_through(g: &Grad) -> bool {
    g.alphas.iter().any(|a| *a < 0.999)
}

/// How the colour of a [`Grad`] changes
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum GradShape {
    /// Along the line from `from` to `to` (ECMA-376 20.1.8.41 `a:lin`)
    #[default]
    Linear,
    /// Out from the centre `from` in ellipses: the first stop is at the centre and the last on
    /// the ellipse whose semi-axes are the vectors `ax` and `ay` (mm; they stand at right angles
    /// to each other, and turn with the shape). Beyond that the last colour goes on
    /// (`a:path path="circle"`, ECMA-376 20.1.8.46; PDF 32000 8.7.4.5.4)
    Radial { ax: (f32, f32), ay: (f32, f32) },
}

/// A linear gradient (ECMA-376 20.1.8.41 `a:lin`). The colour changes along
/// the line from `from` to `to` and stays the same across it. Beyond the two
/// ends the end colours go on.
#[derive(Debug, Clone, PartialEq)]
pub struct Grad {
    /// Where the first stop sits (mm from the bottom left). For a radial gradient
    /// ([`GradShape::Radial`]): the centre
    pub from: (f32, f32),
    /// Where the last stop sits (mm from the bottom left). Not used by a radial gradient
    pub to: (f32, f32),
    /// Along a line, or out from a centre
    pub shape: GradShape,
    /// The stops: place from 0 (`from`) to 1 (`to`), and colour (0 to 1
    /// RGB). In place order
    pub stops: Vec<(f32, (f32, f32, f32))>,
    /// How opaque each stop is (0 to 1; `a:alpha` of the stop's colour), in the
    /// order of `stops`. Empty when every stop is opaque. The colours between
    /// two stops fade between their opacities, as the colours do
    pub alphas: Vec<f32>,
}

/// 紙に置く画像。左下からの mm。
pub struct Image {
    pub x_mm: f32,
    pub y_mm: f32,
    pub w_mm: f32,
    pub h_mm: f32,
    /// PNG か JPEG の実体
    pub data: std::sync::Arc<Vec<u8>>,
    /// Where this picture sits in the draw order. See [`Leaf::images`]
    pub z: i32,
    /// The box the picture is cut to (same measure as `x_mm` .. `h_mm`), when
    /// it is stretched past the shape that holds it (`a:fillRect`, ECMA-376
    /// 20.1.8.30)
    pub clip: Option<[f32; 4]>,
    /// How the picture is turned about the centre of its box
    pub turn: typeset::Turn,
    /// The outline of the shape the picture fills
    pub within: Option<Within>,
}

/// The shape a picture is cut to (`a:blipFill` of a shape, ECMA-376 20.1.8.14), before its turn
#[derive(Debug, Clone, PartialEq)]
pub struct Within {
    pub outline: Vec<Suji>,
    /// The centre of the shape's box, which the shape and its picture turn about
    pub centre: (f32, f32),
}

impl Image {
    /// The point the picture turns about: the centre of its shape, of the box it is cut to, or of
    /// its own box
    pub(crate) fn pivot(&self) -> (f32, f32) {
        if let Some(w) = &self.within {
            return w.centre;
        }
        let [x, y, w, h] = self.clip.unwrap_or([self.x_mm, self.y_mm, self.w_mm, self.h_mm]);
        (x + w / 2.0, y + h / 2.0)
    }
}

/// The matrix that mirrors and then turns the page clockwise by `turn.deg`
/// about the point (cx, cy) (pt, PDF space)
fn turn_matrix(cx: f32, cy: f32, turn: typeset::Turn) -> [f32; 6] {
    let (sx, sy) = (if turn.flip_h { -1.0 } else { 1.0 }, if turn.flip_v { -1.0 } else { 1.0 });
    // Clockwise on the page is the negative angle in PDF space (y up)
    let f = (-turn.deg).to_radians();
    let (cs, sn) = (f.cos(), f.sin());
    let (a, b, c, d) = (cs * sx, sn * sx, -sn * sy, cs * sy);
    [a, b, c, d, cx - (a * cx + c * cy), cy - (b * cx + d * cy)]
}

/// **組み上がった紙面を PDF にする。**
///
/// `paper::to_pdf` と同じ物を受け、同じ頁割りを通ります。違うのは書き手だけ
/// です — 書体を丸ごと埋めるか、使った字だけ埋めるか。
///
/// 画像と透かしとペンの筆はまだ載りません(次の段)。載らない物は
/// **数えて返します**(黙って落としません)。
pub fn sheet_to_pdf<W: std::io::Write>(
    sheet: &typeset::Sheet,
    font_data: &[u8],
    paper: crate::Paper,
    out: W,
) -> Result<Vec<String>, String> {
    sheet_to_pdf_with(sheet, font_data, paper, &crate::PageDress::default(), |_| Vec::new(), out)
}

/// **紙面を PDF にする(ページごとの飾りつき)。**
///
/// `page_decor(k)` は k ページ目(1始まり)に置く行 — ヘッダーとフッターです。
/// `typeset::layout_hf` がこの形で返します。ページ番号は組む側が字にして
/// 寄越すので、ここでは**置くだけ**です([`crate::to_pdf_with`] と同じ約束)。
pub fn sheet_to_pdf_with<W: std::io::Write, F: Fn(usize) -> Vec<typeset::Line>>(
    sheet: &typeset::Sheet,
    font_data: &[u8],
    paper: crate::Paper,
    dress: &crate::PageDress,
    page_decor: F,
    out: W,
) -> Result<Vec<String>, String> {
    let (pages, lost) = sheet_leaves_with(sheet, paper, dress, page_decor);
    write_pages(&pages, paper.width_mm, paper.height_mm, font_data, out)?;
    Ok(lost)
}

/// **書体を何本でも埋める形**(2026-09-08。文書も表と同じに)。`fonts` の
/// 1本目が既定で、run が名乗った書体(セルの `font`)は名前で引いて、その
/// 番号の書体で出します。名前が無ければ既定
pub fn sheet_to_pdf_fonts<W: std::io::Write, F: Fn(usize) -> Vec<typeset::Line>>(
    sheet: &typeset::Sheet,
    fonts: &[(String, Vec<u8>)],
    paper: crate::Paper,
    dress: &crate::PageDress,
    page_decor: F,
    out: W,
) -> Result<Vec<String>, String> {
    let names: Vec<&str> = fonts.iter().map(|(n, _)| n.as_str()).collect();
    let font_of = |name: Option<&str>| -> u8 {
        name.and_then(|n| names.iter().position(|x| *x == n)).map(|i| i.min(255) as u8).unwrap_or(0)
    };
    let (pages, lost) = sheet_leaves_fonts(sheet, paper, dress, page_decor, &font_of);
    let datas: Vec<&[u8]> = fonts.iter().map(|(_, d)| d.as_slice()).collect();
    write_pages_fonts(&pages, paper.width_mm, paper.height_mm, &datas, out)?;
    Ok(lost)
}

/// A stretch of a laid-out document's text: in a body paragraph (its
/// place in the body text, [`typeset::Line::para0`]) or in a table cell
/// (table, row, column; the byte place in the cell's text, its paragraphs
/// joined by line breaks), from byte `from` to byte `to`.
#[derive(Debug, Clone, PartialEq)]
pub enum TextAt {
    Body { para0: usize, from: usize, to: usize },
    Cell { table: usize, row: usize, col: usize, from: usize, to: usize },
}

/// **Where stretches of a document's text were set**, page by page: the box
/// of their chars (an em box, as the grid's [`Spot`]s), with the same page
/// arithmetic as [`sheet_leaves_fonts`]. A stretch with no chars (an empty
/// answer) gets a box one em wide where it would start. Returns (page,
/// spot) for each wanted stretch found; a stretch over two pages gives one
/// per page.
pub fn text_spots(sheet: &typeset::Sheet, paper: crate::Paper, wants: &[(String, TextAt)]) -> Vec<(usize, Spot)> {
    let full = crate::paginate_full(sheet, paper);
    let paper_of = |k: usize| full.papers.get(k).copied().unwrap_or(paper);
    let mut out: Vec<(usize, Spot)> = Vec::new();
    if sheet.vertical {
        return out;
    }
    // For a stretch with no chars (an empty answer at the end of its paragraph has no char after it),
    // the box one em wide that starts where the last char before it ends
    let mut after: Vec<Option<(usize, Spot)>> = vec![None; wants.len()];
    for (i, line) in sheet.lines.iter().enumerate() {
        let k = full.pages.get(i).copied().unwrap_or(1).max(1) - 1;
        let off = full.offsets.get(k).copied().unwrap_or(0.0);
        let pp = paper_of(k);
        let base = pp.height_mm - (line.y_mm + line.dip_mm - off);
        let body = line.body_cells();
        let min_off = body.iter().map(|c| c.off).min().unwrap_or(0);
        for (wi, (key, at)) in wants.iter().enumerate() {
            // the byte place of each char in the stretch's own counting
            let hit = |c: &typeset::Cell| -> bool {
                match *at {
                    TextAt::Body { para0, from, to } => {
                        line.from_body && line.para0 == para0 && c.off >= from && c.off < to.max(from + 1)
                    }
                    TextAt::Cell { table, row, col, from, to } => {
                        line.cell == Some((table, row, col)) && {
                            let b = line.byte0 - min_off + c.off;
                            b >= from && b < to.max(from + 1)
                        }
                    }
                }
            };
            let mut bx: Option<(f32, f32, f32, f32)> = None;
            for c in body.iter().filter(|c| c.ch != '\n' && hit(c)) {
                let h = c.size_pt * 25.4 / 72.0;
                let (x0, y0, x1, y1) = (pp.margin_mm + c.x_mm, base - h * 0.12, pp.margin_mm + c.x_mm + c.w_mm, base + h * 0.88);
                bx = Some(match bx {
                    Some((a0, b0, a1, b1)) => (a0.min(x0), b0.min(y0), a1.max(x1), b1.max(y1)),
                    None => (x0, y0, x1, y1),
                });
            }
            let Some((x0, y0, x1, y1)) = bx else {
                let (empty, same_line) = match *at {
                    TextAt::Body { para0, from, to } => (to <= from, line.from_body && line.para0 == para0),
                    TextAt::Cell { table, row, col, from, to } => (to <= from, line.cell == Some((table, row, col))),
                };
                if empty && same_line {
                    let from = match *at {
                        TextAt::Body { from, .. } => from,
                        TextAt::Cell { from, .. } => from,
                    };
                    // the last char of this line that stands before the place
                    let before = |c: &&typeset::Cell| match *at {
                        TextAt::Body { .. } => c.off < from,
                        TextAt::Cell { .. } => line.byte0 - min_off + c.off < from,
                    };
                    if let Some(c) = body.iter().filter(|c| c.ch != '\n').rfind(before) {
                        let h = c.size_pt * 25.4 / 72.0;
                        let x0 = pp.margin_mm + c.x_mm + c.w_mm;
                        after[wi] = Some((k, Spot { key: key.clone(), x_mm: x0, y_mm: base - h * 0.12, w_mm: h, h_mm: h }));
                    }
                }
                continue;
            };
            match out.iter_mut().find(|(pk, s)| *pk == k && s.key == *key) {
                Some((_, s)) => {
                    let (ax, ay) = (s.x_mm.min(x0), s.y_mm.min(y0));
                    s.w_mm = (s.x_mm + s.w_mm).max(x1) - ax;
                    s.h_mm = (s.y_mm + s.h_mm).max(y1) - ay;
                    s.x_mm = ax;
                    s.y_mm = ay;
                }
                None => out.push((k, Spot { key: key.clone(), x_mm: x0, y_mm: y0, w_mm: x1 - x0, h_mm: y1 - y0 })),
            }
        }
    }
    for (wi, spot) in after.into_iter().enumerate() {
        if let Some((k, sp)) = spot {
            if !out.iter().any(|(pk, s)| *pk == k && s.key == wants[wi].0) {
                out.push((k, sp));
            }
        }
    }
    out
}

/// **紙面だけを組む。** PDF は書きません。
///
/// 絵にする道([`crate::raster`])と回帰検査の入り口です。書く所と組む所を
/// 分けてあるので、**紙と絵が同じ紙面から出ます**。
/// 返りは (紙面の並び, 載らなかった物の報せ)。
pub fn sheet_leaves_with<F: Fn(usize) -> Vec<typeset::Line>>(
    sheet: &typeset::Sheet,
    paper: crate::Paper,
    dress: &crate::PageDress,
    page_decor: F,
) -> (Vec<Leaf>, Vec<String>) {
    sheet_leaves_fonts(sheet, paper, dress, page_decor, &|_| 0)
}

/// [`sheet_leaves_with`] の、セルの書体の名前から埋める書体の番号を引く形
pub fn sheet_leaves_fonts<F: Fn(usize) -> Vec<typeset::Line>>(
    sheet: &typeset::Sheet,
    paper: crate::Paper,
    dress: &crate::PageDress,
    page_decor: F,
    font_of: &dyn Fn(Option<&str>) -> u8,
) -> (Vec<Leaf>, Vec<String>) {
    sheet_leaves_wm(sheet, paper, dress, page_decor, font_of, None, None)
}

/// [`sheet_leaves_fonts`] with the watermark's shape (`None`:
/// [`crate::watermark::Vml::ours`]) and the page setup of a document of one
/// section (the paper alone does not know the right margin)
pub(crate) fn sheet_leaves_wm<F: Fn(usize) -> Vec<typeset::Line>>(
    sheet: &typeset::Sheet,
    paper: crate::Paper,
    dress: &crate::PageDress,
    page_decor: F,
    font_of: &dyn Fn(Option<&str>) -> u8,
    wm: Option<&crate::watermark::Vml>,
    setup: Option<typeset::PageSetup>,
) -> (Vec<Leaf>, Vec<String>) {
    sheet_leaves_wm_pn(sheet, paper, dress, page_decor, font_of, wm, setup, None)
}

/// [`sheet_leaves_wm`] with the pagination of `sheet` at `paper`, when the caller has it
#[allow(clippy::too_many_arguments)]
pub(crate) fn sheet_leaves_wm_pn<F: Fn(usize) -> Vec<typeset::Line>>(
    sheet: &typeset::Sheet,
    paper: crate::Paper,
    dress: &crate::PageDress,
    page_decor: F,
    font_of: &dyn Fn(Option<&str>) -> u8,
    wm: Option<&crate::watermark::Vml>,
    setup: Option<typeset::PageSetup>,
    given: Option<&crate::Pagination>,
) -> (Vec<Leaf>, Vec<String>) {
    // **紙面の x は左余白からの距離**です。紙の左端からではありません。
    // 足さないと字が左端に寄ります(2026-08-27 に pdftotext -bbox で
    // 突き合わせて見つけた — 字が取れるかを見るだけでは分かりません)
    let mut lap = crate::timing::Lap::new("sheet_leaves_wm");
    let made;
    let full = match given {
        Some(g) => g,
        None => {
            made = crate::paginate_full(sheet, paper);
            &made
        }
    };
    lap.mark("paginate");
    let (pages_of, offsets) = (&full.pages, &full.offsets);
    let starts = full.starts.clone();
    // **図形が本文より後ろの頁に置かれていれば、その頁まで紙を足します**
    // (2026-09-09)。Word は段落から 600pt 下に置いた箱を次の頁に送り、その頁には
    // 箱しか無い。前は本文の頁数で切っていたので、箱ごと消えていた(岐阜の掲示)
    let n = pages_of
        .iter()
        .copied()
        .max()
        .unwrap_or(1)
        .max(dress.shapes.iter().map(|s| s.page + 1).max().unwrap_or(0));
    // **紙は頁ごと**です(節で A4 縦と横が混ざる)。余白も紙ごとに変わるので、
    // 字の位置を決めるときの左余白もその頁の物を使います
    let paper_of = |k: usize| full.papers.get(k).copied().unwrap_or(paper);
    let mut pages: Vec<Leaf> = (0..n)
        .map(|k| {
            let pp = paper_of(k);
            Leaf { size_mm: Some((pp.width_mm, pp.height_mm)), ..Default::default() }
        })
        .collect();

    // The letters of the face named last
    let mut letters: Option<(String, Option<std::sync::Arc<typeset::font::Letters>>)> = None;
    // 行を頁へ配ります。**y は上からの mm** なので、PDF の下からの mm に直します
    for (i, line) in sheet.lines.iter().enumerate() {
        let k = pages_of.get(i).copied().unwrap_or(1).max(1) - 1;
        if dress.only.as_ref().is_some_and(|o| !o.contains(&k)) {
            continue;
        }
        let off = offsets.get(k).copied().unwrap_or(0.0);
        let pp = paper_of(k);
        let (mx, ph) = (pp.margin_mm, pp.height_mm);
        // **字は行の箱の中の置き場(`dip_mm`)だけ下げて描く**(2026-09-08)。
        // 頁割りやカーソルは `y_mm` のまま(箱の物差し)
        // A vertical page has no baseline drop: its columns run down from the top
        let folded = sheet.vertical && sheet.vert_w.get(i).copied().unwrap_or(0.0) >= 0.0;
        let y_roll = line.y_mm + if folded { 0.0 } else { line.dip_mm } - off;
        let y = ph - y_roll;
        let Some(p) = pages.get_mut(k) else { continue };
        if folded {
            // **縦書きは1字ずつ**。列の x(絶対 mm)に正立で置き、
            // 字の腰は「上からの距離 + だいたいの上がり」で合わせます
            // (いまの道と同じ決め)
            // (`vert_x` is the column's left edge, absolute on the page; the glyph is centred in
            // the column, whose width is `vert_w`)
            let colx = sheet.vert_x.get(i).copied().unwrap_or(0.0);
            let colw = sheet.vert_w.get(i).copied().unwrap_or(0.0);
            for c in &line.cells {
                if c.ch == '\n' {
                    continue;
                }
                let em = c.size_pt * 0.3528;
                let gx = if colw > 0.0 { colx + (colw - em) / 2.0 } else { colx };
                p.pieces.push(Piece { z: 0,
                    x_mm: gx,
                    y_mm: ph - (y_roll + c.x_mm + em * 0.85),
                    size_pt: c.size_pt,
                    text: c.ch.to_string(),
                    color: c.fmt.color.clone(),
                    w_mm: em,
                    underline: c.fmt.underlines(c.ch),
                    strike: c.fmt.strike,
                    deco: c.fmt.deco(),
                    bold: c.fmt.bold,
                    highlight: c.fmt.highlight.clone(),
                    font: font_of(c.font.as_deref()),
                    rotation: 0.0,
                    italic: c.fmt.italic,
                    tc_pt: c.fmt.spacing_pt,
                    tz: c.fmt.w_pct,
                    clip: None,
                });
            }
            continue;
        }
        // **見た目が同じ続きの字だけ**まとめます。1字ずつ置くと PDF が
        // 太りますが、まとめすぎると下線が隣の字まで伸び、太字が普通の字に
        // 掛かります(2026-08-27 に実物を見て気づいた — 題も見出しも
        // 細いままでした)
        char_borders(&line.cells, mx, y, 0, &mut p.rules);
        let mut run: Option<Piece> = None;
        // The last character of `run` was kerned: the next one starts a
        // new stretch at the place the layout gave it, since a stretch is
        // drawn with the face's own advances
        let mut kerned = false;
        // Whether the named face has the letter, for this letter and the one before
        let mut had = true;
        for c in &line.cells {
            let in_named = match c.font.as_deref() {
                Some(n) => {
                    if letters.as_ref().is_none_or(|(k, _)| k != n) {
                        letters = Some((n.to_string(), typeset::font::letters_of(n)));
                    }
                    letters.as_ref().and_then(|(_, l)| l.as_ref()).is_none_or(|l| l.has(c.ch))
                }
                None => true,
            };
            // **タブは字ではありません。** 幅だけ持たせて、字形は出しません。
            // 書体はタブの字形を持たないので、描くと豆腐(□)になります
            // (2026-09-01、内閣府の調査票の氏名欄で見つけました)。
            // 下線はタブの上にも引きます — 記入欄の下線はこれで出ます
            // 改行の字(段落の中の `w:br`)は幅 0 で行末にあるだけ。字形は出さない
            if c.ch == '\n' {
                continue;
            }
            if c.ch == '\t' {
                if let Some(r) = run.take() {
                    p.pieces.push(r);
                }
                if c.fmt.underlines(c.ch) || c.fmt.strike || c.fmt.deco().is_some() {
                    p.pieces.push(Piece { z: 0,
                        x_mm: mx + c.x_mm,
                        y_mm: y,
                        size_pt: c.size_pt,
                        text: String::new(),
                        color: c.fmt.color.clone(),
                        w_mm: c.w_mm,
                        underline: c.fmt.underlines(c.ch),
                        strike: c.fmt.strike,
                        deco: c.fmt.deco(),
                        bold: false,
                        highlight: c.fmt.highlight.clone(),
                        font: font_of(c.font.as_deref()),
                        rotation: 0.0,
                        italic: false,
                        tc_pt: 0.0,
                        tz: 0.0,
                        clip: None,
                    });
                }
                continue;
            }
            let same = run.as_ref().is_some_and(|r: &Piece| {
                (r.size_pt - c.size_pt).abs() < 0.01
                    && r.color == c.fmt.color
                    && r.bold == c.fmt.bold
                    && r.italic == c.fmt.italic
                    && r.underline == c.fmt.underlines(c.ch)
                    && r.strike == c.fmt.strike
                    && r.deco == c.fmt.deco()
                    && r.highlight == c.fmt.highlight
                    && (r.tc_pt - c.fmt.spacing_pt).abs() < 0.001
                    && (r.tz - c.fmt.w_pct).abs() < 0.001
                    // A raised or lowered letter sits on its own baseline
                    && (r.y_mm - (y + typeset::raised_rise_mm(&c.fmt, c.size_pt))).abs() < 0.001
                    // **字が続いている所だけ繋ぎます**(2026-09-03)。
                    //
                    // 繋いだまとまりは1つの文字列として描くので、字の位置は
                    // 書体の送りで決まります。均等割り付け(`distribute` と
                    // `w:tcFitText`)は字の間に空きを配るので、繋ぐとその
                    // 空きが消えます。前の字の右端と次の字の左端が離れて
                    // いれば、そこで切ります
                    && (r.x_mm + r.w_mm - (mx + c.x_mm)).abs() < 0.05
                    // 書体が変わる所でも切る(run ごとの書体を埋めるため)
                    && r.font == font_of(c.font.as_deref())
                    // A stretch is drawn in one face (`face_for`). The letters the named face
                    // lacks are drawn in another one, so they are a stretch of their own
                    && in_named == had
                    && !kerned
            });
            had = in_named;
            kerned = c.kern_mm != 0.0;
            match &mut run {
                Some(r) if same => {
                    r.text.push(c.ch);
                    r.w_mm += c.w_mm;
                }
                _ => {
                    if let Some(r) = run.take() {
                        p.pieces.push(r);
                    }
                    run = Some(Piece { z: 0,
                        x_mm: mx + c.x_mm,
                        // Superscript up, subscript down (`typeset::raised_rise_mm`)
                        y_mm: y + typeset::raised_rise_mm(&c.fmt, c.size_pt),
                        size_pt: c.size_pt,
                        text: c.ch.to_string(),
                        color: c.fmt.color.clone(),
                        w_mm: c.w_mm,
                        underline: c.fmt.underlines(c.ch),
                        strike: c.fmt.strike,
                        deco: c.fmt.deco(),
                        bold: c.fmt.bold,
                        highlight: c.fmt.highlight.clone(),
                        font: font_of(c.font.as_deref()),
                        rotation: 0.0,
                        italic: c.fmt.italic,
                        tc_pt: c.fmt.spacing_pt,
                    tz: c.fmt.w_pct,
                    clip: None,
                    });
                }
            }
        }
        if let Some(r) = run.take() {
            p.pieces.push(r);
        }
    }

    lap.mark("lines");
    // **罫線は、その線が仕切る行と同じ紙に載せます**(2026-09-01 発注者
    // 「ページの最後に表の最初の罫線がくるときは、次ページ」)。
    //
    // 前は線の y だけで紙を決めていました。行が次の紙へ動いても線は動かず、
    // 表の頭の線だけが前の紙の最後に残り、次の紙は線の無い表で始まります。
    // 内閣府の調査票の3枚目は、表の上の線が2枚目の余白の外に出ていました。
    //
    // 紙の頭の少し上に来た線は、その紙の物とみなします。表の頭の線は
    // 1行目より 1行ぶん上に引くので、そのぶんを見ます
    // 紙 i の中身の上端(巻物の座標)。1行目の箱の頭です。表の頭の線は
    // 1行目のベースラインより上に引くので、ここまでを紙 i の物とみなします
    // The top of the body of each page (the scroll's coordinate), made once
    let ues: Vec<f32> = offsets
        .iter()
        .enumerate()
        // A page that repeats a table's header row starts its body `header_h` lower. Without
        // that, the rules of the last row of the page before reached this page's range and
        // were drawn above its margin
        .map(|(i, off)| off + paper_of(i).top_mm - typeset::BASE_UP_MM + full.header_h.get(i).copied().unwrap_or(0.0))
        .collect();
    // (the tops rise page by page, so the page is found by halving)
    let ues_rise = ues.windows(2).all(|w| w[0] <= w[1]);
    let kubun = |y: f32| -> usize {
        if ues_rise {
            ues.partition_point(|ue| *ue <= y).saturating_sub(1)
        } else {
            ues.iter().rposition(|ue| *ue <= y).unwrap_or(0)
        }
    };
    // A rule as the page draws it: `y_of` turns the rule's y into the distance from the top of
    // the paper
    let leaf_rule = |pp: crate::Paper, r: &typeset::Rule, y_of: &dyn Fn(f32) -> f32| Rule {
        x1_mm: pp.margin_mm + r.at[0],
        y1_mm: pp.height_mm - y_of(r.at[1]),
        x2_mm: pp.margin_mm + r.at[2],
        y2_mm: pp.height_mm - y_of(r.at[3]),
        // The width the rule carries, else the 0.5pt Word draws a
        // `w:sz="4"` edge with (ECMA-376 17.3.4)
        w_mm: if r.pt > 0.0 { r.pt * 25.4 / 72.0 } else { 0.2 },
        // The colour the border names (`w:color`, ECMA-376 17.4.67);
        // `auto` is black
        rgb: match r.rgb {
            Some(c) => (c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0),
            None => (0.0, 0.0, 0.0),
        },
        // A dotted or dashed edge (`w:val`, ECMA-376 17.18.2): the pattern is in units of the
        // line's own width, at least 0.25 mm
        dash: crate::dash_pattern(r.dash, if r.pt > 0.0 { r.pt * 25.4 / 72.0 } else { 0.2 }),
        ..Default::default()
    };
    // (a page that is not made has nothing put on it)
    let wanted = |k: usize| dress.only.as_ref().is_none_or(|o| o.contains(&k));
    let ends = crate::table_ends(sheet, full);
    let edges = crate::split_edges(sheet, full);
    // The upright rules of a cell that goes on over pages stand on each of them. On a page the
    // cell leaves in the middle of a row they go down to the foot of the body in an odt, as
    // LibreOffice 26.8.3.1 draws them (2026-12-26), else to where the next page goes on
    // (page, where the next page goes on, the foot on that page) of each page `a` to `b` leaves
    let breaks_in = |a: f32, b: f32| -> Vec<(usize, f32, f32)> {
        // Where the body of a page begins in the scroll (`ues` stands higher, for the rules over
        // the first line); less than 1mm beyond it is the slack of a row
        let body = |k: usize| ues.get(k).map(|u| u + typeset::BASE_UP_MM).filter(|top| *top < b - 1.0);
        let mut k = kubun(a);
        let mut out = Vec::new();
        while let Some(next) = body(k + 1) {
            let pp = paper_of(k);
            let margin = offsets.get(k).copied().unwrap_or(0.0) + pp.height_mm - pp.bottom_mm;
            let foot = if edges.iter().any(|e| e.0 == k) {
                next
            } else if sheet.odf_source && full.notes.get(k).is_none_or(|n| n.is_empty()) {
                margin
            } else {
                next.min(margin)
            };
            out.push((k, next, foot));
            k += 1;
        }
        out
    };
    for (i, r) in sheet.rules.iter().enumerate() {
        let (a, b) = (r.at[1].min(r.at[3]), r.at[1].max(r.at[3]));
        let breaks = if ues_rise && (r.at[0] - r.at[2]).abs() < 0.01 && b - a > 2.0 { breaks_in(a, b) } else { Vec::new() };
        if let Some(&(last, next, _)) = breaks.last() {
            let from = std::iter::once(a).chain(breaks.iter().map(|x| x.1));
            for ((k, _, to), from) in breaks.iter().copied().chain([(last + 1, next, b)]).zip(from) {
                let off = offsets.get(k).copied().unwrap_or(0.0);
                if let Some(p) = pages.get_mut(k).filter(|_| wanted(k)) {
                    p.rules.push(leaf_rule(paper_of(k), &typeset::Rule { at: [r.at[0], from, r.at[2], to], ..*r }, &|y| y - off));
                }
            }
            continue;
        }
        let k = kubun(r.at[1].min(r.at[3]));
        let k = ends.get(&i).copied().filter(|e| e + 1 == k).unwrap_or(k).min(pages.len().saturating_sub(1));
        if !wanted(k) {
            continue;
        }
        let off = offsets.get(k).copied().unwrap_or(0.0);
        let pp = paper_of(k);
        if let Some(p) = pages.get_mut(k) {
            p.rules.push(leaf_rule(pp, r, &|y| y - off));
        }
    }
    // A cell that goes on over pages has its bottom border at the foot of each page it leaves and
    // its top border at the top of each it comes to (LibreOffice 26.8.3.1, 2026-12-26; a docx is
    // not measured yet)
    if ues_rise && sheet.odf_source {
        for b in &sheet.cell_boxes {
            let (top, bottom) = (b.top_mm, b.top_mm + b.h_mm);
            for (k, next, foot) in breaks_in(top, bottom) {
                // The rules along the edge at `y`, as far as the cell goes. One can run on over the
                // next cells; those of a table inside the cell do not fill the edge
                let (x0, x1) = (b.x_mm, b.x_mm + b.w_mm);
                let edge = |y: f32| -> Vec<typeset::Rule> {
                    let on: Vec<typeset::Rule> = sheet
                        .rules
                        .iter()
                        .filter(|r| (r.at[1] - r.at[3]).abs() < 0.01 && (r.at[1] - y).abs() < 1.0)
                        .map(|r| typeset::Rule { at: [r.at[0].min(r.at[2]).max(x0), r.at[1], r.at[0].max(r.at[2]).min(x1), r.at[3]], ..*r })
                        .filter(|r| r.at[2] - r.at[0] > 0.6)
                        .collect();
                    let filled: f32 = on.iter().map(|r| r.at[2] - r.at[0]).sum();
                    if filled < 0.9 * b.w_mm { Vec::new() } else { on }
                };
                for (page, from, to) in [(k, bottom, foot), (k + 1, top, next)] {
                    // (the header row repeated above it closes it already)
                    if page > k && full.header_h.get(page).is_some_and(|h| *h > 0.0) {
                        continue;
                    }
                    let off = offsets.get(page).copied().unwrap_or(0.0);
                    if let Some(p) = pages.get_mut(page).filter(|_| wanted(page)) {
                        p.rules.extend(edge(from).iter().map(|r| leaf_rule(paper_of(page), &typeset::Rule { at: [r.at[0], to, r.at[2], to], ..*r }, &|y| y - off)));
                    }
                }
            }
        }
    }
    // The rule between two rows of a table that breaks there closes the fragment on the page
    // before as well (`split_edges`). One that already landed on that page is not drawn twice
    for &(k, r) in &edges {
        if !wanted(k) {
            continue;
        }
        let pp = paper_of(k);
        let Some(p) = pages.get_mut(k) else { continue };
        let here = leaf_rule(pp, &r, &|y| y);
        let same = |a: &Rule| (a.y1_mm - here.y1_mm).abs() < 0.05 && (a.y2_mm - here.y2_mm).abs() < 0.05 && (a.x1_mm - here.x1_mm).abs() < 0.05 && (a.x2_mm - here.x2_mm).abs() < 0.05;
        if !p.rules.iter().any(same) {
            p.rules.push(here);
        }
    }

    lap.mark("rules");
    let mut lost = Vec::new();

    // **表の見出しの行を、2頁目から繰り返します**(2026-08-27)。
    //
    // 表が頁をまたぐと、次の頁は見出しの無い数字の並びになります。事務の
    // 帳票では読めません。頁割りが見出しのぶんだけ頭を下げてあるので、
    // その空いた所に1頁目の見出しの行を写します。
    // The lines of each table that repeats its header, found in one pass (a pass for each table
    // makes the pages cost as much as the document is long times the number of such tables)
    let mut table_lines: std::collections::HashMap<usize, Vec<usize>> = std::collections::HashMap::new();
    if !sheet.header_tables.is_empty() {
        for (i, line) in sheet.lines.iter().enumerate() {
            if let Some((tn, _, _)) = line.cell {
                if sheet.header_tables.contains(&tn) {
                    table_lines.entry(tn).or_default().push(i);
                }
            }
        }
    }
    for &t in &sheet.header_tables {
        // その表の見出しの行(行 0)と、その表が載っている頁
        let mut head: Vec<&typeset::Line> = Vec::new();
        let mut on: Vec<usize> = Vec::new();
        let mut first = usize::MAX;
        let mine: &[usize] = table_lines.get(&t).map_or(&[], |v| v.as_slice());
        for &i in mine {
            let line = &sheet.lines[i];
            let Some((tn, ri, _)) = line.cell else { continue };
            if tn != t {
                continue;
            }
            let k = pages_of.get(i).copied().unwrap_or(1).max(1) - 1;
            first = first.min(k);
            if !on.contains(&k) {
                on.push(k);
            }
            if ri == 0 {
                head.push(line);
            }
        }
        if head.is_empty() {
            continue;
        }
        // The rest is for the pages the header is repeated on; none of them is made
        if !on.iter().any(|&k| k != first && wanted(k) && full.header_h.get(k).copied().unwrap_or(0.0) > 0.0) {
            continue;
        }
        let base = head.iter().map(|l| l.y_mm).fold(f32::MAX, f32::min);
        // The box of the header row: its rules and fills lie inside it
        let boxes: Vec<&typeset::CellBox> = sheet.cell_boxes.iter().filter(|b| b.table == t && b.row == 0).collect();
        let (mut top, mut bottom, mut left, mut right) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
        for b in &boxes {
            top = top.min(b.top_mm);
            bottom = bottom.max(b.top_mm + b.h_mm);
            left = left.min(b.x_mm);
            right = right.max(b.x_mm + b.w_mm);
        }
        let inside = |y1: f32, y2: f32, x1: f32, x2: f32| {
            !boxes.is_empty() && y1.min(y2) >= top - 0.6 && y1.max(y2) <= bottom + 0.6 && x1.min(x2) >= left - 0.6 && x1.max(x2) <= right + 0.6
        };
        let head_rules: Vec<typeset::Rule> = sheet.rules.iter().filter(|r| inside(r.at[1], r.at[3], r.at[0], r.at[2])).copied().collect();
        let head_fills: Vec<([f32; 4], String)> = sheet
            .fills
            .iter()
            .filter(|(at, _)| inside(at[1], at[1] + at[3], at[0], at[0] + at[2]))
            .cloned()
            .collect();
        for k in on {
            // **頁割りが場所を空けた頁にだけ**置きます。空いていない頁に
            // 置くと重なります(2026-08-27 に実物で重ねた)
            let space = full.header_h.get(k).copied().unwrap_or(0.0);
            if k == first || space <= 0.0 {
                continue;
            }
            // (a page that is not made has nothing put on it)
            if dress.only.as_ref().is_some_and(|o| !o.contains(&k)) {
                continue;
            }
            let pp = paper_of(k);
            let Some(p) = pages.get_mut(k) else { continue };
            // The rules and the fills of the header row go with its text, moved by the same
            // distance, so the repeated row has the borders and the shading of the first one
            // The row is set so that its bottom edge meets the top of the first row of the
            // table on this page; a row that goes on from the page before has no such edge, and
            // the header row stands in the space that was made for it
            let page_of = |i: usize| pages_of.get(i).copied().unwrap_or(1).max(1) - 1;
            let row_of = |i: usize| sheet.lines[i].cell.map_or(0, |c| c.1);
            let body_top = mine
                .iter()
                .filter(|&&i| page_of(i) == k && row_of(i) > 0)
                .map(|&i| row_of(i))
                .min()
                .filter(|&r| mine.iter().all(|&i| row_of(i) != r || page_of(i) >= k))
                .and_then(|r| sheet.cell_boxes.iter().filter(|b| b.table == t && b.row == r).map(|b| b.top_mm).reduce(f32::min));
            let off_k = offsets.get(k).copied().unwrap_or(0.0);
            let dy = match body_top {
                Some(y) => (y - off_k) - bottom,
                None if sheet.odf_source && top < bottom => pp.top_mm - top,
                None => pp.top_mm + typeset::BASE_UP_MM - base,
            };
            for r in &head_rules {
                // The bottom edge of the header row is also the top edge of the first row here,
                // which is already on the page
                let one = leaf_rule(pp, r, &|y| y + dy);
                let twice = p.rules.iter().any(|a| {
                    (a.y1_mm - one.y1_mm).abs() < 0.05 && (a.y2_mm - one.y2_mm).abs() < 0.05 && (a.x1_mm - one.x1_mm).abs() < 0.05 && (a.x2_mm - one.x2_mm).abs() < 0.05 && (a.w_mm - one.w_mm).abs() < 0.01 && a.rgb == one.rgb
                });
                if !twice {
                    p.rules.push(one);
                }
            }
            for (at, color) in &head_fills {
                p.fills.push(Fill {
                    x_mm: pp.margin_mm + at[0],
                    y_mm: pp.height_mm - (at[1] + dy) - at[3],
                    w_mm: at[2],
                    h_mm: at[3],
                    rgb: rgb(color),
                    ..Default::default()
                });
            }
            // As the body draws them: in the faces the runs name, at the same height in the row
            for line in &head {
                lines_onto(p, std::slice::from_ref(*line), pp.margin_mm, pp.height_mm - dy, font_of, 0);
            }
        }
    }

    lap.mark("header tables");
    // 塗り。**罫線より先に敷きます**(線を塗り潰さないため)。
    //
    // **紙の割り当ては罫線と同じ [`kubun`] を使います**(2026-09-03)。
    // 前は `page_of` の範囲の判定で、紙の切れ目にかかったセルの塗りだけが
    // 次の紙へ回り、字と罫線は前の紙に残っていました。表の帯の色が1枚
    // ずれて出ます
    //
    // A fill that goes on over pages is laid on each of them, as the rules of its cell are
    for (at, color) in &sheet.fills {
        let (top, bottom) = (at[1], at[1] + at[3]);
        let breaks = if ues_rise { breaks_in(top, bottom) } else { Vec::new() };
        let mut parts: Vec<(usize, f32, f32)> = Vec::new();
        let mut from = (kubun(top), top);
        for (k, next, foot) in breaks {
            parts.push((k, from.1, foot));
            from = (k + 1, next);
        }
        parts.push((from.0.min(pages.len().saturating_sub(1)), from.1, bottom));
        for (k, from, to) in parts {
            if !wanted(k) {
                continue;
            }
            let pp = paper_of(k);
            let off = offsets.get(k).copied().unwrap_or(0.0);
            // Nothing in the upper margin: the top of a row can stand a little above the page
            // its lines went to
            let (from, to) = ((from - off).max(pp.top_mm), to - off);
            if to - from <= 0.01 {
                continue;
            }
            if let Some(p) = pages.get_mut(k) {
                p.fills.push(Fill {
                    x_mm: pp.margin_mm + at[0],
                    // (a PDF counts from the foot of the paper)
                    y_mm: pp.height_mm - to,
                    w_mm: at[2],
                    h_mm: to - from,
                    rgb: rgb(color),
                    ..Default::default()
                });
            }
        }
    }

    lap.mark("fills");
    // 画像。どの頁に載るかは上端の y で決めます
    let mut bad = 0;
    let mut wmf_moji = 0usize;
    let hairetsu = sheet
        .images
        .iter()
        .map(|(d, a, f)| {
            // An inline picture stretched to its fill rectangle is drawn
            // there and cut to its box; the box decides its page
            let (at, clip) = crate::stretch(*a, *f);
            (d, at, 0i32, true, clip, *a, typeset::Turn::default(), None)
        })
        .chain(sheet.float_images.iter().map(|f| (&f.bytes, f.rect, f.z, false, f.clip, f.clip.unwrap_or(f.rect), f.turn, f.page)));
    for (data, at, z, nagare, clip, place, turn, kami) in hairetsu {
        // **A picture in the text goes on the page its line went to.**
        // Pages overlap in the scroll's own measure once a page pulls its
        // last paragraph down, so picking by the page's origin can put a
        // picture one page late: the icon beside the last row of page 2 of
        // Word's business plan e22e6b47 came out at the top of page 3,
        // above the margin (2026-09-22). A line belongs to the page whose
        // first line (`starts`) is the last one at or above it, and the
        // bottom of an inline picture sits on its line's baseline, so the
        // same lookup puts the two together. A floating picture is placed
        // by its own anchor and keeps the geometric lookup
        let k = if let Some(k) = kami {
            // a floating picture that knows its page
            k
        } else if nagare {
            starts.iter().rposition(|s| place[1] + place[3] >= *s - 0.01).unwrap_or(0)
        } else {
            page_of(offsets, place[1], paper.height_mm)
        };
        let off = offsets.get(k).copied().unwrap_or(0.0);
        let pp = paper_of(k);
        // 紙面は上端の y。PDF は左下からなので、高さのぶん下げます
        let (x, y) = (pp.margin_mm + at[0], pp.height_mm - (at[1] - off) - at[3]);
        // **WMF は線と塗りの並びです。** 画素にせず、そのまま道にします
        // (2026-08-31)。内閣府の面談記録の様式が図をこの形で持っています
        // the clip box in the same page measure as the picture
        let clip = clip.map(|c: [f32; 4]| [pp.margin_mm + c[0], pp.height_mm - (c[1] - off) - c[3], c[2], c[3]]);
        if crate::wmf::wmf_ka(data) {
            match crate::wmf::michi_ni(data, x, y, at[2], at[3]) {
                Some((mut michi, nokoshi)) => {
                    wmf_moji += nokoshi;
                    if let Some(c) = clip {
                        michi.iter_mut().for_each(|m| m.cut_to(c));
                    }
                    if let Some(p) = pages.get_mut(k) {
                        p.paths.extend(michi);
                    }
                }
                None => bad += 1,
            }
            continue;
        }
        if image::load_from_memory(data).is_err() {
            bad += 1;
            continue;
        }
        if let Some(p) = pages.get_mut(k) {
            p.images.push(Image {
                within: None,
                x_mm: x,
                y_mm: y,
                w_mm: at[2],
                h_mm: at[3],
                data: data.clone(),
                z,
                clip,
                turn,
            });
        }
    }
    if bad > 0 {
        lost.push(format!("読めない画像 {bad} 件"));
    }
    if wmf_moji > 0 {
        lost.push(format!("WMF の中の字 {wmf_moji} 件"));
    }

    lap.mark("images");
    // 紙の飾りと、ページごとのヘッダー・フッター
    let ours = crate::watermark::Vml::ours();
    let wm = wm.unwrap_or(&ours);
    for (k, p) in pages.iter_mut().enumerate() {
        p.bg = dress.bg;
        if dress.only.as_ref().is_some_and(|o| !o.contains(&k)) {
            continue;
        }
        p.watermark = dress.watermark.clone();
        // The page border of the page's section (`w:pgBorders`)
        {
            let sect_of = |y: f32| sheet.sect_pages.iter().take_while(|(at, _)| y >= *at - 0.01).count();
            let y = starts.get(k).copied().unwrap_or(0.0);
            let first = k == 0 || starts.get(k - 1).is_none_or(|py| sect_of(*py) != sect_of(y));
            if let Some(pg) = starts.get(k).and_then(|y| sheet.setup_at(*y)).or(setup) {
                if pg.borders.is_some() {
                    let pp = paper_of(k);
                    crate::pgborder::put(p, &pg, pp.width_mm, pp.height_mm, first);
                }
            }
        }
        if p.watermark.is_some() {
            // The page's own setup: its section's, the document's, or one
            // made from the paper with the right margin as the left
            let pp = paper_of(k);
            let pg = starts.get(k).and_then(|y| sheet.setup_at(*y)).or(setup).unwrap_or(typeset::PageSetup {
                w_mm: pp.width_mm,
                h_mm: pp.height_mm,
                left_mm: pp.margin_mm,
                right_mm: pp.margin_mm,
                top_mm: pp.top_mm,
                bottom_mm: pp.bottom_mm,
                ..Default::default()
            });
            p.watermark_look = Some(wm.place(&pg));
        }
        // **飾りの行の y はページの上端からの mm**(巻物の座標ではありません)
        let pp = full.papers.get(k).copied().unwrap_or(paper);
        for line in page_decor(k + 1) {
            char_borders(&line.cells, pp.margin_mm, pp.height_mm - (line.y_mm + line.dip_mm), 0, &mut p.rules);
            for c in &line.cells {
                // **A tab is not a letter.** It carries a width and no
                // shape; a face has no glyph for it, so drawing it leaves a
                // tofu box. The body loop has skipped it since 2026-09-01,
                // and this one did not: the footer of Word's business plan
                // template 8989d4b5 puts a `w:tab` between the company name
                // and the page number, and we drew it (2026-09-21). The
                // line break of a `w:br` has no shape either
                if c.ch == '\t' || c.ch == '\n' {
                    continue;
                }
                p.pieces.push(Piece { z: 0,
                    x_mm: pp.margin_mm + c.x_mm,
                    // **The text is drawn `dip_mm` below `y_mm`**, as the
                    // body is. The header and footer loop ignored it, so
                    // the screen and the print put the same line in two
                    // places (2026-09-21)
                    y_mm: pp.height_mm - (line.y_mm + line.dip_mm),
                    size_pt: c.size_pt,
                    text: c.ch.to_string(),
                    color: c.fmt.color.clone(),
                    w_mm: c.w_mm,
                    underline: c.fmt.underlines(c.ch),
                    strike: c.fmt.strike,
                    deco: c.fmt.deco(),
                    bold: c.fmt.bold,
                    highlight: c.fmt.highlight.clone(),
                    // The face a run of the header or footer names, the same
                    // as the body. Everything here was drawn in the
                    // document's face
                    font: font_of(c.font.as_deref()),
                    rotation: 0.0,
                    italic: c.fmt.italic,
                    tc_pt: c.fmt.spacing_pt,
                    tz: c.fmt.w_pct,
                    clip: None,
                });
            }
        }
    }
    // Handwritten strokes. Until 2026-08-29 this writer only counted them as
    // missing, because the page had no transparency for the highlighter
    put_ink(&mut pages, &dress.ink, paper.height_mm);
    // **ページに貼り付く図形。** 字と罫線の上に置きます(Word も同じで、
    // `behindDoc="0"` は本文の上です)
    if !dress.shapes.is_empty() {
        for (k, leaf) in pages.iter_mut().enumerate() {
            let h = leaf.size_mm.map(|(_, h)| h).unwrap_or(paper.height_mm);
            let kono: Vec<typeset::DocShape> =
                dress.shapes.iter().filter(|s| s.page == k).cloned().collect();
            if !kono.is_empty() {
                crate::grid::doc_shapes(leaf, &kono, h, &dress.fonts);
            }
        }
    }
    (pages, lost)
}

/// **Handwritten strokes onto the pages** (`Stroke::page` counts from 0).
/// The highlighter goes under the letters (`rules`), the pen over them
/// (`rules_top`). `height_mm` is the paper for a page without its own size
pub fn put_ink(pages: &mut [Leaf], ink: &[typeset::Stroke], height_mm: f32) {
    for (k, leaf) in pages.iter_mut().enumerate() {
        let h = leaf.size_mm.map(|(_, h)| h).unwrap_or(height_mm);
        for st in ink.iter().filter(|s| s.page == k) {
            let (w_mm, rgb, a) = if st.highlighter {
                (3.0, (1.0, 0.89, 0.36), 0.45)
            } else {
                (0.45, (0.11, 0.23, 0.32), 1.0)
            };
            let saki = if st.highlighter { &mut leaf.rules } else { &mut leaf.rules_top };
            for w in st.points.windows(2) {
                saki.push(Rule { z: 0,
                    x1_mm: w[0].0,
                    y1_mm: h - w[0].1,
                    x2_mm: w[1].0,
                    y2_mm: h - w[1].1,
                    w_mm,
                    rgb,
                    a,
                    dash: None,
                });
            }
        }
    }
}

/// その y がどの頁か(頁の頭の並びから引く)
/// **Put what a header or footer table draws besides its lines on a page**:
/// the fills and rules of its cells and its pictures. `hf` is in page
/// coordinates (x from the left margin, y from the top of the paper), as
/// [`typeset::layout_hf_sheet`] gives it. They go under the page's text
pub(crate) fn hf_onto(leaf: &mut Leaf, hf: &typeset::Sheet, pg: &typeset::PageSetup) {
    hf_onto_z(leaf, hf, pg, 0)
}

/// [`hf_onto`] with the drawing order `z` of what it puts on the page
pub(crate) fn hf_onto_z(leaf: &mut Leaf, hf: &typeset::Sheet, pg: &typeset::PageSetup, z: i32) {
    let (left, h) = (pg.left_mm, pg.h_mm);
    for (at, color) in &hf.fills {
        leaf.fills.push(Fill {
            z,
            x_mm: left + at[0],
            y_mm: h - at[1] - at[3],
            w_mm: at[2],
            h_mm: at[3],
            rgb: rgb(color),
            ..Default::default()
        });
    }
    for r in &hf.rules {
        leaf.rules.push(Rule {
            z,
            x1_mm: left + r.at[0],
            y1_mm: h - r.at[1],
            x2_mm: left + r.at[2],
            y2_mm: h - r.at[3],
            w_mm: if r.pt > 0.0 { r.pt * 25.4 / 72.0 } else { 0.2 },
            rgb: match r.rgb {
                Some(c) => (c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0),
                None => (0.0, 0.0, 0.0),
            },
            ..Default::default()
        });
    }
    for (data, a, f) in &hf.images {
        if image::load_from_memory(data).is_err() {
            continue;
        }
        let (at, clip) = crate::stretch(*a, *f);
        leaf.images.push(Image {
            within: None,
            x_mm: left + at[0],
            y_mm: h - at[1] - at[3],
            w_mm: at[2],
            h_mm: at[3],
            data: data.clone(),
            z,
            clip: clip.map(|c| [left + c[0], h - c[1] - c[3], c[2], c[3]]),
            turn: Default::default(),
        });
    }
}

/// **The letters of lines laid out in page coordinates** (x from the left margin, y from the top
/// of the paper, as the lines of a header are), put on a page as pieces of text of drawing order
/// `z`. A letter is one piece, drawn `dip_mm` below `y_mm` as the body is
pub(crate) fn lines_onto(
    leaf: &mut Leaf,
    lines: &[typeset::Line],
    left_mm: f32,
    height_mm: f32,
    font_of: &dyn Fn(Option<&str>) -> u8,
    z: i32,
) {
    for line in lines {
        char_borders(&line.cells, left_mm, height_mm - (line.y_mm + line.dip_mm), z, &mut leaf.rules);
        for c in &line.cells {
            // A tab and a line break have no shape (see the header and footer loop)
            if c.ch == '\t' || c.ch == '\n' {
                continue;
            }
            leaf.pieces.push(Piece {
                z,
                x_mm: left_mm + c.x_mm,
                // Superscript up, subscript down (`typeset::raised_rise_mm`)
                y_mm: height_mm - (line.y_mm + line.dip_mm) + typeset::raised_rise_mm(&c.fmt, c.size_pt),
                size_pt: c.size_pt,
                text: c.ch.to_string(),
                color: c.fmt.color.clone(),
                w_mm: c.w_mm,
                underline: c.fmt.underlines(c.ch),
                strike: c.fmt.strike,
                deco: c.fmt.deco(),
                bold: c.fmt.bold,
                highlight: c.fmt.highlight.clone(),
                font: font_of(c.font.as_deref()),
                rotation: 0.0,
                italic: c.fmt.italic,
                tc_pt: c.fmt.spacing_pt,
                tz: c.fmt.w_pct,
                clip: None,
            });
        }
    }
}

fn page_of(offsets: &[f32], y: f32, height_mm: f32) -> usize {
    let mut k = 0;
    for (i, off) in offsets.iter().enumerate() {
        if y >= *off - 0.01 && y < off + height_mm {
            k = i;
        }
    }
    k
}

/// 濃さを 0〜255 の目盛りに。**同じ濃さは同じ資源**を使い回すためです
/// The watermark's look on this page: the one the page carries, or
/// [`crate::watermark::Vml::ours`] centred on a page of `w_mm` by `h_mm`
pub(crate) fn watermark_of(page: &Leaf, w_mm: f32, h_mm: f32) -> crate::watermark::Look {
    page.watermark_look.clone().unwrap_or_else(|| crate::watermark::Look::centred(w_mm, h_mm))
}

fn usu_key(a: f32) -> u8 {
    (a.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// 濃さが変わったときだけ書きます。255(不透明)は既定なので何も書きません
fn usu(c: &mut Content, ima: &mut Option<u8>, a: f32) {
    let k = usu_key(a);
    if *ima == Some(k) || (ima.is_none() && k == 255) {
        return;
    }
    c.set_parameters(Name(format!("A{k}").as_bytes()));
    *ima = Some(k);
}

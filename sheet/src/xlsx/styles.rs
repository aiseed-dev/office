//! xlsx の `styles.xml` — セルの見た目。
//!
//! xlsx はセルに書式を直接書かない。`<c r="A1" s="3">` の `s` が
//! `styles.xml` の `cellXfs` の何番目か、という**索引**になっている。
//! だから読むときは表を先に作り、書くときは使った組み合わせを集めて表にする。
//!
//! **日本の帳票は罫線で出来ている**ので、ここは飾りではない。
//! 罫線を落とすと、書類として通らないものが出来上がる。

use std::collections::BTreeMap;

use quick_xml::events::Event;
use quick_xml::Reader;

use book::{BStyle, Borders, CellFormat, Edge, HAlign, VAlign};

/// styles.xml の <font> 1つぶん。
#[derive(Debug, Clone, Default, PartialEq)]
struct Fnt {
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
    subscript: bool,
    superscript: bool,
    size_c: Option<u32>,
    color: Option<String>,
    color_theme: Option<(u8, i32)>,
    name: Option<String>,
}

fn local(n: &[u8]) -> &[u8] {
    match n.iter().position(|c| *c == b':') {
        Some(i) => &n[i + 1..],
        None => n,
    }
}

fn attr(e: &quick_xml::events::BytesStart, k: &str) -> Option<String> {
    e.attributes().flatten().find(|a| local(a.key.as_ref()) == k.as_bytes())
        .and_then(|a| a.unescape_value().ok().map(|v| v.to_string()))
}

/// `styles.xml` を読んで、索引 → 書式 の表にする。
pub fn parse(xml: &str, theme: &[String]) -> Vec<CellFormat> {
    parse_section(xml, theme, b"cellXfs")
}

/// 型紙が持つ**名前付きセルスタイル**(「見出し 1」など)。
/// 返りは (名前, builtinId, 書式)。書式の実体は `cellStyleXfs` の方にある。
///
/// マークダウンの見出しの大きさはここから引く(2026-08-09 発注者
/// 「テンプレートに設定できませんか?」)— **書式は帳票の側にある**ので、
/// 型紙(.xltx)に「見出し 1」を定義しておけば、そこから作ったブック全部に効く。
/// Excel で「見出し 1」を編集しても追随する。
pub fn parse_named(xml: &str, theme: &[String]) -> Vec<(String, Option<u32>, CellFormat)> {
    let base = parse_section(xml, theme, b"cellStyleXfs");
    let mut out = Vec::new();
    let mut r = Reader::from_str(xml);
    let mut buf = Vec::new();
    loop {
        let e = match r.read_event_into(&mut buf) {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => e,
            Ok(Event::Eof) | Err(_) => break,
            _ => {
                buf.clear();
                continue;
            }
        };
        if local(e.name().as_ref()) == b"cellStyle" {
            let name = attr(&e, "name").unwrap_or_default();
            let xf: usize = attr(&e, "xfId").and_then(|v| v.parse().ok()).unwrap_or(0);
            let builtin = attr(&e, "builtinId").and_then(|v| v.parse().ok());
            if let Some(f) = base.get(xf) {
                out.push((name, builtin, f.clone()));
            }
        }
        buf.clear();
    }
    out
}

/// `<fills>` の1件。**べた塗り以外もここに収まる。**
///
/// 前は `Option<String>`(色1つ)で持っていた。柄(`patternType="lightGrid"`)
/// もグラデーションも色1つに潰れるので、**そのセルの書式を1つでも触ると
/// 柄がべた塗りに化けていた**(2026-08-13、実測で見つけた。ファイルを
/// 開いて保存するだけなら styles.xml の据え置きで無事だったので、
/// 触るまで表に出なかった)。
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct FillDef {
    /// べた塗りの色、柄のときは**前景色**(fgColor)
    pub color: Option<String>,
    /// 柄の名前(`solid` と `none` は入れない)
    pub pattern: Option<String>,
    /// 柄の地の色(bgColor)
    pub bg: Option<String>,
    pub grad: Option<book::Gradient>,
    /// The colour was chosen from the theme (number, tint x 1000; ECMA-376 18.8.3 `fgColor@theme`)
    pub theme: Option<(u8, i32)>,
}

impl FillDef {
    fn from_fmt(f: &CellFormat) -> Self {
        Self {
            color: f.fill.clone(),
            pattern: f.fill_pattern.clone(),
            bg: f.fill_bg.clone(),
            grad: f.fill_grad.clone(),
            theme: f.fill.as_ref().and(f.fill_theme),
        }
    }
    /// 塗りが何も無い(= fills の 0 番でよい)
    fn is_none(&self) -> bool {
        self.color.is_none() && self.pattern.is_none() && self.grad.is_none()
    }
}

/// **ブックの標準の書体**(`styles.xml` の `<fonts>` の1本目)。
/// 返りは (名前, 大きさ pt)。
///
/// 列幅を紙の長さに直すのに要ります(2026-08-31)。xlsx の列幅は「標準の
/// 書体の数字が何文字ぶん入るか」で書いてあるので、その数字1字の幅を
/// 知らないとミリに直せません。LibreOffice も同じ所を見ています
/// (`sc/source/filter/oox/unitconverter.cxx` の
/// `getStyles().getDefaultFont()` と「get maximum width of all digits」)。
pub fn default_font(xml: &str) -> Option<(String, f32)> {
    let mut r = Reader::from_str(xml);
    let mut buf = Vec::new();
    let (mut in_fonts, mut owari) = (false, false);
    let mut seen = 0;
    let (mut na, mut pt) = (None, None);
    loop {
        match r.read_event_into(&mut buf) {
            Ok(Event::Eof) | Err(_) => break,
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => match local(e.name().as_ref()) {
                b"fonts" => in_fonts = true,
                // Only the first `<font>` is the standard font. A first font
                // that says nothing (`<font></font>`, which officework wrote
                // before) must not let the second one's size count
                b"font" if in_fonts => {
                    seen += 1;
                    if seen > 1 {
                        owari = true;
                    }
                }
                b"name" | b"rFont" if in_fonts && !owari => na = attr(&e, "val"),
                b"sz" if in_fonts && !owari => {
                    pt = attr(&e, "val").and_then(|v| v.parse::<f32>().ok())
                }
                _ => {}
            },
            Ok(Event::End(e)) if local(e.name().as_ref()) == b"fonts" => break,
            _ => {}
        }
        buf.clear();
    }
    // 名前の無い標準の書体(こちらが書く xlsx)は、大きさだけ持つ。
    // 名前は空 — 描く側は字が組める書体を選び、大きさはこれに従う
    Some((na.unwrap_or_default(), pt?))
}

/// The fonts of `<fonts>` as the guide of a phonetic text uses them (`phoneticPr fontId` is an
/// index into this list). A part that is the same as the first font (the standard font of the
/// workbook) is left out, so that a guide in the standard font follows the text of its cell as
/// it does when this program writes a reading.
pub fn guide_fonts(xml: &str, theme: &[String]) -> Vec<Option<book::GuideFont>> {
    let mut r = Reader::from_str(xml);
    let mut buf = Vec::new();
    let mut fonts: Vec<Fnt> = Vec::new();
    let mut cur = Fnt::default();
    let mut in_fonts = false;
    loop {
        let ev = r.read_event_into(&mut buf);
        let (e, empty) = match &ev {
            Ok(Event::Eof) | Err(_) => break,
            Ok(Event::Start(e)) => (Some(e), false),
            Ok(Event::Empty(e)) => (Some(e), true),
            Ok(Event::End(e)) => {
                match local(e.name().as_ref()) {
                    b"font" if in_fonts => fonts.push(std::mem::take(&mut cur)),
                    b"fonts" => break,
                    _ => {}
                }
                (None, false)
            }
            _ => (None, false),
        };
        if let Some(e) = e {
            match local(e.name().as_ref()) {
                b"fonts" => in_fonts = true,
                b"font" if in_fonts => {
                    cur = Fnt::default();
                    if empty {
                        fonts.push(std::mem::take(&mut cur));
                    }
                }
                b"b" if in_fonts => cur.bold = on(e),
                b"i" if in_fonts => cur.italic = on(e),
                b"sz" if in_fonts => {
                    cur.size_c = attr(e, "val").and_then(|v| v.parse::<f32>().ok()).map(|pt| (pt * 100.0) as u32);
                }
                b"color" if in_fonts => {
                    cur.color = rgb(e).or_else(|| indexed(e));
                    cur.color_theme = theme_ref(e);
                    if cur.color.is_none() {
                        cur.color = cur.color_theme.map(|(i, t)| book::theme::resolve(theme, i, t as f32 / 1000.0));
                    }
                }
                b"name" if in_fonts => cur.name = attr(e, "val"),
                _ => {}
            }
        }
        buf.clear();
    }
    let first = fonts.first().cloned().unwrap_or_default();
    fonts
        .iter()
        .map(|f| {
            let g = book::GuideFont {
                name: f.name.clone().filter(|n| Some(n) != first.name.as_ref()),
                size_pt: f.size_c.filter(|c| Some(*c) != first.size_c).map(|c| c as f32 / 100.0),
                bold: f.bold,
                italic: f.italic,
                color: f.color.clone().filter(|c| Some(c) != first.color.as_ref()),
            };
            (g != book::GuideFont::default()).then_some(g)
        })
        .collect()
}

/// Appends the fonts to `<fonts>` of a styles part and returns the index of the first one
/// (`None` when the part has no `<fonts>`). The fonts are the guides' own: a part that is not set
/// is left out, so that the guide follows the text of the cell.
pub fn append_guide_fonts(styles: &mut String, fonts: &[book::GuideFont]) -> Option<usize> {
    let (a, z) = section(styles, "fonts")?;
    let head = &styles[a..z];
    let count = head.matches("<font>").count() + head.matches("<font ").count() + head.matches("<font/>").count();
    let mut add = String::new();
    for g in fonts {
        add.push_str(&font_xml(&Fnt {
            bold: g.bold,
            italic: g.italic,
            size_c: g.size_pt.map(|p| (p * 100.0).round() as u32),
            color: g.color.clone(),
            name: g.name.clone(),
            ..Default::default()
        }));
    }
    styles.insert_str(z, &add);
    bump_count(styles, "fonts", fonts.len());
    Some(count)
}

fn parse_section(xml: &str, theme: &[String], want: &[u8]) -> Vec<CellFormat> {
    let mut fonts: Vec<Fnt> = Vec::new();
    let mut fills: Vec<FillDef> = Vec::new();
    let mut borders: Vec<Borders> = Vec::new();
    let mut numfmts: BTreeMap<u32, String> = BTreeMap::new();
    let mut xfs: Vec<CellFormat> = Vec::new();

    // いま何の中にいるか。同じ名前の要素が section ごとに意味を変えるため
    let (mut in_fonts, mut in_fills, mut in_borders, mut in_cellxfs) = (false, false, false, false);
    let mut font = Fnt::default();
    let mut fill = FillDef::default();
    let mut pattern_none = false;
    // グラデーションの中(`<color>` は書体にも柄にも出るので、ここで分ける)
    let mut in_grad = false;
    let mut grad_pos: u32 = 0;
    let mut fill_theme: Option<(u8, i32)> = None;
    let mut fill_themes: Vec<Option<(u8, i32)>> = Vec::new();
    let mut bd = Borders::default();
    let mut side: Option<Vec<u8>> = None;
    let mut xf: Option<(usize, usize, usize, u32)> = None;
    // **xf を閉じるときに1回だけ積む。** 中身は <alignment> のあとに
    // <protection> が来る決まりなので、alignment で積んでしまうと保護の
    // 印を取りこぼす(セルのロックが往復しなくなる)
    let mut xf_fmt: Option<CellFormat> = None;
    let mut xf_unlocked = false;
    let mut xf_hidden = false;
    // The cell style of the xf (`xfId`, ECMA-376 18.8.45 -> 18.8.7), only for the cell formats
    let style_names = if want == b"cellXfs" { cell_style_names(xml) } else { Vec::new() };
    let mut xf_style: Option<String> = None;

    let mut r = Reader::from_str(xml);
    let mut buf = Vec::new();
    loop {
        let ev = r.read_event_into(&mut buf);
        let (e, empty) = match &ev {
            Ok(Event::Start(e)) => (e.clone(), false),
            Ok(Event::Empty(e)) => (e.clone(), true),
            Ok(Event::End(e)) => {
                match local(e.name().as_ref()) {
                    b"fonts" => in_fonts = false,
                    b"fills" => in_fills = false,
                    b"borders" => in_borders = false,
                    x if x == want => in_cellxfs = false,
                    b"font" if in_fonts => fonts.push(std::mem::take(&mut font)),
                    b"fill" if in_fills => {
                        fills.push(std::mem::take(&mut fill));
                        fill_themes.push(fill_theme.take());
                    }
                    b"gradientFill" if in_fills => in_grad = false,
                    b"border" if in_borders => borders.push(std::mem::take(&mut bd)),
                    b"xf" if in_cellxfs => {
                        let done = xf_fmt.take().or_else(|| {
                            xf.map(|x| {
                                resolve(x, &fonts, &fills, &fill_themes, &borders,
                                        &numfmts, None, None)
                            })
                        });
                        if let Some(mut f) = done {
                            f.unlocked = xf_unlocked;
                            f.formula_hidden = xf_hidden;
                            f.style = xf_style.take();
                            xfs.push(f);
                        }
                        xf = None;
                        xf_unlocked = false;
                        xf_hidden = false;
                    }
                    _ => {}
                }
                buf.clear();
                continue;
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {
                buf.clear();
                continue;
            }
        };
        let n = local(e.name().as_ref()).to_vec();
        match n.as_slice() {
            b"fonts" => in_fonts = true,
            b"fills" => in_fills = true,
            b"borders" => in_borders = true,
            x if x == want => in_cellxfs = true,
            b"numFmt" => {
                if let (Some(id), Some(code)) = (attr(&e, "numFmtId"), attr(&e, "formatCode")) {
                    if let Ok(i) = id.parse() {
                        numfmts.insert(i, code);
                    }
                }
            }
            b"font" if in_fonts => {
                font = Fnt::default();
                if empty {
                    fonts.push(std::mem::take(&mut font));
                }
            }
            b"b" if in_fonts => font.bold = on(&e),
            b"i" if in_fonts => font.italic = on(&e),
            b"u" if in_fonts => font.underline = true,
            b"strike" if in_fonts => font.strike = on(&e),
            b"vertAlign" if in_fonts => {
                // ECMA-376 18.4.14: baseline, subscript or superscript
                let v = attr(&e, "val");
                font.subscript = v.as_deref() == Some("subscript");
                font.superscript = v.as_deref() == Some("superscript");
            }
            b"sz" if in_fonts => {
                font.size_c = attr(&e, "val")
                    .and_then(|v| v.parse::<f32>().ok())
                    .map(|pt| (pt * 100.0) as u32);
            }
            b"color" if in_borders => {
                // 罫線の色(<left style="thin"><color rgb="FF00B050"/></left>)。
                // rgb は FFRRGGBB — 先頭の透過は捨てて RRGGBB で持つ。
                //
                // **indexed も読む。** 文字と塗りは最初から両方見ていたのに、
                // 罫線だけ rgb しか見ていなかった(2026-08-10 に家計調査で発覚 —
                // `<color indexed="12"/>` の**青い罫線が黒で描かれていた**)。
                // 64(自動)は色ではないので indexed() が None を返し、そのときは
                // 色なし = 既定の色で描く
                // A theme colour too (`<color theme="5"/>`, with its tint), as
                // a letter's: Excel's gallery templates colour every border
                // so, and they were drawn black (2026-10-16)
                let themed = || theme_ref(&e).map(|(i, t)| book::theme::resolve(theme, i, t as f32 / 1000.0));
                if let (Some(sd), Some(c)) = (&side, rgb(&e).or_else(|| indexed(&e)).or_else(themed)) {
                    if let Ok(v) = u32::from_str_radix(&c, 16) {
                        let (edge, k) = match sd.as_slice() {
                            b"left" => (&mut bd.left, 2),
                            b"right" => (&mut bd.right, 3),
                            b"top" => (&mut bd.top, 0),
                            b"diagonal" => (&mut bd.diag, 4),
                            _ => (&mut bd.bottom, 1),
                        };
                        if edge.on {
                            edge.color = Some(v);
                            // The theme colour is kept as the theme colour (ECMA-376 18.8.3)
                            bd.themes[k] = if rgb(&e).is_some() || indexed(&e).is_some() { None } else { theme_ref(&e) };
                        }
                    }
                }
            }
            b"color" if in_fonts => {
                font.color = rgb(&e).or_else(|| indexed(&e));
                font.color_theme = theme_ref(&e);
                if font.color.is_none() {
                    // テーマ由来はここで実際の色に解く(画面と紙が使う)
                    font.color = font
                        .color_theme
                        .map(|(i, t)| book::theme::resolve(theme, i, t as f32 / 1000.0));
                }
            }
            // 書体は文書の設定。読み捨てない
            b"name" if in_fonts => font.name = attr(&e, "val"),
            b"fill" if in_fills => {
                fill = FillDef::default();
                pattern_none = false;
                in_grad = false;
                if empty {
                    fills.push(std::mem::take(&mut fill));
                    fill_themes.push(fill_theme.take());
                }
            }
            // patternType="none" は塗り無し(fgColor が書かれていても)。
            // **solid 以外の柄は名前ごと持つ** — 潰すと、触った途端に
            // 網目や斜線がべた塗りに化ける
            b"patternFill" if in_fills => {
                let ty = attr(&e, "patternType");
                pattern_none = ty.as_deref() == Some("none");
                fill.pattern = match ty.as_deref() {
                    None | Some("none") | Some("solid") => None,
                    Some(t) => Some(t.to_string()),
                };
            }
            b"gradientFill" if in_fills => {
                in_grad = true;
                let deg = attr(&e, "degree")
                    .and_then(|v| v.parse::<f64>().ok())
                    .map(|d| (d * 100.0).round() as i32)
                    .unwrap_or(0);
                let path = attr(&e, "type").filter(|t| t != "linear");
                // The focus of a `path` gradient: the rectangle `left`, `top`, `right`, `bottom`
                // (fractions of the cell, 0 when not stated), kept as the point in its middle
                let at = |k: &str| attr(&e, k).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
                let center = path.as_ref().map(|_| {
                    let m = |a: f64, b: f64| (((a + b) / 2.0) * 1000.0).round().clamp(0.0, 1000.0) as u32;
                    (m(at("left"), at("right")), m(at("top"), at("bottom")))
                });
                fill.grad = Some(book::Gradient { center, alphas: Vec::new(),
                    degree_c: deg,
                    stops: Vec::new(),
                    // 線形(既定)以外は型名ごと抱える
                    path,
                });
            }
            b"stop" if in_grad => {
                grad_pos = attr(&e, "position")
                    .and_then(|v| v.parse::<f64>().ok())
                    .map(|p| (p * 1000.0).round().clamp(0.0, 1000.0) as u32)
                    .unwrap_or(0);
            }
            // グラデーションの色。**書体の <color> と同じ名前**なので
            // in_grad で分ける(混ぜると文字色が虹に持っていかれる)
            b"color" if in_grad => {
                if let Some(c) = rgb(&e).or_else(|| indexed(&e)) {
                    if let Some(g) = &mut fill.grad {
                        g.stops.push((grad_pos, c));
                    }
                }
            }
            // 塗りは patternFill > fgColor に入る
            b"fgColor" if in_fills && !pattern_none => {
                fill_theme = theme_ref(&e);
                fill.color = rgb(&e).or_else(|| indexed(&e)).or_else(|| {
                    fill_theme.map(|(i, t)| book::theme::resolve(theme, i, t as f32 / 1000.0))
                });
                // A colour given as `rgb` is not a theme colour, even when `theme` is also there
                fill.theme = if rgb(&e).is_some() { None } else { fill_theme };
            }
            // 柄の地の色。**柄があるときだけ持つ** — べた塗りの bgColor は
            // `indexed="64"`(自動)で意味を持たず、拾うと差分が濁る
            b"bgColor" if in_fills && !pattern_none && fill.pattern.is_some() => {
                fill.bg = rgb(&e).or_else(|| indexed(&e));
            }
            b"border" if in_borders => {
                bd = Borders::default();
                // **斜めの向きは `<border>` に付きます**(2026-08-31)。
                // 線そのものは子の `<diagonal>` です
                let on = |k: &str| matches!(attr(&e, k).as_deref(), Some("1") | Some("true"));
                bd.diag_down = on("diagonalDown");
                bd.diag_up = on("diagonalUp");
                if empty {
                    borders.push(std::mem::take(&mut bd));
                }
            }
            b"left" | b"right" | b"top" | b"bottom" | b"diagonal" if in_borders => {
                // style 属性が無い/none のときは引かれていない。
                // 線種は from_xlsx(知らない線種は細実線)。色は子の <color rgb>
                let edge = match attr(&e, "style") {
                    Some(st) if st != "none" => {
                        Edge::line(BStyle::from_xlsx(&st), None)
                    }
                    _ => Edge::OFF,
                };
                match n.as_slice() {
                    b"left" => bd.left = edge,
                    b"right" => bd.right = edge,
                    b"top" => bd.top = edge,
                    b"diagonal" => bd.diag = edge,
                    _ => bd.bottom = edge,
                }
                side = Some(n.clone());
            }
            b"xf" if in_cellxfs => {
                let g = |k: &str| attr(&e, k).and_then(|v| v.parse().ok()).unwrap_or(0);
                let x = (g("fontId"), g("fillId"), g("borderId"), g("numFmtId") as u32);
                xf_style = attr(&e, "xfId")
                    .and_then(|v| v.parse::<usize>().ok())
                    .and_then(|i| style_names.get(i).cloned().flatten());
                if empty {
                    let mut f = resolve(x, &fonts, &fills, &fill_themes, &borders, &numfmts, None, None);
                    f.style = xf_style.take();
                    xfs.push(f);
                } else {
                    xf = Some(x);
                    xf_fmt = None;
                    // 保護の印を xf の始まりでも畳む。**終わりの畳みだけでも
                    // 普通の xlsx は通る**(試験で確かめた)ので、これは
                    // `</xf>` に辿り着けない壊れた原文への備え。
                    // `xf_unlocked` が前からそうしていたのに合わせた
                    xf_unlocked = false;
                    xf_hidden = false;
                }
            }
            b"alignment" if in_cellxfs => {
                if let Some(x) = xf {
                    let a = attr(&e, "horizontal").map(|v| HAlign::from_xlsx(&v));
                    let va = attr(&e, "vertical").map(|v| VAlign::from_xlsx(&v));
                    let wrap = attr(&e, "wrapText").as_deref() == Some("1");
                    let rot = attr(&e, "textRotation").and_then(|v| v.parse::<i32>().ok());
                    let rtl_text = attr(&e, "readingOrder").as_deref() == Some("2");
                    let mut f = resolve(x, &fonts, &fills, &fill_themes, &borders, &numfmts, a, rot);
                    f.rtl_text = rtl_text;
                    f.valign = va.unwrap_or_default();
                    f.wrap = wrap;
                    f.shrink = attr(&e, "shrinkToFit").as_deref() == Some("1");
                    f.indent = attr(&e, "indent")
                        .and_then(|v| v.parse::<u8>().ok())
                        .unwrap_or(0)
                        .min(250);
                    xf_fmt = Some(f);
                }
            }
            // セルのロック。xlsx は「ロック済み」を既定にして locked="1" を
            // 省くので、**locked="0" のときだけ**ロックを外した印を立てる
            b"protection" if in_cellxfs => {
                if matches!(attr(&e, "locked").as_deref(), Some("0") | Some("false")) {
                    xf_unlocked = true;
                }
                // 式を隠すは既定が「隠さない」なので、立っているときだけ
                if matches!(attr(&e, "hidden").as_deref(), Some("1") | Some("true")) {
                    xf_hidden = true;
                }
            }
            _ => {}
        }
        let _ = &side;
        buf.clear();
    }
    xfs
}

/// The name of the cell style each `xfId` points to (`cellStyles`, ECMA-376 18.8.8); `None` for
/// the style Normal (`builtinId` 0), which is what a cell has when it says nothing
fn cell_style_names(xml: &str) -> Vec<Option<String>> {
    let mut out: Vec<Option<String>> = Vec::new();
    let mut seen: Vec<bool> = Vec::new();
    let mut r = Reader::from_str(xml);
    let mut buf = Vec::new();
    loop {
        match r.read_event_into(&mut buf) {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) if local(e.name().as_ref()) == b"cellStyle" => {
                if let (Some(name), Some(i)) = (attr(&e, "name"), attr(&e, "xfId").and_then(|v| v.parse::<usize>().ok())) {
                    if out.len() <= i {
                        out.resize(i + 1, None);
                        seen.resize(i + 1, false);
                    }
                    if !seen[i] {
                        seen[i] = true;
                        out[i] = (attr(&e, "builtinId").as_deref() != Some("0")).then_some(name);
                    }
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    out
}

fn on(e: &quick_xml::events::BytesStart) -> bool {
    !matches!(attr(e, "val").as_deref(), Some("0") | Some("false"))
}

/// `rgb="FFRRGGBB"` から `RRGGBB` を取る(先頭2桁は不透明度)。
fn rgb(e: &quick_xml::events::BytesStart) -> Option<String> {
    let v = attr(e, "rgb")?;
    let s = if v.len() == 8 { &v[2..] } else { &v[..] };
    (s.len() == 6).then(|| s.to_uppercase())
}

/// テーマ由来の色(`theme="4" tint="0.4"`)。番号と明るさの加減×1000
fn theme_ref(e: &quick_xml::events::BytesStart) -> Option<(u8, i32)> {
    let idx: u8 = attr(e, "theme")?.parse().ok()?;
    let tint: f32 = attr(e, "tint").and_then(|v| v.parse().ok()).unwrap_or(0.0);
    Some((idx, (tint * 1000.0).round() as i32))
}

/// The colour of an element (`rgb`, `indexed` or `theme`), and the theme colour it was worked out
/// from. `auto`, and the numbers 64 and 65, name no colour (ECMA-376 18.8.3, 18.8.27)
pub(super) fn colour(e: &quick_xml::events::BytesStart, theme: &[String]) -> Option<(String, Option<(u8, i32)>)> {
    if let Some(c) = rgb(e).or_else(|| indexed(e)) {
        return Some((c, None));
    }
    theme_ref(e).map(|(i, t)| (book::theme::resolve(theme, i, t as f32 / 1000.0), Some((i, t))))
}

/// 昔ながらの indexed 色(`indexed="22"`)。標準パレット 64 色。
/// 64(自動=前景)と 65(背景)は色ではないので None
fn indexed(e: &quick_xml::events::BytesStart) -> Option<String> {
    const PALETTE: [&str; 64] = [
        "000000", "FFFFFF", "FF0000", "00FF00", "0000FF", "FFFF00", "FF00FF", "00FFFF",
        "000000", "FFFFFF", "FF0000", "00FF00", "0000FF", "FFFF00", "FF00FF", "00FFFF",
        "800000", "008000", "000080", "808000", "800080", "008080", "C0C0C0", "808080",
        "9999FF", "993366", "FFFFCC", "CCFFFF", "660066", "FF8080", "0066CC", "CCCCFF",
        "000080", "FF00FF", "FFFF00", "00FFFF", "800080", "800000", "008080", "0000FF",
        "00CCFF", "CCFFFF", "CCFFCC", "FFFF99", "99CCFF", "FF99CC", "CC99FF", "FFCC99",
        "3366FF", "33CCCC", "99CC00", "FFCC00", "FF9900", "FF6600", "666699", "969696",
        "003366", "339966", "003300", "333300", "993300", "993366", "333399", "333333",
    ];
    let i: usize = attr(e, "indexed")?.parse().ok()?;
    PALETTE.get(i).map(|s| s.to_string())
}

// **引数を束ねません。** どれも別々の物で、まとめた構造体を作ると
// 「何を渡したか」が呼ぶ側から見えなくなります
#[allow(clippy::too_many_arguments)]
fn resolve(
    (fid, fillid, bid, nfid): (usize, usize, usize, u32),
    fonts: &[Fnt],
    fills: &[FillDef],
    fill_themes: &[Option<(u8, i32)>],
    borders: &[Borders],
    numfmts: &BTreeMap<u32, String>,
    align: Option<HAlign>,
    rot: Option<i32>,
) -> CellFormat {
    let mut f = fonts.get(fid).cloned().unwrap_or_default();
    // **標準の書体と同じ大きさは「言っていない」に戻す。** こちらが書く xlsx は
    // 全部の書体に標準の大きさを入れる(Excel が自分の既定 — この Mac では
    // 游ゴシック 12pt — を当てて行を広げないように)ので、そのまま読むと
    // 素のセルが「11pt を指定した」に化けて往復で書式が変わる。標準と同じ
    // 大きさは None にし、描くときはブックの標準の大きさ(`Book::default_font`、
    // `PrintSetup::default_pt`)に落とす(2026-09-08)。名前はそのまま持つ
    // (Normal の書体の名前は書式の一部 — 下の `default_font_is_kept_as_a_style`)
    if let Some(f0) = fonts.first() {
        if f.size_c == f0.size_c {
            f.size_c = None;
        }
    }
    let fl = fills.get(fillid).cloned().unwrap_or_default();
    CellFormat {
        bold: f.bold,
        italic: f.italic,
        underline: f.underline,
        strike: f.strike,
        subscript: f.subscript,
        superscript: f.superscript,
        rotation: rot,
        rtl_text: false,
        size_c: f.size_c,
        valign: VAlign::default(),
        wrap: false,
        shrink: false,
        indent: 0,
        color: f.color,
        color_theme: f.color_theme,
        fill_theme: fill_themes.get(fillid).copied().flatten(),
        font: f.name,
        fill: fl.color,
        fill_pattern: fl.pattern,
        fill_bg: fl.bg,
        fill_grad: fl.grad,
        borders: borders.get(bid).copied().unwrap_or_default(),
        align: align.unwrap_or_default(),
        number_format: numfmts.get(&nfid).cloned().or_else(|| builtin(nfid)),
        unlocked: false,
        formula_hidden: false,
        style: None,
    }
}

/// The number formats that a file names by a number only. 27 to 36 and 50 to 58 depend on the
/// language of Excel; a file does not say which one wrote it, so they are read as the Japanese ones
/// (ECMA-376 18.8.30)
fn builtin(id: u32) -> Option<String> {
    // 本家(vendor/sdkjs Workbook.js の aStandartNumFormats)と同じ表。
    // 5-8・23-36・41-44 は本家も未定義(ロケール依存・予約)。
    // 14/20/22 の日付時刻だけ日本の見た目(yyyy/mm/dd)に寄せてある。
    // 描けないコードでも**持ち越しが本体** — 読みで落とすと保存で書式が消える
    Some(match id {
        1 => "0", 2 => "0.00", 3 => "#,##0", 4 => "#,##0.00",
        9 => "0%", 10 => "0.00%",
        11 => "0.00E+00", 12 => "# ?/?", 13 => "# ??/??",
        14 => "yyyy/mm/dd", 15 => "d-mmm-yy", 16 => "d-mmm", 17 => "mmm-yy",
        18 => "h:mm AM/PM", 19 => "h:mm:ss AM/PM",
        20 => "h:mm", 21 => "h:mm:ss", 22 => "yyyy/mm/dd h:mm",
        37 => "#,##0_);(#,##0)", 38 => "#,##0_);[Red](#,##0)",
        39 => "#,##0.00_);(#,##0.00)", 40 => "#,##0.00_);[Red](#,##0.00)",
        45 => "mm:ss", 46 => "[h]:mm:ss", 47 => "mm:ss.0", 48 => "##0.0E+0",
        49 => "@",
        27..=36 | 50..=58 => return crate::xls::style::builtin_format(id as u16, true),
        _ => return None,
    }.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r##"<styleSheet>
      <numFmts count="1"><numFmt numFmtId="176" formatCode="#,##0&quot;円&quot;"/></numFmts>
      <fonts count="2">
        <font><sz val="11"/><name val="ＭＳ Ｐゴシック"/></font>
        <font><b/><color rgb="FFFF0000"/><name val="ＭＳ Ｐゴシック"/></font>
      </fonts>
      <fills count="2">
        <fill><patternFill patternType="none"/></fill>
        <fill><patternFill patternType="solid"><fgColor rgb="FFFFFF00"/></patternFill></fill>
      </fills>
      <borders count="2">
        <border><left/><right/><top/><bottom/></border>
        <border><left style="thin"/><right style="thin"/><top style="thin"/><bottom style="thin"/></border>
      </borders>
      <cellXfs count="4">
        <xf fontId="0" fillId="0" borderId="0" numFmtId="0"/>
        <xf fontId="1" fillId="0" borderId="1" numFmtId="0"/>
        <xf fontId="0" fillId="1" borderId="1" numFmtId="176"/>
        <xf fontId="0" fillId="0" borderId="0" numFmtId="0"><alignment horizontal="center"/></xf>
      </cellXfs>
    </styleSheet>"##;

    #[test]
    fn builtin_format_ids_match_the_vendor_table() {
        // 本家 sdkjs の aStandartNumFormats と同じ範囲。ここに穴があると
        // 実物 xlsx の書式が「一般」に落ち、保存し直しで消える(点検 2026-08-07)
        assert_eq!(builtin(49).as_deref(), Some("@"), "文字列(49)が引けない");
        assert_eq!(builtin(11).as_deref(), Some("0.00E+00"));
        assert_eq!(builtin(12).as_deref(), Some("# ?/?"), "分数が引けない");
        assert_eq!(builtin(38).as_deref(), Some("#,##0_);[Red](#,##0)"));
        assert_eq!(builtin(46).as_deref(), Some("[h]:mm:ss"), "経過時間が引けない");
        // 本家も未定義の予約領域は None のまま(勝手に発明しない)
        assert_eq!(builtin(0), None);
        assert_eq!(builtin(26), None);
        assert_eq!(builtin(44), None);
        // The Japanese ones of 18.8.30
        assert_eq!(builtin(30).as_deref(), Some("m/d/yy"));
        assert_eq!(builtin(55).as_deref(), Some("yyyy\"年\"m\"月\""));
        assert_eq!(builtin(57).as_deref(), Some("[$-411]ge.m.d"));
        assert_eq!(builtin(59), None);
    }

    /// A border coloured from the theme (`<color theme="5"/>`) takes the
    /// theme's colour, as a letter does; it was drawn black (2026-10-16)
    #[test]
    fn a_border_takes_its_theme_colour() {
        let xml = r##"<styleSheet>
          <fonts count="1"><font><sz val="11"/></font></fonts>
          <fills count="1"><fill><patternFill patternType="none"/></fill></fills>
          <borders count="1"><border><left/><right/><top/>
            <bottom style="thin"><color theme="5"/></bottom></border></borders>
          <cellXfs count="1"><xf fontId="0" fillId="0" borderId="0" numFmtId="0"/></cellXfs>
        </styleSheet>"##;
        let theme: Vec<String> = book::theme::OFFICE.iter().map(|s| s.to_string()).collect();
        let x = parse(xml, &theme);
        let want = u32::from_str_radix(&book::theme::resolve(&theme, 5, 0.0), 16).unwrap();
        assert_eq!(x[0].borders.bottom.color, Some(want), "{:?}", x[0].borders.bottom);
    }

    /// Only the first font is the workbook's standard font. A first font
    /// that says nothing (`<font></font>`, as officework wrote it before) has
    /// no size, and must not take the size of the second: the quotation and
    /// the invoice in `sample/` have an 18pt title as their second font, and
    /// their columns came out 1.6 times as wide as Excel's (2026-11-04,
    /// Excel 16.0.20527: width 34 is 272 pixels there, 442 here)
    #[test]
    fn an_empty_first_font_is_the_standard_font_with_no_size() {
        let empty = r#"<styleSheet><fonts count="2"><font></font><font><sz val="18"/><b/></font></fonts></styleSheet>"#;
        assert_eq!(default_font(empty), None);
        let empty_tag = r#"<styleSheet><fonts count="2"><font/><font><sz val="18"/></font></fonts></styleSheet>"#;
        assert_eq!(default_font(empty_tag), None);
        let named = r#"<styleSheet><fonts count="2"><font><sz val="11"/><name val="Calibri"/></font><font><sz val="18"/></font></fonts></styleSheet>"#;
        assert_eq!(default_font(named), Some(("Calibri".to_string(), 11.0)));
    }

    #[test]
    fn default_font_is_kept_as_a_style() {
        // 書体名を font に入れるようにしたので、標本の0番は「素」ではなくなった。
        // 名前が付いているなら、それは書式の一部
        let x = parse(SAMPLE, &[]);
        assert_eq!(x[0].font.as_deref(), Some("ＭＳ Ｐゴシック"));
        assert!(!x[0].bold && x[0].borders == Borders::NONE, "{:?}", x[0]);
    }

    #[test]
    fn reads_borders() {
        // 日本の帳票の本体。落とすと書類として通らない
        let x = parse(SAMPLE, &[]);
        assert_eq!(x[1].borders, Borders::ALL, "四方の罫線が読めない: {:?}", x[1].borders);
        assert_eq!(x[0].borders, Borders::NONE, "無い罫線を引いた");
    }

    #[test]
    fn reads_bold_and_font_color() {
        let x = parse(SAMPLE, &[]);
        assert!(x[1].bold);
        assert_eq!(x[1].color.as_deref(), Some("FF0000"), "先頭の不透明度を落とせていない");
    }

    #[test]
    fn reads_fill() {
        let x = parse(SAMPLE, &[]);
        assert_eq!(x[2].fill.as_deref(), Some("FFFF00"));
        assert_eq!(x[0].fill, None, "patternType=none を色にした");
    }

    #[test]
    fn reads_number_format() {
        let x = parse(SAMPLE, &[]);
        assert_eq!(x[2].number_format.as_deref(), Some("#,##0\"円\""));
    }

    #[test]
    fn default_number_format_looked_up_by_id() {
        let x = parse(r##"<styleSheet><cellXfs><xf numFmtId="3"/></cellXfs></styleSheet>"##, &[]);
        assert_eq!(x[0].number_format.as_deref(), Some("#,##0"));
    }

    #[test]
    fn reads_alignment() {
        let x = parse(SAMPLE, &[]);
        assert_eq!(x[3].align, HAlign::Center);
    }

    #[test]
    fn broken_input_does_not_panic() {
        for s in ["", "<styleSheet/>", "<x", "ぐちゃぐちゃ"] {
            let _ = parse(s, &[]);
        }
    }
}

/// 使われている書式を集めて `styles.xml` にする。
///
/// xlsx はセルに書式を直接書けないので、**使った組み合わせを表にして索引を配る**。
/// 索引は `write` 側で `<c s="…">` に入れる。
pub fn build(
    used: &[CellFormat],
    named: &[(String, CellFormat)],
    default_font: Option<&(String, f32)>,
) -> (String, BTreeMap<CellFormat, usize>) {
    // 素の書式は必ず 0 番。xlsx はそれを前提にしている道具が多い
    let mut order: Vec<CellFormat> = vec![CellFormat::default()];
    for f in used {
        if !order.contains(f) {
            order.push(f.clone());
        }
    }
    // **標準の書体は名前と大きさを書きます**(2026-09-08、Excel と並べて見つけた)。
    // 空の `<font/>` にすると、Excel は自分の既定(この Mac では游ゴシック 12pt、
    // Windows では Calibri 11pt)を当てるので、列の幅(標準の書体の数字の幅が
    // 単位)と行の既定の高さが機械ごとに変わり、こちらの紙と合わない。
    // ブックが言っていなければ、こちらが組むときの大きさ(`book::DEFAULT_CELL_PT`)
    let mut fonts: Vec<Fnt> = vec![Fnt {
        size_c: Some((default_font.map(|(_, pt)| *pt).unwrap_or(book::DEFAULT_CELL_PT) * 100.0).round() as u32),
        // 名前はブックが言っているときだけ(読んだ xlsx)。こちらの機械の書体の
        // 名前を書くと、読み戻しで素のセルに名前が付き、往復で書式が変わる
        name: default_font.map(|(n, _)| n.clone()).filter(|n| !n.is_empty()),
        ..Fnt::default()
    }];
    // 0=none 1=gray125 は xlsx の予約席
    let mut fills: Vec<FillDef> = vec![FillDef::default(), FillDef::default()];
    let mut borders: Vec<Borders> = vec![Borders::NONE];
    let mut numfmts: Vec<String> = Vec::new();
    let mut xfs: Vec<String> = Vec::new();

    for f in &order {
        // 大きさを言っていないセルの書体にも、標準の大きさを入れる。
        // 空のままだと Excel は自分の既定(游ゴシック 12pt)で描き、行の高さを
        // それに合わせて広げるので、こちらの紙と合わない
        let font = Fnt {
            bold: f.bold, italic: f.italic, underline: f.underline,
            strike: f.strike, subscript: f.subscript, superscript: f.superscript,
            size_c: f.size_c.or(fonts[0].size_c),
            color_theme: f.color_theme,
            color: f.color.clone(), name: f.font.clone(),
        };
        let fi = idx(&mut fonts, font);
        let fd = FillDef::from_fmt(f);
        let fl = if fd.is_none() { 0 } else { idx(&mut fills, fd) };
        let bi = idx(&mut borders, f.borders);
        // 164 未満は xlsx の予約。built-in ones keep their own number (ECMA-376 18.8.30)
        let ni = match &f.number_format {
            Some(c) => numfmt_id(c, &mut numfmts, 164),
            None => 0,
        };
        // The cell style of the cell: the numbers after the default style (0) are the styles
        // that this book defines
        let style = f
            .style
            .as_ref()
            .and_then(|n| named.iter().position(|(m, _)| m == n))
            .map(|i| (1 + i, Some(&named[i].1)));
        xfs.push(xf_xml_in(fi, fl, bi, ni, f, style));
    }
    // **表を書き出す前に**名前付き様式の分も足しておく — 書き出した後に
    // 足すと、索引だけ増えて中身が並ばない(踏んだ)
    let (named_xfs, named_cs) = named_style_parts(
        named, 0, 0, 0, 1, &mut fonts, &mut fills, &mut borders, &mut numfmts, 164,
    );

    let mut s = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
    );
    if !numfmts.is_empty() {
        s.push_str(&format!("<numFmts count=\"{}\">", numfmts.len()));
        for (i, c) in numfmts.iter().enumerate() {
            s.push_str(&format!(
                "<numFmt numFmtId=\"{}\" formatCode=\"{}\"/>",
                164 + i,
                esc(&xlsx_code(c))
            ));
        }
        s.push_str("</numFmts>");
    }
    s.push_str(&format!("<fonts count=\"{}\">", fonts.len()));
    for f in &fonts {
        s.push_str(&font_xml(f));
    }
    s.push_str("</fonts>");
    s.push_str(&format!("<fills count=\"{}\">", fills.len()));
    for (i, f) in fills.iter().enumerate() {
        s.push_str(&fill_xml(f, i == 1));
    }
    s.push_str("</fills>");
    s.push_str(&format!("<borders count=\"{}\">", borders.len()));
    for b in &borders {
        s.push_str(&border_xml(b));
    }
    s.push_str("</borders>");
    s.push_str(&format!(
        "<cellStyleXfs count=\"{}\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/>{named_xfs}</cellStyleXfs>",
        1 + named.len()
    ));
    s.push_str(&format!("<cellXfs count=\"{}\">", xfs.len()));
    for x in &xfs {
        s.push_str(x);
    }
    s.push_str("</cellXfs>");
    s.push_str(&format!(
        "<cellStyles count=\"{}\"><cellStyle name=\"標準\" xfId=\"0\" builtinId=\"0\"/>{named_cs}</cellStyles>",
        1 + named.len()
    ));
    s.push_str("</styleSheet>");

    let map = order.into_iter().enumerate().map(|(i, f)| (f, i)).collect();
    (s, map)
}

/// 1書体ぶんの xml。
/// 大きさは指定があるときだけ書く — 無いのに 11 と書くと、
/// 読み戻しで「11pt の指定がある」ことになってしまう
fn font_xml(f: &Fnt) -> String {
    let mut s = String::from("<font>");
    // 子の並びはスキーマの順(b, i, strike, u, vertAlign, sz, color, name)。
    // 前は sz を頭に書いていた(2026-09-08 に Excel と並べたときに直した)
    if f.bold { s.push_str("<b/>") }
    if f.italic { s.push_str("<i/>") }
    if f.strike { s.push_str("<strike/>") }
    if f.underline { s.push_str("<u/>") }
    if f.subscript { s.push_str("<vertAlign val=\"subscript\"/>") }
    if f.superscript { s.push_str("<vertAlign val=\"superscript\"/>") }
    if let Some(c) = f.size_c {
        s.push_str(&format!("<sz val=\"{}\"/>", c as f32 / 100.0));
    }
    // テーマ由来の色は由来のまま返す(配色を変えたら色も追う)
    if let Some((i, t)) = f.color_theme {
        if t == 0 {
            s.push_str(&format!("<color theme=\"{i}\"/>"));
        } else {
            s.push_str(&format!("<color theme=\"{i}\" tint=\"{}\"/>", t as f32 / 1000.0));
        }
    } else if let Some(c) = &f.color {
        s.push_str(&format!("<color rgb=\"FF{c}\"/>"))
    }
    if let Some(n) = &f.name { s.push_str(&format!("<name val=\"{}\"/>", esc(n))) }
    s.push_str("</font>");
    s
}

/// The attributes of a colour element: `rgb` with its alpha as Excel writes it (`FF` + RRGGBB),
/// or `theme` and `tint` for a colour that was chosen from the theme (ECMA-376 18.8.3, 18.8.19)
fn colour_attrs(rgb: &str, theme: Option<(u8, i32)>) -> String {
    match theme {
        Some((i, 0)) => format!(" theme=\"{i}\""),
        Some((i, t)) => format!(" theme=\"{i}\" tint=\"{}\"", t as f32 / 1000.0),
        None => format!(" rgb=\"FF{rgb}\""),
    }
}

fn fill_xml(f: &FillDef, gray125: bool) -> String {
    // グラデーションが先(柄とは排他。xlsx も塗りの要素は一つ)
    if let Some(g) = &f.grad {
        let ty = match &g.path {
            Some(t) => format!(" type=\"{}\"", esc(t)),
            None => String::new(),
        };
        // 角度は path のときは書かない(Excel も書かない)
        let deg = if g.path.is_some() {
            String::new()
        } else {
            format!(" degree=\"{}\"", g.degree_c as f64 / 100.0)
        };
        // The focus of a `path` gradient, when it is not the top left corner (the default)
        let focus = match (&g.path, g.center) {
            (Some(_), Some((cx, cy))) if (cx, cy) != (0, 0) => {
                let (fx, fy) = (cx as f64 / 1000.0, cy as f64 / 1000.0);
                format!(" left=\"{fx}\" right=\"{fx}\" top=\"{fy}\" bottom=\"{fy}\"")
            }
            _ => String::new(),
        };
        let stops: String = g
            .stops
            .iter()
            .map(|(p, c)| {
                format!(
                    "<stop position=\"{}\"><color rgb=\"FF{c}\"/></stop>",
                    *p as f64 / 1000.0
                )
            })
            .collect();
        return format!("<fill><gradientFill{ty}{deg}{focus}>{stops}</gradientFill></fill>");
    }
    if let Some(p) = &f.pattern {
        // 柄。前景色と地の色は**書かれていた分だけ**書く
        let fg = match &f.color {
            Some(c) => format!("<fgColor{}/>", colour_attrs(c, f.theme)),
            None => String::new(),
        };
        let bg = match &f.bg {
            Some(c) => format!("<bgColor rgb=\"FF{c}\"/>"),
            None => String::new(),
        };
        return format!(
            "<fill><patternFill patternType=\"{}\">{fg}{bg}</patternFill></fill>",
            esc(p)
        );
    }
    match &f.color {
        Some(c) => format!(
            "<fill><patternFill patternType=\"solid\"><fgColor{}/>\
             <bgColor indexed=\"64\"/></patternFill></fill>",
            colour_attrs(c, f.theme)
        ),
        None if gray125 => "<fill><patternFill patternType=\"gray125\"/></fill>".into(),
        None => "<fill><patternFill patternType=\"none\"/></fill>".into(),
    }
}

fn border_xml(b: &Borders) -> String {
    // **斜めの向きは `<border>` の属性です**(2026-08-31)
    let muki = match (b.diag_down, b.diag_up) {
        (true, true) => " diagonalDown=\"1\" diagonalUp=\"1\"",
        (true, false) => " diagonalDown=\"1\"",
        (false, true) => " diagonalUp=\"1\"",
        (false, false) => "",
    };
    let mut s = format!("<border{muki}>");
    for (e, tag, k) in [(b.left, "left", 2), (b.right, "right", 3), (b.top, "top", 0), (b.bottom, "bottom", 1)] {
        if e.on {
            let color = match (e.color, b.themes[k]) {
                (Some(v), th) => format!("<color{}/>", colour_attrs(&format!("{v:06X}"), th)),
                (None, _) => "<color indexed=\"64\"/>".into(),
            };
            s.push_str(&format!("<{tag} style=\"{}\">{color}</{tag}>", e.style.xlsx()));
        } else {
            s.push_str(&format!("<{tag}/>"));
        }
    }
    // **斜めの罫線**(2026-08-31)。向きは上の `<border>` の属性です
    if b.diag.on {
        let color = match b.diag.color {
            Some(v) => format!("<color{}/>", colour_attrs(&format!("{v:06X}"), b.themes[4])),
            None => "<color indexed=\"64\"/>".into(),
        };
        s.push_str(&format!(
            "<diagonal style=\"{}\">{color}</diagonal></border>",
            b.diag.style.xlsx()
        ));
    } else {
        s.push_str("<diagonal/></border>");
    }
    s
}

/// 1つの xf。applyX を付けないと読み手が無視することがある
fn xf_xml(fi: usize, fl: usize, bi: usize, ni: usize, f: &CellFormat) -> String {
    xf_xml_in(fi, fl, bi, ni, f, None)
}

/// The cell style a cell xf points to: its `xfId` and, when known, the format of the style
type StyleRef<'a> = (usize, Option<&'a CellFormat>);

/// Which parts of the format of a cell differ from its style (ECMA-376 18.8.45: `applyNumberFormat`,
/// `applyFont`, `applyFill`, `applyBorder`, `applyAlignment`, `applyProtection`)
fn apply_flags(f: &CellFormat, st: &CellFormat) -> [bool; 6] {
    [
        f.number_format != st.number_format,
        (f.bold, f.italic, f.underline, f.strike, f.subscript, f.superscript, f.size_c, &f.font, &f.color, f.color_theme)
            != (st.bold, st.italic, st.underline, st.strike, st.subscript, st.superscript, st.size_c, &st.font, &st.color, st.color_theme),
        (&f.fill, &f.fill_pattern, &f.fill_bg, &f.fill_grad, f.fill_theme)
            != (&st.fill, &st.fill_pattern, &st.fill_bg, &st.fill_grad, st.fill_theme),
        f.borders != st.borders,
        (f.align, f.valign, f.wrap, f.shrink, f.indent, f.rotation, f.rtl_text)
            != (st.align, st.valign, st.wrap, st.shrink, st.indent, st.rotation, st.rtl_text),
        (f.unlocked, f.formula_hidden) != (st.unlocked, st.formula_hidden),
    ]
}

/// A cell xf, pointing to its cell style when it has one: `xfId` is the style, and an `apply...`
/// attribute is there only for what the cell sets itself on top of the style
fn xf_xml_in(fi: usize, fl: usize, bi: usize, ni: usize, f: &CellFormat, style: Option<StyleRef>) -> String {
    let (xfid, flags) = match style {
        Some((id, Some(st))) => (id, apply_flags(f, st)),
        Some((id, None)) => (id, [true; 6]),
        None => (0, [true; 6]),
    };
    let on = |i: usize, name: &str| if flags[i] { format!(" {name}=\"1\"") } else { String::new() };
    let mut s = format!(
        // **行継続(\ + 改行)は行頭の空白ごと食う。** ここで属性の区切りの
        // 空白が消えて `xfId="0"applyNumberFormat="1"` を書いていた —
        // Excel も quick-xml も通すが、厳しい parser(roxmltree)は撥ねる
        // (2026-08-09、genoffice のサイドカーとの突き合わせで見つかった)
        "<xf numFmtId=\"{ni}\" fontId=\"{fi}\" fillId=\"{fl}\" borderId=\"{bi}\" xfId=\"{xfid}\"{}{}{}{}",
        on(0, "applyNumberFormat"),
        on(1, "applyFont"),
        on(2, "applyFill"),
        on(3, "applyBorder"),
    );
    let mut attrs = String::new();
    if let Some(a) = f.align.as_xlsx() {
        attrs.push_str(&format!(" horizontal=\"{a}\""));
    }
    if let Some(v) = f.valign.as_xlsx() {
        attrs.push_str(&format!(" vertical=\"{v}\""));
    }
    if f.wrap {
        attrs.push_str(" wrapText=\"1\"");
    }
    if f.shrink {
        attrs.push_str(" shrinkToFit=\"1\"");
    }
    if f.indent > 0 {
        attrs.push_str(&format!(" indent=\"{}\"", f.indent));
    }
    if let Some(r) = f.rotation {
        attrs.push_str(&format!(" textRotation=\"{r}\""));
    }
    if f.rtl_text {
        attrs.push_str(" readingOrder=\"2\"");
    }
    // ロックを外したセルだけ locked="0" を書く(既定はロック)。
    // 式を隠すは既定が「隠さない」なので、立っているときだけ書く
    let prot = match (f.unlocked, f.formula_hidden) {
        (false, false) => String::new(),
        (true, false) => "<protection locked=\"0\"/>".into(),
        (false, true) => "<protection hidden=\"1\"/>".into(),
        (true, true) => "<protection locked=\"0\" hidden=\"1\"/>".into(),
    };
    if attrs.is_empty() && prot.is_empty() {
        s.push_str("/>");
    } else {
        if !attrs.is_empty() && flags[4] {
            s.push_str(" applyAlignment=\"1\"");
        }
        if !prot.is_empty() && flags[5] {
            s.push_str(" applyProtection=\"1\"");
        }
        s.push('>');
        if !attrs.is_empty() {
            s.push_str(&format!("<alignment{attrs}/>"));
        }
        s.push_str(&prot);
        s.push_str("</xf>");
    }
    s
}

/// 節の中身の範囲(開きタグの直後〜閉じタグの位置)。
fn section(s: &str, name: &str) -> Option<(usize, usize)> {
    let open = s.find(&format!("<{name}"))?;
    let body = open + s[open..].find('>')? + 1;
    let end = s[body..].find(&format!("</{name}>")).map(|i| body + i)?;
    Some((body, end))
}

/// 節の count 属性を増やす(無ければ何もしない — count は無くてもよい)
fn bump_count(s: &mut String, name: &str, add: usize) {
    let Some(open) = s.find(&format!("<{name}")) else { return };
    let Some(tag_len) = s[open..].find('>') else { return };
    let Some(rel) = s[open..open + tag_len].find("count=\"") else { return };
    let cpos = open + rel + 7;
    let Some(e) = s[cpos..].find('"') else { return };
    if let Ok(n) = s[cpos..cpos + e].parse::<usize>() {
        s.replace_range(cpos..cpos + e, &(n + add).to_string());
    }
}

/// The `xfId` of each cell style the file has, by name (`cellStyles`, ECMA-376 18.8.8); Normal
/// is left out, a cell without a style is Normal
fn style_ids(xml: &str) -> std::collections::HashMap<String, usize> {
    let mut out = std::collections::HashMap::new();
    let mut r = Reader::from_str(xml);
    let mut buf = Vec::new();
    loop {
        match r.read_event_into(&mut buf) {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) if local(e.name().as_ref()) == b"cellStyle" => {
                if let (Some(n), Some(i)) = (attr(&e, "name"), attr(&e, "xfId").and_then(|v| v.parse().ok())) {
                    if attr(&e, "builtinId").as_deref() != Some("0") {
                        out.entry(n).or_insert(i);
                    }
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    out
}

/// 名前付きセル様式を cellStyleXfs / cellStyles の断片にする。
/// 返りは (cellStyleXfs へ足す xf, cellStyles へ足す cellStyle)。
///
/// **索引は末尾に足す** — 既にある番号は動かさない(触っていないセルの
/// 書式が原本の索引のまま書き戻る、という据え置きの土台を壊さないため)。
#[allow(clippy::type_complexity)]
// **引数を束ねません。** どれも別々の物で、まとめた構造体を作ると
// 「何を渡したか」が呼ぶ側から見えなくなります
#[allow(clippy::too_many_arguments)]
fn named_style_parts(
    named: &[(String, CellFormat)],
    font_base: usize,
    fill_base: usize,
    border_base: usize,
    xfid_base: usize,
    fonts: &mut Vec<Fnt>,
    fills: &mut Vec<FillDef>,
    borders: &mut Vec<Borders>,
    numfmts: &mut Vec<String>,
    numfmt_base: usize,
) -> (String, String) {
    let mut xfs = String::new();
    let mut styles = String::new();
    for (i, (name, f)) in named.iter().enumerate() {
        let font = Fnt {
            bold: f.bold, italic: f.italic, underline: f.underline,
            strike: f.strike, subscript: f.subscript, superscript: f.superscript, size_c: f.size_c,
            color_theme: f.color_theme,
            color: f.color.clone(), name: f.font.clone(),
        };
        let fi = font_base + idx(fonts, font);
        let fd = FillDef::from_fmt(f);
        let fl = if fd.is_none() { 0 } else { fill_base + idx(fills, fd) };
        let bi = if f.borders == Borders::NONE {
            0
        } else {
            border_base + idx(borders, f.borders)
        };
        let ni = match &f.number_format {
            Some(c) => numfmt_id(c, numfmts, numfmt_base),
            None => 0,
        };
        xfs.push_str(&xf_xml(fi, fl, bi, ni, f));
        // A built-in style keeps its `builtinId` (ECMA-376 18.8.7)
        let built = book::cellstyle::by_name(name).map(|b| format!(" builtinId=\"{}\"", b.id)).unwrap_or_default();
        styles.push_str(&format!(
            "<cellStyle name=\"{}\" xfId=\"{}\"{built}/>",
            name.replace('&', "&amp;").replace('<', "&lt;").replace('"', "&quot;"),
            xfid_base + i
        ));
    }
    (xfs, styles)
}

/// **原本の styles.xml に、こちらで使う書式を追記する**(据え置き合成)。
/// 原本の xf・font・fill・border は1字も動かさない — 末尾に足すだけ。
/// 返す索引は追記後の全体での番号(原本の xf 数 + 何番目か)。
/// `named` は**このアプリで足した名前付き様式**(cellStyleXfs / cellStyles へ)。
/// 原本に必要な節が無い壊れた styles.xml なら None(呼び手が build に落とす)
pub fn append_to(
    orig: &str,
    used: &[CellFormat],
    named: &[(String, CellFormat)],
    file_named: &[(String, Option<u32>, CellFormat)],
) -> Option<(String, BTreeMap<CellFormat, usize>)> {
    let mut order: Vec<CellFormat> = Vec::new();
    for f in used {
        if !order.contains(f) {
            order.push(f.clone());
        }
    }
    // 原本の節ごとの数 = 追記の索引の始まり
    let count_in = |name: &str, child: &str| -> Option<usize> {
        section(orig, name).map(|(a, b)| orig[a..b].matches(child).count())
    };
    let font_base = count_in("fonts", "<font")?;
    let fill_base = count_in("fills", "<fill")?;
    let border_base = count_in("borders", "<border")?;
    let xf_base = count_in("cellXfs", "<xf")?;
    // 表示形式の番号は原本と衝突させない
    let mut numfmt_base = 164usize;
    if let Some((a, b)) = section(orig, "numFmts") {
        for cap in orig[a..b].split("numFmtId=\"").skip(1) {
            if let Some(e) = cap.find('"') {
                if let Ok(n) = cap[..e].parse::<usize>() {
                    numfmt_base = numfmt_base.max(n + 1);
                }
            }
        }
    }

    let mut fonts: Vec<Fnt> = Vec::new();
    let mut fills: Vec<FillDef> = Vec::new();
    let mut borders: Vec<Borders> = Vec::new();
    let mut numfmts: Vec<String> = Vec::new();
    let mut xfs: Vec<String> = Vec::new();
    // The numbers of the cell styles of the file (`xfId` of its `cellStyles`) by name
    let orig_ids = style_ids(orig);
    let xfid_base = count_in("cellStyleXfs", "<xf")?;
    for f in &order {
        let font = Fnt {
            bold: f.bold, italic: f.italic, underline: f.underline,
            strike: f.strike, subscript: f.subscript, superscript: f.superscript, size_c: f.size_c,
            color_theme: f.color_theme,
            color: f.color.clone(), name: f.font.clone(),
        };
        let fi = font_base + idx(&mut fonts, font);
        let fd = FillDef::from_fmt(f);
        let fl = if fd.is_none() {
            0 // 0 番は必ず「塗り無し」(xlsx の予約)
        } else {
            fill_base + idx(&mut fills, fd)
        };
        let bi = if f.borders == Borders::NONE {
            0 // 0 番は必ず「罫線無し」
        } else {
            border_base + idx(&mut borders, f.borders)
        };
        let ni = match &f.number_format {
            Some(c) => numfmt_id(c, &mut numfmts, numfmt_base),
            None => 0,
        };
        // The cell style of the cell: one the file has, else one this program added
        let style = f.style.as_ref().and_then(|n| {
            if let Some(id) = orig_ids.get(n) {
                Some((*id, file_named.iter().find(|(m, _, _)| m == n).map(|(_, _, st)| st)))
            } else {
                named.iter().position(|(m, _)| m == n).map(|i| (xfid_base + i, Some(&named[i].1)))
            }
        });
        xfs.push(xf_xml_in(fi, fl, bi, ni, f, style));
    }
    // 名前付き様式(このアプリで足した分)。**書式の表は上と同じ物を使う** —
    // 別に作ると同じ書体が二重に並ぶ
    let (named_xfs, named_styles) = named_style_parts(
        named, font_base, fill_base, border_base, xfid_base,
        &mut fonts, &mut fills, &mut borders, &mut numfmts, numfmt_base,
    );

    let mut s = orig.to_string();
    // 後ろの節から順に挿す(前を触ると位置がずれるため)
    let insert_end = |s: &mut String, name: &str, frag: &str| -> bool {
        match section(s, name) {
            Some((_, end)) => {
                s.insert_str(end, frag);
                true
            }
            None => false,
        }
    };
    if !named_styles.is_empty() {
        // **後ろの節から**差す(前を触ると位置がずれる)。
        // cellStyles は cellXfs より後ろ、cellStyleXfs は前
        if !insert_end(&mut s, "cellStyles", &named_styles) {
            return None;
        }
        bump_count(&mut s, "cellStyles", named.len());
    }
    if !insert_end(&mut s, "cellXfs", &xfs.concat()) {
        return None;
    }
    bump_count(&mut s, "cellXfs", xfs.len());
    if !named_xfs.is_empty() {
        if !insert_end(&mut s, "cellStyleXfs", &named_xfs) {
            return None;
        }
        bump_count(&mut s, "cellStyleXfs", named.len());
    }
    if !borders.is_empty() {
        let frag: String = borders.iter().map(border_xml).collect();
        if !insert_end(&mut s, "borders", &frag) {
            return None;
        }
        bump_count(&mut s, "borders", borders.len());
    }
    if !fills.is_empty() {
        let frag: String = fills.iter().map(|f| fill_xml(f, false)).collect();
        if !insert_end(&mut s, "fills", &frag) {
            return None;
        }
        bump_count(&mut s, "fills", fills.len());
    }
    if !fonts.is_empty() {
        let frag: String = fonts.iter().map(font_xml).collect();
        if !insert_end(&mut s, "fonts", &frag) {
            return None;
        }
        bump_count(&mut s, "fonts", fonts.len());
    }
    if !numfmts.is_empty() {
        let frag: String = numfmts
            .iter()
            .enumerate()
            .map(|(i, c)| {
                format!(
                    "<numFmt numFmtId=\"{}\" formatCode=\"{}\"/>",
                    numfmt_base + i,
                    esc(&xlsx_code(c))
                )
            })
            .collect();
        // `<numFmts count="0"/>`: open it, so that the numFmt elements go inside it
        if let Some(open) = s.find("<numFmts") {
            if let Some(gt) = s[open..].find('>').map(|i| open + i) {
                if s[..gt].ends_with('/') {
                    s.replace_range(gt - 1..=gt, "></numFmts>");
                }
            }
        }
        if !insert_end(&mut s, "numFmts", &frag) {
            // numFmts の節が無ければ fonts の前に節ごと挿す(並び順の決まり)
            let open = s.find("<fonts")?;
            s.insert_str(
                open,
                &format!("<numFmts count=\"{}\">{}</numFmts>", numfmts.len(), frag),
            );
        } else {
            bump_count(&mut s, "numFmts", numfmts.len());
        }
    }

    let map = order
        .into_iter()
        .enumerate()
        .map(|(i, f)| (f, xf_base + i))
        .collect();
    Some((s, map))
}

/// The `numFmtId` of a format code: the number of the built-in format that has this code
/// (ECMA-376 18.8.30: 0 to 49), else a new number from `base` on, in the order of `numfmts`
///
/// The dates 14 and 22 and the numbers 37 to 40 are not among them: Excel shows these by the
/// language it runs in (a Japanese one shows 14 as `yyyy/m/d` and 38 as `#,##0;[Red]-#,##0`), so
/// the code that was chosen would change. They are written with their code.
fn numfmt_id(code: &str, numfmts: &mut Vec<String>, base: usize) -> usize {
    const IDS: [u32; 21] =
        [1, 2, 3, 4, 9, 10, 11, 12, 13, 15, 16, 17, 18, 19, 20, 21, 45, 46, 47, 48, 49];
    if code == "General" {
        return 0;
    }
    if let Some(id) = IDS.iter().find(|id| builtin(**id).as_deref() == Some(code)) {
        return *id as usize;
    }
    base + idx(numfmts, code.to_string())
}

fn idx<T: PartialEq>(v: &mut Vec<T>, x: T) -> usize {
    match v.iter().position(|y| *y == x) {
        Some(i) => i,
        None => {
            v.push(x);
            v.len() - 1
        }
    }
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

#[cfg(test)]
mod append_tests {
    use super::*;

    #[test]
    fn a_format_that_excel_shows_by_its_language_is_written_with_its_code() {
        let mut v = Vec::new();
        assert_eq!(numfmt_id("0.00%", &mut v, 164), 10);
        assert_eq!(numfmt_id("yyyy/mm/dd", &mut v, 164), 164);
        assert_eq!(numfmt_id("#,##0_);[Red](#,##0)", &mut v, 164), 165);
        assert_eq!(v, ["yyyy/mm/dd", "#,##0_);[Red](#,##0)"]);
    }

    #[test]
    fn reads_named_styles_from_the_template() {
        // マークダウンの見出しの大きさはここから引く(2026-08-09)。
        // 書式の実体は cellStyleXfs の方にあり、cellStyles が名前で指す
        let xml = r##"<styleSheet>
          <fonts count="3">
            <font><sz val="11"/></font>
            <font><sz val="22"/><b/></font>
            <font><sz val="16"/><b/></font>
          </fonts>
          <fills count="1"><fill><patternFill patternType="none"/></fill></fills>
          <borders count="1"><border/></borders>
          <cellStyleXfs count="3">
            <xf numFmtId="0" fontId="0" fillId="0" borderId="0"/>
            <xf numFmtId="0" fontId="1" fillId="0" borderId="0"/>
            <xf numFmtId="0" fontId="2" fillId="0" borderId="0"/>
          </cellStyleXfs>
          <cellXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/></cellXfs>
          <cellStyles count="3">
            <cellStyle name="標準" xfId="0" builtinId="0"/>
            <cellStyle name="見出し 1" xfId="1" builtinId="16"/>
            <cellStyle name="見出し 2" xfId="2" builtinId="17"/>
          </cellStyles>
        </styleSheet>"##;
        let named = parse_named(xml, &[]);
        assert_eq!(named.len(), 3, "名前付きスタイルが読めていない: {named:?}");
        let h1 = named.iter().find(|(_, b, _)| *b == Some(16)).expect("見出し 1 が無い");
        assert_eq!(h1.0, "見出し 1");
        assert_eq!(h1.2.size_c, Some(2200), "cellStyleXfs の font を引けていない");
        assert!(h1.2.bold);
        // cellXfs(セルの書式)の方は今までどおり別に読める
        assert_eq!(parse(xml, &[]).len(), 1, "cellXfs の読みを壊した");
        // cellmark 側の引き当て: 型紙が既定に勝つ
        let h = typeset::cellmark::heading_of(&named, 1).expect("引けない");
        assert!((h.scale - 2.0).abs() < 0.01, "22pt / 11pt = 2.0 のはず: {}", h.scale);
        // 型紙が持っていない段は既定に落ちる
        let h3 = typeset::cellmark::heading_of(&named, 3).expect("既定に落ちない");
        assert!((h3.scale - typeset::cellmark::DEFAULT_HEADINGS[2].scale).abs() < 0.01);
    }

    const ORIG: &str = r#"<?xml version="1.0"?><styleSheet xmlns="x"><fonts count="1"><font><sz val="11"/></font></fonts><fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills><borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs><cellXfs count="2"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0" applyAlignment="1"><alignment vertical="center"/></xf></cellXfs></styleSheet>"#;

    #[test]
    fn can_append_to_the_original_style_table() {
        let f = CellFormat {
            bold: true,
            number_format: Some("0.000".into()),
            ..Default::default()
        };
        let (s, map) = append_to(ORIG, std::slice::from_ref(&f), &[], &[]).unwrap();
        // 索引は原本の 2 つの続き
        assert_eq!(map[&f], 2);
        // 原本の xf は1字も変わらず残る
        assert!(s.contains(r#"<xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/>"#));
        assert!(s.contains(r#"<alignment vertical="center"/>"#));
        // 節の count が増える
        assert!(s.contains(r#"<cellXfs count="3">"#), "{s}");
        assert!(s.contains(r#"<fonts count="2">"#), "{s}");
        // numFmts の節が無い原本には fonts の前に挿さる(並び順の決まり)
        assert!(s.find("<numFmts").unwrap() < s.find("<fonts").unwrap());
        assert!(s.contains(r#"formatCode="0.000""#));
    }

    /// An empty `<numFmts count="0"/>` (openpyxl writes one) is opened, not followed by a second
    /// numFmts element, which CT_Stylesheet does not allow
    #[test]
    fn an_empty_numfmts_element_is_filled_not_doubled() {
        let orig = ORIG.replace("<fonts ", r#"<numFmts count="0"/><fonts "#);
        let f = CellFormat { number_format: Some("0.0%".into()), ..Default::default() };
        let (s, _) = append_to(&orig, std::slice::from_ref(&f), &[], &[]).unwrap();
        assert_eq!(s.matches("<numFmts").count(), 1, "{s}");
        assert!(s.contains(r#"<numFmts count="1"><numFmt numFmtId="164" formatCode="0.0%"/></numFmts>"#), "{s}");
        // A second pass over the result adds to the same element
        let g = CellFormat { number_format: Some("0.000".into()), ..Default::default() };
        let (t, _) = append_to(&s, std::slice::from_ref(&g), &[], &[]).unwrap();
        assert_eq!(t.matches("<numFmts").count(), 1, "{t}");
        assert!(t.contains(r#"<numFmts count="2">"#), "{t}");
    }

    #[test]
    fn no_append_leaves_the_original() {
        let (s, map) = append_to(ORIG, &[], &[], &[]).unwrap();
        assert_eq!(s, ORIG, "何も足していないのに変わった");
        assert!(map.is_empty());
    }
}

#[cfg(test)]
mod build_tests {
    use super::*;

    fn ruled() -> CellFormat {
        CellFormat { borders: Borders::ALL, bold: true, ..Default::default() }
    }

    #[test]
    fn the_locale_of_an_ods_number_style_is_written_as_a_locale_code() {
        let f = CellFormat { number_format: Some("[LOC=407]#,##0.00".into()), ..Default::default() };
        let (xml, _) = build(&[f], &[], None);
        assert!(xml.contains(r#"formatCode="[$-407]#,##0.00""#), "{xml}");
        assert!(!xml.contains("LOC="), "{xml}");
    }

    #[test]
    fn the_plain_style_is_number_zero() {
        let (_, map) = build(&[ruled()], &[], None);
        assert_eq!(map[&CellFormat::default()], 0, "素の書式が0番でない");
    }

    #[test]
    fn what_was_written_reads_back() {
        // 罫線を落とすと帳票として通らない。往復で守る
        let f = ruled();
        let (xml, map) = build(std::slice::from_ref(&f), &[], None);
        let back = parse(&xml, &[]);
        let i = map[&f];
        assert_eq!(back[i].borders, Borders::ALL, "罫線が消えた: {:?}", back[i]);
        assert!(back[i].bold, "太字が消えた");
    }

    #[test]
    fn fill_color_and_number_format_round_trip() {
        let f = CellFormat {
            fill: Some("FFFF00".into()),
            color: Some("FF0000".into()),
            number_format: Some("#,##0".into()),
            align: HAlign::Center,
            ..Default::default()
        };
        let (xml, map) = build(std::slice::from_ref(&f), &[], None);
        let back = &parse(&xml, &[])[map[&f]];
        assert_eq!(back.fill.as_deref(), Some("FFFF00"));
        assert_eq!(back.color.as_deref(), Some("FF0000"));
        assert_eq!(back.number_format.as_deref(), Some("#,##0"));
        assert_eq!(back.align, HAlign::Center);
    }

    #[test]
    fn identical_styles_are_merged() {
        let f = ruled();
        let (_, map) = build(&[f.clone(), f.clone(), f.clone()], &[], None);
        assert_eq!(map.len(), 2, "素の書式 + 1 のはず: {map:?}");
    }

    #[test]
    fn partial_borders_round_trip() {
        // 表の下線だけ、という帳票は多い
        let f = CellFormat {
            borders: Borders { bottom: Edge::THIN, ..Borders::NONE },
            ..Default::default()
        };
        let (xml, map) = build(std::slice::from_ref(&f), &[], None);
        let back = &parse(&xml, &[])[map[&f]];
        assert!(back.borders.bottom.on, "下線が消えた");
        assert!(!back.borders.top.on, "無い罫線が増えた");
    }
}

#[cfg(test)]
mod font_name_tests {
    use super::*;

    #[test]
    fn font_name_round_trips() {
        // ＭＳ 明朝の帳票を保存して書体が消えると、開き直したとき別の字になる
        let f = CellFormat { font: Some("ＭＳ 明朝".into()), bold: true, ..Default::default() };
        let (xml, map) = build(std::slice::from_ref(&f), &[], None);
        let back = &parse(&xml, &[])[map[&f]];
        assert_eq!(back.font.as_deref(), Some("ＭＳ 明朝"), "書体名が消えた");
        assert!(back.bold);
    }
}

#[cfg(test)]
mod more_fmt_tests {
    use super::*;

    #[test]
    fn size_strikethrough_vertical_align_and_wrap_round_trip() {
        let f = CellFormat {
            size_c: Some(1400), // 14pt
            strike: true,
            valign: VAlign::Middle,
            wrap: true,
            ..Default::default()
        };
        let (xml, map) = build(std::slice::from_ref(&f), &[], None);
        let back = &parse(&xml, &[])[map[&f]];
        assert_eq!(back.size_c, Some(1400), "大きさが消えた");
        assert!(back.strike, "取り消し線が消えた");
        assert_eq!(back.valign, VAlign::Middle, "縦揃えが消えた");
        assert!(back.wrap, "折り返しが消えた");
    }

    #[test]
    fn default_vertical_align_is_not_written() {
        // xlsx の既定は下揃え。書かないことが既定を表す
        let f = CellFormat { bold: true, ..Default::default() };
        let (xml, _) = build(&[f], &[], None);
        assert!(!xml.contains("vertical="), "既定なのに縦揃えを書いた");
    }


    #[test]
    fn hidden_formula_flag_round_trips() {
        // ロックとは別の印。**組み合わせも往復する**
        for (lock, hide) in [(false, true), (true, true), (true, false), (false, false)] {
            let f = CellFormat { unlocked: lock, formula_hidden: hide, ..Default::default() };
            let (xml, map) = build(std::slice::from_ref(&f), &[], None);
            let back = &parse(&xml, &[])[map[&f]];
            assert_eq!(back.unlocked, lock, "ロックが往復しない({lock},{hide})");
            assert_eq!(back.formula_hidden, hide, "式を隠すが往復しない({lock},{hide})");
        }
    }

    #[test]
    fn no_attribute_written_when_not_hidden() {
        // **書かないことが既定を表す。** hidden="0" を書くと、Excel では
        // 「わざわざ隠さないことにした」になる
        let f = CellFormat { bold: true, ..Default::default() };
        let (xml, _) = build(std::slice::from_ref(&f), &[], None);
        assert!(!xml.contains("hidden="), "既定なのに hidden を書いた: {xml}");
        assert!(!xml.contains("<protection"), "要らない protection を書いた: {xml}");
    }


    #[test]
    fn protection_flags_fold_per_cell() {
        // 前のセルの「ロックを外した」「式を隠す」が次へ漏れないこと。
        //
        // **この試験は畳みの片方しか証明しない。** 畳みは xf の始まりと
        // 終わりの2箇所にあり、終わりだけでも普通の xlsx は通る
        // (始まりの畳みを外してもこの試験は通ることを確かめた)。
        // 始まりの方は、終わりに辿り着けない壊れた原文への備え
        let a = CellFormat { unlocked: true, formula_hidden: true, ..Default::default() };
        let b = CellFormat { bold: true, ..Default::default() };
        let (xml, map) = build(&[a.clone(), b.clone()], &[], None);
        let t = parse(&xml, &[]);
        assert!(t[map[&a]].unlocked && t[map[&a]].formula_hidden, "印が往復しない");
        assert!(!t[map[&b]].unlocked, "ロックの印が次のセルへ漏れた");
        assert!(!t[map[&b]].formula_hidden, "式を隠す印が次のセルへ漏れた");
    }

    #[test]
    fn fill_pattern_and_background_round_trip() {
        let f = CellFormat {
            fill: Some("FF0000".into()),       // 前景
            fill_pattern: Some("lightGrid".into()),
            fill_bg: Some("00FF00".into()),    // 地
            ..Default::default()
        };
        let (xml, map) = build(std::slice::from_ref(&f), &[], None);
        assert!(xml.contains(r#"patternType="lightGrid""#), "柄を書いていない: {xml}");
        let back = &parse(&xml, &[])[map[&f]];
        assert_eq!(back.fill_pattern.as_deref(), Some("lightGrid"), "柄が消えた");
        assert_eq!(back.fill.as_deref(), Some("FF0000"), "前景色が消えた");
        assert_eq!(back.fill_bg.as_deref(), Some("00FF00"), "地の色が消えた");
    }

    #[test]
    fn gradient_round_trips() {
        let f = CellFormat {
            fill_grad: Some(book::Gradient { center: None, alphas: Vec::new(),
                degree_c: 4500, // 45度
                stops: vec![(0, "FF0000".into()), (1000, "0000FF".into())],
                path: None,
            }),
            ..Default::default()
        };
        let (xml, map) = build(std::slice::from_ref(&f), &[], None);
        assert!(xml.contains(r#"degree="45""#), "角度が書けていない: {xml}");
        let back = &parse(&xml, &[])[map[&f]];
        assert_eq!(back.fill_grad, f.fill_grad, "グラデーションが往復しない");
    }

    #[test]
    fn solid_and_no_fill_unchanged() {
        // 柄の欄を足しても、いちばん多い2つの姿を変えない
        let solid = CellFormat { fill: Some("FFF2CC".into()), ..Default::default() };
        let (xml, map) = build(std::slice::from_ref(&solid), &[], None);
        assert!(xml.contains(r#"patternType="solid""#), "べた塗りが solid でない");
        let back = &parse(&xml, &[])[map[&solid]];
        assert_eq!(back.fill.as_deref(), Some("FFF2CC"));
        assert_eq!(back.fill_pattern, None, "べた塗りに柄の名前が付いた");

        let none = CellFormat { bold: true, ..Default::default() };
        let (xml, map) = build(std::slice::from_ref(&none), &[], None);
        let back = &parse(&xml, &[])[map[&none]];
        assert_eq!(back.fill, None, "塗り無しに色が付いた");
        assert_eq!(back.fill_grad, None);
    }

    #[test]
    fn editing_a_patterned_cell_keeps_the_pattern() {
        // **これが直したかった穴。** 前は柄が色1つに潰れていたので、
        // 太字にしただけで網目がべた塗りの前景色になっていた
        // (開いて保存するだけなら styles.xml の据え置きで無事だったので、
        // 触るまで表に出なかった — 2026-08-13 に実測で見つけた)
        let orig = CellFormat {
            fill: Some("FF0000".into()),
            fill_pattern: Some("darkTrellis".into()),
            fill_bg: Some("00FF00".into()),
            ..Default::default()
        };
        let touched = CellFormat { bold: true, ..orig.clone() };
        let (xml, map) = build(std::slice::from_ref(&touched), &[], None);
        let back = &parse(&xml, &[])[map[&touched]];
        assert!(back.bold, "触った印が付いていない");
        assert_eq!(back.fill_pattern.as_deref(), Some("darkTrellis"), "柄がべた塗りに化けた");
        assert_eq!(back.fill_bg.as_deref(), Some("00FF00"), "地の色が消えた");
    }

    #[test]
    fn the_focus_of_a_path_gradient_is_kept() {
        let mk = |center: Option<(u32, u32)>| CellFormat {
            fill_grad: Some(book::Gradient { center, alphas: Vec::new(),
                degree_c: 0,
                stops: vec![(0, "FFFFFF".into()), (1000, "000000".into())],
                path: Some("path".into()),
            }),
            ..Default::default()
        };
        for center in [Some((500, 500)), Some((1000, 250))] {
            let f = mk(center);
            let (xml, map) = build(std::slice::from_ref(&f), &[], None);
            assert!(xml.contains(" left=\""), "the focus is not written: {xml}");
            let back = &parse(&xml, &[])[map[&f]];
            assert_eq!(back.fill_grad.as_ref().and_then(|g| g.center), center);
        }
        // The default focus, the top left corner, is not written and reads back as it was
        let f = mk(Some((0, 0)));
        let (xml, map) = build(std::slice::from_ref(&f), &[], None);
        assert!(!xml.contains(" left=\""), "{xml}");
        assert_eq!(parse(&xml, &[])[map[&f]].fill_grad.as_ref().and_then(|g| g.center), Some((0, 0)));
    }

    #[test]
    fn unknown_gradient_type_is_kept() {
        // path 型は線形と別物。落として線形に均すと円形が横縞になる
        let f = CellFormat {
            fill_grad: Some(book::Gradient { center: None, alphas: Vec::new(),
                degree_c: 0,
                stops: vec![(0, "FFFFFF".into()), (1000, "000000".into())],
                path: Some("path".into()),
            }),
            ..Default::default()
        };
        let (xml, map) = build(std::slice::from_ref(&f), &[], None);
        assert!(xml.contains(r#"type="path""#), "放射の型を書いていない: {xml}");
        assert!(!xml.contains("degree="), "path に角度を書いた: {xml}");
        let back = &parse(&xml, &[])[map[&f]];
        assert_eq!(back.fill_grad.as_ref().and_then(|g| g.path.as_deref()), Some("path"));
    }
}

#[cfg(test)]
mod xml_wellformed_tests {
    use super::*;
    use book::CellFormat;

    /// 書いた styles.xml が**厳しい parser でも読めるか**。
    ///
    /// 2026-08-09、genoffice のサイドカー(roxmltree)がうちの xlsx を
    /// 9枚とも撥ねて見つかった: 行継続(`\` + 改行)が行頭の空白ごと食い、
    /// `xfId="0"applyNumberFormat="1"` と属性が繋がっていた。
    /// Excel も quick-xml も通すので、**開いて確かめるだけでは出ない**。
    #[test]
    fn attributes_are_space_separated() {
        let mut f = CellFormat::default();
        f.bold = true;
        f.fill = Some("FFF2CC".into());
        let (xml, _) = build(&[f], &[], None);
        // 引用符の開閉を数え、**閉じた直後**だけ見る。閉じたあとに来てよいのは
        // 空白・`/`・`>`・`?` だけ(属性が続くなら必ず空白が要る)
        let b: Vec<char> = xml.chars().collect();
        let mut in_q = false;
        let mut bad: Vec<String> = Vec::new();
        for i in 0..b.len() {
            if b[i] != '"' {
                continue;
            }
            if in_q {
                in_q = false;
                match b.get(i + 1) {
                    // `?` は <?xml … ?> の締め
                    Some(c) if c.is_whitespace() || *c == '/' || *c == '>' || *c == '?' => {}
                    Some(_) => {
                        let to = (i + 20).min(b.len());
                        bad.push(b[i.saturating_sub(12)..to].iter().collect());
                    }
                    None => {}
                }
            } else {
                in_q = true;
            }
        }
        assert!(bad.is_empty(), "属性の区切りが抜けている: {bad:?}");
    }
}

/// A format code as an xlsx writes it: the locale of a number style of an ods (`[LOC=40C]`, see
/// [`book::NUMBER_LOCALE_TAG`]) becomes the locale code `[$-40C]`, which is how LibreOffice
/// writes the language of a number format. Excel shows the separators of the system for it
fn xlsx_code(code: &str) -> String {
    let tag = format!("[{}", book::NUMBER_LOCALE_TAG);
    if !code.contains(&tag) {
        return code.to_string();
    }
    code.replace(&tag, "[$-")
}

#[cfg(test)]
mod cell_style_tests {
    use super::*;

    const ORIG: &str = r#"<?xml version="1.0"?><styleSheet xmlns="x">
      <fonts count="2"><font><sz val="11"/></font><font><b/><sz val="15"/><color theme="3"/></font></fonts>
      <fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills>
      <borders count="2"><border><left/><right/><top/><bottom/><diagonal/></border>
        <border><left/><right/><top/><bottom style="thick"><color theme="4"/></bottom><diagonal/></border></borders>
      <cellStyleXfs count="2"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/>
        <xf numFmtId="0" fontId="1" fillId="0" borderId="1" applyFill="0"/></cellStyleXfs>
      <cellXfs count="3"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/>
        <xf numFmtId="0" fontId="1" fillId="0" borderId="1" xfId="1" applyFont="1" applyBorder="1"/>
        <xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="1"/></cellXfs>
      <cellStyles count="2"><cellStyle name="Normal" xfId="0" builtinId="0"/>
        <cellStyle name="Heading 1" xfId="1" builtinId="16"/></cellStyles></styleSheet>"#;

    /// ECMA-376 18.8.45 `xfId`: a cell format knows the style it was given; Normal is no style
    #[test]
    fn a_cell_keeps_the_style_it_was_read_with() {
        let f = parse(ORIG, &[]);
        assert_eq!(f[0].style, None);
        assert_eq!(f[1].style.as_deref(), Some("Heading 1"));
        assert_eq!(f[2].style.as_deref(), Some("Heading 1"));
        // The same look with and without the style are two formats
        assert_ne!(f[0], f[2]);
    }

    /// A cell given a style of the file points to it again; a format set on top of it is there
    /// as `apply...` only for what differs, and a style the file lacks is added with its
    /// `builtinId`
    #[test]
    fn a_cell_style_is_pointed_to_in_the_saved_file() {
        let file = parse_named(ORIG, &[]);
        assert_eq!(file[1].0, "Heading 1");
        let h1 = file[1].2.clone();
        // direct format on top of the style
        let mut italic = parse(ORIG, &[])[1].clone();
        italic.italic = true;
        let new = book::cellstyle::by_name("Accent2").unwrap();
        let (xml, map) = append_to(ORIG, &[italic.clone(), new.fmt.clone()], &[("Accent2".into(), new.fmt.clone())], &file).unwrap();
        let again = parse(&xml, &[]);
        assert_eq!(again[map[&italic]].style.as_deref(), Some("Heading 1"));
        assert!(again[map[&italic]].italic);
        assert_eq!(again[map[&new.fmt]].style.as_deref(), Some("Accent2"));
        assert!(xml.contains(r#"<cellStyle name="Accent2" xfId="2" builtinId="33"/>"#), "{xml}");
        // The xf of the italic Heading 1 points to the style and applies the font only
        let cell_xfs = &xml[xml.find("<cellXfs").unwrap()..xml.find("</cellXfs>").unwrap()];
        let xf_italic = cell_xfs.split("<xf ").filter(|x| x.contains("xfId=\"1\"")).last().unwrap();
        assert!(xf_italic.contains("applyFont=\"1\"") && !xf_italic.contains("applyBorder"), "{xf_italic}");
        let _ = h1;
    }

    /// ECMA-376 18.8.3: a colour chosen from the theme is written as `theme` and `tint`, in a
    /// font, a fill and a border; one of RGB with the alpha `FF` as Excel writes it
    #[test]
    fn theme_colours_are_saved_as_theme_and_tint() {
        let th: Vec<String> = book::theme::OFFICE.iter().map(|s| s.to_string()).collect();
        let mut f = book::CellFormat::default();
        f.fill = Some(book::theme::resolve(&th, 4, 0.8));
        f.fill_theme = Some((4, 800));
        f.color = Some(book::theme::resolve(&th, 5, 0.0));
        f.color_theme = Some((5, 0));
        f.borders.bottom = book::Edge::line(book::BStyle::Thin, u32::from_str_radix(&book::theme::resolve(&th, 6, -0.25), 16).ok());
        f.borders.themes[1] = Some((6, -250));
        let mut g = f.clone();
        g.fill_theme = None; // the same colour, chosen as RGB
        g.color_theme = None;
        g.borders.themes = [None; 5];
        let (xml, map) = build(&[f.clone(), g.clone()], &[], None);
        assert!(xml.contains(r#"<fgColor theme="4" tint="0.8"/>"#), "{xml}");
        assert!(xml.contains(r#"<color theme="5"/>"#), "{xml}");
        assert!(xml.contains(r#"<bottom style="thin"><color theme="6" tint="-0.25"/>"#), "{xml}");
        assert!(xml.contains(r#"<fgColor rgb="FF"#), "{xml}");
        let back = parse(&xml, &th);
        assert_eq!(back[map[&f]], f);
        assert_eq!(back[map[&g]], g);
        assert_eq!(back[map[&f]].fill, back[map[&g]].fill);
    }

    /// ECMA-376 18.8.30: a number format that is a built-in one keeps its number
    #[test]
    fn a_built_in_number_format_keeps_its_number() {
        let mut a = book::CellFormat::default();
        a.number_format = Some("0.00%".into());
        let mut b = a.clone();
        b.number_format = Some("#,##0".into());
        let mut c = a.clone();
        c.number_format = Some("0.000".into());
        let (xml, map) = build(&[a.clone(), b.clone(), c.clone()], &[], None);
        assert!(xml.contains(r#"numFmtId="10""#) && xml.contains(r#"numFmtId="3""#), "{xml}");
        assert!(xml.contains(r#"<numFmts count="1"><numFmt numFmtId="164" formatCode="0.000"/>"#), "{xml}");
        let back = parse(&xml, &[]);
        assert_eq!(back[map[&a]].number_format.as_deref(), Some("0.00%"));
        assert_eq!(back[map[&b]].number_format.as_deref(), Some("#,##0"));
        assert_eq!(back[map[&c]].number_format.as_deref(), Some("0.000"));
    }
}

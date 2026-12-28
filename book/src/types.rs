//! **型そのもの。** セル・シート・ブックと、それに直に付く実装。

use std::collections::BTreeMap;

use super::refs::*;

/// **大きさを言っていないセルの字の大きさ(pt)。** 日本語の Excel の標準
/// (11pt)にそろえる。前は紙が 9.5pt、画面が 11pt と別々だった(2026-09-08、
/// Excel の PDF と並べて見つけた)。xlsx の標準の書体にもこの値を書く
pub const DEFAULT_CELL_PT: f32 = 11.0;
/// **高さを言っていない行の高さ(pt)。** 日本語の Excel の標準(18.75pt)。
/// xlsx の `sheetFormatPr defaultRowHeight` にこの値を書き、紙もこれで組む
pub const DEFAULT_ROW_PT: f32 = 18.75;

/// A1 形式のセル位置。0起点の (行, 列) で持つ。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Pos {
    pub row: u32,
    pub col: u32,
}

impl Pos {
    pub fn new(row: u32, col: u32) -> Pos {
        Pos { row, col }
    }

    /// "B3" → Pos{row:2, col:1}。列は A..Z, AA.. の26進(1起点)。
    pub fn parse(s: &str) -> Option<Pos> {
        // 絶対参照の $ は位置に影響しないので先に全部落とす($C$5 も C5 と同じ)
        let s: String = s.trim().chars().filter(|c| *c != '$').collect();
        let split = s.find(|c: char| c.is_ascii_digit())?;
        let (col_s, row_s) = s.split_at(split);
        // The last column is XFD: a longer word (`date1`, `year2024`) is a name
        if col_s.is_empty() || col_s.len() > 3 || !col_s.chars().all(|c| c.is_ascii_alphabetic()) {
            return None;
        }
        let mut col = 0u32;
        for c in col_s.chars() {
            col = col * 26 + (c.to_ascii_uppercase() as u32 - 'A' as u32 + 1);
        }
        let row: u32 = row_s.parse().ok()?;
        if row == 0 || col > 16_384 {
            return None;
        }
        Some(Pos { row: row - 1, col: col - 1 })
    }

    pub fn a1(&self) -> String {
        let mut n = self.col + 1;
        let mut s = String::new();
        while n > 0 {
            let r = ((n - 1) % 26) as u8;
            s.insert(0, (b'A' + r) as char);
            n = (n - 1) / 26;
        }
        format!("{s}{}", self.row + 1)
    }
}

/// セルの値(計算の結果)。
#[derive(Debug, Clone, PartialEq)]
#[derive(Default)]
pub enum Value {
    #[default]
    Empty,
    Number(f64),
    Text(String),
    Bool(bool),
    /// #DIV/0! のようなエラー。文字列で持つ(表計算の作法)
    Error(String),
    /// **A moment with the time zone it is shown in** (2026-09-24,
    /// docs/design/time-zone.ja.adoc). Only formulas make it (`ZONED`,
    /// `TO_ZONE`), so it is kept by keeping the formula, in xlsx and adoc.
    ///
    /// `unix` is the moment in UTC seconds. `serial` is the same moment as a
    /// serial date-time counted in UTC in the workbook's date system: it is
    /// what arithmetic sees, so that subtracting two moments gives the real
    /// time between them. `zone` is an IANA name; the value is shown, and
    /// `HOUR()` and the like answer, in that zone's clock time.
    Zoned { unix: f64, serial: f64, zone: String },
}

impl Value {
    /// A number that stands for the value: another value gives another number
    pub(crate) fn print(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        std::mem::discriminant(self).hash(&mut h);
        match self {
            Value::Empty => {}
            Value::Number(n) => n.to_bits().hash(&mut h),
            Value::Text(t) | Value::Error(t) => t.hash(&mut h),
            Value::Bool(b) => b.hash(&mut h),
            other => format!("{other:?}").hash(&mut h),
        }
        h.finish()
    }

    pub fn as_number(&self) -> f64 {
        match self {
            Value::Number(n) => *n,
            Value::Bool(b) => *b as i32 as f64,
            // 表計算の慣習: 文字列は数値として0。ただし数字だけの文字列は読む
            Value::Text(s) => s.trim().parse().unwrap_or(0.0),
            Value::Zoned { serial, .. } => *serial,
            _ => 0.0,
        }
    }
    /// The serial date-time of the clock time this value shows: for a moment
    /// with a zone, the time in that zone; for anything else, the number.
    pub fn local_serial(&self) -> f64 {
        match self {
            Value::Zoned { unix, serial, zone } => {
                serial + crate::tz::offset_secs(zone, unix.floor() as i64) as f64 / 86400.0
            }
            v => v.as_number(),
        }
    }
    pub fn display(&self) -> String {
        match self {
            Value::Empty => String::new(),
            // **書式の無いセルの数は、LibreOffice と同じ書き方で**
            // (2026-09-03 発注者)。有効数字15桁です。前はここで
            // 「小数部が 1e-10 未満なら整数」という当てずっぽうをしていて、
            // 本物の小さな数まで 0 と出していました
            Value::Number(n) => crate::fmt::general_text(*n),
            Value::Text(s) => s.clone(),
            Value::Bool(b) => if *b { "TRUE" } else { "FALSE" }.into(),
            Value::Error(e) => e.clone(),
            // The clock time in its zone and the zone's name, to the minute
            // (seconds when there are any)
            Value::Zoned { unix, zone, .. } => crate::tz::show(*unix, zone),
        }
    }
    pub fn is_empty(&self) -> bool {
        matches!(self, Value::Empty)
    }
    /// The value as text that reads back as the same value. [`Value::display`] has 15 digits at
    /// most; a number that needs more is written with all of them
    pub fn exact(&self) -> String {
        let shown = self.display();
        match self {
            Value::Number(n) if n.is_finite() && shown.parse::<f64>() != Ok(*n) => {
                if (1e-5..1e15).contains(&n.abs()) { format!("{n}") } else { format!("{n:E}") }
            }
            _ => shown,
        }
    }
}

/// ヘッダー/フッターの文字列(&L 左 &C 中 &R 右)を3つに割る。
/// 区分の印より前の文字は中(xlsx の慣わし)
pub fn hf_split(s: &str) -> (String, String, String) {
    let (mut l, mut c, mut r) = (String::new(), String::new(), String::new());
    let mut cur = 1u8;
    let mut it = s.chars().peekable();
    while let Some(ch) = it.next() {
        if ch == '&' {
            match it.peek() {
                Some('L') => { it.next(); cur = 0; continue }
                Some('C') => { it.next(); cur = 1; continue }
                Some('R') => { it.next(); cur = 2; continue }
                _ => {}
            }
        }
        match cur { 0 => l.push(ch), 1 => c.push(ch), _ => r.push(ch) }
    }
    (l, c, r)
}

/// 3つの区分をヘッダー/フッターの文字列に組む。全部空なら空文字
pub fn hf_join(l: &str, c: &str, r: &str) -> String {
    let mut out = String::new();
    if !l.is_empty() { out.push_str("&L"); out.push_str(l); }
    if !c.is_empty() { out.push_str("&C"); out.push_str(c); }
    if !r.is_empty() { out.push_str("&R"); out.push_str(r); }
    out
}

/// 罫線の線種(xlsx の style 属性と対)。並びは細→太のおおよそ。
/// 知らない線種は Thin に落とすが、**書きでは読んだ線種を返す**(往復で保つ)
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum BStyle {
    Hair,
    Dotted,
    DashDotDot,
    DashDot,
    Dashed,
    #[default]
    Thin,
    MediumDashDotDot,
    MediumDashDot,
    MediumDashed,
    Medium,
    Thick,
    Double,
    SlantDashDot,
}

impl BStyle {
    pub fn xlsx(self) -> &'static str {
        match self {
            BStyle::Hair => "hair",
            BStyle::Dotted => "dotted",
            BStyle::DashDotDot => "dashDotDot",
            BStyle::DashDot => "dashDot",
            BStyle::Dashed => "dashed",
            BStyle::Thin => "thin",
            BStyle::MediumDashDotDot => "mediumDashDotDot",
            BStyle::MediumDashDot => "mediumDashDot",
            BStyle::MediumDashed => "mediumDashed",
            BStyle::Medium => "medium",
            BStyle::Thick => "thick",
            BStyle::Double => "double",
            BStyle::SlantDashDot => "slantDashDot",
        }
    }
    pub fn from_xlsx(s: &str) -> BStyle {
        match s {
            "hair" => BStyle::Hair,
            "dotted" => BStyle::Dotted,
            "dashDotDot" => BStyle::DashDotDot,
            "dashDot" => BStyle::DashDot,
            "dashed" => BStyle::Dashed,
            "mediumDashDotDot" => BStyle::MediumDashDotDot,
            "mediumDashDot" => BStyle::MediumDashDot,
            "mediumDashed" => BStyle::MediumDashed,
            "medium" => BStyle::Medium,
            "thick" => BStyle::Thick,
            "double" => BStyle::Double,
            "slantDashDot" => BStyle::SlantDashDot,
            _ => BStyle::Thin, // 知らない線種は細実線で描く(消しはしない)
        }
    }
    /// 画面と PDF の線の太さ(px)。二重線は2本描きの合計ではなく1本ぶん
    pub fn px(self) -> f32 {
        match self {
            BStyle::Hair => 0.5,
            BStyle::Medium | BStyle::MediumDashed | BStyle::MediumDashDot
            | BStyle::MediumDashDotDot | BStyle::SlantDashDot => 2.0,
            BStyle::Thick => 3.0,
            _ => 1.0,
        }
    }
    /// **The printed width of the line, in points**, at the print scale
    /// `scale` (1.0 = 100%). Decided 2026-09-24 from Excel's PDFs, since
    /// ECMA-376 18.18.3 ST_BorderStyle names the styles but gives no widths:
    /// at 100% Excel draws thin 1pt, medium 2pt and thick 3pt, and scales
    /// them with the page (0.62 / 1.24 / 1.86pt at 62%). A hairline is one
    /// device dot, 0.12pt in Windows Excel's PDF, and is not scaled. Dotted
    /// and dashed lines are as wide as the solid ones (2026-12-28).
    pub fn print_pt(self, scale: f32) -> f32 {
        match self {
            BStyle::Hair => 0.12,
            other => other.px() * scale,
        }
    }

    /// **The printed dashes**: the lengths of the lines and gaps, in widths of the line; empty is a
    /// solid line. ECMA-376 gives none. Dotted and dashed are those of the PDFs of Excel 16 (dots of
    /// 0.36pt every 0.72pt at 36%, dashes of 1.8pt at a width of 0.6pt; 2026-12-28), the others
    /// those of Euro-Office (`BorderProp.prototype.getDashSegments`), which gives them in points for
    /// lines of 1 and 2pt
    pub fn print_dashes(self) -> &'static [f32] {
        match self {
            BStyle::Dotted => &[1.0, 1.0],
            BStyle::Dashed => &[3.0, 1.0],
            BStyle::MediumDashed => &[4.5, 1.5],
            BStyle::DashDot => &[9.0, 3.0, 3.0, 3.0],
            BStyle::MediumDashDot | BStyle::SlantDashDot => &[4.5, 1.5, 1.5, 1.5],
            BStyle::DashDotDot => &[9.0, 3.0, 3.0, 3.0, 3.0, 3.0],
            BStyle::MediumDashDotDot => &[4.5, 1.5, 1.5, 1.5, 1.5, 1.5],
            _ => &[],
        }
    }
    /// The same on the screen, in pixels, as Euro-Office draws them (`getDashSegments`)
    pub fn screen_dashes(self) -> &'static [f32] {
        match self {
            BStyle::Hair => &[1.0, 1.0],
            BStyle::Dotted => &[2.0, 2.0],
            BStyle::Dashed => &[3.0, 1.0],
            BStyle::MediumDashed => &[9.0, 3.0],
            BStyle::DashDot | BStyle::MediumDashDot | BStyle::SlantDashDot => &[3.0, 3.0, 9.0, 3.0],
            BStyle::DashDotDot | BStyle::MediumDashDotDot => &[3.0, 3.0, 3.0, 3.0, 9.0, 3.0],
            _ => &[],
        }
    }
}

/// 罫線1辺 — 有無・線種・色(RRGGBB。None=自動の黒)。
/// 2026-08-07 拡張: 前は有無(bool)だけだった
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Edge {
    pub on: bool,
    pub style: BStyle,
    pub color: Option<u32>,
}

impl Edge {
    pub const THIN: Edge = Edge { on: true, style: BStyle::Thin, color: None };
    pub const OFF: Edge = Edge { on: false, style: BStyle::Thin, color: None };
    pub fn line(style: BStyle, color: Option<u32>) -> Edge {
        Edge { on: true, style, color }
    }
}

/// 罫線の引き方。**日本の帳票は罫線で出来ている**ので、ここは飾りではない。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Borders {
    pub top: Edge,
    pub bottom: Edge,
    pub left: Edge,
    pub right: Edge,
    /// **斜めの罫線**(xlsx の `<diagonal>`)。2026-08-31 発注者。
    ///
    /// 日本の帳票は、表の左上のセルを斜めに割って「区分」と「項目」の2つの
    /// 見出しを入れます。国税庁の消費税の表がその形です。
    /// 引く向きは [`diag_down`](Self::diag_down) と
    /// [`diag_up`](Self::diag_up) で、両方立てれば×になります
    pub diag: Edge,
    /// 左上から右下へ(xlsx の `<border diagonalDown="1">`)
    pub diag_down: bool,
    /// 左下から右上へ(xlsx の `<border diagonalUp="1">`)
    pub diag_up: bool,
    /// The theme colour of a side that was chosen from the theme (number, tint x 1000), in
    /// the order top, bottom, left, right, diagonal (ECMA-376 18.8.3 `color@theme`, `@tint`).
    /// The colour of the side is the theme colour worked out; a change of the theme works it
    /// out again
    pub themes: [Option<(u8, i32)>; 5],
}

impl Borders {
    pub const ALL: Borders = Borders {
        top: Edge::THIN,
        bottom: Edge::THIN,
        left: Edge::THIN,
        right: Edge::THIN,
        diag: Edge::OFF,
        diag_down: false,
        diag_up: false,
        themes: [None; 5],
    };
    pub const NONE: Borders = Borders {
        top: Edge::OFF,
        bottom: Edge::OFF,
        left: Edge::OFF,
        right: Edge::OFF,
        diag: Edge::OFF,
        diag_down: false,
        diag_up: false,
        themes: [None; 5],
    };

    /// The five sides in the order of [`Borders::themes`]: top, bottom, left, right, diagonal
    pub fn sides(&self) -> [Edge; 5] {
        [self.top, self.bottom, self.left, self.right, self.diag]
    }

    pub fn any(self) -> bool {
        self.top.on || self.bottom.on || self.left.on || self.right.on || self.diag.on
    }
}

/// セルの横の揃え。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum HAlign {
    /// 指定なし — **数は右、文字は左**という表計算の既定に従う
    #[default]
    General,
    Left,
    Center,
    Right,
    /// 両端揃え(折り返した行を左右いっぱいに伸ばす)
    Justify,
    /// **選択範囲内で中央**(xlsx の `centerContinuous`)。結合はせずに、
    /// 右へ続く空セルをまたいで文字を中央に置く — 表の題を欄をまたいで
    /// 中央に据える書き方で、日銀の統計表がこれを使う。
    ///
    /// **持つ値は正しいが、描くのは今のところ普通の中央揃え。** どこまで
    /// 跨るか(右へ続く、空で同じ揃えのセルの並び)を描画側が数えねばならず、
    /// そこは未着手 — 自分のセルの中で中央に寄る。値は畳まないので、
    /// 開いて保存しても `centerContinuous` のまま返る
    CenterContinuous,
    /// 均等割付(xlsx の `distributed`)。文字をセルの幅いっぱいに
    /// 散らして並べる。**日本語の帳票では姓名や項目名の幅を揃えるのに使う**
    /// (japanese.ja.md の K4)。文書側の `engine::Align::Distribute` と同じ考え
    Distribute,
}

impl HAlign {
    pub fn as_xlsx(self) -> Option<&'static str> {
        match self {
            HAlign::General => None,
            HAlign::Left => Some("left"),
            HAlign::Center => Some("center"),
            HAlign::Right => Some("right"),
            HAlign::Justify => Some("justify"),
            HAlign::CenterContinuous => Some("centerContinuous"),
            HAlign::Distribute => Some("distributed"),
        }
    }
    pub fn from_xlsx(v: &str) -> HAlign {
        match v {
            "left" => HAlign::Left,
            "center" => HAlign::Center,
            "right" => HAlign::Right,
            "justify" => HAlign::Justify,
            "centerContinuous" => HAlign::CenterContinuous,
            "distributed" => HAlign::Distribute,
            _ => HAlign::General,
        }
    }
}

/// セルの縦の揃え。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum VAlign {
    Top,
    Middle,
    /// xlsx の既定は下揃え
    #[default]
    Bottom,
    /// 上下いっぱいに散らす(xlsx の `distributed`)。折り返した行を
    /// **セルの高さいっぱいに均等に配る** — 横の均等割付の縦版で、
    /// 日銀の統計表が使っている(実物の corpus に 5 箇所)。
    ///
    /// **持つ値は正しいが、描くのは今のところ上揃え。** 行の間隔を高さから
    /// 割り出す所が未着手 — `HAlign::CenterContinuous` と同じ扱いで、
    /// **`Bottom` へ畳み戻さない**(畳むと保存で消える)。
    ///
    /// `justify` も xlsx にはあるが、実物 31 枚に 1 度も出ない。
    /// **出てから足す** — 使われていない物を先に作らない
    Distribute,
}

impl VAlign {
    pub fn as_xlsx(self) -> Option<&'static str> {
        match self {
            VAlign::Top => Some("top"),
            VAlign::Middle => Some("center"),
            VAlign::Bottom => None,
            VAlign::Distribute => Some("distributed"),
        }
    }
    pub fn from_xlsx(v: &str) -> VAlign {
        match v {
            "top" => VAlign::Top,
            "center" => VAlign::Middle,
            "distributed" => VAlign::Distribute,
            // **`justify` はまだ Bottom に落ちる。** 実物に出ないので変種を
            // 作っていない(2026-08-10)。出たら足す
            _ => VAlign::Bottom,
        }
    }
}

/// グラデーションの塗り(xlsx の `gradientFill`)。
///
/// **数はすべて整数で持つ。** xlsx の degree と position は小数だが、
/// `CellFormat` は `Ord` を導出していて `f64` には付かない — 文字の
/// 大きさ(`size_c`)と同じ手で、角度は度×100、位置は千分率に落とす。
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Gradient {
    /// 角度(度×100)。0=左から右。`path` のときは意味を持たない
    pub degree_c: i32,
    /// 途中の色(位置 0..=1000 の千分率, 色 `RRGGBB`)。**位置の昇順**。
    /// 2つ未満のグラデーションは xlsx にもならないので持たない
    pub stops: Vec<(u32, String)>,
    /// 放射(`gradientFill@type="path"`)なら Some にその型名。
    /// 線形は None。**知らない型もそのまま抱える** — 落として線形に
    /// 均すと、円形の塗りが黙って横縞になる
    pub path: Option<String>,
    /// **How opaque each colour is** (`a:alpha` of a stop, ECMA-376 20.1.2.3.1,
    /// in thousandths of a percent: 100000 is opaque), in the order of
    /// `stops`. Only a shape of a document has them. Empty when no stop states
    /// one; otherwise as long as `stops`
    pub alphas: Vec<u32>,
    /// Where a gradient that follows the shape (`path`) starts, in thousandths of the shape's
    /// width and height from its top left corner: the centre of `a:fillToRect`
    /// (ECMA-376 20.1.8.30), or `draw:cx` and `draw:cy` of an odt. `None` is the middle
    pub center: Option<(u32, u32)>,
}

/// セルの書式。xlsx の `styles.xml`(xf / font / fill / border)に対応する。
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct CellFormat {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub borders: Borders,
    pub align: HAlign,
    /// 塗りつぶしの色 `RRGGBB`
    pub fill: Option<String>,
    /// 文字色 `RRGGBB`
    pub color: Option<String>,
    /// 文字色がテーマ由来なら(番号, 明るさの加減×1000)。
    /// **配色を変えると色が追従する**ため、由来を覚えておく
    pub color_theme: Option<(u8, i32)>,
    /// 塗りがテーマ由来なら(番号, 明るさの加減×1000)
    pub fill_theme: Option<(u8, i32)>,
    /// 塗りの**柄**(xlsx の `patternFill@patternType`)。`lightGrid` など。
    ///
    /// **べた塗りと塗り無しはここに入れない** — べた塗りは `fill` が色を
    /// 持つこと、塗り無しは `fill` が `None` であることで表す。柄のときの
    /// `fill` は**前景色**(fgColor)の意味になる
    pub fill_pattern: Option<String>,
    /// 柄の**地の色** `RRGGBB`(`patternFill` の bgColor)。
    /// 柄があるときだけ意味を持つ
    pub fill_bg: Option<String>,
    /// グラデーション。**柄とは排他** — xlsx も塗りの要素は一つで、
    /// `patternFill` と `gradientFill` は並べられない
    pub fill_grad: Option<Gradient>,
    /// 書体の名前(xlsx の `<font><name>`)。文書の設定
    pub font: Option<String>,
    /// 文字の大きさ(pt×100 で持つ。f32 だと Ord が付かない)
    pub size_c: Option<u32>,
    pub strike: bool,
    /// 下付き(xlsx の vertAlign subscript)。上付きと同時には入らない
    pub subscript: bool,
    /// Superscript (xlsx `vertAlign` superscript, ECMA-376 18.4.14); never on with `subscript`
    pub superscript: bool,
    /// 文字の回転(xlsx の alignment textRotation。度。90=縦向き)
    pub rotation: Option<i32>,
    /// 右横書き(xlsx の alignment readingOrder="2")。
    /// **日本語の右横書き** — 昔の看板や横額の書き方。1字ずつ右から並べる
    pub rtl_text: bool,
    pub valign: VAlign,
    /// 折り返して全体を表示
    pub wrap: bool,
    /// 縮小して全体を表示(xlsx の alignment shrinkToFit)
    pub shrink: bool,
    /// 字下げの段数(xlsx の alignment indent。1段 = 全角約1字)。
    /// **日本の帳票は項目の階層を字下げで見せる** — 持たないと、
    /// 書式を1つ触っただけで階層が潰れる(2026-08-13 に踏んで足した)
    pub indent: u8,
    /// 表示形式(`#,##0` `0.00%` など)。xlsx の numFmt
    pub number_format: Option<String>,
    /// **保護中でも書き換えられる**セル(xlsx の `<protection locked="0"/>`)。
    ///
    /// xlsx は「ロックされている」を既定にして `locked="1"` を省く。こちらも
    /// **裏返して「ロックを外した」で持つ** — そうすれば `Default` が
    /// 素直に derive でき、`is_plain()`(=書式なし)の判定も狂わない。
    /// 手書きの `Default` は取りこぼす(図形の line_w で踏んだ)。
    ///
    /// シートを保護していないときは意味を持たない。保護すると、ここが
    /// false のセルだけが堰き止められる — 帳票の「記入欄だけ開ける」作法
    pub unlocked: bool,
    /// **式を隠す**(xlsx の `<protection hidden="1"/>`)。
    ///
    /// シートを保護している間、このセルの**式が数式バーに出ない**
    /// (値は見える)。単価表の掛け率を伏せる、といった使い方。
    /// ロックと同じく**シートを保護して初めて効く** — 保護していない
    /// ブックでこれを立てても何も起きない
    pub formula_hidden: bool,
    /// The cell style the cell is given (the name the file has in `cellStyles`, ECMA-376
    /// 18.8.7; `None` is Normal). The other fields stay what the cell shows: a format set
    /// directly after the style is on top of it
    pub style: Option<String>,
}

impl CellFormat {
    pub fn is_plain(&self) -> bool {
        *self == CellFormat::default()
    }

    /// After a change of `before` into `self`: a colour that changed without its theme number
    /// changing with it was set directly, so it is no longer a theme colour (the font colour,
    /// the fill and each side of the borders; ECMA-376 18.8.3)
    pub fn drop_stale_themes(&mut self, before: &CellFormat) {
        if self.color != before.color && self.color_theme == before.color_theme {
            self.color_theme = None;
        }
        if self.fill != before.fill && self.fill_theme == before.fill_theme {
            self.fill_theme = None;
        }
        let (b, a) = (&before.borders, &mut self.borders);
        let sides = [(a.top, b.top), (a.bottom, b.bottom), (a.left, b.left), (a.right, b.right), (a.diag, b.diag)];
        for (k, (now, was)) in sides.into_iter().enumerate() {
            if now != was && a.themes[k] == b.themes[k] {
                a.themes[k] = None;
            }
        }
    }
}

/// 保護中でも許す操作。**`Default` は Excel が保護をかけたときの初期値**
/// (選択だけ許し、他は禁じる)。`derive` だと全部 false になり
/// 「選択すらできない」になってしまうので手で書く。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProtectAllow {
    /// ロックされたセルを選べる
    pub select_locked: bool,
    /// ロックを外したセルを選べる
    pub select_unlocked: bool,
    /// セルの書式を変えられる
    pub format_cells: bool,
    /// 列の幅・非表示を変えられる
    pub format_cols: bool,
    /// 行の高さ・非表示を変えられる
    pub format_rows: bool,
    pub insert_cols: bool,
    pub insert_rows: bool,
    /// ハイパーリンクを入れられる
    pub insert_links: bool,
    pub delete_cols: bool,
    pub delete_rows: bool,
    pub sort: bool,
    /// オートフィルターを操作できる
    pub autofilter: bool,
    /// ピボットテーブルを操作できる
    pub pivot: bool,
    /// 図形・画像を選んで動かせる(xlsx の `objects`)。
    /// **既定は禁止** — 保護は「うっかり動かす」を止めるためのもので、
    /// 図形はセルより簡単にずれる(2026-08-13、台帳「図形ロック」)
    pub objects: bool,
}

impl Default for ProtectAllow {
    fn default() -> Self {
        Self {
            select_locked: true,
            select_unlocked: true,
            format_cells: false,
            format_cols: false,
            format_rows: false,
            insert_cols: false,
            insert_rows: false,
            insert_links: false,
            delete_cols: false,
            delete_rows: false,
            sort: false,
            autofilter: false,
            pivot: false,
            objects: false,
        }
    }
}

impl ProtectAllow {
    /// 画面に出す並び(名前, 読む, 書く)。チェックの一覧と往復で使う
    pub fn items(&self) -> [(&'static str, bool); 14] {
        [
            ("moving_shapes_pictures", self.objects),
            ("select_locked_cells", self.select_locked),
            ("select_unlocked_cells", self.select_unlocked),
            ("format_cells", self.format_cells),
            ("format_columns", self.format_cols),
            ("format_rows", self.format_rows),
            ("insert_columns", self.insert_cols),
            ("insert_rows", self.insert_rows),
            ("insert_hyperlinks", self.insert_links),
            ("delete_columns", self.delete_cols),
            ("delete_rows", self.delete_rows),
            ("sort_2", self.sort),
            ("use_autofilter", self.autofilter),
            ("use_pivottable", self.pivot),
        ]
    }

    /// 名前で入切する(一覧を押したときの受け)
    pub fn toggle(&mut self, name: &str) {
        let f = match name {
            "select_locked_cells" => &mut self.select_locked,
            "select_unlocked_cells" => &mut self.select_unlocked,
            "format_cells" => &mut self.format_cells,
            "format_columns" => &mut self.format_cols,
            "format_rows" => &mut self.format_rows,
            "insert_columns" => &mut self.insert_cols,
            "insert_rows" => &mut self.insert_rows,
            "insert_hyperlinks" => &mut self.insert_links,
            "delete_columns" => &mut self.delete_cols,
            "delete_rows" => &mut self.delete_rows,
            "sort_2" => &mut self.sort,
            "use_autofilter" => &mut self.autofilter,
            "use_pivottable" => &mut self.pivot,
            _ => return,
        };
        *f = !*f;
    }
}

/// The value a file gives a formula where this engine computes another one from the same
/// inputs, or cannot compute it. The file's value stays while a calculation still gives
/// [`Self::ours`]: another answer means that an input changed
#[derive(Debug, Clone, PartialEq)]
pub struct FileValue {
    /// What the formula is apart from the cells it names, so that another formula put in the
    /// cell does not take the value
    pub shape: u64,
    /// The value in the file
    pub file: Value,
    /// What this engine computes from the values of the file
    pub ours: Ours,
}

/// The result of a formula as this engine computes it
#[derive(Debug, Clone, PartialEq)]
pub enum Ours {
    One(Value),
    /// An array formula: a fingerprint of its values
    Many(u64),
    /// It calls a function this engine does not have: the file's value always stays
    Unknown,
}

/// 1つのセル。入力(式か値)と、計算後の値と、見た目。
#[derive(Debug, Clone, Default)]
pub struct Cell {
    /// 式("=" で始まる)。無ければ None
    pub formula: Option<String>,
    /// 計算後の値(式が無ければ入力そのもの)
    pub value: Value,
    /// 見た目。**罫線はここ**
    pub fmt: CellFormat,
}

/// セルの中の1つの run — 字と、セルの書式からの上書き(None の項目は
/// セルの書式のまま)。読み専用の別表(`Sheet::rich_runs`)にだけ現れる
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RichRun {
    pub text: String,
    /// 書体の名前(rFont)
    pub font: Option<String>,
    /// 大きさ(pt)
    pub size_pt: Option<f32>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    /// RRGGBB
    pub color: Option<String>,
    /// Raised or lowered (xlsx `vertAlign`, ODF `style:text-position`)
    pub vert: Option<RunPosition>,
    /// Underlined or struck through (ODF `style:text-underline-style`,
    /// `style:text-line-through-style`); None follows the cell's format
    pub underline: Option<bool>,
    pub strike: Option<bool>,
}

/// An object kept as it was written (see [`Sheet::kept_objects`])
#[derive(Debug, Clone, Default, PartialEq)]
pub struct KeptObject {
    /// The cell it is anchored to; None when anchored to the page
    pub at: Option<Pos>,
    /// The object's element as written (`<draw:frame>…</draw:frame>`)
    pub xml: String,
    /// The files it names in the package: (path, bytes, media type). A
    /// chart is a folder of its own (`Object 1/content.xml`, …) and a
    /// picture standing in for it (`ObjectReplacements/Object 1`)
    pub files: Vec<(String, Vec<u8>, String)>,
    /// The automatic styles the object names (`<style:style …>…</style:style>`
    /// as written), so that its fill, line and text keep their look. Their
    /// names are made unique when the ods is written
    pub styles: String,
}

/// Where a run sits against the line's baseline
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunPosition {
    Baseline,
    Superscript,
    Subscript,
}

impl RunPosition {
    /// The run's size and how far it is moved up, as parts of the font
    /// size: LibreOffice's defaults (`DFLT_ESC_PROP` 58%, `DFLT_ESC_SUPER`
    /// 33%, `DFLT_ESC_SUB` -8% in include/editeng/escapementitem.hxx)
    pub fn size_and_rise(self) -> (f32, f32) {
        match self {
            RunPosition::Baseline => (1.0, 0.0),
            RunPosition::Superscript => (0.58, 0.33),
            RunPosition::Subscript => (0.58, -0.08),
        }
    }
}

impl Cell {
    /// 利用者が入力した文字列を、式か値として解釈する。
    /// **式が日付や時刻を返すなら、その表示形式を薦める。**
    ///
    /// `=DATE(2026,8,10)` の答えは通し番号 `46244` で、表示形式が無いと
    /// **画面にも 46244 と出る**。Excel は General のセルに日付を返す式を
    /// 入れると、セルの表示形式を日付に変える。同じ手当てが要る
    /// (2026-08-10 に ironcalc と突き合わせて判明)。
    ///
    /// **薦めるだけで、押し付けない。** 既に表示形式のあるセルは触らない —
    /// 呼ぶ側が「元の書式が無いときだけ使う」。pysheet の `__setitem__` が
    /// Python の `date` に対して既にその作法(`date_fmt`)。
    ///
    /// **外側の関数だけを見る。** `=TODAY()+1` は日付だが `=YEAR(TODAY())`
    /// は数(年)。中まで辿ると当たらなくなるので、**先頭の名前だけ**で決める。
    /// `=A1+1`(A1 が日付)のような書式の伝播はしない — それは別の話。
    pub fn date_format_of(formula: &str) -> Option<&'static str> {
        let f = formula.trim_start_matches('=').trim_start();
        let name: String = f
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '.')
            .collect::<String>()
            .to_ascii_uppercase();
        // 括弧が続かないなら関数ではない(`=DATE` のような名前だけの参照)
        if !f[name.len()..].trim_start().starts_with('(') {
            return None;
        }
        match name.as_str() {
            // 日付を返す
            "DATE" | "TODAY" | "DATEVALUE" | "EDATE" | "EOMONTH" | "WORKDAY" => {
                Some("yyyy/m/d")
            }
            // 日付と時刻の両方
            "NOW" => Some("yyyy/m/d h:mm"),
            // 時刻だけ
            "TIME" | "TIMEVALUE" => Some("h:mm"),
            // **YEAR / MONTH / DAY / WEEKDAY / DATEDIF / NETWORKDAYS は数を返す。**
            // 日付の関数だからと形式を付けると、年 2026 が 1905年7月18日 になる
            _ => None,
        }
    }

    /// 打ち込まれた字をセルにする。
    ///
    /// **`=` の後ろに空白があれば式にしません**(2026-08-19 発注者確定)。
    /// `= 大` はセルの見出し(`cellmark`)、`=SUM(A1)` は式です。
    /// 見分ける決めは [`crate::is_formula_cell`] の1つだけを見ます —
    /// 打ち込みと `.adoc` の読み書きで**同じ字が同じ意味**になります。
    ///
    /// *失う物。* Excel 風の `= 1+2`(`=` の後ろに空白を置いた式)は
    /// 式ではなく字になります。
    pub fn input(s: &str) -> Cell {
        let t = s.trim();
        if crate::is_formula_cell(t) {
            let f = t.strip_prefix('=').unwrap_or(t);
            return Cell { formula: Some(f.to_string()), value: Value::Empty, fmt: Default::default() };
        }
        if t.is_empty() {
            return Cell::default();
        }
        // **行頭に空白があれば字です**(2026-08-31)。「　　2020」は
        // 字下げした見出しであって数ではありません。数にすると空白ごと
        // 消えて、桁の揃った帳票が崩れます
        let leading_blank = s.starts_with(|c: char| c.is_whitespace());
        if !leading_blank {
            // `nan`, `inf` and a number too large for a cell are text
            if let Some(n) = t.parse::<f64>().ok().filter(|n| n.is_finite()) {
                return Cell { formula: None, value: Value::Number(n), fmt: Default::default() };
            }
        }
        match t.to_ascii_uppercase().as_str() {
            "TRUE" => Cell { formula: None, value: Value::Bool(true), fmt: Default::default() },
            "FALSE" => Cell { formula: None, value: Value::Bool(false), fmt: Default::default() },
            // **字は打たれたまま持ちます**(2026-08-31)。数か式かの見分けに
            // 削った字を使うのはそのままで、**値には元の字**を入れます。
            // 日本の帳票は全角スペースで字下げするので、削ると
            // 「　　　　百万円」が「百万円」になって桁が揃わなくなります
            // (国税庁の酒税の表で 557 セルのうち 56 セル)
            _ => Cell { formula: None, value: Value::Text(s.to_string()), fmt: Default::default() },
        }
    }

    /// 編集欄に出す文字列(式ならその式、値ならその表示)。
    pub fn editable(&self) -> String {
        match &self.formula {
            Some(f) => format!("={f}"),
            None => self.value.display(),
        }
    }
}

/// 固定枠(ウィンドウ枠の固定)。**止める行数・列数**で持つ —
/// Excel の「先頭の行を固定」と同じ数え方で、`frozen_rows: 1` なら
/// 見出しの1行だけが止まる。xlsx の `sheetView > pane` と往復する。
///
/// genoffice のサイドカーが返す `FreezePane` と同じ形にしてある
/// (突き合わせのときに欄を並べ替えずに済む)。
///
/// xlsx の `pane` は掴んで動かす**分割**(`state="split"`)も同じ形で書くが、
/// あれは固定ではないので持たない(読みで捨てる)。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FreezePane {
    /// 上で止める行数(0 = 行は止めない)
    pub frozen_rows: u32,
    /// 左で止める列数(0 = 列は止めない)
    pub frozen_columns: u32,
}

/// **Whose way of counting column widths a workbook follows.**
///
/// An xlsx column width is a count of the default font's digit, and Excel
/// turns it into a length through whole pixels (ECMA-376 18.3.1.13). The
/// standard counts those pixels at 96 dpi ("7 pixels (at 96 dpi)" for
/// Calibri 11pt), and so does Excel on Windows; Excel on a Mac counts them at
/// 72 dpi, and the same file gets other widths. Nothing in the file says
/// which (2026-09-23): the resume form of the Ministry of Health, Labour and
/// Welfare fits columns A to K on one page on Windows and needs 572pt of a
/// 524pt page on a Mac. Japanese forms are nearly all made on Windows, so
/// Windows is the default, and a reading option picks the Mac.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Platform {
    #[default]
    Windows,
    Mac,
}

/// **Turns xlsx column widths into millimetres and back**, the way Excel
/// does on one [`Platform`] (ECMA-376 18.3.1.13):
///
/// ```text
/// px = trunc(((256 × width + trunc(128 / mdw)) / 256) × mdw)
/// ```
///
/// `mdw` is the widest digit of the default font in whole pixels of the
/// platform (96 dpi on Windows, 72 on a Mac), and the 5 pixels of cell
/// padding are already inside the stored width.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColBasis {
    pub dpi: f32,
    pub mdw: f32,
    /// **How Windows Excel prints a row** (1 for anything else): the row's
    /// height times this, on 600 dpi dots ([`Self::print_row_pt`])
    pub row_print: f32,
    /// Whether [`Self::print_row_pt`] cuts the dots down (MS fonts) or rounds
    /// them (Yu Gothic)
    pub row_floor: bool,
    /// **How Windows Excel prints a column** (1 for anything else): the
    /// column's screen width times this ([`Self::print_col_mm`])
    pub col_print: f32,
    /// The pixels of a column that hold no text: 5 for the 11pt fonts the
    /// standard names, more for a bigger standard font
    /// ([`Self::with_font_px`]); only a column with no width counts it
    pub pad: f32,
}

/// How Windows Excel prints a row when Meiryo UI is the standard font ([`ColBasis::print_row_pt_at`])
const MEIRYO_UI_ROW: f32 = 0.996;

impl ColBasis {
    /// **A row height or margin (points) as that platform's Excel lays it on
    /// paper** (decided 2026-09-24). Mac Excel counts at 72 dpi, so it cuts
    /// a length down to whole points (a 16.5pt row takes 16pt; measured on
    /// Mac Excel PDFs on 2026-09-09). On Windows the value is used as it is:
    /// ECMA-376 gives row heights in points with no rounding, and Windows
    /// Excel already saves them in whole 96 dpi pixels (0.75pt steps).
    pub fn device_pt(&self, pt: f32) -> f32 {
        if self.dpi == 72.0 { pt.trunc() } else { pt }
    }

    /// The conversion for a platform and a digit width in points
    pub fn new(platform: Platform, digit_pt: f32) -> ColBasis {
        let dpi = match platform {
            Platform::Windows => 96.0,
            Platform::Mac => 72.0,
        };
        let digit_pt = if digit_pt > 0.0 { digit_pt } else { DEFAULT_CELL_PT * 0.5 };
        ColBasis { dpi, mdw: (digit_pt * dpi / 72.0).round().max(1.0), row_print: 1.0, row_floor: false, col_print: 1.0, pad: 5.0 }
    }

    /// An xlsx width (digits) as millimetres
    pub fn chars_to_mm(&self, width: f32) -> f32 {
        let px = (((256.0 * width + (128.0 / self.mdw).trunc()) / 256.0) * self.mdw).trunc();
        px * 25.4 / self.dpi
    }

    /// **The padding of a bigger standard font**: it grows with the font,
    /// 9 pixels for 20pt where 11pt has 5 (Excel 16.0.20527 gave a column with
    /// no width 128 pixels for Calibri 20pt and 136 for Yu Gothic 20pt, 88 and
    /// 96 for the 14pt ones: `8 × digit + padding` up to the next 8)
    pub fn with_font_pt(self, pt: f32) -> ColBasis {
        ColBasis { pad: (5.0 * pt / 11.0).max(5.0), ..self }
    }

    /// Millimetres as the xlsx width Excel would store: whole pixels, then
    /// `trunc(px / mdw × 256) / 256`, which [`Self::chars_to_mm`] turns back
    /// into the same pixels
    pub fn mm_to_chars(&self, mm: f32) -> f32 {
        let px = (mm * self.dpi / 25.4).round();
        (px / self.mdw * 256.0).trunc() / 256.0
    }

    /// The width of a column no `<col>` and no `defaultColWidth` speak of:
    /// `trunc((base × mdw + 5) / mdw × 256) / 256`, the base 8 digits unless
    /// `baseColWidth` says otherwise (ECMA-376, `sheetFormatPr`)
    pub fn default_chars(&self, base: f32) -> f32 {
        ((base * self.mdw + 5.0) / self.mdw * 256.0).trunc() / 256.0
    }

    /// [`Self::default_chars`] in millimetres.
    ///
    /// **On Windows the width is rounded up to a whole 8 pixels.** ECMA-376
    /// (18.3.1.81 `sheetFormatPr`) gives `8 × mdw + 5` pixels (69 for the
    /// 8-pixel digits of Yu Gothic 11pt), but Excel 16.0.20527 on Windows 11
    /// takes 72 pixels there (its `StandardWidth` is 8.38), 64 for Calibri
    /// 11pt (8.43), 88 for Calibri 14pt, 96 for Yu Gothic 14pt, 80 for Meiryo
    /// 11pt: a multiple of 8 in every case measured (2026-11-04). The print
    /// of such a column is that width times [`Self::col_print`], which gave
    /// Excel's 55.1pt for the 72 pixels of Yu Gothic.
    pub fn default_mm(&self, base: f32) -> f32 {
        if self.dpi == 96.0 {
            let px = ((base * self.mdw + self.pad) / 8.0).ceil() * 8.0;
            return px * 25.4 / 96.0;
        }
        self.chars_to_mm(self.default_chars(base))
    }
}

impl ColBasis {
    /// **The basis with Windows Excel's print sizes** for a workbook whose
    /// default font is `font` (`""`: no name) with digits `digit_pt` wide.
    ///
    /// ECMA-376 gives column widths in digits (18.3.1.13) and row heights in
    /// points, and says nothing of how they are printed, so Excel's is taken.
    /// Measured in Excel 16.0.20430's PDFs on Windows 11 (2026-10-13), with
    /// rows of 10 to 45pt and columns of 2 to 20 digits:
    ///
    /// * A column prints its width in digits times the digit's true width:
    ///   width 14 in Yu Gothic 11pt (6.12pt digits) is 85.68pt, where the
    ///   screen's whole 8 pixels give 84pt. So the screen width times the
    ///   true digit over the screen's digit.
    /// * A row prints its height times a factor of the default font, on
    ///   600 dpi dots: 0.98376 for Yu Gothic (and a font without a name,
    ///   which Excel sets in Yu Gothic, rounded to a dot), 102/112.5 for the
    ///   ＭＳ fonts (cut down to a dot); 18.75pt prints 18.48pt and 16.92pt.
    ///   Meiryo UI has 0.996, and its dots are counted at the scale of the
    ///   print ([`Self::print_row_pt_at`]).
    ///   A font not measured keeps its height
    pub fn excel_print(self, font: &str, digit_pt: f32) -> ColBasis {
        if self.dpi != 96.0 {
            return self;
        }
        let key: String = font.chars().filter(|c| !c.is_whitespace())
            .flat_map(|c| c.to_lowercase())
            .map(|c| match c { 'ｍ' => 'm', 'ｓ' => 's', 'ｐ' => 'p', _ => c })
            .collect();
        // The ＭＳ fonts (11pt, default row 13.5pt = 112.5 dots) print a row of
        // 102 dots, 102 / 112.5 of its height, and cut it down to a whole dot
        // (Windows Excel, Microsoft 365, Windows 11 VM, 2026-12-16; measured
        // on 002668151, 000785764, 001032697 of the corpus)
        const MS: f32 = 102.0 / 112.5;
        let (row, row_floor) = match key.as_str() {
            "" if unnamed_digit_em() > 0.55 => (0.98376, false),
            "游ゴシック" | "yugothic" => (0.98376, false),
            "msｐゴシック" | "mspゴシック" | "mspgothic" | "ｍｓゴシック" | "msゴシック"
            | "msgothic" | "msｐ明朝" | "msp明朝" | "mspmincho" | "ms明朝" | "msmincho" => (MS, true),
            "meiryoui" => (MEIRYO_UI_ROW, false),
            _ => (1.0, false),
        };
        let col = if digit_pt > 0.0 { digit_pt * self.dpi / 72.0 / self.mdw } else { 1.0 };
        ColBasis { row_print: row, row_floor, col_print: col, ..self }
    }

    /// A row height (points) as printed at a scale. With Meiryo UI as the standard font the scaled
    /// row is rounded to whole dots: rows of 30pt take 249 dots at 100%, 209 at 84%, 134 at 54% and
    /// 87 at 35% (26 kinds of rows in PDFs of Excel 16, measured on 2026-12-28; 24 of them agree).
    /// For the other fonts only prints at 100% were measured, so their rows are scaled afterwards
    pub fn print_row_pt_at(&self, pt: f32, scale: f32) -> f32 {
        if self.row_print == MEIRYO_UI_ROW {
            (pt * MEIRYO_UI_ROW * scale * 600.0 / 72.0).round() * 72.0 / 600.0
        } else {
            self.print_row_pt(pt) * scale
        }
    }

    /// A row height (points) as printed ([`Self::row_print`])
    pub fn print_row_pt(&self, pt: f32) -> f32 {
        if self.row_print == 1.0 {
            return pt;
        }
        let dots = pt * self.row_print * 600.0 / 72.0;
        // 1e-3: 13.5pt must give exactly 102 dots
        let dots = if self.row_floor { (dots + 1e-3).floor() } else { dots.round() };
        dots * 72.0 / 600.0
    }

    /// A column's screen width (mm) as printed ([`Self::col_print`])
    pub fn print_col_mm(&self, mm: f32) -> f32 {
        mm * self.col_print
    }
}

impl Default for ColBasis {
    /// Windows, with the 11pt default font of a book that names none
    /// ([`unnamed_digit_em`])
    fn default() -> Self {
        ColBasis::new(Platform::Windows, DEFAULT_CELL_PT * unnamed_digit_em())
    }
}

/// The digit width (em) set by [`set_unnamed_digit_em`]; 0 while unset
static UNNAMED_DIGIT_EM: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// **The digit width (em) of a book's default font when the book names none.**
///
/// officework writes `<font><sz val="11"/></font>` without a name for such a
/// book. ECMA-376 Part 1 counts column widths in the default font's widest
/// digit (18.3.1.13) but says nothing of a font without a name, so the font
/// Excel then uses is taken: on Japanese Windows it is Yu Gothic, whose 11pt
/// digit is 8 pixels, and Excel set an xlsx with such a font 8 pixels to a
/// digit (2026-10-12, Excel 16.0.20430 on Windows 11). Other languages keep
/// half-width digits (7 pixels at 11pt, as Calibri) until checked.
/// The language is the engine's ([`set_unnamed_digit_em`]), else
/// [`crate::lang::decide`]
pub fn unnamed_digit_em() -> f32 {
    let bits = UNNAMED_DIGIT_EM.load(std::sync::atomic::Ordering::Relaxed);
    if bits != 0 {
        return f32::from_bits(bits);
    }
    static DECIDED: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
    *DECIDED.get_or_init(|| excel_default_digit_em(&crate::lang::decide(None)))
}

/// Set [`unnamed_digit_em`] (typeset does so when the language is set)
pub fn set_unnamed_digit_em(em: f32) {
    UNNAMED_DIGIT_EM.store(em.to_bits(), std::sync::atomic::Ordering::Relaxed);
}

/// The digit width (em) of Excel's default font for a language tag
pub fn excel_default_digit_em(lang: &str) -> f32 {
    // Yu Gothic's digit, as `typeset::font` measures it (DIGIT_EM)
    if lang.split(['-', '_']).next() == Some("ja") { 0.5562 } else { 0.5 }
}

/// The `z` of a picture, shape or chart read from a file whose anchor is no longer in the file
/// that holds the drawing: a save that took the object out wrote the file without it, and an
/// Undo brought the object back. The next save writes it again as a new object.
pub const DETACHED_Z: u32 = u32::MAX - 1;

/// How a picture, shape or chart is held by the cells (ECMA-376 20.5.3.2 ST_EditAs and the three
/// kinds of anchor): `Two` moves and sizes with them, `One` moves and keeps its size, `Abs` stays
/// where it is on the sheet
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AnchorKind {
    #[default]
    Two,
    One,
    Abs,
}

/// A chart read from an xlsx (a `c:chartSpace`): what is needed to draw it again when the cells
/// it reads change
#[derive(Debug, Clone, Default)]
pub struct ReadChart {
    /// The text of the chart part as it was read. The ranges in it (`c:f`) follow the rows,
    /// columns and sheet names of the workbook
    pub xml: String,
    /// The name of the chart part in the file (`xl/charts/chart1.xml`): a save writes the ranges
    /// of `xml` into it
    pub part: String,
    /// The theme colours the chart was drawn with
    pub theme: Vec<String>,
    /// The cell the frame is held by, and the offset inside it (px)
    pub at: Pos,
    pub off: (f32, f32),
    /// The second cell of a two cell anchor, with the offset inside it
    pub to: Option<(Pos, f32, f32)>,
    /// The size of the frame (px) for an anchor with one cell
    pub size: (f32, f32),
    /// Place in the stacking order of the drawing
    pub z: u32,
    /// A number made of the values the chart was drawn from; 0 before the first drawing
    pub shown: u64,
    /// Moved, resized or deleted in the app: the save changes the anchor of the chart in the
    /// carried drawing (a deleted chart loses its anchor)
    pub moved: bool,
    pub sized: bool,
    pub deleted: bool,
}

/// 1枚のシート。疎な表なので BTreeMap で持つ(空セルは持たない)。
#[derive(Debug, Clone, Default)]
pub struct Sheet {
    pub name: String,
    /// The `sheetId` of the sheet in the xlsx it was read from, or the one it gets when it is
    /// saved ([`Book::number_sheets`]). It stays when the sheet is moved or renamed, so that a
    /// save finds the parts of the original file that belong to this sheet. A copy of a sheet
    /// is another sheet: it starts with `None`.
    pub file_id: Option<u32>,
    pub cells: BTreeMap<Pos, Cell>,
    /// セル結合(左上, 右下)。**日本の帳票は結合で見出しを作る**ので、
    /// 読み飛ばして保存すると枠組みが壊れる
    pub merges: Vec<(Pos, Pos)>,
    /// **Column widths in millimetres**, the length on paper, the same
    /// measure a docx table keeps (decided 2026-09-23). A column not in it
    /// takes [`Self::default_col_mm`], and then the default width
    /// ([`Sheet::col_width_mm`]). The screen, the print and every command
    /// work in this; the xlsx unit (digits of the default font) is turned
    /// into it when a file is read ([`ColBasis`]), and back when it is saved
    pub col_mm: BTreeMap<u32, f32>,
    /// **The columns that were made wider for a number** (`typeset::col_fit`), with the width
    /// they got. While the column has that width it is not one a person gave: a longer number
    /// makes it wider again, and the look of a `.sheet.adoc` leaves it out
    pub col_mm_auto: BTreeMap<u32, f32>,
    /// The width of every column that states none (`<col>` over the whole
    /// sheet, or `sheetFormatPr@defaultColWidth`), in millimetres. A `<col>`
    /// over the whole sheet is not spread into 16,384 columns
    pub default_col_mm: Option<f32>,
    /// **The widths as the xlsx wrote them** (digits of the default font),
    /// kept so that a column nobody changed is written back with the very
    /// same number: Excel's conversion rounds to whole pixels, and going
    /// through millimetres and back would move `1.875` to `1.8554688`
    pub col_xlsx: BTreeMap<u32, f32>,
    /// The same for [`Self::default_col_mm`]
    pub default_col_xlsx: Option<f32>,
    /// `sheetFormatPr@baseColWidth`: how many digits wide the default width
    /// is before its 5 pixels of padding (8 when the file says nothing)
    pub base_col_xlsx: Option<f32>,
    /// 全行の既定の高さ(pt)。`<sheetFormatPr defaultRowHeight="15"/>`。
    /// **書いてはいたが読んでいなかった**(2026-08-10、向こうの試験で判明)。
    /// 無い行はこの高さで描くので、落とすと行間が変わる
    pub default_row_height: Option<f32>,
    /// Write `sheetFormatPr` without `customHeight`, as openpyxl does: the
    /// default row height is then only a hint and Excel sizes the rows from the
    /// standard font. Set by a workbook made through `officework.openpyxl`.
    pub default_row_auto: bool,
    /// 畳んである行・列(xlsx の `collapsed`)。アウトラインの「−」を押した状態。
    /// **`hidden` とは別** — 畳んだ親の行そのものは見えている
    pub row_collapsed: std::collections::BTreeSet<u32>,
    pub col_collapsed: std::collections::BTreeSet<u32>,
    /// 行の高さ(pt)。無い行は既定。列幅と同じ構図
    pub row_height: BTreeMap<u32, f32>,
    /// **Rows whose height the file gave without `customHeight`**, with the
    /// height as read (2026-09-24). ECMA-376 18.3.1.73 makes `ht` the row
    /// height whether or not `customHeight` is set; `customHeight` only says
    /// the height was set by hand. While the height is unchanged it is
    /// written back without `customHeight`, so saving does not turn an
    /// automatic height into a manual one
    pub row_height_auto: BTreeMap<u32, f32>,
    /// 行のグループ化(アウトライン)の深さ 1〜7(xlsx の outlineLevel)。
    /// 載っていない行は 0。列も同じ構図
    pub row_outline: BTreeMap<u32, u8>,
    pub col_outline: BTreeMap<u32, u8>,
    /// 畳んで見えなくした行・列(xlsx の hidden)。**絞り込みと違って
    /// 保存に残る** — 畳んだ台帳は畳んだまま次の人に渡る
    pub row_hidden: std::collections::BTreeSet<u32>,
    pub col_hidden: std::collections::BTreeSet<u32>,
    /// 絞り込み(オートフィルター)で隠れている行。画面の側が絞り込みを
    /// 変えたときに計算の前に入れます。**保存には残りません**(絞り込みは
    /// 見え方だけ)。`SUBTOTAL` が飛ばす行を知るためだけに持ちます
    pub filter_hidden: std::collections::BTreeSet<u32>,
    /// The sheet's own AutoFilter (xlsx `worksheet/autoFilter`, ods `__Anonymous_Sheet_DB__`
    /// database range): range, the filter of each column and the last sort
    pub filter: Option<SheetFilter>,
    /// The filter state of the tables with filter buttons, by table name (xlsx
    /// `table/autoFilter`)
    pub table_filters: BTreeMap<String, SheetFilter>,
    /// この表にある表オブジェクト(xlsx の table)
    pub tables: Vec<TableDef>,
    /// 読み込んだ xlsx でのセルの書式索引(`<c s="…">`)。
    /// **保存で原本の styles.xml を据え置く**ための控え — 書式を触って
    /// いないセルは同じ索引で書き戻す(勝手な書式設定をしないの方針)。
    /// 行や列を動かして古くなっても、保存時に中身を照合するので誤用はない
    pub style_of: BTreeMap<Pos, u32>,
    /// 右から左へ並べる(xlsx の sheetView rightToLeft)。
    /// **日本語も右から書くことがある**(右横書き)— 発注者 2026-08-04
    pub rtl: bool,
    /// 固定枠(xlsx の sheetView > pane)。None = 固定していない。
    /// **台帳と様式では見出しの固定は既定に近い** — 読み書きしないと、
    /// Excel で固定した台帳を開いて保存するだけで黙って消える
    pub freeze: Option<FreezePane>,
    /// 画面の格子線を描く(sheetView showGridLines)。
    /// **None は「原文に書かれていなかった」** = Excel の既定(描く)。
    /// 読んだ値だけを返し、こちらから既定を書き足さない — 以下2つも同じ作法
    pub show_gridlines: Option<bool>,
    /// 値でなく式を並べて見せる(showFormulas)。None = 既定(値を見せる)
    pub show_formulas: Option<bool>,
    /// 表示倍率 %(zoomScale)。None = 既定(100)
    pub zoom_scale: Option<u32>,
    /// 隠しシート(xlsx の workbook.xml の sheet state="hidden")。
    /// 隠しても中身も式も生きている — 見えなくなるだけ
    pub hidden: bool,
    /// The sheet is hidden so that the Unhide list does not show it (`state="veryHidden"`,
    /// ECMA-376 18.18.68 ST_SheetState). Only read from a file; it counts while `hidden` is set
    pub very_hidden: bool,
    /// シート見出し(タブ)の色(xlsx の sheetPr > tabColor の rgb="FFRRGGBB")。
    /// 読んだ値をそのまま持ち、保存でそのまま返す。theme 指定の色は
    /// 拾えない(そのときは色なし)
    pub tab_color: Option<String>,
    /// The sheet is a chart sheet of the xlsx it was read from (`xl/chartsheets/`).
    /// Its content is not read into the model: the part, its drawing and its chart
    /// are carried over byte for byte when the same file is saved
    pub chartsheet: bool,
    /// シートの保護(xlsx の sheetProtection)。**パスワードは掛けない** —
    /// 掛けた振りもしない(writer の保護と同じ正直な作法)。
    /// 効き目はアプリが守る: 保護中は編集を堰き止める
    pub protected: bool,
    /// The password hash of the protection, as the file wrote it (None: no password)
    pub protect_key: Option<crate::ProtectKey>,
    /// **保護中でも許す操作。** xlsx の sheetProtection は「禁じる」向きで
    /// 書くが(`formatCells="1"` = 書式を禁じる)、こちらは画面の
    /// チェックボックスと同じ**「許す」向き**で持ち、読み書きの所だけで
    /// 裏返す。向きを混ぜると必ずどこかで逆になる
    pub protect_allow: ProtectAllow,
    /// **範囲ごとの保護**(名前, 範囲)。xlsx の `protectedRanges` と往復します。
    ///
    /// シート全体の保護([`Sheet::protected`])が入っているときに効き、
    /// ここに挙げた範囲だけ**別に守ります**。
    ///
    /// **鍵は持ちません。** password は書かず、掛けた振りをしません
    /// (`read_only_rec` と同じ考えです。2026-08-30 発注者「範囲を保護」)。
    pub protect_ranges: Vec<(String, String)>,
    /// What a file said of the password and the owners of a range of `protect_ranges`, by the
    /// name of the range: `algorithmName`, `hashValue`, `saltValue`, `spinCount`, `password`
    /// and `securityDescriptor` of `protectedRange` (ECMA-376 18.3.1.79). Kept as written so
    /// that a save does not drop the password of a range.
    pub protect_range_keys: std::collections::BTreeMap<String, Vec<(String, String)>>,
    /// 名前の定義。式の中で名前が使える。
    /// workbook.xml の definedNames と往復する
    pub names: Vec<DefinedName>,
    /// セルのハイパーリンク(外部URL)。sheet.xml の hyperlinks と往復する
    pub links: BTreeMap<Pos, String>,
    /// The ScreenTip of a link (xlsx `hyperlink@tooltip`, ods `office:title` of `text:a`)
    pub link_tips: BTreeMap<Pos, String>,
    /// セルのコメント。**話の筋(スレッド)**で持つ。
    ///
    /// 近代の Excel はコメントを `xl/threadedComments/` に置き、
    /// `xl/comments1.xml` はその**古い読み手向けの写し**になっている。
    /// 前は写しのほうだけを読み書きしていたので、スレッドを持つブックを
    /// 開いて直すと**写しだけが変わり、Excel が見る本体は元のまま**だった
    /// (2026-08-13 に実測。返信もこちらから見えていなかった)
    pub comments: BTreeMap<Pos, CommentThread>,
    /// The conditional formats, the one of the highest priority first (`cfRule@priority`,
    /// ECMA-376 18.3.1.10): where two rules set the same thing, the earlier one holds
    pub cond: Vec<CondRule>,
    /// The `conditionalFormatting` elements of the sheet that hold a rule the model does not
    /// understand, as the file wrote them (each one rule). Written back with the rules above
    pub cond_raw: Vec<String>,
    /// The `x14:conditionalFormatting` elements of the sheet's extension list that the model
    /// does not hold: (the `id` of the rule when a rule of `cond` names it, the element). One
    /// with an id is written only while a rule with that `x14_id` is there
    pub cond_x14_raw: Vec<(Option<String>, String)>,
    /// The `ignoredErrors` element of the sheet, as the file wrote it
    pub ignored_errors: Option<String>,
    /// The cell style (`xf` number of the file's styles.xml) of a column (`col@style`) by column
    /// (0-based), of a row (`row@s` with `customFormat`) by row, and of the columns after the
    /// last one that is given. They are the format of the cells that hold nothing. Kept as the
    /// numbers of the original file, and written only into a file saved over that original
    pub col_xf: BTreeMap<u32, u32>,
    pub default_col_xf: Option<u32>,
    pub row_xf: BTreeMap<u32, u32>,
    /// The format of a whole column (xlsx `col@style`, ECMA-376 18.3.1.13), by column (0-based),
    /// and of a whole row (`row@s` with `customFormat`, 18.3.1.73), by row. It is the format of
    /// every cell of the line that has no cell of its own, and of a cell that is typed into the
    /// line later. Where a row and a column meet, an empty cell takes the row's format, as
    /// Euro-Office does. The app edits these; `col_xf` and `row_xf` only remember the numbers
    /// of the original file so that an unchanged line is written back as it was
    pub col_fmt: BTreeMap<u32, CellFormat>,
    pub row_fmt: BTreeMap<u32, CellFormat>,
    /// The format of every cell that has none from itself, its row or its column: format 0 of an
    /// xlsx when it has a look (the default of `c@s`, ECMA-376 18.3.1.4). Excel in Japanese
    /// centres the text of its rows with it. `None` is the plain format
    pub base_fmt: Option<CellFormat>,
    /// The attributes of `sheetView` that the model does not hold (`showZeros`, `view`,
    /// `zoomScaleNormal`, `showRowColHeaders`, ...), as the file wrote them
    pub view_extra: Vec<(String, String)>,
    /// `phoneticPr` (furigana settings of the sheet), as the file wrote it
    pub phonetic_pr: Option<String>,
    /// The `ext` elements of the sheet's `extLst` that the model does not read (Excel 2010
    /// sparklines, slicers), as the file wrote them
    pub ext_raw: Vec<String>,
    /// The visible text of a hyperlink (`hyperlink@display`)
    pub link_display: BTreeMap<Pos, String>,
    /// The text of a comment as the file wrote it (`comment/text` inner XML: runs with their
    /// fonts), with the plain text the thread had when it was read. Written again while the
    /// thread's text is still that
    pub comment_keep: BTreeMap<Pos, (String, String)>,
    /// The `v:shape` of a comment as the file wrote it (the box: position, size, colour),
    /// written again for a comment that is kept
    pub comment_vml: BTreeMap<Pos, String>,
    /// The colours of the sheet (tab, data bars, colour scales) that were theme colours in the
    /// file: the colour as the model holds it, to `theme:INDEX:TINT`. A colour that is still
    /// the same is written as the theme colour again
    pub theme_colors: BTreeMap<String, String>,
    /// `xWindow` and `yWindow` of `dataValidations`
    pub dv_window: Vec<(String, String)>,
    /// Attributes of a data validation that the model does not hold (`xWindow`, `yWindow`,
    /// `imeMode`, `showInputMessage`, `showErrorMessage`), by the range of the rule
    pub dv_extra: BTreeMap<(Pos, Pos), Vec<(String, String)>>,
    /// Attributes of `sheetPr` the model does not hold (`codeName`, `filterMode`, ...)
    pub sheet_pr: Vec<(String, String)>,
    /// Attributes of `sheetPr/outlinePr` (`summaryBelow`, `summaryRight`, ...)
    pub outline_pr: Vec<(String, String)>,
    /// Attributes of `sheetPr/pageSetUpPr` other than `fitToPage` (`autoPageBreaks`)
    pub page_setup_pr: Vec<(String, String)>,
    /// The `dataConsolidate` element, as written
    pub data_consolidate: Option<String>,
    /// The `pane` (when not frozen) and `selection` elements of the sheet view as written,
    /// with the frozen pane they were read with: they are written back only while the
    /// frozen pane is as it was
    pub view_children: (Option<FreezePane>, Vec<String>),
    /// What the tables hold that the model does not read, by table name (as `table_filters`)
    pub table_keep: BTreeMap<String, TableKeep>,
    /// データの入力規則(list だけ)。xlsx の dataValidations と往復する
    pub validations: Vec<Validation>,
    /// シナリオ(入力セルの組に名前を付けて、切り替えて比べる)。
    /// xlsx の `scenarios` と往復する
    pub scenarios: Vec<Scenario>,
    /// 印刷の向き(xlsx の pageSetup orientation="landscape")。
    /// **読むだけ** — 保存は原文持ち越しが正。PDF がこれに従う
    pub landscape: bool,
    /// 用紙(xlsx の pageSetup paperSize。9=A4, 8=A3, 11=A5, 12=B4, 13=B5)
    pub paper_size: Option<u32>,
    /// 印刷の余白 mm(左, 右, 上, 下)。xlsx の pageMargins(インチ)から換算
    pub margins_mm: Option<(f32, f32, f32, f32)>,
    /// Objects read from an ods that the model does not understand (a
    /// chart, a Fontwork text), kept as their XML and their files so that saving an ods
    /// writes them back unchanged
    pub kept_objects: Vec<KeptObject>,
    /// How far the header and the footer are from the paper's edge, in mm
    /// (xlsx `pageMargins@header` / `@footer`; in an ods, the page margin
    /// above a shown header). None: Excel's 0.3in
    pub hf_margins_mm: Option<(f32, f32)>,
    /// 印刷範囲(definedName _xlnm.Print_Area)。編集の対象なのでモデルで持つ
    /// (xlsx との往復は読み書きが解く)。複数の域も持てる
    pub print_areas: Vec<(Pos, Pos)>,
    /// 拡大縮小印刷(pageSetup scale、%)。無ければ 100
    pub print_scale: Option<u32>,
    /// **紙 N 枚に収める**(pageSetup の fitToWidth / fitToHeight)。
    /// 0 は「その向きは合わせない」。どちらかが立っていれば `print_scale` は
    /// 使わず、**中身が収まるまで縮める**(Excel と同じく縮めるだけ、
    /// 拡大はしない)。両方 None なら今までどおり print_scale
    pub fit_to_w: Option<u32>,
    pub fit_to_h: Option<u32>,
    /// 改ページ(このモデルでは「新しい紙をここから始める行」0起点。
    /// xlsx の rowBreaks/brk@id と同じ数え方)
    pub row_breaks: Vec<u32>,
    /// **縦の改ページ**(この列から新しい紙。xlsx の colBreaks)。
    /// 読み書きしていなかったので、Excel で入れた区切りが消えていた
    pub col_breaks: Vec<u32>,
    /// 枠線・見出し(行番号と列名)も印刷する(printOptions)
    pub print_gridlines: bool,
    pub print_headings: bool,
    /// **刷るとき、紙の中で左右の中央に置く**(xlsx の
    /// `printOptions@horizontalCentered`)。
    ///
    /// 読まないと左の余白に寄ります。国税庁の酒税の都道府県別の表は
    /// これが立っていて、元より 18pt 左に出ていました(2026-09-01)。
    pub h_centered: bool,
    /// 同じく上下の中央に置く(`verticalCentered`)
    pub v_centered: bool,
    /// タイトル行(各ページの頭で繰り返す行の範囲。Print_Titles の行の部)
    pub print_title_rows: Option<(u32, u32)>,
    /// タイトル列(各ページの左で繰り返す列の範囲。Print_Titles の列の部
    /// `$A:$B`)。**横に長い台帳で品名の列を毎ページ出す**ための物
    /// (2026-08-13。行だけ持っていて、列は原文で持ち越すだけだった)
    pub print_title_cols: Option<(u32, u32)>,
    /// 印刷のヘッダー(xlsx の oddHeader の生の文字列。&L/&C/&R が区分、
    /// &P=頁 &N=総頁。紙(PDF)に出る — 画面の格子には出ない)
    pub header: Option<String>,
    /// 印刷のフッター(oddFooter)。作法は header と同じ
    pub footer: Option<String>,
    /// 偶数頁・先頭頁だけのヘッダー/フッター(xlsx の evenHeader /
    /// evenFooter / firstHeader / firstFooter)と、それを使うかの旗。
    /// **持たないと保存で消えていた**(2026-08-13 に踏んで足した) —
    /// 左右で綴じる帳票は偶数頁を別に組むので、消すと様式が崩れる
    pub header_even: Option<String>,
    pub footer_even: Option<String>,
    pub header_first: Option<String>,
    pub footer_first: Option<String>,
    /// 奇数頁と偶数頁で分ける(headerFooter differentOddEven)
    pub hf_diff_odd_even: bool,
    /// 先頭頁だけ分ける(headerFooter differentFirst)
    pub hf_diff_first: bool,
    /// The header and the footer keep their size when the sheet is printed smaller or larger
    /// (`headerFooter@scaleWithDoc="0"`, ECMA-376 18.3.1.46; the default scales them)
    pub hf_fixed: bool,
    /// The header and the footer do not follow the margins (`alignWithMargins="0"`)
    pub hf_own_margins: bool,
    /// 読んだ xlsx の図形(**表示だけ**。保存は原文の持ち越しが担う)
    pub shapes: Vec<SheetShape>,
    /// **このアプリで挿した**図形。保存でこちらが DrawingML として書き出す
    pub shapes_new: Vec<SheetShape>,
    /// The charts read from the file, drawn as display shapes in `shapes` (see
    /// [`SheetShape::read_chart`]); the values they show follow the cells
    pub read_charts: Vec<ReadChart>,
    /// How each object of the drawing of a file follows the cells (`xdr:twoCellAnchor@editAs`,
    /// `xdr:oneCellAnchor`, `xdr:absoluteAnchor`; ECMA-376 20.5.2.33, 20.5.2.24, 20.5.2.1), by
    /// the number of the anchor in the drawing (`z` of the object). An object with no entry
    /// follows as one made in the program
    pub anchor_kind: BTreeMap<u32, AnchorKind>,
    /// 読んだ xlsx の画像(**表示だけ**。保存は原文の drawing 持ち越しが担う —
    /// 図形など理解しない部品を壊さないため、読んだ絵はこちらで書き直さない)
    pub images: Vec<SheetImage>,
    /// **このアプリで挿した**画像(グラフもこれ)。保存でこちらが部品
    /// (drawing・rels・media)ごと書き出す。読んだ画像と持ち場を分ける —
    /// 混ぜると保存で二重になる(writer と同じ構図)
    pub images_new: Vec<SheetImage>,
    /// UDF(plugins の関数)のセルの引数の指紋。再計算のたびに計算し直す。
    /// **ファイルには入らない** — アプリが「引数が変わったから計算し直す」を
    /// 見分けるためだけの控え(0 = UDF のセルが無い)
    pub py_stamp: u64,
    /// セルのふりがな(xlsx の rPh)。**日本語の xlsx の宝** — 欧米の実装が
    /// 落としがちなので、読んで持ち、保存で書き戻す。PHONETIC 関数が読む
    pub phonetics: BTreeMap<Pos, String>,
    /// Which characters each part of a cell's reading covers, as the file wrote the `<rPh>`
    /// elements (`sb-eb` for each, joined by commas: "0-2,2-3"). A save writes the reading with
    /// the same parts. Not shown anywhere; only for cells read from a file
    pub phonetic_seg: BTreeMap<Pos, String>,
    /// The cells that show their reading above the text (`<c ph="1">`)
    pub phonetic_show: std::collections::BTreeSet<Pos>,
    /// The phonetic settings a cell has of its own (Excel's Phonetic Settings: the kind of
    /// characters, the alignment and the font; `phoneticPr` of the cell's string). A cell with no
    /// entry takes the sheet's (`phonetic_pr`)
    pub phonetic_look: BTreeMap<Pos, crate::PhoneticLook>,
    /// The rich text of a cell: the runs that differ from the cell's own format. The xlsx and
    /// ods readers fill it, the cell editor sets it when a button formats a part of the text,
    /// and the screen and the paper draw it. The xlsx writer writes it as `<r><rPr>` of the
    /// shared string (the original `<si>` when the runs are the ones that were read, so a file
    /// opened and saved with no edit does not change); adoc does not carry it. The runs count
    /// only while they spell the text of the cell. A cell with no rich text has no entry
    pub rich_runs: BTreeMap<Pos, Vec<RichRun>>,
    /// 動的配列のスピル(起点 → 高さ, 幅)。=FILTER 等があふれた先の記録。
    /// 再計算はここを見て前回の影を消してから置き直す(残骸を残さない)。
    /// xlsx へは独自部品 xl/joSpill.xml で往復(joPivot と同じ作法) —
    /// これが無いと、開き直したとき自分のスピル跡を他人のデータと
    /// 見分けられず、偽の #SPILL! になる
    pub spills: std::collections::BTreeMap<Pos, (u32, u32)>,
    /// The cells that the arrays in `spills` filled, each with a print of the value it got
    /// ([`Value::print`]). A cell that holds another value now was filled by a person: an array
    /// must not take it. The entries move with the cells when rows and columns come and go.
    /// Made again by every calculation ([`Sheet::mark_spills`]); no file holds them
    pub spilled: std::collections::BTreeMap<Pos, u64>,
    /// 原本の `<dimension ref="A1:CN46"/>` が言っていた大きさ(行数, 列数)。
    /// **書き手の申告であって、実際に中身がある範囲とは限らない。**
    /// 空でも罫線や高さを持つ行・列が末尾にあると、申告のほうが大きくなる。
    /// 逆に申告が `A1` だけの手抜きな書き手もいるので、**単独では信じない** —
    /// 使うときは [`Sheet::size`] で実際と大きいほうを採る(2026-08-10 発注者確定)
    pub dim: Option<(u32, u32)>,
    /// **原本に `<c>` が置かれていた一番大きい所**(行数, 列数)。
    ///
    /// `<c r="D1" s="0"/>` — 要素はあるが値も書式も持たないセル。中身が
    /// 無いので [`Sheet::cells`] には入れない(入れると「中身のある範囲」を
    /// 意味する [`Sheet::extent`] が 38 箇所で狂う)。**それでも、書き手が
    /// そこまで書いたという事実は残す** — `<dimension>` を書かない書き手の
    /// とき、これが「シートはここまである」と言える唯一の手掛かりになる。
    ///
    /// 読みで落とすと、呼ぶ側が正しく要求した範囲を「シートの外」と
    /// 断ることになる(2026-08-10、向こうの試験が教えてくれた)
    pub seen: Option<(u32, u32)>,
    /// **昔ながらの配列数式(CSE)。** 起点 → 覆う大きさ(行, 列)。
    ///
    /// Excel で範囲を選んで Ctrl+Shift+Enter で入れたもの。xlsx では
    /// `<f t="array" ref="A1:C3">` と書かれ、**範囲の大きさは式が決めるの
    /// ではなく人が決める**(スピルとはそこが違う)。
    ///
    /// 読めないと `=SUM(A1:A3*B1:B3)` のような式が普通の式として計算され、
    /// **黙って違う値になる**(#VALUE! か、掛け算の1組だけの合計)。
    /// 古い帳票にはよく入っているので、読めることが乗り換えの条件になる。
    pub cse: std::collections::BTreeMap<Pos, (u32, u32)>,
    /// Formulas of an opened file whose value this engine would not have found, and both
    /// values ([`crate::calc::recalc_opened`]). Empty for a book made here
    pub file_values: std::collections::BTreeMap<Pos, FileValue>,
    /// The file asks for this sheet to be calculated on load (`sheetCalcPr@fullCalcOnLoad`,
    /// ECMA-376 18.3.1.79)
    pub full_calc_on_load: bool,
    /// **A large table kept in columns** (docs/design/large-table.ja.adoc).
    /// When it is `Some`, the sheet is a large-table sheet: row 0 is the
    /// header, rows 1 and on are the data, and the sheet has no cells.
    /// It is an `Arc` because sheets are cloned (undo); change it through
    /// [`Sheet::edit_data`] so that the table definition stays in step.
    pub data: Option<std::sync::Arc<crate::datatable::DataTable>>,
    /// Where the data of a large table is kept (the `table::` line of a
    /// .sheet.adoc). `None` until the book is saved with a file name.
    /// [`Sheet::data_to_cells`] clears it; [`Sheet::set_data`] and
    /// [`Sheet::rename`] keep it.
    pub data_file: Option<crate::datatable::DataFile>,
}

impl Sheet {
    /// **The width of a column in millimetres**: its own, the sheet's
    /// default, or the default width of the workbook's conversion
    pub fn col_width_mm(&self, c: u32, basis: &ColBasis) -> f32 {
        self.col_mm
            .get(&c)
            .copied()
            .or(self.default_col_mm)
            .unwrap_or_else(|| basis.default_mm(self.base_col_xlsx.unwrap_or(8.0)))
    }

    /// **Set a column's width the way Excel writes it** (digits of the
    /// default font), keeping the number and its millimetres together
    pub fn set_col_xlsx(&mut self, c: u32, width: f32, basis: &ColBasis) {
        self.col_xlsx.insert(c, width);
        self.col_mm.insert(c, basis.chars_to_mm(width));
    }

    /// The same for the sheet's default width
    pub fn set_default_col_xlsx(&mut self, width: f32, basis: &ColBasis) {
        self.default_col_xlsx = Some(width);
        self.default_col_mm = Some(basis.chars_to_mm(width));
    }

    /// Turn the widths the xlsx gave ([`Self::col_xlsx`]) into millimetres
    /// with a conversion, replacing what the sheet held
    pub fn col_mm_from_xlsx(&mut self, basis: &ColBasis) {
        self.col_mm = self.col_xlsx.iter().map(|(c, w)| (*c, basis.chars_to_mm(*w))).collect();
        self.default_col_mm = self.default_col_xlsx.map(|w| basis.chars_to_mm(w));
    }

    /// The xlsx width to write for a column: the one read, when the column
    /// kept the width it had; otherwise the millimetres turned back
    pub fn col_xlsx_to_write(&self, c: u32, basis: &ColBasis) -> Option<f32> {
        let mm = *self.col_mm.get(&c)?;
        match self.col_xlsx.get(&c) {
            Some(w) if (basis.chars_to_mm(*w) - mm).abs() < 0.005 => Some(*w),
            _ => Some(basis.mm_to_chars(mm)),
        }
    }

    /// The same for the sheet's default width
    pub fn default_col_xlsx_to_write(&self, basis: &ColBasis) -> Option<f32> {
        let mm = self.default_col_mm?;
        match self.default_col_xlsx {
            Some(w) if (basis.chars_to_mm(w) - mm).abs() < 0.005 => Some(w),
            _ => Some(basis.mm_to_chars(mm)),
        }
    }

    /// この席が昔ながらの配列数式の中なら、その起点を返す。
    /// **配列の一部だけを書き換えさせない**ための見張りに使う
    pub fn cse_anchor(&self, p: Pos) -> Option<Pos> {
        self.cse.iter().find_map(|(o, (h, w))| {
            (p.row >= o.row && p.row < o.row + h && p.col >= o.col && p.col < o.col + w)
                .then_some(*o)
        })
    }
}

/// シートに浮かぶ図形。**中身はベクタ**(発注者案 2026-08-04: SVG で作る —
/// 拡大縮小で崩れない)。画面へは to_svg が SVG を作り、xlsx へは DrawingML の
/// 名前の定義(「売上範囲」= Sheet1!B2:D9 のような)。
///
/// **どのシートに持たせるかと、どこまで効くかは別の話。** この列は
/// 「指す先のシート」に持たせてあるが、名前が効く範囲(適用範囲)は
/// `scoped` が決める — ブック全体なら他のシートの式からも引ける。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DefinedName {
    pub name: String,
    /// 参照 "A1" か "A1:B2"
    pub range: String,
    /// **このシートだけで使える名前**(xlsx の `localSheetId`)。
    /// `false` はブック全体。同じ名前を各シートに置きたいときに立てる
    pub scoped: bool,
}

impl DefinedName {
    pub fn new(name: impl Into<String>, range: impl Into<String>) -> Self {
        Self { name: name.into(), range: range.into(), scoped: false }
    }
}

/// 形をつくる1点(0..1 に正規化)。
///
/// **制御点は「この点へ入る側」と「この点から出る側」の2つ。**
/// どちらも `None` なら、その区間は直線 — スパークラインやペンの線は
/// この姿のままで、曲線を足しても作りが分かれない
/// (点の列と制御点の列を別々に持つと、片方だけ足したり消したりできて
/// しまう。**同じことを2箇所で言わない**)。
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PathPoint {
    pub at: (f32, f32),
    /// **ここから新しい輪郭が始まる**(SVG の `M`、xlsx の `moveTo`)。
    ///
    /// 穴のある形は、外側の輪郭のあとに内側の輪郭を続けて持つ。
    /// 輪郭を別の列に分けて持つ案は採らなかった — 書式そのものが
    /// 「moveTo で切れ目を入れた1本の列」なので、同じ形にしておく方が
    /// 読み書きで取り違えない(先頭の点は立てなくてよい)
    pub start: bool,
    /// 手前の点からこの点へ来る曲線の制御点
    pub c_in: Option<(f32, f32)>,
    /// この点から次の点へ出る曲線の制御点
    pub c_out: Option<(f32, f32)>,
}

impl PathPoint {
    /// 角の点(曲がらない)
    pub fn at(x: f32, y: f32) -> Self {
        Self { at: (x, y), start: false, c_in: None, c_out: None }
    }

    /// 新しい輪郭の始まりの点(穴の1点目など)
    pub fn start_at(x: f32, y: f32) -> Self {
        Self { at: (x, y), start: true, c_in: None, c_out: None }
    }
    pub fn x(&self) -> f32 {
        self.at.0
    }
    pub fn y(&self) -> f32 {
        self.at.1
    }
}

/// スパークラインの点に付ける印。
///
/// **元データには届かない。** この線は挿したときの数を焼き付けた折れ線で、
/// 元の範囲を覚えていない(台帳の割り切り)。だから「空セルの扱い」や
/// 「縦軸のそろえ」のような**引き直しが要る設定は持たない** — 持っても
/// 効かない。印は焼き付けた点だけで決められるので持てる。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SparkMarks {
    /// いちばん高い点
    pub high: bool,
    /// いちばん低い点
    pub low: bool,
    pub first: bool,
    pub last: bool,
    /// 負の点(勝ち負け・縦棒で底より下)
    pub negative: bool,
}

impl SparkMarks {
    /// 札の綴り(`hlfen` のうち立っている字だけ)。**順は固定** —
    /// 綴りが揺れると往復の突き合わせができない
    pub fn tag(&self) -> String {
        let mut s = String::new();
        for (on, c) in [
            (self.high, 'h'), (self.low, 'l'), (self.first, 'f'),
            (self.last, 'e'), (self.negative, 'n'),
        ] {
            if on {
                s.push(c);
            }
        }
        s
    }

    /// 札の綴りから戻す。知らない字は黙って捨てる(前に進める)
    pub fn parse(t: &str) -> Self {
        Self {
            high: t.contains('h'),
            low: t.contains('l'),
            first: t.contains('f'),
            last: t.contains('e'),
            negative: t.contains('n'),
        }
    }
}

/// セルに付いた**話の筋**(コメントのスレッド)。
///
/// 先頭が元のコメント、あとが返信。`xl/threadedComments/` と往復し、
/// `xl/comments1.xml` へは**古い読み手のために写しを書く**(本体はスレッド側)。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CommentThread {
    /// 解決済み(`threadedComment@done`)。**筋ごと**に立つ — 返信1つだけを
    /// 解決済みにはできない(Excel も同じ)
    pub done: bool,
    /// 発言。**空にはしない** — 空の筋は「コメントが無い」と同じなので消す
    pub entries: Vec<CommentEntry>,
}

/// 筋の中の1発言。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CommentEntry {
    /// 書いた人。古いブックでは `<authors>` の名前、スレッドでは person の
    /// 表示名。**分からなければ空** — 「不明」と作らない
    pub who: String,
    /// いつ(`dT`)。**綴りのまま持つ**(ISO8601)。暦の計算はしない —
    /// 往復で崩さないことが先
    pub when: String,
    pub text: String,
}

/// 文字1本から筋を作れるようにする。**打ったばかりのコメントは
/// 「名無しの1発言の筋」**で、これが一番多い作り方
impl From<&str> for CommentThread {
    fn from(t: &str) -> Self {
        Self::new(t, "")
    }
}
impl From<String> for CommentThread {
    fn from(t: String) -> Self {
        Self::new(t, "")
    }
}

impl CommentThread {
    /// 文字1本から筋を作る(打ったばかりのコメント)
    pub fn new(text: impl Into<String>, who: impl Into<String>) -> Self {
        Self {
            done: false,
            entries: vec![CommentEntry {
                who: who.into(),
                when: String::new(),
                text: text.into(),
            }],
        }
    }

    /// 筋の頭の文字(古い呼び出し側が欲しいのはたいていこれ)
    pub fn text(&self) -> &str {
        self.entries.first().map(|e| e.text.as_str()).unwrap_or("")
    }

    /// 画面や古い写しに出す一続きの文。**返信も解決も見えるように綴る** —
    /// 頭だけ見せると、返信が付いていることが分からない
    pub fn flatten(&self) -> String {
        let mut s = String::new();
        for (i, e) in self.entries.iter().enumerate() {
            if i > 0 {
                s.push('\n');
            }
            if !e.who.is_empty() {
                s.push_str(&e.who);
                s.push_str(": ");
            }
            s.push_str(&e.text);
        }
        s
    }
}

/// テキストボックスの中の文字の組み方(xlsx の `txBody`)。
///
/// **画面で見せられることだけを持つ。** タブ位置(`a:tabLst`)は、文字を
/// 重ね描きの div 1枚で出している以上、位置を守って描けない — 持たない。
/// 持てば「設定はあるのに効かない」欄が1つ増える。
#[derive(Debug, Clone, PartialEq)]
pub struct TextFmt {
    /// 横の揃え(`a:pPr@algn`)。`General` は指定なし=左
    pub align: HAlign,
    /// 縦の揃え(`a:bodyPr@anchor`)。**既定は上** — セルの既定(下)とは違う
    pub anchor: TextAnchor,
    /// The whole text is turned clockwise with its box (`a:bodyPr@vert="vert"`)
    pub vertical: bool,
    /// Vertical text with East Asian characters kept upright and written in columns from right
    /// to left (`a:bodyPr@vert="eaVert"`, ECMA-376 20.1.10.83). Distinct from `vertical`,
    /// which turns the whole text sideways.
    pub upright: bool,
    /// Character spacing in pt (`w:spacing w:val`, ECMA-376 17.3.2.35); read for upright text
    pub char_pt: f32,
    /// 箇条書き。`None`=無し / `Some(false)`=行頭文字 / `Some(true)`=番号
    pub bullet: Option<bool>,
    /// 取り消し線(`a:rPr@strike="sngStrike"`)
    pub strike: bool,
    /// 上付き・下付き(`a:rPr@baseline`)。**両方は立たない**
    pub sup: bool,
    pub sub: bool,
    /// **字の大きさ(pt)。** `None` は既定(11pt)です。
    ///
    /// 図をこちらで描くようになって要りました(2026-08-27)。図の題と
    /// 軸の目盛りは同じ大きさでは読めません。xlsx の `a:rPr@sz`
    /// (100分の1pt)と往復します
    pub size_pt: Option<f32>,
    /// **書体の名前。** 箱の中の字の書体です。`None` は文書の既定。
    ///
    /// 行送りとベースラインの位置は書体で決まるので、置き替える前の
    /// 名前が要ります(2026-09-01)。
    pub font: Option<String>,
    /// **1行の高さ(pt)。** docx の `w:spacing w:line` が `exact` か
    /// `atLeast` のときに入ります。書いていなければ `None` で、そのときは
    /// 字の大きさから出します。
    ///
    /// 内閣府の調査票の担当欄は 283twip(14.15pt)を言っています。
    /// 読まないと行が詰まり、箱の下に空きが残ります(2026-09-01 発注者)。
    pub line_pt: Option<f32>,
    /// **箱の内側の余白(mm。左・右・上・下)。**
    ///
    /// DrawingML の `<a:bodyPr lIns rIns tIns bIns>` です。書いていなければ
    /// 既定は左右 0.1インチ(2.54mm)・上下 0.05インチ(1.27mm)で、
    /// [`TextFmt::default`] がその値を入れます(2026-08-31 発注者)。
    /// 前は紙の側が 1.5mm の決め打ちで、内閣府の調査票の担当欄の字が
    /// 箱の縁に寄っていました
    pub ins_mm: (f32, f32, f32, f32),
    /// **太字。** docx の `w:b`、DrawingML の `a:rPr@b`。
    ///
    /// テキストボックスの段落がスタイルを名乗るときは、そのスタイルの
    /// 太字もここへ入ります。Word の入場券の型紙の箱は `Date` を名乗り、
    /// そのスタイルが `w:b` と言っています(2026-09-20)
    pub bold: bool,
    /// **字の色(RRGGBB)。** `None` は黒です。docx の `w:color`、
    /// DrawingML の `a:solidFill` です
    pub color: Option<String>,
}
impl Default for TextFmt {
    fn default() -> Self {
        TextFmt {
            align: HAlign::default(),
            anchor: TextAnchor::default(),
            vertical: false,
            upright: false,
            char_pt: 0.0,
            bullet: None,
            strike: false,
            sup: false,
            sub: false,
            size_pt: None,
            font: None,
            line_pt: None,
            // DrawingML の既定(左右 0.1in・上下 0.05in)
            ins_mm: (2.54, 2.54, 1.27, 1.27),
            bold: false,
            color: None,
        }
    }
}

/// テキストボックスの縦の揃え。セルの [`VAlign`] とは**既定が違う**
/// (セルは下、図形の中は上)ので別の型にした
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TextAnchor {
    #[default]
    Top,
    Middle,
    Bottom,
}

/// 図形(prstGeom)として書く — Excel でも図形として開ける。
#[derive(Debug, Clone, PartialEq)]
pub struct SheetShape {
    /// It stands on the screen alone (`clientData@fPrintsWithSheet="0"`, ECMA-376 20.5.2.3)
    pub no_print: bool,
    /// 左上を留めるセル
    pub at: Pos,
    pub width_px: f32,
    pub height_px: f32,
    /// 図形の種類(xlsx の prstGeom の名前):
    /// rect / roundRect / ellipse / rightArrow / diamond / line。
    /// "spark"(スパークライン)・"ink"(ペン)・"marker"(蛍光ペン)は
    /// 折れ線(points を使う。xlsx へは custGeom で書く = Excel でも線に見える)
    pub kind: String,
    /// 塗り RRGGBB(無ければ塗らない)
    pub fill: Option<String>,
    /// A gradient fill (`a:gradFill`, ECMA-376 20.1.8.33). `fill` then
    /// holds one colour for anything that does not draw the gradient
    pub fill_grad: Option<Gradient>,
    /// 線 RRGGBB(無ければ引かない)
    pub line: Option<String>,
    /// 図形の中の文字(テキストボックス)。xlsx の txBody と往復する。
    /// 画面へは SVG でなく重ね描き(組版の質と日本語のため)
    pub text: Option<String>,
    /// その文字の組み方(揃え・縦書き・箇条書き・文字効果)。
    /// `text` が無いときは意味を持たない
    pub text_fmt: TextFmt,
    /// The text as paragraphs with runs of their own look (`a:p`, `a:r`, ECMA-376 21.1.2.2.6).
    /// `text` is the plain text of the same and `text_fmt` the look of the whole; a list that does not
    /// spell `text` is ignored (see [`SheetShape::rich`])
    pub paras: Option<Vec<crate::shaperuns::ShapePara>>,
    /// The text of a shape read from a file holds a field (`a:fld`) or a line break inside a paragraph
    /// (`a:br`), which the paragraphs cannot spell: the app does not edit it
    pub text_locked: bool,
    /// スパークラインの**点の印**(高点・低点・最初・最後・負)。
    /// `kind` が `spark` 系のときだけ意味を持つ
    pub spark_marks: SparkMarks,
    /// 形をつくる点(0..1 に正規化)。折れ線もの(`spark` / `ink` / `marker`)と
    /// **自由な形**(`path`)が使う。
    /// `spark-col`/`spark-wl`(縦棒・勝ち負け)では (棒の中心x, 棒の先端y)
    pub points: Vec<PathPoint>,
    /// 棒の底(0..1 の y)。"spark-col"/"spark-wl" が使う(他は 0 のまま)
    pub base: f32,
    /// アンカーのセルからの右・下へのずらし(px)。SmartArt のような
    /// 図形の集まりを、セルの粗さに縛られずに組むための細かい座標
    pub dx_px: f32,
    pub dy_px: f32,
    /// 回転(度・時計回り)。xlsx の xfrm rot(6万分の1度)と往復
    pub rot: f32,
    /// 左右・上下の反転(xlsx の flipH / flipV)
    pub flip_h: bool,
    pub flip_v: bool,
    /// 線の太さ(pt)。既定 1.5pt = 従来の 2px。xlsx の a:ln の w と往復
    pub line_w: f32,
    /// **線の種類。** DrawingML の `<a:prstDash val="…">` の名前をそのまま
    /// 持ちます(`dash` `dot` `dashDot` など)。`None` は実線です。
    ///
    /// 内閣府の調査票の相談窓口の囲みは点線のテキストボックスです
    /// (2026-09-01 発注者「テキストボックスはよく使うので、囲みは
    /// 印刷できるようにはできませんか」)。
    pub dash: Option<String>,
    /// The decorations at the start and the end of an open line (`a:headEnd`, `a:tailEnd`)
    pub ends: crate::ends::LineEnds,
    /// 不透明度(0〜1、1=不透明)。塗りと線の色に掛かる。
    /// xlsx へは srgbClr の子 a:alpha として書く
    pub alpha: f32,
    /// Opacity of the outline alone (0..1). `None` means the outline takes `alpha`
    /// (xlsx, ods). The docx reader sets it from `a:ln`, because a shape may have a
    /// transparent fill and an opaque outline (ECMA-376 20.1.2.2.24).
    pub line_alpha: Option<f32>,
    /// **同じ束に入っている図形は同じ番号。** 0 は「束ねていない」。
    ///
    /// 束ねた図形は、1つ選ぶと全部が選ばれ、動かすと一緒に動きます。
    /// xlsx へは `xdr:grpSp`(本物の group)で書くので、Excel でも束として
    /// 開けます(2026-08-29 発注者「グループ化」)。
    pub group: u32,
    /// Non-zero for a shape drawn as part of a chart made through the
    /// engine's Python (`Sheet.add_chart`): the app and the PDF draw it, and an
    /// xlsx save writes none of these shapes but one real chart in place of the
    /// shape that carries `chart`.
    pub chart_part: u32,
    /// The chart this shape stands for in an xlsx save. Set on the frame of
    /// the drawn chart only (the first of the shapes sharing `chart_part`).
    pub chart: Option<Box<ChartSpec>>,
    /// 影(右下への落ち影)。xlsx の a:outerShdw と往復。
    /// **紙にも出ます**(2026-08-29 発注者「紙にも影を出すようにして」)。
    /// それまでは「紙は輪郭だけ」の方針で画面と xlsx だけでした
    pub shadow: bool,
    /// 右下を留めるセルと、そのセルからのずらし(px)。
    ///
    /// xlsx の twoCellAnchor は「セルと一緒に動き、セルと一緒に
    /// 伸び縮みする」約束なので、大きさは絶対寸法(a:ext)でなく
    /// セルの並びから出す。これが `Some` のとき、紙は width_px /
    /// height_px でなくセルの位置で幅と高さを決める(列幅の換算が
    /// 原本と違っても、図形は同じセルの縁に貼り付く)。
    /// `editAs="oneCell"` / `"absolute"` のアンカーでは `None` のまま
    pub to: Option<(Pos, f32, f32)>,
    /// 調整値(prstGeom の avLst)。大かっこの曲がりの強さ、矢印の
    /// 太さなど、形ごとのつまみ。名前(adj1 など)と値の組で、
    /// 無い分は定義データの既定が使われる
    pub adj: Vec<(String, f32)>,
    /// The form field this shape is (`写真` for a photo box). Written only in
    /// an adoc form; filling puts the data's picture inside the shape
    /// (docs/design/drawlist.ja.adoc)
    pub field: Option<String>,
    /// The name the file gives the shape (xlsx `xdr:cNvPr/@name`, the name
    /// Excel shows in its name box). A template made in Excel names its
    /// photo box `写真`, and filling takes it as that field
    /// (docs/design/template-merge.ja.adoc)
    pub name: Option<String>,
    /// Place in the drawing's stacking order: the position of the anchor in
    /// the drawing part, the first at the bottom (ECMA-376 Part 1 §20.5.2.35:
    /// wsDr acts like spTree, §19.3.1.45: lexical order is z-order). Objects
    /// made in the app keep 0 and are drawn after the ones read
    pub z: u32,
    /// A display copy of an object in [`Sheet::kept_objects`] (a Fontwork
    /// text shown as plain text). The ods writer skips it, since the kept
    /// object writes the original node; other writers may write it as a shape
    pub kept: bool,
    /// Non-zero for a shape drawn as part of a chart read from a file: the number (counted
    /// from 1) of that chart in [`Sheet::read_charts`]. The shapes are redrawn when the
    /// values the chart reads change, and a save writes none of them (the chart part of the
    /// file is carried over, with its cached values brought up to date)
    pub read_chart: u32,
    /// The picture that fills the shape (`a:blipFill` of its `spPr`, ECMA-376 20.1.8.14), cut to
    /// its outline
    pub photo: Option<ShapePhoto>,
}

/// A picture that fills a [`SheetShape`]
#[derive(Clone, PartialEq)]
pub struct ShapePhoto {
    /// The file of the picture (PNG or JPEG)
    pub bytes: std::sync::Arc<Vec<u8>>,
    /// The box the whole picture is drawn to, in shares of the shape's box (x, y, w, h, y down)
    pub at: [f32; 4],
    /// The part of the shape's box the picture is cut to, when it is not the whole box
    pub clip: Option<[f32; 4]>,
    /// The picture does not turn with the shape (`rotWithShape="0"`): the box it is stretched to
    /// is the one around the turned shape
    pub upright: bool,
}

impl std::fmt::Debug for ShapePhoto {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ShapePhoto({} bytes, {:?}, {:?})", self.bytes.len(), self.at, self.clip)
    }
}

/// **The repeating pattern of a DrawingML preset dash** (ECMA-376
/// 20.1.10.49 ST_PresetLineDashVal), as lengths in line widths: line, gap,
/// line, gap, … The spec gives each value as bits, one bit per line width
/// (`sysDash` is `1110`: 3 on, 1 off). None for `solid`. An unknown name is
/// drawn as `dash`.
pub fn dash_units(name: &str) -> Option<Vec<f32>> {
    let bits = match name {
        "solid" => return None,
        "dashDot" => "11110001000",
        "dot" => "1000",
        "lgDash" => "11111111000",
        "lgDashDot" => "111111110001000",
        "lgDashDotDot" => "1111111100010001000",
        "sysDash" => "1110",
        "sysDashDot" => "111010",
        "sysDashDotDot" => "11101010",
        "sysDot" => "10",
        _ => "1111000",
    };
    let mut out: Vec<f32> = Vec::new();
    let mut prev = None;
    for c in bits.chars() {
        if Some(c) == prev {
            *out.last_mut().expect("a run has started") += 1.0;
        } else {
            out.push(1.0);
            prev = Some(c);
        }
    }
    Some(out)
}

impl Default for SheetShape {
    fn default() -> Self {
        SheetShape {
            at: Pos::default(),
            width_px: 0.0,
            height_px: 0.0,
            kind: String::new(),
            fill: None,
            fill_grad: None,
            line: None,
            dash: None,
            ends: [None, None],
            text: None,
            text_fmt: TextFmt::default(),
            paras: None,
            text_locked: false,
            spark_marks: SparkMarks::default(),
            points: Vec::new(),
            base: 0.0,
            dx_px: 0.0,
            dy_px: 0.0,
            rot: 0.0,
            flip_h: false,
            flip_v: false,
            line_w: 1.5,
            alpha: 1.0,
            line_alpha: None,
            shadow: false,
            group: 0,
            chart_part: 0,
            chart: None,
            to: None,
            adj: Vec::new(),
            field: None,
            name: None,
            z: 0,
            kept: false,
            read_chart: 0,
            photo: None,
            no_print: false,
        }
    }
}

impl Default for Pos {
    fn default() -> Self {
        Pos::new(0, 0)
    }
}

impl SheetShape {
    /// **How far inside its box the text of the shape stands** (left, right, top, bottom, mm): the
    /// insets of the text ([`TextFmt::ins_mm`]) within the text rectangle of the form
    /// ([`crate::spec_text_ins`]). `w` and `h` are the size of the box in mm
    pub fn text_ins_mm(&self, w: f32, h: f32) -> (f32, f32, f32, f32) {
        let (l, r, t, b) = self.text_fmt.ins_mm;
        let (fl, fr, ft, fb) = crate::spec_text_ins(&self.kind, w, h, &self.adj);
        (l + fl, r + fr, t + ft, b + fb)
    }

    /// Whether a shape turned by `rot` degrees lies on its side. The anchor of an xlsx then gives the
    /// box with its width and height changed over (files of Excel; ECMA-376 does not say it)
    pub fn lies(rot: f32) -> bool {
        let r = rot.rem_euclid(360.0);
        (45.0..135.0).contains(&r) || (225.0..315.0).contains(&r)
    }

    /// The box the anchor of an xlsx gives for the shape: its offset in the cell `at` and its size
    pub fn anchor_box(&self) -> (f32, f32, f32, f32) {
        let (w, h) = (self.width_px, self.height_px);
        if Self::lies(self.rot) {
            (self.dx_px + (w - h) / 2.0, self.dy_px + (h - w) / 2.0, h, w)
        } else {
            (self.dx_px, self.dy_px, w, h)
        }
    }

    /// 折れ線もの(スパークライン・ペン)か。回転・反転・影は掛けない
    fn is_poly(&self) -> bool {
        matches!(
            self.kind.as_str(),
            "spark" | "spark-col" | "spark-wl" | "ink" | "marker"
        )
    }

    /// 影と回転のはみ出しぶんの余白(px)。SVG のキャンバスは論理の
    /// 大きさより四方にこれだけ広い — 貼る側は左上から差し引く
    pub fn pad(&self) -> f32 {
        if self.is_poly() {
            return 0.0;
        }
        let (w, h) = (self.width_px.max(4.0), self.height_px.max(4.0));
        let mut p = 0.0f32;
        if self.rot.rem_euclid(360.0) != 0.0 {
            let t = self.rot.to_radians();
            let bw = w * t.cos().abs() + h * t.sin().abs();
            let bh = w * t.sin().abs() + h * t.cos().abs();
            p = ((bw - w).max(bh - h) / 2.0).max(0.0);
        }
        if self.shadow {
            p += 6.0;
        }
        // A head is as wide as 5 lines, and a circle stands half past the end
        if self.ends.iter().any(Option::is_some) {
            p += (self.line_w * 4.0 / 3.0).max(crate::ends::THINNEST_MM * 96.0 / 25.4) * 3.0;
        }
        // A line has no area, so its box is only the floor of 4 px. The pen
        // is drawn exactly between the end points and half of its width goes
        // outside that box.
        if self.kind == "line" {
            p += (self.line_w * 4.0 / 3.0).max(0.5) / 2.0;
        }
        p.ceil()
    }

    /// **The canvas [`Self::to_svg`] builds, in px.**
    ///
    /// It is not the shape's box: a side is floored the same way `to_svg`
    /// floors it, and the shadow and rotation padding of [`Self::pad`] sit
    /// outside. A caller that places the picture has to use this, because a
    /// shape with no area draws nothing at its own size. `a:prstGeom
    /// prst="line"` (ECMA-376 20.1.9.18) is such a shape: the tear line of
    /// Word's ticket template is `cy="0"`, and the screen gave its picture
    /// a box zero pixels high (2026-09-21).
    pub fn canvas_px(&self) -> (f32, f32) {
        let (w, h) = (self.width_px.max(4.0), self.height_px.max(4.0));
        let p = self.pad();
        (w + p * 2.0, h + p * 2.0)
    }

    /// 画面用の SVG。**大きさを width/height に織り込む**ので、
    /// 描画側がその都度ラスタ化すれば、どの大きさでも輪郭が鮮明に出る。
    pub fn to_svg(&self) -> String {
        let (w, h) = (self.width_px.max(4.0), self.height_px.max(4.0));
        let fill = self
            .fill
            .as_deref()
            .map(|c| format!("#{c}"))
            .unwrap_or_else(|| "none".into());
        let line = self
            .line
            .as_deref()
            .map(|c| format!("#{c}"))
            .unwrap_or_else(|| "none".into());
        // 線の太さ pt → px(96/72)
        let sw = (self.line_w * 4.0 / 3.0).max(0.5);
        let p = self.pad();
        let (cw, ch) = (w + p * 2.0, h + p * 2.0);
        // 反転→回転の順(DrawingML の xfrm と同じ見た目)。中心まわり
        let mut tf = format!("translate({:.2} {:.2})", p + w / 2.0, p + h / 2.0);
        if self.rot.rem_euclid(360.0) != 0.0 && !self.is_poly() {
            tf.push_str(&format!(" rotate({:.2})", self.rot));
        }
        if (self.flip_h || self.flip_v) && !self.is_poly() {
            tf.push_str(&format!(
                " scale({} {})",
                if self.flip_h { -1 } else { 1 },
                if self.flip_v { -1 } else { 1 }
            ));
        }
        tf.push_str(&format!(" translate({:.2} {:.2})", -w / 2.0, -h / 2.0));
        // 影: 同じ形を灰色で右下にずらして先に(=下に)描く。
        // ずらしは回転の外(紙に落ちる向きが傾かない)
        let shadow = if self.shadow && !self.is_poly() {
            let sf = if self.fill.is_some() { "#9E9E9E" } else { "none" };
            let sl = if self.line.is_some() { "#9E9E9E" } else { "none" };
            format!(
                r#"<g transform="translate(4 4)"><g transform="{tf}">{}</g></g>"#,
                self.body_svg(sf, sl, sw, 0.35)
            )
        } else {
            String::new()
        };
        let body = format!(
            r#"<g transform="{tf}">{}</g>"#,
            self.body_svg(&fill, &line, sw, self.alpha.clamp(0.0, 1.0))
        );
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{cw}" height="{ch}" viewBox="0 0 {cw} {ch}">{shadow}{body}</svg>"#
        )
    }

    /// An open line of the shape in px, and its ends as SVG in the colour of the line
    fn dressed(&self, pts: &[(f32, f32)], sw: f32, line: &str, op: f32) -> (Vec<(f32, f32)>, String) {
        if line == "none" {
            return (pts.to_vec(), String::new());
        }
        let (pts, heads) = crate::ends::dress(pts, &self.ends, sw, crate::ends::THINNEST_MM * 96.0 / 25.4);
        let svg = heads
            .iter()
            .map(|h| {
                let d: Vec<String> = h.iter().map(|(x, y)| format!("{x:.2},{y:.2}")).collect();
                format!(r#"<polygon points="{}" fill="{line}" fill-opacity="{op:.3}"/>"#, d.join(" "))
            })
            .collect();
        (pts, svg)
    }

    /// 形の本体(色と線幅と不透明度を差し替えられる — 影が同じ形を灰色で使う)
    fn body_svg(&self, fill: &str, line: &str, sw: f32, op: f32) -> String {
        let (w, h) = (self.width_px.max(4.0), self.height_px.max(4.0));
        let op_attr = if op < 0.999 {
            format!(r#" opacity="{op:.3}""#)
        } else {
            String::new()
        };
        // The dash pattern is in line widths (ECMA-376 20.1.10.49)
        let dash_attr = match self.dash.as_deref().and_then(dash_units) {
            Some(u) => format!(
                r#" stroke-dasharray="{}""#,
                u.iter().map(|x| format!("{:.2}", x * sw)).collect::<Vec<_>>().join(" ")
            ),
            None => String::new(),
        };
        let style = format!(r#"fill="{fill}" stroke="{line}" stroke-width="{sw:.2}"{op_attr}{dash_attr}"#);
        // 線の太さの半分だけ内側に(縁が切れないように)
        let inset = (sw / 2.0).max(1.0);
        let (x0, y0, x1, y1) = (inset, inset, w - inset, h - inset);
        match self.kind.as_str() {
            "roundRect" => format!(
                r#"<rect x="{x0}" y="{y0}" width="{}" height="{}" rx="{r}" ry="{r}" {style}/>"#,
                x1 - x0,
                y1 - y0,
                r = ((x1 - x0).min(y1 - y0) * 0.15).max(4.0)
            ),
            "ellipse" => format!(
                r#"<ellipse cx="{}" cy="{}" rx="{}" ry="{}" {style}/>"#,
                w / 2.0,
                h / 2.0,
                (x1 - x0) / 2.0,
                (y1 - y0) / 2.0
            ),
            "rightArrow" => {
                // 胴と鏃。高さの半分が鏃(prstGeom の既定に寄せる)
                let neck = h * 0.25;
                let head = (w * 0.35).min(h);
                format!(
                    r#"<polygon points="{x0},{ty} {bx},{ty} {bx},{y0} {x1},{my} {bx},{y1} {bx},{by} {x0},{by}" {style}/>"#,
                    ty = y0 + neck,
                    by = y1 - neck,
                    bx = x1 - head,
                    my = h / 2.0
                )
            }
            "diamond" => format!(
                r#"<polygon points="{},{y0} {x1},{} {},{y1} {x0},{}" {style}/>"#,
                w / 2.0,
                h / 2.0,
                w / 2.0,
                h / 2.0
            ),
            "line" => {
                // **Exactly between the end points** (ECMA-376 20.1.9.18
                // prst="line" runs from the top left to the bottom right
                // of the box; flips are applied around the box centre).
                // The canvas is floored to 4 px, so the real extent is
                // centred in it. Drawing corner to corner of the floored
                // box (and inset by half the pen) tilted a level line.
                let (rw, rh) = (self.width_px.max(0.0), self.height_px.max(0.0));
                let (lx0, ly0) = ((w - rw) / 2.0, (h - rh) / 2.0);
                let (l, heads) = self.dressed(&[(lx0, ly0), (lx0 + rw, ly0 + rh)], sw, line, op);
                format!(
                    r#"<line x1="{}" y1="{}" x2="{}" y2="{}" {style}/>{heads}"#,
                    l[0].0, l[0].1, l[1].0, l[1].1
                )
            }
            // 手描きの線(ペン=細い / 蛍光ペン=太くて薄い)も同じ折れ線
            // 縦棒・勝ち負けのスパークライン: base(底)から先端まで棒を立てる。
            // 勝ち負けは負(先端が底より下)を赤に
            "spark-col" | "spark-wl" => {
                let n = self.points.len().max(1) as f32;
                let bw = ((x1 - x0) / n * 0.7).max(1.5);
                let base_y = y0 + self.base * (y1 - y0);
                let mut bars = String::new();
                for p in &self.points {
                    let (px_, py_) = p.at;
                    let cx_ = x0 + px_ * (x1 - x0);
                    let top = y0 + py_ * (y1 - y0);
                    let neg = py_ > self.base + 1e-6;
                    let col = if self.kind == "spark-wl" && neg {
                        "#C0504D"
                    } else {
                        line
                    };
                    let (ry, rh) = if neg {
                        (base_y, (top - base_y).max(1.0))
                    } else {
                        (top, (base_y - top).max(1.0))
                    };
                    bars.push_str(&format!(
                        r#"<rect x="{:.1}" y="{ry:.1}" width="{bw:.1}" height="{rh:.1}" fill="{col}"/>"#,
                        cx_ - bw / 2.0
                    ));
                }
                bars
            }
            "spark" | "ink" | "marker" | "path" => {
                // 正規化した点を大きさに展開する。**制御点があれば曲線**
                let ex = |p: (f32, f32)| (x0 + p.0 * (x1 - x0), y0 + p.1 * (y1 - y0));
                let d = {
                    let mut d = String::new();
                    for (i, p) in self.points.iter().enumerate() {
                        let (ax, ay) = ex(p.at);
                        // **輪郭の切れ目で M を打つ。** 穴のある形は、
                        // 外側の輪郭のあとに内側が続く(SVG は evenodd で抜く)
                        if i == 0 || p.start {
                            d.push_str(&format!("{}M{ax:.1},{ay:.1}", if i == 0 { "" } else { "Z " }));
                            continue;
                        }
                        let prev = &self.points[i - 1];
                        match (prev.c_out, p.c_in) {
                            (None, None) => d.push_str(&format!(" L{ax:.1},{ay:.1}")),
                            (co, ci) => {
                                // 片方しか無ければ、その点自身を控えに使う
                                let (c1x, c1y) = ex(co.unwrap_or(prev.at));
                                let (c2x, c2y) = ex(ci.unwrap_or(p.at));
                                d.push_str(&format!(
                                    " C{c1x:.1},{c1y:.1} {c2x:.1},{c2y:.1} {ax:.1},{ay:.1}"
                                ));
                            }
                        }
                    }
                    d
                };
                let _ = &d;
                let (w_, o_) = match self.kind.as_str() {
                    "marker" => (9.0, 0.45), // 蛍光ペンは太く薄く
                    "ink" => (2.2, 1.0),
                    "path" => (sw, 1.0),
                    _ => (1.5, 1.0),
                };
                // 点の印(高点・低点・最初・最後)。**焼き付けた点だけで決まる**ので
                // 元データを引き直さずに出せる
                let m = self.spark_marks;
                let dots = if self.kind == "spark" && m != SparkMarks::default() {
                    let key = |i: &(usize, &PathPoint)| i.1.at.1;
                    let hi = self.points.iter().enumerate().min_by(|a, b| key(a).total_cmp(&key(b))).map(|(i, _)| i);
                    let lo = self.points.iter().enumerate().max_by(|a, b| key(a).total_cmp(&key(b))).map(|(i, _)| i);
                    let last = self.points.len().checked_sub(1);
                    let mut s = String::new();
                    for (i, pp) in self.points.iter().enumerate() {
                        let (px_, py_) = pp.at;
                        // 高点=赤 / 低点=青 / 最初と最後=線と同じ色。
                        // y は下向きなので**最小が高点**
                        let col = if m.high && Some(i) == hi {
                            Some("#C0504D")
                        } else if m.low && Some(i) == lo {
                            Some("#4472C4")
                        } else if (m.first && i == 0) || (m.last && Some(i) == last) {
                            Some(line)
                        } else {
                            None
                        };
                        if let Some(c) = col {
                            s.push_str(&format!(
                                r#"<circle cx="{:.1}" cy="{:.1}" r="2.2" fill="{c}"/>"#,
                                x0 + px_ * (x1 - x0),
                                y0 + py_ * (y1 - y0)
                            ));
                        }
                    }
                    s
                } else {
                    String::new()
                };
                // 自由な形(path)は塗る。折れ線ものは塗らない
                let f_ = if self.kind == "path" { fill } else { "none" };
                // 穴は even-odd で抜く(内側の輪郭が塗りを打ち消す)
                // An open line is not closed: the stroke of a path with no fill would
                // run from its last point back to its first (the paper does the same)
                let close = if self.kind == "path" && self.fill.is_some() { "Z" } else { "" };
                format!(
                    r#"<path d="{d}{close}" fill="{f_}" fill-rule="evenodd" stroke="{line}" stroke-width="{w_}" stroke-opacity="{o_}" stroke-linecap="round" stroke-linejoin="round"/>{dots}"#
                )
            }
            // 本家の図形ギャラリーの品揃え。**xlsx の prstGeom の名前を
            // そのまま種類に使う**ので、Excel で作った帳票の形もここに来る。
            // 描くのは紙と同じ点の列(定義データ → preset_pts)
            k => match preset_pts_adj(k, x0, y0, x1, y1, &self.adj) {
                Some(polys) => {
                    let mut s = String::new();
                    for path in polys.chunk_by(|_, b| b.joined).filter(|c| c.len() > 1 && c[0].fill) {
                        let d: String = path
                            .iter()
                            .map(|p| {
                                let d: Vec<String> = p.pts.iter().map(|(x, y)| format!("{x:.1},{y:.1}")).collect();
                                format!("M{}Z", d.join(" L"))
                            })
                            .collect();
                        let shade = Some(path[0].shade).filter(|s| *s != 0.0).and_then(|s| shaded_hex(fill, s));
                        s.push_str(&format!(r#"<path d="{d}" fill="{}"{op_attr}/>"#, shade.as_deref().unwrap_or(fill)));
                    }
                    let together: Vec<bool> = polys.iter().enumerate().map(|(i, p)| p.joined || polys.get(i + 1).is_some_and(|q| q.joined)).collect();
                    for (p, together) in polys.into_iter().zip(together) {
                        let (pts, heads) = if p.closed || !p.stroke { (p.pts, String::new()) } else { self.dressed(&p.pts, sw, line, op) };
                        let d: Vec<String> =
                            pts.iter().map(|(x, y)| format!("{x:.1},{y:.1}")).collect();
                        let d = d.join(" ");
                        // (an outline that is not closed is filled as if it were)
                        let shade = Some(p.shade).filter(|s| *s != 0.0).and_then(|s| shaded_hex(fill, s));
                        let f_ = if p.fill && !together { shade.as_deref().unwrap_or(fill) } else { "none" };
                        let l_ = if p.stroke { line } else { "none" };
                        let el = if p.closed { "polygon" } else { "polyline" };
                        s.push_str(&format!(
                            r#"<{el} points="{d}" fill="{f_}" stroke="{l_}" stroke-width="{sw:.2}" stroke-linejoin="round"{op_attr}{dash_attr}/>{heads}"#
                        ));
                    }
                    s
                }
                // 知らない形は四角で描く。**それを黙ってやらない** —
                // 読みの Report が「描けない図形」として一件ずつ数える
                None => format!(
                    r#"<rect x="{x0}" y="{y0}" width="{}" height="{}" {style}/>"#,
                    x1 - x0,
                    y1 - y0
                ),
            },
        }
    }
}

/// `#RRGGBB` made lighter or darker ([`crate::shaded`]). `None` for a fill that is no such colour
fn shaded_hex(fill: &str, by: f32) -> Option<String> {
    let v = u32::from_str_radix(fill.strip_prefix('#').filter(|h| h.len() == 6)?, 16).ok()?;
    let part = |shift: u32| (crate::shaded(((v >> shift) & 255) as f32 / 255.0, by) * 255.0).round() as u32;
    Some(format!("#{:02X}{:02X}{:02X}", part(16), part(8), part(0)))
}

/// その形を**その形として描けるか**。
///
/// 描けない名前は四角で見せることになるので、読みはこれを見て
/// 「描けない図形」として数える。**判断はここ1箇所** — 描く側と
/// 数える側で名前の表が割れると、黙って四角に化けたものが数から漏れる。
pub fn can_draw(kind: &str) -> bool {
    matches!(
        kind,
        // body_svg が直に持っている形
        "rect" | "roundRect" | "ellipse" | "rightArrow" | "diamond" | "line"
        // 点で形を作るもの(このアプリが作る。points で描く)。
        // `path` は**自由な形** — 頂点と制御点を人がつまんで決める
        | "spark" | "spark-col" | "spark-wl" | "ink" | "marker" | "path"
    ) || crate::spec_has(kind)
        || preset_svg(kind, 0.0, 0.0, 1.0, 1.0, "").is_some()
}

/// prstGeom の名前 → 形の SVG。**描ける形だけ** Some を返す。
///
/// 形は箱(x0,y0)-(x1,y1)に収める。Office の既定の調整値(adj)に寄せた
/// 比で作る — 一致させることが目的ではなく、**その形に見えること**が目的。
/// 知らない名前は None で、呼んだ側が四角に落として読みが数える。
pub fn preset_svg(kind: &str, x0: f32, y0: f32, x1: f32, y1: f32, style: &str) -> Option<String> {
    let (w, h) = (x1 - x0, y1 - y0);
    let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    let m = w.min(h);
    let poly = |pts: Vec<(f32, f32)>| {
        let s: Vec<String> = pts.iter().map(|(x, y)| format!("{x:.1},{y:.1}")).collect();
        format!(r#"<polygon points="{}" {style}/>"#, s.join(" "))
    };
    // 星形(外周と内周を交互に。箱に合わせて楕円へ乗せる)
    let star = |n: usize, inner: f32| {
        let (rx, ry) = (w / 2.0, h / 2.0);
        let step = std::f32::consts::PI / n as f32;
        let pts = (0..n * 2)
            .map(|i| {
                let r = if i % 2 == 0 { 1.0 } else { inner };
                let a = -std::f32::consts::FRAC_PI_2 + step * i as f32;
                (cx + a.cos() * rx * r, cy + a.sin() * ry * r)
            })
            .collect();
        poly(pts)
    };
    // 正多角形(頂点を上から時計回り)
    let ngon = |n: usize| {
        let (rx, ry) = (w / 2.0, h / 2.0);
        let step = std::f32::consts::TAU / n as f32;
        let pts = (0..n)
            .map(|i| {
                let a = -std::f32::consts::FRAC_PI_2 + step * i as f32;
                (cx + a.cos() * rx, cy + a.sin() * ry)
            })
            .collect();
        poly(pts)
    };
    // 十字(腕の太さ t は短辺の割合)
    let cross = |t: f32| {
        let (ax, ay) = (w * t / 2.0, h * t / 2.0);
        poly(vec![
            (cx - ax, y0), (cx + ax, y0), (cx + ax, cy - ay), (x1, cy - ay),
            (x1, cy + ay), (cx + ax, cy + ay), (cx + ax, y1), (cx - ax, y1),
            (cx - ax, cy + ay), (x0, cy + ay), (x0, cy - ay), (cx - ax, cy - ay),
        ])
    };
    // 横棒(数式の記号に使う。t=高さの割合)
    let bar = |t: f32, yc: f32| {
        let th = h * t / 2.0;
        format!(
            r#"<rect x="{x0:.1}" y="{:.1}" width="{w:.1}" height="{:.1}" {style}/>"#,
            yc - th,
            th * 2.0
        )
    };
    let s = match kind {
        // ---- 基本図形 ----
        "triangle" => poly(vec![(cx, y0), (x1, y1), (x0, y1)]),
        "rtTriangle" => poly(vec![(x0, y0), (x0, y1), (x1, y1)]),
        "parallelogram" => {
            let a = w * 0.25;
            poly(vec![(x0 + a, y0), (x1, y0), (x1 - a, y1), (x0, y1)])
        }
        "trapezoid" => {
            let a = w * 0.25;
            poly(vec![(x0 + a, y0), (x1 - a, y0), (x1, y1), (x0, y1)])
        }
        "pentagon" => ngon(5),
        "hexagon" => {
            let a = m * 0.25;
            poly(vec![
                (x0 + a, y0), (x1 - a, y0), (x1, cy), (x1 - a, y1), (x0 + a, y1), (x0, cy),
            ])
        }
        "octagon" => {
            let a = m * 0.293;
            poly(vec![
                (x0 + a, y0), (x1 - a, y0), (x1, y0 + a), (x1, y1 - a),
                (x1 - a, y1), (x0 + a, y1), (x0, y1 - a), (x0, y0 + a),
            ])
        }
        "plus" => cross(0.5),
        // 角を落とした四角(flowChartTerminator と同じ姿=丸みの強い角丸)
        "flowChartTerminator" | "stadium" => format!(
            r#"<rect x="{x0:.1}" y="{y0:.1}" width="{w:.1}" height="{h:.1}" rx="{r:.1}" ry="{r:.1}" {style}/>"#,
            r = h / 2.0
        ),
        // ---- 星とリボン ----
        "star4" => star(4, 0.35),
        "star5" => star(5, 0.382),
        "star6" => star(6, 0.577),
        "star8" => star(8, 0.707),
        // ---- 矢印(右向きは既存。残りは同じ形の向き違い)----
        "leftArrow" | "upArrow" | "downArrow" => {
            let neck = if kind == "leftArrow" { h * 0.25 } else { w * 0.25 };
            match kind {
                "leftArrow" => {
                    let head = (w * 0.35).min(h);
                    poly(vec![
                        (x1, cy - neck), (x0 + head, cy - neck), (x0 + head, y0),
                        (x0, cy), (x0 + head, y1), (x0 + head, cy + neck), (x1, cy + neck),
                    ])
                }
                "upArrow" => {
                    let head = (h * 0.35).min(w);
                    poly(vec![
                        (cx - neck, y1), (cx - neck, y0 + head), (x0, y0 + head),
                        (cx, y0), (x1, y0 + head), (cx + neck, y0 + head), (cx + neck, y1),
                    ])
                }
                _ => {
                    let head = (h * 0.35).min(w);
                    poly(vec![
                        (cx - neck, y0), (cx - neck, y1 - head), (x0, y1 - head),
                        (cx, y1), (x1, y1 - head), (cx + neck, y1 - head), (cx + neck, y0),
                    ])
                }
            }
        }
        "leftRightArrow" => {
            let (neck, head) = (h * 0.25, (w * 0.25).min(h));
            poly(vec![
                (x0, cy), (x0 + head, y0), (x0 + head, cy - neck), (x1 - head, cy - neck),
                (x1 - head, y0), (x1, cy), (x1 - head, y1), (x1 - head, cy + neck),
                (x0 + head, cy + neck), (x0 + head, y1),
            ])
        }
        "upDownArrow" => {
            let (neck, head) = (w * 0.25, (h * 0.25).min(w));
            poly(vec![
                (cx, y0), (x1, y0 + head), (cx + neck, y0 + head), (cx + neck, y1 - head),
                (x1, y1 - head), (cx, y1), (x0, y1 - head), (cx - neck, y1 - head),
                (cx - neck, y0 + head), (x0, y0 + head),
            ])
        }
        // ---- 数式の記号 ----
        "mathPlus" => cross(0.235),
        "mathMinus" => bar(0.235, cy),
        "mathEqual" => {
            let g = h * 0.19;
            format!("{}{}", bar(0.14, cy - g), bar(0.14, cy + g))
        }
        "mathNotEqual" => {
            let g = h * 0.19;
            let sl = w * 0.12;
            format!(
                "{}{}{}",
                bar(0.14, cy - g),
                bar(0.14, cy + g),
                poly(vec![
                    (cx + sl, y0), (cx + sl * 2.0, y0), (cx - sl, y1), (cx - sl * 2.0, y1),
                ])
            )
        }
        "mathMultiply" => {
            // 斜めの十字。腕の太さは短辺の 0.2
            let t = m * 0.1;
            let (dx, dy) = (t, t);
            poly(vec![
                (x0 + dx, y0), (cx, cy - dy * 1.4), (x1 - dx, y0), (x1, y0 + dy),
                (cx + dx * 1.4, cy), (x1, y1 - dy), (x1 - dx, y1), (cx, cy + dy * 1.4),
                (x0 + dx, y1), (x0, y1 - dy), (cx - dx * 1.4, cy), (x0, y0 + dy),
            ])
        }
        // ---- フローチャート(姿が同じものは同じ形で描く)----
        "flowChartProcess" => format!(
            r#"<rect x="{x0:.1}" y="{y0:.1}" width="{w:.1}" height="{h:.1}" {style}/>"#
        ),
        "flowChartDecision" => poly(vec![(cx, y0), (x1, cy), (cx, y1), (x0, cy)]),
        "flowChartInputOutput" => {
            let a = w * 0.25;
            poly(vec![(x0 + a, y0), (x1, y0), (x1 - a, y1), (x0, y1)])
        }
        "flowChartConnector" => format!(
            r#"<ellipse cx="{cx:.1}" cy="{cy:.1}" rx="{:.1}" ry="{:.1}" {style}/>"#,
            w / 2.0,
            h / 2.0
        ),
        "flowChartDocument" => {
            // 下辺が波打つ紙
            let a = h * 0.16;
            format!(
                r#"<path d="M{x0:.1},{y0:.1} L{x1:.1},{y0:.1} L{x1:.1},{:.1} Q{:.1},{:.1} {cx:.1},{:.1} Q{:.1},{:.1} {x0:.1},{:.1} Z" {style}/>"#,
                y1 - a,
                x1 - w * 0.25, y1 - a * 2.0,
                y1 - a,
                x0 + w * 0.25, y1,
                y1 - a
            )
        }
        // ---- かっこ(酒税の様式が使う。閉じない線の形)----
        // 弧4つと縦線2本。つまみの位置(avLst の adj)は読まず、
        // 真ん中の既定で描く
        "leftBrace" | "rightBrace" => {
            let r = (w / 2.0).min(h / 4.0);
            // leftBrace はつまみが左。rightBrace は左右を映す
            let (e, tip) = if kind == "leftBrace" { (x1, x0) } else { (x0, x1) };
            format!(
                r#"<path d="M{e:.1},{y0:.1} Q{cx:.1},{y0:.1} {cx:.1},{:.1} L{cx:.1},{:.1} Q{cx:.1},{cy:.1} {tip:.1},{cy:.1} Q{cx:.1},{cy:.1} {cx:.1},{:.1} L{cx:.1},{:.1} Q{cx:.1},{y1:.1} {e:.1},{y1:.1}" {style} fill-opacity="0"/>"#,
                y0 + r,
                cy - r,
                cy + r,
                y1 - r
            )
        }
        // ---- 吹き出し ----
        "wedgeRectCallout" => {
            let b = y1 - h * 0.22; // 本体の下辺
            format!(
                r#"<path d="M{x0:.1},{y0:.1} L{x1:.1},{y0:.1} L{x1:.1},{b:.1} L{:.1},{b:.1} L{:.1},{y1:.1} L{:.1},{b:.1} L{x0:.1},{b:.1} Z" {style}/>"#,
                x0 + w * 0.42,
                x0 + w * 0.18,
                x0 + w * 0.30
            )
        }
        "wedgeEllipseCallout" => {
            // **楕円と尻尾を1本の輪郭で描く。** 別々に描くと継ぎ目の線が
            // 吹き出しの中を横切る(実機の絵で見えた)
            let (rx, ry) = (w / 2.0, h * 0.39);
            let ec = y0 + ry;
            let at = |deg: f32| {
                let a = deg.to_radians();
                (cx + a.cos() * rx, ec + a.sin() * ry)
            };
            // 下側の左寄りに口を開ける(y は下向きなので 90 度が真下)
            let (p1x, p1y) = at(100.0);
            let (p2x, p2y) = at(140.0);
            format!(
                r#"<path d="M{p1x:.1},{p1y:.1} A{rx:.1},{ry:.1} 0 1 0 {p2x:.1},{p2y:.1} L{:.1},{y1:.1} Z" {style}/>"#,
                x0 + w * 0.18
            )
        }
        _ => return None,
    };
    Some(s)
}

/// 形を**点の列**にする。紙(PDF)も画面(SVG)もこれで描く。
///
/// 一番の出どころは OOXML の定義データ(187種。[`crate::spec_polys`] —
/// 調整値も効く)。定義に無い名前だけ、手書きの作図([`preset_svg`])を
/// 読んで同じ形に落とす。表を2つ持つと「画面では星、紙では四角」に
/// 割れるので、形の知識はこの2段のどちらか1箇所にだけ置く。
pub fn preset_pts_adj(
    kind: &str,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    adj: &[(String, f32)],
) -> Option<Vec<crate::Poly>> {
    if let Some(polys) = crate::spec_polys(kind, x0, y0, x1, y1, adj) {
        return Some(polys);
    }
    let subs = hand_pts(kind, x0, y0, x1, y1)?;
    Some(
        subs.into_iter()
            .map(|(pts, closed)| crate::Poly { pts, closed, fill: closed, shade: 0.0, stroke: true, joined: false })
            .collect(),
    )
}

/// 調整値なしの入り口(試験と、調整値を持たない呼び手のため)
pub fn preset_pts(
    kind: &str,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
) -> Option<Vec<crate::Poly>> {
    preset_pts_adj(kind, x0, y0, x1, y1, &[])
}

/// [`preset_svg`] の作図(polygon / rect / ellipse / path)を読んで
/// 点の列にする。[`preset_pts_adj`] の下請け — 定義データに無い
/// 名前だけがここへ来る
fn hand_pts(
    kind: &str,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
) -> Option<Vec<(Vec<(f32, f32)>, bool)>> {
    let svg = preset_svg(kind, x0, y0, x1, y1, "")?;
    let num = |el: &str, name: &str| -> Option<f32> {
        let pat = format!("{name}=\"");
        let i = el.find(&pat)? + pat.len();
        let e = el[i..].find('"')? + i;
        el[i..e].parse().ok()
    };
    let text = |el: &str, name: &str| -> Option<String> {
        let pat = format!("{name}=\"");
        let i = el.find(&pat)? + pat.len();
        let e = el[i..].find('"')? + i;
        Some(el[i..e].to_string())
    };
    let mut out: Vec<(Vec<(f32, f32)>, bool)> = Vec::new();
    let mut rest = svg.as_str();
    while let Some(i) = rest.find('<') {
        let Some(e) = rest[i..].find("/>") else { break };
        let el = &rest[i..i + e + 2];
        if el.starts_with("<polygon") {
            let pts: Vec<(f32, f32)> = text(el, "points")
                .map(|v| {
                    v.split_whitespace()
                        .filter_map(|p| {
                            let (a, b) = p.split_once(',')?;
                            Some((a.parse().ok()?, b.parse().ok()?))
                        })
                        .collect()
                })
                .unwrap_or_default();
            out.push((pts, true));
        } else if el.starts_with("<rect") {
            let (rx, ry) = (num(el, "x").unwrap_or(0.0), num(el, "y").unwrap_or(0.0));
            let (rw, rh) = (
                num(el, "width").unwrap_or(0.0),
                num(el, "height").unwrap_or(0.0),
            );
            let r = num(el, "rx").unwrap_or(0.0).min(rw / 2.0).min(rh / 2.0);
            if r > 0.01 {
                // 角ごとに4分の1円を6辺で(紙の角丸と同じ刻み)。
                // SVG は y が下向きなので、右下 → 左下 → 左上 → 右上
                let corner = |cx: f32, cy: f32, from_angle: f32| {
                    (0..=6).map(move |i| {
                        let t = from_angle + i as f32 / 6.0 * std::f32::consts::FRAC_PI_2;
                        (cx + r * t.cos(), cy + r * t.sin())
                    })
                };
                let pts: Vec<(f32, f32)> = corner(rx + rw - r, ry + rh - r, 0.0)
                    .chain(corner(rx + r, ry + rh - r, std::f32::consts::FRAC_PI_2))
                    .chain(corner(rx + r, ry + r, std::f32::consts::PI))
                    .chain(corner(rx + rw - r, ry + r, std::f32::consts::PI * 1.5))
                    .collect();
                out.push((pts, true));
            } else {
                out.push((
                    vec![(rx, ry), (rx + rw, ry), (rx + rw, ry + rh), (rx, ry + rh)],
                    true,
                ));
            }
        } else if el.starts_with("<ellipse") {
            let (cx, cy) = (num(el, "cx").unwrap_or(0.0), num(el, "cy").unwrap_or(0.0));
            let (rx, ry) = (num(el, "rx").unwrap_or(0.0), num(el, "ry").unwrap_or(0.0));
            let pts: Vec<(f32, f32)> = (0..96)
                .map(|i| {
                    let t = i as f32 / 96.0 * std::f32::consts::TAU;
                    (cx + rx * t.cos(), cy + ry * t.sin())
                })
                .collect();
            out.push((pts, true));
        } else if el.starts_with("<path") {
            if let Some(d) = text(el, "d") {
                out.append(&mut path_pts(&d));
            }
        } else if el.starts_with("<line") {
            let p = |n| num(el, n).unwrap_or(0.0);
            out.push((vec![(p("x1"), p("y1")), (p("x2"), p("y2"))], false));
        }
        rest = &rest[i + e + 2..];
    }
    (!out.is_empty()).then_some(out)
}

/// SVG の小道(`d="M… L… Q… A… Z"`)を点の列に。[`preset_pts`] の下請け
fn path_pts(d: &str) -> Vec<(Vec<(f32, f32)>, bool)> {
    // 字句: 命令1字と数の列に割る
    let mut tokens: Vec<String> = Vec::new();
    let mut tok = String::new();
    for ch in d.chars() {
        if ch.is_ascii_alphabetic() {
            if !tok.is_empty() {
                tokens.push(std::mem::take(&mut tok));
            }
            tokens.push(ch.to_string());
        } else if ch == ',' || ch == ' ' {
            if !tok.is_empty() {
                tokens.push(std::mem::take(&mut tok));
            }
        } else {
            tok.push(ch);
        }
    }
    if !tok.is_empty() {
        tokens.push(tok);
    }
    let mut out: Vec<(Vec<(f32, f32)>, bool)> = Vec::new();
    let mut cur: Vec<(f32, f32)> = Vec::new();
    let mut i = 0;
    let take = |i: &mut usize| -> f32 {
        let v = tokens.get(*i).and_then(|t| t.parse().ok()).unwrap_or(0.0);
        *i += 1;
        v
    };
    while i < tokens.len() {
        match tokens[i].as_str() {
            "M" => {
                i += 1;
                if cur.len() > 1 {
                    out.push((std::mem::take(&mut cur), false));
                } else {
                    cur.clear();
                }
                let (x, y) = (take(&mut i), take(&mut i));
                cur.push((x, y));
            }
            "L" => {
                i += 1;
                let (x, y) = (take(&mut i), take(&mut i));
                cur.push((x, y));
            }
            "Q" => {
                i += 1;
                let (cx, cy) = (take(&mut i), take(&mut i));
                let (x, y) = (take(&mut i), take(&mut i));
                let p0 = *cur.last().unwrap_or(&(cx, cy));
                for k in 1..=12 {
                    let t = k as f32 / 12.0;
                    let u = 1.0 - t;
                    cur.push((
                        u * u * p0.0 + 2.0 * u * t * cx + t * t * x,
                        u * u * p0.1 + 2.0 * u * t * cy + t * t * y,
                    ));
                }
            }
            "A" => {
                i += 1;
                let (rx, ry) = (take(&mut i), take(&mut i));
                let _rot = take(&mut i);
                let laf = take(&mut i) != 0.0;
                let sf = take(&mut i) != 0.0;
                let (x, y) = (take(&mut i), take(&mut i));
                let p0 = *cur.last().unwrap_or(&(x, y));
                arc_pts(p0, rx, ry, laf, sf, (x, y), &mut cur);
            }
            "Z" | "z" => {
                i += 1;
                if cur.len() > 1 {
                    out.push((std::mem::take(&mut cur), true));
                } else {
                    cur.clear();
                }
            }
            _ => i += 1,
        }
    }
    if cur.len() > 1 {
        out.push((cur, false));
    }
    out
}

/// SVG の弧(回転 0)を点で刻む。[`path_pts`] の下請け
fn arc_pts(
    p0: (f32, f32),
    rx: f32,
    ry: f32,
    laf: bool,
    sf: bool,
    p1: (f32, f32),
    cur: &mut Vec<(f32, f32)>,
) {
    let (mut rx, mut ry) = (rx.abs().max(1e-3), ry.abs().max(1e-3));
    let (dx, dy) = ((p0.0 - p1.0) / 2.0, (p0.1 - p1.1) / 2.0);
    // 端2点が半径より遠ければ、届くまで半径を広げる(SVG の決まり)
    let lam = dx * dx / (rx * rx) + dy * dy / (ry * ry);
    if lam > 1.0 {
        let s = lam.sqrt();
        rx *= s;
        ry *= s;
    }
    let num = (rx * rx * ry * ry - rx * rx * dy * dy - ry * ry * dx * dx).max(0.0);
    let den = (rx * rx * dy * dy + ry * ry * dx * dx).max(1e-9);
    let mut c = (num / den).sqrt();
    if laf == sf {
        c = -c;
    }
    let (ccx, ccy) = (
        c * rx * dy / ry + (p0.0 + p1.0) / 2.0,
        -c * ry * dx / rx + (p0.1 + p1.1) / 2.0,
    );
    let ang = |p: (f32, f32)| ((p.1 - ccy) / ry).atan2((p.0 - ccx) / rx);
    let (t1, t2) = (ang(p0), ang(p1));
    let mut dt = t2 - t1;
    if sf && dt < 0.0 {
        dt += std::f32::consts::TAU;
    }
    if !sf && dt > 0.0 {
        dt -= std::f32::consts::TAU;
    }
    // (96 pieces for a whole turn)
    let n = ((dt.abs() / std::f32::consts::TAU * 96.0).ceil() as usize).max(24);
    for k in 1..=n {
        let t = t1 + dt * k as f32 / n as f32;
        cur.push((ccx + rx * t.cos(), ccy + ry * t.sin()));
    }
}

/// The cells of a chart series (`c:numRef` / `c:strRef`): the reference as the
/// formula `'Sheet'!$B$2:$B$7` and the values it had when the chart was made
/// (`c:numCache` / `c:strCache`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ChartData {
    pub f: String,
    /// true: numbers (`c:numRef`); false: text (`c:strRef`)
    pub numeric: bool,
    /// One entry per cell; `None` is a blank cell
    pub cache: Vec<Option<String>>,
    /// `c:formatCode` of a numeric cache (General when `None`)
    pub fmt: Option<String>,
}

/// One series of a chart (ECMA-376 21.2.2.168 `ser`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ChartSeries {
    /// The cell holding the name of the series
    pub title: Option<ChartData>,
    /// The name as a literal when it is not in a cell
    pub title_text: Option<String>,
    /// Categories (bar, line, area, pie, radar, stock, surface)
    pub cat: Option<ChartData>,
    /// Values (all but scatter and bubble: the y values)
    pub val: Option<ChartData>,
    /// x values (scatter and bubble)
    pub x: Option<ChartData>,
    /// Bubble sizes
    pub size: Option<ChartData>,
}

/// A chart as the xlsx writer saves it (`xl/charts/chartN.xml`, ECMA-376 21.2).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ChartSpec {
    /// bar, line, area, pie, doughnut, scatter, bubble, radar, stock, surface
    pub kind: String,
    /// `col` or `bar` (21.2.3.3 `barDir`)
    pub bar_dir: String,
    /// clustered, stacked, percentStacked or standard (21.2.3.17 `grouping`)
    pub grouping: String,
    pub title: Option<String>,
    pub x_title: Option<String>,
    pub y_title: Option<String>,
    /// `legendPos`: r, l, t, b or tr. `None` writes no legend
    pub legend: Option<String>,
    /// `c:style` 1..48
    pub style: Option<u32>,
    /// Hole of a doughnut, in percent
    pub hole_size: u32,
    pub series: Vec<ChartSeries>,
}

/// シートに浮かぶ画像。左上をセルに留める(xlsx の oneCellAnchor)。
#[derive(Debug, Clone)]
pub struct SheetImage {
    /// How the picture is cut, turned and printed
    pub look: PictureLook,
    /// 左上を留めるセル
    pub at: Pos,
    /// アンカーのセルからのずらし(px)。移動でセルに収まらない分を持つ
    pub dx_px: f32,
    pub dy_px: f32,
    /// 画面での大きさ(px)。xlsx の EMU とは 9525 EMU = 1px で換算
    pub width_px: f32,
    pub height_px: f32,
    /// 絵の実体(PNG / JPEG)
    pub data: Vec<u8>,
    /// Place in the drawing's stacking order: the position of the anchor in
    /// the drawing part, the first at the bottom (ECMA-376 Part 1 §20.5.2.35:
    /// wsDr acts like spTree, §19.3.1.45: lexical order is z-order). Objects
    /// made in the app keep 0 and are drawn after the ones read
    pub z: u32,
    /// The path a `.sheet.adoc` names the picture by (`[.images]`), as written there, from
    /// the folder of the workbook. Empty for a picture that has no file name yet: a save as
    /// `.sheet.adoc` gives it one. When `data` is empty the file could not be read; the path
    /// is written back and no other format gets the picture
    pub file: String,
}

/// How a picture on a sheet is cut, turned and printed
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PictureLook {
    /// Degrees clockwise about the middle of its box (`a:xfrm@rot`, ECMA-376 20.1.7.6)
    pub rot: f32,
    pub flip_h: bool,
    pub flip_v: bool,
    /// The parts of the picture cut off at the left, top, right and bottom, of its size
    /// (`a:srcRect`, 20.1.8.55)
    pub crop: [f32; 4],
    /// It stands on the screen alone (`clientData@fPrintsWithSheet="0"`, 20.5.2.3)
    pub no_print: bool,
}

impl PictureLook {
    /// Neither cut nor turned
    pub fn is_whole(&self) -> bool {
        self.rot == 0.0 && !self.flip_h && !self.flip_v && self.crop == [0.0; 4]
    }

    /// The box of the whole picture, of which `(x, y, w, h)` shows the part that is not cut off
    pub fn whole_box(&self, (x, y, w, h): (f32, f32, f32, f32)) -> (f32, f32, f32, f32) {
        let [l, t, r, b] = self.crop;
        let (w0, h0) = (w / (1.0 - l - r).max(0.01), h / (1.0 - t - b).max(0.01));
        (x - l * w0, y - t * h0, w0, h0)
    }
}

/// シナリオ(入力セルの組に名前を付けて、切り替えて比べる)。
///
/// 「単価を 100 にしたとき」「120 にしたとき」を名前で持っておき、押すと
/// その値をセルに書き戻します。**書き戻すだけ**で、式や書式は触りません。
///
/// 値は**打った姿の字**で持ちます。xlsx の `inputCells` も字なので、
/// そのまま往復します。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Scenario {
    pub name: String,
    /// 入力セルとその値。並びは xlsx に出てきた順
    pub cells: Vec<(Pos, String)>,
    /// 覚え書き(xlsx の comment)。空なら書きません
    pub comment: String,
}

/// データの入力規則(list だけ)。「この範囲は、この候補から選ぶ」。
///
/// `formula` は xlsx の formula1 の**原文**で持つ — `"甲,乙,丙"`(引用符つきの
/// 直書き)か `$D$2:$D$5`(同じシートの範囲参照)。候補は使うときに解決する
/// (範囲参照の中身が変われば候補も変わる — 原文を持てば追従できる)。
#[derive(Debug, Clone, PartialEq)]
pub struct Validation {
    pub range: (Pos, Pos),
    /// list の候補(直書き `"a,b"` か範囲参照)。他の種類では formula1
    pub formula: String,
    /// 種類。xlsx の type をそのまま持つ: "list" / "whole"(整数)/
    /// "decimal" / "textLength" / "date" / "time" / "custom" / ""(文言だけ)。
    /// 知らない種類も**落とさず持ち越す**(判定は分かるものだけ)
    pub kind: String,
    /// 比較(xlsx の operator)。between / notBetween / equal / notEqual /
    /// greaterThan / lessThan / greaterThanOrEqual / lessThanOrEqual
    pub op: String,
    /// formula2(between / notBetween の右端)
    pub formula2: String,
    /// 入力メッセージ(題, 本文)。セルに乗ると出す
    pub input_msg: Option<(String, String)>,
    /// エラーの文言(様式 "stop"/"warning"/"information", 題, 本文)。
    /// stop は堰き止める、warning/information は通すが言う
    pub error_msg: Option<(String, String, String)>,
    /// 空白を無視(xlsx の allowBlank)。false なら空にするのも堰き止める
    pub allow_blank: bool,
    /// セルの ▾ を出さない(xlsx の showDropDown="1" — 名前と逆で「隠す」)
    pub hide_arrow: bool,
}

impl Validation {
    /// リストの規則(従来の形)
    pub fn list(range: (Pos, Pos), formula: String) -> Validation {
        Validation {
            range,
            formula,
            kind: "list".into(),
            op: String::new(),
            formula2: String::new(),
            input_msg: None,
            error_msg: None,
            allow_blank: true,
            hide_arrow: false,
        }
    }

    pub fn contains(&self, p: Pos) -> bool {
        let (a, b) = self.range;
        (a.row..=b.row).contains(&p.row) && (a.col..=b.col).contains(&p.col)
    }

    /// 打った文字が規則に合うか。**判定できない規則は堰き止めない**
    /// (date/time/custom、数でない式 — 読めない規則で入力を止めない方針)
    pub fn passes(&self, sheet: &Sheet, text: &str) -> bool {
        match self.kind.as_str() {
            "list" => {
                let opts = self.options(sheet);
                opts.is_empty() || opts.iter().any(|o| o == text)
            }
            "whole" | "decimal" => {
                // 規則の式が数として読めない(セル参照など)なら判定できない —
                // 文字を打っても堰き止めない(読めない規則で入力を止めない方針)
                if !self.judgeable() {
                    return true;
                }
                let Ok(x) = text.replace(',', "").parse::<f64>() else {
                    return false; // 数の規則に数でないものは合わない
                };
                if self.kind == "whole" && x.fract() != 0.0 {
                    return false;
                }
                self.op_passes(x).unwrap_or(true)
            }
            "textLength" => {
                let n = text.chars().count() as f64;
                self.op_passes(n).unwrap_or(true)
            }
            _ => true,
        }
    }

    /// この規則は判定できるか(比較が分かり、式が数として読めるか)
    fn judgeable(&self) -> bool {
        let f1 = self.formula.trim().parse::<f64>().is_ok();
        match self.op.as_str() {
            "between" | "" | "notBetween" => {
                f1 && self.formula2.trim().parse::<f64>().is_ok()
            }
            "equal" | "notEqual" | "greaterThan" | "lessThan"
            | "greaterThanOrEqual" | "lessThanOrEqual" => f1,
            _ => false,
        }
    }

    /// 比較そのもの。式が数として読めなければ None(判定できない)
    fn op_passes(&self, x: f64) -> Option<bool> {
        let f1: f64 = self.formula.trim().parse().ok()?;
        Some(match self.op.as_str() {
            "between" | "" => {
                let f2: f64 = self.formula2.trim().parse().ok()?;
                (f1..=f2).contains(&x)
            }
            "notBetween" => {
                let f2: f64 = self.formula2.trim().parse().ok()?;
                !(f1..=f2).contains(&x)
            }
            "equal" => x == f1,
            "notEqual" => x != f1,
            "greaterThan" => x > f1,
            "lessThan" => x < f1,
            "greaterThanOrEqual" => x >= f1,
            "lessThanOrEqual" => x <= f1,
            _ => return None,
        })
    }

    /// 規則の言い直し(エラーの既定の文言に使う)。例: 「1 から 100 の整数」
    pub fn describe(&self) -> String {
        let noun = match self.kind.as_str() {
            // FIXME(2026-08-26): **ここはエンジンの中で日本語の文を組んで
            // います。** 画面に出る文なので、本来は calc 側で ui::tf! を
            // 通して組むべきです。移すまでは日本語のままにします —
            // 英語にすると「1 から 100 の Whole number」になります
            "whole" => "整数",
            "decimal" => "数",
            "textLength" => "文字数",
            _ => return String::new(),
        };
        let (f1, f2) = (self.formula.trim(), self.formula2.trim());
        match self.op.as_str() {
            "between" | "" => format!("{f1} から {f2} の{noun}"),
            "notBetween" => format!("{f1} から {f2} の外の{noun}"),
            "equal" => format!("{f1} に等しい{noun}"),
            "notEqual" => format!("{f1} 以外の{noun}"),
            "greaterThan" => format!("{f1} より大きい{noun}"),
            "lessThan" => format!("{f1} より小さい{noun}"),
            "greaterThanOrEqual" => format!("{f1} 以上の{noun}"),
            "lessThanOrEqual" => format!("{f1} 以下の{noun}"),
            _ => noun.to_string(),
        }
    }

    /// 候補の一覧。直書きは `,` で割り、範囲参照はそのシートの値を集める。
    /// 解決できない参照(別のシート等)は空 — 空の候補は「制限なし」と扱うこと
    /// (読めない規則で入力を堰き止めない)。
    pub fn options(&self, sheet: &Sheet) -> Vec<String> {
        let f = self.formula.trim();
        if let Some(inner) = f.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
            return inner
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
        }
        // 範囲参照。$ は絶対参照の印なので剥がして読む
        let clean: String = f.chars().filter(|c| *c != '$').collect();
        let (a, b) = match clean.split_once(':') {
            Some((x, y)) => match (Pos::parse(x), Pos::parse(y)) {
                (Some(a), Some(b)) => (a, b),
                _ => return Vec::new(),
            },
            None => match Pos::parse(&clean) {
                Some(p) => (p, p),
                None => return Vec::new(),
            },
        };
        let mut out = Vec::new();
        for r in a.row..=b.row {
            for c in a.col..=b.col {
                if let Some(cell) = sheet.cells.get(&Pos::new(r, c)) {
                    let v = cell.value.display();
                    if !v.is_empty() && !out.contains(&v) {
                        out.push(v);
                    }
                }
            }
        }
        out
    }
}

/// 条件付き書式が当たったときの見た目(xlsx の `dxf`)。
///
/// **色と塗りだけではない。** dxf は太字・斜体・下線・取り消し線も持てる。
/// 前は色と塗りしか読んでおらず、Excel で「赤字・太字」にした規則が
/// **規則は残ったまま太字と文字色だけ落ちて**開いていた
/// (2026-08-10 pyoffice セッションの報告。`/mnt/hdd2/officework/xlsx-corpus/make_cond.xlsx`)。
/// 規則が消えるより気付きにくい壊れ方で、画面では「条件付き書式が効いて
/// いるのに赤くならない」と出る。
///
/// 飾りが `Option<bool>` なのは **dxf が三択だから** — 書いていない
/// (触らない)・`<b/>`(太字にする)・`<b val="0"/>`(太字を外す)。
/// `bool` に潰すと「触らない」と「外す」の区別が消えて、
/// 元から太字のセルが規則に当たった途端に細くなる
#[derive(Debug, Clone, Default)]
pub struct CondLook {
    /// The colour of the text, RRGGBB
    pub color: Option<String>,
    /// The fill, RRGGBB
    pub fill: Option<String>,
    /// The theme colour and the tint x 1000 that `color` and `fill` were worked out from. Not part
    /// of the comparison
    pub color_theme: Option<(u8, i32)>,
    pub fill_theme: Option<(u8, i32)>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<bool>,
    pub strike: Option<bool>,
    /// The borders at the top, bottom, left and right; an edge that is off takes the line of the
    /// cell away
    pub edges: [Option<Edge>; 4],
    pub number_format: Option<String>,
    /// The pattern of the fill (`patternType`) and its colour; `fill` is then the ground
    pub hatch: Option<(String, String)>,
    /// What a data bar or an icon set holds besides its points. A rule of another kind has the
    /// default; the dxf of a file never holds it.
    pub opts: CondOpts,
    /// The number of the `dxf` of the file this look was read from. Not part of the
    /// comparison. A save points the rule at that `dxf` again when the look is as it was read,
    /// so what the model does not hold (alignment, theme colours of borders) stays
    pub src_dxf: Option<usize>,
}

impl PartialEq for CondLook {
    fn eq(&self, o: &Self) -> bool {
        self.color == o.color
            && self.fill == o.fill
            && self.bold == o.bold
            && self.italic == o.italic
            && self.underline == o.underline
            && self.strike == o.strike
            && self.edges == o.edges
            && self.number_format == o.number_format
            && self.hatch == o.hatch
            && self.opts == o.opts
    }
}

impl CondLook {
    /// 色も塗りも飾りも無い(= dxf を書く必要が無い)
    pub fn is_empty(&self) -> bool {
        self.dxf_part() == CondLook::default()
    }

    /// The look without the options of a bar or an icon set: what a dxf of a file can hold.
    pub fn dxf_part(&self) -> CondLook {
        CondLook { opts: CondOpts::default(), src_dxf: None, ..self.clone() }
    }
}

/// The options of a data bar or an icon set, kept as the file has them. Every field is false,
/// `None` or empty when it has its default of ECMA-376, so that `Default` is the plain rule.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CondOpts {
    /// `showValue="0"` of a `dataBar` or an `iconSet` (18.3.1.28, 18.3.1.49): the cell shows the
    /// bar or the icon alone, not its value
    pub hide_value: bool,
    /// `reverse="1"` of an `iconSet`: the icons stand in the opposite order
    pub reverse: bool,
    /// `percent="0"` of an `iconSet`. The file says the points are numbers; Excel decides by the
    /// type of each point (`cfvo`), so this is kept and not used
    pub not_percent: bool,
    /// `minLength` of a `dataBar` (default 10) and the `x14:dataBar` one (default 0), as a
    /// percentage of the cell's width
    pub min_len: Option<u32>,
    /// `maxLength` of a `dataBar` (default 90; `x14` default 100)
    pub max_len: Option<u32>,
    /// The `x14:dataBar` of an Excel 2010 data bar
    pub bar: Option<Box<BarExt>>,
    /// `stopIfTrue="1"` (18.3.1.10): no rule of lower priority is applied to a cell this one hits
    pub stop: bool,
    /// The GUID (`x14:id`) that names the Excel 2010 extension of the rule, when that extension
    /// is kept as it was read (`Sheet::cond_x14_raw`) and not as a `bar`
    pub x14_id: Option<String>,
    /// The icons of an icon set of one's own (`x14:cfIcon`): for each level the set and the number
    /// of the icon in it; the set `NoIcons` shows none
    pub icons: Vec<(String, u32)>,
    /// The rule stands only in the Excel 2010 extension of the sheet, with its `x14:dxf` as the
    /// file wrote it ("" when it has none)
    pub x14: Option<String>,
}

impl CondOpts {
    /// The share of the cell's width a bar takes at its lowest and its highest point
    pub fn bar_lens(&self) -> (f64, f64) {
        (self.min_len.unwrap_or(10) as f64 / 100.0, self.max_len.unwrap_or(90) as f64 / 100.0)
    }
}

/// The `x14:dataBar` of an `x14:cfRule` (the Excel 2010 extension described in MS-XLSX). The colours
/// are RRGGBB.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BarExt {
    /// `gradient="0"`: one colour, not fading to white
    pub solid: bool,
    /// `border="1"`, with the colour of `borderColor`
    pub border: bool,
    pub border_color: Option<String>,
    /// `negativeFillColor`
    pub neg_fill: Option<String>,
    /// `negativeBorderColor`
    pub neg_border_color: Option<String>,
    /// `negativeBarColorSameAsPositive="1"`
    pub neg_same_fill: bool,
    /// `negativeBarBorderColorSameAsPositive="0"` (the default is "1")
    pub neg_border_own: bool,
    /// `axisPosition`: "middle" or "none" (the default is "automatic")
    pub axis: Option<String>,
    pub axis_color: Option<String>,
    /// `direction`: "leftToRight" or "rightToLeft" (the default is "context")
    pub direction: Option<String>,
}

/// 条件付き書式の1本。「範囲の値が◯◯なら、この見た目」。
#[derive(Debug, Clone, PartialEq)]
pub struct CondRule {
    pub range: (Pos, Pos),
    pub kind: CondKind,
    /// 当たったときの見た目
    pub look: CondLook,
}

/// 規則の種類(第1版 2026-08-07 で拡張 — 前は数の比較だけ)。
/// データバー・カラースケール・アイコン・日付・数式は控え(読みで報告)
#[derive(Debug, Clone, PartialEq)]
pub enum CondKind {
    /// 数の比較(cellIs)
    Cmp(CondOp, f64),
    /// 間(小さい方, 大きい方, true=外側)
    Between(f64, f64, bool),
    /// 文字を含む(containsText)
    Text(String),
    /// 重複する値(true = 一意のほう)
    Dup(bool),
    /// 上位N(true = 下位)
    Top(u32, bool),
    /// 平均より上(true = 下)
    Avg(bool),
    /// データバー(棒の色 RRGGBB)。最小〜最大を棒の長さに
    Bar(String),
    /// カラースケール(最小色, 中間色, 最大色)。中間なしは2色
    Scale(String, Option<String>, String),
    /// アイコンセット(xlsx の iconSet 名。例 "3Arrows")
    Icons(String),
    /// The rules of Excel's "Highlight Cells Rules" and "Top/Bottom Rules" that have a type of
    /// their own in a file (ECMA-376 18.18.12 ST_CfType), apart from the ones above
    More(CondMore),
    /// 数式で指定(xlsx の `expression`)。真になったセルに書式が付く。
    /// 実物の帳票でいちばん多い条件付き書式 — `MOD(ROW(),2)=0` の縞。
    ///
    /// **持つのは範囲の左上を錨にした原文**(`=` は付けない。xlsx の
    /// `<formula>` と同じ形)。例えば範囲 C2:C11 の `LEN(C2)>3` は、
    /// C2 のことを書いた式として貯める。
    ///
    /// **評価する。** セルごとに左上からのずれだけ相対参照をずらし
    /// (`offset_refs`)、その位置で解く(`aux()` が範囲を1回だけ歩いて
    /// 当たりを控え、`hits()` はその控えを見る)。上の例なら C5 では
    /// `LEN(C5)>3` を解く。**`$` で固定した側は動かない** — `$D2="済"` の
    /// ような行まるごとの色分けが、これで意図どおりに効く。
    ///
    /// ずらすのは**解くときだけ**で、持っている原文は書き換えない。
    /// 保存はいつも原文をそのまま返すので、評価が外れても**ファイルは減らない**。
    Formula(String),
    /// A comparison with a value that is not a plain number (`cellIs` with `<formula>` such as
    /// `"✔"` or `$C$5`, ECMA-376 18.3.1.10 and 18.3.1.43). The formula is the text of the
    /// file, anchored at the top left of the range as in [`CondKind::Formula`]
    Cell(CondOp, String),
    /// A data bar or a colour scale whose end points are not the lowest and highest value
    /// (and for a three colour scale the middle is not the 50th percentile): the rule the
    /// `cfvo` elements of the file describe (ECMA-376 18.3.1.11). The first part is the
    /// `Bar` or the `Scale`, the list is the points in the file's order (two for a bar and a
    /// two colour scale, three for a three colour scale).
    Graded(Box<CondKind>, Vec<CondVo>),
}

/// How a point of a data bar or a colour scale is given (ECMA-376 18.18.13 ST_CfvoType).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CondVoKind {
    Min,
    Max,
    Num,
    Percent,
    Formula,
    Percentile,
}

impl CondVoKind {
    pub fn as_xlsx(self) -> &'static str {
        match self {
            CondVoKind::Min => "min",
            CondVoKind::Max => "max",
            CondVoKind::Num => "num",
            CondVoKind::Percent => "percent",
            CondVoKind::Formula => "formula",
            CondVoKind::Percentile => "percentile",
        }
    }
    pub fn from_xlsx(s: &str) -> Option<CondVoKind> {
        [
            CondVoKind::Min, CondVoKind::Max, CondVoKind::Num, CondVoKind::Percent,
            CondVoKind::Formula, CondVoKind::Percentile,
        ]
        .into_iter()
        .find(|k| k.as_xlsx() == s)
    }
}

/// One point (`cfvo`): its kind and the value text (a number, or a formula without `=`).
#[derive(Debug, Clone, PartialEq)]
pub struct CondVo {
    pub kind: CondVoKind,
    pub val: String,
    /// `gte` of the `cfvo` (ECMA-376 18.3.1.11): the point counts when the value is greater than
    /// or equal to it (the default); false when only a greater value counts. Only the icon
    /// sets use it.
    pub gte: bool,
}

impl CondVo {
    pub fn new(kind: CondVoKind, val: &str) -> CondVo {
        CondVo { kind, val: val.to_string(), gte: true }
    }
}

impl CondKind {
    /// The kind for a range whose top left cell lies `(dr, dc)` from the cell its formula was
    /// written for: the relative references move along
    pub fn moved(&self, dr: i64, dc: i64) -> CondKind {
        match self {
            CondKind::Formula(f) if (dr, dc) != (0, 0) => CondKind::Formula(offset_refs(f, dr, dc)),
            CondKind::Cell(op, f) if (dr, dc) != (0, 0) => CondKind::Cell(*op, offset_refs(f, dr, dc)),
            k => k.clone(),
        }
    }

    /// The `Bar`, `Scale` or `Icons` a rule draws with, also when it is wrapped in `Graded`.
    pub fn visual(&self) -> Option<&CondKind> {
        match self {
            CondKind::Bar(_) | CondKind::Scale(..) | CondKind::Icons(_) => Some(self),
            CondKind::Graded(b, _) => b.visual(),
            _ => None,
        }
    }

    /// The points a bar or a scale has when the file says nothing else.
    pub fn default_vos(&self) -> Vec<CondVo> {
        match self {
            CondKind::Scale(_, Some(_), _) => vec![
                CondVo::new(CondVoKind::Min, ""),
                CondVo::new(CondVoKind::Percentile, "50"),
                CondVo::new(CondVoKind::Max, ""),
            ],
            // An icon set divides the range evenly (Excel: 0, 33, 67 per cent for three icons)
            CondKind::Icons(name) => {
                let k = Self::icon_count(name);
                (0..k).map(|i| CondVo::new(CondVoKind::Percent, &((i * 100 + k / 2) / k).to_string())).collect()
            }
            _ => vec![CondVo::new(CondVoKind::Min, ""), CondVo::new(CondVoKind::Max, "")],
        }
    }

    /// The number of icons of an icon set, from the digit its name starts with ("3Arrows").
    pub fn icon_count(name: &str) -> u32 {
        name.chars().next().and_then(|c| c.to_digit(10)).unwrap_or(3).max(2)
    }

    /// Wraps a bar or a scale with its points; the plain kind when they are the defaults.
    pub fn with_vos(self, vos: Vec<CondVo>) -> CondKind {
        // The points of a bar or a scale come in a fixed number; an icon set keeps whatever
        // the file has, so that nothing of it is lost
        let keep_any = matches!(self, CondKind::Icons(_));
        if vos == self.default_vos() || (!keep_any && vos.len() != self.default_vos().len()) {
            self
        } else {
            CondKind::Graded(Box::new(self), vos)
        }
    }
}

/// `expression` を解くセル数の上限。式は1セルずつ字句解析から解くので、
/// 列まるごと(100万セル)を毎回の描画で回すわけにはいかない。
/// 超えた範囲は**当たり無し**にする(効かないのは見れば分かるが、
/// 見当違いの縞を自信たっぷりに描かれると気付けない)
pub(super) const COND_FORMULA_MAX: u64 = 20_000;

/// The time periods of a `timePeriod` rule (ECMA-376 18.18.82 ST_TimePeriod). A week runs
/// from Sunday to Saturday, as `WEEKDAY` counts it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CondPeriod {
    Today,
    Yesterday,
    Tomorrow,
    Last7Days,
    ThisWeek,
    LastWeek,
    NextWeek,
    ThisMonth,
    LastMonth,
    NextMonth,
}

impl CondPeriod {
    pub const ALL: [CondPeriod; 10] = [
        CondPeriod::Yesterday,
        CondPeriod::Today,
        CondPeriod::Tomorrow,
        CondPeriod::Last7Days,
        CondPeriod::LastWeek,
        CondPeriod::ThisWeek,
        CondPeriod::NextWeek,
        CondPeriod::LastMonth,
        CondPeriod::ThisMonth,
        CondPeriod::NextMonth,
    ];
    pub fn as_xlsx(self) -> &'static str {
        match self {
            CondPeriod::Today => "today",
            CondPeriod::Yesterday => "yesterday",
            CondPeriod::Tomorrow => "tomorrow",
            CondPeriod::Last7Days => "last7Days",
            CondPeriod::ThisWeek => "thisWeek",
            CondPeriod::LastWeek => "lastWeek",
            CondPeriod::NextWeek => "nextWeek",
            CondPeriod::ThisMonth => "thisMonth",
            CondPeriod::LastMonth => "lastMonth",
            CondPeriod::NextMonth => "nextMonth",
        }
    }
    pub fn from_xlsx(s: &str) -> Option<CondPeriod> {
        CondPeriod::ALL.into_iter().find(|p| p.as_xlsx() == s)
    }
    /// The formula Excel writes in the rule, for the cell `a1` at the top left of the range
    pub fn formula(self, a1: &str) -> String {
        match self {
            CondPeriod::Today => format!("FLOOR({a1},1)=TODAY()"),
            CondPeriod::Yesterday => format!("FLOOR({a1},1)=TODAY()-1"),
            CondPeriod::Tomorrow => format!("FLOOR({a1},1)=TODAY()+1"),
            CondPeriod::Last7Days => format!("AND(TODAY()-FLOOR({a1},1)<=6,FLOOR({a1},1)<=TODAY())"),
            CondPeriod::ThisWeek => format!("AND(TODAY()-ROUNDDOWN({a1},0)<=WEEKDAY(TODAY())-1,ROUNDDOWN({a1},0)-TODAY()<=7-WEEKDAY(TODAY()))"),
            CondPeriod::LastWeek => format!("AND(TODAY()-ROUNDDOWN({a1},0)>=(WEEKDAY(TODAY())),TODAY()-ROUNDDOWN({a1},0)<(WEEKDAY(TODAY())+7))"),
            CondPeriod::NextWeek => format!("AND(ROUNDDOWN({a1},0)-TODAY()>(7-WEEKDAY(TODAY())),ROUNDDOWN({a1},0)-TODAY()<(15-WEEKDAY(TODAY())))"),
            CondPeriod::ThisMonth => format!("AND(MONTH({a1})=MONTH(TODAY()),YEAR({a1})=YEAR(TODAY()))"),
            CondPeriod::LastMonth => format!("AND(MONTH({a1})=MONTH(EDATE(TODAY(),0-1)),YEAR({a1})=YEAR(EDATE(TODAY(),0-1)))"),
            CondPeriod::NextMonth => format!("AND(MONTH({a1})=MONTH(EDATE(TODAY(),0+1)),YEAR({a1})=YEAR(EDATE(TODAY(),0+1)))"),
        }
    }
    /// Whether the day `d` (a serial number) is in the period of the day `today`
    pub fn holds(self, d: i64, today: i64) -> bool {
        // Sunday is 1: the serial number 1 is a Sunday for WEEKDAY
        let week_start = today - (today - 1).rem_euclid(7);
        let month = |x: i64| {
            let (y, m, _) = crate::calc::funcs::civil_from_days(x - 25569);
            y * 12 + m - 1
        };
        match self {
            CondPeriod::Today => d == today,
            CondPeriod::Yesterday => d == today - 1,
            CondPeriod::Tomorrow => d == today + 1,
            CondPeriod::Last7Days => d <= today && today - d <= 6,
            CondPeriod::ThisWeek => d >= week_start && d <= week_start + 6,
            CondPeriod::LastWeek => d >= week_start - 7 && d < week_start,
            CondPeriod::NextWeek => d >= week_start + 7 && d <= week_start + 13,
            CondPeriod::ThisMonth => month(d) == month(today),
            CondPeriod::LastMonth => month(d) == month(today) - 1,
            CondPeriod::NextMonth => month(d) == month(today) + 1,
        }
    }
}

/// The rule types that came after the first ones (see [`CondKind::More`]).
#[derive(Debug, Clone, PartialEq)]
pub enum CondMore {
    /// `beginsWith`
    Begins(String),
    /// `endsWith`
    Ends(String),
    /// `notContainsText`
    NotContains(String),
    /// `containsBlanks` (true) or `notContainsBlanks`
    Blanks(bool),
    /// `containsErrors` (true) or `notContainsErrors`
    Errors(bool),
    /// `timePeriod`
    Period(CondPeriod),
    /// `top10` with `percent`: the top (or, `true`, bottom) percent of the values
    TopPercent(u32, bool),
    /// `aboveAverage` with `equalAverage` or `stdDev`: above (or `below`) the average, counting
    /// the average itself when `equal`, and `std` standard deviations away from it (0 to 3)
    AvgEx { below: bool, equal: bool, std: u8 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CondOp {
    Gt,
    Lt,
    Eq,
    Ge,
    Le,
    Ne,
}

impl CondOp {
    /// The operator as a formula writes it
    pub fn symbol(self) -> &'static str {
        match self {
            CondOp::Gt => ">",
            CondOp::Lt => "<",
            CondOp::Eq => "=",
            CondOp::Ge => ">=",
            CondOp::Le => "<=",
            CondOp::Ne => "<>",
        }
    }
    pub fn as_xlsx(self) -> &'static str {
        match self {
            CondOp::Gt => "greaterThan",
            CondOp::Lt => "lessThan",
            CondOp::Eq => "equal",
            CondOp::Ge => "greaterThanOrEqual",
            CondOp::Le => "lessThanOrEqual",
            CondOp::Ne => "notEqual",
        }
    }
    pub fn from_xlsx(s: &str) -> Option<CondOp> {
        match s {
            "greaterThan" => Some(CondOp::Gt),
            "lessThan" => Some(CondOp::Lt),
            "equal" => Some(CondOp::Eq),
            "greaterThanOrEqual" => Some(CondOp::Ge),
            "lessThanOrEqual" => Some(CondOp::Le),
            "notEqual" => Some(CondOp::Ne),
            _ => None,
        }
    }
}

/// 範囲ぐるみの規則(重複・上位N・平均)の下ごしらえ。
/// 描画の前に1回だけ作り、セルごとの判定はこれを見る(毎セル走査しない)
#[derive(Debug, Clone, Default)]
pub struct CondAux {
    pub avg: f64,
    /// The sample standard deviation of the numbers, for `AvgEx`
    pub std: f64,
    /// Today as a serial number (1900 system), for the time periods
    pub today: i64,
    pub cutoff: f64,
    pub dups: std::collections::HashSet<String>,
    /// 範囲の最小・最大(バー/スケール/アイコンの物差し)
    pub min: f64,
    pub max: f64,
    /// The values of the points of a `Graded` rule, in the order of the rule
    pub vo: Vec<f64>,
    /// 数式で指定(expression)が当たった位置。`hits()` には表が無いので、
    /// 式を解くのはここ(範囲を1回歩く)で済ませ、判定は引くだけにする
    pub hit: std::collections::HashSet<Pos>,
}

impl CondRule {
    /// What the rule needs to know of its whole range, for a sheet without its workbook: a formula
    /// that names another sheet does not hold ([`Book::cond_ready`])
    pub fn aux(&self, s: &Sheet) -> CondAux {
        self.aux_with(s, &|p, f| crate::calc::eval_once(s, p, f))
    }

    fn aux_with(&self, s: &Sheet, eval: &dyn Fn(Pos, &str) -> Value) -> CondAux {
        let mut aux = CondAux::default();
        let (a, b) = self.range;
        match &self.kind {
            CondKind::Bar(_) | CondKind::Scale(..) | CondKind::Icons(_) | CondKind::Graded(..) => {
                let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
                let mut xs: Vec<f64> = Vec::new();
                for r in a.row..=b.row {
                    for c in a.col..=b.col {
                        if let Value::Number(x) = s.value(Pos::new(r, c)) {
                            lo = lo.min(x);
                            hi = hi.max(x);
                            xs.push(x);
                        }
                    }
                }
                if lo.is_finite() {
                    aux.min = lo;
                    aux.max = hi;
                }
                if let CondKind::Graded(_, vos) = &self.kind {
                    xs.sort_by(|x, y| x.partial_cmp(y).unwrap_or(std::cmp::Ordering::Equal));
                    aux.vo = vos
                        .iter()
                        .map(|v| {
                            let num = v.val.trim().trim_start_matches('=').parse::<f64>().ok();
                            match v.kind {
                                CondVoKind::Min => aux.min,
                                CondVoKind::Max => aux.max,
                                // A number may be written as a reference or a formula too (`$D$5`)
                                CondVoKind::Num if num.is_some() => num.unwrap_or(aux.min),
                                CondVoKind::Percent => aux.min + (aux.max - aux.min) * num.unwrap_or(0.0).clamp(0.0, 100.0) / 100.0,
                                CondVoKind::Percentile => {
                                    // As PERCENTILE: linear between the two nearest values
                                    let q = num.unwrap_or(0.0).clamp(0.0, 100.0) / 100.0;
                                    if xs.is_empty() {
                                        0.0
                                    } else {
                                        let at = q * (xs.len() - 1) as f64;
                                        let (i, f) = (at.floor() as usize, at - at.floor());
                                        let j = (i + 1).min(xs.len() - 1);
                                        xs[i] + (xs[j] - xs[i]) * f
                                    }
                                }
                                CondVoKind::Num | CondVoKind::Formula => match eval(a, v.val.trim().trim_start_matches('=')) {
                                    Value::Number(n) => n,
                                    // The rule does not hold (Excel 16 draws no bar)
                                    _ => f64::NAN,
                                },
                            }
                        })
                        .collect();
                }
            }
            CondKind::Avg(_) => {
                let (mut sum, mut n) = (0.0, 0u32);
                for r in a.row..=b.row {
                    for c in a.col..=b.col {
                        if let Value::Number(x) = s.value(Pos::new(r, c)) {
                            sum += x;
                            n += 1;
                        }
                    }
                }
                aux.avg = if n > 0 { sum / n as f64 } else { 0.0 };
            }
            CondKind::Top(n, bottom) => {
                let mut xs: Vec<f64> = Vec::new();
                for r in a.row..=b.row {
                    for c in a.col..=b.col {
                        if let Value::Number(x) = s.value(Pos::new(r, c)) {
                            xs.push(x);
                        }
                    }
                }
                xs.sort_by(|x, y| x.partial_cmp(y).unwrap_or(std::cmp::Ordering::Equal));
                if *bottom {
                    xs.reverse();
                }
                // 上位N の足切り(N個に満たなければ全部)
                let i = xs.len().saturating_sub(*n as usize);
                aux.cutoff = xs.get(i).copied().unwrap_or(f64::NEG_INFINITY);
                if *bottom && !xs.is_empty() {
                    // 下位: 逆順で「上位N」を取ったのと同じ — 足切りは N 番目に小さい値
                    aux.cutoff = xs.get(i).copied().unwrap_or(f64::INFINITY);
                }
            }
            CondKind::More(m) => match m {
                CondMore::Period(_) => {
                    let secs = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_secs() as i64)
                        .unwrap_or(0);
                    let off = crate::tz::offset_secs(&crate::tz::calc_zone(), secs);
                    aux.today = (secs + off).div_euclid(86400) + 25569;
                }
                CondMore::AvgEx { .. } | CondMore::TopPercent(..) => {
                    let mut xs: Vec<f64> = Vec::new();
                    for r in a.row..=b.row {
                        for c in a.col..=b.col {
                            if let Value::Number(x) = s.value(Pos::new(r, c)) {
                                xs.push(x);
                            }
                        }
                    }
                    let n = xs.len();
                    if let CondMore::TopPercent(pct, bottom) = m {
                        xs.sort_by(|x, y| x.partial_cmp(y).unwrap_or(std::cmp::Ordering::Equal));
                        // Excel keeps floor(n * percent / 100) values, and at least one
                        let k = ((n as f64 * *pct as f64 / 100.0).floor() as usize).clamp(1, n.max(1));
                        aux.cutoff = if n == 0 {
                            f64::NAN
                        } else if *bottom {
                            xs[k - 1]
                        } else {
                            xs[n - k]
                        };
                    } else if n > 0 {
                        aux.avg = xs.iter().sum::<f64>() / n as f64;
                        aux.std = if n > 1 {
                            (xs.iter().map(|x| (x - aux.avg).powi(2)).sum::<f64>() / (n - 1) as f64).sqrt()
                        } else {
                            0.0
                        };
                    }
                }
                _ => {}
            },
            CondKind::Dup(_) => {
                let mut seen: std::collections::HashMap<String, u32> = Default::default();
                for r in a.row..=b.row {
                    for c in a.col..=b.col {
                        let v = s.value(Pos::new(r, c)).display();
                        if !v.is_empty() {
                            *seen.entry(v).or_insert(0) += 1;
                        }
                    }
                }
                aux.dups = seen.into_iter().filter(|(_, n)| *n >= 2).map(|(k, _)| k).collect();
            }
            CondKind::Formula(_) | CondKind::Cell(..) => {
                // A comparison is solved as the formula "top left cell <op> (operand)"
                let f = &match &self.kind {
                    CondKind::Formula(f) => f.clone(),
                    CondKind::Cell(op, v) => format!("{}{}({v})", a.a1(), op.symbol()),
                    _ => unreachable!(),
                };
                // 式は範囲の左上に錨がある。セルごとに左上からのずれだけ
                // 相対参照をずらして解く($ で固定した側は動かない)
                // 逆さまの範囲("B10:A1")でも引き算が回らないよう abs_diff で数える
                let cells =
                    (b.row.abs_diff(a.row) as u64 + 1) * (b.col.abs_diff(a.col) as u64 + 1);
                if f.trim().is_empty() || cells > COND_FORMULA_MAX {
                    return aux;
                }
                for r in a.row..=b.row {
                    for c in a.col..=b.col {
                        let p = Pos::new(r, c);
                        let moved =
                            offset_refs(f, (r - a.row) as i64, (c - a.col) as i64);
                        // 真(TRUE か 0 でない数)だけを当たりにする。
                        // 誤り・文字・空は当たらない側へ倒す — 解けなかった式で
                        // 書式を**付ける**より、付けないほうが害が小さい
                        let hit = match eval(p, &moved) {
                            Value::Bool(t) => t,
                            Value::Number(n) => n != 0.0,
                            _ => false,
                        };
                        if hit {
                            aux.hit.insert(p);
                        }
                    }
                }
            }
            _ => {}
        }
        aux
    }

    /// この位置のこの値に効くか(aux は同じ規則の下ごしらえ)
    pub fn hits(&self, p: Pos, v: &Value, aux: &CondAux) -> bool {
        let (a, b) = self.range;
        if !((a.row..=b.row).contains(&p.row) && (a.col..=b.col).contains(&p.col)) {
            return false;
        }
        match &self.kind {
            CondKind::Cmp(op, value) => {
                let Value::Number(n) = v else { return false };
                match op {
                    CondOp::Gt => *n > *value,
                    CondOp::Lt => *n < *value,
                    CondOp::Eq => (*n - *value).abs() < f64::EPSILON,
                    CondOp::Ge => *n >= *value,
                    CondOp::Le => *n <= *value,
                    CondOp::Ne => (*n - *value).abs() >= f64::EPSILON,
                }
            }
            CondKind::Between(lo, hi, out) => {
                let Value::Number(n) = v else { return false };
                let inside = *n >= *lo && *n <= *hi;
                inside != *out
            }
            // Upper and lower case are the same, as in the SEARCH that Excel writes for the rule
            CondKind::Text(t) => !t.is_empty() && v.display().to_lowercase().contains(&t.to_lowercase()),
            CondKind::Dup(unique) => {
                let d = v.display();
                if d.is_empty() {
                    return false;
                }
                aux.dups.contains(&d) != *unique
            }
            CondKind::Top(_, bottom) => {
                let Value::Number(n) = v else { return false };
                if *bottom { *n <= aux.cutoff } else { *n >= aux.cutoff }
            }
            CondKind::Avg(below) => {
                let Value::Number(n) = v else { return false };
                if *below { *n < aux.avg } else { *n > aux.avg }
            }
            CondKind::More(m) => match m {
                CondMore::Begins(t) => !t.is_empty() && v.display().to_lowercase().starts_with(&t.to_lowercase()),
                CondMore::Ends(t) => !t.is_empty() && v.display().to_lowercase().ends_with(&t.to_lowercase()),
                CondMore::NotContains(t) => !t.is_empty() && !v.display().to_lowercase().contains(&t.to_lowercase()),
                CondMore::Blanks(yes) => {
                    let blank = match v {
                        Value::Empty => true,
                        Value::Text(t) => t.trim().is_empty(),
                        _ => false,
                    };
                    blank == *yes
                }
                CondMore::Errors(yes) => matches!(v, Value::Error(_)) == *yes,
                CondMore::Period(per) => match v {
                    Value::Number(n) => per.holds(n.floor() as i64, aux.today),
                    _ => false,
                },
                CondMore::TopPercent(_, bottom) => {
                    let Value::Number(n) = v else { return false };
                    !aux.cutoff.is_nan() && if *bottom { *n <= aux.cutoff } else { *n >= aux.cutoff }
                }
                CondMore::AvgEx { below, equal, std } => {
                    let Value::Number(n) = v else { return false };
                    let edge = if *below { aux.avg - aux.std * *std as f64 } else { aux.avg + aux.std * *std as f64 };
                    match (*below, *equal) {
                        (false, false) => *n > edge,
                        (false, true) => *n >= edge,
                        (true, false) => *n < edge,
                        (true, true) => *n <= edge,
                    }
                }
            },
            // 数式で指定は aux() で解き終えている(ここに表が無いため)
            CondKind::Formula(_) | CondKind::Cell(..) => aux.hit.contains(&p),
            // バー/スケール/アイコンは「当たり外れ」ではなく物差し —
            // scalar() で 0〜1 を取り、描く側が形にする
            CondKind::Bar(_) | CondKind::Scale(..) | CondKind::Icons(_) | CondKind::Graded(..) => false,
        }
    }

    /// Whether the place lies in the range of the rule
    pub fn contains(&self, p: Pos) -> bool {
        let (a, b) = self.range;
        (a.row..=b.row).contains(&p.row) && (a.col..=b.col).contains(&p.col)
    }

    /// 範囲の中での位置(0=最小 〜 1=最大)。バー/スケール/アイコン用。
    /// 全部同じ値なら 1.0(Excel も満杯の棒を描く)
    pub fn scalar(&self, p: Pos, v: &Value, aux: &CondAux) -> Option<f64> {
        self.kind.visual()?;
        let (a, b) = self.range;
        if !((a.row..=b.row).contains(&p.row) && (a.col..=b.col).contains(&p.col)) {
            return None;
        }
        let Value::Number(n) = v else { return None };
        if let CondKind::Graded(base, vos) = &self.kind {
            if aux.vo.iter().any(|x| x.is_nan()) {
                return None;
            }
            if matches!(**base, CondKind::Icons(_)) {
                // The icon is the last point the value reaches (the first point is the lowest
                // icon); the level is handed on as a place between 0 and 1
                let k = aux.vo.len();
                if k < 2 {
                    return Some(0.0);
                }
                let level = (1..k)
                    .filter(|&i| {
                        let gte = vos.get(i).is_none_or(|v| v.gte);
                        if gte { *n >= aux.vo[i] } else { *n > aux.vo[i] }
                    })
                    .count();
                return Some(level as f64 / (k - 1) as f64);
            }
            // Between the first and last point; a middle point sits at 0.5
            let (lo, hi) = (aux.vo.first().copied().unwrap_or(aux.min), aux.vo.last().copied().unwrap_or(aux.max));
            if let (3, Some(mid)) = (aux.vo.len(), aux.vo.get(1).copied()) {
                let t = if *n <= mid {
                    if mid <= lo { 0.5 } else { 0.5 * (n - lo) / (mid - lo) }
                } else if hi <= mid {
                    1.0
                } else {
                    0.5 + 0.5 * (n - mid) / (hi - mid)
                };
                return Some(t.clamp(0.0, 1.0));
            }
            if hi <= lo {
                return Some(1.0);
            }
            return Some(((n - lo) / (hi - lo)).clamp(0.0, 1.0));
        }
        if aux.max <= aux.min {
            return Some(1.0);
        }
        Some(((n - aux.min) / (aux.max - aux.min)).clamp(0.0, 1.0))
    }

    /// カラースケールの色(0〜1 → RRGGBB)。2色は直線、3色は 0.5 で折り返し
    pub fn scale_color(&self, t: f64) -> Option<String> {
        let Some(CondKind::Scale(lo, mid, hi)) = self.kind.visual() else { return None };
        fn ch(s: &str, i: usize) -> f64 {
            u8::from_str_radix(s.get(i..i + 2).unwrap_or("00"), 16).unwrap_or(0) as f64
        }
        let lerp = |x: &str, y: &str, t: f64| -> String {
            format!(
                "{:02X}{:02X}{:02X}",
                (ch(x, 0) + (ch(y, 0) - ch(x, 0)) * t).round() as u8,
                (ch(x, 2) + (ch(y, 2) - ch(x, 2)) * t).round() as u8,
                (ch(x, 4) + (ch(y, 4) - ch(x, 4)) * t).round() as u8,
            )
        };
        Some(match mid {
            None => lerp(lo, hi, t),
            Some(m) if t < 0.5 => lerp(lo, m, t * 2.0),
            Some(m) => lerp(m, hi, (t - 0.5) * 2.0),
        })
    }
}

impl Sheet {
    pub fn new(name: &str) -> Sheet {
        Sheet { name: name.to_string(), ..Default::default() }
    }
    pub fn get(&self, p: Pos) -> Option<&Cell> {
        self.cells.get(&p)
    }
    /// Whether cells of the value 0 show it (`showZeros`, ECMA-376 18.3.1.87). Excel prints the sheet
    /// the same way
    pub fn shows_zeros(&self) -> bool {
        !self.view_extra.iter().any(|(k, v)| k == "showZeros" && matches!(v.as_str(), "0" | "false"))
    }

    /// Whether `v` is a zero that this sheet leaves out
    pub fn hides_zero(&self, v: &Value) -> bool {
        matches!(v, Value::Number(n) if *n == 0.0) && !self.shows_zeros()
    }

    /// The format a cell has that is not there: that of its row, else that of its column
    /// (`row_fmt`, `col_fmt`), else that of the sheet (`base_fmt`). Where a row and a column have
    /// one, the row's wins, as in Euro-Office
    pub fn line_fmt(&self, p: Pos) -> Option<&CellFormat> {
        self.row_fmt.get(&p.row).or_else(|| self.col_fmt.get(&p.col)).or(self.base_fmt.as_ref())
    }
    /// The cell at `p` as an edit starts from it: the cell, or a new empty one that has the
    /// format of its row or column
    pub fn cell_or_line(&self, p: Pos) -> Cell {
        match self.cells.get(&p) {
            Some(c) => c.clone(),
            None => Cell { fmt: self.line_fmt(p).cloned().unwrap_or_default(), ..Default::default() },
        }
    }
    pub fn value(&self, p: Pos) -> Value {
        if let Some(d) = &self.data {
            return d.sheet_value(p);
        }
        self.cells.get(&p).map(|c| c.value.clone()).unwrap_or(Value::Empty)
    }
    /// Put a cell.
    ///
    /// **A cell with no content and no format is not kept** (the map would
    /// grow for nothing). A cell with only borders is kept: a frame is
    /// meaningful on a form even without a value.
    ///
    /// On a large-table sheet the cell goes into the table instead (see
    /// [`Sheet::set_checked`]); what does not fit is dropped.
    pub fn set(&mut self, p: Pos, mut c: Cell) {
        if self.data.is_some() {
            let _ = self.set_checked(p, c);
            return;
        }
        let there = self.cells.contains_key(&p);
        if c.formula.is_none() && c.value.is_empty() && c.fmt.is_plain() {
            // An empty cell with no look is no cell, unless it is there and hides the look of
            // its row or column (Clear All on a coloured column)
            if there && (self.row_fmt.contains_key(&p.row) || self.col_fmt.contains_key(&p.col)) {
                c.fmt = self.base_fmt.clone().unwrap_or_default();
                self.cells.insert(p, c);
            } else {
                self.cells.remove(&p);
            }
        } else {
            // A new cell in a row or column that has a format takes it (Euro-Office: the row's,
            // else the column's)
            if !there && c.fmt.is_plain() {
                if let Some(f) = self.line_fmt(p) {
                    c.fmt = f.clone();
                }
            }
            self.cells.insert(p, c);
        }
    }
    /// 使われている範囲(行数, 列数)。空なら (0,0)。
    pub fn extent(&self) -> (u32, u32) {
        if let Some(d) = &self.data {
            return (d.rows() as u32 + 1, d.cols() as u32);
        }
        self.cells.keys().fold((0, 0), |(r, c), p| (r.max(p.row + 1), c.max(p.col + 1)))
    }

    /// **刷る範囲**(行数, 列数)。空なら (0,0)。
    ///
    /// [`extent`](Self::extent) は**セルが置かれている所**を返します。
    /// xlsx には値も飾りも無いセルが並んでいることがよくあり、それを
    /// 数えると紙が余分に増えます。国税庁の酒税の表では、12列のうち
    /// 中身があるのは9列で、80行のうち71行でした(2026-08-30)。
    ///
    /// **空でも罫線や塗りのあるセルは刷ります。** 表の枠の一部なので、
    /// 落とすと様式が欠けます。
    pub fn print_extent(&self) -> (u32, u32) {
        if let Some(d) = &self.data {
            return (d.rows() as u32 + 1, d.cols() as u32);
        }
        let look_at = |c: &Cell| {
            !matches!(c.value, Value::Empty)
                || c.formula.is_some()
                || c.fmt.borders != Borders::default()
                || c.fmt.fill.is_some()
        };
        let (rows, mut cols) = self
            .cells
            .iter()
            .filter(|(_, c)| look_at(c))
            .fold((0, 0), |(r, c), (p, _)| (r.max(p.row + 1), c.max(p.col + 1)));
        // **左の罫線しか無い列は、前の列の右端です**(2026-08-31)。
        // 表の右の縁を、隣の列の「左」として書いてある帳票が多く、その1列を
        // 数えると紙が1枚増えます(国税庁の酒税の表は5シート中4つがこの形)
        while cols > 0 {
            let c = cols - 1;
            let only_left = self.cells.iter().filter(|(p, _)| p.col == c).all(|(_, x)| {
                matches!(x.value, Value::Empty)
                    && x.formula.is_none()
                    && x.fmt.fill.is_none()
                    && !x.fmt.borders.top.on
                    && !x.fmt.borders.bottom.on
                    && !x.fmt.borders.right.on
            });
            if only_left {
                cols -= 1;
            } else {
                break;
            }
        }
        // A merge whose top-left cell is printed is printed whole: its text
        // and fill cover the merged area, though the other cells of it may
        // not be in the file
        let mut rows = rows;
        for (tl, br) in &self.merges {
            if self.cells.get(tl).is_some_and(look_at) {
                rows = rows.max(br.row + 1);
                cols = cols.max(br.col + 1);
            }
        }
        (rows, cols)
    }

    /// **見せる大きさ。** 次の4つの、いちばん大きい所:
    ///
    /// - `extent` — 中身のあるセル
    /// - `dim` — 原本の `<dimension>` の申告
    /// - `seen` — **`<c>` は置かれていたが、値も書式も無かった所**
    /// - セルは無いが高さ・幅・隠し・畳みを持つ行や列
    ///
    /// `extent` と分けてあるのは、`extent` が「中身のある範囲」として
    /// 38 箇所から使われているため。**あちらの意味は変えない。**
    ///
    /// なぜ大きいほうを採るか(2026-08-10 発注者確定): 申告だけを信じると、
    /// `A1` としか書かない手抜きな書き手のときに**中身のあるセルが範囲の外に
    /// 落ちる** — 値が消えるのは高さが消えるより重い。実際だけを見ると、
    /// 末尾の空行の高さや罫線だけの枠が届かず、帳票の見た目が変わる。
    /// 日銀の資金循環では 59 枚のシートで申告と実際が食い違っていた
    /// (最大で 30 行ぶん)。
    pub fn size(&self) -> (u32, u32) {
        let (mut r, mut c) = self.extent();
        for (dr, dc) in [self.dim, self.seen].into_iter().flatten() {
            r = r.max(dr);
            c = c.max(dc);
        }
        let rows = self
            .row_height
            .keys()
            .chain(self.row_hidden.iter())
            .chain(self.row_outline.keys());
        for k in rows {
            r = r.max(k + 1);
        }
        let cols = self
            .col_mm
            .keys()
            .chain(self.col_hidden.iter())
            .chain(self.col_outline.keys());
        for k in cols {
            c = c.max(k + 1);
        }
        (r, c)
    }
}

/// ピボットの指図。src の表を集計して dest に**その時の値**で置いたもの。
/// セルには値しか残らない — この指図があるから「更新」で置き直せる。
/// 更新は明示の操作のときだけ polars を回す(開く=再計算はしない)。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PivotDef {
    /// 元の表があるシートの名前(番号ではなく名前 — 並べ替えに耐える)
    pub sheet: String,
    pub src: (Pos, Pos),
    pub rows_sel: Vec<String>,
    pub cols_sel: Vec<String>,
    pub value: String,
    pub agg: String,
    /// 総計(行。列に広げていれば総計の列も)
    pub totals: bool,
    /// 小計(行の見出しが2つ以上のとき、1つ目の区切りごと)
    pub subtotals: bool,
    /// 空行(1つ目の区切りごとに1行空ける)
    pub blank_rows: bool,
    /// コンパクト形式(繰り返しの見出しを空欄に)。false = 表形式
    pub compact: bool,
    pub dest: Pos,
    /// 置いた広さ(行数, 列数)— 更新のとき前の面を消すため
    pub size: (u32, u32),
    /// 絞り込み: (見出し, 隠す値の列)。空 = 素通し。
    /// 見出しの ▼ から入切し、更新のたびに polars へ渡す
    pub hide: Vec<(String, Vec<String>)>,
    /// 見た目の組(""=青(既定) / "green" / "orange" / "grey")。置くときの帯の色
    pub style: String,
    /// **ピボットに連動する図の置き場**(ピボットグラフ。2026-08-22)。
    /// `None` = 図なし。入っていれば、ピボットを作り直すたびに同じ場所へ
    /// 描き直します。**図はピボットの写しなので、指図はここが持ちます**
    pub chart_at: Option<Pos>,
    /// The name (ピボットテーブル1, 2, …). It is used to refer to this pivot
    /// table in the panel title and in the status bar
    pub name: String,
    /// 値のフィルター: (比較 ">" ">=" "<" "<=" "=", しきい値)。
    /// 集計した後の行に掛ける(列に広げていれば行の総計で判定)
    pub vfilter: Option<(String, f64)>,
    /// グループ化: (見出し, 単位)。単位は 月/四半期/年/幅:N
    pub group_by: Vec<(String, String)>,
    /// 計算の種類(""=そのまま / "total"=総計に対する % / "running_total" / "difference"=前の行との差)。
    /// **累計と差は小計・総計を出さない** — 積み上げの途中に総計が挟まると
    /// 読み違えるため(効かせるときに totals/subtotals を落とす)
    pub show_as: String,
    /// 並べ替え(""=そのまま / "labels_z" / "labels_z_2" /
    /// "largest_value_first" / "smallest_value_first")。**小計・空行を出しているときは
    /// 掛けない** — 区切りの塊を崩してしまうので(2026-08-13)
    pub sort: String,
    /// The sheet of the source table when it is not the sheet the pivot table is on (empty:
    /// the same sheet)
    pub source: String,
    /// The table or defined name that gives the source (`worksheetSource/@name`; empty: a range)
    pub source_name: String,
    /// The name of the data field when a file or a caller gave one (empty: made from the
    /// aggregation and the value field)
    pub caption: String,
    /// `grandTotalCaption` when a file or a caller gave one (empty: the word of the language)
    pub grand_caption: String,
    /// The label of a subtotal line when a caller gave one, `{}` standing for the item (empty:
    /// the words of the language)
    pub subtotal_caption: String,
    /// What was placed in the cells, from which a save writes the cache and the layout
    pub snap: Option<std::sync::Arc<crate::pivot::Snapshot>>,
    /// The parts of the file, while the table has not been changed since it was read
    pub file: Option<std::sync::Arc<crate::pivot::PivotFile>>,
}

impl PivotDef {
    /// The sheet of the source table
    pub fn source_sheet(&self) -> &str {
        if self.source.is_empty() {
            &self.sheet
        } else {
            &self.source
        }
    }
}

/// ブックの情報(docProps/core.xml の主な欄)。読んで見せる。
/// 保存は原文持ち越しなので、開いたファイルの情報は保存で消えない。
#[derive(Debug, Clone, Default)]
pub struct BookProps {
    /// 著者。**`dc:creator` は1つの要素に `;` 区切りで何人でも入る**
    /// (Excel の慣習)。並びが意味を持つ(先頭が主著者)ので集合ではなく列。
    /// 読みで割り、書きで繋ぐ — 綴りの都合はここより外に出さない
    pub creators: Vec<String>,
    pub title: String,
    pub subject: String,
    pub keywords: String,
    pub description: String,
    /// カスタムプロパティ(docProps/custom.xml)。**core.xml とは別の部品** —
    /// 宣言(Content_Types)と関係(_rels/.rels)も要る。空なら部品ごと作らない
    pub custom: Vec<CustomProp>,
}

/// カスタムプロパティ1件(`docProps/custom.xml` の `<property>`)。
/// 名前は**ブックの中で一意**(Excel も重複を許さない)。
#[derive(Debug, Clone, PartialEq)]
pub struct CustomProp {
    pub name: String,
    pub value: CustomVal,
    /// 「内容にリンク」(`linkTarget` — 値の出どころが名前付き範囲)。
    /// こちらは**繋ぎ直さないが、外しもしない**。落とすと Excel で
    /// 繋がっていた札が黙って静かな値に変わる。画面では鎖の印を出す
    pub link: Option<String>,
}

/// カスタムプロパティの値。型は `vt:` の要素名で決まる。
#[derive(Debug, Clone, PartialEq)]
pub enum CustomVal {
    /// `vt:lpwstr` — 文字
    Text(String),
    /// `vt:r8` — 数
    Number(f64),
    /// `vt:filetime` — 日付。中身は `2026-08-13T00:00:00Z` の綴りのまま持つ
    /// (暦の計算はしない。往復で崩さないことが先)
    Date(String),
    /// `vt:bool` — はい・いいえ
    Bool(bool),
    /// **こちらが知らない型**(`vt:i4`・`vt:cy` など)。タグ名と中身をそのまま
    /// 持って保存で同じ要素を書き戻す。**黙って落とさない** —
    /// 画面では値だけ見せ、打ち直しはさせない
    Other(String, String),
}

/// 表オブジェクト(xlsx の table。範囲に名前と性質を付けたもの)。
/// **方針変更 2026-08-04(発注者)**: 前は「持たない」としていたが、
/// 範囲に変換・サイズ変更は表そのものが無いと成り立たないので持つことにした。
/// 見た目(帯・縞々)は書式として掛かる — 表を外しても書式は残る(Excel と同じ)
#[derive(Debug, Clone, PartialEq)]
pub struct TableDef {
    /// 表の名前(式から使える。空白は入れられない)
    pub name: String,
    /// **表の様式の名前**(`<tableStyleInfo name="TableStyleMedium2"/>`)。
    ///
    /// **`name` とは別物。** `name` は `Table1` のような式から使う識別子で、
    /// こちらは見た目の名前。混同すると、保存で他人の帳票の配色が変わる。
    ///
    /// `None` is a table made in officework: it is written as
    /// `TableStyleMedium2`, the style Excel gives a new table. An empty name
    /// is a table the file gives no style name: it is drawn without a style
    /// and written without a name, as Excel does (2026-10-16)
    pub style: Option<String>,
    /// 範囲(左上, 右下)。見出し行を含む
    pub a: Pos,
    pub b: Pos,
    /// 見出し行がある(1行目が見出し)
    pub header: bool,
    /// 合計行がある(最後の行が合計)
    pub totals: bool,
    pub banded_rows: bool,
    pub banded_cols: bool,
    pub first_col: bool,
    pub last_col: bool,
    /// 見出しに絞り込みのボタンを出す
    pub filter: bool,
    /// What the total row held when it was switched off, one entry per column: a formula
    /// (`=SUBTOTAL(…)`), a text or a number as typed, or nothing. Switching the row on again
    /// puts it back, so that what the file had (ECMA-376 18.5.1.3 `totalsRowFunction`,
    /// `totalsRowLabel`) is not replaced by the defaults. Empty = nothing was kept.
    pub total_keep: Vec<Option<String>>,
    /// The names of the columns of a table that has no header row (`header` is false), as the
    /// file gave them. Formulas refer to a column by this name (`Table[[#Totals],[Name]]`), and
    /// there are no header cells to take it from. Empty = none were given.
    pub col_names: Vec<String>,
    /// The style the file defines itself, when `style` is not a built-in one. It counts as long as
    /// `style` is its name
    pub own_style: Option<std::sync::Arc<crate::table_style::OwnStyle>>,
    /// The lines the table has over those of its style
    pub frame: Option<std::sync::Arc<crate::table_style::Frame>>,
}

impl Default for TableDef {
    fn default() -> Self {
        TableDef {
            name: "テーブル1".into(),
            style: None,
            a: Pos::new(0, 0),
            b: Pos::new(0, 0),
            header: true,
            totals: false,
            banded_rows: true,
            banded_cols: false,
            first_col: false,
            last_col: false,
            filter: true,
            total_keep: Vec::new(),
            own_style: None,
            frame: None,
            col_names: Vec::new(),
        }
    }
}

/// What a table of an xlsx holds that the model does not read, as the file wrote it: the
/// attributes of `table` (styles of the header, data and total rows, `totalsRowShown`), of each
/// `tableColumn` (`dataDxfId`, `dataCellStyle`) and its `calculatedColumnFormula`, the
/// `sortState` of the table, the buttons a filter hides, and the extension list. Values are
/// the text of the file (already escaped for XML). It is written back with the table.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TableKeep {
    /// Attributes of the `table` element that the writer does not make itself
    pub attrs: Vec<(String, String)>,
    /// For each column: its name (to find it again), its extra attributes and the XML of its
    /// children other than the total row's formula (`calculatedColumnFormula`, `xmlColumnPr`)
    pub cols: Vec<(String, Vec<(String, String)>, String)>,
    /// The `sortState` that is a child of `table`
    pub sort_state: String,
    /// `filterColumn` elements of the table's `autoFilter` that only set the button
    /// (`hiddenButton`, `showButton`)
    pub filter_buttons: String,
    /// The `extLst` of the table
    pub ext: String,
}

/// What a custom filter condition compares the cell with (xlsx `customFilter@operator`,
/// ods `table:operator`). The text kinds are `*`-patterns in xlsx.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterOp {
    Eq,
    Ne,
    Gt,
    Ge,
    Lt,
    Le,
    Begins,
    NotBegins,
    Ends,
    NotEnds,
    Contains,
    NotContains,
}

/// One column's filter of an AutoFilter (ECMA-376 18.3.2.7 `filterColumn`).
#[derive(Debug, Clone, PartialEq)]
pub enum FilterCrit {
    /// The values the check list keeps (`filters`/`filter`); `blank` keeps the empty cells
    Values { shown: Vec<String>, blank: bool },
    /// One or two conditions joined by and / or (`customFilters`)
    Custom { a: (FilterOp, String), b: Option<(FilterOp, String)>, and: bool },
    /// The highest or lowest `count` values, or percent of the rows (`top10`)
    Top10 { top: bool, count: u32, percent: bool },
    /// Above or below the average (`dynamicFilter` aboveAverage / belowAverage)
    Average { above: bool },
    /// Cells of one fill colour, or font colour when `font`; `None` is "no colour" (`colorFilter`)
    Color { font: bool, rgb: Option<String> },
}

/// A filter of one column.
#[derive(Debug, Clone, PartialEq)]
pub struct FilterCol {
    /// Absolute column number
    pub col: u32,
    pub crit: FilterCrit,
}

/// One key of a sort (`sortCondition`).
#[derive(Debug, Clone, PartialEq)]
pub struct SortKey {
    /// Absolute column (row, when the sort goes left to right)
    pub index: u32,
    pub desc: bool,
}

/// The last sort of a range (ECMA-376 18.3.1.92 `sortState`).
#[derive(Debug, Clone, PartialEq)]
pub struct SortState {
    pub a: Pos,
    pub b: Pos,
    pub keys: Vec<SortKey>,
    pub case_sensitive: bool,
    /// Sorted left to right (`columnSort`)
    pub by_row: bool,
}

/// An AutoFilter of a sheet or of a table: the range (the header row first), what each column
/// filters by, and the last sort. The rows it hides are the sheet's `filter_hidden`.
#[derive(Debug, Clone, PartialEq)]
pub struct SheetFilter {
    pub a: Pos,
    pub b: Pos,
    pub cols: Vec<FilterCol>,
    pub sort: Option<SortState>,
}

impl TableDef {
    /// この位置は表の中か
    pub fn contains(&self, p: Pos) -> bool {
        (self.a.row..=self.b.row).contains(&p.row)
            && (self.a.col..=self.b.col).contains(&p.col)
    }
}

#[derive(Debug, Clone, Default)]
pub struct Book {
    pub sheets: Vec<Sheet>,
    /// The `sheetId` of each sheet of the xlsx the workbook was read from, in the order of the
    /// file. The texts of `names_raw` count sheets in this order
    pub file_sheets: Vec<u32>,
    /// The highest `sheetId` in use so far, so that the number of a removed sheet does not come
    /// back for another one
    pub last_file_id: u32,
    /// The macros the file had (`crate::macros`): never run, and not written by a save.
    /// Empty when the file had none
    pub macro_parts: Vec<String>,
    /// ブックの情報(ファイルの全面ページで見せる)
    pub props: BookProps,
    /// テーマの色の組(12色)。空なら Office の既定
    pub theme: Vec<String>,
    /// **ブックの標準の書体**(名前, 大きさ pt)。xlsx の `styles.xml` の
    /// `<fonts>` の1本目です。
    ///
    /// 列幅を紙の長さに直すのに要ります(2026-08-31)。xlsx の列幅は
    /// 「標準の書体の数字が何文字ぶん入るか」で書いてあるので、その数字
    /// 1字の幅を知らないとミリになりません。ＭＳ 明朝 10.5pt なら 7画素、
    /// Arial 12pt なら 9画素です。**セルの書式ではありません** — 書式は
    /// `CellFormat` が持ちます
    pub default_font: Option<(String, f32)>,
    /// **The sheets are printed by LibreOffice's rules** where they differ
    /// from Excel's; the ods reader sets it. Text that runs over empty cells
    /// widens the printed area (`ScTable::ExtendPrintArea`: the last column
    /// goes right until the longest text has room; Excel cuts such text at
    /// the last printed column). A number that does not fit is shown as
    /// `###` (`ScDrawStringsVars::SetHashText`; Excel fills the cell with
    /// `#`)
    pub print_as_libreoffice: bool,
    /// こちらが理解できなかった definedName の原文(Print_Area など)。
    /// **理解はしないが、捨てない。** 保存でそのまま返す
    pub names_raw: Vec<String>,
    /// 名前付きセルスタイル(名前, builtinId, 書式)。xlsx の
    /// `cellStyles` + `cellStyleXfs` から読む。**型紙が持つ書式の器** —
    /// マークダウンの見出し(`# `)の大きさはここから引く(2026-08-09 発注者
    /// 「テンプレートに設定できませんか?」)。無ければアプリの既定に落ちる。
    /// 保存は原本の styles.xml 据え置きが担うので、こちらは読むだけ
    pub named_styles: Vec<(String, Option<u32>, CellFormat)>,
    /// **このアプリで足した**名前付きセル様式(名前, 書式)。保存で
    /// styles.xml の cellStyleXfs / cellStyles に追記する(画像や docx の
    /// styles_new と同じ「原本へ差す」作法。2026-08-13)
    pub named_styles_new: Vec<(String, CellFormat)>,
    /// 古いブックに載っていた Python(名前, コード)。**読むだけ** —
    /// 実行せず、保存では書き戻さない(2026-08-09 発注者確定: データと
    /// プログラムを1つのファイルにしない)。@export で .py に取り出し、
    /// 中を確かめて plugins へ置くのが取り込みの門。DESIGN「Python in Calc」参照
    pub scripts: Vec<(String, String)>,
    /// The pivot tables that this program can refresh. An xlsx holds them as the pivot table
    /// parts of SpreadsheetML (ECMA-376 Part 1, 18.10)
    pub pivots: Vec<PivotDef>,
    /// The pivot tables of the file that are only carried ([`crate::pivot::CarriedPivot`])
    pub carried_pivots: Vec<crate::pivot::CarriedPivot>,
    /// 計算方法が手動(xlsx の calcPr calcMode="manual")。
    /// F9 で手回し。ファイルに残す — 開き直して勝手に自動へ戻さない
    pub calc_manual: bool,
    /// 反復計算(循環参照の反復解決)。Some((最大反復回数, 最大変化量))。
    /// xlsx の calcPr iterate/iterateCount/iterateDelta と往復
    pub calc_iter: Option<(u32, f64)>,
    /// The file asks for every formula to be calculated on load (`calcPr@fullCalcOnLoad`,
    /// ECMA-376 18.2.2; the default is false)
    pub full_calc_on_load: bool,
    /// R1C1 参照スタイル(calcPr refMode="R1C1")。式は内部では A1 のまま —
    /// 見せるとき・打つときに formula_to_r1c1 / formula_from_r1c1 で変換する
    pub r1c1: bool,
    /// **読み取り専用を勧める**(xlsx の workbookProtection@readOnlyRecommended)。
    /// 鍵ではなく**お願い** — 開いた人に「見るだけにしませんか」と聞く。
    /// 鍵を掛けた振りをしないのがこちらの作法なので、そのまま「お願い」で持つ
    pub read_only_rec: bool,
    /// **ブックの構造を守る。** シートの追加・削除・並べ替え・名前の変更を
    /// 禁じます(xlsx の `workbookProtection` の `lockStructure`)。
    ///
    /// 鍵ではありません — password は書きません。掛けた振りをしないためです
    /// (`read_only_rec` と同じ考えです。2026-08-30 発注者「ブックを保護」)。
    pub lock_structure: bool,
    /// The password hash of the workbook protection (None: no password)
    pub lock_key: Option<crate::ProtectKey>,
    /// 1904 起点のブック(workbookPr の date1904。古い Mac 由来)。
    /// 通し番号 0 が 1904-01-01 — 日付の関数と表示はこの旗で起点を替える
    /// (2026-08-13、起点の解釈をエンジンに)。保存は原本の workbook.xml が
    /// 属性ごと持ち越すので、旗はここでは書かない
    pub date1904: bool,
    /// **Whose way of counting column widths the workbook follows**
    /// (Windows or Mac), chosen when it is read; Windows unless told
    /// otherwise ([`Platform`])
    pub platform: Platform,
    /// The conversion between xlsx column widths and millimetres for this
    /// workbook: the platform's pixels and the default font's digit
    pub col_basis: ColBasis,
    /// **The workbook's time zone**, an IANA name such as `Asia/Tokyo`.
    /// Empty means the zone this computer is set to ([`crate::tz`]).
    /// `NOW()` and `TODAY()` give the clock time in this zone. It comes from
    /// the reading option and is not written into the xlsx yet
    pub time_zone: String,
    /// 変更履歴(校閲の記録)。**記録中の差分を刻んだもの**で、
    /// xl/joChanges.xml で往復する独自部品 — Excel は読まない(正直な劣化)
    pub changes: Vec<ChangeRec>,
    /// Where this workbook came from (an absolute path). **It is not written
    /// into the file.** The side that opens the file fills it in. Empty = it
    /// has not been saved yet.
    ///
    /// Only `CELL("filename")` uses it. Excel returns `path[file name]sheet
    /// name`, and in real workbooks that is used as **the standard way to take
    /// the part after `]` as the sheet name**
    /// (`=MID(CELL("filename",A1), FIND("]",…)+1, 31)`)
    pub path: String,
    /// The name of the format a `.sheet.adoc` workbook uses (`:書式: 名前` in its head), which
    /// decides its look (column widths, row heights, cell formats, page setup). `None` = it
    /// names none and uses the `標準` of its folder. Only the text form writes it.
    pub format: Option<String>,
    /// **The source text of a `.sheet.adoc` this book was read from**, kept by the text
    /// reader so that a save writes the lines that did not change as they were (git diffs
    /// show only what the user changed). The type is the text reader's own (`typeset`); it
    /// is a clone-cheap handle here. `None` for a book that was not read from text.
    pub text_source: Option<std::sync::Arc<dyn std::any::Any + Send + Sync>>,
}

/// 変更履歴の1件。「誰が・いつ・どのシートのどのセルを・何から何へ」。
/// 値でなく**打った姿**(editable)で持つ — 式が式のまま残る
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ChangeRec {
    /// 名乗り(USER@ホスト。ロック・チャットと同じ)
    pub who: String,
    /// いつ(YYYY-MM-DD HH:MM。文字のまま持つ — 暦の計算はしない)
    pub when: String,
    pub sheet: String,
    pub at: Pos,
    /// 前の姿(空 = 無かった)
    pub before: String,
    /// 後の姿(空 = 消した)
    pub after: String,
}

impl Book {
    /// The format of a cell style by its name (`None`: Normal)
    pub fn cell_style(&self, name: Option<&str>) -> Option<&CellFormat> {
        let added = || self.named_styles_new.iter().find(|(n, _)| Some(n.as_str()) == name).map(|(_, f)| f);
        let is = |n: &str, builtin: Option<u32>| name.map_or(builtin == Some(0), |x| n == x);
        self.named_styles.iter().find(|(n, b, _)| is(n, *b)).map(|(_, _, f)| f).or_else(added)
    }

    /// The conditional formats of sheet `si` that `wanted` takes, each with what it needs to know
    /// of its range. Their formulas may use other sheets, names and tables
    pub fn cond_ready(&self, si: usize, wanted: &dyn Fn(&CondRule) -> bool) -> Vec<(CondRule, CondAux)> {
        let Some(s) = self.sheets.get(si) else { return Vec::new() };
        let rules: Vec<&CondRule> = s.cond.iter().filter(|r| wanted(r)).collect();
        if rules.is_empty() {
            return Vec::new();
        }
        crate::calc::with_evaluator(self, si, &mut |eval| rules.iter().map(|r| ((*r).clone(), r.aux_with(s, eval))).collect())
    }

    /// The cell styles for a drawing that has no book at hand: [`cell_style`](Self::cell_style) of
    /// each name, Normal under the empty name
    pub fn cell_style_list(&self) -> Vec<(String, CellFormat)> {
        let of = self.named_styles.iter().map(|(n, b, f)| (if *b == Some(0) { String::new() } else { n.clone() }, f.clone()));
        of.chain(self.named_styles_new.iter().cloned()).collect()
    }

    pub fn new() -> Book {
        Book { sheets: vec![Sheet::new("Sheet1")], ..Default::default() }
    }

    /// **Read the column widths again the other platform's way**: a new
    /// conversion from the platform and the default font's digit width
    /// (points), and every sheet's widths turned from what the xlsx wrote
    pub fn set_col_basis(&mut self, platform: Platform, digit_pt: f32) {
        self.platform = platform;
        self.col_basis = ColBasis::new(platform, digit_pt);
        let b = self.col_basis;
        for s in &mut self.sheets {
            s.col_mm_from_xlsx(&b);
        }
    }

}

impl Sheet {
    /// Before an explicit calculation: the values of the file are given up, except under a
    /// function this engine does not have
    pub fn forget_file_values(&mut self) {
        self.file_values.retain(|_, k| k.ours == Ours::Unknown);
    }
}

#[cfg(test)]
mod col_basis_tests {
    use super::*;

    /// The standard's own example: Calibri 11pt has a digit 7 pixels wide at
    /// 96 dpi (ECMA-376 18.3.1.13). MS P Gothic 11pt (5.5pt digits) is 7 on
    /// Windows and 6 on a Mac, which counts in points
    #[test]
    fn the_digit_is_counted_in_the_platforms_pixels() {
        assert_eq!(ColBasis::new(Platform::Windows, 0.5068 * 11.0).mdw, 7.0);
        assert_eq!(ColBasis::new(Platform::Windows, 5.5).mdw, 7.0);
        assert_eq!(ColBasis::new(Platform::Mac, 5.5).mdw, 6.0);
        assert_eq!(ColBasis::default(), ColBasis::new(Platform::Windows, 11.0 * unnamed_digit_em()));
    }

    /// Windows Excel prints a Yu Gothic workbook's 18.75pt row 18.48pt and a
    /// width of 14 digits 85.68pt; MS PGothic's row 16.92pt (2026-10-13). A
    /// Mac workbook keeps its sizes
    #[test]
    fn excel_prints_rows_and_columns_by_the_default_font() {
        let yu_gothic = ColBasis::new(Platform::Windows, 0.5562 * 11.0).excel_print("游ゴシック", 0.5562 * 11.0);
        assert!((yu_gothic.print_row_pt(18.75) - 18.48).abs() < 0.001, "{}", yu_gothic.print_row_pt(18.75));
        let w14 = yu_gothic.print_col_mm(yu_gothic.chars_to_mm(14.0)) * 72.0 / 25.4;
        assert!((w14 - 85.68).abs() < 0.1, "{w14}");
        let ms = ColBasis::new(Platform::Windows, 5.5).excel_print("ＭＳ Ｐゴシック", 5.5);
        assert!((ms.print_row_pt(18.75) - 16.92).abs() < 0.001, "{}", ms.print_row_pt(18.75));
        // Cut down to a dot: Excel prints 5.25pt as 39 dots and 12pt as 90,
        // 13.5pt as 102 (002668151 and 000785764), where rounding gave 40, 91
        let dots = |pt: f32| (ms.print_row_pt(pt) * 600.0 / 72.0).round() as i32;
        assert_eq!((dots(5.25), dots(9.75), dots(12.0), dots(13.5), dots(16.5), dots(17.25)), (39, 73, 90, 102, 124, 130));
        // MS Mincho prints the same (001032697: 30pt rows)
        let mm = ColBasis::new(Platform::Windows, 5.0).excel_print("ＭＳ 明朝", 5.0);
        assert_eq!(mm.row_print, ms.row_print);
        // Meiryo UI: whole dots at the scale of the print
        let ui = ColBasis::new(Platform::Windows, 0.6 * 11.0).excel_print("Meiryo UI", 0.6 * 11.0);
        let at = |pt: f32, scale: f32| (ui.print_row_pt_at(pt, scale) * 600.0 / 72.0 * 100.0).round() / 100.0;
        assert_eq!((at(30.0, 1.0), at(30.0, 0.84), at(30.0, 0.54), at(30.0, 0.35)), (249.0, 209.0, 134.0, 87.0));
        assert_eq!((at(20.1, 0.92), at(28.9, 0.91), at(40.15, 0.42)), (153.0, 218.0, 140.0));
        let mac = ColBasis::new(Platform::Mac, 5.5).excel_print("ＭＳ Ｐゴシック", 5.5);
        assert_eq!((mac.row_print, mac.col_print), (1.0, 1.0));
    }

    /// A default font without a name is counted as Excel's default font:
    /// Yu Gothic (8 pixels at 11pt) in Japanese, half-width digits (7)
    /// elsewhere until checked (2026-10-12)
    #[test]
    fn an_unnamed_font_is_counted_as_excels_default() {
        assert_eq!(ColBasis::new(Platform::Windows, 11.0 * excel_default_digit_em("ja")).mdw, 8.0);
        assert_eq!(ColBasis::new(Platform::Windows, 11.0 * excel_default_digit_em("ja-JP")).mdw, 8.0);
        assert_eq!(ColBasis::new(Platform::Windows, 11.0 * excel_default_digit_em("en-us")).mdw, 7.0);
    }

    /// The resume form of the Ministry of Health, Labour and Welfare (the
    /// widths of its `.xls`): columns A to K are 666 pixels (499.5pt) on
    /// Windows and 572pt on a Mac
    #[test]
    fn the_same_widths_are_narrower_on_windows_than_on_a_mac() {
        let wide = [1.875f32, 10.0, 4.75, 21.375, 5.625, 7.875, 9.625, 7.625, 4.0, 18.125, 4.5];
        let win = ColBasis::new(Platform::Windows, 5.5);
        let mac = ColBasis::new(Platform::Mac, 5.5);
        let pt = |b: &ColBasis| wide.iter().map(|w| b.chars_to_mm(*w)).sum::<f32>() * 72.0 / 25.4;
        assert!((pt(&win) - 499.5).abs() < 0.1, "Windows で {}pt", pt(&win));
        assert!((pt(&mac) - 572.0).abs() < 0.1, "Mac で {}pt", pt(&mac));
    }

    /// Excel on Windows gives a column with no width a whole number of 8
    /// pixels (2026-11-04, Excel 16.0.20527): 72 for the 8-pixel digits of
    /// Yu Gothic, 64 for the 7-pixel digits of Calibri
    #[test]
    fn a_default_column_is_whole_eights_of_pixels_on_windows() {
        let px = |b: ColBasis| (b.default_mm(8.0) * 96.0 / 25.4).round();
        assert_eq!(px(ColBasis::new(Platform::Windows, 0.5562 * 11.0)), 72.0);
        assert_eq!(px(ColBasis::new(Platform::Windows, 5.5)), 64.0);
        // A Mac counts in points: unchanged
        let mac = ColBasis::new(Platform::Mac, 5.5);
        assert_eq!(mac.default_mm(8.0), mac.chars_to_mm(mac.default_chars(8.0)));
    }

    /// Millimetres turned back give a width that turns into the same pixels,
    /// and a column that kept its width writes back the number it was read with
    #[test]
    fn a_width_goes_to_millimetres_and_back() {
        let b = ColBasis::default();
        for w in [1.875f32, 8.43, 10.0, 21.375, 47.5] {
            let mm = b.chars_to_mm(w);
            assert!((b.chars_to_mm(b.mm_to_chars(mm)) - mm).abs() < 0.001, "{w} が往復で変わった");
        }
        let mut s = Sheet::new("S");
        s.col_xlsx.insert(0, 1.875);
        s.col_mm_from_xlsx(&b);
        assert_eq!(s.col_xlsx_to_write(0, &b), Some(1.875), "変えていない列の値が変わった");
        s.col_mm.insert(0, 10.0);
        assert_eq!(s.col_xlsx_to_write(0, &b), Some(b.mm_to_chars(10.0)), "変えた列が mm から戻っていない");
    }
}

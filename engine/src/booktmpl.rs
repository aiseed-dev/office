//! **ブックの見た目 — テンプレート**(DESIGN「エンジンの統一」4段目、
//! docs/design/calc.ja.adoc「やる順」4)。
//!
//! `.adoc` のブックは**意味だけ**を持ちます(値と式とシート名)。
//! 列の幅・行の高さ・用紙の設定は見た目なので、隣の `テンプレート.adoc` が
//! 持ちます。writer と docx の関係、writer とテンプレートの関係と同じです。
//!
//! *中身は表です*(DESIGN「スタイルの定義は表で書く」)。設定の書き方
//! (`キー = 値`)ではなく、穴の空いた文書と同じ**表**にしてあります。
//!
//! ....
//! .用紙
//! |===
//! |シート |大きさ |向き |余白 |目盛線
//!
//! |売上台帳 |A4 |横 |20 |true
//! |===
//!
//! .列幅
//! |===
//! |シート |列 |幅
//!
//! |売上台帳 |A |20
//! |===
//! ....
//!
//! *表の読み書きは書き直しません。* `typeset::adoc` に渡します。
//!
//! *テンプレートの持ち主は、指示する人です*(2026-08-18 発注者)。
//! だから**配られたテンプレートは書き替えません** — 呼ぶ側は、既にある
//! ファイルを上書きしないでください。

/// セルの書式を (名前, 項目, 値) の表で持つ
pub mod style;

/// テンプレートの言葉の表(15言語)。**ui/gen_tmpl_words.py が起こします**
pub mod words;

/// 記号を、いまの画面の言語の字にする(書くときに使う)
fn w(sym: &str) -> &'static str {
    words::text(sym)
}

use book::{Book, CellFormat, FreezePane, Pos, ProtectAllow, Sheet};
use crate::{Block, Cellbox, Document, Table};

/// 1枚ぶんの見た目。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SheetLook {
    pub name: String,
    /// (列, 幅)。列は 0 から
    pub col_width: Vec<(u32, f32)>,
    /// (行, 高さ)。行は 0 から
    pub row_height: Vec<(u32, f32)>,
    /// 用紙の大きさ(xlsx の番号。9 = A4)
    pub paper_size: Option<u32>,
    pub landscape: Option<bool>,
    /// 余白(mm。左, 右, 上, 下)
    pub margins_mm: Option<(f32, f32, f32, f32)>,
    pub print_gridlines: Option<bool>,
    /// 刷るとき紙の中央に置く(横・縦)
    pub h_centered: Option<bool>,
    pub v_centered: Option<bool>,
    pub zoom_scale: Option<u32>,
    /// 印刷の倍率(%)
    pub print_scale: Option<u32>,
    /// 横に何枚で収めるか。0 は「指定なし」
    pub fit_to_w: Option<u32>,
    /// 縦に何枚で収めるか。0 は「指定なし」
    pub fit_to_h: Option<u32>,
    /// 行番号と列番号を刷るか
    pub print_headings: Option<bool>,
    /// 各ページの頭で繰り返す行(0 から。始めと終わり)
    pub print_title_rows: Option<(u32, u32)>,
    /// 各ページの左で繰り返す列(0 から。始めと終わり)
    pub print_title_cols: Option<(u32, u32)>,
    /// 手で入れた横の改ページ(0 からの行)
    pub row_breaks: Vec<u32>,
    /// 手で入れた縦の改ページ(0 からの列)
    pub col_breaks: Vec<u32>,
    pub header: Option<String>,
    pub footer: Option<String>,
    pub header_even: Option<String>,
    pub footer_even: Option<String>,
    pub header_first: Option<String>,
    pub footer_first: Option<String>,
    /// 奇数頁と偶数頁で分けるか
    pub hf_diff_odd_even: Option<bool>,
    /// 先頭の頁を分けるか
    pub hf_diff_first: Option<bool>,
    /// 固定枠(固定する行の数, 列の数)
    pub freeze: Option<(u32, u32)>,
    pub show_gridlines: Option<bool>,
    pub show_formulas: Option<bool>,
    /// 右から左へ書くか
    pub rtl: Option<bool>,
    /// このシートを隠すか
    pub hidden: Option<bool>,
    /// シート見出しの色(RRGGBB)
    pub tab_color: Option<String>,
    /// シートを保護するか
    pub protected: Option<bool>,
    /// 保護中も許す操作。**記号で持ちます**(書くときに画面の言語へ訳す)
    pub protect_allow: Option<Vec<String>>,
    /// 範囲ごとの保護(名前, 範囲)。2026-08-30
    pub protect_ranges: Vec<(String, String)>,
    /// (行, 段, 畳んでいるか)
    pub row_outline: Vec<(u32, u8, bool)>,
    /// (列, 段, 畳んでいるか)
    pub col_outline: Vec<(u32, u8, bool)>,
    /// 何も指定していない列の幅
    pub default_col_width: Option<f32>,
    /// 何も指定していない行の高さ
    pub default_row_height: Option<f32>,
}

/// The last column of a sheet
const LAST_COL: u32 = 16_383;

/// ブックの見た目ぜんぶ。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BookTheme {
    pub sheets: Vec<SheetLook>,
    /// **名前つきの書式の定義。** 同じ書式は1つにまとめて名前を付けます
    pub styles: Vec<(String, CellFormat)>,
    /// **どの範囲にどの書式を当てるか。**(シート, 左上, 右下, 書式の名前)
    pub style_at: Vec<(String, Pos, Pos, String)>,
    /// **Whole columns and whole rows with a format.** (sheet, first, last, format name), both
    /// numbers from 0. They are written `A:C` and `3:5`. A format on a whole line is one range
    /// here, not a range for every cell of it
    pub style_cols: Vec<(String, u32, u32, String)>,
    pub style_rows: Vec<(String, u32, u32, String)>,
    /// テーマ色の組(12色)
    pub theme: Vec<String>,
    /// 式を R1C1 で見せるか
    pub r1c1: Option<bool>,
    /// **The column-width basis**: the pixels one digit character took when
    /// the widths of this look were counted (the header attribute
    /// `:digit-width-px:`). `None` = the file did not say: read as
    /// [`DEFAULT_DIGIT_PX`]. Not a look by itself ([`BookTheme::is_empty`]
    /// ignores it)
    pub digit_px: Option<f32>,
}

/// The pixels per digit character a look without `:digit-width-px:` is read
/// in, on every machine and in every language (decided 2026-12-16)
pub const DEFAULT_DIGIT_PX: f32 = 7.0;

/// The header attribute that carries [`BookTheme::digit_px`]
pub const DIGIT_PX_ATTR: &str = "digit-width-px";

impl BookTheme {
    /// 持っている物が何も無いか(何も無ければテンプレートを書く意味がない)
    pub fn is_empty(&self) -> bool {
        self.styles.is_empty()
            && self.style_at.is_empty()
            && self.style_cols.is_empty()
            && self.style_rows.is_empty()
            && self.theme.is_empty()
            && self.r1c1.is_none()
            && self.sheets.iter().all(|s| {
            s.col_width.is_empty()
                && s.row_height.is_empty()
                && s.paper_size.is_none()
                && s.landscape.is_none()
                && s.margins_mm.is_none()
                && s.print_gridlines.is_none()
                && s.h_centered.is_none()
                && s.v_centered.is_none()
                && s.zoom_scale.is_none()
                && s.print_scale.is_none()
                && s.fit_to_w.is_none()
                && s.fit_to_h.is_none()
                && s.print_headings.is_none()
                && s.print_title_rows.is_none()
                && s.print_title_cols.is_none()
                && s.row_breaks.is_empty()
                && s.col_breaks.is_empty()
                && s.header.is_none()
                && s.footer.is_none()
                && s.header_even.is_none()
                && s.footer_even.is_none()
                && s.header_first.is_none()
                && s.footer_first.is_none()
                && s.hf_diff_odd_even.is_none()
                && s.hf_diff_first.is_none()
                && s.freeze.is_none()
                && s.show_gridlines.is_none()
                && s.show_formulas.is_none()
                && s.rtl.is_none()
                && s.hidden.is_none()
                && s.tab_color.is_none()
                && s.protected.is_none()
                && s.protect_allow.is_none()
                && s.protect_ranges.is_empty()
                && s.row_outline.is_empty()
                && s.col_outline.is_empty()
                && s.default_col_width.is_none()
                && s.default_row_height.is_none()
            })
    }

    fn sheet(&mut self, name: &str) -> &mut SheetLook {
        if let Some(i) = self.sheets.iter().position(|s| s.name == name) {
            return &mut self.sheets[i];
        }
        self.sheets.push(SheetLook { name: name.to_string(), ..Default::default() });
        self.sheets.last_mut().expect("いま入れた")
    }
}

/// ブックから見た目を取り出す。
pub fn from_book(b: &Book) -> BookTheme {
    // A large-table sheet is not turned into cells here: the formats of its columns are
    // written in the `[.columns]` table of the workbook text, not in the look
    let mut t = BookTheme::default();
    for s in &b.sheets {
        let look = SheetLook {
            name: s.name.clone(),
            // The look keeps widths as Excel writes them (digits of the
            // default font), turned from the sheet's millimetres with the
            // workbook's conversion
            col_width: s
                .col_mm
                .iter()
                // A width made for a number is made again at the next opening
                .filter(|(k, w)| s.col_mm_auto.get(k).copied() != Some(**w))
                .filter_map(|(k, _)| s.col_xlsx_to_write(*k, &b.col_basis).map(|w| (*k, w)))
                .collect(),
            row_height: s.row_height.iter().map(|(k, v)| (*k, *v)).collect(),
            paper_size: s.paper_size,
            landscape: s.landscape.then_some(true),
            margins_mm: s.margins_mm,
            print_gridlines: s.print_gridlines.then_some(true),
            h_centered: s.h_centered.then_some(true),
            v_centered: s.v_centered.then_some(true),
            zoom_scale: s.zoom_scale,
            print_scale: s.print_scale,
            fit_to_w: s.fit_to_w,
            fit_to_h: s.fit_to_h,
            print_headings: s.print_headings.then_some(true),
            print_title_rows: s.print_title_rows,
            print_title_cols: s.print_title_cols,
            row_breaks: s.row_breaks.clone(),
            col_breaks: s.col_breaks.clone(),
            header: s.header.clone(),
            footer: s.footer.clone(),
            header_even: s.header_even.clone(),
            footer_even: s.footer_even.clone(),
            header_first: s.header_first.clone(),
            footer_first: s.footer_first.clone(),
            hf_diff_odd_even: s.hf_diff_odd_even.then_some(true),
            hf_diff_first: s.hf_diff_first.then_some(true),
            freeze: s.freeze.as_ref().map(|f| (f.frozen_rows, f.frozen_columns)),
            show_gridlines: s.show_gridlines,
            show_formulas: s.show_formulas,
            rtl: s.rtl.then_some(true),
            hidden: s.hidden.then_some(true),
            tab_color: s.tab_color.clone(),
            protected: s.protected.then_some(true),
            protect_allow: s.protected.then(|| allow_names(&s.protect_allow)),
            protect_ranges: s.protect_ranges.clone(),
            // **畳んだ印は段の指定と別**です。畳むボタンの載る行には段が
            // 無いことがあるので、両方を合わせて拾います(2026-08-26)
            row_outline: outline_rows(&s.row_outline, &s.row_collapsed),
            col_outline: outline_rows(&s.col_outline, &s.col_collapsed),
            default_col_width: s.default_col_xlsx_to_write(&b.col_basis),
            default_row_height: s.default_row_height,
        };
        t.sheets.push(look);
    }
    collect_styles(b, &mut t);
    t.theme = b.theme.clone();
    t.r1c1 = b.r1c1.then_some(true);
    // Always written: the widths above were turned to digits with this basis
    t.digit_px = Some(b.col_basis.mdw);
    t
}

/// **書式を集めて名前を付ける。**
///
/// セル1つに1行を書くと、実物のブックで数千行になります。同じ書式は
/// 1つにまとめ(**型スタンプを作らない** — DESIGN「書式は数でなく条件で
/// 止める」)、続いているセルは範囲でまとめます。
///
/// 名前は、ブックが名前つきスタイルを持っていればその名前、無ければ
/// `書式1` `書式2` と番号を振ります。**番号は書式の中身から決まる**ので、
/// 同じブックを2度書き出しても同じ名前になります。
fn collect_styles(b: &Book, t: &mut BookTheme) {
    let mut named: Vec<(String, CellFormat)> = Vec::new();
    for (n, _, f) in &b.named_styles {
        named.push((n.clone(), f.clone()));
    }
    for (n, f) in &b.named_styles_new {
        if !named.iter().any(|(m, _)| m == n) {
            named.push((n.clone(), f.clone()));
        }
    }

    // 直に当てた書式を拾い、同じ物は1つにまとめる
    let mut auto: Vec<CellFormat> = Vec::new();
    let name_of = |f: &CellFormat, named: &[(String, CellFormat)], auto: &mut Vec<CellFormat>| {
        if let Some((n, _)) = named.iter().find(|(_, g)| g == f) {
            return n.clone();
        }
        if let Some(i) = auto.iter().position(|g| g == f) {
            return format!("書式{}", i + 1);
        }
        auto.push(f.clone());
        format!("書式{}", auto.len())
    };

    for sh in &b.sheets {
        // A large table with a file is written as a `table::` line, and its column formats
        // belong to its `[.columns]` table. Without a file it is written as cells, so its
        // look is taken from those cells.
        if sh.data.is_some() && sh.data_file.is_some() {
            continue;
        }
        let sh = sh.expanded();
        let sh = &*sh;
        // **横に続く同じ書式は1つの範囲にまとめます。** 縦のまとめは
        // やっていません — 表の1行が同じ書式という形が事務では多いためです
        let mut run: Option<(Pos, Pos, String)> = None;
        for (p, c) in &sh.cells {
            let f = sized_by_runs(&c.fmt, sh.rich_runs.get(p));
            // A cell that has the look of its row, its column or the sheet has it from there. (A
            // plain cell in a sheet with a format of its own is written with a format that says
            // nothing)
            if sh.line_fmt(*p) == Some(&f) || f.is_plain() && sh.base_fmt.is_none() {
                continue;
            }
            // A date whose format is the one its text gives when it is read
            if sh.line_fmt(*p).is_none() && sh.base_fmt.is_none() && reads_with(c, &f, b.date1904) {
                continue;
            }
            let n = name_of(&f, &named, &mut auto);
            match &mut run {
                Some((a, z, name))
                    if *name == n && z.row == p.row && z.col + 1 == p.col =>
                {
                    let _ = a;
                    *z = *p;
                }
                _ => {
                    if let Some((a, z, name)) = run.take() {
                        t.style_at.push((sh.name.clone(), a, z, name));
                    }
                    run = Some((*p, *p, n));
                }
            }
        }
        if let Some((a, z, name)) = run.take() {
            t.style_at.push((sh.name.clone(), a, z, name));
        }
        // The format of the sheet is one of all its columns
        if let Some(f) = &sh.base_fmt {
            t.style_cols.push((sh.name.clone(), 0, LAST_COL, name_of(f, &named, &mut auto)));
        }
        // A format on a whole column or row: a run of the same format is one range
        for (is_col, lines) in [(true, &sh.col_fmt), (false, &sh.row_fmt)] {
            let mut run: Option<(u32, u32, String)> = None;
            let mut out: Vec<(String, u32, u32, String)> = Vec::new();
            for (k, f) in lines {
                if f.is_plain() {
                    continue;
                }
                let n = name_of(f, &named, &mut auto);
                match &mut run {
                    Some((_, z, name)) if *name == n && *z + 1 == *k => *z = *k,
                    _ => {
                        if let Some((a, z, name)) = run.take() {
                            out.push((sh.name.clone(), a, z, name));
                        }
                        run = Some((*k, *k, n));
                    }
                }
            }
            if let Some((a, z, name)) = run.take() {
                out.push((sh.name.clone(), a, z, name));
            }
            if is_col {
                t.style_cols.extend(out);
            } else {
                t.style_rows.extend(out);
            }
        }
        // **`style_of` は読みません。** あれは xlsx の `<c s="…">` の控えで、
        // 原本の styles.xml を据え置くためだけに持っています。画面の書式は
        // `Cell::fmt` が決めており、calc は `style_of` を1度も見ていません。
        // ここで読むと、原本の索引が指す書式がセルに焼き付いてしまいます
    }

    t.styles = named;
    for (i, f) in auto.into_iter().enumerate() {
        t.styles.push((format!("書式{}", i + 1), f));
    }
    // **名前つきスタイルは、どのセルにも当たっていなくても残します。**
    // 利用者が書式の一覧に作った物なので、使っていないという理由で消すと
    // 次に開いたとき無くなっています。落とすのは、この場で番号を振った
    // `書式N` のうち誰にも当たらなかった物だけです
    t.styles.retain(|(n, _)| {
        !n.starts_with(w("format"))
            || t.style_at.iter().any(|(_, _, _, m)| m == n)
            || t.style_cols.iter().chain(&t.style_rows).any(|(_, _, _, m)| m == n)
    });
}

/// True for a date or a time whose cell has only the number format that reading its text gives
/// (`2026-01-31` is read with `yyyy/m/d`): the look has nothing to say about it
fn reads_with(c: &book::Cell, f: &CellFormat, date1904: bool) -> bool {
    let (book::Value::Number(n), None) = (&c.value, &c.formula) else { return false };
    let Some(code) = book::isodate::read_format(f) else { return false };
    book::isodate::text(*n, code, date1904).and_then(|t| book::isodate::read(&t, date1904)).is_some_and(|(_, c)| c == code)
}

/// **The size a cell is written with when its text has parts of other
/// sizes** (the runs of an xlsx cell, `<r><rPr><sz>`, ECMA-376 18.4.4).
///
/// The template has one format per cell, so the parts cannot keep their own
/// sizes (the decision of 2026-08-31: no runs in adoc, but convert so the
/// cell still shows well). The part with the most characters sets the size.
/// The heading of the Ministry's resume form is 「本人希望記入欄」 at 10pt
/// then 36 characters at 9pt; written all at 10pt it ran out of its box
/// (2026-09-28)
///
/// This holds also when all the parts share one size that differs from the
/// cell's own, one part included (2026-09-30). The screen draws the parts'
/// size, so a cell of 11pt whose text is all 9pt, in two parts that differ
/// only in colour, was written at 11pt. A cell without parts keeps its size
fn sized_by_runs(fmt: &CellFormat, runs: Option<&Vec<book::RichRun>>) -> CellFormat {
    let Some(runs) = runs else { return fmt.clone() };
    let own = fmt.size_c;
    let size_of = |r: &book::RichRun| r.size_pt.map(|pt| (pt * 100.0).round() as u32).or(own);
    let most = runs.iter().max_by_key(|r| r.text.chars().count()).and_then(size_of);
    let mut f = fmt.clone();
    if most.is_some() {
        f.size_c = most;
    }
    f
}

/// 見た目をブックに当てる。**そのシートが無ければ黙って飛ばします**
/// (テンプレートは別のブックにも使えるので、名前が合わないのは普通のこと)。
pub fn apply(t: &BookTheme, b: &mut Book) {
    // **The widths are counted in the pixels the file says**, else 7: not in
    // what this machine's language gives an unnamed font, or the same file
    // would be 14% wider in Japanese than elsewhere (2026-12-16). The book
    // takes the basis too, so a column without a width agrees with the rest
    b.col_basis.mdw = t.digit_px.unwrap_or(DEFAULT_DIGIT_PX);
    let basis = b.col_basis;
    let dates = take_read_dates(b);
    for look in &t.sheets {
        let Some(s) = b.sheets.iter_mut().find(|s| s.name == look.name) else { continue };
        // Widths in the look are Excel's digits: kept as written and turned
        // into millimetres with the workbook's conversion
        for (c, w) in &look.col_width {
            s.set_col_xlsx(*c, *w, &basis);
        }
        for (r, h) in &look.row_height {
            s.row_height.insert(*r, *h);
        }
        if let Some(p) = look.paper_size {
            s.paper_size = Some(p);
        }
        if let Some(l) = look.landscape {
            s.landscape = l;
        }
        if let Some(m) = look.margins_mm {
            s.margins_mm = Some(m);
        }
        if let Some(g) = look.print_gridlines {
            s.print_gridlines = g;
        }
        if let Some(g) = look.h_centered {
            s.h_centered = g;
        }
        if let Some(g) = look.v_centered {
            s.v_centered = g;
        }
        if let Some(z) = look.zoom_scale {
            s.zoom_scale = Some(z);
        }
        if let Some(v) = look.print_scale {
            s.print_scale = Some(v);
        }
        if let Some(v) = look.fit_to_w {
            s.fit_to_w = Some(v);
        }
        if let Some(v) = look.fit_to_h {
            s.fit_to_h = Some(v);
        }
        if let Some(v) = look.print_headings {
            s.print_headings = v;
        }
        if let Some(v) = look.print_title_rows {
            s.print_title_rows = Some(v);
        }
        if let Some(v) = look.print_title_cols {
            s.print_title_cols = Some(v);
        }
        if !look.row_breaks.is_empty() {
            s.row_breaks = look.row_breaks.clone();
        }
        if !look.col_breaks.is_empty() {
            s.col_breaks = look.col_breaks.clone();
        }
        // ヘッダーとフッター。**空の字も指定のうち**なので、Some なら入れます
        for (mine, theirs) in [
            (&look.header, &mut s.header),
            (&look.footer, &mut s.footer),
            (&look.header_even, &mut s.header_even),
            (&look.footer_even, &mut s.footer_even),
            (&look.header_first, &mut s.header_first),
            (&look.footer_first, &mut s.footer_first),
        ] {
            if let Some(v) = mine {
                *theirs = Some(v.clone());
            }
        }
        if let Some(v) = look.hf_diff_odd_even {
            s.hf_diff_odd_even = v;
        }
        if let Some(v) = look.hf_diff_first {
            s.hf_diff_first = v;
        }
        if let Some((r, c)) = look.freeze {
            s.freeze = Some(FreezePane { frozen_rows: r, frozen_columns: c });
        }
        if look.show_gridlines.is_some() {
            s.show_gridlines = look.show_gridlines;
        }
        if look.show_formulas.is_some() {
            s.show_formulas = look.show_formulas;
        }
        if let Some(v) = look.rtl {
            s.rtl = v;
        }
        if let Some(v) = look.hidden {
            s.hidden = v;
        }
        if look.tab_color.is_some() {
            s.tab_color = look.tab_color.clone();
        }
        if let Some(v) = look.protected {
            s.protected = v;
        }
        if let Some(names) = &look.protect_allow {
            s.protect_allow = allow_from(names);
        }
        if !look.protect_ranges.is_empty() {
            s.protect_ranges = look.protect_ranges.clone();
        }
        // 段が 0 は「段の指定なし」— 畳んだ印だけの行です
        for (r, lv, folded) in &look.row_outline {
            if *lv > 0 {
                s.row_outline.insert(*r, *lv);
            }
            if *folded {
                s.row_collapsed.insert(*r);
            }
        }
        for (c, lv, folded) in &look.col_outline {
            if *lv > 0 {
                s.col_outline.insert(*c, *lv);
            }
            if *folded {
                s.col_collapsed.insert(*c);
            }
        }
        if let Some(v) = look.default_col_width {
            s.set_default_col_xlsx(v, &basis);
        }
        if let Some(v) = look.default_row_height {
            s.default_row_height = Some(v);
        }
    }
    apply_normal_font(t, b);
    apply_styles(t, b);
    if !t.theme.is_empty() {
        b.theme = t.theme.clone();
    }
    if let Some(v) = t.r1c1 {
        b.r1c1 = v;
    }
    for (si, p, code) in dates {
        if let Some(c) = b.sheets[si].cells.get_mut(&p) {
            if c.fmt.number_format.as_deref().is_none_or(|f| f.eq_ignore_ascii_case("general")) {
                c.fmt.number_format = Some(code.to_string());
            }
        }
    }
}

/// Take away the number formats that the dates of a `.sheet.adoc` got when they were read. The look
/// gives those cells a format as it does the others; a date it says nothing about gets the
/// format back
fn take_read_dates(b: &mut Book) -> Vec<(usize, Pos, &'static str)> {
    let mut out = Vec::new();
    for (si, s) in b.sheets.iter_mut().enumerate() {
        for (p, c) in s.cells.iter_mut().filter(|(_, c)| c.formula.is_none()) {
            if let Some(code) = book::isodate::read_format(&c.fmt) {
                c.fmt.number_format = None;
                out.push((si, *p, code));
            }
        }
    }
    out
}

/// The names of the Normal style (xlsx `builtinId` 0) in the languages of the
/// look words; a template names it in the language it was written in.
const NORMAL_NAMES: &[&str] = &[
    "標準", "Normal", "Standard", "Estándar", "Standar", "Normale", "표준", "Обычный", "Bình thường", "常规",
];

/// **The font of the Normal style is the book's default font**, the way xlsx
/// reads `<fonts>[0]` (`Book::default_font`). Cells with no format and formats
/// that name no font are laid out in it. Only the name is taken: the size and
/// the column basis stay as the book has them.
fn apply_normal_font(t: &BookTheme, b: &mut Book) {
    let Some(name) = t
        .styles
        .iter()
        .find(|(n, _)| NORMAL_NAMES.contains(&n.as_str()))
        .and_then(|(_, f)| f.font.clone())
        .filter(|n| !n.is_empty())
    else {
        return;
    };
    let pt = b.default_font.as_ref().map(|(_, p)| *p).filter(|p| *p > 0.0).unwrap_or(book::DEFAULT_CELL_PT);
    b.default_font = Some((name, pt));
}

/// **書式をセルへ当てる。**
///
/// 当てる先が空のセルなら作ります — 罫線だけ引いたセルは、中身が無くても
/// 見た目を持つからです。
fn apply_styles(t: &BookTheme, b: &mut Book) {
    if t.style_at.is_empty() && t.style_cols.is_empty() && t.style_rows.is_empty() {
        return;
    }
    // 定義は名前つきスタイルとしても持ち越します(画面の一覧に出るため)
    for (n, f) in &t.styles {
        if n.starts_with(w("format")) {
            continue;
        }
        if !b.named_styles.iter().any(|(m, _, _)| m == n)
            && !b.named_styles_new.iter().any(|(m, _)| m == n)
        {
            b.named_styles_new.push((n.clone(), f.clone()));
        }
    }
    for (is_col, lines) in [(true, &t.style_cols), (false, &t.style_rows)] {
        for (sheet, a, z, name) in lines {
            let Some(f) = t.styles.iter().find(|(n, _)| n == name).map(|(_, f)| f.clone()) else { continue };
            let Some(s) = b.sheets.iter_mut().find(|s| s.name == *sheet) else { continue };
            if is_col && *a == 0 && *z >= LAST_COL {
                s.base_fmt = Some(f);
                continue;
            }
            let m = if is_col { &mut s.col_fmt } else { &mut s.row_fmt };
            for k in *a..=*z {
                m.insert(k, f.clone());
            }
        }
    }
    // Cells that a range names, also when it says nothing about them
    let mut own: std::collections::BTreeSet<(&str, Pos)> = Default::default();
    for (sheet, a, z, name) in &t.style_at {
        let Some(f) = t.styles.iter().find(|(n, _)| n == name).map(|(_, f)| f.clone()) else {
            continue;
        };
        let Some(s) = b.sheets.iter_mut().find(|s| s.name == *sheet) else { continue };
        // Setting a cell of a large table would write its value over the table's
        if s.data.is_some() {
            continue;
        }
        for row in a.row..=z.row {
            for col in a.col..=z.col {
                let p = Pos::new(row, col);
                if f.is_plain() {
                    own.insert((sheet, p));
                }
                match s.cells.get_mut(&p) {
                    Some(c) => c.fmt = f.clone(),
                    None => {
                        s.set(p, book::Cell { fmt: f.clone(), ..Default::default() });
                    }
                }
            }
        }
    }
    // The cells that have no look of their own are in a row or column that has one: they have
    // its look (it is not written for each of them)
    for s in b.sheets.iter_mut().filter(|s| s.base_fmt.is_some() || !s.row_fmt.is_empty() || !s.col_fmt.is_empty()) {
        let plain: Vec<Pos> = s.cells.iter().filter(|(p, c)| c.fmt.is_plain() && !own.contains(&(s.name.as_str(), **p))).map(|(p, _)| *p).collect();
        for p in plain {
            if let Some(f) = s.line_fmt(p).cloned() {
                if let Some(c) = s.cells.get_mut(&p) {
                    c.fmt = f;
                }
            }
        }
    }
}

// ---------- 書く ----------

/// テンプレートの字にする。
pub fn write(t: &BookTheme) -> String {
    let mut d = Document::default();
    if let Some(tb) = paper_table(t) {
        d.blocks.push(Block::Table(tb));
    }
    if let Some(tb) = width_table(t) {
        d.blocks.push(Block::Table(tb));
    }
    if let Some(tb) = height_table(t) {
        d.blocks.push(Block::Table(tb));
    }
    if let Some(tb) = print_table(t) {
        d.blocks.push(Block::Table(tb));
    }
    if let Some(tb) = break_table(t) {
        d.blocks.push(Block::Table(tb));
    }
    if let Some(tb) = hf_table(t) {
        d.blocks.push(Block::Table(tb));
    }
    if let Some(tb) = view_table(t) {
        d.blocks.push(Block::Table(tb));
    }
    if let Some(tb) = outline_table(t) {
        d.blocks.push(Block::Table(tb));
    }
    if let Some(tb) = protect_table(t) {
        d.blocks.push(Block::Table(tb));
    }
    if let Some(tb) = style_table(t) {
        d.blocks.push(Block::Table(tb));
    }
    if let Some(tb) = style_at_table(t) {
        d.blocks.push(Block::Table(tb));
    }
    if let Some(tb) = book_table(t) {
        d.blocks.push(Block::Table(tb));
    }
    if let Some(px) = t.digit_px {
        d.attrs.push((DIGIT_PX_ATTR.to_string(), numbers(px)));
    }
    // As the cells of a workbook: a space at the end is part of a value (a number format
    // such as `#,##0_ `)
    crate::adoc::write_sheets(&d)
}

fn cell(s: &str) -> Cellbox {
    Cellbox { paragraphs: Document::plain(s).paragraphs().cloned().collect(), ..Default::default() }
}

fn table(title: &str, heading: &[&str], rows: Vec<Vec<String>>) -> Option<Table> {
    if rows.is_empty() {
        return None;
    }
    let mut t = Table {
        title: Some(title.to_string()),
        header_row: true,
        rows: vec![heading.iter().map(|h| cell(h)).collect()],
        ..Default::default()
    };
    for r in rows {
        t.rows.push(r.iter().map(|x| cell(x)).collect());
    }
    Some(t)
}




/// 書式の定義。**(名前, 項目, 値)の縦長**です — 欄が 25 あるので横には並べません。
fn style_table(t: &BookTheme) -> Option<Table> {
    let mut rows: Vec<Vec<String>> = Vec::new();
    for (name, f) in &t.styles {
        let mut items = style::to_rows(f);
        // The format of a plain cell in a sheet with a format of its own: it says the default
        if items.is_empty() && t.style_at.iter().any(|(_, _, _, n)| n == name) {
            items.push(style::plain_row());
        }
        for (item, v) in items {
            rows.push(vec![name.clone(), item, v]);
        }
    }
    table(w("format"), &[w("name"), w("item"), w("value")], rows)
}

fn read_style(t: &mut BookTheme, rows: &[Vec<String>]) {
    let mut by_name: Vec<(String, Vec<(String, String)>)> = Vec::new();
    for row in rows {
        let name = pick(row, 0);
        if name.is_empty() {
            continue;
        }
        // A number format is taken as written: its spaces are part of it
        let value = if style::is_number_format(pick(row, 1)) {
            row.get(2).cloned().unwrap_or_default()
        } else {
            pick(row, 2).to_string()
        };
        let item = (pick(row, 1).to_string(), value);
        match by_name.iter_mut().find(|(n, _)| n == name) {
            Some((_, v)) => v.push(item),
            None => by_name.push((name.to_string(), vec![item])),
        }
    }
    for (name, items) in by_name {
        let f = style::from_rows(&items);
        match t.styles.iter_mut().find(|(n, _)| *n == name) {
            Some((_, g)) => *g = f,
            None => t.styles.push((name, f)),
        }
    }
}

/// どの範囲にどの書式を当てるか。
fn style_at_table(t: &BookTheme) -> Option<Table> {
    let mut rows: Vec<Vec<String>> = t
        .style_at
        .iter()
        .map(|(sheet, a, z, name)| {
            let range =
                if a == z { a.a1() } else { format!("{}:{}", a.a1(), z.a1()) };
            vec![sheet.clone(), range, name.clone()]
        })
        .collect();
    // Whole columns (`A:C`) and whole rows (`3:5`)
    let col_name = |c: u32| Pos::new(0, c).a1().trim_end_matches(|ch: char| ch.is_ascii_digit()).to_string();
    for (sheet, a, z, name) in &t.style_cols {
        rows.push(vec![sheet.clone(), format!("{}:{}", col_name(*a), col_name(*z)), name.clone()]);
    }
    for (sheet, a, z, name) in &t.style_rows {
        rows.push(vec![sheet.clone(), format!("{}:{}", a + 1, z + 1), name.clone()]);
    }
    table(w("format_applied"), &[w("sheets"), w("range"), w("format")], rows)
}

fn read_style_at(t: &mut BookTheme, rows: &[Vec<String>]) {
    for row in rows {
        let sheet = pick(row, 0);
        let range = pick(row, 1);
        let name = pick(row, 2);
        if sheet.is_empty() || range.is_empty() || name.is_empty() {
            continue;
        }
        // A whole column (`A:C`) or a whole row (`3:5`)
        if let Some((x, y)) = range.split_once(':') {
            let (x, y) = (x.trim(), y.trim());
            let letters = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphabetic());
            let digits = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
            if letters(x) && letters(y) {
                if let (Some(a), Some(z)) = (Pos::parse(&format!("{x}1")), Pos::parse(&format!("{y}1"))) {
                    t.style_cols.push((sheet.to_string(), a.col.min(z.col), a.col.max(z.col), name.to_string()));
                }
                continue;
            }
            if digits(x) && digits(y) {
                if let (Ok(a), Ok(z)) = (x.parse::<u32>(), y.parse::<u32>()) {
                    if a >= 1 && z >= 1 {
                        t.style_rows.push((sheet.to_string(), a.min(z) - 1, a.max(z) - 1, name.to_string()));
                    }
                }
                continue;
            }
        }
        let (a, z) = match range.split_once(':') {
            Some((a, z)) => (Pos::parse(a.trim()), Pos::parse(z.trim())),
            None => (Pos::parse(range), Pos::parse(range)),
        };
        if let (Some(a), Some(z)) = (a, z) {
            t.style_at.push((sheet.to_string(), a, z, name.to_string()));
        }
    }
}

/// ブック全体の見た目。**シートに紐づかない物**だけ置きます。
fn book_table(t: &BookTheme) -> Option<Table> {
    let mut rows: Vec<Vec<String>> = Vec::new();
    if !t.theme.is_empty() {
        rows.push(vec![w("theme_colors").into(), t.theme.join(",")]);
    }
    if let Some(v) = t.r1c1 {
        rows.push(vec![w("show_r1c1").into(), v.to_string()]);
    }
    table(w("workbook"), &[w("item"), w("value")], rows)
}

fn read_book(t: &mut BookTheme, rows: &[Vec<String>]) {
    for row in rows {
        match words::which(&["theme_colors", "show_r1c1"], pick(row, 0)) {
            Some("theme_colors") => {
                let c: Vec<String> =
                    pick(row, 1).split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect();
                if !c.is_empty() {
                    t.theme = c;
                }
            }
            Some("show_r1c1") => t.r1c1 = read_yes_no(pick(row, 1)),
            _ => {}
        }
    }
}

/// **保護中も許す操作の名前。** 表と `ProtectAllow` の欄を1対1で結びます。
///
/// 名前は Excel の「シートの保護」の小窓の言い方に寄せてあります。
/// **欄を足したらここにも足すこと** — `every_protect_flag_has_a_name` が
/// 数を確かめます。
pub const ALLOW_NAMES: &[(&str, fn(&mut ProtectAllow))] = &[
    ("select_locked_cells", |a| a.select_locked = true),
    ("select_unlocked_cells", |a| a.select_unlocked = true),
    ("format_cells", |a| a.format_cells = true),
    ("format_columns", |a| a.format_cols = true),
    ("format_rows", |a| a.format_rows = true),
    ("insert_columns", |a| a.insert_cols = true),
    ("insert_rows", |a| a.insert_rows = true),
    ("insert_hyperlinks", |a| a.insert_links = true),
    ("delete_columns", |a| a.delete_cols = true),
    ("delete_rows", |a| a.delete_rows = true),
    ("sort_2", |a| a.sort = true),
    ("use_autofilter", |a| a.autofilter = true),
    ("use_pivottable", |a| a.pivot = true),
    ("edit_objects", |a| a.objects = true),
];

/// 段の指定と畳んだ印を合わせて (位置, 段, 畳むか) の並びにする。
///
/// **どちらか片方しか無い所も落としません。** 畳むボタンの載る行には
/// 段の指定が無いことがあり、段だけ書くとその行の畳みが消えます。
fn outline_rows(
    levels: &std::collections::BTreeMap<u32, u8>,
    folded: &std::collections::BTreeSet<u32>,
) -> Vec<(u32, u8, bool)> {
    let mut at: Vec<u32> = levels.keys().copied().chain(folded.iter().copied()).collect();
    at.sort_unstable();
    at.dedup();
    at.iter()
        .map(|k| (*k, levels.get(k).copied().unwrap_or(0), folded.contains(k)))
        .collect()
}

/// いま許している操作の名前を並べる
fn allow_names(a: &ProtectAllow) -> Vec<String> {
    let on = [
        a.select_locked, a.select_unlocked, a.format_cells, a.format_cols, a.format_rows,
        a.insert_cols, a.insert_rows, a.insert_links, a.delete_cols, a.delete_rows,
        a.sort, a.autofilter, a.pivot, a.objects,
    ];
    ALLOW_NAMES
        .iter()
        .zip(on)
        .filter(|(_, yes)| *yes)
        .map(|((n, _), _)| n.to_string())
        .collect()
}

/// 名前の並びから許可を組み立てる。**知らない名前は黙って飛ばします**
fn allow_from(names: &[String]) -> ProtectAllow {
    // **全部切った所から組み立てます。** 既定の `ProtectAllow` は
    // 「ロックされたセルの選択」が入なので、`Default` から始めると
    // 表に書いていない許可が勝手に付きます
    let mut a = ProtectAllow {
        select_locked: false, select_unlocked: false, format_cells: false,
        format_cols: false, format_rows: false, insert_cols: false, insert_rows: false,
        insert_links: false, delete_cols: false, delete_rows: false, sort: false,
        autofilter: false, pivot: false, objects: false,
    };
    for n in names {
        // **どの言語で書かれていても受けます**
        if let Some((_, set)) = ALLOW_NAMES.iter().find(|(sym, _)| sym == n) {
            set(&mut a);
        }
    }
    a
}

/// 画面の設定。**シートを開いたときの見え方**です。
fn view_table(t: &BookTheme) -> Option<Table> {
    let rows: Vec<Vec<String>> = t
        .sheets
        .iter()
        .filter(|s| {
            s.freeze.is_some()
                || s.show_gridlines.is_some()
                || s.show_formulas.is_some()
                || s.rtl.is_some()
                || s.hidden.is_some()
                || s.tab_color.is_some()
        })
        .map(|s| {
            vec![
                s.name.clone(),
                s.freeze.map(|(r, c)| format!("{r},{c}")).unwrap_or_default(),
                yes_no(s.show_gridlines),
                yes_no(s.show_formulas),
                yes_no(s.rtl),
                yes_no(s.hidden),
                s.tab_color.clone().unwrap_or_default(),
            ]
        })
        .collect();
    table(
        w("view"),
        &[w("sheets"), w("freeze"), w("gridlines"), w("formula_2"), w("rtl"), w("hide"), w("tab_color")],
        rows,
    )
}

fn read_view(t: &mut BookTheme, rows: &[Vec<String>]) {
    for row in rows {
        let name = pick(row, 0);
        if name.is_empty() {
            continue;
        }
        let s = t.sheet(name);
        if let Some((r, c)) = pick(row, 1).split_once(',') {
            if let (Ok(r), Ok(c)) = (r.trim().parse(), c.trim().parse()) {
                s.freeze = Some((r, c));
            }
        }
        s.show_gridlines = read_yes_no(pick(row, 2)).or(s.show_gridlines);
        s.show_formulas = read_yes_no(pick(row, 3)).or(s.show_formulas);
        s.rtl = read_yes_no(pick(row, 4)).or(s.rtl);
        s.hidden = read_yes_no(pick(row, 5)).or(s.hidden);
        let color = pick(row, 6);
        if !color.is_empty() {
            s.tab_color = Some(color.to_string());
        }
        // **古い形(9列)も読みます。** 2026-08-28 まで、既定の幅と高さを
        // ここに置いていました。いまは列幅・行の高さの表に「既定」の行として
        // 入れます(「既定の列幅」という複合語は訳が引けないため)
        if let Ok(v) = pick(row, 7).parse() {
            s.default_col_width = Some(v);
        }
        if let Ok(v) = pick(row, 8).parse() {
            s.default_row_height = Some(v);
        }
    }
}

/// グループ化(アウトライン)。**1つの段に1行**です。
fn outline_table(t: &BookTheme) -> Option<Table> {
    let mut rows: Vec<Vec<String>> = Vec::new();
    for s in &t.sheets {
        for (r, lv, folded) in &s.row_outline {
            rows.push(vec![
                s.name.clone(), w("row").into(), (r + 1).to_string(),
                lv.to_string(), yes_no(Some(*folded)),
            ]);
        }
        for (c, lv, folded) in &s.col_outline {
            rows.push(vec![
                s.name.clone(), w("tmpl_column").into(), col_name(*c),
                lv.to_string(), yes_no(Some(*folded)),
            ]);
        }
    }
    table(w("tmpl_group"), &[w("sheets"), w("kind"), w("position"), w("level"), w("tmpl_collapsed")], rows)
}

fn read_outline(t: &mut BookTheme, rows: &[Vec<String>]) {
    for row in rows {
        let name = pick(row, 0);
        if name.is_empty() {
            continue;
        }
        let kind = pick(row, 1).to_string();
        let at = pick(row, 2).to_string();
        let Ok(level) = pick(row, 3).parse::<u8>() else { continue };
        let folded = read_yes_no(pick(row, 4)).unwrap_or(false);
        let s = t.sheet(name);
        match words::which(&["row", "tmpl_column"], &kind) {
            Some("row") => {
                if let Ok(n) = at.parse::<u32>() {
                    if n > 0 {
                        s.row_outline.push((n - 1, level, folded));
                    }
                }
            }
            Some("tmpl_column") => {
                if let Some(c) = col_index(&at) {
                    s.col_outline.push((c, level, folded));
                }
            }
            _ => {}
        }
    }
}

/// シートの保護。**許す操作は名前を並べます**(数の並びにしない —
/// テンプレートは人が読んで直す物です)。
fn protect_table(t: &BookTheme) -> Option<Table> {
    let rows: Vec<Vec<String>> = t
        .sheets
        .iter()
        .filter(|s| s.protected.is_some())
        .map(|s| {
            vec![
                s.name.clone(),
                yes_no(s.protected),
                // 記号を**画面の言語**にして並べます
                s.protect_allow
                    .clone()
                    .unwrap_or_default()
                    .iter()
                    .map(|sym| w(sym))
                    .collect::<Vec<_>>()
                    .join("、"),
                // **範囲ごとの保護**(2026-08-30)。`名前=範囲` を並べます
                s.protect_ranges
                    .iter()
                    .map(|(the_name, r)| if the_name.is_empty() { r.clone() } else { format!("{the_name}={r}") })
                    .collect::<Vec<_>>()
                    .join("、"),
            ]
        })
        .collect();
    table(
        w("tmpl_protect"),
        &[w("sheets"), w("tmpl_protect"), w("allowed_actions"), w("protected_ranges")],
        rows,
    )
}

fn read_protect(t: &mut BookTheme, rows: &[Vec<String>]) {
    for row in rows {
        let name = pick(row, 0);
        if name.is_empty() {
            continue;
        }
        let on = read_yes_no(pick(row, 1));
        // **どの言語で書かれていても記号に直します。** 知らない字はそのまま
        // 残し(黙って落とさない)、当てるときに飛ばします
        let syms: Vec<&str> = ALLOW_NAMES.iter().map(|(s, _)| *s).collect();
        let names: Vec<String> = pick(row, 2)
            .split(['、', ','])
            .map(|x| x.trim())
            .filter(|x| !x.is_empty())
            .map(|x| words::which(&syms, x).unwrap_or(x).to_string())
            .collect();
        // 範囲ごとの保護。`名前=範囲` か、範囲だけ
        let range_of: Vec<(String, String)> = pick(row, 3)
            .split(['、', ','])
            .map(|x| x.trim())
            .filter(|x| !x.is_empty())
            .map(|x| match x.split_once('=') {
                Some((the_name, r)) => (the_name.trim().to_string(), r.trim().to_string()),
                None => (String::new(), x.to_string()),
            })
            .collect();
        let s = t.sheet(name);
        s.protected = on.or(s.protected);
        if s.protected == Some(true) {
            s.protect_allow = Some(names);
        }
        if !range_of.is_empty() {
            s.protect_ranges = range_of;
        }
    }
}

/// 印刷の設定。**用紙の表と分けたのは、列が多くなりすぎるから**です。
fn print_table(t: &BookTheme) -> Option<Table> {
    let rows: Vec<Vec<String>> = t
        .sheets
        .iter()
        .filter(|s| {
            s.print_scale.is_some()
                || s.fit_to_w.is_some()
                || s.fit_to_h.is_some()
                || s.print_headings.is_some()
                || s.print_title_rows.is_some()
                || s.print_title_cols.is_some()
        })
        .map(|s| {
            vec![
                s.name.clone(),
                s.print_scale.map(|v| v.to_string()).unwrap_or_default(),
                // **紙に収める枚数は「横,縦」の1欄です**(固定枠と同じ書き方)。
                // 「横に収める」「縦に収める」を1語で持つと訳が引けません
                match (s.fit_to_w, s.fit_to_h) {
                    (None, None) => String::new(),
                    (a, b) => format!("{},{}", a.unwrap_or(0), b.unwrap_or(0)),
                },
                yes_no(s.print_headings),
                s.print_title_rows.map(|(a, b)| format!("{}:{}", a + 1, b + 1)).unwrap_or_default(),
                s.print_title_cols.map(|(a, b)| format!("{}:{}", col_name(a), col_name(b))).unwrap_or_default(),
            ]
        })
        .collect();
    table(
        w("print"),
        &[w("sheets"), w("scale"), w("fit_to_page"), w("row_col_headings"), w("title_rows"), w("title_cols")],
        rows,
    )
}

fn read_print(t: &mut BookTheme, rows: &[Vec<String>]) {
    for row in rows {
        let name = pick(row, 0);
        if name.is_empty() {
            continue;
        }
        let s = t.sheet(name);
        if let Ok(v) = pick(row, 1).parse() {
            s.print_scale = Some(v);
        }
        // **列は6つでも7つでも読みます。** 7つは古い形(横と縦が別の欄)、
        // 6つが今の形(「横,縦」の1欄)です
        let older = row.len() >= 7;
        if older {
            if let Ok(v) = pick(row, 2).parse() {
                s.fit_to_w = Some(v);
            }
            if let Ok(v) = pick(row, 3).parse() {
                s.fit_to_h = Some(v);
            }
        } else if let Some((a, b)) = pick(row, 2).split_once(',') {
            if let Ok(v) = a.trim().parse() {
                s.fit_to_w = Some(v);
            }
            if let Ok(v) = b.trim().parse() {
                s.fit_to_h = Some(v);
            }
        }
        let z = if older { 1 } else { 0 };
        s.print_headings = read_yes_no(pick(row, 3 + z)).or(s.print_headings);
        s.print_title_rows = read_rows(pick(row, 4 + z)).or(s.print_title_rows);
        s.print_title_cols = read_cols(pick(row, 5 + z)).or(s.print_title_cols);
    }
}

/// 手で入れた改ページ。**行は番号、列は綴りの名前**で書きます
/// (画面の見出しと同じ言い方にするため)。
fn break_table(t: &BookTheme) -> Option<Table> {
    let rows: Vec<Vec<String>> = t
        .sheets
        .iter()
        .filter(|s| !s.row_breaks.is_empty() || !s.col_breaks.is_empty())
        .map(|s| {
            vec![
                s.name.clone(),
                s.row_breaks.iter().map(|r| (r + 1).to_string()).collect::<Vec<_>>().join(","),
                s.col_breaks.iter().map(|c| col_name(*c)).collect::<Vec<_>>().join(","),
            ]
        })
        .collect();
    table(w("page_break"), &[w("sheets"), w("row"), w("tmpl_column")], rows)
}

fn read_break(t: &mut BookTheme, rows: &[Vec<String>]) {
    for row in rows {
        let name = pick(row, 0);
        if name.is_empty() {
            continue;
        }
        let s = t.sheet(name);
        let rb: Vec<u32> = pick(row, 1)
            .split(',')
            .filter_map(|x| x.trim().parse::<u32>().ok())
            .filter(|n| *n > 0)
            .map(|n| n - 1)
            .collect();
        if !rb.is_empty() {
            s.row_breaks = rb;
        }
        let cb: Vec<u32> = pick(row, 2).split(',').filter_map(|x| col_index(x.trim())).collect();
        if !cb.is_empty() {
            s.col_breaks = cb;
        }
    }
}

/// ヘッダーとフッター。**1つの位置に1行**です。
///
/// 「奇数と偶数を分ける」「先頭の頁を分ける」の入切は、その位置の行が
/// あるかどうかで表します。**字が空でも行があれば入**です — 分ける指定を
/// して中身を書いていない状態は、本家にもあるためです。
fn hf_table(t: &BookTheme) -> Option<Table> {
    let mut rows: Vec<Vec<String>> = Vec::new();
    for s in &t.sheets {
        for (label, v) in [(w("header"), &s.header), (w("footer"), &s.footer)] {
            if let Some(x) = v {
                rows.push(vec![s.name.clone(), label.into(), w("all_pages").into(), x.clone()]);
            }
        }
        if s.hf_diff_odd_even == Some(true) {
            for (label, v) in [(w("header"), &s.header_even), (w("footer"), &s.footer_even)] {
                rows.push(vec![
                    s.name.clone(),
                    label.into(),
                    w("even_page").into(),
                    v.clone().unwrap_or_default(),
                ]);
            }
        }
        if s.hf_diff_first == Some(true) {
            for (label, v) in [(w("header"), &s.header_first), (w("footer"), &s.footer_first)] {
                rows.push(vec![
                    s.name.clone(),
                    label.into(),
                    w("first_page").into(),
                    v.clone().unwrap_or_default(),
                ]);
            }
        }
    }
    table(
        w("header_footer"),
        &[w("sheets"), w("position"), w("format_applied"), w("tmpl_text")],
        rows,
    )
}

fn read_hf(t: &mut BookTheme, rows: &[Vec<String>]) {
    for row in rows {
        let name = pick(row, 0);
        if name.is_empty() {
            continue;
        }
        let where_at = pick(row, 1).to_string();
        // **列は3つでも4つでも読みます。** 3つは古い形(位置に
        // 「偶数ヘッダー」のような複合語が入っている)、4つが今の形です
        let (target, text) = if row.len() >= 4 {
            (pick(row, 2).to_string(), pick(row, 3).to_string())
        } else {
            (String::new(), pick(row, 2).to_string())
        };
        let s = t.sheet(name);
        const SPOTS: &[&str] = &[
            "header", "footer", "header_even", "footer_even", "header_first", "footer_first",
        ];
        const TARGETS: &[&str] = &["all_pages", "even_page", "first_page"];
        let where_to = words::which(SPOTS, &where_at);
        let when = words::which(TARGETS, &target).unwrap_or("all_pages");
        match (where_to, when) {
            (Some("header"), "all_pages") => s.header = Some(text),
            (Some("footer"), "all_pages") => s.footer = Some(text),
            (Some("header"), "even_page") | (Some("header_even"), _) => {
                s.header_even = Some(text);
                s.hf_diff_odd_even = Some(true);
            }
            (Some("footer"), "even_page") | (Some("footer_even"), _) => {
                s.footer_even = Some(text);
                s.hf_diff_odd_even = Some(true);
            }
            (Some("header"), "first_page") | (Some("header_first"), _) => {
                s.header_first = Some(text);
                s.hf_diff_first = Some(true);
            }
            (Some("footer"), "first_page") | (Some("footer_first"), _) => {
                s.footer_first = Some(text);
                s.hf_diff_first = Some(true);
            }
            _ => {}
        }
    }
}

/// 入切を字に。指定なしは空
fn yes_no(v: Option<bool>) -> String {
    match v {
        Some(true) => "true".into(),
        Some(false) => "false".into(),
        None => String::new(),
    }
}

fn read_yes_no(s: &str) -> Option<bool> {
    match s.to_ascii_lowercase().as_str() {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

/// `1:1` を (0, 0) に。空なら None
fn read_rows(s: &str) -> Option<(u32, u32)> {
    let (a, b) = s.split_once(':')?;
    let a: u32 = a.trim().parse().ok()?;
    let b: u32 = b.trim().parse().ok()?;
    (a > 0 && b > 0).then(|| (a - 1, b - 1))
}

/// `A:A` を (0, 0) に。空なら None
fn read_cols(s: &str) -> Option<(u32, u32)> {
    let (a, b) = s.split_once(':')?;
    Some((col_index(a.trim())?, col_index(b.trim())?))
}

/// 数を字にする(整数はそのまま、小数は要るぶんだけ)
fn numbers(v: f32) -> String {
    if (v - v.round()).abs() < 0.005 {
        format!("{}", v.round() as i64)
    } else {
        format!("{v:.2}")
    }
}

fn paper_table(t: &BookTheme) -> Option<Table> {
    let rows: Vec<Vec<String>> = t
        .sheets
        .iter()
        .filter(|s| {
            s.paper_size.is_some()
                || s.landscape.is_some()
                || s.margins_mm.is_some()
                || s.print_gridlines.is_some()
                || s.h_centered.is_some()
                || s.v_centered.is_some()
                || s.zoom_scale.is_some()
        })
        .map(|s| {
            vec![
                s.name.clone(),
                s.paper_size.map(paper_name).unwrap_or_default(),
                match s.landscape {
                    Some(true) => w("landscape_2").into(),
                    Some(false) => w("portrait").into(),
                    None => String::new(),
                },
                s.margins_mm.map(|(l, r, tp, b)| format!("{},{},{},{}", numbers(l), numbers(r), numbers(tp), numbers(b))).unwrap_or_default(),
                match s.print_gridlines {
                    Some(true) => "true".into(),
                    Some(false) => "false".into(),
                    None => String::new(),
                },
                s.zoom_scale.map(|z| z.to_string()).unwrap_or_default(),
                match (s.h_centered, s.v_centered) {
                    (None, None) => String::new(),
                    (h, v) => format!("{},{}",
                        if h == Some(true) { "true" } else { "false" },
                        if v == Some(true) { "true" } else { "false" }),
                },
            ]
        })
        .collect();
    table(w("paper"), &[w("sheets"), w("size"), w("orientation"), w("margins"), w("gridlines"), w("tmpl_zoom"), w("centered")], rows)
}

fn width_table(t: &BookTheme) -> Option<Table> {
    let mut rows = Vec::new();
    for s in &t.sheets {
        // **既定の幅は「既定」という列の名で置きます。** 「既定の列幅」を
        // 1語で持つと、どの製品も持たない言い方なので訳が引けません
        if let Some(v) = s.default_col_width {
            rows.push(vec![s.name.clone(), w("default_2").into(), numbers(v)]);
        }
        for (c, w) in &s.col_width {
            rows.push(vec![s.name.clone(), col_name(*c), numbers(*w)]);
        }
    }
    table(w("col_width"), &[w("sheets"), w("tmpl_column"), w("width_2")], rows)
}

fn height_table(t: &BookTheme) -> Option<Table> {
    let mut rows = Vec::new();
    for s in &t.sheets {
        if let Some(v) = s.default_row_height {
            rows.push(vec![s.name.clone(), w("default_2").into(), numbers(v)]);
        }
        for (r, h) in &s.row_height {
            rows.push(vec![s.name.clone(), (r + 1).to_string(), numbers(*h)]);
        }
    }
    table(w("row_height"), &[w("sheets"), w("row"), w("height")], rows)
}

/// 列の番号を A1 の綴りの列の名にする(0 → A)
fn col_name(c: u32) -> String {
    let a1 = Pos::new(0, c).a1();
    a1.trim_end_matches(|ch: char| ch.is_ascii_digit()).to_string()
}

/// 用紙の番号を名前に(xlsx の番号は Excel の決め)
fn paper_name(n: u32) -> String {
    match n {
        8 => "A3".into(),
        9 => "A4".into(),
        11 => "A5".into(),
        12 => "B4".into(),
        13 => "B5".into(),
        1 => "Letter".into(),
        5 => "Legal".into(),
        // 知らない番号は**番号のまま返す**(黙って A4 にしない)
        other => other.to_string(),
    }
}

fn paper_no(s: &str) -> Option<u32> {
    match s.trim().to_ascii_uppercase().as_str() {
        "A3" => Some(8),
        "A4" => Some(9),
        "A5" => Some(11),
        "B4" => Some(12),
        "B5" => Some(13),
        "LETTER" => Some(1),
        "LEGAL" => Some(5),
        other => other.parse().ok(),
    }
}

// ---------- 読む ----------

/// テンプレートの字を読む。知らない表は**黙って飛ばします**
/// (テンプレートには writer 向けの節も混じるため)。
pub fn parse(src: &str) -> Result<BookTheme, String> {
    let doc = crate::adoc::parse(src)?;
    let mut t = BookTheme::default();
    // Out of range or not a number: as if absent (read as the default)
    t.digit_px = doc
        .attrs
        .iter()
        .find(|(k, _)| k == DIGIT_PX_ATTR)
        .and_then(|(_, v)| v.trim().parse::<f32>().ok())
        .filter(|px| (1.0..=64.0).contains(px));
    for b in &doc.blocks {
        let Block::Table(tb) = b else { continue };
        let Some(title) = tb.title.as_deref() else { continue };
        let rows = tb.text_rows();
        // 1行目は見出し
        let body = if tb.header_row && !rows.is_empty() { &rows[1..] } else { &rows[..] };
        // **どの言語で書かれた題でも受けます。** 配られたテンプレートを
        // 別の国の人が開いても読めないと困るためです(2026-08-26 発注者
        // 「テンプレートは、各国語版が必要です」)
        const TITLES: &[&str] = &[
            "paper", "col_width", "row_height", "print", "page_break", "header_footer",
            "view", "tmpl_group", "tmpl_protect", "format", "format_applied", "workbook",
        ];
        match words::which(TITLES, title) {
            Some("paper") => read_paper(&mut t, body),
            Some("col_width") => read_width(&mut t, body),
            Some("row_height") => read_height(&mut t, body),
            Some("print") => read_print(&mut t, body),
            Some("page_break") => read_break(&mut t, body),
            Some("header_footer") => read_hf(&mut t, body),
            Some("view") => read_view(&mut t, body),
            Some("tmpl_group") => read_outline(&mut t, body),
            Some("tmpl_protect") => read_protect(&mut t, body),
            Some("format") => read_style(&mut t, body),
            Some("format_applied") => read_style_at(&mut t, body),
            Some("workbook") => read_book(&mut t, body),
            _ => {}
        }
    }
    Ok(t)
}

fn pick(row: &[String], i: usize) -> &str {
    row.get(i).map(|s| s.trim()).unwrap_or("")
}

fn read_paper(t: &mut BookTheme, rows: &[Vec<String>]) {
    for row in rows {
        let name = pick(row, 0);
        if name.is_empty() {
            continue;
        }
        let s = t.sheet(name);
        let size = pick(row, 1);
        if !size.is_empty() {
            s.paper_size = paper_no(size);
        }
        match words::which(&["landscape_2", "portrait"], pick(row, 2)) {
            Some("landscape_2") => s.landscape = Some(true),
            Some("portrait") => s.landscape = Some(false),
            _ => {}
        }
        let margins: Vec<f32> = pick(row, 3).split(',').filter_map(|x| x.trim().parse().ok()).collect();
        if margins.len() == 4 {
            s.margins_mm = Some((margins[0], margins[1], margins[2], margins[3]));
        } else if margins.len() == 1 {
            // 1つだけなら四方とも同じ
            s.margins_mm = Some((margins[0], margins[0], margins[0], margins[0]));
        }
        match pick(row, 4).to_ascii_lowercase().as_str() {
            "true" => s.print_gridlines = Some(true),
            "false" => s.print_gridlines = Some(false),
            _ => {}
        }
        if let Ok(z) = pick(row, 5).parse() {
            s.zoom_scale = Some(z);
        }
        let inner_xml = pick(row, 6);
        if !inner_xml.is_empty() {
            let mut it = inner_xml.split(',');
            s.h_centered = Some(it.next().is_some_and(|v| v.trim() == "true"));
            s.v_centered = Some(it.next().is_some_and(|v| v.trim() == "true"));
        }
    }
}

fn read_width(t: &mut BookTheme, rows: &[Vec<String>]) {
    for row in rows {
        let name = pick(row, 0);
        if name.is_empty() {
            continue;
        }
        let Ok(w) = pick(row, 2).parse::<f32>() else { continue };
        // 列の欄が「既定」なら、そのシートの既定の幅
        if words::is("default_2", pick(row, 1)) {
            t.sheet(name).default_col_width = Some(w);
            continue;
        }
        let Some(c) = col_index(pick(row, 1)) else { continue };
        t.sheet(name).col_width.push((c, w));
    }
}

fn read_height(t: &mut BookTheme, rows: &[Vec<String>]) {
    for row in rows {
        let name = pick(row, 0);
        if name.is_empty() {
            continue;
        }
        let Ok(h) = pick(row, 2).parse::<f32>() else { continue };
        if words::is("default_2", pick(row, 1)) {
            t.sheet(name).default_row_height = Some(h);
            continue;
        }
        let Ok(r) = pick(row, 1).parse::<u32>() else { continue };
        if r >= 1 {
            t.sheet(name).row_height.push((r - 1, h));
        }
    }
}

/// 列の名(`A`)を番号に。`Pos::parse` に1行目を足して解かせます
fn col_index(s: &str) -> Option<u32> {
    let s = s.trim();
    if s.is_empty() || !s.chars().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    Pos::parse(&format!("{s}1")).map(|p| p.col)
}

/// このブックのフォルダのテンプレートを探す。
///
/// 名前の決めは DESIGN「ファイルの名前 — 二重の拡張子で種類を言う」
/// (2026-08-18 発注者)。*見た目の元は `名前.tmpl.adoc`* です。
///
/// **フォルダの既定は `.tmpl.adoc` が1枚ならそれ。** 何枚もあるときは
/// どれを使うか決められないので `None` を返します(黙って1枚目を選ばない —
/// 書き出し先ごとに `web.tmpl.adoc` `print.tmpl.adoc` と分ける使い方が
/// あるので、選ぶのは人の仕事です)。
pub fn find_for(book: &std::path::Path) -> Option<std::path::PathBuf> {
    let dir = book.parent().unwrap_or(std::path::Path::new("."));
    let mut cands: Vec<std::path::PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.ends_with(".tmpl.adoc")))
        .collect();
    cands.sort();
    (cands.len() == 1).then(|| cands.remove(0))
}

/// The look file of a workbook folder by name, as the text formats of a folder are found
/// ([`crate::theme::find_in_folder`]): `書式/<name>.tmpl.adoc`, then the old `<name>.tmpl.adoc`
/// beside the book. Without a name: `書式/標準.tmpl.adoc`. `None` when the folder has none.
pub fn find_named(dir: &std::path::Path, name: Option<&str>) -> Option<std::path::PathBuf> {
    let n = name.unwrap_or(crate::theme::STANDARD);
    let file = format!("{n}.tmpl.adoc");
    let mut c = vec![dir.join(crate::theme::FORMAT_DIR).join(&file)];
    if name.is_some() {
        c.push(dir.join(&file));
    }
    c.into_iter().find(|p| p.is_file())
}

/// The path of a look file to be **newly placed** for this workbook: `書式/標準.tmpl.adoc` in
/// the workbook's folder. The folder `書式` is made by the one who writes.
pub fn default_path(book: &std::path::Path) -> std::path::PathBuf {
    book.parent()
        .unwrap_or(std::path::Path::new("."))
        .join(crate::theme::FORMAT_DIR)
        .join(format!("{}.tmpl.adoc", crate::theme::STANDARD))
}

/// The suffix of the file of a format of a workbook (`書式/名前.tmpl.adoc`)
pub const FORMAT_SUFFIX: &str = ".tmpl.adoc";

/// The names of the formats of a workbook folder (`<folder>/書式/*.tmpl.adoc`). `標準` comes
/// first **always**: a workbook without a name uses it, whether the file exists or not. The
/// shared formats of the machine are not read for a workbook (its look holds values tied to
/// the workbook, such as column widths).
pub fn format_names(dir: &std::path::Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir.join(crate::theme::FORMAT_DIR))
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok())
        .filter(|e| e.path().is_file())
        .filter_map(|e| e.file_name().to_str().and_then(|n| n.strip_suffix(FORMAT_SUFFIX)).map(str::to_string))
        .filter(|n| !n.is_empty() && n != crate::theme::STANDARD)
        .collect();
    v.sort_by_key(|n| n.to_lowercase());
    v.insert(0, crate::theme::STANDARD.to_string());
    v
}

/// The name a format is kept under: `標準` and an empty name are no name (the line `:書式:` is
/// taken away).
pub fn clean_format_name(name: Option<&str>) -> Option<String> {
    name.map(str::trim).filter(|n| !n.is_empty() && *n != crate::theme::STANDARD).map(str::to_string)
}

/// Makes the workbook use the format `name` (`None` or `標準`: the standard of the folder)
/// and puts its look on the workbook: the widths and heights of the old look are cleared and
/// the look of the file is applied (column widths, row heights, cell formats, page setup).
/// Returns the file the look was read from; `None` when the folder has no file for the name
/// (then only the name changes and the look stays as it is). A named format that has no file,
/// or one that cannot be read, is an error and nothing changes.
pub fn use_format(book: &mut Book, dir: &std::path::Path, name: Option<&str>) -> Result<Option<std::path::PathBuf>, String> {
    let name = clean_format_name(name);
    let file = find_named(dir, name.as_deref());
    if file.is_none() && name.is_some() {
        return Err(format!("no format named {}", name.unwrap_or_default()));
    }
    let theme = match &file {
        Some(f) => {
            let text = std::fs::read_to_string(f).map_err(|e| format!("{}: {e}", f.display()))?;
            Some(parse(&text).map_err(|e| format!("{}: {e}", f.display()))?)
        }
        None => None,
    };
    book.format = name;
    if let Some(t) = theme {
        for s in &mut book.sheets {
            strip(s);
        }
        apply(&t, book);
    }
    Ok(file)
}

/// Copies the format the workbook uses to `書式/<to>.tmpl.adoc` of the folder, and returns the
/// file. The copy is the file of the format when there is one, else the look the workbook
/// has now, so it says the whole look by itself. A name that exists already is an error and
/// nothing is overwritten.
pub fn copy_format(book: &Book, dir: &std::path::Path, to: &str) -> Result<std::path::PathBuf, String> {
    crate::theme::check_name(to)?;
    if to == crate::theme::STANDARD || format_names(dir).iter().any(|n| n == to) || find_named(dir, Some(to)).is_some() {
        return Err(format!("a format named {to} exists already"));
    }
    let text = match find_named(dir, book.format.as_deref()) {
        Some(f) => std::fs::read_to_string(&f).map_err(|e| format!("{}: {e}", f.display()))?,
        None => write(&from_book(book)),
    };
    let at = dir.join(crate::theme::FORMAT_DIR).join(format!("{to}{FORMAT_SUFFIX}"));
    std::fs::create_dir_all(dir.join(crate::theme::FORMAT_DIR)).map_err(|e| e.to_string())?;
    std::fs::write(&at, text).map_err(|e| format!("{}: {e}", at.display()))?;
    Ok(at)
}

/// 見た目を落とさずに済むよう、`Sheet` から見た目だけを消す。
/// `.adoc` に書くときに使います(意味だけを書くため)。
pub fn strip(s: &mut Sheet) {
    s.col_mm.clear();
    s.col_xlsx.clear();
    s.row_height.clear();
}

#[cfg(test)]
#[allow(non_snake_case)]
mod tests {
    use super::*;
    use book::Cell;

    fn ledger() -> Book {
        let mut b = Book::new();
        b.sheets[0].name = "売上台帳".into();
        b.sheets[0].set(Pos::parse("A1").unwrap(), Cell::input("月"));
        let bs = b.col_basis;
        b.sheets[0].set_col_xlsx(0, 20.0, &bs);
        b.sheets[0].set_col_xlsx(3, 12.5, &bs);
        b.sheets[0].row_height.insert(0, 24.0);
        b.sheets[0].paper_size = Some(9);
        b.sheets[0].landscape = true;
        b.sheets[0].margins_mm = Some((20.0, 20.0, 15.0, 15.0));
        b
    }

    #[test]
    fn dates_that_were_read_need_no_look() {
        let src = "= 台帳\n\n.予定\n|===\n|日 |時刻 |値\n\n|2026-01-31 |2026-01-31 13:05:07 |38:30:00\n|===\n";
        let (mut b, _) = crate::book_adoc::parse(src).unwrap();
        crate::col_fit::widen_all(&mut b);
        assert!(!b.sheets[0].col_mm.is_empty(), "the column of the long date is wider");
        assert!(from_book(&b).is_empty());
        // Another format, or a width that a person gave, is in the look
        let p = Pos::parse("A2").unwrap();
        b.sheets[0].cells.get_mut(&p).unwrap().fmt.number_format = Some("m/d".into());
        assert_eq!(from_book(&b).style_at.len(), 1);
        b.sheets[0].cells.get_mut(&p).unwrap().fmt.number_format = Some("yyyy/m/d".into());
        b.sheets[0].col_mm.insert(1, 50.0);
        assert_eq!(from_book(&b).sheets[0].col_width.len(), 1);
    }

    #[test]
    fn the_written_text_is_a_table() {
        let _lang = crate::font::lang_lock();
        // **言語を名乗ります。** 日本語の題を当てにしているので、
        // 既定まかせだと落ちます(2026-08-31 から、どれも無ければ
        // アメリカ英語です)
        crate::font::set_default_language("ja");
        let src = write(&from_book(&ledger()));
        assert!(src.contains(".用紙"), "用紙の表が無い:\n{src}");
        assert!(src.contains(".列幅"), "列幅の表が無い:\n{src}");
        assert!(src.contains("|売上台帳 |A |20"), "列幅の行が無い:\n{src}");
        assert!(src.contains("A4"), "用紙の名前が番号のまま:\n{src}");
    }

    #[test]
    fn the_look_survives_a_round_trip() {
        let _lang = crate::font::lang_lock();
        // **言語を名乗ります。** 日本語の題を当てにしているので、
        // 既定まかせだと落ちます(2026-08-31 から、どれも無ければ
        // アメリカ英語です)
        crate::font::set_default_language("ja");
        let from = from_book(&ledger());
        let back = parse(&write(&from)).expect("読めない");
        assert_eq!(back, from, "往復で見た目が変わった");
    }

    /// A format on whole columns or rows is one range in the table (`A:B`, `3:5`), not a range
    /// for every cell, and it comes back as column and row formats
    #[test]
    fn a_format_on_whole_columns_and_rows_is_one_range_each_and_comes_back() {
        let mut b = Book::new();
        let red = CellFormat { fill: Some("FF0000".into()), ..Default::default() };
        let bold = CellFormat { bold: true, ..Default::default() };
        for c in [0, 1, 4] {
            b.sheets[0].col_fmt.insert(c, red.clone());
        }
        for r in [2, 3, 4] {
            b.sheets[0].row_fmt.insert(r, bold.clone());
        }
        let text = write(&from_book(&b));
        assert!(text.contains("A:B") && text.contains("E:E") && text.contains("3:5"), "{text}");
        assert!(text.lines().count() < 40, "{text}");
        let mut back = Book::new();
        apply(&parse(&text).unwrap(), &mut back);
        assert_eq!(back.sheets[0].col_fmt, b.sheets[0].col_fmt);
        assert_eq!(back.sheets[0].row_fmt, b.sheets[0].row_fmt);
        assert!(back.sheets[0].cells.is_empty());
    }

    /// The cells of a coloured column have the colour from the column: no range for each of
    /// them, and a cell read with no look of its own gets it back
    #[test]
    fn the_cells_of_a_coloured_column_are_not_written_one_by_one() {
        let mut b = Book::new();
        let red = CellFormat { fill: Some("FF0000".into()), ..Default::default() };
        b.sheets[0].col_fmt.insert(0, red.clone());
        b.sheets[0].set(Pos::new(0, 0), Cell::input("x"));
        b.sheets[0].set(Pos::new(1, 0), Cell::input("y"));
        let bold = CellFormat { bold: true, fill: Some("FF0000".into()), ..Default::default() };
        b.sheets[0].set(Pos::new(2, 0), Cell { fmt: bold.clone(), ..Cell::input("z") });
        let t = from_book(&b);
        assert_eq!(t.style_at.len(), 1, "{:?}", t.style_at);
        let mut back = Book::new();
        back.sheets[0].set(Pos::new(0, 0), Cell::input("x"));
        back.sheets[0].set(Pos::new(1, 0), Cell::input("y"));
        back.sheets[0].set(Pos::new(2, 0), Cell::input("z"));
        apply(&parse(&write(&t)).unwrap(), &mut back);
        assert_eq!(back.sheets[0].get(Pos::new(0, 0)).unwrap().fmt, red);
        assert_eq!(back.sheets[0].get(Pos::new(1, 0)).unwrap().fmt, red);
        assert_eq!(back.sheets[0].get(Pos::new(2, 0)).unwrap().fmt, bold);
    }

    /// The format of the sheet is one range over all columns; a plain cell in such a sheet stays plain
    #[test]
    fn the_format_of_a_sheet_comes_back_and_plain_cells_stay_plain() {
        let mut b = Book::new();
        let mid = CellFormat { valign: book::VAlign::Middle, ..Default::default() };
        b.sheets[0].base_fmt = Some(mid.clone());
        b.sheets[0].set(Pos::new(0, 0), Cell::input("x"));
        b.sheets[0].set(Pos::new(1, 0), Cell::input("y"));
        b.sheets[0].cells.get_mut(&Pos::new(1, 0)).unwrap().fmt = Default::default();
        let mut back = Book::new();
        back.sheets[0].set(Pos::new(0, 0), Cell::input("x"));
        back.sheets[0].set(Pos::new(1, 0), Cell::input("y"));
        apply(&parse(&write(&from_book(&b))).unwrap(), &mut back);
        let s = &back.sheets[0];
        assert_eq!(s.base_fmt.as_ref(), Some(&mid));
        assert!(s.col_fmt.is_empty());
        assert_eq!(s.get(Pos::new(0, 0)).unwrap().fmt, mid);
        assert!(s.get(Pos::new(1, 0)).unwrap().fmt.is_plain());
    }

    /// **A cell whose text has parts of other sizes is written at the
    /// size of its longest part** (`sized_by_runs`), as the heading of the
    /// Ministry's resume form: 7 characters at 10pt, 36 at 9pt
    #[test]
    fn a_cell_takes_the_size_of_its_longest_part() {
        let mut b = Book::new();
        let at = Pos::parse("A1").unwrap();
        let head = "本人希望記入欄";
        let rest = "（特に給料・職種・勤務時間・勤務地・その他についての希望などがあれば記入）";
        let mut c = Cell::input(&format!("{head}{rest}"));
        c.fmt.size_c = Some(1000);
        b.sheets[0].set(at, c);
        let run = |t: &str, pt: f32| book::RichRun { text: t.into(), size_pt: Some(pt), ..Default::default() };
        b.sheets[0].rich_runs.insert(at, vec![run(head, 10.0), run(rest, 9.0)]);
        // A second cell in one size keeps its own
        let at2 = Pos::parse("B1").unwrap();
        let mut c2 = Cell::input("氏名");
        c2.fmt.size_c = Some(1000);
        b.sheets[0].set(at2, c2);
        let t = from_book(&b);
        let size_at = |p: Pos| {
            let (_, _, _, name) = t.style_at.iter().find(|(_, a, z, _)| *a <= p && p <= *z).expect("a style");
            t.styles.iter().find(|(n, _)| n == name).and_then(|(_, f)| f.size_c)
        };
        assert_eq!(size_at(at), Some(900));
        assert_eq!(size_at(at2), Some(1000));
    }

    /// A cell whose parts all share one size other than the cell's own is
    /// written at the parts' size, as the screen draws it. Two parts that
    /// differ only in colour, and a single part, both count
    #[test]
    fn a_cell_takes_the_size_its_parts_share() {
        let mut b = Book::new();
        let run = |t: &str, pt: f32, color: &str| book::RichRun {
            text: t.into(),
            size_pt: Some(pt),
            color: Some(color.into()),
            ..Default::default()
        };
        let a1 = Pos::parse("A1").unwrap();
        let mut c = Cell::input("注意事項あり");
        c.fmt.size_c = Some(1100);
        b.sheets[0].set(a1, c);
        b.sheets[0].rich_runs.insert(a1, vec![run("注意", 9.0, "FF0000"), run("事項あり", 9.0, "000000")]);
        let b1 = Pos::parse("B1").unwrap();
        let mut c = Cell::input("一言");
        c.fmt.size_c = Some(1100);
        b.sheets[0].set(b1, c);
        b.sheets[0].rich_runs.insert(b1, vec![run("一言", 14.0, "0000FF")]);
        let c1 = Pos::parse("C1").unwrap();
        let mut c = Cell::input("氏名");
        c.fmt.size_c = Some(1100);
        b.sheets[0].set(c1, c);
        let t = from_book(&b);
        let size_at = |p: Pos| {
            let (_, _, _, name) = t.style_at.iter().find(|(_, a, z, _)| *a <= p && p <= *z).expect("a style");
            t.styles.iter().find(|(n, _)| n == name).and_then(|(_, f)| f.size_c)
        };
        assert_eq!(size_at(a1), Some(900));
        assert_eq!(size_at(b1), Some(1400));
        assert_eq!(size_at(c1), Some(1100));
    }

    /// **当てるとブックに戻る。** 意味だけの `.adoc` と組み合わせる形
    #[test]
    fn applies_to_a_book() {
        let _lang = crate::font::lang_lock();
        // **言語を名乗ります。** 日本語の題を当てにしているので、
        // 既定まかせだと落ちます(2026-08-31 から、どれも無ければ
        // アメリカ英語です)
        crate::font::set_default_language("ja");
        let t = from_book(&ledger());
        let mut b = Book::new();
        b.sheets[0].name = "売上台帳".into();
        apply(&t, &mut b);
        let bs = b.col_basis;
        assert_eq!(b.sheets[0].col_xlsx_to_write(0, &bs), Some(20.0));
        assert_eq!(b.sheets[0].col_xlsx_to_write(3, &bs), Some(12.5));
        assert_eq!(b.sheets[0].col_mm.get(&3).copied(), Some(bs.chars_to_mm(12.5)));
        assert_eq!(b.sheets[0].row_height.get(&0), Some(&24.0));
        assert_eq!(b.sheets[0].paper_size, Some(9));
        assert!(b.sheets[0].landscape);
        assert_eq!(b.sheets[0].margins_mm, Some((20.0, 20.0, 15.0, 15.0)));
    }

    /// **The same file gives the same widths in every language** (2026-12-16).
    /// A look that does not say its basis is read in 7 pixels to a digit, not
    /// in what the language gives an unnamed font (8 for Japanese); a look
    /// that says it is read in that
    #[test]
    fn the_column_width_basis_does_not_depend_on_the_language() {
        let _lang = crate::font::lang_lock();
        let src = ".列幅\n|===\n|シート |列 |幅\n\n|売上台帳 |A |20\n|===\n";
        let src_8 = format!(":{DIGIT_PX_ATTR}: 8\n\n{src}");
        let widths = |lang: &str, text: &str| {
            crate::font::set_default_language(lang);
            let t = super::parse(text).expect("not readable");
            let mut b = Book::new();
            b.sheets[0].name = "売上台帳".into();
            apply(&t, &mut b);
            (b.sheets[0].col_mm[&0], b.col_basis.mdw)
        };
        let (ja, ja_mdw) = widths("ja", src);
        let (en, en_mdw) = widths("en", src);
        assert_eq!(ja, en, "a look without a basis changed with the language");
        assert_eq!((ja_mdw, en_mdw), (7.0, 7.0));
        // 20 digits of 7 pixels, with the padding Excel adds
        assert_eq!(ja, book::ColBasis::new(book::Platform::Windows, 5.25).chars_to_mm(20.0));
        // An explicit basis is honoured, in any language
        let (ja8, m) = widths("ja", &src_8);
        let (en8, _) = widths("en", &src_8);
        assert_eq!((ja8, m), (en8, 8.0));
        assert!(ja8 > ja * 1.1, "8 pixels must be wider than 7: {ja8} {ja}");
    }

    /// The basis a look is written with is the one its widths were turned
    /// with, and it comes back through the text
    #[test]
    fn the_column_width_basis_round_trips() {
        let _lang = crate::font::lang_lock();
        for em in [0.5_f32, 0.5562] {
            crate::font::set_default_language("en");
            let mut b = ledger();
            b.col_basis = book::ColBasis::new(book::Platform::Windows, 11.0 * em);
            let bs = b.col_basis;
            b.sheets[0].set_col_xlsx(0, 20.0, &bs);
            let src = write(&from_book(&b));
            assert!(src.contains(&format!(":{DIGIT_PX_ATTR}: {}", bs.mdw)), "{src}");
            let t = super::parse(&src).expect("not readable");
            assert_eq!(t.digit_px, Some(bs.mdw));
            // Read on a machine of the other language: the same millimetres
            crate::font::set_default_language("ja");
            let mut back = Book::new();
            back.sheets[0].name = "売上台帳".into();
            apply(&t, &mut back);
            assert_eq!(back.col_basis.mdw, bs.mdw);
            assert_eq!(back.sheets[0].col_mm.get(&0), b.sheets[0].col_mm.get(&0));
        }
    }

    /// 名前の合わないシートは**黙って飛ばす**(テンプレートは使い回せる)
    #[test]
    fn unknown_sheets_are_skipped() {
        let _lang = crate::font::lang_lock();
        // **言語を名乗ります。** 日本語の題を当てにしているので、
        // 既定まかせだと落ちます(2026-08-31 から、どれも無ければ
        // アメリカ英語です)
        crate::font::set_default_language("ja");
        let t = from_book(&ledger());
        let mut b = Book::new();
        b.sheets[0].name = "別の名前".into();
        apply(&t, &mut b);
        assert!(b.sheets[0].col_mm.is_empty(), "知らないシートに当ててしまった");
    }

    /// 知らない表は飛ばす(writer 向けの節が混じっていても落ちない)
    #[test]
    fn unknown_tables_are_skipped() {
        let _lang = crate::font::lang_lock();
        // **言語を名乗ります。** 日本語の題を当てにしているので、
        // 既定まかせだと落ちます(2026-08-31 から、どれも無ければ
        // アメリカ英語です)
        crate::font::set_default_language("ja");
        let t = parse(".スタイル\n|===\n|名前 |大きさ\n\n|見出し1 |16\n|===\n").expect("読めない");
        assert!(t.is_empty());
    }

    /// 余白は1つだけ書けば四方とも同じ
    #[test]
    fn one_margin_value_is_enough() {
        let _lang = crate::font::lang_lock();
        // **言語を名乗ります。** 日本語の題を当てにしているので、
        // 既定まかせだと落ちます(2026-08-31 から、どれも無ければ
        // アメリカ英語です)
        crate::font::set_default_language("ja");
        let t = parse(".用紙\n|===\n|シート |大きさ |向き |余白\n\n|表 |A4 |縦 |20\n|===\n").expect("読めない");
        assert_eq!(t.sheets[0].margins_mm, Some((20.0, 20.0, 20.0, 20.0)));
        assert_eq!(t.sheets[0].paper_size, Some(9));
        assert_eq!(t.sheets[0].landscape, Some(false));
    }

    /// 知らない用紙の番号は**番号のまま**(黙って A4 にしない)
    #[test]
    fn unknown_paper_keeps_its_number() {
        let _lang = crate::font::lang_lock();
        assert_eq!(paper_name(99), "99");
        assert_eq!(paper_no("99"), Some(99));
    }
}

/// **許す操作の名前が `ProtectAllow` の欄と1対1か。**
///
/// 欄を足して名前を足し忘れると、その許可はテンプレートで往復しません。
/// `types.rs` を読んで数を突き合わせます。
#[cfg(test)]
mod allow_names_watch {
    use super::ALLOW_NAMES;

    #[test]
    fn every_protect_flag_has_a_name() {
        let _lang = crate::font::lang_lock();
        // **言語を名乗ります。** 日本語の題を当てにしているので、
        // 既定まかせだと落ちます(2026-08-31 から、どれも無ければ
        // アメリカ英語です)
        crate::font::set_default_language("ja");
        let src = include_str!("../../book/src/types.rs");
        let head = "pub struct ProtectAllow {";
        let from = src.find(head).expect("ProtectAllow が無い");
        let body = &src[from + head.len()..];
        let to = body.find("\n}").expect("終わりが無い");
        let n = body[..to].lines().filter(|l| l.trim().starts_with("pub ")).count();
        assert_eq!(
            ALLOW_NAMES.len(),
            n,
            "ProtectAllow の欄は {n} 個、名前の表は {} 個。\
             足りない欄はテンプレートで往復しません",
            ALLOW_NAMES.len()
        );
    }

    #[test]
    fn the_names_do_not_repeat() {
        let _lang = crate::font::lang_lock();
        // **言語を名乗ります。** 日本語の題を当てにしているので、
        // 既定まかせだと落ちます(2026-08-31 から、どれも無ければ
        // アメリカ英語です)
        crate::font::set_default_language("ja");
        for (i, (a, _)) in ALLOW_NAMES.iter().enumerate() {
            for (b, _) in &ALLOW_NAMES[i + 1..] {
                assert_ne!(a, b, "同じ名前が2つある: 「{a}」");
            }
        }
    }
}

#[cfg(test)]
mod normal_font_tests {
    use super::*;

    #[test]
    fn the_normal_row_font_is_the_default_font_of_the_book() {
        let _lang = crate::font::lang_lock();
        crate::font::set_default_language("ja");
        let mut b = Book::default();
        b.default_font = Some(("Calibri".to_string(), 11.0));
        b.named_styles_new.push((
            "標準".to_string(),
            CellFormat { font: Some("Noto Serif CJK JP".to_string()), ..Default::default() },
        ));
        let src = write(&from_book(&b));
        assert!(src.contains("|標準 |書体 |Noto Serif CJK JP"), "{src}");
        let mut c = Book::default();
        apply(&parse(&src).unwrap(), &mut c);
        assert_eq!(c.default_font, Some(("Noto Serif CJK JP".to_string(), book::DEFAULT_CELL_PT)));
        // A book that says a size keeps it
        let mut d = Book::default();
        d.default_font = Some(("Calibri".to_string(), 10.5));
        apply(&parse(&src).unwrap(), &mut d);
        assert_eq!(d.default_font, Some(("Noto Serif CJK JP".to_string(), 10.5)));
    }
}

/// **テンプレートは各国語版になる**(2026-08-26 発注者)。
///
/// 書くときは画面の言語、読むときはどの言語でも受けます。配られた
/// テンプレートを別の国の人が開いても読めないと困るためです。
#[cfg(test)]
mod language_tests {
    use super::*;
    use crate::holes::filled_book;

    fn tmpl_in(lang: &str) -> String {
        crate::font::set_default_language(lang);
        write(&from_book(&filled_book()))
    }

    #[test]
    fn the_template_is_written_in_the_screen_language() {
        let _lang = crate::font::lang_lock();
        let ja = tmpl_in("ja");
        assert!(ja.contains(".用紙"), "日本語の題が出ない:\n{}", &ja[..200.min(ja.len())]);
        let de = tmpl_in("de");
        assert!(de.contains(".Papier"), "ドイツ語の題が出ない:\n{}", &de[..200.min(de.len())]);
        assert!(!de.contains(".用紙"), "ドイツ語なのに日本語の題が残っている");
        crate::font::set_default_language("ja");
    }

    #[test]
    fn a_template_written_in_another_language_still_reads() {
        let _lang = crate::font::lang_lock();
        // ドイツ語で書いて、日本語の画面で読む
        let de = tmpl_in("de");
        crate::font::set_default_language("ja");
        let t = parse(&de).expect("ドイツ語のテンプレートが読めない");
        let want = from_book(&filled_book());
        assert_eq!(t.sheets.len(), want.sheets.len(), "シートの数が合わない");
        let (a, b) = (&want.sheets[0], &t.sheets[0]);
        assert_eq!(b.paper_size, a.paper_size, "用紙の大きさが読めない");
        assert_eq!(b.landscape, a.landscape, "向きが読めない");
        assert_eq!(b.header, a.header, "ヘッダーが読めない");
        assert_eq!(b.protect_allow, a.protect_allow, "許す操作が読めない");
        assert_eq!(t.styles, want.styles, "書式が読めない");
    }

    #[test]
    fn every_language_round_trips() {
        let _lang = crate::font::lang_lock();
        for l in words::LANGS {
            let src = tmpl_in(l);
            crate::font::set_default_language(l);
            let back = parse(&src).unwrap_or_else(|e| panic!("{l}: 読めない: {e}"));
            assert_eq!(back, from_book(&filled_book()), "{l}: 往復で見た目が変わった");
        }
        crate::font::set_default_language("ja");
    }
}

/// **言葉の表が生成のとおりか。**
///
/// `engine/src/booktmpl/words.rs` は `ui/gen_tmpl_words.py` が起こします。
/// 手で直したり、生成し直し忘れたりすると、テンプレートの語が画面の文言と
/// 食い違います。
#[cfg(test)]
mod words_watch {
    use super::words;

    /// **古い形のヘッダーの表も読めます。**
    ///
    /// 2026-08-28 まで、位置の列に「偶数ヘッダー」のような複合語を
    /// 入れていました。どの製品も1語では持たない言い方で、訳が引けません。
    /// 位置(ヘッダー / フッター)と適用先(すべて / 偶数の頁 / 先頭の頁)の
    /// 2列に分けました。**配ってあるテンプレートが読めなくなると困る**ので、
    /// 3列の古い形も受けます。
    #[test]
    fn the_old_three_column_header_table_still_reads() {
        let _lang = crate::font::lang_lock();
        crate::font::set_default_language("ja");
        let older = "\
= テンプレート

.ヘッダーとフッター
|===
|シート |位置 |文字

|売上 |ヘッダー |&C題
|売上 |偶数ヘッダー |&L偶数
|売上 |先頭フッター |&L初頁
|===
";
        let t = super::parse(older).expect("古い形が読めない");
        let s = &t.sheets[0];
        assert_eq!(s.header.as_deref(), Some("&C題"), "ヘッダーが読めない");
        assert_eq!(s.header_even.as_deref(), Some("&L偶数"), "偶数のヘッダーが読めない");
        assert_eq!(s.footer_first.as_deref(), Some("&L初頁"), "先頭のフッターが読めない");
        assert_eq!(s.hf_diff_odd_even, Some(true), "偶数を分ける印が立たない");
        assert_eq!(s.hf_diff_first, Some(true), "先頭を分ける印が立たない");
    }

    /// **古い形の印刷・列幅の表も読めます。**
    ///
    /// 2026-08-28 に、複合語をやめるために表の形を2つ直しました。
    /// 配ってあるテンプレートが読めなくなると困るので、古い形も受けます。
    #[test]
    fn the_old_print_and_width_tables_still_read() {
        let _lang = crate::font::lang_lock();
        crate::font::set_default_language("ja");
        let older = "\
= テンプレート

.印刷
|===
|シート |倍率 |横に収める |縦に収める |行列番号 |タイトル行 |タイトル列

|売上 |90 |1 |0 |true |1:1 |A:A
|===

.画面
|===
|シート |固定 |目盛線 |数式 |右横書き |非表示 |見出しの色 |既定の列幅 |既定の行の高さ

|売上 | | | | | | |8.43 |13.50
|===
";
        let t = super::parse(older).expect("古い形が読めない");
        let s = &t.sheets[0];
        assert_eq!(s.print_scale, Some(90), "倍率");
        assert_eq!((s.fit_to_w, s.fit_to_h), (Some(1), Some(0)), "紙に収める枚数");
        assert_eq!(s.print_headings, Some(true), "行列番号");
        assert_eq!(s.print_title_rows, Some((0, 0)), "タイトル行");
        assert_eq!(s.default_col_width, Some(8.43), "既定の列幅");
        assert_eq!(s.default_row_height, Some(13.5), "既定の行の高さ");
    }

    #[test]
    fn every_symbol_the_template_uses_is_in_the_table() {
        let _lang = crate::font::lang_lock();
        // **言語を名乗ります。** 日本語の題を当てにしているので、
        // 既定まかせだと落ちます(2026-08-31 から、どれも無ければ
        // アメリカ英語です)
        crate::font::set_default_language("ja");
        // booktmpl.rs と style.rs が `w("…")` と `words::is("…", …)` で呼ぶ記号
        let src = concat!(include_str!("booktmpl.rs"), include_str!("booktmpl/style.rs"));
        let mut want: Vec<&str> = Vec::new();
        for (pat, skip) in [("w(\"", 3), ("words::is(\"", 11), ("words::text(\"", 13)] {
            let mut from = 0;
            while let Some(i) = src[from..].find(pat) {
                let a = from + i + skip;
                match src[a..].find('"') {
                    Some(j) => {
                        want.push(&src[a..a + j]);
                        from = a + j;
                    }
                    None => break,
                }
            }
        }
        // **この試験そのものの字も拾ってしまう**ので、記号の形をした物
        // (小文字と数字と下線)だけを見ます
        want.retain(|s| {
            !s.is_empty()
                && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
                && s.starts_with(|c: char| c.is_ascii_lowercase())
        });
        want.sort_unstable();
        want.dedup();
        for sym in want {
            assert!(
                words::WORDS.iter().any(|(k, _)| *k == sym),
                "記号「{sym}」が言葉の表に無い。\
                 ui/gen_tmpl_words.py の WORDS に足して生成し直してください"
            );
        }
    }

    /// **表に並べてある記号も確かめます。** `w("…")` と書かずに表へ入れた
    /// 記号(書式の項目・線種・揃え・許す操作)は、呼び出しの形を探すだけの
    /// 見張りでは見つかりません。表に無い記号は、そのまま見出しに出ます
    /// (2026-08-26 に `font_2` が出た)。
    #[test]
    fn the_symbols_in_the_lists_are_in_the_table() {
        let _lang = crate::font::lang_lock();
        // **言語を名乗ります。** 日本語の題を当てにしているので、
        // 既定まかせだと落ちます(2026-08-31 から、どれも無ければ
        // アメリカ英語です)
        crate::font::set_default_language("ja");
        let mut all = super::style::symbols();
        all.extend(super::ALLOW_NAMES.iter().map(|(s, _)| *s));
        for sym in all {
            assert!(
                words::WORDS.iter().any(|(k, _)| *k == sym),
                "記号「{sym}」が言葉の表に無い。テンプレートに記号がそのまま出ます"
            );
        }
    }

    #[test]
    fn the_table_has_fifteen_languages() {
        let _lang = crate::font::lang_lock();
        // **言語を名乗ります。** 日本語の題を当てにしているので、
        // 既定まかせだと落ちます(2026-08-31 から、どれも無ければ
        // アメリカ英語です)
        crate::font::set_default_language("ja");
        assert_eq!(words::LANGS.len(), 15, "言語の数が変わりました");
        assert!(words::LANGS.contains(&"ja") && words::LANGS.contains(&"en"));
    }

    /// **同じ字が2つの記号を指していないか。** 指していると読むときに
    /// 取り違えます。呼ぶ側は [`words::which`] に「この場所に来る記号」を
    /// 渡すので、**同じ場所に来る記号どうし**でぶつからなければ構いません。
    #[test]
    fn words_in_the_same_place_do_not_collide() {
        let _lang = crate::font::lang_lock();
        // **言語を名乗ります。** 日本語の題を当てにしているので、
        // 既定まかせだと落ちます(2026-08-31 から、どれも無ければ
        // アメリカ英語です)
        crate::font::set_default_language("ja");
        const PLACES: &[&[&str]] = &[
            &["paper", "col_width", "row_height", "print", "page_break", "header_footer",
              "view", "tmpl_group", "tmpl_protect", "format", "format_applied", "workbook"],
            &["landscape_2", "portrait"],
            &["header", "footer", "header_even", "footer_even", "header_first", "footer_first"],
            &["row", "tmpl_column"],
            &["theme_colors", "show_r1c1"],
            &["edge_top", "edge_bottom", "edge_left", "edge_right"],
            &["align_general", "left", "center", "right", "justify", "center_across", "distributed"],
            &["top", "center", "bottom", "distributed"],
            &["hairline", "dotted", "dash_dot_dot", "dash_dot", "dashed", "thin",
              "medium_dash_dot_dot", "medium_dash_dot", "medium_dashed", "medium",
              "thick", "double", "slant_dash_dot"],
        ];
        for place in PLACES {
            for (i, a) in place.iter().enumerate() {
                let Some((_, ta)) = words::WORDS.iter().find(|(k, _)| k == a) else {
                    panic!("記号「{a}」が表に無い")
                };
                for b in &place[i + 1..] {
                    let Some((_, tb)) = words::WORDS.iter().find(|(k, _)| k == b) else {
                        panic!("記号「{b}」が表に無い")
                    };
                    for (n, (x, y)) in words::LANGS.iter().zip(ta.iter().zip(tb.iter())) {
                        assert_ne!(x, y, "{n} で「{a}」と「{b}」が同じ字「{x}」になっています");
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod format_choice_tests {
    use super::*;
    use book::Cell;

    /// The text of a look depends on the language of the screen: hold it at Japanese
    fn ja() -> impl Sized {
        let lock = crate::font::lang_lock();
        crate::font::set_default_language("ja");
        lock
    }

    fn tmp(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("booktmpl-fmt-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("書式")).unwrap();
        d
    }

    fn look(h: f32) -> String {
        let mut b = Book::new();
        b.sheets[0].name = "売上".into();
        b.sheets[0].set(Pos::new(0, 0), Cell::input("x"));
        b.sheets[0].row_height.insert(0, h);
        write(&from_book(&b))
    }

    fn book() -> Book {
        let mut b = Book::new();
        b.sheets[0].name = "売上".into();
        b.sheets[0].set(Pos::new(0, 0), Cell::input("項目"));
        b
    }

    #[test]
    fn the_names_are_the_files_of_the_folder_with_the_standard_first() {
        let _lang = ja();
        let d = tmp("names");
        assert_eq!(format_names(&d), vec!["標準"]);
        std::fs::write(d.join("書式/b.tmpl.adoc"), look(20.0)).unwrap();
        std::fs::write(d.join("書式/A.tmpl.adoc"), look(20.0)).unwrap();
        std::fs::write(d.join("書式/標準.tmpl.adoc"), look(20.0)).unwrap();
        std::fs::write(d.join("書式/x.toml"), "").unwrap();
        assert_eq!(format_names(&d), vec!["標準", "A", "b"]);
        assert_eq!(clean_format_name(Some(" 標準 ")), None);
        assert_eq!(clean_format_name(Some("")), None);
        assert_eq!(clean_format_name(Some(" a ")), Some("a".to_string()));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn using_a_format_replaces_the_old_widths_and_heights_and_a_missing_one_changes_nothing() {
        let _lang = ja();
        let d = tmp("use");
        std::fs::write(d.join("書式/月次.tmpl.adoc"), look(30.0)).unwrap();
        let mut b = book();
        b.sheets[0].row_height.insert(5, 99.0);
        let at = use_format(&mut b, &d, Some("月次")).unwrap();
        assert_eq!(at, Some(d.join("書式/月次.tmpl.adoc")));
        assert_eq!(b.format.as_deref(), Some("月次"));
        assert_eq!(b.sheets[0].row_height.get(&0), Some(&30.0));
        assert_eq!(b.sheets[0].row_height.get(&5), None, "the old look is cleared");
        // A name with no file is an error and the book stays as it was
        assert!(use_format(&mut b, &d, Some("ない")).is_err());
        assert_eq!(b.format.as_deref(), Some("月次"));
        // 標準 with no file takes the name away and leaves the look
        assert_eq!(use_format(&mut b, &d, Some("標準")).unwrap(), None);
        assert_eq!((b.format.clone(), b.sheets[0].row_height.get(&0).copied()), (None, Some(30.0)));
        // A file that cannot be read changes nothing
        std::fs::write(d.join("書式/壊れ.tmpl.adoc"), [0xff, 0xfe, 0x00]).unwrap();
        assert!(use_format(&mut b, &d, Some("壊れ")).is_err());
        assert_eq!(b.format, None);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_copy_is_the_file_in_use_or_the_look_of_the_book_and_never_overwrites() {
        let _lang = ja();
        let d = tmp("copy");
        std::fs::write(d.join("書式/月次.tmpl.adoc"), look(30.0)).unwrap();
        let mut b = book();
        b.format = Some("月次".into());
        let at = copy_format(&b, &d, "週報").unwrap();
        assert_eq!(at, d.join("書式/週報.tmpl.adoc"));
        assert_eq!(std::fs::read_to_string(&at).unwrap(), look(30.0));
        assert!(copy_format(&b, &d, "週報").is_err(), "an existing name");
        assert!(copy_format(&b, &d, "月次").is_err());
        assert!(copy_format(&b, &d, "標準").is_err());
        assert!(copy_format(&b, &d, "a/b").is_err());
        assert!(copy_format(&b, &d, "").is_err());
        // With no file for the format, the copy holds the look the book has now
        b.format = None;
        b.sheets[0].row_height.insert(0, 44.0);
        let at = copy_format(&b, &d, "手元").unwrap();
        let t = parse(&std::fs::read_to_string(at).unwrap()).unwrap();
        assert_eq!(t.sheets[0].row_height, vec![(0, 44.0)]);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_format_line_goes_through_a_save_and_the_old_keys_are_read() {
        let _lang = ja();
        let mut b = book();
        b.format = Some("月次".into());
        let text = crate::book_adoc::write(&b);
        assert!(text.contains(":書式: 月次"), "{text}");
        let (back, _) = crate::book_adoc::parse(&text).unwrap();
        assert_eq!(back.format.as_deref(), Some("月次"));
        for key in ["template", "テンプレート"] {
            let old = text.replace(":書式:", &format!(":{key}:"));
            let (back, _) = crate::book_adoc::parse(&old).unwrap();
            assert_eq!(back.format.as_deref(), Some("月次"), "{key}");
        }
        b.format = None;
        assert!(!crate::book_adoc::write(&b).contains("書式:"));
    }
}

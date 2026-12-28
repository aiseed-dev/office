//! **ピボットの集計。** polars(Rust)で回します。
//!
//! 2026-08-29 発注者「ピボットの処理は polars をつかって。polars が
//! rust のライブラリーもあるのでは」。
//!
//! いままでは Python の polars を**別プロセスで**呼んでいました
//! (`pyrun::PIVOT_PY`)。動いているアプリからしか使えず、
//! `pip install officework` した人は集計できません。ここに移すと、
//! エンジンだけで回ります。
//!
//! # 何を受けて何を返すか
//!
//! 受けるのは**字の表**(見出しの行 + 中身の行)と指図です。返すのも
//! 字の表で、そのままシートに貼れます。セルの型を跨がないので、
//! 呼ぶ側は xlsx でも adoc でも同じです。
//!
//! # Where the work is
//!
//! polars aggregates (`group_by`); [`layout`] arranges the cells as the pivot table of
//! SpreadsheetML that a save writes (ECMA-376 Part 1, 18.10).

use book::pivot::CacheValue;
use polars::prelude::*;

/// The layout of a pivot table (the cells and the snapshot a file is saved from)
pub mod layout;
pub use layout::{Built, Names, PCell, Source};

/// Tables to and from Arrow (columns, IPC bytes), shared by the Python module
/// and the Flet window
pub mod arrow;

/// A large table kept in a Parquet file (read, write and the limits on a received file)
pub mod parquet;

/// 大きな表を polars の物として扱う道具(table_schema / table_head / table_query)
pub mod table;

/// 集計の指図。[`book::PivotDef`] から写した物です
#[derive(Debug, Clone, Default)]
pub struct Spec {
    /// 行に並べる見出し
    pub rows: Vec<String>,
    /// 列に広げる見出し(空なら広げない)
    pub cols: Vec<String>,
    /// 集計する値の見出し
    pub value: String,
    /// 集計の仕方。sum / count / mean / min / max / median
    pub agg: String,
    /// 総計を出すか
    pub totals: bool,
    /// 小計(行の見出しが2つ以上のとき、1つ目の区切りごと)
    pub subtotals: bool,
    /// 空行(1つ目の区切りごとに1行空ける)
    pub blank_rows: bool,
    /// コンパクト形式(繰り返しの見出しを空欄に)
    pub compact: bool,
    /// 絞り込み: (見出し, 隠す値の並び)
    pub hide: Vec<(String, Vec<String>)>,
    /// グループ化: (見出し, 単位)。単位は months / quarters / years / 幅:N
    pub group_by: Vec<(String, String)>,
    /// 値のフィルター: (比較 ">" ">=" "<" "<=" "=", しきい値)
    pub vfilter: Option<(String, f64)>,
    /// 計算の種類。"" / total(総計に対する%)/ running_total / difference
    pub show_as: String,
    /// 並べ替え。"" / labels_z / labels_z_2 / largest_value_first /
    /// smallest_value_first
    pub sort: String,
    /// 小計の行の札。`{}` が区切りの名前に変わります
    pub subtotal_label: String,
    /// 総計の行の札
    pub grand_label: String,
    /// 値の欄の札(「合計 / 金額」の「合計」)。空なら `agg` の綴りのまま
    pub agg_label: String,
    /// The whole name of the data field (empty: `agg_label` / `value`)
    pub caption: String,
    /// The other texts that the layout writes (blank, the names of date groups)
    pub names: Names,
}

/// **行の種類。** 置くときの見た目(帯・太字)を決めます。
///
/// Python の台本と同じ記号です(`h` 見出し / `d` 明細 / `s` 小計 /
/// `b` 空行 / `t` 総計)。
pub const KIND_HEAD: char = 'h';
pub const KIND_DATA: char = 'd';
pub const KIND_TOTAL: char = 't';
pub const KIND_SUB: char = 's';
pub const KIND_BLANK: char = 'b';
/// 列に広げたときの**1行目の札**(集計の名前と、広げた見出し)
pub const KIND_LABEL: char = 'l';

/// 集計の答え。字の表と、行ごとの種類です
#[derive(Debug, Clone, Default)]
pub struct Grid {
    pub rows: Vec<Vec<String>>,
    /// `rows` と同じ長さ。[`KIND_HEAD`] などが入ります
    pub kinds: Vec<char>,
}

/// **字の表を集計する。**
///
/// `head` は見出しの行、`body` は中身の行です。返りは見出しを含む
/// 字の表で、そのまま貼れます。Each text is read as a person typing it into a cell would be.
pub fn run(head: &[String], body: &[Vec<String>], spec: &Spec) -> Result<Grid, String> {
    let columns = (0..head.len())
        .map(|i| {
            body.iter()
                .map(|r| {
                    let t = r.get(i).map(String::as_str).unwrap_or("");
                    match book::Cell::input(t).value {
                        book::Value::Number(n) => CacheValue::Number(n),
                        book::Value::Bool(b) => CacheValue::Bool(b),
                        _ if t.is_empty() => CacheValue::Missing,
                        _ => CacheValue::Text(t.to_string()),
                    }
                })
                .collect()
        })
        .collect();
    let src = Source { head: head.to_vec(), columns, formats: vec![None; head.len()], date1904: false };
    Ok(layout::build(&src, spec)?.grid(false))
}

/// The source table of `def`: the headings (the first row) and the typed values below them
pub fn source(book: &book::Book, def: &book::PivotDef) -> Result<Source, String> {
    let name = def.source_sheet();
    let s = book
        .sheets
        .iter()
        .find(|s| s.name == name)
        .ok_or_else(|| format!("元の表のシート「{name}」がありません"))?;
    // A large table keeps its rows outside the cells, so they would be read as empty
    if s.data.is_some() {
        return Err(format!("大きな表「{name}」はピボットの元にできません"));
    }
    let (a, b) = def.src;
    if b.row <= a.row {
        return Err("元の表に中身の行がありません(1行目は見出しです)".into());
    }
    let mut out = Source { date1904: book.date1904, ..Default::default() };
    for c in a.col..=b.col {
        let head = s
            .get(book::Pos::new(a.row, c))
            .map(|x| book::format_value(&x.value, x.fmt.number_format.as_deref(), book.date1904))
            .unwrap_or_default();
        out.head.push(if head.is_empty() {
            book::Pos::new(0, c).a1().trim_end_matches(|ch: char| ch.is_ascii_digit()).to_string()
        } else {
            head
        });
        let mut format = None;
        let column = (a.row + 1..=b.row)
            .map(|r| {
                let Some(cell) = s.get(book::Pos::new(r, c)) else { return CacheValue::Missing };
                let code = cell.fmt.number_format.as_deref();
                match &cell.value {
                    book::Value::Empty => CacheValue::Missing,
                    book::Value::Number(n) => {
                        if format.is_none() {
                            format = cell.fmt.number_format.clone();
                        }
                        if code.and_then(book::date_time_parts).is_some_and(|(date, _)| date) {
                            CacheValue::Date(*n)
                        } else {
                            CacheValue::Number(*n)
                        }
                    }
                    book::Value::Text(t) if t.is_empty() => CacheValue::Missing,
                    book::Value::Text(t) => CacheValue::Text(t.clone()),
                    book::Value::Bool(v) => CacheValue::Bool(*v),
                    book::Value::Error(e) => CacheValue::Error(e.clone()),
                    other => CacheValue::Text(other.display()),
                }
            })
            .collect();
        out.columns.push(column);
        out.formats.push(format.filter(|f| f != "General"));
    }
    Ok(out)
}

/// The range of a source that is named (a table or a defined name) as it is now, so that a
/// refresh follows a table that has grown
pub fn resolve_source(book: &book::Book, def: &mut book::PivotDef) {
    if def.source_name.is_empty() {
        return;
    }
    let Some((sheet, a, b)) = book::pivot_named_range(book, &def.sheet, &def.source_name) else { return };
    def.source = if sheet == def.sheet { String::new() } else { sheet };
    def.src = (a, b);
}

/// The layout of the pivot table `def` from the cells of the book now
pub fn build(book: &book::Book, def: &book::PivotDef, spec: &Spec) -> Result<Built, String> {
    layout::build(&source(book, def)?, spec)
}

/// The labels that the items of the field `field` have in the pivot table `def`, in the order
/// shown, hidden ones too (what a filter of the field lists)
pub fn labels(book: &book::Book, def: &book::PivotDef, spec: &Spec, field: &str) -> Vec<String> {
    let mut one = spec.clone();
    one.rows = vec![field.to_string()];
    one.cols = Vec::new();
    one.hide = Vec::new();
    one.vfilter = None;
    one.totals = false;
    one.subtotals = false;
    one.blank_rows = false;
    one.compact = false;
    one.show_as = String::new();
    one.sort = String::new();
    one.group_by.retain(|(f, _)| f == field);
    let Ok(built) = build(book, def, &one) else { return Vec::new() };
    let date1904 = book.date1904;
    let mut out: Vec<String> = Vec::new();
    for (row, kind) in built.cells.iter().zip(&built.kinds) {
        if *kind != KIND_DATA || row.len() < 2 {
            continue;
        }
        // A month or quarter grouping has the years before the field
        let label = row[row.len() - 2].show(date1904);
        if !out.contains(&label) {
            out.push(label);
        }
    }
    out
}

/// **ブックの中で集計して、置く。**
///
/// 指図([`book::PivotDef`])のとおりに元の表を読み、集計して、
/// `dest` へ置きます。返りは置いた広さ(行数, 列数)です。
///
/// アプリが動いていなくても回ります。`pip install officework` した人が
/// ピボットを使えるようにするための入り口です(2026-08-29)。
pub fn apply(book: &mut book::Book, def: &mut book::PivotDef) -> Result<(u32, u32), String> {
    let spec = from_def(def);
    apply_with(book, def, &spec)
}

/// [`apply`] と同じですが、**札を呼ぶ側が決められます**(画面の言語で
/// 「総計」と書きたいときに使います)
pub fn apply_with(
    book: &mut book::Book,
    def: &mut book::PivotDef,
    spec: &Spec,
) -> Result<(u32, u32), String> {
    resolve_source(book, def);
    let built = build(book, def, spec)?;
    let si = book
        .sheets
        .iter()
        .position(|s| s.name == def.sheet)
        .ok_or_else(|| format!("シート「{}」がありません", def.sheet))?;
    // **前に置いた面を消してから置きます。** 残すと、小さくなったときに
    // 古い数が右や下に残ります
    for r in 0..def.size.0 {
        for c in 0..def.size.1 {
            book.sheets[si]
                .cells
                .remove(&book::Pos::new(def.dest.row + r, def.dest.col + c));
        }
    }
    let h = built.cells.len() as u32;
    let w = built.cells.iter().map(|r| r.len()).max().unwrap_or(1) as u32;
    for (dr, row) in built.cells.iter().enumerate() {
        for (dc, placed) in row.iter().enumerate() {
            let p = book::Pos::new(def.dest.row + dr as u32, def.dest.col + dc as u32);
            let mut cell = book::Cell { formula: None, value: placed.value.clone(), fmt: Default::default() };
            cell.fmt.number_format = placed.fmt.clone();
            // 見出しと総計は太字。**帯の色は画面の受け持ち**なので付けません
            if matches!(built.kinds.get(dr), Some(&KIND_HEAD) | Some(&KIND_TOTAL)) {
                cell.fmt.bold = true;
            }
            book.sheets[si].set(p, cell);
        }
    }
    def.size = (h, w);
    keep_snapshot(def, built.snap);
    Ok((h, w))
}

/// Puts the snapshot of the cells that were just placed into `def`; the parts of the file it
/// was read from no longer describe them
pub fn keep_snapshot(def: &mut book::PivotDef, snap: Option<book::pivot::Snapshot>) {
    def.file = None;
    def.snap = None;
    let mut settings = def.clone();
    settings.chart_at = None;
    def.snap = snap.map(|mut s| {
        s.settings = Box::new(settings);
        std::sync::Arc::new(s)
    });
}

/// Gives the pivot tables that have neither a snapshot nor the parts of a file (those of a
/// workbook saved by an earlier version) the snapshot of what is in their cells, so that a
/// save writes them as pivot tables of SpreadsheetML. A table whose cells are not what its
/// settings give now stays as it is until it is refreshed. No cell is changed
pub fn attach_snapshots(book: &mut book::Book, spec: impl Fn(&book::PivotDef) -> Spec) {
    for i in 0..book.pivots.len() {
        let def = &book.pivots[i];
        if def.snap.is_some() || def.file.is_some() {
            continue;
        }
        let Ok(built) = build(book, def, &spec(def)) else { continue };
        let Some(sheet) = book.sheets.iter().find(|s| s.name == def.sheet) else { continue };
        let h = built.cells.len() as u32;
        let w = built.cells.iter().map(|r| r.len()).max().unwrap_or(0) as u32;
        let same = (h, w) == def.size
            && built.cells.iter().enumerate().all(|(r, row)| {
                row.iter().enumerate().all(|(c, placed)| {
                    let p = book::Pos::new(def.dest.row + r as u32, def.dest.col + c as u32);
                    let held = sheet.get(p).map(|x| x.value.clone()).unwrap_or_default();
                    match (&held, &placed.value) {
                        (book::Value::Number(a), book::Value::Number(b)) => (a - b).abs() <= 1e-9 * a.abs().max(1.0),
                        (a, b) => a.display() == b.display(),
                    }
                })
            });
        if same {
            keep_snapshot(&mut book.pivots[i], built.snap);
        }
    }
}

/// 指図([`book::PivotDef`])を集計の指図に写す。
///
/// **札は呼ぶ側が入れます。** 画面の言語で「小計」「総計」と書きたいので、
/// ここは英語の既定を置くだけです([`Spec::subtotal_label`])。
pub fn from_def(def: &book::PivotDef) -> Spec {
    Spec {
        rows: def.rows_sel.clone(),
        cols: def.cols_sel.clone(),
        value: def.value.clone(),
        agg: def.agg.clone(),
        totals: def.totals,
        subtotals: def.subtotals,
        blank_rows: def.blank_rows,
        compact: def.compact,
        hide: def.hide.clone(),
        group_by: def.group_by.clone(),
        vfilter: def.vfilter.clone(),
        show_as: def.show_as.clone(),
        sort: def.sort.clone(),
        subtotal_label: if def.subtotal_caption.is_empty() { "{} Total".into() } else { def.subtotal_caption.clone() },
        grand_label: if def.grand_caption.is_empty() { "Grand Total".into() } else { def.grand_caption.clone() },
        agg_label: String::new(),
        caption: def.caption.clone(),
        names: Names::default(),
    }
}

/// 字の表を DataFrame に。**数に見える欄は数として読みます** —
/// 合計や平均は数でないと出せません
pub(crate) fn to_frame(head: &[String], body: &[Vec<String>]) -> Result<DataFrame, String> {
    let mut cols: Vec<Column> = Vec::with_capacity(head.len());
    for (i, name) in head.iter().enumerate() {
        let text_of: Vec<&str> =
            body.iter().map(|r| r.get(i).map(|s| s.as_str()).unwrap_or("")).collect();
        if let Some(c) = moment_column(name, &text_of) {
            cols.push(c);
            continue;
        }
        let count: Option<Vec<Option<f64>>> = text_of
            .iter()
            .map(|s| {
                let t = s.trim();
                if t.is_empty() {
                    Some(None)
                } else {
                    t.parse::<f64>().ok().map(Some)
                }
            })
            .collect();
        cols.push(match count {
            Some(v) if text_of.iter().any(|s| !s.trim().is_empty()) => {
                Column::new(name.as_str().into(), v)
            }
            _ => Column::new(name.as_str().into(), text_of),
        });
    }
    DataFrame::new(body.len(), cols).map_err(|e| format!("表として読めません: {e}"))
}

/// A moment with a time zone as the caller passes it: `\x1d<unix
/// seconds>[<IANA zone>]` (the same mark the API uses).
fn moment_of(s: &str) -> Option<(f64, &str)> {
    let rest = s.strip_prefix('\u{1d}')?.strip_suffix(']')?;
    let (unix, zone) = rest.split_once('[')?;
    Some((unix.parse().ok()?, zone))
}

/// **A column of moments with a time zone becomes a Datetime column**
/// (decided 2026-09-24, docs/design/time-zone.ja.adoc). A Polars Datetime
/// column has one time zone: when every moment has the same zone the
/// column has that zone, and when the zones are mixed the column is UTC
/// (the moments stay right; which place each was in is lost). None when a
/// non-empty cell is not a moment.
fn moment_column(name: &str, text_of: &[&str]) -> Option<Column> {
    let ms: Vec<Option<(f64, &str)>> = text_of
        .iter()
        .map(|s| if s.trim().is_empty() { Some(None) } else { moment_of(s).map(Some) })
        .collect::<Option<_>>()?;
    let first = ms.iter().flatten().next()?.1;
    let zone = if ms.iter().flatten().all(|(_, z)| *z == first) { first } else { "UTC" };
    let tz = TimeZone::opt_try_new(Some(zone)).ok()??;
    let us: Int64Chunked = ms
        .iter()
        .map(|m| m.map(|(unix, _)| (unix * 1_000_000.0).round() as i64))
        .collect();
    Some(us.with_name(name.into()).into_datetime(TimeUnit::Microseconds, Some(tz)).into_column())
}

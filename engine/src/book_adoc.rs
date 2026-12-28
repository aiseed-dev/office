//! **ブック ⇄ AsciiDoc**(DESIGN「エンジンの統一」4段目、
//! docs/design/calc.ja.adoc「calc の adoc 形式」2026-08-18 発注者)。
//!
//! ブックの正本を `.adoc` にするための読み書きです。xlsx は受け渡しの形式に
//! なります(writer と docx の関係と同じ)。
//!
//! *1つのシート = 1つの表。* 表の題(`.売上台帳`)がシート名になります。
//!
//! ....
//! .売上台帳
//! |===
//! |月 |品名 |数量 |金額
//!
//! |4月 |ボールペン |12 |=売上台帳[@数量]*150
//! |===
//! ....
//!
//! *式はそのまま字で書きます。* 本家は `=` で始まるセルを印として食いません。
//! 読むときに計算し直すので、値は持ちません — **式が正本**です。
//!
//! *表の読み書きは書き直しません。* AsciiDoc の表の綴りは
//! [`typeset::adoc`] に1つあるので、ブックを文書に写して渡します
//! (docs/design/calc.ja.adoc「置き場」)。
//!
//! *持てない物は数えて返します*(writer と同じ作法)。書式・列幅・図形・
//! ピボットは adoc の表に居場所が無いので、[`parse`] と [`write_report`] が
//! 何を落としたかを日本語で返します。見た目はテンプレートの持ち場です。

use book::calc::recalc_all;
use book::{Book, Cell, Pos, Sheet, TableDef, Value};
use crate::{Block, Cellbox, Document, ExternalTable, Table, VMerge};
use book::DataFile;

mod names;
mod srckeep;
#[cfg(test)]
mod srckeep_tests;

/// ブックを adoc の字にする。
///
/// A large-table sheet that has a `data_file` is written as a `table::path[attrs]` line
/// (the title is the sheet name) followed by its `[.columns]` table and the other role
/// tables; its rows are not in the text. **The caller writes the Parquet files**
/// (`pivot::parquet::save_sheet_file`), as it calls [`crate::book_meta::save_images`].
/// A large-table sheet without a `data_file` is written as ordinary cells.
///
/// This is safe for the app: `calc/src/io.rs` calls this and never sets a `data_file` or
/// reads Parquet, so a book it opened has its `table::` sheets empty with `data_file` kept,
/// and a save keeps the line (and does not write the file).
///
/// **A workbook read from a `.sheet.adoc` keeps its text** (`Book::text_source`): what did not
/// change since it was read is written as it was (comments, blank lines, spacing, attribute
/// lines), and only the changed, new or moved rows and sheets are made by the generator. So a
/// saved file that was not edited is the same bytes, and an edit changes only its own lines.
pub fn write(book: &Book) -> String {
    let book = &*names::lower(book);
    if let Some(k) = book.text_source.as_ref().and_then(|s| s.downcast_ref::<srckeep::SrcKeep>()) {
        if let Some(t) = srckeep::compose(k, book) {
            return t;
        }
    }
    crate::adoc::write_sheets(&to_doc(book, Dates::Text { date1904: book.date1904 }))
}

/// Rows after which a save of an ordinary sheet warns.
///
/// The adoc keeps tables to about 200 rows so that git diffs stay readable. Past this many
/// rows a save warns once and still writes cells. A sheet becomes a large table only when
/// the user chooses (docs/design/large-table.ja.adoc).
pub const WARN_ROWS: u32 = 180;

/// The rows and columns of a sheet that its table in the text has: up to the last cell with a
/// value or a formula, the merges and the defined tables.
///
/// The empty cells after them that only have a format are left out: the reader skips empty
/// cells, and the look goes to the look file. A sheet formatted down to row 65,536 would
/// otherwise make millions of cells here and use up the memory of the computer.
pub fn written_extent(s: &Sheet) -> (u32, u32) {
    if s.data.is_some() {
        return s.extent();
    }
    let cells = s.cells.iter().filter(|(_, c)| has_content(c)).map(|(p, _)| *p);
    let merges = s.merges.iter().flat_map(|(a, b)| [*a, *b]);
    // A table may be defined wider than the cells that are there: not written past them
    let (rows, cols) = s.extent();
    let tables = s.tables.iter().filter(|_| rows > 0).map(|t| Pos::new(t.b.row.min(rows - 1), t.b.col.min(cols - 1)));
    cells.chain(merges).chain(tables).fold((0, 0), |(r, c), p| (r.max(p.row + 1), c.max(p.col + 1)))
}

fn has_content(c: &Cell) -> bool {
    c.formula.is_some() || !matches!(c.value, Value::Empty)
}

/// The ordinary sheets (not large tables) that have more than [`WARN_ROWS`] rows in the text,
/// with their row counts.
pub fn long_sheets(book: &Book) -> Vec<(String, u32)> {
    book.sheets
        .iter()
        .filter(|s| s.data.is_none())
        .filter_map(|s| {
            let rows = written_extent(s).0;
            (rows > WARN_ROWS).then(|| (s.name.clone(), rows))
        })
        .collect()
}

/// The name of a workbook file without its extension: `決算.sheet.adoc` gives `決算`.
/// The file name loses `.adoc`, then a trailing `.sheet` or `.form`.
pub fn book_stem(path: &std::path::Path) -> String {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let stem = name.strip_suffix(".adoc").unwrap_or(&name);
    let stem = stem.strip_suffix(".sheet").or_else(|| stem.strip_suffix(".form")).unwrap_or(stem);
    stem.to_string()
}

/// Give each large-table sheet that has no `data_file` the default one (`ブック名-シート名.parquet`),
/// then check every path of the book: it must pass `book::check_data_path`, and no two sheets
/// may share one (compared without regard to case). Call it before a save.
pub fn assign_data_files(book: &mut Book, stem: &str) -> Result<(), String> {
    refuse_sparse(book)?;
    for s in &mut book.sheets {
        if s.data.is_some() && s.data_file.is_none() {
            s.data_file = Some(DataFile {
                path: book::default_data_path(stem, &s.name),
                attrs: String::new(),
                missing: false,
            });
        }
    }
    let mut seen: Vec<(String, &str)> = Vec::new();
    for s in &book.sheets {
        let Some(f) = &s.data_file else { continue };
        book::check_data_path(&f.path).map_err(|e| format!("シート「{}」: {e}", s.name))?;
        let key = f.path.to_lowercase();
        if let Some((_, other)) = seen.iter().find(|(k, _)| *k == key) {
            return Err(format!(
                "シート「{other}」と「{}」が、同じデータのファイル「{}」を指しています。どちらかの名前を変えてください。",
                s.name, f.path
            ));
        }
        seen.push((key, &s.name));
    }
    Ok(())
}

/// The number of cells in the text of a sheet above which a sheet that is nearly all empty is
/// not written.
const SPARSE_CELLS: u64 = 1_000_000;

/// Refuses a sheet with a value so far away that the text would be nearly all empty cells (a
/// value in the last row makes a million empty rows). A sheet that is really full is written.
fn refuse_sparse(book: &Book) -> Result<(), String> {
    for s in book.sheets.iter().filter(|s| s.data.is_none()) {
        let (rows, cols) = written_extent(s);
        let all = u64::from(rows) * u64::from(cols);
        if all > SPARSE_CELLS && (s.cells.values().filter(|c| has_content(c)).count() as u64) < all / 10 {
            return Err(format!(
                "シート「{}」は、{} までの間に空のセルが多すぎるため、.sheet.adoc に保存できません。離れた所にある値か結合を消すか、xlsx で保存してください。",
                s.name,
                Pos::new(rows - 1, cols - 1).a1()
            ));
        }
    }
    Ok(())
}

/// 書くときに**落ちる物**を数える。日本語で1件1行。
///
/// **2026-08-26 にほとんど無くなりました。** 見た目はテンプレート
/// (`.tmpl.adoc`)、格子に載らない意味は役割の印を付けた表が持ちます。
/// 何が往復するかは [`crate::holes`] が機械で数えています。
pub fn write_report(book: &Book) -> Vec<String> {
    // Pictures are not listed: a save writes their files ([`crate::book_meta::save_images`])
    let mut out = Vec::new();
    let looks = lost_run_looks(book);
    if looks > 0 {
        out.push(format!("セルの文字の一部の色・大きさ・書体 {looks} 件(AsciiDoc の記号にできないので、保存で消えます)"));
    }
    let pivot = book.pivots.len();
    if pivot > 0 {
        out.push(format!("ピボットテーブル {pivot} 件(まだ adoc に置けません)"));
    }
    out
}

/// **Opens a `.sheet.adoc` or `.form.adoc` with its look** (2026-09-24).
///
/// The look comes from the format the file names with `:書式: 名前`
/// (`書式/名前.tmpl.adoc` in the same folder). Without a name it is `書式/標準.tmpl.adoc`.
/// The old forms are still read: `:template: 名前` and `:テンプレート: 名前` for the name,
/// `名前.tmpl.adoc` beside the file, and the only `.tmpl.adoc` in the folder, as the
/// spreadsheet app does ([`crate::booktmpl::find_for`]). What could not be read is reported.
pub fn open(path: &std::path::Path) -> Result<(Book, Vec<String>), String> {
    let src = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let (mut book, mut report) = parse(&src)?;
    let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(std::path::Path::new("."));
    report.extend(crate::book_meta::load_images(&mut book, dir));
    let tp = look_file(&src, path);
    if let Some(tp) = tp {
        match std::fs::read_to_string(&tp).map_err(|e| e.to_string()).and_then(|t| crate::booktmpl::parse(&t)) {
            Ok(theme) => crate::booktmpl::apply(&theme, &mut book),
            Err(e) => report.push(format!("{}: {e}", tp.display())),
        }
    }
    recalc_all(&mut book);
    crate::col_fit::widen_all(&mut book);
    Ok((book, report))
}

/// The name of the format a workbook text gives (`:書式: 名前`, or the old `:template:` and
/// `:テンプレート:`).
pub fn format_of(src: &str) -> Option<String> {
    ["書式", "template", "テンプレート"].iter().find_map(|k| attr_of(src, k))
}

/// The look file of a workbook text at `path`: the file of the format it names, or without a
/// name the folder's standard (`書式/標準.tmpl.adoc`), or the old lone `.tmpl.adoc` of the
/// folder. A named file is returned even when it does not exist (reading it then says so).
pub fn look_file(src: &str, path: &std::path::Path) -> Option<std::path::PathBuf> {
    let dir = path.parent().unwrap_or(std::path::Path::new("."));
    match format_of(src) {
        Some(n) => Some(
            crate::booktmpl::find_named(dir, Some(&n)).unwrap_or_else(|| dir.join(format!("{n}.tmpl.adoc"))),
        ),
        None => crate::booktmpl::find_named(dir, None).or_else(|| crate::booktmpl::find_for(path)),
    }
}

/// The value of a document attribute (`:名前: 値`) of an adoc text.
pub fn attr_of(src: &str, key: &str) -> Option<String> {
    let doc = crate::adoc::parse(src).ok()?;
    doc.attrs.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone())
}

/// adoc の字をブックにする。**読めなかった物は数えて返す。**
///
/// 表でない段落(見出し・本文)は、ブックに居場所が無いので落とし、
/// 何を落としたかを2つ目の返り値に入れます。
pub fn parse(src: &str) -> Result<(Book, Vec<String>), String> {
    let (mut book, report, doc) = read(src, None)?;
    // **値は持たないので、読んだ所で計算する。** 式が正本
    names::lift(&mut book);
    recalc_all(&mut book);
    // Keep the text, so that a save writes what did not change as it was
    if let Some(k) = srckeep::build(src, &doc, &names::lower(&book)) {
        book.text_source = Some(std::sync::Arc::new(k));
    }
    Ok((book, report))
}

/// Read the text into a book without calculating it and without keeping the text.
///
/// The lines above the tables are cleaned for the adoc reader first
/// ([`srckeep::normalize`]): a comment or a `[cols=…,options="header"]` line between the
/// title and the table no longer loses the sheet's name, and `options="header"` gives the
/// header.
///
/// `date1904` is said for a part of a file, which has no attributes of its own.
fn read(src: &str, date1904: Option<bool>) -> Result<(Book, Vec<String>, Document), String> {
    let (clean, headers) = srckeep::normalize(src);
    let (mut doc, mut report) = crate::adoc::parse_full(&clean)?;
    // The headers belong to the tables in order only when the text and the reader agree on
    // how many tables there are
    let n_tables = doc.blocks.iter().filter(|b| matches!(b, Block::Table(t) if t.role.is_none())).count();
    let headers = if headers.len() == n_tables { headers } else { Vec::new() };

    let mut book = Book::new();
    book.sheets.clear();
    let date1904 = date1904.unwrap_or_else(|| {
        doc.attrs.iter().any(|(k, v)| k == "date-1904" && v.eq_ignore_ascii_case("true"))
    });
    let mut paras = 0;
    let mut nth_table = 0;
    for b in doc.blocks.iter_mut() {
        match b {
            // 役割の印の付いた表はシートではありません。後で入れます
            Block::Table(t) if t.role.is_some() => {}
            Block::Table(t) => {
                if let Some(Some(h)) = headers.get(nth_table) {
                    t.header_row = *h;
                }
                nth_table += 1;
                book.sheets.push(to_sheet(t, book.sheets.len(), date1904))
            }
            // The document title becomes the book's title (take_book_settings),
            // so it is not a paragraph that is dropped
            Block::Para(p) if p.style == crate::ParaStyle::Title => {}
            // 見出しや本文は表計算のブックに居場所が無い
            Block::Para(p) => {
                if !p.runs.iter().all(|r| r.text.trim().is_empty()) {
                    paras += 1;
                }
            }
        }
    }
    if paras > 0 {
        report.push(format!("表の外の段落 {paras} 件(ブックには表しか入りません)"));
    }
    // 1枚も無いブックは作らない(calc は必ず1枚から始まる)
    if book.sheets.is_empty() {
        book.sheets.push(Sheet::new("Sheet1"));
    }
    take_book_settings(&doc, &mut book);
    crate::book_meta::take_all(&doc, &mut book.sheets);
    Ok((book, report, doc))
}

// ---------- ブック → 文書 ----------

/// The table of a sheet. A sheet with a data file is written as a `table::` line (the file's
/// own rows are not in the text). Without one, a large table is written as cells.
fn main_block(s: &Sheet, external: bool, dates: Dates) -> Block {
    match (external, &s.data_file) {
        (true, Some(f)) => Block::Table(Table {
            title: (!s.name.is_empty()).then(|| s.name.clone()),
            external: Some(ExternalTable { target: f.path.clone(), attrs: f.attrs.clone(), ..Default::default() }),
            ..Default::default()
        }),
        _ => Block::Table(to_table(s, dates)),
    }
}

/// How the dates of a sheet are written: `2026-01-31` in the text of a file
#[derive(Clone, Copy, PartialEq)]
enum Dates {
    /// As text, for a workbook whose dates are counted from 1904 or not
    Text { date1904: bool },
    /// As the number the cell holds: two rows are compared without their number formats, which
    /// the text does not have
    Numbers,
}

fn to_doc(book: &Book, dates: Dates) -> Document {
    let mut d = Document::default();
    put_book_settings(&mut d, book);
    for sheet in &book.sheets {
        let (external, s) = srckeep::doc_sheet(sheet);
        d.blocks.push(main_block(&s, external, dates));
        // **格子に載らない意味**(名前の定義・入力規則など)は役割の印を
        // 付けた表にします。シートの表の直後に置くので、人が読んでも
        // どのシートの物か分かります
        for t in crate::book_meta::tables_of(&s) {
            d.blocks.push(Block::Table(t));
        }
    }
    d
}

/// **ブックの設定を文書の属性に置く。**
///
/// AsciiDoc の文書属性(`:calc-manual: true`)です。表に入らない、
/// ブック1つに1つしかない設定はここが居場所になります。
///
/// 名前を英語にしてあるのは、**属性の名前は書式の一部**だからです
/// (表の題や列の見出しと違って、画面に出る字ではありません)。
fn put_book_settings(d: &mut Document, book: &Book) {
    d.props.title = book.props.title.clone();

    let mut put = |k: &str, v: String| {
        if !v.is_empty() {
            d.attrs.push((k.to_string(), v));
        }
    };
    // The format the workbook names (it is the one attribute the look hangs on)
    put("書式", book.format.clone().unwrap_or_default());
    // **AsciiDoc の決まった名前に寄せます**(`:author:` `:keywords:`)。
    // 普通の AsciiDoc の道具で読める形にするためです。作成者が複数の
    // ときは AsciiDoc の作法どおり `;` で区切ります
    put("author", book.props.creators.join("; "));
    put("subject", book.props.subject.clone());
    put("keywords", book.props.keywords.clone());
    put("description", book.props.description.clone());
    if book.calc_manual {
        put("calc-manual", "true".into());
    }
    if let Some((n, eps)) = book.calc_iter {
        put("calc-iterate", format!("{n},{eps}"));
    }
    if book.read_only_rec {
        put("read-only-recommended", "true".into());
    }
    // ブックの構造の保護(2026-08-30)
    if book.lock_structure {
        put("lock-structure", "true".into());
    }
    if book.date1904 {
        put("date-1904", "true".into());
    }
}

/// 文書の属性からブックの設定を読む。**知らない属性は触りません**
/// (利用者が自分の覚え書きを書くことがあります)。
fn take_book_settings(d: &Document, book: &mut Book) {
    book.props.title = d.props.title.clone();

    for (k, v) in &d.attrs {
        let yes = v.eq_ignore_ascii_case("true");
        match k.as_str() {
            "author" => {
                book.props.creators = v
                    .split(';')
                    .map(|x| x.trim().to_string())
                    .filter(|x| !x.is_empty())
                    .collect()
            }
            // `:書式:` and the old `:template:` and `:テンプレート:` (see `format_of`)
            "書式" | "template" | "テンプレート" => {
                if book.format.is_none() && !v.trim().is_empty() {
                    book.format = Some(v.trim().to_string());
                }
            }
            "subject" => book.props.subject = v.clone(),
            "keywords" => book.props.keywords = v.clone(),
            "description" => book.props.description = v.clone(),
            "calc-manual" => book.calc_manual = yes,
            "read-only-recommended" => book.read_only_rec = yes,
            "lock-structure" => book.lock_structure = yes,
            "date-1904" => book.date1904 = yes,
            "calc-iterate" => {
                if let Some((n, eps)) = v.split_once(',') {
                    if let (Ok(n), Ok(eps)) = (n.trim().parse(), eps.trim().parse()) {
                        book.calc_iter = Some((n, eps));
                    }
                }
            }
            _ => {}
        }
    }
}

/// シートを文書の表にする。
fn to_table(s: &Sheet, dates: Dates) -> Table {
    // Merges are written also when their cells are empty: a merge that is not in the text is
    // gone when the file is opened again
    let (rows, cols) = written_extent(s);
    let mut t = Table {
        title: (!s.name.is_empty()).then(|| s.name.clone()),
        header_row: has_header(s),
        ..Default::default()
    };
    for r in 0..rows {
        let mut row = Vec::new();
        let mut c = 0;
        while c < cols {
            let p = Pos::new(r, c);
            match merge_at(s, p) {
                // 結合の左の列 — 1つのセルが幅のぶんを占める
                Some((a, b)) if c == a.col => {
                    let w = (b.col - a.col + 1) as u8;
                    let v = if b.row > a.row {
                        if r == a.row {
                            VMerge::Start
                        } else {
                            VMerge::Continue
                        }
                    } else {
                        VMerge::None
                    };
                    // 中身は左上のセルだけが持つ
                    let text = if r == a.row { cell_text(s, a, dates) } else { String::new() };
                    row.push(Cellbox { as_text: r == a.row && looks_else(s, a), ..cellbox(&text, rich_runs_out(s, a, &text), w, v) });
                    c += w as u32;
                }
                // 結合に呑まれた所 — 左の col_span が覆うので出さない
                Some(_) => c += 1,
                None => {
                    let text = cell_text(s, p, dates);
                    row.push(Cellbox { as_text: looks_else(s, p), ..cellbox(&text, rich_runs_out(s, p, &text), 1, VMerge::None) });
                    c += 1;
                }
            }
        }
        t.rows.push(row);
    }
    t
}

/// このセルを含む結合があれば、その範囲。
fn merge_at(s: &Sheet, p: Pos) -> Option<(Pos, Pos)> {
    s.merges
        .iter()
        .find(|(a, b)| p.row >= a.row && p.row <= b.row && p.col >= a.col && p.col <= b.col)
        .copied()
}

/// Whether a formula of another cell spills into this cell. Its value is made again by the
/// calculation; written into the text it would block the spill (`#SPILL!`)
fn spilled_into(s: &Sheet, p: Pos) -> bool {
    s.spills.iter().any(|(o, (h, w))| {
        *o != p
            && (o.row..o.row + h).contains(&p.row)
            && (o.col..o.col + w).contains(&p.col)
            && s.get(*o).is_some_and(|c| c.formula.is_some())
    })
}

/// セルに書く字。**式があれば式**(`=` を付けて)、無ければ値。
fn cell_text(s: &Sheet, p: Pos, dates: Dates) -> String {
    match s.get(p) {
        Some(c) if c.formula.is_none() && spilled_into(s, p) => String::new(),
        Some(c) => match &c.formula {
            // `= 1+2` would be a heading in the text
            Some(f) => format!("={}", f.trim_start()),
            None => match dates {
                Dates::Text { date1904 } => book::isodate::cell_text(c, date1904),
                Dates::Numbers => c.value.exact(),
            },
        },
        None => String::new(),
    }
}

/// The cell that a text of the file gives
fn cell_of(text: &str, date1904: bool) -> Cell {
    if let Some(date) = book::isodate::cell(text, date1904) {
        date
    } else if keep_as_text(text) {
        Cell { formula: None, value: Value::Text(text.trim().to_string()), fmt: Default::default() }
    } else {
        Cell::input(text)
    }
}

/// Whether the text of a cell would be read as something else (a number, a date, a formula):
/// `10` typed as text, `2026-01-31`, `TRUE`, `=x`
fn looks_else(s: &Sheet, p: Pos) -> bool {
    match s.get(p) {
        Some(Cell { formula: None, value: Value::Text(t), .. }) => {
            !t.trim().is_empty() && !spilled_into(s, p) && !matches!(cell_of(t, false).value, Value::Text(x) if x == *t)
        }
        _ => false,
    }
}

/// セル1つ。**セルの中の改行は「行の折り」で、段落の切れ目ではありません**
/// (2026-08-31 発注者)。
///
/// `Document::plain` は改行で段落に割ります。表計算のセルでそれをすると、
/// 「区　分 / Type」の1セルが2段落になり、間が段落の空きだけ開きます。
/// 1段落のまま持ち、書くときに AsciiDoc の改行(行末の ` +`)にします。
fn cellbox(text: &str, runs: Option<Vec<crate::Run>>, col_span: u8, v_merge: VMerge) -> Cellbox {
    Cellbox {
        paragraphs: vec![crate::Paragraph {
            runs: runs.unwrap_or_else(|| {
                vec![crate::Run { text: text.to_string(), size_pt: None, font: None, fmt: Default::default() }]
            }),
            line_spacing: 1.0,
            ..Default::default()
        }],
        col_span,
        v_merge,
        ..Default::default()
    }
}

/// The runs of a cell's rich text as paragraph runs, for the writer: a run that differs from the
/// cell's own look gets the mark of the look (`**bold**`, `__italic__`, underline, strike,
/// superscript, subscript). The text of the runs must be the text of the cell; None otherwise.
/// A colour, size or font of a run has no mark in AsciiDoc and is not written
/// ([`lost_run_looks`] counts them).
fn rich_runs_out(s: &Sheet, p: Pos, text: &str) -> Option<Vec<crate::Run>> {
    let runs = s.rich_runs.get(&p).filter(|r| !r.is_empty())?;
    let c = s.get(p)?;
    if c.formula.is_some() || text.contains('\n') || runs.iter().map(|r| r.text.as_str()).collect::<String>() != text {
        return None;
    }
    let base = &c.fmt;
    Some(
        runs.iter()
            .filter(|r| !r.text.is_empty())
            .map(|r| {
                let fmt = crate::CharFormat {
                    bold: r.bold == Some(true) && !base.bold,
                    italic: r.italic == Some(true) && !base.italic,
                    underline: r.underline == Some(true) && !base.underline,
                    strike: r.strike == Some(true) && !base.strike,
                    superscript: r.vert == Some(book::RunPosition::Superscript),
                    subscript: r.vert == Some(book::RunPosition::Subscript),
                    ..Default::default()
                };
                crate::Run { text: r.text.clone(), size_pt: None, font: None, fmt }
            })
            .collect(),
    )
}

/// How many runs have a colour, a size or a font of their own, which the text file cannot hold
fn lost_run_looks(book: &Book) -> usize {
    book.sheets
        .iter()
        .flat_map(|s| s.rich_runs.values())
        .flatten()
        .filter(|r| r.color.is_some() || r.size_pt.is_some() || r.font.is_some())
        .count()
}

/// The rich text of the cells of a table as the reader finds it: for each cell with a run that
/// has a look (bold, italic, underline, strike, superscript, subscript), its runs. The text of
/// a cell is the plain text of its runs. A link that covers the whole cell is the cell's link;
/// a link on a part of the text is dropped (the cell holds one link only).
fn rich_of_table(t: &Table, sh: &mut Sheet) {
    for (r, row) in t.rows.iter().enumerate() {
        let mut c = 0u32;
        for cell in row {
            let at = Pos::new(r as u32, c);
            c += cell.span() as u32;
            let [para] = cell.paragraphs.as_slice() else { continue };
            let text: String = para.runs.iter().map(|x| x.text.as_str()).collect();
            if text.trim().is_empty() || (!cell.as_text && crate::adoc::is_formula_cell(&text)) || sh.get(at).is_none() {
                continue;
            }
            if let Some(u) = para.runs.first().and_then(|x| x.fmt.link.clone()) {
                if para.runs.iter().all(|x| x.fmt.link.as_deref() == Some(u.as_str())) {
                    sh.links.insert(at, u);
                }
            }
            let looks = |x: &crate::Run| x.fmt.bold || x.fmt.italic || x.fmt.underline || x.fmt.strike || x.fmt.superscript || x.fmt.subscript;
            if !para.runs.iter().any(looks) || sh.get(at).is_some_and(|c| c.value.display() != text.trim()) {
                continue;
            }
            let runs = para
                .runs
                .iter()
                .filter(|x| !x.text.is_empty())
                .map(|x| book::RichRun {
                    text: x.text.clone(),
                    bold: x.fmt.bold.then_some(true),
                    italic: x.fmt.italic.then_some(true),
                    underline: x.fmt.underline.then_some(true),
                    strike: x.fmt.strike.then_some(true),
                    vert: if x.fmt.superscript {
                        Some(book::RunPosition::Superscript)
                    } else if x.fmt.subscript {
                        Some(book::RunPosition::Subscript)
                    } else {
                        None
                    },
                    ..Default::default()
                })
                .collect();
            sh.rich_runs.insert(at, runs);
        }
    }
}

/// 1行目が見出しか。表の定義が「見出しあり」で1行目から始まっていれば真。
fn has_header(s: &Sheet) -> bool {
    s.tables.iter().any(|t| t.header && t.a.row == 0)
}

// ---------- 文書 → シート ----------

fn to_sheet(t: &Table, nth: usize, date1904: bool) -> Sheet {
    let name = match &t.title {
        Some(n) if !n.trim().is_empty() => n.clone(),
        _ => format!("Sheet{}", nth + 1),
    };
    let mut s = Sheet::new(&name);
    // A table kept in another file: the sheet has no cells, and the caller reads the file
    // (`missing` stays true until it has). The `[.columns]` table gives the empty columns.
    if let Some(ext) = &t.external {
        s.data_file = Some(DataFile { path: ext.target.clone(), attrs: ext.attrs.clone(), missing: true });
        return s;
    }
    let text = t.text_rows();
    let mut as_text = std::collections::HashSet::new();
    for (r, row) in t.rows.iter().enumerate() {
        let mut c = 0;
        for cell in row {
            if cell.as_text {
                as_text.insert((r, c));
            }
            c += cell.span();
        }
    }
    for (r, row) in text.iter().enumerate() {
        for (c, cell) in row.iter().enumerate() {
            if cell.trim().is_empty() {
                continue;
            }
            // `=` で始まるだけの字(`= 見出し`)は `Cell::input` が字として
            // 受けます(2026-08-19 から決めが1つになりました)
            let v = if as_text.contains(&(r, c)) {
                Cell { formula: None, value: Value::Text(cell.clone()), fmt: Default::default() }
            } else {
                cell_of(cell, date1904)
            };
            s.set(Pos::new(r as u32, c as u32), v);
        }
    }
    s.merges = merges_of(t);
    rich_of_table(t, &mut s);
    // 題と見出しがあれば、そのまま表の定義にする —
    // これで `=SUM(売上台帳[金額])` が宣言なしで書ける
    let cols = text.iter().map(|r| r.len()).max().unwrap_or(0);
    if t.title.is_some() && t.header_row && cols > 0 && !text.is_empty() {
        s.tables.push(TableDef {
            name: name.clone(),
            a: Pos::new(0, 0),
            b: Pos::new(text.len() as u32 - 1, cols as u32 - 1),
            header: t.header_row,
            ..Default::default()
        });
    }
    s
}

/// **数に読んではいけない字か。**
///
/// adoc の表は中身が全部字なので、読むときに数と字を見分けます
/// (docs/design/calc.ja.adoc「失う物」)。困るのは*頭に 0 の付いた番号*で、
/// `001` を数にすると `1` になり、**伝票番号や郵便番号が黙って変わります**。
/// 実物 16 冊で測ったところ、5 冊がこれに当たりました(2026-08-19)。
///
/// 見分け方は「0 の次が数字なら番号」です。`0.5` や `0` は数のままにします。
fn keep_as_text(s: &str) -> bool {
    let t = s.trim();
    // 頭が 0 で、次も数字 → 番号(0001・007)
    t.len() > 1 && t.starts_with('0') && t.as_bytes().get(1).is_some_and(|c| c.is_ascii_digit())
}

/// 表の結合(`col_span` と `v_merge`)を、ブックの結合の範囲に戻す。
fn merges_of(t: &Table) -> Vec<(Pos, Pos)> {
    let mut out: Vec<(Pos, Pos)> = Vec::new();
    for (r, row) in t.rows.iter().enumerate() {
        let mut c = 0u32;
        for cell in row {
            let w = cell.span() as u32;
            match cell.v_merge {
                // 続きは、上の結合を1行ぶん伸ばす
                VMerge::Continue => {
                    if let Some(m) = out.iter_mut().find(|(a, b)| a.col == c && b.row + 1 == r as u32) {
                        m.1.row = r as u32;
                    }
                }
                VMerge::Start => out.push((Pos::new(r as u32, c), Pos::new(r as u32, c + w - 1))),
                VMerge::None => {
                    if w > 1 {
                        out.push((Pos::new(r as u32, c), Pos::new(r as u32, c + w - 1)));
                    }
                }
            }
            c += w;
        }
    }
    out
}

#[cfg(test)]
#[allow(non_snake_case)]
mod tests {
    /// A date is `2026-01-31` in the text and a date again when the text is read, also without a look
    #[test]
    fn dates_are_written_as_dates() {
        let mut b = book::Book::default();
        let mut s = book::Sheet::new("表");
        let date = |v: f64, code: &str| book::Cell {
            value: book::Value::Number(v),
            fmt: book::CellFormat { number_format: Some(code.into()), ..Default::default() },
            formula: None,
        };
        let cells = [
            date(46053.0, "m\"月\"d\"日\""),
            date(46053.5, "yyyy/m/d h:mm"),
            date(0.5625, "h:mm"),
            date(1.625, "[h]:mm"),
            date(46053.0, "#,##0"),
            book::Cell { value: book::Value::Text("2026-01-31".into()), ..Default::default() },
        ];
        for (c, cell) in cells.iter().enumerate() {
            s.set(book::Pos::new(0, c as u32), cell.clone());
        }
        b.sheets = vec![s];
        for date1904 in [false, true] {
            b.date1904 = date1904;
            let t = super::write(&b);
            let day = if date1904 { "2030-02-01" } else { "2026-01-31" };
            let row = format!("|{day} |{day} 12:00:00 |13:30:00 |39:00:00 |46053 |{{empty}}2026-01-31\n");
            assert!(t.contains(&row), "{t}");
            let (back, _) = super::parse(&t).unwrap();
            for (c, cell) in cells.iter().enumerate() {
                assert_eq!(back.sheets[0].value(book::Pos::new(0, c as u32)), cell.value, "{t}");
            }
            let codes: Vec<_> = back.sheets[0].cells.values().map(|c| c.fmt.number_format.as_deref().unwrap_or("")).collect();
            assert_eq!(codes, ["yyyy/m/d", "yyyy/m/d h:mm", "h:mm", "[h]:mm", "", ""]);
            assert_eq!(super::write(&back), t);
            // The look gives its own formats back
            let look = crate::booktmpl::write(&crate::booktmpl::from_book(&b));
            let mut back = back;
            crate::booktmpl::apply(&crate::booktmpl::parse(&look).unwrap(), &mut back);
            let fmts = |b: &book::Book| b.sheets[0].cells.values().map(|c| c.fmt.clone()).collect::<Vec<_>>();
            assert_eq!(fmts(&back), fmts(&b));
            assert_eq!(super::write(&back), t);
        }
    }

    /// A file with numbers for its dates stays as it is; only the row that changes is written with
    /// the dates
    #[test]
    fn numbers_of_dates_stay_in_the_rows_that_do_not_change() {
        let src = "= 台帳\n\n.台帳\n|===\n|日 |数\n\n|46053 |1\n|46054 |2\n|2026-02-02 |3\n|===\n";
        let (mut b, _) = super::parse(src).unwrap();
        let s = &mut b.sheets[0];
        for r in 1..4 {
            let mut c = s.get(book::Pos::new(r, 0)).unwrap().clone();
            c.fmt.number_format = Some("m/d".into());
            s.set(book::Pos::new(r, 0), c);
        }
        assert_eq!(super::write(&b), src);
        b.sheets[0].set(book::Pos::new(2, 1), book::Cell::input("5"));
        assert_eq!(super::write(&b), src.replace("|46054 |2", "|2026-02-01 |5"));
        // The number 5 becomes the text 5
        b.sheets[0].set(book::Pos::new(2, 1), book::Cell { value: book::Value::Text("5".into()), ..Default::default() });
        assert_eq!(super::write(&b), src.replace("|46054 |2", "|2026-02-01 |{empty}5"));
    }

    #[test]
    fn empty_cells_with_only_a_format_after_the_values_are_not_written() {
        let mut b = book::Book::default();
        let mut s = book::Sheet::new("表");
        s.set(book::Pos::new(0, 0), book::Cell::input("品名"));
        s.set(book::Pos::new(1, 1), book::Cell::input("5"));
        let mut look = book::Cell::input("");
        look.fmt.fill = Some("FFFF00".into());
        for r in 0..400 {
            for c in 0..20 {
                if s.get(book::Pos::new(r, c)).is_none() {
                    s.set(book::Pos::new(r, c), look.clone());
                }
            }
        }
        assert_eq!((s.extent(), super::written_extent(&s)), ((400, 20), (2, 2)));
        b.sheets = vec![s];
        assert!(super::long_sheets(&b).is_empty());
        let t = super::write(&b);
        let (back, _) = super::parse(&t).unwrap();
        assert!(t.lines().count() < 20, "{t}");
        assert_eq!(back.sheets[0].value(book::Pos::new(1, 1)), book::Value::Number(5.0));
        // An empty merge after the values is still written
        b.sheets[0].merges.push((book::Pos::new(4, 0), book::Pos::new(5, 2)));
        assert_eq!(super::written_extent(&b.sheets[0]), (6, 3));
        let (back, _) = super::parse(&super::write(&b)).unwrap();
        assert_eq!(back.sheets[0].merges, b.sheets[0].merges);
    }

    #[test]
    fn a_sheet_with_one_far_value_is_refused_before_it_is_written() {
        let mut b = book::Book::default();
        let mut s = book::Sheet::new("表");
        s.set(book::Pos::new(0, 0), book::Cell::input("1"));
        s.set(book::Pos::new(1_048_575, 3), book::Cell::input("2"));
        b.sheets = vec![s];
        let e = super::assign_data_files(&mut b, "x").unwrap_err();
        assert!(e.contains("D1048576") && e.contains("表"), "{e}");
        b.sheets[0].cells.remove(&book::Pos::new(1_048_575, 3));
        assert_eq!(super::assign_data_files(&mut b, "x"), Ok(()));
    }

    fn first_cell(text: &str) -> book::Sheet {
        super::parse(text).unwrap().0.sheets.remove(0)
    }

    /// Bold, italic, underline and strike on a part of a cell are runs in the sheet, and the file
    /// has AsciiDoc marks; the value is the text without marks
    #[test]
    fn marks_in_a_cell_are_runs_and_runs_are_written_as_marks() {
        let src = "= 台帳\n\n.Sheet1\n|===\n|これは**太字**です |abcd**ef**gh\n|=== \n";
        let src = src.replace("|=== \n", "|===\n");
        let sh = first_cell(&src);
        let a = sh.get(book::Pos::new(0, 0)).unwrap();
        assert_eq!(a.value.display(), "これは太字です");
        let runs = &sh.rich_runs[&book::Pos::new(0, 0)];
        assert_eq!(runs.iter().map(|r| (r.text.as_str(), r.bold)).collect::<Vec<_>>(), vec![("これは", None), ("太字", Some(true)), ("です", None)]);
        // Nothing edited: the same bytes
        let (b, _) = super::parse(&src).unwrap();
        assert_eq!(super::write(&b), src);
        // Runs made on the screen are written as marks, inside a word too
        let mut b = book::Book::new();
        b.sheets[0].set(book::Pos::new(0, 0), book::Cell::input("abcdef"));
        let run = |t: &str, f: &dyn Fn(&mut book::RichRun)| { let mut r = book::RichRun { text: t.into(), ..Default::default() }; f(&mut r); r };
        b.sheets[0].rich_runs.insert(book::Pos::new(0, 0), vec![run("abcd", &|_| {}), run("ef", &|r| { r.bold = Some(true); r.italic = Some(true) })]);
        let text = super::write(&b);
        assert!(text.contains("abcd**"), "{text}");
        let back = first_cell(&text);
        assert_eq!(back.get(book::Pos::new(0, 0)).unwrap().value.display(), "abcdef");
        assert_eq!(back.rich_runs[&book::Pos::new(0, 0)][1].bold, Some(true));
        assert_eq!(back.rich_runs[&book::Pos::new(0, 0)][1].italic, Some(true));
        // Characters that look like marks but were typed are escaped and come back as characters
        for t in ["2**3**4", "2*3*4", "ABC_001", "商品名*", "a **b** c"] {
            let mut b = book::Book::new();
            b.sheets[0].set(book::Pos::new(0, 0), book::Cell::input(t));
            let sh = first_cell(&super::write(&b));
            assert_eq!(sh.get(book::Pos::new(0, 0)).unwrap().value.display(), t);
            assert!(sh.rich_runs.is_empty(), "{t}");
        }
    }

    /// A look given on the screen to a cell of a file that was read changes that row of the
    /// text, and only that row
    #[test]
    fn a_look_made_after_reading_is_written_and_only_its_row_changes() {
        let src = "= 台帳\n\n.Sheet1\n|===\n|abcdef |b\n|c |d\n|===\n";
        let (mut b, _) = super::parse(src).unwrap();
        assert_eq!(super::write(&b), src);
        let run = |t: &str, bold: bool| book::RichRun { text: t.into(), bold: bold.then_some(true), ..Default::default() };
        b.sheets[0].rich_runs.insert(book::Pos::new(0, 0), vec![run("abcd", false), run("ef", true)]);
        assert_eq!(super::write(&b), "= 台帳\n\n.Sheet1\n|===\n|abcd**ef** |b\n|c |d\n|===\n");
    }

    /// The old escaped form reads as characters, as before
    /// A number format is kept to the last character: the space at its end and runs of `#`,
    /// which AsciiDoc reads as a highlight mark
    #[test]
    fn number_formats_and_marks_in_text_survive_the_look_and_the_cells() {
        let formats = [
            "#,##0_ ",
            "@\\ \\ ",
            " 0 ",
            "[<=99999999]####\\-####;\\(00\\)\\ ####\\-####",
            "[<=9999999]###\\-####;\\(###\\)\\ ###\\-####",
        ];
        let texts = ["####\\-####;\\(00\\)\\ ####", "##a## b ##", "[x]##y## ++z++"];
        let mut b = book::Book::new();
        for (r, f) in formats.iter().enumerate() {
            let mut c = book::Cell::input("1");
            c.fmt.number_format = Some(f.to_string());
            b.sheets[0].set(book::Pos::new(r as u32, 0), c);
        }
        for (r, t) in texts.iter().enumerate() {
            b.sheets[0].set(book::Pos::new(r as u32, 1), book::Cell::input(t));
        }
        let look = crate::booktmpl::write(&crate::booktmpl::from_book(&b));
        let (mut back, _) = super::parse(&super::write(&b)).unwrap();
        crate::booktmpl::apply(&crate::booktmpl::parse(&look).unwrap(), &mut back);
        for (r, f) in formats.iter().enumerate() {
            let c = back.sheets[0].get(book::Pos::new(r as u32, 0)).unwrap();
            assert_eq!(c.fmt.number_format.as_deref(), Some(*f), "{look}");
        }
        for (r, t) in texts.iter().enumerate() {
            let c = back.sheets[0].get(book::Pos::new(r as u32, 1)).unwrap();
            assert_eq!(c.value.display(), *t, "{}", super::write(&b));
        }
    }

    /// An array formula keeps the range it was entered into ([.arrays])
    #[test]
    fn an_array_formula_keeps_its_range() {
        let mut b = book::Book::new();
        let at = |a: &str| book::Pos::parse(a).unwrap();
        for (a, v) in [("A1", "1"), ("A2", "2"), ("A3", "3"), ("B1", "=A1:A3*10"), ("C1", "=SUM(A1:A3*A1:A3)")] {
            b.sheets[0].set(at(a), book::Cell::input(v));
        }
        b.sheets[0].cse.insert(at("B1"), (3, 1));
        b.sheets[0].cse.insert(at("C1"), (1, 1));
        book::calc::recalc_all(&mut b);
        let src = super::write(&b);
        assert!(src.contains("[.arrays]\n"), "{src}");
        let (back, _) = super::parse(&src).unwrap();
        assert_eq!(back.sheets[0].cse, b.sheets[0].cse, "{src}");
        assert_eq!(back.sheets[0].value(at("B3")), book::Value::Number(30.0), "{src}");
        assert_eq!(back.sheets[0].value(at("C1")), book::Value::Number(14.0), "{src}");
        assert_eq!(super::write(&back), src);
    }

    /// The cells a formula spills into are not written: their values would block the spill
    #[test]
    fn a_spilled_formula_reads_back_without_spill_error() {
        let mut b = book::Book::new();
        let at = |a: &str| book::Pos::parse(a).unwrap();
        b.sheets[0].set(at("A1"), book::Cell::input("=SEQUENCE(3)"));
        b.sheets[0].set(at("B1"), book::Cell::input("x"));
        b.sheets[0].set(at("B5"), book::Cell::input("y"));
        book::calc::recalc_all(&mut b);
        assert_eq!(b.sheets[0].value(at("A3")), book::Value::Number(3.0));
        let src = super::write(&b);
        let (mut back, _) = super::parse(&src).unwrap();
        assert_eq!(back.sheets[0].value(at("A1")), book::Value::Number(1.0), "{src}");
        assert_eq!(back.sheets[0].value(at("A3")), book::Value::Number(3.0), "{src}");
        // Saving without a change keeps every byte, and an edit changes its own row only
        assert_eq!(super::write(&back), src);
        back.sheets[0].set(at("B5"), book::Cell::input("z"));
        assert_eq!(super::write(&back), src.replace("|y", "|z"));
    }

    /// Names that are not a plain area are rows of [.names] with `=formula`
    #[test]
    fn names_with_a_formula_go_through_the_text() {
        let mut b = book::Book::new();
        b.sheets[0].name = "A".into();
        b.sheets.push(book::Sheet::new("B"));
        b.sheets[0].set(book::Pos::new(0, 0), book::Cell::input("x"));
        b.sheets[1].set(book::Pos::new(0, 0), book::Cell::input("y"));
        let kept = [
            "<definedName name=\"days\">{0,1,2}+{0;1}*7</definedName>",
            "<definedName name=\"title\">t[[#Headers],[a|b]]</definedName>",
            "<definedName name=\"s\">&quot;A&amp;B&quot;</definedName>",
            "<definedName name=\"today\" localSheetId=\"1\">TODAY()</definedName>",
        ];
        let left = [
            "<definedName name=\"gone\">#REF!</definedName>",
            "<definedName name=\"other\">[1]S!$A$1</definedName>",
            "<definedName name=\"_xlcn.x\" hidden=\"1\">t[]</definedName>",
        ];
        b.names_raw = kept.iter().chain(&left).map(|s| s.to_string()).collect();
        let src = super::write(&b);
        let (mut back, _) = super::parse(&src).unwrap();
        let mut got = back.names_raw.clone();
        got.sort();
        let mut want: Vec<String> = kept.iter().map(|s| s.to_string()).collect();
        want.sort();
        assert_eq!(got, want, "{src}");
        assert!(back.sheets.iter().all(|s| s.names.is_empty()), "{src}");
        assert_eq!(super::write(&back), src);
        // Written by hand in another order: still the same bytes
        back.names_raw.reverse();
        back.sheets[1].set(book::Pos::new(1, 0), book::Cell::input("z"));
        let edited = super::write(&back);
        assert!(edited.contains("|today |=TODAY() |true"), "{edited}");
    }

    #[test]
    fn a_hand_written_names_table_keeps_its_order() {
        let src = ".A\n|===\n|x\n|===\n\n[.names]\n.A\n|===\n|name |range |scoped\n\n|f |=1+1 |false\n|p |A1 |false\n|===\n";
        let (back, _) = super::parse(src).unwrap();
        assert_eq!(super::write(&back), src);
    }

    /// Comments are rows of [.comments], one row for each entry of a thread
    #[test]
    fn comments_go_through_the_text() {
        let mut b = book::Book::new();
        b.sheets[0].set(book::Pos::new(0, 0), book::Cell::input("x"));
        let mut thread = book::CommentThread::new("first line\n\n  =second | line", "Aki");
        thread.done = true;
        thread.entries.push(book::CommentEntry {
            who: "Ren".into(),
            when: "2026-12-01T09:00:00.00".into(),
            text: "=reply\nmore".into(),
        });
        b.sheets[0].comments.insert(book::Pos::new(0, 0), thread);
        // On an empty cell
        b.sheets[0].comments.insert(book::Pos::new(4, 2), "note".into());
        let src = super::write(&b);
        assert!(src.contains("[.comments]\n"), "{src}");
        let (back, _) = super::parse(&src).unwrap();
        assert_eq!(back.sheets[0].comments, b.sheets[0].comments, "{src}");
        assert_eq!(super::write(&back), src);
    }

    /// Text that looks like a number, a logical value or a formula stays text behind `{empty}`,
    /// and a number keeps all its digits
    #[test]
    fn text_that_looks_like_a_number_stays_text() {
        let mut b = book::Book::new();
        let texts = ["10", "TRUE", "1e5", "-3", "5 ", "=x", "007", "nan", " 2020", "1/2"];
        let cell = |v: book::Value| book::Cell { formula: None, value: v, fmt: Default::default() };
        for (r, t) in texts.iter().enumerate() {
            b.sheets[0].set(book::Pos::new(r as u32, 0), cell(book::Value::Text(t.to_string())));
        }
        b.sheets[0].set(book::Pos::new(0, 1), cell(book::Value::Number(1.0 / 3.0)));
        b.sheets[0].set(book::Pos::new(1, 1), book::Cell::input("10"));
        let src = super::write(&b);
        assert!(src.contains("|{empty}10 |0.3333333333333333\n|{empty}TRUE |10\n"), "{src}");
        assert!(src.contains("|007 "), "{src}");
        let (back, _) = super::parse(&src).unwrap();
        for (p, c) in &b.sheets[0].cells {
            assert_eq!(back.sheets[0].value(*p), c.value, "{src}");
        }
        assert_eq!(super::write(&back), src);
    }

    /// The lines of a formula, a space after its `=` and the column names of a table without a
    /// header row
    #[test]
    fn formulas_and_their_columns_go_through_the_text() {
        let mut b = book::Book::new();
        let formula = |f: &str| book::Cell { formula: Some(f.into()), ..Default::default() };
        b.sheets[0].set(book::Pos::new(0, 0), book::Cell::input("5"));
        b.sheets[0].set(book::Pos::new(1, 0), book::Cell::input("6"));
        b.sheets[0].set(book::Pos::new(0, 1), formula("IF(1,\n SUM(T[a; 50%\nb]),\n\n  0)"));
        b.sheets[0].set(book::Pos::new(1, 1), formula(" 1+2"));
        let names = vec!["a; 50%\nb".to_string()];
        let t = book::TableDef { name: "T".into(), b: book::Pos::new(1, 0), header: false, col_names: names.clone(), ..Default::default() };
        b.sheets[0].tables.push(t);
        let src = super::write(&b);
        let (mut back, _) = super::parse(&src).unwrap();
        assert_eq!(back.sheets[0].tables[0].col_names, names, "{src}");
        let f = |b: &book::Book, r: u32| b.sheets[0].get(book::Pos::new(r, 1)).unwrap().formula.clone().unwrap();
        assert_eq!((f(&back, 0), f(&back, 1)), (f(&b, 0), "1+2".to_string()), "{src}");
        book::calc::recalc_all(&mut back);
        assert_eq!(back.sheets[0].value(book::Pos::new(0, 1)), book::Value::Number(11.0));
        assert_eq!(super::write(&back), src);
    }

    /// A comparison with a text or a reference is `cmp <op> <formula>`
    #[test]
    fn a_comparison_with_a_formula_goes_through_the_text() {
        let mut b = book::Book::new();
        b.sheets[0].set(book::Pos::new(0, 0), book::Cell::input("x"));
        for (op, v) in [(book::CondOp::Eq, "\"a | b c\""), (book::CondOp::Le, "$C$5")] {
            b.sheets[0].cond.push(book::CondRule {
                range: (book::Pos::new(0, 0), book::Pos::new(2, 0)),
                kind: book::CondKind::Cell(op, v.into()),
                look: book::CondLook { bold: Some(true), ..Default::default() },
            });
        }
        let src = super::write(&b);
        let (back, _) = super::parse(&src).unwrap();
        assert_eq!(back.sheets[0].cond, b.sheets[0].cond, "{src}");
    }

    /// A look gives empty cells a format, which makes the sheet wider or longer in cells than
    /// the text was read with. The text does not change for that, and an edit keeps to its row
    #[test]
    fn cells_that_a_look_adds_do_not_rewrite_the_text() {
        let src = ".S\n|===\n|a {empty} |b | |\n|c |d | |\n|e {empty} |f | |\n| | | |\n|===\n";
        let at = |a: &str| book::Pos::parse(a).unwrap();
        let (mut b, _) = super::parse(src).unwrap();
        let mut blank = book::Cell::default();
        blank.fmt.bold = true;
        b.sheets[0].set(at("F1"), blank);
        assert_eq!(super::write(&b), src);
        b.sheets[0].set(at("B2"), book::Cell::input("z"));
        assert_eq!(super::write(&b), src.replace("|d ", "|z "));
    }

    #[test]
    fn the_old_escaped_form_reads_as_characters() {
        let src = "= 台帳\n\n.Sheet1\n|===\n|abcd*\\*ef** |b\n|===\n";
        let sh = first_cell(src);
        assert_eq!(sh.get(book::Pos::new(0, 0)).unwrap().value.display(), "abcd**ef**");
        assert!(sh.rich_runs.is_empty());
    }

    /// A chart made through Python (shapes with a chart part and one that holds the chart)
    /// is still a chart after the workbook text is read again, so that saving it as xlsx
    /// writes a chart part and not plain shapes
    #[test]
    fn a_chart_survives_the_workbook_text() {
        let mut b = book::Book::new();
        b.sheets[0].set(book::Pos::new(0, 0), book::Cell::input("1"));
        let spec = book::ChartSpec {
            kind: "line".into(),
            title: Some("A | B \"x\"".into()),
            series: vec![book::ChartSeries {
                val: Some(book::ChartData { f: "Sheet1!$A$1:$A$3".into(), numeric: true, cache: vec![Some("1".into()), None, Some("3".into())], fmt: None }),
                ..Default::default()
            }],
            ..Default::default()
        };
        b.sheets[0].shapes_new.push(book::SheetShape { kind: "rect".into(), at: book::Pos::new(2, 2), chart_part: 1, chart: Some(Box::new(spec.clone())), ..Default::default() });
        b.sheets[0].shapes_new.push(book::SheetShape { kind: "line".into(), at: book::Pos::new(3, 3), chart_part: 1, ..Default::default() });
        let text = super::write(&b);
        let (back, _) = super::parse(&text).unwrap();
        let sh = &back.sheets[0].shapes;
        assert_eq!(sh.len(), 2, "{text}");
        assert!(sh.iter().all(|s| s.chart_part == 1));
        assert_eq!(sh.iter().filter_map(|s| s.chart.as_deref()).collect::<Vec<_>>(), vec![&spec]);
    }

    /// The look file of a workbook text: the named format, the folder's standard, and the old
    /// forms (`名前.tmpl.adoc` beside the file, the lone `.tmpl.adoc`)
    #[test]
    fn the_look_file_follows_the_format_lookup() {
        let d = std::env::temp_dir().join(format!("book-look-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("書式")).unwrap();
        let book = d.join("台帳.sheet.adoc");
        let named = |k: &str| format!("= 台帳\n:{k}: 帳票\n\n|===\n|a\n|===\n");
        // Nothing there: no look file; a name gives the path to read (and fail on)
        assert_eq!(look_file("= 台帳\n", &book), None);
        assert_eq!(look_file(&named("書式"), &book), Some(d.join("帳票.tmpl.adoc")));
        std::fs::write(d.join("帳票.tmpl.adoc"), "").unwrap();
        // The old form beside the file, by `:template:` or `:テンプレート:` or `:書式:`
        for k in ["template", "テンプレート", "書式"] {
            assert_eq!(look_file(&named(k), &book), Some(d.join("帳票.tmpl.adoc")), "{k}");
        }
        // The new place wins
        std::fs::write(d.join("書式/帳票.tmpl.adoc"), "").unwrap();
        assert_eq!(look_file(&named("書式"), &book), Some(d.join("書式/帳票.tmpl.adoc")));
        // Without a name: the standard of the folder, else the lone old file
        assert_eq!(look_file("= 台帳\n", &book), Some(d.join("帳票.tmpl.adoc")));
        std::fs::write(d.join("書式/標準.tmpl.adoc"), "").unwrap();
        assert_eq!(look_file("= 台帳\n", &book), Some(d.join("書式/標準.tmpl.adoc")));
        // Another folder does not see these
        let e = std::env::temp_dir().join(format!("book-look-other-{}", std::process::id()));
        std::fs::create_dir_all(&e).unwrap();
        assert_eq!(look_file("= 台帳\n", &e.join("x.sheet.adoc")), None);
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&e);
    }

    use super::*;

    fn large_book(with_file: bool) -> Book {
        let mut b = Book::new();
        b.sheets.clear();
        let mut s = Sheet::new("売上");
        let mut amount = book::ColumnSpec::new("金額", book::ColumnValues::Number(vec![Some(1200.0), Some(300.0)]));
        amount.fmt.number_format = Some("#,##0".into());
        s.set_data(
            book::DataTable::from_columns(vec![
                book::ColumnSpec::new("品名", book::ColumnValues::Text(vec![Some("ペン".into()), None])),
                amount,
            ])
            .unwrap(),
        );
        if with_file {
            s.data_file = Some(DataFile { path: "data/売上.parquet".into(), attrs: "x=1".into(), missing: false });
        }
        b.sheets.push(s);
        let mut t = Sheet::new("集計");
        t.set(Pos::new(0, 0), Cell::input("月"));
        t.set(Pos::new(1, 0), Cell::input("=SUM(売上[金額])"));
        b.sheets.push(t);
        b
    }

    #[test]
    fn a_large_table_with_a_data_file_is_written_as_a_table_line() {
        let src = write(&large_book(true));
        assert!(src.contains(".売上\ntable::data/売上.parquet[x=1]\n"), "{src}");
        assert!(src.contains("[.columns]"), "{src}");
        assert!(src.contains("|金額 |number |\\#,##0"), "{src}");
        assert!(!src.contains("[.tables]"), "{src}");
        assert!(!src.contains("1200"), "{src}");
        let (back, _) = parse(&src).unwrap();
        assert_eq!(back.sheets.len(), 2);
        let s = &back.sheets[0];
        let f = s.data_file.as_ref().unwrap();
        assert_eq!((f.path.as_str(), f.attrs.as_str(), f.missing), ("data/売上.parquet", "x=1", true));
        let d = s.data.as_ref().unwrap();
        assert_eq!((d.rows(), d.cols()), (0, 2));
        assert_eq!(d.format(1).and_then(|f| f.number_format.as_deref()), Some("#,##0"));
        assert_eq!(s.tables.len(), 1);
        // The text is the same after another round
        assert_eq!(write(&back), src);
    }

    #[test]
    fn a_large_table_without_a_data_file_is_written_as_cells() {
        let src = write(&large_book(false));
        assert!(!src.contains("table::"), "{src}");
        assert!(src.contains("1200"), "{src}");
    }

    #[test]
    fn a_table_line_without_columns_keeps_its_line() {
        let (b, _) = parse(".売上\ntable::a.parquet[]\n").unwrap();
        assert!(b.sheets[0].data.is_none() && b.sheets[0].data_file.is_some());
        assert!(write(&b).contains("table::a.parquet[]"));
    }

    #[test]
    fn the_stem_of_a_workbook_file() {
        use std::path::Path;
        assert_eq!(book_stem(Path::new("d/決算.sheet.adoc")), "決算");
        assert_eq!(book_stem(Path::new("決算.form.adoc")), "決算");
        assert_eq!(book_stem(Path::new("a.b.adoc")), "a.b");
        assert_eq!(book_stem(Path::new("x.sheet.sheet.adoc")), "x.sheet");
    }

    #[test]
    fn data_files_are_assigned_and_checked() {
        let mut b = large_book(false);
        assign_data_files(&mut b, "決算").unwrap();
        let f = b.sheets[0].data_file.as_ref().unwrap();
        assert_eq!((f.path.as_str(), f.missing), ("決算-売上.parquet", false));
        assert!(b.sheets[1].data_file.is_none());
        // The chosen path stays
        let mut b = large_book(true);
        assign_data_files(&mut b, "決算").unwrap();
        assert_eq!(b.sheets[0].data_file.as_ref().unwrap().path, "data/売上.parquet");
        // A bad path
        let mut b = large_book(true);
        b.sheets[0].data_file.as_mut().unwrap().path = "../x.parquet".into();
        assert!(assign_data_files(&mut b, "決算").is_err());
        // The same path on two sheets, compared without regard to case
        let mut b = large_book(true);
        let mut second = b.sheets[0].clone();
        second.name = "売上2".into();
        second.data_file.as_mut().unwrap().path = "DATA/売上.PARQUET".into();
        b.sheets.push(second);
        let e = assign_data_files(&mut b, "決算").unwrap_err();
        assert!(e.contains("売上2") && e.contains("売上"), "{e}");
    }

    #[test]
    fn long_ordinary_sheets_are_counted() {
        let mut b = Book::new();
        b.sheets.clear();
        let mut s = Sheet::new("長い");
        for r in 0..WARN_ROWS + 1 {
            s.set(Pos::new(r, 0), Cell::input("1"));
        }
        b.sheets.push(s);
        let mut t = Sheet::new("ちょうど");
        for r in 0..WARN_ROWS {
            t.set(Pos::new(r, 0), Cell::input("1"));
        }
        b.sheets.push(t);
        assert_eq!(long_sheets(&b), vec![("長い".to_string(), WARN_ROWS + 1)]);
        assert!(long_sheets(&large_book(true)).is_empty());
    }

    fn book_of() -> Book {
        let mut b = Book::new();
        b.sheets.clear();
        let mut s = Sheet::new("売上台帳");
        for (a1, v) in [
            ("A1", "月"), ("B1", "品名"), ("C1", "数量"), ("D1", "金額"),
            ("A2", "4月"), ("B2", "ボールペン"), ("C2", "12"), ("D2", "=C2*150"),
            ("A3", "5月"), ("B3", "ノート"), ("C3", "5"), ("D3", "=C3*80"),
        ] {
            s.set(Pos::parse(a1).unwrap(), Cell::input(v));
        }
        s.tables.push(TableDef {
            name: "売上台帳".into(),
            a: Pos::new(0, 0),
            b: Pos::new(2, 3),
            header: true,
            ..Default::default()
        });
        b.sheets.push(s);
        book::calc::recalc_all(&mut b);
        b
    }

    fn value(b: &Book, sheet: usize, a1: &str) -> String {
        b.sheets[sheet].value(Pos::parse(a1).unwrap()).display()
    }

    /// **書いた字が本家の形になっている。** 題・見出しの空行・式がそのまま
    #[test]
    fn the_written_text_shape() {
        let src = write(&book_of());
        assert!(src.contains(".売上台帳"), "表の題が無い:\n{src}");
        assert!(src.contains("|月 |品名 |数量 |金額"), "見出しの行が無い:\n{src}");
        // 式は値ではなく式のまま
        assert!(src.contains("=C2*150"), "式が値になっている:\n{src}");
        assert!(!src.contains("1800"), "値を書いてしまっている:\n{src}");
    }

    /// **往復してブックが戻る。** 値・式・シート名・見出し
    #[test]
    fn round_trips() {
        let from = book_of();
        let (back, report) = parse(&write(&from)).expect("読めない");
        assert_eq!(back.sheets.len(), 1);
        assert_eq!(back.sheets[0].name, "売上台帳");
        assert_eq!(value(&back, 0, "B2"), "ボールペン");
        // 式が生きている = 読んだ所で計算されている
        assert_eq!(value(&back, 0, "D2"), "1800");
        assert_eq!(value(&back, 0, "D3"), "400");
        assert_eq!(back.sheets[0].get(Pos::parse("D2").unwrap()).unwrap().formula.as_deref(), Some("C2*150"));
        assert!(report.is_empty(), "落とし物があるはずがない: {report:?}");
    }

    /// **構造化参照が往復する。** 題と見出しから表の定義が戻るので、
    /// 宣言を書かなくても列の名前で引ける(設計の見本と同じ形)。
    ///
    /// 合計は**別の列**に置く — adoc では表がそのまま格子なので、
    /// 金額の列の下に置くと自分の列を合計する循環参照になる
    #[test]
    fn structured_references_round_trip() {
        let mut b = Book::new();
        b.sheets.clear();
        let mut s = Sheet::new("売上台帳");
        for (a1, v) in [
            ("A1", "品名"), ("B1", "数量"), ("C1", "金額"), ("D1", "全体"),
            ("A2", "ボールペン"), ("B2", "12"), ("C2", "=売上台帳[@数量]*150"), ("D2", "=SUM(売上台帳[金額])"),
            ("A3", "ノート"), ("B3", "5"), ("C3", "=売上台帳[@数量]*80"),
        ] {
            s.set(Pos::parse(a1).unwrap(), Cell::input(v));
        }
        s.tables.push(TableDef {
            name: "売上台帳".into(),
            a: Pos::new(0, 0),
            b: Pos::new(2, 3),
            header: true,
            ..Default::default()
        });
        b.sheets.push(s);
        book::calc::recalc_all(&mut b);
        assert_eq!(value(&b, 0, "C2"), "1800");
        assert_eq!(value(&b, 0, "D2"), "2200");

        let (back, _) = parse(&write(&b)).expect("読めない");
        assert_eq!(value(&back, 0, "C2"), "1800", "往復で この行の参照 が切れた");
        assert_eq!(value(&back, 0, "D2"), "2200", "往復で構造化参照が切れた");
    }

    /// **人が手で書いた式が壊れない**(2026-08-19 に踏んだ穴)。
    ///
    /// `=A2*B2*C2` の `*B2*` を太字と読むと、印が消えて `A2B2C2` という
    /// 別の式になり、黙って `#NAME?` に化けていた
    #[test]
    fn a_hand_written_formula_is_not_eaten_by_bold() {
        let (b, _) = parse(".表\n|===\n|A |B |C |D\n\n|2 |3 |4 |=A2*B2*C2\n|===\n").expect("読めない");
        assert_eq!(
            b.sheets[0].get(Pos::parse("D2").unwrap()).unwrap().formula.as_deref(),
            Some("A2*B2*C2"),
            "式の * が太字の印として食われた"
        );
        assert_eq!(value(&b, 0, "D2"), "24");
    }

    /// **式でない字を式にしない。** `=` の後ろに空白があれば式ではない
    /// (セルの中の見出しの書き方)。字のまま入り、往復しても字のまま
    #[test]
    fn an_equals_with_a_space_is_not_a_formula() {
        let (b, _) = parse(".表\n|===\n|= 見出し |ふつう\n|===\n").expect("読めない");
        assert_eq!(b.sheets[0].get(Pos::parse("A1").unwrap()).unwrap().formula, None, "式にしてしまった");
        assert_eq!(value(&b, 0, "A1"), "= 見出し");
        // 往復しても字のまま
        let (back, _) = parse(&write(&b)).expect("読めない");
        assert_eq!(value(&back, 0, "A1"), "= 見出し");
    }

    /// 複数のシートは複数の表になる
    #[test]
    fn several_sheets_round_trip() {
        let mut b = book_of();
        let mut s2 = Sheet::new("控え");
        s2.set(Pos::parse("A1").unwrap(), Cell::input("あ"));
        b.sheets.push(s2);
        let (back, _) = parse(&write(&b)).expect("読めない");
        assert_eq!(back.sheets.len(), 2);
        assert_eq!(back.sheets[1].name, "控え");
        assert_eq!(value(&back, 1, "A1"), "あ");
    }

    /// **横の結合が往復する**
    #[test]
    fn horizontal_merges_round_trip() {
        let mut b = Book::new();
        b.sheets.clear();
        let mut s = Sheet::new("様式");
        s.set(Pos::parse("A1").unwrap(), Cell::input("題"));
        s.set(Pos::parse("A2").unwrap(), Cell::input("左"));
        s.set(Pos::parse("B2").unwrap(), Cell::input("右"));
        s.merges.push((Pos::new(0, 0), Pos::new(0, 1)));
        b.sheets.push(s);
        let (back, _) = parse(&write(&b)).expect("読めない");
        assert_eq!(back.sheets[0].merges, vec![(Pos::new(0, 0), Pos::new(0, 1))]);
        assert_eq!(value(&back, 0, "A1"), "題");
        assert_eq!(value(&back, 0, "A2"), "左");
        assert_eq!(value(&back, 0, "B2"), "右");
    }

    /// 表の外の段落は落とし、**落としたことを言う**
    #[test]
    fn paragraphs_outside_tables_are_counted() {
        let (b, report) = parse("= 見出し\n\nこれは本文です。\n\n.表\n|===\n|あ |い\n|===\n").expect("読めない");
        assert_eq!(b.sheets.len(), 1);
        assert_eq!(b.sheets[0].name, "表");
        // the body paragraph is dropped; the title is the book's title
        assert!(report.iter().any(|r| r.contains("表の外の段落 1 件")), "黙って落とした: {report:?}");
        assert_eq!(b.props.title, "見出し");
        let (_, report) = parse("= 履歴書\n\n.基本\n|===\n|氏名 |山田 太郎\n|===\n").expect("読めない");
        assert!(report.is_empty(), "the title was counted as dropped: {report:?}");
    }

    /// 表が1つも無くても、ブックは1枚から始まる
    #[test]
    fn no_table_means_a_one_sheet_book() {
        let (b, _) = parse("= ただの文書\n\n本文。\n").expect("読めない");
        assert_eq!(b.sheets.len(), 1);
    }

    /// **落とす物を数えて返す。** 書式や図形は adoc の表に載らない
    #[test]
    fn counts_what_is_dropped() {
        // Column widths go to the format file and pictures to files beside the text
        let mut b = book_of();
        let bs = b.col_basis;
        b.sheets[0].set_col_xlsx(0, 20.0, &bs);
        b.sheets[0].images.push(book::SheetImage {
            file: String::new(),
            look: Default::default(),
            at: Pos::parse("D5").expect("番地"),
            dx_px: 0.0, dy_px: 0.0, width_px: 96.0, height_px: 96.0,
            data: vec![0x89, b'P', b'N', b'G'],
            z: 0,
        });
        assert!(write_report(&b).is_empty(), "落ちない物を落ちると言っている: {:?}", write_report(&b));
        let dir = std::env::temp_dir().join(format!("book-images-{}", std::process::id()));
        crate::book_meta::save_images(&mut b, &dir).unwrap();
        assert!(dir.join(&b.sheets[0].images[0].file).is_file(), "実体が出ない");
        std::fs::remove_dir_all(&dir).unwrap();
    }
    /// **頭に 0 の付いた番号が数に化けない**(実物 16 冊のうち 5 冊が
    /// これに当たった。2026-08-19 に測って見つけた)
    #[test]
    fn a_leading_zero_number_stays_text() {
        let (b, _) = parse(".台帳\n|===\n|番号 |数\n\n|001 |12\n|0007 |0.5\n|===\n").expect("読めない");
        assert_eq!(value(&b, 0, "A2"), "001", "伝票番号が数に化けた");
        assert_eq!(value(&b, 0, "A3"), "0007");
        // 本当の数は数のまま
        assert_eq!(value(&b, 0, "B2"), "12");
        assert_eq!(value(&b, 0, "B3"), "0.5", "0.5 まで字にしてしまった");
    }

    /// **字下げが往復で消えない。**
    ///
    /// 2026-08-31 発注者「字下げの往復を直して」。日本の帳票は全角や半角の
    /// 空白で字下げします。読む側はセルの頭の空白を飾りとして落とすので、
    /// `{empty}` を置いて「ここからは字」と示します。
    ///
    /// **頭に空白があれば数にしません。** 「    2020」は字下げした見出しで
    /// あって数ではありません。数にすると空白ごと消えます。
    #[test]
    fn an_indent_survives_the_round_trip() {
        let mut b = Book::new();
        b.sheets.clear();
        let mut s = Sheet::new("覚え");
        for (a1, text_of) in [
            ("A1", "　　　　百万円"),   // 全角の字下げ
            ("B1", "    2020"),         // 半角の字下げ + 数に見える字
            ("C1", "ふつう"),
            ("A2", "2020"),             // 字下げの無い数はそのまま数
        ] {
            s.set(Pos::parse(a1).unwrap(), Cell::input(text_of));
        }
        b.sheets.push(s);
        let (back, _) = parse(&write(&b)).expect("読めない");
        assert_eq!(value(&back, 0, "A1"), "　　　　百万円", "全角の字下げが消えた");
        assert_eq!(value(&back, 0, "B1"), "    2020", "半角の字下げが消えた(数に化けた)");
        assert_eq!(value(&back, 0, "C1"), "ふつう", "隣のセルが壊れた");
        assert_eq!(value(&back, 0, "A2"), "2020", "字下げの無い数まで字にした");
    }

    /// **幅の広いセルは、入る行から始まる。**
    ///
    /// 2026-08-31。桁の数で行に切るとき、入れると溢れるセルもそのまま入れて
    /// いました。11 セルの後ろに幅 10 のセルが来ると1行に 21 桁ぶん詰まり、
    /// **そこから後ろが1行ずつずれます**(国税庁の酒税の表で 47 セル)。
    #[test]
    fn a_wide_cell_starts_a_row_it_fits_in() {
        // 3列の表(桁の数は1行目で決まります)。2行目は幅3のセル1つで、
        // 3行目が続きます。**セルは流れで並ぶ**ので、幅を見ずに詰めると
        // 「まとめ」が1行目の後ろに食い込みます
        // 2行目はセル1つだけ。次に来る幅3のセルは**入らない**ので、
        // 3行目の頭になります
        let src = ".表\n|===\n|あ |い |う\n|え\n3+|まとめ\n|か |き |く\n|===\n";
        let (b, _) = parse(src).expect("読めない");
        assert_eq!(value(&b, 0, "A1"), "あ");
        assert_eq!(value(&b, 0, "C1"), "う");
        assert_eq!(value(&b, 0, "A2"), "え");
        assert_eq!(value(&b, 0, "A3"), "まとめ", "幅の広いセルが前の行に食い込んだ");
        assert_eq!(value(&b, 0, "A4"), "か", "その後ろがずれた");
        assert_eq!(value(&b, 0, "C4"), "く");
    }

    /// **行末の空白も往復する。** 頭と同じで、帳票では字の一部です
    #[test]
    fn a_trailing_space_survives_the_round_trip() {
        let mut b = Book::new();
        b.sheets.clear();
        let mut s = Sheet::new("覚え");
        s.set(Pos::parse("A1").unwrap(), Cell::input("用語の説明： "));
        s.set(Pos::parse("B1").unwrap(), Cell::input("隣"));
        b.sheets.push(s);
        let (back, _) = parse(&write(&b)).expect("読めない");
        assert_eq!(value(&back, 0, "A1"), "用語の説明： ", "行末の空白が消えた");
        assert_eq!(value(&back, 0, "B1"), "隣", "隣のセルが壊れた");
    }

    /// **セルの中の改行は、AsciiDoc の改行(` +`)で書く。**
    ///
    /// 2026-08-31 発注者「adoc では rich_runs は使わない。だからこそ、
    /// うまく表示できるように変換できるようにして」。飾りは持ち込まない
    /// ので、せめて**行の折りが行の折りとして見える**必要があります。
    /// 空行で書くと段落が2つになり、間が余分に空きます。
    #[test]
    fn an_in_cell_break_is_written_as_a_line_break() {
        let mut b = Book::new();
        b.sheets.clear();
        let mut s = Sheet::new("覚え");
        s.set(Pos::parse("A1").unwrap(), Cell::input("区　分
Type"));
        s.set(Pos::parse("B1").unwrap(), Cell::input("隣"));
        b.sheets.push(s);
        let src = write(&b);
        assert!(src.contains("区　分 +
Type"), "改行が ` +` になっていない:\n{src}");
        assert!(!src.contains("区　分

Type"), "空行で書いている(段落が2つになる)");
        // 隣のセルも同じ行のまま
        let (back, _) = parse(&src).expect("読めない");
        assert_eq!(value(&back, 0, "A1"), "区　分
Type", "改行が戻らない");
        assert_eq!(value(&back, 0, "B1"), "隣", "隣のセルが次の行へ落ちた");
    }

    /// **折返しのセルが往復する**(2026-08-19)。中に改行のあるセルは
    /// `a|` で書かれ、段落の切れ目が残る
    #[test]
    fn wrapped_cells_round_trip() {
        let mut b = Book::new();
        b.sheets.clear();
        let mut s = Sheet::new("覚え");
        s.set(Pos::parse("A1").unwrap(), Cell::input("一行目\n二行目"));
        s.set(Pos::parse("B1").unwrap(), Cell::input("ふつう"));
        b.sheets.push(s);
        let src = write(&b);
        assert!(src.contains("a|一行目"), "折返しのセルが a| になっていない:\n{src}");
        let (back, _) = parse(&src).expect("読めない");
        assert_eq!(value(&back, 0, "A1"), "一行目\n二行目", "段落の切れ目が潰れた");
        assert_eq!(value(&back, 0, "B1"), "ふつう");
    }

    /// **セルの中の縦棒で行が割れない**(2026-08-20 に見つけた)。
    ///
    /// `|` はセルの切れ目そのものです。逃がさずに書くと、`A|B` の1セルが
    /// 2セルに割れて**その行から右がずれます**。`|===` を含むセルなら、
    /// 表がそこで終わったことになって残りが消えます。
    ///
    /// 読む側は前から `\|` を飛ばしていたので、足りなかったのは
    /// 書く側だけでした。**保存で中身が壊れる**種類の欠陥です。
    #[test]
    fn a_bar_inside_a_cell_does_not_split_the_row() {
        for content in ["A|B", "|見出し\n|中身", "|===\nおしまい", "|"] {
            let mut b = Book::new();
            b.sheets.clear();
            let mut s = Sheet::new("覚え");
            s.set(Pos::parse("A1").unwrap(), Cell::input(content));
            s.set(Pos::parse("B1").unwrap(), Cell::input("番人"));
            b.sheets.push(s);
            let src = write(&b);
            let (back, _) = parse(&src).expect("読めない");
            assert_eq!(value(&back, 0, "A1"), content, "中身が戻らない:\n{src}");
            assert_eq!(value(&back, 0, "B1"), "番人", "隣のセルまで壊れた:\n{src}");
        }
    }

    /// **式の中の縦棒も往復する。** 式は字のまま書く決めですが、`|` だけは
    /// 逃がします(セルの切れ目なので)。読む側で戻さないと、逆斜線が式に残ります
    #[test]
    fn a_moment_with_a_zone_round_trips() {
        let mut s = Sheet::new("旅程");
        s.set(Pos::parse("A1").unwrap(), Cell::input(r#"=ZONED("2026-10-01 10:00", "Asia/Tokyo")"#));
        s.set(Pos::parse("A2").unwrap(), Cell::input(r#"=TO_ZONE(A1, "Europe/Paris")"#));
        let mut from = Book::new();
        from.sheets = vec![s];
        recalc_all(&mut from);
        let (back, _) = parse(&write(&from)).expect("cannot read");
        assert_eq!(value(&back, 0, "A1"), "2026-10-01 10:00 Asia/Tokyo");
        assert_eq!(value(&back, 0, "A2"), "2026-10-01 03:00 Europe/Paris");
    }

    #[test]
    fn a_bar_inside_a_formula_round_trips() {
        let mut b = Book::new();
        b.sheets.clear();
        let mut s = Sheet::new("覚え");
        s.set(Pos::parse("A1").unwrap(), Cell::input("=\"A|B\""));
        s.set(Pos::parse("B1").unwrap(), Cell::input("番人"));
        b.sheets.push(s);
        let src = write(&b);
        let (back, _) = parse(&src).expect("読めない");
        let f = back.sheets[0].get(Pos::parse("A1").unwrap()).and_then(|c| c.formula.clone());
        // 式は頭の `=` を落として持ちます(`Cell::input` の決め)
        assert_eq!(f.as_deref(), Some("\"A|B\""), "式が戻らない:\n{src}");
        assert_eq!(value(&back, 0, "A1"), "A|B", "答えが違う");
        assert_eq!(value(&back, 0, "B1"), "番人");
    }

}

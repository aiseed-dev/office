//! office_sheet — `sheet` crate の Python 束縛。
//!
//! 分業の設計(DESIGN.md): **データを作る・分析する仕事は Python、
//! 見ながら整える仕事は calc。** その橋がこれ。
//! polars で集計した結果を、**帳票の枠(罫線・結合・列幅・図形)を
//! 保ったまま**実物の様式 xlsx に差し込んで保存できる。
//! openpyxl との違いはそこ — 開いて保存しただけで様式が崩れない。
//!
//! マクロの置き換えでもある: 表の中に実行コードを埋める(VBA)代わりに、
//! 表の外のスクリプトが表を扱う。「開く=実行」という攻撃経路を持たない。
//!
//!     import office_sheet
//!     b = office_sheet.Book.open("様式7.xlsx")
//!     s = b["提案見積書"]
//!     s["A30"] = "サンプル商事株式会社"
//!     s["C30"] = "=B30*100"        # 文字列は「打ったのと同じ」解釈
//!     b.save("out.xlsx")           # 罫線・結合・列幅・図形は元のまま

mod arrow;
mod doc;
mod folder;
mod yomi;
mod ndarray;

use std::sync::{Arc, Mutex, MutexGuard};

use pyo3::exceptions::{PyIOError, PyIndexError, PyKeyError, PyRuntimeError, PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyDate, PyDateTime, PyDict, PyTime, PyTuple};

use book::calc::{date_serial_at, excel_epoch};
use book::{
    format_value, rename_sheet_refs, BStyle, Edge, FreezePane, HAlign, SheetImage, VAlign,
};
use book::{Cell, Pos, Value};
use book::calc::{can_spill, reads_itself, recalc_all, recalc_book, recalc_full, recalc_one, recalc_opened, recalc_readers};
use sheet::xlsx;

/// What `formats` and `copy_format` say for a book that has no folder yet
const NO_FORMAT_FOLDER: &str = "the book has no folder: open a .sheet.adoc, or save the book as one first";

/// What `open` keeps of a damaged file, or the error that refuses it. Without
/// `allow_damaged` a file with faulty parts is not opened: what can be read of it is shorter
/// than the file
pub(crate) fn damaged_file(path: &str, broken: &[String], allow: bool) -> PyResult<Option<ops::Damaged>> {
    if broken.is_empty() {
        return Ok(None);
    }
    if !allow {
        return Err(PyIOError::new_err(format!(
            "{path}: {}。読める所だけを開くときは allow_damaged=True を渡します",
            book::package::message(broken)
        )));
    }
    Ok(Some(ops::Damaged { source: path.into(), parts: broken.to_vec(), original: None }))
}

/// Refuses to write the file a damaged document or workbook was read from
pub(crate) fn refuse_damaged(damaged: &Option<ops::Damaged>, path: &str) -> PyResult<()> {
    match damaged {
        Some(d) if ops::guards(std::slice::from_ref(d), std::path::Path::new(path)) => Err(PyIOError::new_err(format!(
            "{path}: 壊れた部品({})があるファイルから開いたので、上書きしません。別の名前で保存してください",
            d.parts.join(", ")
        ))),
        _ => Ok(()),
    }
}

/// ブックの中身。Book と Sheet が同じものを見るために1枚挟む。
struct Inner {
    /// The file the data was read from, when parts of it are faulty (`allow_damaged=True`).
    /// It is never written over
    damaged: Option<ops::Damaged>,
    book: book::Book,
    /// 開いた元のファイル。保存時に、こちらが作り直さない部品
    /// (図形・テーマ・印刷設定)を持ち越すために取っておく
    original: Option<Vec<u8>>,
    /// 読めなかったものの帳簿。黙って落とさない(ooxml と同じ作法)
    unsupported: Vec<(String, usize)>,
    /// For a book made by `fill`: the form and the data it was filled from,
    /// so the draw list can name the fields
    made_from: Option<(book::Book, book::Book)>,
    /// The sheets that were written to and calculated, while the sheets that read them are not
    /// calculated yet: that is done when something is read ([`Inner::settle`]), so that a loop
    /// that writes many cells does not calculate a summary sheet for each of them
    pending: Vec<usize>,
    /// The sheets that hold a value or a formula written since they were calculated. They are
    /// calculated when something is read, not for each cell of a loop that writes
    /// ([`Inner::calculate`])
    stale: Vec<usize>,
    /// The sheets known to hold no formula: a value written there needs no calculation
    plain: Vec<usize>,
    /// The sheets of `stale` with a new formula that may fill other cells too
    spilling: Vec<usize>,
    /// The folder of the `.sheet.adoc` the book was opened from or saved as: its formats
    /// (`書式/名前.tmpl.adoc`) are looked for there. `None` for any other book.
    dir: Option<std::path::PathBuf>,
}

/// A colour argument as the files write it (`RRGGBB`); an empty text is no colour
pub(crate) fn rgb_of(v: Option<String>) -> PyResult<Option<String>> {
    let Some(t) = v.filter(|t| !t.trim().is_empty()) else { return Ok(None) };
    let digits = book::theme::rgb_digits(&t);
    digits.map(Some).ok_or_else(|| PyValueError::new_err(format!("色は RRGGBB の形(16 進の 6 桁)で渡してください: {t:?}")))
}

fn lock_as_is(inner: &Arc<Mutex<Inner>>) -> PyResult<MutexGuard<'_, Inner>> {
    // A cell function runs while the book is locked for the recalculation,
    // so touching a book from inside one would wait forever
    if IN_CELL_FUNCTION.with(|c| c.get()) {
        return Err(PyRuntimeError::new_err("セル関数の中からブックは触れません(再計算の最中です)"));
    }
    inner
        .lock()
        .map_err(|_| PyValueError::new_err("別の操作が失敗した後で、ブックの状態が信用できない"))
}

/// The book, with every sheet calculated
fn lock(inner: &Arc<Mutex<Inner>>) -> PyResult<MutexGuard<'_, Inner>> {
    let mut g = lock_as_is(inner)?;
    g.settle();
    // The caller may change anything
    g.plain.clear();
    Ok(g)
}

impl Inner {
    fn wait_for_readers(&mut self, idx: usize) {
        if !self.pending.contains(&idx) {
            self.pending.push(idx);
        }
    }

    /// Notes that a cell of the sheet `idx` was written
    fn wrote(&mut self, idx: usize, formula: Option<&str>) {
        self.wait_for_readers(idx);
        if self.book.calc_iter.is_some() {
            // Each calculation is a step of the iteration
            recalc_one(&mut self.book, idx);
        } else if formula.is_some() || !self.plain.contains(&idx) {
            self.plain.retain(|i| *i != idx);
            if !self.stale.contains(&idx) {
                self.stale.push(idx);
            }
            if formula.is_some_and(can_spill) {
                self.spilling.push(idx);
            }
        }
    }

    /// Calculates the sheet `idx` when cells were written since it was calculated last
    fn calculate(&mut self, idx: usize) {
        let Some(k) = self.stale.iter().position(|i| *i == idx) else { return };
        self.stale.remove(k);
        self.spilling.retain(|i| *i != idx);
        recalc_one(&mut self.book, idx);
        if self.book.sheets.get(idx).is_some_and(|s| s.spills.is_empty() && s.cells.values().all(|c| c.formula.is_none())) {
            self.plain.push(idx);
        }
    }

    fn settle(&mut self) {
        for idx in self.stale.clone() {
            self.calculate(idx);
        }
        if !self.pending.is_empty() {
            let from = std::mem::take(&mut self.pending);
            recalc_readers(&mut self.book, &from);
        }
    }
}

fn parse_ref(s: &str) -> PyResult<Pos> {
    Pos::parse(s).ok_or_else(|| PyValueError::new_err(format!("セル参照として読めない: {s:?}")))
}

/// "A1:B2"(か "A1")→(左上, 右下)。向きが逆でも直す。
fn parse_range(s: &str) -> PyResult<(Pos, Pos)> {
    let (a, b) = match s.split_once(':') {
        Some((l, r)) => (parse_ref(l.trim())?, parse_ref(r.trim())?),
        None => {
            let p = parse_ref(s.trim())?;
            (p, p)
        }
    };
    Ok((
        Pos::new(a.row.min(b.row), a.col.min(b.col)),
        Pos::new(a.row.max(b.row), a.col.max(b.col)),
    ))
}

/// xlsx のシート名の決まり(アプリの改名と同じ検査):
/// 空は不可・31字まで・`: \ / ? * [ ]` は不可・同じ名前は不可。
fn check_sheet_name(book: &book::Book, name: &str) -> PyResult<()> {
    if name.is_empty() {
        return Err(PyValueError::new_err("シート名が空です"));
    }
    if name.chars().count() > 31 || name.contains([':', '\\', '/', '?', '*', '[', ']']) {
        return Err(PyValueError::new_err(format!(
            "「{name}」はシート名にできません(31字まで。: \\ / ? * [ ] は不可)"
        )));
    }
    if book.sheets.iter().any(|s| s.name == name) {
        return Err(PyValueError::new_err(format!("同じ名前のシートがある: {name:?}")));
    }
    Ok(())
}

/// Python へ返す値。Empty は None(Option 側)で返す。
/// エラー値(#DIV/0! など)は文字列で返す — 表計算の作法どおり。
#[derive(IntoPyObject)]
enum Out {
    Num(f64),
    /// **整数は int で返す**(2026-08-15)。中は f64 だが、openpyxl は
    /// xlsx の `<v>340</v>` を int で返すので、`340` が `340.0` になると
    /// 見せる前に毎回 `int()` が要り、品番や個数の桁が汚れる
    Int(i64),
    Text(String),
    Bool(bool),
    /// A moment with a zone, as an aware `datetime` in that zone
    Obj(Py<PyAny>),
}

fn to_out(v: &Value) -> Option<Out> {
    match v {
        Value::Empty => None,
        // 整数の値は int で返す(openpyxl と同じ)。**桁があふれる大きな数と
        // 小数はそのまま f64** — 丸めて別の数にするより、型が変わるほうが害が小さい
        Value::Number(n) => Some(if n.fract() == 0.0 && n.abs() < 9.007_199_254_740_992e15 {
            Out::Int(*n as i64)
        } else {
            Out::Num(*n)
        }),
        Value::Text(s) => Some(Out::Text(s.clone())),
        Value::Bool(b) => Some(Out::Bool(*b)),
        Value::Error(e) => Some(Out::Text(e.clone())),
        // A moment with a zone becomes an aware datetime (zoneinfo), so that
        // Python and Polars see the same moment and zone
        Value::Zoned { unix, zone, .. } => Python::attach(|py| -> PyResult<Py<PyAny>> {
            let zone_info = py.import("zoneinfo")?.getattr("ZoneInfo")?.call1((zone.as_str(),))?;
            let dt = py.import("datetime")?.getattr("datetime")?.getattr("fromtimestamp")?.call1((*unix, zone_info))?;
            Ok(dt.unbind())
        })
        .ok()
        .map(Out::Obj)
        .or_else(|| Some(Out::Text(v.display()))),
    }
}

/// A Python value as a cell, and the number format to put on a cell that
/// has none (a date). The one conversion for `ws["A1"] = v`, `append`, and
/// the arrays and lists of `write_array`.
fn cell_of(value: Option<&Bound<'_, PyAny>>, d1904: bool) -> PyResult<(Cell, Option<&'static str>)> {
    Ok(match value {
        None => (Cell::default(), None),
        // datetime は date の子なので、必ず datetime を先に見る
        Some(v) => {
            if v.cast::<PyDateTime>().is_ok() {
                (num_cell(date_days(v, d1904)? as f64 + time_frac(v)?), Some("yyyy/m/d h:mm"))
            } else if v.cast::<PyDate>().is_ok() {
                (num_cell(date_days(v, d1904)? as f64), Some("yyyy/m/d"))
            } else if v.cast::<PyTime>().is_ok() {
                (num_cell(time_frac(v)?), Some("h:mm"))
            } else if let Ok(b) = v.extract::<bool>() {
                // bool を数より先に見る(Python の bool は int の子)
                (Cell { formula: None, value: Value::Bool(b), fmt: Default::default() }, None)
            } else if let Ok(n) = v.extract::<f64>() {
                (num_cell(n), None)
            } else if let Ok(t) = v.extract::<String>() {
                // **文字は文字のまま置く**(2026-08-15 に直した)。
                //
                // 前は `Cell::input(&t)` — **人が打った字の解釈器** — を
                // 通していたので、`ws["A1"] = "0001"` が数の 1 になり、
                // 品番・郵便番号・電話番号・会員番号が壊れていた。前後の
                // 空白も削られていた。**ファイルの口と打鍵の口は別物**で、
                // 打鍵の側が「0001 と打ったら数の 1」なのは Excel と同じで
                // 正しいが、API がそれを真似る理由は無い(openpyxl も
                // 文字は文字のまま置く。うちは「openpyxl の代替」と名乗る)。
                //
                // `=` で始まる字を式にするのだけは残す — openpyxl も
                // `ws["A1"] = "=SUM(A1:A2)"` を式として置く。
                // 空文字は空のセル(前と同じ。使っている範囲の数え方を変えない)
                if t.starts_with('=') || t.trim().is_empty() {
                    // **日付を返す式には日付の形式を薦める**(元の形式が
                    // 無いときだけ)。Python の date を置いたときと同じ作法 —
                    // 打った字が `"=TODAY()"` でも `date.today()` でも
                    // 画面は同じであるべき
                    let c = Cell::input(&t);
                    let df = c.formula.as_deref().and_then(Cell::date_format_of);
                    (c, df)
                } else {
                    (
                        Cell {
                            formula: None,
                            value: book::Value::Text(t),
                            fmt: Default::default(),
                        },
                        None,
                    )
                }
            } else {
                return Err(PyTypeError::new_err(format!(
                    "セルに置けるのは 数・bool・文字列・datetime/date/time・None。渡されたのは {}",
                    v.get_type().name().map(|n| n.to_string()).unwrap_or_default()
                )));
            }
        }
    })
}

/// 数の入ったセル(書式は呼び側で付け直す)。
fn num_cell(n: f64) -> Cell {
    Cell { formula: None, value: Value::Number(n), fmt: Default::default() }
}

/// date/datetime の年月日 → Excel の通し番号(日の部分)。
/// abi3 では C の accessor が使えないので、属性(year/month/day)で読む
fn date_days(v: &Bound<'_, PyAny>, date1904: bool) -> PyResult<i64> {
    let g = |n: &str| -> PyResult<i64> { v.getattr(n)?.extract() };
    Ok(date_serial_at(g("year")?, g("month")?, g("day")?, excel_epoch(date1904)))
}

/// time/datetime の時刻 → 日の割合(0.0〜)。
fn time_frac(v: &Bound<'_, PyAny>) -> PyResult<f64> {
    let g = |n: &str| -> PyResult<i64> { v.getattr(n)?.extract() };
    Ok((g("hour")? as f64 * 3600.0
        + g("minute")? as f64 * 60.0
        + g("second")? as f64
        + g("microsecond")? as f64 / 1e6)
        / 86400.0)
}

/// **どの言語で組むかを決めます。**
///
/// `lang=` が渡されたらそれ、無ければ環境変数 → 設定ファイル → OS の
/// 言語 → en の順です(決め方は `book::lang` に1本)。
///
/// 言語は処理系に1つしかありません。1つの Python の中で2冊を別の言語で
/// 作ると、**後から開いたほうの言語で両方とも保存されます**。
pub(crate) fn set_language_of(lang: Option<&str>) {
    if let Some(t) = lang {
        typeset::font::set_default_language(&book::lang::decide(Some(t)));
    }
}

/// A copy of the book whose rows are fitted to what they hold, as the xlsx
/// reader does on open, so that a book printed from Python prints as it does
/// after a save and reopen. Heights set by hand stay.
fn fitted_for_print(book: &book::Book) -> book::Book {
    let mut b = book.clone();
    let standard = b.default_font.clone();
    let basis = b.col_basis;
    // An ods is measured as LibreOffice does, without `palt`
    let _plain = b.print_as_libreoffice.then(typeset::font::without_kana_palt);
    for sh in &mut b.sheets {
        book::row_fit::refit_rows(sh, standard.as_ref(), &basis);
    }
    b
}

/// xlsx のブック。
#[pyclass(name = "Book")]
struct PyBook {
    inner: Arc<Mutex<Inner>>,
}

#[pymethods]
impl PyBook {
    /// 空のブック(Sheet1 が1枚)。
    ///
    /// `lang` は組むときの言語です(`"ja"`, `"en"` など)。渡さなければ
    /// 設定ファイルと OS の言語から決めます(2026-08-30)。
    #[new]
    #[pyo3(signature = (lang = None))]
    fn new(lang: Option<&str>) -> PyBook {
        set_language_of(lang);
        PyBook {
            inner: Arc::new(Mutex::new(Inner { damaged: None,
                book: book::Book::new(),
                original: None,
                unsupported: Vec::new(),
                pending: Vec::new(), stale: Vec::new(), plain: Vec::new(), spilling: Vec::new(), made_from: None, dir: None,
            })),
        }
    }

    /// xlsx を開く。式は開いた時点で再計算される。
    ///
    /// `lang` は [`PyBook::new`] と同じです。
    // `platform` is "windows" (the default) or "mac": the Excel that made the
    // file, which decides how column widths turn into lengths.
    // `time_zone` is an IANA name such as "Asia/Tokyo" for the workbook's
    // clock times; None = the zone this computer is set to.
    #[staticmethod]
    #[pyo3(signature = (path, lang = None, platform = None, time_zone = None, allow_damaged = false))]
    fn open(
        path: &str,
        lang: Option<&str>,
        platform: Option<&str>,
        time_zone: Option<&str>,
        allow_damaged: bool,
    ) -> PyResult<PyBook> {
        if let Some(z) = time_zone {
            if !book::tz::is_zone(z.trim()) {
                return Err(PyValueError::new_err(format!(
                    "time_zone は IANA の名前です(例 \"Asia/Tokyo\"): {z:?}"
                )));
            }
        }
        set_language_of(lang);
        let platform = match platform.map(|p| p.to_ascii_lowercase()) {
            None => book::Platform::Windows,
            Some(p) if p == "windows" => book::Platform::Windows,
            Some(p) if p == "mac" => book::Platform::Mac,
            Some(p) => {
                return Err(PyValueError::new_err(format!(
                    "platform は \"windows\" か \"mac\" です: {p:?}"
                )))
            }
        };
        // A workbook written as AsciiDoc (.sheet.adoc / .form.adoc) opens with
        // its look (the format it names with `:書式:`, the standard of its folder, or the
        // old lone `.tmpl.adoc` of its folder)
        if path.to_ascii_lowercase().ends_with(".adoc") {
            let (mut book, report) = typeset::book_adoc::open(std::path::Path::new(path))
                .map_err(|e| PyIOError::new_err(format!("{path}: adoc として読めない: {e}")))?;
            // A large table keeps its data in a Parquet file next to the text; read it
            // before the recalculation. What could not be read is reported like the
            // other readers do (the sheet then opens with its columns and no rows).
            let dir = std::path::Path::new(path).parent().unwrap_or(std::path::Path::new("."));
            let dir = if dir.as_os_str().is_empty() { std::path::Path::new(".") } else { dir };
            let d1904 = book.date1904;
            let mut report = report;
            for s in book.sheets.iter_mut().filter(|s| s.data_file.is_some()) {
                report.extend(pivot::parquet::load_sheet_file(s, dir, d1904));
            }
            recalc_all(&mut book);
            return Ok(PyBook {
                inner: Arc::new(Mutex::new(Inner { damaged: None, book, original: None, unsupported: report.into_iter().map(|r| (r, 1)).collect(), pending: Vec::new(), stale: Vec::new(), plain: Vec::new(), spilling: Vec::new(), made_from: None, dir: Some(dir.to_path_buf()) })),
            });
        }
        let bytes = std::fs::read(path)
            .map_err(|e| PyIOError::new_err(format!("{path}: 読めない: {e}")))?;
        // An .ods opens through the reader the app uses (sheet::ods)
        if path.to_ascii_lowercase().ends_with(".ods") || path.to_ascii_lowercase().ends_with(".ots") {
            let (mut book, rep) = sheet::ods::read(std::io::Cursor::new(&bytes))
                .map_err(|e| PyIOError::new_err(format!("{path}: ods として読めない: {e}")))?;
            recalc_opened(&mut book);
            return Ok(PyBook {
                inner: Arc::new(Mutex::new(Inner { damaged: None, book, original: None, unsupported: rep.unsupported, pending: Vec::new(), stale: Vec::new(), plain: Vec::new(), spilling: Vec::new(), made_from: None, dir: None })),
            });
        }
        // An .xls (Excel 97-2003) opens through the reader the app uses (sheet::xls). It keeps
        // no original, so a save writes a new xlsx
        if path.to_ascii_lowercase().ends_with(".xls") {
            let (mut book, rep) = sheet::xls::read(std::io::Cursor::new(&bytes))
                .map_err(|e| PyIOError::new_err(format!("{path}: xls として読めない: {e}")))?;
            recalc_opened(&mut book);
            return Ok(PyBook {
                inner: Arc::new(Mutex::new(Inner { damaged: None, book, original: None, unsupported: rep.unsupported, pending: Vec::new(), stale: Vec::new(), plain: Vec::new(), spilling: Vec::new(), made_from: None, dir: None })),
            });
        }
        let opts = xlsx::ReadOptions { platform, date1904: None, time_zone: time_zone.map(str::to_string) };
        let (mut book, rep) = xlsx::read_damaged_with(std::io::Cursor::new(&bytes), &opts)
            .map_err(|e| PyIOError::new_err(format!("{path}: xlsx として読めない: {e}")))?;
        let damaged = damaged_file(path, &rep.broken, allow_damaged)?;
        recalc_opened(&mut book);
        // Pivot tables kept in our own part by an earlier version become pivot tables of the
        // file at the next save, when their cells are still what they give
        pivot::attach_snapshots(&mut book, pivot::from_def);
        Ok(PyBook {
            inner: Arc::new(Mutex::new(Inner { damaged,
                book,
                // The parts carried over by a save come from what was read
                original: Some(rep.repaired.unwrap_or(bytes)),
                unsupported: rep.unsupported,
                pending: Vec::new(), stale: Vec::new(), plain: Vec::new(), spilling: Vec::new(), made_from: None, dir: None,
            })),
        })
    }

    // **A form filled from data** (book::form): every {mark} in the form's
    // cells is replaced by what the data says, or by nothing
    #[staticmethod]
    // `dir` is where the picture files the data names are
    #[pyo3(signature = (form, data, dir = None))]
    fn fill(form: &PyBook, data: &PyBook, dir: Option<&str>) -> PyResult<PyBook> {
        let f = lock(&form.inner)?.book.clone();
        let d = lock(&data.inner)?.book.clone();
        let mut book = ops::drawlist::fill_form(&f, &d, dir.map(std::path::Path::new))
            .map_err(PyValueError::new_err)?;
        recalc_all(&mut book);
        Ok(PyBook {
            inner: Arc::new(Mutex::new(Inner { damaged: None,
                book,
                original: None,
                unsupported: Vec::new(),
                pending: Vec::new(), stale: Vec::new(), plain: Vec::new(), spilling: Vec::new(), made_from: Some((f, d)), dir: None,
            })),
        })
    }

    // An Excel template filled in place: the cells that change are written
    // into its sheets and every other part is copied as it was
    // (sheet::xlsx::patch). Returns what could not be put in place
    #[staticmethod]
    #[pyo3(signature = (template, data, out, dir = None))]
    fn fill_template(template: &str, data: &PyBook, out: &str, dir: Option<&str>) -> PyResult<Vec<String>> {
        let bytes = std::fs::read(template)
            .map_err(|e| PyIOError::new_err(format!("{template}: 読めない: {e}")))?;
        let d = lock(&data.inner)?.book.clone();
        let (filled, notes) = sheet::xlsx::patch::fill_template(&bytes, &d, dir.map(std::path::Path::new))
            .map_err(PyValueError::new_err)?;
        std::fs::write(out, filled).map_err(|e| PyIOError::new_err(format!("{out}: 書けない: {e}")))?;
        Ok(notes)
    }

    // The tables whose rows go on to a 別紙: (table, first row, last row)
    #[staticmethod]
    fn overflow(form: &PyBook, data: &PyBook) -> PyResult<Vec<(String, u32, u32)>> {
        let f = lock(&form.inner)?.book.clone();
        let d = lock(&data.inner)?.book.clone();
        let names: Vec<String> = book::form::fields(&f).into_iter().flat_map(|x| x.names).collect();
        Ok(book::form::overflow(names.iter().map(String::as_str), &d)
            .into_iter()
            .map(|o| (o.table, *o.rows.start(), *o.rows.end()))
            .collect())
    }

    // The names the form asks for that the data does not hold at all
    #[staticmethod]
    fn missing(form: &PyBook, data: &PyBook) -> PyResult<Vec<String>> {
        let f = lock(&form.inner)?.book.clone();
        let d = lock(&data.inner)?.book.clone();
        Ok(book::form::missing(&f, &d))
    }

    // The draw list as JSON text (docs/design/drawlist.ja.adoc); a book made
    // by `fill` also lists its fields
    fn draw_list(&self) -> PyResult<String> {
        let mut g = lock(&self.inner)?;
        recalc_all(&mut g.book);
        let v = match &g.made_from {
            Some((form, data)) => ops::drawlist::form(form, data, &g.book),
            None => ops::drawlist::book(&g.book),
        }
        .map_err(PyValueError::new_err)?;
        Ok(v.to_string())
    }

    // Writes a field's new value into this data book
    fn set_field(&self, name: &str, value: &str) -> PyResult<()> {
        let mut g = lock(&self.inner)?;
        book::form::set(&mut g.book, name, value).map_err(PyValueError::new_err)
    }

    // The form's fields: (sheet name, cell A1, mark names), in reading order
    fn fields(&self) -> PyResult<Vec<(String, String, Vec<String>)>> {
        let g = lock(&self.inner)?;
        Ok(book::form::fields(&g.book)
            .into_iter()
            .map(|f| (g.book.sheets[f.sheet].name.clone(), f.at.a1(), f.names))
            .collect())
    }

    /// The parts that could not be read in full (a damaged file opened with
    /// `allow_damaged=True`); empty when the file was read whole
    #[getter]
    fn damaged_parts(&self) -> PyResult<Vec<String>> {
        Ok(lock(&self.inner)?.damaged.as_ref().map(|d| d.parts.clone()).unwrap_or_default())
    }

    /// 保存する。開いた元のファイルがあれば、こちらが作り直さない部品
    /// (図形・テーマ・印刷設定・文書情報)を原本から持ち越す。
    ///
    /// 拡張子が `.pdf` なら紙に、`.png` なら絵になります。`dpi` は絵の
    /// 細かさで、既定は 150 です(`.png` のときだけ効きます)。
    #[pyo3(signature = (path, dpi = None, attributes = None))]
    fn save(&self, py: Python<'_>, path: &str, dpi: Option<f32>, attributes: Option<Vec<(String, String)>>) -> PyResult<()> {
        let mut g = lock(&self.inner)?;
        refuse_damaged(&g.damaged, path)?;
        recalc_all(&mut g.book);
        if std::path::Path::new(path).extension().is_some_and(|e| e.eq_ignore_ascii_case("adoc")) {
            // The warning is raised after the lock is let go, so a warning handler
            // that uses the book cannot block
            let long = typeset::book_adoc::long_sheets(&g.book);
            let r = save_adoc(&mut g, path, attributes);
            drop(g);
            r?;
            if !long.is_empty() {
                let list: Vec<String> = long.iter().map(|(n, r)| format!("{n}({r} 行)")).collect();
                let msg = format!(
                    "次のシートは {} 行を超えています: {}。adoc に書く表は、git で差分を読めるように、200 行までを目安にしています。大きな表に変えると(ws.to_large_table())、データを Parquet のファイルに書きます。",
                    typeset::book_adoc::WARN_ROWS,
                    list.join("、")
                );
                let msg = std::ffi::CString::new(msg.replace('\0', " ")).unwrap_or_default();
                // stacklevel 3: save_adoc's caller is the Python wrapper, then the user's call
                PyErr::warn(py, &py.get_type::<pyo3::exceptions::PyUserWarning>(), &msg, 3)?;
            }
            return Ok(());
        }
        // **`.png` なら絵にします**(2026-08-29)。頁ごとに1枚で、
        // 2枚目からは名前に `-2`・`-3` が付きます
        if std::path::Path::new(path)
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("png"))
        {
            ops::png::book(&fitted_for_print(&g.book), std::path::Path::new(path), dpi.unwrap_or(ops::png::DPI))
                .map_err(|e| PyIOError::new_err(format!("{path}: PNG にできない: {e}")))?;
            return Ok(());
        }
        // **`.pdf` なら紙にします**(2026-08-27)。頁番号はブック通しで、
        // 隠したシートは刷りません — 画面と同じです。
        // openpyxl には無い所です(本家は組版を持たないので作れません)
        if std::path::Path::new(path)
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
        {
            let cut = ops::pdf::book(&fitted_for_print(&g.book), std::path::Path::new(path))
                .map_err(|e| PyIOError::new_err(format!("{path}: PDF にできない: {e}")))?;
            if cut > 0 {
                // **黙って切らない。** 紙からはみ出した列があれば言います
                eprintln!("{path}: 紙に入らず切れた列が {cut} 桁あります");
            }
            return Ok(());
        }
        // `.ods` is written by the writer the app uses (sheet::ods); what it
        // cannot write is named on stderr, never dropped in silence
        if std::path::Path::new(path).extension().is_some_and(|e| e.eq_ignore_ascii_case("ods") || e.eq_ignore_ascii_case("ots")) {
            // An `.ots` is written as the template type
            let _target = book::macros::TargetGuard::new(std::path::Path::new(path));
            let (bytes, rep) = sheet::ods::write(&g.book);
            for (what, n) in &rep.left_out {
                eprintln!("{path}: not written to ods: {what} x {n}");
            }
            return std::fs::write(path, bytes).map_err(|e| PyIOError::new_err(format!("{path}: 書けない: {e}")));
        }
        // An .xls (Excel 97-2003) is read but never written; xlsx content under an .xls name
        // would not open in Excel
        if std::path::Path::new(path).extension().is_some_and(|e| e.eq_ignore_ascii_case("xls")) {
            return Err(PyIOError::new_err(format!("{path}: xls には書けません。.xlsx で保存してください")));
        }
        // A picture whose file could not be read is left out of the xlsx: say which
        let unread: Vec<String> = g
            .book
            .sheets
            .iter()
            .flat_map(|s| s.images.iter().chain(&s.images_new))
            .filter(|im| im.data.is_empty())
            .map(|im| im.file.clone())
            .collect();
        if !unread.is_empty() {
            let msg = format!("読み込めていない絵は xlsx に入れません: {}", unread.join("、"));
            let msg = std::ffi::CString::new(msg.replace('\0', " ")).unwrap_or_default();
            PyErr::warn(py, &py.get_type::<pyo3::exceptions::PyUserWarning>(), &msg, 2)?;
        }
        let mut buf = std::io::Cursor::new(Vec::new());
        // .xlsm and .xltm keep the VBA project of the file that was opened (never run)
        let _target = book::macros::TargetGuard::new(std::path::Path::new(path));
        let r = match &g.original {
            Some(bytes) => xlsx::write_with(&g.book, Some(std::io::Cursor::new(bytes)), &mut buf),
            None => xlsx::write(&g.book, &mut buf),
        };
        r.map_err(|e| PyIOError::new_err(format!("{path}: 書けない: {e}")))?;
        std::fs::write(path, buf.into_inner())
            .map_err(|e| PyIOError::new_err(format!("{path}: 書けない: {e}")))
    }

    /// シートの名前の一覧。
    #[getter]
    fn sheet_names(&self) -> PyResult<Vec<String>> {
        Ok(lock(&self.inner)?.book.sheets.iter().map(|s| s.name.clone()).collect())
    }

    /// **このブックの標準の書体**(名前, 大きさ pt)。無ければ None。
    ///
    /// xlsx の `styles.xml` の最初の書体です。書式を1つも持たないセルは
    /// この書体で描かれるので、`cell.font` もこれを返します
    /// (2026-09-01。前は None を返していて、openpyxl と食い違っていました)。
    #[getter]
    fn default_font(&self) -> PyResult<Option<(String, f32)>> {
        Ok(lock(&self.inner)?.book.default_font.clone())
    }

    // The book's default font (the first of styles.xml's fonts)
    fn set_default_font(&self, name: &str, pt: f32) -> PyResult<()> {
        lock(&self.inner)?.book.default_font = Some((name.to_string(), pt));
        Ok(())
    }

    // The look of the book (column widths, row heights, formats, page
    // setup) as a format file, `書式/name.tmpl.adoc` (the folder is made when missing)
    fn save_look(&self, path: &str) -> PyResult<()> {
        let g = lock(&self.inner)?;
        let src = typeset::booktmpl::write(&typeset::booktmpl::from_book(&g.book));
        if let Some(d) = std::path::Path::new(path).parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(d).map_err(|e| PyIOError::new_err(format!("{path}: 書けない: {e}")))?;
        }
        std::fs::write(path, src).map_err(|e| PyIOError::new_err(format!("{path}: 書けない: {e}")))
    }

    /// The name of the format the book uses (`:書式:` of a `.sheet.adoc`), or `None` when it
    /// names none (it then uses the format `標準` of its folder). Assigning a name makes the
    /// book use it: when the folder of the book has the file `書式/<name>.tmpl.adoc`, its look
    /// (column widths, row heights, cell formats, page setup) is put on the book. Assigning
    /// `None`, an empty string or `"標準"` takes the name away. The name is written by `save`.
    #[getter(format)]
    fn format_name(&self) -> PyResult<Option<String>> {
        Ok(lock(&self.inner)?.book.format.clone())
    }

    #[setter(format)]
    fn set_format(&self, name: Option<String>) -> PyResult<()> {
        let mut g = lock(&self.inner)?;
        let want = typeset::booktmpl::clean_format_name(name.as_deref());
        let dir = g.dir.clone();
        match dir {
            Some(d) if want.is_none() || typeset::booktmpl::find_named(&d, want.as_deref()).is_some() => {
                typeset::booktmpl::use_format(&mut g.book, &d, want.as_deref()).map_err(PyValueError::new_err)?;
            }
            _ => g.book.format = want,
        }
        Ok(())
    }

    /// The formats of the folder of the book (`<folder>/書式/*.tmpl.adoc`), `"標準"` first. The
    /// book must come from or be saved as a `.sheet.adoc` (`ValueError` otherwise).
    fn formats(&self) -> PyResult<Vec<String>> {
        let g = lock(&self.inner)?;
        let d = g.dir.as_ref().ok_or_else(|| PyValueError::new_err(NO_FORMAT_FOLDER))?;
        Ok(typeset::booktmpl::format_names(d))
    }

    /// Copies the format the book uses to `書式/<new_name>.tmpl.adoc` of its folder: the file
    /// of the format, or when it has none the look the book has now. A name that exists is
    /// refused (`ValueError`). The book keeps its own format; assign `book.format = new_name`
    /// to use the copy. Returns the file written.
    fn copy_format(&self, new_name: &str) -> PyResult<String> {
        let g = lock(&self.inner)?;
        let d = g.dir.as_ref().ok_or_else(|| PyValueError::new_err(NO_FORMAT_FOLDER))?;
        typeset::booktmpl::copy_format(&g.book, d, new_name)
            .map(|p| p.to_string_lossy().to_string())
            .map_err(PyValueError::new_err)
    }

    // Every font name the book uses: cells, runs in cells, shapes' text,
    // named styles and the default font, each once, in that order
    fn fonts_used(&self) -> PyResult<Vec<String>> {
        let g = lock(&self.inner)?;
        let b = &g.book;
        let mut out: Vec<String> = Vec::new();
        let mut put = |n: &Option<String>| {
            if let Some(n) = n {
                if !out.contains(n) {
                    out.push(n.clone());
                }
            }
        };
        for s in &b.sheets {
            s.cells.values().for_each(|c| put(&c.fmt.font));
            // A large-table sheet keeps its formats by column
            if let Some(d) = &s.data {
                (0..d.cols()).filter_map(|c| d.format(c)).for_each(|f| put(&f.font));
            }
            s.rich_runs.values().flatten().for_each(|r| put(&r.font));
            s.shapes.iter().chain(s.shapes_new.iter()).for_each(|sp| put(&sp.text_fmt.font));
        }
        b.named_styles.iter().for_each(|(_, _, f)| put(&f.font));
        b.named_styles_new.iter().for_each(|(_, f)| put(&f.font));
        put(&b.default_font.as_ref().map(|(n, _)| n.clone()));
        Ok(out)
    }

    // Replaces font names everywhere fonts_used looks, by the mapping
    // {old: new}. Returns how many places changed
    fn replace_fonts(&self, mapping: std::collections::HashMap<String, String>) -> PyResult<usize> {
        let mut g = lock(&self.inner)?;
        let b = &mut g.book;
        let mut n = 0usize;
        let mut swap = |f: &mut Option<String>| {
            if let Some(new) = f.as_ref().and_then(|old| mapping.get(old)) {
                *f = Some(new.clone());
                n += 1;
            }
        };
        for s in &mut b.sheets {
            s.cells.values_mut().for_each(|c| swap(&mut c.fmt.font));
            if s.data.is_some() {
                let _ = s.edit_data(|d| {
                    for c in 0..d.cols() {
                        if let Some(mut f) = d.format(c).cloned() {
                            let before = f.font.clone();
                            swap(&mut f.font);
                            if f.font != before {
                                d.set_format(c, f)?;
                            }
                        }
                    }
                    Ok(())
                });
            }
            s.rich_runs.values_mut().flatten().for_each(|r| swap(&mut r.font));
            s.shapes.iter_mut().chain(s.shapes_new.iter_mut()).for_each(|sp| swap(&mut sp.text_fmt.font));
        }
        b.named_styles.iter_mut().for_each(|(_, _, f)| swap(&mut f.font));
        b.named_styles_new.iter_mut().for_each(|(_, f)| swap(&mut f.font));
        if let Some((name, pt)) = b.default_font.clone() {
            let mut f = Some(name);
            swap(&mut f);
            b.default_font = f.map(|x| (x, pt));
        }
        Ok(n)
    }

    /// 読めなかったものの帳簿 [(名前, 件数)]。空なら取りこぼしなし。
    /// **黙って落とさない** — 開いた様式に読めないものがあれば、ここに出る。
    #[getter]
    fn unsupported(&self) -> PyResult<Vec<(String, usize)>> {
        Ok(lock(&self.inner)?.unsupported.clone())
    }

    /// 名前か番号(0起点)でシートを取る。`book["提案見積書"]` / `book[0]`。
    fn __getitem__(&self, key: &Bound<'_, PyAny>) -> PyResult<PySheet> {
        let g = lock(&self.inner)?;
        let idx = if let Ok(i) = key.extract::<usize>() {
            if i >= g.book.sheets.len() {
                return Err(PyIndexError::new_err(format!(
                    "シートは {} 枚しかない: {i}",
                    g.book.sheets.len()
                )));
            }
            i
        } else {
            let name = key.extract::<String>()?;
            g.book
                .sheets
                .iter()
                .position(|s| s.name == name)
                .ok_or_else(|| PyKeyError::new_err(format!("シートが無い: {name:?}")))?
        };
        Ok(PySheet { inner: Arc::clone(&self.inner), idx })
    }

    fn __len__(&self) -> PyResult<usize> {
        Ok(lock(&self.inner)?.book.sheets.len())
    }

    /// シートを1枚足す。同じ名前・xlsx で使えない名前はエラー。
    fn add_sheet(&self, name: &str) -> PyResult<PySheet> {
        let mut g = lock(&self.inner)?;
        check_sheet_name(&g.book, name)?;
        let fresh = g.book.fresh_sheet(name);
        g.book.sheets.push(fresh);
        let idx = g.book.sheets.len() - 1;
        Ok(PySheet { inner: Arc::clone(&self.inner), idx })
    }

    /// シートを丸ごと写して末尾に足す(中身・書式・結合・列幅・入力規則まで)。
    fn copy_sheet(&self, name: &str, new_name: &str) -> PyResult<PySheet> {
        let mut g = lock(&self.inner)?;
        check_sheet_name(&g.book, new_name)?;
        let src = g
            .book
            .sheets
            .iter()
            .position(|s| s.name == name)
            .ok_or_else(|| PyKeyError::new_err(format!("シートが無い: {name:?}")))?;
        let copy = g.book.copy_of_sheet(src, new_name);
        g.book.sheets.push(copy);
        g.book.copy_pivots(name, new_name);
        let idx = g.book.sheets.len() - 1;
        Ok(PySheet { inner: Arc::clone(&self.inner), idx })
    }

    /// シートを抜く。**最後の1枚は抜けない**(シートの無い xlsx は無い)。
    /// 抜いたシートを指していた式は再計算でエラー値になる(黙って別の
    /// シートを指すより良い)。手元の Sheet の札は**位置**で指しているので、
    /// 抜いた後は book[...] で引き直すこと。
    fn remove_sheet(&self, name: &str) -> PyResult<()> {
        let mut g = lock(&self.inner)?;
        if g.book.sheets.len() == 1 {
            return Err(PyValueError::new_err("最後の1枚は抜けません"));
        }
        let idx = g
            .book
            .sheets
            .iter()
            .position(|s| s.name == name)
            .ok_or_else(|| PyKeyError::new_err(format!("シートが無い: {name:?}")))?;
        g.book.remove_sheet(idx);
        recalc_all(&mut g.book);
        Ok(())
    }

    /// シートを並べ替える(`to` は 0 起点の新しい位置)。
    /// 手元の Sheet の札は**位置**で指しているので、並べ替えの後は引き直すこと。
    fn move_sheet(&self, name: &str, to: usize) -> PyResult<()> {
        let mut g = lock(&self.inner)?;
        let idx = g
            .book
            .sheets
            .iter()
            .position(|s| s.name == name)
            .ok_or_else(|| PyKeyError::new_err(format!("シートが無い: {name:?}")))?;
        if to >= g.book.sheets.len() {
            return Err(PyIndexError::new_err(format!(
                "シートは {} 枚しかない: {to}",
                g.book.sheets.len()
            )));
        }
        let s = g.book.sheets.remove(idx);
        g.book.sheets.insert(to, s);
        Ok(())
    }

    /// 1904 起点のブックか(workbookPr の date1904)。日付の計算・表示・
    /// datetime の受け渡しは全部この旗の起点で解釈する(2026-08-13)。
    #[getter]
    fn date1904(&self) -> PyResult<bool> {
        Ok(lock(&self.inner)?.book.date1904)
    }

    /// 起点を替える。**通し番号はそのまま**なので、既にある日付の意味が
    /// 4年動く(Excel でこの設定を切り替えたときと同じ)。再計算する。
    #[setter]
    fn set_date1904(&self, value: bool) -> PyResult<()> {
        let mut g = lock(&self.inner)?;
        g.book.date1904 = value;
        recalc_all(&mut g.book);
        Ok(())
    }

    // The workbook's time zone (an IANA name). Empty = the zone this computer
    // is set to. NOW() and TODAY() give the clock time in this zone.
    #[getter]
    fn time_zone(&self) -> PyResult<String> {
        Ok(lock(&self.inner)?.book.time_zone.clone())
    }

    #[setter]
    fn set_time_zone(&self, value: &str) -> PyResult<()> {
        let v = value.trim();
        if !v.is_empty() && !book::tz::is_zone(v) {
            return Err(PyValueError::new_err(format!(
                "time_zone は IANA の名前です(例 \"Asia/Tokyo\"): {value:?}"
            )));
        }
        let mut g = lock(&self.inner)?;
        g.book.time_zone = v.to_string();
        recalc_all(&mut g.book);
        Ok(())
    }


    /// **ブックの情報**(docProps/core.xml)を dict で読む。
    ///
    /// 鍵: creator / title / subject / keywords / description。
    /// creator は `;` 区切りで何人でも入る決めなので、そのまま繋いで返します。
    fn props<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let g = lock(&self.inner)?;
        let p = &g.book.props;
        let d = PyDict::new(py);
        d.set_item("creator", p.creators.join("; "))?;
        d.set_item("title", &p.title)?;
        d.set_item("subject", &p.subject)?;
        d.set_item("keywords", &p.keywords)?;
        d.set_item("description", &p.description)?;
        Ok(d)
    }

    /// ブックの情報を書く。**渡した鍵だけ**を替えます。
    #[pyo3(signature = (**kw))]
    fn set_props(&self, kw: Option<&Bound<'_, PyDict>>) -> PyResult<()> {
        let Some(kw) = kw else { return Ok(()) };
        let mut g = lock(&self.inner)?;
        for (k, v) in kw.iter() {
            let k: String = k.extract()?;
            let v: String = if v.is_none() { String::new() } else { v.extract()? };
            let p = &mut g.book.props;
            match k.as_str() {
                // 1つの欄に `;` 区切りで何人でも入ります。空なら誰も居ない
                "creator" => {
                    p.creators = v
                        .split(';')
                        .map(|x| x.trim().to_string())
                        .filter(|x| !x.is_empty())
                        .collect()
                }
                "title" => p.title = v,
                "subject" => p.subject = v,
                "keywords" => p.keywords = v,
                "description" => p.description = v,
                _ => {
                    return Err(pyo3::exceptions::PyValueError::new_err(format!(
                        "ブックの情報に「{k}」はありません。使えるのは \
                         creator / title / subject / keywords / description"
                    )))
                }
            }
        }
        Ok(())
    }

    /// 名前付きセル様式を**作る**(openpyxl の add_named_style)。
    /// 書式は `set_fmt` と同じ鍵の dict で渡す。保存で styles.xml の
    /// cellStyleXfs / cellStyles に**追記**する(原本の索引は動かさない)。
    #[pyo3(signature = (name, **kw))]
    fn add_named_style(&self, name: &str, kw: Option<&Bound<'_, PyDict>>) -> PyResult<()> {
        if name.is_empty() {
            return Err(PyValueError::new_err("様式の名前が空です"));
        }
        let mut g = lock(&self.inner)?;
        if g.book.named_styles.iter().any(|(n, _, _)| n == name)
            || g.book.named_styles_new.iter().any(|(n, _)| n == name)
        {
            return Err(PyValueError::new_err(format!("様式「{name}」は既にあります")));
        }
        let mut f = book::CellFormat::default();
        if let Some(kw) = kw {
            apply_fmt(&mut f, kw)?;
        }
        g.book.named_styles_new.push((name.to_string(), f));
        Ok(())
    }

    /// 名前付きセル様式の一覧 [(名前, 組み込みの番号)]。
    /// **定義は原本の styles.xml が持ち、保存でそのまま持ち越される** —
    /// ここは名乗りの写し(型紙の見出しの大きさなどを引くのに使う)。
    #[getter]
    fn named_styles(&self) -> PyResult<Vec<(String, Option<u32>)>> {
        let g = lock(&self.inner)?;
        // 原本の様式 + **このアプリで足した分**(保存で styles.xml に入る)
        Ok(g.book
            .named_styles
            .iter()
            .map(|(n, b, _)| (n.clone(), *b))
            .chain(g.book.named_styles_new.iter().map(|(n, _)| (n.clone(), None)))
            .collect())
    }

    /// 名前付き様式の**書式**を dict で引く(Sheet.fmt と同じ鍵)。
    /// 無い名前は KeyError。
    fn named_style_fmt<'py>(
        &self,
        py: Python<'py>,
        name: &str,
    ) -> PyResult<Bound<'py, PyDict>> {
        let g = lock(&self.inner)?;
        let f = g
            .book
            .named_styles
            .iter()
            .find(|(n, _, _)| n == name)
            .map(|(_, _, f)| f.clone())
            .or_else(|| {
                g.book.named_styles_new.iter().find(|(n, _)| n == name).map(|(_, f)| f.clone())
            })
            .ok_or_else(|| PyKeyError::new_err(format!("名前付き様式が無い: {name:?}")))?;
        fmt_dict(py, &f)
    }

    /// Calculates every formula. A workbook opened from a file keeps the file's values until
    /// then; a formula with a function or a syntax this engine does not know keeps them
    fn recalc(&self) -> PyResult<()> {
        let mut g = lock(&self.inner)?;
        recalc_full(&mut g.book);
        Ok(())
    }
}

/// 1枚のシート。セルは A1 形式で読み書きする。
#[pyclass(name = "Sheet")]
struct PySheet {
    inner: Arc<Mutex<Inner>>,
    idx: usize,
}

impl PySheet {
    fn with<T>(&self, f: impl FnOnce(&mut book::Sheet) -> PyResult<T>) -> PyResult<T> {
        let mut g = lock_as_is(&self.inner)?;
        // What was written on this sheet itself cannot be waiting for the others, unless they
        // lead back to it
        if g.pending.iter().any(|i| *i != self.idx) || !g.pending.is_empty() && reads_itself(&g.book, self.idx) {
            g.settle();
        }
        g.calculate(self.idx);
        let s = g
            .idx_sheet(self.idx)
            .ok_or_else(|| PyKeyError::new_err("このシートはもうブックに無い"))?;
        f(s)
    }

    /// The sheet for something that has nothing to do with the values of formulas (a format, a
    /// comment). Cells that wait for their calculation go on waiting
    fn with_as_is<T>(&self, f: impl FnOnce(&mut book::Sheet, &book::ColBasis) -> PyResult<T>) -> PyResult<T> {
        let mut g = lock_as_is(&self.inner)?;
        let basis = g.book.col_basis;
        let s = g
            .idx_sheet(self.idx)
            .ok_or_else(|| PyKeyError::new_err("このシートはもうブックに無い"))?;
        f(s, &basis)
    }

    /// Changes the sheet and calculates it with the whole book around it
    /// (INDIRECT("別の表!A1") too)
    fn with_calc<T>(&self, f: impl FnOnce(&mut book::Sheet) -> PyResult<T>) -> PyResult<T> {
        let mut g = lock_as_is(&self.inner)?;
        g.calculate(self.idx);
        g.plain.clear();
        let s = g
            .idx_sheet(self.idx)
            .ok_or_else(|| PyKeyError::new_err("このシートはもうブックに無い"))?;
        let r = f(s)?;
        recalc_one(&mut g.book, self.idx);
        g.wait_for_readers(self.idx);
        Ok(r)
    }

    /// Deletes `count` lines from `at`. A table keeps its heading row while it has other rows, as in
    /// the program
    fn remove_lines(&self, at: u32, count: u32, is_row: bool) -> PyResult<()> {
        if count == 0 {
            return Ok(());
        }
        self.with_lines(|b, i| {
            b.remove_lines_at(i, at, at.saturating_add(count - 1), is_row).map_err(|e| {
                PyValueError::new_err(if e == "table-part" {
                    "表の見出しの行だけを削除することはできません。表の全体を削除してください".to_string()
                } else {
                    e
                })
            })
        })
    }

    /// Inserts or deletes a row or a column of this sheet as the program does: the formulas of
    /// every sheet, the names, the charts, the pictures and the rules follow the lines
    fn with_lines(&self, f: impl FnOnce(&mut book::Book, usize) -> PyResult<()>) -> PyResult<()> {
        let mut g = lock_as_is(&self.inner)?;
        if g.idx_sheet(self.idx).is_none() {
            return Err(PyKeyError::new_err("このシートはもうブックに無い"));
        }
        g.calculate(self.idx);
        g.plain.clear();
        f(&mut g.book, self.idx)?;
        recalc_one(&mut g.book, self.idx);
        g.wait_for_readers(self.idx);
        Ok(())
    }
}

/// What a large-table sheet cannot do (one message for every refusal)
const NOT_FOR_LARGE_TABLE: &str = "大きな表のシートでは、この操作はできません。\
大きな表のシートでできるのは、値の読み書き(ws[\"B2\"] = 値)、行と列の挿入と削除、append、write_df、read_df、\
列幅・行の高さ・印刷の設定です。セルごとの書式、結合、コメント、リンク、数式が要るときは、\
to_cells() で普通のシートに戻してください。";

/// Saves the book as `.adoc` (typeset::book_adoc): cells, formulas, merges and marks; the
/// look goes to a template (save_look). `attributes` are written under the title as
/// `:name: value`. A large table's data goes to its Parquet file first, so a failure
/// leaves the old text as it was; the text is written last.
fn save_adoc(g: &mut Inner, path: &str, attributes: Option<Vec<(String, String)>>) -> PyResult<()> {
    let dir = std::path::Path::new(path).parent().unwrap_or(std::path::Path::new("."));
    let dir = if dir.as_os_str().is_empty() { std::path::Path::new(".") } else { dir };
    let stem = typeset::book_adoc::book_stem(std::path::Path::new(path));
    typeset::book_adoc::assign_data_files(&mut g.book, &stem).map_err(PyValueError::new_err)?;
    let d1904 = g.book.date1904;
    for s in &g.book.sheets {
        pivot::parquet::save_sheet_file(s, dir, d1904).map_err(PyIOError::new_err)?;
    }
    // Pictures go to files next to it (images/…), as the app saves them; this gives the
    // names that the text then carries
    typeset::book_meta::save_images(&mut g.book, dir).map_err(PyIOError::new_err)?;
    // The folder it is saved into is where its formats are looked for from now on
    g.dir = Some(dir.to_path_buf());
    let mut src = typeset::book_adoc::write(&g.book);
    let head: String = attributes.unwrap_or_default().iter().map(|(k, v)| format!(":{k}: {v}\n")).collect();
    if !head.is_empty() {
        match src.find('\n') {
            Some(i) if src.starts_with("= ") => src.insert_str(i + 1, &head),
            // with no title the attributes are the header, ended by a blank line
            _ => src.insert_str(0, &format!("{head}\n")),
        }
    }
    std::fs::write(path, src).map_err(|e| PyIOError::new_err(format!("{path}: 書けない: {e}")))
}

/// Refuses the operation on a large-table sheet, which has no cells
fn not_large_table(s: &book::Sheet) -> PyResult<()> {
    if s.data.is_some() {
        return Err(PyValueError::new_err(NOT_FOR_LARGE_TABLE));
    }
    Ok(())
}

impl Inner {
    fn idx_sheet(&mut self, idx: usize) -> Option<&mut book::Sheet> {
        self.book.sheets.get_mut(idx)
    }
}

#[pymethods]
impl PySheet {
    #[getter]
    fn name(&self) -> PyResult<String> {
        self.with(|s| Ok(s.name.clone()))
    }

    /// 改名。**式の参照(`古い名前!A1`)と名前の定義も追随する** — アプリの
    /// 改名と同じ作法(typeset::book::rename_sheet_refs)。文字列の中
    /// (INDIRECT("古!A1") 等)は書き換えない — あれは data であって参照ではない。
    #[setter]
    fn set_name(&self, value: &str) -> PyResult<()> {
        let mut g = lock(&self.inner)?;
        let old = g
            .book
            .sheets
            .get(self.idx)
            .map(|s| s.name.clone())
            .ok_or_else(|| PyKeyError::new_err("このシートはもうブックに無い"))?;
        if value == old {
            return Ok(());
        }
        check_sheet_name(&g.book, value)?;
        rename_sheet_refs(&mut g.book, &old, value);
        g.book.sheets[self.idx].rename(value);
        recalc_book(&mut g.book, self.idx);
        Ok(())
    }

    /// 計算後の値。空なら None、エラー(#DIV/0! 等)は文字列。
    fn __getitem__(&self, key: &str) -> PyResult<Option<Out>> {
        let p = parse_ref(key)?;
        self.with(|s| Ok(to_out(&s.value(p))))
    }

    /// セルに置く。**書式(罫線・結合・表示形式)は据え置き** — それが存在理由。
    ///
    /// - 数・bool はそのまま値になる
    /// - `datetime.date` / `datetime.datetime` / `datetime.time` は Excel の
    ///   通し番号(1899-12-30 起点。DATE 関数と同じ一本道)になる。
    ///   セルに表示形式が無いときだけ日付の形式を付ける(数字の羅列で見せない)。
    ///   帳票の日付セルには元の表示形式が付いているので、それに従う
    /// - 文字列は「calc で打ったのと同じ」解釈: `"=SUM(A1:A3)"` は式、
    ///   `"123"` は数、それ以外は文字
    /// - None は中身を消す(罫線だけのセルは枠として残る)
    ///
    /// The formulas are calculated when something is read or saved, so a loop that writes many
    /// cells calculates once.
    fn __setitem__(&self, key: &str, value: Option<Bound<'_, PyAny>>) -> PyResult<()> {
        let p = parse_ref(key)?;
        let d1904 = lock_as_is(&self.inner)?.book.date1904;
        let (cell, date_fmt) = cell_of(value.as_ref(), d1904)?;
        let formula = cell.formula.clone();
        self.with_as_is(|s, _| {
            // A large-table sheet takes the value into its table, or says why not
            if s.data.is_some() {
                return s.set_checked(p, cell).map_err(PyValueError::new_err);
            }
            let mut fmt = s.get(p).map(|c| c.fmt.clone()).unwrap_or_default();
            if fmt.number_format.is_none() {
                if let Some(df) = date_fmt {
                    fmt.number_format = Some(df.into());
                }
            }
            let mut cell = cell;
            cell.fmt = fmt;
            s.set(p, cell);
            s.entered(p);
            Ok(())
        })?;
        lock_as_is(&self.inner)?.wrote(self.idx, formula.as_deref());
        Ok(())
    }

    /// セルの式("=SUM(A1:A3)" の形)。式が無ければ None。
    fn formula(&self, key: &str) -> PyResult<Option<String>> {
        let p = parse_ref(key)?;
        self.with_as_is(|s, _| Ok(s.get(p).and_then(|c| c.formula.as_ref().map(|f| format!("={f}")))))
    }

    /// 表示形式(#,##0 など)を当てた、画面に出るのと同じ文字列。
    fn display(&self, key: &str) -> PyResult<String> {
        let p = parse_ref(key)?;
        let d1904 = lock_as_is(&self.inner)?.book.date1904;
        self.with(|s| {
            let shown = s.cell_view(p).map(|c| format_value(&c.value, c.fmt.number_format.as_deref(), d1904));
            Ok(shown.unwrap_or_default())
        })
    }

    /// 使われている範囲 (行数, 列数)。DataFrame の shape と同じ向き。
    #[getter]
    fn shape(&self) -> PyResult<(u32, u32)> {
        self.with(|s| Ok(s.extent()))
    }

    /// The number of rows up to the last one in use, for `append`: `shape` looks at every cell
    /// for the columns
    #[getter]
    fn row_count(&self) -> PyResult<u32> {
        let rows = |s: &mut book::Sheet| match &s.data {
            Some(d) => d.rows() as u32 + 1,
            None => s.cells.last_key_value().map_or(0, |(p, _)| p.row + 1),
        };
        // Only arrays put values into other cells than their own
        let spills = lock_as_is(&self.inner)?.spilling.contains(&self.idx);
        if spills || self.with_as_is(|s, _| Ok(!s.spills.is_empty()))? {
            return self.with(|s| Ok(rows(s)));
        }
        self.with_as_is(|s, _| Ok(rows(s)))
    }

    /// 使われている範囲の値を list[list](行ごと)で。
    /// `polars.DataFrame(s.values(), orient="row")` でそのまま表になる。
    fn values(&self) -> PyResult<Vec<Vec<Option<Out>>>> {
        self.with(|s| {
            let (rows, cols) = s.extent();
            Ok((0..rows)
                .map(|r| {
                    (0..cols).map(|c| to_out(&s.value(Pos { row: r, col: c }))).collect()
                })
                .collect())
        })
    }

    /// Writes a table that exports the Arrow C stream (a polars, pyarrow or
    /// pandas DataFrame) at `at`, the column names first when `header`.
    /// One call for the whole table (DESIGN "決め: Python との表のやり取りは
    /// Arrow", 2026-10-17). Formats stay; a date format is put only on cells
    /// that have none, as `ws["A1"] = date` does. The sheet is recalculated
    /// once. Returns (rows, columns) written, the header counted.
    ///
    /// With `large_table`, or on a sheet that already is a large-table sheet,
    /// the columns go into a table kept in columns, not into cells, and what
    /// the sheet held before is replaced. That needs `at` to be "A1" and
    /// `header` true.
    ///
    /// `file` is the Parquet path of the large table (checked by
    /// `book::check_data_path`); it needs a large-table sheet. Without it the
    /// path the sheet has is kept.
    #[pyo3(signature = (frame, at="A1", header=true, large_table=false, file=None))]
    fn write_frame(&self, frame: &Bound<'_, PyAny>, at: &str, header: bool, large_table: bool, file: Option<&str>) -> PyResult<(u32, u32)> {
        let origin = parse_ref(at)?;
        if let Some(f) = file {
            book::check_data_path(f).map_err(PyValueError::new_err)?;
        }
        let f = arrow::import(frame)?;
        let d1904 = lock(&self.inner)?.book.date1904;
        self.with_calc(|s| {
            if file.is_some() && !(large_table || s.data.is_some()) {
                return Err(PyValueError::new_err(
                    "file は大きな表のデータのファイルです。large_table=True にするか、大きな表のシートに使ってください。",
                ));
            }
            if large_table || s.data.is_some() {
                if origin != Pos::new(0, 0) || !header {
                    return Err(PyValueError::new_err(
                        "大きな表は、A1 から見出し付きで置きます。at は \"A1\" に、header は True にしてください。",
                    ));
                }
                // A column type that cannot be put is a TypeError, as for cells;
                // column names the table refuses are a ValueError
                let columns = pivot::arrow::to_columns(&f, d1904).map_err(pyo3::exceptions::PyTypeError::new_err)?;
                let table = book::DataTable::from_columns(columns).map_err(PyValueError::new_err)?;
                let shape = (table.rows() as u32 + 1, table.cols() as u32);
                s.set_data(table);
                if let Some(f) = file {
                    s.data_file = Some(book::DataFile { path: f.to_string(), attrs: s.data_file.take().map(|d| d.attrs).unwrap_or_default(), missing: false });
                } else if let Some(d) = s.data_file.as_mut() {
                    // The table was replaced, so a save writes it even when the file was
                    // not there when the book was opened
                    d.missing = false;
                }
                return Ok(shape);
            }
            arrow::write(s, &f, origin, header, d1904)
        })
    }

    /// Reads a range (the used range when none) as a table that exports the
    /// Arrow C stream; with `header` the first row names the columns. Column
    /// types come from the cells: Int64 / Float64, Date or Datetime when the
    /// number format shows one, Boolean, String, and String for a mix.
    #[pyo3(signature = (range=None, header=true))]
    fn read_frame(&self, range: Option<&str>, header: bool) -> PyResult<arrow::PyFrame> {
        let d1904 = lock(&self.inner)?.book.date1904;
        self.with(|s| {
            // The whole table of a large-table sheet is read from its columns
            if let (Some(d), None, true) = (&s.data, range, header) {
                return Ok(arrow::PyFrame::new(pivot::arrow::read_table(d, d1904)));
            }
            let (a, b) = match range {
                Some(r) => parse_range(r)?,
                None => {
                    let (rows, cols) = s.extent();
                    (Pos::new(0, 0), Pos::new(rows.saturating_sub(1), cols.saturating_sub(1)))
                }
            };
            arrow::read(s, a, b, header, d1904)
        })
    }

    /// Writes an array (numpy's ndarray, or a list of lists) at `at`. Numbers
    /// are read from the array's buffer in one go; everything else goes
    /// through `tolist()` and the conversion of `ws["A1"] = v`. A
    /// one-dimensional array is one column. Returns (rows, columns).
    #[pyo3(signature = (arr, at="A1"))]
    fn write_array(&self, arr: &Bound<'_, PyAny>, at: &str) -> PyResult<(u32, u32)> {
        let origin = parse_ref(at)?;
        let d1904 = lock(&self.inner)?.book.date1904;
        self.with_calc(|s| {
            not_large_table(s)?;
            ndarray::write(s, arr, origin, d1904)
        })
    }

    /// Reads a range (the used range when none) for an ndarray: numbers
    /// only come as `(bytes, "d" | "q", shape)`, booleans only as
    /// `(bytes, "?", shape)`, anything else as a list of lists.
    #[pyo3(signature = (range=None))]
    fn read_array(&self, py: Python<'_>, range: Option<&str>) -> PyResult<Py<PyAny>> {
        self.with(|s| {
            let (a, b) = match range {
                Some(r) => parse_range(r)?,
                None => {
                    let (rows, cols) = s.extent();
                    (Pos::new(0, 0), Pos::new(rows.saturating_sub(1), cols.saturating_sub(1)))
                }
            };
            ndarray::read(py, s, a, b)
        })
    }

    /// Is this a large-table sheet (its table is kept in columns, not in cells)?
    #[getter]
    fn is_large_table(&self) -> PyResult<bool> {
        self.with_as_is(|s, _| Ok(s.data.is_some()))
    }

    /// The Parquet path of a large-table sheet, or None (until the book is saved
    /// or a path is set).
    #[getter]
    fn large_table_file(&self) -> PyResult<Option<String>> {
        self.with(|s| Ok(s.data_file.as_ref().map(|d| d.path.clone())))
    }

    /// Sets the Parquet path (checked); None clears it, so the next save gives the default.
    #[setter]
    fn set_large_table_file(&self, path: Option<&str>) -> PyResult<()> {
        self.with(|s| {
            if s.data.is_none() {
                return Err(PyValueError::new_err("大きな表のシートではありません。データのファイルは、大きな表のシートだけが持ちます。"));
            }
            match path {
                None => s.data_file = None,
                Some(p) => {
                    book::check_data_path(p).map_err(PyValueError::new_err)?;
                    let attrs = s.data_file.take().map(|d| d.attrs).unwrap_or_default();
                    s.data_file = Some(book::DataFile { path: p.to_string(), attrs, missing: false });
                }
            }
            Ok(())
        })
    }

    /// Turns a sheet that has the shape of a table (the column names in row 1
    /// from A1, one kind of value in each column, nothing else) into a
    /// large-table sheet. Refused with the reason when the sheet does not fit.
    fn to_large_table(&self) -> PyResult<()> {
        self.with_calc(|s| s.to_data().map_err(PyValueError::new_err))
    }

    /// Turns a large-table sheet back into an ordinary sheet of cells.
    /// An ordinary sheet is left as it is.
    fn to_cells(&self) -> PyResult<()> {
        self.with_calc(|s| {
            s.data_to_cells();
            Ok(())
        })
    }

    /// Adds a row at the end of a large-table sheet's table. `cells` is
    /// (column, value) pairs; a column that is not named is empty. Nothing is
    /// added when a value does not fit its column.
    fn append_table_row(&self, cells: Vec<(u32, Option<Bound<'_, PyAny>>)>) -> PyResult<()> {
        let d1904 = lock(&self.inner)?.book.date1904;
        let mut values = Vec::with_capacity(cells.len());
        for (c, v) in &cells {
            values.push((*c, cell_of(v.as_ref(), d1904)?.0));
        }
        self.with_calc(|s| {
            let at = s.data.as_ref().ok_or_else(|| PyValueError::new_err("このシートは、大きな表のシートではありません。"))?.rows();
            s.edit_data(|d| d.insert_rows(at, 1)).map_err(PyValueError::new_err)?;
            for (c, cell) in values {
                if let Err(e) = s.set_checked(Pos::new(at as u32 + 1, c), cell) {
                    // Take the half-made row out again
                    let _ = s.edit_data(|d| d.delete_rows(at, 1));
                    return Err(PyValueError::new_err(e));
                }
            }
            Ok(())
        })
    }

    /// セル結合の一覧 [("A1", "B2"), …](左上, 右下)。帳票の枠組みが見える。
    #[getter]
    fn merges(&self) -> PyResult<Vec<(String, String)>> {
        self.with(|s| Ok(s.merges.iter().map(|(a, b)| (a.a1(), b.a1())).collect()))
    }

    /// セルを結合する("A1:B2")。アプリの「結合だけ」と同じ家の作法
    /// (typeset::book::ops の Sheet::merge): 重なる結合は先に外れ、左上が
    /// 空なら読み順で最初の中身が**書式ごと**左上へ移り、左上以外の中身は
    /// 消える(書式は残る)— 残すと見えない値が SUM に効いて帳票が嘘をつく。
    /// 揃えは触らない。
    fn merge_cells(&self, range: &str) -> PyResult<()> {
        let (a, b) = parse_range(range)?;
        if a == b {
            return Err(PyValueError::new_err(format!("1マスは結合できない: {range:?}")));
        }
        self.with_calc(|s| {
            not_large_table(s)?;
            s.merge(a, b);
            Ok(())
        })
    }

    /// 範囲に**掛かる**結合を解く(アプリの「解除」と同じ)。返りは解いた数。
    /// 中身は戻らない(結合のときに消している)。
    fn unmerge_cells(&self, range: &str) -> PyResult<usize> {
        let (a, b) = parse_range(range)?;
        self.with(|s| Ok(s.unmerge(a, b)))
    }

    /// Float a picture (PNG / JPEG) on the sheet. The top left is anchored to the
    /// `at` cell (xlsx's oneCellAnchor). This is the same route as the app's
    /// Insert > Chart: you can pass the path or the bytes of a PNG drawn with
    /// matplotlib as they are. The size is measured from the picture (override it
    /// with width_px / height_px).
    #[pyo3(signature = (image, at="A1", width_px=None, height_px=None))]
    fn add_image(
        &self,
        image: &Bound<'_, PyAny>,
        at: &str,
        width_px: Option<f32>,
        height_px: Option<f32>,
    ) -> PyResult<()> {
        let data: Vec<u8> = if let Ok(b) = image.extract::<Vec<u8>>() {
            b
        } else if let Ok(p) = image.extract::<String>() {
            std::fs::read(&p).map_err(|e| PyIOError::new_err(format!("{p}: 読めない: {e}")))?
        } else {
            return Err(PyTypeError::new_err(
                "画像は 径路の文字列 か bytes(PNG / JPEG)で渡してください",
            ));
        };
        let p = parse_ref(at)?;
        let (w, h) = ops::image_px(&data)
            .ok_or_else(|| PyValueError::new_err("PNG / JPEG として読めない(大きさが測れない)"))?;
        self.with(|s| {
            s.images_new.push(SheetImage {
                file: String::new(),
                look: Default::default(),
                at: p,
                dx_px: 0.0,
                dy_px: 0.0,
                width_px: width_px.unwrap_or(w as f32),
                height_px: height_px.unwrap_or(h as f32),
                data,
                z: 0,
            });
            Ok(())
        })
    }

    /// シートの画像 [(留めたセル, 幅px, 高さpx)]。開いた帳票にあった物と、
    /// add_image で足した物の両方が見える。
    #[getter]
    fn images(&self) -> PyResult<Vec<(String, f32, f32)>> {
        self.with(|s| {
            Ok(s.images
                .iter()
                .chain(s.images_new.iter())
                .map(|im| (im.at.a1(), im.width_px, im.height_px))
                .collect())
        })
    }

    /// 固定枠。openpyxl と同じ A1 形式 — "B2" は上1行・左1列を固定、
    /// "A2" は上1行だけ、None(か "A1")は固定なし。
    #[getter]
    fn freeze_panes(&self) -> PyResult<Option<String>> {
        self.with(|s| {
            Ok(s.freeze.map(|f| Pos { row: f.frozen_rows, col: f.frozen_columns }.a1()))
        })
    }

    #[setter]
    fn set_freeze_panes(&self, value: Option<&str>) -> PyResult<()> {
        let f = match value {
            None => None,
            Some(v) => {
                let p = parse_ref(v)?;
                (p.row > 0 || p.col > 0)
                    .then_some(FreezePane { frozen_rows: p.row, frozen_columns: p.col })
            }
        };
        self.with(|s| {
            s.freeze = f;
            Ok(())
        })
    }

    /// **図形を1つ置く。**
    ///
    /// 図をこちらで描くための土台です(2026-08-27 発注者「チャートは
    /// python による独自描画でいいのでは」)。棒も扇も軸の目盛りも、
    /// この口で置いた図形の集まりです。
    ///
    /// - `kind` — rect / roundRect / ellipse / line / diamond / rightArrow /
    ///   path(`points` で好きな形)
    /// - `at` — 左上を留めるセル("A9")。`dx` `dy` はそこからのずらし(px)
    /// - `width` `height` — 大きさ(px)
    /// - `points` — `path` のときの点。**0〜1 に正規化**した (x, y) の列で、
    ///   図形の左上が (0,0)、右下が (1,1) です
    ///
    /// - `inset` — the space between the box and its text (px, all four
    ///   sides). Unset, DrawingML's default: 0.1in left and right, 0.05in top
    ///   and bottom (ECMA-376 21.1.2.1.1)
    /// - `name` — the shape's name (the name box of Excel). `Book.fill` and
    ///   `Book.fill_template` take a shape named after a data item (角印, 写真)
    ///   as a picture field
    ///
    /// xlsx へは図形(prstGeom / custGeom)として書きます。**Excel でも
    /// 図形として開けます** — 絵にして貼るのではありません。
    #[pyo3(signature = (kind, at, width, height, *, dx=0.0, dy=0.0, fill=None,
                        line=None, line_w=1.5, text=None, points=None,
                        rot=0.0, alpha=1.0, font_pt=None, align=None, inset=None,
                        name=None))]
    #[allow(clippy::too_many_arguments)]
    fn add_shape(
        &self,
        kind: &str,
        at: &str,
        width: f32,
        height: f32,
        dx: f32,
        dy: f32,
        fill: Option<String>,
        line: Option<String>,
        line_w: f32,
        text: Option<String>,
        points: Option<Vec<(f32, f32)>>,
        rot: f32,
        alpha: f32,
        font_pt: Option<f32>,
        align: Option<&str>,
        inset: Option<f32>,
        name: Option<String>,
    ) -> PyResult<usize> {
        const KIND: &[&str] = &[
            "rect", "roundRect", "ellipse", "line", "diamond", "rightArrow", "path",
        ];
        if !KIND.contains(&kind) {
            return Err(PyValueError::new_err(format!(
                "図形の種類に「{kind}」はありません。使えるのは {}",
                KIND.join(" / ")
            )));
        }
        if kind == "path" && points.as_ref().is_none_or(|p| p.len() < 2) {
            return Err(PyValueError::new_err("path には points が2点以上要ります"));
        }
        let p = parse_ref(at)?;
        let mut fmt = book::TextFmt::default();
        if let Some(a) = align {
            fmt.align = match a {
                "left" => book::HAlign::Left,
                "center" => book::HAlign::Center,
                "right" => book::HAlign::Right,
                _ => {
                    return Err(PyValueError::new_err(format!(
                        "字の揃えは left / center / right です: {a:?}"
                    )))
                }
            };
        }
        fmt.size_pt = font_pt;
        if let Some(px) = inset {
            let mm = px.max(0.0) * 25.4 / 96.0;
            fmt.ins_mm = (mm, mm, mm, mm);
        }
        let sp = book::SheetShape {
            at: p,
            width_px: width,
            height_px: height,
            kind: kind.to_string(),
            fill: rgb_of(fill)?,
            line: rgb_of(line)?,
            text,
            text_fmt: fmt,
            points: points
                .unwrap_or_default()
                .into_iter()
                .map(|at| book::PathPoint { at, ..Default::default() })
                .collect(),
            dx_px: dx,
            dy_px: dy,
            rot,
            line_w,
            alpha: alpha.clamp(0.0, 1.0),
            name,
            ..Default::default()
        };
        self.with(|s| {
            s.shapes_new.push(sp.clone());
            Ok(s.shapes_new.len() - 1)
        })
    }

    /// **置いた図形の一覧。** 1つずつ dict で返します。
    ///
    /// 鍵: kind / at / dx / dy / width / height / fill / line / line_w /
    /// text / points / rot / alpha / name。読んだ図形も挿した図形も入ります。
    #[getter]
    fn shapes<'py>(&self, py: Python<'py>) -> PyResult<Vec<Bound<'py, PyDict>>> {
        self.with(|s| {
            s.shapes
                .iter()
                .chain(s.shapes_new.iter())
                .map(|sp| {
                    let d = PyDict::new(py);
                    d.set_item("kind", &sp.kind)?;
                    d.set_item("at", sp.at.a1())?;
                    d.set_item("dx", sp.dx_px)?;
                    d.set_item("dy", sp.dy_px)?;
                    d.set_item("width", sp.width_px)?;
                    d.set_item("height", sp.height_px)?;
                    d.set_item("fill", sp.fill.clone())?;
                    d.set_item("line", sp.line.clone())?;
                    d.set_item("line_w", sp.line_w)?;
                    d.set_item("text", sp.text.clone())?;
                    d.set_item(
                        "points",
                        sp.points.iter().map(|p| p.at).collect::<Vec<_>>(),
                    )?;
                    d.set_item("rot", sp.rot)?;
                    d.set_item("alpha", sp.alpha)?;
                    d.set_item("font", sp.text_fmt.font.clone())?;
                    d.set_item("size", sp.text_fmt.size_pt)?;
                    d.set_item("field", sp.field.clone())?;
                    d.set_item("name", sp.name.clone())?;
                    Ok(d)
                })
                .collect()
        })
    }

    // Changes a shape (its number in shapes()): the form field it is, its
    // text, the font of its text
    #[pyo3(signature = (index, *, field = None, text = None, font = None))]
    fn set_shape(&self, index: usize, field: Option<String>, text: Option<String>, font: Option<String>) -> PyResult<()> {
        // A save of a received xlsx writes the original drawing part and not
        // `Sheet::shapes`, and an ods save does not write the display copy of a
        // kept object (`SheetShape::kept`): an edit of such a shape would be
        // dropped on save, so it is refused. Without an original (a book from
        // adoc or new) the writers write `shapes`, and the edit is kept
        let has_original = lock(&self.inner)?.original.is_some();
        self.with(|s| {
            let n = s.shapes.len();
            let total = n + s.shapes_new.len();
            let sp = if index < n { s.shapes.get_mut(index) } else { s.shapes_new.get_mut(index - n) };
            let sp = sp.ok_or_else(|| PyIndexError::new_err(format!("図形は {total} 個です: {index}")))?;
            if index < n && (has_original || sp.kept) {
                return Err(pyo3::exceptions::PyValueError::new_err(format!(
                    "受け取った図形 {index} は変えられません。保存では元のまま書き戻すためです。"
                )));
            }
            if let Some(v) = field {
                sp.field = (!v.is_empty()).then_some(v);
            }
            if let Some(v) = text {
                sp.text = Some(v);
            }
            if let Some(v) = font {
                sp.text_fmt.font = Some(v);
            }
            Ok(())
        })
    }

    // The page margins in mm: (left, right, top, bottom), or None when the
    // sheet names none
    #[getter]
    fn margins_mm(&self) -> PyResult<Option<(f32, f32, f32, f32)>> {
        self.with(|s| Ok(s.margins_mm))
    }

    #[setter]
    fn set_margins_mm(&self, v: Option<(f32, f32, f32, f32)>) -> PyResult<()> {
        self.with(|s| {
            s.margins_mm = v;
            Ok(())
        })
    }

    // The print scale in percent (pageSetup scale), or None for 100
    #[getter]
    fn print_scale(&self) -> PyResult<Option<u32>> {
        self.with(|s| Ok(s.print_scale))
    }

    #[setter]
    fn set_print_scale(&self, v: Option<u32>) -> PyResult<()> {
        self.with(|s| {
            s.print_scale = v;
            Ok(())
        })
    }

    // The height (pt) of rows that state none
    #[getter]
    fn default_row_height(&self) -> PyResult<Option<f32>> {
        self.with(|s| Ok(s.default_row_height))
    }

    #[setter]
    fn set_default_row_height(&self, v: Option<f32>) -> PyResult<()> {
        self.with(|s| {
            s.default_row_height = v;
            Ok(())
        })
    }

    /// true: `sheetFormatPr` is saved without `customHeight` (as openpyxl does)
    #[setter]
    fn set_default_row_auto(&self, v: bool) -> PyResult<()> {
        self.with(|s| {
            s.default_row_auto = v;
            Ok(())
        })
    }

    #[getter]
    fn default_row_auto(&self) -> PyResult<bool> {
        self.with(|s| Ok(s.default_row_auto))
    }

    /// How many shapes this sheet has made in the app (the index the next
    /// `add_shape` returns)
    #[getter]
    fn shapes_new_count(&self) -> PyResult<usize> {
        self.with(|s| Ok(s.shapes_new.len()))
    }

    /// Makes the shapes from `first` (an index of `add_shape`) to the last one
    /// the drawing of one chart. The app and the PDF draw them; an xlsx save
    /// writes a real chart for them, described by `spec` (a dict: kind, bar_dir,
    /// grouping, title, x_title, y_title, legend, style, hole_size and `series`,
    /// each with title, title_text, cat, val, x, size; the cell lists are dicts
    /// of f, numeric, cache, fmt). The first shape must be the frame.
    fn mark_chart(&self, first: usize, spec: &Bound<'_, PyDict>) -> PyResult<()> {
        let spec = chart_spec_from(spec)?;
        self.with(|s| {
            if first >= s.shapes_new.len() {
                return Err(PyIndexError::new_err("mark_chart: no shape at that index"));
            }
            let id = 1 + s.shapes_new.iter().map(|x| x.chart_part).max().unwrap_or(0);
            for sp in s.shapes_new[first..].iter_mut() {
                sp.chart_part = id;
            }
            s.shapes_new[first].chart = Some(Box::new(spec));
            Ok(())
        })
    }

    /// 置いた図形を全部取り除きます(図を描き直すとき)
    fn clear_shapes(&self) -> PyResult<()> {
        self.with(|s| {
            s.shapes_new.clear();
            Ok(())
        })
    }

    /// **条件付き書式 — 数の比較。** openpyxl の CellIsRule に当たります。
    ///
    /// `op` は greaterThan / lessThan / equal / greaterThanOrEqual /
    /// lessThanOrEqual / notEqual / between / notBetween。
    /// `between` のときだけ `value2` を使います。
    #[pyo3(signature = (range, op, value, value2=None, *, color=None, fill=None,
                        bold=None, italic=None, underline=None, strike=None))]
    #[allow(clippy::too_many_arguments)]
    fn conditional_formatting_cellis(
        &self,
        range: &str,
        op: &str,
        value: &str,
        value2: Option<&str>,
        color: Option<String>,
        fill: Option<String>,
        bold: Option<bool>,
        italic: Option<bool>,
        underline: Option<bool>,
        strike: Option<bool>,
    ) -> PyResult<()> {
        let n = |v: &str| -> PyResult<f64> {
            v.trim().parse::<f64>().map_err(|_| {
                PyValueError::new_err(format!("比べる相手は数です: {v:?}"))
            })
        };
        let kind = match op {
            "between" | "notBetween" => {
                let b = value2.ok_or_else(|| {
                    PyValueError::new_err("between には value2 も要ります")
                })?;
                book::CondKind::Between(n(value)?, n(b)?, op == "notBetween")
            }
            "greaterThan" => book::CondKind::Cmp(book::CondOp::Gt, n(value)?),
            "lessThan" => book::CondKind::Cmp(book::CondOp::Lt, n(value)?),
            "equal" => book::CondKind::Cmp(book::CondOp::Eq, n(value)?),
            "greaterThanOrEqual" => book::CondKind::Cmp(book::CondOp::Ge, n(value)?),
            "lessThanOrEqual" => book::CondKind::Cmp(book::CondOp::Le, n(value)?),
            "notEqual" => book::CondKind::Cmp(book::CondOp::Ne, n(value)?),
            _ => {
                return Err(PyValueError::new_err(format!(
                    "比べ方に「{op}」はありません。使えるのは greaterThan / \
                     lessThan / equal / greaterThanOrEqual / lessThanOrEqual / \
                     notEqual / between / notBetween"
                )))
            }
        };
        self.add_cond(range, kind, color, fill, bold, italic, underline, strike)
    }

    /// **条件付き書式 — 数式。** 真になったセルに書式が付きます。
    /// 式は範囲の左上を錨にした書き方(`WEEKDAY($A4,2)>=6`)で、`=` は付けません。
    #[pyo3(signature = (range, formula, *, color=None, fill=None,
                        bold=None, italic=None, underline=None, strike=None))]
    #[allow(clippy::too_many_arguments)]
    fn conditional_formatting_formula(
        &self,
        range: &str,
        formula: &str,
        color: Option<String>,
        fill: Option<String>,
        bold: Option<bool>,
        italic: Option<bool>,
        underline: Option<bool>,
        strike: Option<bool>,
    ) -> PyResult<()> {
        let f = formula.trim().trim_start_matches('=').to_string();
        self.add_cond(
            range,
            book::CondKind::Formula(f),
            color, fill, bold, italic, underline, strike,
        )
    }

    /// **条件付き書式 — 重複する値。** `unique=True` で「一意の値」に変わります
    #[pyo3(signature = (range, *, unique=false, color=None, fill=None,
                        bold=None, italic=None, underline=None, strike=None))]
    #[allow(clippy::too_many_arguments)]
    fn conditional_formatting_duplicates(
        &self,
        range: &str,
        unique: bool,
        color: Option<String>,
        fill: Option<String>,
        bold: Option<bool>,
        italic: Option<bool>,
        underline: Option<bool>,
        strike: Option<bool>,
    ) -> PyResult<()> {
        self.add_cond(
            range,
            book::CondKind::Dup(unique),
            color, fill, bold, italic, underline, strike,
        )
    }

    /// Conditional formatting: an icon set. `vos` are the (type, value) points of every icon,
    /// as `cfvo` gives them ("percent", "33"). None divides the range evenly.
    #[pyo3(signature = (range, name="3TrafficLights1", *, vos=None, show_value=true, reverse=false))]
    fn conditional_formatting_iconset(
        &self,
        range: &str,
        name: &str,
        vos: Option<Vec<(String, String)>>,
        show_value: bool,
        reverse: bool,
    ) -> PyResult<()> {
        let kind = book::CondKind::Icons(name.to_string());
        let kind = match vos {
            Some(v) => kind.with_vos(cond_vos(&v)?),
            None => kind,
        };
        let (a, b) = parse_range(range)?;
        let look = book::CondLook {
            opts: book::CondOpts { hide_value: !show_value, reverse, ..Default::default() },
            ..Default::default()
        };
        self.with(|s| {
            s.cond.push(book::CondRule { range: (a, b), kind, look });
            Ok(())
        })
    }

    /// Conditional formatting: the top (or bottom) `rank` values, or percent of them
    #[pyo3(signature = (range, rank=10, *, bottom=false, percent=false, color=None, fill=None,
                        bold=None, italic=None, underline=None, strike=None))]
    #[allow(clippy::too_many_arguments)]
    fn conditional_formatting_top(
        &self,
        range: &str,
        rank: u32,
        bottom: bool,
        percent: bool,
        color: Option<String>,
        fill: Option<String>,
        bold: Option<bool>,
        italic: Option<bool>,
        underline: Option<bool>,
        strike: Option<bool>,
    ) -> PyResult<()> {
        let kind = if percent {
            book::CondKind::More(book::CondMore::TopPercent(rank, bottom))
        } else {
            book::CondKind::Top(rank, bottom)
        };
        self.add_cond(range, kind, color, fill, bold, italic, underline, strike)
    }

    /// Conditional formatting: the values above (or `below`) the average
    #[pyo3(signature = (range, *, below=false, equal=false, std_dev=0, color=None, fill=None,
                        bold=None, italic=None, underline=None, strike=None))]
    #[allow(clippy::too_many_arguments)]
    fn conditional_formatting_average(
        &self,
        range: &str,
        below: bool,
        equal: bool,
        std_dev: u8,
        color: Option<String>,
        fill: Option<String>,
        bold: Option<bool>,
        italic: Option<bool>,
        underline: Option<bool>,
        strike: Option<bool>,
    ) -> PyResult<()> {
        let kind = if !equal && std_dev == 0 {
            book::CondKind::Avg(below)
        } else {
            book::CondKind::More(book::CondMore::AvgEx { below, equal, std: std_dev })
        };
        self.add_cond(range, kind, color, fill, bold, italic, underline, strike)
    }

    /// Conditional formatting: cells that contain `text`
    #[pyo3(signature = (range, text, *, color=None, fill=None,
                        bold=None, italic=None, underline=None, strike=None))]
    #[allow(clippy::too_many_arguments)]
    fn conditional_formatting_text(
        &self,
        range: &str,
        text: &str,
        color: Option<String>,
        fill: Option<String>,
        bold: Option<bool>,
        italic: Option<bool>,
        underline: Option<bool>,
        strike: Option<bool>,
    ) -> PyResult<()> {
        self.add_cond(
            range,
            book::CondKind::Text(text.to_string()),
            color, fill, bold, italic, underline, strike,
        )
    }

    /// **条件付き書式 — データバー。** 最小〜最大を棒の長さにします。
    /// 棒は書式ではなく塗りなので、色以外の指定は取りません。
    #[pyo3(signature = (range, *, color="638EC6", vos=None, show_value=true,
                        min_length=None, max_length=None))]
    fn conditional_formatting_databar(
        &self,
        range: &str,
        color: &str,
        vos: Option<Vec<(String, String)>>,
        show_value: bool,
        min_length: Option<u32>,
        max_length: Option<u32>,
    ) -> PyResult<()> {
        let kind = book::CondKind::Bar(rgb_of(Some(color.into()))?.unwrap_or_default());
        let kind = match vos {
            Some(v) => kind.with_vos(cond_vos(&v)?),
            None => kind,
        };
        let (a, b) = parse_range(range)?;
        let look = book::CondLook {
            opts: book::CondOpts {
                hide_value: !show_value,
                min_len: min_length,
                max_len: max_length,
                ..Default::default()
            },
            ..Default::default()
        };
        self.with(|s| {
            s.cond.push(book::CondRule { range: (a, b), kind, look });
            Ok(())
        })
    }

    /// **条件付き書式 — カラースケール。** 小さい値から大きい値へ色を渡します。
    /// `mid` を渡さなければ2色です(Excel の既定は3色)。
    #[pyo3(signature = (range, *, start="F8696B", mid=Some("FFEB84".to_string()), end="63BE7B", vos=None))]
    fn conditional_formatting_colorscale(
        &self,
        range: &str,
        start: &str,
        mid: Option<String>,
        end: &str,
        vos: Option<Vec<(String, String)>>,
    ) -> PyResult<()> {
        let end_color = |v: &str| Ok::<_, PyErr>(rgb_of(Some(v.into()))?.unwrap_or_default());
        let kind = book::CondKind::Scale(end_color(start)?, rgb_of(mid)?, end_color(end)?);
        let kind = match vos {
            Some(v) => kind.with_vos(cond_vos(&v)?),
            None => kind,
        };
        self.add_cond(range, kind, None, None, None, None, None, None)
    }

    /// 用紙の大きさ(Excel の番号。9 = A4、8 = A3、11 = A5)
    #[getter]
    fn paper_size(&self) -> PyResult<Option<u32>> {
        self.with(|s| Ok(s.paper_size))
    }

    #[setter]
    fn set_paper_size(&self, value: Option<u32>) -> PyResult<()> {
        self.with(|s| {
            s.paper_size = value;
            Ok(())
        })
    }

    /// 用紙の向き。`"portrait"`(縦)か `"landscape"`(横)
    #[getter]
    fn orientation(&self) -> PyResult<&'static str> {
        self.with(|s| Ok(if s.landscape { "landscape" } else { "portrait" }))
    }

    #[setter]
    fn set_orientation(&self, value: &str) -> PyResult<()> {
        let horizontal = match value {
            "landscape" => true,
            "portrait" => false,
            _ => {
                return Err(PyValueError::new_err(format!(
                    "向きは portrait か landscape です: {value:?}"
                )))
            }
        };
        self.with(|s| {
            s.landscape = horizontal;
            Ok(())
        })
    }

    /// **紙1枚に収める。** True で横1枚・縦は成り行き(Excel の既定と同じ)。
    /// 枚数を細かく決めたいときは (横, 縦) の組で渡します。0 は「成り行き」。
    #[getter]
    fn fit_to_page(&self) -> PyResult<bool> {
        self.with(|s| Ok(s.fit_to_w.is_some() || s.fit_to_h.is_some()))
    }

    #[setter]
    fn set_fit_to_page(&self, value: &Bound<'_, PyAny>) -> PyResult<()> {
        let (w, h) = if let Ok((w, h)) = value.extract::<(u32, u32)>() {
            (Some(w), Some(h))
        } else if value.extract::<bool>()? {
            (Some(1), Some(0))
        } else {
            (None, None)
        };
        self.with(|s| {
            s.fit_to_w = w;
            s.fit_to_h = h;
            Ok(())
        })
    }

    /// シート見出しの色(RRGGBB)。None で色なし
    #[getter]
    fn tab_color(&self) -> PyResult<Option<String>> {
        self.with(|s| Ok(s.tab_color.clone()))
    }

    #[setter]
    fn set_tab_color(&self, value: Option<String>) -> PyResult<()> {
        let c = rgb_of(value)?;
        self.with(|s| {
            s.tab_color = c;
            Ok(())
        })
    }

    /// **改ページを入れる。** `row` はその行の**上**で切ります(1 起点)。
    fn add_row_break(&self, row: u32) -> PyResult<()> {
        if row < 2 {
            return Err(PyValueError::new_err("1行目の上では切れません"));
        }
        self.with(|s| {
            let r = row - 1;
            if !s.row_breaks.contains(&r) {
                s.row_breaks.push(r);
                s.row_breaks.sort_unstable();
            }
            Ok(())
        })
    }

    /// 縦の改ページ。`col` は列の名前("D")で、その列の**左**で切ります
    fn add_col_break(&self, col: &str) -> PyResult<()> {
        let c = parse_ref(&format!("{col}1"))?.col;
        if c == 0 {
            return Err(PyValueError::new_err("A 列の左では切れません"));
        }
        self.with(|s| {
            if !s.col_breaks.contains(&c) {
                s.col_breaks.push(c);
                s.col_breaks.sort_unstable();
            }
            Ok(())
        })
    }

    /// **自動フィルター。** 範囲("A3:E7")を入れると見出しに ▼ が出ます。
    /// None で外します。中では見出し付きの表として持ちます(xlsx も同じ形)。
    #[getter]
    fn auto_filter(&self) -> PyResult<Option<String>> {
        self.with(|s| {
            Ok(s.tables
                .iter()
                .find(|t| t.filter)
                .map(|t| format!("{}:{}", t.a.a1(), t.b.a1())))
        })
    }

    #[setter]
    fn set_auto_filter(&self, value: Option<&str>) -> PyResult<()> {
        let range_of = value.map(parse_range).transpose()?;
        self.with(|s| {
            if range_of.is_some() {
                not_large_table(s)?;
            }
            s.tables.retain(|t| !t.filter);
            if let Some((a, b)) = range_of {
                // **見た目の付かない表**として持ちます。帯や色は付けません —
                // 頼まれたのは絞り込みのボタンだけです
                s.tables.push(book::TableDef {
                    name: format!("_filter{}", s.tables.len() + 1),
                    style: None,
                    a,
                    b,
                    header: true,
                    totals: false,
                    banded_rows: false,
                    banded_cols: false,
                    first_col: false,
                    last_col: false,
                    filter: true,
                    total_keep: Vec::new(),
                    own_style: None,
                    frame: None,
                    col_names: Vec::new(),
                });
            }
            Ok(())
        })
    }

    /// **ピボットテーブルを置く**(openpyxl の add_pivot の役)。
    ///
    /// 元の表(`src`。1行目が見出し)を、`rows` で行に、`cols` で列に
    /// 広げて `value` を集計し、`at` へ置きます。
    ///
    /// 集計の仕方は sum / count / mean / min / max / median。返りは
    /// 置いた広さ (行数, 列数) です。
    ///
    /// **アプリが動いていなくても回ります**(2026-08-29)。中では
    /// polars(Rust)が集計します。
    #[pyo3(signature = (src, at, rows, value, cols=None, agg="sum", totals=true,
                        subtotals=false, grand_label=None, subtotal_label=None))]
    #[allow(clippy::too_many_arguments)]
    fn add_pivot(
        &self,
        src: &str,
        at: &str,
        rows: Vec<String>,
        value: String,
        cols: Option<Vec<String>>,
        agg: &str,
        totals: bool,
        subtotals: bool,
        grand_label: Option<String>,
        subtotal_label: Option<String>,
    ) -> PyResult<(u32, u32)> {
        let (a, b) = parse_range(src)?;
        let dest = parse_ref(at)?;
        let name = self.with(|s| Ok(s.name.clone()))?;
        let mut def = book::PivotDef {
            sheet: name,
            src: (a, b),
            rows_sel: rows,
            cols_sel: cols.unwrap_or_default(),
            value,
            agg: agg.to_string(),
            totals,
            dest,
            // **指図は全部書きます。** `PivotDef` は既定を持ちません —
            // 持たせると「言い忘れ」と「そう決めた」が見分けられなくなります
            subtotals,
            blank_rows: false,
            compact: true,
            size: (0, 0),
            hide: Vec::new(),
            style: String::new(),
            chart_at: None,
            name: String::new(),
            vfilter: None,
            group_by: Vec::new(),
            show_as: String::new(),
            sort: String::new(),
            source: String::new(),
            source_name: String::new(),
            caption: String::new(),
            // Labels given by the caller are written to the file, so that a refresh keeps them
            grand_caption: grand_label.unwrap_or_default(),
            subtotal_caption: subtotal_label.unwrap_or_default(),
            snap: None,
            file: None,
        };
        self.with(|s| not_large_table(s))?;
        let mut g = lock(&self.inner)?;
        def.name = format!("ピボット{}", g.book.pivots.len() + 1);
        // **札は呼ぶ側が決めます。** 既定は英語で、日本語の帳票を作る人は
        // `grand_label="総計"` のように渡します
        let (h, w) = pivot::apply(&mut g.book, &mut def).map_err(PyValueError::new_err)?;
        g.book.pivots.push(def);
        Ok((h, w))
    }

    /// **シートを保護しているか。** xlsx の sheetProtection です。
    ///
    /// パスワードは掛けません(掛けた振りもしません)。効き目は
    /// 「ロックを外していないセルを編集させない」で、外し方は
    /// セルごとの `protection` です(openpyxl と同じ二段構え)。
    #[getter]
    fn protected(&self) -> PyResult<bool> {
        self.with(|s| Ok(s.protected))
    }

    #[setter]
    fn set_protected(&self, value: bool) -> PyResult<()> {
        self.with(|s| {
            s.protected = value;
            Ok(())
        })
    }

    /// **保護中でも許す操作。** 名前の並びで読み書きします。
    ///
    /// 使える名前: select_locked / select_unlocked / format_cells /
    /// format_cols / format_rows / insert_cols / insert_rows /
    /// insert_links / delete_cols / delete_rows / sort / autofilter /
    /// pivot / objects。
    ///
    /// xlsx は「禁じる」向きで書きますが、ここは画面のチェックボックスと
    /// 同じ**「許す」向き**です(模型の決め)。
    #[getter]
    fn protect_allow(&self) -> PyResult<Vec<String>> {
        self.with(|s| Ok(allow_names(&s.protect_allow)))
    }

    #[setter]
    fn set_protect_allow(&self, value: Vec<String>) -> PyResult<()> {
        let a = allow_from(&value)?;
        self.with(|s| {
            s.protect_allow = a;
            Ok(())
        })
    }

    /// セルの書式を dict で読む。**持っている項目だけ**が入る(素のセルは空の
    /// dict)。鍵: bold / italic / underline / strike / font / size(pt)/
    /// color / fill(RRGGBB)/ number_format / horizontal / vertical
    /// (xlsx の言葉)/ wrap / shrink / rotation / border_top・bottom・
    /// left・right((線種, 色) — 色 None は自動の黒)。
    fn fmt<'py>(&self, py: Python<'py>, key: &str) -> PyResult<Bound<'py, PyDict>> {
        let p = parse_ref(key)?;
        self.with_as_is(|s, _| match s.cell_view(p) {
            Some(c) => fmt_dict(py, &c.fmt),
            None => Ok(PyDict::new(py)),
        })
    }

    /// セルの書式を書く。**渡した項目だけ**が変わる(他は据え置き)。
    /// 消すには None を渡す(color=None で文字色が自動に戻る、等)。
    /// 鍵と値の形は `fmt` の返りと同じ。罫線は None(消す)/ 線種の文字 /
    /// (線種, 色) のどれでも。知らない鍵は黙って捨てず、エラーで言う。
    #[pyo3(signature = (key, **kw))]
    fn set_fmt(&self, key: &str, kw: Option<&Bound<'_, PyDict>>) -> PyResult<()> {
        let p = parse_ref(key)?;
        let Some(kw) = kw else { return Ok(()) };
        self.with_as_is(|s, _| {
            not_large_table(s)?;
            let mut cell = s.get(p).cloned().unwrap_or_else(|| Cell::input(""));
            apply_fmt(&mut cell.fmt, kw)?;
            s.set(p, cell);
            Ok(())
        })
    }

    /// 印刷範囲。openpyxl と同じ「'シート名'!$A$1:$C$10」の形
    /// (複数の域は , 区切り)。無ければ None。
    #[getter]
    fn print_area(&self) -> PyResult<Option<String>> {
        self.with(|s| {
            if s.print_areas.is_empty() {
                return Ok(None);
            }
            let name = s.name.clone();
            Ok(Some(
                s.print_areas
                    .iter()
                    .map(|(a, b)| format!("'{}'!{}:{}", name, abs_a1(*a), abs_a1(*b)))
                    .collect::<Vec<_>>()
                    .join(","),
            ))
        })
    }

    /// 印刷範囲を置く。"A1:C10"($ や シート名! 付きでも)を , 区切りで。
    /// None か空で消す。PDF と印刷がこれに従う。
    #[setter]
    fn set_print_area(&self, value: Option<&str>) -> PyResult<()> {
        let mut areas: Vec<(Pos, Pos)> = Vec::new();
        if let Some(v) = value.filter(|v| !v.trim().is_empty()) {
            for part in v.split(',') {
                let p = part.trim().replace('$', "");
                let p = p.rsplit('!').next().unwrap_or(&p);
                areas.push(parse_range(p)?);
            }
        }
        self.with(|s| {
            s.print_areas = areas;
            Ok(())
        })
    }

    /// 範囲を動かす(切り取って貼るのと同じ)。openpyxl と同じ呼び方:
    /// `move_range("B1:C3", rows=5, cols=0)` で下へ5行。
    ///
    /// **参照の作法は Excel の切り貼りに合わせる**(ここが openpyxl との違い):
    /// 外から動かした範囲を指していた式は**付いて動く**(`=B1+1` は `=B6+1`)。
    /// openpyxl はここを古びたままにする — 空になったセルを黙って指す方が
    /// 危ないので、こちらは追随させる。範囲の中の式はそのまま(指していた先を
    /// 指し続ける)で、`translate=True` なら中の相対参照も同じだけずらす
    /// (openpyxl の translate と同じ定義)。移った先の中身は上書きされる。
    #[pyo3(signature = (cell_range, rows=0, cols=0, translate=false))]
    fn move_range(
        &self,
        cell_range: &str,
        rows: i64,
        cols: i64,
        translate: bool,
    ) -> PyResult<usize> {
        let (a, b) = parse_range(cell_range)?;
        if a.row as i64 + rows < 0 || a.col as i64 + cols < 0 {
            return Err(PyValueError::new_err(
                "紙の外(0行・0列より上)へは動かせません",
            ));
        }
        self.with_calc(|s| {
            not_large_table(s)?;
            Ok(s.move_range(a, b, rows, cols, translate))
        })
    }

    /// 行のグループ化 [(行, 深さ, 畳んで隠れているか)](1起点)。
    #[getter]
    fn row_groups(&self) -> PyResult<Vec<(u32, u8, bool)>> {
        self.with(|s| {
            Ok(s.row_outline
                .iter()
                .map(|(r, lv)| (r + 1, *lv, s.row_hidden.contains(r)))
                .collect())
        })
    }

    /// 列のグループ化 [(列の字, 深さ, 畳んで隠れているか)]。
    #[getter]
    fn col_groups(&self) -> PyResult<Vec<(String, u8, bool)>> {
        self.with(|s| {
            Ok(s.col_outline
                .iter()
                .map(|(c, lv)| {
                    (Pos::new(0, *c).a1().trim_end_matches('1').to_string(), *lv,
                     s.col_hidden.contains(c))
                })
                .collect())
        })
    }

    /// 列の幅(xlsx の単位 = 標準の書体の「0」何個ぶん)。
    /// 指定の無い列は None = 既定幅(openpyxl の ColumnDimension.width と同じ)。
    /// **列の字("A")で引く** — 行と間違えないため
    fn col_width(&self, col: &str) -> PyResult<Option<f32>> {
        let c = col0(col)?;
        self.with_as_is(|s, basis| Ok(s.col_xlsx_to_write(c, basis)))
    }

    /// 列の幅を置く。None で「指定なし」に戻す(既定幅で描く)
    #[pyo3(signature = (col, width))]
    fn set_col_width(&self, col: &str, width: Option<f32>) -> PyResult<()> {
        let c = col0(col)?;
        match width {
            Some(w) if w < 0.0 => return Err(PyValueError::new_err("列幅に負の数は置けない")),
            _ => {}
        }
        self.with_as_is(|s, basis| {
            match width {
                Some(w) => s.set_col_xlsx(c, w, basis),
                None => {
                    s.col_xlsx.remove(&c);
                    s.col_mm.remove(&c);
                }
            }
            Ok(())
        })
    }

    /// 行の高さ(ポイント)。指定の無い行は None = 既定の高さ。行番号は1起点
    fn row_height(&self, row: u32) -> PyResult<Option<f32>> {
        let r = row0(row)?;
        self.with_as_is(|s, _| Ok(s.row_height.get(&r).copied()))
    }

    /// 行の高さを置く。None で「指定なし」に戻す
    #[pyo3(signature = (row, height))]
    fn set_row_height(&self, row: u32, height: Option<f32>) -> PyResult<()> {
        let r = row0(row)?;
        match height {
            Some(h) if h < 0.0 => return Err(PyValueError::new_err("行の高さに負の数は置けない")),
            _ => {}
        }
        self.with_as_is(|s, _| {
            match height {
                Some(h) => s.row_height.insert(r, h),
                None => s.row_height.remove(&r),
            };
            Ok(())
        })
    }

    /// **シートを隠してあるか**(xlsx の `state="hidden"`)。Python の
    /// `ws.sheet_state` はこれを "visible" / "hidden" の字で見せます
    #[getter]
    fn hidden(&self) -> PyResult<bool> {
        self.with(|s| Ok(s.hidden))
    }

    #[setter]
    fn set_hidden(&self, value: bool) -> PyResult<()> {
        self.with(|s| {
            s.hidden = value;
            Ok(())
        })
    }

    /// 列を隠す/出す(xlsx の hidden。**絞り込みと違って保存に残る**)
    fn col_hidden(&self, col: &str) -> PyResult<bool> {
        let c = col0(col)?;
        self.with(|s| Ok(s.col_hidden.contains(&c)))
    }

    fn set_col_hidden(&self, col: &str, hidden: bool) -> PyResult<()> {
        let c = col0(col)?;
        self.with(|s| {
            if hidden {
                s.col_hidden.insert(c);
            } else {
                s.col_hidden.remove(&c);
            }
            Ok(())
        })
    }

    /// 行を隠す/出す
    fn row_hidden(&self, row: u32) -> PyResult<bool> {
        let r = row0(row)?;
        self.with(|s| Ok(s.row_hidden.contains(&r)))
    }

    fn set_row_hidden(&self, row: u32, hidden: bool) -> PyResult<()> {
        let r = row0(row)?;
        self.with(|s| {
            if hidden {
                s.row_hidden.insert(r);
            } else {
                s.row_hidden.remove(&r);
            }
            Ok(())
        })
    }

    /// 行をグループにする(openpyxl の row_dimensions.group と同じ定義)。
    /// start / end は1起点、深さは 1〜7。hidden なら畳んだ状態で持つ
    /// (**畳んだ台帳は畳んだまま次の人に渡る** — 絞り込みと違い保存に残る)。
    #[pyo3(signature = (start, end=None, outline_level=1, hidden=false))]
    fn group_rows(
        &self,
        start: u32,
        end: Option<u32>,
        outline_level: u8,
        hidden: bool,
    ) -> PyResult<()> {
        let end = end.unwrap_or(start);
        if start == 0 || end == 0 {
            return Err(PyValueError::new_err("行番号は1から(0行は無い)"));
        }
        if !(1..=7).contains(&outline_level) {
            return Err(PyValueError::new_err("グループの深さは 1〜7"));
        }
        self.with(|s| {
            for r in start.min(end)..=start.max(end) {
                s.row_outline.insert(r - 1, outline_level);
                if hidden {
                    s.row_hidden.insert(r - 1);
                } else {
                    s.row_hidden.remove(&(r - 1));
                }
            }
            Ok(())
        })
    }

    /// 列をグループにする(start / end は "B" の形)。
    #[pyo3(signature = (start, end=None, outline_level=1, hidden=false))]
    fn group_cols(
        &self,
        start: &str,
        end: Option<&str>,
        outline_level: u8,
        hidden: bool,
    ) -> PyResult<()> {
        let a = col0(start)?;
        let b = match end {
            Some(e) => col0(e)?,
            None => a,
        };
        if !(1..=7).contains(&outline_level) {
            return Err(PyValueError::new_err("グループの深さは 1〜7"));
        }
        self.with(|s| {
            for c in a.min(b)..=a.max(b) {
                s.col_outline.insert(c, outline_level);
                if hidden {
                    s.col_hidden.insert(c);
                } else {
                    s.col_hidden.remove(&c);
                }
            }
            Ok(())
        })
    }

    /// **昔ながらの配列数式(CSE)を入れる。**
    ///
    /// Excel で範囲を選んで Ctrl+Shift+Enter を押したものです。
    /// `range` は覆う範囲("D9" や "D9:D12")で、1つのセルなら 1×1 です。
    ///
    /// 普通の式として入れると `=SUM(C4:C7*1)` が**黙って違う値になる**ので、
    /// 配列として入れたいときはこちらを使います。
    fn set_array_formula(&self, range: &str, formula: &str) -> PyResult<()> {
        let (a, b) = if range.contains(':') {
            parse_range(range)?
        } else {
            let p = parse_ref(range)?;
            (p, p)
        };
        let f = formula.trim().trim_start_matches('=').to_string();
        if f.is_empty() {
            return Err(PyValueError::new_err("配列数式が空です"));
        }
        let rows = b.row - a.row + 1;
        let cols = b.col - a.col + 1;
        self.with_calc(|s| {
            not_large_table(s)?;
            s.set(a, book::Cell { formula: Some(f.clone()), ..Default::default() });
            s.cse.insert(a, (rows, cols));
            Ok(())
        })
    }

    /// 配列式(スピル)の一覧 [(左上のセル, 式, 行数, 列数)]。
    /// openpyxl の array_formulae と同じ役。
    #[getter]
    fn array_formulae(&self) -> PyResult<Vec<(String, String, u32, u32)>> {
        self.with(|s| {
            Ok(s.cse
                .iter()
                .map(|(p, (rows, cols))| {
                    let f = s
                        .get(*p)
                        .and_then(|c| c.formula.clone())
                        .map(|f| format!("={f}"))
                        .unwrap_or_default();
                    (p.a1(), f, *rows, *cols)
                })
                .collect())
        })
    }

    /// 表(テーブル)の一覧 [(名前, 範囲, 様式の名前, 見出し行, 合計行)]。
    /// 名前は式から使える(構造化参照 `=SUM(明細[金額])`)。
    #[getter]
    fn tables(&self) -> PyResult<Vec<(String, String, Option<String>, bool, bool)>> {
        self.with(|s| {
            Ok(s.tables
                .iter()
                .map(|t| {
                    (
                        t.name.clone(),
                        format!("{}:{}", t.a.a1(), t.b.a1()),
                        t.style.clone(),
                        t.header,
                        t.totals,
                    )
                })
                .collect())
        })
    }

    /// 表を作る。範囲は見出し行を含む "A1:C10"。名前は式から使う識別子で、
    /// **空白は入れられない**(構造化参照が解けなくなる)。
    /// style は様式の名前(`TableStyleMedium2` 等。省略は Excel の既定)。
    #[pyo3(signature = (range, name, style=None, header=true, totals=false,
                        banded_rows=true, banded_cols=false, filter=true))]
    #[allow(clippy::too_many_arguments)]
    fn add_table(
        &self,
        range: &str,
        name: &str,
        style: Option<String>,
        header: bool,
        totals: bool,
        banded_rows: bool,
        banded_cols: bool,
        filter: bool,
    ) -> PyResult<()> {
        if name.is_empty() || name.contains(char::is_whitespace) {
            return Err(PyValueError::new_err(format!(
                "表の名前に空白は入れられない(式から引けなくなる): {name:?}"
            )));
        }
        let (a, b) = parse_range(range)?;
        self.with(|s| {
            not_large_table(s)?;
            if s.tables.iter().any(|t| t.name == name) {
                return Err(PyValueError::new_err(format!("表「{name}」は既にあります")));
            }
            s.tables.push(book::TableDef {
                name: name.to_string(),
                style,
                a,
                b,
                header,
                totals,
                banded_rows,
                banded_cols,
                first_col: false,
                last_col: false,
                filter,
                total_keep: Vec::new(),
                own_style: None,
                frame: None,
                col_names: Vec::new(),
            });
            Ok(())
        })
    }

    /// 表を外す(中身と書式は残る — Excel と同じ)。返りは外せたか。
    fn remove_table(&self, name: &str) -> PyResult<bool> {
        self.with(|s| {
            not_large_table(s)?;
            let before = s.tables.len();
            s.tables.retain(|t| t.name != name);
            Ok(s.tables.len() != before)
        })
    }

    /// 画面の枠線を出すか(xlsx の sheetView showGridLines)。
    /// 原本に指定が無ければ None(= 出す、が既定)。
    #[getter]
    fn show_gridlines(&self) -> PyResult<Option<bool>> {
        self.with(|s| Ok(s.show_gridlines))
    }

    #[setter]
    fn set_show_gridlines(&self, value: Option<bool>) -> PyResult<()> {
        self.with(|s| {
            s.show_gridlines = value;
            Ok(())
        })
    }

    /// The zoom of the sheet on the screen in percent (`zoomScale` of the sheetView).
    /// None when the file states none (100).
    #[getter]
    fn zoom_scale(&self) -> PyResult<Option<u32>> {
        self.with(|s| Ok(s.zoom_scale))
    }

    #[setter]
    fn set_zoom_scale(&self, value: Option<u32>) -> PyResult<()> {
        // ECMA-376 18.3.1.87: 10 to 400
        if let Some(v) = value.filter(|v| !(10..=400).contains(v)) {
            return Err(PyValueError::new_err(format!("拡大率は 10〜400 です: {v}")));
        }
        self.with(|s| {
            s.zoom_scale = value;
            Ok(())
        })
    }

    /// **印刷**の枠線を出すか(xlsx の printOptions gridLines)。
    /// 画面の枠線(show_gridlines)とは別の設定。
    #[getter]
    fn print_gridlines(&self) -> PyResult<bool> {
        self.with(|s| Ok(s.print_gridlines))
    }

    #[setter]
    fn set_print_gridlines(&self, value: bool) -> PyResult<()> {
        self.with(|s| {
            s.print_gridlines = value;
            Ok(())
        })
    }

    /// Print the row numbers and column letters (xlsx `printOptions@headings`)
    #[getter]
    fn print_headings(&self) -> PyResult<bool> {
        self.with(|s| Ok(s.print_headings))
    }

    #[setter]
    fn set_print_headings(&self, value: bool) -> PyResult<()> {
        self.with(|s| {
            s.print_headings = value;
            Ok(())
        })
    }

    /// Center the print on the paper, left to right (`printOptions@horizontalCentered`)
    #[getter]
    fn print_h_centered(&self) -> PyResult<bool> {
        self.with(|s| Ok(s.h_centered))
    }

    #[setter]
    fn set_print_h_centered(&self, value: bool) -> PyResult<()> {
        self.with(|s| {
            s.h_centered = value;
            Ok(())
        })
    }

    /// Center the print on the paper, top to bottom (`printOptions@verticalCentered`)
    #[getter]
    fn print_v_centered(&self) -> PyResult<bool> {
        self.with(|s| Ok(s.v_centered))
    }

    #[setter]
    fn set_print_v_centered(&self, value: bool) -> PyResult<()> {
        self.with(|s| {
            s.v_centered = value;
            Ok(())
        })
    }

    /// The distance of the header and the footer from the paper's edge in mm
    /// (`pageMargins@header` and `@footer`), or None when the sheet names none
    #[getter]
    fn hf_margins_mm(&self) -> PyResult<Option<(f32, f32)>> {
        self.with(|s| Ok(s.hf_margins_mm))
    }

    #[setter]
    fn set_hf_margins_mm(&self, v: Option<(f32, f32)>) -> PyResult<()> {
        self.with(|s| {
            s.hf_margins_mm = v;
            Ok(())
        })
    }

    /// `pageSetup@fitToWidth` and `@fitToHeight` as a pair; None for a side that is not set
    /// (0 means "as many as needed")
    #[getter]
    fn fit_to(&self) -> PyResult<(Option<u32>, Option<u32>)> {
        self.with(|s| Ok((s.fit_to_w, s.fit_to_h)))
    }

    #[setter]
    fn set_fit_to(&self, v: (Option<u32>, Option<u32>)) -> PyResult<()> {
        self.with(|s| {
            s.fit_to_w = v.0;
            s.fit_to_h = v.1;
            Ok(())
        })
    }


    /// 偶数頁・先頭頁だけのヘッダー/フッター(xlsx の evenHeader ほか)と、
    /// それを使うかの旗。**左右で綴じる帳票**は偶数頁を別に組む。
    #[getter]
    fn print_header_even(&self) -> PyResult<Option<String>> {
        self.with(|s| Ok(s.header_even.clone()))
    }

    #[setter]
    fn set_print_header_even(&self, value: Option<&str>) -> PyResult<()> {
        self.with(|s| {
            s.header_even = value.filter(|v| !v.is_empty()).map(str::to_string);
            if s.header_even.is_some() {
                s.hf_diff_odd_even = true; // 置いたなら使う(旗の付け忘れを防ぐ)
            }
            Ok(())
        })
    }

    #[getter]
    fn print_footer_even(&self) -> PyResult<Option<String>> {
        self.with(|s| Ok(s.footer_even.clone()))
    }

    #[setter]
    fn set_print_footer_even(&self, value: Option<&str>) -> PyResult<()> {
        self.with(|s| {
            s.footer_even = value.filter(|v| !v.is_empty()).map(str::to_string);
            if s.footer_even.is_some() {
                s.hf_diff_odd_even = true;
            }
            Ok(())
        })
    }

    #[getter]
    fn print_header_first(&self) -> PyResult<Option<String>> {
        self.with(|s| Ok(s.header_first.clone()))
    }

    #[setter]
    fn set_print_header_first(&self, value: Option<&str>) -> PyResult<()> {
        self.with(|s| {
            s.header_first = value.filter(|v| !v.is_empty()).map(str::to_string);
            if s.header_first.is_some() {
                s.hf_diff_first = true;
            }
            Ok(())
        })
    }

    #[getter]
    fn print_footer_first(&self) -> PyResult<Option<String>> {
        self.with(|s| Ok(s.footer_first.clone()))
    }

    #[setter]
    fn set_print_footer_first(&self, value: Option<&str>) -> PyResult<()> {
        self.with(|s| {
            s.footer_first = value.filter(|v| !v.is_empty()).map(str::to_string);
            if s.footer_first.is_some() {
                s.hf_diff_first = true;
            }
            Ok(())
        })
    }

    /// 印刷のタイトル列(頁ごとに左で繰り返す列。openpyxl と同じ "A:B" の形)。
    /// **横に長い台帳で品名の列を毎ページ出す**ための物。
    #[getter]
    fn print_title_cols(&self) -> PyResult<Option<String>> {
        self.with(|s| {
            Ok(s.print_title_cols.map(|(a, b)| {
                let letter = |c: u32| {
                    let a1 = Pos::new(0, c).a1();
                    a1.trim_end_matches(|ch: char| ch.is_ascii_digit()).to_string()
                };
                format!("{}:{}", letter(a), letter(b))
            }))
        })
    }

    /// タイトル列を置く。"A:B"($ 付きでも)。None か空で消す。
    #[setter]
    fn set_print_title_cols(&self, value: Option<&str>) -> PyResult<()> {
        let cols = match value.map(str::trim).filter(|v| !v.is_empty()) {
            None => None,
            Some(v) => {
                let v = v.replace('$', "");
                let (a, b) = v.split_once(':').unwrap_or((v.as_str(), v.as_str()));
                let (a, b) = (col0(a.trim())?, col0(b.trim())?);
                Some((a.min(b), a.max(b)))
            }
        };
        self.with(|s| {
            s.print_title_cols = cols;
            Ok(())
        })
    }

    /// 印刷のヘッダー(xlsx の oddHeader の原文。&L 左 &C 中 &R 右)。
    /// 無ければ None。三分割で扱うのは互換層の役。
    #[getter]
    fn print_header(&self) -> PyResult<Option<String>> {
        self.with(|s| Ok(s.header.clone()))
    }

    #[setter]
    fn set_print_header(&self, value: Option<&str>) -> PyResult<()> {
        self.with(|s| {
            s.header = value.filter(|v| !v.is_empty()).map(str::to_string);
            Ok(())
        })
    }

    /// 印刷のフッター(xlsx の oddFooter の原文)。
    #[getter]
    fn print_footer(&self) -> PyResult<Option<String>> {
        self.with(|s| Ok(s.footer.clone()))
    }

    #[setter]
    fn set_print_footer(&self, value: Option<&str>) -> PyResult<()> {
        self.with(|s| {
            s.footer = value.filter(|v| !v.is_empty()).map(str::to_string);
            Ok(())
        })
    }

    /// 印刷のタイトル行(頁ごとに繰り返す見出し)。openpyxl と同じ "1:2" の形。
    /// 無ければ None。**PDF と印刷が実際に繰り返す**(paper::grid)。
    #[getter]
    fn print_title_rows(&self) -> PyResult<Option<String>> {
        self.with(|s| Ok(s.print_title_rows.map(|(a, b)| format!("{}:{}", a + 1, b + 1))))
    }

    /// タイトル行を置く。"1:2"($ 付きでも)。None か空で消す。
    #[setter]
    fn set_print_title_rows(&self, value: Option<&str>) -> PyResult<()> {
        let rows = match value.map(str::trim).filter(|v| !v.is_empty()) {
            None => None,
            Some(v) => {
                let v = v.replace('$', "");
                let (a, b) = v.split_once(':').unwrap_or((v.as_str(), v.as_str()));
                let (a, b) = (
                    a.trim().parse::<u32>().map_err(|_| {
                        PyValueError::new_err(format!("タイトル行は \"1:2\" の形で: {v:?}"))
                    })?,
                    b.trim().parse::<u32>().map_err(|_| {
                        PyValueError::new_err(format!("タイトル行は \"1:2\" の形で: {v:?}"))
                    })?,
                );
                if a == 0 || b == 0 {
                    return Err(PyValueError::new_err("行番号は1から(0行は無い)"));
                }
                Some((a.min(b) - 1, a.max(b) - 1))
            }
        };
        self.with(|s| {
            s.print_title_rows = rows;
            Ok(())
        })
    }

    /// 入力規則の一覧 [(範囲, type, formula1, formula2, operator)]。
    #[getter]
    fn validations(&self) -> PyResult<Vec<(String, String, String, String, String)>> {
        self.with(|s| {
            Ok(s.validations
                .iter()
                .map(|v| {
                    let r = if v.range.0 == v.range.1 {
                        v.range.0.a1()
                    } else {
                        format!("{}:{}", v.range.0.a1(), v.range.1.a1())
                    };
                    (r, v.kind.clone(), v.formula.clone(), v.formula2.clone(), v.op.clone())
                })
                .collect())
        })
    }

    /// 入力規則を足す。list なら formula1 は `"甲,乙"`(直書き)か範囲参照。
    /// エンジンは list を効かせ(規則に合わない入力を堰き止め)、他の種類も
    /// **落とさず持ち越す**(判定は分かる物だけ — 模型の注のとおり)。
    ///
    /// `prompt_title` / `prompt` はセルを選んだときに出る入力メッセージ、
    /// `error_title` / `error` は規則に合わない入力を断るときの文言です
    /// (xlsx の promptTitle / prompt / errorTitle / error)。`error_style` は
    /// "stop"(既定)/ "warning" / "information" です。
    #[pyo3(signature = (range, formula1, kind="list", operator="", formula2="", allow_blank=true,
                        prompt_title="", prompt="", error_title="", error="", error_style="stop"))]
    #[allow(clippy::too_many_arguments)]
    fn add_validation(
        &self,
        range: &str,
        formula1: &str,
        kind: &str,
        operator: &str,
        formula2: &str,
        allow_blank: bool,
        prompt_title: &str,
        prompt: &str,
        error_title: &str,
        error: &str,
        error_style: &str,
    ) -> PyResult<()> {
        let (a, b) = parse_range(range)?;
        let input_msg = (!prompt_title.is_empty() || !prompt.is_empty())
            .then(|| (prompt_title.to_string(), prompt.to_string()));
        let error_msg = (!error_title.is_empty() || !error.is_empty()).then(|| {
            let style = if error_style.is_empty() { "stop" } else { error_style };
            (style.to_string(), error_title.to_string(), error.to_string())
        });
        self.with(|s| {
            s.validations.push(book::Validation {
                range: (a, b),
                formula: formula1.to_string(),
                kind: kind.to_string(),
                op: operator.to_string(),
                formula2: formula2.to_string(),
                input_msg,
                error_msg,
                allow_blank,
                hide_arrow: false,
            });
            Ok(())
        })
    }

    /// 入力規則の文言の一覧 [(範囲, 入力メッセージの題, 入力メッセージ,
    /// エラーの様式, エラーの題, エラーの文言)]。無い所は空文字です。
    /// `validations` と同じ順に並びます。
    #[getter]
    fn validation_messages(
        &self,
    ) -> PyResult<Vec<(String, String, String, String, String, String)>> {
        self.with(|s| {
            Ok(s.validations
                .iter()
                .map(|v| {
                    let r = if v.range.0 == v.range.1 {
                        v.range.0.a1()
                    } else {
                        format!("{}:{}", v.range.0.a1(), v.range.1.a1())
                    };
                    let (pt, pm) = v.input_msg.clone().unwrap_or_default();
                    let (es, et, em) = v.error_msg.clone().unwrap_or_default();
                    (r, pt, pm, es, et, em)
                })
                .collect())
        })
    }

    /// 名前の定義 [(名前, 参照 "A1" か "A1:B2")]。式の中で名前が使える。
    ///
    /// **組のままにしてある** — 適用範囲は `names_scoped` で別に引く。
    /// 既に使っている台本の `for name, ref in sheet.names` を壊さない
    #[getter]
    fn names(&self) -> PyResult<Vec<(String, String)>> {
        self.with(|s| Ok(s.names.iter().map(|d| (d.name.clone(), d.range.clone())).collect()))
    }

    /// 名前の定義(適用範囲つき) [(名前, 参照, このシートだけか)]。
    #[getter]
    fn names_scoped(&self) -> PyResult<Vec<(String, String, bool)>> {
        self.with(|s| {
            Ok(s.names
                .iter()
                .map(|d| (d.name.clone(), d.range.clone(), d.scoped))
                .collect())
        })
    }

    /// 名前を定義する(同じ名前は置き換え)。参照はこのシートの "A1" か "A1:B2"。
    /// 定義した名前は式(=名前*2)で使え、再計算が追随する。
    ///
    /// `scoped=True` で**このシートだけの名前**(xlsx の localSheetId)。
    /// 既定はブック全体 — 他のシートの式からも引ける
    #[pyo3(signature = (name, reference, scoped=false))]
    fn define_name(&self, name: &str, reference: &str, scoped: bool) -> PyResult<()> {
        if name.is_empty() || name.contains([' ', '!', ':']) {
            return Err(PyValueError::new_err(format!(
                "名前に空白・! ・: は使えない: {name:?}"
            )));
        }
        parse_range(reference)?; // 形の検査だけ(向きの正規化はしない — 原文を保つ)
        self.with_calc(|s| {
            s.names.retain(|d| d.name != name);
            s.names.push(book::DefinedName {
                name: name.to_string(),
                range: reference.to_string(),
                scoped,
            });
            Ok(())
        })
    }

    /// 名前を消す。返りは消せたか。
    fn delete_name(&self, name: &str) -> PyResult<bool> {
        self.with_calc(|s| {
            let before = s.names.len();
            s.names.retain(|d| d.name != name);
            Ok(s.names.len() != before)
        })
    }

    /// セルのコメント(無ければ None)。
    fn comment(&self, key: &str) -> PyResult<Option<String>> {
        let p = parse_ref(key)?;
        // 返信も見えるように一続きの文で返す(Python は文字1本で扱う)
        self.with_as_is(|s, _| Ok(s.comments.get(&p).map(|t| t.flatten())))
    }

    /// セルのコメントを置く(None で消す)。保存で commentsN.xml に入る。
    fn set_comment(&self, key: &str, value: Option<&str>) -> PyResult<()> {
        let p = parse_ref(key)?;
        self.with_as_is(|s, _| {
            if value.is_some_and(|v| !v.is_empty()) {
                not_large_table(s)?;
            }
            match value.filter(|v| !v.is_empty()) {
                Some(v) => {
                    s.comments.insert(p, v.into());
                }
                None => {
                    s.comments.remove(&p);
                }
            }
            Ok(())
        })
    }

    /// The phonetic guide (furigana) of a cell with text, as a dict: `reading`, `visible`,
    /// `kind`, `align`, `font_name`, `font_size`, `font_bold`, `font_italic`, `font_color`.
    /// None for a cell without text.
    fn phonetic_state<'py>(&self, py: Python<'py>, key: &str) -> PyResult<Option<Bound<'py, PyDict>>> {
        let p = parse_ref(key)?;
        let st = self.with(|s| Ok(s.phonetic_state(p)))?;
        let Some(st) = st else { return Ok(None) };
        let d = PyDict::new(py);
        let f = st.look.font.as_ref();
        d.set_item("reading", st.reading)?;
        d.set_item("visible", st.visible)?;
        d.set_item("kind", st.look.kind.name())?;
        d.set_item("align", st.look.align.name())?;
        d.set_item("font_name", f.and_then(|f| f.name.clone()))?;
        d.set_item("font_size", f.and_then(|f| f.size_pt))?;
        d.set_item("font_bold", f.is_some_and(|f| f.bold))?;
        d.set_item("font_italic", f.is_some_and(|f| f.italic))?;
        d.set_item("font_color", f.and_then(|f| f.color.clone()))?;
        Ok(Some(d))
    }

    /// Changes the phonetic guide of a cell with text. `changes` holds only the parts to change
    /// (the names of [`Self::phonetic_state`]; `font_default` makes the font follow the text).
    /// Returns False when the cell holds no text, or when the guide was asked to show but the
    /// cell has no reading.
    fn change_phonetic(&self, key: &str, changes: &Bound<'_, PyDict>) -> PyResult<bool> {
        let p = parse_ref(key)?;
        let mut ch = book::PhoneticChange::default();
        if let Some(v) = changes.get_item("reading")? {
            ch.reading = Some(if v.is_none() { None } else { Some(v.extract::<String>()?) });
        }
        if let Some(v) = changes.get_item("visible")? {
            ch.visible = Some(v.extract::<bool>()?);
        }
        if let Some(v) = changes.get_item("kind")? {
            let k: String = v.extract()?;
            ch.kind = Some(book::PhoneticType::from_name(&k).ok_or_else(|| {
                PyValueError::new_err(format!(
                    "unknown character type {k:?} (hiragana, katakana, katakana_half, no_conversion)"
                ))
            })?);
        }
        if let Some(v) = changes.get_item("align")? {
            let k: String = v.extract()?;
            ch.align = Some(book::GuideAlign::from_name(&k).ok_or_else(|| {
                PyValueError::new_err(format!("unknown alignment {k:?} (no_control, left, center, distributed)"))
            })?);
        }
        let font_keys = ["font_name", "font_size", "font_bold", "font_italic", "font_color"];
        if changes.get_item("font_default")?.is_some_and(|v| v.is_truthy().unwrap_or(false)) {
            ch.font = Some(None);
        } else if font_keys.iter().any(|k| changes.contains(*k).unwrap_or(false)) {
            let mut f = self.with(|s| Ok(book::phonetic_look_of(s, p).font.unwrap_or_default()))?;
            if let Some(v) = changes.get_item("font_name")? {
                f.name = if v.is_none() { None } else { Some(v.extract()?) };
            }
            if let Some(v) = changes.get_item("font_size")? {
                f.size_pt = if v.is_none() { None } else { Some(v.extract::<f32>()?) };
            }
            if let Some(v) = changes.get_item("font_bold")? {
                f.bold = v.extract()?;
            }
            if let Some(v) = changes.get_item("font_italic")? {
                f.italic = v.extract()?;
            }
            if let Some(v) = changes.get_item("font_color")? {
                f.color = rgb_of(v.extract()?)?;
            }
            ch.font = Some(Some(f));
        }
        self.with(|s| {
            not_large_table(s)?;
            Ok(s.change_phonetic(p, &ch).is_ok())
        })
    }

    /// Gives a cell with text the reading of the dictionary (the same as the "Furigana" button of
    /// the app). Returns True when the reading was set; False when the cell is not text, the text
    /// has no kanji to read, a kanji has no reading, or `overwrite` is False and the cell has one.
    /// Raises RuntimeError when the dictionary is not installed.
    #[pyo3(signature = (key, show=false, overwrite=true))]
    fn set_phonetic(&self, key: &str, show: bool, overwrite: bool) -> PyResult<bool> {
        let p = parse_ref(key)?;
        self.with(|s| {
            not_large_table(s)?;
            let Some(st) = s.phonetic_state(p) else { return Ok(false) };
            if st.reading.is_some() && !overwrite {
                return Ok(false);
            }
            let text = match s.get(p).map(|c| &c.value) {
                Some(Value::Text(t)) => t.clone(),
                _ => return Ok(false),
            };
            let (reading, complete) = lang::ja::yomi::katakana_reading(&text).ok_or_else(|| {
                PyRuntimeError::new_err(
                    "the reading dictionary is not installed: install the package officework-yomi, \
                     or put officework-yomi.bin in ~/.local/share/officework/yomi/ (or name it in OFFICEWORK_YOMI)",
                )
            })?;
            if !complete || lang::ja::yomi::kata_to_hira(&reading) == lang::ja::yomi::kata_to_hira(&text) {
                return Ok(false);
            }
            let ch = book::PhoneticChange {
                reading: Some(Some(reading)),
                visible: show.then_some(true),
                ..Default::default()
            };
            Ok(s.change_phonetic(p, &ch).is_ok())
        })
    }

    /// セルのハイパーリンク(外部URL。無ければ None)。
    fn hyperlink(&self, key: &str) -> PyResult<Option<String>> {
        let p = parse_ref(key)?;
        self.with_as_is(|s, _| Ok(s.links.get(&p).cloned()))
    }

    /// セルのハイパーリンクを置く(None で消す)。
    fn set_hyperlink(&self, key: &str, value: Option<&str>) -> PyResult<()> {
        let p = parse_ref(key)?;
        self.with_as_is(|s, _| {
            if value.is_some_and(|v| !v.is_empty()) {
                not_large_table(s)?;
            }
            match value.filter(|v| !v.is_empty()) {
                Some(v) => {
                    s.links.insert(p, v.to_string());
                }
                None => {
                    s.links.remove(&p);
                }
            }
            Ok(())
        })
    }

    /// 行を挿す。`at` は画面で見える行番号(1起点)。その行の位置に空行が入り、
    /// 下の行と**残った式の参照**が下がる(明細の行を増やす操作)。
    fn insert_row(&self, at: u32) -> PyResult<()> {
        let at = row0(at)?;
        self.with_lines(|b, i| {
            b.insert_row_at(i, at);
            Ok(())
        })
    }

    /// 行を抜く(1起点)。抜いた行を指していた式は #REF! になる — 黙って
    /// 別のセルを指すより良い。
    /// `count` rows from `at` go together, so a table can go as a whole.
    #[pyo3(signature = (at, count=1))]
    fn remove_row(&self, at: u32, count: u32) -> PyResult<()> {
        let at = row0(at)?;
        self.remove_lines(at, count, true)
    }

    /// 列を挿す。`at` は列の文字("C" なら C 列の位置に空列が入る)。
    fn insert_col(&self, at: &str) -> PyResult<()> {
        let c = col0(at)?;
        self.with_lines(|b, i| {
            b.insert_col_at(i, c);
            Ok(())
        })
    }

    /// 列を抜く(列の文字で指す)。
    #[pyo3(signature = (at, count=1))]
    fn remove_col(&self, at: &str, count: u32) -> PyResult<()> {
        let c = col0(at)?;
        self.remove_lines(c, count, false)
    }
}

/// CellFormat を Python の dict に写す(Sheet.fmt と Book.named_style_fmt の
/// **一本道** — 別々に書くと鍵が食い違う)。持っている項目だけを入れる。
fn fmt_dict<'py>(
    py: Python<'py>,
    f: &book::CellFormat,
) -> PyResult<Bound<'py, PyDict>> {
    {
        {
            let d = PyDict::new(py);
            for (k, on) in [
                ("bold", f.bold),
                ("italic", f.italic),
                ("underline", f.underline),
                ("strike", f.strike),
                ("wrap", f.wrap),
                ("shrink", f.shrink),
            ] {
                if on {
                    d.set_item(k, true)?;
                }
            }
            if let Some(v) = &f.font {
                d.set_item("font", v)?;
            }
            if let Some(sc) = f.size_c {
                d.set_item("size", sc as f64 / 100.0)?;
            }
            if let Some(v) = &f.color {
                d.set_item("color", v)?;
            }
            if let Some(v) = &f.fill {
                d.set_item("fill", v)?;
            }
            if let Some(v) = &f.number_format {
                d.set_item("number_format", v)?;
            }
            if let Some(v) = f.align.as_xlsx() {
                d.set_item("horizontal", v)?;
            }
            if let Some(v) = f.valign.as_xlsx() {
                d.set_item("vertical", v)?;
            }
            if let Some(v) = f.rotation {
                d.set_item("rotation", v)?;
            }
            for (k, e) in [
                ("border_top", f.borders.top),
                ("border_bottom", f.borders.bottom),
                ("border_left", f.borders.left),
                ("border_right", f.borders.right),
            ] {
                if e.on {
                    d.set_item(k, (e.style.xlsx(), e.color.map(|c| format!("{c:06X}"))))?;
                }
            }
            if f.indent > 0 {
                d.set_item("indent", f.indent)?;
            }
            if f.unlocked {
                // 保護中でも書けるセル(xlsx の locked="0")。既定(ロック)は出さない
                d.set_item("locked", false)?;
            }
            Ok(d)
        }
    }
}


/// dict の鍵を CellFormat に写す(Sheet.set_fmt と Book.add_named_style の
/// **一本道** — 別々に書くと受ける鍵がずれる)。渡した項目だけ変える。
fn apply_fmt(f: &mut book::CellFormat, kw: &Bound<'_, PyDict>) -> PyResult<()> {
        for (k, v) in kw.iter() {
            let k: String = k.extract()?;
            match k.as_str() {
                "bold" => f.bold = v.extract::<Option<bool>>()?.unwrap_or(false),
                "italic" => f.italic = v.extract::<Option<bool>>()?.unwrap_or(false),
                "underline" => f.underline = v.extract::<Option<bool>>()?.unwrap_or(false),
                "strike" => f.strike = v.extract::<Option<bool>>()?.unwrap_or(false),
                "wrap" => f.wrap = v.extract::<Option<bool>>()?.unwrap_or(false),
                "shrink" => f.shrink = v.extract::<Option<bool>>()?.unwrap_or(false),
                "font" => f.font = v.extract()?,
                "size" => {
                    f.size_c = v.extract::<Option<f64>>()?.map(|x| (x * 100.0).round() as u32)
                }
                "color" => {
                    f.color = rgb_of(v.extract::<Option<String>>()?)?;
                    f.color_theme = None; // 直に塗った — テーマ由来ではなくなる
                }
                "fill" => {
                    f.fill = rgb_of(v.extract::<Option<String>>()?)?;
                    f.fill_theme = None;
                }
                // **階調の塗り**(openpyxl の GradientFill)。
                // (角度, [(位置 0〜1, 色), …]) の組で渡します
                "gradient" => {
                    f.fill_grad = match v.extract::<Option<(f64, Vec<(f64, String)>)>>()? {
                        None => None,
                        Some((deg, stops)) => {
                            if stops.len() < 2 {
                                return Err(PyValueError::new_err(
                                    "階調には色が2つ以上要ります",
                                ));
                            }
                            Some(book::Gradient { center: None, alphas: Vec::new(),
                                degree_c: (deg * 100.0).round() as i32,
                                stops: stops
                                    .into_iter()
                                    .map(|(at, c)| Ok(((at.clamp(0.0, 1.0) * 1000.0).round() as u32, rgb_of(Some(c))?.unwrap_or_default())))
                                    .collect::<PyResult<_>>()?,
                                path: None,
                            })
                        }
                    }
                }
                "number_format" => f.number_format = v.extract()?,
                "horizontal" => {
                    f.align = v
                        .extract::<Option<String>>()?
                        .map(|x| HAlign::from_xlsx(&x))
                        .unwrap_or(HAlign::General)
                }
                "vertical" => {
                    f.valign = v
                        .extract::<Option<String>>()?
                        .map(|x| VAlign::from_xlsx(&x))
                        .unwrap_or(VAlign::Bottom)
                }
                "rotation" => f.rotation = v.extract()?,
                "indent" => {
                    f.indent = v.extract::<Option<u8>>()?.unwrap_or(0).min(250)
                }
                "locked" => {
                    f.unlocked = !v.extract::<Option<bool>>()?.unwrap_or(true)
                }
                "border_top" | "border_bottom" | "border_left" | "border_right" => {
                    let e = if v.is_none() {
                        Edge::OFF
                    } else if let Ok(style) = v.extract::<String>() {
                        Edge::line(BStyle::from_xlsx(&style), None)
                    } else if let Ok((style, color)) =
                        v.extract::<(String, Option<String>)>()
                    {
                        let c = rgb_of(color)?.and_then(|x| u32::from_str_radix(&x, 16).ok());
                        Edge::line(BStyle::from_xlsx(&style), c)
                    } else {
                        return Err(PyTypeError::new_err(
                            "罫線は None / 線種の文字 / (線種, 色) で渡してください",
                        ));
                    };
                    match k.as_str() {
                        "border_top" => f.borders.top = e,
                        "border_bottom" => f.borders.bottom = e,
                        "border_left" => f.borders.left = e,
                        _ => f.borders.right = e,
                    }
                }
                other => {
                    return Err(PyValueError::new_err(format!(
                        "知らない書式の鍵: {other:?}(fmt() の返りと同じ鍵で)"
                    )))
                }
            }
        }    Ok(())
}

/// 画面の行番号(1起点)→ 内部の行(0起点)。0行目は無い。
fn row0(at: u32) -> PyResult<u32> {
    at.checked_sub(1).ok_or_else(|| PyValueError::new_err("行番号は1から(0行は無い)"))
}

/// "C10" → "$C$10"(openpyxl の印刷範囲の形)。
fn abs_a1(p: Pos) -> String {
    let a1 = p.a1();
    let i = a1.chars().take_while(|c| c.is_ascii_alphabetic()).count();
    format!("${}${}", &a1[..i], &a1[i..])
}

/// 列の文字("A"〜)→ 内部の列(0起点)。
fn col0(s: &str) -> PyResult<u32> {
    let p = Pos::parse(&format!("{}1", s.trim()))
        .ok_or_else(|| PyValueError::new_err(format!("列の文字として読めない: {s:?}")))?;
    Ok(p.col)
}

/// Prints on a printer of the operating system (`print_out`). `make(path)` writes the PDF the way
/// `to_pdf` does. On Windows the pages it writes are drawn on the printer (`paper::spool`),
/// `copies` times; elsewhere the PDF is sent with `lp`. It returns what the spooler answers and
/// raises RuntimeError with its message when the job is refused.
#[pyfunction]
#[pyo3(signature = (make, printer = None, copies = 1))]
fn print_pages(make: Bound<'_, PyAny>, printer: Option<String>, copies: u32) -> PyResult<String> {
    let dir = std::env::temp_dir().join("officework-print");
    let printer = printer.filter(|p| !p.is_empty());
    paper::spool::print_with(
        &dir,
        |p| make.call1((p.display().to_string(),)).map(|_| ()).map_err(|e| e.to_string()),
        printer.as_deref(),
        copies.max(1),
        Some("officework"),
    )
    .map_err(pyo3::exceptions::PyRuntimeError::new_err)
}

/// **数式を組む(PNG)。** `officework.tex.to_png` の中身。返りは
/// (PNG, 幅 mm, 高さ mm)。組めなければ ValueError(理由つき)。
/// `font` は日本語の字に使う書体の名前(None なら機械の既定)
#[pyfunction]
#[pyo3(signature = (tex, size_pt = 11.0, color = None, font = None))]
fn formula_png<'py>(
    py: Python<'py>,
    tex: &str,
    size_pt: f32,
    color: Option<&str>,
    font: Option<&str>,
) -> PyResult<(Bound<'py, pyo3::types::PyBytes>, f32, f32)> {
    let bytes = typeset::font::for_document(font)
        .ok()
        .and_then(|(f, _)| typeset::font::load(f).ok());
    let k = typeset::math::set_coloured(tex, size_pt, bytes.as_deref(), color)
        .map_err(PyValueError::new_err)?;
    Ok((pyo3::types::PyBytes::new(py, &k.png), k.w_mm, k.h_mm))
}

/// **数式を組む(SVG)。** `officework.tex.to_svg` の中身。字は輪郭になる
#[pyfunction]
#[pyo3(signature = (tex, size_pt = 11.0, color = None, font = None))]
fn formula_svg(tex: &str, size_pt: f32, color: Option<&str>, font: Option<&str>) -> PyResult<String> {
    let bytes = typeset::font::for_document(font)
        .ok()
        .and_then(|(f, _)| typeset::font::load(f).ok());
    typeset::math::set_svg(tex, size_pt, bytes.as_deref(), color).map_err(PyValueError::new_err)
}


thread_local! {
    // Set while a Python cell function runs. The book is locked for the
    // recalculation then, so a call back into it would wait forever; `lock`
    // refuses instead
    static IN_CELL_FUNCTION: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Registers a Python function as a cell function: `sheet.register(倍)`
/// makes `=倍(A1)` call `def 倍(x)` whenever the sheet is recalculated.
/// The name defaults to the function's `__name__`; it is matched the way
/// formulas are read (ASCII without regard to case). Arguments come as
/// calculated values, ranges flattened left to right and top to bottom;
/// the function returns one value (number, text, bool, date, None). An
/// exception shows in the cell as `#PY!` with the message. The
/// registration lasts for this Python process. Returns the name.
#[pyfunction]
#[pyo3(signature = (f, name=None))]
fn register(py: Python<'_>, f: Py<PyAny>, name: Option<String>) -> PyResult<String> {
    let name = match name {
        Some(n) => n,
        None => f.bind(py).getattr("__name__")?.extract::<String>()?,
    };
    let f = std::sync::Arc::new(f);
    book::calc::custom::register_dyn(
        &name,
        Box::new(move |args: &[Value], ctx: &book::calc::custom::Ctx| {
            Python::attach(|py| {
                let f = f.bind(py);
                let pyargs: Vec<Option<Out>> = args.iter().map(to_out).collect();
                let Ok(tuple) = PyTuple::new(py, pyargs) else { return Value::Error("#PY!".into()) };
                IN_CELL_FUNCTION.with(|c| c.set(true));
                let r = f.call1(tuple);
                IN_CELL_FUNCTION.with(|c| c.set(false));
                match r {
                    Ok(r) => {
                        let v = if r.is_none() { None } else { Some(&r) };
                        match cell_of(v, ctx.date1904) {
                            Ok((cell, _)) => cell.value,
                            Err(_) => Value::Error("#VALUE!".into()),
                        }
                    }
                    Err(e) => Value::Error(format!("#PY! {e}")),
                }
            })
        }),
    );
    Ok(name)
}

/// Removes a cell function registered with `register`. Returns whether
/// there was one.
#[pyfunction]
fn unregister(name: &str) -> bool {
    book::calc::custom::unregister(name)
}

/// The names of the custom cell functions (Rust and Python)
#[pyfunction]
fn functions() -> Vec<String> {
    book::calc::custom::names()
}

#[pymodule]
fn _sheet(m: &Bound<'_, PyModule>) -> PyResult<()> {
    // Rows fitted to wrapped text count lines with the widths the page is drawn with
    paper::grid::install_cell_measure();
    m.add_class::<PyBook>()?;
    m.add_class::<PySheet>()?;
    // A table read from a sheet; polars and pyarrow take it through
    // `__arrow_c_stream__`
    m.add_class::<arrow::PyFrame>()?;
    // The same table as the bytes of an Arrow IPC stream (the Flet window's data channel)
    m.add_function(wrap_pyfunction!(arrow::frame_to_ipc, m)?)?;
    m.add_function(wrap_pyfunction!(arrow::frame_from_ipc, m)?)?;
    // Cell functions written in Python
    m.add_function(wrap_pyfunction!(register, m)?)?;
    m.add_function(wrap_pyfunction!(unregister, m)?)?;
    m.add_function(wrap_pyfunction!(functions, m)?)?;
    // 数式(typst + mitex)。tex.py が呼ぶ
    // print_out on Windows (officework/_spool.py)
    m.add_function(wrap_pyfunction!(print_pages, m)?)?;
    m.add_function(wrap_pyfunction!(formula_png, m)?)?;
    m.add_function(wrap_pyfunction!(formula_svg, m)?)?;
    // docx の束縛。**同じ .so に同居させる** — maturin が組む拡張は1つなので、
    // 副モジュールとして建て、officework/_doc.py が `officework.doc` の名前で受ける
    doc::register(m)?;
    folder::register(m)?;
    yomi::register(m)?;
    Ok(())
}

/// 許す操作の名前と旗の行き来。**名前は1箇所で決める** — 読みと書きで
/// 綴りがずれると、保存して開き直したときだけ設定が消えます。
fn allow_pairs(a: &mut book::ProtectAllow) -> Vec<(&'static str, &mut bool)> {
    vec![
        ("select_locked", &mut a.select_locked),
        ("select_unlocked", &mut a.select_unlocked),
        ("format_cells", &mut a.format_cells),
        ("format_cols", &mut a.format_cols),
        ("format_rows", &mut a.format_rows),
        ("insert_cols", &mut a.insert_cols),
        ("insert_rows", &mut a.insert_rows),
        ("insert_links", &mut a.insert_links),
        ("delete_cols", &mut a.delete_cols),
        ("delete_rows", &mut a.delete_rows),
        ("sort", &mut a.sort),
        ("autofilter", &mut a.autofilter),
        ("pivot", &mut a.pivot),
        ("objects", &mut a.objects),
    ]
}

fn allow_names(a: &book::ProtectAllow) -> Vec<String> {
    let mut c = a.clone();
    allow_pairs(&mut c)
        .into_iter()
        .filter(|(_, on)| **on)
        .map(|(k, _)| k.to_string())
        .collect()
}

fn allow_from(names: &[String]) -> PyResult<book::ProtectAllow> {
    let mut a = book::ProtectAllow::default();
    {
        let mut pairs = allow_pairs(&mut a);
        for (_, on) in pairs.iter_mut() {
            **on = false;
        }
        for n in names {
            match pairs.iter_mut().find(|(k, _)| *k == n.as_str()) {
                Some((_, on)) => **on = true,
                None => {
                    let all: Vec<&str> = allow_pairs(&mut book::ProtectAllow::default())
                        .into_iter()
                        .map(|(k, _)| k)
                        .collect();
                    return Err(pyo3::exceptions::PyValueError::new_err(format!(
                        "許す操作に「{n}」はありません。使えるのは {}",
                        all.join(" / ")
                    )));
                }
            }
        }
    }
    Ok(a)
}

impl PySheet {
    /// 条件付き書式を1つ足す。**見た目の受け取りは1箇所**にまとめます —
    /// 種類ごとに書くと、鍵の綴りが少しずつずれます
    #[allow(clippy::too_many_arguments)]
    fn add_cond(
        &self,
        range: &str,
        kind: book::CondKind,
        color: Option<String>,
        fill: Option<String>,
        bold: Option<bool>,
        italic: Option<bool>,
        underline: Option<bool>,
        strike: Option<bool>,
    ) -> PyResult<()> {
        let (a, b) = parse_range(range)?;
        let look = book::CondLook {
            color: rgb_of(color)?,
            fill: rgb_of(fill)?,
            bold,
            italic,
            underline,
            strike,
            ..Default::default()
        };
        self.with(|s| {
            s.cond.push(book::CondRule { range: (a, b), kind, look });
            Ok(())
        })
    }
}

/// The (type, value) pairs of `cfvo` points as the engine's `CondVo`s
fn cond_vos(v: &[(String, String)]) -> PyResult<Vec<book::CondVo>> {
    v.iter()
        .map(|(k, val)| {
            let kind = book::CondVoKind::from_xlsx(k).ok_or_else(|| {
                PyValueError::new_err(format!(
                    "the type {k:?} is not one of min, max, num, percent, formula, percentile"
                ))
            })?;
            Ok(book::CondVo::new(kind, val))
        })
        .collect()
}


fn opt_str(d: &Bound<'_, PyDict>, key: &str) -> PyResult<Option<String>> {
    match d.get_item(key)? {
        Some(v) if !v.is_none() => Ok(Some(v.extract()?)),
        _ => Ok(None),
    }
}

fn chart_data_from(d: &Bound<'_, PyDict>, key: &str) -> PyResult<Option<book::ChartData>> {
    let Some(v) = d.get_item(key)? else { return Ok(None) };
    if v.is_none() {
        return Ok(None);
    }
    let v = v.cast::<PyDict>()?;
    Ok(Some(book::ChartData {
        f: opt_str(v, "f")?.unwrap_or_default(),
        numeric: v.get_item("numeric")?.map(|x| x.extract()).transpose()?.unwrap_or(false),
        cache: v
            .get_item("cache")?
            .map(|x| x.extract::<Vec<Option<String>>>())
            .transpose()?
            .unwrap_or_default(),
        fmt: opt_str(v, "fmt")?,
    }))
}

/// The dict `Sheet.mark_chart` takes, as the model's chart
fn chart_spec_from(d: &Bound<'_, PyDict>) -> PyResult<book::ChartSpec> {
    let mut spec = book::ChartSpec {
        kind: opt_str(d, "kind")?.unwrap_or_default(),
        bar_dir: opt_str(d, "bar_dir")?.unwrap_or_default(),
        grouping: opt_str(d, "grouping")?.unwrap_or_default(),
        title: opt_str(d, "title")?,
        x_title: opt_str(d, "x_title")?,
        y_title: opt_str(d, "y_title")?,
        legend: opt_str(d, "legend")?,
        style: d.get_item("style")?.filter(|v| !v.is_none()).map(|v| v.extract()).transpose()?,
        hole_size: d.get_item("hole_size")?.filter(|v| !v.is_none()).map(|v| v.extract()).transpose()?.unwrap_or(0),
        series: Vec::new(),
    };
    const KINDS: &[&str] = &[
        "bar", "line", "area", "pie", "doughnut", "scatter", "bubble", "radar", "stock", "surface",
    ];
    if !KINDS.contains(&spec.kind.as_str()) {
        return Err(PyValueError::new_err(format!("chart kind {:?} is not one of {}", spec.kind, KINDS.join(", "))));
    }
    if let Some(list) = d.get_item("series")? {
        for item in list.try_iter()? {
            let item = item?;
            let sd = item.cast::<PyDict>()?;
            spec.series.push(book::ChartSeries {
                title: chart_data_from(sd, "title")?,
                title_text: opt_str(sd, "title_text")?,
                cat: chart_data_from(sd, "cat")?,
                val: chart_data_from(sd, "val")?,
                x: chart_data_from(sd, "x")?,
                size: chart_data_from(sd, "size")?,
            });
        }
    }
    Ok(spec)
}

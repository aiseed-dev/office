//! Reading old Excel workbooks (.xls, BIFF8, Excel 97 to 2003).
//!
//! The file is a compound file (MS-CFB) with a `Workbook` stream of records
//! ([MS-XLS] 2.1.4). The reader fills the same `book::Book` as the xlsx reader,
//! so that display, printing, formulas and Python work as they do for an xlsx.
//! Only reading is done here: saving goes to xlsx or ods.
//!
//! What is read (see the report for what was left out):
//!
//! - the workbook globals: sheets, code page, date system, shared strings
//!   (with formatting runs and furigana), fonts, number formats, cell formats,
//!   the palette, defined names, external references
//! - cells: numbers, text, booleans, errors, blanks, formulas with their cached
//!   results, shared formulas and array formulas
//! - rows, columns, merged cells, window settings, hyperlinks, comments, data
//!   validation, conditional formatting, the AutoFilter range, the page setup
//!
//! Left out and reported: charts, pictures and other drawing objects, VBA,
//! pivot tables, data tables, encrypted files (refused), Excel 5.0/95 files.

mod ftab;
mod ptg;
#[allow(dead_code)]
mod rec;
mod sheet;
pub(crate) mod style;

use crate::xlsx::Report;
use book::{Book, DefinedName, Pos};
use ptg::SupBook;
use rec::{id, records, Rec, R};
use std::io::{Read, Seek};

/// The notes of the report that count how often something happened
pub(crate) fn note(rep: &mut Report, n: &str) {
    match rep.unsupported.iter_mut().find(|(x, _)| x == n) {
        Some(e) => e.1 += 1,
        None => rep.unsupported.push((n.to_string(), 1)),
    }
}

/// A shared string (SST, 2.4.265) with its formatting runs and furigana
#[derive(Debug, Clone, Default)]
pub(crate) struct SstItem {
    pub text: String,
    pub runs: Vec<(u16, u16)>,
    pub phonetic: Option<String>,
}

/// A Lbl record (2.4.150)
#[derive(Debug, Clone, Default)]
struct Lbl {
    name: String,
    builtin: Option<u8>,
    hidden: bool,
    /// The sheet the name belongs to (counted from 0), None for the whole workbook
    sheet: Option<usize>,
    rgce: Vec<u8>,
    extra: Vec<u8>,
}

#[derive(Debug, Clone)]
struct Bound {
    name: String,
    off: usize,
    state: u8,
    kind: u8,
}

/// What the globals hold; the sheets are read with it
#[derive(Default)]
pub(crate) struct Glob {
    pub styles: style::Styles,
    pub sst: Vec<SstItem>,
    bounds: Vec<Bound>,
    pub sheet_names: Vec<String>,
    pub supbooks: Vec<SupBook>,
    pub xti: Vec<(u16, u16, u16)>,
    /// Names for PtgName (1-based in a token)
    pub name_text: Vec<String>,
    lbls: Vec<Lbl>,
    date1904: bool,
    calc_manual: bool,
    calc_iter: Option<(u32, f64)>,
}

impl Glob {
    /// The runs of a shared string as the model's rich text. Plain text has none.
    pub fn rich_runs(&self, item: &SstItem) -> Vec<book::RichRun> {
        if item.runs.is_empty() {
            return vec![];
        }
        let chars: Vec<char> = item.text.chars().collect();
        let mut out = Vec::new();
        let mut marks: Vec<(usize, u16)> = item.runs.iter().map(|(i, f)| (*i as usize, *f)).collect();
        marks.sort_by_key(|m| m.0);
        if marks[0].0 > 0 {
            let end = marks[0].0.min(chars.len());
            out.push(book::RichRun { text: chars[..end].iter().collect(), ..Default::default() });
        }
        for (k, (start, ifnt)) in marks.iter().enumerate() {
            let end = marks.get(k + 1).map(|m| m.0).unwrap_or(chars.len()).min(chars.len());
            if *start >= end {
                continue;
            }
            let f = self.styles.font_at(*ifnt);
            out.push(book::RichRun {
                text: chars[*start..end].iter().collect(),
                font: f.map(|f| f.name.clone()).filter(|n| !n.is_empty()),
                size_pt: f.map(|f| f.size_c as f32 / 100.0).filter(|s| *s > 0.0),
                bold: f.map(|f| f.bold),
                italic: f.map(|f| f.italic),
                color: f.and_then(|f| self.styles.color(f.icv)),
                vert: f.filter(|f| f.subscript).map(|_| book::RunPosition::Subscript),
                underline: f.map(|f| f.underline),
                strike: f.map(|f| f.strike),
            });
        }
        out
    }
}

/// Reads a .xls workbook of Excel 97 to 2003 (BIFF8).
///
/// The report lists what was not read. An encrypted file or a file of
/// Excel 5.0/95 is refused with a message.
pub fn read<S: Read + Seek>(mut src: S) -> Result<(Book, Report), String> {
    let mut bytes = Vec::new();
    src.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    read_bytes(&bytes)
}

const CFB_MAGIC: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];

/// True when the bytes start like a compound file, the container of a .xls
pub fn looks_like_xls(bytes: &[u8]) -> bool {
    bytes.starts_with(&CFB_MAGIC)
}

fn read_bytes(bytes: &[u8]) -> Result<(Book, Report), String> {
    if !looks_like_xls(bytes) {
        if bytes.starts_with(b"PK") {
            return Err("xls ではありません(xlsx など zip 形式のファイルです)".into());
        }
        return Err("Excel 97-2003 のブック(xls)ではありません".into());
    }
    let mut cf = cfb::CompoundFile::open(std::io::Cursor::new(bytes))
        .map_err(|e| format!("複合ファイルを開けません: {e}"))?;
    let (stream_name, biff5) = if cf.is_stream("/Workbook") {
        ("/Workbook", false)
    } else if cf.is_stream("/Book") {
        ("/Book", true)
    } else {
        return Err("ブックのストリーム(Workbook)がありません".into());
    };
    let mut data = Vec::new();
    cf.open_stream(stream_name)
        .and_then(|mut s| s.read_to_end(&mut data))
        .map_err(|e| format!("Workbook を読めません: {e}"))?;
    let recs = records(&data);
    let Some(first) = recs.first() else { return Err("Workbook が空です".into()) };
    if first.id != id::BOF {
        return Err("Workbook が BOF で始まっていません".into());
    }
    let version = u16::from_le_bytes([first.data.first().copied().unwrap_or(0), first.data.get(1).copied().unwrap_or(0)]);
    if biff5 || version != 0x0600 {
        return Err("Excel 5.0/95 形式の xls はまだ読めません(Excel 97-2003 形式のみ)".into());
    }
    if recs.iter().take(64).any(|r| r.id == id::FILEPASS) {
        return Err("パスワードで保護された xls は読めません(暗号化されています)".into());
    }
    let mut rep = Report::default();
    let g = read_globals(&recs, &mut rep);
    let mut book = Book { date1904: g.date1904, calc_manual: g.calc_manual, calc_iter: g.calc_iter, ..Default::default() };
    book.default_font = g.styles.fonts.first().map(|f| (f.name.clone(), f.size_c as f32 / 100.0));
    let mut autofilters: Vec<Vec<sheet::AutoFilterRec>> = Vec::new();
    // sheet index in the workbook order -> index in book.sheets
    let mut book_index: Vec<Option<usize>> = Vec::new();
    for b in &g.bounds {
        match b.kind {
            0 => {}
            2 => {
                note(&mut rep, "グラフシート(読みません)");
                book_index.push(None);
                continue;
            }
            1 => {
                note(&mut rep, "マクロシート(読みません)");
                book_index.push(None);
                continue;
            }
            _ => {
                note(&mut rep, "VBA のモジュールのシート(読みません)");
                book_index.push(None);
                continue;
            }
        }
        // The substream starts at the BOF record at this offset and ends at its EOF
        let Ok(start) = recs.binary_search_by_key(&b.off, |r| r.off) else {
            note(&mut rep, "シート(場所が見つからない)");
            book_index.push(None);
            continue;
        };
        let mut depth = 0usize;
        let mut end = recs.len();
        for (k, r) in recs.iter().enumerate().skip(start + 1) {
            match r.id {
                id::BOF => depth += 1,
                id::EOF => {
                    if depth == 0 {
                        end = k;
                        break;
                    }
                    depth -= 1;
                }
                _ => {}
            }
        }
        let out = sheet::read_sheet(&g, &b.name, &recs[start + 1..end], &mut rep);
        let mut sh = out.sheet;
        sh.hidden = b.state != 0;
        book_index.push(Some(book.sheets.len()));
        book.sheets.push(sh);
        autofilters.push(out.autofilter_cols);
        rep.sheets += 1;
    }
    if book.sheets.is_empty() {
        return Err("ワークシートがありません".into());
    }
    apply_names(&g, &mut book, &book_index, &autofilters, &mut rep);
    if recs.iter().any(|r| matches!(r.id, 0x00EB | 0x00EC)) {
        // Drawing records exist in the file; what they hold was noted per object
    }
    finish(&mut book);
    Ok((book, rep))
}

/// The same finishing steps as the xlsx reader: column widths become
/// millimetres, rows without a height are fitted.
fn finish(book: &mut Book) {
    let digit_pt = book
        .default_font
        .as_ref()
        .and_then(|(name, pt)| {
            let pt = if *pt > 0.0 { *pt } else { book::DEFAULT_CELL_PT };
            if name.is_empty() {
                return Some(pt * book::unnamed_digit_em());
            }
            typeset::font::digit_em_named(name).map(|em| em * pt)
        })
        .unwrap_or(book::DEFAULT_CELL_PT * book::unnamed_digit_em());
    book.set_col_basis(book::Platform::Windows, digit_pt);
    let std = book.default_font.as_ref().filter(|(n, _)| !n.is_empty());
    let mdw = std.and_then(|(n, pt)| book::mdw_of(n, if *pt > 0.0 { *pt } else { book::DEFAULT_CELL_PT }));
    if let Some(m) = mdw.filter(|m| *m != book.col_basis.mdw) {
        book.col_basis.mdw = m;
        let b = book.col_basis;
        for s in &mut book.sheets {
            s.col_mm_from_xlsx(&b);
        }
    }
    let font = book.default_font.as_ref().map(|(n, _)| n.clone()).unwrap_or_default();
    book.col_basis = book.col_basis.excel_print(&font, digit_pt);
    let std_pt = book.default_font.as_ref().map(|(_, pt)| *pt).filter(|pt| *pt > 0.0).unwrap_or(book::DEFAULT_CELL_PT);
    book.col_basis = book.col_basis.with_font_pt(std_pt);
    let standard = book.default_font.clone();
    let basis = book.col_basis;
    for sh in &mut book.sheets {
        book::row_fit::fit_rows(sh, standard.as_ref(), &basis);
    }
}

/// The globals substream: up to the first EOF
fn read_globals(recs: &[Rec], rep: &mut Report) -> Glob {
    let mut g = Glob { styles: style::Styles::new(), ..Default::default() };
    let mut sst_done = false;
    for rec in recs.iter().skip(1) {
        let mut r = R::of(rec);
        match rec.id {
            id::EOF => break,
            id::CODEPAGE => g.styles.codepage = r.u16(),
            id::DATE1904 => g.date1904 = r.u16() != 0,
            id::CALCMODE => g.calc_manual = r.i16() == 0,
            id::ITERATION => {
                if r.u16() != 0 {
                    g.calc_iter = Some((g.calc_iter.map(|c| c.0).unwrap_or(100), g.calc_iter.map(|c| c.1).unwrap_or(0.001)));
                }
            }
            id::CALCCOUNT => {
                let n = r.u16() as u32;
                let d = g.calc_iter.map(|c| c.1).unwrap_or(0.001);
                g.calc_iter = Some((n, d));
            }
            id::FONT => g.styles.font(rec),
            id::FORMAT => g.styles.format(rec),
            id::XF => g.styles.xf(rec),
            id::PALETTE => g.styles.palette(rec),
            id::SST if !sst_done => {
                sst_done = true;
                r.skip(8);
                while !r.eof() {
                    let (text, runs, phonetic) = r.xl_rich();
                    g.sst.push(SstItem { text, runs, phonetic });
                }
            }
            id::BOUNDSHEET => {
                let off = r.u32() as usize;
                let state = (r.u8()) & 3;
                let kind = r.u8();
                let name = r.short_str();
                g.bounds.push(Bound { name: name.clone(), off, state, kind });
                g.sheet_names.push(name);
            }
            id::SUPBOOK => {
                let ctab = r.u16() as usize;
                let cch = r.u16();
                let mut sb = SupBook::default();
                match cch {
                    0x0401 => sb.internal = true,
                    0x3A01 => sb.addin = true,
                    n => {
                        let flag = r.u8();
                        sb.path = r.chars(n as usize, flag & 1 != 0);
                        for _ in 0..ctab {
                            if r.eof() {
                                break;
                            }
                            sb.sheets.push(r.xl_str());
                        }
                    }
                }
                g.supbooks.push(sb);
            }
            id::EXTERNNAME => {
                // 2.4.105: flags (2), reserved (4), the name
                r.skip(6);
                let n = r.short_str();
                if let Some(sb) = g.supbooks.last_mut() {
                    sb.names.push(n);
                }
            }
            id::EXTERNSHEET => {
                let n = r.u16();
                for _ in 0..n {
                    if r.rem() < 6 {
                        break;
                    }
                    g.xti.push((r.u16(), r.u16(), r.u16()));
                }
            }
            id::NAME => g.lbls.push(read_lbl(&mut r)),
            id::MSODRAWINGGROUP => {}
            _ => {}
        }
    }
    // Names that formulas refer to
    g.name_text = g
        .lbls
        .iter()
        .map(|l| match l.builtin {
            Some(b) => builtin_name(b).to_string(),
            None => l.name.clone(),
        })
        .collect();
    let _ = rep;
    g
}

fn read_lbl(r: &mut R) -> Lbl {
    let f = r.u16();
    let _ch_key = r.u8();
    let cch = r.u8() as usize;
    let cce = r.u16() as usize;
    r.skip(2);
    let itab = r.u16() as usize;
    r.skip(4);
    let flag = r.u8();
    let name = r.chars(cch, flag & 1 != 0);
    let builtin = (f & 0x20 != 0).then(|| name.chars().next().map(|c| c as u32 as u8).unwrap_or(0));
    let rgce = r.bytes(cce).to_vec();
    let extra = r.bytes(r.rem()).to_vec();
    Lbl { name, builtin, hidden: f & 1 != 0, sheet: itab.checked_sub(1), rgce, extra }
}

fn builtin_name(b: u8) -> &'static str {
    match b {
        0 => "Consolidate_Area",
        1 => "Auto_Open",
        2 => "Auto_Close",
        3 => "Extract",
        4 => "Database",
        5 => "Criteria",
        6 => "Print_Area",
        7 => "Print_Titles",
        8 => "Recorder",
        9 => "Data_Form",
        10 => "Auto_Activate",
        11 => "Auto_Deactivate",
        12 => "Sheet_Title",
        13 => "_FilterDatabase",
        _ => "",
    }
}

/// Splits `Sheet1!$A$1:$B$2` into the sheet name and the cells without `$`
fn split_ref(t: &str) -> Option<(String, String)> {
    let (sheet, r) = t.rsplit_once('!')?;
    let sheet = sheet.trim();
    let sheet = match sheet.strip_prefix('\'') {
        Some(q) => q.strip_suffix('\'')?.replace("''", "'"),
        None => sheet.to_string(),
    };
    Some((sheet, r.replace('$', "")))
}

fn parse_range(r: &str) -> Option<(Pos, Pos)> {
    match r.split_once(':') {
        Some((a, b)) => Pos::parse(a).zip(Pos::parse(b)),
        None => Pos::parse(r).map(|p| (p, p)),
    }
}

/// Defined names: the print area, the print titles and the AutoFilter range go
/// to the sheet; names of one range go to the sheet they point at (as the xlsx
/// reader does); the others are kept as text.
fn apply_names(
    g: &Glob,
    book: &mut Book,
    book_index: &[Option<usize>],
    autofilters: &[Vec<sheet::AutoFilterRec>],
    rep: &mut Report,
) {
    let ctx = ptg::Ctx { sheets: &g.sheet_names, xti: &g.xti, supbooks: &g.supbooks, names: &g.name_text, base: (0, 0) };
    for l in &g.lbls {
        if l.rgce.is_empty() {
            continue;
        }
        let text = match ptg::decompile(&ctx, &l.rgce, &l.extra) {
            Ok((t, _)) => book::xlfn::strip(&t),
            Err(e) => {
                note(rep, &format!("名前の定義(読めない式。{e})"));
                continue;
            }
        };
        let text = text.trim_start_matches('(').trim_end_matches(')').to_string();
        let local = l.sheet.and_then(|s| book_index.get(s).copied().flatten());
        match l.builtin {
            Some(6) => {
                // Print_Area: one or more ranges
                let mut any = false;
                for part in text.split(',') {
                    if let Some((sn, r)) = split_ref(part) {
                        let idx = local.or_else(|| book.sheets.iter().position(|s| s.name == sn));
                        if let (Some(i), Some(rg)) = (idx, parse_range(&r)) {
                            book.sheets[i].print_areas.push(rg);
                            any = true;
                        }
                    }
                }
                if !any {
                    note(rep, "印刷範囲(読めない形)");
                }
            }
            Some(7) => {
                for part in text.split(',') {
                    let Some((sn, r)) = split_ref(part) else { continue };
                    let idx = local.or_else(|| book.sheets.iter().position(|s| s.name == sn));
                    let (Some(i), Some((a, b))) = (idx, r.split_once(':')) else { continue };
                    if let (Ok(x), Ok(y)) = (a.parse::<u32>(), b.parse::<u32>()) {
                        if x > 0 && y > 0 {
                            book.sheets[i].print_title_rows = Some((x.min(y) - 1, x.max(y) - 1));
                        }
                    } else if let (Some(x), Some(y)) = (Pos::parse(&format!("{a}1")), Pos::parse(&format!("{b}1"))) {
                        book.sheets[i].print_title_cols = Some((x.col.min(y.col), x.col.max(y.col)));
                    }
                }
            }
            Some(13) => {
                // _FilterDatabase: the range of the AutoFilter
                if let (Some((sn, r)), Some(i0)) = (split_ref(&text), local) {
                    let _ = sn;
                    if let Some((a, b)) = parse_range(&r) {
                        let cols = autofilters
                            .get(i0)
                            .map(|v| {
                                v.iter()
                                    .map(|f| book::FilterCol { col: a.col + f.col, crit: f.crit.clone() })
                                    .collect()
                            })
                            .unwrap_or_default();
                        book.sheets[i0].filter = Some(book::SheetFilter { a, b, cols, sort: None });
                    }
                }
            }
            Some(_) => {
                note(rep, "組み込みの名前(印刷範囲・印刷タイトル・フィルター以外は読みません)");
            }
            None => {
                if l.hidden && l.name.starts_with('_') {
                    continue;
                }
                match split_ref(&text) {
                    Some((sn, r)) if parse_range(&r).is_some() && !text.contains(',') => {
                        let idx = local.or_else(|| book.sheets.iter().position(|s| s.name == sn));
                        match idx {
                            Some(i) => book.sheets[i].names.push(DefinedName {
                                name: l.name.clone(),
                                range: r,
                                scoped: l.sheet.is_some(),
                            }),
                            None => book.names_raw.push(raw_name(&l.name, &text)),
                        }
                    }
                    _ => book.names_raw.push(raw_name(&l.name, &text)),
                }
            }
        }
    }
}

fn raw_name(name: &str, target: &str) -> String {
    let esc = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;");
    format!("<definedName name=\"{}\">{}</definedName>", esc(name), esc(target))
}

#[cfg(test)]
mod tests;

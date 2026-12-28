//! One worksheet substream: cells, rows and columns, merged cells, window
//! settings, hyperlinks, comments, data validation, conditional formatting,
//! the page setup. [MS-XLS] 2.1.7.20.5 (Worksheet Substream) lists the records.

use super::ptg::{self, Ctx};
use super::rec::{id, Rec, R};
use super::{note, Glob};
use book::{
    Cell, CellFormat, CommentThread, CondKind, CondLook, CondOp, CondRule, Pos, Sheet, Validation, Value,
};
use std::collections::HashMap;

type Ref4 = (u32, u32, u32, u32); // row first, row last, column first, column last

/// A shared formula (ShrFmla, 2.4.260) or an array formula (Array, 2.4.4)
struct Stored {
    area: Ref4,
    rgce: Vec<u8>,
    extra: Vec<u8>,
}

/// Ref8U (2.5.209): row first, row last, column first, column last
fn ref8(r: &mut R) -> Ref4 {
    let (a, b, c, d) = (r.u16() as u32, r.u16() as u32, r.u16() as u32, r.u16() as u32);
    (a, b, c, d)
}

/// RefU (2.5.211): the columns are one byte
fn ref_u(r: &mut R) -> Ref4 {
    let (a, b) = (r.u16() as u32, r.u16() as u32);
    let (c, d) = (r.u8() as u32, r.u8() as u32);
    (a, b, c, d)
}

fn pos(row: u32, col: u32) -> Pos {
    Pos::new(row, col)
}

/// RkNumber (2.5.217)
pub fn rk(v: u32) -> f64 {
    let x100 = v & 1 != 0;
    let int = v & 2 != 0;
    let n = if int {
        ((v as i32) >> 2) as f64
    } else {
        f64::from_bits(((v & 0xFFFF_FFFC) as u64) << 32)
    };
    if x100 {
        n / 100.0
    } else {
        n
    }
}

struct Pending {
    pos: Pos,
}

/// State of the reading of one sheet
struct Sr<'a> {
    g: &'a Glob,
    sh: Sheet,
    rep: &'a mut book_report::Rep,
    shared: HashMap<(u32, u32), Stored>,
    arrays: HashMap<(u32, u32), Stored>,
    /// The cell whose string result comes in the String record after it
    pending: Option<Pending>,
    default_fmt: CellFormat,
    frozen: bool,
    pane: Option<(u16, u16)>,
    zoom: Option<u32>,
    margins: [Option<f64>; 4],
    header_margin: Option<f64>,
    footer_margin: Option<f64>,
    /// id of a note object -> its text (Obj 2.4.181 + TxO 2.4.329)
    note_texts: HashMap<u16, String>,
    last_obj: Option<(u16, u16)>,
    /// the conditional format being read: its ranges and the rules still to come
    cf: Option<(Vec<Ref4>, u16)>,
    fit: bool,
    scale: Option<u32>,
    fit_wh: (u32, u32),
    obj_count: usize,
}

mod book_report {
    pub type Rep = crate::xlsx::Report;
}

pub struct SheetOut {
    pub sheet: Sheet,
    /// The range of the AutoFilter (from the name _FilterDatabase) is set later
    pub autofilter_cols: Vec<AutoFilterRec>,
}

/// An AutoFilter record (2.4.6) kept until the range is known
#[derive(Debug, Clone)]
pub struct AutoFilterRec {
    pub col: u32,
    pub crit: book::FilterCrit,
}

pub fn read_sheet(g: &Glob, name: &str, recs: &[Rec], rep: &mut book_report::Rep) -> SheetOut {
    let mut s = Sr {
        g,
        sh: Sheet::new(name),
        rep,
        shared: HashMap::new(),
        arrays: HashMap::new(),
        pending: None,
        default_fmt: CellFormat::default(),
        frozen: false,
        pane: None,
        zoom: None,
        margins: [None; 4],
        header_margin: None,
        footer_margin: None,
        note_texts: HashMap::new(),
        last_obj: None,
        cf: None,
        fit: false,
        scale: None,
        fit_wh: (0, 0),
        obj_count: 0,
    };
    // The format of a cell with nothing in it: XF 15 is the first cell XF
    // (0 to 14 are style XFs, [MS-XLS] 2.4.353), the one of the Normal style
    let dxf = if g.styles.xfs.len() > 15 { 15 } else { 0 };
    s.default_fmt = g.styles.cell_format(dxf);
    // The sheet named by the xlsx reader has these unless the file says otherwise
    s.sh.margins_mm = Some((0.75 * 25.4, 0.75 * 25.4, 25.4, 25.4));
    s.prepass(recs);
    let mut af = Vec::new();
    s.run(recs, &mut af);
    s.finish();
    SheetOut { sheet: s.sh, autofilter_cols: af }
}

impl Sr<'_> {
    fn ctx_at(&self, row: u32, col: u32) -> Ctx<'_> {
        Ctx {
            sheets: &self.g.sheet_names,
            xti: &self.g.xti,
            supbooks: &self.g.supbooks,
            names: &self.g.name_text,
            base: (row, col),
        }
    }

    /// Formula text for tokens, with the notes for what cannot be read
    fn formula_text(&mut self, rgce: &[u8], extra: &[u8], base: (u32, u32)) -> Option<String> {
        let res = ptg::decompile(&self.ctx_at(base.0, base.1), rgce, extra);
        match res {
            Ok((t, ext)) => {
                if ext {
                    note(self.rep, "他のブックへの参照(値だけを読み、式は参照のまま)");
                }
                Some(book::xlfn::strip(&t))
            }
            Err(e) => {
                note(self.rep, &format!("数式(読めない式。保存された値だけを読む: {e})"));
                None
            }
        }
    }

    /// Shared formulas and arrays are looked up by their first cell, so they are
    /// collected before the cells that point to them.
    fn prepass(&mut self, recs: &[Rec]) {
        for rec in recs {
            match rec.id {
                id::SHRFMLA => {
                    let mut r = R::of(rec);
                    let area = ref_u(&mut r);
                    r.skip(2); // reserved, cUse
                    let cce = r.u16() as usize;
                    let rgce = r.bytes(cce).to_vec();
                    let extra = r.bytes(r.rem()).to_vec();
                    self.shared.insert((area.0, area.2), Stored { area, rgce, extra });
                }
                id::ARRAY => {
                    let mut r = R::of(rec);
                    let area = ref_u(&mut r);
                    r.skip(6); // flags, chn
                    let cce = r.u16() as usize;
                    let rgce = r.bytes(cce).to_vec();
                    let extra = r.bytes(r.rem()).to_vec();
                    self.arrays.insert((area.0, area.2), Stored { area, rgce, extra });
                }
                _ => {}
            }
        }
    }

    fn put(&mut self, p: Pos, value: Value, formula: Option<String>, ixfe: u16, runs: Vec<book::RichRun>) {
        let fmt = self.g.styles.cell_format(ixfe as usize);
        let (r, c) = self.sh.seen.unwrap_or((0, 0));
        self.sh.seen = Some((r.max(p.row + 1), c.max(p.col + 1)));
        let blank = formula.is_none() && value.is_empty();
        // A cell with nothing in it and the default format is not kept
        if blank && fmt == self.default_fmt {
            return;
        }
        if blank && fmt.is_plain() {
            return;
        }
        self.rep.cells += 1;
        if !runs.is_empty() {
            self.sh.rich_runs.insert(p, runs);
        }
        self.sh.set(p, Cell { formula, value, fmt });
    }

    fn run(&mut self, recs: &[Rec], af: &mut Vec<AutoFilterRec>) {
        let mut i = 0;
        // The objects of the sheet: only notes (Obj with a comment type) are read
        while i < recs.len() {
            let rec = &recs[i];
            i += 1;
            let mut r = R::of(rec);
            match rec.id {
                id::DIMENSIONS => {
                    // 2.4.90: first row, last row + 1, first column, last column + 1
                    let (_rmin, rmax) = (r.u32(), r.u32());
                    let (_cmin, cmax) = (r.u16() as u32, r.u16() as u32);
                    if rmax > 0 && cmax > 0 {
                        self.sh.dim = Some((rmax, cmax));
                    }
                }
                id::DEFCOLWIDTH => {
                    // 2.4.89: the default width in characters of the standard font
                    let w = r.u16();
                    if w > 0 {
                        self.sh.base_col_xlsx = Some(w as f32);
                    }
                }
                id::DEFAULTROWHEIGHT => {
                    // 2.4.87: flags, height in twips
                    r.skip(2);
                    let h = r.u16();
                    if h > 0 {
                        self.sh.default_row_height = Some(h as f32 / 20.0);
                    }
                }
                id::COLINFO => self.colinfo(&mut r),
                id::ROW => self.row(&mut r),
                id::NUMBER => {
                    let (rw, c, x) = (r.u16() as u32, r.u16() as u32, r.u16());
                    let v = r.f64();
                    self.put(pos(rw, c), Value::Number(v), None, x, vec![]);
                }
                id::RK => {
                    let (rw, c, x) = (r.u16() as u32, r.u16() as u32, r.u16());
                    let v = rk(r.u32());
                    self.put(pos(rw, c), Value::Number(v), None, x, vec![]);
                }
                id::MULRK => {
                    let rw = r.u16() as u32;
                    let c0 = r.u16() as u32;
                    // The last column is the final 2 bytes; each entry is 6 bytes
                    let n = r.rem().saturating_sub(2) / 6;
                    for k in 0..n {
                        let x = r.u16();
                        let v = rk(r.u32());
                        self.put(pos(rw, c0 + k as u32), Value::Number(v), None, x, vec![]);
                    }
                }
                id::BLANK => {
                    let (rw, c, x) = (r.u16() as u32, r.u16() as u32, r.u16());
                    self.put(pos(rw, c), Value::Empty, None, x, vec![]);
                }
                id::MULBLANK => {
                    let rw = r.u16() as u32;
                    let c0 = r.u16() as u32;
                    let n = r.rem().saturating_sub(2) / 2;
                    for k in 0..n {
                        let x = r.u16();
                        self.put(pos(rw, c0 + k as u32), Value::Empty, None, x, vec![]);
                    }
                }
                id::LABELSST => {
                    let (rw, c, x) = (r.u16() as u32, r.u16() as u32, r.u16());
                    let idx = r.u32() as usize;
                    if let Some(item) = self.g.sst.get(idx) {
                        let p = pos(rw, c);
                        let runs = self.g.rich_runs(item);
                        if let Some(ph) = &item.phonetic {
                            self.sh.phonetics.insert(p, ph.clone());
                        }
                        self.put(p, Value::Text(item.text.clone()), None, x, runs);
                    }
                }
                id::LABEL => {
                    let (rw, c, x) = (r.u16() as u32, r.u16() as u32, r.u16());
                    let s = r.xl_str();
                    self.put(pos(rw, c), Value::Text(s), None, x, vec![]);
                }
                id::BOOLERR => {
                    let (rw, c, x) = (r.u16() as u32, r.u16() as u32, r.u16());
                    let (v, is_err) = (r.u8(), r.u8());
                    let val = if is_err != 0 {
                        Value::Error(ptg::err_name(v).unwrap_or("#VALUE!").to_string())
                    } else {
                        Value::Bool(v != 0)
                    };
                    self.put(pos(rw, c), val, None, x, vec![]);
                }
                id::FORMULA => self.formula(&mut r),
                id::STRING => {
                    // The string result of the formula before it (2.4.268)
                    if let Some(pd) = self.pending.take() {
                        let s = r.xl_str();
                        if let Some(c) = self.sh.cells.get_mut(&pd.pos) {
                            c.value = Value::Text(s);
                        }
                    }
                }
                id::TABLE => {
                    note(self.rep, "データテーブル(What-If分析。値だけを読む)");
                }
                id::MERGECELLS => {
                    let n = r.u16();
                    for _ in 0..n {
                        if r.rem() < 8 {
                            break;
                        }
                        let (r1, r2, c1, c2) = ref8(&mut r);
                        if (r1, c1) != (r2, c2) {
                            self.sh.merges.push((pos(r1, c1), pos(r2, c2)));
                        }
                    }
                }
                id::WINDOW2 => {
                    let f = r.u16();
                    if f & 0x0001 != 0 {
                        self.sh.show_formulas = Some(true);
                    }
                    if f & 0x0002 == 0 {
                        self.sh.show_gridlines = Some(false);
                    }
                    self.frozen = f & 0x0008 != 0;
                    self.sh.rtl = f & 0x0040 != 0;
                }
                id::PANE => {
                    let (x, y) = (r.u16(), r.u16());
                    self.pane = Some((x, y));
                }
                id::SCL => {
                    let (n, d) = (r.u16() as u32, r.u16() as u32);
                    if d > 0 && n > 0 {
                        self.zoom = Some(n * 100 / d);
                    }
                }
                id::SHEETEXT => {
                    // 2.4.259: FrtHeader (12), cb (4), then icvPlain in the low 7 bits
                    r.skip(16);
                    let icv = (r.u32() & 0x7F) as u16;
                    if (8..=0x3F).contains(&icv) {
                        self.sh.tab_color = self.g.styles.color(icv);
                    }
                }
                id::PROTECT => {
                    if r.u16() != 0 {
                        self.sh.protected = true;
                    }
                }
                id::HEADER => self.sh.header = nonempty(header_text(&mut r)),
                id::FOOTER => self.sh.footer = nonempty(header_text(&mut r)),
                id::LEFTMARGIN => self.margins[0] = Some(r.f64()),
                id::RIGHTMARGIN => self.margins[1] = Some(r.f64()),
                id::TOPMARGIN => self.margins[2] = Some(r.f64()),
                id::BOTTOMMARGIN => self.margins[3] = Some(r.f64()),
                id::HCENTER => self.sh.h_centered = r.u16() != 0,
                id::VCENTER => self.sh.v_centered = r.u16() != 0,
                id::PRINTGRIDLINES => self.sh.print_gridlines = r.u16() != 0,
                id::PRINTHEADERS => self.sh.print_headings = r.u16() != 0,
                id::WSBOOL => {
                    // 2.4.351: fFitToPage is bit 8
                    let f = r.u16();
                    self.fit = f & 0x0100 != 0;
                }
                id::SETUP => self.setup(&mut r),
                id::HORIZONTALPAGEBREAKS => {
                    let n = r.u16();
                    for _ in 0..n {
                        if r.rem() < 6 {
                            break;
                        }
                        // A break before this row; the model counts the first row of the new page
                        let row = r.u16() as u32;
                        r.skip(4);
                        if row > 0 {
                            self.sh.row_breaks.push(row);
                        }
                    }
                }
                id::VERTICALPAGEBREAKS => {
                    let n = r.u16();
                    for _ in 0..n {
                        if r.rem() < 6 {
                            break;
                        }
                        let col = r.u16() as u32;
                        r.skip(4);
                        if col > 0 {
                            self.sh.col_breaks.push(col);
                        }
                    }
                }
                id::HLINK => self.hlink(&mut r),
                id::OBJ => {
                    // ftCmo (2.5.? Obj): ft(2) cb(2) ot(2) id(2)
                    r.skip(4);
                    let (ot, oid) = (r.u16(), r.u16());
                    self.last_obj = Some((ot, oid));
                    self.obj_count += 1;
                    match ot {
                        0x0019 => {} // a note: its text is in the TxO after it
                        0x0005 => note(self.rep, "グラフ(chart)"),
                        0x0008 => note(self.rep, "図(picture)"),
                        0x0001 | 0x0002 | 0x0003 | 0x0004 | 0x0006 | 0x0007 | 0x000E | 0x0014 => {
                            note(self.rep, "図形・ボタンなどのオブジェクト(読みません)")
                        }
                        _ => {}
                    }
                }
                id::TXO => {
                    // 2.4.329: 18 bytes, then the text and the format runs in Continue records
                    r.skip(10);
                    let cch = r.u16() as usize;
                    r.skip(6);
                    let text = if cch > 0 { r.chars(cch, false) } else { String::new() };
                    if let Some((0x0019, oid)) = self.last_obj {
                        self.note_texts.insert(oid, text);
                    }
                }
                id::NOTE => {
                    // 2.4.179: row, column, flags, object id, author
                    let (rw, c) = (r.u16() as u32, r.u16() as u32);
                    r.skip(2);
                    let oid = r.u16();
                    let author = r.xl_str();
                    if let Some(t) = self.note_texts.get(&oid) {
                        self.sh.comments.insert(pos(rw, c), CommentThread::new(t.clone(), author));
                    }
                }
                id::DV => self.dv(&mut r),
                id::CONDFMT => {
                    // 2.4.56: ccf, flags, bounding range, then the ranges
                    let ccf = r.u16();
                    r.skip(2);
                    r.skip(8);
                    let n = r.u16();
                    let mut ranges = Vec::new();
                    for _ in 0..n {
                        if r.rem() < 8 {
                            break;
                        }
                        ranges.push(ref8(&mut r));
                    }
                    self.cf = Some((ranges, ccf));
                }
                id::CF => self.cf_rule(&mut r),
                id::AUTOFILTER => {
                    if let Some(a) = autofilter_rec(&mut r) {
                        af.push(a);
                    }
                }
                id::MSODRAWING => {}
                _ => {}
            }
        }
    }

    fn colinfo(&mut self, r: &mut R) {
        // 2.4.53
        let (c1, c2) = (r.u16() as u32, r.u16() as u32);
        let w = r.u16();
        let _ixfe = r.u16();
        let f = r.u16();
        let hidden = f & 1 != 0;
        let level = ((f >> 8) & 7) as u8;
        let collapsed = f & 0x1000 != 0;
        let c2 = c2.min(255);
        for c in c1..=c2 {
            if w > 0 && !hidden {
                self.sh.col_xlsx.insert(c, w as f32 / 256.0);
            } else if w > 0 {
                // A hidden column keeps the width it had
                self.sh.col_xlsx.insert(c, w as f32 / 256.0);
            }
            if hidden {
                self.sh.col_hidden.insert(c);
            }
            if level > 0 {
                self.sh.col_outline.insert(c, level);
            }
            if collapsed {
                self.sh.col_collapsed.insert(c);
            }
        }
    }

    fn row(&mut self, r: &mut R) {
        // 2.4.221
        let rw = r.u16() as u32;
        r.skip(4); // colMic, colMac
        let h = r.u16();
        r.skip(4);
        let f = r.u16();
        let level = (f & 7) as u8;
        let collapsed = f & 0x10 != 0;
        let hidden = f & 0x20 != 0;
        let custom = f & 0x40 != 0;
        if h & 0x7FFF != 0 {
            let pt = (h & 0x7FFF) as f32 / 20.0;
            self.sh.row_height.insert(rw, pt);
            if !custom {
                self.sh.row_height_auto.insert(rw, pt);
            }
        }
        if level > 0 {
            self.sh.row_outline.insert(rw, level);
        }
        if hidden {
            self.sh.row_hidden.insert(rw);
        }
        if collapsed {
            self.sh.row_collapsed.insert(rw);
        }
    }

    fn formula(&mut self, r: &mut R) {
        // 2.4.127
        let (rw, c, x) = (r.u16() as u32, r.u16() as u32, r.u16());
        let val = r.bytes(8).to_vec();
        let grbit = r.u16();
        r.skip(4);
        let cce = r.u16() as usize;
        let rgce = r.bytes(cce).to_vec();
        let extra = r.bytes(r.rem()).to_vec();
        let p = pos(rw, c);
        // The cached result (FormulaValue, 2.5.133)
        let mut want_string = false;
        let value = if val.len() == 8 && val[6] == 0xFF && val[7] == 0xFF {
            match val[0] {
                0 => {
                    want_string = true;
                    Value::Empty
                }
                1 => Value::Bool(val[2] != 0),
                2 => Value::Error(ptg::err_name(val[2]).unwrap_or("#VALUE!").to_string()),
                _ => Value::Text(String::new()),
            }
        } else if val.len() == 8 {
            let mut a = [0u8; 8];
            a.copy_from_slice(&val);
            Value::Number(f64::from_le_bytes(a))
        } else {
            Value::Empty
        };
        let mut formula: Option<String> = None;
        let mut array: Option<(u32, u32)> = None;
        let mut keep_formula = true;
        if rgce.first() == Some(&0x01) && rgce.len() >= 5 {
            // PtgExp (2.5.198.58): the formula is stored once in the first cell of a group
            let (mr, mc) = (u16::from_le_bytes([rgce[1], rgce[2]]) as u32, u16::from_le_bytes([rgce[3], rgce[4]]) as u32);
            if grbit & 0x0008 != 0 {
                let st = self.shared.get(&(mr, mc)).or_else(|| {
                    self.shared
                        .values()
                        .find(|s| rw >= s.area.0 && rw <= s.area.1 && c >= s.area.2 && c <= s.area.3)
                });
                if let Some(st) = st {
                    let (t, e) = (st.rgce.clone(), st.extra.clone());
                    formula = self.formula_text(&t, &e, (rw, c));
                } else {
                    note(self.rep, "数式(共有数式の本体が無い。値だけを読む)");
                }
            } else if let Some(st) = self.arrays.get(&(mr, mc)) {
                if (mr, mc) == (rw, c) {
                    let (t, e, a) = (st.rgce.clone(), st.extra.clone(), st.area);
                    formula = self.formula_text(&t, &e, (rw, c));
                    if formula.is_some() {
                        array = Some((a.1 - a.0 + 1, a.3 - a.2 + 1));
                    }
                } else {
                    // The other cells of an array hold the values only
                    keep_formula = false;
                }
            } else {
                note(self.rep, "数式(配列数式の本体が無い。値だけを読む)");
            }
        } else if rgce.first() == Some(&0x02) {
            note(self.rep, "データテーブル(What-If分析。値だけを読む)");
        } else {
            formula = self.formula_text(&rgce, &extra, (rw, c));
        }
        let _ = keep_formula;
        self.put(p, value, formula, x, vec![]);
        // `put` skips nothing for a formula, so the cell exists
        if let Some(a) = array {
            self.sh.cse.insert(p, a);
        }
        if want_string {
            self.pending = Some(Pending { pos: p });
        }
    }

    fn setup(&mut self, r: &mut R) {
        // 2.4.257
        let paper = r.u16();
        let scale = r.u16();
        r.skip(2); // iPageStart
        let (fw, fh) = (r.u16() as u32, r.u16() as u32);
        let f = r.u16();
        r.skip(4); // iRes, iVRes
        let hdr = r.f64();
        let ftr = r.f64();
        let no_pls = f & 0x0004 != 0;
        let no_orient = f & 0x0040 != 0;
        if !no_pls {
            if paper > 0 && paper < 118 {
                self.sh.paper_size = Some(paper as u32);
            }
            self.sh.landscape = !no_orient && f & 0x0002 == 0;
            if scale > 0 {
                self.scale = Some(scale as u32);
            }
        }
        self.fit_wh = (fw, fh);
        self.header_margin = Some(hdr);
        self.footer_margin = Some(ftr);
    }

    fn hlink(&mut self, r: &mut R) {
        // 2.4.140 with the Hyperlink Object of [MS-OSHARED] 2.3.7.1
        let (r1, r2, c1, c2) = ref8(r);
        r.skip(16); // class id
        r.skip(4); // stream version
        let flags = r.u32();
        let has_moniker = flags & 0x01 != 0;
        let has_loc = flags & 0x08 != 0;
        let has_display = flags & 0x10 != 0;
        let has_guid = flags & 0x20 != 0;
        let has_time = flags & 0x40 != 0;
        let has_frame = flags & 0x80 != 0;
        let moniker_str = flags & 0x100 != 0;
        let mut target = String::new();
        let mut loc = String::new();
        if has_display {
            let _ = hl_string(r);
        }
        if has_frame {
            let _ = hl_string(r);
        }
        if has_moniker {
            if moniker_str {
                target = hl_string(r);
            } else {
                let clsid = r.bytes(16).to_vec();
                // URL moniker 79EAC9E0-BAF9-11CE-8C82-00AA004BA90B (2.3.7.6)
                const URL: [u8; 16] = [0xE0, 0xC9, 0xEA, 0x79, 0xF9, 0xBA, 0xCE, 0x11, 0x8C, 0x82, 0x00, 0xAA, 0x00, 0x4B, 0xA9, 0x0B];
                // File moniker 00000303-0000-0000-C000-000000000046 (2.3.7.2)
                const FILE: [u8; 16] = [0x03, 0x03, 0, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46];
                if clsid == URL {
                    // The length counts the URL with its end mark and, in some files,
                    // 24 more bytes (GUID, version, flags); the text stops at the mark
                    let len = r.u32() as usize;
                    let bytes = r.bytes(len).to_vec();
                    target = utf16_nul(&bytes);
                } else if clsid == FILE {
                    r.skip(2); // up-level count
                    let alen = r.u32() as usize;
                    let ansi = r.bytes(alen).to_vec();
                    r.skip(2 + 2 + 20);
                    let as_usize = r.u32() as usize;
                    if as_usize > 0 {
                        r.skip(4 + 2);
                        let bytes = r.bytes(as_usize.saturating_sub(6)).to_vec();
                        target = utf16_nul(&bytes);
                    } else {
                        target = decode_ansi(&ansi, self.g.styles.codepage);
                    }
                } else {
                    note(self.rep, "ハイパーリンク(読めない形)");
                    return;
                }
            }
        }
        if has_loc {
            loc = hl_string(r);
        }
        let _ = (has_guid, has_time);
        let link = if target.is_empty() && !loc.is_empty() {
            format!("#{loc}")
        } else if !loc.is_empty() {
            format!("{target}#{loc}")
        } else {
            target
        };
        if link.is_empty() {
            return;
        }
        let mut n = 0;
        'o: for rw in r1..=r2 {
            for c in c1..=c2 {
                self.sh.links.insert(pos(rw, c), link.clone());
                n += 1;
                if n >= 1000 {
                    break 'o;
                }
            }
        }
    }

    fn dv(&mut self, r: &mut R) {
        // 2.4.95
        let f = r.u32();
        let vt = (f & 0xF) as u8;
        let style = ((f >> 4) & 7) as u8;
        let str_list = f & 0x80 != 0;
        let allow_blank = f & 0x100 != 0;
        let suppress = f & 0x200 != 0;
        let show_in = f & 0x40000 != 0;
        let show_err = f & 0x80000 != 0;
        let opr = ((f >> 20) & 0xF) as u8;
        let ptitle = r.xl_str();
        let etitle = r.xl_str();
        let ptext = r.xl_str();
        let etext = r.xl_str();
        let mut fm = [String::new(), String::new()];
        for slot in fm.iter_mut() {
            let cce = r.u16() as usize;
            r.skip(2);
            let rgce = r.bytes(cce).to_vec();
            if cce > 0 {
                let t = self.formula_text(&rgce, &[], (0, 0)).unwrap_or_default();
                *slot = t;
            }
        }
        let n = r.u16();
        let kind = match vt {
            1 => "whole",
            2 => "decimal",
            3 => "list",
            4 => "date",
            5 => "time",
            6 => "textLength",
            7 => "custom",
            _ => "",
        };
        let op = if matches!(vt, 1 | 2 | 4 | 5 | 6) {
            ["between", "notBetween", "equal", "notEqual", "greaterThan", "lessThan", "greaterThanOrEqual", "lessThanOrEqual"]
                .get(opr as usize)
                .copied()
                .unwrap_or("between")
        } else {
            ""
        };
        // A list typed in the rule is one string, the items apart by a zero character
        let mut f1 = fm[0].clone();
        if vt == 3 && str_list {
            f1 = f1.replace('\0', ",");
        }
        let input_msg = (show_in && (!ptitle.is_empty() || !ptext.is_empty())).then_some((ptitle, ptext));
        let error_msg = (show_err && (!etitle.is_empty() || !etext.is_empty()))
            .then(|| (["stop", "warning", "information"].get(style as usize).copied().unwrap_or("stop").to_string(), etitle, etext));
        let mut ranges = Vec::new();
        for _ in 0..n {
            if r.rem() < 8 {
                break;
            }
            let (r1, r2, c1, c2) = ref8(r);
            ranges.push((pos(r1, c1), pos(r2, c2)));
        }
        // The formulas are written for the first cell of all the ranges
        let base = ranges.iter().map(|r| r.0).min_by_key(|p| (p.col, p.row)).unwrap_or_default();
        let rule = Validation {
            range: (base, base),
            formula: f1,
            kind: kind.to_string(),
            op: op.to_string(),
            formula2: fm[1].clone(),
            input_msg,
            error_msg,
            allow_blank,
            hide_arrow: suppress,
        };
        self.sh.validations.extend(ranges.into_iter().map(|q| rule.at(q)));
    }

    fn cf_rule(&mut self, r: &mut R) {
        // 2.4.42
        let Some((ranges, left)) = self.cf.clone() else { return };
        if left == 0 || ranges.is_empty() {
            return;
        }
        let ct = r.u8();
        let cp = r.u8();
        let (cce1, cce2) = (r.u16() as usize, r.u16() as usize);
        let look = dxfn(r, &self.g.styles);
        let rgce1 = r.bytes(cce1).to_vec();
        let rgce2 = r.bytes(cce2).to_vec();
        let first = ranges[0];
        let base = (first.0, first.2);
        let tl = ptg::col_letters(first.2) + &(first.0 + 1).to_string();
        let t1 = if cce1 > 0 { self.formula_text(&rgce1, &[], base) } else { None };
        let t2 = if cce2 > 0 { self.formula_text(&rgce2, &[], base) } else { None };
        let kind = match (ct, t1) {
            (2, Some(t)) => Some(CondKind::Formula(t)),
            (1, Some(a)) => {
                let num = |s: &str| s.parse::<f64>().ok();
                let b = t2.clone().unwrap_or_default();
                match cp {
                    1 | 2 => match (num(&a), num(&b)) {
                        (Some(x), Some(y)) => Some(CondKind::Between(x.min(y), x.max(y), cp == 2)),
                        _ if cp == 1 => Some(CondKind::Formula(format!("AND({tl}>={a},{tl}<={b})"))),
                        _ => Some(CondKind::Formula(format!("OR({tl}<{a},{tl}>{b})"))),
                    },
                    3..=8 => {
                        let (op, sym) = match cp {
                            3 => (CondOp::Eq, "="),
                            4 => (CondOp::Ne, "<>"),
                            5 => (CondOp::Gt, ">"),
                            6 => (CondOp::Lt, "<"),
                            7 => (CondOp::Ge, ">="),
                            _ => (CondOp::Le, "<="),
                        };
                        match num(&a) {
                            Some(x) => Some(CondKind::Cmp(op, x)),
                            None => Some(CondKind::Formula(format!("{tl}{sym}{a}"))),
                        }
                    }
                    _ => None,
                }
            }
            _ => None,
        };
        match kind {
            Some(k) => {
                for rg in &ranges {
                    self.sh.cond.push(CondRule { range: (pos(rg.0, rg.2), pos(rg.1, rg.3)), kind: k.clone(), look: look.clone() });
                }
            }
            None => note(self.rep, "条件付き書式(読めない規則)"),
        }
        self.cf = Some((ranges, left - 1));
    }

    fn finish(&mut self) {
        let m = |v: Option<f64>, d: f64| (v.unwrap_or(d) * 25.4) as f32;
        // Excel 97 to 2003 print with 0.75 inch at the sides and 1 inch above and
        // below when a sheet says nothing ([MS-XLS] gives no value for a missing record)
        self.sh.margins_mm = Some((m(self.margins[0], 0.75), m(self.margins[1], 0.75), m(self.margins[2], 1.0), m(self.margins[3], 1.0)));
        if self.header_margin.is_some() || self.footer_margin.is_some() {
            self.sh.hf_margins_mm = Some((m(self.header_margin, 0.5), m(self.footer_margin, 0.5)));
        }
        if self.fit {
            // 0 pages means as many as needed
            self.sh.fit_to_w = (self.fit_wh.0 > 0).then_some(self.fit_wh.0);
            self.sh.fit_to_h = (self.fit_wh.1 > 0).then_some(self.fit_wh.1);
            if self.sh.fit_to_w.is_none() && self.sh.fit_to_h.is_none() {
                self.sh.fit_to_w = Some(1);
                self.sh.fit_to_h = Some(1);
            }
        } else {
            self.sh.print_scale = self.scale.filter(|s| *s != 100);
        }
        self.sh.zoom_scale = self.zoom.filter(|z| *z != 100);
        if self.frozen {
            if let Some((x, y)) = self.pane {
                if x > 0 || y > 0 {
                    self.sh.freeze = Some(book::FreezePane { frozen_rows: y as u32, frozen_columns: x as u32 });
                }
            }
        }
    }
}

fn nonempty(s: String) -> Option<String> {
    (!s.is_empty()).then_some(s)
}

/// Header (2.4.136) and Footer (2.4.124) hold an XLUnicodeString, or nothing
fn header_text(r: &mut R) -> String {
    if r.rem() < 3 {
        return String::new();
    }
    r.xl_str()
}

/// A string of a hyperlink object: a count of characters (with the end mark), then UTF-16
fn hl_string(r: &mut R) -> String {
    let n = r.u32() as usize;
    let bytes = r.bytes(n.saturating_mul(2)).to_vec();
    utf16_nul(&bytes)
}

fn utf16_nul(b: &[u8]) -> String {
    let u: Vec<u16> = b.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).take_while(|c| *c != 0).collect();
    String::from_utf16_lossy(&u)
}

fn decode_ansi(b: &[u8], codepage: u16) -> String {
    let b = match b.iter().position(|c| *c == 0) {
        Some(i) => &b[..i],
        None => b,
    };
    let enc = match codepage {
        932 => encoding_rs::SHIFT_JIS,
        936 => encoding_rs::GBK,
        949 => encoding_rs::EUC_KR,
        950 => encoding_rs::BIG5,
        1250 => encoding_rs::WINDOWS_1250,
        1251 => encoding_rs::WINDOWS_1251,
        _ => encoding_rs::WINDOWS_1252,
    };
    enc.decode(b).0.into_owned()
}

/// DXFN (2.5.95) as the look of a conditional format rule: colors and font styles
fn dxfn(r: &mut R, st: &super::style::Styles) -> CondLook {
    let f = r.u32();
    let w = r.u16();
    let mut look = CondLook::default();
    let user_fmt = w & 1 != 0;
    // The ninch bits: set = this part is left as it is
    let (fls_ninch, fg_ninch, bg_ninch) = (f & (1 << 16) != 0, f & (1 << 17) != 0, f & (1 << 18) != 0);
    if f & (1 << 25) != 0 {
        // number format: a string, or an index (2 bytes)
        if user_fmt {
            let _ = r.xl_str();
        } else {
            r.skip(2);
        }
    }
    if f & (1 << 26) != 0 {
        // DXFFntD (2.5.? ): 118 bytes
        let b = r.bytes(118).to_vec();
        if b.len() == 118 {
            let u32at = |o: usize| u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
            let ts = u32at(68);
            let weight = u16::from_le_bytes([b[72], b[73]]);
            let uls = b[76];
            let icv = u32at(80);
            let (ts_ninch, uls_ninch, bls_ninch) = (u32at(88), u32at(96), u32at(100));
            if bls_ninch == 0 {
                look.bold = Some(weight >= 700);
            }
            if ts_ninch & 0x02 == 0 {
                look.italic = Some(ts & 0x02 != 0);
            }
            if ts_ninch & 0x80 == 0 {
                look.strike = Some(ts & 0x80 != 0);
            }
            if uls_ninch == 0 {
                look.underline = Some(uls != 0);
            }
            if icv != 0xFFFF_FFFF && icv != 0x7FFF && icv < 0x40 {
                look.color = st.color(icv as u16);
            }
        }
    }
    if f & (1 << 27) != 0 {
        r.skip(8); // alignment
    }
    if f & (1 << 28) != 0 {
        r.skip(8); // borders
    }
    if f & (1 << 29) != 0 {
        let a = r.u16();
        let b = r.u16();
        let fls = ((a >> 10) & 0x3F) as u8;
        let fore = b & 0x7F;
        let back = (b >> 7) & 0x7F;
        // In a differential format the color shown for a solid fill is the background
        let pat_used = !fls_ninch;
        if !bg_ninch && (!pat_used || fls == 1) {
            look.fill = st.color(back);
        } else if !fg_ninch && fls == 1 {
            look.fill = st.color(fore);
        }
    }
    if f & (1 << 30) != 0 {
        r.skip(2);
    }
    look
}

/// AutoFilter (2.4.6): the column and its condition, as far as the model has it
fn autofilter_rec(r: &mut R) -> Option<AutoFilterRec> {
    use book::{FilterCrit, FilterOp};
    let col = r.u16() as u32;
    let f = r.u16();
    let or = f & 0x03 == 1;
    let top_n = f & 0x0010 != 0;
    let top = f & 0x0020 != 0;
    let percent = f & 0x0040 != 0;
    let n = (f >> 7) & 0x1FF;
    if top_n {
        return Some(AutoFilterRec { col, crit: FilterCrit::Top10 { top, count: n as u32, percent } });
    }
    // AFDOper (2.5.5): vt, comparison, 8 bytes of value
    let mut ops = Vec::new();
    let mut raw = Vec::new();
    for _ in 0..2 {
        let vt = r.u8();
        let cmp = r.u8();
        let v = r.bytes(8).to_vec();
        raw.push((vt, cmp, v));
    }
    for (vt, cmp, v) in raw {
        let op = match cmp {
            1 => FilterOp::Lt,
            2 => FilterOp::Eq,
            3 => FilterOp::Le,
            4 => FilterOp::Gt,
            5 => FilterOp::Ne,
            6 => FilterOp::Ge,
            _ => FilterOp::Eq,
        };
        let text = match vt {
            0x02 => {
                // RK number
                let rkv = u32::from_le_bytes([v[0], v[1], v[2], v[3]]);
                Some(fmt_num(rk(rkv)))
            }
            0x04 => {
                let mut a = [0u8; 8];
                a.copy_from_slice(&v);
                Some(fmt_num(f64::from_le_bytes(a)))
            }
            0x06 => {
                // A string: its length is in the doper, the text after both
                let cch = v[5] as usize;
                Some(format!("\u{0}{cch}"))
            }
            0x0C | 0x0E => None,
            _ => None,
        };
        ops.push((op, text, vt));
    }
    // Strings follow the two opers (XLUnicodeStringNoCch with a flag byte)
    let mut resolved: Vec<Option<(FilterOp, String)>> = Vec::new();
    for (op, text, _vt) in ops {
        match text {
            Some(t) if t.starts_with('\u{0}') => {
                let cch: usize = t[1..].parse().unwrap_or(0);
                let flag = r.u8();
                let s = r.chars(cch, flag & 1 != 0);
                resolved.push(Some((op, s)));
            }
            Some(t) => resolved.push(Some((op, t))),
            None => resolved.push(None),
        }
    }
    let mut it = resolved.into_iter();
    let a = it.next().flatten()?;
    let b = it.next().flatten();
    Some(AutoFilterRec { col, crit: FilterCrit::Custom { a, b, and: !or } })
}

fn fmt_num(n: f64) -> String {
    if n == n.trunc() && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

#[allow(dead_code)]
fn unused(_: &Pending) {}

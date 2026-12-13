//! The record stream of a BIFF8 workbook and the readers for its basic types.
//!
//! [MS-XLS] 2.1.4 (records), 2.4.58 (Continue), 2.5.240 (ShortXLUnicodeString),
//! 2.5.294 (XLUnicodeString), 2.5.293 (XLUnicodeRichExtendedString).

/// One record. The data of its Continue records follows the record's own data
/// in `data`; `bounds` holds the offsets where each Continue record begins,
/// because a string that runs over such a border repeats its flag byte there
/// (2.4.58).
#[derive(Debug, Clone, Default)]
pub struct Rec {
    pub id: u16,
    /// Offset of the record header in the stream (BoundSheet8.lbPlyPos points here)
    pub off: usize,
    pub data: Vec<u8>,
    pub bounds: Vec<usize>,
}

/// Record ids ([MS-XLS] 2.3.2) used by the reader
pub mod id {
    pub const FORMULA: u16 = 0x0006;
    pub const EOF: u16 = 0x000A;
    pub const CALCCOUNT: u16 = 0x000C;
    pub const CALCMODE: u16 = 0x000D;
    pub const PRECISION: u16 = 0x000E;
    pub const REFMODE: u16 = 0x000F;
    pub const DELTA: u16 = 0x0010;
    pub const ITERATION: u16 = 0x0011;
    pub const PROTECT: u16 = 0x0012;
    pub const PASSWORD: u16 = 0x0013;
    pub const HEADER: u16 = 0x0014;
    pub const FOOTER: u16 = 0x0015;
    pub const EXTERNSHEET: u16 = 0x0017;
    pub const NAME: u16 = 0x0018;
    pub const VERTICALPAGEBREAKS: u16 = 0x001A;
    pub const HORIZONTALPAGEBREAKS: u16 = 0x001B;
    pub const NOTE: u16 = 0x001C;
    pub const LEFTMARGIN: u16 = 0x0026;
    pub const RIGHTMARGIN: u16 = 0x0027;
    pub const TOPMARGIN: u16 = 0x0028;
    pub const BOTTOMMARGIN: u16 = 0x0029;
    pub const PRINTHEADERS: u16 = 0x002A;
    pub const PRINTGRIDLINES: u16 = 0x002B;
    pub const FILEPASS: u16 = 0x002F;
    pub const FONT: u16 = 0x0031;
    pub const CONTINUE: u16 = 0x003C;
    pub const WINDOW1: u16 = 0x003D;
    pub const PANE: u16 = 0x0041;
    pub const CODEPAGE: u16 = 0x0042;
    pub const DEFCOLWIDTH: u16 = 0x0055;
    pub const OBJ: u16 = 0x005D;
    pub const OBJPROTECT: u16 = 0x0063;
    pub const COLINFO: u16 = 0x007D;
    pub const WSBOOL: u16 = 0x0081;
    pub const HCENTER: u16 = 0x0083;
    pub const VCENTER: u16 = 0x0084;
    pub const BOUNDSHEET: u16 = 0x0085;
    pub const PALETTE: u16 = 0x0092;
    pub const SETUP: u16 = 0x00A1;
    pub const SCL: u16 = 0x00A0;
    pub const MULRK: u16 = 0x00BD;
    pub const MULBLANK: u16 = 0x00BE;
    pub const XF: u16 = 0x00E0;
    pub const MERGECELLS: u16 = 0x00E5;
    pub const MSODRAWINGGROUP: u16 = 0x00EB;
    pub const MSODRAWING: u16 = 0x00EC;
    pub const SST: u16 = 0x00FC;
    pub const LABELSST: u16 = 0x00FD;
    pub const DATE1904: u16 = 0x0022;
    pub const AUTOFILTER: u16 = 0x009E;
    pub const AUTOFILTERINFO: u16 = 0x009D;
    pub const FILTERMODE: u16 = 0x009B;
    pub const DIMENSIONS: u16 = 0x0200;
    pub const BLANK: u16 = 0x0201;
    pub const NUMBER: u16 = 0x0203;
    pub const LABEL: u16 = 0x0204;
    pub const BOOLERR: u16 = 0x0205;
    pub const STRING: u16 = 0x0207;
    pub const ROW: u16 = 0x0208;
    pub const DEFAULTROWHEIGHT: u16 = 0x0225;
    pub const ARRAY: u16 = 0x0221;
    pub const WINDOW2: u16 = 0x023E;
    pub const RK: u16 = 0x027E;
    pub const STYLE: u16 = 0x0293;
    pub const FORMAT: u16 = 0x041E;
    pub const SHRFMLA: u16 = 0x04BC;
    pub const BOF: u16 = 0x0809;
    pub const SUPBOOK: u16 = 0x01AE;
    pub const EXTERNNAME: u16 = 0x0023;
    pub const TXO: u16 = 0x01B6;
    pub const HLINK: u16 = 0x01B8;
    pub const DVAL: u16 = 0x01B2;
    pub const DV: u16 = 0x01BE;
    pub const CONDFMT: u16 = 0x01B0;
    pub const CF: u16 = 0x01B1;
    pub const SHEETEXT: u16 = 0x0862;
    pub const TABLE: u16 = 0x0236;
    pub const HLINKTOOLTIP: u16 = 0x0800;
    pub const CODENAME: u16 = 0x01BA;
    pub const OLESIZE: u16 = 0x00DE;
}

/// Splits a workbook stream into records (2.1.4). A truncated last record is
/// dropped. Continue records are joined to the record before them.
pub fn records(stream: &[u8]) -> Vec<Rec> {
    let mut out: Vec<Rec> = Vec::new();
    let mut p = 0usize;
    while p + 4 <= stream.len() {
        let id = u16::from_le_bytes([stream[p], stream[p + 1]]);
        let len = u16::from_le_bytes([stream[p + 2], stream[p + 3]]) as usize;
        let body = p + 4;
        if body + len > stream.len() {
            break;
        }
        let data = &stream[body..body + len];
        if id == id::CONTINUE {
            if let Some(last) = out.last_mut() {
                last.bounds.push(last.data.len());
                last.data.extend_from_slice(data);
                p = body + len;
                continue;
            }
        }
        out.push(Rec { id, off: p, data: data.to_vec(), bounds: Vec::new() });
        p = body + len;
    }
    out
}

/// A cursor over the data of a record. Reading past the end gives zeros and
/// empty strings, never a panic: the files are not trusted.
pub struct R<'a> {
    pub d: &'a [u8],
    pub p: usize,
    pub bounds: &'a [usize],
}

impl<'a> R<'a> {
    pub fn new(d: &'a [u8]) -> R<'a> {
        R { d, p: 0, bounds: &[] }
    }
    pub fn of(rec: &'a Rec) -> R<'a> {
        R { d: &rec.data, p: 0, bounds: &rec.bounds }
    }
    pub fn at(d: &'a [u8], p: usize) -> R<'a> {
        R { d, p, bounds: &[] }
    }
    pub fn rem(&self) -> usize {
        self.d.len().saturating_sub(self.p)
    }
    pub fn eof(&self) -> bool {
        self.p >= self.d.len()
    }
    pub fn skip(&mut self, n: usize) {
        self.p = (self.p + n).min(self.d.len());
    }
    pub fn u8(&mut self) -> u8 {
        let v = self.d.get(self.p).copied().unwrap_or(0);
        self.p = (self.p + 1).min(self.d.len());
        v
    }
    pub fn u16(&mut self) -> u16 {
        let a = self.u8() as u16;
        let b = self.u8() as u16;
        a | (b << 8)
    }
    pub fn i16(&mut self) -> i16 {
        self.u16() as i16
    }
    pub fn u32(&mut self) -> u32 {
        let a = self.u16() as u32;
        let b = self.u16() as u32;
        a | (b << 16)
    }
    pub fn i32(&mut self) -> i32 {
        self.u32() as i32
    }
    pub fn f64(&mut self) -> f64 {
        let a = self.u32() as u64;
        let b = self.u32() as u64;
        f64::from_bits(a | (b << 32))
    }
    pub fn bytes(&mut self, n: usize) -> &'a [u8] {
        let a = self.p.min(self.d.len());
        let b = (self.p + n).min(self.d.len());
        self.p = b;
        &self.d[a..b]
    }

    /// `cch` characters of a string whose flag byte `high` (bit 0 of the
    /// string's flags: 1 = UTF-16) was just read. When the characters run over
    /// the start of a Continue record, that record begins with a new flag byte
    /// (2.4.58, 2.5.293).
    pub fn chars(&mut self, cch: usize, mut high: bool) -> String {
        let mut units: Vec<u16> = Vec::with_capacity(cch);
        let mut need = cch;
        while need > 0 && !self.eof() {
            if self.bounds.contains(&self.p) {
                high = self.u8() & 1 != 0;
                continue;
            }
            let limit = self
                .bounds
                .iter()
                .copied()
                .find(|b| *b > self.p)
                .unwrap_or(self.d.len());
            let width = if high { 2 } else { 1 };
            let avail = (limit - self.p) / width;
            if avail == 0 {
                // A half character at a border: take what is there
                self.p = limit;
                continue;
            }
            let n = need.min(avail);
            for _ in 0..n {
                if high {
                    units.push(self.u16());
                } else {
                    units.push(self.u8() as u16);
                }
            }
            need -= n;
        }
        String::from_utf16_lossy(&units)
    }

    /// ShortXLUnicodeString: 1 byte count (2.5.240)
    pub fn short_str(&mut self) -> String {
        let cch = self.u8() as usize;
        let flags = self.u8();
        self.chars(cch, flags & 1 != 0)
    }

    /// XLUnicodeString: 2 byte count (2.5.294). A rich string or one with a
    /// phonetic part is read through to its end.
    pub fn xl_str(&mut self) -> String {
        self.xl_rich().0
    }

    /// XLUnicodeRichExtendedString (2.5.293): the text, the formatting runs
    /// (character index, font index) and the phonetic text, if any.
    pub fn xl_rich(&mut self) -> (String, Vec<(u16, u16)>, Option<String>) {
        let cch = self.u16() as usize;
        let flags = self.u8();
        let rich = flags & 0x08 != 0;
        let ext = flags & 0x04 != 0;
        let c_run = if rich { self.u16() as usize } else { 0 };
        let cb_ext = if ext { self.u32() as usize } else { 0 };
        let text = self.chars(cch, flags & 1 != 0);
        let mut runs = Vec::with_capacity(c_run.min(4096));
        for _ in 0..c_run {
            if self.eof() {
                break;
            }
            let ich = self.u16();
            let ifnt = self.u16();
            runs.push((ich, ifnt));
        }
        let ext_bytes = self.bytes(cb_ext);
        let phon = if cb_ext >= 14 { phonetic_text(ext_bytes) } else { None };
        (text, runs, phon)
    }
}

/// The phonetic text (furigana) of an ExtRst structure ([MS-XLS] 2.5.109, Phs 2.5.201):
/// reserved(2), cb(2), phs(ifnt 2, flags 2), crun(2), cch(2), cch2(2), crun
/// PhRun of 6 bytes, then the characters.
fn phonetic_text(b: &[u8]) -> Option<String> {
    let mut r = R::new(b);
    r.skip(2); // reserved
    r.skip(2); // cb
    r.skip(4); // ifnt, flags
    let crun = r.u16() as usize;
    let cch = r.u16() as usize;
    r.skip(2); // cch2
    r.skip(crun * 6);
    let s = r.chars(cch, true);
    (!s.is_empty()).then_some(s)
}

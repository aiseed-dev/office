//! Reads the streams of a `.doc` and writes the OOXML parts that say the same.

use std::collections::BTreeMap;

use super::bin::*;
use super::lists;
use super::pic;
use super::props::*;
use super::stsh::*;

const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/";

struct Piece {
    cp0: u32,
    cp1: u32,
    /// Byte offset in the WordDocument stream of the first character
    fc: u32,
    compressed: bool,
    prm: u16,
}

struct PapRun {
    a: u32,
    b: u32,
    istd: u16,
    g: Vec<u8>,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Main,
    HeaderFooter,
    Footnote,
    Endnote,
    Comment,
}

struct ParaInfo {
    cs: u32,
    term: u32,
    pap: Pap,
    /// the paragraph mark's character properties
    g_mark: Vec<u8>,
    cell_end: bool,
    row_end: bool,
}

/// State that changes while text is written.
#[derive(Default)]
struct St {
    fields: Vec<FieldSt>,
    call: u32,
    media: Vec<(String, Vec<u8>)>,
    rels: Vec<(String, String, String)>,
    /// external hyperlink targets: (relationship id, url)
    links: Vec<(String, String)>,
    notes: BTreeMap<String, usize>,
    next_rel: u32,
    next_shape: u32,
}
/// A field being read: where its first run starts in the paragraph text written so far
struct FieldSt {
    /// still in the instruction (before the separator)
    instr: bool,
    out_pos: usize,
    call: u32,
    code: Vec<u16>,
    rpr: String,
}

impl St {
    fn note(&mut self, n: &str) {
        *self.notes.entry(n.to_string()).or_insert(0) += 1;
    }
}

pub struct Builder<'a> {
    wd: &'a [u8],
    tbl: &'a [u8],
    data: &'a [u8],
    /// ccpText, ccpFtn, ccpHdd, ccpAtn, ccpEdn, ccpTxbx, ccpHdrTxbx
    ccp: [u32; 7],
    fclcb: Vec<(u32, u32)>,
    pieces: Vec<Piece>,
    prcs: Vec<Vec<u8>>,
    text: Vec<u16>,
    chp_runs: Vec<(u32, u32, Vec<u8>)>,
    pap_runs: Vec<PapRun>,
    stsh: Stsh,
    fonts: Vec<String>,
    ftn_refs: Vec<u32>,
    end_refs: Vec<u32>,
    atn_refs: Vec<u32>,
    /// bookmark events: cp → (start?, id, name)
    bookmarks: BTreeMap<u32, Vec<(bool, usize, String)>>,
    /// list levels (numId, level) that show nothing
    blank_levels: std::collections::HashSet<(u32, u8)>,
}

const CP1252: [u16; 32] = [
    0x20AC, 0x81, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039, 0x0152, 0x8D,
    0x017D, 0x8F, 0x90, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x02DC, 0x2122, 0x0161, 0x203A,
    0x0153, 0x9D, 0x017E, 0x0178,
];

impl<'a> Builder<'a> {
    pub fn new(wd: &'a [u8], tbl: &'a [u8], data: &'a [u8]) -> Result<Self, String> {
        // FibRgW97 and FibRgLw97 ([MS-DOC] 2.5.1, 2.5.3) then FibRgFcLcb97 (2.5.6)
        let csw = u16_at(wd, 32) as usize;
        let o = 34 + csw * 2;
        let cslw = u16_at(wd, o) as usize;
        let lw = o + 2;
        let lwv = |i: usize| u32_at(wd, lw + i * 4);
        let ccp = [lwv(3), lwv(4), lwv(5), lwv(7), lwv(8), lwv(9), lwv(10)];
        let p = lw + cslw * 4;
        let n = u16_at(wd, p) as usize;
        let fclcb = (0..n).map(|i| (u32_at(wd, p + 2 + i * 8), u32_at(wd, p + 6 + i * 8))).collect();
        let mut b = Builder {
            wd,
            tbl,
            data,
            ccp,
            fclcb,
            pieces: vec![],
            prcs: vec![],
            text: vec![],
            chp_runs: vec![],
            pap_runs: vec![],
            stsh: Stsh::default(),
            fonts: vec![],
            ftn_refs: vec![],
            end_refs: vec![],
            atn_refs: vec![],
            bookmarks: BTreeMap::new(),
            blank_levels: Default::default(),
        };
        b.read_clx()?;
        b.read_text();
        b.read_chpx();
        b.read_papx();
        let (fc, lcb) = b.fc(1);
        b.stsh = Stsh::read(tbl, fc, lcb);
        let (fc, lcb) = b.fc(15);
        b.fonts = read_fonts(tbl, fc, lcb);
        b.read_refs();
        Ok(b)
    }

    /// (fc, lcb) of the n-th pair of FibRgFcLcb97.
    fn fc(&self, i: usize) -> (u32, u32) {
        self.fclcb.get(i).copied().unwrap_or((0, 0))
    }

    /// Clx: Prc and Pcdt ([MS-DOC] 2.9.38 Clx, 2.9.177 Pcdt, 2.9.178 PlcPcd, 2.9.177 Pcd).
    fn read_clx(&mut self) -> Result<(), String> {
        let (fc, lcb) = self.fc(33);
        let d = slice(self.tbl, fc as usize, lcb as usize);
        let mut o = 0;
        while o < d.len() {
            match d[o] {
                1 => {
                    let cb = u16_at(d, o + 1) as usize;
                    self.prcs.push(slice(d, o + 3, cb).to_vec());
                    o += 3 + cb;
                }
                2 => {
                    let l = u32_at(d, o + 1) as usize;
                    let plc = slice(d, o + 5, l);
                    let n = plc.len().saturating_sub(4) / 12;
                    for i in 0..n {
                        let cp0 = u32_at(plc, i * 4);
                        let cp1 = u32_at(plc, (i + 1) * 4);
                        let pcd = (n + 1) * 4 + i * 8;
                        let raw = u32_at(plc, pcd + 2);
                        let compressed = raw & 0x4000_0000 != 0;
                        let fcv = raw & 0x3FFF_FFFF;
                        self.pieces.push(Piece {
                            cp0,
                            cp1,
                            fc: if compressed { fcv / 2 } else { fcv },
                            compressed,
                            prm: u16_at(plc, pcd + 6),
                        });
                    }
                    return Ok(());
                }
                _ => break,
            }
        }
        Err("the piece table (Clx) of this document cannot be read".into())
    }

    fn read_text(&mut self) {
        let total: u32 = self.ccp.iter().sum();
        let last = self.pieces.last().map(|p| p.cp1).unwrap_or(0);
        let total = total.min(last) as usize;
        let mut t = vec![0u16; total];
        for p in &self.pieces {
            for cp in p.cp0..p.cp1.min(total as u32) {
                let k = (cp - p.cp0) as usize;
                t[cp as usize] = if p.compressed {
                    let b = u8_at(self.wd, p.fc as usize + k) as u16;
                    if (0x80..0xA0).contains(&b) {
                        CP1252[(b - 0x80) as usize]
                    } else {
                        b
                    }
                } else {
                    u16_at(self.wd, p.fc as usize + k * 2)
                };
            }
        }
        self.text = t;
    }

    fn pages(&self, pidx: usize) -> Vec<&'a [u8]> {
        let (fc, lcb) = self.fc(pidx);
        let (_, pns) = plcf(self.tbl, fc, lcb, 4);
        (0..pns.len() / 4)
            .map(|i| {
                let pn = (u32_at(pns, i * 4) & 0x3F_FFFF) as usize;
                slice(self.wd, pn * 512, 512)
            })
            .collect()
    }

    /// PlcBteChpx and ChpxFkp ([MS-DOC] 2.8.? PlcBteChpx, 2.9.40 ChpxFkp).
    fn read_chpx(&mut self) {
        let mut fruns: Vec<(u32, u32, Vec<u8>)> = Vec::new();
        for pg in self.pages(12) {
            if pg.len() < 512 {
                continue;
            }
            let crun = pg[511] as usize;
            for i in 0..crun {
                let a = u32_at(pg, i * 4);
                let b = u32_at(pg, (i + 1) * 4);
                let off = u8_at(pg, (crun + 1) * 4 + i) as usize * 2;
                let g = if off == 0 {
                    vec![]
                } else {
                    let cb = u8_at(pg, off) as usize;
                    slice(pg, off + 1, cb).to_vec()
                };
                fruns.push((a, b, g));
            }
        }
        fruns.sort_by_key(|r| r.0);
        // map file offsets to character positions, piece by piece
        let mut out: Vec<(u32, u32, Vec<u8>)> = Vec::new();
        for p in &self.pieces {
            let bpc: u32 = if p.compressed { 1 } else { 2 };
            let fa = p.fc;
            let fb = fa + (p.cp1 - p.cp0) * bpc;
            let prm_g: Vec<u8> = if p.prm & 1 == 1 {
                self.prcs.get((p.prm >> 1) as usize).cloned().unwrap_or_default()
            } else {
                vec![]
            };
            let mut cur = p.cp0;
            let mut idx = fruns.partition_point(|r| r.1 <= fa);
            while idx < fruns.len() && fruns[idx].0 < fb {
                let r = &fruns[idx];
                let s = r.0.max(fa);
                let e = r.1.min(fb);
                let c0 = p.cp0 + (s - fa) / bpc;
                let c1 = p.cp0 + (e - fa) / bpc;
                if c0 > cur {
                    out.push((cur, c0, prm_g.clone()));
                }
                if c1 > c0 {
                    let mut g = r.2.clone();
                    g.extend_from_slice(&prm_g);
                    out.push((c0, c1, g));
                }
                cur = cur.max(c1);
                idx += 1;
            }
            if cur < p.cp1 {
                out.push((cur, p.cp1, prm_g.clone()));
            }
        }
        out.sort_by_key(|r| r.0);
        self.chp_runs = out;
    }

    /// PlcBtePapx and PapxFkp ([MS-DOC] 2.9.179 PapxFkp, 2.9.180 PapxInFkp, 2.9.253 PrcData).
    fn read_papx(&mut self) {
        let mut runs = Vec::new();
        for pg in self.pages(13) {
            if pg.len() < 512 {
                continue;
            }
            let crun = pg[511] as usize;
            for i in 0..crun {
                let a = u32_at(pg, i * 4);
                let b = u32_at(pg, (i + 1) * 4);
                let off = u8_at(pg, (crun + 1) * 4 + i * 13) as usize * 2;
                if off == 0 {
                    runs.push(PapRun { a, b, istd: 0, g: vec![] });
                    continue;
                }
                let cb = u8_at(pg, off) as usize;
                let body = if cb == 0 {
                    let cb2 = u8_at(pg, off + 1) as usize;
                    slice(pg, off + 2, cb2 * 2)
                } else {
                    slice(pg, off + 1, cb * 2 - 1)
                };
                let istd = u16_at(body, 0);
                let mut g = body.get(2..).unwrap_or(&[]).to_vec();
                // sprmPHugePapx / sprmPTableProps point into the Data stream (PrcData)
                let mut extra = Vec::new();
                for (s, d) in sprms(&g) {
                    if s == 0x6646 || s == 0x646B {
                        let o = u32_at(d, 0) as usize;
                        let n = u16_at(self.data, o) as usize;
                        extra.push((s, slice(self.data, o + 2, n).to_vec()));
                    }
                }
                for (s, e) in extra {
                    if s == 0x6646 {
                        g = e;
                    } else {
                        g.extend(e);
                    }
                }
                runs.push(PapRun { a, b, istd, g });
            }
        }
        runs.sort_by_key(|r| r.a);
        self.pap_runs = runs;
    }

    fn read_refs(&mut self) {
        let (fc, l) = self.fc(2);
        self.ftn_refs = plcf(self.tbl, fc, l, 2).0.into_iter().collect();
        self.ftn_refs.pop();
        let (fc, l) = self.fc(46);
        self.end_refs = plcf(self.tbl, fc, l, 2).0.into_iter().collect();
        self.end_refs.pop();
        let (fc, l) = self.fc(4);
        self.atn_refs = plcf(self.tbl, fc, l, 30).0.into_iter().collect();
        self.atn_refs.pop();
        // bookmarks: SttbfBkmk (names), PlcfBkf (start CPs), PlcfBkl (end CPs)
        let (fc, l) = self.fc(21);
        let sb = slice(self.tbl, fc as usize, l as usize);
        if sb.len() >= 6 {
            let n = u16_at(sb, 2) as usize;
            let extra = u16_at(sb, 4) as usize;
            let mut o = 6;
            let mut names = Vec::new();
            for _ in 0..n {
                let cch = u16_at(sb, o) as usize;
                names.push(utf16_at(sb, o + 2, cch));
                o += 2 + cch * 2 + extra;
            }
            let (fk, lk) = self.fc(22);
            let (starts, bkf) = plcf(self.tbl, fk, lk, 4);
            let (fe, le) = self.fc(23);
            let (ends, _) = plcf(self.tbl, fe, le, 0);
            for i in 0..starts.len().saturating_sub(1).min(names.len()) {
                let ibkl = u16_at(bkf, i * 4) as usize;
                let (Some(&e), Some(name)) = (ends.get(ibkl), names.get(i)) else { continue };
                if name == "_GoBack" {
                    continue;
                }
                self.bookmarks.entry(starts[i]).or_default().push((true, i + 1, name.clone()));
                self.bookmarks.entry(e).or_default().push((false, i + 1, name.clone()));
            }
        }
    }

    // ------------------------------------------------------------ lookups

    fn style_id(&self) -> impl Fn(u16) -> String + '_ {
        move |i| self.stsh.id(i)
    }

    fn chp_at(&self, cp: u32) -> (u32, u32, &[u8]) {
        let i = self.chp_runs.partition_point(|r| r.1 <= cp);
        match self.chp_runs.get(i) {
            Some(r) if r.0 <= cp => (r.0, r.1, &r.2),
            Some(r) => (cp, r.0, &[]),
            None => (cp, u32::MAX, &[]),
        }
    }

    fn fc_of(&self, cp: u32) -> Option<u32> {
        let i = self.pieces.partition_point(|p| p.cp1 <= cp);
        let p = self.pieces.get(i)?;
        if p.cp0 > cp {
            return None;
        }
        Some(p.fc + (cp - p.cp0) * if p.compressed { 1 } else { 2 })
    }

    fn pap_at(&self, cp: u32) -> (u16, &[u8]) {
        let Some(fc) = self.fc_of(cp) else { return (0, &[]) };
        let i = self.pap_runs.partition_point(|r| r.b <= fc);
        match self.pap_runs.get(i) {
            Some(r) if r.a <= fc => (r.istd, &r.g),
            _ => (0, &[]),
        }
    }

    // ------------------------------------------------------------ stories

    fn paras(&self, cs: u32, ce: u32, sec_ends: &[u32]) -> Vec<ParaInfo> {
        let mut v = Vec::new();
        let ce = ce.min(self.text.len() as u32);
        let mut start = cs;
        let mut cp = cs;
        while cp < ce {
            let c = self.text[cp as usize];
            let is_term = c == 0x0D || c == 0x07 || (c == 0x0C && sec_ends.contains(&(cp + 1)));
            if is_term {
                v.push(self.para_info(start, cp, c));
                start = cp + 1;
            }
            cp += 1;
        }
        if start < ce {
            v.push(self.para_info(start, ce, 0x0D));
        }
        v
    }

    fn para_info(&self, cs: u32, term: u32, tchar: u16) -> ParaInfo {
        let (istd, g) = self.pap_at(term.min(self.text.len().saturating_sub(1) as u32));
        let mut pap = Pap { istd, ..Default::default() };
        apply_pap(&mut pap, g);
        if pap.in_table && pap.itap == 0 {
            pap.itap = 1;
        }
        let g_mark = self.chp_at(term).2.to_vec();
        let row_end = pap.ttp || pap.inner_ttp;
        let cell_end = !row_end && pap.itap > 0 && (tchar == 0x07 || pap.inner_cell);
        ParaInfo { cs, term, pap, g_mark, cell_end, row_end }
    }

    fn story(&self, st: &mut St, kind: Kind, cs: u32, ce: u32, secs: &[(u32, String)]) -> String {
        let ends: Vec<u32> = secs.iter().map(|s| s.0).collect();
        let paras = self.paras(cs, ce, &ends);
        let mut i = 0;
        let mut out = String::new();
        self.emit(st, kind, &paras, &mut i, 0, &mut out, secs);
        if out.is_empty() {
            out.push_str("<w:p/>");
        }
        out
    }

    /// 0 = end of cell, 1 = end of row, 2 = end of text
    #[allow(clippy::too_many_arguments)]
    fn emit(&self, st: &mut St, kind: Kind, paras: &[ParaInfo], i: &mut usize, depth: u32, out: &mut String, secs: &[(u32, String)]) -> u8 {
        while *i < paras.len() {
            let p = &paras[*i];
            if p.pap.itap < depth {
                return 2;
            }
            if p.pap.itap == depth {
                if depth > 0 && p.row_end {
                    return 1;
                }
                // the paragraph with the cell mark is the last of its cell
                let sect = secs.iter().take(secs.len().saturating_sub(1)).find(|s| s.0 == p.term + 1).map(|s| s.1.as_str());
                out.push_str(&self.para_xml(st, kind, p, sect));
                *i += 1;
                if depth > 0 && p.cell_end {
                    return 0;
                }
            } else {
                let t = self.table_xml(st, kind, paras, i, depth + 1, secs);
                out.push_str(&t);
            }
        }
        2
    }

    fn table_xml(&self, st: &mut St, kind: Kind, paras: &[ParaInfo], i: &mut usize, depth: u32, secs: &[(u32, String)]) -> String {
        let mut rows: Vec<(Tap, Vec<String>)> = Vec::new();
        'rows: loop {
            let mut cells = Vec::new();
            loop {
                let mut c = String::new();
                let r = self.emit(st, kind, paras, i, depth, &mut c, secs);
                match r {
                    0 => cells.push(c),
                    1 => {
                        // the row-end mark carries the row's table properties
                        let p = &paras[*i];
                        let mut tap = Tap::default();
                        let (_, g) = self.pap_at(p.term.min(self.text.len().saturating_sub(1) as u32));
                        apply_tap(&mut tap, g);
                        *i += 1;
                        rows.push((tap, cells));
                        break;
                    }
                    _ => break 'rows,
                }
            }
            match paras.get(*i) {
                Some(p) if p.pap.itap >= depth => {
                    if p.pap.itap > depth {
                        // content before the next row of this table is not expected: stop
                        break;
                    }
                }
                _ => break,
            }
        }
        self.render_table(&rows)
    }

    fn render_table(&self, rows: &[(Tap, Vec<String>)]) -> String {
        // The grid: every column edge any row has
        let mut grid: Vec<i32> = Vec::new();
        for (t, _) in rows {
            for &c in &t.centers {
                grid.push(c as i32);
            }
        }
        grid.sort();
        grid.dedup();
        // merge edges closer than 3 twips (rounding differences between rows)
        let mut g2: Vec<i32> = Vec::new();
        for e in grid {
            if g2.last().map_or(true, |&l| e - l > 2) {
                g2.push(e);
            }
        }
        let grid = g2;
        let idx = |x: i32| grid.iter().position(|&g| (g - x).abs() <= 2).unwrap_or(0);
        let t0 = &rows[0].0;
        let gap = t0.gap_half.unwrap_or(108) as i32;
        let left = grid.first().copied().unwrap_or(0);
        let mut o = String::from("<w:tbl><w:tblPr>");
        if let Some(i) = t0.istd {
            if (i as usize) < self.stsh.styles.len() && i != 0 {
                o += &format!("<w:tblStyle w:val=\"{}\"/>", self.stsh.id(i));
            }
        }
        let total = grid.last().copied().unwrap_or(0) - left;
        o += &format!("<w:tblW w:w=\"{total}\" w:type=\"dxa\"/>");
        if let Some(j) = t0.jc {
            o += &format!("<w:jc w:val=\"{}\"/>", ["left", "center", "right"].get(j as usize).copied().unwrap_or("left"));
        }
        o += &format!("<w:tblInd w:w=\"{}\" w:type=\"dxa\"/>", left + gap);
        if t0.borders.iter().any(|b| b.is_some()) {
            o += "<w:tblBorders>";
            for (k, tag) in ["top", "left", "bottom", "right", "insideH", "insideV"].iter().enumerate() {
                if let Some(b) = &t0.borders[k] {
                    o += &brc_xml(tag, b);
                }
            }
            o += "</w:tblBorders>";
        }
        if t0.autofit != Some(true) {
            o += "<w:tblLayout w:type=\"fixed\"/>";
        }
        o += &format!(
            "<w:tblCellMar><w:top w:w=\"{}\" w:type=\"dxa\"/><w:left w:w=\"{}\" w:type=\"dxa\"/><w:bottom w:w=\"{}\" w:type=\"dxa\"/><w:right w:w=\"{}\" w:type=\"dxa\"/></w:tblCellMar>",
            t0.pad[0].unwrap_or(0),
            t0.pad[1].unwrap_or(108),
            t0.pad[2].unwrap_or(0),
            t0.pad[3].unwrap_or(108)
        );
        o += "</w:tblPr><w:tblGrid>";
        for w in grid.windows(2) {
            o += &format!("<w:gridCol w:w=\"{}\"/>", w[1] - w[0]);
        }
        o += "</w:tblGrid>";
        for (tap, cells) in rows {
            o += "<w:tr><w:trPr>";
            if tap.cant_split {
                o += "<w:cantSplit/>";
            }
            if tap.header {
                o += "<w:tblHeader/>";
            }
            if let Some(h) = tap.height {
                if h > 0 {
                    o += &format!("<w:trHeight w:val=\"{h}\" w:hRule=\"atLeast\"/>");
                } else if h < 0 {
                    o += &format!("<w:trHeight w:val=\"{}\" w:hRule=\"exact\"/>", -(h as i32));
                }
            }
            o += "</w:trPr>";
            // a row that starts right of the first column edge
            if let Some(&c0) = tap.centers.first() {
                let skip = idx(c0 as i32);
                if skip > 0 {
                    // leading grid columns not used by this row
                    o = o.replace("<w:trPr>", "<w:trPr>").to_string();
                    let gb = format!("<w:gridBefore w:val=\"{skip}\"/>");
                    // gridBefore belongs in trPr: insert before its closing tag
                    let at = o.rfind("</w:trPr>").unwrap();
                    o.insert_str(at, &gb);
                }
            }
            let n = cells.len().min(tap.cells.len().max(cells.len()));
            let mut ci = 0;
            while ci < n {
                let tc = tap.cells.get(ci).cloned().unwrap_or_default();
                let l = tap.centers.get(ci).copied().unwrap_or(0) as i32;
                let mut r = tap.centers.get(ci + 1).copied().map(|x| x as i32).unwrap_or(l + 1000);
                let mut body = cells[ci].clone();
                let mut last = ci;
                if tc.first_merged() {
                    while let Some(nx) = tap.cells.get(last + 1) {
                        if !nx.merged() {
                            break;
                        }
                        last += 1;
                        r = tap.centers.get(last + 1).copied().map(|x| x as i32).unwrap_or(r);
                        if body.replace("<w:p/>", "").is_empty() {
                            body = cells[last].clone();
                        }
                    }
                }
                let span = idx(r).saturating_sub(idx(l)).max(1);
                o += "<w:tc><w:tcPr>";
                o += &format!("<w:tcW w:w=\"{}\" w:type=\"dxa\"/>", r - l);
                if span > 1 {
                    o += &format!("<w:gridSpan w:val=\"{span}\"/>");
                }
                if tc.vert_restart() {
                    o += "<w:vMerge w:val=\"restart\"/>";
                } else if tc.vert_merge() {
                    o += "<w:vMerge/>";
                }
                if tc.brc.iter().any(|b| b.is_some()) {
                    o += "<w:tcBorders>";
                    for (k, tag) in ["top", "left", "bottom", "right"].iter().enumerate() {
                        if let Some(b) = &tc.brc[k] {
                            o += &brc_xml(tag, b);
                        }
                    }
                    o += "</w:tcBorders>";
                }
                if let Some(s) = &tc.shd {
                    o += &shd_xml(s);
                }
                if tc.no_wrap {
                    o += "<w:noWrap/>";
                }
                match tc.text_flow {
                    1 | 3 => o += "<w:textDirection w:val=\"tbRl\"/>",
                    2 | 4 => o += "<w:textDirection w:val=\"btLr\"/>",
                    _ => {}
                }
                if let Some(v) = tc.valign {
                    o += &format!("<w:vAlign w:val=\"{}\"/>", ["top", "center", "bottom"].get(v as usize).copied().unwrap_or("top"));
                }
                o += "</w:tcPr>";
                if body.is_empty() {
                    body.push_str("<w:p/>");
                }
                o += &body;
                o += "</w:tc>";
                ci = last + 1;
            }
            o += "</w:tr>";
        }
        o += "</w:tbl>";
        o
    }

    fn para_xml(&self, st: &mut St, kind: Kind, p: &ParaInfo, sect: Option<&str>) -> String {
        let sid = self.style_id();
        let num = match p.pap.ilfo {
            Some(l) if l > 0 => Some((l as u32, p.pap.ilvl.unwrap_or(0).min(8))),
            Some(l) if l < -1 && l != -2047 => Some(((-(l as i32)) as u32, p.pap.ilvl.unwrap_or(0).min(8))),
            Some(_) => Some((0, 0)),
            None => None,
        };
        let num = num.filter(|n| !self.blank_levels.contains(n));
        let mut o = String::from("<w:p><w:pPr>");
        o += &p.pap.xml(num, &sid, p.pap.istd != 0);
        // the paragraph mark's own formatting
        let cstyle = sprms(&p.g_mark).iter().rev().find(|s| s.0 == 0x4A30).map(|s| u16_at(s.1, 0));
        let base = self.stsh.base_toggles(p.pap.istd, cstyle);
        let mut mark = Chp::default();
        apply_chp(&mut mark, &p.g_mark, &base);
        let mr = mark.xml(&self.fonts, &sid);
        if !mr.is_empty() {
            o += &format!("<w:rPr>{mr}</w:rPr>");
        }
        if let Some(s) = sect {
            o += &format!("<w:sectPr>{s}</w:sectPr>");
        }
        o += "</w:pPr>";
        o += &self.runs_xml(st, kind, p.cs, p.term, p.pap.istd);
        o += "</w:p>";
        o
    }

    fn runs_xml(&self, st: &mut St, kind: Kind, cs: u32, ce: u32, pstyle: u16) -> String {
        let mut out = String::new();
        let sid = self.style_id();
        let mut cp = cs;
        let ce = ce.min(self.text.len() as u32);
        st.call += 1;
        let call = st.call;
        while cp < ce {
            let (_, r1, g) = self.chp_at(cp);
            let end = r1.min(ce);
            let cstyle = sprms(g).iter().rev().find(|s| s.0 == 0x4A30).map(|s| u16_at(s.1, 0));
            let base = self.stsh.base_toggles(pstyle, cstyle);
            let mut chp = Chp::default();
            apply_chp(&mut chp, g, &base);
            if std::env::var_os("WORD97_DEBUG").is_some() {
                eprintln!("cp {cp}..{end}: {:?}", sprms(g).iter().map(|(s, d)| format!("{s:04X}:{d:02X?}")).collect::<Vec<_>>());
            }
            let rpr_inner = chp.xml(&self.fonts, &sid);
            let rpr = if rpr_inner.is_empty() { String::new() } else { format!("<w:rPr>{rpr_inner}</w:rPr>") };
            let mut rb = RunBuf { rpr: &rpr, inner: String::new(), text: vec![], instr: false };
            while cp < end {
                if let Some(evs) = self.bookmarks.get(&cp) {
                    if kind == Kind::Main {
                        rb.finish(&mut out);
                        for (start, id, name) in evs {
                            if *start {
                                out += &format!("<w:bookmarkStart w:id=\"{id}\" w:name=\"{}\"/>", esc(name));
                            } else {
                                out += &format!("<w:bookmarkEnd w:id=\"{id}\"/>");
                            }
                        }
                    }
                }
                let c = self.text[cp as usize];
                match c {
                    0x13 => {
                        rb.finish(&mut out);
                        st.fields.push(FieldSt { instr: true, out_pos: out.len(), call, code: vec![], rpr: rpr.clone() });
                        out += &format!("<w:r>{rpr}<w:fldChar w:fldCharType=\"begin\"/></w:r>");
                    }
                    0x14 => {
                        rb.finish(&mut out);
                        if let Some(l) = st.fields.last_mut() {
                            l.instr = false;
                        }
                        out += &format!("<w:r>{rpr}<w:fldChar w:fldCharType=\"separate\"/></w:r>");
                    }
                    0x15 => {
                        rb.finish(&mut out);
                        let f = st.fields.pop();
                        // An EQ field that draws a ruby (furigana) becomes a ruby element
                        let ruby = f.as_ref().filter(|f| f.call == call).and_then(|f| eq_ruby(&String::from_utf16_lossy(&f.code)).map(|r| (f.out_pos, f.rpr.clone(), r)));
                        let link = f.as_ref().filter(|f| f.call == call && kind == Kind::Main).and_then(|f| hyperlink(&String::from_utf16_lossy(&f.code)).map(|h| (f.out_pos, h)));
                        let sep = "<w:fldChar w:fldCharType=\"separate\"/></w:r>";
                        let link = link.filter(|(pos, _)| {
                            let seg = &out[*pos..];
                            seg.matches("fldCharType=\"begin\"").count() == 1 && seg.matches(sep).count() == 1
                        });
                        if let Some((pos, (url, anchor))) = link {
                            let seg = out[pos..].to_string();
                            let result = seg[seg.find(sep).unwrap() + sep.len()..].to_string();
                            out.truncate(pos);
                            let mut attrs = String::new();
                            if !url.is_empty() {
                                st.next_rel += 1;
                                let rid = format!("rIdLnk{}", st.next_rel);
                                st.links.push((rid.clone(), url));
                                attrs += &format!(" r:id=\"{rid}\"");
                            }
                            if !anchor.is_empty() {
                                attrs += &format!(" w:anchor=\"{}\"", esc(&anchor));
                            }
                            out += &format!("<w:hyperlink{attrs}>{result}</w:hyperlink>");
                        } else if let Some((pos, frpr, (rt, base))) = ruby {
                            out.truncate(pos);
                            out += &format!(
                                "<w:ruby><w:rubyPr><w:rubyAlign w:val=\"distributeSpace\"/></w:rubyPr><w:rt><w:r>{frpr}<w:t>{}</w:t></w:r></w:rt><w:rubyBase><w:r>{frpr}<w:t>{}</w:t></w:r></w:rubyBase></w:ruby>",
                                esc(&rt),
                                esc(&base)
                            );
                        } else {
                            out += &format!("<w:r>{rpr}<w:fldChar w:fldCharType=\"end\"/></w:r>");
                        }
                    }
                    0x09 => rb.elem("<w:tab/>"),
                    0x0B => rb.elem("<w:br/>"),
                    0x0C => rb.elem("<w:br w:type=\"page\"/>"),
                    0x0E => rb.elem("<w:br w:type=\"column\"/>"),
                    0x1E => rb.elem("<w:noBreakHyphen/>"),
                    0x1F => rb.elem("<w:softHyphen/>"),
                    0x01 if chp.spec && !chp.data => {
                        if let Some(l) = chp.pic_loc {
                            match self.picture(st, l) {
                                Some(x) => rb.elem(&x),
                                None => {}
                            }
                        }
                    }
                    0x08 if chp.spec => st.note("drawing or text box (anchored shape)"),
                    0x02 if chp.spec => match kind {
                        Kind::Footnote => rb.elem("<w:footnoteRef/>"),
                        Kind::Endnote => rb.elem("<w:endnoteRef/>"),
                        _ => {
                            if let Some(i) = self.ftn_refs.iter().position(|&c| c == cp) {
                                rb.elem(&format!("<w:footnoteReference w:id=\"{}\"/>", i + 1));
                            } else if let Some(i) = self.end_refs.iter().position(|&c| c == cp) {
                                rb.elem(&format!("<w:endnoteReference w:id=\"{}\"/>", i + 1));
                            }
                        }
                    },
                    0x05 if chp.spec => {
                        if kind == Kind::Comment {
                            rb.elem("<w:annotationRef/>");
                        } else if let Some(i) = self.atn_refs.iter().position(|&c| c == cp) {
                            rb.elem(&format!("<w:commentReference w:id=\"{}\"/>", i + 1));
                        }
                    }
                    0x28 if chp.spec && chp.symbol.is_some() => {
                        let (f, ch) = chp.symbol.unwrap();
                        let name = self.fonts.get(f as usize).cloned().unwrap_or_default();
                        rb.elem(&format!("<w:sym w:font=\"{}\" w:char=\"{:04X}\"/>", esc(&name), ch));
                    }
                    c if c < 0x20 => {}
                    c => {
                        let ins = st.fields.last().map_or(false, |f| f.instr);
                        rb.set_instr(ins);
                        rb.text.push(c);
                        if ins {
                            if let Some(f) = st.fields.last_mut() {
                                f.code.push(c);
                            }
                        }
                    }
                }
                cp += 1;
            }
            rb.finish(&mut out);
        }
        // bookmark ends at the paragraph mark
        if kind == Kind::Main {
            if let Some(evs) = self.bookmarks.get(&ce) {
                for (start, id, name) in evs {
                    if *start {
                        out += &format!("<w:bookmarkStart w:id=\"{id}\" w:name=\"{}\"/>", esc(name));
                    } else {
                        out += &format!("<w:bookmarkEnd w:id=\"{id}\"/>");
                    }
                }
            }
        }
        out
    }

    fn picture(&self, st: &mut St, loc: i32) -> Option<String> {
        if loc < 0 {
            return None;
        }
        match pic::read_pic(self.data, loc as usize, self.wd) {
            Ok(p) => {
                st.next_rel += 1;
                let rid = format!("rIdImg{}", st.next_rel);
                let name = format!("media/image{}.{}", st.next_rel, p.ext);
                st.media.push((format!("word/{name}"), p.bytes));
                st.rels.push((rid.clone(), format!("{REL}image"), name));
                st.next_shape += 1;
                let (cx, cy) = (p.cx.max(1), p.cy.max(1));
                let id = st.next_shape;
                Some(format!(
                    "<w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\"><wp:extent cx=\"{cx}\" cy=\"{cy}\"/><wp:docPr id=\"{id}\" name=\"Picture {id}\"/><a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:pic><pic:nvPicPr><pic:cNvPr id=\"{id}\" name=\"Picture {id}\"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed=\"{rid}\"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing>"
                ))
            }
            Err(e) => {
                st.note(&e);
                None
            }
        }
    }

    // ------------------------------------------------------------ parts

    fn styles_xml(&self) -> String {
        let sid = self.style_id();
        let f = |i: u16| self.fonts.get(i as usize).map(|s| esc(s)).unwrap_or_default();
        let d = self.stsh.default_ftc;
        let mut o = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><w:styles xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">");
        o += &format!(
            "<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii=\"{}\" w:hAnsi=\"{}\" w:eastAsia=\"{}\" w:cs=\"{}\"/><w:sz w:val=\"20\"/><w:szCs w:val=\"20\"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after=\"0\" w:line=\"240\" w:lineRule=\"auto\"/></w:pPr></w:pPrDefault></w:docDefaults>",
            f(d[0]), f(d[2]), f(d[1]), f(d[3])
        );
        for s in self.stsh.styles.iter().flatten() {
            let ty = match s.sgc {
                1 => "paragraph",
                2 => "character",
                3 => "table",
                4 => "numbering",
                _ => continue,
            };
            let default = match s.sgc {
                1 => s.istd == 0,
                2 => s.sti == 65,
                3 => s.sti == 105,
                _ => s.sti == 107,
            };
            o += &format!("<w:style w:type=\"{ty}\"{} w:styleId=\"{}\">", if default { " w:default=\"1\"" } else { "" }, style_id(s));
            let name = if s.name.is_empty() { style_id(s) } else { s.name.clone() };
            o += &format!("<w:name w:val=\"{}\"/>", esc(&name));
            if s.base != 0x0FFF && s.base != s.istd && (s.base as usize) < self.stsh.styles.len() && self.stsh.styles[s.base as usize].is_some() {
                o += &format!("<w:basedOn w:val=\"{}\"/>", sid(s.base));
            }
            if s.next != 0x0FFF && s.sgc == 1 && (s.next as usize) < self.stsh.styles.len() && self.stsh.styles[s.next as usize].is_some() {
                o += &format!("<w:next w:val=\"{}\"/>", sid(s.next));
            }
            o += "<w:qFormat/>";
            if s.sgc == 1 || s.sgc == 3 {
                let num = match s.pap.ilfo {
                    Some(l) if l > 0 => Some((l as u32, s.pap.ilvl.unwrap_or(0).min(8))),
                    _ => None,
                };
                let ppr = s.pap.xml(num, &sid, false);
                if !ppr.is_empty() {
                    o += &format!("<w:pPr>{ppr}</w:pPr>");
                }
            }
            let rpr = s.chp.xml(&self.fonts, &sid);
            if !rpr.is_empty() {
                o += &format!("<w:rPr>{rpr}</w:rPr>");
            }
            if let Some(t) = &s.tap {
                if t.borders.iter().any(|b| b.is_some()) {
                    o += "<w:tblPr><w:tblBorders>";
                    for (k, tag) in ["top", "left", "bottom", "right", "insideH", "insideV"].iter().enumerate() {
                        if let Some(b) = &t.borders[k] {
                            o += &brc_xml(tag, b);
                        }
                    }
                    o += "</w:tblBorders></w:tblPr>";
                }
            }
            o += "</w:style>";
        }
        o += "</w:styles>";
        o
    }

    /// Sections: (end cp, Sep) from PlcfSed ([MS-DOC] 2.8.? PlcfSed, 2.9.255 Sed, 2.9.256 Sepx).
    fn sections(&self) -> Vec<(u32, Sep)> {
        let (fc, lcb) = self.fc(6);
        let (cps, sed) = plcf(self.tbl, fc, lcb, 12);
        let mut v = Vec::new();
        for i in 0..cps.len().saturating_sub(1) {
            let off = i32_at(sed, i * 12 + 2);
            let mut sep = Sep::default();
            if off != -1 {
                let cb = i16_at(self.wd, off as usize).max(0) as usize;
                apply_sep(&mut sep, slice(self.wd, off as usize + 2, cb));
            }
            v.push((cps[i + 1], sep));
        }
        if v.is_empty() {
            v.push((self.ccp[0], Sep::default()));
        }
        v
    }

    pub fn build(&mut self) -> Result<(Vec<(String, Vec<u8>)>, Vec<(String, usize)>), String> {
        let mut st = St::default();
        let sects = self.sections();
        let (numbering, blank) = {
            let sid = self.style_id();
            let (lf, ll) = self.fc(73);
            let (ff, fl) = self.fc(74);
            lists::numbering_xml(self.tbl, (lf, ll), (ff, fl), &self.fonts, &sid)
        };
        self.blank_levels = blank;
        let hdd_start = self.ccp[0] + self.ccp[1];
        let (hfc, hl) = self.fc(11);
        let (hcps, _) = plcf(self.tbl, hfc, hl, 0);
        let facing = u8_at(self.tbl, self.fc(31).0 as usize) & 1 != 0;
        let mut parts: Vec<(String, Vec<u8>)> = Vec::new();
        let mut doc_rels: Vec<(String, String, String)> = Vec::new();

        // headers and footers, per section. A section whose own story is empty uses the one of
        // the section before it, so each section names what it shows
        let mut sec_xml: Vec<(u32, String)> = Vec::new();
        let mut nhf = 0;
        let kinds = [(false, "even"), (false, "default"), (true, "even"), (true, "default"), (false, "first"), (true, "first")];
        let mut last_ref: [Option<String>; 6] = Default::default();
        for (k, (end, sep)) in sects.iter().enumerate() {
            let mut refs = String::new();
            for (j, (is_footer, ty)) in kinds.iter().enumerate() {
                let si = 6 + 6 * k + j;
                let (Some(&a), Some(&b)) = (hcps.get(si), hcps.get(si + 1)) else { continue };
                if *ty == "even" && !facing {
                    continue;
                }
                if *ty == "first" && !sep.title_pg {
                    continue;
                }
                if b > a {
                    nhf += 1;
                    let tag = if *is_footer { "ftr" } else { "hdr" };
                    let body = self.story(&mut st, Kind::HeaderFooter, hdd_start + a, hdd_start + b, &[]);
                    let name = format!("{}{}.xml", if *is_footer { "footer" } else { "header" }, nhf);
                    parts.push((format!("word/{name}"), format!("{}<w:{tag} {NS}>{body}</w:{tag}>", XML_DECL).into_bytes()));
                    let rid = format!("rIdHf{nhf}");
                    doc_rels.push((rid.clone(), format!("{REL}{}", if *is_footer { "footer" } else { "header" }), name));
                    last_ref[j] = Some(rid);
                }
                if let Some(rid) = &last_ref[j] {
                    refs += &format!("<w:{}Reference w:type=\"{ty}\" r:id=\"{rid}\"/>", if *is_footer { "footer" } else { "header" });
                }
            }
            sec_xml.push((*end, format!("{refs}{}", sep.xml())));
        }
        if std::env::var_os("WORD97_DEBUG").is_some() {
            eprintln!("hdd cps {hcps:?} start {hdd_start} ccp {:?}", self.ccp);
            for w in hcps.windows(2) {
                let (a, b) = (hdd_start + w[0], hdd_start + w[1]);
                eprintln!("  story {a}..{b}: {:?}", String::from_utf16_lossy(&self.text[a.min(self.text.len() as u32) as usize..b.min(self.text.len() as u32) as usize]));
            }
        }
        // main text
        let body = self.story(&mut st, Kind::Main, 0, self.ccp[0], &sec_xml);
        let last = sec_xml.last().map(|s| s.1.clone()).unwrap_or_default();
        let document = format!("{XML_DECL}<w:document {NS}><w:body>{body}<w:sectPr>{last}</w:sectPr></w:body></w:document>");

        // footnotes and endnotes
        let note_part = |me: &Self, st: &mut St, endnote: bool| -> Option<String> {
            let (fc, l, refs) = if endnote { (me.fc(47).0, me.fc(47).1, me.end_refs.len()) } else { (me.fc(3).0, me.fc(3).1, me.ftn_refs.len()) };
            if refs == 0 {
                return None;
            }
            let (cps, _) = plcf(me.tbl, fc, l, 0);
            let base = if endnote { me.ccp[0] + me.ccp[1] + me.ccp[2] + me.ccp[3] } else { me.ccp[0] };
            let tag = if endnote { "endnote" } else { "footnote" };
            let mut o = format!("{XML_DECL}<w:{tag}s {NS}>");
            for i in 0..refs {
                let (Some(&a), Some(&b)) = (cps.get(i), cps.get(i + 1)) else { break };
                let kind = if endnote { Kind::Endnote } else { Kind::Footnote };
                let body = me.story(st, kind, base + a, base + b, &[]);
                o += &format!("<w:{tag} w:id=\"{}\">{body}</w:{tag}>", i + 1);
            }
            o += &format!("</w:{tag}s>");
            Some(o)
        };
        let ftn = note_part(self, &mut st, false);
        let edn = note_part(self, &mut st, true);

        // comments
        let mut comments = None;
        if !self.atn_refs.is_empty() {
            let (fc, l) = self.fc(4);
            let (_, atrd) = plcf(self.tbl, fc, l, 30);
            let (tf, tl) = self.fc(5);
            let (tcps, _) = plcf(self.tbl, tf, tl, 0);
            // authors: GrpXstAtnOwners, a run of Xst
            let (gf, gl) = self.fc(36);
            let g = slice(self.tbl, gf as usize, gl as usize);
            let mut authors = Vec::new();
            let mut o = 0;
            while o + 2 <= g.len() {
                let cch = u16_at(g, o) as usize;
                authors.push(utf16_at(g, o + 2, cch));
                o += 2 + cch * 2;
            }
            let base = self.ccp[0] + self.ccp[1] + self.ccp[2];
            let mut x = format!("{XML_DECL}<w:comments {NS}>");
            for i in 0..self.atn_refs.len() {
                let (Some(&a), Some(&b)) = (tcps.get(i), tcps.get(i + 1)) else { break };
                let ib = i16_at(atrd, i * 30 + 20).max(0) as usize;
                let cch = (u16_at(atrd, i * 30) as usize).min(9);
                let initials = utf16_at(atrd, i * 30 + 2, cch);
                let author = authors.get(ib).cloned().unwrap_or_default();
                let body = self.story(&mut st, Kind::Comment, base + a, base + b, &[]);
                x += &format!("<w:comment w:id=\"{}\" w:author=\"{}\" w:initials=\"{}\">{body}</w:comment>", i + 1, esc(&author), esc(&initials));
            }
            x += "</w:comments>";
            comments = Some(x);
        }
        if self.ccp[5] > 0 || self.ccp[6] > 0 {
            st.note("text box");
        }

        // settings: default tab stop, even and odd headers
        let dop = slice(self.tbl, self.fc(31).0 as usize, self.fc(31).1 as usize);
        let dxa_tab = if dop.len() >= 4 { u16_at(dop, 2) } else { 720 };
        let settings = format!(
            "{XML_DECL}<w:settings {NS}>{}<w:defaultTabStop w:val=\"{}\"/></w:settings>",
            if facing { "<w:evenAndOddHeaders/>" } else { "" },
            if dxa_tab == 0 { 720 } else { dxa_tab }
        );

        // package
        let ct_over = |p: &str, t: &str| format!("<Override PartName=\"/word/{p}\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.{t}+xml\"/>");
        let mut ct = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Default Extension=\"png\" ContentType=\"image/png\"/><Default Extension=\"jpeg\" ContentType=\"image/jpeg\"/><Default Extension=\"tiff\" ContentType=\"image/tiff\"/>");
        ct += &ct_over("document.xml", "document.main");
        ct += &ct_over("styles.xml", "styles");
        ct += &ct_over("settings.xml", "settings");
        doc_rels.push(("rIdSty".into(), format!("{REL}styles"), "styles.xml".into()));
        doc_rels.push(("rIdSet".into(), format!("{REL}settings"), "settings.xml".into()));
        if !numbering.is_empty() {
            ct += &ct_over("numbering.xml", "numbering");
            doc_rels.push(("rIdNum".into(), format!("{REL}numbering"), "numbering.xml".into()));
            parts.push(("word/numbering.xml".into(), numbering.into_bytes()));
        }
        if let Some(x) = ftn {
            ct += &ct_over("footnotes.xml", "footnotes");
            doc_rels.push(("rIdFtn".into(), format!("{REL}footnotes"), "footnotes.xml".into()));
            parts.push(("word/footnotes.xml".into(), x.into_bytes()));
        }
        if let Some(x) = edn {
            ct += &ct_over("endnotes.xml", "endnotes");
            doc_rels.push(("rIdEdn".into(), format!("{REL}endnotes"), "endnotes.xml".into()));
            parts.push(("word/endnotes.xml".into(), x.into_bytes()));
        }
        if let Some(x) = comments {
            ct += &ct_over("comments.xml", "comments");
            doc_rels.push(("rIdCmt".into(), format!("{REL}comments"), "comments.xml".into()));
            parts.push(("word/comments.xml".into(), x.into_bytes()));
        }
        for (name, _) in parts.iter().filter(|p| p.0.starts_with("word/header") || p.0.starts_with("word/footer")) {
            let n = &name[5..];
            ct += &ct_over(n, if n.starts_with("header") { "header" } else { "footer" });
        }
        ct += "</Types>";
        doc_rels.extend(st.rels.iter().cloned());
        let links: Vec<(String, String)> = st.links.clone();
        let mut rels = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">");
        for (id, ty, target) in &doc_rels {
            rels += &format!("<Relationship Id=\"{id}\" Type=\"{ty}\" Target=\"{target}\"/>");
        }
        for (id, url) in &links {
            rels += &format!("<Relationship Id=\"{id}\" Type=\"{REL}hyperlink\" Target=\"{}\" TargetMode=\"External\"/>", esc(url));
        }
        rels += "</Relationships>";
        let root = format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"{REL}officeDocument\" Target=\"word/document.xml\"/></Relationships>");
        parts.push(("[Content_Types].xml".into(), ct.into_bytes()));
        parts.push(("_rels/.rels".into(), root.into_bytes()));
        parts.push(("word/_rels/document.xml.rels".into(), rels.into_bytes()));
        parts.push(("word/document.xml".into(), document.into_bytes()));
        parts.push(("word/styles.xml".into(), self.styles_xml().into_bytes()));
        parts.push(("word/settings.xml".into(), settings.into_bytes()));
        for (n, b) in st.media.drain(..) {
            parts.push((n, b));
        }
        let notes = st.notes.into_iter().collect();
        Ok((parts, notes))
    }
}

const XML_DECL: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>";
const NS: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"";

/// Collects the content of one run: text, instruction text and elements.
struct RunBuf<'a> {
    rpr: &'a str,
    inner: String,
    text: Vec<u16>,
    instr: bool,
}
impl RunBuf<'_> {
    fn flush_text(&mut self) {
        if !self.text.is_empty() {
            let tag = if self.instr { "instrText" } else { "t" };
            let s = String::from_utf16_lossy(&self.text);
            self.inner += &format!("<w:{tag} xml:space=\"preserve\">{}</w:{tag}>", esc(&s));
            self.text.clear();
        }
    }
    fn set_instr(&mut self, v: bool) {
        if self.instr != v {
            self.flush_text();
            self.instr = v;
        }
    }
    fn elem(&mut self, x: &str) {
        self.flush_text();
        self.inner += x;
    }
    fn finish(&mut self, out: &mut String) {
        self.flush_text();
        if !self.inner.is_empty() {
            *out += &format!("<w:r>{}{}</w:r>", self.rpr, self.inner);
            self.inner.clear();
        }
    }
}

/// The reading and the base text of an `EQ \o\ad(\s\up N(reading),base)` field, which is how
/// Word 97-2003 stores furigana.
fn eq_ruby(code: &str) -> Option<(String, String)> {
    let c = code.trim_start();
    if !c.starts_with("EQ") {
        return None;
    }
    let i = c.find("\\up")?;
    let rest = &c[i + 3..];
    let open = rest.find('(')?;
    let rest = &rest[open + 1..];
    let close = rest.find(')')?;
    let rt = &rest[..close];
    let after = rest[close + 1..].strip_prefix(',')?;
    let base = after.rfind(')').map(|e| &after[..e]).unwrap_or(after);
    Some((rt.to_string(), base.to_string()))
}

/// The target and the bookmark of a `HYPERLINK "url" \l "anchor"` field code.
fn hyperlink(code: &str) -> Option<(String, String)> {
    let c = code.trim_start();
    let rest = c.strip_prefix("HYPERLINK")?;
    let mut url = String::new();
    let mut anchor = String::new();
    let mut it = rest.trim().chars().peekable();
    let mut next_is_anchor = false;
    while let Some(ch) = it.next() {
        match ch {
            '"' => {
                let mut v = String::new();
                for c2 in it.by_ref() {
                    if c2 == '"' {
                        break;
                    }
                    v.push(c2);
                }
                if next_is_anchor {
                    anchor = v;
                    next_is_anchor = false;
                } else if url.is_empty() {
                    url = v;
                }
            }
            '\\' => {
                if it.peek() == Some(&'l') {
                    next_is_anchor = true;
                }
            }
            _ => {}
        }
    }
    if url.is_empty() && anchor.is_empty() {
        return None;
    }
    Some((url, anchor))
}

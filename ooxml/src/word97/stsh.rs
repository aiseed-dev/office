//! The stylesheet ([MS-DOC] 2.9.271 STSH, 2.9.272 STSHI, 2.9.274 STD) and the font table
//! (2.9.273 SttbfFfn, 2.9.108 Ffn).

use super::bin::*;
use super::props::*;

#[derive(Clone, Debug, Default)]
pub struct Style {
    pub istd: u16,
    pub sti: u16,
    /// 1 paragraph, 2 character, 3 table, 4 numbering
    pub sgc: u8,
    pub base: u16,
    pub next: u16,
    pub name: String,
    pub pap: Pap,
    pub chp: Chp,
    pub tap: Option<Tap>,
    /// Effective toggle values (bold, italic, ...) once the base styles are applied
    pub tg: [bool; 13],
    pub papx: Vec<u8>,
    pub chpx: Vec<u8>,
}

#[derive(Default)]
pub struct Stsh {
    pub styles: Vec<Option<Style>>,
    /// ftcAsci, ftcFE, ftcOther, ftcBi of the default character properties (STSHI)
    pub default_ftc: [u16; 4],
}

/// The font names of SttbfFfn, by index.
pub fn read_fonts(t: &[u8], fc: u32, lcb: u32) -> Vec<String> {
    let d = slice(t, fc as usize, lcb as usize);
    if d.len() < 4 {
        return vec![];
    }
    let n = u16_at(d, 0) as usize;
    let mut o = 4 + u16_at(d, 2) as usize;
    let mut v = Vec::new();
    for _ in 0..n {
        if o >= d.len() {
            break;
        }
        let cb = u8_at(d, o) as usize + 1;
        // FFN: cbFfnM1, flags, wWeight, chs, ixchSzAlt, panose(10), fs(24), then xszFfn
        let name_off = o + 1 + 1 + 2 + 1 + 1 + 10 + 24;
        let mut name = String::new();
        let mut p = name_off;
        let end = (o + cb).min(d.len());
        let mut u = Vec::new();
        while p + 2 <= end {
            let c = u16_at(d, p);
            if c == 0 {
                break;
            }
            u.push(c);
            p += 2;
        }
        name.push_str(&String::from_utf16_lossy(&u));
        v.push(name);
        o += cb;
    }
    v
}

/// The style id used in the generated styles.xml and in `w:pStyle`.
pub fn style_id(s: &Style) -> String {
    // Fixed identities ([MS-DOC] 2.9.272, stiNormal ...). Only the ones that are certain
    match s.sti {
        0 => "Normal".into(),
        1..=9 => format!("Heading{}", s.sti),
        29 => "FootnoteText".into(),
        31 => "Header".into(),
        32 => "Footer".into(),
        34 => "Caption".into(),
        38 => "FootnoteReference".into(),
        62 => "Title".into(),
        65 => "DefaultParagraphFont".into(),
        85 => "Hyperlink".into(),
        105 => "TableNormal".into(),
        107 => "NoList".into(),
        _ => {
            // Word writes the style name without spaces as the id; names with other
            // characters keep the numbered form
            let n = s.name.split(',').next().unwrap_or("");
            let id: String = n.chars().filter(|c| !c.is_whitespace()).collect();
            if !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') && !id.starts_with(|c: char| c.is_ascii_digit()) {
                id
            } else {
                format!("S{}", s.istd)
            }
        }
    }
}

impl Stsh {
    pub fn id(&self, istd: u16) -> String {
        match self.styles.get(istd as usize).and_then(|s| s.as_ref()) {
            Some(s) => style_id(s),
            None => "Normal".into(),
        }
    }

    pub fn read(t: &[u8], fc: u32, lcb: u32) -> Stsh {
        let d = slice(t, fc as usize, lcb as usize);
        let mut st = Stsh::default();
        if d.len() < 20 {
            return st;
        }
        let cb_stshi = u16_at(d, 0) as usize;
        let h = slice(d, 2, cb_stshi);
        let cstd = u16_at(h, 0) as usize;
        let cb_base = u16_at(h, 2) as usize;
        for i in 0..4 {
            st.default_ftc[i] = u16_at(h, 12 + i * 2);
        }
        let mut o = 2 + cb_stshi;
        for istd in 0..cstd {
            if o + 2 > d.len() {
                break;
            }
            let cb = u16_at(d, o) as usize;
            o += 2;
            if cb == 0 {
                st.styles.push(None);
                continue;
            }
            let s = slice(d, o, cb);
            o += cb + (cb & 1) * 0; // see below: the padding is part of cb
            st.styles.push(parse_std(istd as u16, s, cb_base));
        }
        st.resolve();
        st
    }

    fn resolve(&mut self) {
        let n = self.styles.len();
        // base styles first: iterate until nothing changes (depth is small)
        let mut done = vec![false; n];
        for _ in 0..n.max(1) {
            let mut progress = false;
            for i in 0..n {
                if done[i] || self.styles[i].is_none() {
                    done[i] = true;
                    continue;
                }
                let base = self.styles[i].as_ref().unwrap().base as usize;
                let base_ok = base >= n || self.styles[base].is_none() || done[base] || base == i;
                if !base_ok {
                    continue;
                }
                let btg = if base < n && base != i { self.styles[base].as_ref().map(|s| s.tg).unwrap_or([false; 13]) } else { [false; 13] };
                let s = self.styles[i].as_mut().unwrap();
                let mut c = Chp::default();
                apply_chp(&mut c, &s.chpx, &btg);
                let mut tg = btg;
                for (k, v) in c.tg.iter().enumerate() {
                    if let Some(v) = v {
                        tg[k] = *v;
                    }
                }
                s.chp = c;
                s.tg = tg;
                done[i] = true;
                progress = true;
            }
            if !progress {
                break;
            }
        }
    }

    /// The effective toggle values of a paragraph style and a character style.
    pub fn base_toggles(&self, pstyle: u16, cstyle: Option<u16>) -> [bool; 13] {
        let mut tg = self.styles.get(pstyle as usize).and_then(|s| s.as_ref()).map(|s| s.tg).unwrap_or([false; 13]);
        if let Some(c) = cstyle.and_then(|c| self.styles.get(c as usize)).and_then(|s| s.as_ref()) {
            // a character style applies over the paragraph style: its own toggles replace
            for (k, v) in c.chp.tg.iter().enumerate() {
                if let Some(v) = v {
                    tg[k] = *v;
                }
            }
        }
        tg
    }
}

fn parse_std(istd: u16, s: &[u8], cb_base: usize) -> Option<Style> {
    if s.len() < 10 {
        return None;
    }
    let w0 = u16_at(s, 0);
    let w1 = u16_at(s, 2);
    let w2 = u16_at(s, 4);
    let mut st = Style { istd, sti: w0 & 0xFFF, sgc: (w1 & 0xF) as u8, base: w1 >> 4, next: w2 >> 4, ..Default::default() };
    let cupx = (w2 & 0xF) as usize;
    let cch = u16_at(s, cb_base) as usize;
    st.name = utf16_at(s, cb_base + 2, cch);
    let mut o = cb_base + 2 + (cch + 1) * 2;
    if o & 1 == 1 {
        o += 1;
    }
    let mut upx: Vec<&[u8]> = Vec::new();
    for _ in 0..cupx {
        if o + 2 > s.len() {
            break;
        }
        let cb = u16_at(s, o) as usize;
        upx.push(slice(s, o + 2, cb));
        o += 2 + cb + (cb & 1);
    }
    let papx = |u: &[u8]| -> (u16, Vec<u8>) { (u16_at(u, 0), u.get(2..).unwrap_or(&[]).to_vec()) };
    match st.sgc {
        1 => {
            if let Some(u) = upx.first() {
                let (_, g) = papx(u);
                let mut p = Pap::default();
                apply_pap(&mut p, &g);
                st.pap = p;
                st.papx = g;
            }
            if let Some(u) = upx.get(1) {
                st.chpx = u.to_vec();
            }
        }
        2 => {
            if let Some(u) = upx.first() {
                st.chpx = u.to_vec();
            }
        }
        3 => {
            if let Some(u) = upx.first() {
                let mut t = Tap::default();
                apply_tap(&mut t, u);
                st.tap = Some(t);
            }
            if let Some(u) = upx.get(1) {
                let (_, g) = papx(u);
                let mut p = Pap::default();
                apply_pap(&mut p, &g);
                st.pap = p;
                st.papx = g;
            }
            if let Some(u) = upx.get(2) {
                st.chpx = u.to_vec();
            }
        }
        _ => {}
    }
    Some(st)
}

//! Single Property Modifiers ([MS-DOC] 2.6) applied to character, paragraph, table and
//! section property sets, and the OOXML those sets are written as.
//!
//! Operand layouts follow [MS-DOC] 2.6.1 (character), 2.6.2 (paragraph), 2.6.3 (table) and
//! 2.6.4 (section); the structures are in 2.9.

use super::bin::*;

/// Split a Prl array ([MS-DOC] 2.9.209 Prl, 2.2.5.1 Sprm) into (sprm, operand). The operand
/// of a variable-size sprm (spra 6) excludes its size bytes.
pub fn sprms(g: &[u8]) -> Vec<(u16, &[u8])> {
    let mut v = Vec::new();
    let mut o = 0;
    while o + 2 <= g.len() {
        let s = u16_at(g, o);
        o += 2;
        let (start, len) = match s >> 13 {
            0 | 1 => (o, 1),
            2 | 4 | 5 => (o, 2),
            3 => (o, 4),
            7 => (o, 3),
            _ => {
                if s == 0xD608 {
                    // TDefTableOperand: cb is the size of the operand minus one, counting cb itself
                    let cb = u16_at(g, o) as usize;
                    (o + 2, cb.saturating_sub(1))
                } else {
                    let cb = u8_at(g, o) as usize;
                    if cb == 255 && (s == 0xC615 || s == 0xC60D) {
                        // PChgTabs: the size is computed from the two counts
                        let nd = if s == 0xC615 { u8_at(g, o + 1) as usize } else { 0 };
                        let mut p = o + 1;
                        if s == 0xC615 {
                            p += nd * 4;
                        }
                        let the_name = u8_at(g, p) as usize;
                        (o + 1, p + 1 + the_name * 3 - (o + 1))
                    } else {
                        (o + 1, cb)
                    }
                }
            }
        };
        if start + len > g.len() {
            // a truncated operand: keep what is there
            v.push((s, &g[start.min(g.len())..]));
            break;
        }
        v.push((s, &g[start..start + len]));
        o = start + len;
    }
    v
}

/// A border ([MS-DOC] 2.9.20 Brc80, 2.9.19 Brc): style, width in eighths of a point, colour.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Brc {
    pub sz: u8,
    pub ty: u8,
    pub color: String,
    pub space: u8,
    pub nil: bool,
}

const ICO: [&str; 17] = [
    "auto", "000000", "0000FF", "00FFFF", "00FF00", "FF00FF", "FF0000", "FFFF00", "FFFFFF", "000080",
    "008080", "008000", "800080", "800000", "808000", "808080", "C0C0C0",
];
pub fn ico(i: u8) -> String {
    ICO.get(i as usize).copied().unwrap_or("auto").to_string()
}
/// COLORREF ([MS-DOC] 2.9.41): red, green, blue, and 0xFF in the last byte for "auto".
pub fn colorref(d: &[u8]) -> String {
    if d.len() < 4 || d[3] == 0xFF {
        return "auto".into();
    }
    format!("{:02X}{:02X}{:02X}", d[0], d[1], d[2])
}

pub fn brc80(d: &[u8]) -> Brc {
    let nil = d.len() >= 4 && d[..4] == [0xFF; 4];
    Brc {
        sz: u8_at(d, 0),
        ty: u8_at(d, 1),
        color: ico(u8_at(d, 2)),
        space: u8_at(d, 3) & 0x1F,
        nil,
    }
}
pub fn brc(d: &[u8]) -> Brc {
    let nil = d.len() >= 8 && d[..8] == [0xFF; 8];
    Brc { sz: u8_at(d, 4), ty: u8_at(d, 5), color: colorref(d), space: (u16_at(d, 6) & 0x1F) as u8, nil }
}
fn brc_val(ty: u8) -> &'static str {
    match ty {
        0 => "none",
        1 => "single",
        2 => "thick",
        3 => "double",
        5 => "single",
        6 => "dotted",
        7 => "dashed",
        8 => "dotDash",
        9 => "dotDotDash",
        10 => "triple",
        11 => "thinThickSmallGap",
        12 => "thickThinSmallGap",
        13 => "thinThickThinSmallGap",
        14 => "thinThickMediumGap",
        15 => "thickThinMediumGap",
        16 => "thinThickThinMediumGap",
        17 => "thinThickLargeGap",
        18 => "thickThinLargeGap",
        19 => "thinThickThinLargeGap",
        20 => "wave",
        21 => "doubleWave",
        22 => "dashSmallGap",
        23 => "dashDotStroked",
        24 => "threeDEmboss",
        25 => "threeDEngrave",
        26 => "outset",
        27 => "inset",
        _ => "single",
    }
}
pub fn brc_xml(tag: &str, b: &Brc) -> String {
    if b.nil {
        return format!("<w:{tag} w:val=\"nil\"/>");
    }
    if b.ty == 0 || b.ty == 255 {
        return format!("<w:{tag} w:val=\"none\" w:sz=\"0\" w:space=\"0\" w:color=\"auto\"/>");
    }
    let sz = if b.ty == 5 { 2 } else { b.sz.max(2) };
    format!(
        "<w:{tag} w:val=\"{}\" w:sz=\"{}\" w:space=\"{}\" w:color=\"{}\"/>",
        brc_val(b.ty),
        sz,
        b.space,
        b.color
    )
}

/// Shading ([MS-DOC] 2.9.248 Shd, 2.9.249 Shd80).
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Shd {
    pub fore: String,
    pub back: String,
    pub ipat: u16,
}
pub fn shd80(d: &[u8]) -> Shd {
    let w = u16_at(d, 0);
    Shd { fore: ico((w & 0x1F) as u8), back: ico(((w >> 5) & 0x1F) as u8), ipat: w >> 10 }
}
pub fn shd(d: &[u8]) -> Shd {
    Shd { fore: colorref(slice(d, 0, 4)), back: colorref(slice(d, 4, 4)), ipat: u16_at(d, 8) }
}
pub fn shd_xml(s: &Shd) -> String {
    let (val, color, fill) = match s.ipat {
        0 => ("clear", "auto".to_string(), s.back.clone()),
        1 => ("clear", "auto".to_string(), s.fore.clone()),
        2 => ("pct5", s.fore.clone(), s.back.clone()),
        3 => ("pct10", s.fore.clone(), s.back.clone()),
        4 => ("pct20", s.fore.clone(), s.back.clone()),
        5 => ("pct25", s.fore.clone(), s.back.clone()),
        6 => ("pct30", s.fore.clone(), s.back.clone()),
        7 => ("pct40", s.fore.clone(), s.back.clone()),
        8 => ("pct50", s.fore.clone(), s.back.clone()),
        9 => ("pct60", s.fore.clone(), s.back.clone()),
        10 => ("pct70", s.fore.clone(), s.back.clone()),
        11 => ("pct75", s.fore.clone(), s.back.clone()),
        12 => ("pct80", s.fore.clone(), s.back.clone()),
        13 => ("pct90", s.fore.clone(), s.back.clone()),
        _ => ("clear", "auto".to_string(), s.back.clone()),
    };
    format!("<w:shd w:val=\"{val}\" w:color=\"{color}\" w:fill=\"{fill}\"/>")
}

// ---------------------------------------------------------------- character

/// Toggle properties ([MS-DOC] 2.9.320 ToggleOperand): index → (sprm, element).
pub const TOGGLES: [(u16, &str); 13] = [
    (0x0835, "b"),
    (0x0836, "i"),
    (0x0837, "strike"),
    (0x0838, "outline"),
    (0x0839, "shadow"),
    (0x083A, "smallCaps"),
    (0x083B, "caps"),
    (0x083C, "vanish"),
    (0x2A53, "dstrike"),
    (0x0858, "emboss"),
    (0x0854, "imprint"),
    (0x085C, "bCs"),
    (0x085D, "iCs"),
];

#[derive(Clone, Default, Debug)]
pub struct Chp {
    pub tg: [Option<bool>; 13],
    pub style: Option<u16>,
    /// Font indexes: ascii (sprmCRgFtc0), East Asian (Ftc1), other (Ftc2), complex (sprmCFtcBi)
    pub ftc: [Option<u16>; 4],
    pub hps: Option<u16>,
    pub hps_bi: Option<u16>,
    pub color: Option<String>,
    pub ul: Option<u8>,
    pub ul_color: Option<String>,
    pub highlight: Option<u8>,
    pub pos: Option<i16>,
    pub spacing: Option<i16>,
    pub scale: Option<u16>,
    pub iss: Option<u8>,
    pub kcd: Option<u8>,
    pub lid: Option<u16>,
    pub lid_ea: Option<u16>,
    pub shd: Option<Shd>,
    pub spec: bool,
    pub data: bool,
    pub pic_loc: Option<i32>,
    pub symbol: Option<(u16, u16)>,
    pub rmark_ins: bool,
    pub rmark_del: bool,
    pub ole: bool,
}

pub fn apply_chp(c: &mut Chp, g: &[u8], base: &[bool; 13]) {
    for (s, d) in sprms(g) {
        if let Some(i) = TOGGLES.iter().position(|t| t.0 == s) {
            c.tg[i] = match u8_at(d, 0) {
                0 => Some(false),
                1 => Some(true),
                0x81 => Some(!base[i]),
                _ => None, // 0x80: the same as the style
            };
            continue;
        }
        match s {
            0x4A30 => c.style = Some(u16_at(d, 0)),
            0x4A4F => c.ftc[0] = Some(u16_at(d, 0)),
            0x4A50 => c.ftc[1] = Some(u16_at(d, 0)),
            0x4A51 => c.ftc[2] = Some(u16_at(d, 0)),
            0x4A5E => c.ftc[3] = Some(u16_at(d, 0)),
            0x4A43 => c.hps = Some(u16_at(d, 0)),
            0x4A61 => c.hps_bi = Some(u16_at(d, 0)),
            0x2A42 => c.color = Some(ico(u8_at(d, 0))),
            0x6870 => c.color = Some(colorref(d)),
            0x2A3E => c.ul = Some(u8_at(d, 0)),
            0x6877 => c.ul_color = Some(colorref(d)),
            0x2A0C => c.highlight = Some(u8_at(d, 0)),
            0x4845 => c.pos = Some(i16_at(d, 0)),
            0x8840 => c.spacing = Some(i16_at(d, 0)),
            0x4852 => c.scale = Some(u16_at(d, 0)),
            0x2A48 => c.iss = Some(u8_at(d, 0)),
            0x2A34 => c.kcd = Some(u8_at(d, 0)),
            0x4873 => c.lid = Some(u16_at(d, 0)),
            0x4874 => c.lid_ea = Some(u16_at(d, 0)),
            0x4866 => c.shd = Some(shd80(d)),
            0xCA71 => c.shd = Some(shd(d)),
            0x0855 => c.spec = u8_at(d, 0) & 1 == 1,
            0x0806 => c.data = u8_at(d, 0) == 1,
            0x6A03 => c.pic_loc = Some(i32_at(d, 0)),
            0x6A09 => c.symbol = Some((u16_at(d, 0), u16_at(d, 2))),
            0x0800 => c.rmark_del = u8_at(d, 0) & 1 == 1,
            0x0801 => c.rmark_ins = u8_at(d, 0) & 1 == 1,
            0x080A => c.ole = u8_at(d, 0) == 1,
            0x2A33 => *c = Chp { spec: c.spec, pic_loc: c.pic_loc, data: c.data, symbol: c.symbol, ..Default::default() },
            _ => {}
        }
    }
}

fn ul_val(k: u8) -> &'static str {
    match k {
        0 => "none",
        1 => "single",
        2 => "words",
        3 => "double",
        4 => "dotted",
        5 => "thick",
        6 => "dash",
        7 => "dotDash",
        8 => "dotDotDash",
        9 => "wave",
        0x14 => "dottedHeavy",
        0x17 => "dashedHeavy",
        0x19 => "dashDotHeavy",
        0x1B => "dashDotDotHeavy",
        0x1D => "wavyHeavy",
        0x27 => "dashLong",
        0x2B => "dashLongHeavy",
        0x2D => "wavyDouble",
        _ => "single",
    }
}
const HIGHLIGHT: [&str; 17] = [
    "none", "black", "blue", "cyan", "green", "magenta", "red", "yellow", "white", "darkBlue", "darkCyan",
    "darkGreen", "darkMagenta", "darkRed", "darkYellow", "darkGray", "lightGray",
];

/// A language id (LID) as a hexadecimal `w:lang` value, which the reader accepts.
fn lang_attr(l: u16) -> String {
    format!("{l:04X}")
}

impl Chp {
    /// The properties in `w:rPr` order. `fonts` is the font table (SttbfFfn) of names.
    pub fn xml(&self, fonts: &[String], style_id: &dyn Fn(u16) -> String) -> String {
        let mut o = String::new();
        if let Some(s) = self.style {
            o += &format!("<w:rStyle w:val=\"{}\"/>", style_id(s));
        }
        if self.ftc.iter().any(|f| f.is_some()) {
            let name = |i: Option<u16>| i.and_then(|i| fonts.get(i as usize)).filter(|s| !s.is_empty()).map(|s| super::bin::esc(s));
            let ascii = name(self.ftc[0]);
            let ea = name(self.ftc[1]);
            let other = name(self.ftc[2]).or_else(|| ascii.clone());
            let cs = name(self.ftc[3]);
            o += "<w:rFonts";
            if let Some(a) = &ascii {
                o += &format!(" w:ascii=\"{a}\"");
            }
            if let Some(a) = &other {
                o += &format!(" w:hAnsi=\"{a}\"");
            }
            if let Some(a) = &ea {
                o += &format!(" w:eastAsia=\"{a}\"");
            }
            if let Some(a) = &cs {
                o += &format!(" w:cs=\"{a}\"");
            }
            o += "/>";
        }
        let tg = |i: usize, o: &mut String| {
            if let Some(v) = self.tg[i] {
                if v {
                    *o += &format!("<w:{}/>", TOGGLES[i].1);
                } else {
                    *o += &format!("<w:{} w:val=\"0\"/>", TOGGLES[i].1);
                }
            }
        };
        // schema order
        for i in [0, 11, 1, 12, 6, 5, 2, 8, 3, 4, 9, 10, 7] {
            tg(i, &mut o);
        }
        if let Some(c) = &self.color {
            o += &format!("<w:color w:val=\"{c}\"/>");
        }
        if let Some(s) = self.spacing {
            o += &format!("<w:spacing w:val=\"{s}\"/>");
        }
        if let Some(s) = self.scale {
            if s != 0 {
                o += &format!("<w:w w:val=\"{s}\"/>");
            }
        }
        if let Some(p) = self.pos {
            o += &format!("<w:position w:val=\"{p}\"/>");
        }
        if let Some(s) = self.hps {
            o += &format!("<w:sz w:val=\"{s}\"/>");
        }
        if let Some(s) = self.hps_bi {
            o += &format!("<w:szCs w:val=\"{s}\"/>");
        }
        if let Some(h) = self.highlight {
            if h > 0 {
                o += &format!("<w:highlight w:val=\"{}\"/>", HIGHLIGHT.get(h as usize).unwrap_or(&"yellow"));
            }
        }
        if let Some(u) = self.ul {
            o += &format!("<w:u w:val=\"{}\"", ul_val(u));
            if let Some(c) = &self.ul_color {
                o += &format!(" w:color=\"{c}\"");
            }
            o += "/>";
        }
        if let Some(s) = &self.shd {
            o += &shd_xml(s);
        }
        if let Some(k) = self.kcd {
            let v = match k {
                0 => "none",
                1 => "dot",
                2 => "comma",
                3 => "circle",
                _ => "underDot",
            };
            o += &format!("<w:em w:val=\"{v}\"/>");
        }
        if let Some(i) = self.iss {
            let v = match i {
                1 => "superscript",
                2 => "subscript",
                _ => "baseline",
            };
            o += &format!("<w:vertAlign w:val=\"{v}\"/>");
        }
        if self.lid.is_some() || self.lid_ea.is_some() {
            o += "<w:lang";
            if let Some(l) = self.lid {
                o += &format!(" w:val=\"{}\"", lang_attr(l));
            }
            if let Some(l) = self.lid_ea {
                o += &format!(" w:eastAsia=\"{}\"", lang_attr(l));
            }
            o += "/>";
        }
        o
    }
}

// ---------------------------------------------------------------- paragraph

#[derive(Clone, Default, Debug)]
pub struct Pap {
    pub istd: u16,
    pub jc: Option<u8>,
    pub left: Option<i16>,
    pub right: Option<i16>,
    pub first: Option<i16>,
    /// The same indents in hundredths of a character (East Asian layout), and the spacing in
    /// hundredths of a line
    pub dxc_left: Option<i16>,
    pub dxc_right: Option<i16>,
    pub dxc_first: Option<i16>,
    pub dyl_before: Option<i16>,
    pub dyl_after: Option<i16>,
    pub before: Option<u16>,
    pub after: Option<u16>,
    pub line: Option<(i16, u16)>,
    pub keep: Option<bool>,
    pub keep_next: Option<bool>,
    pub page_break: Option<bool>,
    pub widow: Option<bool>,
    pub no_line_numb: Option<bool>,
    pub in_table: bool,
    pub ttp: bool,
    pub itap: u32,
    pub inner_cell: bool,
    pub inner_ttp: bool,
    pub ilvl: Option<u8>,
    pub ilfo: Option<i16>,
    pub outline: Option<u8>,
    pub tabs_add: Vec<(i16, u8)>,
    pub tabs_del: Vec<i16>,
    /// top, left, bottom, right, between
    pub brc: [Option<Brc>; 5],
    pub shd: Option<Shd>,
    pub kinsoku: Option<bool>,
    pub word_wrap: Option<bool>,
    pub overflow: Option<bool>,
    pub top_line: Option<bool>,
    pub auto_de: Option<bool>,
    pub auto_dn: Option<bool>,
    pub no_hyph: Option<bool>,
    pub align_font: Option<u16>,
    pub bidi: Option<bool>,
    pub ctx_spacing: Option<bool>,
    pub before_auto: Option<bool>,
    pub after_auto: Option<bool>,
    pub frame: bool,
    pub drop_cap: bool,
}

fn b8(d: &[u8]) -> bool {
    u8_at(d, 0) & 1 == 1
}

pub fn apply_pap(p: &mut Pap, g: &[u8]) {
    for (s, d) in sprms(g) {
        match s {
            0x2403 | 0x2461 => {
                let v = u8_at(d, 0);
                // sprmPJc80 (physical) 3..5 are justified with compression; sprmPJc is logical
                p.jc = Some(if s == 0x2403 && v >= 3 { 3 } else { v });
            }
            0x2405 => p.keep = Some(b8(d)),
            0x2406 => p.keep_next = Some(b8(d)),
            0x2407 => p.page_break = Some(b8(d)),
            0x2431 => p.widow = Some(b8(d)),
            0x240C => p.no_line_numb = Some(b8(d)),
            0x260A => p.ilvl = Some(u8_at(d, 0)),
            0x460B => p.ilfo = Some(i16_at(d, 0)),
            0x2416 => p.in_table = b8(d),
            0x2417 => p.ttp = b8(d),
            0x6649 => p.itap = u32_at(d, 0),
            0x664A => p.itap = (p.itap as i64 + i8::from_le_bytes([u8_at(d, 0)]) as i64).max(0) as u32,
            0x244B => p.inner_cell = b8(d),
            0x244C => p.inner_ttp = b8(d),
            0x840E | 0x845D => p.right = Some(i16_at(d, 0)),
            0x840F | 0x845E => p.left = Some(i16_at(d, 0)),
            0x8411 | 0x8460 => p.first = Some(i16_at(d, 0)),
            0x4455 => p.dxc_right = Some(i16_at(d, 0)),
            0x4456 => p.dxc_left = Some(i16_at(d, 0)),
            0x4457 => p.dxc_first = Some(i16_at(d, 0)),
            0x4458 => p.dyl_before = Some(i16_at(d, 0)),
            0x4459 => p.dyl_after = Some(i16_at(d, 0)),
            0xA413 => p.before = Some(u16_at(d, 0)),
            0xA414 => p.after = Some(u16_at(d, 0)),
            0x6412 => p.line = Some((i16_at(d, 0), u16_at(d, 2))),
            0x245B => p.before_auto = Some(b8(d)),
            0x245C => p.after_auto = Some(b8(d)),
            0x2640 => p.outline = Some(u8_at(d, 0)),
            0x6424..=0x6428 => p.brc[(s - 0x6424) as usize] = Some(brc80(d)),
            0xC64E..=0xC652 => p.brc[(s - 0xC64E) as usize] = Some(brc(d)),
            0x442D => p.shd = Some(shd80(d)),
            0xC64D => p.shd = Some(shd(d)),
            0x2433 => p.kinsoku = Some(b8(d)),
            0x2434 => p.word_wrap = Some(b8(d)),
            0x2435 => p.overflow = Some(b8(d)),
            0x2436 => p.top_line = Some(b8(d)),
            0x2437 => p.auto_de = Some(b8(d)),
            0x2438 => p.auto_dn = Some(b8(d)),
            0x242A => p.no_hyph = Some(b8(d)),
            0x4439 => p.align_font = Some(u16_at(d, 0)),
            0x2441 => p.bidi = Some(b8(d)),
            0x246D => p.ctx_spacing = Some(b8(d)),
            0x8418 | 0x8419 | 0x841A | 0x261B | 0x2423 | 0x442B => p.frame = true,
            0x442C => p.drop_cap = true,
            0xC615 => {
                // PChgTabsOperand ([MS-DOC] 2.9.200)
                let nd = u8_at(d, 0) as usize;
                for i in 0..nd {
                    p.tabs_del.push(i16_at(d, 1 + i * 2));
                }
                let mut o = 1 + nd * 4;
                let the_name = u8_at(d, o) as usize;
                o += 1;
                for i in 0..the_name {
                    p.tabs_add.push((i16_at(d, o + i * 2), u8_at(d, o + the_name * 2 + i)));
                }
            }
            0xC60D => {
                // PChgTabsPapxOperand: additions only
                let the_name = u8_at(d, 0) as usize;
                for i in 0..the_name {
                    p.tabs_add.push((i16_at(d, 1 + i * 2), u8_at(d, 1 + the_name * 2 + i)));
                }
            }
            _ => {}
        }
    }
}

impl Pap {
    pub fn xml(&self, num_id: Option<(u32, u8)>, style_id: &dyn Fn(u16) -> String, with_style: bool) -> String {
        let mut o = String::new();
        if with_style {
            o += &format!("<w:pStyle w:val=\"{}\"/>", style_id(self.istd));
        }
        let tg = |tag: &str, v: Option<bool>, o: &mut String| {
            if let Some(v) = v {
                if v {
                    *o += &format!("<w:{tag}/>");
                } else {
                    *o += &format!("<w:{tag} w:val=\"0\"/>");
                }
            }
        };
        tg("keepNext", self.keep_next, &mut o);
        tg("keepLines", self.keep, &mut o);
        tg("pageBreakBefore", self.page_break, &mut o);
        tg("widowControl", self.widow, &mut o);
        if let Some((n, l)) = num_id {
            o += &format!("<w:numPr><w:ilvl w:val=\"{l}\"/><w:numId w:val=\"{n}\"/></w:numPr>");
        }
        tg("suppressLineNumbers", self.no_line_numb, &mut o);
        if self.brc.iter().any(|b| b.is_some()) {
            o += "<w:pBdr>";
            for (i, tag) in ["top", "left", "bottom", "right", "between"].iter().enumerate() {
                if let Some(b) = &self.brc[i] {
                    o += &brc_xml(tag, b);
                }
            }
            o += "</w:pBdr>";
        }
        if let Some(s) = &self.shd {
            o += &shd_xml(s);
        }
        if !self.tabs_add.is_empty() || !self.tabs_del.is_empty() {
            o += "<w:tabs>";
            for d in &self.tabs_del {
                o += &format!("<w:tab w:val=\"clear\" w:pos=\"{d}\"/>");
            }
            for (pos, tbd) in &self.tabs_add {
                // TBD ([MS-DOC] 2.9.311): jc in bits 0-2, tlc in bits 3-5
                let jc = match tbd & 7 {
                    0 => "left",
                    1 => "center",
                    2 => "right",
                    3 => "decimal",
                    4 => "bar",
                    _ => "left",
                };
                let tlc = match (tbd >> 3) & 7 {
                    1 => "dot",
                    2 => "hyphen",
                    3 => "underscore",
                    4 => "heavy",
                    5 => "middleDot",
                    _ => "none",
                };
                o += &format!("<w:tab w:val=\"{jc}\" w:leader=\"{tlc}\" w:pos=\"{pos}\"/>");
            }
            o += "</w:tabs>";
        }
        tg("kinsoku", self.kinsoku, &mut o);
        tg("wordWrap", self.word_wrap, &mut o);
        tg("overflowPunct", self.overflow, &mut o);
        tg("topLinePunct", self.top_line, &mut o);
        tg("autoSpaceDE", self.auto_de, &mut o);
        tg("autoSpaceDN", self.auto_dn, &mut o);
        tg("bidi", self.bidi, &mut o);
        tg("suppressAutoHyphens", self.no_hyph, &mut o);
        if self.before.is_some() || self.after.is_some() || self.line.is_some() || self.before_auto.is_some() || self.after_auto.is_some() || self.dyl_before.is_some() || self.dyl_after.is_some() {
            o += "<w:spacing";
            if let Some(b) = self.before {
                o += &format!(" w:before=\"{b}\"");
            }
            if let Some(b) = self.dyl_before {
                o += &format!(" w:beforeLines=\"{b}\"");
            }
            if self.before_auto == Some(true) {
                o += " w:beforeAutospacing=\"1\"";
            }
            if let Some(a) = self.after {
                o += &format!(" w:after=\"{a}\"");
            }
            if let Some(b) = self.dyl_after {
                o += &format!(" w:afterLines=\"{b}\"");
            }
            if self.after_auto == Some(true) {
                o += " w:afterAutospacing=\"1\"";
            }
            if let Some((l, mult)) = self.line {
                // LSPD ([MS-DOC] 2.9.162): multiple of 240ths of a line, or points
                if mult == 1 {
                    o += &format!(" w:line=\"{l}\" w:lineRule=\"auto\"");
                } else if l > 0 {
                    o += &format!(" w:line=\"{l}\" w:lineRule=\"atLeast\"");
                } else if l < 0 {
                    o += &format!(" w:line=\"{}\" w:lineRule=\"exact\"", -(l as i32));
                }
            }
            o += "/>";
        }
        if self.left.is_some() || self.right.is_some() || self.first.is_some() || self.dxc_left.is_some() || self.dxc_right.is_some() || self.dxc_first.is_some() {
            o += "<w:ind";
            if let Some(l) = self.left {
                o += &format!(" w:left=\"{l}\"");
            }
            if let Some(l) = self.dxc_left {
                o += &format!(" w:leftChars=\"{l}\"");
            }
            if let Some(r) = self.right {
                o += &format!(" w:right=\"{r}\"");
            }
            if let Some(r) = self.dxc_right {
                o += &format!(" w:rightChars=\"{r}\"");
            }
            if let Some(f) = self.dxc_first {
                if f < 0 {
                    o += &format!(" w:hangingChars=\"{}\"", -(f as i32));
                } else {
                    o += &format!(" w:firstLineChars=\"{f}\"");
                }
            }
            if let Some(f) = self.first {
                if f < 0 {
                    o += &format!(" w:hanging=\"{}\"", -(f as i32));
                } else {
                    o += &format!(" w:firstLine=\"{f}\"");
                }
            }
            o += "/>";
        }
        tg("contextualSpacing", self.ctx_spacing, &mut o);
        if let Some(j) = self.jc {
            let v = match j {
                0 => "left",
                1 => "center",
                2 => "right",
                3 => "both",
                4 => "distribute",
                5 => "mediumKashida",
                7 => "highKashida",
                8 => "lowKashida",
                9 => "thaiDistribute",
                _ => "left",
            };
            o += &format!("<w:jc w:val=\"{v}\"/>");
        }
        if let Some(a) = self.align_font {
            let v = ["top", "center", "baseline", "bottom", "auto"].get(a as usize).copied().unwrap_or("auto");
            o += &format!("<w:textAlignment w:val=\"{v}\"/>");
        }
        if let Some(l) = self.outline {
            if l < 9 {
                o += &format!("<w:outlineLvl w:val=\"{l}\"/>");
            }
        }
        o
    }
}

// ---------------------------------------------------------------- table

#[derive(Clone, Default, Debug)]
pub struct Tc {
    pub grf: u16,
    /// top, left, bottom, right
    pub brc: [Option<Brc>; 4],
    pub shd: Option<Shd>,
    pub valign: Option<u8>,
    pub no_wrap: bool,
    pub fit: bool,
    pub text_flow: u8,
}
impl Tc {
    pub fn first_merged(&self) -> bool {
        self.grf & 1 != 0
    }
    pub fn merged(&self) -> bool {
        self.grf & 2 != 0
    }
    pub fn vert_merge(&self) -> bool {
        self.grf & 0x20 != 0
    }
    pub fn vert_restart(&self) -> bool {
        self.grf & 0x40 != 0
    }
}

#[derive(Clone, Default, Debug)]
pub struct Tap {
    pub centers: Vec<i16>,
    pub cells: Vec<Tc>,
    pub jc: Option<u8>,
    pub gap_half: Option<i16>,
    pub left: Option<i16>,
    pub height: Option<i16>,
    pub header: bool,
    pub cant_split: bool,
    /// top, left, bottom, right, insideH, insideV
    pub borders: [Option<Brc>; 6],
    pub width: Option<(u8, u16)>,
    pub pad: [Option<i16>; 4],
    pub istd: Option<u16>,
    pub bidi: bool,
    pub autofit: Option<bool>,
}

fn tc_from(d: &[u8]) -> Tc {
    let grf = u16_at(d, 0);
    let mut tc = Tc { grf, ..Default::default() };
    for i in 0..4 {
        let b = brc80(slice(d, 4 + i * 4, 4));
        if b.ty != 0 || b.nil {
            tc.brc[i] = Some(b);
        }
    }
    let va = (grf >> 7) & 3;
    if va != 0 {
        tc.valign = Some(va as u8);
    }
    tc.text_flow = ((grf >> 2) & 7) as u8;
    tc.fit = grf & 0x2000 != 0;
    tc.no_wrap = grf & 0x4000 != 0;
    tc
}

pub fn apply_tap(t: &mut Tap, g: &[u8]) {
    for (s, d) in sprms(g) {
        match s {
            0xD608 => {
                // TDefTableOperand ([MS-DOC] 2.9.325): NumberOfColumns, rgdxaCenter, rgTc80
                let n = u8_at(d, 0) as usize;
                let n = n.min(63);
                t.centers = (0..=n).map(|i| i16_at(d, 1 + i * 2)).collect();
                let o = 1 + (n + 1) * 2;
                let old = std::mem::take(&mut t.cells);
                t.cells = (0..n)
                    .map(|i| {
                        let mut c = if d.len() >= o + (i + 1) * 20 { tc_from(slice(d, o + i * 20, 20)) } else { Tc::default() };
                        if let Some(prev) = old.get(i) {
                            // shading from an earlier sprm stays
                            c.shd = prev.shd.clone();
                        }
                        c
                    })
                    .collect();
            }
            0x5400 | 0x548A => t.jc = Some(u16_at(d, 0) as u8),
            0x9602 => t.gap_half = Some(i16_at(d, 0)),
            0x9601 => t.left = Some(i16_at(d, 0)),
            0x9407 => t.height = Some(i16_at(d, 0)),
            0x3404 => t.header = b8(d),
            0x3403 | 0x3466 => t.cant_split = b8(d),
            0xD605 => {
                // TableBordersOperand80: six Brc80 (top, left, bottom, right, insideH, insideV)
                for i in 0..6 {
                    let b = brc80(slice(d, i * 4, 4));
                    t.borders[i] = Some(b);
                }
            }
            0xD613 => {
                for i in 0..6 {
                    let b = brc(slice(d, i * 8, 8));
                    t.borders[i] = Some(b);
                }
            }
            0xF614 => t.width = Some((u8_at(d, 0), u16_at(d, 1))),
            0x560B | 0x5664 => t.bidi = u16_at(d, 0) != 0,
            0x3615 => t.autofit = Some(b8(d)),
            0x563A => t.istd = Some(u16_at(d, 0)),
            0xD634 => {
                // sprmTCellPaddingDefault: CSSA { itcFirst, itcLim, grfbrc, ftsWidth, wWidth }
                let g = u8_at(d, 2);
                let w = i16_at(d, 4);
                for (i, bit) in [1u8, 2, 4, 8].iter().enumerate() {
                    if g & bit != 0 {
                        t.pad[i] = Some(w);
                    }
                }
            }
            0xD612 | 0xD616 | 0xD60C | 0xD609 => {
                // DefTableShdOperand: cb, then Shd (10 bytes, or Shd80 2 bytes) per cell
                let first = match s {
                    0xD616 => 22,
                    0xD60C => 44,
                    _ => 0,
                };
                if s == 0xD609 {
                    let n = d.len() / 2;
                    for i in 0..n {
                        if let Some(c) = t.cells.get_mut(i) {
                            let sh = shd80(slice(d, i * 2, 2));
                            if sh.ipat != 0 || sh.back != "auto" {
                                c.shd = Some(sh);
                            }
                        }
                    }
                } else {
                    let n = d.len() / 10;
                    for i in 0..n {
                        if let Some(c) = t.cells.get_mut(first + i) {
                            let sh = shd(slice(d, i * 10, 10));
                            if sh.ipat != 0 || sh.back != "auto" {
                                c.shd = Some(sh);
                            }
                        }
                    }
                }
            }
            0xD62D | 0xD62E => {
                // TableShadeOperand: cb, itcFirst, itcLim, Shd
                let (a, b) = (u8_at(d, 0) as usize, u8_at(d, 1) as usize);
                let sh = shd(slice(d, 2, 10));
                for i in a..b {
                    if let Some(c) = t.cells.get_mut(i) {
                        if sh.ipat != 0 || sh.back != "auto" {
                            c.shd = Some(sh.clone());
                        }
                    }
                }
            }
            0xD62F | 0xD620 => {
                // TableBrcOperand: cb, itcFirst, itcLim, fbrc, Brc (8) / Brc80 (4)
                let (a, b, f) = (u8_at(d, 0) as usize, u8_at(d, 1) as usize, u8_at(d, 2));
                let br = if s == 0xD62F { brc(slice(d, 3, 8)) } else { brc80(slice(d, 3, 4)) };
                for i in a..b {
                    if let Some(c) = t.cells.get_mut(i) {
                        for k in 0..4 {
                            if f & (1 << k) != 0 {
                                c.brc[k] = Some(br.clone());
                            }
                        }
                    }
                }
            }
            0xD62C => {
                // CellRangeVertAlign: cb, itcFirst, itcLim, vertAlign
                let (a, b, v) = (u8_at(d, 0) as usize, u8_at(d, 1) as usize, u8_at(d, 2));
                for i in a..b {
                    if let Some(c) = t.cells.get_mut(i) {
                        c.valign = Some(v);
                    }
                }
            }
            0x7623 => {
                // sprmTDxaCol: itcFirst, itcLim, dxaCol: set the width of the cells
                let (a, b, w) = (u8_at(d, 0) as usize, u8_at(d, 1) as usize, i16_at(d, 2));
                if !t.centers.is_empty() && b > a && b <= t.cells.len() {
                    let old: Vec<i16> = t.centers.clone();
                    let mut x = old[a];
                    for i in a..b {
                        x = x.saturating_add(w);
                        t.centers[i + 1] = x;
                    }
                    let shift = t.centers[b] as i32 - old[b] as i32;
                    for i in b + 1..t.centers.len() {
                        t.centers[i] = (old[i] as i32 + shift) as i16;
                    }
                }
            }
            0x7621 => {
                // sprmTInsert: itcFirst, ctc, dxaCol
                let (a, n, w) = (u8_at(d, 0) as usize, u8_at(d, 1) as usize, i16_at(d, 2));
                if t.centers.is_empty() {
                    t.centers.push(0);
                }
                let a = a.min(t.cells.len());
                for _ in 0..n {
                    t.cells.insert(a, Tc::default());
                }
                let mut c: Vec<i16> = t.centers[..=a].to_vec();
                let mut x = *c.last().unwrap_or(&0);
                for _ in 0..n {
                    x = x.saturating_add(w);
                    c.push(x);
                }
                for i in a + 1..t.centers.len() {
                    c.push(t.centers[i].saturating_add(w.saturating_mul(n as i16)));
                }
                t.centers = c;
            }
            0xD635 => {
                // TableCellWidthOperand: cb, itcFirst, itcLim, FtsWWidth_TablePart (ftsWidth, wWidth)
                let (a, b) = (u8_at(d, 1) as usize, u8_at(d, 2) as usize);
                for i in a..b {
                    if let Some(c) = t.cells.get_mut(i) {
                        let _ = c; // preferred widths are not used: the column positions decide
                    }
                }
            }
            _ => {}
        }
    }
}

// ---------------------------------------------------------------- section

#[derive(Clone, Debug)]
pub struct Sep {
    pub w: u16,
    pub h: u16,
    pub left: u16,
    pub right: u16,
    pub top: i16,
    pub bottom: i16,
    pub hdr: u16,
    pub ftr: u16,
    pub gutter: u16,
    pub landscape: bool,
    pub ncol: u16,
    pub col_space: u16,
    pub line_between: bool,
    pub evenly: bool,
    pub col_w: Vec<u16>,
    pub col_sp: Vec<u16>,
    pub title_pg: bool,
    pub bkc: u8,
    pub pg_start: Option<u32>,
    pub pg_restart: bool,
    pub nfc_pgn: u8,
    pub vjc: u8,
    pub clm: u16,
    pub line_pitch: Option<i16>,
    pub char_space: i32,
    pub text_flow: u16,
    pub bidi: bool,
    pub brc: [Option<Brc>; 4],
    pub pg_offset_from: u8,
    pub lnn_mod: u16,
}
impl Default for Sep {
    fn default() -> Self {
        Sep {
            w: 12240,
            h: 15840,
            left: 1800,
            right: 1800,
            top: 1440,
            bottom: 1440,
            hdr: 720,
            ftr: 720,
            gutter: 0,
            landscape: false,
            ncol: 1,
            col_space: 720,
            line_between: false,
            evenly: true,
            col_w: vec![],
            col_sp: vec![],
            title_pg: false,
            bkc: 2,
            pg_start: None,
            pg_restart: false,
            nfc_pgn: 0,
            vjc: 0,
            clm: 0,
            line_pitch: None,
            char_space: 0,
            text_flow: 0,
            bidi: false,
            brc: [None, None, None, None],
            pg_offset_from: 0,
            lnn_mod: 0,
        }
    }
}

pub fn apply_sep(s: &mut Sep, g: &[u8]) {
    for (p, d) in sprms(g) {
        match p {
            0xB01F => s.w = u16_at(d, 0),
            0xB020 => s.h = u16_at(d, 0),
            0xB021 => s.left = u16_at(d, 0),
            0xB022 => s.right = u16_at(d, 0),
            0x9023 => s.top = i16_at(d, 0),
            0x9024 => s.bottom = i16_at(d, 0),
            0xB017 => s.hdr = u16_at(d, 0),
            0xB018 => s.ftr = u16_at(d, 0),
            0xB025 => s.gutter = u16_at(d, 0),
            0x301D => s.landscape = u8_at(d, 0) == 2,
            0x500B => s.ncol = u16_at(d, 0) + 1,
            0x900C => s.col_space = u16_at(d, 0),
            0x3019 => s.line_between = b8(d),
            0x3005 => s.evenly = b8(d),
            0xF203 => {
                let i = u8_at(d, 0) as usize;
                if s.col_w.len() <= i {
                    s.col_w.resize(i + 1, 0);
                }
                s.col_w[i] = u16_at(d, 1);
            }
            0xF204 => {
                let i = u8_at(d, 0) as usize;
                if s.col_sp.len() <= i {
                    s.col_sp.resize(i + 1, 0);
                }
                s.col_sp[i] = u16_at(d, 1);
            }
            0x300A => s.title_pg = b8(d),
            0x3009 => s.bkc = u8_at(d, 0),
            0x501C => s.pg_start = Some(u16_at(d, 0) as u32),
            0x7044 => s.pg_start = Some(u32_at(d, 0)),
            0x3011 => s.pg_restart = b8(d),
            0x300E => s.nfc_pgn = u8_at(d, 0),
            0x301A => s.vjc = u8_at(d, 0),
            0x5032 => s.clm = u16_at(d, 0),
            0x9031 => s.line_pitch = Some(i16_at(d, 0)),
            0x7030 => s.char_space = i32_at(d, 0),
            0x5033 => s.text_flow = u16_at(d, 0),
            0x3228 => s.bidi = b8(d),
            0x5015 => s.lnn_mod = u16_at(d, 0),
            0xD234..=0xD237 => s.brc[(p - 0xD234) as usize] = Some(brc(d)),
            0x702B..=0x702E => {
                let i = match p {
                    0x702B => 0,
                    0x702C => 1,
                    0x702D => 2,
                    _ => 3,
                };
                if s.brc[i].is_none() {
                    s.brc[i] = Some(brc80(d));
                }
            }
            0x522F => s.pg_offset_from = (u16_at(d, 0) >> 5) as u8 & 3,
            _ => {}
        }
    }
}

impl Sep {
    /// `w:sectPr` content other than header/footer references.
    pub fn xml(&self) -> String {
        let mut o = String::new();
        let t = match self.bkc {
            0 => "continuous",
            1 => "nextColumn",
            3 => "evenPage",
            4 => "oddPage",
            _ => "nextPage",
        };
        o += &format!("<w:type w:val=\"{t}\"/>");
        o += &format!(
            "<w:pgSz w:w=\"{}\" w:h=\"{}\"{}/>",
            self.w,
            self.h,
            if self.landscape { " w:orient=\"landscape\"" } else { "" }
        );
        o += &format!(
            "<w:pgMar w:top=\"{}\" w:right=\"{}\" w:bottom=\"{}\" w:left=\"{}\" w:header=\"{}\" w:footer=\"{}\" w:gutter=\"{}\"/>",
            self.top, self.right, self.bottom, self.left, self.hdr, self.ftr, self.gutter
        );
        if self.brc.iter().any(|b| b.is_some()) {
            o += &format!("<w:pgBorders w:offsetFrom=\"{}\">", if self.pg_offset_from == 1 { "page" } else { "text" });
            for (i, tag) in ["top", "left", "bottom", "right"].iter().enumerate() {
                if let Some(b) = &self.brc[i] {
                    o += &brc_xml(tag, b);
                }
            }
            o += "</w:pgBorders>";
        }
        if self.lnn_mod > 0 {
            o += &format!("<w:lnNumType w:countBy=\"{}\"/>", self.lnn_mod);
        }
        if self.pg_start.is_some() || self.pg_restart || self.nfc_pgn != 0 {
            o += "<w:pgNumType";
            if self.pg_restart {
                o += &format!(" w:start=\"{}\"", self.pg_start.unwrap_or(1));
            }
            let f = match self.nfc_pgn {
                1 => "upperRoman",
                2 => "lowerRoman",
                3 => "upperLetter",
                4 => "lowerLetter",
                _ => "",
            };
            if !f.is_empty() {
                o += &format!(" w:fmt=\"{f}\"");
            }
            o += "/>";
        }
        if self.ncol > 1 {
            o += &format!("<w:cols w:num=\"{}\" w:space=\"{}\"", self.ncol, self.col_space);
            if self.line_between {
                o += " w:sep=\"1\"";
            }
            if !self.evenly && self.col_w.len() >= self.ncol as usize {
                o += " w:equalWidth=\"0\">";
                for i in 0..self.ncol as usize {
                    o += &format!("<w:col w:w=\"{}\"", self.col_w[i]);
                    if i + 1 < self.ncol as usize {
                        o += &format!(" w:space=\"{}\"", self.col_sp.get(i).copied().unwrap_or(0));
                    }
                    o += "/>";
                }
                o += "</w:cols>";
            } else {
                o += "/>";
            }
        }
        if self.vjc != 0 {
            let v = ["top", "center", "both", "bottom"].get(self.vjc as usize).copied().unwrap_or("top");
            o += &format!("<w:vAlign w:val=\"{v}\"/>");
        }
        // MSOTXFL ([MS-ODRAW] 2.4.5): 1 and 3 run top to bottom, 2 bottom to top
        match self.text_flow {
            1 | 3 => o += "<w:textDirection w:val=\"tbRl\"/>",
            2 => o += "<w:textDirection w:val=\"btLr\"/>",
            _ => {}
        }
        if self.bidi {
            o += "<w:bidi/>";
        }
        if self.clm != 0 {
            // SClmOperand ([MS-DOC] 2.9.263)
            let ty = match self.clm {
                1 => "linesAndChars",
                2 => "lines",
                _ => "snapToChars",
            };
            o += &format!("<w:docGrid w:type=\"{ty}\"");
            if let Some(p) = self.line_pitch {
                o += &format!(" w:linePitch=\"{p}\"");
            }
            if self.char_space != 0 {
                o += &format!(" w:charSpace=\"{}\"", self.char_space);
            }
            o += "/>";
        }
        o
    }
}

//! Lists: PlfLst / LSTF / LVL ([MS-DOC] 2.9.147, 2.9.150, 2.9.151) and PlfLfo / LFO / LFOLVL
//! (2.9.153, 2.9.152, 2.9.154), written as `numbering.xml`.

use super::bin::*;
use super::props::*;

/// MSONFC ([MS-OSHARED] 2.2.1.3) as ST_NumberFormat.
fn nfc(n: u8) -> &'static str {
    match n {
        0 => "decimal",
        1 => "upperRoman",
        2 => "lowerRoman",
        3 => "upperLetter",
        4 => "lowerLetter",
        5 => "ordinal",
        6 => "cardinalText",
        7 => "ordinalText",
        8 => "hex",
        9 => "chicago",
        0x0A => "ideographDigital",
        0x0B => "japaneseCounting",
        0x0C => "aiueo",
        0x0D => "iroha",
        0x0E => "decimalFullWidth",
        0x0F => "decimalHalfWidth",
        0x10 => "japaneseLegal",
        0x11 => "japaneseDigitalTenThousand",
        0x12 => "decimalEnclosedCircle",
        0x13 => "decimalFullWidth2",
        0x14 => "aiueoFullWidth",
        0x15 => "irohaFullWidth",
        0x16 => "decimalZero",
        0x17 => "bullet",
        0x18 => "ganada",
        0x19 => "chosung",
        0x1A => "decimalEnclosedFullstop",
        0x1B => "decimalEnclosedParen",
        0x1C => "decimalEnclosedCircleChinese",
        0x1D => "ideographEnclosedCircle",
        0x1E => "ideographTraditional",
        0x1F => "ideographZodiac",
        0x20 => "ideographZodiacTraditional",
        0x21 => "taiwaneseCounting",
        0x22 => "ideographLegalTraditional",
        0x23 => "taiwaneseCountingThousand",
        0x24 => "taiwaneseDigital",
        0x25 => "chineseCounting",
        0x26 => "chineseLegalSimplified",
        0x27 => "chineseCountingThousand",
        0x29 => "koreanDigital",
        0x2A => "koreanCounting",
        0x2B => "koreanLegal",
        0x2C => "koreanDigital2",
        0x39 => "numberInDash",
        0xFF => "none",
        _ => "decimal",
    }
}

struct Lvl {
    xml: String,
    /// the level shows no number (MSONFC none) and no text
    blank: bool,
}

/// Read one LVL; returns the OOXML `w:lvl` for level `ilvl` and the number of bytes used.
fn read_lvl(d: &[u8], o: usize, ilvl: usize, fonts: &[String], style_id: &dyn Fn(u16) -> String) -> (Lvl, usize) {
    let start_at = i32_at(d, o);
    let nf = u8_at(d, o + 4);
    let flags = u8_at(d, o + 5);
    let rgbxch = slice(d, o + 6, 9);
    let follow = u8_at(d, o + 15);
    let cb_chpx = u8_at(d, o + 24) as usize;
    let cb_papx = u8_at(d, o + 25) as usize;
    let mut p = o + 28;
    let papx = slice(d, p, cb_papx);
    p += cb_papx;
    let chpx = slice(d, p, cb_chpx);
    p += cb_chpx;
    let cch = u16_at(d, p) as usize;
    p += 2;
    let xst: Vec<u16> = (0..cch).map(|i| u16_at(d, p + i * 2)).collect();
    p += cch * 2;
    // Placeholders: rgbxchNums[i] is the 1-based position in xst of the level number
    let mut text = String::new();
    for i in 0..cch {
        let c = xst[i];
        if rgbxch.iter().any(|&b| b as usize == i + 1) && c < 9 {
            text += &format!("%{}", c + 1);
        } else if let Some(ch) = char::from_u32(c as u32) {
            text.push(ch);
        }
    }
    let mut pap = Pap::default();
    apply_pap(&mut pap, papx);
    let mut chp = Chp::default();
    apply_chp(&mut chp, chpx, &[false; 13]);
    let mut x = format!("<w:lvl w:ilvl=\"{ilvl}\">");
    x += &format!("<w:start w:val=\"{start_at}\"/>");
    x += &format!("<w:numFmt w:val=\"{}\"/>", nfc(nf));
    if flags & 4 != 0 {
        x += "<w:isLgl/>";
    }
    x += &format!("<w:suff w:val=\"{}\"/>", ["tab", "space", "nothing"].get(follow as usize).copied().unwrap_or("tab"));
    x += &format!("<w:lvlText w:val=\"{}\"/>", esc(&text));
    x += &format!("<w:lvlJc w:val=\"{}\"/>", ["left", "center", "right"].get(( flags & 3) as usize).copied().unwrap_or("left"));
    let ppr = pap.xml(None, style_id, false);
    if !ppr.is_empty() {
        x += &format!("<w:pPr>{ppr}</w:pPr>");
    }
    let rpr = chp.xml(fonts, style_id);
    if !rpr.is_empty() {
        x += &format!("<w:rPr>{rpr}</w:rPr>");
    }
    x += "</w:lvl>";
    (Lvl { xml: x, blank: nf == 0xFF && text.is_empty() }, p - o)
}

/// Returns numbering.xml, or an empty string when the document has no lists.
/// Also returns the number of LFOs (valid `w:numId` are 1..=n).
pub fn numbering_xml(t: &[u8], lst: (u32, u32), lfo: (u32, u32), fonts: &[String], style_id: &dyn Fn(u16) -> String) -> (String, std::collections::HashSet<(u32, u8)>) {
    // The LVLs follow the PlfLst in the table stream, outside the size the Fib gives for it
    let d = slice(t, lst.0 as usize, t.len());
    if lst.1 < 2 || lfo.1 < 4 {
        return (String::new(), Default::default());
    }
    let clst = u16_at(d, 0) as usize;
    let mut o = 2;
    struct L {
        lsid: i32,
        simple: bool,
    }
    let mut ls = Vec::new();
    for _ in 0..clst {
        ls.push(L { lsid: i32_at(d, o), simple: u8_at(d, o + 26) & 1 != 0 });
        o += 28;
    }
    let mut xml = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><w:numbering xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">");
    let mut abs_levels: Vec<Vec<Lvl>> = Vec::new();
    let mut blank = std::collections::HashSet::new();
    for l in &ls {
        let n = if l.simple { 1 } else { 9 };
        let mut lv = Vec::new();
        for i in 0..n {
            if o >= d.len() {
                break;
            }
            let (lvl, used) = read_lvl(d, o, i, fonts, style_id);
            o += used;
            lv.push(lvl);
        }
        abs_levels.push(lv);
    }
    for (i, l) in ls.iter().enumerate() {
        xml += &format!("<w:abstractNum w:abstractNumId=\"{}\" w:nsid=\"{:08X}\"><w:multiLevelType w:val=\"{}\"/>", i, l.lsid as u32, if l.simple { "singleLevel" } else { "multilevel" });
        for lv in &abs_levels[i] {
            xml += &lv.xml;
        }
        xml += "</w:abstractNum>";
    }
    // PlfLfo: lfoMac, LFO[lfoMac] (16 bytes), then LFOData for each
    // LFOData follows the LFO array, outside the size the Fib gives for the PlfLfo
    let f = slice(t, lfo.0 as usize, t.len());
    let n = u32_at(f, 0) as usize;
    let n = n.min(f.len() / 16);
    let mut p = 4 + n * 16;
    for k in 0..n {
        let lsid = i32_at(f, 4 + k * 16);
        let clfolvl = u8_at(f, 4 + k * 16 + 12) as usize;
        let abs = ls.iter().position(|l| l.lsid == lsid).unwrap_or(0);
        xml += &format!("<w:num w:numId=\"{}\"><w:abstractNumId w:val=\"{}\"/>", k + 1, abs);
        for (i, lv) in abs_levels.get(abs).into_iter().flatten().enumerate() {
            if lv.blank {
                blank.insert(((k + 1) as u32, i as u8));
            }
        }
        // LFOData: cp (4 bytes), then rgLfoLvl
        p += 4;
        for _ in 0..clfolvl {
            let start = i32_at(f, p);
            let fl = u32_at(f, p + 4);
            let ilvl = fl & 0xF;
            let f_start = fl & 0x10 != 0;
            let f_fmt = fl & 0x20 != 0;
            p += 8;
            xml += &format!("<w:lvlOverride w:ilvl=\"{ilvl}\">");
            if f_start {
                xml += &format!("<w:startOverride w:val=\"{start}\"/>");
            }
            if f_fmt {
                let (lvl, used) = read_lvl(f, p, ilvl as usize, fonts, style_id);
                p += used;
                xml += &lvl.xml;
            }
            xml += "</w:lvlOverride>";
        }
        xml += "</w:num>";
    }
    xml += "</w:numbering>";
    (xml, blank)
}

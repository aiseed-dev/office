//! Fonts, number formats, cell formats (XF) and the palette: the formatting
//! records of the workbook globals, turned into the model's `CellFormat`.
//!
//! [MS-XLS] 2.4.122 Font, 2.4.126 Format, 2.4.353 XF (with its CellXF), 2.4.188
//! Palette, 2.5.161 Icv.

use super::rec::{Rec, R};
use book::{BStyle, Borders, CellFormat, Edge, HAlign, VAlign};
use std::collections::HashMap;

/// The default palette: Icv 0x00..0x3F (2.5.161). Entries 8 to 63 can be
/// replaced by a Palette record.
const PALETTE: [&str; 64] = [
    "000000", "FFFFFF", "FF0000", "00FF00", "0000FF", "FFFF00", "FF00FF", "00FFFF",
    "000000", "FFFFFF", "FF0000", "00FF00", "0000FF", "FFFF00", "FF00FF", "00FFFF",
    "800000", "008000", "000080", "808000", "800080", "008080", "C0C0C0", "808080",
    "9999FF", "993366", "FFFFCC", "CCFFFF", "660066", "FF8080", "0066CC", "CCCCFF",
    "000080", "FF00FF", "FFFF00", "00FFFF", "800080", "800000", "008080", "0000FF",
    "00CCFF", "CCFFFF", "CCFFCC", "FFFF99", "99CCFF", "FF99CC", "CC99FF", "FFCC99",
    "3366FF", "33CCCC", "99CC00", "FFCC00", "FF9900", "FF6600", "666699", "969696",
    "003366", "339966", "003300", "333300", "993300", "993366", "333399", "333333",
];

#[derive(Debug, Clone, Default)]
pub struct Font {
    pub name: String,
    /// Height in points times 100
    pub size_c: u32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub subscript: bool,
    pub icv: u16,
}

#[derive(Debug, Clone, Default)]
pub struct Xf {
    pub ifnt: u16,
    pub ifmt: u16,
    pub locked: bool,
    pub hidden: bool,
    pub is_style: bool,
    pub alc: u8,
    pub wrap: bool,
    pub alcv: u8,
    pub trot: u8,
    pub indent: u8,
    pub shrink: bool,
    pub read_order: u8,
    pub dg: [u8; 4], // left, right, top, bottom
    pub icv_lr: [u8; 2],
    pub icv_tb: [u8; 2],
    pub diag_bits: u8,
    pub icv_diag: u8,
    pub dg_diag: u8,
    pub fls: u8,
    pub icv_fore: u8,
    pub icv_back: u8,
}

#[derive(Debug, Default)]
pub struct Styles {
    pub fonts: Vec<Font>,
    pub formats: HashMap<u16, String>,
    pub xfs: Vec<Xf>,
    palette: Vec<String>,
    /// The code page of the file (2.4.52); 932 is Shift JIS
    pub codepage: u16,
}

impl Styles {
    pub fn new() -> Styles {
        Styles { palette: PALETTE.iter().map(|s| s.to_string()).collect(), ..Default::default() }
    }

    /// Font record (2.4.122): height in twips, flags, color, weight, escapement,
    /// underline, family, charset, name
    pub fn font(&mut self, rec: &Rec) {
        let mut r = R::of(rec);
        let dy = r.u16();
        let grbit = r.u16();
        let icv = r.u16();
        let bls = r.u16();
        let sss = r.u16();
        let uls = r.u8();
        r.skip(3); // family, charset, reserved
        let name = r.short_str();
        self.fonts.push(Font {
            name,
            size_c: dy as u32 * 5, // twips / 20 * 100
            bold: bls >= 700,
            italic: grbit & 0x0002 != 0,
            strike: grbit & 0x0008 != 0,
            underline: uls != 0,
            subscript: sss == 2,
            icv,
        });
    }

    /// The font a FontIndex (2.5.129) names: the record with index 4 does not exist
    pub fn font_at(&self, ifnt: u16) -> Option<&Font> {
        let i = match ifnt {
            0..=3 => ifnt as usize,
            4 => 0,
            n => n as usize - 1,
        };
        self.fonts.get(i)
    }

    /// Format record (2.4.126)
    pub fn format(&mut self, rec: &Rec) {
        let mut r = R::of(rec);
        let id = r.u16();
        let s = r.xl_str();
        self.formats.insert(id, s);
    }

    /// Palette record (2.4.188): count, then red, green, blue, 0 for each color
    pub fn palette(&mut self, rec: &Rec) {
        let mut r = R::of(rec);
        let n = r.u16() as usize;
        for i in 0..n.min(56) {
            if r.rem() < 4 {
                break;
            }
            let (red, green, blue) = (r.u8(), r.u8(), r.u8());
            r.skip(1);
            self.palette[8 + i] = format!("{red:02X}{green:02X}{blue:02X}");
        }
    }

    /// XF record (2.4.353): 20 bytes
    pub fn xf(&mut self, rec: &Rec) {
        let mut r = R::of(rec);
        let mut x = Xf { ifnt: r.u16(), ifmt: r.u16(), ..Default::default() };
        let f = r.u16();
        x.locked = f & 1 != 0;
        x.hidden = f & 2 != 0;
        x.is_style = f & 4 != 0;
        let a = r.u8();
        x.alc = a & 7;
        x.wrap = a & 8 != 0;
        x.alcv = (a >> 4) & 7;
        x.trot = r.u8();
        let b = r.u8();
        x.indent = b & 0x0F;
        x.shrink = b & 0x10 != 0;
        x.read_order = (b >> 6) & 3;
        r.skip(1); // the fAtr* bits: the values of a cell XF are complete without them
        let bd = r.u16();
        x.dg = [(bd & 0xF) as u8, ((bd >> 4) & 0xF) as u8, ((bd >> 8) & 0xF) as u8, ((bd >> 12) & 0xF) as u8];
        let c1 = r.u16();
        x.icv_lr = [(c1 & 0x7F) as u8, ((c1 >> 7) & 0x7F) as u8];
        x.diag_bits = ((c1 >> 14) & 3) as u8;
        let c2 = r.u32();
        x.icv_tb = [(c2 & 0x7F) as u8, ((c2 >> 7) & 0x7F) as u8];
        x.icv_diag = ((c2 >> 14) & 0x7F) as u8;
        x.dg_diag = ((c2 >> 21) & 0xF) as u8;
        x.fls = ((c2 >> 26) & 0x3F) as u8;
        let c3 = r.u16();
        x.icv_fore = (c3 & 0x7F) as u8;
        x.icv_back = ((c3 >> 7) & 0x7F) as u8;
        self.xfs.push(x);
    }

    /// An Icv (2.5.161) as RRGGBB; None for the automatic colors (0x40, 0x41, 0x7FFF)
    pub fn color(&self, icv: u16) -> Option<String> {
        if icv >= 0x40 {
            return None;
        }
        self.palette.get(icv as usize).cloned()
    }

    fn number_format(&self, ifmt: u16) -> Option<String> {
        if let Some(f) = self.formats.get(&ifmt) {
            return (f != "General").then(|| f.clone());
        }
        builtin_format(ifmt, self.codepage == 932)
    }

    /// The model's format of the XF with this index
    pub fn cell_format(&self, ixfe: usize) -> CellFormat {
        let Some(x) = self.xfs.get(ixfe) else { return CellFormat::default() };
        let f = self.font_at(x.ifnt).cloned().unwrap_or_default();
        let std_size = self.fonts.first().map(|f| f.size_c);
        let mut cf = CellFormat {
            bold: f.bold,
            italic: f.italic,
            underline: f.underline,
            strike: f.strike,
            subscript: f.subscript,
            font: (!f.name.is_empty()).then(|| f.name.clone()),
            // The size of the standard font is "not stated" (as the xlsx reader does)
            size_c: (f.size_c != 0 && Some(f.size_c) != std_size).then_some(f.size_c),
            color: self.color(f.icv),
            number_format: self.number_format(x.ifmt),
            unlocked: !x.locked,
            formula_hidden: x.hidden,
            ..Default::default()
        };
        cf.align = match x.alc {
            1 => HAlign::Left,
            2 => HAlign::Center,
            3 => HAlign::Right,
            5 => HAlign::Justify,
            6 => HAlign::CenterContinuous,
            7 => HAlign::Distribute,
            _ => HAlign::General, // 0 general, 4 fill
        };
        cf.valign = match x.alcv {
            0 => VAlign::Top,
            1 => VAlign::Middle,
            4 => VAlign::Distribute,
            _ => VAlign::Bottom, // 2 bottom, 3 justify
        };
        cf.wrap = x.wrap;
        cf.shrink = x.shrink;
        cf.indent = x.indent;
        cf.rtl_text = x.read_order == 2;
        cf.rotation = (x.trot != 0).then_some(x.trot as i32);
        let edge = |dg: u8, icv: u8| -> Edge {
            match border_style(dg) {
                Some(style) => Edge { on: true, style, color: self.color(icv as u16).and_then(|c| u32::from_str_radix(&c, 16).ok()) },
                None => Edge::OFF,
            }
        };
        cf.borders = Borders {
            left: edge(x.dg[0], x.icv_lr[0]),
            right: edge(x.dg[1], x.icv_lr[1]),
            top: edge(x.dg[2], x.icv_tb[0]),
            bottom: edge(x.dg[3], x.icv_tb[1]),
            diag: if x.diag_bits != 0 { edge(x.dg_diag, x.icv_diag) } else { Edge::OFF },
            diag_down: x.diag_bits & 1 != 0,
            diag_up: x.diag_bits & 2 != 0,
            themes: [None; 5],
        };
        if x.fls != 0 {
            let fore = self.color(x.icv_fore as u16);
            if x.fls == 1 {
                cf.fill = fore;
            } else if let Some(name) = fill_pattern_name(x.fls) {
                cf.fill = fore;
                cf.fill_bg = self.color(x.icv_back as u16);
                cf.fill_pattern = Some(name.to_string());
            }
        }
        cf
    }
}

/// BorderStyle (the dg fields of CellXF, 2.4.353) to the model's line type; None for no line
fn border_style(dg: u8) -> Option<BStyle> {
    Some(match dg {
        1 => BStyle::Thin,
        2 => BStyle::Medium,
        3 => BStyle::Dashed,
        4 => BStyle::Dotted,
        5 => BStyle::Thick,
        6 => BStyle::Double,
        7 => BStyle::Hair,
        8 => BStyle::MediumDashed,
        9 => BStyle::DashDot,
        10 => BStyle::MediumDashDot,
        11 => BStyle::DashDotDot,
        12 => BStyle::MediumDashDotDot,
        13 => BStyle::SlantDashDot,
        _ => return None,
    })
}

/// FillPattern (the fls field of CellXF, 2.4.353) to the name of `patternFill@patternType` (ECMA-376 18.18.55)
fn fill_pattern_name(fls: u8) -> Option<&'static str> {
    Some(match fls {
        2 => "mediumGray",
        3 => "darkGray",
        4 => "lightGray",
        5 => "darkHorizontal",
        6 => "darkVertical",
        7 => "darkDown",
        8 => "darkUp",
        9 => "darkGrid",
        10 => "darkTrellis",
        11 => "lightHorizontal",
        12 => "lightVertical",
        13 => "lightDown",
        14 => "lightUp",
        15 => "lightGrid",
        16 => "lightTrellis",
        17 => "gray125",
        18 => "gray0625",
        _ => return None,
    })
}

/// The number formats that have a number only (2.4.126: 0 to 49 are built in,
/// 164 and above come from Format records). The dates 14, 20 and 22 are the
/// ones the xlsx reader gives (yyyy/mm/dd). 27 to 36 and 50 to 58 depend on
/// the language of Excel that wrote the file; they are read for Japanese
/// (code page 932) and left out for others.
pub fn builtin_format(id: u16, japanese: bool) -> Option<String> {
    Some(
        match id {
            1 => "0",
            2 => "0.00",
            3 => "#,##0",
            4 => "#,##0.00",
            5 => "\"$\"#,##0_);(\"$\"#,##0)",
            6 => "\"$\"#,##0_);[Red](\"$\"#,##0)",
            7 => "\"$\"#,##0.00_);(\"$\"#,##0.00)",
            8 => "\"$\"#,##0.00_);[Red](\"$\"#,##0.00)",
            9 => "0%",
            10 => "0.00%",
            11 => "0.00E+00",
            12 => "# ?/?",
            13 => "# ??/??",
            14 => "yyyy/mm/dd",
            15 => "d-mmm-yy",
            16 => "d-mmm",
            17 => "mmm-yy",
            18 => "h:mm AM/PM",
            19 => "h:mm:ss AM/PM",
            20 => "h:mm",
            21 => "h:mm:ss",
            22 => "yyyy/mm/dd h:mm",
            37 => "#,##0_);(#,##0)",
            38 => "#,##0_);[Red](#,##0)",
            39 => "#,##0.00_);(#,##0.00)",
            40 => "#,##0.00_);[Red](#,##0.00)",
            41 => "_(* #,##0_);_(* (#,##0);_(* \"-\"_);_(@_)",
            42 => "_(\"$\"* #,##0_);_(\"$\"* (#,##0);_(\"$\"* \"-\"_);_(@_)",
            43 => "_(* #,##0.00_);_(* (#,##0.00);_(* \"-\"??_);_(@_)",
            44 => "_(\"$\"* #,##0.00_);_(\"$\"* (#,##0.00);_(\"$\"* \"-\"??_);_(@_)",
            45 => "mm:ss",
            46 => "[h]:mm:ss",
            47 => "mm:ss.0",
            48 => "##0.0E+0",
            49 => "@",
            27 | 36 | 50 | 57 if japanese => "[$-411]ge.m.d",
            28 | 29 | 51 | 54 | 58 if japanese => "[$-411]ggge\"年\"m\"月\"d\"日\"",
            30 if japanese => "m/d/yy",
            31 if japanese => "yyyy\"年\"m\"月\"d\"日\"",
            32 if japanese => "h\"時\"mm\"分\"",
            33 if japanese => "h\"時\"mm\"分\"ss\"秒\"",
            34 | 52 | 55 if japanese => "yyyy\"年\"m\"月\"",
            35 | 53 | 56 if japanese => "m\"月\"d\"日\"",
            _ => return None,
        }
        .to_string(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn font_index_four_does_not_exist() {
        let mut s = Styles::new();
        for n in ["a", "b", "c", "d", "e"] {
            s.fonts.push(Font { name: n.into(), ..Default::default() });
        }
        assert_eq!(s.font_at(3).unwrap().name, "d");
        assert_eq!(s.font_at(5).unwrap().name, "e");
    }

    #[test]
    fn palette_icv() {
        let s = Styles::new();
        assert_eq!(s.color(2).as_deref(), Some("FF0000"));
        assert_eq!(s.color(0x40), None);
        assert_eq!(s.color(0x7FFF), None);
    }
}

//! **How the lines on and round text look**: the kind and the colour of an underline (`w:u`,
//! ECMA-376 17.3.2.40), a double strikethrough (`w:dstrike`, 17.3.2.9) and the border of a run
//! (`w:bdr`, 17.3.2.4). The model keeps them as the docx elements ([`CharFormat::u_kept`],
//! [`CharFormat::rpr_raw`]), also those read from an odt; this module reads them for the drawing

use crate::{CharFormat, KeptAttrs};

/// The pattern of an underline
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum UlStyle {
    #[default]
    Solid,
    Dotted,
    Dash,
    LongDash,
    DotDash,
    DotDotDash,
    Wave,
}

impl UlStyle {
    /// Line, gap, line, gap … in widths of the line, as LibreOffice 26.8.3.1 draws them (MEASURED
    /// 2026-12-26; ECMA-376 gives no lengths). Empty for a line without gaps
    pub fn dashes(self) -> &'static [f32] {
        match self {
            UlStyle::Solid | UlStyle::Wave => &[],
            UlStyle::Dotted => &[1.0, 1.0],
            UlStyle::Dash => &[4.0, 2.0],
            UlStyle::LongDash => &[8.0, 2.0],
            UlStyle::DotDash => &[4.0, 2.0, 1.0, 2.0],
            UlStyle::DotDotDash => &[4.0, 2.0, 1.0, 2.0, 1.0, 2.0],
        }
    }
}

/// The lines of a run that are not a plain single one in the colour of the text
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct TextDeco {
    pub style: UlStyle,
    pub heavy: bool,
    pub double: bool,
    /// `RRGGBB`; `None` is the colour of the text
    pub color: Option<String>,
    pub double_strike: bool,
}

/// The border of a run
#[derive(Debug, Clone, PartialEq)]
pub struct CharBorder {
    pub w_pt: f32,
    pub pad_pt: f32,
    pub color: Option<String>,
}

/// ST_Underline (17.18.99) by pattern, heavy, double
const KINDS: &[(&str, UlStyle, bool, bool)] = &[
    ("single", UlStyle::Solid, false, false),
    ("words", UlStyle::Solid, false, false),
    ("double", UlStyle::Solid, false, true),
    ("thick", UlStyle::Solid, true, false),
    ("dotted", UlStyle::Dotted, false, false),
    ("dottedHeavy", UlStyle::Dotted, true, false),
    ("dash", UlStyle::Dash, false, false),
    ("dashedHeavy", UlStyle::Dash, true, false),
    ("dashLong", UlStyle::LongDash, false, false),
    ("dashLongHeavy", UlStyle::LongDash, true, false),
    ("dotDash", UlStyle::DotDash, false, false),
    ("dashDotHeavy", UlStyle::DotDash, true, false),
    ("dotDotDash", UlStyle::DotDotDash, false, false),
    ("dashDotDotHeavy", UlStyle::DotDotDash, true, false),
    ("wave", UlStyle::Wave, false, false),
    ("wavyHeavy", UlStyle::Wave, true, false),
    ("wavyDouble", UlStyle::Wave, false, true),
];

/// The name ST_Underline has for a pattern
pub fn underline_name(style: UlStyle, heavy: bool, double: bool) -> &'static str {
    KINDS.iter().filter(|k| k.0 != "words").find(|k| (k.1, k.2, k.3) == (style, heavy, double))
        .or_else(|| KINDS.iter().find(|k| k.1 == style))
        .map_or("single", |k| k.0)
}

fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let i = tag.find(&format!(" {name}=\""))? + name.len() + 3;
    Some(&tag[i..i + tag[i..].find('"')?])
}

fn hex(v: &str) -> Option<String> {
    (v.len() == 6 && v.bytes().all(|b| b.is_ascii_hexdigit())).then(|| v.to_ascii_uppercase())
}

impl CharFormat {
    fn u_attr(&self, name: &str) -> Option<&str> {
        self.u_kept.as_deref()?.attrs.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }

    fn raw(&self, name: &str) -> Option<&str> {
        self.rpr_raw.as_deref()?.iter().find(|(n, _)| n == name).map(|(_, x)| x.as_str())
    }

    /// Whether the character `c` of this run is underlined: `words` leaves out the spaces
    pub fn underlines(&self, c: char) -> bool {
        self.underline && !(c.is_whitespace() && self.u_attr("w:val") == Some("words"))
    }

    /// The look of the lines on this run, `None` for plain ones
    pub fn deco(&self) -> Option<TextDeco> {
        let double_strike = self.raw("w:dstrike").is_some_and(|x| !matches!(attr(x, "w:val"), Some("0" | "false" | "off")));
        let kept: Option<&KeptAttrs> = self.u_kept.as_deref().filter(|_| self.underline);
        if kept.is_none() && !double_strike {
            return None;
        }
        let mut d = TextDeco { double_strike, ..Default::default() };
        if kept.is_some() {
            if let Some(k) = self.u_attr("w:val").and_then(|v| KINDS.iter().find(|k| k.0 == v)) {
                (d.style, d.heavy, d.double) = (k.1, k.2, k.3);
            }
            d.color = self.u_attr("w:color").and_then(hex).filter(|c| self.color.as_ref() != Some(c));
        }
        (d != TextDeco::default()).then_some(d)
    }

    /// The border round this run. Runs beside each other with the same border share it (17.3.2.4)
    pub fn border(&self) -> Option<CharBorder> {
        let x = self.raw("w:bdr")?;
        if matches!(attr(x, "w:val"), None | Some("none" | "nil")) {
            return None;
        }
        // (`w:sz` is in eighths of a point, 17.18.2)
        let n = |k: &str| attr(x, k).and_then(|v| v.parse::<f32>().ok());
        Some(CharBorder {
            w_pt: (n("w:sz").unwrap_or(4.0) / 8.0).clamp(0.25, 12.0),
            pad_pt: n("w:space").unwrap_or(0.0).max(0.0),
            color: attr(x, "w:color").and_then(hex),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fmt(u: &[(&str, &str)], raw: &[(&str, &str)]) -> CharFormat {
        let own = |l: &[(&str, &str)]| l.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect::<Vec<_>>();
        CharFormat {
            underline: !u.is_empty(),
            u_kept: (!u.is_empty()).then(|| Box::new(KeptAttrs { attrs: own(u), at: None })),
            rpr_raw: (!raw.is_empty()).then(|| std::sync::Arc::new(own(raw))),
            ..Default::default()
        }
    }

    #[test]
    fn the_look_of_an_underline_is_read_from_what_the_file_says() {
        assert_eq!(fmt(&[("w:val", "single"), ("w:color", "auto")], &[]).deco(), None);
        let d = fmt(&[("w:val", "dashedHeavy"), ("w:color", "ff0000")], &[]).deco().unwrap();
        assert_eq!((d.style, d.heavy, d.double, d.color.as_deref()), (UlStyle::Dash, true, false, Some("FF0000")));
        // Not underlined any more: what the file said does not count
        assert_eq!(CharFormat { underline: false, ..fmt(&[("w:val", "double")], &[]) }.deco(), None);
        let w = fmt(&[("w:val", "words")], &[]);
        assert!(w.underlines('a') && !w.underlines(' ') && w.deco().is_none());
        for k in KINDS.iter().filter(|k| k.0 != "words") {
            assert_eq!(underline_name(k.1, k.2, k.3), k.0);
        }
        assert!(fmt(&[], &[("w:dstrike", "<w:dstrike/>")]).deco().unwrap().double_strike);
        assert_eq!(fmt(&[], &[("w:dstrike", r#"<w:dstrike w:val="0"/>"#)]).deco(), None);
    }

    #[test]
    fn the_border_of_a_run_is_read() {
        let b = |x: &str| fmt(&[], &[("w:bdr", x)]).border();
        assert_eq!(b(r#"<w:bdr w:val="single" w:sz="4" w:space="1" w:color="auto"/>"#), Some(CharBorder { w_pt: 0.5, pad_pt: 1.0, color: None }));
        assert_eq!(b(r#"<w:bdr w:val="none" w:sz="0" w:space="0"/>"#), None);
    }
}

//! Where the properties of an odt's paragraphs and runs live.
//!
//! A named style holds what it states in `StyleInfo::look` and `StyleInfo::para`, with the
//! style it is based on in `based_on`, and the default style in `Document::odf_default`. A
//! paragraph or a run holds only what its own automatic style says over the named styles it
//! stands on; `typeset::theme::compose` puts the styles under it (style, then paragraph, as for
//! a docx), so an edited style reaches every paragraph that stands on it.
//!
//! What is held in the layers: of a paragraph the alignment, the space above and below, the line
//! height and the indents (the three indents are one group: a paragraph that states one states
//! all, as LibreOffice keeps them in one item); of a run the weight, the slant, the underline,
//! the strike-through, the colour, the size and the face (Western and East Asian apart where the
//! file says them apart). Everything else a paragraph or a run has (tab stops, line breaking
//! rules, borders, the language, the position and the like) is worked out when the file is read,
//! as before, and a style that says it keeps the definition in `StyleInfo::odf`. A paragraph
//! whose named style the file does not define (LibreOffice's built-in ones) holds everything.

use super::*;
use typeset::{StyleLook, StyleParaLook};

impl Conv {
    /// The look a set of text properties states, for the styles
    pub(crate) fn style_look_of(&self, tp: &Props) -> StyleLook {
        let weight = |k: &str| tp.get(k).map(|v| v == "bold" || v.parse::<u32>().is_ok_and(|n| n >= 600));
        let slant = |k: &str| tp.get(k).map(|v| v == "italic" || v == "oblique");
        let on = |k: &str| tp.get(k).map(|v| v != "none");
        let auto_colour = tp.get("style:use-window-font-color").is_some_and(|v| v == "true");
        StyleLook {
            bold: weight("fo:font-weight"),
            bold_asian: weight("style:font-weight-asian"),
            italic: slant("fo:font-style"),
            italic_asian: slant("style:font-style-asian"),
            underline: on("style:text-underline-style"),
            strike: on("style:text-line-through-style"),
            size_pt: tp.get("fo:font-size").and_then(|v| len_pt(v)),
            size_asian_pt: tp.get("style:font-size-asian").and_then(|v| len_pt(v)),
            // The automatic colour wins over a colour stated in the same style, and stops the
            // colour of the styles it is based on (LibreOffice 25.2.3.2)
            color: if auto_colour { None } else { tp.get("fo:color").and_then(|v| color_of(v)) },
            color_auto: auto_colour,
            font: self.face_raw(tp, true),
            font_latin: self.face_raw(tp, false),
            lang: lang_tag(tp, false),
            lang_asian: lang_tag(tp, true),
            ..Default::default()
        }
    }

    /// The paragraph properties of a style with all it stands on. An indent in characters is
    /// worked out at the size the style gives its text (that of its own East Asian text for `ic`,
    /// also when the indent comes from a style above with another size; MEASURED on LibreOffice
    /// 26.8.3.1, 2026-12-26), and is kept as it was under its own name (`loext:`)
    pub(crate) fn para_pp(&self, name: &str) -> Props {
        self.lengths_of(self.st.props("paragraph", name, "para"), name)
    }

    fn lengths_of(&self, mut pp: Props, name: &str) -> Props {
        for (own, fo) in CHAR_INDENTS {
            let Some((v, (n, asian))) = pp.get(fo).and_then(|v| Some((v.clone(), in_characters(v)?))) else { continue };
            let size = self.style_run(name, None, asian).size_pt.unwrap_or(self.doc.base_pt());
            pp.insert(fo.to_string(), format!("{:.3}pt", n * size));
            pp.insert(own.to_string(), v);
        }
        pp
    }

    /// What a paragraph style states itself. An indent in characters that it gets from a style with
    /// text of another size is another length here, so the style states it too
    fn own_para_pp(&self, name: &str) -> Props {
        let mut own = self.st.own_props("paragraph", name, "para");
        let all = self.para_pp(name);
        let above = self.st.style("paragraph", name).and_then(|s| s.parent.as_deref()).map(|p| self.para_pp(p)).unwrap_or_default();
        for (chars, fo) in CHAR_INDENTS {
            if all.contains_key(chars) && !own.contains_key(fo) && above.get(fo) != all.get(fo) {
                own.insert(fo.to_string(), all[chars].clone());
            }
        }
        self.lengths_of(own, name)
    }

    /// The paragraph look a set of paragraph properties states, for the styles
    pub(crate) fn para_look_of(&self, pp: &Props) -> StyleParaLook {
        let mut l = StyleParaLook {
            align: pp.get("fo:text-align").map(|v| match v.as_str() {
                "center" => Align::Center,
                "end" | "right" => Align::Right,
                "justify" => justified(pp),
                _ => Align::Left,
            }),
            space_before_pt: pp.get("fo:margin-top").and_then(|v| twips_pt(v)),
            space_after_pt: pp.get("fo:margin-bottom").and_then(|v| twips_pt(v)),
            left_twips: pp.get("fo:margin-left").and_then(|v| len_twips(v)),
            right_twips: pp.get("fo:margin-right").and_then(|v| len_twips(v)),
            first_line_twips: pp.get("fo:text-indent").and_then(|v| len_twips(v)),
            ..Default::default()
        };
        if let Some(v) = pp.get("fo:line-height") {
            if let Some(pc) = v.strip_suffix('%') {
                l.line_spacing = pc.trim().parse::<f32>().ok().map(|x| x / 100.0);
            } else if let Some(pt) = twips_pt(v).filter(|pt| *pt > 0.0) {
                l.line_pt = Some((pt, true));
            }
        } else if let Some(pt) = pp.get("style:line-height-at-least").and_then(|v| twips_pt(v)) {
            l.line_pt = Some((pt, false));
        }
        // The line breaking rules (each one is an item of its own in LibreOffice)
        match pp.get("style:line-break").map(String::as_str) {
            Some("strict") => l.flags.kinsoku = Some(true),
            Some("normal") => l.flags.kinsoku = Some(false),
            _ => {}
        }
        match pp.get("style:punctuation-wrap").map(String::as_str) {
            Some("hanging") => l.flags.overflow_punct = Some(true),
            Some("simple") => l.flags.overflow_punct = Some(false),
            _ => {}
        }
        l.no_grid = pp.get("style:snap-to-layout-grid").map(|v| v == "false");
        match pp.get("style:text-autospace").map(String::as_str) {
            Some("none") => (l.auto_space_de, l.auto_space_dn) = (Some(false), Some(false)),
            Some(_) => (l.auto_space_de, l.auto_space_dn) = (Some(true), Some(true)),
            None => {}
        }
        // The borders and the room inside them are one item
        l.border = border_of_props(pp);
        l
    }

    /// What a named style states, in the terms of the model
    pub(crate) fn style_looks(&self, family: &str, name: &str) -> (StyleLook, StyleParaLook) {
        let look = self.style_look_of(&self.st.own_props(family, name, "text"));
        let mut para = if family == "paragraph" { self.para_look_of(&self.own_para_pp(name)) } else { StyleParaLook::default() };
        if family == "paragraph" {
            para.tab_stops = self.style_tabs(name);
            para.tabs_stated = self.st.style(family, name).is_some_and(|s| s.tabs.is_some());
        }
        (look, para)
    }

    /// The tab stops a named paragraph style gives its paragraphs, counted from the margin (as the
    /// model counts them): the nearest style that has any, from the left indent of this style when
    /// the file counts them from the indent
    pub(crate) fn style_tabs(&self, name: &str) -> Vec<TabStop> {
        let Some(t) = self.st.tabs("paragraph", name) else { return Vec::new() };
        let left = if self.tabs_relative { self.para_pp(name).get("fo:margin-left").and_then(|v| len_twips(v)).unwrap_or(0) } else { 0 };
        let mut v = tab_stops_of(t);
        for s in &mut v {
            s.twips += left;
        }
        v
    }

    /// What the default style of paragraphs states
    pub(crate) fn default_looks(&self) -> (StyleLook, StyleParaLook) {
        (self.style_look_of(&self.st.default_props("paragraph", "text")), self.para_look_of(&self.st.default_props("paragraph", "para")))
    }

    /// The named paragraph style a paragraph of this style name stands on, when the model carries
    /// its definition (the file defines it, or it is a built-in style of LibreOffice's that the
    /// file lacks). Not an automatic style
    pub(crate) fn layer_style(&self, sname: &str) -> Option<String> {
        if self.frozen {
            return None;
        }
        let mut named = self.st.named("paragraph", sname);
        // (An automatic style with no named style behind it, and no style at all, stand on
        // Standard)
        if self.st.style("paragraph", &named).is_none_or(|s| s.auto) {
            named = "Standard".to_string();
        }
        // (A file that defines no Standard gets an empty one when it is written, and its paragraphs
        // stand on it as they do on one that is defined)
        match self.st.style("paragraph", &named) {
            // (A built-in style of LibreOffice's that the paragraph uses is carried with the
            // file's styles, as the writer puts it into the file)
            Some(s) if s.builtin => {
                self.pool_used.borrow_mut().insert(named.clone());
                Some(named)
            }
            Some(s) => (!s.auto).then_some(named),
            None => (named == "Standard").then_some(named),
        }
    }

    /// Leave to the styles what a paragraph only has from them. `p` holds what its styles gave
    /// it (read the way it always was); what is left is what the paragraph's own automatic
    /// style states over its named style `named`. `in_list`: the level of a list gives the
    /// indents, which the paragraph keeps. `line_fixed`: the height of the line was set for a
    /// shape in it
    pub(crate) fn unlayer_para(&self, p: &mut Paragraph, sname: &str, named: &str, in_list: bool, line_fixed: bool) {
        let eff = self.para_pp(sname);
        let base = self.para_pp(named);
        // (A length that is the same in other units, as 0.5cm and 14.17pt, is the same)
        let own = |k: &str| match (eff.get(k), base.get(k)) {
            (Some(a), Some(b)) if a != b => match (twips_pt(a), twips_pt(b)) {
                (Some(x), Some(y)) => (x - y).abs() > 0.02,
                _ => true,
            },
            (a, b) => a != b,
        };
        if !own("fo:text-align") && !own("fo:text-align-last") {
            p.align = Align::Left;
            p.align_explicit = false;
        }
        if !own("fo:margin-top") {
            p.space_before_pt = 0.0;
            p.before_explicit = false;
        }
        if !own("fo:margin-bottom") {
            p.space_after_pt = 0.0;
            p.after_explicit = false;
        }
        if line_fixed {
            // The height was set for a shape in the line; what the file itself said of the line
            // height (a paragraph that says 100% over its style) is still its own
            p.line_explicit = own("fo:line-height") || own("style:line-height-at-least");
        } else {
            if own("fo:line-height") || own("style:line-height-at-least") {
                p.line_explicit = p.line_spacing <= 0.0 && p.line_pt.is_none();
            } else {
                p.line_spacing = 0.0;
                p.line_pt = None;
            }
        }
        // The line breaking rules: items of their own
        if !own("style:line-break") {
            p.flags.kinsoku = None;
        }
        if !own("style:punctuation-wrap") {
            p.flags.overflow_punct = None;
        }
        if !own("style:snap-to-layout-grid") {
            p.no_grid = None;
        }
        if !own("style:text-autospace") {
            p.auto_space_de = None;
            p.auto_space_dn = None;
        } else if p.auto_space_de.is_none() {
            // (Said, and not "none": the paragraph turns the spacing on over a style that has it off)
            p.auto_space_de = Some(true);
            p.auto_space_dn = Some(true);
        }
        // The borders and the room inside them are one item: a paragraph that says one of them
        // keeps all of them (the ones it takes from its style are in `p.border` already)
        let border_keys: Vec<&String> = eff.keys().chain(base.keys()).filter(|k| k.starts_with("fo:border") || k.starts_with("fo:padding")).collect();
        if border_keys.into_iter().any(|k| own(k)) {
            p.border_explicit = true;
        } else {
            p.border = Default::default();
            p.boxed = false;
            p.border_explicit = false;
        }
        // The tab stops: one list. A paragraph that has the list of its style leaves it to the style
        if p.tab_stops == self.style_tabs(named) {
            p.tab_stops.clear();
            p.tabs_explicit = false;
        } else {
            p.tabs_explicit = true;
        }
        if !in_list && !(own("fo:margin-left") || own("fo:margin-right") || own("fo:text-indent")) {
            p.left_twips = 0;
            p.right_twips = 0;
            p.first_line_twips = 0;
            p.indent_explicit = false;
        } else if !in_list {
            p.indent_explicit = true;
        }
    }

    /// A run of a piece of text with the properties `look`, for Western or East Asian text. With
    /// `layer` (the text properties of the paragraph's named style) the run keeps only what it
    /// says over that style and its character style
    pub(crate) fn run_from(&self, text: String, look: &Props, asian: bool, layer: Option<&Props>) -> Run {
        let mut fmt = self.char_fmt(look, asian);
        let mut size_pt = self.size_of(look, asian);
        let mut font = self.face(look, asian);
        if let Some(under) = layer {
            let named = match look.get(CHAR_STYLE_KEY) {
                Some(c) => self.look(under, &[self.st.props("text", c, "text")]),
                None => under.clone(),
            };
            let n = self.char_fmt(&named, asian);
            for (mine, theirs, said) in [
                (&mut fmt.bold, n.bold, &mut fmt.explicit.bold),
                (&mut fmt.italic, n.italic, &mut fmt.explicit.italic),
                (&mut fmt.underline, n.underline, &mut fmt.explicit.underline),
                (&mut fmt.strike, n.strike, &mut fmt.explicit.strike),
            ] {
                if *mine == theirs {
                    *mine = false;
                } else {
                    *said = true;
                }
            }
            if fmt.color == n.color {
                fmt.color = None;
            } else {
                fmt.explicit.color = true;
            }
            // The language: a run that says another than its styles holds it, the default's too
            // (`en-US` over a style of another language)
            let (mine, theirs) = (lang_tag(look, asian), lang_tag(&named, asian));
            // (The default language over a style that states none is not stated: it is what the
            // text has anyway)
            let is_default = |t: &Option<String>| t.as_deref().is_some_and(|t| if asian { self.doc.lang_asian.as_deref() == Some(t) } else { t == "en-US" });
            fmt.lang = if mine == theirs || (theirs.is_none() && is_default(&mine)) { None } else { mine.or_else(|| (!asian).then(|| "en-US".to_string())) };
            if size_pt == self.size_of(&named, asian) {
                size_pt = None;
            }
            // (A face that names no family stays as the empty name, which stops the styles'
            // face; the composition turns it into no face)
            if self.face_raw(look, asian) == self.face_raw(&named, asian) {
                font = None;
            } else if font.is_none() {
                font = self.face_raw(look, asian);
            }
        }
        // (A run on a style that the file does not define holds everything itself)
        fmt.explicit.whole = layer.is_none();
        Run { text, size_pt, font, fmt }
    }
}

/// The language of text properties for Western or East Asian text, as a tag (`ja-JP`), or none
/// when they state none (`zxx`, "no language", counts as none)
pub(crate) fn lang_tag(tp: &Props, asian: bool) -> Option<String> {
    let (lk, ck) = if asian { ("style:language-asian", "style:country-asian") } else { ("fo:language", "fo:country") };
    let lang = tp.get(lk).map(|l| l.to_ascii_lowercase()).filter(|l| !l.is_empty() && l != "zxx")?;
    let country = tp.get(ck).map(|c| c.to_ascii_uppercase()).filter(|c| !c.is_empty() && c != "NONE");
    Some(match country {
        Some(c) => format!("{lang}-{c}"),
        None => lang,
    })
}

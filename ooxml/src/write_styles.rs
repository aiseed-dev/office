//! The styles that were added to a document (made with a button, or come with text that was copied
//! in another document), as `w:style` elements.

use super::read::esc;
use super::write::{own_list_index, sort_children, spec_num_id, style_props_xml, ListSpec, PPR_ORDER};
use typeset::{Document, ListKind, Paragraph, StyleInfo, StyleLook, StyleParaLook, TabKind};

/// The list a style names, as an item of it would be written: the list and its level
fn list_of(pl: &StyleParaLook) -> Option<(u32, u8, ListSpec)> {
    let list = pl.list.filter(|l| *l != ListKind::None)?;
    let id = pl.list_id.filter(|n| typeset::is_own_list_id(*n))?;
    let item = Paragraph {
        list,
        list_fmt: pl.list_fmt,
        list_text: pl.list_text.clone(),
        list_color: pl.list_color.clone(),
        list_size_pt: pl.list_size_pt,
        ..Default::default()
    };
    // The level the style states; else `%1.%2` is the mark of the second level
    let text = pl.list_text.as_deref().unwrap_or("").as_bytes();
    let of_text = || text.windows(2).filter(|w| w[0] == b'%' && (b'1'..=b'9').contains(&w[1])).map(|w| w[1] - b'1').max().unwrap_or(0);
    let level = pl.list_level.unwrap_or_else(of_text).min(8);
    Some((id, level, ListSpec::of(&item, true)?))
}

/// Makes the definitions of the lists that the added styles name, before the numbering part is
/// written. Whether there is one
pub(crate) fn define_lists(doc: &Document) -> bool {
    let mut any = false;
    for (id, level, spec) in doc.styles_new.iter().filter_map(|s| list_of(&s.para)) {
        own_list_index(id, level, Some(spec));
        any = true;
    }
    any
}

/// The added styles that `existing` (the styles part) does not have. `orig_num` tells that the
/// numbering part is the one of the original, with the lists added after its own
pub(crate) fn new_styles_xml(doc: &Document, existing: &str, orig_num: bool) -> String {
    let mut out = String::new();
    for s in &doc.styles_new {
        if existing.contains(&format!("w:styleId=\"{}\"", esc(&s.id))) {
            continue;
        }
        out.push_str(&format!(r#"<w:style w:type="{}" w:styleId="{}"><w:name w:val="{}"/>"#, esc(&s.kind), esc(&s.id), esc(&s.name)));
        out.push_str(&style_props_xml(s));
        out.push_str(&ppr(s, orig_num));
        out.push_str(&rpr(&s.look));
        out.push_str("</w:style>");
    }
    out
}

fn ppr(s: &StyleInfo, orig_num: bool) -> String {
    let pl = &s.para;
    let mut kids: Vec<(String, String)> = Vec::new();
    let mut put = |tag: &str, attrs: String| kids.push((format!("w:{tag}"), format!("<w:{tag}{attrs}/>")));
    let onoff = |v: bool| if v { String::new() } else { r#" w:val="0""#.to_string() };
    for (tag, v) in [
        ("keepNext", pl.keep_next), ("keepLines", pl.keep_lines), ("widowControl", pl.widow_control),
        ("autoSpaceDE", pl.auto_space_de), ("autoSpaceDN", pl.auto_space_dn), ("snapToGrid", pl.no_grid.map(|v| !v)),
        ("contextualSpacing", pl.contextual_spacing), ("kinsoku", pl.flags.kinsoku), ("wordWrap", pl.flags.word_wrap),
        ("overflowPunct", pl.flags.overflow_punct), ("topLinePunct", pl.flags.top_line_punct), ("bidi", pl.flags.bidi),
        ("adjustRightInd", pl.flags.adjust_right_ind), ("suppressAutoHyphens", pl.flags.suppress_hyphens),
        ("suppressLineNumbers", pl.flags.suppress_line_numbers),
    ] {
        if let Some(v) = v {
            put(tag, onoff(v));
        }
    }
    if let Some(n) = s.outline.filter(|n| (1..=9).contains(n)) {
        put("outlineLvl", format!(r#" w:val="{}""#, n - 1));
    }
    if let Some(c) = pl.shade.as_ref().or(s.look.fill.as_ref()) {
        put("shd", format!(r#" w:val="clear" w:color="auto" w:fill="{}""#, esc(c)));
    }
    // `w:spacing` (17.3.1.33): a height in points wins over a multiple
    let mut sp = String::new();
    let twips = |pt: f32| (pt * 20.0).round() as i32;
    for (name, v) in [("before", pl.space_before_pt), ("after", pl.space_after_pt)] {
        if let Some(v) = v {
            sp.push_str(&format!(r#" w:{name}="{}""#, twips(v)));
        }
    }
    for (name, v) in [("beforeAutospacing", pl.auto_before), ("afterAutospacing", pl.auto_after)] {
        if let Some(v) = v {
            sp.push_str(&format!(r#" w:{name}="{}""#, u8::from(v)));
        }
    }
    if let Some((pt, exact)) = pl.line_pt {
        sp.push_str(&format!(r#" w:line="{}" w:lineRule="{}""#, twips(pt), if exact { "exact" } else { "atLeast" }));
    } else if let Some(v) = pl.line_spacing {
        sp.push_str(&format!(r#" w:line="{}" w:lineRule="auto""#, (v * 240.0).round() as i32));
    }
    if !sp.is_empty() {
        put("spacing", sp);
    }
    // One step of an indent is two full-width characters, 480 twips. The indent of the list the
    // style names is stated too, as the definition written for the list has another
    let mut ind = String::new();
    if let Some(v) = pl.left_twips.or(pl.indent.map(|v| v as i32 * 480)).or(pl.list_left_twips) {
        ind.push_str(&format!(r#" w:left="{v}""#));
    }
    if let Some(v) = pl.right_twips {
        ind.push_str(&format!(r#" w:right="{v}""#));
    }
    match pl.first_line_twips.or(pl.list_first_twips) {
        Some(v) if v >= 0 => ind.push_str(&format!(r#" w:firstLine="{v}""#)),
        Some(v) => ind.push_str(&format!(r#" w:hanging="{}""#, -v)),
        None => {}
    }
    if !ind.is_empty() {
        put("ind", ind);
    }
    if let Some(a) = pl.align {
        let v = match a {
            typeset::Align::Left => "left",
            typeset::Align::Center => "center",
            typeset::Align::Right => "right",
            typeset::Align::Justify => "both",
            typeset::Align::Distribute => "distribute",
        };
        put("jc", format!(r#" w:val="{v}""#));
    }
    if let Some((id, level, spec)) = list_of(pl) {
        let num = spec_num_id(own_list_index(id, level, Some(spec)), orig_num);
        kids.push(("w:numPr".into(), format!(r#"<w:numPr><w:ilvl w:val="{level}"/><w:numId w:val="{num}"/></w:numPr>"#)));
    }
    if !pl.tab_stops.is_empty() {
        let tabs: String = pl.tab_stops.iter().map(|t| {
            let val = match t.kind {
                TabKind::Left => "left",
                TabKind::Center => "center",
                TabKind::Right => "right",
                TabKind::Decimal => "decimal",
            };
            let leader = match t.leader {
                None => "",
                Some('.') => r#" w:leader="dot""#,
                Some('\u{00B7}') => r#" w:leader="middleDot""#,
                Some('-') => r#" w:leader="hyphen""#,
                Some(_) => r#" w:leader="underscore""#,
            };
            format!(r#"<w:tab w:val="{val}"{leader} w:pos="{}"/>"#, t.twips)
        }).collect();
        kids.push(("w:tabs".into(), format!("<w:tabs>{tabs}</w:tabs>")));
    }
    if let Some(b) = pl.border.filter(|b| b.present()) {
        let sides: String = match b.pens_to_write() {
            Some(pens) => ["top", "left", "bottom", "right", "between"].into_iter().zip(pens).filter_map(|(side, pen)| {
                let attrs: String = pen?.attrs().into_iter().map(|(k, v)| format!(r#" {k}="{}""#, esc(&v))).collect();
                Some(format!("<w:{side}{attrs}/>"))
            }).collect(),
            None => [("top", b.top), ("left", b.left), ("bottom", b.bottom), ("right", b.right), ("between", b.between)].into_iter().filter(|x| x.1).map(|(side, _)| {
                format!(r#"<w:{side} w:val="single" w:sz="{}" w:space="{}" w:color="auto"/>"#, ((b.w_pt * 8.0).round() as i64).max(2), (b.space_pt.round() as i64).max(0))
            }).collect(),
        };
        kids.push(("w:pBdr".into(), format!("<w:pBdr>{sides}</w:pBdr>")));
    }
    if kids.is_empty() {
        return String::new();
    }
    sort_children(&mut kids, PPR_ORDER);
    format!("<w:pPr>{}</w:pPr>", kids.into_iter().map(|k| k.1).collect::<String>())
}

/// The `w:rPr` of a style, in the order of the schema (CT_RPr, ECMA-376 17.3.2.28)
fn rpr(l: &StyleLook) -> String {
    let mut r = String::new();
    // A style of the app names one face for all; one that came with a copy names the Latin one too
    let latin = l.font_latin.as_ref().or(l.font.as_ref());
    if let Some(f) = latin {
        r.push_str(&format!(r#"<w:rFonts w:ascii="{0}" w:hAnsi="{0}""#, esc(f)));
        if let Some(f) = &l.font {
            r.push_str(&format!(r#" w:eastAsia="{}""#, esc(f)));
        }
        r.push_str(&format!(r#" w:cs="{}"/>"#, esc(f)));
    }
    for (on, tag) in [(l.bold, "b"), (l.italic, "i"), (l.caps, "caps"), (l.strike, "strike")] {
        match on {
            Some(true) => r.push_str(&format!("<w:{tag}/>")),
            Some(false) => r.push_str(&format!(r#"<w:{tag} w:val="0"/>"#)),
            None => {}
        }
    }
    if let Some(c) = l.color.as_deref().or(l.color_auto.then_some("auto")) {
        r.push_str(&format!(r#"<w:color w:val="{}"/>"#, esc(c)));
    }
    if let Some(v) = l.spacing_pt {
        r.push_str(&format!(r#"<w:spacing w:val="{}"/>"#, (v * 20.0).round() as i32));
    }
    if let Some(v) = l.kern {
        r.push_str(&format!(r#"<w:kern w:val="{}"/>"#, (v * 2.0).round() as i32));
    }
    if let Some(pt) = l.size_pt {
        let half = (pt * 2.0).round() as i64;
        r.push_str(&format!(r#"<w:sz w:val="{half}"/><w:szCs w:val="{half}"/>"#));
    }
    if let Some(on) = l.underline {
        r.push_str(if on { r#"<w:u w:val="single"/>"# } else { r#"<w:u w:val="none"/>"# });
    }
    if l.lang.is_some() || l.lang_asian.is_some() {
        r.push_str("<w:lang");
        for (name, v) in [("val", &l.lang), ("eastAsia", &l.lang_asian)] {
            if let Some(v) = v {
                r.push_str(&format!(r#" w:{name}="{}""#, esc(v)));
            }
        }
        r.push_str("/>");
    }
    if r.is_empty() { r } else { format!("<w:rPr>{r}</w:rPr>") }
}
